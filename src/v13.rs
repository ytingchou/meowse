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

// =====================================================================
// SQLite FFI（dlopen）
// =====================================================================

type Ptr = *mut c_void;

#[derive(Clone, Copy)]
struct Api {
    libversion: unsafe extern "C" fn() -> *const c_char,
    open_v2: unsafe extern "C" fn(*const c_char, *mut Ptr, c_int, *const c_char) -> c_int,
    close_v2: unsafe extern "C" fn(Ptr) -> c_int,
    prepare_v2: unsafe extern "C" fn(Ptr, *const c_char, c_int, *mut Ptr, *mut *const c_char) -> c_int,
    step: unsafe extern "C" fn(Ptr) -> c_int,
    finalize: unsafe extern "C" fn(Ptr) -> c_int,
    bind_parameter_index: unsafe extern "C" fn(Ptr, *const c_char) -> c_int,
    bind_text: unsafe extern "C" fn(Ptr, c_int, *const c_char, c_int, Ptr) -> c_int,
    bind_int64: unsafe extern "C" fn(Ptr, c_int, i64) -> c_int,
    bind_double: unsafe extern "C" fn(Ptr, c_int, f64) -> c_int,
    bind_blob: unsafe extern "C" fn(Ptr, c_int, *const c_void, c_int, Ptr) -> c_int,
    bind_null: unsafe extern "C" fn(Ptr, c_int) -> c_int,
    column_count: unsafe extern "C" fn(Ptr) -> c_int,
    column_name: unsafe extern "C" fn(Ptr, c_int) -> *const c_char,
    column_type: unsafe extern "C" fn(Ptr, c_int) -> c_int,
    column_int64: unsafe extern "C" fn(Ptr, c_int) -> i64,
    column_double: unsafe extern "C" fn(Ptr, c_int) -> f64,
    column_text: unsafe extern "C" fn(Ptr, c_int) -> *const u8,
    column_blob: unsafe extern "C" fn(Ptr, c_int) -> *const c_void,
    column_bytes: unsafe extern "C" fn(Ptr, c_int) -> c_int,
    errmsg: unsafe extern "C" fn(Ptr) -> *const c_char,
    changes: unsafe extern "C" fn(Ptr) -> c_int,
    last_insert_rowid: unsafe extern "C" fn(Ptr) -> i64,
}

const SQLITE_OK: c_int = 0;
const SQLITE_ROW: c_int = 100;
const SQLITE_DONE: c_int = 101;
const SQLITE_OPEN_READONLY: c_int = 0x1;
const SQLITE_OPEN_READWRITE: c_int = 0x2;
const SQLITE_OPEN_CREATE: c_int = 0x4;
const SQLITE_OPEN_FULLMUTEX: c_int = 0x10000;

#[cfg(not(target_os = "windows"))]
fn load_library(name: &str) -> Ptr {
    extern "C" {
        fn dlopen(filename: *const c_char, flags: c_int) -> Ptr;
    }
    match CString::new(name) {
        Ok(c) => unsafe { dlopen(c.as_ptr(), 1) }, // RTLD_LAZY
        Err(_) => std::ptr::null_mut(),
    }
}
#[cfg(not(target_os = "windows"))]
fn load_symbol(lib: Ptr, name: &str) -> Ptr {
    extern "C" {
        fn dlsym(handle: Ptr, symbol: *const c_char) -> Ptr;
    }
    match CString::new(name) {
        Ok(c) => unsafe { dlsym(lib, c.as_ptr()) },
        Err(_) => std::ptr::null_mut(),
    }
}
#[cfg(target_os = "windows")]
fn load_library(name: &str) -> Ptr {
    extern "system" {
        fn LoadLibraryA(filename: *const c_char) -> Ptr;
    }
    match CString::new(name) {
        Ok(c) => unsafe { LoadLibraryA(c.as_ptr()) },
        Err(_) => std::ptr::null_mut(),
    }
}
#[cfg(target_os = "windows")]
fn load_symbol(lib: Ptr, name: &str) -> Ptr {
    extern "system" {
        fn GetProcAddress(module: Ptr, name: *const c_char) -> Ptr;
    }
    match CString::new(name) {
        Ok(c) => unsafe { GetProcAddress(lib, c.as_ptr()) },
        Err(_) => std::ptr::null_mut(),
    }
}

/// 各平台候選函式庫（依序嘗試）
pub fn sqlite_library_candidates() -> Vec<String> {
    if let Ok(custom) = std::env::var("MEOWSE_SQLITE_LIB") {
        if !custom.trim().is_empty() {
            return vec![custom.trim().to_string()];
        }
    }
    #[cfg(target_os = "windows")]
    {
        vec!["winsqlite3.dll".into(), "sqlite3.dll".into()]
    }
    #[cfg(target_os = "macos")]
    {
        vec!["libsqlite3.dylib".into(), "/usr/lib/libsqlite3.dylib".into()]
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        vec!["libsqlite3.so.0".into(), "libsqlite3.so".into()]
    }
}

pub fn sqlite_missing_hint() -> String {
    #[cfg(target_os = "windows")]
    {
        "找不到系統 SQLite（winsqlite3.dll，Windows 10 以上內建）。修法：確認 Windows 版本為 10 以上；或把官方 sqlite3.dll 放到 meowse.exe 旁，或設定環境變數 MEOWSE_SQLITE_LIB 指向 sqlite3.dll 完整路徑後重啟。在此之前資料庫功能不可用，不會降級成假資料庫。".into()
    }
    #[cfg(not(target_os = "windows"))]
    {
        "找不到系統 SQLite（libsqlite3.so.0）。修法：安裝發行版的 libsqlite3 套件（Debian/Ubuntu: libsqlite3-0；Fedora: libsqlite3x 或 sqlite-libs；Arch: sqlite），或設定環境變數 MEOWSE_SQLITE_LIB 指向 libsqlite3.so 完整路徑後重啟。在此之前資料庫功能不可用，不會降級成假資料庫。".into()
    }
}

/// 從指定候選清單載入（測試缺庫路徑用；正式走快取的 api()）
fn load_api_from(candidates: &[String]) -> Result<(Api, String), String> {
    let mut lib: Ptr = std::ptr::null_mut();
    let mut loaded_name = String::new();
    for name in candidates {
        lib = load_library(name);
        if !lib.is_null() {
            loaded_name = name.clone();
            break;
        }
    }
    if lib.is_null() {
        return Err(format!(
            "SQLite 函式庫載入失敗（嘗試：{}）。{}",
            candidates.join("、"),
            sqlite_missing_hint()
        ));
    }
    macro_rules! sym {
        ($name:literal, $ty:ty) => {{
            let p = load_symbol(lib, $name);
            if p.is_null() {
                return Err(format!(
                    "系統 SQLite（{}）缺少符號 {}，版本可能太舊。{}",
                    loaded_name,
                    $name,
                    sqlite_missing_hint()
                ));
            }
            unsafe { std::mem::transmute::<Ptr, $ty>(p) }
        }};
    }
    let api = Api {
        libversion: sym!("sqlite3_libversion", unsafe extern "C" fn() -> *const c_char),
        open_v2: sym!("sqlite3_open_v2", unsafe extern "C" fn(*const c_char, *mut Ptr, c_int, *const c_char) -> c_int),
        close_v2: sym!("sqlite3_close_v2", unsafe extern "C" fn(Ptr) -> c_int),
        prepare_v2: sym!("sqlite3_prepare_v2", unsafe extern "C" fn(Ptr, *const c_char, c_int, *mut Ptr, *mut *const c_char) -> c_int),
        step: sym!("sqlite3_step", unsafe extern "C" fn(Ptr) -> c_int),
        finalize: sym!("sqlite3_finalize", unsafe extern "C" fn(Ptr) -> c_int),
        bind_parameter_index: sym!("sqlite3_bind_parameter_index", unsafe extern "C" fn(Ptr, *const c_char) -> c_int),
        bind_text: sym!("sqlite3_bind_text", unsafe extern "C" fn(Ptr, c_int, *const c_char, c_int, Ptr) -> c_int),
        bind_int64: sym!("sqlite3_bind_int64", unsafe extern "C" fn(Ptr, c_int, i64) -> c_int),
        bind_double: sym!("sqlite3_bind_double", unsafe extern "C" fn(Ptr, c_int, f64) -> c_int),
        bind_blob: sym!("sqlite3_bind_blob", unsafe extern "C" fn(Ptr, c_int, *const c_void, c_int, Ptr) -> c_int),
        bind_null: sym!("sqlite3_bind_null", unsafe extern "C" fn(Ptr, c_int) -> c_int),
        column_count: sym!("sqlite3_column_count", unsafe extern "C" fn(Ptr) -> c_int),
        column_name: sym!("sqlite3_column_name", unsafe extern "C" fn(Ptr, c_int) -> *const c_char),
        column_type: sym!("sqlite3_column_type", unsafe extern "C" fn(Ptr, c_int) -> c_int),
        column_int64: sym!("sqlite3_column_int64", unsafe extern "C" fn(Ptr, c_int) -> i64),
        column_double: sym!("sqlite3_column_double", unsafe extern "C" fn(Ptr, c_int) -> f64),
        column_text: sym!("sqlite3_column_text", unsafe extern "C" fn(Ptr, c_int) -> *const u8),
        column_blob: sym!("sqlite3_column_blob", unsafe extern "C" fn(Ptr, c_int) -> *const c_void),
        column_bytes: sym!("sqlite3_column_bytes", unsafe extern "C" fn(Ptr, c_int) -> c_int),
        errmsg: sym!("sqlite3_errmsg", unsafe extern "C" fn(Ptr) -> *const c_char),
        changes: sym!("sqlite3_changes", unsafe extern "C" fn(Ptr) -> c_int),
        last_insert_rowid: sym!("sqlite3_last_insert_rowid", unsafe extern "C" fn(Ptr) -> i64),
    };
    Ok((api, loaded_name))
}

fn api() -> Result<(Api, String), String> {
    static CACHE: OnceLock<Result<(Api, String), String>> = OnceLock::new();
    CACHE
        .get_or_init(|| load_api_from(&sqlite_library_candidates()))
        .clone()
}

/// 缺庫報錯路徑（測試與 doctor 用）：用不存在的函式庫名真載入一次
pub fn probe_missing_library() -> Result<String, String> {
    load_api_from(&["meowse-no-such-sqlite-library-xyz".to_string()])
        .map(|(_, n)| n)
}

pub fn sqlite_version() -> Result<String, String> {
    let (api, _) = api()?;
    unsafe {
        let p = (api.libversion)();
        if p.is_null() {
            return Err("sqlite3_libversion 回傳空值".into());
        }
        Ok(std::ffi::CStr::from_ptr(p).to_string_lossy().to_string())
    }
}

/// doctor 段：庫路徑/版本/可用性（缺庫誠實報錯給修法）
pub fn doctor_json(home: &Path) -> Value {
    let candidates = sqlite_library_candidates();
    match api() {
        Ok((_, name)) => json!({
            "available": true,
            "library": name,
            "candidates": candidates,
            "version": sqlite_version().unwrap_or_default(),
            "databasesDir": databases_dir(home).display().to_string(),
            "databaseCount": list_databases(home).map(|v| v.len()).unwrap_or(0),
            "hint": "",
        }),
        Err(e) => json!({
            "available": false,
            "library": "",
            "candidates": candidates,
            "version": "",
            "databasesDir": databases_dir(home).display().to_string(),
            "databaseCount": 0,
            "hint": e,
        }),
    }
}

pub fn doctor_lines(home: &Path) -> Vec<String> {
    let d = doctor_json(home);
    if d["available"].as_bool().unwrap_or(false) {
        vec![format!(
            "SQLite：可用（{}，版本 {}）；資料庫目錄 {}（{} 個 .db）",
            d["library"].as_str().unwrap_or(""),
            d["version"].as_str().unwrap_or(""),
            d["databasesDir"].as_str().unwrap_or(""),
            d["databaseCount"]
        )]
    } else {
        vec![format!(
            "SQLite：不可用 ⚠️ {}",
            d["hint"].as_str().unwrap_or("")
        )]
    }
}

// =====================================================================
// 連線與查詢
// =====================================================================

pub struct Conn {
    api: Api,
    db: Ptr,
    pub readonly: bool,
}

// 連線只在單一執行緒內使用（開→用→關），FULLMUTEX 保護跨執行緒呼叫
unsafe impl Send for Conn {}

impl Drop for Conn {
    fn drop(&mut self) {
        if !self.db.is_null() {
            unsafe { (self.api.close_v2)(self.db) };
            self.db = std::ptr::null_mut();
        }
    }
}

impl Conn {
    pub fn open(path: &Path, readonly: bool) -> Result<Conn, String> {
        let (api, _) = api()?;
        if !readonly {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| format!("建立資料庫目錄失敗：{}", e))?;
            }
        } else if !path.exists() {
            return Err(format!("資料庫檔案不存在：{}", path.display()));
        }
        let cpath = CString::new(path.to_string_lossy().as_bytes())
            .map_err(|_| "資料庫路徑含 NUL 字元".to_string())?;
        let flags = if readonly {
            SQLITE_OPEN_READONLY | SQLITE_OPEN_FULLMUTEX
        } else {
            SQLITE_OPEN_READWRITE | SQLITE_OPEN_CREATE | SQLITE_OPEN_FULLMUTEX
        };
        let mut db: Ptr = std::ptr::null_mut();
        let rc = unsafe { (api.open_v2)(cpath.as_ptr(), &mut db, flags, std::ptr::null()) };
        if rc != SQLITE_OK || db.is_null() {
            let msg = if db.is_null() {
                format!("sqlite3_open_v2 失敗（rc={}）", rc)
            } else {
                let m = unsafe {
                    let p = (api.errmsg)(db);
                    if p.is_null() {
                        format!("rc={}", rc)
                    } else {
                        std::ffi::CStr::from_ptr(p).to_string_lossy().to_string()
                    }
                };
                unsafe { (api.close_v2)(db) };
                m
            };
            return Err(format!("開啟資料庫 {} 失敗：{}", path.display(), msg));
        }
        let conn = Conn { api, db, readonly };
        // busy timeout + 外鍵；讀寫連線開 WAL（唯讀連線不能改 journal 模式）
        let _ = conn.exec_simple("PRAGMA busy_timeout=5000");
        let _ = conn.exec_simple("PRAGMA foreign_keys=ON");
        if readonly {
            let _ = conn.exec_simple("PRAGMA query_only=ON");
        } else {
            conn.exec_simple("PRAGMA journal_mode=WAL")?;
            let _ = conn.exec_simple("PRAGMA synchronous=NORMAL");
        }
        Ok(conn)
    }

    fn errmsg(&self) -> String {
        unsafe {
            let p = (self.api.errmsg)(self.db);
            if p.is_null() {
                "未知 SQLite 錯誤".into()
            } else {
                std::ffi::CStr::from_ptr(p).to_string_lossy().to_string()
            }
        }
    }

    /// 執行單一 SQL（可帶位置參數 ? 或具名參數 :name），回傳查詢結果。
    /// 多句 SQL 拒絕（防注入面縮小；DDL 一次一句）。
    pub fn run(&self, sql: &str, params: &Value, max_rows: usize) -> Result<Value, String> {
        let sql = sql.trim();
        if sql.is_empty() {
            return Err("SQL 不可為空".into());
        }
        let csql = CString::new(sql).map_err(|_| "SQL 含 NUL 字元".to_string())?;
        let mut stmt: Ptr = std::ptr::null_mut();
        let mut tail: *const c_char = std::ptr::null();
        let rc = unsafe {
            (self.api.prepare_v2)(self.db, csql.as_ptr(), -1, &mut stmt, &mut tail)
        };
        if rc != SQLITE_OK {
            if !stmt.is_null() {
                unsafe { (self.api.finalize)(stmt) };
            }
            return Err(format!("SQL 準備失敗：{}（{}）", self.errmsg(), sql.chars().take(120).collect::<String>()));
        }
        if stmt.is_null() {
            return Err("SQL 為空語句（只有註解或分號）".into());
        }
        // 多句檢查：tail 只允許空白與分號
        if !tail.is_null() {
            let rest = unsafe { std::ffi::CStr::from_ptr(tail) }
                .to_string_lossy()
                .to_string();
            if !rest.trim().trim_matches(';').trim().is_empty() {
                unsafe { (self.api.finalize)(stmt) };
                return Err("一次只能執行一句 SQL（多句已拒絕，請拆開執行）".into());
            }
        }
        let bind_result = self.bind_params(stmt, params);
        if let Err(e) = bind_result {
            unsafe { (self.api.finalize)(stmt) };
            return Err(e);
        }
        let col_count = unsafe { (self.api.column_count)(stmt) };
        let mut columns: Vec<String> = Vec::new();
        for i in 0..col_count {
            let p = unsafe { (self.api.column_name)(stmt, i) };
            columns.push(if p.is_null() {
                format!("col{}", i + 1)
            } else {
                unsafe { std::ffi::CStr::from_ptr(p) }
                    .to_string_lossy()
                    .to_string()
            });
        }
        let limit = max_rows.clamp(1, 1000);
        let mut rows: Vec<Value> = Vec::new();
        let mut truncated = false;
        loop {
            let rc = unsafe { (self.api.step)(stmt) };
            if rc == SQLITE_ROW {
                if rows.len() >= limit {
                    truncated = true;
                    break;
                }
                let mut row = serde_json::Map::new();
                for i in 0..col_count {
                    row.insert(columns[i as usize].clone(), self.column_value(stmt, i));
                }
                rows.push(Value::Object(row));
            } else if rc == SQLITE_DONE {
                break;
            } else {
                let msg = self.errmsg();
                unsafe { (self.api.finalize)(stmt) };
                return Err(format!("SQL 執行失敗：{}", msg));
            }
        }
        unsafe { (self.api.finalize)(stmt) };
        let changes = unsafe { (self.api.changes)(self.db) };
        let last_id = unsafe { (self.api.last_insert_rowid)(self.db) };
        Ok(json!({
            "columns": columns,
            "rows": rows,
            "rowCount": rows.len(),
            "truncated": truncated,
            "changes": changes,
            "lastInsertRowid": last_id,
        }))
    }

    fn bind_params(&self, stmt: Ptr, params: &Value) -> Result<(), String> {
        // SQLITE_TRANSIENT = (void*)-1
        let transient = (-1isize) as Ptr;
        let bind_one = |idx: c_int, v: &Value| -> Result<(), String> {
            let rc = unsafe {
                match v {
                    Value::Null => (self.api.bind_null)(stmt, idx),
                    Value::Bool(b) => (self.api.bind_int64)(stmt, idx, if *b { 1 } else { 0 }),
                    Value::Number(n) => {
                        if let Some(i) = n.as_i64() {
                            (self.api.bind_int64)(stmt, idx, i)
                        } else if let Some(f) = n.as_f64() {
                            (self.api.bind_double)(stmt, idx, f)
                        } else {
                            (self.api.bind_null)(stmt, idx)
                        }
                    }
                    Value::String(s) => (self.api.bind_text)(
                        stmt,
                        idx,
                        s.as_ptr() as *const c_char,
                        s.len() as c_int,
                        transient,
                    ),
                    Value::Object(o) if o.contains_key("$blob") => {
                        let b64 = o["$blob"].as_str().unwrap_or("");
                        let bytes = browser::base64_decode(b64)
                            .map_err(|e| format!("blob 參數 base64 解碼失敗：{}", e))?;
                        // bytes 需活到 bind 完成；TRANSIENT 會複製
                        let rc = (self.api.bind_blob)(
                            stmt,
                            idx,
                            bytes.as_ptr() as *const c_void,
                            bytes.len() as c_int,
                            transient,
                        );
                        rc
                    }
                    other => {
                        let s = other.to_string();
                        (self.api.bind_text)(
                            stmt,
                            idx,
                            s.as_ptr() as *const c_char,
                            s.len() as c_int,
                            transient,
                        )
                    }
                }
            };
            if rc != SQLITE_OK {
                return Err(format!("參數綁定失敗（第 {} 個）：{}", idx, self.errmsg()));
            }
            Ok(())
        };
        match params {
            Value::Array(arr) => {
                for (i, v) in arr.iter().enumerate() {
                    bind_one((i + 1) as c_int, v)?;
                }
                Ok(())
            }
            Value::Object(map) => {
                for (k, v) in map {
                    let name = if k.starts_with(':') || k.starts_with('@') || k.starts_with('$') {
                        k.clone()
                    } else {
                        format!(":{}", k)
                    };
                    let cname = CString::new(name.as_str())
                        .map_err(|_| "參數名稱不合法".to_string())?;
                    let idx = unsafe { (self.api.bind_parameter_index)(stmt, cname.as_ptr()) };
                    if idx == 0 {
                        return Err(format!("SQL 沒有參數「{}」（具名參數須與 SQL 一致）", k));
                    }
                    bind_one(idx, v)?;
                }
                Ok(())
            }
            Value::Null => Ok(()),
            _ => Err("params 必須是陣列（位置參數）或物件（具名參數）".into()),
        }
    }

    fn column_value(&self, stmt: Ptr, i: c_int) -> Value {
        let ty = unsafe { (self.api.column_type)(stmt, i) };
        match ty {
            1 => json!(unsafe { (self.api.column_int64)(stmt, i) }), // INTEGER
            2 => {
                let f = unsafe { (self.api.column_double)(stmt, i) }; // FLOAT
                serde_json::Number::from_f64(f)
                    .map(Value::Number)
                    .unwrap_or(Value::Null)
            }
            3 => {
                // TEXT（長文字截斷並標示，避免回傳爆量）
                let p = unsafe { (self.api.column_text)(stmt, i) };
                let n = unsafe { (self.api.column_bytes)(stmt, i) };
                if p.is_null() || n <= 0 {
                    return json!("");
                }
                let bytes = unsafe { std::slice::from_raw_parts(p, n as usize) };
                let s = String::from_utf8_lossy(bytes).to_string();
                if s.chars().count() > 2000 {
                    json!(format!("{}…（截斷，原 {} 字）", s.chars().take(2000).collect::<String>(), s.chars().count()))
                } else {
                    json!(s)
                }
            }
            4 => {
                // BLOB：base64 物件，型別不與文字混淆
                let p = unsafe { (self.api.column_blob)(stmt, i) };
                let n = unsafe { (self.api.column_bytes)(stmt, i) };
                if p.is_null() || n <= 0 {
                    return json!({"$blob": "", "bytes": 0});
                }
                let bytes = unsafe { std::slice::from_raw_parts(p as *const u8, n as usize) };
                json!({"$blob": browser::base64_encode(bytes), "bytes": n})
            }
            _ => Value::Null,
        }
    }

    pub fn exec_simple(&self, sql: &str) -> Result<Value, String> {
        self.run(sql, &Value::Null, 10)
    }

    pub fn query(&self, sql: &str, params: &Value, max_rows: usize) -> Result<Value, String> {
        self.run(sql, params, max_rows)
    }

    /// 交易包裝：BEGIN IMMEDIATE → f → COMMIT，f 失敗 ROLLBACK
    pub fn transaction<T, F: FnOnce(&Conn) -> Result<T, String>>(&self, f: F) -> Result<T, String> {
        if self.readonly {
            return Err("唯讀連線不能開寫入交易".into());
        }
        self.exec_simple("BEGIN IMMEDIATE")?;
        match f(self) {
            Ok(v) => {
                self.exec_simple("COMMIT")?;
                Ok(v)
            }
            Err(e) => {
                let _ = self.exec_simple("ROLLBACK");
                Err(e)
            }
        }
    }

    /// WAL checkpoint（備份/版本快照前把 wal 併回主檔，確保單檔一致）
    pub fn checkpoint(&self) {
        let _ = self.exec_simple("PRAGMA wal_checkpoint(TRUNCATE)");
    }
}

/// 對任意 .db 路徑 checkpoint（備份前用；失敗不擋備份，wal 檔另行處理）
pub fn checkpoint_file(path: &Path) {
    if let Ok(conn) = Conn::open(path, false) {
        conn.checkpoint();
    }
}

// =====================================================================
// SQL 分類（唯讀判定 / 危險判定）
// =====================================================================

fn strip_sql_comments(sql: &str) -> String {
    let mut s = sql.trim().to_string();
    loop {
        let t = s.trim_start().to_string();
        if let Some(rest) = t.strip_prefix("--") {
            s = rest.split_once('\n').map(|(_, r)| r.to_string()).unwrap_or_default();
        } else if let Some(rest) = t.strip_prefix("/*") {
            s = rest.split_once("*/").map(|(_, r)| r.to_string()).unwrap_or_default();
        } else {
            return t;
        }
    }
}

pub fn sql_first_keyword(sql: &str) -> String {
    strip_sql_comments(sql)
        .chars()
        .take_while(|c| c.is_ascii_alphabetic())
        .collect::<String>()
        .to_uppercase()
}

fn sql_has_word(sql: &str, word: &str) -> bool {
    let upper = strip_sql_comments(sql).to_uppercase();
    upper
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .any(|w| w == word)
}

/// 唯讀 SQL 判定（最終仍由唯讀連線把關；此判定供權限分級與 UI 提示）
pub fn is_readonly_sql(sql: &str) -> bool {
    let kw = sql_first_keyword(sql);
    match kw.as_str() {
        "SELECT" | "EXPLAIN" | "VALUES" => true,
        "PRAGMA" => !strip_sql_comments(sql).contains('='),
        "WITH" => {
            sql_has_word(sql, "SELECT")
                && !["INSERT", "UPDATE", "DELETE", "REPLACE"]
                    .iter()
                    .any(|w| sql_has_word(sql, w))
        }
        _ => false,
    }
}

/// 危險寫入判定：DROP / 無 WHERE 的 DELETE/UPDATE / TRUNCATE 類
/// 回傳 Some(強警告文字) 表示需強警告核准。
pub fn danger_warning(sql: &str) -> Option<String> {
    let kw = sql_first_keyword(sql);
    match kw.as_str() {
        "DROP" => Some("⚠️ 這是 DROP：會永久刪除整張表/索引與其中全部資料，無法復原。".into()),
        "DELETE" if !sql_has_word(sql, "WHERE") => {
            Some("⚠️ 這是沒有 WHERE 的 DELETE：會刪光整張表的全部資料列。".into())
        }
        "UPDATE" if !sql_has_word(sql, "WHERE") => {
            Some("⚠️ 這是沒有 WHERE 的 UPDATE：會改寫整張表的全部資料列。".into())
        }
        "ALTER" if sql_has_word(sql, "DROP") => {
            Some("⚠️ 這是 ALTER … DROP：會永久移除欄位與其中資料。".into())
        }
        "VACUUM" | "REINDEX" => None,
        _ => None,
    }
}

// =====================================================================
// 使用者資料庫（workspace/databases/*.db）
// =====================================================================

pub fn databases_dir(home: &Path) -> PathBuf {
    home.join("workspace/databases")
}

pub fn valid_db_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        && !name.starts_with('-')
}

pub fn db_path(home: &Path, name: &str) -> Result<PathBuf, String> {
    if !valid_db_name(name) {
        return Err(format!(
            "資料庫名稱「{}」不合法：只能用英數、-、_，長度 1-64（檔名 workspace/databases/<名稱>.db）",
            name
        ));
    }
    Ok(databases_dir(home).join(format!("{}.db", name)))
}

pub fn list_databases(home: &Path) -> Result<Vec<Value>, String> {
    let dir = databases_dir(home);
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for e in rd.flatten() {
            let p = e.path();
            let fname = e.file_name().to_string_lossy().to_string();
            if let Some(name) = fname.strip_suffix(".db") {
                if valid_db_name(name) {
                    let size = e.metadata().map(|m| m.len()).unwrap_or(0);
                    // 表格數（唯讀開；失敗誠實標 error，不假裝空）
                    let (tables, error) = match schema_of(&p) {
                        Ok(s) => (s["tables"].as_array().map(|a| a.len()).unwrap_or(0), String::new()),
                        Err(e) => (0, e),
                    };
                    out.push(json!({
                        "name": name,
                        "path": format!("workspace/databases/{}", fname),
                        "size": size,
                        "tables": tables,
                        "error": error,
                    }));
                }
            }
        }
    }
    out.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    Ok(out)
}

/// schema：表格清單＋欄位＋筆數（唯讀連線）
pub fn schema_of(path: &Path) -> Result<Value, String> {
    let conn = Conn::open(path, true)?;
    schema_of_conn(&conn)
}

pub fn schema_of_conn(conn: &Conn) -> Result<Value, String> {
    let tables = conn.query(
        "SELECT name, sql FROM sqlite_master WHERE type='table' AND name NOT LIKE 'sqlite_%' ORDER BY name",
        &Value::Null,
        200,
    )?;
    let mut out = Vec::new();
    if let Some(rows) = tables["rows"].as_array() {
        for r in rows {
            let name = r["name"].as_str().unwrap_or("").to_string();
            let cols = conn.query(
                &format!("PRAGMA table_info({})", quote_ident(&name)),
                &Value::Null,
                200,
            )?;
            let count = conn
                .query(
                    &format!("SELECT COUNT(*) AS n FROM {}", quote_ident(&name)),
                    &Value::Null,
                    1,
                )
                .ok()
                .and_then(|v| v["rows"][0]["n"].as_i64())
                .unwrap_or(0);
            let columns: Vec<Value> = cols["rows"]
                .as_array()
                .map(|rows| {
                    rows.iter()
                        .map(|c| {
                            json!({
                                "name": c["name"],
                                "type": c["type"],
                                "notNull": c["notnull"].as_i64().unwrap_or(0) != 0,
                                "default": c["dflt_value"],
                                "primaryKey": c["pk"].as_i64().unwrap_or(0) != 0,
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
            out.push(json!({
                "name": name,
                "columns": columns,
                "rowCount": count,
                "sql": r["sql"],
            }));
        }
    }
    Ok(json!({"tables": out}))
}

pub fn quote_ident(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

pub fn valid_ident(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name.chars().next().map(|c| c.is_ascii_alphabetic() || c == '_').unwrap_or(false)
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// 建立資料庫（可帶建表 DDL 清單，一次一句，交易內全有全無）
pub fn create_database(home: &Path, name: &str, ddl: &[String]) -> Result<Value, String> {
    let path = db_path(home, name)?;
    if path.exists() {
        return Err(format!("資料庫「{}」已存在（workspace/databases/{}.db），不覆寫", name, name));
    }
    let conn = Conn::open(&path, false)?;
    let result = conn.transaction(|c| {
        for stmt in ddl {
            let kw = sql_first_keyword(stmt);
            if !["CREATE", "INSERT"].contains(&kw.as_str()) {
                return Err(format!("建庫 DDL 只允許 CREATE / INSERT 種子資料，收到「{}」", kw));
            }
            c.exec_simple(stmt)?;
        }
        Ok(())
    });
    if let Err(e) = result {
        drop(conn);
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(path.with_extension("db-wal"));
        let _ = std::fs::remove_file(path.with_extension("db-shm"));
        return Err(e);
    }
    let schema = schema_of_conn(&conn)?;
    Ok(json!({
        "ok": true,
        "name": name,
        "path": format!("workspace/databases/{}.db", name),
        "schema": schema,
    }))
}

/// 唯讀查詢（db_query / UI 查詢框）：唯讀連線＋唯讀 SQL 雙重把關
pub fn db_query(home: &Path, name: &str, sql: &str, params: &Value, max_rows: usize) -> Result<Value, String> {
    if !is_readonly_sql(sql) {
        return Err(format!(
            "唯讀查詢只允許 SELECT / WITH…SELECT / EXPLAIN / PRAGMA（讀），收到「{}」。寫入請用 db_execute（會跳核准卡）。",
            sql_first_keyword(sql)
        ));
    }
    let path = db_path(home, name)?;
    let conn = Conn::open(&path, true)?;
    let mut r = conn.query(sql, params, max_rows)?;
    r["database"] = json!(name);
    r["readonly"] = json!(true);
    Ok(r)
}

/// 寫入執行（呼叫端負責核准卡；此處只做引擎執行）
pub fn db_execute(home: &Path, name: &str, sql: &str, params: &Value) -> Result<Value, String> {
    let path = db_path(home, name)?;
    if !path.exists() {
        return Err(format!("資料庫「{}」不存在，先用 db_create 建立", name));
    }
    let conn = Conn::open(&path, false)?;
    let mut r = conn.run(sql, params, 200)?;
    r["database"] = json!(name);
    r["readonly"] = json!(false);
    Ok(r)
}

/// 匯出 CSV（唯讀查詢或整表；正確跳脫引號/逗號/換行，blob 以 base64: 前綴）
pub fn export_csv(home: &Path, name: &str, sql: &str, params: &Value) -> Result<String, String> {
    let result = db_query(home, name, sql, params, 1000)?;
    Ok(rows_to_csv(&result))
}

pub fn rows_to_csv(result: &Value) -> String {
    let columns: Vec<String> = result["columns"]
        .as_array()
        .map(|a| a.iter().map(|c| c.as_str().unwrap_or("").to_string()).collect())
        .unwrap_or_default();
    let esc = |s: &str| -> String {
        if s.contains([',', '"', '\n', '\r']) {
            format!("\"{}\"", s.replace('"', "\"\""))
        } else {
            s.to_string()
        }
    };
    let mut out = String::from("\u{feff}"); // UTF-8 BOM，Excel 開繁中不亂碼
    out.push_str(&columns.iter().map(|c| esc(c)).collect::<Vec<_>>().join(","));
    out.push_str("\r\n");
    if let Some(rows) = result["rows"].as_array() {
        for row in rows {
            let cells: Vec<String> = columns
                .iter()
                .map(|c| {
                    let v = &row[c];
                    match v {
                        Value::Null => String::new(),
                        Value::String(s) => esc(s),
                        Value::Object(o) if o.contains_key("$blob") => {
                            esc(&format!("base64:{}", o["$blob"].as_str().unwrap_or("")))
                        }
                        other => esc(&other.to_string()),
                    }
                })
                .collect();
            out.push_str(&cells.join(","));
            out.push_str("\r\n");
        }
    }
    out
}

// =====================================================================
// Spaces 結構化資料層（manifest：tables + actions）
// =====================================================================

/// space 路徑驗證（與 app::validate_space_state_path 同規則，v13 自含一份）
pub fn validate_space_path(rel: &str) -> Result<(), String> {
    let lower = rel.to_lowercase();
    if rel.contains("..")
        || rel.contains('\\')
        || rel.starts_with('/')
        || !rel.starts_with("workspace/spaces/")
        || !(lower.ends_with(".html") || lower.ends_with(".htm"))
    {
        return Err(format!(
            "space 路徑不合法「{}」：只允許 workspace/spaces/ 下的 .html space",
            rel
        ));
    }
    Ok(())
}

/// sidecar 目錄：workspace/spaces/foo.html → workspace/spaces/foo.space/
/// （manifest space.json ＋ data.db 都在裡面，跟著 space 一起備份/快照）
pub fn space_sidecar_dir(home: &Path, rel: &str) -> Result<PathBuf, String> {
    validate_space_path(rel)?;
    let p = home.join(rel);
    let stem = p
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    if stem.is_empty() {
        return Err("space 檔名不合法".into());
    }
    let parent = p.parent().map(|x| x.to_path_buf()).unwrap_or_else(|| home.to_path_buf());
    Ok(parent.join(format!("{}.space", stem)))
}

pub fn space_db_path(home: &Path, rel: &str) -> Result<PathBuf, String> {
    Ok(space_sidecar_dir(home, rel)?.join("data.db"))
}

pub fn space_manifest_path(home: &Path, rel: &str) -> Result<PathBuf, String> {
    Ok(space_sidecar_dir(home, rel)?.join("space.json"))
}

pub fn load_manifest(home: &Path, rel: &str) -> Result<Option<Value>, String> {
    let p = space_manifest_path(home, rel)?;
    if !p.exists() {
        return Ok(None);
    }
    let text = std::fs::read_to_string(&p).map_err(|e| format!("讀 space manifest 失敗：{}", e))?;
    let v: Value = serde_json::from_str(&text).map_err(|e| format!("space manifest 解析失敗：{}", e))?;
    Ok(Some(v))
}

fn column_ddl(col: &Value) -> Result<String, String> {
    let name = col["name"].as_str().unwrap_or("");
    if !valid_ident(name) {
        return Err(format!("欄位名稱「{}」不合法（英數底線、字母開頭）", name));
    }
    let ty = col["type"].as_str().unwrap_or("text").to_lowercase();
    let sql_ty = match ty.as_str() {
        "integer" | "int" => "INTEGER",
        "real" | "float" | "number" => "REAL",
        "text" | "string" => "TEXT",
        "boolean" | "bool" => "INTEGER",
        "blob" => "BLOB",
        other => return Err(format!("欄位「{}」型別「{}」不支援（integer/real/text/boolean/blob）", name, other)),
    };
    let mut ddl = format!("{} {}", quote_ident(name), sql_ty);
    if col["primaryKey"].as_bool().unwrap_or(false) {
        ddl.push_str(" PRIMARY KEY");
        if col["autoIncrement"].as_bool().unwrap_or(false) && sql_ty == "INTEGER" {
            ddl.push_str(" AUTOINCREMENT");
        }
    }
    if col["required"].as_bool().unwrap_or(false) && !col["primaryKey"].as_bool().unwrap_or(false) {
        ddl.push_str(" NOT NULL");
    }
    if col["unique"].as_bool().unwrap_or(false) {
        ddl.push_str(" UNIQUE");
    }
    if let Some(d) = col.get("default") {
        match d {
            Value::Number(n) => ddl.push_str(&format!(" DEFAULT {}", n)),
            Value::String(s) => ddl.push_str(&format!(" DEFAULT '{}'", s.replace('\'', "''"))),
            Value::Bool(b) => ddl.push_str(&format!(" DEFAULT {}", if *b { 1 } else { 0 })),
            _ => {}
        }
    }
    Ok(ddl)
}

/// 驗證 manifest 形狀（tables/actions/params），回傳正規化後 manifest
pub fn validate_manifest(manifest: &Value) -> Result<Value, String> {
    let tables = manifest["tables"]
        .as_array()
        .ok_or("manifest 需要 tables 陣列（每張表 name + columns）")?;
    if tables.is_empty() || tables.len() > 32 {
        return Err("manifest tables 需 1-32 張表".into());
    }
    let mut table_names: Vec<String> = Vec::new();
    for t in tables {
        let name = t["name"].as_str().unwrap_or("");
        if !valid_ident(name) {
            return Err(format!("資料表名稱「{}」不合法", name));
        }
        if table_names.contains(&name.to_string()) {
            return Err(format!("資料表「{}」重複宣告", name));
        }
        table_names.push(name.to_string());
        let cols = t["columns"].as_array().ok_or(format!("表「{}」需要 columns 陣列", name))?;
        if cols.is_empty() || cols.len() > 64 {
            return Err(format!("表「{}」columns 需 1-64 欄", name));
        }
        let mut seen: Vec<String> = Vec::new();
        for c in cols {
            column_ddl(c)?;
            let cn = c["name"].as_str().unwrap_or("").to_string();
            if seen.contains(&cn) {
                return Err(format!("表「{}」欄位「{}」重複", name, cn));
            }
            seen.push(cn);
        }
    }
    let actions = manifest["actions"].as_array().cloned().unwrap_or_default();
    if actions.len() > 64 {
        return Err("manifest actions 最多 64 個".into());
    }
    let mut action_names: Vec<String> = Vec::new();
    for a in &actions {
        let name = a["name"].as_str().unwrap_or("");
        if !valid_ident(name) {
            return Err(format!("action 名稱「{}」不合法", name));
        }
        if action_names.contains(&name.to_string()) {
            return Err(format!("action「{}」重複宣告", name));
        }
        action_names.push(name.to_string());
        let kind = a["kind"].as_str().unwrap_or("");
        if !["insert", "update", "delete", "query"].contains(&kind) {
            return Err(format!("action「{}」kind「{}」不支援（insert/update/delete/query）", name, kind));
        }
        let table = a["table"].as_str().unwrap_or("");
        let has_sql = a["sql"].as_str().map(|s| !s.trim().is_empty()).unwrap_or(false);
        if kind == "query" && has_sql {
            if !is_readonly_sql(a["sql"].as_str().unwrap_or("")) {
                return Err(format!("action「{}」的 sql 必須是唯讀查詢（SELECT）", name));
            }
        } else if !table_names.contains(&table.to_string()) {
            return Err(format!("action「{}」指向未宣告的表「{}」", name, table));
        }
        if let Some(params) = a["params"].as_array() {
            for p in params {
                let pn = p["name"].as_str().unwrap_or("");
                if !valid_ident(pn) {
                    return Err(format!("action「{}」參數名稱「{}」不合法", name, pn));
                }
                let pt = p["type"].as_str().unwrap_or("text");
                if !["text", "integer", "real", "boolean"].contains(&pt) {
                    return Err(format!("action「{}」參數「{}」型別「{}」不支援", name, pn, pt));
                }
            }
        }
    }
    Ok(json!({
        "version": 1,
        "tables": tables,
        "actions": actions,
    }))
}

/// 套用資料層到 space：建表（既有表補缺欄）、寫 manifest、回傳資訊。
/// 既有 space 加資料層與新建 space 共用此路徑。
pub fn apply_space_data(home: &Path, rel: &str, manifest: &Value) -> Result<Value, String> {
    let manifest = validate_manifest(manifest)?;
    let sidecar = space_sidecar_dir(home, rel)?;
    std::fs::create_dir_all(&sidecar).map_err(|e| format!("建立 space 資料目錄失敗：{}", e))?;
    let db = sidecar.join("data.db");
    let conn = Conn::open(&db, false)?;
    conn.transaction(|c| {
        for t in manifest["tables"].as_array().unwrap() {
            let name = t["name"].as_str().unwrap_or("");
            let cols: Vec<String> = t["columns"]
                .as_array()
                .unwrap()
                .iter()
                .map(column_ddl)
                .collect::<Result<_, _>>()?;
            c.exec_simple(&format!(
                "CREATE TABLE IF NOT EXISTS {} ({})",
                quote_ident(name),
                cols.join(", ")
            ))?;
            // 既有表補缺欄（schema 演進不刪欄、不改型別）
            let existing = c.query(&format!("PRAGMA table_info({})", quote_ident(name)), &Value::Null, 200)?;
            let have: Vec<String> = existing["rows"]
                .as_array()
                .map(|rows| rows.iter().map(|r| r["name"].as_str().unwrap_or("").to_string()).collect())
                .unwrap_or_default();
            for col in t["columns"].as_array().unwrap() {
                let cn = col["name"].as_str().unwrap_or("");
                if !have.contains(&cn.to_string()) {
                    if col["primaryKey"].as_bool().unwrap_or(false) {
                        return Err(format!(
                            "表「{}」已存在且缺主鍵欄「{}」，無法自動補（請建新表或手動處理）",
                            name, cn
                        ));
                    }
                    // ALTER ADD 不能帶 NOT NULL 無 default / UNIQUE，放寬後補
                    let mut relaxed = col.clone();
                    relaxed["required"] = json!(false);
                    relaxed["unique"] = json!(false);
                    c.exec_simple(&format!(
                        "ALTER TABLE {} ADD COLUMN {}",
                        quote_ident(name),
                        column_ddl(&relaxed)?
                    ))?;
                }
            }
        }
        Ok(())
    })?;
    conn.checkpoint();
    drop(conn);
    let manifest_path = sidecar.join("space.json");
    util::atomic_write(
        &manifest_path,
        serde_json::to_string_pretty(&manifest).unwrap_or_default().as_bytes(),
    )
    .map_err(|e| format!("寫 space manifest 失敗：{}", e))?;
    space_data_info(home, rel)
}

/// space 資料層資訊：manifest + 每表筆數（無資料層回 hasData=false）
pub fn space_data_info(home: &Path, rel: &str) -> Result<Value, String> {
    validate_space_path(rel)?;
    match load_manifest(home, rel)? {
        None => Ok(json!({"path": rel, "hasData": false, "tables": [], "actions": []})),
        Some(manifest) => {
            let db = space_db_path(home, rel)?;
            let schema = if db.exists() {
                schema_of(&db).unwrap_or_else(|e| json!({"tables": [], "error": e}))
            } else {
                json!({"tables": []})
            };
            Ok(json!({
                "path": rel,
                "hasData": true,
                "manifest": manifest,
                "tables": schema["tables"],
                "actions": manifest["actions"],
                "dbPath": format!("{}/data.db",
                    rel.trim_end_matches(".html").trim_end_matches(".htm").to_string() + ".space"),
            }))
        }
    }
}

fn manifest_table<'a>(manifest: &'a Value, table: &str) -> Result<&'a Value, String> {
    manifest["tables"]
        .as_array()
        .and_then(|ts| ts.iter().find(|t| t["name"].as_str() == Some(table)))
        .ok_or_else(|| format!("space 未宣告資料表「{}」（先 space_data_define 建表）", table))
}

fn table_columns(table: &Value) -> Vec<Value> {
    table["columns"].as_array().cloned().unwrap_or_default()
}

/// 依欄位宣告驗證並轉型一筆 record（create/update 共用）
fn validate_record(table: &Value, record: &Value, partial: bool) -> Result<Vec<(String, Value)>, String> {
    let obj = record
        .as_object()
        .ok_or("record 必須是物件（欄位名 → 值）")?;
    let cols = table_columns(table);
    let mut out: Vec<(String, Value)> = Vec::new();
    for (k, v) in obj {
        let col = cols
            .iter()
            .find(|c| c["name"].as_str() == Some(k.as_str()))
            .ok_or_else(|| format!("表「{}」沒有欄位「{}」", table["name"].as_str().unwrap_or(""), k))?;
        out.push((k.clone(), coerce_value(col, v)?));
    }
    if !partial {
        for col in &cols {
            let name = col["name"].as_str().unwrap_or("");
            let auto = col["primaryKey"].as_bool().unwrap_or(false)
                && col["autoIncrement"].as_bool().unwrap_or(false);
            if col["required"].as_bool().unwrap_or(false)
                && !auto
                && !obj.contains_key(name)
                && col.get("default").is_none()
            {
                return Err(format!("缺少必填欄位「{}」", name));
            }
        }
    }
    if out.is_empty() {
        return Err("record 沒有任何欄位".into());
    }
    Ok(out)
}

fn coerce_value(col: &Value, v: &Value) -> Result<Value, String> {
    let name = col["name"].as_str().unwrap_or("");
    if v.is_null() {
        if col["required"].as_bool().unwrap_or(false) {
            return Err(format!("欄位「{}」必填，不可為 null", name));
        }
        return Ok(Value::Null);
    }
    let ty = col["type"].as_str().unwrap_or("text");
    match ty {
        "integer" | "int" => v
            .as_i64()
            .map(|i| json!(i))
            .ok_or_else(|| format!("欄位「{}」需要整數，收到 {}", name, v)),
        "real" | "float" | "number" => v
            .as_f64()
            .and_then(serde_json::Number::from_f64)
            .map(Value::Number)
            .ok_or_else(|| format!("欄位「{}」需要數字，收到 {}", name, v)),
        "boolean" | "bool" => v
            .as_bool()
            .map(|b| json!(if b { 1 } else { 0 }))
            .ok_or_else(|| format!("欄位「{}」需要布林值，收到 {}", name, v)),
        "blob" => Ok(v.clone()),
        _ => v
            .as_str()
            .map(|s| {
                let max = col["maxLength"].as_u64().unwrap_or(10000) as usize;
                if s.chars().count() > max {
                    // 超長在下方統一報錯，這裡先原樣回傳由長度檢查攔
                    json!(s)
                } else {
                    json!(s)
                }
            })
            .ok_or_else(|| format!("欄位「{}」需要文字，收到 {}", name, v)),
    }
    .and_then(|val| {
        if let (Some(s), Some(max)) = (val.as_str(), col["maxLength"].as_u64()) {
            if s.chars().count() > max as usize {
                return Err(format!("欄位「{}」超過 maxLength {}", name, max));
            }
        }
        if let Some(n) = val.as_f64() {
            if let Some(min) = col["min"].as_f64() {
                if n < min {
                    return Err(format!("欄位「{}」小於 min {}", name, min));
                }
            }
            if let Some(max) = col["max"].as_f64() {
                if n > max {
                    return Err(format!("欄位「{}」大於 max {}", name, max));
                }
            }
        }
        Ok(val)
    })
}

fn open_space_conn(home: &Path, rel: &str, readonly: bool) -> Result<(Value, Conn), String> {
    let manifest = load_manifest(home, rel)?
        .ok_or_else(|| format!("space「{}」尚無資料層（先用 space_data_define 或 space_create 帶 manifest 建表）", rel))?;
    let db = space_db_path(home, rel)?;
    let conn = Conn::open(&db, readonly)?;
    Ok((manifest, conn))
}

/// records 查詢：where 等值條件（參數綁定）、orderBy 欄位驗證、limit/offset
pub fn records_query(
    home: &Path,
    rel: &str,
    table: &str,
    where_obj: &Value,
    order_by: &str,
    limit: usize,
    offset: usize,
) -> Result<Value, String> {
    let (manifest, conn) = open_space_conn(home, rel, true)?;
    let t = manifest_table(&manifest, table)?;
    let cols = table_columns(t);
    let mut sql = format!("SELECT * FROM {}", quote_ident(table));
    let mut params: Vec<Value> = Vec::new();
    if let Some(obj) = where_obj.as_object() {
        let mut conds: Vec<String> = Vec::new();
        for (k, v) in obj {
            if !cols.iter().any(|c| c["name"].as_str() == Some(k.as_str())) {
                return Err(format!("表「{}」沒有欄位「{}」", table, k));
            }
            if v.is_null() {
                conds.push(format!("{} IS NULL", quote_ident(k)));
            } else {
                conds.push(format!("{} = ?", quote_ident(k)));
                params.push(v.clone());
            }
        }
        if !conds.is_empty() {
            sql.push_str(&format!(" WHERE {}", conds.join(" AND ")));
        }
    }
    if !order_by.trim().is_empty() {
        let parts: Vec<&str> = order_by.split_whitespace().collect();
        let field = parts.first().copied().unwrap_or("");
        if !cols.iter().any(|c| c["name"].as_str() == Some(field)) {
            return Err(format!("orderBy 欄位「{}」不在表「{}」宣告內", field, table));
        }
        let dir = if parts.get(1).map(|d| d.eq_ignore_ascii_case("desc")).unwrap_or(false) {
            "DESC"
        } else {
            "ASC"
        };
        sql.push_str(&format!(" ORDER BY {} {}", quote_ident(field), dir));
    }
    sql.push_str(&format!(" LIMIT {} OFFSET {}", limit.clamp(1, 1000), offset));
    let mut r = conn.query(&sql, &Value::Array(params), limit.clamp(1, 1000))?;
    r["table"] = json!(table);
    Ok(r)
}

pub fn records_create(home: &Path, rel: &str, table: &str, record: &Value) -> Result<Value, String> {
    let (manifest, conn) = open_space_conn(home, rel, false)?;
    let t = manifest_table(&manifest, table)?.clone();
    let fields = validate_record(&t, record, false)?;
    let names: Vec<String> = fields.iter().map(|(n, _)| quote_ident(n)).collect();
    let marks: Vec<String> = fields.iter().map(|_| "?".to_string()).collect();
    let params: Vec<Value> = fields.into_iter().map(|(_, v)| v).collect();
    let r = conn.run(
        &format!("INSERT INTO {} ({}) VALUES ({})", quote_ident(table), names.join(", "), marks.join(", ")),
        &Value::Array(params),
        1,
    )?;
    let id = r["lastInsertRowid"].as_i64().unwrap_or(0);
    let created = records_query(home, rel, table, &json!({"id": id}), "", 1, 0)
        .ok()
        .map(|q| q["rows"][0].clone())
        .unwrap_or(Value::Null);
    Ok(json!({"ok": true, "table": table, "id": id, "record": created}))
}

pub fn records_update(home: &Path, rel: &str, table: &str, id: i64, record: &Value) -> Result<Value, String> {
    let (manifest, conn) = open_space_conn(home, rel, false)?;
    let t = manifest_table(&manifest, table)?.clone();
    let fields = validate_record(&t, record, true)?;
    let sets: Vec<String> = fields.iter().map(|(n, _)| format!("{} = ?", quote_ident(n))).collect();
    let mut params: Vec<Value> = fields.into_iter().map(|(_, v)| v).collect();
    params.push(json!(id));
    let r = conn.run(
        &format!("UPDATE {} SET {} WHERE \"id\" = ?", quote_ident(table), sets.join(", ")),
        &Value::Array(params),
        1,
    )?;
    if r["changes"].as_i64().unwrap_or(0) == 0 {
        return Err(format!("表「{}」找不到 id={} 的資料列", table, id));
    }
    let updated = records_query(home, rel, table, &json!({"id": id}), "", 1, 0)
        .ok()
        .map(|q| q["rows"][0].clone())
        .unwrap_or(Value::Null);
    Ok(json!({"ok": true, "table": table, "id": id, "record": updated}))
}

pub fn records_delete(home: &Path, rel: &str, table: &str, id: i64) -> Result<Value, String> {
    let (manifest, conn) = open_space_conn(home, rel, false)?;
    manifest_table(&manifest, table)?;
    let r = conn.run(
        &format!("DELETE FROM {} WHERE \"id\" = ?", quote_ident(table)),
        &json!([id]),
        1,
    )?;
    if r["changes"].as_i64().unwrap_or(0) == 0 {
        return Err(format!("表「{}」找不到 id={} 的資料列", table, id));
    }
    Ok(json!({"ok": true, "table": table, "id": id, "deleted": true}))
}

/// action 是否寫入（權限閘門用：讀放行、寫走 space ask/deny）
pub fn action_is_write(manifest: &Value, action_name: &str) -> Result<bool, String> {
    let a = manifest["actions"]
        .as_array()
        .and_then(|xs| xs.iter().find(|x| x["name"].as_str() == Some(action_name)))
        .ok_or_else(|| format!("space 未宣告 action「{}」", action_name))?;
    Ok(a["kind"].as_str().unwrap_or("query") != "query")
}

fn validate_action_params(action: &Value, params: &Value) -> Result<Value, String> {
    let declared = action["params"].as_array().cloned().unwrap_or_default();
    let obj = params.as_object().cloned().unwrap_or_default();
    let mut out = serde_json::Map::new();
    for p in &declared {
        let name = p["name"].as_str().unwrap_or("");
        match obj.get(name) {
            Some(v) if !v.is_null() => {
                let col_like = json!({
                    "name": name, "type": p["type"], "required": p["required"],
                    "maxLength": p["maxLength"], "min": p["min"], "max": p["max"],
                });
                out.insert(name.to_string(), coerce_value(&col_like, v)?);
            }
            _ => {
                if p["required"].as_bool().unwrap_or(false) {
                    return Err(format!(
                        "action「{}」缺少必填參數「{}」",
                        action["name"].as_str().unwrap_or(""),
                        name
                    ));
                }
                if let Some(d) = p.get("default") {
                    out.insert(name.to_string(), d.clone());
                }
            }
        }
    }
    for k in obj.keys() {
        if !declared.iter().any(|p| p["name"].as_str() == Some(k.as_str())) {
            return Err(format!(
                "action「{}」不接受未宣告參數「{}」",
                action["name"].as_str().unwrap_or(""),
                k
            ));
        }
    }
    Ok(Value::Object(out))
}

/// 執行宣告好的 action（bridge 與 agent 共用同一路徑；權限由呼叫端閘門）
pub fn invoke_action(home: &Path, rel: &str, action_name: &str, params: &Value) -> Result<Value, String> {
    let manifest = load_manifest(home, rel)?
        .ok_or_else(|| format!("space「{}」尚無資料層", rel))?;
    let action = manifest["actions"]
        .as_array()
        .and_then(|xs| xs.iter().find(|x| x["name"].as_str() == Some(action_name)))
        .cloned()
        .ok_or_else(|| format!("space 未宣告 action「{}」", action_name))?;
    let params = validate_action_params(&action, params)?;
    let kind = action["kind"].as_str().unwrap_or("query");
    let table = action["table"].as_str().unwrap_or("");
    match kind {
        "insert" => records_create(home, rel, table, &params),
        "update" => {
            let id = params["id"]
                .as_i64()
                .ok_or_else(|| format!("action「{}」update 需要 id 參數", action_name))?;
            let mut rec = params.clone();
            if let Some(o) = rec.as_object_mut() {
                o.remove("id");
            }
            records_update(home, rel, table, id, &rec)
        }
        "delete" => {
            let id = params["id"]
                .as_i64()
                .ok_or_else(|| format!("action「{}」delete 需要 id 參數", action_name))?;
            records_delete(home, rel, table, id)
        }
        "query" => {
            if let Some(sql) = action["sql"].as_str().filter(|s| !s.trim().is_empty()) {
                if !is_readonly_sql(sql) {
                    return Err(format!("action「{}」的 sql 不是唯讀查詢，已拒絕", action_name));
                }
                let db = space_db_path(home, rel)?;
                let conn = Conn::open(&db, true)?;
                let limit = action["limit"].as_u64().unwrap_or(200) as usize;
                let mut r = conn.query(sql, &params, limit)?;
                r["action"] = json!(action_name);
                Ok(r)
            } else {
                // 表查詢：params 中與欄位同名者作等值條件
                let t = manifest_table(&manifest, table)?;
                let cols = table_columns(t);
                let mut where_obj = serde_json::Map::new();
                if let Some(obj) = params.as_object() {
                    for (k, v) in obj {
                        if cols.iter().any(|c| c["name"].as_str() == Some(k.as_str())) {
                            where_obj.insert(k.clone(), v.clone());
                        }
                    }
                }
                let order = action["orderBy"].as_str().unwrap_or("");
                let limit = action["limit"].as_u64().unwrap_or(200) as usize;
                let mut r = records_query(home, rel, table, &Value::Object(where_obj), order, limit, 0)?;
                r["action"] = json!(action_name);
                Ok(r)
            }
        }
        other => Err(format!("action kind「{}」不支援", other)),
    }
}

/// Space action bridge 協定解析（UI parent 端同形狀）：
/// space 送 {meowse:"space-action", id, action, params?}；不接受自報 path。
pub fn space_action_bridge_op(msg: &Value) -> Result<(String, String, Value), String> {
    if msg["meowse"].as_str() != Some("space-action") {
        return Err("不是 space-action bridge 訊息".into());
    }
    let id = msg["id"].as_str().unwrap_or("");
    if id.is_empty() || id.len() > 128 {
        return Err("bridge 訊息缺 request id".into());
    }
    let action = msg["action"].as_str().unwrap_or("");
    if !valid_ident(action) {
        return Err(format!("bridge action「{}」不合法", action));
    }
    let params = msg.get("params").cloned().unwrap_or(json!({}));
    if !params.is_object() {
        return Err("bridge params 必須是物件".into());
    }
    Ok((id.to_string(), action.to_string(), params))
}

// =====================================================================
// 範例 space：記帳（頁面新增 → agent 統計 → 頁面讀到更新）
// =====================================================================

pub const EXAMPLE_SPACE_PATH: &str = "workspace/spaces/expense-tracker.html";

pub fn example_manifest() -> Value {
    json!({
        "version": 1,
        "tables": [{
            "name": "expenses",
            "columns": [
                {"name": "id", "type": "integer", "primaryKey": true, "autoIncrement": true},
                {"name": "item", "type": "text", "required": true, "maxLength": 80},
                {"name": "amount", "type": "real", "required": true, "min": 0},
                {"name": "category", "type": "text", "required": false, "maxLength": 40, "default": "一般"},
                {"name": "created_at", "type": "text", "required": false}
            ]
        }],
        "actions": [
            {"name": "add_expense", "kind": "insert", "table": "expenses",
             "params": [
                {"name": "item", "type": "text", "required": true, "maxLength": 80},
                {"name": "amount", "type": "real", "required": true, "min": 0},
                {"name": "category", "type": "text", "required": false, "maxLength": 40}
             ]},
            {"name": "list_expenses", "kind": "query", "table": "expenses",
             "orderBy": "id desc", "limit": 100, "params": []},
            {"name": "expense_total", "kind": "query",
             "sql": "SELECT COUNT(*) AS count, COALESCE(SUM(amount), 0) AS total FROM expenses",
             "params": []},
            {"name": "delete_expense", "kind": "delete", "table": "expenses",
             "params": [{"name": "id", "type": "integer", "required": true}]}
        ]
    })
}

pub fn example_space_html() -> &'static str {
    r#"<!DOCTYPE html>
<html lang="zh-Hant"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>記帳範例</title>
<style>
body{font-family:system-ui,-apple-system,"Segoe UI",sans-serif;margin:0;padding:20px;background:#fafafa;color:#1a1a1a}
h1{font-size:20px;margin:0 0 4px}.sub{color:#666;font-size:13px;margin-bottom:16px}
.card{background:#fff;border:1px solid #e5e5e5;border-radius:12px;padding:16px;margin-bottom:14px}
.row{display:flex;gap:8px;flex-wrap:wrap}input{padding:8px 10px;border:1px solid #ccc;border-radius:8px;font-size:14px}
button{padding:8px 16px;border:0;border-radius:8px;background:#1a1a1a;color:#fff;cursor:pointer;font-size:14px}
table{width:100%;border-collapse:collapse;font-size:14px}td,th{text-align:left;padding:7px 4px;border-bottom:1px solid #eee}
.total{font-size:22px;font-weight:650}.err{color:#b3261e;font-size:13px;min-height:18px}
</style></head><body>
<h1>記帳範例</h1>
<div class="sub">Space 資料層範例：資料存在這個 space 專屬的 SQLite（data.db），agent 也能用 space_records_query 讀寫同一份資料。</div>
<div class="card"><div class="total" id="total">—</div><div class="sub" id="count"></div></div>
<div class="card"><div class="row">
<input id="item" placeholder="項目（如 午餐）" maxlength="80">
<input id="amount" placeholder="金額" type="number" min="0" step="any" style="width:110px">
<input id="category" placeholder="分類" maxlength="40" style="width:110px">
<button id="add">新增</button></div><div class="err" id="err"></div></div>
<div class="card"><table><thead><tr><th>項目</th><th>分類</th><th>金額</th><th></th></tr></thead>
<tbody id="rows"></tbody></table></div>
<script>
let seq = 0; const pending = {};
function call(action, params) {
  return new Promise((resolve, reject) => {
    const id = "req-" + (++seq);
    pending[id] = { resolve, reject };
    parent.postMessage({ meowse: "space-action", id, action, params: params || {} }, "*");
    setTimeout(() => { if (pending[id]) { delete pending[id]; reject(new Error("bridge 逾時")); } }, 15000);
  });
}
addEventListener("message", (e) => {
  const d = e.data || {};
  if (d.meowse !== "space-action-result" || !pending[d.id]) return;
  const p = pending[d.id]; delete pending[d.id];
  if (d.ok) p.resolve(d.result); else p.reject(new Error(d.error || "失敗"));
});
const esc = (s) => String(s == null ? "" : s).replace(/[&<>"']/g, (c) => ({"&":"&amp;","<":"&lt;",">":"&gt;",'"':"&quot;","'":"&#39;"}[c]));
async function refresh() {
  try {
    const list = await call("list_expenses", {});
    const total = await call("expense_total", {});
    const t = (total.rows && total.rows[0]) || { count: 0, total: 0 };
    document.getElementById("total").textContent = "NT$ " + Number(t.total).toLocaleString();
    document.getElementById("count").textContent = "共 " + t.count + " 筆";
    document.getElementById("rows").innerHTML = (list.rows || []).map((r) =>
      "<tr><td>" + esc(r.item) + "</td><td>" + esc(r.category || "") + "</td><td>" +
      Number(r.amount).toLocaleString() + "</td>" +
      '<td><button data-del="' + r.id + '" style="background:#eee;color:#333;padding:4px 10px">刪除</button></td></tr>'
    ).join("") || '<tr><td colspan="4" style="color:#888">尚無紀錄，新增第一筆吧</td></tr>';
    document.querySelectorAll("[data-del]").forEach((b) => b.onclick = async () => {
      await call("delete_expense", { id: Number(b.dataset.del) }); refresh();
    });
    document.getElementById("err").textContent = "";
  } catch (err) {
    document.getElementById("err").textContent = "讀取失敗：" + err.message;
  }
}
document.getElementById("add").onclick = async () => {
  const item = document.getElementById("item").value.trim();
  const amount = Number(document.getElementById("amount").value);
  const category = document.getElementById("category").value.trim();
  if (!item || !(amount >= 0)) {
    document.getElementById("err").textContent = "請填項目與金額";
    return;
  }
  try {
    await call("add_expense", { item, amount, category: category || "一般" });
    document.getElementById("item").value = "";
    document.getElementById("amount").value = "";
    refresh();
  } catch (err) {
    document.getElementById("err").textContent = "新增失敗：" + err.message;
  }
};
refresh();
</script></body></html>
"#
}

/// 種子範例 space（已存在不覆寫；SQLite 不可用時誠實跳過不擋啟動）
pub fn ensure_example_space(home: &Path) -> Result<bool, String> {
    let html_path = home.join(EXAMPLE_SPACE_PATH);
    if html_path.exists() {
        return Ok(false);
    }
    // 先確認 SQLite 可用，不可用就不種半套（doctor 會報修法）
    sqlite_version()?;
    if let Some(parent) = html_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    util::atomic_write(&html_path, example_space_html().as_bytes())
        .map_err(|e| e.to_string())?;
    apply_space_data(home, EXAMPLE_SPACE_PATH, &example_manifest())?;
    // 種子兩筆，讓使用者一打開就看到資料與統計
    let _ = records_create(home, EXAMPLE_SPACE_PATH, "expenses",
        &json!({"item": "範例：午餐", "amount": 120, "category": "飲食"}));
    let _ = records_create(home, EXAMPLE_SPACE_PATH, "expenses",
        &json!({"item": "範例：捷運", "amount": 30, "category": "交通"}));
    Ok(true)
}

/// 備份前 checkpoint 所有已知 .db（databases + space sidecars），
/// 讓單檔備份一致；回傳處理數量。
pub fn checkpoint_all(home: &Path) -> usize {
    let mut n = 0;
    let mut stack = vec![databases_dir(home), home.join("workspace/spaces")];
    while let Some(dir) = stack.pop() {
        if let Ok(rd) = std::fs::read_dir(&dir) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() {
                    stack.push(p);
                } else if p.extension().map(|x| x == "db").unwrap_or(false) {
                    checkpoint_file(&p);
                    n += 1;
                }
            }
        }
    }
    n
}
