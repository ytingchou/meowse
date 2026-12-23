//! v0.16.3 測試：工具保留名撞名修復。
//! 背景（公司實機）：extension 註冊 web_search/web_fetch 撞 Anthropic
//! server tool 保留名，LLM 誤轉為不支援的 web_search_20250305，
//! 每請求 400。改名 meowse_web_search/meowse_web_fetch，舊名只留
//! 內部分派別名、不註冊。硬規則：不含任何 credentials 字面量。

use std::collections::HashMap;
use std::path::PathBuf;

use meowse::app::App;
use meowse::http::{Request, Response};
use meowse::{util, v162};
use serde_json::{json, Value};

fn tmp_home(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("meowse-v163-{}-{}", tag, util::new_id("t")));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn tool_req(auth: &str, name: &str) -> Request {
    let mut headers = HashMap::new();
    headers.insert(["x-meowse", "token"].join("-"), auth.to_string());
    Request {
        method: "POST".into(),
        path: "/api/agent/tools".into(),
        http_version: "HTTP/1.1".into(),
        query: HashMap::new(),
        headers,
        body: json!({"tool": name, "arguments": {}, "chatId": "", "background": false})
            .to_string()
            .into_bytes(),
        peer: "127.0.0.1".into(),
    }
}

fn resp_json(resp: Response) -> Value {
    match resp {
        Response::Bytes { body, .. } => serde_json::from_slice(&body).unwrap_or(json!({})),
        Response::Sse(_) => json!({}),
    }
}

#[test]
fn no_registered_tool_name_is_reserved() {
    let mut all: Vec<String> = Vec::new();
    for (file, src) in v162::EXTENSIONS {
        let names = v162::registered_tool_names(src);
        for n in &names {
            assert!(
                !v162::RESERVED_TOOL_NAMES.contains(&n.as_str()),
                "{} 註冊了保留名工具 {}（撞 provider server tool、每請求 400）",
                file,
                n
            );
        }
        assert!(
            v162::reserved_name_scan(src).is_empty(),
            "{} 保留名掃描應無風險：{:?}",
            file,
            v162::reserved_name_scan(src)
        );
        all.extend(names);
    }
    // 83 個工具全數萃取（agent-tools 64 + browser 13 + mcp 6；approval 0；v0.18 avatar 2 + v0.19 network 2）
    assert_eq!(all.len(), 83, "工具總數應為 83，實際 {:?} 個", all.len());
    assert!(all.contains(&"meowse_web_search".to_string()));
    assert!(all.contains(&"meowse_web_fetch".to_string()));
    assert!(!all.contains(&"web_search".to_string()), "裸 web_search 不可註冊");
    assert!(!all.contains(&"web_fetch".to_string()), "裸 web_fetch 不可註冊");
}

#[test]
fn reserved_scan_detects_old_names() {
    // 舊版 extension 寫法（reg + registerTool 兩路）都要抓到
    let old = "reg(\"web_search\", \"搜尋\", \"d\", {});\n\
               pi.registerTool({\n    name: \"web_fetch\",\n    label: \"抓取\",\n  });\n\
               reg(\"meowse_web_search\", \"搜尋\", \"d\", {});";
    let risks = v162::reserved_name_scan(old);
    assert_eq!(risks.len(), 2, "{:?}", risks);
    assert!(risks.iter().any(|r| r.contains("web_search")));
    assert!(risks.iter().any(|r| r.contains("web_fetch")));
    // schema 欄位 name: "string" 不是工具註冊，不可誤報
    let schema_only = "params({ name: \"string\", prompt: \"string\" })";
    assert!(v162::registered_tool_names(schema_only).is_empty());
}

#[test]
fn error_400_hints_reserved_name_collision() {
    let msg = v162::format_agent_error("HTTP 400: web_search_20250305 is not supported");
    assert!(msg.contains("保留名"), "{}", msg);
    assert!(msg.contains("meowse_web_search"), "{}", msg);
    assert!(msg.contains("install-extension"), "{}", msg);
    // 一般錯誤不加撞名提示
    let other = v162::format_agent_error("upstream 502");
    assert!(!other.contains("保留名"), "{}", other);
}

#[test]
fn dispatch_new_name_and_old_alias() {
    let home = tmp_home("dispatch");
    let auth = util::new_id("auth");
    let app = App::new(home, auth.clone(), true);
    // 新名分派到 web 工具（空參數誠實報缺 url/query，且訊息用新名）
    let v = resp_json(app.handle(tool_req(&auth, "meowse_web_fetch")));
    assert!(
        v["error"].as_str().unwrap_or("").contains("meowse_web_fetch 需要 url"),
        "{}",
        v
    );
    let v = resp_json(app.handle(tool_req(&auth, "meowse_web_search")));
    assert!(
        v["error"].as_str().unwrap_or("").contains("meowse_web_search 需要 query"),
        "{}",
        v
    );
    // 舊名內部分派別名相容（不註冊給 provider，只相容舊 skill/呼叫）
    let v = resp_json(app.handle(tool_req(&auth, "web_fetch")));
    assert!(
        v["error"].as_str().unwrap_or("").contains("meowse_web_fetch 需要 url"),
        "{}",
        v
    );
}
