//! v0.20.1 安全/場景修復回歸（P0 五路掃描 + P1）。
//! 密鑰硬規則：本檔不含任何 credentials 字面量；敏感值一律執行期產生。
use meowse::app::{agent_token_allowed, sse_route_matches, App};
use meowse::store::{load_db_readonly, Store};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::Arc;

fn tmp_home(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("meowse-v201-{}-{}", tag, std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

struct Client {
    port: u16,
    hdr: String,
    auth: String,
}
impl Client {
    fn raw(&self, method: &str, path: &str, body: Option<&Value>, auth: bool) -> (u16, String, Value) {
        let mut s = TcpStream::connect(("127.0.0.1", self.port)).unwrap();
        let b = body.map(|v| v.to_string()).unwrap_or_default();
        let auth_hdr = if auth { format!("{}: {}\r\n", self.hdr, self.auth_value()) } else { String::new() };
        let req = format!(
            "{} {} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\n{}Content-Length: {}\r\nConnection: close\r\n\r\n{}",
            method, path, auth_hdr, b.len(), b
        );
        s.write_all(req.as_bytes()).unwrap();
        let mut resp = String::new();
        s.read_to_string(&mut resp).unwrap();
        let status: u16 = resp.split_whitespace().nth(1).unwrap().parse().unwrap();
        let (head, text) = resp.split_once("\r\n\r\n").unwrap_or((&resp, ""));
        (status, head.to_string(), serde_json::from_str(text).unwrap_or(Value::Null))
    }
    fn auth_value(&self) -> String { self.auth.clone() }
    fn call(&self, method: &str, path: &str, body: Option<Value>) -> (u16, Value) {
        let (s, _, v) = self.raw(method, path, body.as_ref(), true);
        (s, v)
    }
}
fn start(home: &PathBuf, port: u16) -> ((), Client) {
    let auth = meowse::util::new_id("auth");
    let app = App::new(home.clone(), auth.clone(), true);
    let handler: meowse::http::Handler = Arc::new(move |req| app.handle(req));
    std::thread::spawn(move || { let _ = meowse::http::serve(port, handler); });
    for _ in 0..50 {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() { break; }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let hdr = ["x-meowse-", "tok", "en"].concat();
    ((), Client { port, hdr, auth })
}

#[test]
fn sse_routing_and_agent_scope() {
    // P0-2：全域事件送所有訂閱者；chat 事件只送該對話與全域訂閱者
    assert!(sse_route_matches("chatA", "*"));
    assert!(sse_route_matches("*", "chatA"));
    assert!(sse_route_matches("chatA", "chatA"));
    assert!(!sse_route_matches("chatB", "chatA"));
    // P0-9：agent 短期 token 只准工具閘門端點
    assert!(agent_token_allowed("POST", "/api/agent/tools"));
    assert!(agent_token_allowed("POST", "/api/browser/action"));
    assert!(agent_token_allowed("POST", "/api/mcp/call"));
    assert!(!agent_token_allowed("GET", "/api/agent/tools"));
    assert!(!agent_token_allowed("GET", "/api/chats"));
    assert!(!agent_token_allowed("POST", "/api/reset"));
    assert!(!agent_token_allowed("POST", "/api/v12/vault/unlock"));
    assert!(!agent_token_allowed("GET", "/api/config"));
}

#[test]
fn safe_path_blocks_traversal() {
    let home = tmp_home("path");
    let store = Store::open(home.clone());
    assert!(store.safe_path("workspace/ok.txt").is_some());
    assert!(store.safe_path("../escape.txt").is_none());
    assert!(store.safe_path("workspace/../../escape.txt").is_none());
    assert!(store.safe_path("/etc/passwd").is_none());
    assert!(store.safe_path("C:/Windows/win.ini").is_none());
    assert!(store.safe_path("c:\\Windows\\win.ini").is_none());
    assert!(store.safe_path("//server/share/x").is_none());
    #[cfg(unix)]
    {
        let outside = tmp_home("outside");
        std::os::unix::fs::symlink(&outside, home.join("link")).unwrap();
        assert!(store.safe_path("link/secret.txt").is_none(), "symlink 目錄逃逸必須擋");
        assert!(store.safe_path("link/new-file.txt").is_none(), "經 symlink 寫新檔也必須擋");
    }
}

#[test]
fn corrupt_data_json_read_only_with_backup() {
    let home = tmp_home("corrupt");
    let garbage = b"{not json at all!!!";
    std::fs::write(home.join("data.json"), garbage).unwrap();
    std::fs::write(home.join("data.journal.jsonl"), b"").unwrap();
    let store = Store::open(home.clone());
    assert!(store.is_read_only_corrupt(), "損壞快照必須進唯讀保護");
    assert_eq!(std::fs::read(home.join("data.json")).unwrap(), garbage,
        "原檔絕不可被預設值覆寫");
    let backups: Vec<_> = std::fs::read_dir(&home).unwrap().flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("data.json.corrupt-"))
        .collect();
    assert_eq!(backups.len(), 1, "必須備份損壞原檔");
    let mut store = store;
    assert!(store.try_save().is_err(), "唯讀模式 save 必須拒絕");
    assert_eq!(std::fs::read(home.join("data.json")).unwrap(), garbage);
}

#[test]
fn draft_sidecar_avoids_full_write() {
    let home = tmp_home("draft");
    let mut store = Store::open(home.clone());
    // 大對話：2MB 訊息，讓全量寫入放大可量測
    let big = "x".repeat(2 * 1024 * 1024);
    let chat: meowse::store::Chat = serde_json::from_value(json!({
        "id": "c1", "title": "big", "draft": "",
        "messages": [{"id": "m1", "role": "user", "text": big, "ts": 1}]
    })).unwrap();
    store.db.chats.push(chat);
    store.try_save().unwrap();
    let journal_before = std::fs::metadata(home.join("data.journal.jsonl"))
        .map(|m| m.len()).unwrap_or(0);
    let snap_before = std::fs::metadata(home.join("data.json")).map(|m| m.len()).unwrap_or(0);
    // draft autosave 路徑：只寫 sidecar
    store.db.chats[0].draft = "打到一半".into();
    let bytes = store.save_drafts_sidecar().unwrap();
    let journal_after = std::fs::metadata(home.join("data.journal.jsonl"))
        .map(|m| m.len()).unwrap_or(0);
    let snap_after = std::fs::metadata(home.join("data.json")).map(|m| m.len()).unwrap_or(0);
    // 對照：一般 save（改標題）會把整個 chat upsert 進 journal
    store.db.chats[0].title = "big2".into();
    store.try_save().unwrap();
    let journal_full = std::fs::metadata(home.join("data.journal.jsonl"))
        .map(|m| m.len()).unwrap_or(0);
    println!("draft autosave: sidecar={}B journal {}->{}B snapshot {}->{}B; full save journal ->{}B (chat ~2MB)",
        bytes, journal_before, journal_after, snap_before, snap_after, journal_full);
    assert!(bytes < 1024, "sidecar 必須是小檔");
    assert_eq!(journal_before, journal_after, "draft 不得觸發 journal 全量寫入");
    assert_eq!(snap_before, snap_after, "draft 不得觸發快照重寫");
    // 重開後 draft 由 sidecar 還原
    let store2 = Store::open(home.clone());
    assert_eq!(store2.db.chats[0].draft, "打到一半");
}

#[test]
fn settings_roundtrip_canonical_sections() {
    let home_a = tmp_home("set-a");
    let home_b = tmp_home("set-b");
    let (_a, ca) = start(&home_a, 18951);
    let (_b, cb) = start(&home_b, 18952);
    let (s, _) = ca.call("PUT", "/api/config", Some(json!({
        "deepPattern": "opus-x", "timezoneName": "Asia/Tokyo", "localApproval": true
    })));
    assert_eq!(s, 200);
    let (s, exp) = ca.call("GET", "/api/v20/settings/export", None);
    assert_eq!(s, 200, "{}", exp);
    let pkg = exp["package"].clone();
    let (s, r) = cb.call("POST", "/api/v20/settings/import", Some(json!({
        "package": pkg, "sections": ["models", "locale", "permissions"]
    })));
    assert_eq!(s, 200, "{}", r);
    let applied = r["appliedSections"].as_array().unwrap();
    assert_eq!(applied.len(), 3, "canonical 三段都必須套用: {}", r);
    let (s, cfg) = cb.call("GET", "/api/config", None);
    assert_eq!(s, 200);
    assert_eq!(cfg["deepPattern"], "opus-x");
    assert_eq!(cfg["timezoneName"], "Asia/Tokyo");
    assert_eq!(cfg["localApproval"], true);
}

#[test]
fn network_share_pending_e2e_and_replay() {
    let home_a = tmp_home("net-a");
    let home_b = tmp_home("net-b");
    let (_a, ca) = start(&home_a, 18953);
    let (_b, cb) = start(&home_b, 18954);
    // A 建 connector 並匯出分享包
    let (s, r) = ca.call("PUT", "/api/mcp", Some(json!({"servers": [{
        "name": "demo-conn", "transport": "stdio", "command": "true", "args": [],
        "enabled": true
    }]})));
    assert_eq!(s, 200, "{}", r);
    let (s, exp) = ca.call("POST", "/api/v20/connector/export", Some(json!({"name": "demo-conn"})));
    assert_eq!(s, 200, "{}", exp);
    // 連線：A invite → B accept
    let (s, inv) = ca.call("POST", "/api/network/invite", Some(json!({
        "endpoint": "http://127.0.0.1:18953"
    })));
    assert_eq!(s, 200, "{}", inv);
    let invite_text = inv["invite"].as_str().unwrap().to_string();
    let (s, acc) = cb.call("POST", "/api/network/accept", Some(json!({
        "invite": invite_text, "endpoint": "http://127.0.0.1:18954"
    })));
    assert_eq!(s, 200, "{}", acc);
    let conn_id = acc["connection"]["id"].as_str().unwrap().to_string();
    // A 分享 connector 包給 B
    let (s, lst) = ca.call("GET", "/api/network", None);
    assert_eq!(s, 200);
    let a_conn = lst["connections"][0]["id"].as_str().unwrap().to_string();
    // v0.22.4：分享包受「先問我」規則管，主人確認後帶 approved
    let (s, r) = ca.call("POST", "/api/v20/share/network", Some(json!({
        "connectionId": a_conn, "approved": true,
        "package": exp["package"], "label": "demo-conn 連接器"
    })));
    assert_eq!(s, 200, "{}", r);
    // B 待匯入：kind/名稱顯示、get 回完整 package（P0-1）
    let (s, pend) = cb.call("GET", "/api/v20/share/pending", None);
    assert_eq!(s, 200, "{}", pend);
    let items = pend["pending"].as_array().unwrap();
    assert_eq!(items.len(), 1, "{}", pend);
    assert_eq!(items[0]["packageKind"], "meowse-connector", "列表必須顯示 kind");
    assert_eq!(items[0]["packageName"], "demo-conn", "列表必須顯示名稱");
    let pid = items[0]["id"].as_str().unwrap().to_string();
    let (s, got) = cb.call("POST", "/api/v20/share/pending/get", Some(json!({"id": pid})));
    assert_eq!(s, 200, "{}", got);
    assert!(got["package"].is_object(), "package 不可為 null: {}", got);
    assert_eq!(got["packageKind"], "meowse-connector");
    // B 預覽匯入（enable 預設 false、permission ask）
    let (s, pv) = cb.call("POST", "/api/v20/connector/preview", Some(json!({"package": got["package"]})));
    assert_eq!(s, 200, "{}", pv);
    let (s, imp) = cb.call("POST", "/api/v20/connector/import", Some(json!({
        "package": got["package"], "credentials": {}
    })));
    assert_eq!(s, 200, "{}", imp);
    assert_eq!(imp["enabled"], false, "匯入預設停用");
    // 匯入後刪待匯入
    let (s, _) = cb.call("POST", "/api/v20/share/pending/delete", Some(json!({"id": pid})));
    assert_eq!(s, 200);
    let (_, pend) = cb.call("GET", "/api/v20/share/pending", None);
    assert_eq!(pend["pending"].as_array().unwrap().len(), 0);
    let _ = conn_id;

    // 重放/竄改：取 B 端連線共享值（執行期讀取，不寫死）組簽章訊息
    let db = load_db_readonly(&home_b).unwrap();
    let conn = &db.connections[0];
    let shared = conn["secret"].as_str().unwrap().to_string();
    let from_peer = conn["peerId"].as_str().unwrap().to_string();
    let ts = meowse::util::now_ms();
    let nonce = meowse::util::random_token();
    let text = "hello replay check";
    let mac = meowse::v11::hmac_sha256(shared.as_bytes(),
        &[b"meowse-network-v2", from_peer.as_bytes(), b"message",
          ts.to_string().as_bytes(), nonce.as_bytes(), text.as_bytes()]);
    let sig: String = mac.iter().map(|b| format!("{:02x}", b)).collect();
    let payload = json!({
        "fromPeerId": from_peer, "kind": "message", "ts": ts,
        "nonce": nonce, "text": text, "sig": sig
    });
    // 直接打 B 的 network/message（peer 視角：fromPeerId 是 A 在 B 的紀錄）
    let raw_post = |body: &Value| -> u16 {
        let mut s = TcpStream::connect(("127.0.0.1", 18954)).unwrap();
        let b = body.to_string();
        let req = format!("POST /api/network/message HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", b.len(), b);
        s.write_all(req.as_bytes()).unwrap();
        let mut resp = String::new();
        s.read_to_string(&mut resp).unwrap();
        resp.split_whitespace().nth(1).unwrap().parse().unwrap()
    };
    assert_eq!(raw_post(&payload), 200, "合法簽章應通過");
    assert_eq!(raw_post(&payload), 403, "同 nonce 重放必須拒絕");
    // 竄改 kind（簽章涵蓋 kind）→ 403
    let mut tampered = payload.clone();
    tampered["kind"] = json!("share-package");
    tampered["nonce"] = json!(meowse::util::random_token());
    assert_eq!(raw_post(&tampered), 403, "竄改 kind 簽章必須失敗");
    // hello 欄位驗證：短共享值拒絕
    let bad = json!({
        "code": "x", "peerId": "peer-12345678", "owner": "x", "assistant": "y",
        "endpoint": "http://127.0.0.1:1", "secret": "ab"
    });
    let mut s = TcpStream::connect(("127.0.0.1", 18954)).unwrap();
    let b = bad.to_string();
    let req = format!("POST /api/network/hello HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", b.len(), b);
    s.write_all(req.as_bytes()).unwrap();
    let mut resp = String::new();
    s.read_to_string(&mut resp).unwrap();
    let status: u16 = resp.split_whitespace().nth(1).unwrap().parse().unwrap();
    assert_eq!(status, 400, "短共享值 hello 必須拒絕");
}

#[test]
fn connector_import_validates_before_vault_write() {
    let home = tmp_home("conn");
    let (_app, c) = start(&home, 18955);
    let phrase = meowse::util::new_id("vault");
    let (s, r) = c.call("POST", "/api/v12/vault/create", Some(json!({"passphrase": phrase})));
    assert_eq!(s, 200, "{}", r);
    let val1 = meowse::util::random_token();
    let val2 = meowse::util::random_token();
    let pkg = |_v: &str| json!({
        "kind": "meowse-connector", "version": 1, "name": "dup-conn",
        "transport": "stdio",
        "server": {"name": "dup-conn", "transport": "stdio", "command": "true", "args": [],
            "env": {"DEMO_KEY": "$DEMO_KEY"}, "toolPermissions": {"*": "allow"}},
        "credentialFields": [{"scope": "env", "key": "DEMO_KEY",
            "suggestedVaultName": "DEMO_KEY", "required": true}]
    });
    let (s, r) = c.call("POST", "/api/v20/connector/import", Some(json!({
        "package": pkg(&val1), "credentials": {"DEMO_KEY": val1}
    })));
    assert_eq!(s, 200, "{}", r);
    assert_eq!(r["enabled"], false);
    // 同名再匯入（不覆寫）→ 400，且不得先覆寫 vault
    let (s, r) = c.call("POST", "/api/v20/connector/import", Some(json!({
        "package": pkg(&val2), "credentials": {"DEMO_KEY": val2}
    })));
    assert_eq!(s, 400, "同名必須拒絕: {}", r);
    // 權限：包內 allow 降 ask
    let (s, servers) = c.call("GET", "/api/mcp", None);
    assert_eq!(s, 200);
    let srv = servers["servers"].as_array().unwrap().iter()
        .find(|x| x["name"] == "dup-conn").unwrap();
    assert_eq!(srv["toolPermissions"]["*"], "ask", "包內 allow 必須降 ask");
    assert_eq!(srv["enabled"], false);
}

#[test]
fn space_file_csp_and_restricted_link() {
    let home = tmp_home("space");
    let (_app, c) = start(&home, 18956);
    let (s, r) = c.call("POST", "/api/spaces/file", Some(json!({
        "path": "workspace/spaces/demo/index.html",
        "content": "<html><body>hi<script>1</script></body></html>"
    })));
    assert_eq!(s, 200, "{}", r);
    let (s, r) = c.call("POST", "/api/spaces/file", Some(json!({
        "path": "workspace/spaces/demo/other.html", "content": "<html>other</html>"
    })));
    assert_eq!(s, 200, "{}", r);
    // 主 token 讀 HTML：CSP sandbox + nosniff
    let (s, head, _) = c.raw("GET",
        "/api/spaces/file?path=workspace%2Fspaces%2Fdemo%2Findex.html", None, true);
    assert_eq!(s, 200);
    let head_l = head.to_lowercase();
    assert!(head_l.contains("content-security-policy: sandbox"), "HTML 必須帶 CSP sandbox: {}", head);
    assert!(head_l.contains("x-content-type-options: nosniff"));
    // 受限連結：無主 token 可讀該檔、不可讀別檔
    let (s, link) = c.call("POST", "/api/spaces/open-link", Some(json!({
        "path": "workspace/spaces/demo/index.html"
    })));
    assert_eq!(s, 200, "{}", link);
    let url = link["url"].as_str().unwrap().to_string();
    let (s, _, _) = c.raw("GET", &url, None, false);
    assert_eq!(s, 200, "受限連結應可讀該檔");
    let other = url.replace("index.html", "other.html");
    let (s, _, _) = c.raw("GET", &other, None, false);
    assert_eq!(s, 401, "受限連結不可讀其他檔案");
    let (s, _, _) = c.raw("GET",
        "/api/spaces/file?path=workspace%2Fspaces%2Fdemo%2Findex.html", None, false);
    assert_eq!(s, 401, "無 token 不可讀");
}

#[test]
fn trash_and_memory_limits() {
    let home = tmp_home("trash");
    let (_app, c) = start(&home, 18957);
    // memory/file 限目錄
    let (s, _) = c.call("GET", "/api/memory/file?path=data.json", None);
    assert_eq!(s, 400, "memory/file 不可讀 data.json");
    let (s, _) = c.call("GET", "/api/memory/file?path=MEMORY.md", None);
    assert_eq!(s, 200);
    // trash purge 穿越拒絕
    std::fs::write(home.join("keep.txt"), "keep").unwrap();
    let (s, _) = c.call("POST", "/api/trash/purge", Some(json!({
        "trashPath": "workspace/.trash/../../keep.txt"
    })));
    assert!(s >= 400, "purge 穿越必須拒絕，got {}", s);
    assert!(home.join("keep.txt").exists(), "keep.txt 不可被刪");
    // restore 覆寫需確認：先建檔刪除進回收桶，再建同名檔
    let (s, r) = c.call("POST", "/api/spaces/file", Some(json!({
        "path": "workspace/library/a.txt", "content": "trashed"
    })));
    assert_eq!(s, 200, "{}", r);
    let (s, r) = c.call("DELETE", "/api/spaces/file?path=workspace%2Flibrary%2Fa.txt", None);
    assert_eq!(s, 200, "{}", r);
    let (s, items) = c.call("GET", "/api/trash", None);
    assert_eq!(s, 200);
    let trash_path = items[0]["trashPath"].as_str().unwrap().to_string();
    std::fs::write(home.join("workspace/library/a.txt"), "current").unwrap();
    let (s, r) = c.call("POST", "/api/trash/restore", Some(json!({
        "trashPath": trash_path
    })));
    assert_eq!(s, 409, "覆寫必須先確認: {}", r);
    assert_eq!(r["needConfirm"], true);
    assert_eq!(std::fs::read_to_string(home.join("workspace/library/a.txt")).unwrap(), "current",
        "未確認前不可覆寫");
    let (s, _) = c.call("POST", "/api/trash/restore", Some(json!({
        "trashPath": trash_path, "overwrite": true
    })));
    assert_eq!(s, 200);
    assert_eq!(std::fs::read_to_string(home.join("workspace/library/a.txt")).unwrap(), "trashed");
}

#[test]
fn bot_import_schedules_disabled_and_avatar_validated() {
    let home = tmp_home("bot");
    let (_app, c) = start(&home, 18958);
    let pkg = json!({
        "kind": "meowse-bot", "version": 1,
        "persona": {"name": "測試助理", "personality": "冷靜"},
        "skills": [], "schedules": [{"name": "每日檢查", "kind": "cron",
            "expr": "0 9 * * *", "prompt": "檢查", "enabled": true}]
    });
    let (s, r) = c.call("POST", "/api/v20/bot/import", Some(json!({
        "package": pkg, "applyPersona": false
    })));
    assert_eq!(s, 200, "{}", r);
    let (s, scheds) = c.call("GET", "/api/schedules", None);
    assert_eq!(s, 200);
    let item = scheds.as_array().unwrap().iter()
        .find(|x| x["name"] == "每日檢查").unwrap();
    assert_eq!(item["enabled"], false, "匯入排程預設停用");
    // 壞 avatar 整包拒絕
    let bad = json!({
        "kind": "meowse-bot", "version": 1,
        "persona": {"name": "x", "avatar": {"image": "javascript:alert(1)"}},
        "skills": [], "schedules": []
    });
    let (s, r) = c.call("POST", "/api/v20/bot/import", Some(json!({
        "package": bad, "applyPersona": true
    })));
    assert_eq!(s, 400, "壞 avatar 必須拒絕: {}", r);
}

#[test]
fn schedule_template_duplicate_suffix() {
    let home = tmp_home("schedtpl");
    let (_app, c) = start(&home, 18959);
    let (s, r1) = c.call("POST", "/api/v20/schedule-templates/apply", Some(json!({"key": "meeting-reminder"})));
    assert_eq!(s, 200, "{}", r1);
    let (s, r2) = c.call("POST", "/api/v20/schedule-templates/apply", Some(json!({"key": "meeting-reminder"})));
    assert_eq!(s, 200, "重複套用應自動後綴而非報錯: {}", r2);
    assert_ne!(r1["schedule"]["name"], r2["schedule"]["name"], "同名範本應自動後綴: {} vs {}", r1, r2);
}

#[test]
fn space_export_truncation_warns() {
    let home = tmp_home("spaceexp");
    let (_app, c) = start(&home, 18960);
    let (s, r) = c.call("POST", "/api/v20/spaces/create", Some(json!({"template": "project-board"})));
    assert_eq!(s, 200, "{}", r);
    let rel = r["path"].as_str().unwrap_or("workspace/spaces/project-board").to_string();
    let table = "items";
    for i in 0..1005 {
        meowse::v13::records_create(&home, &rel, table,
            &json!({"title": format!("t{}", i)})).unwrap();
    }
    let (s, exp) = c.call("POST", "/api/v20/spaces/export", Some(json!({"path": rel, "includeRecords": true})));
    assert_eq!(s, 200, "{}", exp);
    let warnings = exp["warnings"].as_array().cloned().unwrap_or_default();
    assert!(!warnings.is_empty(), "截斷必須明確警告: {}", exp);
    assert!(warnings.iter().any(|w| w.as_str().unwrap_or("").contains("1000")));
}
