//! v0.14.0：服務 watchdog（supervisor 自動重啟）＋自動更新重啟接線＋
//! 頭像下即時狀態列的後端聚合與優先序＋權限事件整合的共用零件。
//!
//! 設計要點：
//! - supervisor 是同一顆 binary 的父程序：spawn 子程序跑服務本體，
//!   以環境變數 MEOWSE_SUPERVISED=1 標記子程序避免遞迴；--no-supervisor 可關。
//! - 退出碼約定：0 = 正常退出（匣 Quit / CLI stop / 單例鎖提示）不重啟；
//!   75 = 請求重啟（更新套用後 / API restart）立即以（可能是新的）binary 重啟；
//!   其他非零 / 被訊號殺死 = 崩潰，退避重啟（1s/2s/5s/15s/60s），
//!   10 分鐘內連續崩潰 5 次熔斷停止並記錄（狀態檔 supervisor.json）。
//! - supervisor 不能安全寫 store（journal 與子程序競寫），改 append 事件到
//!   service-events.jsonl；子程序下次啟動時消費進 Activity/Inbox 並通知
//!   （桌面 + ntfy，免打擾/總開關由 app 層既有閘門處理）。
//! - 更新回退：套用更新前子程序寫 update-pending.json（from/to/備份路徑）；
//!   新版啟動後版本吻合即確認並清除；新版快速崩潰時 supervisor 以備份
//!   覆蓋回舊版再重啟，並留事件通知。
//! - 狀態優先序（頭像下狀態列）：等待核准 > 服務重啟中/離線 > 有新版本 >
//!   子代理執行中 > 排程執行中 > 背景巡邏中 > 閒置。

use crate::effects;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
#[cfg_attr(windows, allow(unused_imports))]
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::time::Duration;

use crate::util;

/// 子程序請求 supervisor 重啟的約定退出碼（EX_TEMPFAIL 慣例值）。
pub const RESTART_EXIT_CODE: i32 = 75;
/// v0.15 子程序撞單例鎖（已有實例在跑）的退出碼：supervisor 明確停下
/// 並提示，不以 0 裝正常（靜默無 watchdog 形狀，gap A-3）。
pub const ALREADY_RUNNING_EXIT_CODE: i32 = 76;
pub fn heartbeat_path(home: &Path) -> PathBuf { home.join("heartbeat.json") }
fn tree_record_path(home: &Path) -> PathBuf { home.join("service-tree.json") }
const SUPERVISED_ENV: &str = "MEOWSE_SUPERVISED";

pub fn is_supervised() -> bool {
    effects::env_var(SUPERVISED_ENV).map(|v| v == "1").unwrap_or(false)
}

// ============================================================ supervisor 設定

#[derive(Clone, Debug)]
pub struct SupervisorConfig {
    /// 崩潰退避序列（ms），超過長度取最後一個。
    pub backoffs_ms: Vec<u64>,
    /// 熔斷：window_ms 內崩潰達 max_crashes 次就停止。
    pub max_crashes: usize,
    pub window_ms: i64,
    /// 子程序存活超過此時間視為健康，崩潰計數歸零。
    pub healthy_ms: i64,
}

impl Default for SupervisorConfig {
    fn default() -> Self {
        SupervisorConfig {
            backoffs_ms: vec![1_000, 2_000, 5_000, 15_000, 60_000],
            max_crashes: 5,
            window_ms: 10 * 60 * 1000,
            healthy_ms: 60_000,
        }
    }
}

impl SupervisorConfig {
    /// 環境變數覆寫（測試加速用；正式環境不需設定）：
    /// MEOWSE_SUPERVISOR_BACKOFF_MS="50,50" / _MAX_CRASHES / _WINDOW_MS / _HEALTHY_MS
    fn from_env() -> Self {
        let mut cfg = SupervisorConfig::default();
        if let Ok(v) = effects::env_var("MEOWSE_SUPERVISOR_BACKOFF_MS") {
            let list: Vec<u64> = v.split(',')
                .filter_map(|p| p.trim().parse::<u64>().ok())
                .collect();
            if !list.is_empty() {
                cfg.backoffs_ms = list;
            }
        }
        if let Ok(v) = effects::env_var("MEOWSE_SUPERVISOR_MAX_CRASHES") {
            if let Ok(n) = v.parse::<usize>() {
                if n > 0 {
                    cfg.max_crashes = n;
                }
            }
        }
        if let Ok(v) = effects::env_var("MEOWSE_SUPERVISOR_WINDOW_MS") {
            if let Ok(n) = v.parse::<i64>() {
                if n > 0 {
                    cfg.window_ms = n;
                }
            }
        }
        if let Ok(v) = effects::env_var("MEOWSE_SUPERVISOR_HEALTHY_MS") {
            if let Ok(n) = v.parse::<i64>() {
                if n >= 0 {
                    cfg.healthy_ms = n;
                }
            }
        }
        cfg
    }

    pub fn backoff_for(&self, crash_index: usize) -> u64 {
        if self.backoffs_ms.is_empty() {
            return 1_000;
        }
        let i = crash_index.min(self.backoffs_ms.len() - 1);
        self.backoffs_ms[i]
    }
}

/// 熔斷判斷（純函式）：視窗內崩潰次數達上限即熔斷。
pub fn circuit_open(crash_times: &[i64], now_ms: i64, cfg: &SupervisorConfig) -> bool {
    let in_window = crash_times.iter()
        .filter(|t| now_ms - **t <= cfg.window_ms)
        .count();
    in_window >= cfg.max_crashes
}

#[derive(Clone, Debug, PartialEq)]
pub enum ExitKind {
    /// 正常退出，不重啟。
    Normal,
    /// 子程序主動請求重啟（更新套用 / API restart）。
    RestartRequested,
    /// 崩潰（非零退出碼或被訊號終止），退避重啟。
    Crash(String),
    /// 已有實例在跑（單例鎖），supervisor 停下不重啟。
    AlreadyRunning,
}

pub fn classify_exit(code: Option<i32>, signal: Option<i32>) -> ExitKind {
    match (code, signal) {
        (Some(0), _) => ExitKind::Normal,
        (Some(RESTART_EXIT_CODE), _) => ExitKind::RestartRequested,
        (Some(ALREADY_RUNNING_EXIT_CODE), _) => ExitKind::AlreadyRunning,
        (Some(c), _) => ExitKind::Crash(format!("退出碼 {}", c)),
        (None, Some(s)) => ExitKind::Crash(format!("被訊號 {} 終止", s)),
        (None, None) => ExitKind::Crash("未知原因結束".into()),
    }
}

// ============================================================ 狀態檔

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct SupervisorState {
    pub(crate) enabled: bool,
    /// running | backoff | restarting | circuit-open | stopped | normal-exit
    pub state: String,
    pub(crate) supervisor_pid: u32,
    pub child_pid: u32,
    pub restart_count: i64,
    pub crash_count: i64,
    pub(crate) last_exit_code: Option<i32>,
    pub(crate) last_crash_at: i64,
    pub last_crash_reason: String,
    pub(crate) last_restart_at: i64,
    pub(crate) started_at: i64,
    pub(crate) updated_at: i64,
    pub(crate) version: String,
}

fn supervisor_state_path(home: &Path) -> PathBuf {
    home.join("supervisor.json")
}

pub fn load_supervisor_state(home: &Path) -> Option<SupervisorState> {
    let text = util::cached_file_text(&supervisor_state_path(home))?;
    serde_json::from_str(&text).ok()
}

fn save_supervisor_state(home: &Path, state: &SupervisorState) {
    let mut s = state.clone();
    s.updated_at = util::now_ms();
    if let Ok(text) = serde_json::to_string_pretty(&s) {
        let _ = util::atomic_write(&supervisor_state_path(home), text.as_bytes());
    }
}

pub fn supervisor_json(home: &Path) -> Value {
    match load_supervisor_state(home) {
        Some(s) => serde_json::to_value(&s).unwrap_or(json!({})),
        None => json!({"enabled": false, "state": "unknown",
            "note": "尚無 supervisor 狀態檔（--no-supervisor 啟動或尚未以 supervisor 模式啟動過）"}),
    }
}

pub fn doctor_lines(home: &Path) -> Vec<String> {
    match load_supervisor_state(home) {
        Some(s) => {
            let mut lines = vec![format!(
                "服務 watchdog（supervisor）：{}（狀態 {}，supervisor pid {}，子程序 pid {}，重啟 {} 次，崩潰 {} 次）",
                if s.enabled { "開" } else { "關" },
                s.state, s.supervisor_pid, s.child_pid, s.restart_count, s.crash_count
            )];
            if s.last_crash_at > 0 {
                lines.push(format!(
                    "  上次崩潰：{}（{}）",
                    util::fmt_local(s.last_crash_at, 480),
                    s.last_crash_reason
                ));
            }
            if s.state == "circuit-open" {
                lines.push(
                    "  ⚠️ 已熔斷停止自動重啟（連續崩潰達上限）。修好問題後重新啟動 Meowse；\
                     事件細節見 Activity/Inbox 與 service-events.jsonl。"
                        .into(),
                );
            }
            lines
        }
        None => vec![
            "服務 watchdog（supervisor）：尚無狀態檔（預設開啟；--no-supervisor 可關，\
             崩潰自動退避重啟、連續崩潰熔斷）"
                .into(),
        ],
    }
}

// ============================================================ 服務事件佇列
// supervisor（父程序）只 append；子程序啟動時消費進 Activity/Inbox。

fn service_events_path(home: &Path) -> PathBuf {
    home.join("service-events.jsonl")
}

fn append_service_event(home: &Path, kind: &str, title: &str, body: &str) {
    let _ = effects::ensure_dir_all(home);
    let line = json!({
        "id": util::new_id("svc"),
        "ts": util::now_ms(),
        "kind": kind,
        "title": title,
        "body": body,
    })
    .to_string();
    if let Ok(mut f) = effects::open_options()
        .create(true)
        .append(true)
        .open(service_events_path(home))
    {
        let _ = writeln!(f, "{}", line);
    }
}

/// 取走全部待消費事件（rename 後讀取，避免與 supervisor append 競寫；
/// 消費端只有子程序啟動時，supervisor 只在子程序不在時 append，
/// 熔斷事件則由下次手動啟動的子程序消費）。
pub fn take_service_events(home: &Path) -> Vec<Value> {
    let path = service_events_path(home);
    if !effects::path_exists(&(path)) {
        return Vec::new();
    }
    let processing = home.join(format!("service-events.processing-{}", effects::process_id()));
    if effects::move_path(&path, &processing).is_err() {
        return Vec::new();
    }
    let text = effects::read_string(&processing).unwrap_or_default();
    let _ = effects::delete_file(&processing);
    let mut events: Vec<Value> = text.lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .collect();
    // v0.21.2 soak：事件佇列只消費最近 50 筆，不灌爆 Inbox
    if events.len() > 50 {
        events.drain(..events.len() - 50);
    }
    events
}

// ============================================================ stop / restart 請求檔

pub fn stop_request_path(home: &Path) -> PathBuf {
    home.join("stop-request.json")
}

pub fn restart_request_path(home: &Path) -> PathBuf {
    home.join("restart-request.json")
}

pub fn write_request(path: &Path, source: &str) -> Result<(), String> {
    let doc = json!({"requestedAt": util::now_ms(), "source": source});
    util::atomic_write(path, doc.to_string().as_bytes()).map_err(|e| e.to_string())
}

/// 請求檔存在且時間晚於 since_ms（避免陳舊請求誤觸發）。
pub fn request_pending(path: &Path, since_ms: i64) -> bool {
    let Ok(text) = effects::read_string(path) else {
        return false;
    };
    let Ok(v) = serde_json::from_str::<Value>(&text) else {
        return false;
    };
    v["requestedAt"].as_i64().unwrap_or(0) > since_ms
}

// ============================================================ 更新 pending / 回退

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct PendingUpdate {
    pub from_version: String,
    pub to_version: String,
    pub backup_path: String,
    pub exe_path: String,
    pub applied_at: i64,
    /// supervisor 已帶新版重啟過（>0）；新版崩潰回退判斷用。
    pub attempted_at: i64,
}

fn pending_update_path(home: &Path) -> PathBuf {
    home.join("update-pending.json")
}

pub fn load_pending_update(home: &Path) -> Option<PendingUpdate> {
    let text = util::cached_file_text(&pending_update_path(home))?;
    serde_json::from_str(&text).ok()
}

pub fn save_pending_update(home: &Path, p: &PendingUpdate) -> Result<(), String> {
    let text = serde_json::to_string_pretty(p).map_err(|e| e.to_string())?;
    util::atomic_write(&pending_update_path(home), text.as_bytes())
        .map_err(|e| e.to_string())
}

pub(crate) fn clear_pending_update(home: &Path) {
    let _ = effects::delete_file(pending_update_path(home));
}

/// 以備份覆蓋執行檔回退舊版（Windows 執行中 exe 不能覆寫，supervisor
/// 執行回退時子程序已死、但 supervisor 自己就是同一個 exe 檔——Windows
/// 允許改名執行中的檔案，所以先改名現檔再放備份；Linux 直接覆蓋）。
fn rollback_pending_update(home: &Path) -> Result<PendingUpdate, String> {
    let pending = load_pending_update(home).ok_or("沒有待確認的更新（update-pending.json 不存在）")?;
    let backup = PathBuf::from(&pending.backup_path);
    let exe = PathBuf::from(&pending.exe_path);
    if !effects::path_exists(&(backup)) {
        return Err(format!("舊版備份不存在：{}，無法回退", backup.display()));
    }
    // 先複製備份到同目錄暫存，再 rename 覆蓋（失敗不弄壞現檔）
    let dir = exe.parent().ok_or("執行檔路徑無目錄")?.to_path_buf();
    let tmp = dir.join(format!(".meowse-rollback-{}.tmp", util::new_id("r")));
    effects::copy(&backup, &tmp).map_err(|e| format!("複製備份失敗：{}", e))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = effects::set_file_permissions(&tmp, fs::Permissions::from_mode(0o755));
    }
    match effects::move_path(&tmp, &exe) {
        Ok(()) => {}
        Err(first) => {
            // Windows：現檔（supervisor 本體）執行中，先改名再放回退版
            let moved = dir.join(format!(
                "{}.bad-{}",
                exe.file_name().unwrap_or_default().to_string_lossy(),
                util::new_id("b")
            ));
            match effects::move_path(&exe, &moved) {
                Ok(()) => {
                    if let Err(e) = effects::move_path(&tmp, &exe) {
                        let _ = effects::move_path(&moved, &exe);
                        let _ = effects::delete_file(&tmp);
                        return Err(format!("回退替換失敗（{} / {}），已還原現檔", first, e));
                    }
                }
                Err(e) => {
                    let _ = effects::delete_file(&tmp);
                    return Err(format!("回退失敗（{} / 改名現檔失敗 {}）", first, e));
                }
            }
        }
    }
    clear_pending_update(home);
    Ok(pending)
}

// ============================================================ supervisor 主迴圈

fn exit_signal(status: &std::process::ExitStatus) -> Option<i32> {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        status.signal()
    }
    #[cfg(not(unix))]
    {
        let _ = status;
        None
    }
}

fn spawn_child(
    exe: &Path,
    args: &[String],
    extra_env: &[(String, String)],
) -> std::io::Result<Child> {
    let mut cmd = effects::command(exe);
    cmd.args(args)
        .env(SUPERVISED_ENV, "1")
        .env("MEOWSE_SUPERVISOR_PID", effects::process_id().to_string())
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit());
    for (k, v) in extra_env {
        cmd.env(k, v);
    }
    // v0.15 程序樹：子程序自成 process group，stop/restart/殭屍重啟時
    // 整樹回收（Pi/MCP/Chrome 孫程序不變孤兒）
    crate::v15::configure_child_tree(&mut cmd);
    effects::spawn_child(&mut cmd)
}

/// supervisor 主迴圈。回傳 supervisor 自己的退出碼。
/// extra_env：傳給子程序的額外環境變數（如 supervisor 產生的 token，
/// 讓重啟前後 URL/token 不變）。
pub fn run_supervisor(
    home: &Path,
    exe: &Path,
    args: &[String],
    extra_env: &[(String, String)],
) -> i32 {

    let cfg = SupervisorConfig::from_env();
    let _ = effects::ensure_dir_all(home);
    // v0.15 啟動先清上一代殘留孤兒（保守判準，pid 重用不誤殺）
    if let Ok(out) = crate::v15::cleanup_orphans(&tree_record_path(home)) {
        if out.killed {
            effects::out!("[supervisor] 已清理上一代殘留程序樹（{:?}）", out.decision);
        }
    }
    // 清掉陳舊請求檔：啟動前的 stop/restart 請求不該立刻觸發
    let _ = effects::delete_file(stop_request_path(home));
    let _ = effects::delete_file(restart_request_path(home));

    let mut state = load_supervisor_state(home).unwrap_or_default();
    state.enabled = true;
    state.supervisor_pid = effects::process_id();
    state.started_at = util::now_ms();
    state.version = env!("CARGO_PKG_VERSION").to_string();
    let mut crash_times: Vec<i64> = Vec::new();
    let mut restart_times: Vec<i64> = Vec::new();
    let mut first_spawn = true;

    loop {
        // 帶新版重啟前標記 attempted（新版崩潰回退判斷）。pending 只在
        // 套用更新後存在，所以之後任何一次 spawn 都是新版的啟動嘗試
        // （含 supervisor 本身重啟後的第一個子程序）。
        if let Some(mut p) = load_pending_update(home) {
            if p.attempted_at == 0 {
                p.attempted_at = util::now_ms();
                let _ = save_pending_update(home, &p);
            }
        }
        state.state = "running".into();
        let child_started = util::now_ms();
        let mut child = match spawn_child(exe, args, extra_env) {
            Ok(c) => c,
            Err(e) => {
                // spawn 失敗視同崩潰（binary 被刪/權限問題），走退避/熔斷
                let now = util::now_ms();
                state.crash_count += 1;
                state.last_crash_at = now;
                state.last_crash_reason = format!("無法啟動子程序：{}", e);
                crash_times.push(now);
                if circuit_open(&crash_times, now, &cfg) {
                    return circuit_break(home, &mut state, &format!("無法啟動子程序：{}", e));
                }
                state.state = "backoff".into();
                save_supervisor_state(home, &state);
                effects::pause(Duration::from_millis(
                    cfg.backoff_for(crash_times.len() - 1),
                ));
                first_spawn = false;
                continue;
            }
        };
        state.child_pid = child.id();
        save_supervisor_state(home, &state);
        let _ = crate::v15::write_tree_record(
            &tree_record_path(home), &crate::v15::record_tree(&child));
        if first_spawn {
            effects::out!(
                "🐱 Meowse supervisor 啟動（子程序 pid {}；崩潰自動重啟，--no-supervisor 可關）",
                child.id()
            );
        }
        first_spawn = false;
        let wait = match wait_child(home, &mut child, child_started, &mut state) {
            Ok(w) => w,
            Err(code) => return code,
        };
        match handle_child_exit(home, &cfg, &mut state, &mut crash_times,
            &mut restart_times, &wait, child_started) {
            SupervisorFlow::Continue => continue,
            SupervisorFlow::Return(code) => return code,
        }
    }
}

/// 子程序等待結果（Phase2 自 run_supervisor 抽出）。
struct ChildWait {
    status: std::process::ExitStatus,
    stop_requested: bool,
    restart_requested: bool,
    zombie_killed: bool,
}

/// 等待子程序結束，同時監看 stop/restart 請求檔與 heartbeat 殭屍
/// （Phase2 自 run_supervisor 抽出，本體逐字搬移；Err 為直接退出碼）。
fn wait_child(
    home: &Path,
    mut child: &mut std::process::Child,
    child_started: i64,
    state: &mut SupervisorState,
) -> Result<ChildWait, i32> {
    // 等待子程序結束，同時監看 stop/restart 請求檔
    let mut stop_requested = false;
    let mut restart_requested = false;
    let mut zombie_killed = false;
    // v0.15 heartbeat：子程序每 2 秒寫 heartbeat.json；啟動寬限後
    // 連續 stale 超門檻視同殭屍（活著但無回應）→ 整樹 kill 走崩潰路徑
    let hb_stale_ms: i64 = effects::env_var("MEOWSE_HEARTBEAT_STALE_MS")
        .ok().and_then(|v| v.parse().ok()).unwrap_or(15_000);
    let hb_grace_ms: i64 = effects::env_var("MEOWSE_HEARTBEAT_GRACE_MS")
        .ok().and_then(|v| v.parse().ok()).unwrap_or(30_000);
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) => {
                if request_pending(&stop_request_path(home), child_started) {
                    stop_requested = true;
                    let _ = crate::v15::kill_tree(&mut child);
                } else if request_pending(&restart_request_path(home), child_started) {
                    restart_requested = true;
                    let _ = crate::v15::kill_tree(&mut child);
                } else if util::now_ms() - child_started > hb_grace_ms
                    && crate::v15::heartbeat_is_stale(
                        crate::v15::read_heartbeat(&heartbeat_path(home)).ok().flatten().as_ref(),
                        util::now_ms(), hb_stale_ms)
                    && crate::v15::read_heartbeat(&heartbeat_path(home))
                        .ok().flatten().map(|h| h.pid == child.id()).unwrap_or(false)
                {
                    zombie_killed = true;
                    effects::log!("[supervisor] 子程序 heartbeat 停滯超過 {}ms，判定殭屍，整樹重啟", hb_stale_ms);
                    append_service_event(home, "service-zombie-restart",
                        "Meowse 無回應，已自動重啟",
                        "服務程序活著但 heartbeat 停滯（殭屍狀態），supervisor 已整樹結束並自動重啟。");
                    let _ = crate::v15::kill_tree(&mut child);
                }
                effects::pause(Duration::from_millis(200));
            }
            Err(e) => {
                effects::log!("[supervisor] 等待子程序失敗：{}", e);
                let _ = child.kill();
                match child.wait() {
                    Ok(s) => break s,
                    Err(_) => {
                        state.state = "stopped".into();
                        state.child_pid = 0;
                        save_supervisor_state(home, &state);
                        return Err(1);
                    }
                }
            }
        }
    };
    Ok(ChildWait { status, stop_requested, restart_requested, zombie_killed })
}

/// 子程序結束後 supervisor 流程（Phase2 自 run_supervisor 抽出）。
enum SupervisorFlow {
    Continue,
    Return(i32),
}

/// 處理 stop/restart 請求與 exit 分類（正常/重啟/已執行/崩潰回退退避）
/// （Phase2 自 run_supervisor 抽出，本體逐字搬移）。
#[allow(clippy::too_many_arguments)]
fn handle_child_exit(
    home: &Path,
    cfg: &SupervisorConfig,
    mut state: &mut SupervisorState,
    crash_times: &mut Vec<i64>,
    restart_times: &mut Vec<i64>,
    wait: &ChildWait,
    child_started: i64,
) -> SupervisorFlow {
    let status = &wait.status;
    let stop_requested = wait.stop_requested;
    let restart_requested = wait.restart_requested;
    let zombie_killed = wait.zombie_killed;
    let now = util::now_ms();
    let ran_ms = now - child_started;
    state.child_pid = 0;
    state.last_exit_code = status.code();

    if stop_requested {
        return child_exit_stop(home, state);
    }
    if restart_requested {
        return child_exit_restart(home, cfg, state, restart_times, now, ran_ms);
    }
    let exit_kind = if zombie_killed {
        ExitKind::Crash("heartbeat 停滯（殭屍）".into())
    } else {
        classify_exit(status.code(), exit_signal(&status))
    };
    match exit_kind {
        ExitKind::Normal => {
            let _ = effects::delete_file(stop_request_path(home));
            state.state = "normal-exit".into();
            save_supervisor_state(home, &state);
            effects::out!("[supervisor] 子程序正常退出，不重啟");
            return SupervisorFlow::Return( 0);
        }
        ExitKind::RestartRequested => {
            let _ = effects::delete_file(restart_request_path(home));
            state.restart_count += 1;
            state.last_restart_at = now;
            state.state = "restarting".into();
            save_supervisor_state(home, &state);
            append_service_event(home, "service-restart", "Meowse 已重啟",
                "服務主動請求重啟（更新套用或 API restart），supervisor 已以目前 binary 重新啟動。狀態回復沿用既有排程 missed/中斷 run/草稿機制。");
            effects::out!("[supervisor] 子程序請求重啟（退出碼 {}），重新啟動", RESTART_EXIT_CODE);
            if ran_ms < cfg.healthy_ms {
                restart_times.push(now);
                if circuit_open(&restart_times, now, &cfg) {
                    return SupervisorFlow::Return( circuit_break(home, &mut state, "短時間內反覆請求重啟（exit 75）"));
                }
                effects::pause(Duration::from_millis(cfg.backoff_for(restart_times.len() - 1)));
            } else {
                restart_times.clear();
            }
            return SupervisorFlow::Continue;
        }
        ExitKind::AlreadyRunning => {
            state.state = "already-running".into();
            save_supervisor_state(home, &state);
            effects::out!("[supervisor] 已有 Meowse 實例在執行（單例鎖），supervisor 停下不重啟。請用既有視窗，或先停止既有實例。");
            return SupervisorFlow::Return( ALREADY_RUNNING_EXIT_CODE);
        }
        ExitKind::Crash(reason) => {
            return child_exit_crash(home, cfg, state, crash_times, now, ran_ms, child_started, reason);
        }
    }
}

/// Phase5：handle_child_exit 階段抽出（本體逐字搬移）
fn child_exit_stop(home: &Path, state: &mut SupervisorState) -> SupervisorFlow {
    let _ = effects::delete_file(stop_request_path(home));
    state.state = "stopped".into();
    save_supervisor_state(home, &state);
    append_service_event(home, "service-stop", "Meowse 已停止",
        "收到停止請求（CLI stop），supervisor 已結束子程序且不重啟。");
    effects::out!("[supervisor] 收到停止請求，結束（不重啟）");
    return SupervisorFlow::Return( 0);
}

/// Phase5：handle_child_exit 階段抽出（本體逐字搬移）
fn child_exit_restart(home: &Path, cfg: &SupervisorConfig, mut state: &mut SupervisorState,
    restart_times: &mut Vec<i64>, now: i64, ran_ms: i64) -> SupervisorFlow {
    let _ = effects::delete_file(restart_request_path(home));
    state.restart_count += 1;
    state.last_restart_at = now;
    state.state = "restarting".into();
    save_supervisor_state(home, &state);
    append_service_event(home, "service-restart", "Meowse 已重啟",
        "收到重啟請求（CLI restart），supervisor 已重新啟動服務。狀態回復沿用既有排程 missed/中斷 run/草稿機制。");
    effects::out!("[supervisor] 收到重啟請求，重新啟動子程序");
    // v0.21.2 soak：快速反覆重啟比照崩潰退避/熔斷
    if ran_ms < cfg.healthy_ms {
        restart_times.push(now);
        if circuit_open(&restart_times, now, &cfg) {
            return SupervisorFlow::Return( circuit_break(home, &mut state, "短時間內反覆重啟"));
        }
        effects::pause(Duration::from_millis(cfg.backoff_for(restart_times.len() - 1)));
    } else {
        restart_times.clear();
    }
    return SupervisorFlow::Continue;
}

/// Phase5：handle_child_exit 階段抽出（本體逐字搬移）
fn child_exit_crash(home: &Path, cfg: &SupervisorConfig, mut state: &mut SupervisorState,
    crash_times: &mut Vec<i64>, now: i64, ran_ms: i64, child_started: i64, reason: String) -> SupervisorFlow {
    // 健康存活夠久才崩潰：連續崩潰計數歸零重新算
    if ran_ms >= cfg.healthy_ms {
        crash_times.clear();
    }
    crash_times.push(now);
    state.crash_count += 1;
    state.last_crash_at = now;
    state.last_crash_reason = reason.clone();

    // 更新後快速崩潰：先回退舊版再重啟（不計入熔斷連續崩潰）
    let pending = load_pending_update(home);
    if let Some(p) = &pending {
        if p.attempted_at > 0 && ran_ms < cfg.healthy_ms {
            match rollback_pending_update(home) {
                Ok(done) => {
                    crash_times.clear();
                    state.restart_count += 1;
                    state.last_restart_at = now;
                    state.state = "restarting".into();
                    save_supervisor_state(home, &state);
                    let title = format!(
                        "更新到 v{} 後啟動失敗，已回退 v{}",
                        done.to_version, done.from_version
                    );
                    let body = format!(
                        "新版 v{} 啟動後快速結束（{}），supervisor 已用備份 {} 回退舊版 v{} 並重啟。請確認新版問題後再更新。",
                        done.to_version, reason, done.backup_path, done.from_version
                    );
                    append_service_event(home, "update-rollback", &title, &body);
                    let _ = crate::desktop::notify(
                        home, &title, &body, crate::desktop::NotifyKind::Info);
                    effects::out!("[supervisor] {}", title);
                    return SupervisorFlow::Continue;
                }
                Err(e) => {
                    append_service_event(home, "update-rollback-failed",
                        "更新回退失敗",
                        &format!("新版崩潰（{}）且回退舊版失敗：{}。請手動以備份還原執行檔。", reason, e));
                    effects::log!("[supervisor] 更新回退失敗：{}", e);
                }
            }
        }
    }

    if circuit_open(&crash_times, now, &cfg) {
        return SupervisorFlow::Return( circuit_break(home, &mut state, &reason));
    }
    let backoff = cfg.backoff_for(crash_times.len() - 1);
    state.restart_count += 1;
    state.last_restart_at = now;
    state.state = "backoff".into();
    save_supervisor_state(home, &state);
    append_service_event(home, "service-crash-restart",
        "Meowse 崩潰，已自動重啟",
        &format!("服務異常結束（{}），supervisor 將在 {} 秒後自動重啟（本輪第 {} 次崩潰）。狀態回復沿用既有排程 missed/中斷 run/草稿機制。",
            reason, (backoff as f64 / 1000.0), crash_times.len()));
    effects::out!(
        "[supervisor] 子程序崩潰（{}），{}ms 後重啟（本輪第 {} 次）",
        reason, backoff, crash_times.len()
    );
    // 退避期間也監看 stop 請求
    let deadline = std::time::Instant::now() + Duration::from_millis(backoff);
    while std::time::Instant::now() < deadline {
        if request_pending(&stop_request_path(home), child_started) {
            let _ = effects::delete_file(stop_request_path(home));
            state.state = "stopped".into();
            save_supervisor_state(home, &state);
            effects::out!("[supervisor] 退避期間收到停止請求，結束");
            return SupervisorFlow::Return( 0);
        }
        effects::pause(Duration::from_millis(100));
    }
    return SupervisorFlow::Continue;
}


fn circuit_break(home: &Path, state: &mut SupervisorState, reason: &str) -> i32 {
    state.state = "circuit-open".into();
    state.child_pid = 0;
    save_supervisor_state(home, state);
    let title = "Meowse 連續崩潰，已停止自動重啟";
    let body = format!(
        "服務在短時間內連續崩潰達上限（最後原因：{}），supervisor 熔斷停止，避免無限重啟。\
         請跑 `meowse doctor` 檢查，修好後重新啟動 Meowse。",
        reason
    );
    append_service_event(home, "service-circuit-open", title, &body);
    // 沒有子程序會消費事件通知了，supervisor 直接送桌面通知
    // （免打擾/總開關由 desktop::notify 閘門處理；Inbox 由下次啟動消費）
    let _ = crate::desktop::notify(home, title, &body, crate::desktop::NotifyKind::Info);
    effects::log!("[supervisor] {}", title);
    1
}

// ============================================================ 狀態優先序（頭像下狀態列）

#[derive(Clone, Debug, Default)]
pub struct StatusInputs {
    pub pending_approvals: usize,
    /// running | backoff | restarting | circuit-open | stopped | unknown
    pub service_state: String,
    pub supervised: bool,
    pub update_available: bool,
    pub update_latest: String,
    pub update_downloaded: bool,
    pub pending_restart: bool,
    pub subagents_running: usize,
    pub schedules_running: usize,
    pub patrol_running: bool,
    /// v0.14 追加：對話串流/工具執行中的對話數（狀態列顯示處理中但不擋操作）
    pub chats_running: usize,
}

/// 頭像名字下方狀態列要顯示的最重要狀態（純函式，優先序有測試）。
/// 回 {kind, label, detail, tab, level}；tab = 點擊開狀態面板的分頁。
pub fn headline(inputs: &StatusInputs) -> Value {
    if inputs.pending_approvals > 0 {
        return json!({"kind": "approval",
            "label": format!("等待核准（{}）", inputs.pending_approvals),
            "detail": "有核准卡等你決定，點開 Approvals 處理",
            "tab": "approvals", "level": "warn"});
    }
    match inputs.service_state.as_str() {
        "backoff" | "restarting" => {
            return json!({"kind": "restarting", "label": "服務重啟中",
                "detail": "supervisor 正在自動重啟服務",
                "tab": "activity", "level": "warn"});
        }
        "circuit-open" | "stopped" => {
            return json!({"kind": "offline", "label": "服務已停止",
                "detail": "supervisor 已熔斷或停止，請看 Activity 與 doctor",
                "tab": "activity", "level": "bad"});
        }
        _ => {}
    }
    if inputs.pending_restart {
        return json!({"kind": "update-pending-restart",
            "label": "更新已套用，待重啟",
            "detail": "新版 binary 已替換，重啟後生效",
            "tab": "activity", "level": "warn"});
    }
    if inputs.update_downloaded {
        return json!({"kind": "update-downloaded",
            "label": format!("新版 v{} 已下載", inputs.update_latest),
            "detail": "已自動下載並校驗，可在 Settings 套用更新",
            "tab": "activity", "level": "info"});
    }
    if inputs.update_available {
        return json!({"kind": "update",
            "label": format!("有新版本 v{}", inputs.update_latest),
            "detail": "到 設定＞一般 查看更新",
            "tab": "activity", "level": "info"});
    }
    if inputs.subagents_running > 0 {
        return json!({"kind": "subagent",
            "label": format!("子代理執行中（{}）", inputs.subagents_running),
            "detail": "背景子代理執行中，點開 Activity 看進度",
            "tab": "activity", "level": "info"});
    }
    if inputs.chats_running > 0 {
        return json!({"kind": "chat",
            "label": format!("對話處理中（{}）", inputs.chats_running),
            "detail": "agent 處理中；可切換其他對話繼續聊，或直接輸入插話",
            "tab": "activity", "level": "info"});
    }
    if inputs.schedules_running > 0 {
        return json!({"kind": "schedule",
            "label": format!("排程執行中（{}）", inputs.schedules_running),
            "detail": "排程任務執行中，點開 Activity 看結果",
            "tab": "activity", "level": "info"});
    }
    if inputs.patrol_running {
        return json!({"kind": "patrol", "label": "背景巡邏中",
            "detail": "主動巡邏執行中",
            "tab": "activity", "level": "info"});
    }
    json!({"kind": "idle", "label": "閒置",
        "detail": if inputs.supervised { "服務正常（supervisor 監控中）" } else { "服務正常（無 supervisor，--no-supervisor）" },
        "tab": "activity", "level": "ok"})
}

/// 重要狀態變化才跳桌面/ntfy 通知（核准另有專屬通知，不重複）。
pub fn headline_is_important(kind: &str) -> bool {
    matches!(kind, "restarting" | "offline" | "update" | "update-downloaded"
        | "update-pending-restart")
}

// ============================================================ 通知分級路由（精巧通知設計）

/// 通知類別（Settings 逐類開關）：approval/schedule/patrol/feed/ideas/
/// update/system。source 是呼叫端的來源字串，這裡歸類。
pub fn notify_category(source: &str) -> &'static str {
    let s = source;
    if s.contains("approval") || s.contains("elicitation") {
        "approval"
    } else if s.contains("patrol") || s.contains("proactive") || s.contains("quiet-review") {
        "patrol"
    } else if s.contains("feed") {
        "feed"
    } else if s.contains("idea") {
        "ideas"
    } else if s.contains("update") {
        "update"
    } else if s.contains("schedule") || s.contains("subagent") || s.contains("workflow") {
        "schedule"
    } else {
        // service / permissions / budget / backup / mcp / browser 等
        "system"
    }
}

/// 通知等級：interrupt 即時打斷（核准等待/崩潰重啟/安全事件）、
/// normal 一般（排程結果/子代理完成/更新）、quiet 安靜累積
/// （巡邏/Feed/Ideas 只進 Inbox 徽章，不跳 toast/桌面）。
pub fn notify_level(category: &str, source: &str, title: &str) -> &'static str {
    match category {
        "approval" => "interrupt",
        "patrol" | "feed" | "ideas" => "quiet",
        "system" => {
            if source.contains("service")
                || title.contains("崩潰")
                || title.contains("熔斷")
                || title.contains("回退")
                || title.contains("安全")
                || title.contains("阻擋")
            {
                "interrupt"
            } else {
                "normal"
            }
        }
        _ => "normal",
    }
}

/// 分級路由表（純函式，有測試）：給定等級與開關狀態，回各管道是否送。
/// - 總開關關：全部不打擾，只留 Inbox/徽章/狀態列（可查、不吵）。
/// - 逐類開關關：同上（該類只累積）。
/// - 免打擾：interrupt 仍打斷（核准/崩潰不能等早上），normal/quiet
///   只進 Inbox 徽章。
/// - 暫停主動：quiet 類連 toast 都不跳（本來就不跳），其餘不受影響。
/// - quiet：永遠不跳 toast/桌面/ntfy，只 Inbox＋徽章。
pub fn notify_channels(
    level: &str,
    category_enabled: bool,
    notifications_on: bool,
    in_quiet_hours: bool,
    proactive_paused: bool,
) -> Value {
    let accumulate = json!({"toast": false, "desktop": false, "ntfy": false,
        "inbox": true, "badge": true, "statusLine": true});
    if !notifications_on || !category_enabled {
        return accumulate;
    }
    let _ = proactive_paused; // 擋的是主動執行本身；quiet 本來就不打擾
    match level {
        "interrupt" => json!({"toast": true, "desktop": true, "ntfy": true,
            "inbox": true, "badge": true, "statusLine": true}),
        "quiet" => accumulate,
        _ => {
            if in_quiet_hours {
                accumulate
            } else {
                json!({"toast": true, "desktop": true, "ntfy": true,
                    "inbox": true, "badge": true, "statusLine": true})
            }
        }
    }
}

/// 合併/去重窗（ms）：同來源同標題在窗內只打擾一次，之後計數合併。
/// 失敗類拉長到 5 分鐘避免洗版；interrupt 短窗（核准提醒節奏另計）。
pub fn coalesce_window_ms(level: &str, title: &str) -> i64 {
    if title.contains("失敗") || title.contains("錯誤") {
        300_000
    } else if level == "interrupt" {
        30_000
    } else {
        60_000
    }
}

