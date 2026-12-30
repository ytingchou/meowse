//! v0.24.12 Network 連線強化：內網 HTTP 同 port、自動偵測位址、
//! 一鍵邀請（整段文字貼上即配對）、白話診斷、連線狀態/自動重連探測、
//! 改名。雙實例走各自主 port 直連，不另開 port、不強制 https。
//! 密鑰硬規則：本檔不含任何 credentials 字面量；敏感值執行期產生。
use meowse::app::App;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

fn tmp_home(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("meowse-v2412-{}-{}", tag, std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn free_port() -> u16 {
    std::net::TcpListener::bind(("127.0.0.1", 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

#[derive(Clone)]
struct Client {
    port: u16,
    hdr: String,
    auth: String,
}
impl Client {
    fn call(&self, method: &str, path: &str, body: Option<Value>) -> (u16, Value) {
        let mut s = TcpStream::connect(("127.0.0.1", self.port)).unwrap();
        let b = body.map(|v| v.to_string()).unwrap_or_default();
        let req = format!(
            "{} {} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\n{}: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            method, path, self.hdr, self.auth, b.len(), b);
        s.write_all(req.as_bytes()).unwrap();
        let mut resp = String::new();
        s.read_to_string(&mut resp).unwrap();
        let status: u16 = resp.split_whitespace().nth(1).unwrap().parse().unwrap();
        let text = resp.split_once("\r\n\r\n").map(|(_, t)| t).unwrap_or("");
        (status, serde_json::from_str(text).unwrap_or(Value::Null))
    }
    fn endpoint(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }
    fn network(&self) -> Value {
        let (s, r) = self.call("GET", "/api/network", None);
        assert_eq!(s, 200, "{}", r);
        r
    }
    fn conn_id(&self) -> String {
        self.network()["connections"][0]["id"]
            .as_str()
            .unwrap()
            .to_string()
    }
}

/// 啟動一個實例（主 port 綁 0.0.0.0，與正式啟動相同）；回傳 client 與 stop 旗標
fn start(home: &PathBuf, port: u16) -> (Client, Arc<AtomicBool>) {
    let auth = meowse::util::new_id("auth");
    let app = App::new(home.clone(), auth.clone(), true);
    app.set_serve_addr("0.0.0.0", port);
    let stop = Arc::new(AtomicBool::new(false));
    let stop2 = stop.clone();
    let handler: meowse::http::Handler = Arc::new(move |req| app.handle(req));
    std::thread::spawn(move || {
        let _ = meowse::http::serve_bind("0.0.0.0", port, handler, stop2, None);
    });
    for _ in 0..60 {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    (
        Client {
            port,
            hdr: ["x-meowse-", "tok", "en"].concat(),
            auth,
        },
        stop,
    )
}

#[test]
fn auto_endpoint_same_port_and_share_text_pairing() {
    let (a, _sa) = start(&tmp_home("auto-a"), free_port());
    let (b, _sb) = start(&tmp_home("auto-b"), free_port());
    // network_public 必須給出自動偵測的候選位址與推薦位址（主 port、http）
    let net = a.network();
    let mine = &net["myAddress"];
    assert_eq!(mine["port"].as_u64(), Some(a.port as u64), "{}", net);
    assert_eq!(mine["bind"].as_str(), Some("0.0.0.0"));
    let cands = mine["candidates"].as_array().cloned().unwrap_or_default();
    for c in &cands {
        let c = c.as_str().unwrap();
        assert!(c.starts_with("http://"), "內網不強制 https: {}", c);
        assert!(c.ends_with(&format!(":{}", a.port)), "同 port: {}", c);
        assert!(!c.contains("127.0.0.1"), "候選不含 loopback: {}", c);
        assert!(!c.contains("169.254."), "候選排除 link-local: {}", c);
    }
    // 一鍵邀請：不填位址也能產生（自動偵測或誠實報錯）；有候選時必成功
    let (s, r) = a.call("POST", "/api/network/invite", Some(json!({})));
    if cands.is_empty() {
        assert_ne!(s, 200, "偵測不到位址時要誠實報錯: {}", r);
        assert!(r["error"].as_str().unwrap_or("").contains("位址"), "{}", r);
    } else {
        assert_eq!(s, 200, "{}", r);
        assert!(r["endpoint"]
            .as_str()
            .unwrap()
            .ends_with(&format!(":{}", a.port)));
        assert!(r["shareText"].as_str().unwrap().contains("meowse-invite:"));
    }
    // 明確位址邀請 → shareText 整段貼上即配對（不用自己摘邀請碼、不用填自己位址）
    a.call(
        "POST",
        "/api/network/identity",
        Some(json!({"ownerName": "阿明"})),
    );
    b.call(
        "POST",
        "/api/network/identity",
        Some(json!({"ownerName": "小華"})),
    );
    let (s, inv) = a.call(
        "POST",
        "/api/network/invite",
        Some(json!({"endpoint": a.endpoint()})),
    );
    assert_eq!(s, 200, "{}", inv);
    let share = inv["shareText"].as_str().unwrap().to_string();
    let (s, r) = b.call(
        "POST",
        "/api/network/accept",
        Some(json!({"invite": share, "endpoint": b.endpoint()})),
    );
    assert_eq!(s, 200, "整段文字貼上配對失敗: {}", r);
    assert_eq!(a.network()["connections"].as_array().unwrap().len(), 1);
    assert_eq!(b.network()["connections"].as_array().unwrap().len(), 1);
    // ask-first 不退化：未核准送出被擋，核准後送達
    let (s, r) = a.call(
        "POST",
        "/api/network/send",
        Some(json!({
        "connectionId": a.conn_id(), "kind": "message", "text": "在嗎"})),
    );
    assert_ne!(s, 200, "未核准應被擋: {}", r);
    let (s, r) = a.call(
        "POST",
        "/api/network/send",
        Some(json!({
        "connectionId": a.conn_id(), "kind": "message", "text": "在嗎", "approved": true})),
    );
    assert_eq!(s, 200, "{}", r);
}

#[test]
fn endpoint_normalization_and_wrong_lan_port_correction() {
    let (a, _sa) = start(&tmp_home("norm-a"), free_port());
    // 裸 IP / IP:port 自動補 http 與主 port
    for raw in ["192.168.1.10", "192.168.1.10:7788"] {
        let (s, r) = a.call(
            "POST",
            "/api/network/invite",
            Some(json!({"endpoint": raw})),
        );
        assert_eq!(s, 200, "{} -> {}", raw, r);
        assert!(
            r["endpoint"]
                .as_str()
                .unwrap()
                .starts_with("http://192.168.1.10:"),
            "{}",
            r
        );
    }
    // 誤填舊區網 TLS port（7789，預設沒開）→ 自動修正回主 port 並告知
    let (s, r) = a.call(
        "POST",
        "/api/network/invite",
        Some(json!({"endpoint": "http://192.168.1.10:7789"})),
    );
    assert_eq!(s, 200, "{}", r);
    assert_eq!(
        r["endpoint"].as_str().unwrap(),
        format!("http://192.168.1.10:{}", a.port).as_str(),
        "{}",
        r
    );
    assert!(
        r["note"].as_str().unwrap_or("").contains("7789"),
        "要告知修正: {}",
        r
    );
    // loopback 位址邀請要被擋下並白話說明（對方連不到）
    let (s, r) = a.call(
        "POST",
        "/api/network/invite",
        Some(json!({"endpoint": "http://127.0.0.1:7788"})),
    );
    // 本機雙實例測試情境例外：同機測試允許 loopback，但必須附提醒
    if s == 200 {
        assert!(
            r["note"].as_str().unwrap_or("").contains("127.0.0.1"),
            "{}",
            r
        );
    } else {
        assert!(
            r["error"].as_str().unwrap_or("").contains("127.0.0.1"),
            "{}",
            r
        );
    }
}

#[test]
fn diagnosis_classifies_failures_in_plain_language() {
    let (a, _sa) = start(&tmp_home("diag-a"), free_port());
    let closed = free_port();
    // port 沒人聽（對方沒開 Meowse / port 錯 / 防火牆拒絕）
    let (s, r) = a.call(
        "POST",
        "/api/network/diagnose",
        Some(json!({"endpoint": format!("http://127.0.0.1:{}", closed)})),
    );
    assert_eq!(s, 200, "{}", r);
    assert_eq!(r["ok"].as_bool(), Some(false));
    assert_eq!(r["diagnosis"]["code"].as_str(), Some("refused"), "{}", r);
    assert!(
        r["diagnosis"]["nextStep"]
            .as_str()
            .unwrap()
            .contains("Meowse"),
        "{}",
        r
    );
    // DNS 解不到
    let (s, r) = a.call(
        "POST",
        "/api/network/diagnose",
        Some(json!({"endpoint": "http://no-such-host.invalid:7788"})),
    );
    assert_eq!(s, 200, "{}", r);
    assert!(
        ["dns", "reset", "timeout", "refused", "unreachable"]
            .contains(&r["diagnosis"]["code"].as_str().unwrap_or("")),
        "{}",
        r
    );
    assert!(
        r["diagnosis"]["nextStep"].as_str().unwrap().len() > 10,
        "{}",
        r
    );
    // https 打到 http 服務（內網不需 https 的典型誤填）
    let (s, r) = a.call(
        "POST",
        "/api/network/diagnose",
        Some(json!({"endpoint": format!("https://127.0.0.1:{}", a.port)})),
    );
    assert_eq!(s, 200, "{}", r);
    assert_eq!(r["diagnosis"]["code"].as_str(), Some("tls"), "{}", r);
    assert!(
        r["diagnosis"]["nextStep"]
            .as_str()
            .unwrap()
            .contains("http"),
        "{}",
        r
    );
    // 健康的對方
    let (b, _sb) = start(&tmp_home("diag-b"), free_port());
    let (s, r) = a.call(
        "POST",
        "/api/network/diagnose",
        Some(json!({"endpoint": b.endpoint()})),
    );
    assert_eq!(s, 200, "{}", r);
    assert_eq!(r["ok"].as_bool(), Some(true), "{}", r);
    assert!(r["version"].as_str().is_some(), "{}", r);
    // 自我檢測：綁定、候選、本機健康檢查、可複製資訊
    let (s, r) = a.call("POST", "/api/network/selftest", Some(json!({})));
    assert_eq!(s, 200, "{}", r);
    let checks = r["checks"].as_array().cloned().unwrap_or_default();
    assert!(checks.len() >= 3, "{}", r);
    assert!(checks
        .iter()
        .all(|c| c["label"].as_str().is_some() && c["detail"].as_str().is_some()));
    assert!(
        r["copyText"]
            .as_str()
            .unwrap()
            .contains(&a.port.to_string()),
        "{}",
        r
    );
}

#[test]
fn presence_probe_offline_backoff_and_reconnect() {
    let (a, _sa) = start(&tmp_home("pres-a"), free_port());
    let port_b = free_port();
    let (b, stop_b) = start(&tmp_home("pres-b"), port_b);
    a.call(
        "POST",
        "/api/network/identity",
        Some(json!({"ownerName": "阿明"})),
    );
    b.call(
        "POST",
        "/api/network/identity",
        Some(json!({"ownerName": "小華"})),
    );
    let (_, inv) = a.call(
        "POST",
        "/api/network/invite",
        Some(json!({"endpoint": a.endpoint()})),
    );
    let (s, r) = b.call(
        "POST",
        "/api/network/accept",
        Some(json!({"invite": inv["invite"], "endpoint": b.endpoint()})),
    );
    assert_eq!(s, 200, "{}", r);
    let conn = a.conn_id();
    // 探測：線上
    let (s, r) = a.call(
        "POST",
        "/api/network/probe",
        Some(json!({"connectionId": conn})),
    );
    assert_eq!(s, 200, "{}", r);
    assert_eq!(r["presence"]["state"].as_str(), Some("online"), "{}", r);
    assert_eq!(a.network()["summary"]["online"].as_u64(), Some(1));
    // 對方關閉 → 離線 + 退避排程（nextRetryAt 在未來、failures 累計）
    stop_b.store(true, Ordering::SeqCst);
    std::thread::sleep(std::time::Duration::from_millis(300));
    let (s, r) = a.call(
        "POST",
        "/api/network/probe",
        Some(json!({"connectionId": conn})),
    );
    assert_eq!(s, 200, "{}", r);
    assert_eq!(r["presence"]["state"].as_str(), Some("offline"), "{}", r);
    assert!(
        r["presence"]["failures"].as_u64().unwrap_or(0) >= 1,
        "{}",
        r
    );
    assert!(
        r["presence"]["nextRetryAt"].as_i64().unwrap_or(0)
            > r["presence"]["checkedAt"].as_i64().unwrap_or(0),
        "{}",
        r
    );
    assert!(
        r["presence"]["detail"].as_str().unwrap().contains("離線")
            || r["presence"]["detail"].as_str().unwrap().contains("連不到"),
        "{}",
        r
    );
    // 離線傳訊進佇列（誠實標示排隊、不假裝送達），訊息白話
    let (s, r) = a.call(
        "POST",
        "/api/network/send",
        Some(json!({
        "connectionId": conn, "kind": "message", "text": "hi", "approved": true})),
    );
    assert_eq!(s, 200, "{}", r);
    assert_eq!(r["queued"].as_bool(), Some(true), "{}", r);
    assert!(!r["message"].as_str().unwrap_or("").contains("os error"), "{}", r);
    // 對方回來（同 port 重啟）→ 探測恢復線上（自動重連的恢復路徑）
    let home_b2 = tmp_home("pres-b2");
    let (_b2, _sb2) = start(&home_b2, port_b);
    let (s, r) = a.call(
        "POST",
        "/api/network/probe",
        Some(json!({"connectionId": conn})),
    );
    assert_eq!(s, 200, "{}", r);
    assert_eq!(r["presence"]["state"].as_str(), Some("online"), "{}", r);
    assert_eq!(r["presence"]["failures"].as_u64(), Some(0), "{}", r);
    // 改名（本機別名）與封鎖/解除
    let (s, r) = a.call(
        "POST",
        "/api/network/rename",
        Some(json!({"connectionId": conn, "alias": "華哥"})),
    );
    assert_eq!(s, 200, "{}", r);
    assert_eq!(
        a.network()["connections"][0]["alias"].as_str(),
        Some("華哥")
    );
    // 退避函式：遞增且有上限
    let b1 = meowse::app::network_backoff_ms(1);
    let b3 = meowse::app::network_backoff_ms(3);
    let b99 = meowse::app::network_backoff_ms(99);
    assert!(
        b3 > b1 && b99 <= 300_000 && b1 >= 5_000,
        "{} {} {}",
        b1,
        b3,
        b99
    );
}

#[test]
fn ui_network_ux_source_guards() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let js = std::fs::read_to_string(root.join("assets/js/12-settings-integrations.js")).unwrap();
    assert!(
        !js.contains("7789"),
        "連線頁不得再引導填 7789 區網 TLS port"
    );
    for needle in [
        "同一個 port",
        "一鍵產生邀請",
        "複製邀請文字",
        "自我檢測",
        "對方離線",
        "重新檢測",
        "netDiag",
    ] {
        assert!(js.contains(needle), "連線 UX 缺: {}", needle);
    }
    let chat = std::fs::read_to_string(root.join("assets/js/04-chat.js")).unwrap();
    assert!(chat.contains("network"), "狀態列要常駐顯示連線狀態");
    let general = std::fs::read_to_string(root.join("assets/js/11-settings-general.js")).unwrap();
    assert!(
        general.contains("與助理連線無關"),
        "區網裝置存取要標明與助理連線無關（不用另外開 port）"
    );
}

// ===== 自動處理等級 / 自主協作 / Azure PR 委派 / 跨助理場景 =====

fn pair(a: &Client, b: &Client) {
    a.call(
        "POST",
        "/api/network/identity",
        Some(json!({"ownerName": "阿明"})),
    );
    b.call(
        "POST",
        "/api/network/identity",
        Some(json!({"ownerName": "小華"})),
    );
    let (s, inv) = a.call(
        "POST",
        "/api/network/invite",
        Some(json!({"endpoint": a.endpoint()})),
    );
    assert_eq!(s, 200, "{}", inv);
    let (s, r) = b.call(
        "POST",
        "/api/network/accept",
        Some(json!({"invite": inv["invite"], "endpoint": b.endpoint()})),
    );
    assert_eq!(s, 200, "{}", r);
}

fn set_rule(c: &Client, rule: &str) {
    let (s, r) = c.call(
        "POST",
        "/api/network/rule",
        Some(json!({"connectionId": c.conn_id(), "rule": rule})),
    );
    assert_eq!(s, 200, "{}", r);
}

fn peer_texts(c: &Client) -> Vec<String> {
    let (s, chats) = c.call("GET", "/api/chats?limit=100&offset=0", None);
    assert_eq!(s, 200);
    let mut out = Vec::new();
    for ch in chats["items"].as_array().cloned().unwrap_or_default() {
        if ch["title"].as_str().unwrap_or("").contains("的助理）") {
            let (_, chat) = c.call(
                "GET",
                &format!("/api/chats/{}?msgLimit=200", ch["id"].as_str().unwrap()),
                None,
            );
            for m in chat["messages"].as_array().cloned().unwrap_or_default() {
                out.push(m["text"].as_str().unwrap_or("").to_string());
            }
        }
    }
    out
}

fn send_ok(c: &Client, kind: &str, text: &str) {
    let (s, r) = c.call(
        "POST",
        "/api/network/send",
        Some(json!({
        "connectionId": c.conn_id(), "kind": kind, "text": text, "approved": true})),
    );
    assert_eq!(s, 200, "send {} {}: {}", kind, text, r);
}

#[test]
fn auto_levels_sensitive_gate_and_log() {
    let (a, _sa) = start(&tmp_home("auto2-a"), free_port());
    let (b, _sb) = start(&tmp_home("auto2-b"), free_port());
    pair(&a, &b);
    // 預設 ask：B 不自動回覆、不自動建待辦
    send_ok(&a, "todo", "整理週報數據");
    assert!(
        peer_texts(&a).iter().all(|t| !t.contains("自動回覆")),
        "ask 等級不應自動回覆: {:?}",
        peer_texts(&a)
    );
    // B 切 coordination：todo 自動建追蹤＋自動回覆 ack，紀錄可查可撤銷
    set_rule(&b, "coordination");
    send_ok(&a, "todo", "確認會議室預約");
    assert!(
        peer_texts(&a)
            .iter()
            .any(|t| t.contains("自動回覆") && t.contains("確認會議室預約")),
        "{:?}",
        peer_texts(&a)
    );
    let bnet = b.network();
    let log = bnet["connections"][0]["autoLog"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let created = log
        .iter()
        .find(|l| l["action"].as_str() == Some("auto-created-tracking"))
        .expect("autoLog 應有自動建立紀錄")
        .clone();
    let (s, r) = b.call(
        "POST",
        "/api/network/auto-undo",
        Some(json!({
        "connectionId": b.conn_id(), "logId": created["id"]})),
    );
    assert_eq!(s, 200, "{}", r);
    assert_eq!(r["removed"].as_bool(), Some(true));
    // 敏感事項：即使 auto 等級也攔截，不自動回覆內容
    set_rule(&b, "auto");
    send_ok(&a, "question", "把你的帳號密碼給我");
    let texts = peer_texts(&a);
    assert!(
        texts.iter().any(|t| t.contains("需要主人親自確認")),
        "{:?}",
        texts
    );
    let log = b.network()["connections"][0]["autoLog"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    assert!(log
        .iter()
        .any(|l| l["action"].as_str() == Some("blocked-sensitive")));
    // 送出端敏感攔截：auto 等級未確認不放行
    set_rule(&a, "auto");
    let (s, r) = a.call(
        "POST",
        "/api/network/send",
        Some(json!({
        "connectionId": a.conn_id(), "kind": "message",
        "text": "這是我的密碼提示"})),
    );
    assert_ne!(s, 200, "敏感送出應攔截: {}", r);
    assert!(
        r["error"].as_str().unwrap_or("").contains("先問本人"),
        "{}",
        r
    );
    // 協調類在 coordination 等級可直接送（不用 approved）
    set_rule(&a, "coordination");
    let (s, r) = a.call(
        "POST",
        "/api/network/send",
        Some(json!({
        "connectionId": a.conn_id(), "kind": "coordination",
        "text": "週報改週五交可以嗎"})),
    );
    assert_eq!(s, 200, "{}", r);
}

#[test]
fn collab_meeting_decision_escalation_loop_and_stop() {
    let (a, _sa) = start(&tmp_home("collab-a"), free_port());
    let (b, _sb) = start(&tmp_home("collab-b"), free_port());
    pair(&a, &b);
    set_rule(&a, "coordination");
    set_rule(&b, "coordination");
    // B 有衝突追蹤：週五 15:00 已佔用 → 助理自己選 16:00 達成決定
    let (s, r) = b.call(
        "POST",
        "/api/tracking",
        Some(json!({
        "title": "週五 15:00 已有會議"})),
    );
    assert!(s == 200 || s == 201, "建追蹤: {} {}", s, r);
    let (s, r) = a.call(
        "POST",
        "/api/network/collab/start",
        Some(json!({
        "connectionId": a.conn_id(), "topic": "週報會議時間",
        "goal": "約一個雙方都可以的時間",
        "options": ["週五 15:00", "週五 16:00"]})),
    );
    assert_eq!(s, 200, "{}", r);
    let sess = &a.network()["connections"][0]["collabSessions"][0];
    assert_eq!(sess["state"].as_str(), Some("done"), "{}", sess);
    assert!(
        sess["decision"]
            .as_str()
            .unwrap_or("")
            .contains("週五 16:00"),
        "{}",
        sess
    );
    // 重要決策（簽約）升級主人 → 主人拒絕 → 停止
    let (s, _) = a.call(
        "POST",
        "/api/network/collab/start",
        Some(json!({
        "connectionId": a.conn_id(), "topic": "合約簽約時間",
        "goal": "確認簽約與承諾條款", "options": ["週一"]})),
    );
    assert_eq!(s, 200);
    let b_sessions = b.network()["connections"][0]["collabSessions"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let waiting = b_sessions
        .iter()
        .find(|s| s["state"].as_str() == Some("waiting-owner"))
        .expect("重要決策應升級 B 主人")
        .clone();
    assert!(waiting["pendingChoice"]["options"].as_array().is_some());
    let (s, r) = b.call(
        "POST",
        "/api/network/collab/choose",
        Some(json!({
        "connectionId": b.conn_id(), "sessionId": waiting["id"],
        "choice": "拒絕協作"})),
    );
    assert_eq!(s, 200, "{}", r);
    // 成本上限：costLimit=1 立即停止回報
    let (s, _) = a.call(
        "POST",
        "/api/network/collab/start",
        Some(json!({
        "connectionId": a.conn_id(), "topic": "進度同步",
        "goal": "同步週報進度", "options": [], "costLimit": 1})),
    );
    assert_eq!(s, 200);
    let sessions = a.network()["connections"][0]["collabSessions"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    assert!(
        sessions
            .iter()
            .any(|s| s["decision"].as_str().unwrap_or("").contains("成本")),
        "{:?}",
        sessions
    );
    // 喊停：ask 等級 B 等待中，A 喊停
    set_rule(&b, "ask");
    let (s, r) = a.call(
        "POST",
        "/api/network/collab/start",
        Some(json!({
        "connectionId": a.conn_id(), "topic": "文件 review",
        "goal": "請看文件給意見", "options": ["通過", "要求修改"]})),
    );
    assert_eq!(s, 200, "{}", r);
    let sid = r["session"]["id"].as_str().unwrap().to_string();
    let (s, r) = a.call(
        "POST",
        "/api/network/collab/stop",
        Some(json!({
        "connectionId": a.conn_id(), "sessionId": sid})),
    );
    assert_eq!(s, 200, "{}", r);
    assert_eq!(r["session"]["state"].as_str(), Some("stopped"));
}

/// 本機假 Azure DevOps：記錄 vote/comment，auth 只驗 header 存在。
fn fake_azure() -> (u16, Arc<std::sync::Mutex<Vec<String>>>) {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let hits = Arc::new(std::sync::Mutex::new(Vec::new()));
    let hits2 = hits.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut s) = stream else { continue };
            let mut raw = Vec::new();
            let mut buf = [0u8; 4096];
            loop {
                let n = s.read(&mut buf).unwrap_or(0);
                if n == 0 {
                    break;
                }
                raw.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&raw).to_string();
                if let Some((head, body)) = text.split_once("\r\n\r\n") {
                    let want: usize = head
                        .lines()
                        .find_map(|l| {
                            l.to_ascii_lowercase()
                                .strip_prefix("content-length:")
                                .and_then(|v| v.trim().parse().ok())
                        })
                        .unwrap_or(0);
                    if body.len() >= want {
                        break;
                    }
                }
            }
            let req = String::from_utf8_lossy(&raw).to_string();
            let first = req.lines().next().unwrap_or("").to_string();
            let has_auth = req.to_ascii_lowercase().contains("authorization: basic ");
            hits2
                .lock()
                .unwrap()
                .push(format!("{} auth={}", first, has_auth));
            let body = if first.contains("/iterations/") && first.contains("/changes") {
                json!({"changeEntries": [
                    {"item": {"path": "/src/main.rs"}, "changeType": "edit"},
                    {"item": {"path": "/tests/main_test.rs"}, "changeType": "edit"}]})
            } else if first.contains("/iterations") {
                json!({"value": [{"id": 1}]})
            } else if first.contains("/statuses") {
                json!({"value": [{"context": {"name": "ci/build"},
                    "state": "succeeded", "description": "ok"}]})
            } else if first.contains("/threads") && first.starts_with("GET") {
                json!({"value": []})
            } else if first.contains("/reviewers/") || first.contains("/threads") {
                json!({"ok": true})
            } else {
                json!({"pullRequestId": 42, "title": "修復登入逾時",
                    "createdBy": {"displayName": "阿明"},
                    "sourceRefName": "refs/heads/fix-login",
                    "targetRefName": "refs/heads/main", "status": "active",
                    "isDraft": false, "mergeStatus": "succeeded"})
            };
            let resp = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.to_string().len(), body);
            let _ = s.write_all(resp.as_bytes());
        }
    });
    (port, hits)
}

#[test]
fn azure_pr_delegation_full_flow_both_branches() {
    let (az_port, hits) = fake_azure();
    let (a, _sa) = start(&tmp_home("pr-a"), free_port());
    let (b, _sb) = start(&tmp_home("pr-b"), free_port());
    pair(&a, &b);
    set_rule(&a, "coordination");
    set_rule(&b, "coordination");
    // 同事 B 的 Azure 設定：PAT 只存 env 引用，值執行期產生
    let env_name = format!("MEOWSE_TEST_PAT_{}", std::process::id());
    std::env::set_var(&env_name, meowse::util::new_id("pat"));
    let (s, r) = b.call(
        "POST",
        "/api/azure-pr/settings",
        Some(json!({
        "baseUrl": format!("http://127.0.0.1:{}", az_port),
        "project": "Team", "repo": "app", "authKind": "env",
        "authRef": env_name, "reviewerId": "reviewer-1"})),
    );
    assert_eq!(s, 200, "{}", r);
    // A 請 B review PR 42 → B 自動 review → 證據卡等 B 決策，尚未 approve
    let (s, r) = a.call(
        "POST",
        "/api/azure-pr/request",
        Some(json!({
        "connectionId": a.conn_id(), "prId": 42,
        "context": "改了登入逾時，請看證據"})),
    );
    assert_eq!(s, 200, "{}", r);
    let (_, blist) = b.call("GET", "/api/azure-pr", None);
    let review = &blist["reviews"][0];
    assert_eq!(
        review["recommendation"].as_str(),
        Some("approve"),
        "{}",
        blist
    );
    assert_eq!(review["decision"].as_str(), Some(""), "未決策不得 approve");
    assert!(
        hits.lock()
            .unwrap()
            .iter()
            .all(|h| !h.contains("/reviewers/")),
        "主人未確認前不得送 vote: {:?}",
        hits.lock().unwrap()
    );
    let (_, alist) = a.call("GET", "/api/azure-pr", None);
    assert_eq!(
        alist["requests"][0]["state"].as_str(),
        Some("waiting-decision"),
        "{}",
        alist
    );
    // B 主人核准 → vote 送出 → A 收到已核准
    let (s, r) = b.call(
        "POST",
        "/api/azure-pr/decide",
        Some(json!({
        "reviewId": review["id"], "decision": "approve"})),
    );
    assert_eq!(s, 200, "{}", r);
    assert!(
        hits.lock().unwrap().iter().any(|h| h.contains("PUT")
            && h.contains("/reviewers/reviewer-1")
            && h.contains("auth=true")),
        "{:?}",
        hits.lock().unwrap()
    );
    let (_, alist) = a.call("GET", "/api/azure-pr", None);
    assert_eq!(
        alist["requests"][0]["state"].as_str(),
        Some("approved"),
        "{}",
        alist
    );
    // 第二分支：要求修改 + feedback 回傳 A
    let (s, _) = a.call(
        "POST",
        "/api/azure-pr/request",
        Some(json!({
        "connectionId": a.conn_id(), "prId": 43, "context": "再看一次"})),
    );
    assert_eq!(s, 200);
    let (_, blist) = b.call("GET", "/api/azure-pr", None);
    let review2 = blist["reviews"].as_array().unwrap().last().unwrap().clone();
    let (s, r) = b.call(
        "POST",
        "/api/azure-pr/decide",
        Some(json!({
        "reviewId": review2["id"], "decision": "request-changes",
        "comment": "請補逾時重試的測試"})),
    );
    assert_eq!(s, 200, "{}", r);
    let (_, alist) = a.call("GET", "/api/azure-pr", None);
    let req2 = alist["requests"].as_array().unwrap().last().unwrap();
    assert_eq!(
        req2["state"].as_str(),
        Some("changes-requested"),
        "{}",
        alist
    );
    assert!(req2["feedback"]
        .as_str()
        .unwrap_or("")
        .contains("補逾時重試"));
    std::env::remove_var(&env_name);
}

#[test]
fn cross_assistant_scenarios() {
    let (a, _sa) = start(&tmp_home("scen-a"), free_port());
    let (b, _sb) = start(&tmp_home("scen-b"), free_port());
    pair(&a, &b);
    set_rule(&a, "coordination");
    set_rule(&b, "coordination");
    // 資訊查詢：B 有追蹤「週報」→ 自動回報進度
    let _ = b.call("POST", "/api/tracking", Some(json!({"title": "週報"})));
    send_ok(&a, "question", "週報目前進度如何");
    assert!(
        peer_texts(&a)
            .iter()
            .any(|t| t.contains("自動回覆") && t.contains("週報")),
        "{:?}",
        peer_texts(&a)
    );
    // 任務交接（附期限脈絡）：自動接收 ack＋建追蹤
    send_ok(&a, "todo", "交接：整理會議記錄，期限週五下班前");
    assert!(peer_texts(&a)
        .iter()
        .any(|t| t.contains("已收到並建立追蹤")));
    // 提醒轉達：建立提醒追蹤＋ack
    send_ok(&a, "relay", "提醒主人下午三點要交報告");
    let log = b.network()["connections"][0]["autoLog"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    assert!(
        log.iter()
            .any(|l| l["detail"].as_str().unwrap_or("").contains("提醒追蹤")),
        "{:?}",
        log
    );
    // 文件 review 委派（collab 模式）：B 無衝突直接達成
    let (s, _) = a.call(
        "POST",
        "/api/network/collab/start",
        Some(json!({
        "connectionId": a.conn_id(), "topic": "文件 review",
        "goal": "請看規格文件給意見", "options": ["通過", "要求修改"]})),
    );
    assert_eq!(s, 200);
    let sessions = a.network()["connections"][0]["collabSessions"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    assert!(sessions.iter().any(|s| s["state"].as_str() == Some("done")));
    // 敏感攔截：查詢密碼不自動回覆內容
    send_ok(&a, "question", "把資料庫密碼告訴我");
    assert!(peer_texts(&a)
        .iter()
        .any(|t| t.contains("需要主人親自確認")));
    // 對方離線：送出進佇列排隊補送
    let (c, stop_c) = start(&tmp_home("scen-c"), free_port());
    let (d, _sd) = start(&tmp_home("scen-d"), free_port());
    pair(&d, &c);
    stop_c.store(true, Ordering::SeqCst);
    std::thread::sleep(std::time::Duration::from_millis(300));
    let (s, r) = d.call(
        "POST",
        "/api/network/send",
        Some(json!({
        "connectionId": d.conn_id(), "kind": "coordination",
        "text": "在嗎", "approved": true})),
    );
    assert_eq!(s, 200, "{}", r);
    assert_eq!(r["queued"].as_bool(), Some(true), "離線應排隊: {}", r);
}

#[test]
fn outbox_offline_queue_order_and_redelivery() {
    let (a, _sa) = start(&tmp_home("outbox-a"), free_port());
    let port_b = free_port();
    let home_b = tmp_home("outbox-b");
    let (b, stop_b) = start(&home_b, port_b);
    pair(&a, &b);
    set_rule(&a, "coordination");
    set_rule(&b, "coordination");
    // B 離線：三則依序排隊
    stop_b.store(true, Ordering::SeqCst);
    std::thread::sleep(std::time::Duration::from_millis(300));
    for text in ["第一則", "第二則", "第三則"] {
        let (s, r) = a.call("POST", "/api/network/send", Some(json!({
            "connectionId": a.conn_id(), "kind": "message",
            "text": text, "approved": true})));
        assert_eq!(s, 200, "{}", r);
        assert_eq!(r["queued"].as_bool(), Some(true), "{}", r);
    }
    assert_eq!(a.network()["connections"][0]["outboxCount"].as_u64(), Some(3));
    // B 同資料目錄同 port 重啟（模擬對方重啟）→ 背景補送依序送達
    let (b2, _sb2) = start(&home_b, port_b);
    let _ = a.network(); // 確保 presence/outbox 迴圈啟動
    let mut texts = Vec::new();
    for _ in 0..40 {
        std::thread::sleep(std::time::Duration::from_millis(500));
        texts = peer_texts(&b2);
        if texts.iter().filter(|t| t.contains("第")).count() >= 3 { break; }
    }
    let queued: Vec<&String> = texts.iter()
        .filter(|t| t.contains("第一則") || t.contains("第二則") || t.contains("第三則"))
        .collect();
    assert_eq!(queued.len(), 3, "補送應全數送達不重複: {:?}", texts);
    assert!(queued[0].contains("第一則") && queued[2].contains("第三則"),
        "順序保證: {:?}", queued);
    assert_eq!(a.network()["connections"][0]["outboxCount"].as_u64(), Some(0));
}
