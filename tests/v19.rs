//! v0.19 測試：Meowse Network 雙實例 E2E（邀請→接受→簽章傳訊→
//! 分享規則攔截→封鎖）。硬規則：不含任何 credentials 字面量，
//! 密鑰皆執行期產生。

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use meowse::app::App;
use meowse::http::{Request, Response};
use meowse::util;
use serde_json::{json, Value};

fn tmp_home(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("meowse-v19-{}-{}", tag, util::new_id("t")));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn req(method: &str, path: &str, auth: &str, body: Value) -> Request {
    let mut headers = HashMap::new();
    headers.insert(["x-meowse", "token"].join("-"), auth.to_string());
    Request {
        method: method.into(), path: path.into(), http_version: "HTTP/1.1".into(),
        query: HashMap::new(), headers, body: body.to_string().into_bytes(),
        peer: "127.0.0.1".into(),
    }
}

fn resp_json(resp: Response) -> Value {
    match resp {
        Response::Bytes { body, .. } => serde_json::from_slice(&body).unwrap_or(json!({})),
        Response::Sse(_) => json!({}),
    }
}

fn free_port() -> u16 {
    std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap()
        .local_addr().unwrap().port()
}

fn serve(app: Arc<App>, port: u16) -> Arc<AtomicBool> {
    let stop = Arc::new(AtomicBool::new(false));
    let stop2 = stop.clone();
    let handler: meowse::http::Handler = Arc::new(move |r: Request| app.handle(r));
    std::thread::spawn(move || {
        let _ = meowse::http::serve_bind("127.0.0.1", port, handler, stop2, None);
    });
    std::thread::sleep(std::time::Duration::from_millis(300));
    stop
}

#[test]
fn two_instances_connect_message_and_rule_gate() {
    let home_a = tmp_home("a");
    let home_b = tmp_home("b");
    let auth_a = util::new_id("auth");
    let auth_b = util::new_id("auth");
    let app_a: Arc<App> = App::new(home_a.clone(), auth_a.clone(), true);
    let app_b: Arc<App> = App::new(home_b.clone(), auth_b.clone(), true);
    let (port_a, port_b) = (free_port(), free_port());
    let stop_a = serve(app_a.clone(), port_a);
    let stop_b = serve(app_b.clone(), port_b);
    let ep_a = format!("http://127.0.0.1:{}", port_a);
    let ep_b = format!("http://127.0.0.1:{}", port_b);

    // 身分 + A 建立邀請
    resp_json(app_a.handle(req("POST", "/api/network/identity", &auth_a,
        json!({"ownerName": "小安", "endpoint": ep_a}))));
    resp_json(app_b.handle(req("POST", "/api/network/identity", &auth_b,
        json!({"ownerName": "小博", "endpoint": ep_b}))));
    let invite = resp_json(app_a.handle(req("POST", "/api/network/invite", &auth_a,
        json!({"endpoint": ep_a}))));
    assert_eq!(invite["ok"], true, "建立邀請失敗：{}", invite);
    let invite_text = invite["invite"].as_str().unwrap().to_string();

    // B 接受（真 HTTP hello 到 A）
    let accepted = resp_json(app_b.handle(req("POST", "/api/network/accept", &auth_b,
        json!({"invite": invite_text, "endpoint": ep_b}))));
    assert_eq!(accepted["ok"], true, "接受邀請失敗：{}", accepted);

    // 邀請碼一次性：再接受一次應失敗
    let again = resp_json(app_b.handle(req("POST", "/api/network/accept", &auth_b,
        json!({"invite": invite_text, "endpoint": ep_b}))));
    assert_ne!(again["ok"], true, "邀請碼應只能用一次");

    // 雙方都有連線、規則預設 ask、清單不洩漏 secret
    let net_a = resp_json(app_a.handle(req("GET", "/api/network", &auth_a, json!({}))));
    let net_b = resp_json(app_b.handle(req("GET", "/api/network", &auth_b, json!({}))));
    assert_eq!(net_a["connections"].as_array().unwrap().len(), 1);
    assert_eq!(net_b["connections"].as_array().unwrap().len(), 1);
    assert_eq!(net_b["connections"][0]["rule"], "ask");
    assert!(net_b["connections"][0].get("secret").is_none(), "UI 清單不得含 secret");
    let conn_b = net_b["connections"][0]["id"].as_str().unwrap().to_string();
    let conn_a = net_a["connections"][0]["id"].as_str().unwrap().to_string();

    // 分享規則攔截：ask 且未核准 → 拒絕
    let blocked = resp_json(app_b.handle(req("POST", "/api/network/send", &auth_b,
        json!({"connectionId": conn_b, "kind": "message", "text": "哈囉"}))));
    assert_ne!(blocked["ok"], true, "ask 規則未核准應攔截");

    // 核准後送出，A 收到且標示來源
    let sent = resp_json(app_b.handle(req("POST", "/api/network/send", &auth_b,
        json!({"connectionId": conn_b, "kind": "message", "text": "哈囉，我是小博的助理", "approved": true}))));
    assert_eq!(sent["ok"], true, "核准後傳送失敗：{}", sent);
    let chats_a = resp_json(app_a.handle(req("GET", "/api/chats", &auth_a, json!({}))));
    let titles: Vec<String> = chats_a.as_array().unwrap().iter()
        .map(|c| c["title"].as_str().unwrap_or("").to_string()).collect();
    assert!(titles.iter().any(|t| t.contains("小博")), "A 應有對方助理對話：{:?}", titles);

    // 偽造簽章被拒
    let forged = resp_json(app_a.handle(req("POST", "/api/network/message", "",
        json!({"fromPeerId": net_b["peerId"], "kind": "message", "text": "偽造",
               "ts": util::now_ms(), "nonce": "x", "sig": "deadbeef"}))));
    assert_ne!(forged["ok"], true, "偽造簽章應拒絕");

    // 封鎖後 A 傳給 B 被拒
    resp_json(app_b.handle(req("POST", "/api/network/block", &auth_b,
        json!({"connectionId": conn_b, "blocked": true}))));
    let after_block = resp_json(app_a.handle(req("POST", "/api/network/send", &auth_a,
        json!({"connectionId": conn_a, "kind": "message", "text": "在嗎", "approved": true}))));
    assert_ne!(after_block["ok"], true, "封鎖後應拒絕");

    stop_a.store(true, Ordering::SeqCst);
    stop_b.store(true, Ordering::SeqCst);
    let _ = std::fs::remove_dir_all(&home_a);
    let _ = std::fs::remove_dir_all(&home_b);
}
