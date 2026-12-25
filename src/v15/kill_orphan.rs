// Phase3 拆分：自 src/v15.rs 機械搬移，行為不變。
#[allow(unused_imports)]
use super::*;


// ============================================================ 程序樹：整樹回收

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KillTreeOutcome {
    pub(crate) exit_code: Option<i32>,
    /// 在寬限內自行退出（SIGTERM / taskkill 非強制階段就結束）。
    pub(crate) graceful: bool,
    /// 用上了 SIGKILL / TerminateJobObject / taskkill /F。
    pub(crate) forced: bool,
    /// 呼叫時 leader 已退出（仍會回收 group 內的孤兒）。
    pub(crate) already_exited: bool,
    /// 結束時 group 已無活著的成員（Windows taskkill 路徑以 leader
    /// 退出為準，無法逐一驗證孫程序；Job Object 路徑為保證）。
    pub group_gone: bool,
}


#[cfg(unix)]
pub(super) fn signal_group(pgid: u32, sig: i32) -> io::Result<bool> {
    if pgid <= 1 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "refusing to signal process group <= 1",
        ));
    }
    let r = unsafe { unix_ffi::kill(-(pgid as i32), sig) };
    if r == 0 {
        return Ok(true);
    }
    let e = io::Error::last_os_error();
    if e.raw_os_error() == Some(unix_ffi::ESRCH) {
        Ok(false)
    } else {
        Err(e)
    }
}


#[cfg(unix)]
fn signal_pid(pid: u32, sig: i32) -> io::Result<bool> {
    if pid <= 1 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "refusing to signal pid <= 1",
        ));
    }
    let r = unsafe { unix_ffi::kill(pid as i32, sig) };
    if r == 0 {
        return Ok(true);
    }
    let e = io::Error::last_os_error();
    if e.raw_os_error() == Some(unix_ffi::ESRCH) {
        Ok(false)
    } else {
        Err(e)
    }
}


#[cfg(windows)]
pub(super) fn wait_child_timeout(child: &mut Child, timeout: Duration) -> Option<ExitStatus> {
    let deadline = std::time::Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Some(status),
            Ok(None) => {
                if std::time::Instant::now() >= deadline {
                    return None;
                }
                effects::pause(Duration::from_millis(10));
            }
            Err(_) => return None,
        }
    }
}


#[cfg(windows)]
pub(super) fn run_taskkill(pid: u32, force: bool) -> io::Result<()> {
    let mut cmd = effects::command("taskkill");
    // B7 非互動子程序不閃黑窗（內聯避免 v15->util 新模組邊）
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    cmd.args(["/PID", &pid.to_string(), "/T"]);
    if force {
        cmd.arg("/F");
    }
    cmd.stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    let status = effects::command_status(&mut cmd)?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::Other,
            format!("taskkill exited with {}", status),
        ))
    }
}


/// 整樹回收（預設寬限 3 秒）。見 `kill_tree_with_grace`。
pub fn kill_tree(child: &mut Child) -> io::Result<KillTreeOutcome> {
    kill_tree_with_grace(child, DEFAULT_KILL_GRACE)
}


/// 整樹回收：先優雅（Unix SIGTERM 整個 group / Windows taskkill /T），
/// 寬限內沒結束再強制（SIGKILL group / taskkill /T /F），最後 wait
/// 回收 leader 避免 zombie。leader 已退出時仍會清 group 內的孤兒。
///
/// Unix 前提：spawn 前呼叫過 `configure_child_tree`（pgid == pid）。
/// 若子程序不是 group leader，退化為只殺 leader 本身（不誤殺別人
/// 的 group），孫程序可能留存——接線時請用 `attach_child_tree`
/// 或 `spawn_in_tree` 讓錯誤當場現形。
/// grace = 0 表示跳過優雅階段直接強制。
pub fn kill_tree_with_grace(child: &mut Child, grace: Duration) -> io::Result<KillTreeOutcome> {
    let pid = child.id();
    #[cfg(unix)]
    {
        return kill_tree_unix(child, pid, grace);
    }
    #[cfg(windows)]
    {
        return kill_tree_windows(child, pid, grace);
    }
    #[allow(unreachable_code)]
    {
        let _ = (pid, grace);
        Err(io::Error::new(io::ErrorKind::Unsupported, "unsupported platform"))
    }
}


/// Unix 整樹回收階段（Phase6.5 自 kill_tree_with_grace 抽出，
/// 本體逐字搬移）。
#[cfg(unix)]
fn kill_tree_unix(
    child: &mut Child,
    pid: u32,
    grace: Duration,
) -> io::Result<KillTreeOutcome> {
    let already_status = child.try_wait().ok().flatten();
    let already_exited = already_status.is_some();
    // leader 活著時查實際 pgid；已退出時 pgid 只可能是 pid 本身
    // （configure 保證），group 內的孤兒靠這個回收。
    let pgid = if already_exited {
        pid
    } else {
        let g = unsafe { unix_ffi::getpgid(pid as i32) };
        if g > 0 {
            g as u32
        } else {
            pid
        }
    };
    let is_leader_group = pgid == pid;
    let send = |sig: i32| -> io::Result<bool> {
        if is_leader_group {
            signal_group(pgid, sig)
        } else if already_exited {
            Ok(false)
        } else {
            signal_pid(pid, sig)
        }
    };
    let tree_gone = |child: &mut Child| -> bool {
        let leader_done = matches!(child.try_wait(), Ok(Some(_)));
        if !is_leader_group {
            return leader_done;
        }
        leader_done && !process_group_alive(pgid)
    };

    if tree_gone(child) {
        return Ok(KillTreeOutcome {
            exit_code: already_status.and_then(|s| s.code()),
            graceful: true,
            forced: false,
            already_exited,
            group_gone: true,
        });
    }
    if grace > Duration::ZERO {
        let _ = send(unix_ffi::SIGTERM);
        let deadline = std::time::Instant::now() + grace;
        while std::time::Instant::now() < deadline {
            if tree_gone(child) {
                let status = child.try_wait().ok().flatten();
                return Ok(KillTreeOutcome {
                    exit_code: status.and_then(|s| s.code()),
                    graceful: true,
                    forced: false,
                    already_exited,
                    group_gone: true,
                });
            }
            effects::pause(Duration::from_millis(10));
        }
    }
    let _ = send(unix_ffi::SIGKILL);
    let status = child.wait().ok();
    // SIGKILL 後 group 成員死亡需要一點時間（且 zombie 要等收養者回收）
    let deadline = std::time::Instant::now() + Duration::from_millis(500);
    while process_group_alive(pgid) && std::time::Instant::now() < deadline {
        effects::pause(Duration::from_millis(10));
    }
    return Ok(KillTreeOutcome {
        exit_code: status.and_then(|s| s.code()),
        graceful: false,
        forced: true,
        already_exited,
        group_gone: !is_leader_group || !process_group_alive(pgid),
    });
}


/// Windows 整樹回收階段（Phase6.5 自 kill_tree_with_grace 抽出，
/// 本體逐字搬移）。
#[cfg(windows)]
fn kill_tree_windows(
    child: &mut Child,
    pid: u32,
    grace: Duration,
) -> io::Result<KillTreeOutcome> {
    if let Ok(Some(status)) = child.try_wait() {
        // leader 已退出：taskkill /T 找不到孤兒（已知限制，見模組文件）
        return Ok(KillTreeOutcome {
            exit_code: status.code(),
            graceful: true,
            forced: false,
            already_exited: true,
            group_gone: true,
        });
    }
    if grace > Duration::ZERO {
        let _ = run_taskkill(pid, false);
        if let Some(status) = wait_child_timeout(child, grace) {
            return Ok(KillTreeOutcome {
                exit_code: status.code(),
                graceful: true,
                forced: false,
                already_exited: false,
                group_gone: true,
            });
        }
    }
    let _ = run_taskkill(pid, true);
    // taskkill 失敗（例如權限）時至少殺 leader 本身
    if matches!(child.try_wait(), Ok(None)) {
        let _ = child.kill();
    }
    let status = child.wait()?;
    return Ok(KillTreeOutcome {
        exit_code: status.code(),
        graceful: false,
        forced: true,
        already_exited: false,
        group_gone: true,
    });
}


// ============================================================ 孤兒清理（pidfile + 啟動識別驗證）

/// 一棵程序樹的持久紀錄：spawn 後寫入 pidfile，正常回收後刪除；
/// 若父程序被殺（supervisor 崩潰/斷電），下次啟動靠它找孤兒。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreeRecord {
    pub pid: u32,
    /// Unix process group id（configure 後 == pid）；Windows 填 pid。
    pub pgid: u32,
    /// leader 的啟動識別（見 ObservedProcess::start_ticks），0 = 拿不到。
    pub start_ticks: u64,
    pub started_ms: i64,
}


impl TreeRecord {
    pub(super) fn to_record_string(&self) -> String {
        format!(
            "pid={}\npgid={}\nstart_ticks={}\nstarted_ms={}\n",
            self.pid, self.pgid, self.start_ticks, self.started_ms
        )
    }

    pub fn parse(content: &str) -> Option<TreeRecord> {
        let kv = parse_kv(content);
        let pid = kv_u64(&kv, "pid");
        if pid == 0 || pid > u32::MAX as u64 {
            return None;
        }
        let pgid = kv_u64(&kv, "pgid");
        Some(TreeRecord {
            pid: pid as u32,
            pgid: if pgid == 0 { pid as u32 } else { pgid as u32 },
            start_ticks: kv_u64(&kv, "start_ticks"),
            started_ms: kv_i64(&kv, "started_ms"),
        })
    }
}


/// 為剛 spawn 的子程序建立紀錄（pgid 讀實際值，不假設 configure 成功）。
pub fn record_tree(child: &Child) -> TreeRecord {
    let pid = child.id();
    let observed = observe_process(pid);
    TreeRecord {
        pid,
        pgid: observed
            .as_ref()
            .map(|o| o.pgid)
            .filter(|g| *g != 0)
            .unwrap_or(pid),
        start_ticks: observed.map(|o| o.start_ticks).unwrap_or(0),
        started_ms: now_ms(),
    }
}


/// 為本程序建立紀錄（服務本體啟動時寫自己的 pidfile，
/// 讓下一個 supervisor 實例能清理上一代留下的 Pi/MCP/Chrome 孤兒）。
#[allow(dead_code)] // Phase3 窄化後顯露：保留供平台/未來呼叫，行為不變
fn record_current_process() -> TreeRecord {
    let pid = effects::process_id();
    let observed = observe_process(pid);
    TreeRecord {
        pid,
        pgid: observed
            .as_ref()
            .map(|o| o.pgid)
            .filter(|g| *g != 0)
            .unwrap_or(pid),
        start_ticks: observed
            .map(|o| o.start_ticks)
            .unwrap_or_else(own_start_ticks),
        started_ms: now_ms(),
    }
}


pub fn write_tree_record(path: &Path, record: &TreeRecord) -> io::Result<()> {
    atomic_write_unique(path, record.to_record_string().as_bytes())
}


/// 讀 pidfile：檔案不存在回 None；存在但內容壞掉回 Err（不靜默當沒事）。
fn read_tree_record(path: &Path) -> io::Result<Option<TreeRecord>> {
    match effects::read_string(path) {
        Ok(content) => TreeRecord::parse(&content)
            .map(Some)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "bad tree record")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}


#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OrphanDecision {
    /// 驗證通過（或 leader 已死但 group 還有人）：整組回收。
    KillTree,
    /// leader 與 group 都已不存在：清掉 pidfile 即可。
    AlreadyGone,
    /// pid 還在但啟動識別不同：pid 已被別的程序重用，絕對不殺。
    PidReused,
    /// pid 是同一個程序，但它已不在紀錄的 group（或不是 leader）：
    /// 樹的形狀已變，不冒險整組殺。
    NotGroupLeader,
    /// 平台拿不到啟動識別，無法證明是同一個程序：保守不殺。
    Unverifiable,
    /// 紀錄本身不合理（pid/pgid <= 1、pgid != pid、無啟動識別）：不殺。
    InvalidRecord,
    /// 沒有 pidfile。
    NoRecord,
}


/// 孤兒清理安全判準（純函式）：只有在「證明這就是當初那棵樹」或
/// 「leader 已死但 group 尚存」時才准 KillTree，其餘一律不殺。
///
/// leader 已死（observed = None）而 group 還有人時准殺的理由：
/// group id 等於已死的 leader pid，該 group 的成員只能是它的後代
/// （新 group 要用同一個 pgid，必須有一個 pid 恰好等於該值的新
/// leader 活著，那時 observed 不會是 None；雙重重用的機率可忽略，
/// 且新 leader 若存在會先被 PidReused 擋下）。
pub(super) fn orphan_decision(
    record: &TreeRecord,
    observed: Option<&ObservedProcess>,
    group_exists: bool,
) -> OrphanDecision {
    if record.pid <= 1 || record.pgid <= 1 || record.pgid != record.pid {
        return OrphanDecision::InvalidRecord;
    }
    if record.start_ticks == 0 {
        return OrphanDecision::InvalidRecord;
    }
    match observed {
        None => {
            if group_exists {
                OrphanDecision::KillTree
            } else {
                OrphanDecision::AlreadyGone
            }
        }
        Some(obs) => {
            if obs.pid != record.pid {
                return OrphanDecision::Unverifiable;
            }
            if obs.start_ticks == 0 {
                return OrphanDecision::Unverifiable;
            }
            if obs.start_ticks != record.start_ticks {
                return OrphanDecision::PidReused;
            }
            if obs.state == 'Z' || obs.state == 'X' || obs.state == 'x' {
                // leader 已死（zombie/已退出），只剩 group 內的孤兒要清
                return if group_exists {
                    OrphanDecision::KillTree
                } else {
                    OrphanDecision::AlreadyGone
                };
            }
            if obs.pgid != record.pgid {
                return OrphanDecision::NotGroupLeader;
            }
            OrphanDecision::KillTree
        }
    }
}


#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CleanupOutcome {
    pub decision: OrphanDecision,
    pub(crate) record: Option<TreeRecord>,
    /// 是否真的送出了回收訊號 / taskkill。
    pub killed: bool,
    /// 是否用上了強制手段（SIGKILL / taskkill /F）。
    pub(crate) forced: bool,
    /// pidfile 是否已刪除（AlreadyGone 或回收完成才刪；
    /// PidReused 等保守判準保留 pidfile 供人工判讀）。
    pub record_removed: bool,
}


/// 依 pidfile 清理上一代留下的孤兒程序樹（預設寬限 3 秒）。
pub fn cleanup_orphans(record_path: &Path) -> io::Result<CleanupOutcome> {
    cleanup_orphans_with_grace(record_path, DEFAULT_KILL_GRACE)
}


pub fn cleanup_orphans_with_grace(
    record_path: &Path,
    grace: Duration,
) -> io::Result<CleanupOutcome> {
    let record = match read_tree_record(record_path)? {
        Some(r) => r,
        None => {
            return Ok(CleanupOutcome {
                decision: OrphanDecision::NoRecord,
                record: None,
                killed: false,
                forced: false,
                record_removed: false,
            })
        }
    };
    let observed = observe_process(record.pid);
    let group_exists = process_group_alive(record.pgid);
    let decision = orphan_decision(&record, observed.as_ref(), group_exists);
    let mut outcome = CleanupOutcome {
        decision,
        record: Some(record.clone()),
        killed: false,
        forced: false,
        record_removed: false,
    };
    match decision {
        OrphanDecision::AlreadyGone => {
            outcome.record_removed = effects::delete_file(record_path).is_ok();
        }
        OrphanDecision::KillTree => {
            #[cfg(unix)]
            {
                if grace > Duration::ZERO {
                    let _ = signal_group(record.pgid, unix_ffi::SIGTERM);
                    outcome.killed = true;
                    let deadline = std::time::Instant::now() + grace;
                    while process_group_alive(record.pgid)
                        && std::time::Instant::now() < deadline
                    {
                        effects::pause(Duration::from_millis(10));
                    }
                }
                if process_group_alive(record.pgid) {
                    let _ = signal_group(record.pgid, unix_ffi::SIGKILL);
                    outcome.killed = true;
                    outcome.forced = true;
                    let deadline =
                        std::time::Instant::now() + Duration::from_millis(500);
                    while process_group_alive(record.pgid)
                        && std::time::Instant::now() < deadline
                    {
                        effects::pause(Duration::from_millis(10));
                    }
                }
                if !process_group_alive(record.pgid) {
                    outcome.record_removed = effects::delete_file(record_path).is_ok();
                }
            }
            #[cfg(windows)]
            {
                if grace > Duration::ZERO {
                    let _ = run_taskkill(record.pid, false);
                    outcome.killed = true;
                    let deadline = std::time::Instant::now() + grace;
                    while process_alive(record.pid)
                        && std::time::Instant::now() < deadline
                    {
                        effects::pause(Duration::from_millis(10));
                    }
                }
                if process_alive(record.pid) {
                    let _ = run_taskkill(record.pid, true);
                    outcome.killed = true;
                    outcome.forced = true;
                    let deadline =
                        std::time::Instant::now() + Duration::from_millis(500);
                    while process_alive(record.pid)
                        && std::time::Instant::now() < deadline
                    {
                        effects::pause(Duration::from_millis(10));
                    }
                }
                if !process_alive(record.pid) {
                    outcome.record_removed = effects::delete_file(record_path).is_ok();
                }
            }
            #[cfg(not(any(unix, windows)))]
            {
                let _ = grace;
            }
        }
        _ => {
            // PidReused / NotGroupLeader / Unverifiable / InvalidRecord：
            // 不殺、不刪 pidfile，交給呼叫端記錄與提示。
        }
    }
    Ok(outcome)
}
