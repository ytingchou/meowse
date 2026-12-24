// v0.23 層2：clippy deny 清單（見 repo 根 clippy.toml，零命中實測後才加）。
#![deny(clippy::disallowed_methods, clippy::disallowed_macros, clippy::dbg_macro, clippy::todo, clippy::unimplemented)]
use std::io::Write;
use std::sync::Arc;

use meowse::app::{App, VERSION};
use meowse::http::{self, Request, Response};
use meowse::browser;
use meowse::desktop;
use meowse::mcp;
use meowse::pi;
use meowse::util;

fn print_help() {
    println!(
        "Meowse（喵斯）v{} — Rust + Pi Coding Agent 本地個人助理\n\n\
         用法：\n  meowse [--port N] [--bind 位址] [--no-open] [--demo] 啟動 server 並開瀏覽器（預設綁 0.0.0.0 區網可達、隨機 token 保護；--bind 127.0.0.1 只限本機；預設 supervisor 監控，崩潰自動重啟）\n  \
         meowse --no-supervisor                   不用 supervisor 直接啟動（崩潰不自動重啟）\n  \
         meowse status [--json]                   服務狀態（supervisor/版本/核准/子代理/排程/更新聚合）\n  \
         meowse stop                              停止服務（supervisor 不重啟）\n  \
         meowse restart                           重啟服務（supervisor 帶起新程序）\n  \
         meowse doctor                            檢查 Pi / 模型 / 資料目錄 / 埠 / supervisor\n  \
         meowse ask \"問題\" [--deep|--fast]        一次性 prompt，串流輸出到終端\n  \
         meowse export [路徑] [--encrypt]         匯出備份（--encrypt 用環境變數 MEOWSE_BACKUP_PASSPHRASE 加密）\n  \
         meowse import <路徑>                     從備份還原（加密備份同上環境變數給密碼）\n  \
         meowse install-extension                 安裝核准閘門 + MCP + 瀏覽器 + 排程/記憶工具 extension 到 ~/.pi/agent/extensions/\n  \
         meowse uninstall-extension               移除四個 meowse-*.ts extension（agent 每句出錯/無輸出時先移除驗證是否 extension 引起）\n  \
         meowse mcp list                          列出公司內 MCP server 與狀態\n  \
         meowse mcp test <name>                   測試連線並列工具\n  \
         meowse mcp tools <name>                  列某 server 工具與權限\n  \
         meowse mcp call <name> <tool> '<json>'   呼叫工具（寫入類需 --yes）\n  \
         meowse browser status                    本機瀏覽器狀態（Chrome/Edge、CDP、分頁）\n  \
         meowse browser open <url> [--headless]   開啟網頁（預設 headed 可見視窗）\n  \
         meowse browser extract                   擷取目前頁面文字與元素\n  \
         meowse browser screenshot                截圖存 Library\n  \
         meowse browser close                     關閉瀏覽器（登入狀態保留在獨立 profile）\n  \
         meowse autostart on|off|status           開機自動啟動（Windows HKCU Run / Linux XDG autostart）\n  \
         meowse quick-chat [--start]              開啟/聚焦 Quick chat（Wayland 自訂快捷鍵綁此指令）\n  \
         meowse notify <標題> <內容> [--approval] 送原生通知（受免打擾設定管制）\n  \
         meowse update [--check]                  檢查 GitHub 最新版；無 --check 時下載+校驗 checksum+備份替換並請求服務重啟（失敗自動回退）\n  \
         meowse --version                         版本\n\n\
         環境變數：MEOWSE_HOME（資料目錄）、MEOWSE_PI（pi 路徑）、MEOWSE_PORT、MEOWSE_BIND（主 server 綁定位址，預設 0.0.0.0；設 127.0.0.1 只限本機）、MEOWSE_TOKEN、MEOWSE_DEMO=1、MEOWSE_BROWSER（Chrome/Edge 路徑）",
        VERSION
    );
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let home = util::home_dir();
    let force_demo = std::env::var("MEOWSE_DEMO").map(|v| v == "1").unwrap_or(false)
        || args.iter().any(|a| a == "--demo");
    let token = match std::env::var("MEOWSE_TOKEN") {
        Ok(t) if !t.trim().is_empty() => t,
        _ => match util::random_token_result() {
            Ok(t) => t,
            Err(e) => {
                eprintln!("[meowse] 無法取得 OS 強亂數（{}），拒絕以弱亂數啟動。", e);
                std::process::exit(1);
            }
        },
    };

    match args.first().map(|s| s.as_str()) {
        Some("--version") | Some("-V") | Some("version") => println!("meowse {}", VERSION),
        Some("--help") | Some("-h") | Some("help") => print_help(),
        Some("doctor") => doctor(&home),
        Some("status") => status_cli(&home, args.iter().any(|a| a == "--json")),
        Some("stop") => {
            match meowse::v14::write_request(&meowse::v14::stop_request_path(&home), "cli-stop") {
                Ok(()) => println!("已送出停止請求：服務將正常退出，supervisor 不會重啟（若服務未執行，下次啟動會忽略此陳舊請求）。"),
                Err(e) => { eprintln!("送出停止請求失敗：{}", e); std::process::exit(1); }
            }
        }
        Some("restart") => {
            match meowse::v14::write_request(&meowse::v14::restart_request_path(&home), "cli-restart") {
                Ok(()) => println!("已送出重啟請求：supervisor 將重新啟動服務（若以 --no-supervisor 執行則不會自動重啟）。"),
                Err(e) => { eprintln!("送出重啟請求失敗：{}", e); std::process::exit(1); }
            }
        }
        Some("ask") => {
            let mode = if args.iter().any(|a| a == "--deep") {
                "deep"
            } else if args.iter().any(|a| a == "--fast") {
                "fast"
            } else {
                "auto"
            };
            let text: Vec<&str> = args[1..]
                .iter()
                .map(|s| s.as_str())
                .filter(|a| !a.starts_with("--"))
                .collect();
            if text.is_empty() {
                eprintln!("用法：meowse ask \"問題\" [--deep|--fast]");
                std::process::exit(2);
            }
            let app = App::new(home, token, force_demo);
            if app.demo {
                eprintln!("示範模式：還沒接上 Pi，回答不是真的（找不到 Pi 或指定 --demo）：echo agent，非真 Pi。跑 `meowse doctor` 看修法。");
            }
            start_ephemeral_api(&app);
            // 等模型探測完成（最多 5 秒）再路由
            std::thread::sleep(std::time::Duration::from_millis(300));
            match app.run_oneshot_ctx(&text.join(" "), mode, false, "") {
                Ok((out, steps)) => {
                    if !steps.is_empty() {
                        eprintln!("（已完成 {} 個步驟）", steps.len());
                    }
                    println!("{}", out);
                }
                Err(e) => {
                    eprintln!("失敗：{}", e);
                    std::process::exit(1);
                }
            }
        }
        Some("export") => {
            let app = App::new(home.clone(), token, force_demo);
            let encrypt = args.iter().any(|a| a == "--encrypt");
            let exported = app.export_json().and_then(|plain| {
                if encrypt {
                    let pass = std::env::var("MEOWSE_BACKUP_PASSPHRASE").map_err(|_| {
                        "--encrypt 需要環境變數 MEOWSE_BACKUP_PASSPHRASE（密碼不寫進指令列/不落盤）".to_string()
                    })?;
                    meowse::v11::encrypt_backup(&plain, &pass)
                } else {
                    Ok(plain)
                }
            });
            match exported {
                Ok(content) => {
                    let path = args.iter().skip(1).find(|a| !a.starts_with("--")).cloned().unwrap_or_else(|| {
                        format!("meowse-backup{}.json",
                            if encrypt { "-encrypted" } else { "" })
                    });
                    match std::fs::write(&path, &content) {
                        Ok(()) => println!("已匯出備份：{}（{} bytes）", path, content.len()),
                        Err(e) => {
                            eprintln!("寫入失敗：{}", e);
                            std::process::exit(1);
                        }
                    }
                }
                Err(e) => {
                    eprintln!("匯出失敗：{}", e);
                    std::process::exit(1);
                }
            }
        }
        Some("import") => {
            let path = match args.get(1) {
                Some(p) => p.clone(),
                None => {
                    eprintln!("用法：meowse import <備份檔>");
                    std::process::exit(2);
                }
            };
            let content = std::fs::read_to_string(&path).unwrap_or_else(|e| {
                eprintln!("讀不到備份檔：{}", e);
                std::process::exit(1);
            });
            let app = App::new(home, token, force_demo);
            let pass = std::env::var("MEOWSE_BACKUP_PASSPHRASE").unwrap_or_default();
            match app.import_any(&content, &pass) {
                Ok(v) => println!("已還原備份：workspace 檔案 {} 個（還原前的現況已另存 {}）",
                    v["restoredFiles"], v["backupBeforeImport"].as_str().unwrap_or("backup-before-import-*.json")),
                Err(e) => {
                    eprintln!("還原失敗：{}", e);
                    std::process::exit(1);
                }
            }
        }
        Some("uninstall-extension") => {
            let dir = meowse::v162::extension_dir();
            let (lines, removed, failed) = meowse::v162::uninstall_extensions(&dir);
            for line in &lines {
                println!("{}", line);
            }
            if failed > 0 {
                eprintln!("有 {} 個檔案移除失敗（見上），請手動刪除後再試。", failed);
                std::process::exit(1);
            }
            if removed == 0 {
                println!("沒有找到已安裝的 meowse extension（可能已移除）。一般對話不受 extension 影響；若 agent 仍出錯，跑 `meowse doctor` 看 Pi/provider。");
            } else {
                println!("已移除 {} 個 extension。重啟 Meowse（或開新對話讓 Pi session 重啟）後送一句話驗證：若一般對話恢復，問題就是 extension；要裝回跑 `meowse install-extension`。注意：核准閘門也已移除，危險指令暫時不會跳核准卡。", removed);
            }
        }
        Some("install-extension") => {
            let dir = meowse::v162::extension_dir();
            let _ = std::fs::create_dir_all(&dir);
            for (name, content) in meowse::v162::EXTENSIONS {
                let dest = dir.join(name);
                match std::fs::write(&dest, content) {
                    Ok(()) => println!("已安裝 extension：{}", dest.display()),
                    Err(e) => {
                        eprintln!("安裝 {} 失敗：{}", name, e);
                        std::process::exit(1);
                    }
                }
            }
            println!("開啟本地核准後，Pi 執行危險指令（bash/PowerShell/cmd）前會跳核准卡；agent 可用 mcp_list / mcp_call 呼叫公司內 MCP、用 browser_* 操作本機 Chrome/Edge、用 schedule_*/memory_* 建排程與查/存/忘記憶、用 card_list/card_agenda/card_options 出結構化卡片、用 document_create 產 PDF/DOCX/XLSX/CSV/PPTX/HTML 文件進 Library（權限與接管都由 Meowse 把關）。");
        }
        Some("autostart") => match args.get(1).map(|s| s.as_str()) {
            Some("on") => match desktop::autostart_set(&home, true) {
                Ok(d) => println!("開機啟動已開啟：{}", d),
                Err(e) => { eprintln!("開啟失敗：{}", e); std::process::exit(1); }
            },
            Some("off") => match desktop::autostart_set(&home, false) {
                Ok(d) => println!("開機啟動已關閉：{}", d),
                Err(e) => { eprintln!("關閉失敗：{}", e); std::process::exit(1); }
            },
            Some("status") | None => {
                let (on, detail) = desktop::autostart_status();
                println!("開機啟動：{}（{}）", if on { "開" } else { "關" }, detail);
            }
            _ => { eprintln!("用法：meowse autostart on|off|status"); std::process::exit(2); }
        },
        Some("quick-chat") => {
            let start = args.iter().any(|a| a == "--start");
            match desktop::quick_chat(&home, start) {
                Ok(d) => println!("{}", d),
                Err(e) => { eprintln!("{}", e); std::process::exit(1); }
            }
        }
        Some("notify") => {
            let kind = if args.iter().any(|a| a == "--approval") {
                desktop::NotifyKind::Approval
            } else {
                desktop::NotifyKind::Info
            };
            let text: Vec<&str> = args[1..].iter().map(|s| s.as_str())
                .filter(|a| !a.starts_with("--")).collect();
            if text.is_empty() {
                eprintln!("用法：meowse notify <標題> <內容> [--approval]");
                std::process::exit(2);
            }
            let outcome = desktop::notify(&home, text[0], &text[1..].join(" "), kind);
            println!("{}", outcome.describe());
        }
        Some("update") => {
            let settings = meowse::v10::load_update_settings(&home);
            match meowse::v10::check_update(&settings, VERSION) {
                Ok(info) => {
                    let latest = info["latest"].as_str().unwrap_or("");
                    if info["updateAvailable"].as_bool() != Some(true) {
                        println!("已是最新版 v{}（最新 release v{}）", VERSION, latest);
                    } else if args.iter().any(|a| a == "--check") {
                        println!("有新版 v{}（目前 v{}）：{}", latest, VERSION,
                            info["htmlUrl"].as_str().unwrap_or(""));
                        println!("執行 `meowse update` 下載並替換（備份舊版+校驗 checksum，重啟生效）");
                    } else {
                        match meowse::v10::download_update(
                            info["assetUrl"].as_str().unwrap_or(""),
                            info["checksumsUrl"].as_str().unwrap_or(""),
                            info["assetName"].as_str().unwrap_or(""),
                        ) {
                            Ok((bytes, verified, digest)) => {
                                let exe = std::env::current_exe().unwrap_or_else(|_| {
                                    eprintln!("找不到目前執行檔路徑");
                                    std::process::exit(1);
                                });
                                match meowse::v10::apply_update(&exe, &bytes, latest) {
                                    Ok(backup) => {
                                        // v0.14 pending 記錄（新版確認/失敗回退）
                                        let pending = meowse::v14::PendingUpdate {
                                            from_version: VERSION.to_string(),
                                            to_version: latest.to_string(),
                                            backup_path: backup.display().to_string(),
                                            exe_path: exe.display().to_string(),
                                            applied_at: util::now_ms(),
                                            attempted_at: 0,
                                        };
                                        let _ = meowse::v14::save_pending_update(&home, &pending);
                                        // 服務執行中就請求 supervisor 帶新版重啟
                                        let running = matches!(
                                            meowse::v12::check_instance(&home),
                                            meowse::v12::InstanceState::Running { .. });
                                        let restart_note = if running
                                            && meowse::v14::write_request(
                                                &meowse::v14::restart_request_path(&home),
                                                "cli-update").is_ok()
                                        {
                                            "已請求執行中服務重啟帶新版（啟動失敗 supervisor 自動回退舊版）。"
                                        } else {
                                            "請啟動 Meowse 生效（新版啟動失敗時 supervisor 會自動回退舊版）。"
                                        };
                                        println!(
                                            "已更新 v{} -> v{}（{} bytes，sha256 {}…，checksum {}）。舊版備份：{}。{}",
                                            VERSION, latest, bytes.len(), &digest[..12],
                                            if verified { "已校驗" } else { "release 無 SHA256SUMS，未校驗" },
                                            backup.display(), restart_note)
                                    }
                                    Err(e) => { eprintln!("更新失敗：{}", e); std::process::exit(1); }
                                }
                            }
                            Err(e) => { eprintln!("下載失敗：{}", e); std::process::exit(1); }
                        }
                    }
                }
                Err(e) => {
                    eprintln!("檢查更新失敗：{}", e);
                    std::process::exit(1);
                }
            }
        }
        Some("mcp") => mcp_cli(&home, &args[1..]),
        Some("browser") => browser_cli(&home, &args[1..]),
        Some(cmd) if !cmd.starts_with("--") => {
            eprintln!("不認識的指令「{}」。跑 `meowse --help` 看全部指令；直接啟動請不帶指令執行 meowse。", cmd);
            std::process::exit(2);
        }
        _ => {
            // v0.14 supervisor 模式（預設）：父程序監控子程序，崩潰退避
            // 重啟、連續崩潰熔斷、更新後帶新 binary 重啟/失敗回退。
            // 子程序以 MEOWSE_SUPERVISED=1 標記避免遞迴；--no-supervisor 關閉。
            if meowse::v14::is_supervised() || args.iter().any(|a| a == "--no-supervisor") {
                serve(home, token, force_demo, &args);
            } else {
                let exe = std::env::current_exe().unwrap_or_else(|e| {
                    eprintln!("找不到目前執行檔路徑，無法啟動 supervisor：{}", e);
                    std::process::exit(1);
                });
                // token 由 supervisor 產生並傳給子程序，重啟前後 URL 不變
                let extra_env = vec![
                    ("MEOWSE_TOKEN".to_string(), token),
                    ("MEOWSE_HOME".to_string(), home.display().to_string()),
                ];
                let code = meowse::v14::run_supervisor(&home, &exe, &args, &extra_env);
                std::process::exit(code);
            }
        }
    }
}

/// v0.14 `meowse status`：優先打執行中服務的 /api/status 聚合；
/// 連不上時誠實顯示離線 + supervisor 狀態檔 + 更新設定。
fn status_cli(home: &std::path::Path, json_out: bool) {
    let runtime = desktop::read_runtime(home);
    let mut live: Option<serde_json::Value> = None;
    let mut live_error = String::new();
    if let Some(rt) = &runtime {
        if let Some(url) = rt["url"].as_str() {
            // runtime url 形如 http://127.0.0.1:7788/?token=...（不印出 token）
            if let Some((base, query)) = url.split_once("/?") {
                let status_url = format!("{}/api/status?{}", base, query);
                match meowse::v10::http_get_bytes(&status_url) {
                    Ok((_code, body)) => {
                        live = serde_json::from_slice(&body).ok();
                        if live.is_none() {
                            live_error = "服務回應不是 JSON".into();
                        }
                    }
                    Err(e) => live_error = e,
                }
            }
        }
    }
    if json_out {
        let doc = serde_json::json!({
            "live": live,
            "liveError": live_error,
            "supervisor": meowse::v14::supervisor_json(home),
            "version": VERSION,
        });
        println!("{}", serde_json::to_string_pretty(&doc).unwrap_or_default());
        return;
    }
    println!("🐱 Meowse status（本機 binary v{}）", VERSION);
    match &live {
        Some(v) => {
            let svc = &v["service"];
            println!("服務：執行中 v{}（{}）", v["version"].as_str().unwrap_or("?"),
                if v["demo"].as_bool().unwrap_or(false) { "DEMO 模式" } else { "Pi 模式" });
            println!("狀態列：{}", svc["headline"]["label"].as_str().unwrap_or("閒置"));
            println!("等待核准：{}；子代理執行中：{}；排程執行中：{}；巡邏：{}；未讀 Inbox：{}",
                svc["pendingApprovals"], svc["subagentsRunning"],
                svc["schedulesRunning"],
                if svc["patrolRunning"].as_bool().unwrap_or(false) { "執行中" } else { "無" },
                svc["unreadInbox"]);
            let upd = &svc["update"];
            println!("更新：模式 {}；最新已知 {}；{}；{}",
                upd["mode"].as_str().unwrap_or("notify"),
                if upd["lastLatest"].as_str().unwrap_or("").is_empty() { "未知".into() }
                    else { format!("v{}", upd["lastLatest"].as_str().unwrap_or("")) },
                if upd["updateAvailable"].as_bool().unwrap_or(false) { "有新版" } else { "無新版" },
                if upd["pendingRestart"].as_bool().unwrap_or(false) { "已套用待重啟" }
                    else if upd["downloaded"].as_bool().unwrap_or(false) { "已下載待套用" }
                    else { "無待套用更新" });
            if !upd["lastError"].as_str().unwrap_or("").is_empty() {
                println!("更新檢查錯誤（離線誠實顯示）：{}", upd["lastError"].as_str().unwrap_or(""));
            }
        }
        None => {
            println!("服務：離線（連不上執行中服務{}）",
                if live_error.is_empty() { String::new() } else { format!("：{}", live_error) });
        }
    }
    for line in meowse::v14::doctor_lines(home) {
        println!("{}", line);
    }
}

fn serve(home: std::path::PathBuf, token: String, force_demo: bool, args: &[String]) {
    // v0.15 真單例鎖：檔案鎖仲裁（非 check-then-write 競態），
    // 第二實例誠實提示既有 pid/埠；supervised 時以專屬退出碼告知
    // supervisor 停下（不以 0 裝正常造成靜默無 watchdog）。
    let mut _singleton_guard: Option<meowse::v15::SingletonGuard> = None;
    if !args.iter().any(|a| a == "--allow-multiple") {
        match meowse::v15::acquire_singleton(&home.join("instance.lock"), 0) {
            Ok(g) => _singleton_guard = Some(g),
            Err(meowse::v15::AcquireError::AlreadyRunning { info }) => {
                println!("🐱 Meowse 已在執行（pid {}，http://127.0.0.1:{}/）。", info.pid, info.port);
                println!("   不重複啟動以免雙開搶資料/profile；要強制第二個實例加 --allow-multiple。");
                if meowse::v14::is_supervised() {
                    std::process::exit(meowse::v14::ALREADY_RUNNING_EXIT_CODE);
                }
                return;
            }
            Err(e) => {
                eprintln!("單例鎖取得失敗（{}），為避免雙開寫壞資料，停止啟動。", e);
                std::process::exit(1);
            }
        }
    }
    // v0.15 heartbeat：supervisor 靠它偵測殭屍（活著但無回應）
    let _heartbeat = meowse::v15::spawn_heartbeat(
        meowse::v14::heartbeat_path(&home),
        std::time::Duration::from_secs(2),
    );
    // 主 server 綁定位址：--bind > MEOWSE_BIND > 設定 bindAddr（預設 0.0.0.0
    // 區網可達、隨機 token 保護；改 127.0.0.1 只限本機）。不合法直接停，
    // 不靜默退回預設，免得使用者以為已收回本機、實際仍區網可達。
    let cfg_bind = meowse::store::load_db_readonly(&home)
        .map(|db| db.config.bind_addr)
        .unwrap_or_else(|| http::DEFAULT_BIND_ADDR.into());
    let cli_bind = args.iter().position(|a| a == "--bind")
        .and_then(|i| args.get(i + 1).map(|v| v.as_str()))
        .or_else(|| args.iter().find_map(|a| a.strip_prefix("--bind=")));
    let env_bind = std::env::var("MEOWSE_BIND").ok();
    let (bind_addr, bind_source) = match http::resolve_bind_addr(
        cli_bind, env_bind.as_deref(), &cfg_bind) {
        Ok(v) => v,
        Err(e) => { eprintln!("[meowse] {}", e); std::process::exit(2); }
    };
    let app = App::new(home.clone(), token.clone(), force_demo);
    let mut port: u16 = std::env::var("MEOWSE_PORT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(7788);
    if let Some(i) = args.iter().position(|a| a == "--port") {
        if let Some(v) = args.get(i + 1).and_then(|v| v.parse().ok()) {
            port = v;
        }
    }
    // 埠被占用就往上找（最多 +20）；用實際綁定位址探測，
    // 免得 loopback 空著、區網介面卻被占用，啟動才失敗。
    let mut chosen = None;
    for p in port..port.saturating_add(20) {
        if std::net::TcpListener::bind((bind_addr.as_str(), p)).is_ok() {
            chosen = Some(p);
            break;
        }
    }
    let port = match chosen {
        Some(p) => p,
        None => {
            eprintln!("找不到可用埠（{} 起 20 個都被占用）", port);
            std::process::exit(1);
        }
    };
    if let Some(g) = _singleton_guard.as_mut() {
        let _ = g.update_port(port);
    }
    app.set_api_base(format!("http://127.0.0.1:{}", port));
    let _ = meowse::v12::write_instance_lock(&home, port);
    let url = format!("http://127.0.0.1:{}/?token={}", port, token);
    println!("🐱 Meowse v{} 啟動", VERSION);
    println!("   資料目錄：{}", home.display());
    if app.demo {
        println!("   ⚠️ DEMO 模式：找不到 Pi（或指定 --demo），目前是 echo agent，不是真 agent。");
        println!("      跑 `meowse doctor` 看原因與修法。");
    } else {
        let info = app.pi_info.lock().unwrap_or_else(|e| e.into_inner()).clone();
        println!("   Pi：{}（{}）", info.path, info.version);
    }
    println!("   開啟：{}", url);
    if bind_addr == http::DEFAULT_BIND_ADDR {
        let lan_urls: Vec<String> = meowse::v11::lan_ipv4_addresses().iter()
            .map(|ip| format!("http://{}:{}/", ip, port)).collect();
        println!("   ⚠️ 主 server 綁定 {}:{}（來源：{}）：同一區網的裝置連得到{}。",
            bind_addr, port, bind_source,
            if lan_urls.is_empty() { String::new() }
            else { format!("（{}）", lan_urls.join("、")) });
        println!("      所有 API 需隨機 token（無 token 一律拒絕＋失敗限流），但主埠是 HTTP 明文：");
        println!("      帶 token 的完整網址等同鑰匙，不要分享、不要把埠轉發到外網；只想本機用請加 --bind 127.0.0.1（或設定＞一般＞區網存取改綁定位址，重啟生效）。Ctrl+C 結束");
    } else {
        println!("   （只綁 {} localhost + 隨機 token，區網連不到；來源：{}；Ctrl+C 結束）",
            bind_addr, bind_source);
    }
    let _ = std::io::stdout().flush();

    let sched_app = app.clone();
    std::thread::spawn(move || sched_app.scheduler_loop());

    // v0.14 stop/restart 請求檔監看（CLI stop/restart）：stop 正常退出
    // （supervisor 不重啟）；restart 在 supervisor 模式以退出碼 75 請求
    // 重啟，無 supervisor 時誠實忽略（supervisor 本身也會監看並處理）。
    {
        let poll_home = home.clone();
        let started = util::now_ms();
        std::thread::spawn(move || loop {
            std::thread::sleep(std::time::Duration::from_millis(500));
            if meowse::v14::request_pending(&meowse::v14::stop_request_path(&poll_home), started) {
                println!("[meowse] 收到停止請求，正常退出");
                std::process::exit(0);
            }
            if meowse::v14::request_pending(&meowse::v14::restart_request_path(&poll_home), started) {
                if meowse::v14::is_supervised() {
                    println!("[meowse] 收到重啟請求，交 supervisor 重新啟動");
                    std::process::exit(meowse::v14::RESTART_EXIT_CODE);
                } else {
                    let _ = std::fs::remove_file(meowse::v14::restart_request_path(&poll_home));
                    println!("[meowse] 收到重啟請求但以 --no-supervisor 執行，忽略（請手動重啟）");
                }
            }
        });
    }

    // v0.7 桌面常駐：系統匣 + 全域快捷鍵 + runtime.json（quick-chat 用）。
    // 關閉瀏覽器分頁不退出（server 本來就常駐）；退出走匣 Quit 或 Ctrl+C。
    desktop::write_runtime(&home, &url, port);
    let desktop_settings = desktop::load_settings(&home);
    let shared = desktop::DesktopShared::new(home.clone(), url.clone(), desktop_settings.proactive_paused);
    // v0.7 app 層鉤子：待核准數由 app 寫入 shared.pending（核准卡建立/回覆時同步）
    app.attach_desktop(shared.clone());
    if !args.iter().any(|a| a == "--no-tray") {
        let hooks = Arc::new(desktop::TrayHooks {
            shared: shared.clone(),
            on_pause: Arc::new(|paused| {
                println!("[desktop] proactive {}", if paused { "paused" } else { "resumed" });
            }),
            on_quit: Arc::new(|| {
                println!("[desktop] quit from tray");
                std::process::exit(0);
            }),
        });
        desktop::start_desktop(hooks);
        // 未讀數輪詢（v0.9：快照+journal mtime 變化才以 load_db_readonly
        // 精確重播讀取，寫入後立即正確、不等 compaction）；
        // 待核准數由 app attach_desktop 鉤子寫入
        let poll_home = home.clone();
        let poll_shared = shared.clone();
        std::thread::spawn(move || {
            let mut last_stamp: Option<(Option<std::time::SystemTime>, Option<std::time::SystemTime>)> = None;
            loop {
                let stamp = (
                    std::fs::metadata(poll_home.join("data.json"))
                        .and_then(|m| m.modified()).ok(),
                    std::fs::metadata(poll_home.join(meowse::store::JOURNAL_FILE))
                        .and_then(|m| m.modified()).ok(),
                );
                if Some(stamp) != last_stamp {
                    last_stamp = Some(stamp);
                    if let Some(db) = meowse::store::load_db_readonly(&poll_home) {
                        let unread = db.inbox.iter().filter(|i| !i.read).count();
                        poll_shared.unread.store(unread, std::sync::atomic::Ordering::SeqCst);
                    }
                }
                std::thread::sleep(std::time::Duration::from_secs(5));
            }
        });
        println!("   桌面常駐：系統匣/快捷鍵啟動中（狀態見 desktop-status.json 或 `meowse doctor`；--no-tray 可停用）");
    } else {
        shared.set_tray_status("disabled via --no-tray");
        shared.set_hotkey_status("disabled via --no-tray");
    }

    if !args.iter().any(|a| a == "--no-open" || a == "--autostart") {
        open_browser(&url);
    }
    // v0.11 區網模式（預設關，與主 server 綁定分開）：設定開啟才另綁
    // 0.0.0.0:lan.port + TLS + 裝置 token；主 server 預設已區網可達，
    // 區網模式的價值是 TLS 加密與可撤銷裝置 token，不是「能不能連」。
    let v11 = meowse::v11::load_v11_settings(&home);
    if v11.lan.enabled {
        match app.start_lan_server() {
            Ok(status) => {
                println!("   ⚠️ 區網存取已開啟（{}）：{}",
                    if v11.lan.use_tls { "HTTPS 自簽" } else { "HTTP 明文，強烈建議開 TLS" },
                    status["urls"].as_array()
                        .map(|u| u.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(" "))
                        .unwrap_or_default());
                println!("      只在信任網路使用；裝置 token 在 Settings 管理/撤銷。");
            }
            Err(e) => println!("   ⚠️ 區網存取啟動失敗：{}", e),
        }
    }
    let handler_app = app.clone();
    let handler: http::Handler = Arc::new(move |req: Request| -> Response { handler_app.handle(req) });
    if let Err(e) = http::serve_on(&bind_addr, port, handler) {
        eprintln!("server 啟動失敗（綁 {}:{}）：{}", bind_addr, port, e);
        std::process::exit(1);
    }
}

fn open_browser(url: &str) {
    let _ = desktop::open_url(url);
}

fn doctor(home: &std::path::Path) {
    println!("🐱 Meowse doctor（v{}）", VERSION);
    println!("資料目錄：{}（{}）", home.display(), if home.exists() { "存在" } else { "尚未建立，首次啟動會建立" });
    let writable = {
        let _ = std::fs::create_dir_all(home);
        let probe = home.join(".doctor-probe");
        let ok = std::fs::write(&probe, b"ok").is_ok();
        let _ = std::fs::remove_file(&probe);
        ok
    };
    println!("資料目錄可寫：{}", if writable { "是" } else { "否 ⚠️" });

    // 讀設定（不建立完整 App，避免副作用；v0.9 journal 精確讀取）
    let cfg: meowse::store::Config = meowse::store::load_db_readonly(home)
        .map(|db| db.config)
        .unwrap_or_default();
    println!("模型 pattern：deep=「{}」 fast=「{}」 thinking={}", cfg.deep_pattern, cfg.fast_pattern, cfg.thinking);

    let info = pi::find_pi(&cfg.pi_path);
    if info.found {
        println!("Pi：找到 {}（版本：{}）", info.path, info.version);
        println!("Pi 解析：kind={} via={} spawn={}", info.kind, info.via, info.spawn_preview);
        match pi::probe_models(&info.path, home) {
            Ok(models) => {
                println!("可用模型（{} 個）：", models.len());
                for m in &models {
                    println!(
                        "  - {}/{}（{}）",
                        m["provider"].as_str().unwrap_or("?"),
                        m["id"].as_str().unwrap_or("?"),
                        m["name"].as_str().unwrap_or("")
                    );
                }
                for (label, pattern) in [("deep", &cfg.deep_pattern), ("fast", &cfg.fast_pattern)] {
                    match util::match_model(&models, pattern) {
                        Some((i, reason)) => println!(
                            "{} 路由 → {}/{}（{}）",
                            label,
                            models[i]["provider"].as_str().unwrap_or("?"),
                            models[i]["id"].as_str().unwrap_or("?"),
                            reason
                        ),
                        None => println!("{} 路由 → 無可用模型 ⚠️", label),
                    }
                }
            }
            Err(e) => println!("模型探測失敗：{} ⚠️（Pi 已找到但 RPC 無回應，檢查 Pi 設定/provider）", e),
        }
    } else {
        println!("Pi：找不到 ⚠️");
        println!("  原因：{}", info.error);
        println!("  {}", info.hint);
        println!("  在接上真 Pi 之前，Meowse 會以明確標示的 DEMO 模式（echo agent）運行。");
    }

    // v0.16.2：四個 extension 統一診斷（安裝/版本/大小/parse+schema 風險/工具總數）
    for line in meowse::v162::extension_doctor_lines(&meowse::v162::extension_dir()) {
        println!("{}", line);
    }
    println!("（是否跳核准卡取決於設定＞權限的「本地核准」（預設關）；未安裝 agent-tools 時 agent 不能建排程/查記憶；每句出錯先跑 `meowse uninstall-extension` 驗證）");
    let port = cfg.port;
    let env_bind = std::env::var("MEOWSE_BIND").ok();
    match http::resolve_bind_addr(None, env_bind.as_deref(), &cfg.bind_addr) {
        Ok((bind_addr, source)) => {
            println!(
                "主 server 綁定：{}:{}（來源：{}；啟動時 --bind 可再覆寫）{}",
                bind_addr, port, source,
                if bind_addr == http::DEFAULT_BIND_ADDR {
                    " ⚠️ 區網可達，靠隨機 token 保護（HTTP 明文，勿分享帶 token 的網址、勿轉發到外網；改回只限本機：--bind 127.0.0.1 或設定 bindAddr）"
                } else {
                    "（只限本機，區網連不到）"
                }
            );
            println!(
                "埠 {}（{}）：{}",
                port, bind_addr,
                if std::net::TcpListener::bind((bind_addr.as_str(), port)).is_ok() {
                    "可用"
                } else {
                    "被占用（啟動時會自動往上找；服務執行中也會顯示被占用）"
                }
            );
        }
        Err(e) => println!("主 server 綁定：⚠️ {}", e),
    }
    // v0.3 公司內 MCP
    let mgr = mcp::McpManager::new(home.to_path_buf());
    let mcp_doc = mgr.doctor_json(true);
    println!(
        "MCP 設定檔：{}（{}）",
        mcp_doc["configPath"].as_str().unwrap_or(""),
        if mcp_doc["exists"].as_bool().unwrap_or(false) { "存在" } else { "不存在，尚無 MCP server" }
    );
    if let Some(rows) = mcp_doc["servers"].as_array() {
        for r in rows {
            println!(
                "  - {}（{}）{} 狀態={} 工具={} {}",
                r["name"].as_str().unwrap_or("?"),
                r["transport"].as_str().unwrap_or("?"),
                if r["enabled"].as_bool().unwrap_or(false) { "已啟用" } else { "未啟用" },
                r["status"].as_str().unwrap_or("?"),
                r["toolCount"],
                r["detail"].as_str().unwrap_or("")
            );
        }
    }
    // v0.4 本機瀏覽器
    let bmgr = browser::BrowserManager::new(home.to_path_buf());
    let bdoc = bmgr.doctor_json();
    if bdoc["browserFound"].as_bool().unwrap_or(false) {
        println!(
            "瀏覽器：找到 {} {}（{}）",
            bdoc["browser"]["kind"].as_str().unwrap_or(""),
            bdoc["browser"]["version"].as_str().unwrap_or(""),
            bdoc["browser"]["path"].as_str().unwrap_or("")
        );
    } else {
        println!("瀏覽器：找不到 Chrome/Edge ⚠️");
        println!("  {}", bdoc["hint"].as_str().unwrap_or(""));
    }
    println!(
        "瀏覽器 profile：{}（{}，登入狀態只存這裡，不碰日常 profile）",
        bdoc["profileDir"].as_str().unwrap_or(""),
        if bdoc["profileExists"].as_bool().unwrap_or(false) { "已建立" } else { "尚未建立，首次啟動會建立" }
    );
    println!(
        "瀏覽器狀態：{}（CDP port：{}，evaluate={}，attach={}）",
        bdoc["state"].as_str().unwrap_or("?"),
        bdoc["cdpPort"],
        bdoc["evaluate"].as_str().unwrap_or("ask"),
        if bdoc["attach"].as_str().unwrap_or("").is_empty() { "無（Meowse 自己啟動）" } else { bdoc["attach"].as_str().unwrap_or("") }
    );
    println!("真 Pi 整合狀態：{}", if info.found { "已偵測到 Pi，RPC 探測結果如上" } else { "未驗證（本機沒有 Pi）" });
    for line in desktop::doctor_lines(home) {
        println!("{}", line);
    }
    // v0.11：時區/ntfy/區網/備份/語音
    println!("時區：{}（目前 {}）", cfg.timezone_name,
        meowse::v11::fmt_in_zone(&cfg.timezone_name, util::now_ms()));
    let v11 = meowse::v11::load_v11_settings(home);
    println!("ntfy 推送：{}（server {}，topic {}）",
        if v11.ntfy.enabled { "開" } else { "關" },
        v11.ntfy.server,
        if v11.ntfy.topic.is_empty() { "未設定" } else { "已設定" });
    println!("區網存取（獨立 TLS listener，與主 server 綁定分開）：{}（埠 {}，{}）",
        if v11.lan.enabled { "開 ⚠️" } else { "關（預設）" },
        v11.lan.port,
        if v11.lan.use_tls { "HTTPS 自簽" } else { "HTTP 明文" });
    match meowse::v11::load_tls_config(home) {
        Ok(Some((_, info))) => println!("TLS 憑證：{} SAN={} 到期={}",
            &info.fingerprint_sha256[..16],
            info.sans.join(","),
            info.not_after_ms.map(|t| util::fmt_local(t, cfg.timezone_offset_minutes)).unwrap_or_default()),
        Ok(None) => println!("TLS 憑證：尚未產生（開區網 TLS 時自動自簽）"),
        Err(e) => println!("TLS 憑證：⚠️ {}", e),
    }
    println!("自動加密備份：{}（每 {} 小時，保留 {} 份；密碼只存記憶體）",
        if v11.backup.auto_enabled { "開" } else { "關" },
        v11.backup.interval_hours, v11.backup.keep);
    let voice = meowse::v11::voice_status(home, &v11.voice);
    if voice.ready {
        println!("語音轉錄：whisper 就緒（{}，{}，模型 {}）",
            voice.whisper_path, voice.whisper_flavor, voice.model_path);
    } else {
        println!("語音轉錄：未就緒，缺 {}（瀏覽器聽寫仍可用）", voice.missing.join("、"));
    }
    // v0.13 SQLite 本地資料庫
    for line in meowse::v13::doctor_lines(home) {
        println!("{}", line);
    }
    // v0.14 supervisor watchdog + 更新模式
    for line in meowse::v14::doctor_lines(home) {
        println!("{}", line);
    }
    let upd = meowse::v10::load_update_settings(home);
    println!("更新模式：{}（notify 只通知 / download 自動下載 / auto 自動套用重啟）；最新已知 {}；已下載 {}；上次套用確認 {}",
        upd.mode,
        if upd.last_latest.is_empty() { "未知".into() } else { format!("v{}", upd.last_latest) },
        if upd.downloaded_version.is_empty() { "無".into() } else { format!("v{}", upd.downloaded_version) },
        if upd.last_applied_version.is_empty() { "無".into() } else { format!("v{}", upd.last_applied_version) });
    if !upd.last_error.is_empty() {
        println!("更新檢查錯誤（離線誠實顯示）：{}", upd.last_error);
    }
    if let Some(p) = meowse::v14::load_pending_update(home) {
        println!("待確認更新：v{} -> v{}（備份 {}；重啟後新版確認版本，啟動失敗 supervisor 自動回退）",
            p.from_version, p.to_version, p.backup_path);
    }
}

/// ask 模式起一個臨時本機 API，讓 Pi 的 MCP extension 能回呼 Meowse（核准卡需 UI，ask 模式 ask 工具會逾時被擋並誠實回報）
fn start_ephemeral_api(app: &Arc<App>) {
    for port in 17788..17808u16 {
        if std::net::TcpListener::bind(("127.0.0.1", port)).is_ok() {
    app.set_api_base(format!("http://127.0.0.1:{}", port));
            let handler_app = app.clone();
            let handler: http::Handler =
                Arc::new(move |req: Request| -> Response { handler_app.handle(req) });
            std::thread::spawn(move || {
                let _ = http::serve(port, handler);
            });
            return;
        }
    }
}

fn mcp_cli(home: &std::path::Path, args: &[String]) {
    let mgr = mcp::McpManager::new(home.to_path_buf());
    match args.first().map(|s| s.as_str()) {
        Some("list") | None => {
            let v = mgr.list_json();
            println!("設定檔：{}（{}）", v["configPath"].as_str().unwrap_or(""),
                if v["exists"].as_bool().unwrap_or(false) { "存在" } else { "不存在" });
            if !v["parseError"].as_str().unwrap_or("").is_empty() {
                eprintln!("解析錯誤：{}", v["parseError"].as_str().unwrap_or(""));
                std::process::exit(1);
            }
            let servers = v["servers"].as_array().cloned().unwrap_or_default();
            if servers.is_empty() {
                println!("尚無 MCP server。到 Meowse 的 Skills/MCP 分頁新增，或編輯 mcp.json（格式見 docs/mcp.zh-TW.md）。");
            }
            for s in &servers {
                println!("- {}（{}）{} 狀態={} 工具={} 背景={}",
                    s["name"].as_str().unwrap_or("?"),
                    s["transport"].as_str().unwrap_or("?"),
                    if s["enabled"].as_bool().unwrap_or(false) { "已啟用" } else { "未啟用" },
                    s["status"].as_str().unwrap_or("?"),
                    s["toolCount"],
                    if s["allowBackground"].as_bool().unwrap_or(false) { "可" } else { "不可" });
            }
        }
        Some("test") => {
            let Some(name) = args.get(1) else {
                eprintln!("用法：meowse mcp test <name>");
                std::process::exit(2);
            };
            let v = mgr.test(name);
            println!("{}", serde_json::to_string_pretty(&v).unwrap_or_default());
            if v["ok"].as_bool() != Some(true) {
                std::process::exit(1);
            }
        }
        Some("tools") => {
            let Some(name) = args.get(1) else {
                eprintln!("用法：meowse mcp tools <name>");
                std::process::exit(2);
            };
            match mgr.tools(name, true) {
                Ok(tools) => {
                    for t in &tools {
                        println!("- {} [{}] 權限={} {}",
                            t["name"].as_str().unwrap_or("?"),
                            if t["readOnly"].as_bool().unwrap_or(false) { "讀" } else { "寫" },
                            t["permission"].as_str().unwrap_or("?"),
                            t["description"].as_str().unwrap_or(""));
                    }
                }
                Err(e) => {
                    eprintln!("失敗：{}", e);
                    std::process::exit(1);
                }
            }
        }
        Some("call") => {
            let (Some(name), Some(tool)) = (args.get(1), args.get(2)) else {
                eprintln!("用法：meowse mcp call <name> <tool> '<json>' [--yes]");
                std::process::exit(2);
            };
            let yes = args.iter().any(|a| a == "--yes");
            let json_arg = args.get(3).filter(|a| !a.starts_with("--")).cloned().unwrap_or_else(|| "{}".into());
            let arguments: serde_json::Value = match serde_json::from_str(&json_arg) {
                Ok(v) => v,
                Err(e) => {
                    eprintln!("arguments 不是合法 JSON：{}", e);
                    std::process::exit(2);
                }
            };
            let cfg = match mgr.find(name) {
                Ok(c) => c,
                Err(e) => {
                    eprintln!("失敗：{}", e);
                    std::process::exit(1);
                }
            };
            if !cfg.enabled {
                eprintln!("server「{}」未啟用，先在 UI 啟用。", name);
                std::process::exit(1);
            }
            let tools = match mgr.tools(name, false) {
                Ok(t) => t,
                Err(e) => {
                    eprintln!("失敗：{}", e);
                    std::process::exit(1);
                }
            };
            let Some(def) = tools.iter().find(|t| t["name"].as_str() == Some(tool.as_str())) else {
                eprintln!("server「{}」沒有工具「{}」", name, tool);
                std::process::exit(1);
            };
            match def["permission"].as_str().unwrap_or("ask") {
                "deny" => {
                    eprintln!("工具 {}.{} 權限為 deny，已阻擋。", name, tool);
                    std::process::exit(1);
                }
                "ask" if !yes => {
                    eprint!("工具 {}.{} 是寫入/需核准類，確定執行？[y/N] ", name, tool);
                    let _ = std::io::stdout().flush();
                    let mut line = String::new();
                    let _ = std::io::stdin().read_line(&mut line);
                    if !matches!(line.trim().to_lowercase().as_str(), "y" | "yes") {
                        eprintln!("已取消，未執行。");
                        std::process::exit(1);
                    }
                }
                _ => {}
            }
            match mgr.call_raw(&cfg, tool, arguments) {
                Ok(v) => println!("{}", serde_json::to_string_pretty(&v).unwrap_or_default()),
                Err(e) => {
                    eprintln!("失敗：{}", e);
                    std::process::exit(1);
                }
            }
        }
        _ => {
            eprintln!("用法：meowse mcp list|test <name>|tools <name>|call <name> <tool> '<json>' [--yes]");
            std::process::exit(2);
        }
    }
}

fn browser_cli(home: &std::path::Path, args: &[String]) {
    let mgr = browser::BrowserManager::new(home.to_path_buf());
    let print_result = |v: &serde_json::Value| {
        println!("{}", serde_json::to_string_pretty(v).unwrap_or_default());
    };
    let fail = |e: browser::BrowserError| -> ! {
        eprintln!("失敗：{}", e.message);
        eprintln!("修法：{}", e.hint);
        std::process::exit(1);
    };
    match args.first().map(|s| s.as_str()) {
        Some("status") | None => {
            let v = mgr.status_json();
            match v["browser"].as_object() {
                Some(b) => println!(
                    "瀏覽器：{} {}（{}）",
                    b["kind"].as_str().unwrap_or(""),
                    b["version"].as_str().unwrap_or(""),
                    b["path"].as_str().unwrap_or("")
                ),
                None => println!("瀏覽器：找不到 Chrome/Edge（跑 `meowse doctor` 看修法）"),
            }
            println!(
                "狀態：{}（headless={}，CDP port={}，profile={}）",
                v["state"].as_str().unwrap_or("?"),
                v["headless"],
                v["port"],
                v["profileDir"].as_str().unwrap_or("")
            );
            if let Some(tabs) = v["tabs"].as_array() {
                for t in tabs {
                    println!(
                        "  {} {} — {}",
                        if t["active"].as_bool().unwrap_or(false) { "*" } else { "-" },
                        t["title"].as_str().unwrap_or(""),
                        t["url"].as_str().unwrap_or("")
                    );
                }
            }
            if !v["lastError"].as_str().unwrap_or("").is_empty() {
                println!("最近錯誤：{}（{}）", v["lastError"], v["lastHint"]);
            }
        }
        Some("open") => {
            let Some(url) = args.get(1).filter(|a| !a.starts_with("--")) else {
                eprintln!("用法：meowse browser open <url> [--headless] [--yes]");
                std::process::exit(2);
            };
            let headless = args.iter().any(|a| a == "--headless");
            let yes = args.iter().any(|a| a == "--yes");
            // per-site 權限：deny 擋、ask 在終端問（--yes 跳過）
            let cfg = browser::load_config(home);
            let (host, permission) =
                browser::permission_for_url(&cfg, &browser::normalize_url(url));
            match permission.as_str() {
                "deny" => {
                    eprintln!("網站 {} 權限為 deny，已阻擋。到 Meowse 瀏覽器分頁調整權限。", host);
                    std::process::exit(1);
                }
                "ask" if !yes => {
                    eprint!("首次造訪 {}，允許瀏覽器開啟？[y/N] ", host);
                    let _ = std::io::stdout().flush();
                    let mut line = String::new();
                    let _ = std::io::stdin().read_line(&mut line);
                    if !matches!(line.trim().to_lowercase().as_str(), "y" | "yes") {
                        eprintln!("已取消，未開啟。");
                        std::process::exit(1);
                    }
                }
                _ => {}
            }
            if let Err(e) = mgr.start(Some(headless), "cli") {
                fail(e);
            }
            match mgr.action("open", &serde_json::json!({"url": url}), "cli") {
                Ok(v) => print_result(&v),
                Err(e) => fail(e),
            }
        }
        Some("extract") => match mgr.action("extract", &serde_json::json!({}), "cli") {
            Ok(v) => print_result(&v),
            Err(e) => fail(e),
        },
        Some("screenshot") => match mgr.action("screenshot", &serde_json::json!({}), "cli") {
            Ok(v) => {
                println!("截圖已存 Library：{}", v["path"].as_str().unwrap_or(""));
                print_result(&v);
            }
            Err(e) => fail(e),
        },
        Some("close") => match mgr.stop("cli") {
            Ok(v) => println!("{}", v["message"].as_str().unwrap_or("已關閉")),
            Err(e) => fail(e),
        },
        _ => {
            eprintln!("用法：meowse browser status|open <url> [--headless] [--yes]|extract|screenshot|close");
            std::process::exit(2);
        }
    }
}
