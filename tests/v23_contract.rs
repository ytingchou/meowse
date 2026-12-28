//! v0.23 層3 contract test：Pi RPC JSONL 形狀、Network 訊息形狀、
//! extension 工具名契約。讀 extensions/*.ts 與 src 字串驗證兩端一致，
//! 避免單邊改名/改欄位而另一邊默默壞掉。
//!
//! v0.24.4 契約：88 個 Pi-facing 工具全部 meowse_ 前綴。除了
//! v0.16.3 的 provider 保留名教訓，也避免與其他 Pi extension 的
//! 全域裸名撞名/覆蓋（例如 pi-hermes-memory 的 memory_search）。
use meowse::{pi, v162};
use std::collections::HashSet;
use std::path::PathBuf;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}
fn read(rel: &str) -> String {
    std::fs::read_to_string(root().join(rel)).unwrap_or_else(|e| panic!("讀 {rel} 失敗: {e}"))
}
/// v0.23.1 app.rs 拆成 src/app.rs + src/app/*.rs 子模組，契約字串
/// 分散在各子模組，合併讀取才等價於拆分前的單檔檢查。
fn read_app() -> String {
    let mut out = read("src/app.rs");
    // Phase3：子模組再拆子目錄，遞迴收集 .rs（守衛意圖不變）
    fn walk(dir: &std::path::Path, out: &mut Vec<PathBuf>) {
        if let Ok(rd) = std::fs::read_dir(dir) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() { walk(&p, out); }
                else if p.extension().is_some_and(|x| x == "rs") { out.push(p); }
            }
        }
    }
    let mut names: Vec<PathBuf> = Vec::new();
    walk(&root().join("src/app"), &mut names);
    names.sort();
    assert!(!names.is_empty(), "src/app/ 應有子模組 .rs");
    for f in names {
        out.push_str(&std::fs::read_to_string(&f).unwrap());
    }
    out
}
fn extension_files() -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(root().join("extensions"))
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".ts"))
        .collect();
    names.sort();
    assert!(!names.is_empty(), "extensions/ 應有 .ts");
    names
}

// C1: 工具名唯一、snake_case、不撞保留名；全部 meowse_ 命名空間
#[test]
fn c1_tool_names_unique_snake_and_not_reserved() {
    let mut all: Vec<String> = Vec::new();
    for f in extension_files() {
        let src = read(&format!("extensions/{f}"));
        let names = v162::registered_tool_names(&src);
        // meowse-approval.ts 是 tool_call hook 型 extension，不註冊工具
        if f.contains("approval") {
            assert!(src.contains("pi.on(\"tool_call\""), "{f} 應掛 tool_call hook");
        } else {
            assert!(!names.is_empty(), "{f} 應註冊至少一個工具");
        }
        all.extend(names);
    }
    assert!(all.len() >= 50, "工具總數異常少: {}", all.len());
    let uniq: HashSet<&String> = all.iter().collect();
    assert_eq!(uniq.len(), all.len(), "工具名重複: {all:?}");
    for name in &all {
        assert!(
            name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
                && !name.starts_with('_')
                && !name.ends_with('_'),
            "工具名非 snake_case: {name}"
        );
        assert!(
            !v162::RESERVED_TOOL_NAMES.contains(&name.as_str()),
            "工具名 {name} 撞 provider 保留名（v0.16.3 每請求 400 教訓）"
        );
        assert!(
            name.starts_with("meowse_"),
            "工具名 {name} 未加 meowse_ 命名空間，可能與其他 Pi extension 撞名"
        );
    }
    // 會撞保留名的能力必須以 meowse_ 前綴註冊，且裸名不得出現
    for must in ["meowse_web_search", "meowse_web_fetch"] {
        assert!(all.iter().any(|n| n == must), "缺 {must}");
    }
    for bare in ["web_search", "web_fetch", "memory_search", "memory_add",
                 "memory_replace", "memory_remove", "session_search"] {
        assert!(!all.iter().any(|n| n == bare), "裸名 {bare} 不得註冊");
    }
}

// C2: agent-tools 工具在 server 端有 dispatch 字串；browser/mcp 走專屬端點
#[test]
fn c2_extension_tools_have_server_dispatch() {
    let app = read_app();
    let agent = read("extensions/meowse-agent-tools.ts");
    // 後端入口 canonical_agent_tool 把新名前綴剝回舊 canonical；
    // 原本就帶前綴的 canonical 工具保留全名。契約檢查 dispatch 字串
    // 時套用同一規則，避免只因命名空間化就誤報。
    const CANONICAL_PREFIXED: &[&str] = &[
        "meowse_avatar_get", "meowse_avatar_set", "meowse_skill_reload",
        "meowse_space_template_list", "meowse_space_template_create",
        "meowse_space_customize", "meowse_space_share",
        "meowse_network_list", "meowse_network_send",
        "meowse_web_search", "meowse_web_fetch",
    ];
    for name in v162::registered_tool_names(&agent) {
        let dispatch = if CANONICAL_PREFIXED.contains(&name.as_str()) {
            name.as_str()
        } else {
            name.strip_prefix("meowse_").unwrap_or(&name)
        };
        assert!(
            app.contains(&format!("\"{dispatch}\"")),
            "工具 {name}（dispatch {dispatch}）在 extensions 註冊但 src/app 無 dispatch 字串"
        );
    }
    // browser / mcp extension 不走 /api/agent/tools，契約是專屬端點存在於兩端
    for (file, endpoint) in [
        ("extensions/meowse-browser.ts", "/api/browser/action"),
        ("extensions/meowse-mcp.ts", "/api/mcp/call"),
    ] {
        assert!(read(file).contains(endpoint), "{file} 應呼叫 {endpoint}");
        assert!(app.contains(endpoint), "src/app 應處理 {endpoint}");
    }
    assert!(agent.contains("/api/agent/tools"));
    assert!(app.contains("/api/agent/tools"));
}

// C3: extension 版本標頭與 Cargo.toml 版本一致（install-extension 靠它判舊）
#[test]
fn c3_extension_version_matches_cargo() {
    let cargo = read("Cargo.toml");
    let version = cargo
        .lines()
        .find_map(|l| l.trim().strip_prefix("version = \""))
        .and_then(|r| r.strip_suffix('"'))
        .expect("Cargo.toml 應有 version");
    for f in extension_files() {
        let src = read(&format!("extensions/{f}"));
        assert!(
            src.contains(&format!("Meowse extension version: {version}")),
            "{f} 版本標頭與 Cargo {version} 不一致"
        );
    }
}

// C4: Pi RPC 指令形狀 — src/pi.rs 送出的 type 集合與欄位
#[test]
fn c4_pi_rpc_command_shapes() {
    let pi_src = read("src/pi.rs") + &read("src/pi/session.rs") + &read("src/pi/discover.rs");
    // 每種指令 type 字面量存在（改名會在此爆，而不是實機才發現）
    for ty in [
        "prompt", "steer", "follow_up", "abort", "set_model",
        "set_thinking_level", "compact", "get_session_stats", "get_available_models",
    ] {
        assert!(
            pi_src.contains(&format!("\"type\":\"{ty}\""))
                || pi_src.contains(&format!("\"type\": \"{ty}\"")),
            "pi.rs 缺 RPC 指令 type={ty}"
        );
    }
    // request 路徑注入 id、response 以 id 對回 pending（JSONL request/response 契約）
    assert!(pi_src.contains("cmd[\"id\"]"), "request 應注入 id");
    assert!(pi_src.contains("== Some(\"response\")"), "應辨識 type=response");
    assert!(pi_src.contains("pending"), "response 應以 id 對回 pending");
    // set_model 欄位名是 camelCase modelId（Pi 端契約），不是 model_id
    assert!(pi_src.contains("\"modelId\""), "set_model 應送 modelId");
    // prompt 欄位 message；streamingBehavior 只在有 behavior 時加
    assert!(pi_src.contains("\"message\":text") || pi_src.contains("\"message\": text"));
    assert!(pi_src.contains("\"streamingBehavior\""));
}

// C5: Pi RPC JSONL 行為契約 — 一行一 JSON、split_records 增量餵入等價
#[test]
fn c5_pi_jsonl_wire_shape() {
    let cmds = [
        serde_json::json!({"type":"prompt","message":"hi","id":"req-1"}),
        serde_json::json!({"type":"set_model","provider":"p","modelId":"m","id":"req-2"}),
        serde_json::json!({"type":"response","success":true,"data":{},"id":"req-1"}),
        serde_json::json!({"type":"agent_start"}),
    ];
    let wire: String = cmds.iter().map(|c| format!("{c}\n")).collect();
    assert!(!wire.trim_end().contains("\n\n"), "JSONL 不應有空行");
    let (records, rest) = pi::split_records(&wire);
    assert_eq!(records.len(), cmds.len());
    assert!(rest.is_empty());
    for (rec, expect) in records.iter().zip(&cmds) {
        let v: serde_json::Value = serde_json::from_str(rec).unwrap();
        assert_eq!(&v, expect);
        assert!(v["type"].is_string(), "每行必有 type: {rec}");
    }
    // 半行不吐出、補齊後才吐（串流切割契約）
    let (recs, rest) = pi::split_records("{\"type\":\"agent_");
    assert!(recs.is_empty() && rest == "{\"type\":\"agent_");
    let (recs, rest) = pi::split_records(&format!("{rest}start\"}}\n"));
    assert_eq!(recs, vec!["{\"type\":\"agent_start\"}".to_string()]);
    assert!(rest.is_empty());
}

// C6: Network 訊息形狀 — 送出 payload 欄位與接收端讀取欄位一致
#[test]
fn c6_network_message_shape_both_sides() {
    let app = read_app();
    // 送出端 payload 欄位
    for field in [
        "fromPeerId", "kind", "text", "ts", "nonce", "sig", "msgId",
        "ownerName", "assistantName", "endpoint",
    ] {
        assert!(
            app.contains(&format!("\"{field}\":")) || app.contains(&format!("\"{field}\" :")),
            "network payload 缺欄位 {field}"
        );
        // 接收端以 body["field"] 讀取（owner/assistant/endpoint 為資訊欄位可不讀）
        if ["fromPeerId", "kind", "text", "ts", "nonce", "sig", "msgId"].contains(&field) {
            assert!(
                app.contains(&format!("body[\"{field}\"]")),
                "接收端未讀 body[{field}]，兩端形狀不一致"
            );
        }
    }
    assert!(app.contains("/api/network/message"), "應 POST 到對方 /api/network/message");
    // 防重放與去重契約常數存在
    assert!(app.contains("5 * 60 * 1000"), "時間戳防重放窗應存在");
    assert!(app.contains("usedNonces"), "nonce 已用集合應存在");
    assert!(app.contains("\"duplicate\""), "msgId 去重回 duplicate 應存在");
    // kind 列舉：extension 描述與 app 提示一致
    let agent = read("extensions/meowse-agent-tools.ts");
    for kind in ["message", "question", "relay", "coordination", "todo", "request"] {
        assert!(agent.contains(kind), "extension 應列 kind={kind}");
    }
    assert!(app.contains("share-package"), "內部 share-package kind 應存在");
}

// C7: extension 環境變數契約 — 注入端與讀取端同名
#[test]
fn c7_extension_env_contract() {
    let app = read_app();
    for var in ["MEOWSE_API", "MEOWSE_CHAT_ID", "MEOWSE_BACKGROUND"] {
        assert!(app.contains(var), "src/app 應注入 {var}");
    }
    for f in extension_files() {
        let src = read(&format!("extensions/{f}"));
        if src.contains("process.env.MEOWSE_API") {
            assert!(src.contains("MEOWSE_CHAT_ID"), "{f} 讀 API 卻不帶 chat id");
        }
    }
}
