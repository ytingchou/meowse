//! v0.23.1 子任務 C：同類問題獵殺——意外副作用 + 狀態殘留回歸。
//! 背景實機 bug：點設定開新 Chrome 空視窗（doctor 探版本 spawn）、
//! 對話處理完仍顯示處理中（pending rAF 重建泡泡），v0.22.3 已修。
//! 本檔把同類問題變成檢查（AGENTS：糾正先變檢查）：
//! 1) 黑箱 spawn 計數：唯讀 GET（設定/狀態/doctor）不可反覆 spawn 外部程式。
//! 2) 唯讀 GET 不可寫檔（第二輪與第一輪後 home 快照相同）。
//! 3) 前端狀態殘留守衛（assets 原始碼斷言，同既有測試風格）。
//! 4) 後端待 coordinator 修的紅燈檢查（排程 running 登記、OAuth pending
//!    清除、刪對話清核准卡）——修好前預期 fail，見
//!    docs/side-effect-state-audit.zh-TW.md。
//! 硬規則：auth 值執行期產生，測試不含假 credentials 字面量。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use meowse::app::App;
use meowse::http::{Request, Response};
use meowse::util;
use serde_json::json;

static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn auth() -> String {
    util::new_id("auth")
}

fn temp_home(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("meowse-v231-{}-{}", tag, util::new_id("t")));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn req(method: &str, path: &str, presented: &str) -> Request {
    let mut headers = HashMap::new();
    headers.insert("x-meowse-token".to_string(), presented.to_string());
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

fn status_of(resp: Response) -> u16 {
    match resp {
        Response::Bytes { status, .. } => status,
        Response::Sse(_) => 0,
    }
}

/// 假執行檔：被 spawn 一次就在 count 檔加一行（Unix）；Windows 回 None 跳過。
#[cfg(unix)]
fn fake_exe(home: &Path, name: &str, stdout_line: &str) -> (PathBuf, PathBuf) {
    use std::os::unix::fs::PermissionsExt;
    let count = home.join(format!("{}.spawns", name));
    let fake = home.join(name);
    std::fs::write(
        &fake,
        format!(
            "#!/bin/sh\necho spawn >> {}\necho {}\n",
            count.display(),
            stdout_line
        ),
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    (fake, count)
}

fn spawn_count(count: &Path) -> usize {
    std::fs::read_to_string(count)
        .map(|s| s.lines().count())
        .unwrap_or(0)
}

/// 設定頁每次渲染都打 GET /api/v11/settings（含 voice 狀態）與
/// GET /api/voice/status；whisper 類型偵測（--help spawn）必須快取，
/// 不可每看一次設定就 spawn 一次外部程式（同 doctor 探版本同類）。
/// 【紅燈待 coordinator 修】目前 voice_status 每次都 spawn。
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
fn settings_get_does_not_respawn_whisper_probe() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let home = temp_home("voice");
    #[cfg(unix)]
    let (fake, count) = fake_exe(&home, "fake-whisper", "whisper.cpp -otxt");
    #[cfg(not(unix))]
    let (fake, count) = (home.join("fake-whisper"), home.join("fake-whisper.spawns"));
    std::fs::write(
        home.join("v11-settings.json"),
        json!({"voice": {"whisperPath": fake.display().to_string()}}).to_string(),
    )
    .unwrap();
    let token = auth();
    let app = App::new(home.clone(), token.clone(), true);
    for _ in 0..3 {
        assert_eq!(status_of(app.handle(req("GET", "/api/v11/settings", &token))), 200);
    }
    for _ in 0..2 {
        assert_eq!(status_of(app.handle(req("GET", "/api/voice/status", &token))), 200);
    }
    let n = spawn_count(&count);
    assert!(
        n <= 1,
        "唯讀設定 GET 連打 5 次 spawn whisper 探測 {} 次，應快取只探一次",
        n
    );
    let _ = std::fs::remove_dir_all(&home);
}

/// doctor/status/browser 唯讀 GET 共用快取偵測（v0.22.3 已修，防回歸）：
/// 連打多次最多 spawn 一次瀏覽器探版本（Windows 應為 0）。
#[test]
fn doctor_and_status_gets_share_cached_browser_detection() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    if std::env::var("MEOWSE_BROWSER")
        .map(|v| !v.trim().is_empty())
        .unwrap_or(false)
    {
        eprintln!("skip: MEOWSE_BROWSER 已設定");
        return;
    }
    let home = temp_home("browser");
    #[cfg(unix)]
    let (fake, count) = fake_exe(&home, "fake-chrome", "FakeChrome 1.0");
    #[cfg(not(unix))]
    let (fake, count) = (home.join("fake-chrome"), home.join("fake-chrome.spawns"));
    std::fs::write(
        home.join("browser.json"),
        json!({"browserPath": fake.display().to_string()}).to_string(),
    )
    .unwrap();
    let token = auth();
    let app = App::new(home.clone(), token.clone(), true);
    for path in [
        "/api/doctor",
        "/api/status",
        "/api/browser",
        "/api/doctor",
        "/api/browser",
    ] {
        assert_eq!(status_of(app.handle(req("GET", path, &token))), 200, "{}", path);
    }
    let n = spawn_count(&count);
    assert!(n <= 1, "doctor/status/browser GET 連打 spawn 瀏覽器 {} 次", n);
    let _ = std::fs::remove_dir_all(&home);
}

fn snapshot(home: &Path) -> Vec<(String, u64, String)> {
    fn walk(dir: &Path, base: &Path, out: &mut Vec<(String, u64, String)>) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, base, out);
            } else if let Ok(bytes) = std::fs::read(&p) {
                // 內容 hash 用長度+簡易 FNV，避免引入依賴
                let mut h: u64 = 0xcbf29ce484222325;
                for b in &bytes {
                    h ^= *b as u64;
                    h = h.wrapping_mul(0x100000001b3);
                }
                out.push((
                    p.strip_prefix(base).unwrap().display().to_string(),
                    bytes.len() as u64,
                    format!("{:016x}", h),
                ));
            }
        }
    }
    let mut out = Vec::new();
    walk(home, home, &mut out);
    out.sort();
    out
}

/// 唯讀 GET 不可寫檔：暖機一輪後，第二輪同樣 GET 的 home 快照須不變
/// （設定/狀態頁只是「看」，不該默默寫入/刪除/搬移任何檔案）。
#[test]
fn readonly_gets_do_not_write_files() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let home = temp_home("readonly");
    let token = auth();
    let app: Arc<App> = App::new(home.clone(), token.clone(), true);
    let paths = [
        "/api/status",
        "/api/config",
        "/api/doctor",
        "/api/browser",
        "/api/mcp",
        "/api/network",
        "/api/overview",
        "/api/chats",
        "/api/schedules",
        "/api/v11/settings",
        "/api/v12/settings",
        "/api/update",
        "/api/desktop",
    ];
    for p in paths {
        assert_eq!(status_of(app.handle(req("GET", p, &token))), 200, "暖機 {}", p);
    }
    let before = snapshot(&home);
    for p in paths {
        assert_eq!(status_of(app.handle(req("GET", p, &token))), 200, "{}", p);
    }
    let after = snapshot(&home);
    assert_eq!(
        before, after,
        "唯讀 GET 第二輪改變了 home 檔案（寫入/刪除副作用）"
    );
    let _ = std::fs::remove_dir_all(&home);
}

fn read_repo(rel: &str) -> String {
    std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(rel)).unwrap()
}

/// app 層原始碼（拆模組前後都涵蓋：src/app.rs + src/app/*.rs）
fn app_source() -> String {
    let mut s = read_repo("src/app.rs");
    // Phase3：子模組再拆子目錄，遞迴收集 .rs（守衛意圖不變）
    fn walk(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
        if let Ok(rd) = std::fs::read_dir(dir) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() { walk(&p, out); }
                else if p.extension().map(|e| e == "rs").unwrap_or(false) { out.push(p); }
            }
        }
    }
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/app");
    let mut names = Vec::new();
    walk(&dir, &mut names);
    names.sort();
    for p in names {
        s.push_str(&std::fs::read_to_string(&p).unwrap_or_default());
    }
    s
}

/// 前端狀態殘留守衛（本輪已修，防回歸）。
#[test]
fn frontend_state_residue_guards_present() {
    let html = assets_text();
    // 核准卡只進自己的對話 + 重繪後重新綁定（串話/死按鈕）
    assert!(
        html.contains("if(!h.chatId||h.chatId===state.chatId)"),
        "renderMessages 未過濾核准卡所屬對話"
    );
    assert!(html.contains("bindResume();bindHelpCards();"), "重繪後未綁核准卡");
    // 快速切換對話/清單競態序號
    assert!(html.contains("if(seq!==chatSeq)return"), "openChat 缺競態守衛");
    assert!(html.contains("if(seq!==chatsSeq)return"), "loadChats 缺競態守衛");
    // 插話/排隊送出失敗不可清掉還在跑的那輪
    assert!(html.contains("if(!wasRunning){clearStreamBubble();setRunning(false)}"));
    // done/error/停止清佇列列
    assert!(html.matches("renderQueue(null)").count() >= 3, "佇列列殘留守衛不足");
    // 外部 markdown 圖片不自動載入（渲染即連外網 = 意外副作用）
    assert!(
        !html.contains("loading=\"lazy\" decoding=\"async\" data-zoom"),
        "外部圖片仍自動載入"
    );
    assert!(html.contains("loadExternalImage"), "缺點擊載入外部圖片");
    // busy：lastTrigger 消費後清空 + 還原原 disabled
    assert!(html.contains("const trigger=lastTrigger;lastTrigger=null;"));
    assert!(html.contains("busyWasDisabled"));
    // OAuth 先開空白分頁再 await（避免彈出封鎖後 pending 殘留）
    assert!(html.contains("const win=openExternal(\"about:blank\",\"_blank\");\n    try{\n      const r=await post(`/api/v12/mcp/"));
    // 檔案選擇取消要 resolve，不懸掛
    assert!(html.contains("input.oncancel=()=>resolve(null);"));
    // 語音訊息綁錄音開始時的對話，不綁上傳當下
    assert!(html.contains("const recChatId=state.chatId"));
}

/// 排程所有觸發路徑都要登記 sched_running（v0.23.1 B2 已修）：
/// 登記收斂到 execute_schedule_opts 入口 RAII guard——所有 spawn
/// 路徑（定時/手動/agent/hook/解除阻擋/補跑）都經此入口，claim
/// 失敗（已在跑）第二份不重疊，Drop 必清除（含 panic/early return）。
#[test]
fn every_schedule_spawn_registers_running() {
    let src = app_source();
    assert!(src.contains("struct SchedRunningGuard"), "缺 RAII guard");
    assert!(src.contains("impl Drop for SchedRunningGuard"), "guard 缺 Drop 清除");
    let entry = src.split("pub fn execute_schedule_opts").nth(1).unwrap_or("");
    let head: String = entry.chars().take(600).collect();
    assert!(
        head.contains("SchedRunningGuard::claim"),
        "execute_schedule_opts 入口未 claim 登記"
    );
    // 清理只在 guard Drop 一處（spawn 呼叫點不再各自登記/清理）
    assert_eq!(
        src.matches(".retain(|x| x != &self.id)").count(), 1,
        "sched_running 清理未收斂到 guard Drop"
    );
}

/// OAuth 完成/失敗後 pending 必須清除，
/// 不可永遠停在「等待/結果」狀態（oauth_pending 只 insert 不 remove）。
#[test]
fn oauth_pending_is_cleared_after_finish() {
    let src = app_source();
    assert!(
        src.contains("oauth_pending") && (src.contains("oauth_pending.lock()") || src.contains("oauth_pending.lock_recover()")) ,
        "找不到 oauth_pending"
    );
    let removes = src.matches("oauth_pending").count();
    assert!(
        src.contains(".remove(&server_name)") || src.contains("oauth_pending.lock().unwrap_or_else(|e| e.into_inner()).remove") || src.contains("oauth_pending.lock_recover().remove"),
        "oauth_pending 從未 remove（共 {} 處引用），完成後狀態殘留",
        removes
    );
}

/// 刪除對話要一併清該對話的待核准卡，
/// 否則 pending_helps 殘留、badge 計數不歸零、waiter 等到逾時。
#[test]
fn delete_chat_clears_pending_helps() {
    let src = app_source();
    let del = src
        .split("DELETE\", [\"api\", \"chats\", id]")
        .nth(1)
        .unwrap_or("")
        .split("POST\", [\"api\", \"chats\", id, \"messages\"]")
        .next()
        .unwrap_or("");
    assert!(
        del.contains("pending_helps"),
        "刪對話未清 pending_helps，核准卡/badge 殘留"
    );
}
