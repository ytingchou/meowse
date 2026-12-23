//! v0.21.2 soak 修復回歸：SSE 斷線清理、刪對話清 stream、
//! 通知流保留上限、Space 版本快照上限。
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use meowse::app::App;
use meowse::http::{Request, Response};
use meowse::store::{FeedItem, InboxItem, Store};
use meowse::util;
use serde_json::{json, Value};

fn tmp_home(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("meowse-v212-{}-{}", tag, util::new_id("t")));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}
fn req(method: &str, path: &str, auth: &str, body: Value) -> Request {
    let mut headers = HashMap::new();
    headers.insert(["x-meowse", "token"].join("-"), auth.to_string());
    Request { method: method.into(), path: path.into(), http_version: "HTTP/1.1".into(),
        query: HashMap::new(), headers, body: body.to_string().into_bytes(), peer: "127.0.0.1".into() }
}
fn resp_json(resp: Response) -> Value {
    match resp {
        Response::Bytes { body, .. } => serde_json::from_slice(&body).unwrap_or(json!({})),
        Response::Sse(_) => json!({}),
    }
}

#[test]
fn v212_sse_disconnect_and_chat_delete_cleanup() {
    let home = tmp_home("sse");
    let auth = util::new_id("auth");
    let app: Arc<App> = App::new(home.clone(), auth.clone(), true);
    // 反覆訂閱後 drop receiver（模擬斷線），狀態計數應歸零
    for _ in 0..50 {
        let resp = app.handle(req("GET", "/api/events", &auth, json!({})));
        drop(resp);
    }
    let status = resp_json(app.handle(req("GET", "/api/status", &auth, json!({}))));
    assert_eq!(status["service"]["sseSubscribers"], 0, "{}", status);
    // 建對話送訊息產生 stream buffer，刪除後應清除
    let chat = resp_json(app.handle(req("POST", "/api/chats", &auth, json!({"title": "soak"}))));
    let cid = chat["id"].as_str().unwrap().to_string();
    resp_json(app.handle(req("POST", &format!("/api/chats/{}/messages", cid), &auth,
        json!({"text": "hello"}))));
    std::thread::sleep(std::time::Duration::from_millis(800));
    resp_json(app.handle(req("DELETE", &format!("/api/chats/{}", cid), &auth, json!({}))));
    let status = resp_json(app.handle(req("GET", "/api/status", &auth, json!({}))));
    assert_eq!(status["service"]["streamBuffers"], 0, "{}", status);
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn v212_retention_caps() {
    let home = tmp_home("retention");
    let mut store = Store::open(home.clone());
    for i in 0..1500 {
        store.db.inbox.push(InboxItem { id: format!("i{}", i), title: "t".into(),
            read: i % 3 != 0, ..Default::default() });
    }
    for i in 0..400 {
        store.db.feed.push(FeedItem { id: format!("f{}", i), title: "t".into(), ..Default::default() });
    }
    store.enforce_retention();
    assert!(store.db.inbox.len() <= 1000, "inbox {}", store.db.inbox.len());
    assert!(store.db.inbox.iter().filter(|i| !i.read).count() >= 500, "未讀全留");
    assert_eq!(store.db.feed.len(), 300);
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn v212_space_versions_pruned() {
    let home = tmp_home("versions");
    let auth = util::new_id("auth");
    let app: Arc<App> = App::new(home.clone(), auth.clone(), true);
    resp_json(app.handle(req("POST", "/api/spaces/file", &auth,
        json!({"path": "workspace/library/soak.md", "content": "v0"}))));
    for i in 1..30 {
        resp_json(app.handle(req("POST", "/api/spaces/file", &auth,
            json!({"path": "workspace/library/soak.md", "content": format!("v{}", i)}))));
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    let vdir = home.join("workspace/.versions/workspace_library_soak.md");
    let count = std::fs::read_dir(&vdir).map(|rd| rd.flatten()
        .filter(|e| e.file_name().to_string_lossy().chars().all(|c| c.is_ascii_digit()))
        .count()).unwrap_or(0);
    assert!(count <= 20, "versions {}", count);
    assert!(count >= 10, "應保留近期版本 {}", count);
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn v212_workflow_failed_dep_skips_downstream() {
    use meowse::v12::{workflow_ready_steps, WorkflowDef, WorkflowRun, WorkflowStep};
    let step = |id: &str, deps: Vec<String>| WorkflowStep {
        id: id.into(), name: id.into(), kind: "prompt".into(), prompt: "x".into(),
        tool: String::new(), arguments: json!({}), depends_on: deps,
        condition: String::new(), retries: 0, mode: "auto".into(),
    };
    let def = WorkflowDef { id: "w".into(), name: "w".into(), description: String::new(),
        steps: vec![step("a", vec![]), step("b", vec!["a".into()])],
        created_at: 0, updated_at: 0 };
    let mut run = WorkflowRun::default();
    run.step_states.insert("a".into(), json!({"status":"failed","output":""}));
    run.step_states.insert("b".into(), json!({"status":"pending","output":""}));
    let (ready, skipped) = workflow_ready_steps(&def, &run);
    assert!(ready.is_empty());
    assert_eq!(skipped, vec!["b".to_string()], "依賴 failed 的下游應 skipped 而非永遠 pending");
}
