// Phase3 拆分：自 src/v15.rs 機械搬移，行為不變。
#[allow(unused_imports)]
use super::*;


// ============================================================ 程序觀察

/// 某個 pid 目前在 OS 眼中的樣子（孤兒清理判準的輸入）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObservedProcess {
    pub(crate) pid: u32,
    /// Unix：實際 process group id。Windows：無此概念，填 pid 本身。
    pub(crate) pgid: u32,
    /// 程序啟動識別：Linux /proc/<pid>/stat 的 starttime（開機後 ticks）、
    /// Windows process creation time（FILETIME）。0 = 平台拿不到，
    /// 判準會保守拒絕回收。同一程序此值恆定，pid 被重用時幾乎必然不同。
    pub start_ticks: u64,
    /// Linux 程序狀態字元（R/S/Z/...）；其他平台 '?'，Windows 已退出 'X'。
    pub(crate) state: char,
}


/// 解析 Linux /proc/<pid>/stat 內容。comm 欄位在括號內且可含空白與括號，
/// 因此從最後一個 ')' 之後切欄位：state 是第 3 欄、pgrp 第 5 欄、
/// starttime 第 22 欄（切完的索引 0 / 2 / 19）。
#[allow(dead_code)] // Phase3 窄化後顯露：保留供平台/未來呼叫，行為不變
pub(super) fn parse_proc_stat(pid: u32, content: &str) -> Option<ObservedProcess> {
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
    let content = effects::read_string(format!("/proc/{}/stat", pid)).ok()?;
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
pub(super) fn own_start_ticks() -> u64 {
    #[cfg(target_os = "linux")]
    {
        return observe_linux(effects::process_id())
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
        if let Ok(entries) = effects::read_dir("/proc") {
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
pub(crate) enum TreeMode {
    /// Unix：setpgid(0, 0)，子程序成為新 process group leader，
    /// 保留原 session / controlling terminal。預設，相容性最好。
    ProcessGroup,
    /// Unix：setsid()，子程序成為新 session leader（同時是 group
    /// leader），與 controlling terminal 完全脫鉤。supervisor 底下的
    /// 服務本體適合這個（終端 Ctrl-C 不會直接打到服務）。
    #[allow(dead_code)] // Phase3 窄化後顯露：保留供平台/未來呼叫，行為不變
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


fn configure_child_tree_with(cmd: &mut Command, mode: TreeMode) {
    configure_child_tree_with_flags(cmd, mode, 0);
}


pub(crate) fn configure_child_tree_with_flags(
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
    #[allow(dead_code)] // Phase3 窄化後顯露：保留供平台/未來呼叫，行為不變
    fn terminate(&self) -> io::Result<()> {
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
    #[allow(dead_code)] // Phase3 窄化後顯露：保留供平台/未來呼叫，行為不變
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

    fn child_mut(&mut self) -> &mut Child {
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
    #[allow(dead_code)] // Phase3 窄化後顯露：保留供平台/未來呼叫，行為不變
    fn into_child(mut self) -> Child {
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
                        effects::pause(Duration::from_millis(100));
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


fn spawn_in_tree_with(
    cmd: &mut Command,
    mode: TreeMode,
    existing_creation_flags: u32,
) -> io::Result<TreeChild> {
    #[cfg(unix)]
    {
        let _ = existing_creation_flags;
        configure_child_tree_with(cmd, mode);
        let child = effects::spawn_child(cmd)?;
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
        let mut child = effects::spawn_child(cmd)?;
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
