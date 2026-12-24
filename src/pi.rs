use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{channel, Sender};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::util;

#[derive(Clone, Default)]
pub struct PiInfo {
pub found: bool,
pub path: String,
pub version: String,
pub error: String,
pub hint: String,
/// v0.7: exe | cmd | bat | script | unknown（doctor 顯示解析結果）
pub kind: String,
/// v0.7: 解析來源 MEOWSE_PI | piPath | PATH | common-dir
pub via: String,
/// v0.7: 實際 spawn 方式預覽（.cmd/.bat 會走 cmd.exe /D /S /C 包裝）
pub spawn_preview: String,
}

impl PiInfo {
pub fn to_json(&self) -> Value {
json!({"found": self.found, "path": self.path, "version": self.version,
"error": self.error, "hint": self.hint, "kind": self.kind, "via": self.via,
"spawnPreview": self.spawn_preview})
}
}

/// v0.7 pi 發現/spawn 修復（公司機器門檻）：
/// - Windows：依 PATHEXT 解析 pi.exe/pi.cmd/pi.bat（npm 全域安裝的 pi 是 pi.cmd shim，
///   Rust 直接 spawn .cmd 在舊版 std 會失敗、新版雖有包裝但引號規則不透明）；
///   spawn 統一走 `cmd.exe /D /S /C "<prog>" "<args...>"` 明確包裝（見 pi_command）。
/// - Linux/macOS：PATH 之外補 ~/.local/bin、npm global（~/.npm-global、~/node_modules/.bin
///   不算）、volta（~/.volta/bin）、fnm（~/.local/share/fnm/aliases/default/bin 與
///   $FNM_DIR/aliases/default/bin）、nvm 目前版（$NVM_BIN）、bun、pnpm。
/// 解析邏輯（PATHEXT/candidate 產生/引號）抽成純函式，Linux 上可單元測試 Windows 行為。

pub fn pi_kind(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).as_deref() {
        Some("exe") | Some("com") => "exe",
        Some("cmd") => "cmd",
        Some("bat") => "bat",
        Some(_) => "script",
        None => "unknown",
    }
}

pub fn is_batch(path: &Path) -> bool {
    matches!(pi_kind(path), "cmd" | "bat")
}

/// 解析 PATHEXT（".COM;.EXE;.BAT;.CMD"）→ 小寫副檔名清單（含點）。
/// 缺省/空值用 Windows 預設；只保留我們能 spawn 的 .exe/.cmd/.bat/.com 順序照 PATHEXT。
pub fn parse_pathext(raw: Option<&str>) -> Vec<String> {
    let src = raw.map(|s| s.trim()).filter(|s| !s.is_empty())
        .unwrap_or(".COM;.EXE;.BAT;.CMD;.VBS;.JS;.WSF;.MSC");
    let mut out: Vec<String> = Vec::new();
    for part in src.split(';') {
        let mut ext = part.trim().to_ascii_lowercase();
        if ext.is_empty() { continue; }
        if !ext.starts_with('.') { ext = format!(".{}", ext); }
        if matches!(ext.as_str(), ".exe" | ".cmd" | ".bat" | ".com") && !out.contains(&ext) {
            out.push(ext);
        }
    }
    if out.is_empty() { out = vec![".exe".into(), ".cmd".into(), ".bat".into()]; }
    out
}

/// 某目錄下 pi 的候選檔名（依 PATHEXT 順序；Windows 另加無副檔名 shim 墊底）。
pub fn candidate_names(windows: bool, pathext: &[String]) -> Vec<String> {
    if windows {
        let mut v: Vec<String> = pathext.iter().map(|e| format!("pi{}", e)).collect();
        v.push("pi".into());
        v
    } else {
        vec!["pi".into()]
    }
}

/// 明確路徑（MEOWSE_PI / piPath）的候選展開：Windows 且無副檔名時依 PATHEXT 補。
/// 純函式：exists 由呼叫端注入，方便測試。
pub fn expand_explicit(raw: &str, windows: bool, pathext: &[String]) -> Vec<PathBuf> {
    let p = PathBuf::from(raw.trim().trim_matches('"'));
    let has_ext = p.extension().map(|e| !e.is_empty()).unwrap_or(false);
    if windows && !has_ext {
        let mut v: Vec<PathBuf> = pathext.iter()
            .map(|e| PathBuf::from(format!("{}{}", p.display(), e))).collect();
        v.push(p);
        v
    } else {
        vec![p]
    }
}

/// 在 dirs 依序找第一個存在的候選（dir 優先於副檔名，與 Windows PATH 語意一致）。
pub fn resolve_in_dirs<F: Fn(&Path) -> bool>(
    dirs: &[PathBuf], names: &[String], exists: F,
) -> Option<PathBuf> {
    for dir in dirs {
        for name in names {
            let cand = dir.join(name);
            if exists(&cand) { return Some(cand); }
        }
    }
    None
}

/// cmd.exe 引號：永遠加雙引號；內部 " 以 \" 傳給下游 MSVC 解析（npm shim 用 %* 轉給 node），
/// 結尾反斜線加倍；& | < > ^ 在引號內對 cmd 是字面值。%VAR% 在 cmd 仍會展開——
/// 已知限制（system prompt 含 %字串% 時可能被展開），無法在 cmd /C 層完全避免，
/// 故 spawn_preview 明示包裝方式，doctor 可查。純函式，Linux 可測。
pub fn quote_cmd_arg(arg: &str) -> String {
    let mut out = String::from("\"");
    let mut backslashes = 0usize;
    for ch in arg.chars() {
        match ch {
            '\\' => { backslashes += 1; out.push(ch); }
            '"' => {
                for _ in 0..backslashes { out.push('\\'); }
                backslashes = 0;
                out.push_str("\\\"");
            }
            _ => { backslashes = 0; out.push(ch); }
        }
    }
    for _ in 0..backslashes { out.push('\\'); }
    out.push('"');
    out
}

/// 組 cmd /C 的完整命令列：/D（不跑 AutoRun）/S（只剝最外層引號）/C ""prog" "args""。
pub fn build_cmd_c_line(program: &str, args: &[&str]) -> String {
    let mut inner = quote_cmd_arg(program);
    for a in args {
        inner.push(' ');
        inner.push_str(&quote_cmd_arg(a));
    }
    format!("/D /S /C \"{}\"", inner)
}

pub fn spawn_preview(path: &Path) -> String {
    if is_batch(path) {
        format!("cmd.exe {}", build_cmd_c_line(&path.display().to_string(), &["--mode", "rpc", "..."]))
    } else {
        format!("{} --mode rpc ...", path.display())
    }
}

/// 建構 spawn pi 的 Command：.cmd/.bat 走 cmd.exe /D /S /C 包裝（raw_arg 避免
/// std 再加工引號）；其餘直接 spawn。args 以閉包加入，呼叫端照常 .arg() 串接前
/// 必須先把全部參數傳進來（raw_arg 需一次組完整行）。
pub fn pi_command(path: &str, args: &[&str]) -> Command {
    #[cfg(windows)]
    let p = Path::new(path);
    #[cfg(windows)]
    {
        if is_batch(p) {
            use std::os::windows::process::CommandExt;
            let comspec = std::env::var("ComSpec").unwrap_or_else(|_| "cmd.exe".into());
            let mut cmd = Command::new(comspec);
            cmd.raw_arg(build_cmd_c_line(path, args));
            return cmd;
        }
    }
    let mut cmd = Command::new(path);
    cmd.args(args);
    cmd
}

fn is_executable(p: &Path) -> bool {
if !p.is_file() {
return false;
}
#[cfg(unix)]
{
fs_mode(p) & 0o111 != 0
}
#[cfg(not(unix))]
{
true
}
}

#[cfg(unix)]
fn fs_mode(p: &Path) -> u32 {
use std::os::unix::fs::PermissionsExt;
std::fs::metadata(p).map(|m| m.permissions().mode()).unwrap_or(0)
}

fn common_dirs() -> Vec<PathBuf> {
    let home = util::user_home();
    let mut dirs = vec![
        home.join(".local/bin"),
        home.join(".npm-global/bin"),
        home.join(".volta/bin"),
        home.join(".local/share/fnm/aliases/default/bin"),
        home.join(".bun/bin"),
        home.join(".local/share/pnpm"),
        PathBuf::from("/usr/local/bin"),
        PathBuf::from("/opt/homebrew/bin"),
    ];
    if let Ok(fnm) = std::env::var("FNM_DIR") {
        if !fnm.trim().is_empty() {
            dirs.push(PathBuf::from(fnm).join("aliases/default/bin"));
        }
    }
    if let Ok(nvm_bin) = std::env::var("NVM_BIN") {
        if !nvm_bin.trim().is_empty() {
            dirs.push(PathBuf::from(nvm_bin));
        }
    }
    #[cfg(windows)]
    {
        if let Ok(appdata) = std::env::var("APPDATA") {
            dirs.push(PathBuf::from(&appdata).join("npm"));
        }
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            dirs.push(PathBuf::from(&local).join("Volta/bin"));
            dirs.push(PathBuf::from(&local).join("fnm_multishells"));
        }
        if let Ok(pf) = std::env::var("ProgramFiles") {
            dirs.push(PathBuf::from(pf).join("nodejs"));
        }
        dirs.push(home.join("AppData/Roaming/npm"));
        dirs.push(home.join(".volta/bin"));
    }
    dirs
}

/// 找 Pi：MEOWSE_PI > 設定 piPath > PATH（Windows 依 PATHEXT）> 常見安裝路徑。
/// 明確路徑若是裸名稱（無路徑分隔）也走 PATH 解析；無副檔名自動補 PATHEXT。
pub fn find_pi(config_path: &str) -> PiInfo {
    find_pi_mode(config_path, true)
}

/// v0.8：不阻塞啟動版——version 只讀快取，miss 時背景查詢填快取，
/// version 欄位先回空字串（UI/doctor 下次讀取即有值）。
/// app 啟動路徑改用此函式（見回報清單）；doctor 仍用 find_pi 取真值。
pub fn find_pi_fast(config_path: &str) -> PiInfo {
    find_pi_mode(config_path, false)
}

fn find_pi_mode(config_path: &str, wait_version: bool) -> PiInfo {
    let windows = cfg!(windows);
    let pathext = parse_pathext(std::env::var("PATHEXT").ok().as_deref());
    let names = candidate_names(windows, &pathext);
    let path_dirs: Vec<PathBuf> = std::env::var("PATH")
        .map(|v| std::env::split_paths(&v).collect()).unwrap_or_default();
    let tried = std::cell::Cell::new(0usize);

    let check = |cand: &Path, via: &str| -> Option<PiInfo> {
        tried.set(tried.get() + 1);
        if is_executable(cand) {
            Some(PiInfo {
                found: true,
                path: cand.display().to_string(),
                version: if wait_version {
                    pi_version(cand)
                } else {
                    match cached_pi_version(cand) {
                        Some(v) => v,
                        None => {
                            refresh_pi_version_async(cand.to_path_buf());
                            String::new()
                        }
                    }
                },
                error: String::new(),
                hint: String::new(),
                kind: pi_kind(cand).into(),
                via: via.into(),
                spawn_preview: spawn_preview(cand),
            })
        } else { None }
    };

    // 1) 明確指定（MEOWSE_PI / piPath）
    let explicit: Vec<(String, &str)> = [
        (std::env::var("MEOWSE_PI").unwrap_or_default(), "MEOWSE_PI"),
        (config_path.to_string(), "piPath"),
    ].into_iter().filter(|(v, _)| !v.trim().is_empty()).collect();
    for (raw, via) in &explicit {
        let raw = raw.trim();
        let has_sep = raw.contains('/') || raw.contains('\\');
        if has_sep {
            for cand in expand_explicit(raw, windows, &pathext) {
                if let Some(info) = check(&cand, via) { return info; }
            }
        } else {
            // 裸名稱：先以該名稱為基底在 PATH 找（補 PATHEXT），再找 pi 本名
            let base_names: Vec<String> = if windows && !raw.contains('.') {
                pathext.iter().map(|e| format!("{}{}", raw, e)).collect()
            } else { vec![raw.to_string()] };
            if let Some(found) = resolve_in_dirs(&path_dirs, &base_names, |p| is_executable(p)) {
                if let Some(info) = check(&found, via) { return info; }
            }
            tried.set(tried.get() + path_dirs.len() * base_names.len());
        }
    }
    // 2) PATH
    if let Some(found) = resolve_in_dirs(&path_dirs, &names, |p| is_executable(p)) {
        if let Some(info) = check(&found, "PATH") { return info; }
    }
    tried.set(tried.get() + path_dirs.len() * names.len());
    // 3) 常見路徑
    let common = common_dirs();
    if let Some(found) = resolve_in_dirs(&common, &names, |p| is_executable(p)) {
        if let Some(info) = check(&found, "common-dir") { return info; }
    }
    tried.set(tried.get() + common.len() * names.len());

    PiInfo {
        found: false,
        path: String::new(),
        version: String::new(),
        error: format!("找不到 Pi Coding Agent 執行檔（已查 PATH 與常見路徑共 {} 個位置，PATHEXT={}）",
            tried.get(), pathext.join(";")),
        hint: "修法：1) 安裝 Pi（npm install -g @earendil-works/pi-coding-agent）並確認 `pi --version` 可執行（Windows 會是 pi.cmd，Meowse 會自動以 cmd /C 包裝 spawn）；2) 或在設定頁填 piPath 完整路徑（可省略 .cmd 副檔名）；3) 或設定環境變數 MEOWSE_PI。公司環境若 Pi 在非 PATH 目錄，請用第 2 或 3 種。".into(),
        kind: String::new(),
        via: String::new(),
        spawn_preview: String::new(),
    }
}

/// v0.8 version 快取：key=路徑，值含 (mtime_ms, size) 驗證，
/// pi 升級後自動失效。避免每次啟動同步 spawn `pi --version`。
fn version_cache() -> &'static Mutex<HashMap<PathBuf, (i64, u64, String)>> {
    static CACHE: std::sync::OnceLock<Mutex<HashMap<PathBuf, (i64, u64, String)>>> =
        std::sync::OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn file_sig(path: &Path) -> (i64, u64) {
    let m = std::fs::metadata(path).ok();
    (
        m.as_ref()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0),
        m.map(|m| m.len()).unwrap_or(0),
    )
}

pub fn cached_pi_version(path: &Path) -> Option<String> {
    let sig = file_sig(path);
    let cache = version_cache().lock().unwrap_or_else(|e| e.into_inner());
    cache
        .get(path)
        .filter(|(mtime, size, _)| *mtime == sig.0 && *size == sig.1)
        .map(|(_, _, v)| v.clone())
}

pub fn refresh_pi_version_async(path: PathBuf) {
    std::thread::spawn(move || {
        let _ = pi_version(&path);
    });
}

/// 執行 `pi --version`：3 秒逾時（逾時 kill+wait 回收，不留 zombie）、
/// 結果進快取。舊版 output() 無逾時，pi 卡住會拖死啟動。
pub fn pi_version(path: &Path) -> String {
    if let Some(v) = cached_pi_version(path) {
        return v;
    }
    let version = run_version(path);
    let sig = file_sig(path);
    version_cache()
        .lock()
        .unwrap()
        .insert(path.to_path_buf(), (sig.0, sig.1, version.clone()));
    version
}

fn run_version(path: &Path) -> String {
    let mut cmd = pi_command(&path.display().to_string(), &["--version"]);
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return format!("（--version 執行失敗：{}）", e),
    };
    let mut stdout = child.stdout.take();
    let mut stderr = child.stderr.take();
    let out_thread = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut so) = stdout.take() {
            let _ = so.read_to_end(&mut buf);
        }
        buf
    });
    let err_thread = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut se) = stderr.take() {
            let _ = se.read_to_end(&mut buf);
        }
        buf
    });
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break Some(st),
            Ok(None) => {
                if std::time::Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait(); // 回收，不留 zombie
                    break None;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(_) => break None,
        }
    };
    if status.is_none() {
        return "（--version 逾時 3 秒，已終止）".to_string();
    }
    let out = out_thread.join().unwrap_or_default();
    let err = err_thread.join().unwrap_or_default();
    let s = String::from_utf8_lossy(&out).trim().to_string();
    if s.is_empty() {
        String::from_utf8_lossy(&err).trim().lines().next().unwrap_or("").to_string()
    } else {
        s.lines().next().unwrap_or("").to_string()
    }
}

/// JSONL framing：只以 LF(\n) 切分，U+2028/U+2029 是 JSON 字串內合法字元，不可切。
/// 回傳 (完整紀錄, 剩餘未完成部分)
pub fn split_records(buf: &str) -> (Vec<String>, String) {
let mut records = Vec::new();
let mut rest = buf;
while let Some(idx) = rest.find('\n') {
let mut line = &rest[..idx];
if line.ends_with('\r') {
line = &line[..line.len() - 1];
}
if!line.trim().is_empty() {
records.push(line.to_string());
}
rest = &rest[idx + 1..];
}
(records, rest.to_string())
}

pub type EventCb = Arc<dyn Fn(Value) + Send + Sync>;
pub type HelpWaiters = Arc<Mutex<HashMap<String, Sender<Value>>>>;

enum Backend {
Pi {
stdin: Mutex<ChildStdin>,
pending: Arc<Mutex<HashMap<String, Sender<Value>>>>,
/// Option：kill 時取出所有權 wait 回收，避免 zombie（v0.8）。
/// Arc 與 reader 執行緒共享：Pi 自行結束時 reader EOF 後 wait 回收。
child: Arc<Mutex<Option<Child>>>,
},
Demo {
waiters: HelpWaiters,
cb: EventCb,
},
}

pub struct Session {
backend: Backend,
pub is_demo: bool,
/// v0.8 生命週期：最後活動（prompt/事件）、目前模型（set_model 跳過）、存活旗標
last_activity_ms: Arc<AtomicI64>,
last_model: Mutex<Option<(String, String)>>,
model_skips: AtomicU64,
alive: Arc<AtomicBool>,
/// v0.15：agent 執行中（agent_start..agent_end），LRU/閒置回收不淘汰
busy: Arc<AtomicBool>,
}

impl Session {
/// 啟動真 Pi RPC session
pub fn spawn_pi(
pi_path: &str,
home: &Path,
system_prompt: &str,
cb: EventCb,
) -> Result<Session, String> {
Self::spawn_pi_env(pi_path, home, system_prompt, cb, &[])
}

/// spawn_pi + 額外環境變數（Meowse MCP extension 用 MEOWSE_API/TOKEN/CHAT_ID）
pub fn spawn_pi_env(
pi_path: &str,
home: &Path,
system_prompt: &str,
cb: EventCb,
envs: &[(String, String)],
) -> Result<Session, String> {
let _ = std::fs::create_dir_all(home.join("workspace"));
let _ = std::fs::create_dir_all(home.join("pi-sessions"));
let session_dir = home.join("pi-sessions");
let session_dir_s = session_dir.display().to_string();
let mut cmd = pi_command(pi_path, &["--mode", "rpc", "--append-system-prompt", system_prompt, "--session-dir", &session_dir_s]);
cmd.current_dir(home.join("workspace"))
.stdin(Stdio::piped())
.stdout(Stdio::piped())
.stderr(Stdio::piped());
for (k, v) in envs {
cmd.env(k, v);
}
crate::v15::configure_child_tree_with_flags(&mut cmd, crate::v15::TreeMode::ProcessGroup, util::CREATE_NO_WINDOW);
let mut child = cmd
.spawn()
.map_err(|e| format!("啟動 Pi 失敗（{}）：{}", pi_path, e))?;
let stdin = child.stdin.take().ok_or("無法取得 Pi stdin")?;
let stdout = child.stdout.take().ok_or("無法取得 Pi stdout")?;
if let Some(mut stderr) = child.stderr.take() {
std::thread::spawn(move || {
let mut s = String::new();
let _ = stderr.by_ref().take(64 * 1024).read_to_string(&mut s);
// v0.21.2 soak：持續 drain 丟棄，pipe 不塞滿假死 Pi
let mut sink = [0u8; 8192];
loop {
    match stderr.read(&mut sink) { Ok(0) | Err(_) => break, Ok(_) => {} }
}
if!s.trim().is_empty() {
eprintln!("[pi stderr] {}", s.trim().chars().take(2000).collect::<String>());
}
});
}
let child = Arc::new(Mutex::new(Some(child)));
let child_for_reader = child.clone();
let pending: Arc<Mutex<HashMap<String, Sender<Value>>>> =
Arc::new(Mutex::new(HashMap::new()));
let pending2 = pending.clone();
let last_activity_ms = Arc::new(AtomicI64::new(util::now_ms()));
let activity2 = last_activity_ms.clone();
let alive = Arc::new(AtomicBool::new(true));
let alive2 = alive.clone();
let busy = Arc::new(AtomicBool::new(false));
let busy2 = busy.clone();
std::thread::spawn(move || {
let mut reader = BufReader::new(stdout);
loop {
let mut raw: Vec<u8> = Vec::new();
match reader.by_ref().take(16 * 1024 * 1024).read_until(b'\n', &mut raw) {
Ok(0) => break, // EOF
Ok(_) => {}
Err(_) => break,
}
// 只以 LF 切分（read_until 已保證）；U+2028 不會被切開
let line = String::from_utf8_lossy(&raw);
let line = line.trim_end_matches(['\n', '\r']);
if line.trim().is_empty() {
continue;
}
let v: Value = match serde_json::from_str(line) {
Ok(v) => v,
Err(_) => continue,
};
if v.get("type").and_then(|t| t.as_str()) == Some("response") {
if let Some(id) = v.get("id").and_then(|i| i.as_str()) {
if let Some(tx) = pending2.lock().unwrap_or_else(|e| e.into_inner()).remove(id) {
let _ = tx.send(v);
continue;
}
}
}
activity2.store(util::now_ms(), Ordering::SeqCst);
match v.get("type").and_then(|t| t.as_str()) {
Some("agent_start") => busy2.store(true, Ordering::SeqCst),
Some("agent_end") => busy2.store(false, Ordering::SeqCst),
_ => {}
}
cb(v);
}
// EOF：排空 pending，等待中的 request 立刻得到錯誤而非等逾時
alive2.store(false, Ordering::SeqCst);
busy2.store(false, Ordering::SeqCst);
{
let mut waiters = pending2.lock().unwrap_or_else(|e| e.into_inner());
for (_, tx) in waiters.drain() {
let _ = tx.send(json!({"type":"response","success":false,"error":"Pi session 已結束"}));
}
}
cb(json!({"type":"_session_closed"}));
// Pi 自行結束（或 stdin 關閉後退出）：wait 回收，不留 zombie。
// kill() 路徑已先取出 child，這裡拿到 None 不重複 wait。
if let Some(mut c) = child_for_reader.lock().unwrap_or_else(|e| e.into_inner()).take() {
let _ = c.wait();
}
});
Ok(Session {
backend: Backend::Pi {
stdin: Mutex::new(stdin),
pending,
child,
},
is_demo: false,
last_activity_ms,
last_model: Mutex::new(None),
model_skips: AtomicU64::new(0),
alive,
busy,
})
}

pub fn spawn_demo(cb: EventCb, waiters: HelpWaiters) -> Session {
Session {
backend: Backend::Demo { waiters, cb},
is_demo: true,
last_activity_ms: Arc::new(AtomicI64::new(util::now_ms())),
last_model: Mutex::new(None),
model_skips: AtomicU64::new(0),
alive: Arc::new(AtomicBool::new(true)),
busy: Arc::new(AtomicBool::new(false)),
}
}

/// v0.8：最後活動時間（epoch ms），LRU/閒置回收判斷用
pub fn last_activity_ms(&self) -> i64 {
self.last_activity_ms.load(Ordering::SeqCst)
}
pub fn is_busy(&self) -> bool { self.busy.load(Ordering::SeqCst) }
pub fn set_busy(&self, b: bool) { self.busy.store(b, Ordering::SeqCst); }
pub fn idle_ms(&self, now_ms: i64) -> i64 {
now_ms - self.last_activity_ms()
}
fn touch(&self) {
self.last_activity_ms.store(util::now_ms(), Ordering::SeqCst);
}
/// 程序是否仍存活（demo 恆 true；kill 後或 Pi 自行結束為 false）
pub fn is_alive(&self) -> bool {
if self.is_demo {
return self.alive.load(Ordering::SeqCst);
}
if !self.alive.load(Ordering::SeqCst) {
return false;
}
if let Backend::Pi { child, .. } = &self.backend {
let mut guard = child.lock().unwrap_or_else(|e| e.into_inner());
match guard.as_mut() {
Some(c) => match c.try_wait() {
Ok(Some(_)) => {
self.alive.store(false, Ordering::SeqCst);
false
}
Ok(None) => true,
Err(_) => false,
},
None => false,
}
} else {
false
}
}
pub fn child_pid(&self) -> Option<u32> {
if let Backend::Pi { child, .. } = &self.backend {
child.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|c| c.id())
} else {
None
}
}
/// set_model 同模型跳過次數（診斷/測試用）
pub fn model_skips(&self) -> u64 {
self.model_skips.load(Ordering::SeqCst)
}

fn write_line(&self, v: &Value) -> Result<(), String> {
match &self.backend {
Backend::Pi { stdin,..} => {
let mut w = stdin.lock().unwrap_or_else(|e| e.into_inner());
writeln!(w, "{}", v.to_string()).map_err(|e| format!("寫入 Pi stdin 失敗：{}", e))?;
w.flush().map_err(|e| e.to_string())
}
Backend::Demo {..} => Ok(()),
}
}

/// 送指令並等 response（demo 直接回成功）
pub fn request(&self, mut cmd: Value, timeout: Duration) -> Result<Value, String> {
self.touch();
match &self.backend {
Backend::Demo {..} => Ok(json!({"type":"response","success":true,"data":{}})),
Backend::Pi { pending,..} => {
let id = util::new_id("req");
cmd["id"] = json!(id);
let (tx, rx) = channel();
pending.lock().unwrap_or_else(|e| e.into_inner()).insert(id.clone(), tx);
self.write_line(&cmd)?;
match rx.recv_timeout(timeout) {
Ok(v) => Ok(v),
Err(_) => {
pending.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
Err(format!(
"Pi 指令 {} 逾時（{} 秒無回應）",
cmd.get("type").and_then(|t| t.as_str()).unwrap_or("?"),
timeout.as_secs()
))
}
}
}
}
}

pub fn fire(&self, cmd: Value) -> Result<(), String> {
self.touch();
self.write_line(&cmd)
}

pub fn prompt(&self, text: &str, images: &[Value], behavior: &str) -> Result<(), String> {
self.touch();
self.busy.store(true, Ordering::SeqCst);
match &self.backend {
Backend::Pi {..} => {
let mut cmd = json!({"type":"prompt","message":text});
if!images.is_empty() {
cmd["images"] = json!(images);
}
if behavior == "steer" || behavior == "followUp" {
cmd["streamingBehavior"] = json!(behavior);
}
let resp = self.request(cmd, Duration::from_secs(30))?;
if resp.get("success").and_then(|s| s.as_bool()) == Some(false) {
return Err(resp
.get("error")
.and_then(|e| e.as_str())
.unwrap_or("Pi 拒絕 prompt")
.to_string());
}
Ok(())
}
Backend::Demo { cb, waiters} => {
let cb = cb.clone();
let waiters = waiters.clone();
let text = text.to_string();
let busy = self.busy.clone();
std::thread::spawn(move || { demo_run(&cb, &waiters, &text); busy.store(false, Ordering::SeqCst); });
Ok(())
}
}
}

pub fn steer(&self, text: &str) -> Result<(), String> {
self.fire(json!({"type":"steer","message":text}))
}
pub fn follow_up(&self, text: &str) -> Result<(), String> {
self.fire(json!({"type":"follow_up","message":text}))
}
pub fn abort(&self) -> Result<(), String> {
self.busy.store(false, Ordering::SeqCst);
self.fire(json!({"type":"abort"}))
}
pub fn set_model(&self, provider: &str, model_id: &str) -> Result<Value, String> {
// v0.8：同模型跳過 RPC（每則訊息少一次往返）；失敗時清除記錄下次重送
{
let last = self.last_model.lock().unwrap_or_else(|e| e.into_inner());
if last.as_ref().map(|(p, m)| p == provider && m == model_id).unwrap_or(false) {
self.model_skips.fetch_add(1, Ordering::SeqCst);
return Ok(json!({"type":"response","success":true,"skipped":true,
"data":{"provider":provider,"modelId":model_id}}));
}
}
let resp = self.request(
json!({"type":"set_model","provider":provider,"modelId":model_id}),
Duration::from_secs(15),
);
match &resp {
Ok(v) if v.get("success").and_then(|s| s.as_bool()) != Some(false) => {
*self.last_model.lock().unwrap_or_else(|e| e.into_inner()) = Some((provider.to_string(), model_id.to_string()));
}
_ => {
*self.last_model.lock().unwrap_or_else(|e| e.into_inner()) = None;
}
}
resp
}
pub fn set_thinking(&self, level: &str) -> Result<(), String> {
self.fire(json!({"type":"set_thinking_level","level":level}))
}
pub fn compact(&self) -> Result<Value, String> {
self.request(json!({"type":"compact"}), Duration::from_secs(120))
}
pub fn get_session_stats(&self) -> Result<Value, String> {
self.request(json!({"type":"get_session_stats"}), Duration::from_secs(15))
}
pub fn help_response(&self, resp: Value) -> Result<(), String> {
self.write_line(&resp)
}
/// v0.8：kill 後 wait 回收（舊版只 kill 留 zombie，排程/子代理長期累積）。
/// wait 交給背景 reaper 執行緒：呼叫端不阻塞——stop 路徑必須先標記
/// stopped 再讓完成路徑看到，同步 wait 會讓完成路徑搶先覆寫狀態。
/// 程序最終仍被回收（reaper 阻塞 wait）。可重複呼叫（冪等）。
pub fn kill(&self) {
self.alive.store(false, Ordering::SeqCst);
if let Backend::Pi { child, .. } = &self.backend {
let taken = child.lock().unwrap_or_else(|e| e.into_inner()).take();
if let Some(mut c) = taken {
std::thread::spawn(move || {
let _ = crate::v15::kill_tree(&mut c);
});
}
}
}
}

// 注意：刻意不實作 Drop kill——app 的 _session_closed 以 chat_id 移除
// sessions map，舊 session 的 EOF 可能晚於新 session 入 map，移除的其實
// 是新 session；若 Drop 再 kill 會殺掉正在跑的新 session（v07 重放測試
// 實測）。回收靠：顯式 kill()（stop/refresh/oneshot/probe 都有呼叫）
// + reader EOF wait（stdin 關閉後 Pi 退出即回收）。

/// v0.8 session LRU + 閒置回收池：上限與閒置門檻可設定，
/// insert/get 更新使用時間，淘汰時真 kill（wait 回收）。
/// app.rs 目前自管 HashMap，改用此池即得回收（見回報清單）。
pub struct SessionPool {
/// id -> (session, last_used_ms, 使用序號)；LRU 以序號判（ms 粒度會同分）
map: HashMap<String, (Arc<Session>, i64, u64)>,
max_sessions: usize,
idle_limit_ms: i64,
seq: u64,
}

impl SessionPool {
pub fn new(max_sessions: usize, idle_limit_ms: i64) -> SessionPool {
SessionPool {
map: HashMap::new(),
max_sessions: max_sessions.max(1),
idle_limit_ms,
seq: 0,
}
}
/// 預設：最多 8 個常駐 session、閒置 30 分鐘回收
pub fn default_limits() -> SessionPool {
SessionPool::new(8, 30 * 60 * 1000)
}
pub fn len(&self) -> usize {
self.map.len()
}
pub fn is_empty(&self) -> bool {
self.map.is_empty()
}
pub fn contains(&self, id: &str) -> bool {
self.map.contains_key(id)
}
pub fn get(&mut self, id: &str) -> Option<Arc<Session>> {
let now = util::now_ms();
self.seq += 1;
let seq = self.seq;
match self.map.get_mut(id) {
Some((session, last_used, used_seq)) => {
if !session.is_alive() {
let dead = self.map.remove(id).map(|(s, _, _)| s);
if let Some(s) = dead {
s.kill();
}
return None;
}
*last_used = now;
*used_seq = seq;
Some(session.clone())
}
None => None,
}
}
/// 放入 session；回傳被淘汰（已 kill）的 id 清單。
/// 先回收閒置逾時，再依 LRU 淘汰至上限（不淘汰剛放入的）。
pub fn insert(&mut self, id: String, session: Arc<Session>) -> Vec<String> {
let now = util::now_ms();
self.seq += 1;
let seq = self.seq;
if let Some((old, _, _)) = self.map.insert(id.clone(), (session, now, seq)) {
old.kill();
}
let mut evicted = self.reap_idle_except(now, Some(&id));
while self.map.len() > self.max_sessions {
let lru = self
.map
.iter()
.filter(|(k, (s, _, _))| *k != &id && !s.is_busy())
.min_by_key(|(_, (_, _, used_seq))| *used_seq)
.map(|(k, _)| k.clone());
match lru {
Some(victim) => {
if let Some((s, _, _)) = self.map.remove(&victim) {
s.kill();
evicted.push(victim);
}
}
None => break,
}
}
evicted
}
pub fn remove(&mut self, id: &str) -> Option<Arc<Session>> {
self.map.remove(id).map(|(s, _, _)| s)
}
/// 回收閒置逾時或已死亡的 session；回傳被回收 id（已 kill）
pub fn reap_idle(&mut self, now_ms: i64) -> Vec<String> {
self.reap_idle_except(now_ms, None)
}
fn reap_idle_except(&mut self, now_ms: i64, except: Option<&str>) -> Vec<String> {
let victims: Vec<String> = self
.map
.iter()
.filter(|(k, (s, last_used, _))| {
Some(k.as_str()) != except
&& !s.is_busy()
&& (now_ms - *last_used > self.idle_limit_ms
|| s.idle_ms(now_ms) > self.idle_limit_ms
|| !s.is_alive())
})
.map(|(k, _)| k.clone())
.collect();
for v in &victims {
if let Some((s, _, _)) = self.map.remove(v) {
s.kill();
}
}
victims
}
}

/// DEMO echo agent：明確標示非真 agent，模擬串流/步驟/核准卡讓 UI 可體驗
fn demo_run(cb: &EventCb, waiters: &HelpWaiters, text: &str) {
let emit = |v: Value| cb(v);
emit(json!({"type":"agent_start"}));
emit(json!({"type":"turn_start"}));
emit(json!({"type":"message_start","message":{"role":"assistant","content":[]}}));
emit(json!({"type":"tool_execution_start","toolCallId":"demo-1","toolName":"read","args":{"path":"MEMORY.md"}}));
std::thread::sleep(Duration::from_millis(150));
emit(json!({"type":"tool_execution_end","toolCallId":"demo-1","toolName":"read",
"result":{"content":[{"type":"text","text":"(demo) 已讀取記憶"}]},"isError":false}));

let mut reply = format!(
"[DEMO 模式] 這是 echo agent，不是真 Pi。\n\n你說：「{}」\n\n接上真 Pi 後，我會用 Opus 5.5（deep）/ Sonnet 5.5（fast）回答並操作檔案。修法見上方橫幅。",
text.chars().take(300).collect::<String>()
);
let demo_ps = text.to_lowercase().contains("powershell") || text.contains("Remove-Item");
if text.contains("危險") || text.to_lowercase().contains("danger") || demo_ps {
let demo_cmd = if demo_ps { "Remove-Item -Recurse -Force C:\\demo" } else { "rm -rf /tmp/demo" };
emit(json!({"type":"tool_execution_start","toolCallId":"demo-2","toolName":"bash","args":{"command":demo_cmd}}));
let help_id = util::new_id("help");
let (tx, rx) = channel::<Value>();
waiters.lock().unwrap_or_else(|e| e.into_inner()).insert(help_id.clone(), tx);
emit(json!({"type":"extension_ui_request","id":help_id,"method":"confirm",
"title":"核准危險指令？","message":format!("bash: {}（DEMO 模擬核准卡）", demo_cmd)}));
let confirmed = rx
.recv_timeout(Duration::from_secs(300))
.ok()
.and_then(|v| v.get("confirmed").and_then(|c| c.as_bool()))
.unwrap_or(false);
waiters.lock().unwrap_or_else(|e| e.into_inner()).remove(&help_id);
emit(json!({"type":"tool_execution_end","toolCallId":"demo-2","toolName":"bash",
"result":{"content":[{"type":"text","text": if confirmed {"(demo) 已核准，模擬執行完成"} else {"(demo) 已阻擋，未執行"}}]},
"isError":!confirmed}));
reply.push_str(if confirmed {
"\n\n危險指令已核准（DEMO 模擬，未真的執行）。"
} else {
"\n\n危險指令已被你阻擋，未執行。"
});
}
// 串流輸出
let mut acc = String::new();
for chunk in reply.chars().collect::<Vec<_>>().chunks(12) {
let s: String = chunk.iter().collect();
acc.push_str(&s);
emit(json!({"type":"message_update","assistantMessageEvent":{"type":"text_delta","contentIndex":0,"delta":s}}));
std::thread::sleep(Duration::from_millis(20));
}
let est_tokens = (text.chars().count() + acc.chars().count()) as i64 / 2 + 10;
emit(json!({"type":"message_end","message":{"role":"assistant",
"content":[{"type":"text","text":acc}],
"usage":{"input":est_tokens/2,"output":est_tokens/2,"cacheRead":0,"cacheWrite":0,"totalTokens":est_tokens},
"stopReason":"stop"}}));
emit(json!({"type":"turn_end","message":{},"toolResults":[]}));
emit(json!({"type":"agent_end","messages":[],"willRetry":false}));
emit(json!({"type":"agent_settled"}));
}

/// 探測可用模型：短暫啟動 Pi RPC 問 get_available_models
pub fn probe_models(pi_path: &str, home: &Path) -> Result<Vec<Value>, String> {
let cb: EventCb = Arc::new(|_| {});
let session = Session::spawn_pi(pi_path, home, "", cb)?;
let resp = session.request(json!({"type":"get_available_models"}), Duration::from_secs(20));
session.kill();
let resp = resp?;
if resp.get("success").and_then(|s| s.as_bool()) == Some(false) {
return Err(resp
.get("error")
.and_then(|e| e.as_str())
.unwrap_or("get_available_models 失敗")
.to_string());
}
Ok(resp
.get("data")
.and_then(|d| d.get("models"))
.and_then(|m| m.as_array())
.cloned()
.unwrap_or_default())
}

#[cfg(test)]
mod tests {
use super::*;

#[test]
fn framing_u2028_not_split() {
// U+2028 在 JSON 字串內合法，不可被當換行切開
let buf = "{\"type\":\"message_update\",\"delta\":\"a\u{2028}b\"}\n{\"type\":\"agent_end\"}\n{\"partial\"";
let (records, rest) = split_records(buf);
assert_eq!(records.len(), 2);
assert!(records[0].contains('\u{2028}'));
let v: Value = serde_json::from_str(&records[0]).unwrap();
assert_eq!(v["delta"], "a\u{2028}b");
assert_eq!(rest, "{\"partial\"");
// CRLF 容忍
let (records, _) = split_records("{\"a\":1}\r\n");
assert_eq!(records[0], "{\"a\":1}");
}

#[test]
fn pathext_parse_and_candidates() {
assert_eq!(parse_pathext(Some(".COM;.EXE;.BAT;.CMD;.VBS")), vec![".com", ".exe", ".bat", ".cmd"]);
assert_eq!(parse_pathext(None), vec![".com", ".exe", ".bat", ".cmd"]);
assert_eq!(parse_pathext(Some("")), vec![".com", ".exe", ".bat", ".cmd"]);
// PATHEXT 順序決定優先序：.CMD 在 .EXE 前就先找 pi.cmd
let exts = parse_pathext(Some(".CMD;.EXE"));
assert_eq!(candidate_names(true, &exts), vec!["pi.cmd", "pi.exe", "pi"]);
assert_eq!(candidate_names(false, &exts), vec!["pi"]);
}

#[test]
fn explicit_expand_and_resolve() {
let exts = parse_pathext(Some(".EXE;.CMD;.BAT"));
let v = expand_explicit(r"C:\Users\u\AppData\Roaming\npm\pi", true, &exts);
assert_eq!(v[1].display().to_string(), r"C:\Users\u\AppData\Roaming\npm\pi.cmd");
assert_eq!(expand_explicit("/home/u/.local/bin/pi", false, &exts).len(), 1);
assert_eq!(expand_explicit(r"C:\npm\pi.cmd", true, &exts).len(), 1);
// dir 優先於副檔名：第一個 dir 的 pi.bat 勝過第二個 dir 的 pi.exe
let dirs = vec![PathBuf::from("/a"), PathBuf::from("/b")];
let names = candidate_names(true, &exts);
let found = resolve_in_dirs(&dirs, &names, |p| {
p == Path::new("/a/pi.bat") || p == Path::new("/b/pi.exe")
});
assert_eq!(found.unwrap(), PathBuf::from("/a/pi.bat"));
assert!(resolve_in_dirs(&dirs, &names, |_| false).is_none());
}

#[test]
fn cmd_quoting() {
assert_eq!(quote_cmd_arg("plain"), "\"plain\"");
assert_eq!(quote_cmd_arg(r"C:\Program Files\pi.cmd"), "\"C:\\Program Files\\pi.cmd\"");
assert_eq!(quote_cmd_arg("a & b | c"), "\"a & b | c\"");
assert_eq!(quote_cmd_arg("say \"hi\""), "\"say \\\"hi\\\"\"");
assert_eq!(quote_cmd_arg(""), "\"\"");
assert_eq!(
build_cmd_c_line(r"C:\npm\pi.cmd", &["--mode", "rpc"]),
"/D /S /C \"\"C:\\npm\\pi.cmd\" \"--mode\" \"rpc\"\""
);
assert_eq!(pi_kind(Path::new("pi.CMD")), "cmd");
assert!(is_batch(Path::new("pi.bat")));
assert!(!is_batch(Path::new("pi.exe")));
assert!(spawn_preview(Path::new(r"C:\npm\pi.cmd")).starts_with("cmd.exe /D /S /C"));
}
}
