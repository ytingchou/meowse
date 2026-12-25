// Phase3 拆分：自 src/v13.rs 機械搬移，行為不變。
#[allow(unused_imports)]
use super::*;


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
fn sqlite_library_candidates() -> Vec<String> {
    if let Ok(custom) = effects::env_var("MEOWSE_SQLITE_LIB") {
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


fn sqlite_missing_hint() -> String {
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


pub(super) fn sqlite_version() -> Result<String, String> {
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
                effects::ensure_dir_all(parent)
                    .map_err(|e| format!("建立資料庫目錄失敗：{}", e))?;
            }
        } else if !effects::path_exists(&(path)) {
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

    pub(super) fn exec_simple(&self, sql: &str) -> Result<Value, String> {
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
    pub(super) fn checkpoint(&self) {
        let _ = self.exec_simple("PRAGMA wal_checkpoint(TRUNCATE)");
    }
}


/// 對任意 .db 路徑 checkpoint（備份前用；失敗不擋備份，wal 檔另行處理）
pub(crate) fn checkpoint_file(path: &Path) {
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


pub(super) fn sql_first_keyword(sql: &str) -> String {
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

pub(super) fn databases_dir(home: &Path) -> PathBuf {
    home.join("workspace/databases")
}


pub(crate) fn valid_db_name(name: &str) -> bool {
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


pub(crate) fn list_databases(home: &Path) -> Result<Vec<Value>, String> {
    let dir = databases_dir(home);
    let mut out = Vec::new();
    if let Ok(rd) = effects::read_dir(&dir) {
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


pub(super) fn schema_of_conn(conn: &Conn) -> Result<Value, String> {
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


pub(crate) fn quote_ident(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}
