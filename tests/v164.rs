//! v0.16.4 測試：處理中狀態殘留修復。
//! 背景（公司實機）：對話完了 side chat 藍點、對話框處理中、底部
//! loading「...」仍殘留。根因：finalize 只靠 agent_settled 或 1.5 秒
//! 兜底，queue_pending 卡住就永遠 running；前端 done 重複分支不刷新
//! 清單、遲到 delta 可復活串流泡泡、SSE 斷線錯過 done 無校正。
//! 硬規則：不含任何 credentials 字面量。

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use meowse::app::App;
use meowse::http::{Request, Response};
use meowse::util;
use serde_json::{json, Value};

static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn tmp_home(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("meowse-v164-{}-{}", tag, util::new_id("t")));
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

fn fake_pi_app(home: &PathBuf, auth: &str) -> Arc<App> {
    let fake = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tools/fake-pi.py");
    let wrapper = home.join("fake-pi");
    std::fs::write(
        &wrapper,
        format!("#!/bin/sh\nexec python3 \"{}\" \"$@\"\n", fake.display()),
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    std::env::set_var("MEOWSE_PI", wrapper.display().to_string());
    let app = App::new(home.clone(), auth.to_string(), false);
    assert!(!app.demo, "fake-pi 應被偵測");
    app
}

/// 送一則訊息，等到清單 running=false 且 assistant 回覆落地（逾時 panic）
fn send_and_wait_idle(app: &Arc<App>, auth: &str, marker: &str, expect: &str, secs: u64) {
    let chat = resp_json(app.handle(req(
        "POST",
        "/api/chats",
        auth,
        json!({"title": "side chat"}),
    )));
    let id = chat["id"].as_str().unwrap().to_string();
    let r = resp_json(app.handle(req(
        "POST",
        &format!("/api/chats/{}/messages", id),
        auth,
        json!({"text": marker, "mode": "auto"}),
    )));
    assert_eq!(r["ok"], true, "post message: {}", r);
    for _ in 0..secs * 5 {
        std::thread::sleep(Duration::from_millis(200));
        let list = resp_json(app.handle(req("GET", "/api/chats", auth, json!({}))));
        let running = list
            .as_array()
            .and_then(|a| a.iter().find(|c| c["id"] == id.as_str()))
            .map(|c| c["running"].as_bool().unwrap_or(true))
            .unwrap_or(true);
        let c = resp_json(app.handle(req(
            "GET",
            &format!("/api/chats/{}", id),
            auth,
            json!({}),
        )));
        let done = c["messages"]
            .as_array()
            .map(|ms| {
                ms.iter().any(|m| {
                    m["role"] == "assistant"
                        && m["text"].as_str().unwrap_or("").contains(expect)
                })
            })
            .unwrap_or(false);
        if done && !running {
            // 對話詳情 running 也必須清（對話框處理中指示來源）
            assert_eq!(c["running"], false, "chat.running 應清");
            return;
        }
    }
    panic!("{} 逾時：running 未清或回覆未落地（狀態殘留）", marker);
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
fn agent_end_without_settled_clears_running() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let home = tmp_home("no-settled");
    let auth = util::new_id("t");
    let app = fake_pi_app(&home, &auth);
    // 真 Pi 不發 agent_settled：agent_end 本身就應 finalize 清狀態
    send_and_wait_idle(&app, &auth, "[[meowse-end-no-settled]]", "完成回覆", 10);
    std::env::remove_var("MEOWSE_PI");
}

#[test]
fn agent_end_with_stuck_queue_eventually_clears() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let home = tmp_home("queue-stuck");
    let auth = util::new_id("t");
    let app = fake_pi_app(&home, &auth);
    // queue_pending 卡住（follow-up 沒被消費）：逾時兜底 finalize
    send_and_wait_idle(&app, &auth, "[[meowse-end-queue-stuck]]", "佇列卡住回覆", 20);
    std::env::remove_var("MEOWSE_PI");
}

#[test]
fn agent_end_will_retry_waits_for_retry_turn() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let home = tmp_home("will-retry");
    let auth = util::new_id("t");
    let app = fake_pi_app(&home, &auth);
    // willRetry=true 不可提前 finalize；重試輪回覆落地後才清
    send_and_wait_idle(&app, &auth, "[[meowse-end-will-retry]]", "重試後回覆", 10);
    std::env::remove_var("MEOWSE_PI");
}

#[test]
fn frontend_running_state_guards_present() {
    // 前端三處狀態同步守衛（靜態斷言，防回歸拿掉）
    let html = assets_text();
    for needle in [
        "function markListRunning",
        "async function reconcileRunning",
        "sse.onopen=()=>{const wasDown=!state.sseUp;state.sseUp=true;renderStatusLine();",
        "if(wasDown)guard(reconcileRunning())",
        "case \"delta\":if(mine&&state.running)",
        "case \"thinking\": case \"tool\": break",
        "markListRunning(d.chatId,!!d.running)",
    ] {
        assert!(html.contains(needle), "assets 缺少守衛：{}", needle);
    }
}
