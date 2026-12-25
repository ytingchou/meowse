//! v0.8 子代理 C 整合測試：自我改進/NOTES/匯入萃取、web_search/web_fetch
//! + citations 存取、blocked/解除/中斷補跑、hook 強化（proc/net/window/
//! debounce）。硬規則：本檔不含任何假 credentials 字面量，auth 值執行期產生。
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use meowse::app::{
    extract_relations, hook_debounce_ready, hook_should_fire, hook_state2,
    html_to_text, in_time_window, parse_hook_expr, parse_search_results,
    validate_hook_expr, App,
};
use meowse::http::{self, Request, Response};
use meowse::store::Schedule;
use meowse::util;
use serde_json::{json, Value};

static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn temp_home(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir()
        .join(format!("meowse-v08c-{}-{}", tag, util::new_id("t")));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}
fn start_server(app: Arc<App>) -> u16 {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let app2 = app.clone();
    let handler: http::Handler =
        Arc::new(move |req: Request| -> Response { app2.handle(req) });
    std::thread::spawn(move || {
        let _ = http::serve(port, handler);
    });
    for _ in 0..50 {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() { break; }
        std::thread::sleep(Duration::from_millis(50));
    }
    app.set_api_base(format!("http://127.0.0.1:{}", port));
    port
}
fn http_req(port: u16, method: &str, path: &str, auth: &str,
            body: Option<Value>) -> (u16, Value)
{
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
    let status: u16 = raw.split_whitespace().nth(1)
        .and_then(|s| s.parse().ok()).unwrap_or(0);
    let json_part = raw.split("\r\n\r\n").nth(1).unwrap_or("{}");
    (status, serde_json::from_str(json_part).unwrap_or(json!({})))
}
fn tool(port: u16, auth: &str, name: &str, args: Value, chat_id: &str)
    -> (u16, Value)
{
    http_req(port, "POST", "/api/agent/tools", auth,
        Some(json!({"tool": name, "arguments": args,
                    "chatId": chat_id, "background": false})))
}
fn wait_until<F: FnMut() -> bool>(mut f: F, what: &str) {
    for _ in 0..75 {
        if f() { return; }
        std::thread::sleep(Duration::from_millis(200));
    }
    panic!("等待逾時：{}", what);
}
#[allow(dead_code)]
fn read_db(home: &PathBuf) -> Value {
    serde_json::from_str(
        &std::fs::read_to_string(home.join("data.json")).unwrap_or_default())
        .unwrap_or(json!({}))
}

/// Phase4：前端拆 assets/shell + assets/*.css + assets/js/*.js，
/// 遞迴讀主 UI 資產（排除 space-templates 獨立示範空間）串接後
/// 做原始碼守衛，守衛意圖與拆分前讀 index.html 相同。
fn assets_text() -> String {
    fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        if let Ok(rd) = std::fs::read_dir(dir) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() {
                    if p.file_name().map(|n| n != "space-templates").unwrap_or(true) {
                        walk(&p, out);
                    }
                } else if matches!(
                    p.extension().and_then(|e| e.to_str()),
                    Some("html" | "css" | "js")
                ) {
                    out.push(p);
                }
            }
        }
    }
    let mut files = Vec::new();
    walk(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets"),
        &mut files,
    );
    files.sort();
    files
        .iter()
        .map(|p| std::fs::read_to_string(p).unwrap())
        .collect()
}

#[test]
fn v08c_self_improve_notes_and_import_extract() {
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let home = temp_home("selfimprove");
    let now = util::now_ms();
    // 種子：對話（關係+偏好）、停滯目標
    let db = json!({
        "chats": [{
            "id": "chat-seed", "title": "種子對話", "isMain": true,
            "createdAt": now - 1000, "updatedAt": now,
            "messages": [
                {"id": "m1", "role": "user", "ts": now - 500,
                 "text": "我老婆小明喜歡烏龍茶。我喜歡直接實用的回覆，不要用太長的鋪陳。"},
                {"id": "m2", "role": "user", "ts": now - 400,
                 "text": "我們團隊星辰組這週要交報告"}
            ]
        }],
        "goals": [{
            "id": "goal-stale", "title": "學 Rust", "detail": "",
            "status": "active", "createdAt": now - 40 * 86_400_000,
            "logs": [{"ts": now - 30 * 86_400_000, "text": "讀完第一章"}]
        }]
    });
    std::fs::write(home.join("data.json"), db.to_string()).unwrap();
    let auth = util::new_id("auth");
    let app = App::new(home.clone(), auth.clone(), true);
    let port = start_server(app.clone());
    // 記憶種子：重複 bullet + 未標來源 + 長文件
    std::fs::write(home.join("MEMORY.md"),
        "# MEMORY.md — 長期記憶\n\n- 使用者住在台北\n- 使用者住在台北\n- 喜歡烏龍茶（2026-12-01，來源：對話 chat-seed）\n")
        .unwrap();
    std::fs::create_dir_all(home.join("memory")).unwrap();
    let long = format!("# 長筆記\n\n前言\n\n## 第一節\n{}\n\n## 第二節\n{}\n",
        "甲".repeat(3500), "乙".repeat(3500));
    std::fs::write(home.join("memory/long.md"), &long).unwrap();

    let report = app.run_self_improve(true);
    assert_eq!(report["ok"], true, "{}", report);
    let changes = report["changes"].as_array().unwrap();
    let joined = changes.iter().filter_map(|c| c.as_str())
        .collect::<Vec<_>>().join("\n");
    assert!(joined.contains("記憶去重"), "去重變更：{}", joined);
    assert!(joined.contains("claim 出處標記"), "claim 變更：{}", joined);
    assert!(joined.contains("長文件拆 topic"), "拆 topic：{}", joined);
    assert!(joined.contains("relationships"), "關係維護：{}", joined);
    assert!(joined.contains("alignment"), "PROFILE：{}", joined);
    assert!(joined.contains("goals 維護"), "目標彙整：{}", joined);
    // 停滯提醒
    let reminders = report["reminders"].as_array().unwrap();
    assert!(reminders.iter().any(|r| r.as_str().unwrap_or("").contains("學 Rust")),
        "停滯提醒：{}", report);
    // NOTES 每項變更可查
    let notes = std::fs::read_to_string(home.join("memory/NOTES.md")).unwrap();
    assert!(notes.contains("自我改進") && notes.contains("記憶去重")
        && notes.contains("提醒"), "NOTES：{}", notes);
    // 檔案落地
    let memory = std::fs::read_to_string(home.join("MEMORY.md")).unwrap();
    assert_eq!(memory.matches("使用者住在台北").count(), 1, "去重後只剩一條");
    assert!(memory.contains("claim: source=unmarked"), "claim 標記落地");
    assert!(home.join("memory/topics/long/01-第一節.md").exists()
        || std::fs::read_dir(home.join("memory/topics/long"))
            .map(|mut d| d.next().is_some()).unwrap_or(false),
        "topic 檔落地");
    assert!(home.join("memory/people/小明.md").exists(), "people 頁建立");
    let profile = std::fs::read_to_string(home.join("memory/PROFILE.md")).unwrap();
    assert!(profile.contains("直接實用"), "PROFILE 偏好：{}", profile);
    assert!(home.join("memory/topics/goals-summary.md").exists());
    assert!(home.join("memory/skill-suggestions.md").exists());
    // 停滯提醒進 Inbox（經 API 讀，data.json 為 journal 快照可能未 compact）
    let (_, act) = http_req(port, "GET", "/api/activity", &auth, None);
    assert!(act["inbox"].as_array().unwrap().iter()
        .any(|i| i["title"].as_str().unwrap_or("").contains("目標停滯提醒")),
        "停滯 Inbox：{}", act["inbox"]);

    // 匯入萃取：事實/偏好/人物/目標
    let v = app.import_memory_extract(
        "- 使用者在半導體業工作\n- 每天早上喝咖啡\n我偏好條列式回覆\n我同事阿華負責後端\n目標：完成馬拉松\n",
        "測試 AI").unwrap();
    assert_eq!(v["ok"], true, "{}", v);
    assert!(v["extracted"]["facts"].as_u64().unwrap() >= 2, "{}", v);
    assert_eq!(v["extracted"]["preferences"], 1, "{}", v);
    assert_eq!(v["extracted"]["people"], 1, "{}", v);
    assert_eq!(v["extracted"]["goals"], 1, "{}", v);
    let memory = std::fs::read_to_string(home.join("MEMORY.md")).unwrap();
    assert!(memory.contains("半導體業"), "匯入事實進 MEMORY（注入）");
    assert!(home.join("memory/people/阿華.md").exists(), "匯入人物頁");
    let (_, goals) = http_req(port, "GET", "/api/goals", &auth, None);
    assert!(goals.as_array().unwrap().iter()
        .any(|g| g["title"] == "完成馬拉松"), "匯入目標進 Goals");
    let notes = std::fs::read_to_string(home.join("memory/NOTES.md")).unwrap();
    assert!(notes.contains("匯入萃取"), "NOTES 記匯入");

    // 設定可關：關閉後排程停用（API）
    let (status, v) = http_req(port, "GET", "/api/self-improve", &auth, None);
    assert_eq!(status, 200);
    assert_eq!(v["settings"]["selfImproveEnabled"], true);
    assert!(v["schedule"]["name"].as_str().unwrap_or("").contains("自我改進"),
        "每日排程已 seed：{}", v);
    let (status, _) = http_req(port, "PUT", "/api/self-improve/settings",
        &auth, Some(json!({"selfImproveEnabled": false})));
    assert_eq!(status, 200);
    let (_, schedules) = http_req(port, "GET", "/api/schedules", &auth, None);
    let si = schedules.as_array().unwrap().iter()
        .find(|s| s["category"] == "self-improve").unwrap();
    assert_eq!(si["enabled"], false, "關閉設定停用排程");
    let _ = std::fs::remove_dir_all(&home);
}

/// 本機 http fixture：/page、/search、/redir
fn fixture_server() -> u16 {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            std::thread::spawn(move || {
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let path = req.split_whitespace().nth(1).unwrap_or("/").to_string();
                let (status, headers, body) = if path.starts_with("/page") {
                    ("200 OK", "Content-Type: text/html; charset=utf-8",
                     "<html><head><title>測試頁標題</title></head><body>\
                      <h1>半導體</h1><p>台積電先進製程內容段落。</p>\
                      <script>var x=1;</script></body></html>".to_string())
                } else if path.starts_with("/search") {
                    ("200 OK", "Content-Type: text/html; charset=utf-8",
                     format!("<html><body>\
                      <a class=\"result__a\" href=\"http://127.0.0.1:{}/page\">測試頁標題</a>\
                      <a class=\"result__snippet\">台積電先進製程摘要</a>\
                      <a class=\"result__a\" href=\"https://example.com/other\">另一篇</a>\
                      <a class=\"result__snippet\">另一篇摘要</a></body></html>", port))
                } else if path.starts_with("/redir") {
                    ("302 Found", "Location: https://example.com/secure",
                     String::new())
                } else {
                    ("404 Not Found", "Content-Type: text/plain", "nope".into())
                };
                let resp = format!(
                    "HTTP/1.1 {}\r\n{}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    status, headers, body.len(), body);
                let _ = stream.write_all(resp.as_bytes());
            });
        }
    });
    port
}

#[test]
fn v08c_web_search_fetch_and_citations() {
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let home = temp_home("web");
    let auth = util::new_id("auth");
    let app = App::new(home.clone(), auth.clone(), true);
    let port = start_server(app.clone());
    let fixture = fixture_server();
    std::env::set_var("MEOWSE_SEARCH_URL",
        format!("http://127.0.0.1:{}/search?q={{q}}", fixture));
    let (_, chat) = http_req(port, "POST", "/api/chats", &auth,
        Some(json!({"title": "引用測試", "isMain": true})));
    let chat_id = chat["id"].as_str().unwrap().to_string();
    // 逐站 allow 本機 fixture（web_fetch 本機預設 ask，需明示 allow）
    let (status, _) = http_req(port, "PUT", "/api/permissions", &auth,
        Some(json!({"permissions": {"connectors": {},
            "websites": {"127.0.0.1": "allow", "example.com": "allow"}, "spaces": {}, "schedules": {}}})));
    assert_eq!(status, 200);

    // web_fetch http 直連 + citation
    let (status, v) = tool(port, &auth, "web_fetch",
        json!({"url": format!("http://127.0.0.1:{}/page", fixture)}), &chat_id);
    assert_eq!(status, 200, "{}", v);
    assert_eq!(v["title"], "測試頁標題");
    assert!(v["text"].as_str().unwrap().contains("先進製程"));
    assert!(!v["text"].as_str().unwrap().contains("var x"), "script 已去除");
    assert_eq!(v["citation"]["title"], "測試頁標題");
    assert!(v["citation"]["snippet"].as_str().unwrap().contains("半導體"));
    assert_eq!(v["citationNumber"], 1);

    // web_search（內網範本）+ sources 編號
    let (status, v) = tool(port, &auth, "web_search",
        json!({"query": "半導體", "limit": 5}), &chat_id);
    assert_eq!(status, 200, "{}", v);
    assert_eq!(v["results"].as_array().unwrap().len(), 2, "{}", v);
    assert!(v["sources"].as_array().unwrap().len() >= 2);

    // v0.9 https TLS 直連：連不上本機 TLS 埠時誠實報 TLS/連線錯誤
    // （真 TLS 直連成功案例見 tests/v09.rs 本機 TLS server）
    let (status, v) = tool(port, &auth, "web_fetch",
        json!({"url": "https://127.0.0.1:1/", "via": "direct"}), &chat_id);
    assert_eq!(status, 400, "{}", v);
    assert!(v["error"].as_str().unwrap().contains("TLS")
        || v["error"].as_str().unwrap().contains("連線"), "{}", v);

    // citations 存取：附到助理訊息 + 讀回
    let (status, _) = http_req(port, "POST",
        &format!("/api/chats/{}/messages", chat_id), &auth,
        Some(json!({"text": "查一下半導體 [1]"})));
    assert_eq!(status, 200);
    wait_until(|| {
        let (_, c) = http_req(port, "GET",
            &format!("/api/chats/{}", chat_id), &auth, None);
        c["messages"].as_array().map(|m| m.len() >= 2).unwrap_or(false)
    }, "demo 助理訊息落地");
    let (status, v) = http_req(port, "POST", "/api/citations", &auth,
        Some(json!({"chatId": chat_id, "sources": [
            {"title": "測試頁標題",
             "url": format!("http://127.0.0.1:{}/page", fixture),
             "snippet": "台積電先進製程內容段落。", "via": "http"}]})));
    assert_eq!(status, 200, "{}", v);
    let (status, v) = http_req(port, "GET",
        &format!("/api/chats/{}/citations", chat_id), &auth, None);
    assert_eq!(status, 200);
    assert_eq!(v["citations"].as_array().unwrap().len(), 1, "{}", v);
    assert_eq!(v["citations"][0]["title"], "測試頁標題");
    // 訊息 card.sources 持久化（UI View sources 讀這個）
    let (_, c) = http_req(port, "GET", &format!("/api/chats/{}", chat_id),
        &auth, None);
    let with_sources = c["messages"].as_array().unwrap().iter()
        .any(|m| m["card"]["sources"].as_array()
            .map(|s| !s.is_empty()).unwrap_or(false));
    assert!(with_sources, "card.sources 落地：{}", c["messages"]);

    // deny 擋抓頁
    http_req(port, "PUT", "/api/permissions", &auth,
        Some(json!({"permissions": {"connectors": {},
            "websites": {"127.0.0.1": "deny"}, "spaces": {}, "schedules": {}}})));
    let (status, v) = tool(port, &auth, "web_fetch",
        json!({"url": format!("http://127.0.0.1:{}/page", fixture)}), &chat_id);
    assert_eq!(status, 400, "{}", v);
    assert!(v["error"].as_str().unwrap().contains("deny"), "{}", v);
    std::env::remove_var("MEOWSE_SEARCH_URL");
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn v08c_blocked_unblock_and_interrupted_rerun() {
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    std::env::set_var("MEOWSE_RETRY_DELAY_MS", "10");
    // blocked（Ask）-> 解除 -> 解除並執行
    let home = temp_home("blocked");
    let auth = util::new_id("auth");
    let app = App::new(home.clone(), auth.clone(), true);
    let port = start_server(app.clone());
    let (status, sched) = http_req(port, "POST", "/api/schedules", &auth,
        Some(json!({"name": "阻擋測試", "prompt": "回報一句話",
                    "kind": "cron", "expr": "0 9 * * *", "target": "inbox"})));
    assert_eq!(status, 200, "{}", sched);
    let sched_id = sched["id"].as_str().unwrap().to_string();
    http_req(port, "PUT", "/api/permissions", &auth,
        Some(json!({"permissions": {"connectors": {}, "websites": {},
            "spaces": {}, "schedules": {sched_id.clone(): "ask"}}})));
    let sched_obj: Schedule = serde_json::from_value(sched.clone()).unwrap();
    app.execute_schedule_opts(&sched_obj, false, false);
    let (_, schedules) = http_req(port, "GET", "/api/schedules", &auth, None);
    let s = schedules.as_array().unwrap().iter()
        .find(|x| x["id"] == sched_id).unwrap();
    assert_eq!(s["blocked"], true, "blocked 狀態：{}", s);
    assert_eq!(s["blockedKind"], "approval");
    assert!(s["blockedReason"].as_str().unwrap().contains("解除"),
        "blocked 原因含解除方式");
    let (status, v) = http_req(port, "POST",
        &format!("/api/schedules/{}/unblock", sched_id), &auth,
        Some(json!({"runNow": false})));
    assert_eq!(status, 200, "{}", v);
    let (_, schedules) = http_req(port, "GET", "/api/schedules", &auth, None);
    let s = schedules.as_array().unwrap().iter()
        .find(|x| x["id"] == sched_id).unwrap();
    assert_eq!(s["blocked"], false, "解除後不再 blocked");
    // 解除並立即執行（手動即核准，demo echo 跑完）
    http_req(port, "POST", &format!("/api/schedules/{}/unblock", sched_id),
        &auth, Some(json!({"runNow": true})));
    wait_until(|| {
        let (_, schedules) = http_req(port, "GET", "/api/schedules", &auth, None);
        schedules.as_array().unwrap().iter()
            .find(|x| x["id"] == sched_id)
            .and_then(|s| s["runHistory"].as_array()
                .and_then(|h| h.first())
                .map(|h| h["status"] == "done"))
            .unwrap_or(false)
    }, "解除並執行完成");
    let _ = std::fs::remove_dir_all(&home);

    // 中斷補跑：running 歷史 + 重啟 -> interrupted + 補跑 done + Inbox
    let home2 = temp_home("interrupted");
    let db = json!({"schedules": [{
        "id": "sched-interrupted", "name": "中斷測試", "prompt": "補跑一句話",
        "kind": "once", "expr": "2026-12-21 09:00", "enabled": false,
        "target": "inbox", "mode": "fast", "category": "user",
        "runHistory": [{"ts": util::now_ms() - 60000, "status": "running",
                        "summary": "執行中", "attempt": 1}]
    }]});
    std::fs::write(home2.join("data.json"), db.to_string()).unwrap();
    let auth2 = util::new_id("auth");
    let app2 = App::new(home2.clone(), auth2.clone(), true);
    let port2 = start_server(app2.clone());
    wait_until(|| {
        // H5：列表摘要只帶最近一筆，完整歷史走詳情端點
        let (_, detail) = http_req(port2, "GET", "/api/schedules/sched-interrupted", &auth2, None);
        let hist = detail["runHistory"].as_array().cloned().unwrap_or_default();
        hist.iter().any(|h| h["status"] == "interrupted")
            && hist.first().map(|h| h["status"] == "done").unwrap_or(false)
    }, "interrupted 標記 + 補跑完成");
    let (_, act) = http_req(port2, "GET", "/api/activity", &auth2, None);
    assert!(act["inbox"].as_array().unwrap().iter()
        .any(|i| i["title"].as_str().unwrap_or("").contains("中斷")),
        "中斷 Inbox 通知");
    let _ = std::fs::remove_dir_all(&home2);

    // 中斷不補跑設定：只標 interrupted
    let home3 = temp_home("interrupted-off");
    std::fs::write(home3.join("data.json"), db_seed_running()).unwrap();
    std::fs::write(home3.join("v08-settings.json"),
        json!({"selfImproveEnabled": true, "rerunInterrupted": false,
               "selfImproveSeeded": true}).to_string()).unwrap();
    let auth3 = util::new_id("auth");
    let app3 = App::new(home3.clone(), auth3.clone(), true);
    let port3 = start_server(app3.clone());
    std::thread::sleep(Duration::from_millis(600));
    let (_, schedules) = http_req(port3, "GET", "/api/schedules", &auth3, None);
    let hist = schedules.as_array().unwrap().iter()
        .find(|s| s["id"] == "sched-interrupted")
        .and_then(|s| s["runHistory"].as_array().cloned()).unwrap_or_default();
    assert_eq!(hist.first().map(|h| h["status"].clone()),
        Some(json!("interrupted")), "不補跑只標 interrupted：{:?}", hist);
    let _ = std::fs::remove_dir_all(&home3);
}
fn db_seed_running() -> String {
    json!({"schedules": [{
        "id": "sched-interrupted", "name": "中斷測試", "prompt": "補跑一句話",
        "kind": "once", "expr": "2026-12-21 09:00", "enabled": false,
        "target": "inbox", "mode": "fast", "category": "user",
        "runHistory": [{"ts": util::now_ms() - 60000, "status": "running",
                        "summary": "執行中", "attempt": 1}]
    }]}).to_string()
}

#[test]
fn v08c_hook_enhancements() {
    // 驗證
    assert!(validate_hook_expr("file:memory/notes.md").is_ok());
    assert!(validate_hook_expr("file:memory/notes.md:contains:完成").is_ok());
    assert!(validate_hook_expr("proc:pid:1234").is_ok());
    assert!(validate_hook_expr("proc:name:build.exe").is_ok());
    assert!(validate_hook_expr("net:127.0.0.1:8080").is_ok());
    assert!(validate_hook_expr(
        "window:09:00-18:00;debounce:30;file:memory/notes.md").is_ok());
    assert!(validate_hook_expr("file:../etc/passwd").is_err());
    assert!(validate_hook_expr("proc:pid:abc").is_err());
    assert!(validate_hook_expr("net:noport").is_err());
    assert!(validate_hook_expr("bogus:x").is_err());
    // 解析前綴
    let p = parse_hook_expr("debounce:45;window:22:00-06:00;net:127.0.0.1:9");
    assert_eq!(p.debounce_secs, 45);
    assert_eq!(p.window, Some((22 * 60, 6 * 60)));
    assert_eq!(p.inner, "net:127.0.0.1:9");
    // 時間窗（含跨夜）
    let noon = util::ms_from_civil(2026, 12, 21, 12, 0, 480);
    assert!(in_time_window(noon, 480, 9 * 60, 18 * 60));
    assert!(!in_time_window(noon, 480, 22 * 60, 6 * 60));
    let night = util::ms_from_civil(2026, 12, 21, 23, 30, 480);
    assert!(in_time_window(night, 480, 22 * 60, 6 * 60));
    // 目標轉換
    assert!(hook_should_fire("proc:name:x", "running", "absent"));
    assert!(!hook_should_fire("proc:name:x", "absent", "running"));
    assert!(hook_should_fire("net:127.0.0.1:9", "unreachable", "reachable"));
    assert!(!hook_should_fire("net:127.0.0.1:9", "reachable", "unreachable"));
    assert!(hook_should_fire("file:a.md", "mtime:1", "absent"), "刪除觸發");
    assert!(hook_should_fire("file:a.md", "absent", "mtime:2"), "建立觸發");
    assert!(!hook_should_fire("file:a.md", "mtime:1", "mtime:1"));
    // 去抖動
    assert!(!hook_debounce_ready(1000, 2000, 5000, 0), "未穩定滿不觸發");
    assert!(hook_debounce_ready(1000, 7000, 5000, 0), "穩定滿觸發");
    assert!(!hook_debounce_ready(1000, 7000, 5000, 6500), "距上次觸發太近");
    assert!(hook_debounce_ready(1000, 12000, 5000, 6500));
    // hook_state2：file 刪除/contains 雜湊、proc、net
    let home = temp_home("hook");
    std::fs::create_dir_all(home.join("memory")).unwrap();
    assert_eq!(hook_state2(&home, "file:memory/x.md"), "absent");
    std::fs::write(home.join("memory/x.md"), "進度：完成一半").unwrap();
    let s1 = hook_state2(&home, "file:memory/x.md:contains:完成");
    assert!(s1.starts_with("contains:完成:"), "{}", s1);
    std::fs::write(home.join("memory/x.md"), "進度：完成全部").unwrap();
    let s2 = hook_state2(&home, "file:memory/x.md:contains:完成");
    assert_ne!(s1, s2, "contains 內容變狀態變（再觸發）");
    std::fs::remove_file(home.join("memory/x.md")).unwrap();
    assert_eq!(hook_state2(&home, "file:memory/x.md:contains:完成"), "absent");
    assert_eq!(hook_state2(&home,
        &format!("proc:pid:{}", std::process::id())), "running");
    assert_eq!(hook_state2(&home, "proc:pid:999999"), "absent");
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    assert_eq!(hook_state2(&home, &format!("net:127.0.0.1:{}", port)),
        "reachable");
    drop(listener);
    assert_eq!(hook_state2(&home, &format!("net:127.0.0.1:{}", port)),
        "unreachable");
    let _ = std::fs::remove_dir_all(&home);
    // 關係萃取與搜尋解析
    let rels = extract_relations("我老婆小明喜歡烏龍茶，我們團隊星辰組要交報告");
    assert!(rels.iter().any(|(n, r, s)| n == "小明" && r == "老婆" && *s == "people"),
        "{:?}", rels);
    let (title, text) = html_to_text(
        "<title>T</title><style>x{}</style><p>內文 &amp; 更多</p>");
    assert_eq!(title, "T");
    assert!(text.contains("內文 & 更多") && !text.contains("x{}"));
    let results = parse_search_results(
        "<a class=\"result__a\" href=\"//duckduckgo.com/l/?uddg=https%3A%2F%2Fexample.com%2Fa\">標題甲</a>\
         <a class=\"result__snippet\">摘要甲</a>", 5);
    assert_eq!(results.len(), 1);
    assert_eq!(results[0]["url"], "https://example.com/a");
    assert_eq!(results[0]["snippet"], "摘要甲");
}

#[test]
fn v08c_ui_and_extension_shape() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let ui = assets_text();
    for needle in ["View sources", "data-sources", "msgShown", "libShown",
                   "feedShown", "loadEarlier", "已阻擋", "unblock",
                   "自我改進（每日整理）", "siNotes", "content-visibility"] {
        assert!(ui.contains(needle), "UI 缺 {}", needle);
    }
    let agent_ext = std::fs::read_to_string(
        root.join("extensions/meowse-agent-tools.ts")).unwrap();
    assert!(agent_ext.contains("web_search") && agent_ext.contains("web_fetch"));
    let browser_ext = std::fs::read_to_string(
        root.join("extensions/meowse-browser.ts")).unwrap();
    assert!(browser_ext.contains("includeImage")
        && browser_ext.contains("mimeType")
        && browser_ext.contains("\"image\""),
        "截圖圖片回傳形狀");
}
