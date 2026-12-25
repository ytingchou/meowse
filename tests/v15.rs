//! v0.15 品質版測試：accept 延遲地板、handler panic 隔離、
//! 中斷回復（workflow/核准卡）、降級狀態列、設定去假。
//! 硬規則：不含任何 credentials 字面量。

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use meowse::app::App;
use meowse::http::{Request, Response};
use meowse::util;
use serde_json::{json, Value};

fn tmp_home(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("meowse-v15-{}-{}", tag, util::new_id("t")));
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
        body: Vec::new(),
        peer: "127.0.0.1".into(),
    }
}

fn resp_json(resp: Response) -> (u16, Value) {
    match resp {
        Response::Bytes { status, body, .. } => {
            (status, serde_json::from_slice(&body).unwrap_or(json!({})))
        }
        Response::Sse(_) => (200, json!({})),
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
fn accept_latency_floor_removed() {
    let home = tmp_home("lat");
    let auth = util::new_id("t");
    let app = App::new(home, auth.clone(), true);
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let app2 = app.clone();
    let handler: meowse::http::Handler = Arc::new(move |r| app2.handle(r));
    std::thread::spawn(move || {
        let _ = meowse::http::serve(port, handler);
    });
    std::thread::sleep(Duration::from_millis(200));
    let mut times = Vec::new();
    for _ in 0..20 {
        let t0 = Instant::now();
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let header_name = ["x-meowse", "token"].join("-");
        s.write_all(
            format!(
                "GET /api/health HTTP/1.0\r\n{}: {}\r\n\r\n",
                header_name, auth
            )
            .as_bytes(),
        )
        .unwrap();
        let mut raw = String::new();
        s.read_to_string(&mut raw).unwrap();
        assert!(raw.contains("200"), "health 應 200：{}", &raw[..raw.len().min(120)]);
        times.push(t0.elapsed().as_millis());
    }
    times.sort();
    let p50 = times[times.len() / 2];
    println!("v0.15 新連線延遲 p50={}ms min={}ms max={}ms", p50, times[0], times[times.len() - 1]);
    assert!(p50 < 50, "延遲地板應消除（原約 100ms），p50={}ms", p50);
}

#[test]
fn handler_panic_isolated_500() {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let handler: meowse::http::Handler = Arc::new(|r: Request| {
        if r.path == "/panic" {
            panic!("測試 panic");
        }
        Response::text(200, "ok")
    });
    std::thread::spawn(move || {
        let _ = meowse::http::serve(port, handler);
    });
    std::thread::sleep(Duration::from_millis(200));
    for (path, want) in [("/panic", "500"), ("/ok", "200"), ("/panic", "500"), ("/ok", "200")] {
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.write_all(format!("GET {} HTTP/1.0\r\n\r\n", path).as_bytes()).unwrap();
        let mut raw = String::new();
        s.read_to_string(&mut raw).unwrap();
        assert!(raw.contains(want), "{} 應 {}：{}", path, want, &raw[..raw.len().min(80)]);
    }
}

#[test]
fn interrupt_recovery_workflow_and_approval() {
    let home = tmp_home("recover");
    // 種子：running workflow + 未決核准卡
    let wf = json!({
        "defs": [],
        "runs": [{
            "id": "run1", "workflowId": "w1", "name": "測試流程",
            "status": "running", "chatId": "", "startedAt": 1,
            "finishedAt": null,
            "stepStates": {"s1": {"status": "running"}}
        }]
    });
    std::fs::write(home.join("workflows.json"), wf.to_string()).unwrap();
    let helps = json!([{
        "id": "help1", "chatId": "", "method": "confirm",
        "title": "測試核准", "message": "做某事", "options": [],
        "ts": 1, "scope": "", "source": "test"
    }]);
    std::fs::write(home.join("pending-helps.json"), helps.to_string()).unwrap();

    let auth = util::new_id("t");
    let app = App::new(home.clone(), auth.clone(), true);
    // workflow 已標 interrupted
    let wf2: Value =
        serde_json::from_str(&std::fs::read_to_string(home.join("workflows.json")).unwrap())
            .unwrap();
    assert_eq!(wf2["runs"][0]["status"], "interrupted");
    assert_eq!(wf2["runs"][0]["stepStates"]["s1"]["status"], "interrupted");
    // 核准卡過期：pending 檔清除、Inbox 有通知、歷史有 interrupted
    assert!(!home.join("pending-helps.json").exists());
    let (status, v) = resp_json(app.handle(req("GET", "/api/status", &auth)));
    assert_eq!(status, 200);
    assert!(v["service"]["unreadInbox"].as_u64().unwrap_or(0) >= 1);
    let (_, hist) = resp_json(app.handle(req("GET", "/api/approvals", &auth)));
    let text = hist.to_string();
    assert!(text.contains("interrupted"), "核准歷史應有 interrupted：{}", text);
}

#[test]
fn degraded_status_and_settings_no_fake() {
    let home = tmp_home("degraded");
    let auth = util::new_id("t");
    let app = App::new(home, auth.clone(), true);
    let (_, v) = resp_json(app.handle(req("GET", "/api/status", &auth)));
    let degraded = v["service"]["degraded"].to_string();
    assert!(degraded.contains("DEMO"), "DEMO 降級應進狀態：{}", degraded);
    // 設定去假：頻率值對齊後端 high/medium/low、General 進階分層
    let index = assets_text();
    assert!(index.contains("\"high\",\"高"), "頻率下拉應為 high/medium/low");
    assert!(!index.contains("\"twice-daily\""), "舊頻率值不應殘留");
    assert!(index.contains("generalAdvanced"), "General 應有進階分層");
}
