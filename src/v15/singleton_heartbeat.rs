// Phase3 拆分：自 src/v15.rs 機械搬移，行為不變。
#[allow(unused_imports)]
use super::*;


// ============================================================ 真單例鎖（A-3）

/// 鎖檔前 64 bytes 是固定標頭（Windows 鎖第 0 byte，持有者資訊寫在
/// 64 之後，未持有鎖的第二實例才能讀到資訊而不撞 byte-range lock）。
pub(super) const SINGLETON_INFO_OFFSET: u64 = 64;

pub(super) const SINGLETON_HEADER: &[u8] =
    b"meowse singleton lock v1 - holder info follows at offset 64    \n";


#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SingletonInfo {
    pub pid: u32,
    /// 服務埠；0 = 尚未綁埠或未知（綁好後用 guard.update_port 補寫）。
    pub port: u16,
    pub started_ms: i64,
    pub(crate) start_ticks: u64,
}


impl SingletonInfo {
    pub(super) fn to_record_string(&self) -> String {
        format!(
            "pid={}\nport={}\nstarted_ms={}\nstart_ticks={}\n",
            self.pid, self.port, self.started_ms, self.start_ticks
        )
    }

    pub(super) fn parse(content: &str) -> Option<SingletonInfo> {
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
    #[allow(dead_code)] // Phase3 窄化後顯露：保留供平台/未來呼叫，行為不變
    fn acquire(path: &Path, port: u16) -> Result<SingletonGuard, AcquireError> {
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
    let mut opts = effects::open_options();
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
        effects::ensure_dir_all(parent).map_err(AcquireError::Io)?;
    }
    let mut opts = effects::open_options();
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
                effects::pause(Duration::from_millis(20));
            }
            return Err(AcquireError::AlreadyRunning { info });
        }
        Err(e) => return Err(AcquireError::Io(e)),
    }

    let info = SingletonInfo {
        pid: effects::process_id(),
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
    pub(super) fn to_record_string(&self) -> String {
        format!("pid={}\nts_ms={}\nseq={}\n", self.pid, self.ts_ms, self.seq)
    }

    pub(super) fn parse(content: &str) -> Option<Heartbeat> {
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
        pid: effects::process_id(),
        ts_ms: now_ms(),
        seq,
    };
    atomic_write_unique(path, hb.to_record_string().as_bytes())?;
    Ok(hb)
}


/// 讀 heartbeat：檔案不存在回 None；內容壞掉回 Err
/// （supervisor 應把 Err 與 None 一樣視為 stale，但記錄原因不同）。
pub fn read_heartbeat(path: &Path) -> io::Result<Option<Heartbeat>> {
    match effects::read_string(path) {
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
struct HeartbeatWriter {
    path: PathBuf,
    seq: u64,
}


impl HeartbeatWriter {
    pub fn new(path: PathBuf) -> HeartbeatWriter {
        HeartbeatWriter { path, seq: 0 }
    }

    fn beat(&mut self) -> io::Result<Heartbeat> {
        self.seq += 1;
        write_heartbeat(&self.path, self.seq)
    }

    #[allow(dead_code)] // Phase3 窄化後顯露：保留供平台/未來呼叫，行為不變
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
    let join = effects::spawn_thread(move || {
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
