//! v0.7 整合測試：信任修復（真 Stop/Why/taste/parent/Permissions/Browser/cap/
//! error 通知/session 重放）+ Agent 工具第二波。
//! 硬規則：本檔不含任何假 credentials 字面量，auth 值執行期產生。
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use meowse::app::App;
use meowse::http::{self, Request, Response};
use meowse::store::Schedule;
use meowse::util;
use serde_json::{json, Value};

static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn temp_home(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("meowse-v07it-{}-{}", tag, util::new_id("t")));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn start_server(app: Arc<App>) -> u16 {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let app2 = app.clone();
    let handler: http::Handler = Arc::new(move |req: Request| -> Response { app2.handle(req) });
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
    let status: u16 = raw.split_whitespace().nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
    let json_part = raw.split("\r\n\r\n").nth(1).unwrap_or("{}");
    (status, serde_json::from_str(json_part).unwrap_or(json!({})))
}

fn fake_pi_app(home: &PathBuf, auth: &str) -> Arc<App> {
    let fake = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tools/fake-pi.py");
    let wrapper = home.join("fake-pi");
    std::fs::write(&wrapper, format!("#!/bin/sh\nexec python3 \"{}\" \"$@\"\n", fake.display())).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    std::env::set_var("MEOWSE_PI", wrapper.display().to_string());
    let app = App::new(home.clone(), auth.to_string(), false);
    assert!(!app.demo, "fake-pi 應被偵測");
    enable_local_approval(&app, auth);
    app
}


fn enable_local_approval(app: &Arc<App>, auth: &str) {
    // v0.18 權限簡化後本地預設放行；本檔驗確認卡流程，先開啟本地核准
    let mut headers = std::collections::HashMap::new();
    headers.insert(["x-meowse", "token"].join("-"), auth.to_string());
    app.handle(meowse::http::Request {
        method: "PUT".into(), path: "/api/config".into(), http_version: "HTTP/1.1".into(),
        query: std::collections::HashMap::new(), headers,
        body: json!({"localApproval": true}).to_string().into_bytes(),
        peer: "127.0.0.1".into(),
    });
}

fn tool(port: u16, auth: &str, name: &str, args: Value, chat_id: &str, background: bool) -> (u16, Value) {
    http_req(port, "POST", "/api/agent/tools", auth,
        Some(json!({"tool": name, "arguments": args, "chatId": chat_id, "background": background})))
}

fn answer_next_help(port: u16, auth: &str, chat_id: &str, confirmed: bool) {
    for _ in 0..100 {
        let (_, v) = http_req(port, "GET", "/api/approvals", auth, None);
        if let Some(h) = v["pending"].as_array().and_then(|a| a.first()) {
            let id = h["id"].as_str().unwrap().to_string();
            http_req(port, "POST", "/api/help", auth,
                Some(json!({"chatId": chat_id, "helpId": id, "confirmed": confirmed})));
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    panic!("確認卡未出現");
}

fn wait_until<F: FnMut() -> bool>(mut f: F, what: &str) {
    for _ in 0..75 {
        if f() { return; }
        std::thread::sleep(Duration::from_millis(200));
    }
    panic!("等待逾時：{}", what);
}

#[test]
fn v07_agent_tools_wave2_crud_cards_parent_taste() {
    let _guard = SERIAL.lock().unwrap();
    std::env::set_var("MEOWSE_RETRY_DELAY_MS", "10");
    let home = temp_home("tools2");
    let auth = util::new_id("auth");
    let app = fake_pi_app(&home, &auth);
    let port = start_server(app.clone());
    let (_, chat) = http_req(port, "POST", "/api/chats", &auth, Some(json!({"title": "工具二波"})));
    let chat_id = chat["id"].as_str().unwrap().to_string();

    // goal CRUD + parent 驗證（不存在/循環/自己）
    let (status, v) = tool(port, &auth, "goal_create",
        json!({"title": "孤兒目標", "parentId": "goal-nonexistent"}), &chat_id, false);
    assert_eq!(status, 400, "parent 不存在應拒絕: {}", v);
    let (status, v) = tool(port, &auth, "goal_create",
        json!({"title": "母目標", "detail": "長期方向"}), &chat_id, false);
    assert_eq!(status, 200, "{}", v);
    let parent_id = v["goal"]["id"].as_str().unwrap().to_string();
    assert_eq!(v["card"]["type"], "goal", "目標卡形狀");
    let (_, v) = tool(port, &auth, "goal_create",
        json!({"title": "子目標", "parentId": parent_id}), &chat_id, false);
    let child_id = v["goal"]["id"].as_str().unwrap().to_string();
    let (status, v) = tool(port, &auth, "goal_update",
        json!({"id": parent_id, "parentId": child_id}), &chat_id, false);
    assert_eq!(status, 400, "循環 parent 應拒絕: {}", v);
    assert!(v["error"].as_str().unwrap().contains("循環"));
    let (status, _) = tool(port, &auth, "goal_update",
        json!({"id": parent_id, "parentId": parent_id}), &chat_id, false);
    assert_eq!(status, 400, "自己當 parent 應拒絕");
    // REST 路徑同樣驗證
    let (status, _) = http_req(port, "POST", "/api/goals", &auth,
        Some(json!({"title": "REST 孤兒", "parentId": "nope"})));
    assert_eq!(status, 400);
    let (_, v) = tool(port, &auth, "goal_log",
        json!({"id": child_id, "text": "完成第一步"}), &chat_id, false);
    assert!(v["message"].as_str().unwrap().contains("共 1 筆"));
    let (_, v) = tool(port, &auth, "goal_list", json!({}), &chat_id, false);
    assert_eq!(v["goals"].as_array().unwrap().len(), 2);
    let (_, v) = tool(port, &auth, "goal_complete", json!({"id": child_id}), &chat_id, false);
    assert_eq!(v["card"]["status"], "done");
    // 對話出現目標卡
    let (_, c) = http_req(port, "GET", &format!("/api/chats/{}", chat_id), &auth, None);
    assert!(c["messages"].as_array().unwrap().iter()
        .any(|m| m["card"]["type"] == "goal"), "對話應有目標卡");

    // tracking：期限/逾期/完成 + 卡片
    let past = util::now_ms() - 3_600_000;
    let (status, v) = tool(port, &auth, "tracking_create",
        json!({"title": "逾期事項", "dueAt": past}), &chat_id, false);
    assert_eq!(status, 200, "{}", v);
    assert_eq!(v["card"]["type"], "tracking");
    assert_eq!(v["tracking"]["effectiveStatus"], "overdue");
    let track_id = v["tracking"]["id"].as_str().unwrap().to_string();
    let (_, v) = tool(port, &auth, "tracking_list", json!({"status": "overdue"}), &chat_id, false);
    assert_eq!(v["tracking"].as_array().unwrap().len(), 1);
    let (_, v) = http_req(port, "GET", "/api/overview", &auth, None);
    assert_eq!(v["counts"]["overdueTracking"], 1, "概覽逾期數");
    let (_, v) = tool(port, &auth, "tracking_complete", json!({"id": track_id}), &chat_id, false);
    assert_eq!(v["card"]["status"], "done");
    let (_, v) = tool(port, &auth, "tracking_list", json!({"status": "overdue"}), &chat_id, false);
    assert_eq!(v["tracking"].as_array().unwrap().len(), 0, "完成後不再逾期");
    // dueAt 字串格式 + REST
    let (status, v) = http_req(port, "POST", "/api/tracking", &auth,
        Some(json!({"title": "REST 追蹤", "dueAt": "2027-01-01 09:00"})));
    assert_eq!(status, 200, "{}", v);
    assert!(v["dueAt"].as_i64().unwrap() > util::now_ms());

    // feed brief / unit why 真內容 / delete+discuss taste
    let (_, v) = tool(port, &auth, "feed_prompt_set",
        json!({"prompt": "少寫 crypto，多寫半導體與目標進度"}), &chat_id, false);
    assert!(v["message"].as_str().unwrap().contains("已更新"));
    let (_, v) = tool(port, &auth, "feed_prompt_get", json!({}), &chat_id, false);
    assert!(v["feedPrompt"].as_str().unwrap().contains("少寫 crypto"));
    let (_, v) = tool(port, &auth, "feed_unit_create",
        json!({"title": "半導體重點", "body": "依 brief 整理的內容"}), &chat_id, false);
    let feed_id = v["feed"]["id"].as_str().unwrap().to_string();
    let why = v["feed"]["why"].as_str().unwrap().to_string();
    assert!(why.contains("少寫 crypto") && why.contains("agent 指定寫帖"),
        "why 應含 brief 與來源: {}", why);
    let (status, v) = http_req(port, "POST", &format!("/api/feed/{}/discuss", feed_id), &auth, Some(json!({})));
    assert_eq!(status, 200);
    assert_eq!(v["tasteRecorded"], "discuss");
    let (_, v) = http_req(port, "DELETE", &format!("/api/feed/{}", feed_id), &auth, None);
    assert_eq!(v["tasteRecorded"], "delete");
    let (_, v) = tool(port, &auth, "feed_prompt_get", json!({}), &chat_id, false);
    let kinds: Vec<&str> = v["taste"].as_array().unwrap().iter()
        .filter_map(|t| t["kind"].as_str()).collect();
    assert!(kinds.contains(&"discuss") && kinds.contains(&"delete"),
        "taste 應記 discuss+delete: {:?}", kinds);

    // ideas list/act skip 記 taste
    let (_, v) = tool(port, &auth, "ideas_list", json!({"status": "open"}), &chat_id, false);
    assert!(!v["ideas"].as_array().unwrap().is_empty());
    let idea_id = v["ideas"][0]["id"].as_str().unwrap().to_string();
    let (_, v) = tool(port, &auth, "ideas_act",
        json!({"id": idea_id, "action": "skip"}), &chat_id, false);
    assert!(v["message"].as_str().unwrap().contains("口味"));

    // fake-pi 工具路徑：goal_create 經 extension 模擬呼叫
    let (text, steps) = app.run_oneshot_ctx(
        "建目標 [[meowse-tool:goal_create:{\"title\":\"fake工具目標\"}]]",
        "fast", false, &chat_id).unwrap();
    assert!(text.contains("fake工具目標"), "{}", text);
    assert!(steps.iter().any(|s| s.name == "goal_create"));

    std::env::remove_var("MEOWSE_PI");
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn v07_subagent_true_stop_handoff_permissions_browser_error_notify_replay() {
    let _guard = SERIAL.lock().unwrap();
    std::env::set_var("MEOWSE_RETRY_DELAY_MS", "10");
    let home = temp_home("trust");
    let auth = util::new_id("auth");
    let app = fake_pi_app(&home, &auth);
    let port = start_server(app.clone());
    let (_, chat) = http_req(port, "POST", "/api/chats", &auth, Some(json!({"title": "信任修復"})));
    let chat_id = chat["id"].as_str().unwrap().to_string();

    // 子代理正常完成：handoff 卡回主對話 + Inbox
    let (_, v) = tool(port, &auth, "subagent_spawn",
        json!({"task": "整理重點", "context": "主對話在談半導體"}), &chat_id, false);
    assert_eq!(v["card"]["type"], "subagent");
    assert_eq!(v["card"]["status"], "running");
    let sub_id = v["subagentId"].as_str().unwrap().to_string();
    wait_until(|| {
        let (_, v) = http_req(port, "GET", "/api/subagents", &auth, None);
        v.as_array().unwrap().iter()
            .any(|s| s["id"] == sub_id && s["status"] == "done")
    }, "子代理完成");
    let (_, c) = http_req(port, "GET", &format!("/api/chats/{}", chat_id), &auth, None);
    assert!(c["messages"].as_array().unwrap().iter().any(|m|
        m["card"]["type"] == "subagent" && m["card"]["status"] == "done"),
        "handoff 卡應回主對話");
    let (_, v) = http_req(port, "GET", "/api/subagents", &auth, None);
    let done_sub = v.as_array().unwrap().iter().find(|s| s["id"] == sub_id).unwrap();
    assert!(done_sub["context"].as_str().unwrap().contains("半導體"), "context 有保存");

    // 子代理真 Stop：慢任務被 kill、狀態 stopped 不被覆寫、不誤通知完成
    let (_, v) = tool(port, &auth, "subagent_spawn",
        json!({"task": "[[meowse-slow]] 慢查證"}), &chat_id, false);
    let slow_id = v["subagentId"].as_str().unwrap().to_string();
    std::thread::sleep(Duration::from_millis(800));
    let (status, v) = http_req(port, "POST",
        &format!("/api/subagents/{}/stop", slow_id), &auth, Some(json!({})));
    assert_eq!(status, 200, "{}", v);
    assert_eq!(v["status"], "stopped");
    assert_eq!(v["killed"], true, "應真 kill Pi 子程序 handle");
    std::thread::sleep(Duration::from_millis(2500));
    let (_, v) = http_req(port, "GET", "/api/subagents", &auth, None);
    let slow = v.as_array().unwrap().iter().find(|s| s["id"] == slow_id).unwrap();
    assert_eq!(slow["status"], "stopped", "完成路徑不可覆寫已停止");
    let (_, v) = http_req(port, "GET", "/api/inbox", &auth, None);
    assert!(v.as_array().unwrap().iter().all(|i|
        !i["title"].as_str().unwrap_or("").contains("慢查證")),
        "已停止不應進 Inbox 誤通知");
    let (_, v) = http_req(port, "GET", "/api/activity", &auth, None);
    assert!(v["notifications"].as_array().unwrap().iter().all(|n|
        !n["message"].as_str().unwrap_or("").contains("慢查證")),
        "已停止不應跳完成通知");

    // Permissions Spaces：deny 擋讀寫；ask 寫入跳卡
    let space_path = "workspace/spaces/v07-note.html";
    let (status, _) = http_req(port, "POST", "/api/spaces/file", &auth,
        Some(json!({"path": space_path, "content": "<h1>hi</h1>"})));
    assert_eq!(status, 200);
    http_req(port, "PUT", "/api/permissions", &auth, Some(json!({"permissions": {
        "connectors": {}, "websites": {},
        "spaces": {space_path: "deny"}, "schedules": {}}})));
    let (status, v) = http_req(port, "GET",
        &format!("/api/spaces/file?path={}", space_path), &auth, None);
    assert_eq!(status, 400, "space deny 擋讀: {}", v);
    let (status, _) = http_req(port, "POST", "/api/spaces/file", &auth,
        Some(json!({"path": space_path, "content": "x"})));
    assert_eq!(status, 400, "space deny 擋寫");
    http_req(port, "PUT", "/api/permissions", &auth, Some(json!({"permissions": {
        "connectors": {}, "websites": {},
        "spaces": {space_path: "ask"}, "schedules": {}}})));
    let (p2, a2) = (port, auth.clone());
    let writer = std::thread::spawn(move || http_req(p2, "POST", "/api/spaces/file", &a2,
        Some(json!({"path": space_path, "content": "<h1>ask</h1>"}))));
    answer_next_help(port, &auth, "", true);
    assert_eq!(writer.join().unwrap().0, 200, "space ask 核准後可寫");

    // Permissions Schedules：deny 擋手動+自動；ask 不自動跑、手動可跑
    let (_, v) = http_req(port, "POST", "/api/schedules", &auth,
        Some(json!({"name": "權限排程", "prompt": "整理重點",
                    "kind": "interval", "expr": "1d", "target": "inbox"})));
    let sched: Schedule = serde_json::from_value(v.clone()).unwrap();
    http_req(port, "PUT", "/api/permissions", &auth, Some(json!({"permissions": {
        "connectors": {}, "websites": {}, "spaces": {},
        "schedules": {sched.id.clone(): "deny"}}})));
    let (status, _) = http_req(port, "POST",
        &format!("/api/schedules/{}/run", sched.id), &auth, Some(json!({})));
    assert_eq!(status, 400, "schedule deny 擋手動執行");
    app.execute_schedule_opts(&sched, false, false);
    let (_, v) = http_req(port, "GET", "/api/schedules", &auth, None);
    let s = v.as_array().unwrap().iter().find(|x| x["id"] == sched.id).unwrap();
    assert!(s["runHistory"][0]["summary"].as_str().unwrap().contains("Deny"));
    http_req(port, "PUT", "/api/permissions", &auth, Some(json!({"permissions": {
        "connectors": {}, "websites": {}, "spaces": {},
        "schedules": {sched.id.clone(): "ask"}}})));
    app.execute_schedule_opts(&sched, false, false);
    let (_, v) = http_req(port, "GET", "/api/inbox", &auth, None);
    assert!(v.as_array().unwrap().iter().any(|i|
        i["title"].as_str().unwrap_or("").contains("等待核准")),
        "schedule ask 應進 Inbox 等核准");
    app.execute_schedule_opts(&sched, false, true);
    let (_, v) = http_req(port, "GET", "/api/schedules", &auth, None);
    let s = v.as_array().unwrap().iter().find(|x| x["id"] == sched.id).unwrap();
    assert_eq!(s["runHistory"][0]["status"], "done", "手動執行即核准");

    // Browser 四權限後端真生效
    let browser_action = |action: &str, params: Value, background: bool| {
        http_req(port, "POST", "/api/browser/action", &auth,
            Some(json!({"action": action, "params": params,
                        "chatId": chat_id, "background": background, "manual": false})))
    };
    let (status, v) = http_req(port, "PUT", "/api/browser/config", &auth,
        Some(json!({"visit": "deny", "download": "ask",
                    "upload": "ask", "credentialFill": "deny"})));
    assert_eq!(status, 200, "{}", v);
    assert_eq!(v["permissions"]["visit"], "deny");
    let (status, v) = browser_action("open", json!({"url": "https://example.com"}), false);
    assert_eq!(status, 403, "visit deny: {}", v);
    http_req(port, "PUT", "/api/browser/config", &auth,
        Some(json!({"visit": "allow", "download": "deny", "upload": "deny"})));
    let (status, v) = browser_action("open",
        json!({"url": "https://example.com/report.pdf"}), false);
    assert_eq!(status, 403, "download deny: {}", v);
    assert!(v["error"].as_str().unwrap_or("").contains("下載")
        || v.to_string().contains("下載"), "{}", v);
    let (status, _) = browser_action("upload",
        json!({"selector": "#file", "path": "/tmp/x"}), false);
    assert_eq!(status, 403, "upload deny");
    let (status, v) = browser_action("type",
        json!({"selector": "#otp-code", "value": "placeholder-input"}), false);
    assert_eq!(status, 403, "credential deny: {}", v);
    // credentialFill 不接受 allow
    let (status, _) = http_req(port, "PUT", "/api/browser/config", &auth,
        Some(json!({"credentialFill": "allow"})));
    assert_eq!(status, 400, "credentialFill allow 應拒絕");
    // download ask + 背景擋
    http_req(port, "PUT", "/api/browser/config", &auth,
        Some(json!({"download": "ask", "upload": "ask", "credentialFill": "ask"})));
    let (status, _) = browser_action("open",
        json!({"url": "https://example.com/report.pdf"}), true);
    assert_eq!(status, 403, "download ask 背景擋");
    let (status, _) = browser_action("type",
        json!({"selector": "#otp-code", "value": "placeholder-input"}), true);
    assert_eq!(status, 403, "credential ask 背景擋");
    // GET /api/browser 帶四權限供 UI
    let (_, v) = http_req(port, "GET", "/api/browser", &auth, None);
    assert_eq!(v["permissions"]["download"], "ask");
    assert_eq!(v["credentialFill"], "ask");

    // 排程失敗 error 通知：免打擾全天也跳 error（不只 Inbox）
    http_req(port, "PUT", "/api/config", &auth,
        Some(json!({"quietHours": "00:00-23:59", "notifications": true})));
    let (_, v) = http_req(port, "POST", "/api/schedules", &auth,
        Some(json!({"name": "必失敗通知排程", "prompt": "[[meowse-fail]] 做事",
                    "kind": "interval", "expr": "1d", "target": "inbox"})));
    let fail_sched: Schedule = serde_json::from_value(v).unwrap();
    app.execute_schedule_opts(&fail_sched, false, false);
    let (_, v) = http_req(port, "GET", "/api/activity", &auth, None);
    assert!(v["notifications"].as_array().unwrap().iter().any(|n|
        n["level"] == "error"
        && n["message"].as_str().unwrap_or("").contains("必失敗通知排程")),
        "失敗應跳 error 通知（免打擾也跳）: {}", v["notifications"]);
    http_req(port, "PUT", "/api/config", &auth,
        Some(json!({"quietHours": "00:00-00:00"})));

    // session 記憶刷新重放上下文
    http_req(port, "POST", &format!("/api/chats/{}/messages", chat_id), &auth,
        Some(json!({"text": "第一則談烏龍茶訂單", "mode": "fast"})));
    wait_until(|| {
        let (_, c) = http_req(port, "GET", &format!("/api/chats/{}", chat_id), &auth, None);
        c["messages"].as_array().unwrap().iter()
            .any(|m| m["role"] == "assistant")
    }, "第一則回覆");
    std::fs::write(home.join("MEMORY.md"), "# MEMORY\n新事實：改喝綠茶\n").unwrap();
    std::thread::sleep(Duration::from_millis(60));
    http_req(port, "POST", &format!("/api/chats/{}/messages", chat_id), &auth,
        Some(json!({"text": "第二則接續", "mode": "fast"})));
    wait_until(|| {
        let (_, c) = http_req(port, "GET", &format!("/api/chats/{}", chat_id), &auth, None);
        c["messages"].as_array().unwrap().iter().any(|m|
            m["role"] == "assistant"
            && m["text"].as_str().unwrap_or("").contains("上下文重放"))
    }, "刷新後應重放上下文摘要給新 session");

    std::env::remove_var("MEOWSE_PI");
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn v07_mcp_connector_ask_forces_approval_card() {
    let _guard = SERIAL.lock().unwrap();
    let home = temp_home("mcpask");
    let auth = util::new_id("auth");
    let fake = format!("{}/tools/fake-mcp.py", env!("CARGO_MANIFEST_DIR"));
    std::fs::write(
        home.join("mcp.json"),
        json!({"mcpServers": {"fake": {
            "command": "python3", "args": [fake, "stdio"],
            "enabled": true, "allowBackground": true, "timeoutSecs": 10
        }}})
        .to_string(),
    )
    .unwrap();
    let app = App::new(home.clone(), auth.clone(), true);
    enable_local_approval(&app, &auth);
    let port = start_server(app);

    // 唯讀工具原本 allow：直接成功
    let (status, v) = http_req(port, "POST", "/api/mcp/call", &auth,
        Some(json!({"server": "fake", "tool": "search_issues",
                    "arguments": {"query": "bug"}})));
    assert_eq!(status, 200, "read allow: {}", v);

    // connector=Ask：唯讀工具也跳核准卡，核准後成功
    http_req(port, "PUT", "/api/permissions", &auth, Some(json!({"permissions": {
        "connectors": {"fake": "ask"}, "websites": {}, "spaces": {}, "schedules": {}}})));
    let (p2, a2) = (port, auth.clone());
    let caller = std::thread::spawn(move || http_req(p2, "POST", "/api/mcp/call", &a2,
        Some(json!({"server": "fake", "tool": "search_issues",
                    "arguments": {"query": "bug"}, "chatId": "chat-x"}))));
    answer_next_help(port, &auth, "chat-x", true);
    let (status, v) = caller.join().unwrap();
    assert_eq!(status, 200, "connector ask 核准後成功: {}", v);

    // connector=Ask + 背景：直接擋
    let (status, _) = http_req(port, "POST", "/api/mcp/call", &auth,
        Some(json!({"server": "fake", "tool": "search_issues",
                    "arguments": {"query": "bug"}, "background": true})));
    assert_eq!(status, 403, "connector ask 背景擋");

    // connector=Deny：擋
    http_req(port, "PUT", "/api/permissions", &auth, Some(json!({"permissions": {
        "connectors": {"fake": "deny"}, "websites": {}, "spaces": {}, "schedules": {}}})));
    let (status, _) = http_req(port, "POST", "/api/mcp/call", &auth,
        Some(json!({"server": "fake", "tool": "search_issues",
                    "arguments": {"query": "bug"}})));
    assert_eq!(status, 403, "connector deny 擋");
    let _ = std::fs::remove_dir_all(&home);
}
