//! v0.6 整合測試：Agent 工具閉環、巡邏變化、ideas 產卡、失敗重試、once 補跑、徽章渲染。
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use meowse::app::App;
use meowse::http::{self, Request, Response};
use meowse::store::{Db, Schedule};
use meowse::util;
use serde_json::{json, Value};

static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());
/// 測試 auth 值執行期產生（硬規則：測試不含假 credentials 字面量）
fn auth() -> &'static str {
    static AUTH: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    AUTH.get_or_init(|| util::new_id("auth"))
}


fn temp_home(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("meowse-v06it-{}-{}", tag, util::new_id("t")));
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

fn http_req(port: u16, method: &str, path: &str, token: &str, body: Option<Value>) -> (u16, Value) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
    let body_str = body.map(|b| b.to_string()).unwrap_or_default();
    let req = format!(
        "{} {} HTTP/1.1\r\nHost: 127.0.0.1\r\nX-Meowse-Token: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        method, path, token, body_str.len(), body_str
    );
    stream.write_all(req.as_bytes()).unwrap();
    let mut raw = String::new();
    stream.read_to_string(&mut raw).unwrap();
    let status: u16 = raw.split_whitespace().nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
    let json_part = raw.split("\r\n\r\n").nth(1).unwrap_or("{}");
    (status, serde_json::from_str(json_part).unwrap_or(json!({})))
}

fn fake_pi_app(home: &PathBuf) -> Arc<App> {
    let fake = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tools/fake-pi.py");
    let wrapper = home.join("fake-pi");
    std::fs::write(&wrapper, format!("#!/bin/sh\nexec python3 \"{}\" \"$@\"\n", fake.display())).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    std::env::set_var("MEOWSE_PI", wrapper.display().to_string());
    let app = App::new(home.clone(), auth().into(), false);
    assert!(!app.demo, "fake-pi 應被偵測");
    // v0.18 權限簡化後本地預設放行；本檔驗確認卡流程，先開啟本地核准
    let mut headers = std::collections::HashMap::new();
    headers.insert(["x-meowse", "token"].join("-"), auth().to_string());
    app.handle(meowse::http::Request {
        method: "PUT".into(), path: "/api/config".into(), http_version: "HTTP/1.1".into(),
        query: std::collections::HashMap::new(), headers,
        body: json!({"localApproval": true}).to_string().into_bytes(),
        peer: "127.0.0.1".into(),
    });
    app
}

fn tool(port: u16, name: &str, args: Value, chat_id: &str, background: bool) -> (u16, Value) {
    http_req(port, "POST", "/api/agent/tools", auth(),
        Some(json!({"tool": name, "arguments": args, "chatId": chat_id, "background": background})))
}

/// 回答下一個 pending help（確認卡）
fn answer_next_help(port: u16, chat_id: &str) {
    for _ in 0..100 {
        let (_, v) = http_req(port, "GET", "/api/approvals", auth(), None);
        if let Some(h) = v["pending"].as_array().and_then(|a| a.first()) {
            let id = h["id"].as_str().unwrap().to_string();
            http_req(port, "POST", "/api/help", auth(),
                Some(json!({"chatId": chat_id, "helpId": id, "confirmed": true})));
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    panic!("確認卡未出現");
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
fn v06_agent_tools_crud_and_memory_e2e() {
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    std::env::set_var("MEOWSE_RETRY_DELAY_MS", "10");
    let home = temp_home("tools");
    let app = fake_pi_app(&home);
    let port = start_server(app.clone());

    // token 驗證
    let (status, _) = http_req(port, "POST", "/api/agent/tools", "wrong",
        Some(json!({"tool": "schedule_list", "arguments": {}})));
    assert_eq!(status, 401);
    // chat 歸屬驗證
    let (status, v) = tool(port, "schedule_list", json!({}), "chat-nonexistent", false);
    assert_eq!(status, 400, "{}", v);
    assert!(v["error"].as_str().unwrap().contains("歸屬"));

    let (_, chat) = http_req(port, "POST", "/api/chats", auth(), Some(json!({"title": "工具測試"})));
    let chat_id = chat["id"].as_str().unwrap().to_string();

    // schedule_create（參數驗證 + 排程卡進對話）
    let (status, v) = tool(port, "schedule_create",
        json!({"name": "壞排程", "prompt": "x", "kind": "cron", "expr": "99 * * * *"}), &chat_id, false);
    assert_eq!(status, 400);
    assert!(v["error"].as_str().unwrap().contains("cron"), "白話錯誤: {}", v);
    let (status, v) = tool(port, "schedule_create",
        json!({"name": "每日晨報測試", "prompt": "整理今日重點", "kind": "cron", "expr": "30 8 * * *"}),
        &chat_id, false);
    assert_eq!(status, 200, "{}", v);
    let sched_id = v["schedule"]["id"].as_str().unwrap().to_string();
    assert!(v["schedule"]["nextRun"].as_i64().unwrap() > util::now_ms());
    let (_, c) = http_req(port, "GET", &format!("/api/chats/{}", chat_id), auth(), None);
    let card_msg = c["messages"].as_array().unwrap().iter()
        .find(|m| m["card"]["type"] == "schedule").expect("對話應出現排程卡");
    assert_eq!(card_msg["card"]["name"], "每日晨報測試");

    // list / update（Edit in chat 真改）
    let (_, v) = tool(port, "schedule_list", json!({}), &chat_id, false);
    assert!(v["schedules"].as_array().unwrap().iter().any(|s| s["id"] == sched_id));
    let (status, v) = tool(port, "schedule_update",
        json!({"id": sched_id, "expr": "0 9 * * *", "name": "改名晨報"}), &chat_id, false);
    assert_eq!(status, 200, "{}", v);
    assert_eq!(v["schedule"]["name"], "改名晨報");
    assert_eq!(v["schedule"]["expr"], "0 9 * * *");

    // run_now（fake-pi 執行，結果回原對話）
    let (status, _) = tool(port, "schedule_run_now", json!({"id": sched_id}), &chat_id, false);
    assert_eq!(status, 200);
    let mut ran = false;
    for _ in 0..50 {
        std::thread::sleep(Duration::from_millis(200));
        let (_, v) = tool(port, "schedule_list", json!({}), &chat_id, false);
        if let Some(s) = v["schedules"].as_array().unwrap().iter().find(|s| s["id"] == sched_id) {
            // 執行開始會先寫 running 標記，完成才取代為 done；等到 done 再斷言
            if s["runHistory"][0]["status"] == "done" {
                ran = true;
                break;
            }
        }
    }
    assert!(ran, "run_now 應完成並記 history");

    // delete：背景拒絕；前景跳確認卡，確認後真刪
    let (status, v) = tool(port, "schedule_delete", json!({"id": sched_id}), &chat_id, true);
    assert_eq!(status, 400);
    assert!(v["error"].as_str().unwrap().contains("背景"));
    let p2 = port;
    let cid2 = chat_id.clone();
    let sid2 = sched_id.clone();
    let deleter = std::thread::spawn(move || tool(p2, "schedule_delete", json!({"id": sid2}), &cid2, false));
    answer_next_help(port, &chat_id);
    let (status, _) = deleter.join().unwrap();
    assert_eq!(status, 200);
    let (_, v) = tool(port, "schedule_list", json!({}), &chat_id, false);
    assert!(v["schedules"].as_array().unwrap().iter().all(|s| s["id"] != sched_id));

    // memory_save 去重 + search 真 TF-IDF + forget 確認卡
    let (_, v) = tool(port, "memory_save", json!({"text": "使用者喜歡烏龍茶"}), &chat_id, false);
    assert_eq!(v["exists"], false, "{}", v);
    let (_, v) = tool(port, "memory_save", json!({"text": "使用者喜歡烏龍茶"}), &chat_id, false);
    assert_eq!(v["exists"], true, "去重回報已存在");
    let (_, v) = tool(port, "memory_search", json!({"query": "烏龍茶"}), &chat_id, false);
    assert!(v["totalMatches"].as_u64().unwrap() >= 1);
    assert_eq!(v["hits"][0]["method"], "tfidf-bigram");
    assert!(v["hits"][0]["path"].as_str().is_some() && v["hits"][0]["line"].as_u64().is_some());

    let p3 = port;
    let cid3 = chat_id.clone();
    let forgetter = std::thread::spawn(move ||
        tool(p3, "memory_forget", json!({"query": "烏龍茶"}), &cid3, false));
    answer_next_help(port, &chat_id);
    let (status, v) = forgetter.join().unwrap();
    assert_eq!(status, 200, "{}", v);
    assert!(v["removed"].as_u64().unwrap() >= 1);
    assert_eq!(v["remaining"], 0);
    let (_, v) = tool(port, "memory_search", json!({"query": "烏龍茶"}), &chat_id, false);
    assert_eq!(v["totalMatches"], 0, "forget 後搜不到");

    // fake-pi 工具呼叫路徑（模擬 extension：prompt 標記 -> fake-pi 打 API）
    let (text, steps) = app.run_oneshot_ctx(
        "幫我建排程 [[meowse-tool:schedule_create:{\"name\":\"fake工具排程\",\"prompt\":\"做事\",\"kind\":\"interval\",\"expr\":\"2h\"}]]",
        "fast", false, &chat_id).unwrap();
    assert!(text.contains("fake工具排程") || text.contains("已建立"), "{}", text);
    assert!(steps.iter().any(|s| s.name == "schedule_create"));
    let (_, v) = tool(port, "schedule_list", json!({}), &chat_id, false);
    assert!(v["schedules"].as_array().unwrap().iter().any(|s| s["name"] == "fake工具排程"));

    std::env::remove_var("MEOWSE_PI");
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn v06_patrol_change_detection_ideas_and_failure_retry() {
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    std::env::set_var("MEOWSE_RETRY_DELAY_MS", "10");
    let home = temp_home("patrol");
    let app = fake_pi_app(&home);
    let port = start_server(app.clone());
    // 高頻率 + 無免打擾，避免 cap/時段干擾
    http_req(port, "PUT", "/api/config", auth(),
        Some(json!({"proactiveFrequency": "high", "quietHours": "00:00-00:00",
                    "proactiveTopics": "目標逾期", "feedPrompt": "AI 與半導體"})));

    let get_sched = |cat: &str| -> Schedule {
        let (_, v) = http_req(port, "GET", "/api/schedules", auth(), None);
        let s = v.as_array().unwrap().iter()
            .find(|s| s["category"] == cat).expect("seed 排程存在").clone();
        serde_json::from_value(s).unwrap()
    };
    let inbox_count = |source: &str| -> usize {
        let (_, v) = http_req(port, "GET", "/api/inbox", auth(), None);
        v.as_array().unwrap().iter().filter(|i| i["source"] == source).count()
    };

    // 巡邏：首次有變化 -> Inbox；第二次無變化 -> 不通知只記 history skipped
    let patrol = get_sched("patrol");
    app.execute_schedule_opts(&patrol, false, false);
    assert_eq!(inbox_count("patrol"), 1, "首次巡邏應進 Inbox");
    app.execute_schedule_opts(&patrol, false, false);
    assert_eq!(inbox_count("patrol"), 1, "無變化不通知");
    let patrol2 = get_sched("patrol");
    assert_eq!(patrol2.run_history[0]["status"], "skipped");
    // 有變化（新目標）-> 再通知
    http_req(port, "POST", "/api/goals", auth(), Some(json!({"title": "新目標觸發巡邏"})));
    app.execute_schedule_opts(&patrol, false, false);
    assert_eq!(inbox_count("patrol"), 2, "有變化才通知");

    // proactive 關閉：巡邏不跑
    http_req(port, "PUT", "/api/config", auth(), Some(json!({"proactiveEnabled": false})));
    http_req(port, "POST", "/api/goals", auth(), Some(json!({"title": "又一個目標"})));
    app.execute_schedule_opts(&patrol, false, false);
    assert_eq!(inbox_count("patrol"), 2, "proactive 關閉巡邏不跑");
    http_req(port, "PUT", "/api/config", auth(), Some(json!({"proactiveEnabled": true})));

    // ideas-daily 產卡 + 去重（第二次全重複 -> 誠實失敗進 Inbox）
    let ideas = get_sched("ideas");
    let before = http_req(port, "GET", "/api/ideas", auth(), None).1
        .as_array().unwrap().len();
    app.execute_schedule_opts(&ideas, false, false);
    let after = http_req(port, "GET", "/api/ideas", auth(), None).1;
    assert!(after.as_array().unwrap().len() >= before + 3, "ideas-daily 應產卡");
    assert!(after.as_array().unwrap().iter().any(|i| i["title"] == "整理記憶筆記"));
    app.execute_schedule_opts(&ideas, false, false);
    let ideas2 = get_sched("ideas");
    assert_eq!(ideas2.run_history[0]["status"], "failed", "全重複應誠實記失敗");

    // feed-daily 產 Feed
    let feed = get_sched("feed");
    app.execute_schedule_opts(&feed, false, false);
    let (_, v) = http_req(port, "GET", "/api/feed", auth(), None);
    assert!(v.as_array().unwrap().iter().any(|f| f["body"].as_str().unwrap_or("").contains("fake")),
        "feed-daily 應產帖");

    // 失敗重試一次 + 誠實通知文案 + history attempt
    let (_, v) = http_req(port, "POST", "/api/schedules", auth(),
        Some(json!({"name": "必失敗排程", "prompt": "[[meowse-fail]] 做事",
                    "kind": "interval", "expr": "1d", "target": "chat", "chatId": "chat-deleted"})));
    let fail_sched: Schedule = serde_json::from_value(v).unwrap();
    app.execute_schedule_opts(&fail_sched, false, false);
    let (_, v) = http_req(port, "GET", "/api/schedules", auth(), None);
    let fs = v.as_array().unwrap().iter().find(|s| s["id"] == fail_sched.id).unwrap();
    assert_eq!(fs["runHistory"][0]["status"], "failed");
    assert_eq!(fs["runHistory"][0]["attempt"], 2, "重試一次共 2 次嘗試");
    let (_, v) = http_req(port, "GET", "/api/inbox", auth(), None);
    let fail_item = v.as_array().unwrap().iter()
        .find(|i| i["title"].as_str().unwrap_or("").contains("必失敗排程"))
        .expect("失敗應 fallback Inbox（target chat 不存在）");
    assert!(fail_item["title"].as_str().unwrap().contains("執行失敗"), "誠實文案");
    assert!(fail_item["body"].as_str().unwrap().contains("沒跑完"));

    // 每日萃取（fake-pi）：事實寫入 + 去重
    let (_, chat) = http_req(port, "POST", "/api/chats", auth(), Some(json!({"title": "萃取來源"})));
    let cid = chat["id"].as_str().unwrap().to_string();
    http_req(port, "POST", &format!("/api/chats/{}/messages", cid), auth(),
        Some(json!({"text": "我喜歡烏龍茶，每週五做回顧", "mode": "fast"})));
    std::thread::sleep(Duration::from_millis(800));
    let extract = get_sched("memory-extract");
    app.execute_schedule_opts(&extract, false, false);
    let (_, v) = tool(port, "memory_search", json!({"query": "烏龍茶"}), "", false);
    assert!(v["totalMatches"].as_u64().unwrap() >= 1, "萃取事實應可搜到: {}", v);

    // 安靜後回顧（fake-pi）：結果進 Inbox + 事實萃取
    app.run_quiet_review();
    let (_, v) = http_req(port, "GET", "/api/inbox", auth(), None);
    assert!(v.as_array().unwrap().iter().any(|i| i["source"] == "quiet-review"),
        "安靜回顧應進 Inbox");

    // 目標 mute：check-in 執行被 gate 跳過
    let (_, goal) = http_req(port, "POST", "/api/goals", auth(),
        Some(json!({"title": "靜音目標測試"})));
    let gid = goal["id"].as_str().unwrap().to_string();
    http_req(port, "PATCH", &format!("/api/goals/{}", gid), auth(),
        Some(json!({"muted": true})));
    let (_, v) = http_req(port, "POST", "/api/schedules", auth(),
        Some(json!({"name": "目標 check-in：靜音目標測試", "prompt": "檢查進度",
                    "kind": "cron", "expr": "0 10 * * *", "target": "inbox", "goalId": gid})));
    let checkin: Schedule = serde_json::from_value(v).unwrap();
    app.execute_schedule_opts(&checkin, false, false);
    let (_, v) = http_req(port, "GET", "/api/schedules", auth(), None);
    let cs = v.as_array().unwrap().iter().find(|s| s["id"] == checkin.id).unwrap();
    assert_eq!(cs["runHistory"][0]["status"], "skipped", "mute 應跳過 check-in");
    assert!(cs["runHistory"][0]["summary"].as_str().unwrap().contains("靜音"));

    std::env::remove_var("MEOWSE_PI");
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn v06_once_missed_late_rerun_and_badge_rendering() {
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let home = temp_home("missed");
    // 預置 data.json：once 排程已錯過 1 小時
    let mut db = Db::default();
    db.config.seeded_proactive = true;
    db.config.seeded_intro = true;
    db.schedules.push(Schedule {
        id: "sched-late".into(), name: "錯過的一次性".into(), prompt: "補跑測試".into(),
        kind: "once".into(), expr: "2020-01-01 09:00".into(), enabled: true,
        target: "inbox".into(), mode: "fast".into(),
        next_run: Some(util::now_ms() - 3_600_000), category: "user".into(),
        ..Default::default()
    });
    std::fs::write(home.join("data.json"), serde_json::to_string_pretty(&db).unwrap()).unwrap();
    let app = App::new(home.clone(), auth().into(), true); // DEMO
    let port = start_server(app);
    let mut found = false;
    for _ in 0..50 {
        std::thread::sleep(Duration::from_millis(200));
        let (_, v) = http_req(port, "GET", "/api/inbox", auth(), None);
        if v.as_array().unwrap().iter().any(|i|
            i["title"].as_str().unwrap_or("").contains("遲到補跑")) {
            found = true;
            break;
        }
    }
    assert!(found, "once 錯過應補跑一次並標示遲到");
    let (_, v) = http_req(port, "GET", "/api/schedules", auth(), None);
    let s = v.as_array().unwrap().iter().find(|s| s["id"] == "sched-late").unwrap();
    assert_eq!(s["enabled"], false);
    assert_eq!(s["missed"], 1);
    assert_eq!(s["runHistory"][0]["late"], true);

    // session 記憶刷新：改 MEMORY 後下一則訊息重啟並記 Activity
    let (_, chat) = http_req(port, "POST", "/api/chats", auth(), Some(json!({"title": "刷新測試"})));
    let cid = chat["id"].as_str().unwrap().to_string();
    http_req(port, "POST", &format!("/api/chats/{}/messages", cid), auth(),
        Some(json!({"text": "第一則", "mode": "fast"})));
    std::thread::sleep(Duration::from_millis(1200));
    std::fs::write(home.join("MEMORY.md"), "# MEMORY\n新事實：改喝綠茶\n").unwrap();
    // 確保 mtime 明顯變化
    std::thread::sleep(Duration::from_millis(50));
    http_req(port, "POST", &format!("/api/chats/{}/messages", cid), auth(),
        Some(json!({"text": "第二則", "mode": "fast"})));
    std::thread::sleep(Duration::from_millis(800));
    let (_, v) = http_req(port, "GET", "/api/activity", auth(), None);
    assert!(v["activity"].as_array().unwrap().iter().any(|a|
        a["text"].as_str().unwrap_or("").contains("session 將於下一則訊息重啟")),
        "記憶變更應觸發 session 刷新: {}", v["activity"]);

    // 未讀徽章真渲染（rail + 手機分頁 + SSE inbox 更新）
    let html = assets_text();
    assert!(html.contains("function unreadBadge()"), "徽章渲染函式");
    assert!(html.contains("${unreadBadge()}"), "rail 徽章");
    assert!(html.contains("t[0]===\"chat\"?unreadBadge()"), "手機分頁徽章");
    assert!(html.contains("case \"inbox\":guard(refreshBadges())"), "SSE 更新徽章");
    assert!(html.contains("data-schedcard"), "排程卡按鈕");
    let _ = std::fs::remove_dir_all(&home);
}
