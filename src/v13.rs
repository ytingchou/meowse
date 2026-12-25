//! v0.13.0：本地資料庫（OS 內建 SQLite，dlopen/FFI 手寫綁定，零新依賴）
//! ＋ Spaces 結構化資料層（schema/actions manifest、records、bridge actions）。
//!
//! 引擎：Linux 動態載入 libsqlite3.so.0 / libsqlite3.so；Windows 載入
//! 系統內建 winsqlite3.dll（Windows 10+ 隨附），退而求其次 sqlite3.dll；
//! macOS libsqlite3.dylib。比照 mcp.rs OpenSSL dlopen 模式，不硬連結、
//! 不新增 crate。缺庫誠實報錯並給修法，絕不降級成假 DB。
//! 可用環境變數 MEOWSE_SQLITE_LIB 指定函式庫路徑（公司機器自備時）。
//!
//! 資料位置：使用者資料庫在 workspace/databases/*.db（可見可備份）；
//! 每個 space 的資料在 space 旁的 sidecar 目錄 <stem>.space/data.db，
//! schema/actions 宣告在同目錄 space.json。WAL 模式、參數綁定防注入、
//! 唯讀連線（SQLITE_OPEN_READONLY + query_only）與讀寫連線分級。

use serde_json::{json, Value};

use std::ffi::{c_char, c_int, c_void, CString};

use std::path::{Path, PathBuf};

use std::sync::OnceLock;


use crate::browser;

use crate::util;

use crate::effects;

mod sqlite_conn;
pub use self::sqlite_conn::*;

mod databases_space;
pub use self::databases_space::*;

mod example;
pub use self::example::*;
