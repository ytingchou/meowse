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
         用法：\n  meowse [--port N] [--no-open] [--demo]   啟動 server 並開瀏覽器（預設）\n  \
         meowse doctor                            檢查 Pi / 模型 / 資料目錄 / 埠\n  \
         meowse ask \"問題\" [--deep|--fast]        一次性 prompt，串流輸出到終端\n  \
         meowse export [路徑] [--encrypt]         匯出備份（--encrypt 用環境變數 MEOWSE_BACKUP_PASSPHRASE 加密）\n  \
         meowse import <路徑>                     從備份還原（加密備份同上環境變數給密碼）\n  \
         meowse install-extension                 安裝核准閘門 + MCP + 瀏覽器 + 排程/記憶工具 extension 到 ~/.pi/agent/extensions/\n  \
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
         meowse update [--check]                  檢查 GitHub 最新版；無 --check 時下載+校驗 checksum+備份替換（重啟生效）\n  \
         meowse --version                         版本\n\n\
         環境變數：MEOWSE_HOME（資料目錄）、MEOWSE_PI（pi 路徑）、MEOWSE_PORT、MEOWSE_TOKEN、MEOWSE_DEMO=1、MEOWSE_BROWSER（Chrome/Edge 路徑）",
        VERSION
    );
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let home = util::home_dir();
    let force_demo = std::env::var("MEOWSE_DEMO").map(|v| v == "1").unwrap_or(false)
        || args.iter().any(|a| a == "--demo");
    let token = std::env::var("MEOWSE_TOKEN").unwrap_or_else(|_| util::random_token());

    match args.first().map(|s| s.as_str()) {
        Some("--version") | Some("-V") | Some("version") => println!("meowse {}", VERSION),
        Some("--help") | Some("-h") | Some("help") => print_help(),
        Some("doctor") => doctor(&home),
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
                eprintln!("⚠️ DEMO 模式（找不到 Pi 或指定 --demo）：echo agent，非真 Pi。跑 `meowse doctor` 看修法。");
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
        Some("install-extension") => {
            let dir = util::user_home().join(".pi/agent/extensions");
            let _ = std::fs::create_dir_all(&dir);
            let files: [(&str, &str); 4] = [
                ("meowse-approval.ts", include_str!("../extensions/meowse-approval.ts")),
                ("meowse-mcp.ts", include_str!("../extensions/meowse-mcp.ts")),
                ("meowse-browser.ts", include_str!("../extensions/meowse-browser.ts")),
                ("meowse-agent-tools.ts", include_str!("../extensions/meowse-agent-tools.ts")),
            ];
            for (name, content) in files {
                let dest = dir.join(name);
                match std::fs::write(&dest, content) {
                    Ok(()) => println!("已安裝 extension：{}", dest.display()),
                    Err(e) => {
                        eprintln!("安裝 {} 失敗：{}", name, e);
                        std::process::exit(1);
                    }
                }
            }
            println!("之後 Pi 執行危險指令（bash/PowerShell/cmd）前會跳核准卡；agent 可用 mcp_list / mcp_call 呼叫公司內 MCP、用 browser_* 操作本機 Chrome/Edge、用 schedule_*/memory_* 建排程與查/存/忘記憶、用 card_list/card_agenda/card_options 出結構化卡片、用 document_create 產 PDF/DOCX/XLSX/CSV/PPTX/HTML 文件進 Library（權限與接管都由 Meowse 把關）。");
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
                                    Ok(backup) => println!(
                                        "已更新 v{} -> v{}（{} bytes，sha256 {}…，checksum {}）。舊版備份：{}。請重啟 Meowse 生效。",
                                        VERSION, latest, bytes.len(), &digest[..12],
                                        if verified { "已校驗" } else { "release 無 SHA256SUMS，未校驗" },
                                        backup.display()),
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
        _ => serve(home, token, force_demo, &args),
    }
}

fn serve(home: std::path::PathBuf, token: String, force_demo: bool, args: &[String]) {
    // v0.12 單例鎖：已有 Meowse 在跑就提示既有埠，不雙開搶 profile/資料
    if !args.iter().any(|a| a == "--allow-multiple") {
        if let meowse::v12::InstanceState::Running { pid, port } =
            meowse::v12::check_instance(&home)
        {
            println!("🐱 Meowse 已在執行（pid {}，http://127.0.0.1:{}/）。", pid, port);
            println!("   不重複啟動以免雙開搶資料/profile；要強制第二個實例加 --allow-multiple。");
            return;
        }
    }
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
    // 埠被占用就往上找（最多 +20）
    let mut chosen = None;
    for p in port..port.saturating_add(20) {
        if std::net::TcpListener::bind(("127.0.0.1", p)).is_ok() {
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
    app.set_api_base(format!("http://127.0.0.1:{}", port));
    let _ = meowse::v12::write_instance_lock(&home, port);
    let url = format!("http://127.0.0.1:{}/?token={}", port, token);
    println!("🐱 Meowse v{} 啟動", VERSION);
    println!("   資料目錄：{}", home.display());
    if app.demo {
        println!("   ⚠️ DEMO 模式：找不到 Pi（或指定 --demo），目前是 echo agent，不是真 agent。");
        println!("      跑 `meowse doctor` 看原因與修法。");
    } else {
        let info = app.pi_info.lock().unwrap().clone();
        println!("   Pi：{}（{}）", info.path, info.version);
    }
    println!("   開啟：{}", url);
    println!("   （只綁 localhost + 隨機 token；Ctrl+C 結束）");
    let _ = std::io::stdout().flush();

    let sched_app = app.clone();
    std::thread::spawn(move || sched_app.scheduler_loop());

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
    // v0.11 區網模式（預設關）：設定開啟才綁 0.0.0.0 + TLS + 裝置 token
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
    if let Err(e) = http::serve(port, handler) {
        eprintln!("server 啟動失敗：{}", e);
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

    let ext = util::user_home().join(".pi/agent/extensions/meowse-approval.ts");
    println!(
        "核准閘門 extension：{}",
        if ext.exists() {
            format!("已安裝（{}）", ext.display())
        } else {
            "未安裝（跑 `meowse install-extension` 安裝；未安裝時危險指令不會跳核准卡）".into()
        }
    );
    let port = cfg.port;
    println!(
        "埠 {}：{}",
        port,
        if std::net::TcpListener::bind(("127.0.0.1", port)).is_ok() {
            "可用"
        } else {
            "被占用（啟動時會自動往上找）"
        }
    );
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
    let mcp_ext = util::user_home().join(".pi/agent/extensions/meowse-mcp.ts");
    println!(
        "MCP extension：{}",
        if mcp_ext.exists() { "已安裝" } else { "未安裝（跑 `meowse install-extension`）" }
    );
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
    let browser_ext = util::user_home().join(".pi/agent/extensions/meowse-browser.ts");
    let agent_ext = util::user_home().join(".pi/agent/extensions/meowse-agent-tools.ts");
    println!(
        "排程/記憶工具 extension：{}",
        if agent_ext.exists() { "已安裝" } else { "未安裝（跑 `meowse install-extension`；未安裝時 agent 不能建排程/查記憶）" }
    );
    println!(
        "瀏覽器 extension：{}",
        if browser_ext.exists() { "已安裝" } else { "未安裝（跑 `meowse install-extension`）" }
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
    println!("區網存取：{}（埠 {}，{}）",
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
