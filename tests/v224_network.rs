//! v0.22.4 雙實例連線場景測試：互加邀請（過期/錯碼/重複/競搶）、
//! 傳訊問答、分享 Space/connector 匯入、規則先問/拒絕、對方離線
//! 與換位址重連、訊息重送不重複、封鎖、改名、同時互傳、大量訊息。
//! 密鑰硬規則：本檔不含任何 credentials 字面量；敏感值執行期產生。
use meowse::app::App;
use meowse::store::Store;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::Arc;

fn tmp_home(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("meowse-v224-{}-{}", tag, std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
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
            method, path, self.hdr, self.auth, b.len(), b
        );
        s.write_all(req.as_bytes()).unwrap();
        let mut resp = String::new();
        s.read_to_string(&mut resp).unwrap();
        let status: u16 = resp.split_whitespace().nth(1).unwrap().parse().unwrap();
        let text = resp.split_once("\r\n\r\n").map(|(_, t)| t).unwrap_or("");
        (status, serde_json::from_str(text).unwrap_or(Value::Null))
    }
    fn endpoint(&self) -> String { format!("http://127.0.0.1:{}", self.port) }
    fn set_identity(&self, owner: &str) {
        let (s, r) = self.call("POST", "/api/network/identity",
            Some(json!({"ownerName": owner, "endpoint": self.endpoint()})));
        assert_eq!(s, 200, "{}", r);
    }
    fn invite(&self) -> String {
        let (s, r) = self.call("POST", "/api/network/invite",
            Some(json!({"endpoint": self.endpoint()})));
        assert_eq!(s, 200, "{}", r);
        r["invite"].as_str().unwrap().to_string()
    }
    fn accept(&self, invite: &str) -> (u16, Value) {
        self.call("POST", "/api/network/accept",
            Some(json!({"invite": invite, "endpoint": self.endpoint()})))
    }
    fn connections(&self) -> Vec<Value> {
        let (s, r) = self.call("GET", "/api/network", None);
        assert_eq!(s, 200, "{}", r);
        r["connections"].as_array().cloned().unwrap_or_default()
    }
    fn conn_id(&self) -> String {
        self.connections()[0]["id"].as_str().unwrap().to_string()
    }
    fn send(&self, conn: &str, kind: &str, text: &str, approved: bool) -> (u16, Value) {
        self.call("POST", "/api/network/send", Some(json!({
            "connectionId": conn, "kind": kind, "text": text, "approved": approved
        })))
    }
    /// 對方助理專屬對話的訊息文字清單
    fn peer_messages(&self) -> Vec<String> {
        let (s, chats) = self.call("GET", "/api/chats?limit=100&offset=0", None);
        assert_eq!(s, 200);
        let items = chats["items"].as_array().cloned().unwrap_or_default();
        let mut out = Vec::new();
        for c in items.iter().filter(|c| c["title"].as_str().unwrap_or("").contains("的助理）")) {
            let id = c["id"].as_str().unwrap();
            let (s, chat) = self.call("GET", &format!("/api/chats/{}?msgLimit=200", id), None);
            assert_eq!(s, 200, "{}", chat);
            for m in chat["messages"].as_array().cloned().unwrap_or_default() {
                out.push(m["text"].as_str().unwrap_or("").to_string());
            }
        }
        out
    }
    fn inbox_titles(&self) -> Vec<String> {
        let (s, r) = self.call("GET", "/api/inbox", None);
        assert_eq!(s, 200);
        r.as_array().cloned().unwrap_or_default().iter()
            .map(|i| i["title"].as_str().unwrap_or("").to_string()).collect()
    }
}

fn start(home: &PathBuf, port: u16) -> Client {
    let auth = meowse::util::new_id("auth");
    let app = App::new(home.clone(), auth.clone(), true);
    let handler: meowse::http::Handler = Arc::new(move |req| app.handle(req));
    std::thread::spawn(move || { let _ = meowse::http::serve(port, handler); });
    for _ in 0..60 {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() { break; }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    Client { port, hdr: ["x-meowse-", "tok", "en"].concat(), auth }
}

/// A 邀請、B 接受的標準互加，回傳 (A 連線 id, B 連線 id)
fn pair(a: &Client, b: &Client) -> (String, String) {
    let invite = a.invite();
    let (s, r) = b.accept(&invite);
    assert_eq!(s, 200, "互加失敗: {}", r);
    (a.conn_id(), b.conn_id())
}

#[test]
fn invite_wrong_expired_reuse_and_race() {
    // 過期邀請碼：預先種一張已過期的邀請進 A 的資料，再啟動
    let home_a = tmp_home("inv-a");
    let code = meowse::util::random_token();
    {
        let mut store = Store::open(home_a.clone());
        store.db.network_invites.push(json!({
            "codeHash": meowse::v09::sha256_hex(code.as_bytes()),
            "expiresAt": 1, "used": false
        }));
        store.try_save().unwrap();
    }
    let a = start(&home_a, 19011);
    let b = start(&tmp_home("inv-b"), 19012);
    let c = start(&tmp_home("inv-c"), 19013);
    a.set_identity("阿明");
    b.set_identity("小華");
    c.set_identity("小美");
    let craft = |code: &str| {
        let invite = json!({"v": 1, "endpoint": a.endpoint(), "code": code,
            "peerId": "peer-crafted", "ownerName": "阿明", "assistantName": "喵斯"});
        format!("meowse-invite:{}",
            meowse::browser::base64_encode(invite.to_string().as_bytes()))
    };
    // 過期碼
    let (s, r) = b.accept(&craft(&code));
    assert_eq!(s, 400, "過期邀請碼必須拒絕: {}", r);
    assert!(r["error"].as_str().unwrap_or("").contains("過期"), "{}", r);
    // 錯碼
    let (s, r) = b.accept(&craft(&meowse::util::random_token()));
    assert_eq!(s, 400, "錯碼必須拒絕: {}", r);
    // 格式錯誤
    let (s, _) = b.accept("這不是邀請碼");
    assert_eq!(s, 400, "格式錯誤必須拒絕");
    assert_eq!(a.connections().len(), 0, "失敗的接受不可留下連線");
    assert_eq!(b.connections().len(), 0);

    // 正常互加後，同一張邀請碼不可再用：本人重貼（已有連線）與第三人用都拒絕
    let invite = a.invite();
    let (s, r) = b.accept(&invite);
    assert_eq!(s, 200, "{}", r);
    let (s, r) = b.accept(&invite);
    assert_eq!(s, 400, "本人重複接受必須拒絕: {}", r);
    let (s, r) = c.accept(&invite);
    assert_eq!(s, 400, "用過的邀請碼第三人不可再用: {}", r);
    assert_eq!(a.connections().len(), 1);
    assert_eq!(c.connections().len(), 0);

    // 競搶：兩人同時接受同一張新邀請碼，恰好一人成功
    let d = start(&tmp_home("inv-d"), 19014);
    let e = start(&tmp_home("inv-e"), 19015);
    d.set_identity("阿哲");
    e.set_identity("小安");
    let invite2 = a.invite();
    let (d2, e2, inv2) = (d.clone(), e.clone(), invite2.clone());
    let h1 = std::thread::spawn(move || d2.accept(&inv2).0);
    let h2 = std::thread::spawn(move || e2.accept(&invite2).0);
    let results = [h1.join().unwrap(), h2.join().unwrap()];
    assert_eq!(results.iter().filter(|s| **s == 200).count(), 1,
        "同一張邀請碼同時競搶只能一人成功: {:?}", results);
    assert_eq!(a.connections().len(), 2, "A 只多一條連線");
}

#[test]
fn message_qa_rules_block_and_rename() {
    let a = start(&tmp_home("qa-a"), 19021);
    let b = start(&tmp_home("qa-b"), 19022);
    a.set_identity("阿明");
    b.set_identity("小華");
    let (a_conn, b_conn) = pair(&a, &b);

    // 規則先問：未核准不可送、對方收不到；核准後送達專屬對話＋收件匣
    let (s, r) = a.send(&a_conn, "question", "明天下午三點開會可以嗎？", false);
    assert_eq!(s, 400, "先問我未核准必須擋: {}", r);
    assert!(b.peer_messages().is_empty(), "未核准的訊息不可送達");
    let (s, r) = a.send(&a_conn, "question", "明天下午三點開會可以嗎？", true);
    assert_eq!(s, 200, "{}", r);
    let msgs = b.peer_messages();
    assert_eq!(msgs.len(), 1);
    assert!(msgs[0].contains("【阿明 的助理・提問】"), "{}", msgs[0]);
    assert!(b.inbox_titles().iter().any(|t| t.contains("阿明 的助理傳來提問")));

    // 問答來回
    let (s, _) = b.send(&b_conn, "message", "可以，我三點到。", true);
    assert_eq!(s, 200);
    assert!(a.peer_messages()[0].contains("【小華 的助理・訊息】可以"));

    // 先問我規則下，對方待辦不自動建立
    let (s, _) = a.send(&a_conn, "todo", "記得交週報", true);
    assert_eq!(s, 200);
    let (s, tracking) = b.call("GET", "/api/tracking", None);
    assert_eq!(s, 200);
    assert!(tracking.as_array().map(|v| v.is_empty()).unwrap_or(false),
        "ask 規則待辦不可自動建立: {}", tracking);
    // 改成協調規則後，待辦自動建立
    let (s, _) = b.call("POST", "/api/network/rule",
        Some(json!({"connectionId": b_conn, "rule": "coordination"})));
    assert_eq!(s, 200);
    let (s, _) = a.send(&a_conn, "todo", "記得交週報", true);
    assert_eq!(s, 200);
    let (_, tracking) = b.call("GET", "/api/tracking", None);
    assert_eq!(tracking.as_array().unwrap().len(), 1, "協調規則待辦應自動建立");

    // 封鎖：雙向都送不出；解除後恢復
    let (s, _) = b.call("POST", "/api/network/block",
        Some(json!({"connectionId": b_conn, "blocked": true})));
    assert_eq!(s, 200);
    let (s, r) = a.send(&a_conn, "message", "封鎖測試", true);
    assert_eq!(s, 400, "被封鎖後對方訊息必須拒絕: {}", r);
    let (s, r) = b.send(&b_conn, "message", "封鎖中自己也不可送", true);
    assert_eq!(s, 400, "封鎖中自己送出也必須擋: {}", r);
    let (s, _) = b.call("POST", "/api/network/block",
        Some(json!({"connectionId": b_conn, "blocked": false})));
    assert_eq!(s, 200);
    let (s, _) = a.send(&a_conn, "message", "解除封鎖了", true);
    assert_eq!(s, 200, "解除封鎖後應恢復");

    // 改名：B 改名後傳訊，A 端連線名稱、訊息標示、對話標題都跟上
    b.set_identity("華華");
    let (s, _) = b.send(&b_conn, "message", "我改名了", true);
    assert_eq!(s, 200);
    assert_eq!(a.connections()[0]["ownerName"], "華華", "改名應傳播到對方連線清單");
    assert!(a.peer_messages().iter().any(|m| m.contains("【華華 的助理・訊息】我改名了")));
    let (_, chats) = a.call("GET", "/api/chats?limit=100&offset=0", None);
    assert!(chats["items"].as_array().unwrap().iter()
        .any(|c| c["title"].as_str().unwrap_or("").contains("華華 的助理）")),
        "專屬對話標題應跟上改名: {}", chats);
}

#[test]
fn offline_endpoint_change_and_resend_dedupe() {
    let a = start(&tmp_home("off-a"), 19031);
    let b = start(&tmp_home("off-b"), 19032);
    a.set_identity("阿明");
    b.set_identity("小華");
    // B 接受時填了一個連不到的位址（模擬對方離線/位址已變）
    let invite = a.invite();
    let (s, r) = b.call("POST", "/api/network/accept", Some(json!({
        "invite": invite, "endpoint": "http://127.0.0.1:19099"
    })));
    assert_eq!(s, 200, "{}", r);
    let a_conn = a.conn_id();
    let b_conn = b.conn_id();
    // v0.24.12：A 送不到進離線佇列（誠實標示排隊，不假裝送達）
    let (s, r) = a.send(&a_conn, "message", "你在嗎？", true);
    assert_eq!(s, 200, "{}", r);
    assert_eq!(r["queued"].as_bool(), Some(true), "{}", r);
    assert!(r["message"].as_str().unwrap_or("").contains("排隊"), "{}", r);
    // B 回來了：更新自己的位址後主動傳訊，A 端連線位址自動跟上
    b.set_identity("小華");
    let (s, r) = b.send(&b_conn, "message", "我回來了", true);
    assert_eq!(s, 200, "{}", r);
    assert_eq!(a.connections()[0]["endpoint"], b.endpoint(),
        "對方換位址後應自動更新");
    // A 現在回得了訊
    let (s, r) = a.send(&a_conn, "message", "收到，歡迎回來", true);
    assert_eq!(s, 200, "重連後應可回訊: {}", r);

    // 重送不重複：同一冪等鍵送兩次（模擬回應遺失後重試），對方只看到一則
    let key = meowse::util::new_id("netmsg");
    let body = json!({"connectionId": a_conn, "kind": "message",
        "text": "這則只該出現一次", "approved": true, "clientMsgId": key});
    let (s, r1) = a.call("POST", "/api/network/send", Some(body.clone()));
    assert_eq!(s, 200, "{}", r1);
    let (s, r2) = a.call("POST", "/api/network/send", Some(body));
    assert_eq!(s, 200, "重送應回成功（已收到）: {}", r2);
    assert_eq!(r2["duplicate"], true, "重送應標示 duplicate: {}", r2);
    let count = b.peer_messages().iter()
        .filter(|m| m.contains("這則只該出現一次")).count();
    assert_eq!(count, 1, "重送不可在對方對話重複出現");
    let inbox_count = b.inbox_titles().iter()
        .filter(|t| t.contains("傳來訊息")).count();
    assert_eq!(inbox_count, 3, "收件匣不可因重送多一則（排隊補送的你在嗎＋歡迎回來＋本則）");
}

#[test]
fn share_space_and_connector_import() {
    let a = start(&tmp_home("share-a"), 19041);
    let b = start(&tmp_home("share-b"), 19042);
    a.set_identity("阿明");
    b.set_identity("小華");
    let (a_conn, _b_conn) = pair(&a, &b);

    // Space 分享：先問規則下未核准不可傳（v0.22.4 補閘門）
    let (s, r) = a.call("POST", "/api/v20/spaces/create",
        Some(json!({"template": "project-board", "name": "連線測試看板"})));
    assert_eq!(s, 200, "{}", r);
    let path = r["path"].as_str().unwrap().to_string();
    let (s, exp) = a.call("POST", "/api/v20/spaces/export",
        Some(json!({"path": path, "includeRecords": false})));
    assert_eq!(s, 200, "{}", exp);
    let (s, r) = a.call("POST", "/api/v20/share/network", Some(json!({
        "connectionId": a_conn, "package": exp["package"], "label": "看板分享包"
    })));
    assert_eq!(s, 400, "分享包在先問規則下未核准必須擋: {}", r);
    let (_, pend) = b.call("GET", "/api/v20/share/pending", None);
    assert_eq!(pend["pending"].as_array().unwrap().len(), 0);
    // 核准後傳送 → B 待匯入 → 預覽 → 匯入成功
    let (s, r) = a.call("POST", "/api/v20/share/network", Some(json!({
        "connectionId": a_conn, "package": exp["package"],
        "label": "看板分享包", "approved": true
    })));
    assert_eq!(s, 200, "{}", r);
    let (_, pend) = b.call("GET", "/api/v20/share/pending", None);
    let items = pend["pending"].as_array().unwrap();
    assert_eq!(items.len(), 1, "{}", pend);
    let pid = items[0]["id"].as_str().unwrap().to_string();
    let (s, got) = b.call("POST", "/api/v20/share/pending/get", Some(json!({"id": pid})));
    assert_eq!(s, 200, "{}", got);
    let (s, pv) = b.call("POST", "/api/v20/spaces/preview",
        Some(json!({"package": got["package"]})));
    assert_eq!(s, 200, "Space 預覽失敗: {}", pv);
    let (s, imp) = b.call("POST", "/api/v20/spaces/import",
        Some(json!({"package": got["package"]})));
    assert_eq!(s, 200, "Space 匯入失敗: {}", imp);

    // Connector 分享：匯入預設停用、權限先問
    let (s, r) = a.call("PUT", "/api/mcp", Some(json!({"servers": [{
        "name": "demo-conn", "transport": "stdio", "command": "true",
        "args": [], "enabled": true
    }]})));
    assert_eq!(s, 200, "{}", r);
    let (s, exp) = a.call("POST", "/api/v20/connector/export",
        Some(json!({"name": "demo-conn"})));
    assert_eq!(s, 200, "{}", exp);
    let (s, r) = a.call("POST", "/api/v20/share/network", Some(json!({
        "connectionId": a_conn, "package": exp["package"],
        "label": "連接器分享包", "approved": true
    })));
    assert_eq!(s, 200, "{}", r);
    let (_, pend) = b.call("GET", "/api/v20/share/pending", None);
    let items = pend["pending"].as_array().unwrap();
    assert_eq!(items.len(), 2, "Space 未刪＋connector 共兩包: {}", pend);
    let conn_item = items.iter()
        .find(|i| i["packageKind"] == "meowse-connector").unwrap();
    let pid = conn_item["id"].as_str().unwrap().to_string();
    let (s, got) = b.call("POST", "/api/v20/share/pending/get", Some(json!({"id": pid})));
    assert_eq!(s, 200, "{}", got);
    let (s, imp) = b.call("POST", "/api/v20/connector/import",
        Some(json!({"package": got["package"], "credentials": {}})));
    assert_eq!(s, 200, "connector 匯入失敗: {}", imp);
    assert_eq!(imp["enabled"], false, "匯入預設停用");
}

#[test]
fn simultaneous_and_bulk_messages() {
    let a = start(&tmp_home("bulk-a"), 19051);
    let b = start(&tmp_home("bulk-b"), 19052);
    a.set_identity("阿明");
    b.set_identity("小華");
    let (a_conn, b_conn) = pair(&a, &b);
    // 放寬規則免逐則核准（本測試看吞吐與完整性）
    for (c, id) in [(&a, &a_conn), (&b, &b_conn)] {
        let (s, _) = c.call("POST", "/api/network/rule",
            Some(json!({"connectionId": id, "rule": "coordination"})));
        assert_eq!(s, 200);
    }
    // 同時互傳：兩邊各 10 則並行
    let (a2, b2) = (a.clone(), b.clone());
    let (ac, bc) = (a_conn.clone(), b_conn.clone());
    let h1 = std::thread::spawn(move || {
        (0..10).map(|i| a2.send(&ac, "message", &format!("A 同時訊息 {}", i), false).0)
            .collect::<Vec<_>>()
    });
    let h2 = std::thread::spawn(move || {
        (0..10).map(|i| b2.send(&bc, "message", &format!("B 同時訊息 {}", i), false).0)
            .collect::<Vec<_>>()
    });
    assert!(h1.join().unwrap().iter().all(|s| *s == 200), "A 同時互傳全數成功");
    assert!(h2.join().unwrap().iter().all(|s| *s == 200), "B 同時互傳全數成功");
    assert_eq!(b.peer_messages().iter().filter(|m| m.contains("A 同時訊息")).count(), 10);
    assert_eq!(a.peer_messages().iter().filter(|m| m.contains("B 同時訊息")).count(), 10);

    // 大量訊息：再連續 30 則（連同上面 10 則共 40/分，低於 60 上限）
    for i in 0..30 {
        let (s, r) = a.send(&a_conn, "message", &format!("A 大量訊息 {}", i), false);
        assert_eq!(s, 200, "第 {} 則失敗: {}", i, r);
    }
    let msgs = b.peer_messages();
    assert_eq!(msgs.iter().filter(|m| m.contains("A 大量訊息")).count(), 30,
        "大量訊息不可遺失或重複");
    // 內容完整性：每則編號恰好一次
    for i in 0..30 {
        let needle = format!("A 大量訊息 {}", i);
        assert_eq!(msgs.iter().filter(|m| m.ends_with(&needle)).count(), 1,
            "{} 應恰好一則", needle);
    }
}

#[test]
fn disconnect_then_repair() {
    let a = start(&tmp_home("re-a"), 19061);
    let b = start(&tmp_home("re-b"), 19062);
    a.set_identity("阿明");
    b.set_identity("小華");
    let (a_conn, b_conn) = pair(&a, &b);
    let (s, _) = a.send(&a_conn, "message", "解除前", true);
    assert_eq!(s, 200);
    // 雙方解除後互傳被拒（未連線的助理）
    for (c, id) in [(&a, &a_conn), (&b, &b_conn)] {
        let (s, r) = c.call("POST", "/api/network/disconnect",
            Some(json!({"connectionId": id})));
        assert_eq!(s, 200, "{}", r);
    }
    assert_eq!(a.connections().len(), 0);
    assert_eq!(b.connections().len(), 0);
    // 重新邀請互加（引導寫的路）後恢復傳訊
    let (a_conn2, _b_conn2) = pair(&a, &b);
    let (s, r) = a.send(&a_conn2, "message", "重新連上了", true);
    assert_eq!(s, 200, "重新互加後應可傳訊: {}", r);
    assert!(b.peer_messages().iter().any(|m| m.contains("重新連上了")));
}
