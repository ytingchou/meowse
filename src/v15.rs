//! v0.15 品質版零件：程序樹管理（S-4/S-5）、真單例鎖（A-3）、
//! heartbeat 殭屍偵測（A-2）。來源落差見 docs/gap-audit-fine.zh-TW.md。
//!
//! 設計要點：
//! - 零外部相依：Unix 直接 FFI 呼叫 setpgid/setsid/kill/getpgid/flock，
//!   Windows 直接 FFI 呼叫 Job Object / LockFileEx / Toolhelp，不引入
//!   libc / windows crate（維持單一執行檔與離線建置的既有約束）。
//! - 程序樹：spawn 前 `configure_child_tree` 讓子程序成為 process group
//!   leader（pgid == pid），孫程序預設繼承同一 group；`kill_tree` 對整個
//!   group 先 SIGTERM、寬限、再 SIGKILL。Windows 無 process group 語意，
//!   `configure_child_tree` 只設 CREATE_NEW_PROCESS_GROUP，`kill_tree`
//!   以 taskkill /T 為 fallback；要真正的整樹保證請用 `spawn_in_tree`
//!   （CREATE_SUSPENDED + Job Object KILL_ON_JOB_CLOSE + resume，
//!   孫程序一出生就在 job 內，沒有 attach 競態窗）。
//! - 孤兒清理：`record_tree` 把 pid/pgid/程序啟動識別（Linux
//!   /proc starttime、Windows process creation time）寫進 pidfile；
//!   下次啟動 `cleanup_orphans` 先以啟動識別驗證 pid 未被重用、
//!   仍是 group leader，才整組回收，判準不成立一律不殺（見
//!   `orphan_decision` 純函式）。
//! - 單例鎖：檔案鎖本身仲裁（Unix flock / Windows LockFileEx），
//!   不是 check-then-write；鎖檔內含持有者 pid/port/啟動時間，
//!   第二個實例拿到 `AlreadyRunning { info }` 可明確提示並開啟既有 UI。
//!   鎖檔不可在執行中刪除（刪了新實例會建新 inode 另鎖一把，雙開）。
//! - Heartbeat：子程序定期以 atomic rename 寫時間戳+pid+序號，
//!   supervisor 以 `heartbeat_verdict` 純函式判定 fresh/stale；
//!   程序活著但 heartbeat 過期 = 殭屍，視同崩潰重啟（接線在
//!   coordinator，本模組只提供零件）。
//!
//! 誠實限制：
//! - 孫程序若自行 setsid/setpgid 會逃出 process group（Unix），
//!   若自行 breakaway 會逃出 Job Object（Windows，預設 job 不允許
//!   breakaway，除非子程序有特殊權限）；一般 Pi/MCP/Chrome 子程序
//!   不會這樣做，但這不是 OS 層的絕對保證。
//! - macOS 等無 /proc 的 Unix 拿不到程序啟動識別（start_ticks = 0），
//!   `cleanup_orphans` 會保守拒絕回收（Unverifiable），不誤殺優先。
//! - Windows `kill_tree(&mut Child)` 在 leader 已退出時找不到孤兒
//!   （taskkill /T 需要活著的 root）；Job Object 路徑無此問題，
//!   guard 被關閉時 KILL_ON_JOB_CLOSE 會整樹回收。

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// kill_tree / cleanup_orphans 未指定寬限時的預設值。
pub const DEFAULT_KILL_GRACE: Duration = Duration::from_secs(3);

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

// ============================================================ 共用小工具

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// 原子寫入（暫存名含 pid + 序號，同程序多執行緒不互撞，修 S-9 形狀）：
/// 同目錄暫存檔寫滿 + sync 後 rename 蓋過去，讀者只會看到舊的或新的完整檔。
pub fn atomic_write_unique(path: &Path, data: &[u8]) -> io::Result<()> {
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty());
    if let Some(parent) = parent {
        fs::create_dir_all(parent)?;
    }
    let file_name = path
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "path has no file name"))?
        .to_string_lossy()
        .into_owned();
    let n = TMP_COUNTER.fetch_add(1, Ordering::SeqCst);
    let tmp_name = format!(".{}.tmp{}-{}", file_name, std::process::id(), n);
    let tmp = match parent {
        Some(parent) => parent.join(tmp_name),
        None => PathBuf::from(tmp_name),
    };
    let write_tmp = (|| -> io::Result<()> {
        let mut f = File::create(&tmp)?;
        f.write_all(data)?;
        f.sync_all()?;
        Ok(())
    })();
    if let Err(e) = write_tmp {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }
    let renamed = fs::rename(&tmp, path).or_else(|_| {
        // 部分 Windows 情境 rename 蓋不過去（目標被開啟中）：移除再 rename。
        // 這有短暫缺檔窗，heartbeat 讀者會判 Missing 一次，下一拍即恢復。
        let _ = fs::remove_file(path);
        fs::rename(&tmp, path)
    });
    if renamed.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    renamed
}

/// key=value 每行一組的寬鬆解析（未知欄位忽略，缺欄位由呼叫端給預設）。
fn parse_kv(content: &str) -> Vec<(String, String)> {
    content
        .lines()
        .filter_map(|line| {
            let (k, v) = line.split_once('=')?;
            Some((k.trim().to_string(), v.trim().to_string()))
        })
        .collect()
}

fn kv_get<'a>(kv: &'a [(String, String)], key: &str) -> Option<&'a str> {
    kv.iter()
        .rev()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.as_str())
}

fn kv_u64(kv: &[(String, String)], key: &str) -> u64 {
    kv_get(kv, key).and_then(|v| v.parse().ok()).unwrap_or(0)
}

fn kv_i64(kv: &[(String, String)], key: &str) -> i64 {
    kv_get(kv, key).and_then(|v| v.parse().ok()).unwrap_or(0)
}

// ============================================================ 平台 FFI

#[cfg(unix)]
#[allow(dead_code)]
mod unix_ffi {
    use std::os::raw::c_int;

    extern "C" {
        pub fn kill(pid: c_int, sig: c_int) -> c_int;
        pub fn getpgid(pid: c_int) -> c_int;
        pub fn setpgid(pid: c_int, pgid: c_int) -> c_int;
        pub fn setsid() -> c_int;
        pub fn flock(fd: c_int, operation: c_int) -> c_int;
    }

    pub const SIGTERM: c_int = 15;
    pub const SIGKILL: c_int = 9;
    pub const LOCK_EX: c_int = 2;
    pub const LOCK_NB: c_int = 4;
    pub const LOCK_UN: c_int = 8;
    pub const ESRCH: i32 = 3;
    pub const EPERM: i32 = 1;
    #[cfg(any(target_os = "macos", target_os = "freebsd", target_os = "openbsd"))]
    pub const EWOULDBLOCK: i32 = 35;
    #[cfg(not(any(target_os = "macos", target_os = "freebsd", target_os = "openbsd")))]
    pub const EWOULDBLOCK: i32 = 11;
    /// O_CLOEXEC：鎖檔 fd 不被 spawn 的子程序繼承（繼承會讓子程序
    /// 共持同一把 flock，supervisor/service 之間互相誤判已在執行）。
    #[cfg(target_os = "linux")]
    pub const O_CLOEXEC: i32 = 0o2000000;
    #[cfg(target_os = "macos")]
    pub const O_CLOEXEC: i32 = 0x0100_0000;
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    pub const O_CLOEXEC: i32 = 0;
}

#[cfg(windows)]
#[allow(dead_code)]
mod win_ffi {
    use std::os::raw::c_void;

    pub type Handle = *mut c_void;
    pub type Bool = i32;
    pub type Dword = u32;

    pub const CREATE_NEW_PROCESS_GROUP: Dword = 0x0000_0200;
    pub const CREATE_SUSPENDED: Dword = 0x0000_0004;
    pub const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: Dword = 0x0000_2000;
    pub const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION: i32 = 9;
    pub const LOCKFILE_FAIL_IMMEDIATELY: Dword = 0x0000_0001;
    pub const LOCKFILE_EXCLUSIVE_LOCK: Dword = 0x0000_0002;
    pub const ERROR_LOCK_VIOLATION: i32 = 33;
    pub const ERROR_INVALID_PARAMETER: i32 = 87;
    pub const ERROR_ACCESS_DENIED: i32 = 5;
    pub const PROCESS_QUERY_LIMITED_INFORMATION: Dword = 0x1000;
    pub const STILL_ACTIVE: Dword = 259;
    pub const TH32CS_SNAPTHREAD: Dword = 0x0000_0004;
    pub const THREAD_SUSPEND_RESUME: Dword = 0x0002;
    pub const FILE_SHARE_READ: u32 = 0x0000_0001;
    pub const FILE_SHARE_WRITE: u32 = 0x0000_0002;
    pub const INVALID_HANDLE_VALUE: Handle = -1isize as Handle;

    #[repr(C)]
    #[derive(Default)]
    pub struct FileTime {
        pub low: Dword,
        pub high: Dword,
    }

    #[repr(C)]
    #[derive(Default)]
    pub struct IoCounters {
        pub read_operation_count: u64,
        pub write_operation_count: u64,
        pub other_operation_count: u64,
        pub read_transfer_count: u64,
        pub write_transfer_count: u64,
        pub other_transfer_count: u64,
    }

    #[repr(C)]
    #[derive(Default)]
    pub struct JobObjectBasicLimitInformation {
        pub per_process_user_time_limit: i64,
        pub per_job_user_time_limit: i64,
        pub limit_flags: Dword,
        pub minimum_working_set_size: usize,
        pub maximum_working_set_size: usize,
        pub active_process_limit: Dword,
        pub affinity: usize,
        pub priority_class: Dword,
        pub scheduling_class: Dword,
    }

    #[repr(C)]
    #[derive(Default)]
    pub struct JobObjectExtendedLimitInformation {
        pub basic_limit_information: JobObjectBasicLimitInformation,
        pub io_info: IoCounters,
        pub process_memory_limit: usize,
        pub job_memory_limit: usize,
        pub peak_process_memory_used: usize,
        pub peak_job_memory_used: usize,
    }

    #[repr(C)]
    #[derive(Default)]
    pub struct Overlapped {
        pub internal: usize,
        pub internal_high: usize,
        pub offset: Dword,
        pub offset_high: Dword,
        pub event: Handle,
    }

    #[repr(C)]
    #[derive(Default)]
    pub struct ThreadEntry32 {
        pub size: Dword,
        pub cnt_usage: Dword,
        pub thread_id: Dword,
        pub owner_process_id: Dword,
        pub base_pri: i32,
        pub delta_pri: i32,
        pub flags: Dword,
    }

    extern "system" {
        pub fn CreateJobObjectW(attributes: *mut c_void, name: *const u16) -> Handle;
        pub fn SetInformationJobObject(
            job: Handle,
            class: i32,
            info: *mut c_void,
            info_len: Dword,
        ) -> Bool;
        pub fn AssignProcessToJobObject(job: Handle, process: Handle) -> Bool;
        pub fn TerminateJobObject(job: Handle, exit_code: Dword) -> Bool;
        pub fn CloseHandle(handle: Handle) -> Bool;
        pub fn LockFileEx(
            file: Handle,
            flags: Dword,
            reserved: Dword,
            bytes_low: Dword,
            bytes_high: Dword,
            overlapped: *mut Overlapped,
        ) -> Bool;
        pub fn UnlockFileEx(
            file: Handle,
            reserved: Dword,
            bytes_low: Dword,
            bytes_high: Dword,
            overlapped: *mut Overlapped,
        ) -> Bool;
        pub fn OpenProcess(access: Dword, inherit: Bool, pid: Dword) -> Handle;
        pub fn GetCurrentProcess() -> Handle;
        pub fn GetProcessTimes(
            process: Handle,
            creation: *mut FileTime,
            exit: *mut FileTime,
            kernel: *mut FileTime,
            user: *mut FileTime,
        ) -> Bool;
        pub fn GetExitCodeProcess(process: Handle, exit_code: *mut Dword) -> Bool;
        pub fn CreateToolhelp32Snapshot(flags: Dword, pid: Dword) -> Handle;
        pub fn Thread32First(snapshot: Handle, entry: *mut ThreadEntry32) -> Bool;
        pub fn Thread32Next(snapshot: Handle, entry: *mut ThreadEntry32) -> Bool;
        pub fn OpenThread(access: Dword, inherit: Bool, thread_id: Dword) -> Handle;
        pub fn ResumeThread(thread: Handle) -> Dword;
    }
}

// ============================================================ 程序觀察

/// 某個 pid 目前在 OS 眼中的樣子（孤兒清理判準的輸入）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObservedProcess {
    pub pid: u32,
    /// Unix：實際 process group id。Windows：無此概念，填 pid 本身。
    pub pgid: u32,
    /// 程序啟動識別：Linux /proc/<pid>/stat 的 starttime（開機後 ticks）、
    /// Windows process creation time（FILETIME）。0 = 平台拿不到，
    /// 判準會保守拒絕回收。同一程序此值恆定，pid 被重用時幾乎必然不同。
    pub start_ticks: u64,
    /// Linux 程序狀態字元（R/S/Z/...）；其他平台 '?'，Windows 已退出 'X'。
    pub state: char,
}

/// 解析 Linux /proc/<pid>/stat 內容。comm 欄位在括號內且可含空白與括號，
/// 因此從最後一個 ')' 之後切欄位：state 是第 3 欄、pgrp 第 5 欄、
/// starttime 第 22 欄（切完的索引 0 / 2 / 19）。
pub fn parse_proc_stat(pid: u32, content: &str) -> Option<ObservedProcess> {
    let after_comm = content.rsplit_once(')')?.1;
    let fields: Vec<&str> = after_comm.split_whitespace().collect();
    if fields.len() < 20 {
        return None;
    }
    Some(ObservedProcess {
        pid,
        pgid: fields[2].parse().ok()?,
        start_ticks: fields[19].parse().ok()?,
        state: fields[0].chars().next().unwrap_or('?'),
    })
}

#[cfg(target_os = "linux")]
fn observe_linux(pid: u32) -> Option<ObservedProcess> {
    let content = fs::read_to_string(format!("/proc/{}/stat", pid)).ok()?;
    parse_proc_stat(pid, &content)
}

/// 觀察一個 pid：不存在回 None；存在但拿不到啟動識別時 start_ticks = 0
/// （判準會拒絕回收，不會誤殺）。
pub fn observe_process(pid: u32) -> Option<ObservedProcess> {
    if pid == 0 {
        return None;
    }
    #[cfg(target_os = "linux")]
    {
        return observe_linux(pid);
    }
    #[cfg(all(unix, not(target_os = "linux")))]
    {
        if !process_alive(pid) {
            return None;
        }
        let pgid = unsafe { unix_ffi::getpgid(pid as i32) };
        return Some(ObservedProcess {
            pid,
            pgid: if pgid > 0 { pgid as u32 } else { 0 },
            start_ticks: 0,
            state: '?',
        });
    }
    #[cfg(windows)]
    {
        return observe_windows(pid);
    }
    #[allow(unreachable_code)]
    None
}

#[cfg(windows)]
fn windows_creation_ticks(process: win_ffi::Handle) -> u64 {
    let mut creation = win_ffi::FileTime::default();
    let mut exit = win_ffi::FileTime::default();
    let mut kernel = win_ffi::FileTime::default();
    let mut user = win_ffi::FileTime::default();
    let ok = unsafe {
        win_ffi::GetProcessTimes(
            process,
            &mut creation,
            &mut exit,
            &mut kernel,
            &mut user,
        )
    };
    if ok == 0 {
        0
    } else {
        ((creation.high as u64) << 32) | creation.low as u64
    }
}

#[cfg(windows)]
fn observe_windows(pid: u32) -> Option<ObservedProcess> {
    let handle = unsafe {
        win_ffi::OpenProcess(win_ffi::PROCESS_QUERY_LIMITED_INFORMATION, 0, pid)
    };
    if handle.is_null() {
        let code = io::Error::last_os_error().raw_os_error();
        if code == Some(win_ffi::ERROR_ACCESS_DENIED) {
            // 存在但看不到細節：回報 start_ticks = 0 讓判準保守拒絕。
            return Some(ObservedProcess {
                pid,
                pgid: pid,
                start_ticks: 0,
                state: '?',
            });
        }
        return None;
    }
    let start_ticks = windows_creation_ticks(handle);
    let mut exit_code: win_ffi::Dword = 0;
    let got = unsafe { win_ffi::GetExitCodeProcess(handle, &mut exit_code) };
    let state = if got != 0 && exit_code != win_ffi::STILL_ACTIVE {
        'X'
    } else {
        '?'
    };
    unsafe { win_ffi::CloseHandle(handle) };
    Some(ObservedProcess {
        pid,
        pgid: pid,
        start_ticks,
        state,
    })
}

/// 本程序自己的啟動識別（單例鎖資訊與 tree record 用）。
pub fn own_start_ticks() -> u64 {
    #[cfg(target_os = "linux")]
    {
        return observe_linux(std::process::id())
            .map(|o| o.start_ticks)
            .unwrap_or(0);
    }
    #[cfg(windows)]
    {
        let handle = unsafe { win_ffi::GetCurrentProcess() };
        return windows_creation_ticks(handle);
    }
    #[allow(unreachable_code)]
    0
}

/// 程序是否還活著（zombie 算已死：它只剩退出碼等父程序回收，
/// 對 supervisor 而言已無作用，孫程序被 init 收養前常短暫處於此態）。
pub fn process_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    #[cfg(target_os = "linux")]
    {
        return match observe_linux(pid) {
            Some(o) => o.state != 'Z' && o.state != 'X' && o.state != 'x',
            None => false,
        };
    }
    #[cfg(all(unix, not(target_os = "linux")))]
    {
        let r = unsafe { unix_ffi::kill(pid as i32, 0) };
        if r == 0 {
            return true;
        }
        return io::Error::last_os_error().raw_os_error() == Some(unix_ffi::EPERM);
    }
    #[cfg(windows)]
    {
        return match observe_windows(pid) {
            Some(o) => o.state != 'X',
            None => false,
        };
    }
    #[allow(unreachable_code)]
    false
}

/// process group 是否還有活著的成員。Linux 掃 /proc 排除 zombie；
/// 其他 Unix 用 kill(-pgid, 0)（zombie 也算存在，判準偏保守）；
/// Windows 無 group 語意，退化為 leader 本身是否活著。
pub fn process_group_alive(pgid: u32) -> bool {
    if pgid <= 1 {
        return false;
    }
    #[cfg(target_os = "linux")]
    {
        if let Ok(entries) = fs::read_dir("/proc") {
            let mut scanned_any = false;
            for entry in entries.flatten() {
                let name = entry.file_name();
                let Some(pid) = name.to_str().and_then(|s| s.parse::<u32>().ok()) else {
                    continue;
                };
                scanned_any = true;
                if let Some(o) = observe_linux(pid) {
                    if o.pgid == pgid && o.state != 'Z' && o.state != 'X' {
                        return true;
                    }
                }
            }
            if scanned_any {
                return false;
            }
        }
        // /proc 掃不到時退回訊號探測
        let r = unsafe { unix_ffi::kill(-(pgid as i32), 0) };
        return r == 0
            || io::Error::last_os_error().raw_os_error() == Some(unix_ffi::EPERM);
    }
    #[cfg(all(unix, not(target_os = "linux")))]
    {
        let r = unsafe { unix_ffi::kill(-(pgid as i32), 0) };
        return r == 0
            || io::Error::last_os_error().raw_os_error() == Some(unix_ffi::EPERM);
    }
    #[cfg(windows)]
    {
        return process_alive(pgid);
    }
    #[allow(unreachable_code)]
    false
}

// ============================================================ 程序樹：spawn 設定

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TreeMode {
    /// Unix：setpgid(0, 0)，子程序成為新 process group leader，
    /// 保留原 session / controlling terminal。預設，相容性最好。
    ProcessGroup,
    /// Unix：setsid()，子程序成為新 session leader（同時是 group
    /// leader），與 controlling terminal 完全脫鉤。supervisor 底下的
    /// 服務本體適合這個（終端 Ctrl-C 不會直接打到服務）。
    NewSession,
}

/// spawn 前設定：讓子程序自成一棵可整組回收的程序樹。
/// Unix 用 pre_exec 在 fork 後、exec 前 setpgid/setsid（失敗會讓
/// spawn 回 Err，不會默默生出管不到的子程序）。
/// Windows 設 CREATE_NEW_PROCESS_GROUP（注意：creation_flags 是覆寫
/// 語意，若呼叫端已設 CREATE_NO_WINDOW 等旗標，請改用
/// `configure_child_tree_with_flags` 把既有旗標傳進來 OR 合併）。
pub fn configure_child_tree(cmd: &mut Command) {
    configure_child_tree_with(cmd, TreeMode::ProcessGroup);
}

pub fn configure_child_tree_with(cmd: &mut Command, mode: TreeMode) {
    configure_child_tree_with_flags(cmd, mode, 0);
}

pub fn configure_child_tree_with_flags(
    cmd: &mut Command,
    mode: TreeMode,
    existing_creation_flags: u32,
) {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        let _ = existing_creation_flags;
        unsafe {
            cmd.pre_exec(move || {
                let r = match mode {
                    TreeMode::ProcessGroup => unix_ffi::setpgid(0, 0),
                    TreeMode::NewSession => unix_ffi::setsid(),
                };
                if r == -1 {
                    Err(io::Error::last_os_error())
                } else {
                    Ok(())
                }
            });
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = mode;
        cmd.creation_flags(existing_creation_flags | win_ffi::CREATE_NEW_PROCESS_GROUP);
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (cmd, mode, existing_creation_flags);
    }
}

// ============================================================ 程序樹：Job Object / TreeChild

/// Windows Job Object 的持有者。guard 必須活得跟子程序一樣久：
/// Drop 時關閉 job handle，KILL_ON_JOB_CLOSE 會整樹終止仍活著的成員
/// （這正是 supervisor 自己被殺時不留孤兒的保證）。
/// Unix 上是驗證型空 guard：確認子程序確實是 group leader 後回傳，
/// Drop 不做事（Unix 沒有對應的「父死子亡」開關，靠 pidfile 清理）。
#[derive(Debug)]
pub struct JobGuard {
    pid: u32,
    #[cfg(windows)]
    handle: usize,
}

#[cfg(windows)]
unsafe impl Send for JobGuard {}
#[cfg(windows)]
unsafe impl Sync for JobGuard {}

impl JobGuard {
    pub fn pid(&self) -> u32 {
        self.pid
    }

    /// 立即整樹強制終止（Windows TerminateJobObject / Unix SIGKILL group）。
    pub fn terminate(&self) -> io::Result<()> {
        #[cfg(windows)]
        {
            let ok =
                unsafe { win_ffi::TerminateJobObject(self.handle as win_ffi::Handle, 1) };
            if ok == 0 {
                return Err(io::Error::last_os_error());
            }
            return Ok(());
        }
        #[cfg(unix)]
        {
            return signal_group(self.pid, unix_ffi::SIGKILL).map(|_| ());
        }
        #[allow(unreachable_code)]
        Err(io::Error::new(io::ErrorKind::Unsupported, "unsupported platform"))
    }
}

impl Drop for JobGuard {
    fn drop(&mut self) {
        #[cfg(windows)]
        {
            if self.handle != 0 {
                unsafe { win_ffi::CloseHandle(self.handle as win_ffi::Handle) };
                self.handle = 0;
            }
        }
    }
}

/// 把已 spawn 的子程序納入整樹管理。Windows：建 Job Object
/// （KILL_ON_JOB_CLOSE）並 assign。注意 attach 前已生出的孫程序不在
/// job 內——要無競態請用 `spawn_in_tree`。Unix：驗證子程序是 group
/// leader（spawn 前有呼叫 `configure_child_tree`），不是就回 Err，
/// 讓接線錯誤當場現形而不是之後殺不到。
pub fn attach_child_tree(child: &Child) -> io::Result<JobGuard> {
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        let job = unsafe { win_ffi::CreateJobObjectW(std::ptr::null_mut(), std::ptr::null()) };
        if job.is_null() {
            return Err(io::Error::last_os_error());
        }
        let mut info = win_ffi::JobObjectExtendedLimitInformation::default();
        info.basic_limit_information.limit_flags =
            win_ffi::JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let ok = unsafe {
            win_ffi::SetInformationJobObject(
                job,
                win_ffi::JOB_OBJECT_EXTENDED_LIMIT_INFORMATION,
                &mut info as *mut _ as *mut std::ffi::c_void,
                std::mem::size_of::<win_ffi::JobObjectExtendedLimitInformation>() as u32,
            )
        };
        if ok == 0 {
            let e = io::Error::last_os_error();
            unsafe { win_ffi::CloseHandle(job) };
            return Err(e);
        }
        let process = child.as_raw_handle() as win_ffi::Handle;
        let ok = unsafe { win_ffi::AssignProcessToJobObject(job, process) };
        if ok == 0 {
            let e = io::Error::last_os_error();
            unsafe { win_ffi::CloseHandle(job) };
            return Err(e);
        }
        return Ok(JobGuard {
            pid: child.id(),
            handle: job as usize,
        });
    }
    #[cfg(unix)]
    {
        let pid = child.id();
        let pgid = unsafe { unix_ffi::getpgid(pid as i32) };
        if pgid != pid as i32 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "child is not a process group leader; call configure_child_tree before spawn",
            ));
        }
        return Ok(JobGuard { pid });
    }
    #[allow(unreachable_code)]
    Err(io::Error::new(io::ErrorKind::Unsupported, "unsupported platform"))
}

#[cfg(windows)]
fn resume_process_threads(pid: u32) -> io::Result<()> {
    let snapshot =
        unsafe { win_ffi::CreateToolhelp32Snapshot(win_ffi::TH32CS_SNAPTHREAD, 0) };
    if snapshot.is_null() || snapshot == win_ffi::INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    let mut entry = win_ffi::ThreadEntry32 {
        size: std::mem::size_of::<win_ffi::ThreadEntry32>() as u32,
        ..Default::default()
    };
    let mut resumed = 0usize;
    let mut last_err: Option<io::Error> = None;
    let mut ok = unsafe { win_ffi::Thread32First(snapshot, &mut entry) };
    while ok != 0 {
        if entry.owner_process_id == pid {
            let thread = unsafe {
                win_ffi::OpenThread(win_ffi::THREAD_SUSPEND_RESUME, 0, entry.thread_id)
            };
            if thread.is_null() {
                last_err = Some(io::Error::last_os_error());
            } else {
                let prev = unsafe { win_ffi::ResumeThread(thread) };
                if prev == u32::MAX {
                    last_err = Some(io::Error::last_os_error());
                } else {
                    resumed += 1;
                }
                unsafe { win_ffi::CloseHandle(thread) };
            }
        }
        entry.size = std::mem::size_of::<win_ffi::ThreadEntry32>() as u32;
        ok = unsafe { win_ffi::Thread32Next(snapshot, &mut entry) };
    }
    unsafe { win_ffi::CloseHandle(snapshot) };
    if resumed == 0 {
        return Err(last_err.unwrap_or_else(|| {
            io::Error::new(io::ErrorKind::NotFound, "no thread found to resume")
        }));
    }
    Ok(())
}

/// 一棵受管理的程序樹：Child + （Windows）JobGuard。
/// Drop 時若子程序還活著會整樹回收（寬限 500ms），不留孤兒；
/// 想刻意放生請用 `into_child` 明說。
#[derive(Debug)]
pub struct TreeChild {
    child: Option<Child>,
    job: Option<JobGuard>,
    disarmed: bool,
}

impl TreeChild {
    pub fn id(&self) -> u32 {
        self.child.as_ref().map(|c| c.id()).unwrap_or(0)
    }

    pub fn child(&self) -> &Child {
        self.child.as_ref().expect("TreeChild already taken")
    }

    pub fn child_mut(&mut self) -> &mut Child {
        self.child.as_mut().expect("TreeChild already taken")
    }

    pub fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        self.child_mut().try_wait()
    }

    pub fn wait(&mut self) -> io::Result<ExitStatus> {
        self.child_mut().wait()
    }

    pub fn kill_tree(&mut self) -> io::Result<KillTreeOutcome> {
        self.kill_tree_with_grace(DEFAULT_KILL_GRACE)
    }

    pub fn kill_tree_with_grace(&mut self, grace: Duration) -> io::Result<KillTreeOutcome> {
        #[cfg(windows)]
        {
            if self.job.is_some() {
                // 先 taskkill /T 給優雅退出機會，寬限後 TerminateJobObject
                // 整樹強制（job 內的孫程序一個都跑不掉）。
                // job 先 take 出來避免與 self 的可變借用衝突，結束後放回，
                // 讓 Drop 時關閉 handle 做最後回收。
                let job = self.job.take().expect("checked is_some");
                let result = (|| -> io::Result<KillTreeOutcome> {
                    let pid = self.id();
                    let already = matches!(self.try_wait(), Ok(Some(_)));
                    if already {
                        let _ = job.terminate();
                        return Ok(KillTreeOutcome {
                            exit_code: self
                                .try_wait()
                                .ok()
                                .flatten()
                                .and_then(|s| s.code()),
                            graceful: true,
                            forced: false,
                            already_exited: true,
                            group_gone: true,
                        });
                    }
                    if grace > Duration::ZERO {
                        let _ = run_taskkill(pid, false);
                        if let Some(status) =
                            wait_child_timeout(self.child_mut(), grace)
                        {
                            let _ = job.terminate();
                            return Ok(KillTreeOutcome {
                                exit_code: status.code(),
                                graceful: true,
                                forced: false,
                                already_exited: false,
                                group_gone: true,
                            });
                        }
                    }
                    job.terminate()?;
                    let status = self.child_mut().wait()?;
                    Ok(KillTreeOutcome {
                        exit_code: status.code(),
                        graceful: false,
                        forced: true,
                        already_exited: false,
                        group_gone: true,
                    })
                })();
                self.job = Some(job);
                return result;
            }
        }
        kill_tree_with_grace(self.child_mut(), grace)
    }

    /// 放生：交回裸 Child，不再整樹管理。Windows 上 JobGuard handle
    /// 刻意洩漏（forget）——本程序退出時 OS 關閉 handle，
    /// KILL_ON_JOB_CLOSE 仍會回收該樹，不會變成無主孤兒。
    pub fn into_child(mut self) -> Child {
        self.disarmed = true;
        if let Some(job) = self.job.take() {
            std::mem::forget(job);
        }
        self.child.take().expect("TreeChild already taken")
    }
}

impl Drop for TreeChild {
    fn drop(&mut self) {
        if self.disarmed {
            return;
        }
        if let Some(child) = self.child.as_mut() {
            let running = matches!(child.try_wait(), Ok(None));
            if running {
                let _ = self.kill_tree_with_grace(Duration::from_millis(500));
            } else {
                // leader 已退出但孫程序可能還在 group/job 內（S-4 形狀）
                #[cfg(windows)]
                if let Some(job) = &self.job {
                    let _ = job.terminate();
                }
                #[cfg(unix)]
                {
                    let pgid = child.id();
                    if process_group_alive(pgid) {
                        let _ = signal_group(pgid, unix_ffi::SIGTERM);
                        std::thread::sleep(Duration::from_millis(100));
                        if process_group_alive(pgid) {
                            let _ = signal_group(pgid, unix_ffi::SIGKILL);
                        }
                    }
                }
            }
        }
        // job guard 在此之後 drop：Windows 關閉 handle 做最後整樹回收。
    }
}

/// 無競態地 spawn 一棵受管理的程序樹。
/// Unix：configure（setpgid/setsid）後 spawn。
/// Windows：CREATE_SUSPENDED spawn → 建 Job Object 並 assign →
/// resume 主執行緒；任一步失敗就終止該子程序並回 Err，
/// 不會留下 suspend 住的殭屍或管不到的樹。
pub fn spawn_in_tree(cmd: &mut Command) -> io::Result<TreeChild> {
    spawn_in_tree_with(cmd, TreeMode::ProcessGroup, 0)
}

pub fn spawn_in_tree_with(
    cmd: &mut Command,
    mode: TreeMode,
    existing_creation_flags: u32,
) -> io::Result<TreeChild> {
    #[cfg(unix)]
    {
        let _ = existing_creation_flags;
        configure_child_tree_with(cmd, mode);
        let child = cmd.spawn()?;
        return Ok(TreeChild {
            child: Some(child),
            job: None,
            disarmed: false,
        });
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = mode;
        cmd.creation_flags(
            existing_creation_flags
                | win_ffi::CREATE_NEW_PROCESS_GROUP
                | win_ffi::CREATE_SUSPENDED,
        );
        let mut child = cmd.spawn()?;
        let job = match attach_child_tree(&child) {
            Ok(job) => job,
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(e);
            }
        };
        if let Err(e) = resume_process_threads(child.id()) {
            let _ = job.terminate();
            let _ = child.wait();
            return Err(e);
        }
        return Ok(TreeChild {
            child: Some(child),
            job: Some(job),
            disarmed: false,
        });
    }
    #[allow(unreachable_code)]
    {
        let _ = (cmd, mode, existing_creation_flags);
        Err(io::Error::new(io::ErrorKind::Unsupported, "unsupported platform"))
    }
}

// ============================================================ 程序樹：整樹回收

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KillTreeOutcome {
    pub exit_code: Option<i32>,
    /// 在寬限內自行退出（SIGTERM / taskkill 非強制階段就結束）。
    pub graceful: bool,
    /// 用上了 SIGKILL / TerminateJobObject / taskkill /F。
    pub forced: bool,
    /// 呼叫時 leader 已退出（仍會回收 group 內的孤兒）。
    pub already_exited: bool,
    /// 結束時 group 已無活著的成員（Windows taskkill 路徑以 leader
    /// 退出為準，無法逐一驗證孫程序；Job Object 路徑為保證）。
    pub group_gone: bool,
}

#[cfg(unix)]
fn signal_group(pgid: u32, sig: i32) -> io::Result<bool> {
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
fn wait_child_timeout(child: &mut Child, timeout: Duration) -> Option<ExitStatus> {
    let deadline = std::time::Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Some(status),
            Ok(None) => {
                if std::time::Instant::now() >= deadline {
                    return None;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(_) => return None,
        }
    }
}

#[cfg(windows)]
fn run_taskkill(pid: u32, force: bool) -> io::Result<()> {
    let mut cmd = Command::new("taskkill");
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
    let status = cmd.status()?;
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
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        let _ = send(unix_ffi::SIGKILL);
        let status = child.wait().ok();
        // SIGKILL 後 group 成員死亡需要一點時間（且 zombie 要等收養者回收）
        let deadline = std::time::Instant::now() + Duration::from_millis(500);
        while process_group_alive(pgid) && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        return Ok(KillTreeOutcome {
            exit_code: status.and_then(|s| s.code()),
            graceful: false,
            forced: true,
            already_exited,
            group_gone: !is_leader_group || !process_group_alive(pgid),
        });
    }
    #[cfg(windows)]
    {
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
    #[allow(unreachable_code)]
    {
        let _ = (pid, grace);
        Err(io::Error::new(io::ErrorKind::Unsupported, "unsupported platform"))
    }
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
    pub fn to_record_string(&self) -> String {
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
pub fn record_current_process() -> TreeRecord {
    let pid = std::process::id();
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
pub fn read_tree_record(path: &Path) -> io::Result<Option<TreeRecord>> {
    match fs::read_to_string(path) {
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
pub fn orphan_decision(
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
    pub record: Option<TreeRecord>,
    /// 是否真的送出了回收訊號 / taskkill。
    pub killed: bool,
    /// 是否用上了強制手段（SIGKILL / taskkill /F）。
    pub forced: bool,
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
            outcome.record_removed = fs::remove_file(record_path).is_ok();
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
                        std::thread::sleep(Duration::from_millis(10));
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
                        std::thread::sleep(Duration::from_millis(10));
                    }
                }
                if !process_group_alive(record.pgid) {
                    outcome.record_removed = fs::remove_file(record_path).is_ok();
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
                        std::thread::sleep(Duration::from_millis(10));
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
                        std::thread::sleep(Duration::from_millis(10));
                    }
                }
                if !process_alive(record.pid) {
                    outcome.record_removed = fs::remove_file(record_path).is_ok();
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

// ============================================================ 真單例鎖（A-3）

/// 鎖檔前 64 bytes 是固定標頭（Windows 鎖第 0 byte，持有者資訊寫在
/// 64 之後，未持有鎖的第二實例才能讀到資訊而不撞 byte-range lock）。
const SINGLETON_INFO_OFFSET: u64 = 64;
const SINGLETON_HEADER: &[u8] =
    b"meowse singleton lock v1 - holder info follows at offset 64    \n";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SingletonInfo {
    pub pid: u32,
    /// 服務埠；0 = 尚未綁埠或未知（綁好後用 guard.update_port 補寫）。
    pub port: u16,
    pub started_ms: i64,
    pub start_ticks: u64,
}

impl SingletonInfo {
    fn to_record_string(&self) -> String {
        format!(
            "pid={}\nport={}\nstarted_ms={}\nstart_ticks={}\n",
            self.pid, self.port, self.started_ms, self.start_ticks
        )
    }

    fn parse(content: &str) -> Option<SingletonInfo> {
        let kv = parse_kv(content);
        let pid = kv_u64(&kv, "pid");
        if pid == 0 {
            return None;
        }
        Some(SingletonInfo {
            pid: pid as u32,
            port: kv_u64(&kv, "port") as u16,
            started_ms: kv_i64(&kv, "started_ms"),
            start_ticks: kv_u64(&kv, "start_ticks"),
        })
    }
}

#[derive(Debug)]
pub enum AcquireError {
    /// 已有實例持有鎖。info 是持有者寫在鎖檔裡的資訊；
    /// 極短的競態窗（持有者剛拿到鎖還沒寫完）重試後仍讀不到時
    /// info.pid = 0，呼叫端應提示「已有實例執行中（資訊不可得）」。
    AlreadyRunning { info: SingletonInfo },
    Io(io::Error),
}

impl std::fmt::Display for AcquireError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AcquireError::AlreadyRunning { info } => write!(
                f,
                "already running (pid {}, port {})",
                info.pid, info.port
            ),
            AcquireError::Io(e) => write!(f, "singleton lock io error: {}", e),
        }
    }
}

impl std::error::Error for AcquireError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            AcquireError::Io(e) => Some(e),
            AcquireError::AlreadyRunning { .. } => None,
        }
    }
}

/// 單例鎖持有者。guard 活著 = 鎖被持有；Drop 釋放。
/// 不要刪除鎖檔（見模組文件），也不要把 guard 忘在某個角落又 spawn
/// 第二個服務——第二個會正確地拿到 AlreadyRunning。
#[derive(Debug)]
pub struct SingletonGuard {
    file: File,
    path: PathBuf,
    info: SingletonInfo,
}

impl SingletonGuard {
    pub fn acquire(path: &Path, port: u16) -> Result<SingletonGuard, AcquireError> {
        acquire_singleton(path, port)
    }

    pub fn info(&self) -> &SingletonInfo {
        &self.info
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// 綁埠後補寫持有者資訊（仍在鎖保護下，第二實例讀到的會是新埠）。
    pub fn update_port(&mut self, port: u16) -> io::Result<()> {
        self.info.port = port;
        write_singleton_info(&mut self.file, &self.info)
    }
}

impl Drop for SingletonGuard {
    fn drop(&mut self) {
        #[cfg(unix)]
        {
            use std::os::unix::io::AsRawFd;
            unsafe { unix_ffi::flock(self.file.as_raw_fd(), unix_ffi::LOCK_UN) };
        }
        #[cfg(windows)]
        {
            use std::os::windows::io::AsRawHandle;
            let mut overlapped = win_ffi::Overlapped::default();
            unsafe {
                win_ffi::UnlockFileEx(
                    self.file.as_raw_handle() as win_ffi::Handle,
                    0,
                    1,
                    0,
                    &mut overlapped,
                )
            };
        }
        // file 隨後關閉，鎖的釋放以關閉為最終保證。
    }
}

fn write_singleton_info(file: &mut File, info: &SingletonInfo) -> io::Result<()> {
    debug_assert_eq!(SINGLETON_HEADER.len() as u64, SINGLETON_INFO_OFFSET);
    let body = info.to_record_string();
    file.seek(SeekFrom::Start(SINGLETON_INFO_OFFSET))?;
    file.write_all(body.as_bytes())?;
    file.set_len(SINGLETON_INFO_OFFSET + body.len() as u64)?;
    file.seek(SeekFrom::Start(0))?;
    file.write_all(SINGLETON_HEADER)?;
    file.sync_all()?;
    Ok(())
}

fn read_singleton_info_from(file: &mut File) -> Option<SingletonInfo> {
    file.seek(SeekFrom::Start(SINGLETON_INFO_OFFSET)).ok()?;
    let mut content = String::new();
    file.read_to_string(&mut content).ok()?;
    SingletonInfo::parse(&content)
}

/// 只讀持有者資訊（診斷用，不取鎖）。檔案不存在或資訊未寫入回 None。
pub fn read_singleton_info(path: &Path) -> io::Result<Option<SingletonInfo>> {
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        opts.share_mode(win_ffi::FILE_SHARE_READ | win_ffi::FILE_SHARE_WRITE);
    }
    match opts.open(path) {
        Ok(mut file) => Ok(read_singleton_info_from(&mut file)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// 取得單例鎖：檔案鎖本身仲裁，競態安全（同時啟動的兩個實例
/// 只有一個拿到鎖，另一個拿到 AlreadyRunning + 持有者資訊）。
/// port 可先填 0，綁埠後再 `guard.update_port`。
pub fn acquire_singleton(path: &Path, port: u16) -> Result<SingletonGuard, AcquireError> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent).map_err(AcquireError::Io)?;
    }
    let mut opts = OpenOptions::new();
    opts.read(true).write(true).create(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(unix_ffi::O_CLOEXEC);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // 分享讀寫讓第二實例能開啟檔案嘗試 LockFileEx 並讀持有者資訊；
        // 不分享刪除，避免鎖檔在持有期間被刪掉造成雙開。
        opts.share_mode(win_ffi::FILE_SHARE_READ | win_ffi::FILE_SHARE_WRITE);
    }
    let mut file = opts.open(path).map_err(AcquireError::Io)?;

    let locked = try_lock_file(&file);
    match locked {
        Ok(true) => {}
        Ok(false) => {
            // 持有者可能剛拿到鎖、資訊還沒寫完：短暫重試再回報。
            let mut info = SingletonInfo::default();
            for _ in 0..10 {
                if let Some(parsed) = read_singleton_info_from(&mut file) {
                    info = parsed;
                    break;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            return Err(AcquireError::AlreadyRunning { info });
        }
        Err(e) => return Err(AcquireError::Io(e)),
    }

    let info = SingletonInfo {
        pid: std::process::id(),
        port,
        started_ms: now_ms(),
        start_ticks: own_start_ticks(),
    };
    if let Err(e) = write_singleton_info(&mut file, &info) {
        // 寫不進資訊就不要假裝持有成功：釋放鎖並回報。
        drop(file);
        return Err(AcquireError::Io(e));
    }
    Ok(SingletonGuard {
        file,
        path: path.to_path_buf(),
        info,
    })
}

/// Ok(true) = 拿到鎖；Ok(false) = 別人持有；Err = 其他 IO 錯誤。
fn try_lock_file(file: &File) -> io::Result<bool> {
    #[cfg(unix)]
    {
        use std::os::unix::io::AsRawFd;
        let r = unsafe {
            unix_ffi::flock(
                file.as_raw_fd(),
                unix_ffi::LOCK_EX | unix_ffi::LOCK_NB,
            )
        };
        if r == 0 {
            return Ok(true);
        }
        let e = io::Error::last_os_error();
        if e.raw_os_error() == Some(unix_ffi::EWOULDBLOCK) {
            return Ok(false);
        }
        return Err(e);
    }
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        let mut overlapped = win_ffi::Overlapped::default();
        let ok = unsafe {
            win_ffi::LockFileEx(
                file.as_raw_handle() as win_ffi::Handle,
                win_ffi::LOCKFILE_EXCLUSIVE_LOCK | win_ffi::LOCKFILE_FAIL_IMMEDIATELY,
                0,
                1,
                0,
                &mut overlapped,
            )
        };
        if ok != 0 {
            return Ok(true);
        }
        let e = io::Error::last_os_error();
        if e.raw_os_error() == Some(win_ffi::ERROR_LOCK_VIOLATION) {
            return Ok(false);
        }
        return Err(e);
    }
    #[allow(unreachable_code)]
    {
        let _ = file;
        Err(io::Error::new(io::ErrorKind::Unsupported, "unsupported platform"))
    }
}

// ============================================================ Heartbeat（A-2）

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heartbeat {
    pub pid: u32,
    pub ts_ms: i64,
    /// 寫入者序號，每拍 +1；supervisor 可用來分辨「時間沒變是因為
    /// 時鐘問題」與「真的沒在寫」。
    pub seq: u64,
}

impl Heartbeat {
    fn to_record_string(&self) -> String {
        format!("pid={}\nts_ms={}\nseq={}\n", self.pid, self.ts_ms, self.seq)
    }

    fn parse(content: &str) -> Option<Heartbeat> {
        let kv = parse_kv(content);
        let pid = kv_u64(&kv, "pid");
        let ts_ms = kv_i64(&kv, "ts_ms");
        if pid == 0 || ts_ms == 0 {
            return None;
        }
        Some(Heartbeat {
            pid: pid as u32,
            ts_ms,
            seq: kv_u64(&kv, "seq"),
        })
    }
}

/// 寫一拍 heartbeat（atomic rename，讀者不會讀到寫一半的內容）。
pub fn write_heartbeat(path: &Path, seq: u64) -> io::Result<Heartbeat> {
    let hb = Heartbeat {
        pid: std::process::id(),
        ts_ms: now_ms(),
        seq,
    };
    atomic_write_unique(path, hb.to_record_string().as_bytes())?;
    Ok(hb)
}

/// 讀 heartbeat：檔案不存在回 None；內容壞掉回 Err
/// （supervisor 應把 Err 與 None 一樣視為 stale，但記錄原因不同）。
pub fn read_heartbeat(path: &Path) -> io::Result<Option<Heartbeat>> {
    match fs::read_to_string(path) {
        Ok(content) => Heartbeat::parse(&content)
            .map(Some)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "bad heartbeat")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeartbeatVerdict {
    Fresh { age_ms: i64 },
    /// 超過門檻沒更新：子程序活著也是殭屍（死鎖/毒鎖/accept 卡住）。
    Stale { age_ms: i64 },
    /// 檔案不存在或讀不到。
    Missing,
    /// heartbeat 是別的 pid 寫的（上一代殘留或接線錯誤），不可信。
    WrongPid { found: u32 },
}

impl HeartbeatVerdict {
    pub fn is_fresh(&self) -> bool {
        matches!(self, HeartbeatVerdict::Fresh { .. })
    }
}

/// 純函式判定：age = now - ts；age > threshold 才 stale（等於門檻
/// 還算 fresh）。ts 在未來（時鐘回撥/校時）age 為負，判 Fresh——
/// 寧可晚一點重啟，也不要因校時誤殺健康子程序；seq 停滯的偵測
/// 由呼叫端比較前後兩次 seq 補強。
pub fn heartbeat_verdict(
    hb: Option<&Heartbeat>,
    expected_pid: Option<u32>,
    now_ms_value: i64,
    threshold_ms: i64,
) -> HeartbeatVerdict {
    let Some(hb) = hb else {
        return HeartbeatVerdict::Missing;
    };
    if let Some(expected) = expected_pid {
        if hb.pid != expected {
            return HeartbeatVerdict::WrongPid { found: hb.pid };
        }
    }
    let age_ms = now_ms_value.saturating_sub(hb.ts_ms);
    if age_ms > threshold_ms {
        HeartbeatVerdict::Stale { age_ms }
    } else {
        HeartbeatVerdict::Fresh { age_ms }
    }
}

/// 簡化版 stale 判定（不驗 pid）。
pub fn heartbeat_is_stale(hb: Option<&Heartbeat>, now_ms_value: i64, threshold_ms: i64) -> bool {
    !heartbeat_verdict(hb, None, now_ms_value, threshold_ms).is_fresh()
}

/// 讀檔 + 判定一步到位（檔案壞掉視為 Missing）。
pub fn check_heartbeat(
    path: &Path,
    expected_pid: Option<u32>,
    threshold_ms: i64,
) -> HeartbeatVerdict {
    let hb = read_heartbeat(path).ok().flatten();
    heartbeat_verdict(hb.as_ref(), expected_pid, now_ms(), threshold_ms)
}

/// 子程序端的心跳寫入者（手動節奏版：呼叫端在自己的迴圈裡 beat）。
#[derive(Debug)]
pub struct HeartbeatWriter {
    path: PathBuf,
    seq: u64,
}

impl HeartbeatWriter {
    pub fn new(path: PathBuf) -> HeartbeatWriter {
        HeartbeatWriter { path, seq: 0 }
    }

    pub fn beat(&mut self) -> io::Result<Heartbeat> {
        self.seq += 1;
        write_heartbeat(&self.path, self.seq)
    }

    pub fn seq(&self) -> u64 {
        self.seq
    }
}

/// 背景心跳執行緒的控制把手。stop / Drop 都會即時喚醒並 join，
/// 不必等滿一個 interval。
pub struct HeartbeatHandle {
    stop: Arc<(Mutex<bool>, Condvar)>,
    last_error: Arc<Mutex<Option<String>>>,
    join: Option<JoinHandle<()>>,
}

impl HeartbeatHandle {
    pub fn last_error(&self) -> Option<String> {
        self.last_error.lock().ok().and_then(|g| g.clone())
    }

    pub fn stop(&mut self) {
        if let Ok(mut stopped) = self.stop.0.lock() {
            *stopped = true;
        }
        self.stop.1.notify_all();
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

impl Drop for HeartbeatHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

impl std::fmt::Debug for HeartbeatHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HeartbeatHandle")
            .field("running", &self.join.is_some())
            .finish()
    }
}

/// 啟動背景心跳：立即寫第一拍，之後每 interval 一拍。
/// 寫入失敗不殺執行緒，錯誤記在 handle.last_error()，
/// 下一拍再試（磁碟暫時滿不該讓 supervisor 誤判殭屍後又恢復不了）。
/// interval 小於 10ms 會被夾到 10ms，避免忙迴圈燒 CPU。
pub fn spawn_heartbeat(path: PathBuf, interval: Duration) -> HeartbeatHandle {
    let interval = interval.max(Duration::from_millis(10));
    let stop = Arc::new((Mutex::new(false), Condvar::new()));
    let last_error = Arc::new(Mutex::new(None::<String>));
    let stop_thread = Arc::clone(&stop);
    let error_thread = Arc::clone(&last_error);
    let join = std::thread::spawn(move || {
        let mut writer = HeartbeatWriter::new(path);
        loop {
            match writer.beat() {
                Ok(_) => {
                    if let Ok(mut slot) = error_thread.lock() {
                        *slot = None;
                    }
                }
                Err(e) => {
                    if let Ok(mut slot) = error_thread.lock() {
                        *slot = Some(e.to_string());
                    }
                }
            }
            let guard = match stop_thread.0.lock() {
                Ok(g) => g,
                Err(poisoned) => poisoned.into_inner(),
            };
            if *guard {
                break;
            }
            let (guard, _) = stop_thread
                .1
                .wait_timeout(guard, interval)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if *guard {
                break;
            }
        }
    });
    HeartbeatHandle {
        stop,
        last_error,
        join: Some(join),
    }
}

// ============================================================ 單元測試（純函式）

#[cfg(test)]
mod tests {
    use super::*;

    fn record() -> TreeRecord {
        TreeRecord {
            pid: 4242,
            pgid: 4242,
            start_ticks: 987_654,
            started_ms: 1_700_000_000_000,
        }
    }

    fn observed(start_ticks: u64, pgid: u32, state: char) -> ObservedProcess {
        ObservedProcess {
            pid: 4242,
            pgid,
            start_ticks,
            state,
        }
    }

    #[test]
    fn orphan_decision_matrix() {
        let rec = record();
        // 同一個程序、仍是 leader → 回收
        assert_eq!(
            orphan_decision(&rec, Some(&observed(987_654, 4242, 'S')), true),
            OrphanDecision::KillTree
        );
        // leader 已死、group 還有人 → 回收孤兒
        assert_eq!(
            orphan_decision(&rec, None, true),
            OrphanDecision::KillTree
        );
        // 都沒了 → 清 pidfile
        assert_eq!(
            orphan_decision(&rec, None, false),
            OrphanDecision::AlreadyGone
        );
        // pid 被重用（啟動識別不同）→ 絕對不殺
        assert_eq!(
            orphan_decision(&rec, Some(&observed(111, 4242, 'S')), true),
            OrphanDecision::PidReused
        );
        // 同程序但已不在原 group → 不冒險
        assert_eq!(
            orphan_decision(&rec, Some(&observed(987_654, 1000, 'S')), true),
            OrphanDecision::NotGroupLeader
        );
        // 拿不到啟動識別 → 保守不殺
        assert_eq!(
            orphan_decision(&rec, Some(&observed(0, 4242, 'S')), true),
            OrphanDecision::Unverifiable
        );
        // leader zombie、group 還有人 → 回收孤兒
        assert_eq!(
            orphan_decision(&rec, Some(&observed(987_654, 4242, 'Z')), true),
            OrphanDecision::KillTree
        );
        assert_eq!(
            orphan_decision(&rec, Some(&observed(987_654, 4242, 'Z')), false),
            OrphanDecision::AlreadyGone
        );
        // 紀錄不合理 → 不殺
        let mut bad = record();
        bad.pgid = 1;
        assert_eq!(
            orphan_decision(&bad, None, true),
            OrphanDecision::InvalidRecord
        );
        let mut bad = record();
        bad.start_ticks = 0;
        assert_eq!(
            orphan_decision(&bad, None, true),
            OrphanDecision::InvalidRecord
        );
        let mut bad = record();
        bad.pgid = 4243;
        assert_eq!(
            orphan_decision(&bad, Some(&observed(987_654, 4243, 'S')), true),
            OrphanDecision::InvalidRecord
        );
    }

    #[test]
    fn heartbeat_stale_boundaries() {
        let hb = Heartbeat {
            pid: 100,
            ts_ms: 10_000,
            seq: 7,
        };
        // 剛好等於門檻還算 fresh，超過才 stale
        assert_eq!(
            heartbeat_verdict(Some(&hb), Some(100), 15_000, 5_000),
            HeartbeatVerdict::Fresh { age_ms: 5_000 }
        );
        assert_eq!(
            heartbeat_verdict(Some(&hb), Some(100), 15_001, 5_000),
            HeartbeatVerdict::Stale { age_ms: 5_001 }
        );
        // 時鐘回撥（ts 在未來）不誤殺
        assert!(heartbeat_verdict(Some(&hb), None, 9_000, 5_000).is_fresh());
        // 缺檔 / pid 不符
        assert_eq!(
            heartbeat_verdict(None, Some(100), 15_000, 5_000),
            HeartbeatVerdict::Missing
        );
        assert_eq!(
            heartbeat_verdict(Some(&hb), Some(200), 10_100, 5_000),
            HeartbeatVerdict::WrongPid { found: 100 }
        );
        assert!(heartbeat_is_stale(None, 0, 5_000));
        assert!(!heartbeat_is_stale(Some(&hb), 12_000, 5_000));
        assert!(heartbeat_is_stale(Some(&hb), 99_000, 5_000));
    }

    #[test]
    fn record_formats_roundtrip() {
        let rec = record();
        assert_eq!(TreeRecord::parse(&rec.to_record_string()), Some(rec));
        assert_eq!(TreeRecord::parse("garbage\n"), None);
        let info = SingletonInfo {
            pid: 123,
            port: 8080,
            started_ms: 42,
            start_ticks: 7,
        };
        assert_eq!(SingletonInfo::parse(&info.to_record_string()), Some(info));
        let hb = Heartbeat {
            pid: 9,
            ts_ms: 123_456,
            seq: 3,
        };
        assert_eq!(Heartbeat::parse(&hb.to_record_string()), Some(hb));
        assert_eq!(SINGLETON_HEADER.len() as u64, SINGLETON_INFO_OFFSET);
    }

    #[test]
    fn parse_proc_stat_with_spaces_and_parens_in_comm() {
        // comm 含空白與括號：欄位切分必須從最後一個 ')' 之後開始
        let content = "4242 (my (weird) proc) S 1000 4242 4242 0 -1 4194304 \
                       100 0 0 0 10 5 0 0 20 0 3 0 987654 1000000 100";
        let obs = parse_proc_stat(4242, content).expect("parse");
        assert_eq!(obs.state, 'S');
        assert_eq!(obs.pgid, 4242);
        assert_eq!(obs.start_ticks, 987_654);
        assert_eq!(parse_proc_stat(1, "too short"), None);
    }
}
