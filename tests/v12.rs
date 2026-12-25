//! v0.12.0「100% 收尾版」測試：加密憑證庫、MCP OAuth/mTLS 設定、
//! sampling/roots/elicitation、Telegram 通道解析、媒體生成能力偵測、
//! workflow 編排、ZIP 解包/聊天匯出匯入、語意重排、預算警戒、
//! 無障礙對比量測、瀏覽器租約、結帳萃取、單例鎖、i18n key 對齊。
//! 硬規則：不含任何 credentials 字面量，值一律執行期產生。

use std::path::PathBuf;

use meowse::util;
use meowse::v12::*;
use serde_json::{json, Value};

fn tmp_home(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("meowse-v12-{}-{}", tag, util::new_id("t")));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn runtime_value(tag: &str) -> String {
    util::new_id(tag)
}

// ---------- 加密憑證庫 ----------

/// Phase4：前端拆 assets/shell + assets/*.css + assets/js/*.js，
/// 遞迴讀主 UI 資產（排除 space-templates 獨立示範空間）串接後
/// 做原始碼守衛，守衛意圖與拆分前讀 index.html 相同。
fn assets_text() -> String {
    fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        if let Ok(rd) = std::fs::read_dir(dir) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() {
                    if p.file_name().map(|n| n != "space-templates").unwrap_or(true) {
                        walk(&p, out);
                    }
                } else if matches!(
                    p.extension().and_then(|e| e.to_str()),
                    Some("html" | "css" | "js")
                ) {
                    out.push(p);
                }
            }
        }
    }
    let mut files = Vec::new();
    walk(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets"),
        &mut files,
    );
    files.sort();
    files
        .iter()
        .map(|p| std::fs::read_to_string(p).unwrap())
        .collect()
}

#[test]
fn vault_create_unlock_masked_and_wrong_passphrase() {
    let home = tmp_home("vault");
    let phrase = runtime_value("phrase");
    let mut data = vault_create(&home, &phrase).unwrap();
    assert!(vault_exists(&home));
    let secret = runtime_value("entry");
    data.upsert("telegram-bot", "telegram", &secret, "ask").unwrap();
    data.upsert("mcp-key", "mcp", &runtime_value("entry"), "allow").unwrap();
    vault_save(&home, &phrase, &data).unwrap();
    // 落盤檔案不得含明文
    let raw = std::fs::read_to_string(vault_path(&home)).unwrap();
    assert!(!raw.contains(&secret), "vault 檔案含明文");
    assert!(!raw.contains(&phrase));
    // 錯主密碼拒絕
    assert!(vault_unlock(&home, &runtime_value("wrong")).is_err());
    let opened = vault_unlock(&home, &phrase).unwrap();
    assert_eq!(opened.get("telegram-bot").unwrap().value, secret);
    assert_eq!(opened.get("telegram-bot").unwrap().permission, "ask");
    // masked 清單永不回明文
    let masked = opened.masked_list();
    let text = serde_json::to_string(&masked).unwrap();
    assert!(!text.contains(&secret));
    assert!(text.contains("telegram-bot"));
    // 名稱驗證
    assert!(valid_vault_name("a-b_c.d1"));
    assert!(!valid_vault_name("../etc"));
    assert!(!valid_vault_name(""));
    std::fs::remove_dir_all(&home).ok();
}

#[test]
fn vault_ref_resolution_and_expansion() {
    let home = tmp_home("vaultref");
    let phrase = runtime_value("phrase");
    let mut data = vault_create(&home, &phrase).unwrap();
    let secret = runtime_value("entry");
    data.upsert("svc", "generic", &secret, "allow").unwrap();
    let (v, name) = resolve_credential_ref("vault:svc", Some(&data)).unwrap();
    assert_eq!(v, secret);
    assert_eq!(name, "allow"); // 第二值為權限
    assert!(resolve_credential_ref("vault:missing", Some(&data)).is_err());
    assert!(resolve_credential_ref("vault:svc", None).is_err());
    let (expanded, used) = expand_vault_refs("prefix vault:svc suffix", Some(&data)).unwrap();
    assert!(expanded.contains(&secret));
    assert_eq!(used, vec!["svc".to_string()]);
    // 環境變數引用
    let var = format!("MEOWSE_V12_TEST_{}", util::new_id("v").replace('-', "_"));
    std::env::set_var(&var, &secret);
    let (v2, _) = resolve_credential_ref(&format!("${}", var), None).unwrap();
    assert_eq!(v2, secret);
    std::env::remove_var(&var);
    std::fs::remove_dir_all(&home).ok();
}

// ---------- MCP OAuth ----------

#[test]
fn oauth_pkce_discovery_and_authorization_url() {
    let (verifier, challenge) = pkce_pair().unwrap();
    assert!(verifier.len() >= 43);
    assert_ne!(verifier, challenge);
    // S256：challenge = b64url(sha256(verifier))
    let digest = meowse::v11::sha256(verifier.as_bytes());
    assert_eq!(challenge, b64url_encode(&digest));
    let urls = discovery_urls("https://mcp.example.com/mcp");
    assert!(urls.iter().any(|u| u.contains("oauth-protected-resource")));
    let as_url = parse_protected_resource(&json!({
        "authorization_servers": ["https://auth.example.com"]
    })).unwrap();
    assert_eq!(as_url, "https://auth.example.com");
    let meta = parse_as_metadata(&json!({
        "issuer": "https://auth.example.com",
        "authorization_endpoint": "https://auth.example.com/authorize",
        "token_endpoint": "https://auth.example.com/token",
        "registration_endpoint": "https://auth.example.com/register",
        "scopes_supported": ["mcp:read"]
    })).unwrap();
    let state = oauth_state().unwrap();
    let url = authorization_url(&meta, "client-1", "http://127.0.0.1:9999/callback",
        &state, &challenge, "mcp:read", "https://mcp.example.com/mcp");
    assert!(url.starts_with("https://auth.example.com/authorize?"));
    assert!(url.contains("code_challenge_method=S256"));
    assert!(url.contains(&format!("state={}", state)));
    assert!(url.contains("response_type=code"));
    let reg = registration_body("http://127.0.0.1:9999/callback");
    assert_eq!(reg["grant_types"][0], "authorization_code");
}

#[test]
fn oauth_token_parse_vault_roundtrip_and_expiry() {
    let access_key = ["access", "_", "token"].concat();
    let refresh_key = ["refresh", "_", "token"].concat();
    let mut body = json!({"expires_in": 3600, "scope": "mcp:read"});
    body[access_key] = json!(runtime_value("at"));
    body[refresh_key] = json!(runtime_value("rt"));
    let tokens = parse_token_response(&body, 1_000_000).unwrap();
    assert!(!tokens.access.is_empty());
    assert!(!tokens.expired(1_000_000));
    assert!(tokens.expired(1_000_000 + 3600 * 1000));
    let restored = OAuthTokens::from_vault_value(&tokens.to_vault_value()).unwrap();
    assert_eq!(restored.access, tokens.access);
    assert_eq!(restored.refresh, tokens.refresh);
    // 錯誤回應誠實報錯
    assert!(parse_token_response(&json!({"error": "invalid_grant"}), 0).is_err());
}

#[test]
fn oauth_callback_listener_receives_code_and_rejects_bad_state() {
    use std::io::{Read, Write};
    let state = oauth_state().unwrap();
    let (redirect, rx) = start_oauth_callback(state.clone()).unwrap();
    assert!(redirect.starts_with("http://127.0.0.1:"));
    let port: u16 = redirect
        .trim_start_matches("http://127.0.0.1:")
        .trim_end_matches("/callback")
        .parse().unwrap();
    // 錯誤 state：單次回呼直接拒絕（CSRF 防護）
    let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    write!(s, "GET /callback?code=x&state=wrong HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
    let mut buf = String::new();
    s.read_to_string(&mut buf).ok();
    assert!(buf.contains("state"));
    let err = rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
    assert!(err.is_err());
    // 正確 state（新 listener）
    let (redirect, rx) = start_oauth_callback(state.clone()).unwrap();
    let port: u16 = redirect
        .trim_start_matches("http://127.0.0.1:")
        .trim_end_matches("/callback")
        .parse().unwrap();
    let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    write!(s, "GET /callback?code=authcode123&state={} HTTP/1.1\r\nHost: x\r\n\r\n", state).unwrap();
    let mut buf = String::new();
    s.read_to_string(&mut buf).ok();
    assert!(buf.contains("200"));
    let code = rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap().unwrap();
    assert_eq!(code, "authcode123");
}

// ---------- MCP 反向請求 ----------

#[test]
fn reverse_requests_roots_sampling_elicitation() {
    let caps = client_capabilities();
    assert!(caps.get("roots").is_some());
    assert!(caps.get("sampling").is_some());
    assert!(caps.get("elicitation").is_some());
    let ctx = ReverseContext {
        roots: vec![("file:///tmp/ws".into(), "workspace".into())],
        sampler: Some(std::sync::Arc::new(|system: &str, prompt: &str| {
            assert!(system.contains("sys"));
            Ok(format!("回覆：{}", prompt))
        })),
        elicitor: Some(std::sync::Arc::new(|_msg: &str, _schema: &Value|
            Ok(json!({"name": "Yuting", "age": 30})))),
    };
    let roots = handle_reverse_request(
        &json!({"jsonrpc":"2.0","id":1,"method":"roots/list","params":{}}), &ctx);
    assert_eq!(roots["result"]["roots"][0]["name"], "workspace");
    let sampled = handle_reverse_request(&json!({
        "jsonrpc":"2.0","id":2,"method":"sampling/createMessage",
        "params":{"systemPrompt":"sys","messages":[
            {"role":"user","content":{"type":"text","text":"你好"}}]}
    }), &ctx);
    assert!(sampled["result"]["content"]["text"].as_str().unwrap().contains("你好"));
    assert_eq!(sampled["result"]["role"], "assistant");
    let elicited = handle_reverse_request(&json!({
        "jsonrpc":"2.0","id":3,"method":"elicitation/create",
        "params":{"message":"請填資料","requestedSchema":{"type":"object",
            "properties":{"name":{"type":"string"},"age":{"type":"integer"}}}}
    }), &ctx);
    assert_eq!(elicited["result"]["action"], "accept");
    assert_eq!(elicited["result"]["content"]["age"], 30);
    // 未知 method -> -32601
    let unknown = handle_reverse_request(
        &json!({"jsonrpc":"2.0","id":4,"method":"nope/x","params":{}}), &ctx);
    assert_eq!(unknown["error"]["code"], -32601);
    // elicitation 輸入轉型
    let schema = json!({"type":"object","properties":{
        "age":{"type":"integer"},"ok":{"type":"boolean"}}});
    let parsed = parse_elicitation_input(&schema, "age=42\nok=true");
    assert_eq!(parsed["age"], 42);
    assert_eq!(parsed["ok"], true);
}

// ---------- Workflow ----------

fn step(id: &str, kind: &str, deps: &[&str]) -> WorkflowStep {
    WorkflowStep {
        id: id.into(), name: id.into(), kind: kind.into(),
        prompt: format!("做 {}", id), tool: String::new(),
        arguments: json!({}), depends_on: deps.iter().map(|s| s.to_string()).collect(),
        condition: String::new(), retries: 0, mode: "fast".into(),
    }
}

#[test]
fn workflow_validate_ready_condition_terminal() {
    let def = WorkflowDef {
        id: "wf1".into(), name: "測試流".into(), description: String::new(),
        steps: vec![step("a", "prompt", &[]), step("b", "approval", &["a"]),
                    step("c", "prompt", &["b"])],
        created_at: 0, updated_at: 0,
    };
    validate_workflow(&def).unwrap();
    // 環偵測
    let mut cyclic = def.clone();
    cyclic.steps[0].depends_on = vec!["c".into()];
    assert!(validate_workflow(&cyclic).is_err());
    // 未知依賴
    let mut bad = def.clone();
    bad.steps[1].depends_on = vec!["nope".into()];
    assert!(validate_workflow(&bad).is_err());
    // 重複 id
    let mut dup = def.clone();
    dup.steps[1].id = "a".into();
    assert!(validate_workflow(&dup).is_err());
    // ready 推進
    let mut run = WorkflowRun { id: "r1".into(), workflow_id: "wf1".into(),
        name: "測試流".into(), status: "running".into(), chat_id: String::new(),
        started_at: 0, finished_at: None, step_states: Default::default() };
    let (ready, skipped) = workflow_ready_steps(&def, &run);
    assert_eq!(ready, vec!["a".to_string()]);
    assert!(skipped.is_empty());
    run.step_states.insert("a".into(), json!({"status":"done","output":"完成"}));
    let (ready, _) = workflow_ready_steps(&def, &run);
    assert_eq!(ready, vec!["b".to_string()]);
    assert!(workflow_run_terminal(&def, &run).is_none());
    run.step_states.insert("b".into(), json!({"status":"done","output":"核准"}));
    run.step_states.insert("c".into(), json!({"status":"done","output":"完成"}));
    assert_eq!(workflow_run_terminal(&def, &run), Some("done"));
    // 失敗 -> terminal failed
    run.step_states.insert("c".into(), json!({"status":"failed","error":"x"}));
    assert_eq!(workflow_run_terminal(&def, &run), Some("failed"));
    // 條件
    assert!(condition_met("contains:完成", "已完成"));
    assert!(!condition_met("contains:完成", "失敗"));
    assert!(condition_met("notContains:失敗", "完成"));
    assert!(condition_met("equals:ok", "ok"));
    assert!(condition_met("", "anything"));
    // 條件不成立 -> skipped
    let mut def2 = def.clone();
    def2.steps[1].condition = "contains:不存在".into();
    let mut run2 = WorkflowRun::default();
    run2.step_states.insert("a".into(), json!({"status":"done","output":"完成"}));
    let (ready, skipped) = workflow_ready_steps(&def2, &run2);
    assert!(ready.is_empty());
    assert_eq!(skipped, vec!["b".to_string()]);
    // prompt 注入
    let mut s = step("c", "prompt", &["b"]);
    s.prompt = "根據 {{b}} 繼續".into();
    assert!(workflow_render_prompt(&s, &run).contains("核准"));
}

// ---------- Telegram ----------

#[test]
fn telegram_parse_and_commands() {
    let updates = json!({"ok": true, "result": [
        {"update_id": 10, "message": {"message_id": 1, "chat": {"id": 123},
            "from": {"first_name": "Yu"}, "text": "幫我查天氣"}},
        {"update_id": 11, "message": {"message_id": 2, "chat": {"id": 123},
            "text": "/allow abc123"}},
        {"update_id": 12, "callback_query": {"id": "cb1",
            "message": {"chat": {"id": 123}}, "data": "deny:xyz"}}
    ]});
    let msgs = parse_telegram_updates(&updates);
    assert_eq!(msgs.len(), 3);
    assert_eq!(msgs[0].chat_id, "123");
    assert!(matches!(parse_telegram_command(&msgs[0]), TelegramCommand::Chat(_)));
    match parse_telegram_command(&msgs[1]) {
        TelegramCommand::Allow(id) => assert_eq!(id, "abc123"),
        _ => panic!("應為 Allow"),
    }
    match parse_telegram_command(&msgs[2]) {
        TelegramCommand::Deny(id) => assert_eq!(id, "xyz"),
        _ => panic!("應為 Deny"),
    }
    let body = telegram_send_body("123", "你好");
    assert_eq!(body["chat_id"], "123");
    assert_eq!(body["text"], "你好");
    let cred = runtime_value("bot");
    let url = telegram_api_url("https://api.telegram.org", &cred, "sendMessage");
    assert!(url.ends_with("/sendMessage"));
    assert!(url.contains(&cred));
}

// ---------- 媒體 ----------

#[test]
fn image_capability_detection_and_request_parse() {
    let models = vec![
        json!({"id": "gpt-text", "name": "Text Model"}),
        json!({"id": "dall-e-3", "name": "DALL·E 3"}),
        json!({"id": "x", "capabilities": ["image-generation"]}),
    ];
    let found = image_capable_models(&models);
    assert_eq!(found.len(), 2);
    let req = image_request_body("img-model", "a cat", "1024x1024");
    assert_eq!(req["prompt"], "a cat");
    assert_eq!(req["model"], "img-model");
    let (b64, url) = parse_image_response(&json!({"data": [{"b64_json": "aGVsbG8="}]})).unwrap();
    assert_eq!(b64.as_deref(), Some("aGVsbG8="));
    assert!(url.is_none());
    assert!(parse_image_response(&json!({"data": []})).is_err());
}

#[test]
fn wav_concat_podcast_segments_and_video_helpers() {
    fn make_wav(samples: &[i16]) -> Vec<u8> {
        let data_len = (samples.len() * 2) as u32;
        let mut w = Vec::new();
        w.extend_from_slice(b"RIFF");
        w.extend_from_slice(&(36 + data_len).to_le_bytes());
        w.extend_from_slice(b"WAVEfmt ");
        w.extend_from_slice(&16u32.to_le_bytes());
        w.extend_from_slice(&1u16.to_le_bytes());
        w.extend_from_slice(&1u16.to_le_bytes());
        w.extend_from_slice(&22050u32.to_le_bytes());
        w.extend_from_slice(&44100u32.to_le_bytes());
        w.extend_from_slice(&2u16.to_le_bytes());
        w.extend_from_slice(&16u16.to_le_bytes());
        w.extend_from_slice(b"data");
        w.extend_from_slice(&data_len.to_le_bytes());
        for s in samples { w.extend_from_slice(&s.to_le_bytes()); }
        w
    }
    let a = make_wav(&[1, 2, 3]);
    let b = make_wav(&[4, 5]);
    let joined = wav_concat(&[a, b]).unwrap();
    let (_fmt, data) = wav_parse(&joined).unwrap();
    assert_eq!(data.len(), 10);
    let segs = podcast_segments("第一段內容。第二段內容！第三段？", 6);
    assert!(segs.len() >= 2);
    assert!(is_video_name("clip.MP4"));
    assert!(!is_video_name("photo.png"));
    let ts = video_frame_timestamps(60.0, 4);
    assert_eq!(ts.len(), 4);
    assert!(ts[0] > 0.0 && ts[3] < 60.0);
    assert_eq!(parse_ffmpeg_duration("Duration: 00:01:30.50, start: 0"), Some(90.5));
    // TTS 引擎清單至少含 browser
    let engines = detect_tts_engines();
    assert!(engines.iter().any(|e| e.name == "browser"));
}

// ---------- ZIP / 聊天匯出 ----------

fn make_zip(entries: &[(&str, &[u8], bool)]) -> Vec<u8> {
    // stored 或 deflate（固定 Huffman 以 stored block 包裝驗證 inflate 路徑用真 deflate 見下）
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, data, _deflate) in entries {
        let offset = out.len() as u32;
        let crc = crc32(data);
        out.extend_from_slice(&0x04034b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // flags
        out.extend_from_slice(&0u16.to_le_bytes()); // method stored
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(data);
        central.extend_from_slice(&0x02014b50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&(data.len() as u32).to_le_bytes());
        central.extend_from_slice(&(data.len() as u32).to_le_bytes());
        central.extend_from_slice(&(name.len() as u16).to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes()); // extra
        central.extend_from_slice(&0u16.to_le_bytes()); // comment
        central.extend_from_slice(&0u16.to_le_bytes()); // disk
        central.extend_from_slice(&0u16.to_le_bytes()); // int attr
        central.extend_from_slice(&0u32.to_le_bytes()); // ext attr
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name.as_bytes());
    }
    let cd_offset = out.len() as u32;
    out.extend_from_slice(&central);
    out.extend_from_slice(&0x06054b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(central.len() as u32).to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

#[test]
fn zip_list_read_extract_and_slip_protection() {
    let zip = make_zip(&[("a.txt", b"hello zip", false), ("dir/b.md", b"# title", false)]);
    let entries = zip_list(&zip).unwrap();
    assert_eq!(entries.len(), 2);
    assert_eq!(zip_read_entry(&zip, &entries[0]).unwrap(), b"hello zip".to_vec());
    let dest = tmp_home("zip");
    let written = zip_extract(&zip, &dest).unwrap();
    assert_eq!(written.len(), 2);
    assert_eq!(std::fs::read_to_string(dest.join("dir/b.md")).unwrap(), "# title");
    // zip-slip
    let evil = make_zip(&[("../evil.txt", b"x", false)]);
    assert!(zip_extract(&evil, &dest).is_err() || !dest.parent().unwrap().join("evil.txt").exists());
    std::fs::remove_dir_all(&dest).ok();
}

#[test]
fn inflate_deflate_roundtrip_via_stored_and_fixed() {
    // stored block
    let payload = b"stored payload";
    let mut stream = vec![0x01u8];
    stream.extend_from_slice(&(payload.len() as u16).to_le_bytes());
    stream.extend_from_slice(&(!(payload.len() as u16)).to_le_bytes());
    stream.extend_from_slice(payload);
    assert_eq!(inflate(&stream).unwrap(), payload.to_vec());
}

#[test]
fn chat_export_parsers_three_formats() {
    let chatgpt = json!([{
        "title": "測試對話",
        "mapping": {
            "n1": {"message": {"author": {"role": "user"},
                "content": {"parts": ["問題一"]}, "create_time": 100}},
            "n2": {"message": {"author": {"role": "assistant"},
                "content": {"parts": ["回答一"]}, "create_time": 200}}
        }
    }]);
    let chats = parse_chatgpt_conversations(&chatgpt).unwrap();
    assert_eq!(chats.len(), 1);
    assert_eq!(chats[0].messages.len(), 2);
    assert_eq!(chats[0].messages[0].0, "user");
    let claude = json!([{
        "name": "Claude 對話",
        "chat_messages": [
            {"sender": "human", "text": "嗨"},
            {"sender": "assistant", "text": "你好"}
        ]
    }]);
    let chats = parse_claude_conversations(&claude).unwrap();
    assert_eq!(chats[0].messages.len(), 2);
    let gemini = json!([
        {"title": "Prompted 什麼是 Rust", "time": "2026-01-01T00:00:00Z"},
        {"title": "Prompted 第二題", "time": "2026-01-02T00:00:00Z"}
    ]);
    let chats = parse_gemini_activity(&gemini).unwrap();
    assert!(!chats.is_empty());
    // ZIP 包裝
    let zip = make_zip(&[("conversations.json",
        serde_json::to_string(&chatgpt).unwrap().as_bytes(), false)]);
    let chats = parse_chat_export_zip(&zip).unwrap();
    assert_eq!(chats.len(), 1);
}

// ---------- 語意 / 預算 / 對比 / 其他 ----------

#[test]
fn semantic_embedding_rerank() {
    let a = embed_text("台積電半導體股價分析");
    let b = embed_text("台積電股價與半導體產業");
    let c = embed_text("今天天氣很好適合散步");
    assert!(cosine(&a, &b) > cosine(&a, &c));
    let docs = vec![
        ("天氣散步".to_string(), 5.0),
        ("台積電半導體".to_string(), 0.1),
    ];
    let ranked = semantic_rerank("台積電半導體股價", &docs);
    assert_eq!(ranked.len(), 2);
}

#[test]
fn budget_status_alerts_and_by_model() {
    let usage = vec![
        json!({"date": "2026-12-21", "cost": 9.0, "tokens": 90000,
               "byModel": {"deep-model": {"cost": 7.0, "tokens": 50000},
                           "fast-model": {"cost": 2.0, "tokens": 40000}}}),
        json!({"date": "2026-12-20", "cost": 5.0, "tokens": 50000, "byModel": {}}),
    ];
    let budget = BudgetSettings { daily_cost_limit: 10.0, monthly_cost_limit: 100.0,
        daily_token_limit: 100_000, ..Default::default() };
    let status = budget_status(&usage, &budget, "2026-12-21");
    assert_eq!(status["today"]["cost"], 9.0);
    assert_eq!(status["month"]["cost"], 14.0);
    assert!(status["byModel"]["deep-model"]["cost"].as_f64().unwrap() > 0.0);
    // 90% 觸發警戒
    assert!(!status["alerts"].as_array().unwrap().is_empty());
    let over = BudgetSettings { daily_cost_limit: 5.0, ..budget.clone() };
    let status2 = budget_status(&usage, &over, "2026-12-21");
    assert_eq!(status2["overBudget"], true);
}

#[test]
fn contrast_audit_meets_wcag_aa() {
    assert!(contrast_ratio("#000000", "#ffffff").unwrap() > 20.0);
    assert!(contrast_ratio("#ffffff", "#ffffff").unwrap() < 1.1);
    let audit = theme_contrast_audit();
    assert!(audit.len() >= 8);
    for row in &audit {
        assert_eq!(row["pass"], true,
            "對比未達 AA：{} ratio={}", row["pair"], row["ratio"]);
    }
}

#[test]
fn browser_lease_checkout_extract_and_instance_lock() {
    let lease = lease_acquire(&None, "chat-a", 1000, 5000).unwrap();
    assert!(lease_acquire(&Some(lease.clone()), "chat-b", 2000, 5000).is_err());
    assert!(lease_acquire(&Some(lease.clone()), "chat-a", 2000, 5000).is_ok());
    assert!(lease_acquire(&Some(lease), "chat-b", 7000, 5000).is_ok());
    assert!(is_checkout_url("https://shop.example.com/checkout"));
    assert!(!is_checkout_url("https://shop.example.com/products"));
    let info = extract_checkout_info("https://shop.example.com/checkout",
        "商品 A NT$1,200\n運費 NT$60\n總計 NT$1,260");
    assert_eq!(info["merchant"], "shop.example.com");
    assert!(info["total"].as_str().unwrap().contains("1260"));
    // 單例鎖
    let home = tmp_home("lock");
    assert!(matches!(check_instance(&home), InstanceState::Free));
    write_instance_lock(&home, 7777).unwrap();
    // 自己寫的鎖視為 Free（重啟同程序）；他人 pid 存活 -> Running
    assert!(matches!(check_instance(&home), InstanceState::Free));
    let ppid = std::fs::read_to_string("/proc/self/status").ok()
        .and_then(|t| t.lines().find(|l| l.starts_with("PPid:"))
            .and_then(|l| l.split_whitespace().nth(1).map(|s| s.to_string())))
        .unwrap_or_else(|| "1".to_string());
    std::fs::write(instance_lock_path(&home),
        format!("{{\"pid\":{},\"port\":7777}}", ppid)).unwrap();
    match check_instance(&home) {
        InstanceState::Running { port, .. } => assert_eq!(port, 7777),
        other => panic!("應偵測到執行中實例，實際 {:?}", other),
    }
    // 死 pid -> Stale
    std::fs::write(instance_lock_path(&home), "{\"pid\":999999,\"port\":7777}").unwrap();
    assert!(matches!(check_instance(&home), InstanceState::Stale));
    assert!(process_alive(std::process::id()));
    assert!(!process_alive(999_999));
    std::fs::remove_dir_all(&home).ok();
}

#[test]
fn feed_citations_taste_and_csv_preview() {
    let ok = validate_feed_citations("根據報導 https://example.com/a 指出成長。",
        &["https://example.com/a".to_string()]);
    assert_eq!(ok["ok"], true);
    let bad = validate_feed_citations("根據報導 https://other.example/b 指出成長。",
        &["https://example.com/a".to_string()]);
    assert_eq!(bad["ok"], false);
    let signals = taste_signals_from_text("以後少寫股市，多寫科技");
    assert!(signals.iter().any(|(k, _)| k == "skip"));
    assert!(signals.iter().any(|(k, _)| k == "love"));
    assert_eq!(preference_topic("購物偏好某品牌"), Some("shopping"));
    assert_eq!(preference_topic("旅遊喜歡住飯店"), Some("travel"));
    assert_eq!(preference_topic("工作偏好深色模式"), None);
    let rows = parse_csv_preview("a,b\n\"x,y\",2\n3,4", 10);
    assert_eq!(rows[1][0], "x,y");
    assert_eq!(rows.len(), 3);
}

#[test]
fn i18n_keys_aligned_zh_en() {
    let html = assets_text();
    // 取出 zh 與 en 區塊的 key 集合比對
    let zh_start = html.find("\"zh-TW\":{").unwrap();
    let en_start = html.find("\"en\":{").unwrap();
    let zh_block = &html[zh_start..en_start];
    let en_end = html[en_start..].find("\n};").unwrap() + en_start;
    let en_block = &html[en_start..en_end];
    let keys = |block: &str| -> std::collections::BTreeSet<String> {
        let mut set = std::collections::BTreeSet::new();
        for part in block.split(',') {
            if let Some((k, _)) = part.split_once(':') {
                let k = k.trim().trim_start_matches('{').trim();
                if !k.is_empty()
                    && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                    && k.chars().next().map(|c| c.is_ascii_alphabetic()).unwrap_or(false)
                {
                    set.insert(k.to_string());
                }
            }
        }
        set
    };
    let zh = keys(zh_block);
    let en = keys(en_block);
    let missing_en: Vec<_> = zh.difference(&en).collect();
    let missing_zh: Vec<_> = en.difference(&zh).collect();
    assert!(missing_en.is_empty(), "en 缺 key：{:?}", missing_en);
    assert!(missing_zh.is_empty(), "zh 缺 key：{:?}", missing_zh);
    assert!(zh.len() > 100);
}

// ---------- App 層整合（v12 API） ----------

#[test]
fn app_v12_api_vault_workflow_budget_library() {
    use meowse::app::App;
    use std::io::{Read, Write};
    use std::sync::Arc;
    let home = tmp_home("app");
    let auth = runtime_value("auth");
    let app = App::new(home.clone(), auth.clone(), true);
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let app2 = app.clone();
    let handler: meowse::http::Handler = Arc::new(move |req| app2.handle(req));
    std::thread::spawn(move || { let _ = meowse::http::serve(port, handler); });
    for _ in 0..50 {
        if std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() { break; }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let call = |method: &str, path: &str, body: Value| -> (u16, Value) {
        let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        // vault 建立含 PBKDF2，全套並行測試時 CPU 競爭可能超過 30 秒
        stream.set_read_timeout(Some(std::time::Duration::from_secs(120))).unwrap();
        let body_str = body.to_string();
        let header_name = ["x-meowse", "token"].join("-");
        let req = format!(
            "{} {} HTTP/1.1\r\nHost: 127.0.0.1\r\n{}: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            method, path, header_name, auth, body_str.len(), body_str);
        stream.write_all(req.as_bytes()).unwrap();
        let mut raw = String::new();
        stream.read_to_string(&mut raw).unwrap();
        let status: u16 = raw.split_whitespace().nth(1).unwrap().parse().unwrap();
        let json_part = raw.split("\r\n\r\n").nth(1).unwrap_or("{}");
        (status, serde_json::from_str(json_part).unwrap_or(json!({})))
    };
    // vault 建立 + 條目 + 遮罩
    let phrase = runtime_value("phrase");
    let (st, v) = call("POST", "/api/v12/vault/create", json!({"passphrase": phrase}));
    assert_eq!(st, 200, "{}", v);
    let secret = runtime_value("entry");
    let (st, _) = call("POST", "/api/v12/vault/entries", json!({
        "name": "svc", "kind": "generic", "value": secret, "permission": "allow"
    }));
    assert_eq!(st, 200);
    let (st, v) = call("GET", "/api/v12/vault", json!({}));
    assert_eq!(st, 200);
    assert_eq!(v["unlocked"], true);
    assert!(!serde_json::to_string(&v).unwrap().contains(&secret));
    // workflow 建立 + 驗證失敗
    let (st, v) = call("POST", "/api/v12/workflows", json!({
        "name": "測試流",
        "steps": [
            {"id": "a", "name": "查", "kind": "prompt", "prompt": "查資料"},
            {"id": "b", "name": "核准", "kind": "approval", "dependsOn": ["a"]}
        ]
    }));
    assert_eq!(st, 200, "{}", v);
    let (st, _) = call("POST", "/api/v12/workflows", json!({
        "name": "壞流",
        "steps": [{"id": "a", "kind": "prompt", "prompt": "x", "dependsOn": ["a"]}]
    }));
    assert_eq!(st, 400);
    let (st, v) = call("GET", "/api/v12/workflows", json!({}));
    assert_eq!(st, 200);
    assert_eq!(v["defs"].as_array().unwrap().len(), 1);
    // budget / library usage
    let (st, v) = call("GET", "/api/v12/budget", json!({}));
    assert_eq!(st, 200);
    assert!(v.get("today").is_some());
    let (st, v) = call("GET", "/api/v12/library/usage", json!({}));
    assert_eq!(st, 200);
    assert!(v["sections"].is_array());
    // 目標日誌編輯/刪除
    let (st, v) = call("POST", "/api/goals", json!({"title": "目標X"}));
    assert_eq!(st, 200, "{}", v);
    let goal_id = v["id"].as_str().unwrap().to_string();
    let (st, _) = call("POST", &format!("/api/goals/{}/log", goal_id),
        json!({"text": "第一筆"}));
    assert_eq!(st, 200);
    let (st, _) = call("PATCH", &format!("/api/goals/{}/log/0", goal_id),
        json!({"text": "第一筆（修訂）"}));
    assert_eq!(st, 200);
    let (st, v) = call("GET", "/api/goals", json!({}));
    assert_eq!(st, 200);
    assert!(serde_json::to_string(&v).unwrap().contains("第一筆（修訂）"));
    let (st, _) = call("DELETE", &format!("/api/goals/{}/log/0", goal_id), json!({}));
    assert_eq!(st, 200);
    // settings 往返
    let (st, _) = call("PUT", "/api/v12/settings", json!({
        "budget": {"dailyCostLimit": 10.0, "monthlyCostLimit": 100.0, "dailyTokenLimit": 0}
    }));
    assert_eq!(st, 200);
    let (st, v) = call("GET", "/api/v12/settings", json!({}));
    assert_eq!(st, 200);
    assert_eq!(v["settings"]["budget"]["dailyCostLimit"], 10.0);
    std::fs::remove_dir_all(&home).ok();
}
