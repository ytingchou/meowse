//! v0.18 測試：全介面 Muse 對齊（結果優先）＋ animated avatar ＋
//! 本地權限簡化。硬規則：不含任何 credentials 字面量。

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use meowse::app::App;
use meowse::http::{Request, Response};
use meowse::util;
use serde_json::{json, Value};

fn auth() -> String {
    util::new_id("auth")
}

fn tmp_home(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("meowse-v18-{}-{}", tag, util::new_id("t")));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn req(method: &str, path: &str, auth: &str, body: Value) -> Request {
    let mut headers = HashMap::new();
    headers.insert(["x-meowse", "token"].join("-"), auth.to_string());
    Request {
        method: method.into(),
        path: path.into(),
        http_version: "HTTP/1.1".into(),
        query: HashMap::new(),
        headers,
        body: body.to_string().into_bytes(),
        peer: "127.0.0.1".into(),
    }
}

fn resp_json(resp: Response) -> Value {
    match resp {
        Response::Bytes { body, .. } => serde_json::from_slice(&body).unwrap_or(json!({})),
        Response::Sse(_) => json!({}),
    }
}

fn index_html() -> String {
    assets_text()
}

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
fn result_first_no_steps_or_thinking_ui() {
    let h = index_html();
    assert!(!h.contains("stepsHtml"), "步驟卡應移除");
    assert!(!h.contains("thinkingText"), "thinking 不應進 UI");
    assert!(!h.contains("已完成 ${"), "不應顯示已完成步驟數");
    assert!(h.contains("處理中…"), "處理中只顯示簡潔活動指示");
    assert!(h.contains(".toast{pointer-events:auto"), "toast 應可點");
}

#[test]
fn avatar_animation_states() {
    let h = index_html();
    for needle in ["avBreathe", "avBlink", "avWork", "avWiggle", "avPop",
                   "prefers-reduced-motion", "data-avstate", "avatarSvg", "sunglasses"] {
        assert!(h.contains(needle), "缺 avatar 動畫/狀態：{}", needle);
    }
}

#[test]
fn approval_card_pure_zh() {
    let h = index_html();
    assert!(h.contains("允許這次"));
    assert!(!h.contains("Allow 允許這次"));
    assert!(!h.contains("Always allow（僅此範圍）"));
}

#[test]
fn avatar_apply_reset_and_validation() {
    let home = tmp_home("avatar");
    let a = auth();
    let app = App::new(home.clone(), a.clone(), true);
    let r = resp_json(app.handle(req("POST", "/api/avatar/apply", &a,
        json!({"avatar": {"color": "pink", "accessory": "sunglasses", "expression": "happy"}}))));
    assert_eq!(r["ok"], true, "套用 avatar 失敗：{}", r);
    assert_eq!(r["avatar"]["accessory"], "sunglasses");
    let id = resp_json(app.handle(req("GET", "/api/identity", &a, json!({}))));
    assert_eq!(id["avatar"]["color"], "pink");
    // 非法值拒絕
    let bad = resp_json(app.handle(req("POST", "/api/avatar/apply", &a,
        json!({"avatar": {"accessory": "rocket"}}))));
    assert_ne!(bad["ok"], true);
    // 還原預設
    let r = resp_json(app.handle(req("POST", "/api/avatar/apply", &a, json!({"reset": true}))));
    assert_eq!(r["ok"], true);
    assert_eq!(r["avatar"], json!({}));
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn conversational_avatar_tool_preview_then_apply() {
    let home = tmp_home("avtool");
    let a = auth();
    let app: Arc<App> = App::new(home.clone(), a.clone(), true);
    let chat = resp_json(app.handle(req("POST", "/api/chats", &a, json!({"title": "主對話"}))));
    let chat_id = chat["id"].as_str().unwrap().to_string();
    // 預覽：不直接套用，出預覽卡
    let r = app.agent_tool(&json!({"tool": "meowse_avatar_set", "chatId": chat_id,
        "arguments": {"accessory": "bow", "color": "blue"}})).unwrap();
    assert_eq!(r["ok"], true);
    let id = resp_json(app.handle(req("GET", "/api/identity", &a, json!({}))));
    assert_ne!(id["avatar"]["accessory"], "bow", "預覽不應直接套用");
    // 直接套用
    let r = app.agent_tool(&json!({"tool": "meowse_avatar_set", "chatId": chat_id,
        "arguments": {"accessory": "bow", "apply": true}})).unwrap();
    assert_eq!(r["ok"], true);
    let id = resp_json(app.handle(req("GET", "/api/identity", &a, json!({}))));
    assert_eq!(id["avatar"]["accessory"], "bow");
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn local_operations_do_not_pop_approval_by_default() {
    let home = tmp_home("localperm");
    let a = auth();
    let app: Arc<App> = App::new(home.clone(), a.clone(), true);
    let cfg = resp_json(app.handle(req("GET", "/api/config", &a, json!({}))));
    assert_eq!(cfg["localApproval"], false, "本地核准預設應關閉");
    let chat = resp_json(app.handle(req("POST", "/api/chats", &a, json!({"title": "主對話"}))));
    let chat_id = chat["id"].as_str().unwrap().to_string();
    let created = app.agent_tool(&json!({"tool": "schedule_create", "chatId": chat_id,
        "arguments": {"name": "測試排程", "prompt": "做事", "kind": "interval", "expr": "1h"}})).unwrap();
    let sched_id = created["schedule"]["id"].as_str().unwrap().to_string();
    // 刪除排程原本跳確認卡；新模型本地預設放行，不應卡住等核准
    let deleted = app.agent_tool(&json!({"tool": "schedule_delete", "chatId": chat_id,
        "arguments": {"id": sched_id}})).unwrap();
    assert_eq!(deleted["ok"], true, "本地刪除應直接執行：{}", deleted);
    let _ = std::fs::remove_dir_all(&home);
}
