//! v0.24.4：Meowse Pi extension 工具全面使用 meowse_ 命名空間。
//! pi-hermes-memory 註冊裸名 memory_search/memory_add/memory_replace/
//! memory_remove/session_search/skill_manage；Meowse 若也註冊
//! memory_search，Pi 的全域工具表會撞名/覆蓋，模型也無法分辨兩套記憶。
//! 本檔先以真 extension 註冊模擬共存，再驗後端新舊名稱路由相容。

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::process::Command;

use meowse::app::App;
use meowse::{util, v162};
use serde_json::json;

const HERMES_TOOLS: &[&str] = &[
    "memory_search",
    "memory_add",
    "memory_replace",
    "memory_remove",
    "session_search",
    "skill_manage",
];

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

#[test]
fn all_meowse_tools_are_namespaced_and_coexist_with_hermes() {
    let mut all = Vec::new();
    for (file, src) in v162::EXTENSIONS {
        let names = v162::registered_tool_names(src);
        for name in &names {
            assert!(
                name.starts_with("meowse_"),
                "{file} 註冊了未命名空間化的工具 {name}；Pi extension 工具一律 meowse_ 前綴"
            );
            assert!(
                !HERMES_TOOLS.contains(&name.as_str()),
                "{file} 與 pi-hermes-memory 撞名：{name}"
            );
        }
        all.extend(names);
    }
    assert_eq!(all.len(), 88, "工具總數應維持 88，實際 {}", all.len());
    let unique: HashSet<&String> = all.iter().collect();
    assert_eq!(unique.len(), all.len(), "Meowse 工具名不得重複：{all:?}");
    assert!(all.contains(&"meowse_memory_search".to_string()));
    assert!(!all.contains(&"memory_search".to_string()));

    // 模擬 Pi 全域 registry：同名第二次註冊即視為衝突，不可覆蓋。
    let mut registry: HashMap<String, &'static str> = HashMap::new();
    for name in HERMES_TOOLS {
        assert!(registry.insert((*name).to_string(), "hermes").is_none());
    }
    for name in &all {
        assert!(
            registry.insert(name.clone(), "meowse").is_none(),
            "與既有 extension 撞名：{name}"
        );
    }
    assert_eq!(registry["memory_search"], "hermes");
    assert_eq!(registry["meowse_memory_search"], "meowse");
}

#[test]
fn doctor_scan_flags_legacy_bare_memory_search() {
    let legacy = "reg({\n    name: \"memory_search\",\n    label: \"搜尋記憶\",\n  });";
    let risks = v162::reserved_name_scan(legacy);
    assert!(
        risks.iter().any(|r| r.contains("memory_search")),
        "舊 extension 的裸 memory_search 應被 doctor 掃描提醒：{risks:?}"
    );
}

#[test]
fn backend_accepts_namespaced_and_legacy_agent_tool_names() {
    let home = std::env::temp_dir().join(format!(
        "meowse-v244-{}",
        util::new_id("t")
    ));
    std::fs::create_dir_all(&home).unwrap();
    let app = App::new(home.clone(), util::new_id("auth"), true);

    let saved = app
        .agent_tool(&json!({
            "tool": "meowse_memory_save",
            "arguments": {"text": "命名空間測試喜歡烏龍茶"},
            "chatId": "",
            "background": false
        }))
        .expect("meowse_memory_save 應路由到 Meowse 記憶");
    assert_eq!(saved["ok"], true, "{saved}");

    for tool in ["meowse_memory_search", "memory_search"] {
        let found = app
            .agent_tool(&json!({
                "tool": tool,
                "arguments": {"query": "烏龍茶"},
                "chatId": "",
                "background": false
            }))
            .unwrap_or_else(|e| panic!("{tool} 應可路由：{e}"));
        assert_eq!(found["ok"], true, "{tool}: {found}");
        assert!(
            found.to_string().contains("烏龍茶"),
            "{tool} 應找到剛存入的 Meowse 記憶：{found}"
        );
    }

    // 原本已帶前綴的 canonical 工具不可被誤剝成 avatar_get 後失效。
    let avatar = app
        .agent_tool(&json!({
            "tool": "meowse_avatar_get",
            "arguments": {},
            "chatId": "",
            "background": false
        }))
        .expect("meowse_avatar_get 應維持可用");
    assert_eq!(avatar["ok"], true, "{avatar}");

    let _ = std::fs::remove_dir_all(home);
}

#[test]
fn real_extensions_register_beside_hermes_without_overwrite() {
    let script = format!(
        r#"
const registry = new Map();
function register(owner, def) {{
  if (registry.has(def.name)) throw new Error("duplicate tool: " + def.name);
  registry.set(def.name, {{ owner, def }});
}}
for (const name of {hermes:?}) register("hermes", {{ name, execute: async () => "hermes" }});
const pi = {{ registerTool: (def) => register("meowse", def), on: () => {{}} }};
for (const file of ["meowse-agent-tools.ts", "meowse-browser.ts", "meowse-mcp.ts"]) {{
  const mod = await import("file://{root}/extensions/" + file);
  mod.default(pi);
}}
const names = [...registry.keys()];
if (registry.get("memory_search")?.owner !== "hermes") throw new Error("hermes memory_search overwritten");
if (registry.get("meowse_memory_search")?.owner !== "meowse") throw new Error("missing meowse_memory_search");
const bare = names.filter((name) => registry.get(name).owner === "meowse" && !name.startsWith("meowse_"));
if (bare.length) throw new Error("bare Meowse tools: " + bare.join(","));

let routedTool = "";
process.env.MEOWSE_API = "http://127.0.0.1.invalid";
globalThis.fetch = async (_url, init) => {{
  routedTool = JSON.parse(init.body).tool;
  return {{ ok: true, status: 200, text: async () => JSON.stringify({{ ok: true, results: [] }}) }};
}};
await registry.get("meowse_memory_search").def.execute("id", {{ query: "tea" }});
if (!["memory_search", "meowse_memory_search"].includes(routedTool)) {{
  throw new Error("unexpected backend route: " + routedTool);
}}
console.log(JSON.stringify({{ total: names.length, routedTool }}));
"#,
        hermes = HERMES_TOOLS,
        root = root().display()
    );
    let dir = std::env::temp_dir().join(format!("meowse-v244-node-{}", util::new_id("t")));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("coexist.mjs");
    std::fs::write(&path, script).unwrap();
    match Command::new("node")
        .arg("--experimental-strip-types")
        .arg(&path)
        .output()
    {
        Ok(out) => {
            assert!(
                out.status.success(),
                "extension 共存模擬失敗\nstdout={}\nstderr={}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
            let stdout = String::from_utf8_lossy(&out.stdout);
            assert!(stdout.contains("\"total\":94"), "{stdout}");
        }
        Err(e) => eprintln!("node 不可用，跳過真 extension 共存驗證：{e}"),
    }
    let _ = std::fs::remove_dir_all(dir);
}
