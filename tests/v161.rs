//! v0.16.1 測試：對話版面 class 撞名修復、side chat 未讀 badge 清除。
//! 硬規則：不含任何 credentials 字面量。

use std::collections::HashMap;
use std::path::PathBuf;

use meowse::app::App;
use meowse::http::{Request, Response};
use meowse::util;
use serde_json::{json, Value};

fn tmp_home(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("meowse-v161-{}-{}", tag, util::new_id("t")));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn req(method: &str, path: &str, auth: &str) -> Request {
    let mut headers = HashMap::new();
    headers.insert(["x-meowse", "token"].join("-"), auth.to_string());
    Request {
        method: method.into(),
        path: path.into(),
        http_version: "HTTP/1.1".into(),
        query: HashMap::new(),
        headers,
        body: b"{}".to_vec(),
        peer: "127.0.0.1".into(),
    }
}

fn resp_json(resp: Response) -> Value {
    match resp {
        Response::Bytes { body, .. } => serde_json::from_slice(&body).unwrap_or(json!({})),
        Response::Sse(_) => json!({}),
    }
}

fn unread_of(app: &std::sync::Arc<App>, auth: &str, id: &str) -> i64 {
    let v = resp_json(app.handle(req("GET", "/api/chats", auth)));
    v.as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == id)
        .map(|c| c["unread"].as_i64().unwrap_or(-1))
        .unwrap_or(-1)
}

#[test]
fn mark_read_clears_unread_badge_and_persists() {
    let home = tmp_home("badge");
    // side chat：lastReadAt 在回覆之前（開啟後回覆才完成）→ 未讀 1
    let chats = vec![
        json!({"id":"main","title":"主對話","isMain":true,"updatedAt":3000,
               "lastReadAt":3000,"messages":[]}),
        json!({"id":"side","title":"side chat","isMain":false,"updatedAt":2000,
               "lastReadAt":1000,
               "messages":[
                   {"id":"u1","role":"user","text":"問題","ts":1500},
                   {"id":"a1","role":"assistant","text":"回覆","ts":2000}
               ]}),
    ];
    std::fs::write(home.join("data.json"), json!({"chats": chats}).to_string()).unwrap();
    let auth = util::new_id("t");
    let app = App::new(home.clone(), auth.clone(), true);
    assert_eq!(unread_of(&app, &auth, "side"), 1, "回覆晚於 lastReadAt 應未讀 1");

    let r = resp_json(app.handle(req("POST", "/api/chats/side/read", &auth)));
    assert_eq!(r["ok"], true);
    assert_eq!(unread_of(&app, &auth, "side"), 0, "標已讀後 badge 清零");
    drop(app);

    // 重啟後不復活（last_read_at 有落盤）
    let app2 = App::new(home, auth.clone(), true);
    assert_eq!(unread_of(&app2, &auth, "side"), 0, "重啟後 badge 不應復活");
}

#[test]
fn extensions_block_comments_not_terminated_early() {
    // v0.16.1 P0：註解內 glob 寫法 records_*/ 曾提前結束 block comment，
    // Pi 載入 extension 直接 parse error。偵測：以 * 開頭的行若不在
    // block comment 內，代表註解被提前結束（或游離星號）。
    for (name, src) in [
        ("meowse-agent-tools.ts", include_str!("../extensions/meowse-agent-tools.ts")),
        ("meowse-approval.ts", include_str!("../extensions/meowse-approval.ts")),
        ("meowse-browser.ts", include_str!("../extensions/meowse-browser.ts")),
        ("meowse-mcp.ts", include_str!("../extensions/meowse-mcp.ts")),
    ] {
        let mut in_block = false;
        for (i, line) in src.lines().enumerate() {
            let trimmed = line.trim_start();
            if trimmed.starts_with('*') && !in_block && !trimmed.starts_with("*/") {
                panic!("{}:{} 星號行不在 block comment 內，註解可能被提前結束: {}",
                       name, i + 1, line);
            }
            // 粗略狀態追蹤（extension 內字串不含註解符號）
            let mut rest = line;
            loop {
                if in_block {
                    match rest.find("*/") {
                        Some(p) => { in_block = false; rest = &rest[p + 2..]; }
                        None => break,
                    }
                } else {
                    match rest.find("/*") {
                        Some(p) => { in_block = true; rest = &rest[p + 2..]; }
                        None => break,
                    }
                }
            }
        }
        assert!(!in_block, "{} block comment 未結束", name);
    }
}

#[test]
fn ui_msg_layout_no_seg_collision() {
    let index = include_str!("../assets/index.html");
    assert!(index.contains("bubble msg-seg"), "泡泡應使用 msg-seg class");
    assert!(!index.contains("bubble seg\""), "不可再用與分段控制撞名的 seg class");
    assert!(index.contains(".msg .segs{"), "segs 容器應有 flex column 排版");
    assert!(index.contains("markChatRead"), "前端應有標已讀邏輯");
}
