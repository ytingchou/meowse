//! v0.14.0 測試：supervisor watchdog（崩潰重啟/熔斷/正常退出/75 重啟/
//! stop 請求/更新回退）、自動更新三檔（下載暫存/套用/版本確認）、
//! 頭像狀態列優先序、/api/status 聚合、/api/health、SSE status 事件、
//! 權限事件 Activity、對話未讀徽章、免打擾閘門，以及「處理中仍可
//! 對話」併發實測（長任務中切換對話送訊息延遲、多對話平行、背景
//! 排程不擋前景、核准等待時其他對話可用，數字印出供回報）。
//! 硬規則：不含任何 credentials 字面量，值一律執行期組裝。

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use meowse::app::App;
use meowse::util;
use meowse::v14::*;
use serde_json::{json, Value};

static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn serial() -> std::sync::MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(|e| e.into_inner())
}

fn tmp_home(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("meowse-v14-{}-{}", tag, util::new_id("t")));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn start_server(app: Arc<App>) -> u16 {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let app2 = app.clone();
    let handler: meowse::http::Handler = Arc::new(move |req| app2.handle(req));
    std::thread::spawn(move || {
        let _ = meowse::http::serve(port, handler);
    });
    for _ in 0..50 {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    app.set_api_base(format!("http://127.0.0.1:{}", port));
    port
}

fn http_req(port: u16, method: &str, path: &str, auth: &str, body: Option<Value>) -> (u16, Value) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
    let body_str = body.map(|b| b.to_string()).unwrap_or_default();
    let header_name = ["x-meowse", "token"].join("-");
    let req = format!(
        "{} {} HTTP/1.1\r\nHost: 127.0.0.1\r\n{}: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        method, path, header_name, auth, body_str.len(), body_str
    );
    stream.write_all(req.as_bytes()).unwrap();
    let mut raw = String::new();
    stream.read_to_string(&mut raw).unwrap();
    let status: u16 = raw
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let json_part = raw.split("\r\n\r\n").nth(1).unwrap_or("{}");
    (status, serde_json::from_str(json_part).unwrap_or(json!({})))
}

fn timed_req(
    port: u16,
    method: &str,
    path: &str,
    auth: &str,
    body: Option<Value>,
) -> (u16, Value, u128) {
    let t0 = Instant::now();
    let (s, v) = http_req(port, method, path, auth, body);
    (s, v, t0.elapsed().as_millis())
}

fn wait_until<F: FnMut() -> bool>(mut f: F, what: &str) {
    for _ in 0..150 {
        if f() {
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    panic!("等待逾時：{}", what);
}

fn make_chat(port: u16, auth: &str, title: &str) -> String {
    let (status, v) = http_req(port, "POST", "/api/chats", auth, Some(json!({"title": title})));
    assert_eq!(status, 200, "建對話：{}", v);
    v["id"].as_str().unwrap().to_string()
}

fn chat_messages(port: u16, auth: &str, chat_id: &str) -> Vec<Value> {
    let (_, c) = http_req(port, "GET", &format!("/api/chats/{}", chat_id), auth, None);
    c["messages"].as_array().cloned().unwrap_or_default()
}

fn has_assistant(port: u16, auth: &str, chat_id: &str) -> bool {
    chat_messages(port, auth, chat_id)
        .iter()
        .any(|m| m["role"] == "assistant")
}

#[cfg(unix)]
fn write_script(path: &Path, body: &str) {
    std::fs::write(path, format!("#!/bin/sh\n{}\n", body)).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn supervisor_env_fast() {
    std::env::set_var("MEOWSE_SUPERVISOR_BACKOFF_MS", "50,50,50");
    std::env::set_var("MEOWSE_SUPERVISOR_HEALTHY_MS", "60000");
}

fn supervisor_env_clear() {
    for k in [
        "MEOWSE_SUPERVISOR_BACKOFF_MS",
        "MEOWSE_SUPERVISOR_MAX_CRASHES",
        "MEOWSE_SUPERVISOR_WINDOW_MS",
        "MEOWSE_SUPERVISOR_HEALTHY_MS",
    ] {
        std::env::remove_var(k);
    }
}

// ---------- 狀態列優先序（純函式） ----------

#[test]
fn headline_priority_order() {
    let base = StatusInputs {
        pending_approvals: 0,
        service_state: "running".into(),
        supervised: true,
        update_available: false,
        update_latest: String::new(),
        update_downloaded: false,
        pending_restart: false,
        subagents_running: 0,
        schedules_running: 0,
        patrol_running: false,
        chats_running: 0,
    };
    assert_eq!(headline(&base)["kind"], "idle");

    // 全開時：核准 > 重啟中 > 待重啟更新 > 已下載 > 新版 > 子代理 >
    // 對話處理中 > 排程 > 巡邏 > 閒置（逐層關掉驗證）
    let mut i = StatusInputs {
        pending_approvals: 2,
        service_state: "backoff".into(),
        update_available: true,
        update_latest: "9.9.9".into(),
        update_downloaded: true,
        pending_restart: true,
        subagents_running: 3,
        schedules_running: 1,
        patrol_running: true,
        chats_running: 2,
        ..base.clone()
    };
    let h = headline(&i);
    assert_eq!(h["kind"], "approval");
    assert_eq!(h["label"], "等待核准（2）");
    assert_eq!(h["tab"], "approvals");

    i.pending_approvals = 0;
    assert_eq!(headline(&i)["kind"], "restarting");
    i.service_state = "circuit-open".into();
    let h = headline(&i);
    assert_eq!(h["kind"], "offline");
    assert_eq!(h["level"], "bad");
    i.service_state = "running".into();
    assert_eq!(headline(&i)["kind"], "update-pending-restart");
    i.pending_restart = false;
    assert_eq!(headline(&i)["kind"], "update-downloaded");
    i.update_downloaded = false;
    let h = headline(&i);
    assert_eq!(h["kind"], "update");
    assert!(h["label"].as_str().unwrap().contains("9.9.9"));
    i.update_available = false;
    assert_eq!(headline(&i)["kind"], "subagent");
    i.subagents_running = 0;
    let h = headline(&i);
    assert_eq!(h["kind"], "chat");
    assert_eq!(h["label"], "對話處理中（2）");
    i.chats_running = 0;
    assert_eq!(headline(&i)["kind"], "schedule");
    i.schedules_running = 0;
    assert_eq!(headline(&i)["kind"], "patrol");
    i.patrol_running = false;
    assert_eq!(headline(&i)["kind"], "idle");

    // 重要變化才通知（核准另有專屬通知，不重複）
    assert!(headline_is_important("restarting"));
    assert!(headline_is_important("offline"));
    assert!(headline_is_important("update"));
    assert!(!headline_is_important("approval"));
    assert!(!headline_is_important("chat"));
    assert!(!headline_is_important("idle"));
}

// ---------- 退出分類 / 退避 / 熔斷（純函式） ----------

#[test]
fn exit_classification_backoff_circuit() {
    assert!(matches!(classify_exit(Some(0), None), ExitKind::Normal));
    assert!(matches!(
        classify_exit(Some(RESTART_EXIT_CODE), None),
        ExitKind::RestartRequested
    ));
    match classify_exit(Some(1), None) {
        ExitKind::Crash(r) => assert!(r.contains('1')),
        _ => panic!("exit 1 應為崩潰"),
    }
    match classify_exit(None, Some(9)) {
        ExitKind::Crash(r) => assert!(r.contains('9')),
        _ => panic!("signal 應為崩潰"),
    }

    let cfg = SupervisorConfig::default();
    assert_eq!(cfg.backoff_for(0), 1000);
    assert_eq!(cfg.backoff_for(1), 2000);
    assert_eq!(cfg.backoff_for(2), 5000);
    assert_eq!(cfg.backoff_for(3), 15000);
    assert_eq!(cfg.backoff_for(4), 60000);
    assert_eq!(cfg.backoff_for(99), 60000, "超過表長用最後一檔");

    let now = 1_000_000_000i64;
    assert!(!circuit_open(&[now, now, now, now], now, &cfg));
    assert!(circuit_open(&[now, now, now, now, now], now, &cfg), "5 次/10 分鐘熔斷");
    let old = now - cfg.window_ms - 1;
    assert!(
        !circuit_open(&[old, old, old, old, now], now, &cfg),
        "視窗外的舊崩潰不計"
    );
}

// ---------- supervisor 整合（fake child script） ----------

#[cfg(unix)]
#[test]
fn supervisor_crash_restart_then_normal_exit() {
    let _g = serial();
    supervisor_env_fast();
    let home = tmp_home("sup-crash");
    let counter = home.join("count");
    let child = home.join("child.sh");
    // 第 1 次崩潰（exit 1），第 2 次正常退出（exit 0）
    write_script(
        &child,
        &format!(
            "n=$(cat {c} 2>/dev/null || echo 0); n=$((n+1)); echo $n > {c}; \
             if [ \"$n\" -lt 2 ]; then exit 1; fi; exit 0",
            c = counter.display()
        ),
    );
    let code = run_supervisor(&home, &child, &[], &[]);
    assert_eq!(code, 0, "正常退出 supervisor 回 0");
    assert_eq!(std::fs::read_to_string(&counter).unwrap().trim(), "2", "崩潰後有拉回");
    let st = load_supervisor_state(&home).expect("狀態檔應持久化");
    assert!(st.crash_count >= 1, "crashCount={}", st.crash_count);
    assert!(st.restart_count >= 1, "restartCount={}", st.restart_count);
    assert!(!st.last_crash_reason.is_empty());
    let events = take_service_events(&home);
    assert!(
        events.iter().any(|e| e["kind"] == "service-crash-restart"),
        "崩潰重啟事件應進佇列：{:?}",
        events
    );
    // doctor 行含狀態/重啟次數/上次崩潰
    let lines = doctor_lines(&home).join("\n");
    assert!(lines.contains("supervisor"), "{}", lines);
    supervisor_env_clear();
    let _ = std::fs::remove_dir_all(&home);
}

#[cfg(unix)]
#[test]
fn supervisor_normal_exit_not_restarted_and_restart_code() {
    let _g = serial();
    supervisor_env_fast();
    // 正常退出不重啟
    let home = tmp_home("sup-normal");
    let counter = home.join("count");
    let child = home.join("child.sh");
    write_script(
        &child,
        &format!("echo x >> {}; exit 0", counter.display()),
    );
    assert_eq!(run_supervisor(&home, &child, &[], &[]), 0);
    assert_eq!(
        std::fs::read_to_string(&counter).unwrap().lines().count(),
        1,
        "exit 0 只跑一次"
    );
    // 退出碼 75 = 請求重啟（更新套用路徑）
    let home2 = tmp_home("sup-75");
    let counter2 = home2.join("count");
    let child2 = home2.join("child.sh");
    write_script(
        &child2,
        &format!(
            "n=$(cat {c} 2>/dev/null || echo 0); n=$((n+1)); echo $n > {c}; \
             if [ \"$n\" -lt 2 ]; then exit 75; fi; exit 0",
            c = counter2.display()
        ),
    );
    assert_eq!(run_supervisor(&home2, &child2, &[], &[]), 0);
    assert_eq!(std::fs::read_to_string(&counter2).unwrap().trim(), "2");
    let st = load_supervisor_state(&home2).unwrap();
    assert_eq!(st.crash_count, 0, "75 不是崩潰");
    supervisor_env_clear();
    let _ = std::fs::remove_dir_all(&home);
    let _ = std::fs::remove_dir_all(&home2);
}

#[cfg(unix)]
#[test]
fn supervisor_circuit_breaker_stops() {
    let _g = serial();
    supervisor_env_fast();
    std::env::set_var("MEOWSE_SUPERVISOR_MAX_CRASHES", "3");
    let home = tmp_home("sup-circuit");
    let counter = home.join("count");
    let child = home.join("child.sh");
    write_script(
        &child,
        &format!("echo x >> {}; exit 1", counter.display()),
    );
    let code = run_supervisor(&home, &child, &[], &[]);
    assert_eq!(code, 1, "熔斷後 supervisor 停止並回非 0");
    let runs = std::fs::read_to_string(&counter).unwrap().lines().count();
    assert_eq!(runs, 3, "連續崩潰 3 次熔斷（測試設定），實際 {}", runs);
    let st = load_supervisor_state(&home).unwrap();
    assert_eq!(st.state, "circuit-open");
    let events = take_service_events(&home);
    assert!(
        events.iter().any(|e| e["kind"] == "service-circuit-open"),
        "熔斷事件：{:?}",
        events
    );
    supervisor_env_clear();
    let _ = std::fs::remove_dir_all(&home);
}

#[cfg(unix)]
#[test]
fn supervisor_stop_request_kills_child() {
    let _g = serial();
    supervisor_env_fast();
    let home = tmp_home("sup-stop");
    let child = home.join("child.sh");
    write_script(&child, "sleep 60");
    let home2 = home.clone();
    let handle = std::thread::spawn(move || run_supervisor(&home2, &child, &[], &[]));
    // 等子程序起來後寫 stop 請求
    wait_until(
        || load_supervisor_state(&home).map(|s| s.child_pid > 0).unwrap_or(false),
        "子程序啟動",
    );
    write_request(&stop_request_path(&home), "test").unwrap();
    let code = handle.join().unwrap();
    assert_eq!(code, 0, "stop 請求後 supervisor 正常結束");
    let st = load_supervisor_state(&home).unwrap();
    assert_eq!(st.state, "stopped");
    supervisor_env_clear();
    let _ = std::fs::remove_dir_all(&home);
}

#[cfg(unix)]
#[test]
fn supervisor_update_rollback_on_fast_crash() {
    let _g = serial();
    supervisor_env_fast();
    let home = tmp_home("sup-rollback");
    // exe 目前是「新版」崩潰 script，backup 是正常 script
    let exe = home.join("meowse-bin");
    write_script(&exe, "exit 1");
    let backup = home.join("meowse-bin.bak");
    write_script(&backup, "echo old-ok; exit 0");
    save_pending_update(
        &home,
        &PendingUpdate {
            from_version: "0.13.0".into(),
            to_version: "99.0.0".into(),
            backup_path: backup.display().to_string(),
            exe_path: exe.display().to_string(),
            applied_at: util::now_ms(),
            attempted_at: 0,
        },
    )
    .unwrap();
    let code = run_supervisor(&home, &exe, &[], &[]);
    assert_eq!(code, 0, "回退舊版後正常退出");
    let exe_text = std::fs::read_to_string(&exe).unwrap();
    assert!(exe_text.contains("old-ok"), "exe 已回退舊版內容");
    assert!(load_pending_update(&home).is_none(), "pending 已清除");
    let events = take_service_events(&home);
    assert!(
        events.iter().any(|e| e["kind"] == "update-rollback"),
        "回退事件：{:?}",
        events
    );
    supervisor_env_clear();
    let _ = std::fs::remove_dir_all(&home);
}

// ---------- 更新三檔 / 下載暫存 / 套用 / 版本確認 ----------

fn fake_release_server(asset: Vec<u8>, sums: String, latest: &str) -> u16 {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let latest = latest.to_string();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let asset = asset.clone();
            let sums = sums.clone();
            let latest = latest.clone();
            std::thread::spawn(move || {
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let path = req.split_whitespace().nth(1).unwrap_or("").to_string();
                let (ctype, body): (&str, Vec<u8>) = if path.contains("/releases/latest") {
                    let v = json!({
                        "tag_name": format!("v{}", latest),
                        "html_url": "http://127.0.0.1/release",
                        "published_at": "2026-12-21T00:00:00Z",
                        "body": "fake release notes",
                        "assets": [
                            {"name": meowse::v10::platform_asset_name(),
                             "browser_download_url": format!("http://127.0.0.1:{}/dl/asset", port),
                             "size": asset.len()},
                            {"name": "SHA256SUMS.txt",
                             "browser_download_url": format!("http://127.0.0.1:{}/dl/SHA256SUMS.txt", port),
                             "size": sums.len()}
                        ]
                    });
                    ("application/json", v.to_string().into_bytes())
                } else if path == "/dl/asset" {
                    ("application/octet-stream", asset)
                } else if path == "/dl/SHA256SUMS.txt" {
                    ("text/plain", sums.into_bytes())
                } else {
                    ("text/plain", b"not found".to_vec())
                };
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    ctype,
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(&body);
            });
        }
    });
    port
}

#[test]
fn update_modes_download_stage_apply_confirm() {
    let _g = serial();
    let mut new_bin = b"\x7fELF".to_vec();
    new_bin.extend(std::iter::repeat(b'N').take(4096));
    let digest = meowse::v09::sha256_hex(&new_bin);
    let sums = format!("{}  {}\n", digest, meowse::v10::platform_asset_name());
    let rel_port = fake_release_server(new_bin.clone(), sums, "99.0.0");

    let home = tmp_home("upd");
    let exe_dir = tmp_home("upd-exe");
    let exe = exe_dir.join("meowse");
    std::fs::write(&exe, b"OLD-BINARY-CONTENT").unwrap();
    let auth = util::new_id("auth");
    std::env::set_var("MEOWSE_UPDATE_API", format!("http://127.0.0.1:{}", rel_port));
    std::env::set_var("MEOWSE_UPDATE_REPO", "fake/meowse");
    std::env::set_var("MEOWSE_UPDATE_EXE", exe.display().to_string());
    let app = App::new(home.clone(), auth.clone(), true);
    let port = start_server(app.clone());

    // 三檔模式：預設 notify、可切 download/auto、非法值拒絕
    let (_, st) = http_req(port, "GET", "/api/update", &auth, None);
    assert_eq!(st["mode"], "notify", "預設只通知：{}", st);
    assert_eq!(st["enabled"], false, "B5 每日檢查預設關：{}", st);
    http_req(port, "PUT", "/api/update", &auth, Some(json!({"enabled": true})));
    for mode in ["download", "auto", "notify"] {
        let (status, v) = http_req(port, "PUT", "/api/update", &auth, Some(json!({"mode": mode})));
        assert_eq!(status, 200, "mode {}：{}", mode, v);
        assert_eq!(v["mode"], mode);
    }
    let (status, _) = http_req(port, "PUT", "/api/update", &auth, Some(json!({"mode": "yolo"})));
    assert_ne!(status, 200, "非法 mode 應拒絕");

    // 檢查 → 下載暫存（不替換 exe）
    let (status, v) = http_req(port, "POST", "/api/update/check", &auth, Some(json!({})));
    assert_eq!(status, 200, "{}", v);
    assert_eq!(v["updateAvailable"], true);
    let (status, v) = http_req(port, "POST", "/api/update/download", &auth, Some(json!({})));
    assert_eq!(status, 200, "download：{}", v);
    assert_eq!(std::fs::read(&exe).unwrap(), b"OLD-BINARY-CONTENT", "下載不替換");
    let (_, st) = http_req(port, "GET", "/api/update", &auth, None);
    assert_eq!(st["downloaded"], true, "{}", st);
    assert_eq!(st["downloadedVersion"], "99.0.0");

    // 套用（restart=false：測試程序不能真的 exit）→ 替換 + pending
    let (status, v) = http_req(
        port,
        "POST",
        "/api/update/apply",
        &auth,
        Some(json!({"restart": false})),
    );
    assert_eq!(status, 200, "apply：{}", v);
    assert_eq!(std::fs::read(&exe).unwrap(), new_bin, "新版已替換");
    let pending = load_pending_update(&home).expect("pending 應寫入");
    assert_eq!(pending.to_version, "99.0.0");
    assert!(Path::new(&pending.backup_path).exists(), "舊版備份存在");
    let (_, st) = http_req(port, "GET", "/api/status", &auth, None);
    assert_eq!(st["service"]["update"]["pendingRestart"], true, "{}", st["service"]);
    assert_eq!(st["service"]["headline"]["kind"], "update-pending-restart");

    // 版本確認：pending.to == 目前版本時，新 App 啟動消費並通知
    save_pending_update(
        &home,
        &PendingUpdate {
            from_version: "0.13.0".into(),
            to_version: env!("CARGO_PKG_VERSION").into(),
            backup_path: pending.backup_path.clone(),
            exe_path: exe.display().to_string(),
            applied_at: util::now_ms(),
            attempted_at: util::now_ms(),
        },
    )
    .unwrap();
    // v0.15 A-4：確認延後到健康期後（測試縮短健康期）
    std::env::set_var("MEOWSE_UPDATE_HEALTHY_MS", "3000");
    let app2 = App::new(home.clone(), auth.clone(), true);
    let port2 = start_server(app2);
    assert!(load_pending_update(&home).is_some(), "健康期內 pending 保留可回退");
    wait_until(|| load_pending_update(&home).is_none(), "健康期後 pending 清除");
    std::env::remove_var("MEOWSE_UPDATE_HEALTHY_MS");
    let (_, st) = http_req(port2, "GET", "/api/update", &auth, None);
    assert_eq!(st["lastAppliedVersion"], env!("CARGO_PKG_VERSION"));
    let (_, inbox) = http_req(port2, "GET", "/api/inbox", &auth, None);
    let items = inbox.as_array().cloned().unwrap_or_default();
    assert!(
        items.iter().any(|i| i["source"] == "update-confirmed"),
        "更新確認進 Inbox：{:?}",
        items
    );

    std::env::remove_var("MEOWSE_UPDATE_API");
    std::env::remove_var("MEOWSE_UPDATE_REPO");
    std::env::remove_var("MEOWSE_UPDATE_EXE");
    let _ = std::fs::remove_dir_all(&home);
    let _ = std::fs::remove_dir_all(&exe_dir);
}

// ---------- /api/status 聚合 / health / SSE / 權限事件 / 未讀 ----------

#[test]
fn status_aggregation_health_sse_permission_events() {
    let _g = serial();
    let home = tmp_home("status");
    let auth = util::new_id("auth");
    let app = App::new(home.clone(), auth.clone(), true);
    let port = start_server(app.clone());

    // /api/health 免 token
    let (status, h) = http_req(port, "GET", "/api/health", "", None);
    assert_eq!(status, 200);
    assert_eq!(h["ok"], true);
    assert_eq!(h["version"], env!("CARGO_PKG_VERSION"));
    assert!(h["uptimeMs"].as_i64().unwrap() >= 0);

    // /api/status 聚合
    let (status, st) = http_req(port, "GET", "/api/status", &auth, None);
    assert_eq!(status, 200);
    let svc = &st["service"];
    assert_eq!(svc["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(svc["headline"]["kind"], "degraded", "v0.15 DEMO 降級進狀態列：{}", svc);
    for key in [
        "pendingApprovals",
        "subagentsRunning",
        "chatsRunning",
        "schedulesRunning",
        "patrolRunning",
        "unreadInbox",
        "update",
        "health",
        "supervised",
    ] {
        assert!(!svc[key].is_null(), "service.{} 應存在", key);
    }

    // SSE：連上先推 status，權限變更後再推
    let header_name = ["x-meowse", "token"].join("-");
    let mut sse = TcpStream::connect(("127.0.0.1", port)).unwrap();
    sse.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let req = format!(
        "GET /api/events?chat=* HTTP/1.1\r\nHost: 127.0.0.1\r\n{}: {}\r\nConnection: close\r\n\r\n",
        header_name, auth
    );
    sse.write_all(req.as_bytes()).unwrap();
    let mut reader = BufReader::new(sse.try_clone().unwrap());
    let read_status_event = |reader: &mut BufReader<TcpStream>| -> Value {
        loop {
            let mut line = String::new();
            let n = reader.read_line(&mut line).unwrap();
            assert!(n > 0, "SSE 連線中斷");
            if let Some(data) = line.trim().strip_prefix("data:") {
                let v: Value = serde_json::from_str(data.trim()).unwrap_or(json!({}));
                if v["type"] == "status" {
                    return v;
                }
            }
        }
    };
    let first = read_status_event(&mut reader);
    assert_eq!(first["service"]["headline"]["kind"], "degraded");

    // 權限變更：PUT permissions → Activity 有紀錄；SSE status 仍推送
    let (status, _) = http_req(
        port,
        "PUT",
        "/api/permissions",
        &auth,
        Some(json!({"permissions": {"connectors": {"demo-connector": "deny"}}})),
    );
    assert_eq!(status, 200);
    let (_, act) = http_req(port, "GET", "/api/activity", &auth, None);
    let acts = act["activity"].as_array().cloned().unwrap_or_default();
    assert!(
        acts.iter().any(|a| {
            a["kind"].as_str().unwrap_or("").contains("permission")
                || a["text"].as_str().unwrap_or("").contains("權限")
        }),
        "權限變更進 Activity：{:?}",
        acts.iter().take(5).collect::<Vec<_>>()
    );

    // 權限變更通知開關可關（config 持久化）
    let (status, cfg) = http_req(
        port,
        "PUT",
        "/api/config",
        &auth,
        Some(json!({"permissionNotifications": false})),
    );
    assert_eq!(status, 200, "{}", cfg);
    let (_, cfg) = http_req(port, "GET", "/api/config", &auth, None);
    assert_eq!(cfg["permissionNotifications"], false);
    let (status, _) = http_req(
        port,
        "PUT",
        "/api/config",
        &auth,
        Some(json!({"permissionNotifications": true})),
    );
    assert_eq!(status, 200);

    // 對話未讀：assistant 訊息在未開啟對話累積，開啟後清零
    let chat_id = make_chat(port, &auth, "未讀測試");
    let (status, _) = http_req(
        port,
        "POST",
        &format!("/api/chats/{}/messages", chat_id),
        &auth,
        Some(json!({"text": "你好", "mode": "fast"})),
    );
    assert_eq!(status, 200);
    wait_until(|| has_assistant(port, &auth, &chat_id), "DEMO 回覆");
    // has_assistant 開了對話（標已讀），未讀應為 0
    let (_, chats) = http_req(port, "GET", "/api/chats", &auth, None);
    let c = chats
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == chat_id)
        .unwrap()
        .clone();
    assert_eq!(c["unread"], 0, "開啟後未讀清零：{}", c);

    drop(reader);
    drop(sse);
    let _ = std::fs::remove_dir_all(&home);
}

// ---------- 免打擾閘門（服務事件通知） ----------

#[test]
fn quiet_hours_suppress_service_notifications() {
    let _g = serial();
    // desktop::notify_suppression 純閘門：總開關關 → 抑制；
    // 免打擾時段內 Info 抑制、Approval 繞過免打擾但尊重總開關
    use meowse::desktop::{notify_suppression, NotifyKind};
    // (native_enabled, cfg_notifications, quiet_hours, tz, now, kind,
    //  proactive_paused, proactive_enabled)
    let now = util::now_ms();
    let gate = |notif: bool, quiet: &str, kind: NotifyKind| {
        notify_suppression(true, notif, quiet, 480, now, kind, false, true)
    };
    assert!(gate(false, "", NotifyKind::Info).is_some());
    assert!(gate(false, "", NotifyKind::Approval).is_some(), "總開關管全部");
    assert!(
        gate(true, "00:00-23:59", NotifyKind::Info).is_some(),
        "免打擾擋一般通知"
    );
    assert!(
        gate(true, "00:00-23:59", NotifyKind::Approval).is_none(),
        "核准繞免打擾"
    );
    assert!(gate(true, "", NotifyKind::Info).is_none());
}

// ---------- 處理中仍可對話：併發不阻塞實測（附數字） ----------

#[cfg(unix)]
#[test]
fn chat_stays_responsive_while_processing() {
    let _g = serial();
    let home = tmp_home("concurrent");
    let fake = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tools/fake-pi.py");
    assert!(fake.exists());
    let wrapper = home.join("fake-pi");
    write_script(&wrapper, &format!("exec python3 \"{}\" \"$@\"", fake.display()));
    std::env::set_var("MEOWSE_PI", wrapper.display().to_string());
    let auth = util::new_id("auth");
    let app = App::new(home.clone(), auth.clone(), false);
    assert!(!app.demo, "fake-pi 應被偵測");
    std::thread::sleep(Duration::from_millis(1500));
    let port = start_server(app.clone());

    let chat_a = make_chat(port, &auth, "長任務 A");
    let chat_b = make_chat(port, &auth, "平行 B");
    let chat_c = make_chat(port, &auth, "平行 C");

    // 1) A 長任務（fake-pi slow 30s）進行中：切換/送訊息延遲
    let (status, _, ms) = timed_req(
        port,
        "POST",
        &format!("/api/chats/{}/messages", chat_a),
        &auth,
        Some(json!({"text": "[[meowse-slow]] 長任務", "mode": "fast"})),
    );
    assert_eq!(status, 200);
    println!("[併發] A 長任務送出 POST 延遲 {} ms", ms);
    std::thread::sleep(Duration::from_millis(500));

    let (status, _, ms) = timed_req(port, "GET", "/api/chats", &auth, None);
    assert_eq!(status, 200);
    println!("[併發] A 處理中 GET /api/chats 延遲 {} ms", ms);
    assert!(ms < 5000, "切換對話不應被長任務阻塞");

    let t0 = Instant::now();
    let (status, _, ms) = timed_req(
        port,
        "POST",
        &format!("/api/chats/{}/messages", chat_b),
        &auth,
        Some(json!({"text": "B 的問題", "mode": "fast"})),
    );
    assert_eq!(status, 200);
    println!("[併發] A 處理中 B 送訊息 POST 延遲 {} ms", ms);
    assert!(ms < 5000);
    wait_until(|| has_assistant(port, &auth, &chat_b), "B 回覆完成");
    println!(
        "[併發] B 從送出到完成 {} ms（A 仍在跑）",
        t0.elapsed().as_millis()
    );
    let (_, chats) = http_req(port, "GET", "/api/chats", &auth, None);
    let a_running = chats
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == chat_a)
        .map(|c| c["running"] == true)
        .unwrap_or(false);
    assert!(a_running, "B 完成時 A 應仍在處理中（平行 session）");

    // 狀態列顯示對話處理中
    let (_, st) = http_req(port, "GET", "/api/status", &auth, None);
    println!(
        "[併發] 狀態列 headline={} chatsRunning={}",
        st["service"]["headline"]["label"], st["service"]["chatsRunning"]
    );
    assert!(st["service"]["chatsRunning"].as_u64().unwrap() >= 1);

    // 2) 同對話 steer 插話 + followUp 排隊：POST 立即回（fire）
    let (status, v, ms) = timed_req(
        port,
        "POST",
        &format!("/api/chats/{}/messages", chat_a),
        &auth,
        Some(json!({"text": "插話：改做別的", "mode": "fast", "behavior": "steer"})),
    );
    assert_eq!(status, 200, "steer：{}", v);
    println!("[併發] A 執行中 steer POST 延遲 {} ms routed={}", ms, v["routed"]);
    assert!(ms < 5000);
    let (status, v, ms) = timed_req(
        port,
        "POST",
        &format!("/api/chats/{}/messages", chat_a),
        &auth,
        Some(json!({"text": "排隊：接著做這件", "mode": "fast", "behavior": "followUp"})),
    );
    assert_eq!(status, 200, "followUp：{}", v);
    println!("[併發] A 執行中 followUp POST 延遲 {} ms routed={}", ms, v["routed"]);
    assert!(ms < 5000);

    // 3) 同時多對話：C 送訊息在 A+B 之外平行完成
    let t0 = Instant::now();
    let (status, _, ms) = timed_req(
        port,
        "POST",
        &format!("/api/chats/{}/messages", chat_c),
        &auth,
        Some(json!({"text": "C 的問題", "mode": "fast"})),
    );
    assert_eq!(status, 200);
    wait_until(|| has_assistant(port, &auth, &chat_c), "C 回覆完成");
    println!(
        "[併發] C POST {} ms、完成總計 {} ms（A 仍在跑）",
        ms,
        t0.elapsed().as_millis()
    );

    // 4) 背景排程觸發時前景不受影響
    let (status, sched) = http_req(
        port,
        "POST",
        "/api/schedules",
        &auth,
        Some(json!({
            "name": "背景慢排程", "prompt": "[[meowse-slow]] 排程長任務",
            "kind": "cron", "expr": "0 9 * * *", "target": "inbox", "mode": "fast"
        })),
    );
    assert_eq!(status, 200, "建排程：{}", sched);
    let sched_id = sched["id"].as_str().unwrap().to_string();
    let (status, _, ms) = timed_req(
        port,
        "POST",
        &format!("/api/schedules/{}/run", sched_id),
        &auth,
        Some(json!({})),
    );
    assert_eq!(status, 200);
    println!("[併發] 背景排程 run POST 延遲 {} ms（立即回）", ms);
    assert!(ms < 5000);
    let before = chat_messages(port, &auth, &chat_b)
        .iter()
        .filter(|m| m["role"] == "assistant")
        .count();
    let t0 = Instant::now();
    let (status, _, ms) = timed_req(
        port,
        "POST",
        &format!("/api/chats/{}/messages", chat_b),
        &auth,
        Some(json!({"text": "排程跑的時候問 B", "mode": "fast"})),
    );
    assert_eq!(status, 200);
    println!("[併發] 背景排程中前景 B POST 延遲 {} ms", ms);
    assert!(ms < 5000);
    wait_until(
        || {
            chat_messages(port, &auth, &chat_b)
                .iter()
                .filter(|m| m["role"] == "assistant")
                .count()
                > before
        },
        "前景 B 第二則回覆",
    );
    println!("[併發] 前景 B 完成總計 {} ms", t0.elapsed().as_millis());

    // 5) 核准卡等待時其他對話可用
    let chat_d = make_chat(port, &auth, "核准 D");
    let (status, _) = http_req(
        port,
        "POST",
        &format!("/api/chats/{}/messages", chat_d),
        &auth,
        Some(json!({"text": "做一件危險的事 danger", "mode": "fast"})),
    );
    assert_eq!(status, 200);
    let mut help_id = String::new();
    wait_until(
        || {
            let (_, st) = http_req(port, "GET", "/api/status", &auth, None);
            if st["service"]["pendingApprovals"].as_u64().unwrap_or(0) >= 1 {
                let (_, ap) = http_req(port, "GET", "/api/approvals", &auth, None);
                if let Some(first) = ap["pending"].as_array().and_then(|a| a.first()) {
                    help_id = first["id"].as_str().unwrap_or("").to_string();
                }
                true
            } else {
                false
            }
        },
        "核准卡出現",
    );
    let (_, st) = http_req(port, "GET", "/api/status", &auth, None);
    println!(
        "[併發] 核准等待中 headline={} pendingApprovals={}",
        st["service"]["headline"]["label"], st["service"]["pendingApprovals"]
    );
    assert_eq!(st["service"]["headline"]["kind"], "approval");
    let before = chat_messages(port, &auth, &chat_c)
        .iter()
        .filter(|m| m["role"] == "assistant")
        .count();
    let t0 = Instant::now();
    let (status, _, ms) = timed_req(
        port,
        "POST",
        &format!("/api/chats/{}/messages", chat_c),
        &auth,
        Some(json!({"text": "核准等待時問 C", "mode": "fast"})),
    );
    assert_eq!(status, 200);
    println!("[併發] 核准等待中 C POST 延遲 {} ms", ms);
    assert!(ms < 5000);
    wait_until(
        || {
            chat_messages(port, &auth, &chat_c)
                .iter()
                .filter(|m| m["role"] == "assistant")
                .count()
                > before
        },
        "核准等待中 C 回覆",
    );
    println!("[併發] 核准等待中 C 完成總計 {} ms", t0.elapsed().as_millis());

    // 收尾：拒絕核准、刪長任務對話（kill session，避免 orphan）
    if !help_id.is_empty() {
        let _ = http_req(
            port,
            "POST",
            "/api/help",
            &auth,
            Some(json!({"chatId": chat_d, "helpId": help_id, "confirmed": false})),
        );
    }
    let _ = http_req(port, "DELETE", &format!("/api/chats/{}", chat_a), &auth, None);
    let _ = http_req(port, "DELETE", &format!("/api/chats/{}", chat_d), &auth, None);
    std::env::remove_var("MEOWSE_PI");
    let _ = std::fs::remove_dir_all(&home);
}

// ---------- 精巧通知：分級路由 / 合併去重 / 逐類開關 / 核准提醒 ----------

#[test]
fn notify_routing_levels_and_channels() {
    // 類別歸類
    assert_eq!(notify_category("approval:help-1"), "approval");
    assert_eq!(notify_category("schedule"), "schedule");
    assert_eq!(notify_category("patrol"), "patrol");
    assert_eq!(notify_category("feed"), "feed");
    assert_eq!(notify_category("ideas"), "ideas");
    assert_eq!(notify_category("update"), "update");
    assert_eq!(notify_category("service"), "system");
    assert_eq!(notify_category("permissions"), "system");
    // 等級
    assert_eq!(notify_level("approval", "approval:x", "核准？"), "interrupt");
    assert_eq!(notify_level("system", "service", "服務崩潰重啟"), "interrupt");
    assert_eq!(notify_level("system", "permissions", "權限已變更"), "normal");
    assert_eq!(notify_level("schedule", "schedule", "排程完成"), "normal");
    assert_eq!(notify_level("patrol", "patrol", "巡邏完成"), "quiet");
    assert_eq!(notify_level("feed", "feed", "新帖"), "quiet");
    // 管道：interrupt 免打擾仍打斷；normal 免打擾只累積；quiet 永不打擾
    let c = notify_channels("interrupt", true, true, true, false);
    assert_eq!(c["desktop"], true);
    assert_eq!(c["ntfy"], true);
    let c = notify_channels("normal", true, true, true, false);
    assert_eq!(c["desktop"], false);
    assert_eq!(c["inbox"], true);
    assert_eq!(c["badge"], true);
    let c = notify_channels("normal", true, true, false, false);
    assert_eq!(c["toast"], true);
    let c = notify_channels("quiet", true, true, false, false);
    assert_eq!(c["toast"], false);
    assert_eq!(c["desktop"], false);
    assert_eq!(c["inbox"], true);
    // 總開關/逐類關閉：只累積不打擾（連 interrupt 也停，但可查）
    let c = notify_channels("interrupt", false, true, false, false);
    assert_eq!(c["desktop"], false);
    assert_eq!(c["inbox"], true);
    assert_eq!(c["statusLine"], true);
    let c = notify_channels("interrupt", true, false, false, false);
    assert_eq!(c["ntfy"], false);
    // 合併窗：失敗拉長防洗版
    assert_eq!(coalesce_window_ms("normal", "排程執行失敗"), 300_000);
    assert_eq!(coalesce_window_ms("interrupt", "核准？"), 30_000);
    assert_eq!(coalesce_window_ms("normal", "排程完成"), 60_000);
}

#[test]
fn notify_category_toggle_and_toast_coalesce() {
    let _g = serial();
    let home = tmp_home("notify-cat");
    let auth = util::new_id("auth");
    let app = App::new(home.clone(), auth.clone(), true);
    let port = start_server(app.clone());

    // 逐類開關持久化（缺鍵=開）
    let (status, _) = http_req(
        port, "PUT", "/api/config", &auth,
        Some(json!({"notifyCategories": {"patrol": false, "feed": false}})),
    );
    assert_eq!(status, 200);
    let (_, cfg) = http_req(port, "GET", "/api/config", &auth, None);
    assert_eq!(cfg["notifyCategories"]["patrol"], false);
    assert_eq!(cfg["notifyCategories"]["feed"], false);
    assert!(cfg["notifyCategories"]["approval"].is_null(), "缺鍵視為開");

    // 先關免打擾，排程完成通知才會跳 toast（免打擾只進 Inbox 是設計）
    let _ = http_req(port, "PUT", "/api/config", &auth,
        Some(json!({"quietHours": ""})));
    // toast 合併：同訊息短時間多次只留一筆歷史、count 累計
    // （同一排程連跑兩次完成的 notify）
    let (status, sched) = http_req(
        port, "POST", "/api/schedules", &auth,
        Some(json!({"name": "合併測試排程", "prompt": "做事",
                    "kind": "cron", "expr": "0 9 * * *", "target": "inbox",
                    "mode": "fast"})),
    );
    assert_eq!(status, 200, "{}", sched);
    let sched_id = sched["id"].as_str().unwrap().to_string();
    for _ in 0..2 {
        let _ = http_req(
            port, "POST", &format!("/api/schedules/{}/run", sched_id), &auth,
            Some(json!({})),
        );
        wait_until(
            || {
                let (_, act) = http_req(port, "GET", "/api/activity", &auth, None);
                act["notifications"].as_array().map(|a| {
                    a.iter().any(|n| n["message"].as_str().unwrap_or("")
                        .contains("合併測試排程"))
                }).unwrap_or(false)
            },
            "排程完成通知",
        );
        // 等排程真的跑完再跑第二次（v0.15 延遲地板消失後需明確同步）
        wait_until(
            || {
                let (_, st) = http_req(port, "GET", "/api/status", &auth, None);
                st["service"]["schedulesRunning"].as_u64().unwrap_or(1) == 0
            },
            "排程跑完",
        );
        std::thread::sleep(Duration::from_millis(300));
    }
    let (_, act) = http_req(port, "GET", "/api/activity", &auth, None);
    let notes = act["notifications"].as_array().cloned().unwrap_or_default();
    let hits: Vec<&Value> = notes
        .iter()
        .filter(|n| n["message"].as_str().unwrap_or("").contains("合併測試排程"))
        .collect();
    assert_eq!(hits.len(), 1, "同訊息合併成一筆歷史：{:?}", notes);
    assert!(hits[0]["count"].as_i64().unwrap() >= 2, "count 累計：{}", hits[0]);
    assert_eq!(hits[0]["category"], "schedule");
    let _ = std::fs::remove_dir_all(&home);
}

#[cfg(unix)]
#[test]
fn approval_reminder_and_category_off_still_visible() {
    let _g = serial();
    let home = tmp_home("notify-approval");
    let fake = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tools/fake-pi.py");
    let wrapper = home.join("fake-pi");
    write_script(&wrapper, &format!("exec python3 \"{}\" \"$@\"", fake.display()));
    std::env::set_var("MEOWSE_PI", wrapper.display().to_string());
    std::env::set_var("MEOWSE_APPROVAL_REMIND_MS", "400");
    std::env::set_var("MEOWSE_APPROVAL_TIMEOUT_MS", "2500");
    let auth = util::new_id("auth");
    let app = App::new(home.clone(), auth.clone(), false);
    std::thread::sleep(Duration::from_millis(1500));
    let port = start_server(app.clone());

    // 核准類別關閉：不打擾桌面/ntfy，但卡片/狀態列/Inbox 照樣可見
    let (status, _) = http_req(
        port, "PUT", "/api/config", &auth,
        Some(json!({"notifyCategories": {"approval": false}})),
    );
    assert_eq!(status, 200);
    let chat_id = make_chat(port, &auth, "核准提醒測試");
    let (status, _) = http_req(
        port, "POST", &format!("/api/chats/{}/messages", chat_id), &auth,
        Some(json!({"text": "做一件危險的事 danger", "mode": "fast"})),
    );
    assert_eq!(status, 200);
    wait_until(
        || {
            let (_, st) = http_req(port, "GET", "/api/status", &auth, None);
            st["service"]["pendingApprovals"].as_u64().unwrap_or(0) >= 1
                && st["service"]["headline"]["kind"] == "approval"
        },
        "核准卡出現且狀態列顯示",
    );
    // 不回答：提醒節奏觸發（歷史出現「還在等你」），逾時自動 deny 完成
    wait_until(
        || {
            let (_, act) = http_req(port, "GET", "/api/activity", &auth, None);
            act["notifications"]
                .as_array()
                .map(|a| {
                    a.iter().any(|n| {
                        n["message"].as_str().unwrap_or("").contains("還在等你")
                    })
                })
                .unwrap_or(false)
        },
        "核准逾時提醒",
    );
    // 提醒後回答 deny，對話完成（extension 卡無 Meowse 端逾時）
    let (_, ap) = http_req(port, "GET", "/api/approvals", &auth, None);
    let help_id = ap["pending"].as_array().and_then(|a| a.first())
        .map(|h| h["id"].as_str().unwrap_or("").to_string()).unwrap_or_default();
    assert!(!help_id.is_empty());
    let _ = http_req(port, "POST", "/api/help", &auth,
        Some(json!({"chatId": chat_id, "helpId": help_id, "confirmed": false})));
    wait_until(|| has_assistant(port, &auth, &chat_id), "deny 後回覆完成");
    let (_, inbox) = http_req(port, "GET", "/api/inbox", &auth, None);
    let items = inbox.as_array().cloned().unwrap_or_default();
    assert!(
        items.iter().any(|i| i["source"].as_str().unwrap_or("").starts_with("approval")),
        "核准類別關閉仍落 Inbox 可查：{:?}",
        items.iter().take(3).collect::<Vec<_>>()
    );
    std::env::remove_var("MEOWSE_PI");
    std::env::remove_var("MEOWSE_APPROVAL_REMIND_MS");
    std::env::remove_var("MEOWSE_APPROVAL_TIMEOUT_MS");
    let _ = std::fs::remove_dir_all(&home);
}
