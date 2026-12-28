//! Phase3 副作用閘門：高風險副作用（spawn 程序、寫/刪檔、網路連線、
//! 開瀏覽器、process exit、env 讀取、sleep、stdio log）的單一入口。
//!
//! 目的：可審計（設環境變數 MEOWSE_EFFECTS_AUDIT=1 時，高風險動作
//! 印一行到 stderr，預設關閉、行為與直接呼叫 std 完全相同）、
//! 可替換（呼叫點只依賴本模組函式簽名，測試替身只需換這一層）。
//! 所有函式都是 std 對應 API 的逐字轉呼叫，不改錯誤型別/訊息/時序。
//! GET 路徑不得經此新增 spawn——閘門只搬移既有呼叫點，不新增動作。

use std::ffi::{OsStr, OsString};
use std::fs::{self, File, Metadata, OpenOptions, ReadDir};
use std::io;
use std::net::{TcpListener, TcpStream, ToSocketAddrs, UdpSocket};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Output};
use std::sync::OnceLock;
use std::thread::JoinHandle;
use std::time::Duration;

fn audit_enabled() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("MEOWSE_EFFECTS_AUDIT").is_some())
}

fn audit(kind: &str, detail: &str) {
    if audit_enabled() {
        eprintln!("[effects] {kind} {detail}");
    }
}

// ---------------------------------------------------------------- 檔案讀取
pub fn read_bytes<P: AsRef<Path>>(path: P) -> io::Result<Vec<u8>> {
    fs::read(path)
}
pub fn read_string<P: AsRef<Path>>(path: P) -> io::Result<String> {
    fs::read_to_string(path)
}
pub fn read_dir<P: AsRef<Path>>(path: P) -> io::Result<ReadDir> {
    fs::read_dir(path)
}
pub fn metadata<P: AsRef<Path>>(path: P) -> io::Result<Metadata> {
    fs::metadata(path)
}
pub fn canonicalize<P: AsRef<Path>>(path: P) -> io::Result<PathBuf> {
    fs::canonicalize(path)
}
pub fn path_exists<P: AsRef<Path>>(path: P) -> bool {
    path.as_ref().exists()
}
pub fn open_file<P: AsRef<Path>>(path: P) -> io::Result<File> {
    File::open(path)
}

// ---------------------------------------------------------------- 檔案寫入/刪除
pub fn write_bytes<P: AsRef<Path>, C: AsRef<[u8]>>(path: P, contents: C) -> io::Result<()> {
    audit("write", &path.as_ref().display().to_string());
    fs::write(path, contents)
}
pub fn create_file<P: AsRef<Path>>(path: P) -> io::Result<File> {
    audit("create", &path.as_ref().display().to_string());
    File::create(path)
}
pub fn open_options() -> OpenOptions {
    OpenOptions::new()
}
pub fn delete_file<P: AsRef<Path>>(path: P) -> io::Result<()> {
    audit("delete_file", &path.as_ref().display().to_string());
    fs::remove_file(path)
}
pub fn delete_dir_all<P: AsRef<Path>>(path: P) -> io::Result<()> {
    audit("delete_dir_all", &path.as_ref().display().to_string());
    fs::remove_dir_all(path)
}
pub fn ensure_dir_all<P: AsRef<Path>>(path: P) -> io::Result<()> {
    fs::create_dir_all(path)
}
pub fn move_path<P: AsRef<Path>, Q: AsRef<Path>>(from: P, to: Q) -> io::Result<()> {
    audit("move_path", &format!("{} -> {}", from.as_ref().display(), to.as_ref().display()));
    fs::rename(from, to)
}
pub fn copy<P: AsRef<Path>, Q: AsRef<Path>>(from: P, to: Q) -> io::Result<u64> {
    audit("copy", &format!("{} -> {}", from.as_ref().display(), to.as_ref().display()));
    fs::copy(from, to)
}
pub fn set_file_permissions<P: AsRef<Path>>(path: P, perm: fs::Permissions) -> io::Result<()> {
    fs::set_permissions(path, perm)
}
/// 原子寫入 helper：寫暫存檔後 rename（低風險寫入統一入口）。
/// 暫存檔名由呼叫端給定，錯誤原樣回傳；rename 失敗時清掉暫存檔。
pub fn write_atomic<P: AsRef<Path>, T: AsRef<Path>, C: AsRef<[u8]>>(
    path: P,
    tmp: T,
    contents: C,
) -> io::Result<()> {
    write_bytes(tmp.as_ref(), contents)?;
    if let Err(e) = move_path(tmp.as_ref(), path.as_ref()) {
        let _ = delete_file(tmp.as_ref());
        return Err(e);
    }
    Ok(())
}
/// 讀 JSON helper：讀檔 + parse，錯誤訊息由呼叫端依原樣處理（io/serde 分開回）。
pub fn read_json<P: AsRef<Path>>(path: P) -> io::Result<serde_json::Value> {
    let text = read_string(path)?;
    serde_json::from_str(&text).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

// ---------------------------------------------------------------- 程序
pub fn command<S: AsRef<OsStr>>(program: S) -> Command {
    Command::new(program)
}
/// v0.24.6：子程序命令列保守上限（字元）。Windows 經 cmd.exe 啟動
/// .cmd/.bat shim 時，cmd 命令列上限 8191 字元，超過會在啟動瞬間被
/// 擋下（"The command line is too long."），子程序直接結束、寫 stdin
/// 變成 pipe closed（os error 232）。CreateProcess 本身上限約 32767，
/// 但經 cmd 就先被 8191 卡住。Meowse 自設 7000 保守上限：長內容改走
/// stdin/檔案傳遞，命令列只放短參數與路徑，超限明確報錯不截斷。
pub const CMD_LINE_SAFE_LIMIT: usize = 7000;

/// 估算子程序命令列長度（字元，保守高估：每參數加引號與空白、
/// 內嵌引號/反斜線加倍、batch 包裝加 cmd.exe /D /S /C 額外開銷）。
/// batch_wrap=true 表示經 cmd.exe /D /S /C "<prog>" "<args...>" 啟動。
pub fn estimated_cmd_line_len(program: &str, args: &[&str], batch_wrap: bool) -> usize {
    fn quoted_len(a: &str) -> usize {
        a.chars().count() + 2 + a.chars().filter(|c| *c == '"' || *c == '\\').count()
    }
    let mut n = quoted_len(program);
    for a in args {
        n += 1 + quoted_len(a);
    }
    if batch_wrap {
        // cmd.exe + " /D /S /C " + 最外層一對引號
        n += "cmd.exe".len() + " /D /S /C ".len() + 2;
    }
    n
}

/// pipe 已關閉判定：Unix BrokenPipe、Windows ERROR_NO_DATA (232，
/// "The pipe is being closed.") 與 ERROR_BROKEN_PIPE (109)。
/// 子程序已結束時寫 stdin 會拿到這類錯誤，呼叫端應轉白話訊息、
/// 撈 stderr 尾巴，不要 panic 或假死等回應。
pub fn is_broken_pipe(e: &io::Error) -> bool {
    e.kind() == io::ErrorKind::BrokenPipe || matches!(e.raw_os_error(), Some(232) | Some(109))
}

pub fn spawn_child(cmd: &mut Command) -> io::Result<Child> {
    audit("spawn", &format!("{:?}", cmd.get_program()));
    cmd.spawn()
}
pub fn command_output(cmd: &mut Command) -> io::Result<Output> {
    audit("spawn_output", &format!("{:?}", cmd.get_program()));
    cmd.output()
}
pub fn command_status(cmd: &mut Command) -> io::Result<ExitStatus> {
    audit("spawn_status", &format!("{:?}", cmd.get_program()));
    cmd.status()
}
/// 開瀏覽器/外部程式的統一入口（呼叫端組好 Command，閘門負責 spawn+審計）。
pub fn open_external(cmd: &mut Command) -> io::Result<Child> {
    audit("open_external", &format!("{:?}", cmd.get_program()));
    cmd.spawn()
}

// ---------------------------------------------------------------- 執行緒/時間
/// v0.24.1 背景執行緒可觀測性：所有經閘門 spawn 的執行緒計數
/// （連線走 http 執行緒池、SSE 走 mux；其餘背景任務各自有功能
/// 上限，此計數供診斷/預算測試確認無無界增長）。
static LIVE_THREADS: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);

pub fn live_spawned_threads() -> usize {
    LIVE_THREADS.load(std::sync::atomic::Ordering::SeqCst)
}

pub fn spawn_thread<F, T>(f: F) -> JoinHandle<T>
where
    F: FnOnce() -> T + Send + 'static,
    T: Send + 'static,
{
    LIVE_THREADS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    std::thread::spawn(move || {
        struct Guard;
        impl Drop for Guard {
            fn drop(&mut self) {
                LIVE_THREADS.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
            }
        }
        let _guard = Guard;
        f()
    })
}
pub fn pause(dur: Duration) {
    std::thread::sleep(dur)
}

// ---------------------------------------------------------------- 網路
pub fn tcp_connect<A: ToSocketAddrs>(addr: A) -> io::Result<TcpStream> {
    audit("tcp_connect", "connect");
    TcpStream::connect(addr)
}
pub fn tcp_connect_timeout(addr: &std::net::SocketAddr, timeout: Duration) -> io::Result<TcpStream> {
    audit("tcp_connect_timeout", &addr.to_string());
    TcpStream::connect_timeout(addr, timeout)
}
pub fn tcp_listen<A: ToSocketAddrs>(addr: A) -> io::Result<TcpListener> {
    audit("tcp_listen", "bind");
    TcpListener::bind(addr)
}
pub fn tcp_accept(listener: &TcpListener) -> io::Result<(TcpStream, std::net::SocketAddr)> {
    listener.accept()
}
pub fn udp_connect<A: ToSocketAddrs>(sock: &UdpSocket, addr: A) -> io::Result<()> {
    sock.connect(addr)
}
pub fn udp_bind<A: ToSocketAddrs>(addr: A) -> io::Result<UdpSocket> {
    UdpSocket::bind(addr)
}

// ---------------------------------------------------------------- env/process
pub fn env_var<K: AsRef<OsStr>>(key: K) -> Result<String, std::env::VarError> {
    std::env::var(key)
}
pub fn env_var_os<K: AsRef<OsStr>>(key: K) -> Option<OsString> {
    std::env::var_os(key)
}
pub fn env_set_var<K: AsRef<OsStr>, V: AsRef<OsStr>>(key: K, value: V) {
    audit("env_set_var", &key.as_ref().to_string_lossy());
    std::env::set_var(key, value)
}
pub fn current_exe() -> io::Result<PathBuf> {
    std::env::current_exe()
}
pub fn current_dir() -> io::Result<PathBuf> {
    std::env::current_dir()
}
pub fn temp_dir() -> PathBuf {
    std::env::temp_dir()
}
pub fn process_exit(code: i32) -> ! {
    audit("process_exit", &code.to_string());
    std::process::exit(code)
}
pub fn process_id() -> u32 {
    std::process::id()
}

// ---------------------------------------------------------------- stdio log
/// stderr log（原 eprintln! 逐字轉呼叫）。
#[macro_export]
macro_rules! meowse_log {
    ($($arg:tt)*) => { eprintln!($($arg)*) };
}
/// stdout 輸出（原 println! 逐字轉呼叫；CLI 使用者可見輸出也走閘門）。
#[macro_export]
macro_rules! meowse_out {
    ($($arg:tt)*) => { println!($($arg)*) };
}
/// stderr 無換行輸出（原 eprint! 逐字轉呼叫）。
#[macro_export]
macro_rules! meowse_log_plain {
    ($($arg:tt)*) => { eprint!($($arg)*) };
}
/// stdout 無換行輸出（原 print! 逐字轉呼叫）。
#[macro_export]
macro_rules! meowse_out_plain {
    ($($arg:tt)*) => { print!($($arg)*) };
}
pub use crate::{meowse_log as log, meowse_log_plain as log_plain,
                meowse_out as out, meowse_out_plain as out_plain};
