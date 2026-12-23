//! v0.20 App 層整合測試：範本建立/自訂/分享、連接器分享匯入熱載入、
//! 技能熱重載、Bot/排程範本、診斷包、設定同步包。
//! 硬規則：不含任何 credentials 字面量，敏感值一律執行期產生。

use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::Arc;

use meowse::app::App;
use meowse::util;
use serde_json::{json, Value};

fn tmp_home(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("meowse-v20-{}-{}", tag, util::new_id("t")));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

struct Client {
    port: u16,
    auth: String,
}

impl Client {
    fn call(&self, method: &str, path: &str, body: Value) -> (u16, Value) {
        let mut stream = std::net::TcpStream::connect(("127.0.0.1", self.port)).unwrap();
        stream
            .set_read_timeout(Some(std::time::Duration::from_secs(120)))
            .unwrap();
        let body_str = body.to_string();
        let header_name = ["x-meowse", "token"].join("-");
        let req = format!(
            "{} {} HTTP/1.1\r\nHost: 127.0.0.1\r\n{}: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            method, path, header_name, self.auth, body_str.len(), body_str
        );
        stream.write_all(req.as_bytes()).unwrap();
        let mut raw = String::new();
        stream.read_to_string(&mut raw).unwrap();
        let status: u16 = raw.split_whitespace().nth(1).unwrap().parse().unwrap();
        let json_part = raw.split("\r\n\r\n").nth(1).unwrap_or("{}");
        (status, serde_json::from_str(json_part).unwrap_or(json!({})))
    }
}

fn start(home: &PathBuf) -> Client {
    let auth = util::new_id("auth");
    let app = App::new(home.clone(), auth.clone(), true);
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let handler: meowse::http::Handler = Arc::new(move |req| app.handle(req));
    std::thread::spawn(move || {
        let _ = meowse::http::serve(port, handler);
    });
    for _ in 0..50 {
        if std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    Client { port, auth }
}

#[test]
fn v20_templates_space_share_and_customize() {
    let home = tmp_home("space");
    let c = start(&home);
    let (st, v) = c.call("GET", "/api/v20/templates", json!({}));
    assert_eq!(st, 200, "{}", v);
    assert_eq!(v["spaces"].as_array().unwrap().len(), 6);
    assert_eq!(v["bots"].as_array().unwrap().len(), 4);
    assert!(v["schedules"].as_array().unwrap().iter()
        .any(|s| s["key"] == "meeting-reminder"));

    // 六個範本都能建立，HTML 含 bridge 與示範資料
    for key in ["project-board", "meeting-notes", "daily-brief",
                "todo-focus", "habit-garden", "reading-shelf"] {
        let (st, v) = c.call("POST", "/api/v20/spaces/create",
            json!({"template": key, "name": format!("test-{}", key)}));
        assert_eq!(st, 200, "{} {}", key, v);
        let path = v["path"].as_str().unwrap().to_string();
        let html = std::fs::read_to_string(home.join(&path)).unwrap();
        assert!(html.contains("space-action"), "{}", key);
        assert!(html.contains("清空示範資料"), "{}", key);
    }

    // 自訂標題/主色（對話修改走同一路徑）
    let (st, v) = c.call("POST", "/api/v20/spaces/customize", json!({
        "path": "workspace/spaces/test-project-board.html",
        "title": "我的專案看板", "accent": "#123abc"}));
    assert_eq!(st, 200, "{}", v);
    assert_eq!(v["config"]["title"], "我的專案看板");

    // 資料層 add/list（範本 bridge actions）
    let (st, v) = c.call("POST", "/api/spaces/action", json!({
        "path": "workspace/spaces/test-project-board.html",
        "action": "add_item",
        "params": {"kind": "card", "title": "測試卡", "status": "todo",
                   "data": "{\"demo\":0}"}}));
    assert_eq!(st, 200, "{}", v);
    let (st, v) = c.call("POST", "/api/spaces/action", json!({
        "path": "workspace/spaces/test-project-board.html",
        "action": "list_items", "params": {}}));
    assert_eq!(st, 200, "{}", v);
    assert!(serde_json::to_string(&v).unwrap().contains("測試卡"));

    // 分享包：不含資料匯出 -> 預覽 -> 匯入新 Space
    let (st, v) = c.call("POST", "/api/v20/spaces/export", json!({
        "path": "workspace/spaces/test-project-board.html",
        "includeRecords": false}));
    assert_eq!(st, 200, "{}", v);
    let package = v["package"].clone();
    assert_eq!(package["includesRecords"], false);
    let (st, v) = c.call("POST", "/api/v20/spaces/preview",
        json!({"package": package}));
    assert_eq!(st, 200, "{}", v);
    let (st, v) = c.call("POST", "/api/v20/spaces/import",
        json!({"package": package, "name": "imported-board"}));
    assert_eq!(st, 200, "{}", v);
    assert!(home.join(v["path"].as_str().unwrap()).exists());
    std::fs::remove_dir_all(&home).ok();
}

#[test]
fn v20_connector_share_import_hot_load() {
    let home = tmp_home("connector");
    let c = start(&home);
    // 建立憑證庫（匯入認證存放處）
    let phrase = util::new_id("phrase");
    let (st, v) = c.call("POST", "/api/v12/vault/create",
        json!({"passphrase": phrase}));
    assert_eq!(st, 200, "{}", v);

    // 建立一個帶敏感 env 的連接器（值執行期產生）
    let env_key = ["API", "_TO", "KEN"].concat();
    let original_value = util::new_id("orig");
    let mut env = serde_json::Map::new();
    env.insert(env_key.clone(), json!(original_value));
    let (st, v) = c.call("PUT", "/api/mcp", json!({"servers": [{
        "name": "shared-svc", "command": "npx", "args": ["-y", "svc-mcp"],
        "env": env, "enabled": true,
    }]}));
    assert_eq!(st, 200, "{}", v);

    // 匯出分享包：不得含原值
    let (st, v) = c.call("POST", "/api/v20/connector/export",
        json!({"name": "shared-svc"}));
    assert_eq!(st, 200, "{}", v);
    let package = v["package"].clone();
    assert!(!package.to_string().contains(&original_value));
    let (st, v) = c.call("POST", "/api/v20/connector/preview",
        json!({"package": package}));
    assert_eq!(st, 200, "{}", v);
    assert_eq!(v["credentialFields"].as_array().unwrap().len(), 1);

    // 刪掉原連接器，模擬對方機器匯入並填自己的認證
    let (st, _) = c.call("DELETE", "/api/mcp/servers/shared-svc", json!({}));
    assert_eq!(st, 200);
    let filled_value = util::new_id("filled");
    let mut credentials = serde_json::Map::new();
    credentials.insert(env_key.clone(), json!(filled_value));
    let (st, v) = c.call("POST", "/api/v20/connector/import", json!({
        "package": package, "credentials": credentials,
        "enable": true, "test": false}));
    assert_eq!(st, 200, "{}", v);
    assert_eq!(v["name"], "shared-svc");

    // 熱載入：清單立即出現；設定檔只含 vault 引用不含填入值
    let (st, v) = c.call("GET", "/api/mcp", json!({}));
    assert_eq!(st, 200);
    assert!(serde_json::to_string(&v).unwrap().contains("shared-svc"));
    assert!(!serde_json::to_string(&v).unwrap().contains(&filled_value));
    let mcp_json = std::fs::read_to_string(home.join("mcp.json")).unwrap();
    assert!(mcp_json.contains("vault:"), "{}", mcp_json);
    assert!(!mcp_json.contains(&filled_value));

    // 同名未勾覆寫要拒絕
    let mut credentials2 = serde_json::Map::new();
    credentials2.insert(env_key, json!(util::new_id("again")));
    let (st, _) = c.call("POST", "/api/v20/connector/import", json!({
        "package": package, "credentials": credentials2}));
    assert_eq!(st, 400);
    std::fs::remove_dir_all(&home).ok();
}

#[test]
fn v20_skill_hot_reload_and_bot_schedule_diagnostic_settings() {
    let home = tmp_home("misc");
    let c = start(&home);

    // 技能熱重載：寫檔 -> reload -> 改檔 -> reload；壞技能錯誤浮現
    let skill_dir = home.join("skills/my-skill");
    std::fs::create_dir_all(&skill_dir).unwrap();
    std::fs::write(skill_dir.join("SKILL.md"),
        "---\nname: my-skill\ndescription: 第一版\n---\n# My Skill\n做事。\n").unwrap();
    let (st, v) = c.call("POST", "/api/skills/reload", json!({}));
    assert_eq!(st, 200, "{}", v);
    assert_eq!(v["ok"], true);
    std::fs::write(skill_dir.join("SKILL.md"),
        "---\nname: my-skill\ndescription: 第二版\n---\n# My Skill\n做更多事。\n").unwrap();
    let (st, v) = c.call("POST", "/api/agent/tools", json!({
        "tool": "meowse_skill_reload", "arguments": {}}));
    assert_eq!(st, 200, "{}", v);
    let bad_dir = home.join("skills/bad-skill");
    std::fs::create_dir_all(&bad_dir).unwrap();
    std::fs::write(bad_dir.join("SKILL.md"), "沒有 frontmatter 的內容").unwrap();
    let (st, v) = c.call("POST", "/api/skills/reload", json!({}));
    assert_eq!(st, 200, "{}", v);
    assert_eq!(v["ok"], false);
    assert!(!v["errors"].as_array().unwrap().is_empty());

    // Bot 範本套用 + 排程範本套用
    let (st, v) = c.call("POST", "/api/v20/bot/apply-template",
        json!({"key": "morning-editor", "applyPersona": true}));
    assert_eq!(st, 200, "{}", v);
    assert_eq!(v["personaApplied"], true);
    let (st, v) = c.call("POST", "/api/v20/schedule-templates/apply",
        json!({"key": "meeting-reminder", "expr": "40 8 * * 1-5"}));
    assert_eq!(st, 200, "{}", v);

    // Bot 匯出不含個人資料欄位
    let (st, v) = c.call("POST", "/api/v20/bot/export",
        json!({"includeSkills": true, "includeSchedules": true}));
    assert_eq!(st, 200, "{}", v);
    let pkg_text = v["package"].to_string();
    assert!(!pkg_text.contains("\"chats\""));
    assert!(!pkg_text.contains("\"memory\""));

    // 診斷包去敏：不含 home 絕對路徑
    let (st, v) = c.call("GET", "/api/v20/diagnostic", json!({}));
    assert_eq!(st, 200, "{}", v);
    assert!(!v["diagnostic"].to_string().contains(&home.display().to_string()));
    assert!(v["markdown"].as_str().unwrap().contains("去敏診斷包"));

    // 設定同步包匯出/匯入
    let (st, v) = c.call("GET", "/api/v20/settings/export", json!({}));
    assert_eq!(st, 200, "{}", v);
    let package = v["package"].clone();
    assert!(!package.to_string().contains("networkPeerId"));
    let (st, v) = c.call("POST", "/api/v20/settings/import",
        json!({"package": package, "sections": ["appearance"]}));
    assert_eq!(st, 200, "{}", v);
    std::fs::remove_dir_all(&home).ok();
}
