//! v0.24.5：Pi extension 衝突預防規則的 deterministic 檢查。
//! 規則全文見 AGENTS.md「Pi extension 衝突預防規則」專節；本檔與
//! src/v162.rs 的掃描函式（doctor 共用）是規則的自動檢查面。
//! 背景教訓：web_search/web_fetch 撞 Anthropic server tool（每請求
//! 400）、memory_search 撞 pi-hermes-memory 裸名（全域工具表覆蓋）。
//! 工具總數不在本檔寫死（v244 已以 88 為契約守門），本檔用動態
//! 總數 + 萃取數與註冊數對帳，避免數字漂移時兩邊一起改。

use std::collections::HashSet;
use std::path::PathBuf;

use meowse::v162;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

#[test]
fn all_tools_namespaced_unique_and_conflict_free() {
    let mut all: Vec<String> = Vec::new();
    for (file, src) in v162::EXTENSIONS {
        let names = v162::registered_tool_names(src);
        assert_eq!(
            names.len(),
            v162::count_tools(src),
            "{file} 萃取工具名數與註冊數不一致，掃描可能漏看新註冊寫法"
        );
        assert!(
            v162::reserved_name_scan(src).is_empty(),
            "{file} 工具名衝突掃描應無違規：{:?}",
            v162::reserved_name_scan(src)
        );
        for name in &names {
            assert!(name.starts_with("meowse_"), "{file} 工具 {name} 未加前綴");
            assert!(
                !v162::RESERVED_TOOL_NAMES.contains(&name.as_str()),
                "{name} 撞 provider 保留名"
            );
            assert!(
                !v162::COMMON_BARE_TOOL_NAMES.contains(&name.as_str()),
                "{name} 撞常見 extension 裸名"
            );
            let stripped = &name["meowse_".len()..];
            let collides = v162::RESERVED_TOOL_NAMES.contains(&stripped)
                || v162::COMMON_BARE_TOOL_NAMES.contains(&stripped);
            assert!(
                !collides || v162::STRIPPED_COLLISION_ALLOWLIST.contains(&stripped),
                "{name} 剝前綴後撞保留名/裸名且未登記白名單"
            );
        }
        all.extend(names);
    }
    assert!(!all.is_empty());
    let unique: HashSet<&String> = all.iter().collect();
    assert_eq!(unique.len(), all.len(), "Meowse 工具名不得重複：{all:?}");
}

#[test]
fn extension_filenames_namespaced_and_no_global_conflicts() {
    // extensions/ 目錄實際檔案必須全是 meowse-*.ts，且與 EXTENSIONS
    // 登記一致（新 extension 檔忘了登記/命名不合規都會被擋）。
    let dir = root().join("extensions");
    let mut on_disk: Vec<String> = std::fs::read_dir(&dir)
        .expect("extensions 目錄應存在")
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| n.ends_with(".ts"))
        .collect();
    on_disk.sort();
    let mut registered: Vec<String> =
        v162::EXTENSIONS.iter().map(|(n, _)| n.to_string()).collect();
    registered.sort();
    assert_eq!(on_disk, registered, "extensions/ 檔案與 EXTENSIONS 登記不一致");
    for name in &on_disk {
        assert!(
            name.starts_with("meowse-") && name.ends_with(".ts"),
            "extension 檔名必須 meowse-*.ts：{name}"
        );
    }

    let mut events: Vec<String> = Vec::new();
    for (file, src) in v162::EXTENSIONS {
        assert!(
            v162::extension_conflict_scan(src).is_empty(),
            "{file} extension 衝突掃描應無違規：{:?}",
            v162::extension_conflict_scan(src)
        );
        events.extend(v162::registered_event_names(src));
    }
    // 現況只准 tool_call（meowse-approval 核准閘門）；新增事件必須先
    // 登記 ALLOWED_PI_EVENTS 並想清楚覆蓋風險，本斷言逼人更新白名單。
    assert_eq!(events, vec!["tool_call".to_string()]);
    for ev in &events {
        assert!(v162::ALLOWED_PI_EVENTS.contains(&ev.as_str()));
    }
}

#[test]
fn tool_name_scan_catches_violations() {
    // 裸名撞 Hermes / provider 保留名 / 未加前綴
    for bad in [
        "reg(\"memory_search\", {});",
        "reg(\"session_search\", {});",
        "reg(\"skill_manage\", {});",
        "reg(\"web_search\", {});",
        "reg(\"schedule_create\", {});",
        // 剝前綴後撞常見裸名/保留名，且不在白名單
        "reg(\"meowse_memory\", {});",
        "reg(\"meowse_bash\", {});",
        "reg(\"meowse_skill\", {});",
        // 同名重複註冊
        "reg(\"meowse_goal_list\", {});\nreg(\"meowse_goal_list\", {});",
    ] {
        assert!(
            !v162::reserved_name_scan(bad).is_empty(),
            "應抓到違規：{bad}"
        );
    }
    // 已審查的刻意共存（白名單）與一般合規名不誤報
    for ok in [
        "reg(\"meowse_memory_search\", {});",
        "reg(\"meowse_web_search\", {});",
        "reg(\"meowse_web_fetch\", {});",
        "reg(\"meowse_goal_list\", {});",
    ] {
        assert!(
            v162::reserved_name_scan(ok).is_empty(),
            "不應誤報：{ok} -> {:?}",
            v162::reserved_name_scan(ok)
        );
    }
}

#[test]
fn extension_conflict_scan_catches_violations() {
    for bad in [
        // 未命名空間的全域註冊（名稱/key 不含 meowse）
        "pi.registerCommand(\"memory\", { description: \"x\" });",
        "pi.registerFlag(\"verbose\", { type: \"boolean\" });",
        "pi.registerProvider(\"some-provider\", {});",
        "ctx.ui.setStatus(\"status\", \"ready\");",
        "ctx.ui.setWidget(\"panel\", [\"hi\"]);",
        "pi.appendEntry(\"note\", { text: \"hi\" });",
        // 名稱用變數、無法靜態確認含 meowse
        "pi.registerCommand(cmdName, { description: \"hi\" });",
        // 快捷鍵描述未標明歸屬
        "pi.registerShortcut(\"ctrl+m\", { description: \"toggle panel\" });",
        // 未登記的 pi.on 事件
        "pi.on(\"session_start\", async () => {});",
        "pi.on(\"before_agent_start\", async () => {});",
        // monkey-patch
        "pi.registerTool = () => {};",
        "globalThis.memoryCache = {};",
        "Object.assign(pi, { extra: 1 });",
        "Object.defineProperty(pi, \"x\", { value: 1 });",
    ] {
        assert!(
            !v162::extension_conflict_scan(bad).is_empty(),
            "應抓到違規：{bad}"
        );
    }
    for ok in [
        "pi.registerCommand(\"meowse-memory\", { description: \"x\" });",
        "pi.registerFlag(\"meowse-verbose\", { type: \"boolean\" });",
        "ctx.ui.setStatus(\"meowse\", \"ready\");",
        "ctx.ui.setWidget(\"meowse-panel\", [\"hi\"]);",
        "pi.appendEntry(\"meowse-note\", { text: \"hi\" });",
        "pi.registerShortcut(\"ctrl+m\", { description: \"meowse: toggle panel\" });",
        "pi.on(\"tool_call\", async () => undefined);",
        "globalThis.meowseCache = {};",
        // 註解裡提到 API 名不算註冊
        "// pi.registerCommand(\"memory\", {}) is forbidden here",
    ] {
        assert!(
            v162::extension_conflict_scan(ok).is_empty(),
            "不應誤報：{ok} -> {:?}",
            v162::extension_conflict_scan(ok)
        );
    }
}

#[test]
fn system_prompt_section_is_marked_and_memory_not_mixed() {
    assert!(v162::PROMPT_MARKER_BEGIN.contains("Meowse"));
    assert!(v162::PROMPT_MARKER_END.contains("Meowse"));
    let session = std::fs::read_to_string(root().join("src/app/chat/session.rs"))
        .expect("session.rs 應存在");
    assert!(
        session.contains("crate::v162::PROMPT_MARKER_BEGIN"),
        "prompt_with_mcp 必須加 Meowse 段落開頭標記"
    );
    assert!(
        session.contains("crate::v162::PROMPT_MARKER_END"),
        "prompt_with_mcp 必須加 Meowse 段落結尾標記"
    );
    // 兩套記憶明示不要混用（Meowse vs pi-hermes-memory），兩處注入都要有
    let journal = std::fs::read_to_string(root().join("src/store/journal.rs"))
        .expect("journal.rs 應存在");
    for (name, src) in [("session.rs", &session), ("journal.rs", &journal)] {
        assert!(src.contains("不要混用"), "{name} 必須明示兩套記憶不要混用");
        assert!(src.contains("pi-hermes-memory"), "{name} 必須點名裸名歸屬");
        assert!(src.contains("meowse_memory_"), "{name} 必須指明 Meowse 記憶工具");
    }
}

#[test]
fn extension_env_only_meowse_prefixed() {
    // env 白名單的權威檢查是 tools/check_boundaries.py R3（只准
    // MEOWSE_API/TOKEN/CHAT_ID/BACKGROUND/LOCAL_APPROVAL）；本測試只守
    // MEOWSE_ 前綴這一層，不重複造白名單輪子。
    for (file, src) in v162::EXTENSIONS {
        let mut rest = src;
        while let Some(p) = rest.find("process.env.") {
            let after = &rest[p + "process.env.".len()..];
            let name: String = after
                .chars()
                .take_while(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || *c == '_')
                .collect();
            assert!(
                name.starts_with("MEOWSE_"),
                "{file} 讀了非 MEOWSE_ env：{name}（全域狀態/env 一律 meowse 命名空間）"
            );
            rest = after;
        }
    }
}

#[test]
fn conflict_rules_documented_in_agents_and_contributing() {
    let agents =
        std::fs::read_to_string(root().join("AGENTS.md")).expect("AGENTS.md 應存在");
    assert!(agents.contains("Pi extension 衝突預防規則"));
    assert!(agents.contains("v245_extension_conflict_rules"));
    assert!(agents.contains("RESERVED_TOOL_NAMES"));
    let contributing = std::fs::read_to_string(root().join("CONTRIBUTING.md"))
        .expect("CONTRIBUTING.md 應存在");
    assert!(contributing.contains("extension 衝突預防"));
    assert!(contributing.contains("v245_extension_conflict_rules"));
}
