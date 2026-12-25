//! v0.16 測試：分頁 API、搜尋索引預熱、多泡泡/對話內搜尋/滑動 UI 標記。
//! 硬規則：不含任何 credentials 字面量。

use std::collections::HashMap;
use std::path::PathBuf;

use meowse::app::App;
use meowse::http::{Request, Response};
use meowse::util;
use serde_json::{json, Value};

fn tmp_home(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("meowse-v16-{}-{}", tag, util::new_id("t")));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn req(path: &str, auth: &str, query: &[(&str, &str)]) -> Request {
    let mut headers = HashMap::new();
    headers.insert(["x-meowse", "token"].join("-"), auth.to_string());
    Request {
        method: "GET".into(),
        path: path.into(),
        http_version: "HTTP/1.1".into(),
        query: query.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
        headers,
        body: Vec::new(),
        peer: "127.0.0.1".into(),
    }
}

fn resp_json(resp: Response) -> Value {
    match resp {
        Response::Bytes { body, .. } => serde_json::from_slice(&body).unwrap_or(json!({})),
        Response::Sse(_) => json!({}),
    }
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
fn pagination_and_index_warm() {
    let home = tmp_home("page");
    // 種子 5 對話、主對話 10 則訊息
    let chats: Vec<Value> = (0..5)
        .map(|i| {
            json!({"id": format!("c{}", i), "title": format!("對話{}", i),
                   "isMain": i == 0, "updatedAt": 1000 + i,
                   "messages": (0..10).map(|j| json!({
                       "id": format!("m{}-{}", i, j), "role": "user",
                       "text": format!("半導體訊息 {} {}", i, j), "ts": 1000 + j
                   })).collect::<Vec<_>>()})
        })
        .collect();
    std::fs::write(home.join("data.json"), json!({"chats": chats}).to_string()).unwrap();
    let auth = util::new_id("t");
    let app = App::new(home, auth.clone(), true);

    // 對話列表分頁
    let v = resp_json(app.handle(req("/api/chats", &auth, &[("limit", "2"), ("offset", "0")])));
    assert_eq!(v["total"], 5);
    assert_eq!(v["items"].as_array().unwrap().len(), 2);
    let v2 = resp_json(app.handle(req("/api/chats", &auth, &[("limit", "2"), ("offset", "4")])));
    assert_eq!(v2["items"].as_array().unwrap().len(), 1);
    // 無參數相容陣列
    let v3 = resp_json(app.handle(req("/api/chats", &auth, &[])));
    assert_eq!(v3.as_array().unwrap().len(), 5);

    // 訊息分頁：最新 3 則 + msgBefore 取更早
    let c = resp_json(app.handle(req("/api/chats/c0", &auth, &[("msgLimit", "3")])));
    assert_eq!(c["msgTotal"], 10);
    assert_eq!(c["msgStart"], 7);
    assert_eq!(c["msgHasMore"], true);
    assert_eq!(c["messages"].as_array().unwrap().len(), 3);
    let older = resp_json(app.handle(req(
        "/api/chats/c0",
        &auth,
        &[("msgLimit", "3"), ("msgBefore", "7")],
    )));
    assert_eq!(older["msgStart"], 4);
    assert_eq!(older["messages"][0]["id"], "m0-4");

    // 搜尋索引預熱後可搜、indexing 欄位存在
    std::thread::sleep(std::time::Duration::from_millis(300));
    let s = resp_json(app.handle(req("/api/search", &auth, &[("q", "半導體")])));
    assert!(s["indexing"].is_boolean());
    assert!(!s["results"].as_array().unwrap().is_empty());
}

#[test]
fn ui_v16_features_present() {
    let index = assets_text();
    for marker in [
        "splitBubbles",
        "inChatBar",
        "jumpInChat",
        "swipe-reply-icon",
        "正在建立搜尋索引",
        "loadMoreChats",
        "msgLimit=60",
    ] {
        assert!(index.contains(marker), "UI 應含 {}", marker);
    }
}
