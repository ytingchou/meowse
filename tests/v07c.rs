//! v0.7 子代理 C 整合測試：UI 契約、桌面鉤子、語音真存音檔、
//! Space bridge、備份含 workspace。auth 值執行期產生，不含假 credentials。
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use meowse::app::{space_bridge_op, validate_space_state_path, App};
use meowse::browser;
use meowse::desktop;
use meowse::http::{self, Request, Response};
use meowse::store::Schedule;
use meowse::util;
use serde_json::{json, Value};

static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn temp_home(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("meowse-v07c-{}-{}", tag, util::new_id("t")));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn start_server(app: Arc<App>) -> u16 {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let handler: http::Handler = Arc::new(move |req: Request| -> Response { app.handle(req) });
    std::thread::spawn(move || {
        let _ = http::serve(port, handler);
    });
    for _ in 0..50 {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    port
}

fn http_raw(port: u16, method: &str, path: &str, auth: &str, body: Option<Value>) -> (u16, String, Vec<u8>) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
    let body_str = body.map(|b| b.to_string()).unwrap_or_default();
    let header_name = ["x-meowse", "token"].join("-");
    let req = format!(
        "{} {} HTTP/1.1\r\nHost: 127.0.0.1\r\n{}: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        method, path, header_name, auth, body_str.len(), body_str
    );
    stream.write_all(req.as_bytes()).unwrap();
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).unwrap();
    let split = raw.windows(4).position(|w| w == b"\r\n\r\n").unwrap_or(raw.len());
    let head = String::from_utf8_lossy(&raw[..split]).to_string();
    let status: u16 = head.split_whitespace().nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
    let body_bytes = if split + 4 <= raw.len() { raw[split + 4..].to_vec() } else { vec![] };
    (status, head, body_bytes)
}

fn http_req(port: u16, method: &str, path: &str, auth: &str, body: Option<Value>) -> (u16, Value) {
    let (status, _, bytes) = http_raw(port, method, path, auth, body);
    (status, serde_json::from_slice(&bytes).unwrap_or(json!({})))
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
fn v07c_voice_upload_lands_library_and_chat_card() {
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let home = temp_home("voice");
    let auth = util::new_id("auth");
    let app = App::new(home.clone(), auth.clone(), true);
    let port = start_server(app);
    let (_, chat) = http_req(port, "POST", "/api/chats", &auth, Some(json!({"title": "語音"})));
    let chat_id = chat["id"].as_str().unwrap().to_string();

    let audio: Vec<u8> = (0u8..=255).cycle().take(4096).collect();
    let (status, v) = http_req(port, "POST", "/api/voice", &auth, Some(json!({
        "chatId": chat_id, "name": "語音訊息", "mimeType": "audio/webm",
        "data": browser::base64_encode(&audio), "durationMs": 3200
    })));
    assert_eq!(status, 200, "{}", v);
    let path = v["path"].as_str().unwrap().to_string();
    assert!(path.starts_with("workspace/library/voice/"), "{}", path);
    assert!(v["transcriptStatus"].as_str().unwrap().contains("未轉錄"));
    assert_eq!(std::fs::read(home.join(&path)).unwrap(), audio, "音檔真落盤");

    // 可下載/播放路徑：content-type audio + bytes 一致
    let (status, head, bytes) = http_raw(
        port, "GET",
        &format!("/api/spaces/file?path={}", path), &auth, None);
    assert_eq!(status, 200);
    assert!(head.to_lowercase().contains("audio/webm"), "{}", head);
    assert_eq!(bytes, audio);

    // 對話內 voice 卡 + 未轉錄標示
    let (_, c) = http_req(port, "GET", &format!("/api/chats/{}", chat_id), &auth, None);
    let msg = c["messages"].as_array().unwrap().iter()
        .find(|m| m["card"]["type"] == "voice").expect("voice 卡應在對話內");
    assert_eq!(msg["card"]["path"], path);
    assert!(msg["card"]["transcript"].is_null());
    assert!(msg["text"].as_str().unwrap().contains("未轉錄"));

    // Library 列表可見
    let (_, spaces) = http_req(port, "GET", "/api/spaces", &auth, None);
    assert!(spaces.as_array().unwrap().iter().any(|f| f["path"] == path));

    // 壞 chatId / 空 data 誠實拒絕
    let (status, _) = http_req(port, "POST", "/api/voice", &auth, Some(json!({
        "chatId": "chat-nonexistent", "data": browser::base64_encode(b"x")})));
    assert_eq!(status, 400);
    let (status, _) = http_req(port, "POST", "/api/voice", &auth, Some(json!({"data": ""})));
    assert_eq!(status, 400);
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn v07c_backup_export_import_restores_workspace() {
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let home = temp_home("backup");
    let auth = util::new_id("auth");
    let app = App::new(home.clone(), auth.clone(), true);
    let port = start_server(app);

    // 造交付物：space / library 文件 / 語音二進位 / uploads / skills / memory
    let files: Vec<(&str, Vec<u8>)> = vec![
        ("workspace/spaces/board.html", b"<h1>board</h1>".to_vec()),
        ("workspace/library/report.md", "# 報告\n內容".as_bytes().to_vec()),
        ("workspace/library/voice/clip.webm", vec![0u8, 1, 2, 250, 251, 252]),
        ("workspace/uploads/input.txt", b"upload-body".to_vec()),
        ("skills/demo/SKILL.md", b"---\nname: demo\n---\nbody".to_vec()),
        ("memory/note-v07c.md", "備份測試筆記".as_bytes().to_vec()),
    ];
    for (rel, data) in &files {
        let p = home.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, data).unwrap();
    }
    http_req(port, "PUT", "/api/desktop", &auth,
        Some(json!({"nativeNotifications": false})));

    let (status, v) = http_req(port, "POST", "/api/export", &auth, Some(json!({})));
    assert_eq!(status, 200);
    let content = v["content"].as_str().unwrap().to_string();
    let doc: Value = serde_json::from_str(&content).unwrap();
    let ws = &doc["workspace"];
    assert!(ws["fileCount"].as_u64().unwrap() >= files.len() as u64, "{}", ws["fileCount"]);
    assert_eq!(ws["fileCount"].as_u64().unwrap(),
        ws["files"].as_array().unwrap().len() as u64);
    assert!(!ws["checksum"].as_str().unwrap().is_empty());
    for (rel, _) in &files {
        assert!(ws["files"].as_array().unwrap().iter().any(|f| f["path"] == *rel),
            "備份應含 {}", rel);
    }
    assert_eq!(doc["settings"]["desktop"]["nativeNotifications"], false);

    // 清空/竄改本機 + 留一個本機多餘檔案（衝突策略：保留不刪）
    for (rel, _) in &files {
        let _ = std::fs::remove_file(home.join(rel));
    }
    std::fs::write(home.join("workspace/library/local-only.txt"), b"keep me").unwrap();
    http_req(port, "PUT", "/api/desktop", &auth,
        Some(json!({"nativeNotifications": true})));

    let (status, v) = http_req(port, "POST", "/api/import", &auth,
        Some(json!({"content": content})));
    assert_eq!(status, 200, "{}", v);
    assert!(v["restoredFiles"].as_u64().unwrap() >= files.len() as u64);
    assert_eq!(v["hasWorkspace"], true);
    for (rel, data) in &files {
        assert_eq!(&std::fs::read(home.join(rel)).unwrap(), data, "還原 {}", rel);
    }
    assert_eq!(std::fs::read(home.join("workspace/library/local-only.txt")).unwrap(),
        b"keep me", "本機多餘檔案保留");
    let (_, d) = http_req(port, "GET", "/api/desktop", &auth, None);
    assert_eq!(d["settings"]["nativeNotifications"], false, "desktop 設定寫回");

    // 完整性驗證：竄改一個檔案 data → 整包拒絕、現況不動
    let mut tampered: Value = serde_json::from_str(&content).unwrap();
    let first = &mut tampered["workspace"]["files"][0];
    let orig_path = first["path"].as_str().unwrap().to_string();
    first["data"] = json!(browser::base64_encode(b"tampered-bytes"));
    let before = std::fs::read(home.join(&orig_path)).unwrap();
    let (status, v) = http_req(port, "POST", "/api/import", &auth,
        Some(json!({"content": tampered.to_string()})));
    assert_eq!(status, 400, "{}", v);
    assert!(v["error"].as_str().unwrap().contains("完整性"), "{}", v);
    assert_eq!(std::fs::read(home.join(&orig_path)).unwrap(), before, "拒絕後不動現況");
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn v07c_desktop_api_autostart_and_proactive_pause() {
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let home = temp_home("desktop");
    let xdg = temp_home("xdg");
    std::env::set_var("XDG_CONFIG_HOME", &xdg);
    let auth = util::new_id("auth");
    let app = App::new(home.clone(), auth.clone(), true);
    let port = start_server(app.clone());

    let (status, d) = http_req(port, "GET", "/api/desktop", &auth, None);
    assert_eq!(status, 200, "{}", d);
    assert_eq!(d["settings"]["hotkey"], "ctrl+alt+space");
    assert!(d["autostart"]["detail"].is_string());

    // 壞 hotkey 拒絕
    let (status, _) = http_req(port, "PUT", "/api/desktop", &auth,
        Some(json!({"hotkey": "space"})));
    assert_eq!(status, 400, "無修飾鍵應拒絕");

    // autostart 走 autostart_set 同步 OS（XDG 指向暫存目錄，不碰真機設定）
    let (status, d) = http_req(port, "PUT", "/api/desktop", &auth,
        Some(json!({"autostart": true})));
    assert_eq!(status, 200, "{}", d);
    assert_eq!(d["settings"]["autostart"], true);
    #[cfg(target_os = "linux")]
    assert!(xdg.join("autostart/meowse.desktop").exists(), "XDG autostart 已寫入");
    let (status, d) = http_req(port, "PUT", "/api/desktop", &auth,
        Some(json!({"autostart": false})));
    assert_eq!(status, 200, "{}", d);
    #[cfg(target_os = "linux")]
    assert!(!xdg.join("autostart/meowse.desktop").exists(), "XDG autostart 已移除");

    // proactivePaused gate：巡邏排程不自動跑、記 skipped；使用者排程不受影響
    let (_, v) = http_req(port, "POST", "/api/schedules", &auth, Some(json!({
        "name": "主動巡視（測試）", "prompt": "巡視", "kind": "interval",
        "expr": "1d", "target": "inbox", "category": "patrol"})));
    let patrol: Schedule = serde_json::from_value(v).unwrap();
    http_req(port, "PUT", "/api/desktop", &auth, Some(json!({"proactivePaused": true})));
    app.execute_schedule_opts(&patrol, false, false);
    let (_, v) = http_req(port, "GET", "/api/schedules", &auth, None);
    let s = v.as_array().unwrap().iter().find(|x| x["id"] == patrol.id).unwrap();
    assert_eq!(s["runHistory"][0]["status"], "skipped");
    assert!(s["runHistory"][0]["summary"].as_str().unwrap().contains("主動"),
        "{}", s["runHistory"][0]);
    http_req(port, "PUT", "/api/desktop", &auth, Some(json!({"proactivePaused": false})));
    std::env::remove_var("XDG_CONFIG_HOME");
    let _ = std::fs::remove_dir_all(&home);
    let _ = std::fs::remove_dir_all(&xdg);
}

#[test]
fn v07c_approval_notify_inbox_fallback_and_pending_sync() {
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let home = temp_home("approval");
    let auth = util::new_id("auth");
    let app = App::new(home.clone(), auth.clone(), true);
    let shared = desktop::DesktopShared::new(
        home.clone(), "http://127.0.0.1/".into(), false);
    app.attach_desktop(shared.clone());
    let port = start_server(app);

    // 原生通知關閉 → 核准卡建立時 Suppressed 落 Inbox
    http_req(port, "PUT", "/api/desktop", &auth,
        Some(json!({"nativeNotifications": false})));
    let space_path = "workspace/spaces/v07c-note.html";
    http_req(port, "POST", "/api/spaces/file", &auth,
        Some(json!({"path": space_path, "content": "<h1>hi</h1>"})));
    // v0.18 權限簡化後本地預設放行；本測試驗核准卡，先開啟本地核准
    http_req(port, "PUT", "/api/config", &auth, Some(json!({"localApproval": true})));
    http_req(port, "PUT", "/api/permissions", &auth, Some(json!({"permissions": {
        "connectors": {}, "websites": {},
        "spaces": {space_path: "ask"}, "schedules": {}}})));
    let (p2, a2) = (port, auth.clone());
    let writer = std::thread::spawn(move || http_req(p2, "POST", "/api/spaces/file", &a2,
        Some(json!({"path": space_path, "content": "<h1>ask</h1>"}))));

    // 等核准卡出現：pending 同步進 DesktopShared、Inbox 有 approval 項目
    let mut seen = false;
    for _ in 0..100 {
        let (_, v) = http_req(port, "GET", "/api/approvals", &auth, None);
        if let Some(h) = v["pending"].as_array().and_then(|a| a.first()) {
            // sync/Inbox 在卡建立後依序發生，輪詢等齊再斷言（避免競態）
            let mut synced = false;
            for _ in 0..50 {
                let (_, inbox) = http_req(port, "GET", "/api/inbox", &auth, None);
                if shared.pending.load(std::sync::atomic::Ordering::SeqCst) == 1
                    && inbox.as_array().unwrap().iter().any(|i| i["source"] == "approval")
                {
                    synced = true;
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            assert!(synced, "待核准數應同步進匣共享狀態且通知被抑制應落 Inbox");
            let id = h["id"].as_str().unwrap().to_string();
            http_req(port, "POST", "/api/help", &auth,
                Some(json!({"chatId": "", "helpId": id, "confirmed": true})));
            seen = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(seen, "核准卡未出現");
    assert_eq!(writer.join().unwrap().0, 200);
    assert_eq!(shared.pending.load(std::sync::atomic::Ordering::SeqCst), 0,
        "回覆後待核准數歸零");
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn v07c_space_bridge_protocol_and_state_api() {
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    // 協定解析：只認 get/set + request id，不接受自報路徑冒名
    assert_eq!(space_bridge_op(&json!({"meowse": "space-state", "id": "r1", "op": "get"})).unwrap(),
        ("r1".to_string(), "get".to_string()));
    assert!(space_bridge_op(&json!({"meowse": "space-state", "id": "r1", "op": "delete"})).is_err());
    assert!(space_bridge_op(&json!({"meowse": "other", "id": "r1", "op": "get"})).is_err());
    assert!(validate_space_state_path("workspace/spaces/board.html").is_ok());
    assert!(validate_space_state_path("workspace/library/board.html").is_err());
    assert!(validate_space_state_path("workspace/spaces/../secret.html").is_err());

    let home = temp_home("bridge");
    let auth = util::new_id("auth");
    let app = App::new(home.clone(), auth.clone(), true);
    let port = start_server(app);
    let path = "workspace/spaces/board.html";
    http_req(port, "POST", "/api/spaces/file", &auth,
        Some(json!({"path": path, "content": "<h1>board</h1>"})));
    let (status, _) = http_req(port, "PUT", "/api/spaces/state", &auth,
        Some(json!({"path": path, "state": {"count": 3}})));
    assert_eq!(status, 200);
    let (status, v) = http_req(port, "GET",
        &format!("/api/spaces/state?path={}", path), &auth, None);
    assert_eq!(status, 200);
    assert_eq!(v["state"]["count"], 3);
    // 非 space 路徑拒絕
    let (status, _) = http_req(port, "PUT", "/api/spaces/state", &auth,
        Some(json!({"path": "workspace/library/board.html", "state": {}})));
    assert_eq!(status, 400);
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn v07c_ui_contracts() {
    let html = assets_text();
    // 三型卡 + 語音卡渲染與動作
    for needle in [
        "c.type===\"goal\"", "c.type===\"tracking\"", "c.type===\"subagent\"",
        "c.type===\"voice\"", "data-substop", "/stop`", "data-trackdone",
        "<audio controls", "未轉錄",
        // Identity 記憶搜尋 bug 修復
        "hits[0].truncated",
        // Browser 四權限接真 API（初值讀 permissions、onchange PUT）
        "(b.permissions||{}).visit", "savePerm", "credentialFill:$(\"#permCred\").value",
        // Feed Discuss 先 POST discuss
        "/discuss`,{}",
        // Tracking UI（Goals + Activity）
        "trackingList", "data-trackcomplete", "/api/tracking",
        // 桌面設定開關 + 降級提示
        "deskAutostart", "deskTray", "deskNative", "deskPaused", "deskHotkey",
        "/api/desktop",
        // quick-chat fragment 聚焦
        "#quick-chat",
        // Permissions 語意文案
        "本地危險指令核准", "助理連線分享規則",
        // Space bridge 來源驗證
        "e.source!==frame.contentWindow", "space-state-result",
        // 語音真上傳
        "/api/voice",
    ] {
        assert!(html.contains(needle), "UI 缺 {}", needle);
    }
    assert!(!html.contains("r[0].truncated"), "Identity 未定義變數 bug 應修復");
    assert!(!html.contains("此類別為固定安全邊界"), "Browser 假開關 toast 應移除");
}
