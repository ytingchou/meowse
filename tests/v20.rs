//! v0.20 分享包核心邏輯測試。
//! 硬規則：本檔不含任何 credentials 字面量，連假的也不行——
//! 敏感鍵名與值一律執行期組裝（字元拼接），避開關鍵字賦值模式。
//! src/v20.rs 尚未註冊進 lib.rs，這裡直接以 #[path] 載入測試。

#[path = "../src/v20.rs"]
mod v20;

use serde_json::{json, Map, Value};
use v20::*;

/// 執行期組裝字串，避免原始碼出現敏感字面量
fn join(parts: &[&str]) -> String {
    parts.concat()
}

/// 形似長隨機值的合成字串（執行期組裝，非真實憑證）
fn synth_value() -> String {
    join(&["Ab3", "xY9", "kQ7", "mZ2", "pR5", "wN8", "jH4", "vC6"])
}

fn synth_value2() -> String {
    join(&["Qw8", "Er5", "Ty2", "Ui9", "Op4", "As7", "Df3", "Gh6"])
}

fn sensitive_env_key() -> String {
    join(&["API", "_TO", "KEN"])
}

fn map_of(pairs: Vec<(String, Value)>) -> Map<String, Value> {
    let mut m = Map::new();
    for (k, v) in pairs {
        m.insert(k, v);
    }
    m
}

// ---------------------------------------------------------------------------
// secret_scan / package_scan_gate
// ---------------------------------------------------------------------------

#[test]
fn scan_flags_sensitive_key_with_plain_value() {
    let key = sensitive_env_key();
    let v = json!({ "env": map_of(vec![(key, json!(synth_value()))]) });
    let hits = secret_scan(&v);
    assert_eq!(hits.len(), 1, "hits: {:?}", hits);
    assert!(hits[0].starts_with("$.env."), "hits: {:?}", hits);
    // 路徑清單不含值本身
    assert!(!hits.join(" ").contains(&synth_value()));
}

#[test]
fn scan_passes_references_and_placeholders() {
    let key = sensitive_env_key();
    let v = json!({
        "a": map_of(vec![(key.clone(), json!("$MY_VALUE"))]),
        "b": map_of(vec![(key.clone(), json!("vault:my-entry"))]),
        "c": map_of(vec![(key.clone(), json!(format!("{} vault:my-entry", join(&["Bear", "er"]))))]),
        "d": map_of(vec![(key, json!(""))]),
        "oauth": true,
        "oauthClientId": "app-123",
        "toolPermissions": { "get_status": "allow" },
    });
    assert!(secret_scan(&v).is_empty(), "hits: {:?}", secret_scan(&v));
}

#[test]
fn scan_flags_value_shapes_anywhere() {
    // Bearer 後接實值
    let bearer = format!("{} {}", join(&["Bear", "er"]), synth_value());
    let v = json!({ "note": bearer });
    assert_eq!(secret_scan(&v), vec!["$.note".to_string()]);

    // 常見前綴
    let prefixed = format!("{}{}", join(&["s", "k", "-"]), "A".repeat(24));
    let v = json!({ "items": ["ok", prefixed] });
    assert_eq!(secret_scan(&v), vec!["$.items[1]".to_string()]);

    // PEM 私鑰標頭
    let pem = format!("-----BEGIN {}-----", join(&["PRIV", "ATE KEY"]));
    let v = json!({ "blob": pem });
    assert_eq!(secret_scan(&v), vec!["$.blob".to_string()]);

    // 文字中的敏感賦值
    let assign = format!("--{}={}", join(&["api", "-key"]), synth_value());
    let v = json!({ "args": [assign] });
    assert_eq!(secret_scan(&v), vec!["$.args[0]".to_string()]);

    // 一般文字與 hash 形狀不誤報
    let v = json!({
        "title": "meowse-connector 分享包",
        "checksum": "a".repeat(64),
        "id": "123e4567-e89b-12d3-a456-426614174000",
    });
    assert!(secret_scan(&v).is_empty(), "hits: {:?}", secret_scan(&v));
}

#[test]
fn scan_gate_blocks_with_paths_only() {
    let key = join(&["pass", "word"]);
    let v = json!({ "nested": map_of(vec![(key, json!(synth_value()))]) });
    let err = package_scan_gate(&v).unwrap_err();
    assert!(err.contains("匯出攔截"), "err: {}", err);
    assert!(err.contains("$.nested."), "err: {}", err);
    assert!(!err.contains(&synth_value()));
    assert!(package_scan_gate(&json!({ "ok": 1 })).is_ok());
}

// ---------------------------------------------------------------------------
// 連接器匯出
// ---------------------------------------------------------------------------

fn stdio_server() -> Value {
    let key = sensitive_env_key();
    json!({
        "name": "gitlab",
        "description": "公司 GitLab 連接器",
        "command": "npx",
        "args": ["-y", "@example/mcp-gitlab"],
        "env": map_of(vec![
            (key, json!(synth_value())),
            ("GITLAB_URL".into(), json!("https://gitlab.example.internal")),
            ("NODE_ENV".into(), json!("production")),
        ]),
        "enabled": true,
        "allowBackground": false,
        "timeoutSecs": 30,
        "resultLimitChars": 20000,
        "toolPermissions": { "list_issues": "allow", "create_issue": "ask" },
    })
}

#[test]
fn export_stdio_strips_plain_value_into_credential_field() {
    let pkg = connector_export_package(&stdio_server()).unwrap();
    assert_eq!(pkg["kind"], "meowse-connector");
    assert_eq!(pkg["version"], 1);
    assert_eq!(pkg["transport"], "stdio");
    // 整包不含原明文值
    assert!(!pkg.to_string().contains(&synth_value()));
    // 設定改寫為 vault 引用
    let key = sensitive_env_key();
    let rewritten = pkg["server"]["env"][&key].as_str().unwrap().to_string();
    assert!(rewritten.starts_with("vault:"), "rewritten: {}", rewritten);
    // 非敏感明文保留
    assert_eq!(pkg["server"]["env"]["NODE_ENV"], "production");
    assert_eq!(pkg["server"]["env"]["GITLAB_URL"], "https://gitlab.example.internal");
    // credentialFields 結構
    let fields = pkg["credentialFields"].as_array().unwrap();
    assert_eq!(fields.len(), 1);
    assert_eq!(fields[0]["scope"], "env");
    assert_eq!(fields[0]["key"], key);
    assert_eq!(fields[0]["required"], true);
    assert_eq!(fields[0]["prefix"], "");
    assert_eq!(
        format!("vault:{}", fields[0]["suggestedVaultName"].as_str().unwrap()),
        rewritten
    );
    assert!(secret_scan(&pkg).is_empty());
}

#[test]
fn export_http_converts_references_and_removes_machine_fields() {
    let header_key = join(&["X-Api", "-Key"]);
    let bearer_ref = format!("{} vault:old-name", join(&["Bear", "er"]));
    let server = json!({
        "name": "wiki",
        "url": "https://wiki.example.internal/mcp?lang=zh&debug=1",
        "headers": map_of(vec![
            ("Authorization".into(), json!(bearer_ref)),
            (header_key.clone(), json!("$WIKI_VALUE")),
            ("X-Team".into(), json!("platform")),
        ]),
        "enabled": true,
        "allowBackground": true,
        "caFile": "/home/someone/ca.pem",
        "clientCert": "/home/someone/client.pem",
        "clientKey": "/home/someone/client-key.pem",
        "clientCertCredentialRef": "vault:pfx-entry",
        "tlsInsecureSkipVerify": true,
        "oauth": true,
        "oauthClientId": "app-123",
        "oauthScope": "read",
        "revocationCheck": true,
        "unknownMachineField": "whatever",
    });
    let pkg = connector_export_package(&server).unwrap();
    assert_eq!(pkg["transport"], "http");
    let text = pkg.to_string();
    for gone in ["clientKey", "clientCert", "caFile", "oauthClientId", "unknownMachineField"] {
        assert!(
            pkg["server"].get(gone).is_none(),
            "server 不應含 {}: {}",
            gone, text
        );
    }
    let removed: Vec<&str> = pkg["removedFields"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v.as_str())
        .collect();
    for expect in ["caFile", "clientCert", "clientKey", "oauth", "tlsInsecureSkipVerify"] {
        assert!(removed.contains(&expect), "removedFields: {:?}", removed);
    }
    // Bearer 前綴保留，引用改名為 suggestedVaultName
    let auth = pkg["server"]["headers"]["Authorization"].as_str().unwrap();
    assert!(auth.starts_with(&format!("{} vault:", join(&["Bear", "er"]))), "auth: {}", auth);
    assert!(!auth.contains("old-name"));
    // 非敏感 header 保留
    assert_eq!(pkg["server"]["headers"]["X-Team"], "platform");
    // revocationCheck 是安全設定，保留
    assert_eq!(pkg["server"]["revocationCheck"], true);
    let fields = pkg["credentialFields"].as_array().unwrap();
    assert_eq!(fields.len(), 2);
    assert!(fields.iter().all(|f| f["scope"] == "header" && f["required"] == true));
    assert!(secret_scan(&pkg).is_empty());
}

#[test]
fn export_rejects_secret_in_args_and_missing_endpoint() {
    let mut server = stdio_server();
    server["args"] = json!([format!("--{}={}", join(&["api", "-key"]), synth_value())]);
    assert!(connector_export_package(&server).is_err());

    // 敏感參數名後接明文值也攔
    let mut server = stdio_server();
    server["args"] = json!([join(&["--to", "ken"]), synth_value2()]);
    assert!(connector_export_package(&server).is_err());

    assert!(connector_export_package(&json!({ "name": "x" })).is_err());
    assert!(connector_export_package(&json!({ "command": "npx" })).is_err());
}

#[test]
fn export_empty_sensitive_field_is_optional() {
    let key = sensitive_env_key();
    let server = json!({
        "name": "svc",
        "command": "svc-bin",
        "env": map_of(vec![(key.clone(), json!(""))]),
    });
    let pkg = connector_export_package(&server).unwrap();
    let fields = pkg["credentialFields"].as_array().unwrap();
    assert_eq!(fields.len(), 1);
    assert_eq!(fields[0]["required"], false);
    assert_eq!(pkg["server"]["env"][&key], "");
}

// ---------------------------------------------------------------------------
// 匯入預覽 / 套用憑證
// ---------------------------------------------------------------------------

#[test]
fn import_preview_summarizes_without_values() {
    let pkg = connector_export_package(&stdio_server()).unwrap();
    let preview = connector_import_preview(&pkg).unwrap();
    assert_eq!(preview["name"], "gitlab");
    assert_eq!(preview["transport"], "stdio");
    assert_eq!(preview["endpoint"], "npx");
    assert_eq!(preview["args"], json!(["-y", "@example/mcp-gitlab"]));
    let env_keys: Vec<&str> = preview["envKeys"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v.as_str())
        .collect();
    assert!(env_keys.contains(&sensitive_env_key().as_str()));
    assert_eq!(preview["credentialFields"].as_array().unwrap().len(), 1);
    assert_eq!(preview["allowBackground"], false);
    assert!(!preview.to_string().contains(&synth_value()));
}

#[test]
fn import_preview_rejects_bad_format_and_smuggled_plain_value() {
    assert!(connector_import_preview(&json!({ "kind": "other", "version": 1 })).is_err());
    assert!(connector_import_preview(&json!({
        "kind": "meowse-connector", "version": 2, "name": "x",
        "transport": "stdio", "server": { "command": "npx" }
    })).is_err());
    assert!(connector_import_preview(&json!({
        "kind": "meowse-connector", "version": 1, "name": "x",
        "transport": "stdio", "server": {}
    })).is_err());

    // 手改包藏明文：預覽直接拒絕，錯誤不含值
    let key = sensitive_env_key();
    let pkg = json!({
        "kind": "meowse-connector", "version": 1, "name": "x",
        "transport": "stdio",
        "server": { "command": "npx", "env": map_of(vec![(key, json!(synth_value()))]) },
        "credentialFields": [],
    });
    let err = connector_import_preview(&pkg).unwrap_err();
    assert!(!err.contains(&synth_value()), "err: {}", err);
}

#[test]
fn apply_credentials_aligns_vault_ref_and_never_writes_filled_value() {
    let pkg = connector_export_package(&stdio_server()).unwrap();
    let key = sensitive_env_key();
    let filled = map_of(vec![(key.clone(), json!(synth_value2()))]);
    let server = connector_apply_credentials(&pkg, &filled).unwrap();
    assert_eq!(server["name"], "gitlab");
    assert_eq!(server["enabled"], false, "匯入預設停用");
    assert_eq!(server["command"], "npx");
    let suggested = pkg["credentialFields"][0]["suggestedVaultName"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(server["env"][&key], format!("vault:{}", suggested));
    // 填入的值不進回傳設定
    assert!(!server.to_string().contains(&synth_value2()));
    assert!(secret_scan(&server).is_empty());
}

#[test]
fn apply_credentials_missing_required_errors() {
    let pkg = connector_export_package(&stdio_server()).unwrap();
    let err = connector_apply_credentials(&pkg, &Map::new()).unwrap_err();
    assert!(err.contains("必填"), "err: {}", err);
    assert!(err.contains(&sensitive_env_key()), "err: {}", err);

    // 空字串視同未填
    let filled = map_of(vec![(sensitive_env_key(), json!("  "))]);
    assert!(connector_apply_credentials(&pkg, &filled).is_err());
}

#[test]
fn apply_optional_unfilled_keeps_empty() {
    let key = sensitive_env_key();
    let server = json!({
        "name": "svc", "command": "svc-bin",
        "env": map_of(vec![(key.clone(), json!(""))]),
    });
    let pkg = connector_export_package(&server).unwrap();
    let applied = connector_apply_credentials(&pkg, &Map::new()).unwrap();
    assert_eq!(applied["env"][&key], "");
    // 填了就改寫為 vault 引用
    let filled = map_of(vec![(key.clone(), json!(synth_value()))]);
    let applied = connector_apply_credentials(&pkg, &filled).unwrap();
    assert!(applied["env"][&key].as_str().unwrap().starts_with("vault:"));
    assert!(!applied.to_string().contains(&synth_value()));
}

// ---------------------------------------------------------------------------
// 診斷去敏
// ---------------------------------------------------------------------------

#[test]
fn diagnostic_sanitizes_home_secrets_urls_and_long_strings() {
    let key = join(&["pass", "word"]);
    let input = json!({
        "path": "/home/yuting/meowse/data.json",
        "nested": map_of(vec![(key, json!(synth_value()))]),
        "link": "看 https://example.internal/page?debug=1&x=2#frag 結尾",
        "long": "字".repeat(800),
        "note": format!("{} {}", join(&["Bear", "er"]), synth_value2()),
        "count": 42,
        "oauth": true,
    });
    let out = sanitize_diagnostic(&input, "/home/yuting");
    assert_eq!(out["path"], "~/meowse/data.json");
    assert_eq!(out["nested"][join(&["pass", "word"])], "[已移除]");
    assert_eq!(out["link"], "看 https://example.internal/page 結尾");
    let long = out["long"].as_str().unwrap();
    assert!(long.contains("已截斷"), "long: {}", long);
    assert!(long.chars().count() < 560);
    assert_eq!(out["note"], "[已移除]");
    assert_eq!(out["count"], 42);
    assert_eq!(out["oauth"], true);
    assert!(!out.to_string().contains(&synth_value()));
    assert!(!out.to_string().contains(&synth_value2()));
    assert!(secret_scan(&out).is_empty(), "hits: {:?}", secret_scan(&out));
}

// ---------------------------------------------------------------------------
// 設定白名單
// ---------------------------------------------------------------------------

#[test]
fn settings_filter_whitelists_and_excludes_machine_fields() {
    let config = json!({
        "deepPattern": "opus 5.5",
        "fastPattern": "sonnet 5.5",
        "thinking": "medium",
        "timezoneOffsetMinutes": 480,
        "timezoneName": "Asia/Taipei",
        "piPath": "/home/yuting/pi/bin",
        "onboarded": true,
        "port": 7788,
        "assistantName": "歐喵",
        "assistantEmoji": "🐱",
        "avatar": { "color": "#f59e0b", "bg": "#fff7ed", "image": "data:image/png;base64,AAAA" },
        "personality": "直接實用",
        "theme": "dark",
        "feedPrompt": "台股與 AI 趨勢",
        "accent": "#2563eb",
        "language": "zh-TW",
        "proactiveEnabled": true,
        "proactiveFrequency": "medium",
        "proactiveTopics": "股市",
        "quietHours": "22:00-08:00",
        "notifications": true,
        "permissionNotifications": false,
        "notifyCategories": { "approval": true, "feed": false },
        "seededIntro": true,
        "seededProactive": true,
        "tabOrder": ["chat", "feed", "goals"],
        "browserVisit": "allow",
        "browserDownload": "ask",
        "browserUpload": "deny",
        "browserCredentialFill": "deny",
        "localApproval": false,
        "networkPeerId": "peer-abc",
        "networkOwnerName": "Yuting",
        "networkEndpoint": "192.168.1.10:7788",
        "ntfy": { "enabled": true, "topic": "my-topic", "authEnv": "NTFY_VALUE" },
        "telegram": { "enabled": true, "credentialRef": "vault:tg-entry" },
    });
    let out = settings_export_filter(&config);
    assert_eq!(out["kind"], "meowse-settings");
    assert_eq!(out["version"], 1);
    let sections = &out["sections"];
    assert_eq!(sections["appearance"]["theme"], "dark");
    assert_eq!(sections["appearance"]["tabOrder"], json!(["chat", "feed", "goals"]));
    assert_eq!(sections["identity"]["assistantName"], "歐喵");
    assert_eq!(sections["identity"]["avatar"]["color"], "#f59e0b");
    assert!(sections["identity"]["avatar"].get("image").is_none());
    assert_eq!(sections["feed"]["feedPrompt"], "台股與 AI 趨勢");
    assert_eq!(sections["proactive"]["quietHours"], "22:00-08:00");
    assert_eq!(sections["notifications"]["notifyCategories"]["feed"], false);
    assert_eq!(sections["models"]["deepPattern"], "opus 5.5");
    assert_eq!(sections["locale"]["timezoneName"], "Asia/Taipei");
    assert_eq!(sections["permissions"]["localApproval"], false);
    assert_eq!(sections["permissions"]["browserCredentialFill"], "deny");

    let text = out.to_string();
    for gone in [
        "piPath", "port", "networkPeerId", "networkEndpoint", "ntfy",
        "telegram", "seededIntro", "onboarded", "192.168.1.10", "my-topic",
    ] {
        assert!(!text.contains(gone), "設定包不應含 {}: {}", gone, text);
    }
    assert!(secret_scan(&out).is_empty(), "hits: {:?}", secret_scan(&out));
    assert!(package_scan_gate(&out).is_ok());
}

#[test]
fn settings_filter_accepts_db_shape_and_drops_secret_like_text() {
    let db = json!({
        "config": {
            "theme": "light",
            "personality": format!("{} {}", join(&["Bear", "er"]), synth_value()),
        },
        "chats": [{ "title": "不該進設定包" }],
    });
    let out = settings_export_filter(&db);
    assert_eq!(out["sections"]["appearance"]["theme"], "light");
    assert!(out["sections"]["identity"].get("personality").is_none());
    assert!(!out.to_string().contains("不該進設定包"));
    assert!(!out.to_string().contains(&synth_value()));
}

// ---------------------------------------------------------------------------
// bot 範本包
// ---------------------------------------------------------------------------

fn bot_package() -> Value {
    json!({
        "kind": "meowse-bot",
        "version": 1,
        "persona": {
            "name": "股市小幫手",
            "emoji": "📈",
            "personality": "直接實用、先給結論",
        },
        "skills": [
            { "name": "morning-brief", "content": "# 晨報\n整理隔夜市場重點。" },
            { "name": "weekly-review", "content": "# 週回顧\n彙整本週持股。" },
        ],
        "schedules": [
            { "name": "每日晨報", "expr": "30 8 * * 1-5", "prompt": "產生晨報", "target": "feed" },
        ],
    })
}

#[test]
fn bot_package_preview_counts_without_content() {
    let preview = bot_package_validate(&bot_package()).unwrap();
    assert_eq!(preview["name"], "股市小幫手");
    assert_eq!(preview["skillCount"], 2);
    assert_eq!(preview["scheduleCount"], 1);
    assert_eq!(preview["skills"], json!(["morning-brief", "weekly-review"]));
    assert_eq!(preview["schedules"][0]["expr"], "30 8 * * 1-5");
    // 預覽不含技能內容
    assert!(!preview.to_string().contains("整理隔夜市場重點"));
}

#[test]
fn bot_package_rejects_personal_fields_and_secrets() {
    for field in ["memory", "chats", "goals", "tracking", "inbox", "connections", "vault"] {
        let mut pkg = bot_package();
        pkg[field] = json!([{ "anything": true }]);
        let err = bot_package_validate(&pkg).unwrap_err();
        assert!(err.contains("個人資料"), "field {} err: {}", field, err);
    }
    // 巢狀個人欄位也拒
    let mut pkg = bot_package();
    pkg["schedules"][0]["chatId"] = json!("chat-1");
    assert!(bot_package_validate(&pkg).is_err());

    // 技能內容藏明文密鑰
    let mut pkg = bot_package();
    pkg["skills"][0]["content"] = json!(format!(
        "設定 {}={}",
        join(&["api", "-key"]),
        synth_value()
    ));
    let err = bot_package_validate(&pkg).unwrap_err();
    assert!(!err.contains(&synth_value()), "err: {}", err);

    // 格式錯誤
    assert!(bot_package_validate(&json!({ "kind": "meowse-bot", "version": 1 })).is_err());
    assert!(bot_package_validate(&json!({
        "kind": "meowse-bot", "version": 1,
        "persona": { "name": "x" },
        "skills": [{ "name": "s" }],
    })).is_err());
}
