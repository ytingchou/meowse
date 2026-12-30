//! v0.22 回歸：功能收斂（進階開關預設隱藏/開回）、首頁今天簡報、
//! 對話狀態延續（冪等送出、回合中斷標記、未讀分隔、串流/佇列欄位）、
//! 結果一鍵動作 API、前端門控字串。
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use meowse::app::App;
use meowse::http::{Request, Response};
use meowse::store::{Chat, Msg, Store, Tracking};
use meowse::util;
use serde_json::{json, Value};

fn tmp_home(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("meowse-v22-{}-{}", tag, util::new_id("t")));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}
fn req(method: &str, path: &str, auth: &str, body: Value) -> Request {
    let mut headers = HashMap::new();
    headers.insert(["x-meowse", "token"].join("-"), auth.to_string());
    Request { method: method.into(), path: path.into(), http_version: "HTTP/1.1".into(),
        query: HashMap::new(), headers, body: body.to_string().into_bytes(), peer: "127.0.0.1".into() }
}
fn resp_json(resp: Response) -> Value {
    match resp {
        Response::Bytes { body, .. } => serde_json::from_slice(&body).unwrap_or(json!({})),
        Response::Sse(_) => json!({}),
    }
}
fn app(tag: &str) -> (PathBuf, String, Arc<App>) {
    let home = tmp_home(tag);
    let auth = util::new_id("auth");
    let app = App::new(home.clone(), auth.clone(), true);
    (home, auth, app)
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
fn v22_advanced_defaults_hidden_and_toggle_persists() {
    let (home, auth, app) = app("adv");
    let cfg = resp_json(app.handle(req("GET", "/api/config", &auth, json!({}))));
    let adv = &cfg["advancedFeatures"];
    for k in ["feedIdeas", "workflowEditor", "notifyChannels", "manualModelMode", "databases"] {
        assert_ne!(adv[k], true, "{} 預設應隱藏", k);
    }
    resp_json(app.handle(req("PUT", "/api/config", &auth,
        json!({"advancedFeatures": {"feedIdeas": true, "databases": true, "bogusKey": true}}))));
    let cfg = resp_json(app.handle(req("GET", "/api/config", &auth, json!({}))));
    assert_eq!(cfg["advancedFeatures"]["feedIdeas"], true);
    assert_eq!(cfg["advancedFeatures"]["databases"], true);
    assert!(cfg["advancedFeatures"].get("bogusKey").is_none(), "未知鍵應忽略");
    // 重開 App 後仍持久化
    drop(app);
    let app2 = App::new(home.clone(), auth.clone(), true);
    let cfg = resp_json(app2.handle(req("GET", "/api/config", &auth, json!({}))));
    assert_eq!(cfg["advancedFeatures"]["feedIdeas"], true, "開回狀態應持久化");
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn v22_today_briefing_data() {
    let home = tmp_home("today");
    {
        let mut store = Store::open(home.clone());
        let now = util::now_ms();
        store.db.tracking.push(Tracking { id: "t1".into(), title: "逾期事項".into(),
            status: "active".into(), due_at: Some(now - 86_400_000), created_at: now,
            ..Default::default() });
        store.db.tracking.push(Tracking { id: "t2".into(), title: "明天到期".into(),
            status: "active".into(), due_at: Some(now + 86_400_000), created_at: now,
            ..Default::default() });
        store.db.tracking.push(Tracking { id: "t3".into(), title: "下週才到期".into(),
            status: "active".into(), due_at: Some(now + 7 * 86_400_000), created_at: now,
            ..Default::default() });
        store.db.chats.push(Chat { id: "c1".into(), title: "專案討論".into(), is_main: true,
            created_at: now, updated_at: now, draft: "還沒寫完的草稿".into(),
            messages: vec![Msg { id: "m1".into(), role: "assistant".into(),
                text: "上次結論".into(), ts: now, ..Default::default() }],
            ..Default::default() });
        store.save();
    }
    let auth = util::new_id("auth");
    let app = App::new(home.clone(), auth.clone(), true);
    let ov = resp_json(app.handle(req("GET", "/api/overview", &auth, json!({}))));
    let today = &ov["today"];
    assert!(today["summary"].as_str().unwrap().contains("逾期"), "{}", today);
    let due: Vec<&str> = today["dueTracking"].as_array().unwrap()
        .iter().filter_map(|t| t["title"].as_str()).collect();
    assert_eq!(due, vec!["逾期事項", "明天到期"], "3 天內到期+逾期，逾期在前");
    assert!(!today["chips"].as_array().unwrap().is_empty(), "情境 chip 不可空");
    assert_eq!(today["resume"]["kind"], "draft");
    assert_eq!(today["recentChats"][0]["title"], "專案討論");
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn v22_idempotent_send_no_duplicate() {
    let (home, auth, app) = app("idem");
    let chat = resp_json(app.handle(req("POST", "/api/chats", &auth, json!({"title": "冪等"}))));
    let cid = chat["id"].as_str().unwrap().to_string();
    let body = json!({"text": "你好", "clientMsgId": "tmp-test-1", "tabId": "tabA"});
    let r1 = resp_json(app.handle(req("POST", &format!("/api/chats/{}/messages", cid), &auth, body.clone())));
    assert_eq!(r1["ok"], true, "{}", r1);
    // 斷線重送同鍵：去重、不重複記、不重複執行
    let r2 = resp_json(app.handle(req("POST", &format!("/api/chats/{}/messages", cid), &auth, body)));
    assert_eq!(r2["duplicate"], true, "{}", r2);
    std::thread::sleep(std::time::Duration::from_millis(900));
    let detail = resp_json(app.handle(req("GET", &format!("/api/chats/{}", cid), &auth, json!({}))));
    let users = detail["messages"].as_array().unwrap()
        .iter().filter(|m| m["role"] == "user").count();
    assert_eq!(users, 1, "使用者訊息只能一則：{}", detail["messages"]);
    // 回合完成後 turnState 清除、串流/佇列欄位存在（切回/重整補齊用）
    assert_eq!(detail["turnState"], "", "{}", detail);
    assert!(detail.get("streamText").is_some());
    assert!(detail["queue"].get("steering").is_some());
    assert!(detail.get("firstUnreadId").is_some());
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn v22_restart_marks_unfinished_turn_interrupted() {
    let home = tmp_home("restart");
    {
        let mut store = Store::open(home.clone());
        let now = util::now_ms();
        store.db.chats.push(Chat { id: "c9".into(), title: "未完成對話".into(), is_main: true,
            created_at: now, updated_at: now, turn_state: "running".into(),
            turn_started_at: now,
            messages: vec![Msg { id: "m9".into(), role: "user".into(),
                text: "做到一半".into(), ts: now, ..Default::default() }],
            ..Default::default() });
        store.save();
    }
    let auth = util::new_id("auth");
    let app = App::new(home.clone(), auth.clone(), true);
    let list = resp_json(app.handle(req("GET", "/api/chats", &auth, json!({}))));
    let c = list.as_array().unwrap().iter().find(|c| c["id"] == "c9").unwrap();
    assert_eq!(c["turnState"], "interrupted", "重啟後未完成回合須誠實標記");
    assert_eq!(c["running"], false, "不可假裝還在跑");
    let detail = resp_json(app.handle(req("GET", "/api/chats/c9", &auth, json!({}))));
    assert_eq!(detail["messages"].as_array().unwrap().len(), 1, "不自動重送、不塞假回覆");
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn v22_first_unread_divider_data() {
    let home = tmp_home("unread");
    {
        let mut store = Store::open(home.clone());
        let now = util::now_ms();
        store.db.chats.push(Chat { id: "cu".into(), title: "未讀".into(), is_main: true,
            created_at: now, updated_at: now, last_read_at: now - 10_000,
            messages: vec![
                Msg { id: "old".into(), role: "assistant".into(), text: "舊".into(),
                      ts: now - 20_000, ..Default::default() },
                Msg { id: "new1".into(), role: "assistant".into(), text: "新".into(),
                      ts: now - 1_000, ..Default::default() },
            ], ..Default::default() });
        store.save();
    }
    let auth = util::new_id("auth");
    let app = App::new(home.clone(), auth.clone(), true);
    let detail = resp_json(app.handle(req("GET", "/api/chats/cu", &auth, json!({}))));
    assert_eq!(detail["firstUnreadId"], "new1");
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn v22_result_action_apis() {
    let (home, auth, app) = app("actions");
    let chat = resp_json(app.handle(req("POST", "/api/chats", &auth, json!({"title": "動作"}))));
    let cid = chat["id"].as_str().unwrap().to_string();
    // 存成待辦
    let t = resp_json(app.handle(req("POST", "/api/tracking", &auth,
        json!({"title": "結果待辦", "detail": "內容", "chatId": cid}))));
    assert_eq!(t["title"], "結果待辦", "{}", t);
    // 建 Space
    let sp = resp_json(app.handle(req("POST", "/api/spaces/file", &auth,
        json!({"path": "workspace/spaces/v22-result.md", "content": "# 結果\n\n內容\n"}))));
    assert_eq!(sp["ok"], true, "{}", sp);
    assert!(home.join("workspace/spaces/v22-result.md").exists());
    // 設排程
    let sc = resp_json(app.handle(req("POST", "/api/schedules", &auth,
        json!({"name": "每日結果", "prompt": "整理結果", "kind": "cron",
               "expr": "30 8 * * *", "target": "chat", "chatId": cid, "mode": "auto"}))));
    assert_eq!(sc["name"], "每日結果", "{}", sc);
    assert!(sc["nextRun"].as_i64().unwrap_or(0) > 0);
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn v22_frontend_gates_and_continuity_hooks() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let html = assets_text();
    for needle in [
        "advancedFeatures", "feedIdeas", "workflowEditor", "notifyChannels",
        "manualModelMode", "databases", "進階功能",
        "今天要做什麼", "data-today-chip", "renderChipBar",
        "data-act=\"todo\"", "data-act=\"space\"", "data-act=\"schedule\"",
        "幫我檢查", "resumeHtml", "你上次做到這裡",
        "chat=*", "clientMsgId", "meowse-pending-send",
        "saveChatUi", "restoreChatUi", "firstUnreadId", "以下為未讀",
        "renderQueue", "user-message", "streamText",
    ] {
        assert!(html.contains(needle), "assets 缺 {}", needle);
    }
    assert_eq!(meowse::app::VERSION, "0.24.14");
}
