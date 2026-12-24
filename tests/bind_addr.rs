//! 主 server 預設綁定回歸：預設 0.0.0.0（區網可達、token 保護），
//! 設定可改回 127.0.0.1；既有 v11 區網 listener 設定相容不破壞。
//! 硬規則：測試不含假 credentials 字面量，auth 值執行期產生。
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use meowse::app::App;
use meowse::http::{self, Request, Response};
use meowse::store::Config;
use meowse::util;
use serde_json::{json, Value};

static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn auth() -> &'static str {
    static AUTH: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    AUTH.get_or_init(|| util::new_id("auth"))
}

fn temp_home(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("meowse-bind-{}-{}", tag, util::new_id("t")));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn req(method: &str, path: &str, presented: &str, body: Option<Value>) -> Request {
    let mut headers = HashMap::new();
    headers.insert("x-meowse-token".to_string(), presented.to_string());
    Request {
        method: method.into(),
        path: path.into(),
        http_version: "HTTP/1.1".into(),
        query: HashMap::new(),
        headers,
        body: body.map(|b| b.to_string().into_bytes()).unwrap_or_default(),
        peer: "127.0.0.1".into(),
    }
}

fn resp_json(resp: Response) -> (u16, Value) {
    match resp {
        Response::Bytes { status, body, .. } => {
            (status, serde_json::from_slice(&body).unwrap_or(json!({})))
        }
        Response::Sse(_) => (0, json!({})),
    }
}

#[test]
fn default_bind_is_all_interfaces_and_old_config_compat() {
    // 新安裝預設 0.0.0.0
    assert_eq!(Config::default().bind_addr, "0.0.0.0");
    assert_eq!(http::DEFAULT_BIND_ADDR, "0.0.0.0");
    // 舊 data.json 沒有 bindAddr 欄位 -> 補預設 0.0.0.0，不報錯
    let old: Config = serde_json::from_str("{}").unwrap();
    assert_eq!(old.bind_addr, "0.0.0.0");
    // 已改回只限本機的設定要原樣保留並可序列化回去
    let local: Config = serde_json::from_str(r#"{"bindAddr":"127.0.0.1"}"#).unwrap();
    assert_eq!(local.bind_addr, "127.0.0.1");
    let text = serde_json::to_string(&local).unwrap();
    assert!(text.contains(r#""bindAddr":"127.0.0.1""#), "{}", text);
}

#[test]
fn normalize_and_resolve_precedence() {
    assert_eq!(http::normalize_bind_addr("0.0.0.0").as_deref(), Some("0.0.0.0"));
    assert_eq!(http::normalize_bind_addr(" 127.0.0.1 ").as_deref(), Some("127.0.0.1"));
    assert_eq!(http::normalize_bind_addr("localhost").as_deref(), Some("127.0.0.1"));
    // 特定網卡 IP / IPv6 / 主機名 / 空值一律拒絕，不猜暴露範圍
    for bad in ["192.168.1.10", "::", "::1", "example.local", "", "0.0.0.1"] {
        assert_eq!(http::normalize_bind_addr(bad), None, "{}", bad);
    }
    // 優先序 --bind > MEOWSE_BIND > 設定
    assert_eq!(
        http::resolve_bind_addr(Some("127.0.0.1"), Some("0.0.0.0"), "0.0.0.0").unwrap().0,
        "127.0.0.1"
    );
    assert_eq!(
        http::resolve_bind_addr(None, Some("127.0.0.1"), "0.0.0.0").unwrap().0,
        "127.0.0.1"
    );
    assert_eq!(http::resolve_bind_addr(None, None, "127.0.0.1").unwrap().0, "127.0.0.1");
    assert_eq!(http::resolve_bind_addr(None, None, "").unwrap().0, "0.0.0.0");
    // 任一來源不合法就 Err，不靜默退回預設（免得誤以為已收回本機）
    assert!(http::resolve_bind_addr(Some("192.168.1.10"), None, "127.0.0.1").is_err());
    assert!(http::resolve_bind_addr(None, Some("bogus"), "127.0.0.1").is_err());
    assert!(http::resolve_bind_addr(None, None, "bogus").is_err());
}

#[test]
fn serve_on_all_interfaces_reachable_and_token_still_required() {
    let _guard = SERIAL.lock().unwrap();
    let home = temp_home("serve");
    let app = App::new(home, auth().into(), true);
    let listener = std::net::TcpListener::bind(("0.0.0.0", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let handler: http::Handler = Arc::new(move |r: Request| -> Response { app.handle(r) });
    std::thread::spawn(move || {
        let _ = http::serve_on(http::DEFAULT_BIND_ADDR, port, handler);
    });
    // 本機 loopback 連得到（0.0.0.0 涵蓋 loopback）
    let mut ok = false;
    for _ in 0..50 {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            ok = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(ok, "0.0.0.0 listener 應可由 127.0.0.1 連入");
    // 有區網位址時，非 loopback 位址也要連得到（證明真的綁所有介面）
    for ip in meowse::v11::lan_ipv4_addresses() {
        assert!(
            TcpStream::connect((ip.as_str(), port)).is_ok(),
            "0.0.0.0 listener 應可由區網位址 {} 連入",
            ip
        );
    }
    let get = |presented: &str| -> u16 {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        let text = format!(
            "GET /api/status HTTP/1.1\r\nHost: 127.0.0.1\r\nX-Meowse-Token: {}\r\nConnection: close\r\n\r\n",
            presented
        );
        stream.write_all(text.as_bytes()).unwrap();
        let mut raw = String::new();
        let _ = stream.read_to_string(&mut raw);
        raw.split_whitespace().nth(1).and_then(|s| s.parse().ok()).unwrap_or(0)
    };
    // 區網可達不等于免 token：錯 token 401、對 token 200
    assert_eq!(get("wrong"), 401);
    assert_eq!(get(auth()), 200);
}

#[test]
fn config_api_bind_addr_roundtrip_and_rejects_invalid() {
    let _guard = SERIAL.lock().unwrap();
    let home = temp_home("cfg");
    let app = App::new(home, auth().into(), true);

    let (status, v) = resp_json(app.handle(req("GET", "/api/config", auth(), None)));
    assert_eq!(status, 200);
    assert_eq!(v["bindAddr"], "0.0.0.0", "預設應為 0.0.0.0：{}", v);

    // 改回只限本機
    let (status, _) = resp_json(app.handle(req(
        "PUT", "/api/config", auth(), Some(json!({"bindAddr": "127.0.0.1"})),
    )));
    assert_eq!(status, 200);
    let (_, v) = resp_json(app.handle(req("GET", "/api/config", auth(), None)));
    assert_eq!(v["bindAddr"], "127.0.0.1");

    // doctor API 同步顯示綁定（只限本機）
    let (status, d) = resp_json(app.handle(req("GET", "/api/doctor", auth(), None)));
    assert_eq!(status, 200);
    assert_eq!(d["bind"]["addr"], "127.0.0.1", "{}", d["bind"]);
    assert_eq!(d["bind"]["lanReachable"], false);

    // 不合法值整筆拒絕且不改動既有設定
    let (status, _) = resp_json(app.handle(req(
        "PUT", "/api/config", auth(), Some(json!({"bindAddr": "192.168.1.10"})),
    )));
    assert_ne!(status, 200);
    let (_, v) = resp_json(app.handle(req("GET", "/api/config", auth(), None)));
    assert_eq!(v["bindAddr"], "127.0.0.1", "拒絕後設定不得被改動");
}

#[test]
fn existing_lan_settings_compat_unchanged() {
    let _guard = SERIAL.lock().unwrap();
    let home = temp_home("lan");
    // 既有 v11 區網設定預設與舊檔形狀不變：關、7789、TLS 開
    let s = meowse::v11::load_v11_settings(&home);
    assert!(!s.lan.enabled);
    assert_eq!(s.lan.port, 7789);
    assert!(s.lan.use_tls);
    std::fs::write(
        home.join("v11-settings.json"),
        r#"{"lan":{"enabled":true,"port":8899,"useTls":false}}"#,
    )
    .unwrap();
    let s = meowse::v11::load_v11_settings(&home);
    assert!(s.lan.enabled);
    assert_eq!(s.lan.port, 8899);
    assert!(!s.lan.use_tls);

    // 裝置 token 仍只在區網模式開啟時生效（主 server 改綁 0.0.0.0 不放寬這條）
    let app = App::new(home.clone(), auth().into(), true);
    let (_id, device) = meowse::v11::create_lan_token(&home, "測試裝置").unwrap();
    let (status, _) = resp_json(app.handle(req("GET", "/api/status", &device, None)));
    assert_eq!(status, 200, "區網開啟時裝置 token 應可用");
    let mut off = meowse::v11::load_v11_settings(&home);
    off.lan.enabled = false;
    meowse::v11::save_v11_settings(&home, &off).unwrap();
    let (status, _) = resp_json(app.handle(req("GET", "/api/status", &device, None)));
    assert_eq!(status, 401, "區網關閉時裝置 token 必須失效");
}
