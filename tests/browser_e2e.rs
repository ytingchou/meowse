//! v0.4 真瀏覽器 E2E：啟動 headless Chrome/Edge（CDP 直連）→ 本機測試頁
//! extract/click/type/select/scroll/key/screenshot → password 接管 →
//! per-site ask/deny → evaluate 擋 cookie → 結帳頁接管 → 下載進 Library。
//! 找不到 Chrome/Edge 時 skip 並印明（不假過）：
//!   MEOWSE_BROWSER=/path/to/chrome cargo test --test browser_e2e -- --nocapture

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use meowse::app::App;
use meowse::browser::{detect_browser, BrowserManager};
use meowse::http::{self, Request, Response};
use meowse::util;
use serde_json::{json, Value};
/// 測試 auth 值執行期產生（硬規則：測試不含假 credentials 字面量）
fn auth() -> &'static str {
    static AUTH: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    AUTH.get_or_init(|| util::new_id("auth"))
}


const PAGE: &str = r#"<!doctype html><html lang="zh-TW"><head><meta charset="utf-8">
<title>Meowse 測試頁</title></head><body>
<h1>測試頁標題</h1><p id="msg">尚未點擊</p>
<button id="btn" onclick="document.getElementById('msg').textContent='已點擊按鈕'">點我</button>
<form><label>名字 <input id="name" name="name" placeholder="你的名字"></label>
<label>密碼 <input id="pw" type="password" name="password"></label>
<select id="city"><option value="tpe">台北</option><option value="txg">台中</option></select>
</form>
<a href="/other.html">其他頁</a>
<a id="dl" href="/hello.txt" download>下載檔案</a>
<div style="height:2000px"></div><p id="bottom">頁尾</p>
<script>console.log('test page loaded')</script></body></html>"#;

const CHECKOUT: &str = r#"<!doctype html><html lang="zh-TW"><head><meta charset="utf-8">
<title>結帳</title></head><body><h1>結帳</h1>
<label>信用卡卡號 <input id="cc" autocomplete="cc-number"></label>
<button id="pay">確認付款</button></body></html>"#;

fn start_page_server() -> u16 {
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
                let (ct, body): (&str, &str) = match path.as_str() {
                    "/checkout.html" => ("text/html; charset=utf-8", CHECKOUT),
                    "/other.html" => ("text/html; charset=utf-8", "<!doctype html><title>其他頁</title><p>其他頁內容</p>"),
                    "/hello.txt" => ("text/plain", "hello download"),
                    _ => ("text/html; charset=utf-8", PAGE),
                };
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    ct,
                    body.len(),
                    body
                );
                let _ = stream.write_all(resp.as_bytes());
            });
        }
    });
    port
}

fn start_api_server(app: Arc<App>) -> u16 {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let handler: http::Handler = Arc::new(move |req: Request| -> Response { app.handle(req) });
    std::thread::spawn(move || {
        let _ = http::serve(port, handler);
    });
    port
}

fn http_req(port: u16, method: &str, path: &str, body: Option<Value>) -> (u16, Value) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
    let body_str = body.map(|b| b.to_string()).unwrap_or_default();
    let req = format!(
        "{} {} HTTP/1.1\r\nHost: 127.0.0.1\r\nX-Meowse-Token: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        method, path, auth(), body_str.len(), body_str
    );
    stream.write_all(req.as_bytes()).unwrap();
    let mut raw = String::new();
    stream.read_to_string(&mut raw).unwrap();
    let status: u16 = raw.split_whitespace().nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
    let json_part = raw.split("\r\n\r\n").nth(1).unwrap_or("{}");
    (status, serde_json::from_str(json_part).unwrap_or(json!({})))
}

/// 等待核准卡出現並回覆（模擬使用者在 UI 按卡）
fn answer_help(port: u16, payload: Value) {
    for _ in 0..100 {
        let (_, doc) = http_req(port, "GET", "/api/doctor", None);
        if let Some(helps) = doc["pendingHelps"].as_array() {
            if let Some(help) = helps.first() {
                let mut body = payload.clone();
                body["chatId"] = json!("");
                body["helpId"] = help["id"].clone();
                let (status, _) = http_req(port, "POST", "/api/help", Some(body));
                assert_eq!(status, 200);
                return;
            }
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    panic!("等待核准卡逾時");
}

#[test]
fn browser_cdp_e2e() {
    let Some(exe) = detect_browser("") else {
        eprintln!("SKIP browser_cdp_e2e：找不到 Chrome/Edge（設 MEOWSE_BROWSER=/path/to/chrome 可真測）");
        return;
    };
    eprintln!("E2E 瀏覽器：{} {}（{}）", exe.kind, exe.version, exe.path);
    // 容器/CI 常需 no-sandbox；一般桌面不需要，測試明確開啟
    std::env::set_var("MEOWSE_BROWSER_NO_SANDBOX", "1");

    let page_port = start_page_server();
    let base = format!("http://127.0.0.1:{}", page_port);
    let home: PathBuf = std::env::temp_dir().join(format!("meowse-browser-it-{}", util::new_id("t")));
    std::fs::create_dir_all(&home).unwrap();
    let mgr = BrowserManager::new(home.clone());

    // 啟動 headless + 開測試頁
    let started = mgr.start(Some(true), "test").expect("啟動瀏覽器");
    assert_eq!(started["state"], "running");
    let opened = mgr
        .action("open", &json!({"url": format!("{}/", base)}), "test")
        .expect("open 測試頁");
    assert_eq!(opened["title"], "Meowse 測試頁");
    assert_eq!(opened["hasPassword"], true);
    assert!(opened["takeoverHint"].as_str().unwrap_or("").contains("密碼"));

    // extract：文字、元素、敏感欄位、console
    let extracted = mgr.action("extract", &json!({}), "test").expect("extract");
    assert!(extracted["text"].as_str().unwrap().contains("尚未點擊"));
    let elements = extracted["elements"].as_array().unwrap();
    let pw = elements.iter().find(|e| e["selector"] == "#pw").expect("password 元素");
    assert_eq!(pw["sensitive"], true);
    assert!(elements.iter().any(|e| e["selector"] == "#btn"));
    assert!(extracted["console"].to_string().contains("test page loaded"));

    // click → 頁面文字改變
    mgr.action("click", &json!({"selector": "#btn"}), "test").expect("click");
    let after_click = mgr.action("extract", &json!({}), "test").unwrap();
    assert!(after_click["text"].as_str().unwrap().contains("已點擊按鈕"));

    // type 非 password 欄位 + evaluate 讀回驗證
    mgr.action("type", &json!({"selector": "#name", "value": "喵斯"}), "test").expect("type");
    let value = mgr
        .action("evaluate", &json!({"expression": "document.getElementById('name').value"}), "test")
        .expect("evaluate 讀值");
    assert_eq!(value["result"], "喵斯");

    // type password → takeover 錯誤（agent 絕不輸入）
    let err = mgr
        .action("type", &json!({"selector": "#pw", "value": "secret"}), "test")
        .expect_err("password 必須被擋");
    assert_eq!(err.kind, "takeover");

    // select / scroll / key
    let selected = mgr
        .action("select", &json!({"selector": "#city", "value": "台中"}), "test")
        .expect("select");
    assert_eq!(selected["value"], "txg");
    let scrolled = mgr.action("scroll", &json!({"dy": 800}), "test").expect("scroll");
    assert!(scrolled["scrollY"].as_i64().unwrap_or(0) > 0);
    mgr.action("key", &json!({"key": "Tab"}), "test").expect("key");

    // screenshot PNG 存 Library
    let shot = mgr.action("screenshot", &json!({}), "test").expect("screenshot");
    let shot_path = PathBuf::from(shot["path"].as_str().unwrap());
    let png = std::fs::read(&shot_path).expect("截圖檔存在");
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    assert!(shot["libraryPath"].as_str().unwrap().starts_with("workspace/library/"));

    // 分頁：new / list / close
    mgr.action("new_tab", &json!({"url": format!("{}/other.html", base)}), "test").expect("new_tab");
    std::thread::sleep(Duration::from_millis(800));
    let tabs = mgr.action("tabs", &json!({}), "test").expect("tabs");
    assert!(tabs["tabs"].as_array().unwrap().len() >= 2);
    mgr.action("close_tab", &json!({}), "test").expect("close_tab");

    // 下載進 Library
    mgr.action("open", &json!({"url": format!("{}/", base)}), "test").unwrap();
    let dl = mgr.action("click", &json!({"selector": "#dl"}), "test").expect("click 下載");
    let mut downloaded = dl.get("downloads").is_some();
    for _ in 0..15 {
        if downloaded {
            break;
        }
        std::thread::sleep(Duration::from_millis(300));
        let status = mgr.status_json();
        downloaded = status["downloads"].to_string().contains("hello");
    }
    assert!(downloaded, "下載檔案應進 Library/downloads");
    assert!(home.join("workspace/library/downloads").exists());

    // 結帳頁：extract 可讀，click 停下接管
    let checkout = mgr
        .action("open", &json!({"url": format!("{}/checkout.html", base)}), "test")
        .expect("open 結帳頁");
    assert_eq!(checkout["isCheckout"], true);
    let err = mgr
        .action("click", &json!({"selector": "#pay"}), "test")
        .expect_err("結帳頁 click 必須停下");
    assert_eq!(err.kind, "takeover");

    // ---- app 層權限閘門 ----
    let app = App::new(home.clone(), auth().into(), true);
    let api_port = start_api_server(app.clone());
    mgr.action("open", &json!({"url": format!("{}/", base)}), "test").unwrap();

    // per-site deny 擋下
    app.browser.set_permission("127.0.0.1", Some("deny")).unwrap();
    let err = app
        .browser_action_gated("extract", json!({}), "", false, false)
        .expect_err("deny 必須擋");
    assert_eq!(err.kind, "denied");

    // per-site ask：背景直接擋；前景跳卡，選「允許這次」放行
    app.browser.set_permission("127.0.0.1", Some("ask")).unwrap();
    let err = app
        .browser_action_gated("extract", json!({}), "", true, false)
        .expect_err("ask 背景必須擋");
    assert_eq!(err.kind, "denied");
    let app2 = app.clone();
    let handle = std::thread::spawn(move || {
        app2.browser_action_gated("extract", json!({}), "", false, false)
    });
    answer_help(api_port, json!({"value": "允許這次"}));
    let allowed = handle.join().unwrap().expect("ask 允許這次應放行");
    assert_eq!(allowed["title"], "Meowse 測試頁");

    // password 接管卡：使用者確認完成 → takeover 結果（請 agent 重新 extract）
    app.browser.set_permission("127.0.0.1", Some("allow")).unwrap();
    let app3 = app.clone();
    let handle = std::thread::spawn(move || {
        app3.browser_action_gated(
            "type",
            json!({"selector": "#pw", "value": "secret"}),
            "",
            false,
            false,
        )
    });
    answer_help(api_port, json!({"confirmed": true}));
    let takeover = handle.join().unwrap().expect("接管確認應回 takeover 結果");
    assert_eq!(takeover["takeover"], true);

    // evaluate 擋 cookie（evaluate=allow 時仍擋）；evaluate=off 直接停用
    app.browser.update_config(&json!({"evaluate": "allow"})).unwrap();
    let err = app
        .browser_action_gated("evaluate", json!({"expression": "document.cookie"}), "", false, false)
        .expect_err("cookie 必須擋");
    assert_eq!(err.kind, "denied");
    app.browser.update_config(&json!({"evaluate": "off"})).unwrap();
    let err = app
        .browser_action_gated("evaluate", json!({"expression": "document.title"}), "", false, false)
        .expect_err("evaluate off 必須擋");
    assert_eq!(err.kind, "denied");

    // 停止 + 狀態
    app.browser.stop("test").expect("stop");
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(app.browser.status_json()["state"], "stopped");

    // activity 紀錄存在且不含輸入內容/密碼
    let activity = std::fs::read_to_string(home.join("browser-activity.jsonl")).unwrap();
    assert!(activity.contains("\"action\":\"open\"") || activity.contains("\"action\": \"open\""));
    assert!(!activity.contains("secret"), "activity 不可記輸入內容");

    let _ = std::fs::remove_dir_all(&home);
    eprintln!("browser_cdp_e2e 全部通過");
}
