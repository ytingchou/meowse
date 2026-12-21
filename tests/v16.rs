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
    let index = include_str!("../assets/index.html");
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
