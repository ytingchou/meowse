// Phase3 拆分：自 src/main.rs 機械搬移，行為不變。
use super::*;


/// version/help/doctor/status/stop/restart 指令（Phase2 自 main 抽出，arm 本體逐字搬移；回傳是否已處理）
pub(super) fn cli_service(args: &[String], home: &std::path::Path, _token: &str, _force_demo: bool) -> bool {
    let args: Vec<String> = args.to_vec();
    let home = home.to_path_buf();
    match args.first().map(|s| s.as_str()) {
            Some("--version") | Some("-V") | Some("version") => effects::out!("meowse {}", VERSION),
            Some("--help") | Some("-h") | Some("help") => print_help(),
            Some("doctor") => doctor(&home),
            Some("status") => status_cli(&home, args.iter().any(|a| a == "--json")),
            Some("stop") => {
            match meowse::v14::write_request(&meowse::v14::stop_request_path(&home), "cli-stop") {
                Ok(()) => effects::out!("已送出停止請求：服務將正常退出，supervisor 不會重啟（若服務未執行，下次啟動會忽略此陳舊請求）。"),
                Err(e) => { effects::log!("送出停止請求失敗：{}", e); effects::process_exit(1); }
            }
        },
            Some("restart") => {
            match meowse::v14::write_request(&meowse::v14::restart_request_path(&home), "cli-restart") {
                Ok(()) => effects::out!("已送出重啟請求：supervisor 將重新啟動服務（若以 --no-supervisor 執行則不會自動重啟）。"),
                Err(e) => { effects::log!("送出重啟請求失敗：{}", e); effects::process_exit(1); }
            }
        },
        _ => return false,
    }
    true
}


/// ask/export/import 指令（Phase2 自 main 抽出，arm 本體逐字搬移；回傳是否已處理）
pub(super) fn cli_ask_backup(args: &[String], home: &std::path::Path, token: &str, force_demo: bool) -> bool {
    if cli_ask_backup_a(args, home, token, force_demo) { return true; }
    if cli_ask_backup_b(args, home, token, force_demo) { return true; }
    if cli_ask_backup_c(args, home, token, force_demo) { return true; }
    false
}

/// Phase5：cli_ask_backup 分組 1/3（arm 逐字搬移，順序不變）
fn cli_ask_backup_a(args: &[String], home: &std::path::Path, token: &str, force_demo: bool) -> bool {
    let args: Vec<String> = args.to_vec();
    let home = home.to_path_buf();
    let token = token.to_string();
    match args.first().map(|s| s.as_str()) {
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
                effects::log!("用法：meowse ask \"問題\" [--deep|--fast]");
                effects::process_exit(2);
            }
            let app = App::new(home, token, force_demo);
            if app.demo {
                effects::log!("示範模式：還沒接上 Pi，回答不是真的（找不到 Pi 或指定 --demo）：echo agent，非真 Pi。跑 `meowse doctor` 看修法。");
            }
            start_ephemeral_api(&app);
            // 等模型探測完成（最多 5 秒）再路由
            effects::pause(std::time::Duration::from_millis(300));
            match app.run_oneshot_ctx(&text.join(" "), mode, false, "") {
                Ok((out, steps)) => {
                    if !steps.is_empty() {
                        effects::log!("（已完成 {} 個步驟）", steps.len());
                    }
                    effects::out!("{}", out);
                }
                Err(e) => {
                    effects::log!("失敗：{}", e);
                    effects::process_exit(1);
                }
            }
        },
        _ => return false,
    }
    true
}

/// Phase5：cli_ask_backup 分組 2/3（arm 逐字搬移，順序不變）
fn cli_ask_backup_b(args: &[String], home: &std::path::Path, token: &str, force_demo: bool) -> bool {
    let args: Vec<String> = args.to_vec();
    let home = home.to_path_buf();
    let token = token.to_string();
    match args.first().map(|s| s.as_str()) {
            Some("export") => {
            let app = App::new(home.clone(), token, force_demo);
            let encrypt = args.iter().any(|a| a == "--encrypt");
            let exported = app.export_json().and_then(|plain| {
                if encrypt {
                    let pass = effects::env_var("MEOWSE_BACKUP_PASSPHRASE").map_err(|_| {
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
                    match effects::write_bytes(&path, &content) {
                        Ok(()) => effects::out!("已匯出備份：{}（{} bytes）", path, content.len()),
                        Err(e) => {
                            effects::log!("寫入失敗：{}", e);
                            effects::process_exit(1);
                        }
                    }
                }
                Err(e) => {
                    effects::log!("匯出失敗：{}", e);
                    effects::process_exit(1);
                }
            }
        },
        _ => return false,
    }
    true
}

/// Phase5：cli_ask_backup 分組 3/3（arm 逐字搬移，順序不變）
fn cli_ask_backup_c(args: &[String], home: &std::path::Path, token: &str, force_demo: bool) -> bool {
    let args: Vec<String> = args.to_vec();
    let home = home.to_path_buf();
    let token = token.to_string();
    match args.first().map(|s| s.as_str()) {
            Some("import") => {
            let path = match args.get(1) {
                Some(p) => p.clone(),
                None => {
                    effects::log!("用法：meowse import <備份檔>");
                    effects::process_exit(2);
                }
            };
            let content = effects::read_string(&path).unwrap_or_else(|e| {
                effects::log!("讀不到備份檔：{}", e);
                effects::process_exit(1);
            });
            let app = App::new(home, token, force_demo);
            let pass = effects::env_var("MEOWSE_BACKUP_PASSPHRASE").unwrap_or_default();
            match app.import_any(&content, &pass) {
                Ok(v) => effects::out!("已還原備份：workspace 檔案 {} 個（還原前的現況已另存 {}）",
                    v["restoredFiles"], v["backupBeforeImport"].as_str().unwrap_or("backup-before-import-*.json")),
                Err(e) => {
                    effects::log!("還原失敗：{}", e);
                    effects::process_exit(1);
                }
            }
        },
        _ => return false,
    }
    true
}


/// extension/autostart/quick-chat/notify 指令（Phase2 自 main 抽出，arm 本體逐字搬移；回傳是否已處理）
pub(super) fn cli_extension_desktop(args: &[String], home: &std::path::Path, _token: &str, _force_demo: bool) -> bool {
    if cli_extension_desktop_a(args, home, _token, _force_demo) { return true; }
    if cli_extension_desktop_b(args, home, _token, _force_demo) { return true; }
    false
}

/// Phase5：cli_extension_desktop 分組 1/2（arm 逐字搬移，順序不變）
fn cli_extension_desktop_a(args: &[String], home: &std::path::Path, _token: &str, _force_demo: bool) -> bool {
    let args: Vec<String> = args.to_vec();
    let home = home.to_path_buf();
    match args.first().map(|s| s.as_str()) {
            Some("uninstall-extension") => {
            let dir = meowse::v162::extension_dir();
            let (lines, removed, failed) = meowse::v162::uninstall_extensions(&dir);
            for line in &lines {
                effects::out!("{}", line);
            }
            if failed > 0 {
                effects::log!("有 {} 個檔案移除失敗（見上），請手動刪除後再試。", failed);
                effects::process_exit(1);
            }
            if removed == 0 {
                effects::out!("沒有找到已安裝的 meowse extension（可能已移除）。一般對話不受 extension 影響；若 agent 仍出錯，跑 `meowse doctor` 看 Pi/provider。");
            } else {
                effects::out!("已移除 {} 個 extension。重啟 Meowse（或開新對話讓 Pi session 重啟）後送一句話驗證：若一般對話恢復，問題就是 extension；要裝回跑 `meowse install-extension`。注意：核准閘門也已移除，危險指令暫時不會跳核准卡。", removed);
            }
        },
            Some("install-extension") => {
            let dir = meowse::v162::extension_dir();
            let _ = effects::ensure_dir_all(&dir);
            for (name, content) in meowse::v162::EXTENSIONS {
                let dest = dir.join(name);
                match effects::write_bytes(&dest, content) {
                    Ok(()) => effects::out!("已安裝 extension：{}", dest.display()),
                    Err(e) => {
                        effects::log!("安裝 {} 失敗：{}", name, e);
                        effects::process_exit(1);
                    }
                }
            }
            effects::out!("開啟本地核准後，Pi 執行危險指令（bash/PowerShell/cmd）前會跳核准卡；agent 可用 meowse_mcp_list / meowse_mcp_call 呼叫公司內 MCP、用 meowse_browser_* 操作本機 Chrome/Edge、用 meowse_schedule_*/meowse_memory_* 建排程與查/存/忘記憶、用 meowse_card_list/meowse_card_agenda/meowse_card_options 出結構化卡片、用 meowse_document_create 產 PDF/DOCX/XLSX/CSV/PPTX/HTML 文件進 Library（權限與接管都由 Meowse 把關）。");
        },
            Some("autostart") => match args.get(1).map(|s| s.as_str()) {
            Some("on") => match desktop::autostart_set(&home, true) {
                Ok(d) => effects::out!("開機啟動已開啟：{}", d),
                Err(e) => { effects::log!("開啟失敗：{}", e); effects::process_exit(1); }
            },
            Some("off") => match desktop::autostart_set(&home, false) {
                Ok(d) => effects::out!("開機啟動已關閉：{}", d),
                Err(e) => { effects::log!("關閉失敗：{}", e); effects::process_exit(1); }
            },
            Some("status") | None => {
                let (on, detail) = desktop::autostart_status();
                effects::out!("開機啟動：{}（{}）", if on { "開" } else { "關" }, detail);
            }
            _ => { effects::log!("用法：meowse autostart on|off|status"); effects::process_exit(2); }
        },
            Some("quick-chat") => {
            let start = args.iter().any(|a| a == "--start");
            match desktop::quick_chat(&home, start) {
                Ok(d) => effects::out!("{}", d),
                Err(e) => { effects::log!("{}", e); effects::process_exit(1); }
            }
        },
        _ => return false,
    }
    true
}

/// Phase5：cli_extension_desktop 分組 2/2（arm 逐字搬移，順序不變）
fn cli_extension_desktop_b(args: &[String], home: &std::path::Path, _token: &str, _force_demo: bool) -> bool {
    let args: Vec<String> = args.to_vec();
    let home = home.to_path_buf();
    match args.first().map(|s| s.as_str()) {
            Some("notify") => {
            let kind = if args.iter().any(|a| a == "--approval") {
                desktop::NotifyKind::Approval
            } else {
                desktop::NotifyKind::Info
            };
            let text: Vec<&str> = args[1..].iter().map(|s| s.as_str())
                .filter(|a| !a.starts_with("--")).collect();
            if text.is_empty() {
                effects::log!("用法：meowse notify <標題> <內容> [--approval]");
                effects::process_exit(2);
            }
            let outcome = desktop::notify(&home, text[0], &text[1..].join(" "), kind);
            effects::out!("{}", outcome.describe());
        },
        _ => return false,
    }
    true
}


/// Phase3 深度攤平：update 檢查結果處理（原 cli_update arm 本體）。
fn cli_update_info(args: &[String], home: &std::path::Path, info: &serde_json::Value,
                   headers: &[(String, String)]) {
    let latest = info["latest"].as_str().unwrap_or("");
    if info["updateAvailable"].as_bool() != Some(true) {
        effects::out!("已是最新版 v{}（來源最新 v{}，{}）", VERSION, latest, info["sourceLabel"].as_str().unwrap_or(""));
    } else if args.iter().any(|a| a == "--check") {
        effects::out!("有新版 v{}（目前 v{}）：{}", latest, VERSION,
            info["htmlUrl"].as_str().unwrap_or(""));
        effects::out!("執行 `meowse update` 下載並替換（備份舊版+校驗 checksum，重啟生效）");
    } else {
        match meowse::v10::download_update_auth(
            info["assetUrl"].as_str().unwrap_or(""),
            info["checksumsUrl"].as_str().unwrap_or(""),
            info["assetName"].as_str().unwrap_or(""),
            headers,
            info["sha256"].as_str().unwrap_or(""),
        ) {
            Ok((bytes, verified, digest)) => {
                let exe = effects::current_exe().unwrap_or_else(|_| {
                    effects::log!("找不到目前執行檔路徑");
                    effects::process_exit(1);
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
                        effects::out!(
                            "已更新 v{} -> v{}（{} bytes，sha256 {}…，checksum {}）。舊版備份：{}。{}",
                            VERSION, latest, bytes.len(), &digest[..12],
                            if verified { "已校驗" } else { "來源未提供 SHA256，未校驗" },
                            backup.display(), restart_note)
                    }
                    Err(e) => { effects::log!("更新失敗：{}", e); effects::process_exit(1); }
                }
            }
            Err(e) => { effects::log!("下載失敗：{}", e); effects::process_exit(1); }
        }
    }
}

/// update 指令（Phase2 自 main 抽出，arm 本體逐字搬移；回傳是否已處理）
pub(super) fn cli_update(args: &[String], home: &std::path::Path, _token: &str, _force_demo: bool) -> bool {
    let args: Vec<String> = args.to_vec();
    let home = home.to_path_buf();
    match args.first().map(|s| s.as_str()) {
            Some("update") => {
            let settings = meowse::v10::load_update_settings(&home);
            // CLI 讀不到已解鎖憑證庫：vault 認證會誠實報錯並給下一步
            let checked = meowse::v10::check_update(&settings, VERSION, None)
                .and_then(|info| {
                    meowse::v10::auth_headers(&settings, None)
                        .map(|headers| (info, headers))
                });
            match checked {
                Ok((info, headers)) => cli_update_info(&args, &home, &info, &headers),
                Err(e) => {
                    effects::log!("檢查更新失敗：{}", e);
                    effects::process_exit(1);
                }
            }
        },
        _ => return false,
    }
    true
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
        effects::out!("{}", serde_json::to_string_pretty(&doc).unwrap_or_default());
        return;
    }
    effects::out!("🐱 Meowse status（本機 binary v{}）", VERSION);
    match &live {
        Some(v) => {
            let svc = &v["service"];
            effects::out!("服務：執行中 v{}（{}）", v["version"].as_str().unwrap_or("?"),
                if v["demo"].as_bool().unwrap_or(false) { "DEMO 模式" } else { "Pi 模式" });
            effects::out!("狀態列：{}", svc["headline"]["label"].as_str().unwrap_or("閒置"));
            effects::out!("等待核准：{}；子代理執行中：{}；排程執行中：{}；巡邏：{}；未讀 Inbox：{}",
                svc["pendingApprovals"], svc["subagentsRunning"],
                svc["schedulesRunning"],
                if svc["patrolRunning"].as_bool().unwrap_or(false) { "執行中" } else { "無" },
                svc["unreadInbox"]);
            let upd = &svc["update"];
            effects::out!("更新：模式 {}；最新已知 {}；{}；{}",
                upd["mode"].as_str().unwrap_or("notify"),
                if upd["lastLatest"].as_str().unwrap_or("").is_empty() { "未知".into() }
                    else { format!("v{}", upd["lastLatest"].as_str().unwrap_or("")) },
                if upd["updateAvailable"].as_bool().unwrap_or(false) { "有新版" } else { "無新版" },
                if upd["pendingRestart"].as_bool().unwrap_or(false) { "已套用待重啟" }
                    else if upd["downloaded"].as_bool().unwrap_or(false) { "已下載待套用" }
                    else { "無待套用更新" });
            if !upd["lastError"].as_str().unwrap_or("").is_empty() {
                effects::out!("更新檢查錯誤（離線誠實顯示）：{}", upd["lastError"].as_str().unwrap_or(""));
            }
        }
        None => {
            effects::out!("服務：離線（連不上執行中服務{}）",
                if live_error.is_empty() { String::new() } else { format!("：{}", live_error) });
        }
    }
    for line in meowse::v14::doctor_lines(home) {
        effects::out!("{}", line);
    }
}


pub(super) fn serve(home: std::path::PathBuf, token: String, force_demo: bool, args: &[String]) {

    // v0.15 真單例鎖：檔案鎖仲裁（非 check-then-write 競態），
    // 第二實例誠實提示既有 pid/埠；supervised 時以專屬退出碼告知
    // supervisor 停下（不以 0 裝正常造成靜默無 watchdog）。
    let mut _singleton_guard: Option<meowse::v15::SingletonGuard> = None;
    if !args.iter().any(|a| a == "--allow-multiple") {
        match meowse::v15::acquire_singleton(&home.join("instance.lock"), 0) {
            Ok(g) => _singleton_guard = Some(g),
            Err(meowse::v15::AcquireError::AlreadyRunning { info }) => {
                effects::out!("🐱 Meowse 已在執行（pid {}，http://127.0.0.1:{}/）。", info.pid, info.port);
                effects::out!("   不重複啟動以免雙開搶資料/profile；要強制第二個實例加 --allow-multiple。");
                if meowse::v14::is_supervised() {
                    effects::process_exit(meowse::v14::ALREADY_RUNNING_EXIT_CODE);
                }
                return;
            }
            Err(e) => {
                effects::log!("單例鎖取得失敗（{}），為避免雙開寫壞資料，停止啟動。", e);
                effects::process_exit(1);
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
    let env_bind = effects::env_var("MEOWSE_BIND").ok();
    let (bind_addr, bind_source) = match http::resolve_bind_addr(
        cli_bind, env_bind.as_deref(), &cfg_bind) {
        Ok(v) => v,
        Err(e) => { effects::log!("[meowse] {}", e); effects::process_exit(2); }
    };
    let app = App::new(home.clone(), token.clone(), force_demo);
    let mut port: u16 = effects::env_var("MEOWSE_PORT")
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
        if effects::tcp_listen((bind_addr.as_str(), p)).is_ok() {
            chosen = Some(p);
            break;
        }
    }
    let port = match chosen {
        Some(p) => p,
        None => {
            effects::log!("找不到可用埠（{} 起 20 個都被占用）", port);
            effects::process_exit(1);
        }
    };
    if let Some(g) = _singleton_guard.as_mut() {
        let _ = g.update_port(port);
    }
    app.set_api_base(format!("http://127.0.0.1:{}", port));
    app.set_serve_addr(&bind_addr, port);
    app.ensure_presence_loop();
    let _ = meowse::v12::write_instance_lock(&home, port);
    let url = format!("http://127.0.0.1:{}/?token={}", port, token);
    effects::out!("🐱 Meowse v{} 啟動", VERSION);
    effects::out!("   資料目錄：{}", home.display());
    if app.demo {
        effects::out!("   ⚠️ DEMO 模式：找不到 Pi（或指定 --demo），目前是 echo agent，不是真 agent。");
        effects::out!("      跑 `meowse doctor` 看原因與修法。");
    } else {
        let info = app.pi_info.lock_recover().clone();
        effects::out!("   Pi：{}（{}）", info.path, info.version);
    }
    effects::out!("   開啟：{}", url);
    if bind_addr == http::DEFAULT_BIND_ADDR {
        let lan_urls: Vec<String> = meowse::v11::lan_ipv4_addresses().iter()
            .map(|ip| format!("http://{}:{}/", ip, port)).collect();
        effects::out!("   ⚠️ 主 server 綁定 {}:{}（來源：{}）：同一區網的裝置連得到{}。",
            bind_addr, port, bind_source,
            if lan_urls.is_empty() { String::new() }
            else { format!("（{}）", lan_urls.join("、")) });
        effects::out!("      所有 API 需隨機 token（無 token 一律拒絕＋失敗限流），但主埠是 HTTP 明文：");
        effects::out!("      帶 token 的完整網址等同鑰匙，不要分享、不要把埠轉發到外網；只想本機用請加 --bind 127.0.0.1（或設定＞一般＞區網存取改綁定位址，重啟生效）。Ctrl+C 結束");
    } else {
        effects::out!("   （只綁 {} localhost + 隨機 token，區網連不到；來源：{}；Ctrl+C 結束）",
            bind_addr, bind_source);
    }
    let _ = std::io::stdout().flush();
    serve_background_threads(&app, &home);
    serve_desktop(&app, &home, &url, port, args);
    serve_lan_and_listen(&app, &home, &bind_addr, port, args, &url);
}


/// 排程迴圈 + stop/restart 請求檔監看（Phase2 自 serve 抽出，本體逐字搬移）
fn serve_background_threads(app: &Arc<App>, home: &std::path::PathBuf) {
    let sched_app = app.clone();
    effects::spawn_thread(move || sched_app.scheduler_loop());

    // v0.14 stop/restart 請求檔監看（CLI stop/restart）：stop 正常退出
    // （supervisor 不重啟）；restart 在 supervisor 模式以退出碼 75 請求
    // 重啟，無 supervisor 時誠實忽略（supervisor 本身也會監看並處理）。
    {
        let poll_home = home.clone();
        let started = util::now_ms();
        effects::spawn_thread(move || loop {
            effects::pause(std::time::Duration::from_millis(500));
            if meowse::v14::request_pending(&meowse::v14::stop_request_path(&poll_home), started) {
                effects::out!("[meowse] 收到停止請求，正常退出");
                effects::process_exit(0);
            }
            if meowse::v14::request_pending(&meowse::v14::restart_request_path(&poll_home), started) {
                if meowse::v14::is_supervised() {
                    effects::out!("[meowse] 收到重啟請求，交 supervisor 重新啟動");
                    effects::process_exit(meowse::v14::RESTART_EXIT_CODE);
                } else {
                    let _ = effects::delete_file(meowse::v14::restart_request_path(&poll_home));
                    effects::out!("[meowse] 收到重啟請求但以 --no-supervisor 執行，忽略（請手動重啟）");
                }
            }
        });
    }
}


/// 桌面常駐：runtime.json + 系統匣 + 未讀輪詢（Phase2 自 serve 抽出，本體逐字搬移）
fn serve_desktop(app: &Arc<App>, home: &std::path::PathBuf, url: &String, port: u16, args: &[String]) {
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
                effects::out!("[desktop] proactive {}", if paused { "paused" } else { "resumed" });
            }),
            on_quit: Arc::new(|| {
                effects::out!("[desktop] quit from tray");
                effects::process_exit(0);
            }),
        });
        desktop::start_desktop(hooks);
        // 未讀數輪詢（v0.9：快照+journal mtime 變化才以 load_db_readonly
        // 精確重播讀取，寫入後立即正確、不等 compaction）；
        // 待核准數由 app attach_desktop 鉤子寫入
        let poll_home = home.clone();
        let poll_shared = shared.clone();
        effects::spawn_thread(move || {
            let mut last_stamp: Option<(Option<std::time::SystemTime>, Option<std::time::SystemTime>)> = None;
            loop {
                let stamp = (
                    effects::metadata(poll_home.join("data.json"))
                        .and_then(|m| m.modified()).ok(),
                    effects::metadata(poll_home.join(meowse::store::JOURNAL_FILE))
                        .and_then(|m| m.modified()).ok(),
                );
                if Some(stamp) != last_stamp {
                    last_stamp = Some(stamp);
                    if let Some(db) = meowse::store::load_db_readonly(&poll_home) {
                        let unread = db.inbox.iter().filter(|i| !i.read).count();
                        poll_shared.unread.store(unread, std::sync::atomic::Ordering::SeqCst);
                    }
                }
                effects::pause(std::time::Duration::from_secs(5));
            }
        });
        effects::out!("   桌面常駐：系統匣/快捷鍵啟動中（狀態見 desktop-status.json 或 `meowse doctor`；--no-tray 可停用）");
    } else {
        shared.set_tray_status("disabled via --no-tray");
        shared.set_hotkey_status("disabled via --no-tray");
    }
}


/// 開瀏覽器 + 區網模式 + 主 server 監聽（阻塞）（Phase2 自 serve 抽出，本體逐字搬移）
fn serve_lan_and_listen(app: &Arc<App>, home: &std::path::PathBuf, bind_addr: &str, port: u16, args: &[String], url: &str) {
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
                effects::out!("   ⚠️ 區網存取已開啟（{}）：{}",
                    if v11.lan.use_tls { "HTTPS 自簽" } else { "HTTP 明文，強烈建議開 TLS" },
                    status["urls"].as_array()
                        .map(|u| u.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(" "))
                        .unwrap_or_default());
                effects::out!("      只在信任網路使用；裝置 token 在 Settings 管理/撤銷。");
            }
            Err(e) => effects::out!("   ⚠️ 區網存取啟動失敗：{}", e),
        }
    }
    let handler_app = app.clone();
    let handler: http::Handler = Arc::new(move |req: Request| -> Response { handler_app.handle(req) });
    if let Err(e) = http::serve_on(&bind_addr, port, handler) {
        effects::log!("server 啟動失敗（綁 {}:{}）：{}", bind_addr, port, e);
        effects::process_exit(1);
    }
}



fn open_browser(url: &str) {
    let _ = desktop::open_url(url);
}


fn doctor(home: &std::path::Path) {

    effects::out!("🐱 Meowse doctor（v{}）", VERSION);
    effects::out!("資料目錄：{}（{}）", home.display(), if effects::path_exists(&(home)) { "存在" } else { "尚未建立，首次啟動會建立" });
    let writable = {
        let _ = effects::ensure_dir_all(home);
        let probe = home.join(".doctor-probe");
        let ok = effects::write_bytes(&probe, b"ok").is_ok();
        let _ = effects::delete_file(&probe);
        ok
    };
    effects::out!("資料目錄可寫：{}", if writable { "是" } else { "否 ⚠️" });

    // 讀設定（不建立完整 App，避免副作用；v0.9 journal 精確讀取）
    let cfg: meowse::store::Config = meowse::store::load_db_readonly(home)
        .map(|db| db.config)
        .unwrap_or_default();
    effects::out!("模型 pattern：deep=「{}」 fast=「{}」 thinking={}", cfg.deep_pattern, cfg.fast_pattern, cfg.thinking);
    // v0.24.2 資料版本與遷移備份位置
    for line in meowse::store::data_version_doctor_lines(home) {
        effects::out!("{}", line);
    }
    let info = doctor_pi(home, &cfg);
    doctor_integrations(home, &cfg, &info);
    doctor_v11(home, &cfg);
}


/// Pi 偵測與模型探測（Phase2 自 doctor 抽出，本體逐字搬移）
fn doctor_pi(home: &std::path::Path, cfg: &meowse::store::Config) -> pi::PiInfo {
    let info = pi::find_pi(&cfg.pi_path);
    if info.found {
        effects::out!("Pi：找到 {}（版本：{}）", info.path, info.version);
        effects::out!("Pi 解析：kind={} via={} spawn={}", info.kind, info.via, info.spawn_preview);
        match pi::probe_models(&info.path, home) {
            Ok(models) => {
                effects::out!("可用模型（{} 個）：", models.len());
                for m in &models {
                    effects::out!(
                        "  - {}/{}（{}）",
                        m["provider"].as_str().unwrap_or("?"),
                        m["id"].as_str().unwrap_or("?"),
                        m["name"].as_str().unwrap_or("")
                    );
                }
                for (label, pattern) in [("deep", &cfg.deep_pattern), ("fast", &cfg.fast_pattern)] {
                    match util::match_model(&models, pattern) {
                        Some((i, reason)) => effects::out!(
                            "{} 路由 → {}/{}（{}）",
                            label,
                            models[i]["provider"].as_str().unwrap_or("?"),
                            models[i]["id"].as_str().unwrap_or("?"),
                            reason
                        ),
                        None => effects::out!("{} 路由 → 無可用模型 ⚠️", label),
                    }
                }
            }
            Err(e) => effects::out!("模型探測失敗：{} ⚠️（Pi 已找到但 RPC 無回應，檢查 Pi 設定/provider）", e),
        }
    } else {
        effects::out!("Pi：找不到 ⚠️");
        effects::out!("  原因：{}", info.error);
        effects::out!("  {}", info.hint);
        effects::out!("  在接上真 Pi 之前，Meowse 會以明確標示的 DEMO 模式（echo agent）運行。");
    }
    info
}
