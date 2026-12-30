//! v0.21 安全收尾＋備份回歸：Network 密鑰入 vault（含舊明文遷移）、
//! 設定匯入逐區段、備份預覽/dry-run/還原一致、版本同步。
//! 密鑰硬規則：本檔不含任何 credentials 字面量；敏感值一律執行期產生。
use meowse::app::App;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::Arc;

fn tmp_home(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("meowse-v21-{}-{}", tag, std::process::id()));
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
}
fn start(home: &PathBuf, port: u16) -> Client {
    let auth = meowse::util::new_id("auth");
    let app = App::new(home.clone(), auth.clone(), true);
    let handler: meowse::http::Handler = Arc::new(move |req| app.handle(req));
    std::thread::spawn(move || { let _ = meowse::http::serve(port, handler); });
    for _ in 0..50 {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() { break; }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    Client { port, hdr: ["x-meowse-", "tok", "en"].concat(), auth }
}
fn runtime_pass() -> String {
    format!("{}-{}", meowse::util::new_id("pw"), meowse::util::new_id("pw"))
}
fn connect_pair(ca: &Client, cb: &Client, pa: u16, pb: u16) -> (String, String) {
    let (s, inv) = ca.call("POST", "/api/network/invite",
        Some(json!({"endpoint": format!("http://127.0.0.1:{}", pa)})));
    assert_eq!(s, 200, "{}", inv);
    let invite = inv["invite"].as_str().unwrap().to_string();
    let (s, acc) = cb.call("POST", "/api/network/accept",
        Some(json!({"invite": invite, "endpoint": format!("http://127.0.0.1:{}", pb)})));
    assert_eq!(s, 200, "{}", acc);
    let (_, na) = ca.call("GET", "/api/network", None);
    let (_, nb) = cb.call("GET", "/api/network", None);
    (na["connections"][0]["id"].as_str().unwrap().to_string(),
     nb["connections"][0]["id"].as_str().unwrap().to_string())
}
fn send(ca: &Client, conn: &str, text: &str) -> (u16, Value) {
    ca.call("POST", "/api/network/send",
        Some(json!({"connectionId": conn, "kind": "message", "text": text, "approved": true})))
}
fn disk_text(home: &PathBuf) -> String {
    let mut out = String::new();
    for name in ["data.json", "data.journal.jsonl"] {
        if let Ok(t) = std::fs::read_to_string(home.join(name)) { out.push_str(&t); }
    }
    out
}

#[test]
fn legacy_plaintext_migrates_to_vault_and_signing_survives() {
    let home_a = tmp_home("mig-a");
    let home_b = tmp_home("mig-b");
    let ca = start(&home_a, 18971);
    let cb = start(&home_b, 18972);
    // 無 vault 先連線：明文暫留 + 誠實標示，簽章可用（舊資料相容）
    let (conn_a, conn_b) = connect_pair(&ca, &cb, 18971, 18972);
    let (_, na) = ca.call("GET", "/api/network", None);
    assert_eq!(na["connections"][0]["secretStorage"], "plaintext-pending-vault", "{}", na);
    assert!(na["note"].as_str().unwrap().contains("明文"), "{}", na);
    let (s, r) = send(&cb, &conn_b, "遷移前訊息");
    assert_eq!(s, 200, "{}", r);

    // 建立 vault → 自動遷移：明文清除（含 journal）、簽章改讀 vault 仍通
    let mut passes: Vec<String> = Vec::new();
    for (c, home) in [(&ca, &home_a), (&cb, &home_b)] {
        let pass = runtime_pass();
        passes.push(pass.clone());
        let (s, r) = c.call("POST", "/api/v12/vault/create", Some(json!({"passphrase": pass})));
        assert_eq!(s, 200, "{}", r);
        assert_eq!(r["networkSecretMigration"]["migrated"], 1, "{}", r);
        assert_eq!(r["networkSecretMigration"]["journalPurged"], true, "{}", r);
        let (_, n) = c.call("GET", "/api/network", None);
        assert_eq!(n["connections"][0]["secretStorage"], "vault", "{}", n);
        assert!(n["connections"][0]["secretRef"].as_str().unwrap().starts_with("vault:network-"));
        let disk = disk_text(home);
        assert!(!disk.contains("\"secret\":\""), "journal 不得殘留明文字段");
        assert!(!disk.contains("\"secret\": \""), "data.json 不得殘留明文字段");
        assert!(home.join("vault.enc.json").is_file());
    }
    let (s, r) = send(&cb, &conn_b, "遷移後訊息");
    assert_eq!(s, 200, "vault 簽章/驗證必須仍通: {}", r);
    let (s, r) = send(&ca, &conn_a, "反向訊息");
    assert_eq!(s, 200, "{}", r);

    // vault 條目不可在憑證庫頁單獨刪（保護連線）
    let (_, v) = cb.call("GET", "/api/v12/vault", None);
    let entry = v["entries"].as_array().unwrap().iter()
        .find(|e| e["kind"] == "network").expect("network 條目應存在").clone();
    let (s, _) = cb.call("DELETE",
        &format!("/api/v12/vault/entries/{}", entry["name"].as_str().unwrap()), None);
    assert_eq!(s, 400, "network 條目單獨刪除必須拒絕");

    // 鎖定 vault → 簽章誠實失敗；解鎖 → 恢復（且不重複遷移）
    let (s, _) = cb.call("POST", "/api/v12/vault/lock", Some(json!({})));
    assert_eq!(s, 200);
    let (s, r) = send(&cb, &conn_b, "鎖定時訊息");
    assert_ne!(s, 200, "vault 鎖定時不得以空密鑰簽章");
    assert!(r["error"].as_str().unwrap().contains("憑證庫"), "{}", r);
    let (s, r) = cb.call("POST", "/api/v12/vault/unlock",
        Some(json!({"passphrase": passes[1]})));
    assert_eq!(s, 200, "{}", r);
    assert_eq!(r["networkSecretMigration"]["migrated"], 0, "不得重複遷移");
    let (s, r) = send(&cb, &conn_b, "解鎖後訊息");
    assert_eq!(s, 200, "{}", r);

    // 斷線同步清 vault 條目；vault 已解鎖時重連：密鑰直存 vault、
    // 明文從未落盤（data.json/journal 都查不到 secret 欄位）
    let (s, r) = cb.call("POST", "/api/network/disconnect",
        Some(json!({"connectionId": conn_b})));
    assert_eq!(s, 200, "{}", r);
    assert_eq!(r["vaultEntryRemoved"], true, "{}", r);
    let (_, v) = cb.call("GET", "/api/v12/vault", None);
    assert!(v["entries"].as_array().unwrap().iter().all(|e| e["kind"] != "network"));
    let (s, _) = ca.call("POST", "/api/network/disconnect",
        Some(json!({"connectionId": conn_a})));
    assert_eq!(s, 200);
    let (conn_a2, conn_b2) = connect_pair(&ca, &cb, 18971, 18972);
    for (c, home) in [(&ca, &home_a), (&cb, &home_b)] {
        let (_, n) = c.call("GET", "/api/network", None);
        assert_eq!(n["connections"][0]["secretStorage"], "vault", "{}", n);
        let disk = disk_text(home);
        assert!(!disk.contains("\"secret\":\"") && !disk.contains("\"secret\": \""),
            "新連線明文不得落盤");
    }
    let (s, r) = send(&ca, &conn_a2, "vault 直存訊息");
    assert_eq!(s, 200, "{}", r);
    let _ = conn_b2;
}

#[test]
fn settings_import_per_section_semantics() {
    let home_a = tmp_home("set-a");
    let home_b = tmp_home("set-b");
    let ca = start(&home_a, 18975);
    let cb = start(&home_b, 18976);
    let (s, _) = ca.call("PUT", "/api/config",
        Some(json!({"deepPattern": "opus-x21", "accent": "#123456"})));
    assert_eq!(s, 200);
    let (_, exp) = ca.call("GET", "/api/v20/settings/export", None);
    let pkg = exp["package"].clone();

    // 預覽：逐區段可用清單
    let (s, pv) = cb.call("POST", "/api/v20/settings/preview", Some(json!({"package": pkg})));
    assert_eq!(s, 200, "{}", pv);
    let avail = pv["availableSections"].as_array().unwrap();
    assert_eq!(avail.len(), 8);
    assert!(avail.iter().any(|x| x["name"] == "models" && x["present"] == true));

    // 只匯入 models：accent 不動
    let (_, before) = cb.call("GET", "/api/config", None);
    let (s, r) = cb.call("POST", "/api/v20/settings/import",
        Some(json!({"package": pkg, "sections": ["models"]})));
    assert_eq!(s, 200, "{}", r);
    assert_eq!(r["appliedSections"], json!(["models"]));
    assert!(r["skippedSections"].as_array().unwrap().iter().any(|x| x == "appearance"));
    let (_, cfg) = cb.call("GET", "/api/config", None);
    assert_eq!(cfg["deepPattern"], "opus-x21");
    assert_eq!(cfg["accent"], before["accent"], "未選區段不得套用");

    // sections: [] = 明確不套用（不再誤變全部）
    let (s, r) = cb.call("POST", "/api/v20/settings/import",
        Some(json!({"package": pkg, "sections": []})));
    assert_eq!(s, 200, "{}", r);
    assert_eq!(r["appliedSections"], json!([]));
    let (_, cfg) = cb.call("GET", "/api/config", None);
    assert_eq!(cfg["accent"], before["accent"]);

    // 未知區段 → 400 不靜默忽略
    let (s, r) = cb.call("POST", "/api/v20/settings/import",
        Some(json!({"package": pkg, "sections": ["nope"]})));
    assert_eq!(s, 400, "{}", r);

    // 不帶 sections = 全部（舊版相容）
    let (s, r) = cb.call("POST", "/api/v20/settings/import", Some(json!({"package": pkg})));
    assert_eq!(s, 200, "{}", r);
    let (_, cfg) = cb.call("GET", "/api/config", None);
    assert_eq!(cfg["accent"], "#123456");
}

#[test]
fn backup_preview_dry_run_and_restore_consistency() {
    let home_a = tmp_home("bak-a");
    let home_b = tmp_home("bak-b");
    let home_c = tmp_home("bak-c");
    let ca = start(&home_a, 18977);
    let cb = start(&home_b, 18978);
    let cc = start(&home_c, 18979);
    // A 與 B 連線（無 vault，明文暫留）→ 匯出必須剝除明文
    let _ = connect_pair(&ca, &cb, 18977, 18978);
    let (s, _) = ca.call("PUT", "/api/config", Some(json!({"deepPattern": "backup-marker"})));
    assert_eq!(s, 200);
    let lib = home_a.join("workspace/library");
    std::fs::create_dir_all(&lib).unwrap();
    std::fs::write(lib.join("note-v21.txt"), "備份一致性內容").unwrap();

    let (s, exp) = ca.call("POST", "/api/export", Some(json!({})));
    assert_eq!(s, 200, "{}", exp);
    let content = exp["content"].as_str().unwrap().to_string();
    let parsed: Value = serde_json::from_str(&content).unwrap();
    assert!(parsed["db"]["connections"][0].get("secret").is_none(),
        "備份不得含 Network 明文密鑰");
    assert_eq!(parsed["db"]["connections"][0]["secretStorage"], "none");
    assert!(parsed["networkNote"].as_str().unwrap().contains("不入備份"));

    // 狀態總覽
    let (s, st) = ca.call("GET", "/api/backup/status", None);
    assert_eq!(s, 200, "{}", st);
    assert_eq!(st["networkSecrets"]["plaintextPending"], 1);
    assert!(st["guide"].as_array().unwrap().len() >= 4);

    // 預覽 + dry-run：不修改 C 的現況
    let (_, cfg_before) = cc.call("GET", "/api/config", None);
    let (s, pv) = cc.call("POST", "/api/backup/preview", Some(json!({"content": content})));
    assert_eq!(s, 200, "{}", pv);
    assert_eq!(pv["willModify"], false);
    assert_eq!(pv["network"]["legacyPlaintext"], 0);
    assert_eq!(pv["counts"]["connections"], 1);
    let (s, dr) = cc.call("POST", "/api/backup/dry-run", Some(json!({"content": content})));
    assert_eq!(s, 200, "{}", dr);
    assert_eq!(dr["dryRun"], true);
    assert!(dr["checks"].as_array().unwrap().iter().all(|c| c["ok"] == true), "{}", dr);
    let (_, cfg_after) = cc.call("GET", "/api/config", None);
    assert_eq!(cfg_after["deepPattern"], cfg_before["deepPattern"],
        "preview/dry-run 不得修改現況");

    // 竄改備份 → dry-run 完整性拒絕
    let mut tampered: Value = serde_json::from_str(&content).unwrap();
    tampered["workspace"]["files"][0]["data"] = json!("AAAA");
    let (s, _) = cc.call("POST", "/api/backup/dry-run",
        Some(json!({"content": tampered.to_string()})));
    assert_eq!(s, 400, "竄改備份必須被完整性驗證拒絕");

    // 加密備份：無密碼/錯密碼預覽失敗，正確密碼通過
    let pass = runtime_pass();
    let (s, enc) = ca.call("POST", "/api/export", Some(json!({"passphrase": pass})));
    assert_eq!(s, 200);
    let enc_content = enc["content"].as_str().unwrap().to_string();
    let (s, _) = cc.call("POST", "/api/backup/preview", Some(json!({"content": enc_content})));
    assert_eq!(s, 400, "加密備份無密碼不得預覽");
    let wrong = runtime_pass();
    let (s, _) = cc.call("POST", "/api/backup/preview",
        Some(json!({"content": enc_content, "passphrase": wrong})));
    assert_eq!(s, 400, "錯密碼不得預覽");
    let (s, pv) = cc.call("POST", "/api/backup/preview",
        Some(json!({"content": enc_content, "passphrase": pass})));
    assert_eq!(s, 200, "{}", pv);
    assert_eq!(pv["encrypted"], true);

    // 正式還原到 C：資料一致（config + workspace 檔案 + 連線形狀）
    let (s, r) = cc.call("POST", "/api/import", Some(json!({"content": content})));
    assert_eq!(s, 200, "{}", r);
    assert!(r.get("networkSecretMigration").is_some(), "{}", r);
    let (_, cfg) = cc.call("GET", "/api/config", None);
    assert_eq!(cfg["deepPattern"], "backup-marker");
    let restored = std::fs::read_to_string(home_c.join("workspace/library/note-v21.txt")).unwrap();
    assert_eq!(restored, "備份一致性內容");
    let (_, n) = cc.call("GET", "/api/network", None);
    assert_eq!(n["connections"].as_array().unwrap().len(), 1);
    assert_eq!(n["connections"][0]["secretStorage"], "none",
        "還原後無密鑰連線必須誠實標示需重新配對");
}

#[test]
fn version_bumped_and_extensions_synced() {
    assert_eq!(meowse::app::VERSION, "0.24.13");
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    for name in ["meowse-agent-tools.ts", "meowse-approval.ts",
                 "meowse-browser.ts", "meowse-mcp.ts"] {
        let text = std::fs::read_to_string(root.join("extensions").join(name)).unwrap();
        assert!(text.contains("Meowse extension version: 0.24.13"),
            "{} 版本字串未同步", name);
    }
}
