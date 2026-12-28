// Phase3 拆分：自 src/v13.rs 機械搬移，行為不變。
#[allow(unused_imports)]
use super::*;


pub(crate) fn valid_ident(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name.chars().next().map(|c| c.is_ascii_alphabetic() || c == '_').unwrap_or(false)
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}


/// 建立資料庫（可帶建表 DDL 清單，一次一句，交易內全有全無）
pub fn create_database(home: &Path, name: &str, ddl: &[String]) -> Result<Value, String> {
    let path = db_path(home, name)?;
    if effects::path_exists(&(path)) {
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
        let _ = effects::delete_file(&path);
        let _ = effects::delete_file(path.with_extension("db-wal"));
        let _ = effects::delete_file(path.with_extension("db-shm"));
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


/// 唯讀查詢（meowse_db_query / UI 查詢框）：唯讀連線＋唯讀 SQL 雙重把關
pub fn db_query(home: &Path, name: &str, sql: &str, params: &Value, max_rows: usize) -> Result<Value, String> {
    if !is_readonly_sql(sql) {
        return Err(format!(
            "唯讀查詢只允許 SELECT / WITH…SELECT / EXPLAIN / PRAGMA（讀），收到「{}」。寫入請用 meowse_db_execute（會跳核准卡）。",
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
    if !effects::path_exists(&(path)) {
        return Err(format!("資料庫「{}」不存在，先用 meowse_db_create 建立", name));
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


fn rows_to_csv(result: &Value) -> String {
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
pub(crate) fn validate_space_path(rel: &str) -> Result<(), String> {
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
fn space_sidecar_dir(home: &Path, rel: &str) -> Result<PathBuf, String> {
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


pub(crate) fn space_db_path(home: &Path, rel: &str) -> Result<PathBuf, String> {
    Ok(space_sidecar_dir(home, rel)?.join("data.db"))
}


pub(crate) fn space_manifest_path(home: &Path, rel: &str) -> Result<PathBuf, String> {
    Ok(space_sidecar_dir(home, rel)?.join("space.json"))
}


pub(crate) fn load_manifest(home: &Path, rel: &str) -> Result<Option<Value>, String> {
    let p = space_manifest_path(home, rel)?;
    if !effects::path_exists(&(p)) {
        return Ok(None);
    }
    let text = effects::read_string(&p).map_err(|e| format!("讀 space manifest 失敗：{}", e))?;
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
    effects::ensure_dir_all(&sidecar).map_err(|e| format!("建立 space 資料目錄失敗：{}", e))?;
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
pub(crate) fn space_data_info(home: &Path, rel: &str) -> Result<Value, String> {
    validate_space_path(rel)?;
    match load_manifest(home, rel)? {
        None => Ok(json!({"path": rel, "hasData": false, "tables": [], "actions": []})),
        Some(manifest) => {
            let db = space_db_path(home, rel)?;
            let schema = if effects::path_exists(&(db)) {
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
        .ok_or_else(|| format!("space 未宣告資料表「{}」（先 meowse_space_data_define 建表）", table))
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
        .ok_or_else(|| format!("space「{}」尚無資料層（先用 meowse_space_data_define 或 meowse_space_create 帶 manifest 建表）", rel))?;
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
pub(crate) fn action_is_write(manifest: &Value, action_name: &str) -> Result<bool, String> {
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
