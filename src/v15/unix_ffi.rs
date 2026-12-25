// Phase3 拆分：自 src/v15.rs 機械搬移（原 mod unix_ffi），行為不變。

use std::os::raw::c_int;

extern "C" {
    pub fn kill(pid: c_int, sig: c_int) -> c_int;
    pub(super) fn getpgid(pid: c_int) -> c_int;
    pub(super) fn setpgid(pid: c_int, pgid: c_int) -> c_int;
    pub(super) fn setsid() -> c_int;
    pub(super) fn flock(fd: c_int, operation: c_int) -> c_int;
}

pub(super) const SIGTERM: c_int = 15;
pub(super) const SIGKILL: c_int = 9;
pub(super) const LOCK_EX: c_int = 2;
pub(super) const LOCK_NB: c_int = 4;
pub(super) const LOCK_UN: c_int = 8;
pub(super) const ESRCH: i32 = 3;
pub(super) const EPERM: i32 = 1;
#[cfg(any(target_os = "macos", target_os = "freebsd", target_os = "openbsd"))]
pub(super) const EWOULDBLOCK: i32 = 35;
#[cfg(not(any(target_os = "macos", target_os = "freebsd", target_os = "openbsd")))]
pub(super) const EWOULDBLOCK: i32 = 11;
/// O_CLOEXEC：鎖檔 fd 不被 spawn 的子程序繼承（繼承會讓子程序
/// 共持同一把 flock，supervisor/service 之間互相誤判已在執行）。
#[cfg(target_os = "linux")]
pub(super) const O_CLOEXEC: i32 = 0o2000000;
#[cfg(target_os = "macos")]
pub(super) const O_CLOEXEC: i32 = 0x0100_0000;
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub(super) const O_CLOEXEC: i32 = 0;
