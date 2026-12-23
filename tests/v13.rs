//! v0.13.0 測試：本地 SQLite 資料庫（OS 內建 dlopen FFI）＋ Spaces
//! 結構化資料層（manifest/records/actions/bridge）＋範例記帳 space E2E。
//! 硬規則：不含任何 credentials 字面量，值一律執行期產生。

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use meowse::app::App;
use meowse::util;
use meowse::v13::*;
use serde_json::{json, Value};

fn tmp_home(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("meowse-v13-{}-{}", tag, util::new_id("t")));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn start_server(app: Arc<App>) -> u16 {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let app2 = app.clone();
    let handler: meowse::http::Handler = Arc::new(move |req| app2.handle(req));
    std::thread::spawn(move || {
        let _ = meowse::http::serve(port, handler);
    });
    for _ in 0..50 {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    app.set_api_base(format!("http://127.0.0.1:{}", port));
    port
}

fn http_req(port: u16, method: &str, path: &str, auth: &str, body: Option<Value>) -> (u16, Value) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
    let body_str = body.map(|b| b.to_string()).unwrap_or_default();
    let header_name = ["x-meowse", "token"].join("-");
    let req = format!(
        "{} {} HTTP/1.1\r\nHost: 127.0.0.1\r\n{}: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        method, path, header_name, auth, body_str.len(), body_str
    );
    stream.write_all(req.as_bytes()).unwrap();
    let mut raw = String::new();
    stream.read_to_string(&mut raw).unwrap();
    let status: u16 = raw
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let json_part = raw.split("\r\n\r\n").nth(1).unwrap_or("{}");
    (status, serde_json::from_str(json_part).unwrap_or(json!({})))
}

fn tool(port: u16, auth: &str, name: &str, args: Value, chat_id: &str) -> (u16, Value) {
    http_req(
        port,
        "POST",
        "/api/agent/tools",
        auth,
        Some(json!({"tool": name, "arguments": args, "chatId": chat_id, "background": false})),
    )
}

fn wait_until<F: FnMut() -> bool>(mut f: F, what: &str) {
    for _ in 0..100 {
        if f() {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    panic!("等待逾時：{}", what);
}

fn make_chat(port: u16, auth: &str) -> String {
    let (_, chat) = http_req(
        port,
        "POST",
        "/api/chats",
        auth,
        Some(json!({"title": "v13 測試", "isMain": true})),
    );
    chat["id"].as_str().unwrap().to_string()
}

// ---------- SQLite FFI 引擎 ----------

#[test]
fn sqlite_ffi_types_params_and_injection_safety() {
    let home = tmp_home("ffi");
    let v = create_database(
        &home,
        "demo",
        &["CREATE TABLE items (id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT, price REAL, qty INTEGER, data BLOB, note TEXT)".into()],
    )
    .unwrap();
    assert_eq!(v["path"], "workspace/databases/demo.db");
    assert!(home.join("workspace/databases/demo.db").exists());

    // 型別正確：int/real/text/blob/null 全走參數綁定
    let blob_b64 = meowse::browser::base64_encode(&[0u8, 1, 2, 250, 255]);
    let r = db_execute(
        &home,
        "demo",
        "INSERT INTO items (name, price, qty, data, note) VALUES (?, ?, ?, ?, ?)",
        &json!(["蘋果", 12.5, 3, {"$blob": blob_b64}, null]),
    )
    .unwrap();
    assert_eq!(r["changes"], 1);
    assert_eq!(r["lastInsertRowid"], 1);

    // 注入字串當參數：原樣存入、表不被刪
    let evil = "x'); DROP TABLE items; --";
    db_execute(
        &home,
        "demo",
        "INSERT INTO items (name, price, qty) VALUES (:name, :price, :qty)",
        &json!({"name": evil, "price": 1.0, "qty": 1}),
    )
    .unwrap();
    let q = db_query(&home, "demo", "SELECT * FROM items ORDER BY id", &json!([]), 200).unwrap();
    assert_eq!(q["rowCount"], 2, "注入未執行、兩列都在：{}", q);
    assert_eq!(q["rows"][0]["name"], "蘋果");
    assert_eq!(q["rows"][0]["price"], 12.5);
    assert_eq!(q["rows"][0]["qty"], 3);
    assert_eq!(q["rows"][0]["data"]["bytes"], 5);
    assert_eq!(q["rows"][0]["data"]["$blob"], blob_b64);
    assert!(q["rows"][0]["note"].is_null());
    assert_eq!(q["rows"][1]["name"], evil);

    // schema + 筆數
    let schema = schema_of(&db_path(&home, "demo").unwrap()).unwrap();
    assert_eq!(schema["tables"][0]["name"], "items");
    assert_eq!(schema["tables"][0]["rowCount"], 2);
    assert_eq!(schema["tables"][0]["columns"].as_array().unwrap().len(), 6);

    // 截斷
    let q = db_query(&home, "demo", "SELECT * FROM items", &json!([]), 1).unwrap();
    assert_eq!(q["rowCount"], 1);
    assert_eq!(q["truncated"], true);

    // 多句 SQL 拒絕
    assert!(db_execute(&home, "demo", "INSERT INTO items (name) VALUES ('a'); DROP TABLE items", &json!([])).is_err());
    // 名稱驗證
    assert!(db_path(&home, "../etc").is_err());
    assert!(create_database(&home, "demo", &[]).is_err(), "已存在不覆寫");
    std::fs::remove_dir_all(&home).ok();
}

#[test]
fn sqlite_wal_transaction_rollback_and_readonly() {
    let home = tmp_home("wal");
    create_database(&home, "tx", &["CREATE TABLE t (id INTEGER PRIMARY KEY, v TEXT)".into()]).unwrap();
    let path = db_path(&home, "tx").unwrap();

    // WAL 模式
    let conn = Conn::open(&path, false).unwrap();
    let mode = conn.query("PRAGMA journal_mode", &Value::Null, 1).unwrap();
    assert_eq!(mode["rows"][0]["journal_mode"], "wal", "WAL 生效：{}", mode);

    // 交易 rollback：失敗整批退回
    let r: Result<(), String> = conn.transaction(|c| {
        c.run("INSERT INTO t (v) VALUES (?)", &json!(["a"]), 1)?;
        c.run("INSERT INTO t (v) VALUES (?)", &json!(["b"]), 1)?;
        Err("故意失敗".into())
    });
    assert!(r.is_err());
    let q = conn.query("SELECT COUNT(*) AS n FROM t", &Value::Null, 1).unwrap();
    assert_eq!(q["rows"][0]["n"], 0, "rollback 後無殘留列");
    // 交易 commit
    conn.transaction(|c| {
        c.run("INSERT INTO t (v) VALUES (?)", &json!(["ok"]), 1)?;
        Ok(())
    })
    .unwrap();
    drop(conn);

    // 唯讀連線擋寫 + db_query 擋寫入 SQL
    let ro = Conn::open(&path, true).unwrap();
    assert!(ro.run("INSERT INTO t (v) VALUES ('x')", &Value::Null, 1).is_err());
    assert!(db_query(&home, "tx", "DELETE FROM t", &json!([]), 10).is_err());
    assert!(db_query(&home, "tx", "WITH x AS (SELECT 1) DELETE FROM t", &json!([]), 10).is_err());
    assert!(db_query(&home, "tx", "SELECT * FROM t", &json!([]), 10).is_ok());

    // 分類
    assert!(is_readonly_sql("  -- 註解\n SELECT 1"));
    assert!(is_readonly_sql("WITH x AS (SELECT 1) SELECT * FROM x"));
    assert!(!is_readonly_sql("UPDATE t SET v='x'"));
    assert!(danger_warning("DROP TABLE t").unwrap().contains("DROP"));
    assert!(danger_warning("DELETE FROM t").unwrap().contains("WHERE"));
    assert!(danger_warning("DELETE FROM t WHERE id=1").is_none());
    assert!(danger_warning("UPDATE t SET v='x'").is_some());
    assert!(danger_warning("INSERT INTO t VALUES (1)").is_none());
    std::fs::remove_dir_all(&home).ok();
}

#[test]
fn sqlite_missing_library_honest_error_and_doctor() {
    // 缺庫路徑真載入失敗，錯誤含修法、不假裝可用
    let err = probe_missing_library().unwrap_err();
    assert!(err.contains("MEOWSE_SQLITE_LIB"), "缺庫錯誤給修法：{}", err);
    assert!(err.contains("不會降級"), "明示不降級假 DB：{}", err);
    // 本機 doctor：可用 + 版本 + 庫名
    let home = tmp_home("doctor");
    let d = doctor_json(&home);
    assert_eq!(d["available"], true, "本機 libsqlite3 可用：{}", d);
    assert!(!d["version"].as_str().unwrap().is_empty());
    assert!(!d["library"].as_str().unwrap().is_empty());
    let lines = doctor_lines(&home);
    assert!(lines[0].contains("SQLite：可用"), "{}", lines[0]);
    std::fs::remove_dir_all(&home).ok();
}

#[test]
fn csv_export_escaping() {
    let home = tmp_home("csv");
    create_database(&home, "c", &["CREATE TABLE t (a TEXT, b INTEGER)".into()]).unwrap();
    db_execute(&home, "c", "INSERT INTO t VALUES (?, ?)", &json!(["含,逗號\"引號\"", 7])).unwrap();
    let csv = export_csv(&home, "c", "SELECT * FROM t", &json!([])).unwrap();
    assert!(csv.starts_with('\u{feff}'), "UTF-8 BOM");
    assert!(csv.contains("\"含,逗號\"\"引號\"\"\",7"), "CSV 跳脫正確：{}", csv);
    std::fs::remove_dir_all(&home).ok();
}

// ---------- Spaces 資料層 ----------

#[test]
fn space_manifest_records_actions_validation() {
    let home = tmp_home("space");
    std::fs::create_dir_all(home.join("workspace/spaces")).unwrap();
    std::fs::write(home.join("workspace/spaces/shop.html"), "<html>shop</html>").unwrap();
    let rel = "workspace/spaces/shop.html";
    let manifest = json!({
        "tables": [{"name": "stock", "columns": [
            {"name": "id", "type": "integer", "primaryKey": true, "autoIncrement": true},
            {"name": "sku", "type": "text", "required": true, "maxLength": 20},
            {"name": "qty", "type": "integer", "required": true, "min": 0}
        ]}],
        "actions": [
            {"name": "add_stock", "kind": "insert", "table": "stock",
             "params": [{"name": "sku", "type": "text", "required": true},
                        {"name": "qty", "type": "integer", "required": true, "min": 0}]},
            {"name": "low_stock", "kind": "query",
             "sql": "SELECT * FROM stock WHERE qty < :threshold ORDER BY qty",
             "params": [{"name": "threshold", "type": "integer", "required": true}]}
        ]
    });
    let info = apply_space_data(&home, rel, &manifest).unwrap();
    assert_eq!(info["hasData"], true);
    assert!(home.join("workspace/spaces/shop.space/data.db").exists(), "data.db 在 sidecar");
    assert!(home.join("workspace/spaces/shop.space/space.json").exists());

    // action insert + 驗證
    let r = invoke_action(&home, rel, "add_stock", &json!({"sku": "A-1", "qty": 5})).unwrap();
    assert_eq!(r["record"]["sku"], "A-1");
    assert!(invoke_action(&home, rel, "add_stock", &json!({"sku": "B-2"})).is_err(), "缺必填參數擋");
    assert!(invoke_action(&home, rel, "add_stock", &json!({"sku": "B-2", "qty": -1})).is_err(), "min 擋");
    assert!(invoke_action(&home, rel, "add_stock", &json!({"sku": "B-2", "qty": "五"})).is_err(), "型別擋");
    assert!(invoke_action(&home, rel, "add_stock", &json!({"sku": "B-2", "qty": 1, "hack": 1})).is_err(), "未宣告參數擋");
    assert!(invoke_action(&home, rel, "nope", &json!({})).is_err(), "未宣告 action 擋");

    // records CRUD
    let created = records_create(&home, rel, "stock", &json!({"sku": "C-3", "qty": 2})).unwrap();
    let id = created["id"].as_i64().unwrap();
    let q = records_query(&home, rel, "stock", &json!({"sku": "C-3"}), "id desc", 10, 0).unwrap();
    assert_eq!(q["rowCount"], 1);
    assert!(records_query(&home, rel, "stock", &json!({"nope": 1}), "", 10, 0).is_err());
    assert!(records_query(&home, rel, "users", &json!({}), "", 10, 0).is_err(), "未宣告表擋");
    let updated = records_update(&home, rel, "stock", id, &json!({"qty": 9})).unwrap();
    assert_eq!(updated["record"]["qty"], 9);
    // query action（具名參數）
    let low = invoke_action(&home, rel, "low_stock", &json!({"threshold": 6})).unwrap();
    assert_eq!(low["rowCount"], 1);
    assert_eq!(low["rows"][0]["sku"], "A-1");
    records_delete(&home, rel, "stock", id).unwrap();
    assert!(records_delete(&home, rel, "stock", id).is_err(), "重複刪報錯");

    // bridge 協定解析
    let (bid, action, params) = space_action_bridge_op(
        &json!({"meowse": "space-action", "id": "r1", "action": "add_stock",
                "params": {"sku": "D-4", "qty": 1}, "path": "workspace/spaces/other.html"}),
    )
    .unwrap();
    assert_eq!(bid, "r1");
    assert_eq!(action, "add_stock");
    assert_eq!(params["sku"], "D-4");
    assert!(space_action_bridge_op(&json!({"meowse": "space-state", "id": "r1"})).is_err());
    assert!(space_action_bridge_op(&json!({"meowse": "space-action", "action": "x"})).is_err());

    // manifest 驗證
    assert!(validate_manifest(&json!({"tables": []})).is_err());
    assert!(validate_manifest(&json!({
        "tables": [{"name": "t", "columns": [{"name": "id", "type": "integer"}]}],
        "actions": [{"name": "evil", "kind": "query", "sql": "DELETE FROM t"}]
    })).is_err(), "query action 的 sql 必須唯讀");
    std::fs::remove_dir_all(&home).ok();
}

#[test]
fn example_space_e2e_page_agent_roundtrip() {
    let home = tmp_home("example");
    assert!(ensure_example_space(&home).unwrap());
    assert!(!ensure_example_space(&home).unwrap(), "已存在不覆寫/不重種");
    let rel = EXAMPLE_SPACE_PATH;
    // 頁面經 bridge action 新增
    let (_, action, params) = space_action_bridge_op(&json!({
        "meowse": "space-action", "id": "p1", "action": "add_expense",
        "params": {"item": "咖啡", "amount": 65, "category": "飲食"}
    }))
    .unwrap();
    invoke_action(&home, rel, &action, &params).unwrap();
    // agent 查詢統計（同一份 data.db）
    let q = records_query(&home, rel, "expenses", &json!({}), "id desc", 100, 0).unwrap();
    assert_eq!(q["rowCount"], 3, "種子 2 筆 + 頁面新增 1 筆");
    let total = invoke_action(&home, rel, "expense_total", &json!({})).unwrap();
    assert_eq!(total["rows"][0]["count"], 3);
    assert_eq!(total["rows"][0]["total"], 215.0);
    // agent 改 records，頁面 action 讀到更新
    let coffee_id = q["rows"][0]["id"].as_i64().unwrap();
    records_update(&home, rel, "expenses", coffee_id, &json!({"amount": 100})).unwrap();
    let list = invoke_action(&home, rel, "list_expenses", &json!({})).unwrap();
    assert_eq!(list["rows"][0]["amount"], 100.0, "頁面讀到 agent 的更新");
    std::fs::remove_dir_all(&home).ok();
}

// ---------- HTTP：權限閘門 / 核准卡 / 備份 / 版本 ----------

#[test]
fn v13_http_db_tools_approval_and_space_permissions() {
    let home = tmp_home("http");
    let auth = util::new_id("auth");
    let app = App::new(home.clone(), auth.clone(), true);
    let port = start_server(app.clone());
    // v0.18 權限簡化後本地預設放行；本測試驗核准卡，先開啟本地核准
    http_req(port, "PUT", "/api/config", &auth, Some(json!({"localApproval": true})));
    let chat_id = make_chat(port, &auth);

    // 範例 space 已種子（App 啟動）
    let (status, spaces) = http_req(port, "GET", "/api/spaces", &auth, None);
    assert_eq!(status, 200);
    assert!(
        spaces.as_array().unwrap().iter().any(|f| f["path"] == EXAMPLE_SPACE_PATH),
        "範例 space 出現在 Library：{}", spaces
    );
    assert!(
        !spaces.as_array().unwrap().iter().any(|f| f["path"].as_str().unwrap_or("").contains(".space/")),
        "sidecar data.db 不列為檔案"
    );

    // db_create 工具 + 對話卡片
    let (status, r) = tool(port, &auth, "db_create", json!({
        "name": "ledger",
        "ddl": ["CREATE TABLE entries (id INTEGER PRIMARY KEY AUTOINCREMENT, memo TEXT, amount REAL)"]
    }), &chat_id);
    assert_eq!(status, 200, "db_create：{}", r);
    let (_, chat) = http_req(port, "GET", &format!("/api/chats/{}", chat_id), &auth, None);
    assert!(
        chat["messages"].as_array().unwrap().iter()
            .any(|m| m["card"]["type"] == "database" && m["card"]["name"] == "ledger"),
        "對話出現資料庫卡：{}", chat["messages"]
    );

    // db_query 唯讀擋寫
    let (status, r) = tool(port, &auth, "db_query",
        json!({"name": "ledger", "sql": "INSERT INTO entries (memo) VALUES ('x')"}), &chat_id);
    assert_eq!(status, 400, "唯讀查詢擋 INSERT：{}", r);

    // db_execute 背景拒絕
    let (status, r) = http_req(port, "POST", "/api/agent/tools", &auth, Some(json!({
        "tool": "db_execute",
        "arguments": {"name": "ledger", "sql": "INSERT INTO entries (memo, amount) VALUES (?, ?)", "params": ["bg", 1]},
        "chatId": chat_id, "background": true
    })));
    assert_eq!(status, 400, "背景寫入拒絕：{}", r);

    // db_execute 前景跳核准卡 → allow 後真寫入
    let (p2, a2, c2) = (port, auth.clone(), chat_id.clone());
    let handle = std::thread::spawn(move || {
        tool(p2, &a2, "db_execute", json!({
            "name": "ledger",
            "sql": "INSERT INTO entries (memo, amount) VALUES (?, ?)",
            "params": ["午餐", 120]
        }), &c2)
    });
    let mut help_id = String::new();
    wait_until(|| {
        let (_, v) = http_req(port, "GET", "/api/approvals", &auth, None);
        if let Some(h) = v["pending"].as_array().and_then(|a| a.first()) {
            assert_eq!(h["scope"], "db:execute:ledger", "核准卡範圍：{}", h);
            help_id = h["id"].as_str().unwrap_or("").to_string();
            !help_id.is_empty()
        } else {
            false
        }
    }, "db_execute 核准卡出現");
    let (status, _) = http_req(port, "POST", "/api/help", &auth,
        Some(json!({"chatId": chat_id, "helpId": help_id, "confirmed": true})));
    assert_eq!(status, 200);
    let (status, r) = handle.join().unwrap();
    assert_eq!(status, 200, "核准後寫入：{}", r);
    assert_eq!(r["changes"], 1);
    let (_, q) = tool(port, &auth, "db_query",
        json!({"name": "ledger", "sql": "SELECT memo, amount FROM entries"}), &chat_id);
    assert_eq!(q["rows"][0]["memo"], "午餐");

    // DROP 強警告卡 → deny 後表還在
    let (p2, a2, c2) = (port, auth.clone(), chat_id.clone());
    let handle = std::thread::spawn(move || {
        tool(p2, &a2, "db_execute",
            json!({"name": "ledger", "sql": "DROP TABLE entries"}), &c2)
    });
    let mut help_id = String::new();
    wait_until(|| {
        let (_, v) = http_req(port, "GET", "/api/approvals", &auth, None);
        if let Some(h) = v["pending"].as_array().and_then(|a| a.first()) {
            assert!(h["title"].as_str().unwrap_or("").contains("危險"), "DROP 卡強警告標題：{}", h);
            assert!(h["message"].as_str().unwrap_or("").contains("永久刪除"), "DROP 警告內容：{}", h);
            help_id = h["id"].as_str().unwrap_or("").to_string();
            !help_id.is_empty()
        } else {
            false
        }
    }, "DROP 核准卡出現");
    http_req(port, "POST", "/api/help", &auth,
        Some(json!({"chatId": chat_id, "helpId": help_id, "confirmed": false})));
    let (status, _) = handle.join().unwrap();
    assert_eq!(status, 400, "deny 後不執行");
    let (_, schema) = tool(port, &auth, "db_schema", json!({"name": "ledger"}), &chat_id);
    assert_eq!(schema["tables"].as_array().unwrap().len(), 1, "表還在");

    // UI API：databases 清單/schema/query/execute 危險二次確認/export
    let (status, dbs) = http_req(port, "GET", "/api/databases", &auth, None);
    assert_eq!(status, 200);
    assert_eq!(dbs["sqlite"]["available"], true);
    assert!(dbs["databases"].as_array().unwrap().iter().any(|d| d["name"] == "ledger"));
    let (status, r) = http_req(port, "POST", "/api/databases/execute", &auth,
        Some(json!({"name": "ledger", "sql": "DELETE FROM entries"})));
    assert_eq!(status, 409, "UI 無 WHERE DELETE 先強警告：{}", r);
    assert_eq!(r["danger"], true);
    let (status, _) = http_req(port, "POST", "/api/databases/execute", &auth,
        Some(json!({"name": "ledger", "sql": "DELETE FROM entries WHERE memo = ?", "params": ["不存在"]})));
    assert_eq!(status, 200);

    // space 權限：deny 擋讀寫、ask 寫跳卡讀放行（bridge action API）
    let rel = EXAMPLE_SPACE_PATH;
    http_req(port, "PUT", "/api/permissions", &auth, Some(json!({"permissions": {
        "connectors": {}, "websites": {}, "schedules": {},
        "spaces": {rel: "deny"}
    }})));
    let (status, _) = http_req(port, "POST", "/api/spaces/action", &auth,
        Some(json!({"path": rel, "action": "list_expenses", "params": {}})));
    assert_eq!(status, 400, "deny 擋讀");
    let (status, r) = tool(port, &auth, "space_records_query",
        json!({"path": rel, "table": "expenses"}), &chat_id);
    assert_eq!(status, 400, "agent 讀也被 deny 擋：{}", r);

    http_req(port, "PUT", "/api/permissions", &auth, Some(json!({"permissions": {
        "connectors": {}, "websites": {}, "schedules": {},
        "spaces": {rel: "ask"}
    }})));
    let (status, r) = http_req(port, "POST", "/api/spaces/action", &auth,
        Some(json!({"path": rel, "action": "list_expenses", "params": {}})));
    assert_eq!(status, 200, "ask 讀放行：{}", r);
    assert!(r["result"]["rowCount"].as_u64().unwrap() >= 2);
    // ask 寫入跳卡
    let (p2, a2) = (port, auth.clone());
    let handle = std::thread::spawn(move || {
        http_req(p2, "POST", "/api/spaces/action", &a2,
            Some(json!({"path": rel, "action": "add_expense",
                        "params": {"item": "測試", "amount": 10}})))
    });
    let mut help_id = String::new();
    wait_until(|| {
        let (_, v) = http_req(port, "GET", "/api/approvals", &auth, None);
        if let Some(h) = v["pending"].as_array().and_then(|a| a.first()) {
            help_id = h["id"].as_str().unwrap_or("").to_string();
            !help_id.is_empty()
        } else {
            false
        }
    }, "space ask 寫入核准卡出現");
    http_req(port, "POST", "/api/help", &auth,
        Some(json!({"chatId": chat_id, "helpId": help_id, "confirmed": true})));
    let (status, r) = handle.join().unwrap();
    assert_eq!(status, 200, "核准後 action 寫入：{}", r);

    // 回 allow，agent 改 records 後 bridge 讀到
    http_req(port, "PUT", "/api/permissions", &auth, Some(json!({"permissions": {
        "connectors": {}, "websites": {}, "schedules": {}, "spaces": {}
    }})));
    let (status, r) = tool(port, &auth, "space_records_create",
        json!({"path": rel, "table": "expenses",
               "record": {"item": "agent 新增", "amount": 42, "category": "測試"}}), &chat_id);
    assert_eq!(status, 200, "agent 新增 records：{}", r);
    let (status, r) = http_req(port, "POST", "/api/spaces/action", &auth,
        Some(json!({"path": rel, "action": "expense_total", "params": {}})));
    assert_eq!(status, 200);
    assert!(r["result"]["rows"][0]["total"].as_f64().unwrap() >= 42.0);

    // doctor 含 sqlite 段
    let (status, doc) = http_req(port, "GET", "/api/doctor", &auth, None);
    assert_eq!(status, 200);
    assert_eq!(doc["sqlite"]["available"], true, "doctor sqlite：{}", doc["sqlite"]);
    std::fs::remove_dir_all(&home).ok();
}

#[test]
fn v13_space_create_tool_and_version_restore_with_db() {
    let home = tmp_home("ver");
    let auth = util::new_id("auth");
    let app = App::new(home.clone(), auth.clone(), true);
    let port = start_server(app.clone());
    let chat_id = make_chat(port, &auth);

    // space_create 一併建表 + actions + 卡片
    let (status, r) = tool(port, &auth, "space_create", json!({
        "name": "inventory",
        "title": "庫存",
        "manifest": {
            "tables": [{"name": "items", "columns": [
                {"name": "id", "type": "integer", "primaryKey": true, "autoIncrement": true},
                {"name": "name", "type": "text", "required": true},
                {"name": "qty", "type": "integer", "required": true}
            ]}],
            "actions": [{"name": "add_item", "kind": "insert", "table": "items",
                         "params": [{"name": "name", "type": "text", "required": true},
                                    {"name": "qty", "type": "integer", "required": true}]}]
        }
    }), &chat_id);
    assert_eq!(status, 200, "space_create：{}", r);
    let rel = "workspace/spaces/inventory.html";
    assert_eq!(r["path"], rel);
    let (_, chat) = http_req(port, "GET", &format!("/api/chats/{}", chat_id), &auth, None);
    assert!(chat["messages"].as_array().unwrap().iter()
        .any(|m| m["card"]["type"] == "space"), "對話出現 Space 卡");

    tool(port, &auth, "space_actions_invoke",
        json!({"path": rel, "action": "add_item", "params": {"name": "螺絲", "qty": 100}}), &chat_id);

    // 版本快照含 db
    let (status, snap) = http_req(port, "POST", "/api/spaces/snapshot", &auth,
        Some(json!({"path": rel})));
    assert_eq!(status, 200, "snapshot：{}", snap);
    assert_eq!(snap["hasDb"], true);
    let version = snap["version"].as_str().unwrap().to_string();
    let (status, versions) = http_req(port, "GET",
        &format!("/api/spaces/versions?path={}", rel), &auth, None);
    assert_eq!(status, 200);
    assert!(versions.as_array().unwrap().iter()
        .any(|v| v["version"] == version && v["hasDb"] == true), "版本清單標 hasDb：{}", versions);

    // 快照後改資料 + 改頁面，還原應一致回到快照
    tool(port, &auth, "space_records_create",
        json!({"path": rel, "table": "items", "record": {"name": "螺帽", "qty": 50}}), &chat_id);
    http_req(port, "POST", "/api/spaces/file", &auth,
        Some(json!({"path": rel, "content": "<html>改過的頁面</html>"})));
    let q = records_query(&home, rel, "items", &json!({}), "", 10, 0).unwrap();
    assert_eq!(q["rowCount"], 2);
    let (status, r) = http_req(port, "POST", "/api/spaces/restore", &auth,
        Some(json!({"path": rel, "version": version})));
    assert_eq!(status, 200, "restore：{}", r);
    assert_eq!(r["restoredDb"], true);
    let q = records_query(&home, rel, "items", &json!({}), "", 10, 0).unwrap();
    assert_eq!(q["rowCount"], 1, "還原後 db 回到快照時的一筆");
    assert_eq!(q["rows"][0]["name"], "螺絲");
    let html = std::fs::read_to_string(home.join(rel)).unwrap();
    assert!(!html.contains("改過的頁面"), "頁面也還原");
    std::fs::remove_dir_all(&home).ok();
}

#[test]
fn v13_backup_restore_includes_databases_and_space_db() {
    let home = tmp_home("backup");
    let auth = util::new_id("auth");
    let app = App::new(home.clone(), auth.clone(), true);
    // 使用者資料庫 + 範例 space 資料
    create_database(&home, "keep", &["CREATE TABLE t (v TEXT)".into()]).unwrap();
    db_execute(&home, "keep", "INSERT INTO t VALUES (?)", &json!(["重要資料"])).unwrap();
    records_create(&home, EXAMPLE_SPACE_PATH, "expenses",
        &json!({"item": "備份測試", "amount": 999})).unwrap();

    let exported = app.export_json().unwrap();
    let v: Value = serde_json::from_str(&exported).unwrap();
    let files: Vec<&str> = v["workspace"]["files"].as_array().unwrap()
        .iter().map(|f| f["path"].as_str().unwrap()).collect();
    assert!(files.contains(&"workspace/databases/keep.db"), "備份含 databases：{:?}", files);
    assert!(files.iter().any(|f| f.ends_with("expense-tracker.space/data.db")),
        "備份含 space data.db：{:?}", files);
    assert!(files.iter().any(|f| f.ends_with("expense-tracker.space/space.json")),
        "備份含 space manifest");
    assert!(!files.iter().any(|f| f.ends_with(".db-wal")), "wal 不入備份");

    // 還原到新 home（新 App），資料可讀
    let home2 = tmp_home("backup2");
    let app2 = App::new(home2.clone(), util::new_id("auth"), true);
    let r = app2.import_json(&exported).unwrap();
    assert_eq!(r["ok"], true, "import：{}", r);
    let q = db_query(&home2, "keep", "SELECT v FROM t", &json!([]), 10).unwrap();
    assert_eq!(q["rows"][0]["v"], "重要資料", "還原後資料庫可讀");
    let total = invoke_action(&home2, EXAMPLE_SPACE_PATH, "expense_total", &json!({})).unwrap();
    assert!(total["rows"][0]["total"].as_f64().unwrap() >= 999.0, "還原後 space 資料在");
    std::fs::remove_dir_all(&home).ok();
    std::fs::remove_dir_all(&home2).ok();
}
