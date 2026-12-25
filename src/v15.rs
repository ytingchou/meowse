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

use std::fs::File;

use std::io::{self, Read, Seek, SeekFrom, Write};

use std::path::{Path, PathBuf};

use std::process::{Child, Command, ExitStatus};

use std::sync::atomic::{AtomicU64, Ordering};

use std::sync::{Arc, Condvar, Mutex};

use std::thread::JoinHandle;

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::effects;

mod util;
pub use self::util::*;

#[cfg(unix)]
#[allow(dead_code)]
mod unix_ffi;

#[cfg(windows)]
#[allow(dead_code)]
mod win_ffi;

mod observe_tree;
pub use self::observe_tree::*;

mod kill_orphan;
pub use self::kill_orphan::*;

mod singleton_heartbeat;
pub use self::singleton_heartbeat::*;

#[cfg(test)]
mod tests;
