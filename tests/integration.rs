use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use meowse::app::App;
use meowse::http::{self, Request, Response};
use meowse::util;
use serde_json::{json, Value};

static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());
/// 測試 auth 值執行期產生（硬規則：測試不含假 credentials 字面量）
fn auth() -> &'static str {
    static AUTH: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    AUTH.get_or_init(|| util::new_id("auth"))
}


fn temp_home(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("meowse-it-{}-{}", tag, util::new_id("t")));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn start_server(app: Arc<App>) -> u16 {
    // 找空埠
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let handler: http::Handler =
        Arc::new(move |req: Request| -> Response { app.handle(req) });
    std::thread::spawn(move || {
        let _ = http::serve(port, handler);
    });
    for _ in 0..50 {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() { break; }
        std::thread::sleep(Duration::from_millis(100));
    }
    port
}

fn http_req(port: u16, method: &str, path: &str, token: &str, body: Option<Value>) -> (u16, Value) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
    let body_str = body.map(|b| b.to_string()).unwrap_or_default();
    let req = format!(
        "{} {} HTTP/1.1\r\nHost: 127.0.0.1\r\nX-Meowse-Token: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        method,
        path,
        token,
        body_str.len(),
        body_str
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

#[test]
fn http_api_demo_flow() {
    let _guard = SERIAL.lock().unwrap();
    let home = temp_home("demo");
    let app = App::new(home.clone(), auth().into(), true);
    let port = start_server(app);

    // 無 token -> 401
    let (status, _) = http_req(port, "GET", "/api/status", "wrong", None);
    assert_eq!(status, 401);

    let (status, v) = http_req(port, "GET", "/api/status", auth(), None);
    assert_eq!(status, 200);
    assert_eq!(v["demo"], true);

    // 建對話 + 送訊息（DEMO echo）
    let (_, chat) = http_req(port, "POST", "/api/chats", auth(), Some(json!({"title":"測試"})));
    let chat_id = chat["id"].as_str().unwrap().to_string();
    let (status, v) = http_req(
        port,
        "POST",
        &format!("/api/chats/{}/messages", chat_id),
        auth(),
        Some(json!({"text":"你好 Meowse","mode":"auto"})),
    );
    assert_eq!(status, 200, "post message: {}", v);
    assert!(v["routed"].as_str().unwrap().contains("DEMO") || v["ok"] == true);

    // 等串流完成，訊息持久化
    let mut found = false;
    for _ in 0..50 {
        std::thread::sleep(Duration::from_millis(200));
        let (_, c) = http_req(port, "GET", &format!("/api/chats/{}", chat_id), auth(), None);
        let msgs = c["messages"].as_array().cloned().unwrap_or_default();
        if msgs.iter().any(|m| m["role"] == "assistant" && m["text"].as_str().unwrap_or("").contains("DEMO")) {
            found = true;
            // 步驟有記錄
            let steps = msgs
                .iter()
                .find(|m| m["role"] == "assistant")
                .map(|m| m["steps"].as_array().map(|a| a.len()).unwrap_or(0))
                .unwrap_or(0);
            assert!(steps >= 1, "應有工具步驟");
            break;
        }
    }
    assert!(found, "DEMO 回覆應持久化到對話");

    // 目標 CRUD + 追蹤
    let (_, goal) = http_req(port, "POST", "/api/goals", auth(), Some(json!({"title":"學 Rust"})));
    let gid = goal["id"].as_str().unwrap().to_string();
    let (status, _) = http_req(
        port,
        "POST",
        &format!("/api/goals/{}/log", gid),
        auth(),
        Some(json!({"text":"完成第一章"})),
    );
    assert_eq!(status, 200);

    // 排程範本 + cron 驗證
    let (status, _) = http_req(
        port,
        "POST",
        "/api/schedules/template",
        auth(),
        Some(json!({"name":"morning-brief"})),
    );
    assert_eq!(status, 200);
    let (status, _) = http_req(
        port,
        "POST",
        "/api/schedules",
        auth(),
        Some(json!({"name":"壞排程","prompt":"x","kind":"cron","expr":"99 * * * *"})),
    );
    assert_eq!(status, 400);

    // 記憶搜尋
    let (_, hits) = http_req(port, "GET", "/api/memory/search?q=Meowse", auth(), None);
    // v0.20.1 回 {indexing, results}
    assert!(hits["results"].as_array().map(|a| !a.is_empty()).unwrap_or(false), "{}", hits);
    assert!(hits["indexing"].is_boolean());

    // 匯出
    let (status, v) = http_req(port, "POST", "/api/export", auth(), Some(json!({})));
    assert_eq!(status, 200);
    assert!(v["content"].as_str().unwrap().contains("meowse"));

    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn fake_pi_integration() {
    let _guard = SERIAL.lock().unwrap();
    // 用 tools/fake-pi.py 當 Pi：驗證 RPC 串流、tool 事件、confirm 核准往返、模型匹配
    let fake = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tools/fake-pi.py");
    assert!(fake.exists(), "fake-pi.py 應存在");
    std::env::set_var("MEOWSE_PI", format!("python3:{}", fake.display()));
    // MEOWSE_PI 需是可執行檔路徑；建立 wrapper script
    let home = temp_home("fakepi");
    let wrapper = home.join("fake-pi");
    std::fs::write(
        &wrapper,
        format!("#!/bin/sh\nexec python3 \"{}\" \"$@\"\n", fake.display()),
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    std::env::set_var("MEOWSE_PI", wrapper.display().to_string());

    let app = App::new(home.clone(), auth().into(), false);
    assert!(!app.demo, "有 fake-pi 時不應進 DEMO");
    // 等模型探測
    std::thread::sleep(Duration::from_secs(2));
    let port = start_server(app.clone());
    let (_, status) = http_req(port, "GET", "/api/status", auth(), None);
    assert_eq!(status["pi"]["found"], true, "status: {}", status);
    let models = status["models"].as_array().cloned().unwrap_or_default();
    assert!(models.len() >= 2, "應探測到 fake 模型: {}", status);
    // deep 路由應命中 opus
    let deep_id = status["routing"]["deep"]["id"].as_str().unwrap_or("");
    assert!(deep_id.contains("opus"), "deep 應路由到 opus，實際 {}", deep_id);

    // 一般 prompt 串流
    let (text, steps) = app.run_oneshot("你好，介紹一下你自己", "fast").unwrap();
    assert!(!text.is_empty());
    assert!(!steps.is_empty(), "應有 tool 步驟");

    // 危險指令：背景任務核准卡自動取消，不卡住
    let (text, _steps) = app.run_oneshot("執行危險指令 danger", "fast").unwrap();
    assert!(
        text.contains("核准") || text.contains("阻擋") || text.contains("取消"),
        "危險指令應走核准流程，實際：{}",
        text
    );

    std::env::remove_var("MEOWSE_PI");
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn v02_api_flow() {
    let _guard = SERIAL.lock().unwrap();
    let home = temp_home("v02");
    let app = App::new(home.clone(), auth().into(), true);
    let port = start_server(app);

    // 身分設定：合法與非法
    let (status, v) = http_req(port, "PUT", "/api/identity", auth(),
        Some(json!({"assistantName":"小喵","assistantEmoji":"😺","personality":"溫暖簡潔","theme":"dark"})));
    assert_eq!(status, 200, "identity: {}", v);
    assert_eq!(v["assistantName"], "小喵");
    assert_eq!(v["theme"], "dark");
    let (status, _) = http_req(port, "PUT", "/api/identity", auth(),
        Some(json!({"theme":"neon"})));
    assert_eq!(status, 400);
    let (_, v) = http_req(port, "GET", "/api/status", auth(), None);
    assert_eq!(v["identity"]["assistantName"], "小喵");
    assert_eq!(v["version"], env!("CARGO_PKG_VERSION"));

    // 主對話 + 訊息 + 草稿 + 反應 + 跨對話搜尋
    let (_, chat) = http_req(port, "POST", "/api/chats", auth(),
        Some(json!({"title":"主對話","isMain":true})));
    let chat_id = chat["id"].as_str().unwrap().to_string();
    assert_eq!(chat["isMain"], true);
    let (status, _) = http_req(port, "PUT", &format!("/api/chats/{}/draft", chat_id),
        auth(), Some(json!({"draft":"還沒寫完的草稿"})));
    assert_eq!(status, 200);
    let (_, c) = http_req(port, "GET", &format!("/api/chats/{}", chat_id), auth(), None);
    assert_eq!(c["draft"], "還沒寫完的草稿");

    let (status, _) = http_req(port, "POST", &format!("/api/chats/{}/messages", chat_id),
        auth(), Some(json!({"text":"幫我訂烏龍茶","mode":"fast","thinking":"low"})));
    assert_eq!(status, 200);
    let mut msg_id = String::new();
    for _ in 0..50 {
        std::thread::sleep(Duration::from_millis(200));
        let (_, c) = http_req(port, "GET", &format!("/api/chats/{}", chat_id), auth(), None);
        let msgs = c["messages"].as_array().cloned().unwrap_or_default();
        if let Some(m) = msgs.iter().find(|m| m["role"] == "assistant") {
            msg_id = m["id"].as_str().unwrap_or("").to_string();
            break;
        }
    }
    assert!(!msg_id.is_empty(), "DEMO 回覆應完成");
    // 送出後草稿清除
    let (_, c) = http_req(port, "GET", &format!("/api/chats/{}", chat_id), auth(), None);
    assert_eq!(c["draft"], "");

    let (status, v) = http_req(port, "POST",
        &format!("/api/chats/{}/messages/{}/reaction", chat_id, msg_id),
        auth(), Some(json!({"emoji":"🐱"})));
    assert_eq!(status, 200, "reaction: {}", v);
    assert_eq!(v["reactions"][0], "🐱");
    // 再按一次取消
    let (_, v) = http_req(port, "POST",
        &format!("/api/chats/{}/messages/{}/reaction", chat_id, msg_id),
        auth(), Some(json!({"emoji":"🐱"})));
    assert_eq!(v["reactions"].as_array().unwrap().len(), 0);
    let (status, _) = http_req(port, "POST",
        &format!("/api/chats/{}/messages/{}/reaction", chat_id, msg_id),
        auth(), Some(json!({"emoji":"💩"})));
    assert_eq!(status, 400);

    // 跨對話搜尋（烏龍茶 percent-encoded）
    let (status, v) = http_req(port, "GET",
        "/api/search?q=%E7%83%8F%E9%BE%8D%E8%8C%B6", auth(), None);
    assert_eq!(status, 200, "search: {}", v);
    let results = v["results"].as_array().cloned().unwrap_or_default();
    assert!(!results.is_empty(), "應搜到烏龍茶: {}", v);
    assert!(results[0]["snippet"].as_str().unwrap().contains("烏龍茶"));

    // 首頁概覽 + Doctor
    let (_, goal) = http_req(port, "POST", "/api/goals", auth(),
        Some(json!({"title":"概覽測試目標"})));
    assert!(goal["id"].is_string());
    let (status, v) = http_req(port, "GET", "/api/overview", auth(), None);
    assert_eq!(status, 200);
    assert_eq!(v["counts"]["activeGoals"], 1);
    assert_eq!(v["identity"]["assistantName"], "小喵");
    assert!(!v["greeting"].as_str().unwrap().is_empty());
    let (status, v) = http_req(port, "GET", "/api/doctor", auth(), None);
    assert_eq!(status, 200);
    assert_eq!(v["demo"], true);
    assert_eq!(v["version"], env!("CARGO_PKG_VERSION"));

    // Feed 背景產生（DEMO echo）+ Inbox 全部標已讀
    let (status, _) = http_req(port, "POST", "/api/feed/generate", auth(),
        Some(json!({"prompt":"產生測試 Feed"})));
    assert_eq!(status, 200);
    let mut feed_ok = false;
    for _ in 0..50 {
        std::thread::sleep(Duration::from_millis(200));
        let (_, feed) = http_req(port, "GET", "/api/feed", auth(), None);
        if feed.as_array().map(|a| !a.is_empty()).unwrap_or(false) { feed_ok = true; break; }
    }
    assert!(feed_ok, "Feed 應在背景產生");

    let (status, _) = http_req(port, "POST", "/api/subagents", auth(),
        Some(json!({"task":"背景小任務","chatId":chat_id})));
    assert_eq!(status, 200);
    let mut inbox_ok = false;
    for _ in 0..50 {
        std::thread::sleep(Duration::from_millis(200));
        let (_, inbox) = http_req(port, "GET", "/api/inbox", auth(), None);
        if inbox.as_array().map(|a| a.iter().any(|i| i["read"] == false)).unwrap_or(false) {
            inbox_ok = true; break;
        }
    }
    assert!(inbox_ok, "子代理完成應進 Inbox 未讀");
    let (status, v) = http_req(port, "POST", "/api/inbox/read-all", auth(), Some(json!({})));
    assert_eq!(status, 200);
    assert_eq!(v["unread"], 0);

    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn mcp_api_approval_flow() {
    let _guard = SERIAL.lock().unwrap();
    let home = temp_home("mcp");
    // 寫入 fake MCP 設定（stdio，啟用；create_issue 預設 ask）
    let fake = format!("{}/tools/fake-mcp.py", env!("CARGO_MANIFEST_DIR"));
    std::fs::write(
        home.join("mcp.json"),
        json!({"mcpServers": {"fake": {
            "command": "python3", "args": [fake, "stdio"],
            "enabled": true, "allowBackground": false, "timeoutSecs": 10
        }}})
        .to_string(),
    )
    .unwrap();
    let app = App::new(home.clone(), auth().into(), true);
    let port = start_server(app);

    // 列表 + 測試連線
    let (status, v) = http_req(port, "GET", "/api/mcp", auth(), None);
    assert_eq!(status, 200);
    assert_eq!(v["servers"][0]["name"], "fake");
    let (status, v) = http_req(
        port, "POST", "/api/mcp/test", auth(), Some(json!({"name": "fake"})),
    );
    assert_eq!(status, 200);
    assert_eq!(v["ok"], true, "mcp test: {}", v);
    assert_eq!(v["tools"].as_array().unwrap().len(), 3);

    // 讀工具直接成功
    let (status, v) = http_req(
        port, "POST", "/api/mcp/call", auth(),
        Some(json!({"server":"fake","tool":"search_issues","arguments":{"query":"bug"}})),
    );
    assert_eq!(status, 200, "read call: {}", v);
    assert_eq!(v["ok"], true);

    // 背景呼叫未開放 -> 403
    let (status, v) = http_req(
        port, "POST", "/api/mcp/call", auth(),
        Some(json!({"server":"fake","tool":"search_issues","arguments":{"query":"x"},"background":true})),
    );
    assert_eq!(status, 403, "background: {}", v);
    assert_eq!(v["errorKind"], "background_denied");

    // v0.18 權限簡化：本地預設放行；此測試驗核准卡路徑，先開啟本地核准
    let (status, _) = http_req(port, "PUT", "/api/config", auth(),
        Some(json!({"localApproval": true})));
    assert_eq!(status, 200);

    // 寫工具 ask：背景 thread 呼叫，主 thread 從 doctor 拿 pending help 後核准
    let caller = std::thread::spawn(move || {
        http_req(
            port, "POST", "/api/mcp/call", auth(),
            Some(json!({"server":"fake","tool":"create_issue","arguments":{"title":"新問題"},"chatId":"chat-x"})),
        )
    });
    let mut help_id = String::new();
    for _ in 0..50 {
        std::thread::sleep(Duration::from_millis(200));
        let (_, d) = http_req(port, "GET", "/api/doctor", auth(), None);
        if let Some(h) = d["pendingHelps"].as_array().and_then(|a| a.first()) {
            help_id = h["id"].as_str().unwrap_or("").to_string();
            if !help_id.is_empty() {
                break;
            }
        }
    }
    assert!(!help_id.is_empty(), "寫工具應跳核准卡");
    let (status, _) = http_req(
        port, "POST", "/api/help", auth(),
        Some(json!({"chatId":"chat-x","helpId":help_id,"confirmed":true})),
    );
    assert_eq!(status, 200);
    let (status, v) = caller.join().unwrap();
    assert_eq!(status, 200, "approved write: {}", v);
    assert_eq!(v["ok"], true);

    // 拒絕路徑：再呼叫一次寫工具，這次拒絕 -> 403 且不執行
    let caller2 = std::thread::spawn(move || {
        http_req(
            port, "POST", "/api/mcp/call", auth(),
            Some(json!({"server":"fake","tool":"create_issue","arguments":{"title":"不該建立"},"chatId":"chat-x"})),
        )
    });
    let mut help_id2 = String::new();
    for _ in 0..50 {
        std::thread::sleep(Duration::from_millis(200));
        let (_, d) = http_req(port, "GET", "/api/doctor", auth(), None);
        if let Some(h) = d["pendingHelps"].as_array().and_then(|a| a.first()) {
            help_id2 = h["id"].as_str().unwrap_or("").to_string();
            if !help_id2.is_empty() {
                break;
            }
        }
    }
    assert!(!help_id2.is_empty());
    let _ = http_req(
        port, "POST", "/api/help", auth(),
        Some(json!({"chatId":"chat-x","helpId":help_id2,"confirmed":false})),
    );
    let (status, v) = caller2.join().unwrap();
    assert_eq!(status, 403, "rejected write: {}", v);
    assert_eq!(v["errorKind"], "denied");

    // deny 權限：PUT 設定把 search_issues 設 deny 後呼叫被擋
    let (_, cur) = http_req(port, "GET", "/api/mcp", auth(), None);
    let mut servers = cur["servers"].as_array().unwrap().clone();
    servers[0]["toolPermissions"] = json!({"search_issues": "deny"});
    let (status, _) = http_req(
        port, "PUT", "/api/mcp", auth(), Some(json!({"servers": servers})),
    );
    assert_eq!(status, 200);
    let (status, v) = http_req(
        port, "POST", "/api/mcp/call", auth(),
        Some(json!({"server":"fake","tool":"search_issues","arguments":{"query":"x"}})),
    );
    assert_eq!(status, 403, "deny: {}", v);
    assert_eq!(v["errorKind"], "denied");

    // 匯出備份不含明文密鑰（此設定無密鑰，至少確認 mcp 段存在且有遮罩說明）
    let (status, v) = http_req(port, "POST", "/api/export", auth(), Some(json!({})));
    assert_eq!(status, 200);
    assert!(v["content"].as_str().unwrap().contains("mcpNote"));
}
