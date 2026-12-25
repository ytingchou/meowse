// Phase3 拆分：自 src/main.rs 機械搬移，行為不變。
use super::*;


/// extension / 綁定 / MCP / 瀏覽器診斷（Phase2 自 doctor 抽出，本體逐字搬移）
pub(super) fn doctor_integrations(home: &std::path::Path, cfg: &meowse::store::Config, info: &pi::PiInfo) {
    // v0.16.2：四個 extension 統一診斷（安裝/版本/大小/parse+schema 風險/工具總數）
    for line in meowse::v162::extension_doctor_lines(&meowse::v162::extension_dir()) {
        effects::out!("{}", line);
    }
    effects::out!("（是否跳核准卡取決於設定＞權限的「本地核准」（預設關）；未安裝 agent-tools 時 agent 不能建排程/查記憶；每句出錯先跑 `meowse uninstall-extension` 驗證）");
    let port = cfg.port;
    let env_bind = effects::env_var("MEOWSE_BIND").ok();
    match http::resolve_bind_addr(None, env_bind.as_deref(), &cfg.bind_addr) {
        Ok((bind_addr, source)) => {
            effects::out!(
                "主 server 綁定：{}:{}（來源：{}；啟動時 --bind 可再覆寫）{}",
                bind_addr, port, source,
                if bind_addr == http::DEFAULT_BIND_ADDR {
                    " ⚠️ 區網可達，靠隨機 token 保護（HTTP 明文，勿分享帶 token 的網址、勿轉發到外網；改回只限本機：--bind 127.0.0.1 或設定 bindAddr）"
                } else {
                    "（只限本機，區網連不到）"
                }
            );
            effects::out!(
                "埠 {}（{}）：{}",
                port, bind_addr,
                if effects::tcp_listen((bind_addr.as_str(), port)).is_ok() {
                    "可用"
                } else {
                    "被占用（啟動時會自動往上找；服務執行中也會顯示被占用）"
                }
            );
        }
        Err(e) => effects::out!("主 server 綁定：⚠️ {}", e),
    }
    // v0.3 公司內 MCP
    let mgr = mcp::McpManager::new(home.to_path_buf());
    let mcp_doc = mgr.doctor_json(true);
    effects::out!(
        "MCP 設定檔：{}（{}）",
        mcp_doc["configPath"].as_str().unwrap_or(""),
        if mcp_doc["exists"].as_bool().unwrap_or(false) { "存在" } else { "不存在，尚無 MCP server" }
    );
    if let Some(rows) = mcp_doc["servers"].as_array() {
        for r in rows {
            effects::out!(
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
        effects::out!(
            "瀏覽器：找到 {} {}（{}）",
            bdoc["browser"]["kind"].as_str().unwrap_or(""),
            bdoc["browser"]["version"].as_str().unwrap_or(""),
            bdoc["browser"]["path"].as_str().unwrap_or("")
        );
    } else {
        effects::out!("瀏覽器：找不到 Chrome/Edge ⚠️");
        effects::out!("  {}", bdoc["hint"].as_str().unwrap_or(""));
    }
    effects::out!(
        "瀏覽器 profile：{}（{}，登入狀態只存這裡，不碰日常 profile）",
        bdoc["profileDir"].as_str().unwrap_or(""),
        if bdoc["profileExists"].as_bool().unwrap_or(false) { "已建立" } else { "尚未建立，首次啟動會建立" }
    );
    effects::out!(
        "瀏覽器狀態：{}（CDP port：{}，evaluate={}，attach={}）",
        bdoc["state"].as_str().unwrap_or("?"),
        bdoc["cdpPort"],
        bdoc["evaluate"].as_str().unwrap_or("ask"),
        if bdoc["attach"].as_str().unwrap_or("").is_empty() { "無（Meowse 自己啟動）" } else { bdoc["attach"].as_str().unwrap_or("") }
    );
    effects::out!("真 Pi 整合狀態：{}", if info.found { "已偵測到 Pi，RPC 探測結果如上" } else { "未驗證（本機沒有 Pi）" });
    for line in desktop::doctor_lines(home) {
        effects::out!("{}", line);
    }
}


/// 時區/ntfy/區網/備份/語音/SQLite/supervisor/更新診斷（Phase2 自 doctor 抽出，本體逐字搬移）
pub(super) fn doctor_v11(home: &std::path::Path, cfg: &meowse::store::Config) {
    // v0.11：時區/ntfy/區網/備份/語音
    effects::out!("時區：{}（目前 {}）", cfg.timezone_name,
        meowse::v11::fmt_in_zone(&cfg.timezone_name, util::now_ms()));
    let v11 = meowse::v11::load_v11_settings(home);
    effects::out!("ntfy 推送：{}（server {}，topic {}）",
        if v11.ntfy.enabled { "開" } else { "關" },
        v11.ntfy.server,
        if v11.ntfy.topic.is_empty() { "未設定" } else { "已設定" });
    effects::out!("區網存取（獨立 TLS listener，與主 server 綁定分開）：{}（埠 {}，{}）",
        if v11.lan.enabled { "開 ⚠️" } else { "關（預設）" },
        v11.lan.port,
        if v11.lan.use_tls { "HTTPS 自簽" } else { "HTTP 明文" });
    match meowse::v11::load_tls_config(home) {
        Ok(Some((_, info))) => effects::out!("TLS 憑證：{} SAN={} 到期={}",
            &info.fingerprint_sha256[..16],
            info.sans.join(","),
            info.not_after_ms.map(|t| util::fmt_local(t, cfg.timezone_offset_minutes)).unwrap_or_default()),
        Ok(None) => effects::out!("TLS 憑證：尚未產生（開區網 TLS 時自動自簽）"),
        Err(e) => effects::out!("TLS 憑證：⚠️ {}", e),
    }
    effects::out!("自動加密備份：{}（每 {} 小時，保留 {} 份；密碼只存記憶體）",
        if v11.backup.auto_enabled { "開" } else { "關" },
        v11.backup.interval_hours, v11.backup.keep);
    let voice = meowse::v11::voice_status(home, &v11.voice);
    if voice.ready {
        effects::out!("語音轉錄：whisper 就緒（{}，{}，模型 {}）",
            voice.whisper_path, voice.whisper_flavor, voice.model_path);
    } else {
        effects::out!("語音轉錄：未就緒，缺 {}（瀏覽器聽寫仍可用）", voice.missing.join("、"));
    }
    // v0.13 SQLite 本地資料庫
    for line in meowse::v13::doctor_lines(home) {
        effects::out!("{}", line);
    }
    // v0.14 supervisor watchdog + 更新模式
    for line in meowse::v14::doctor_lines(home) {
        effects::out!("{}", line);
    }
    let upd = meowse::v10::load_update_settings(home);
    effects::out!("更新來源：{}；每日自動檢查 {}；認證方式 {}（只存引用名稱）",
        upd.source_label(),
        if upd.enabled { "開" } else { "關（預設）" },
        upd.auth_kind);
    effects::out!("更新模式：{}（notify 只通知 / download 自動下載 / auto 自動套用重啟）；最新已知 {}；已下載 {}；上次套用確認 {}",
        upd.mode,
        if upd.last_latest.is_empty() { "未知".into() } else { format!("v{}", upd.last_latest) },
        if upd.downloaded_version.is_empty() { "無".into() } else { format!("v{}", upd.downloaded_version) },
        if upd.last_applied_version.is_empty() { "無".into() } else { format!("v{}", upd.last_applied_version) });
    if !upd.last_error.is_empty() {
        effects::out!("更新檢查錯誤（離線誠實顯示）：{}", upd.last_error);
    }
    if let Some(p) = meowse::v14::load_pending_update(home) {
        effects::out!("待確認更新：v{} -> v{}（備份 {}；重啟後新版確認版本，啟動失敗 supervisor 自動回退）",
            p.from_version, p.to_version, p.backup_path);
    }
}



/// ask 模式起一個臨時本機 API，讓 Pi 的 MCP extension 能回呼 Meowse（核准卡需 UI，ask 模式 ask 工具會逾時被擋並誠實回報）
pub(super) fn start_ephemeral_api(app: &Arc<App>) {
    for port in 17788..17808u16 {
        if effects::tcp_listen(("127.0.0.1", port)).is_ok() {
    app.set_api_base(format!("http://127.0.0.1:{}", port));
            let handler_app = app.clone();
            let handler: http::Handler =
                Arc::new(move |req: Request| -> Response { handler_app.handle(req) });
            effects::spawn_thread(move || {
                let _ = http::serve(port, handler);
            });
            return;
        }
    }
}


pub(super) fn mcp_cli(home: &std::path::Path, args: &[String]) {
    let mgr = mcp::McpManager::new(home.to_path_buf());
    match args.first().map(|s| s.as_str()) {
        Some("list") | None => mcp_cli_list(&mgr),
        Some("test") => {
            let Some(name) = args.get(1) else {
                effects::log!("用法：meowse mcp test <name>");
                effects::process_exit(2);
            };
            let v = mgr.test(name);
            effects::out!("{}", serde_json::to_string_pretty(&v).unwrap_or_default());
            if v["ok"].as_bool() != Some(true) {
                effects::process_exit(1);
            }
        }
        Some("tools") => {
            let Some(name) = args.get(1) else {
                effects::log!("用法：meowse mcp tools <name>");
                effects::process_exit(2);
            };
            match mgr.tools(name, true) {
                Ok(tools) => {
                    for t in &tools {
                        effects::out!("- {} [{}] 權限={} {}",
                            t["name"].as_str().unwrap_or("?"),
                            if t["readOnly"].as_bool().unwrap_or(false) { "讀" } else { "寫" },
                            t["permission"].as_str().unwrap_or("?"),
                            t["description"].as_str().unwrap_or(""));
                    }
                }
                Err(e) => {
                    effects::log!("失敗：{}", e);
                    effects::process_exit(1);
                }
            }
        }
        Some("call") => mcp_cli_call(&mgr, args),
        _ => {
            effects::log!("用法：meowse mcp list|test <name>|tools <name>|call <name> <tool> '<json>' [--yes]");
            effects::process_exit(2);
        }
    }
}


/// `meowse mcp list`（Phase6.5 自 mcp_cli 抽出，本體逐字搬移）。
fn mcp_cli_list(mgr: &mcp::McpManager) {
    let v = mgr.list_json();
    effects::out!("設定檔：{}（{}）", v["configPath"].as_str().unwrap_or(""),
        if v["exists"].as_bool().unwrap_or(false) { "存在" } else { "不存在" });
    if !v["parseError"].as_str().unwrap_or("").is_empty() {
        effects::log!("解析錯誤：{}", v["parseError"].as_str().unwrap_or(""));
        effects::process_exit(1);
    }
    let servers = v["servers"].as_array().cloned().unwrap_or_default();
    if servers.is_empty() {
        effects::out!("尚無 MCP server。到 Meowse 的 Skills/MCP 分頁新增，或編輯 mcp.json（格式見 docs/mcp.zh-TW.md）。");
    }
    for s in &servers {
        effects::out!("- {}（{}）{} 狀態={} 工具={} 背景={}",
            s["name"].as_str().unwrap_or("?"),
            s["transport"].as_str().unwrap_or("?"),
            if s["enabled"].as_bool().unwrap_or(false) { "已啟用" } else { "未啟用" },
            s["status"].as_str().unwrap_or("?"),
            s["toolCount"],
            if s["allowBackground"].as_bool().unwrap_or(false) { "可" } else { "不可" });
    }
}


/// `meowse mcp call`（Phase6.5 自 mcp_cli 抽出，本體逐字搬移）。
fn mcp_cli_call(mgr: &mcp::McpManager, args: &[String]) {
    let (Some(name), Some(tool)) = (args.get(1), args.get(2)) else {
        effects::log!("用法：meowse mcp call <name> <tool> '<json>' [--yes]");
        effects::process_exit(2);
    };
    let yes = args.iter().any(|a| a == "--yes");
    let json_arg = args.get(3).filter(|a| !a.starts_with("--")).cloned().unwrap_or_else(|| "{}".into());
    let arguments: serde_json::Value = match serde_json::from_str(&json_arg) {
        Ok(v) => v,
        Err(e) => {
            effects::log!("arguments 不是合法 JSON：{}", e);
            effects::process_exit(2);
        }
    };
    let cfg = match mgr.find(name) {
        Ok(c) => c,
        Err(e) => {
            effects::log!("失敗：{}", e);
            effects::process_exit(1);
        }
    };
    if !cfg.enabled {
        effects::log!("server「{}」未啟用，先在 UI 啟用。", name);
        effects::process_exit(1);
    }
    let tools = match mgr.tools(name, false) {
        Ok(t) => t,
        Err(e) => {
            effects::log!("失敗：{}", e);
            effects::process_exit(1);
        }
    };
    let Some(def) = tools.iter().find(|t| t["name"].as_str() == Some(tool.as_str())) else {
        effects::log!("server「{}」沒有工具「{}」", name, tool);
        effects::process_exit(1);
    };
    match def["permission"].as_str().unwrap_or("ask") {
        "deny" => {
            effects::log!("工具 {}.{} 權限為 deny，已阻擋。", name, tool);
            effects::process_exit(1);
        }
        "ask" if !yes => {
            effects::log_plain!("工具 {}.{} 是寫入/需核准類，確定執行？[y/N] ", name, tool);
            let _ = std::io::stdout().flush();
            let mut line = String::new();
            let _ = std::io::stdin().read_line(&mut line);
            if !matches!(line.trim().to_lowercase().as_str(), "y" | "yes") {
                effects::log!("已取消，未執行。");
                effects::process_exit(1);
            }
        }
        _ => {}
    }
    match mgr.call_raw(&cfg, tool, arguments) {
        Ok(v) => effects::out!("{}", serde_json::to_string_pretty(&v).unwrap_or_default()),
        Err(e) => {
            effects::log!("失敗：{}", e);
            effects::process_exit(1);
        }
    }
}


pub(super) fn browser_cli(home: &std::path::Path, args: &[String]) {
    let mgr = browser::BrowserManager::new(home.to_path_buf());
    let print_result = |v: &serde_json::Value| {
        effects::out!("{}", serde_json::to_string_pretty(v).unwrap_or_default());
    };
    let fail = |e: browser::BrowserError| -> ! {
        effects::log!("失敗：{}", e.message);
        effects::log!("修法：{}", e.hint);
        effects::process_exit(1);
    };
    match args.first().map(|s| s.as_str()) {
        Some("status") | None => {
            let v = mgr.status_json();
            match v["browser"].as_object() {
                Some(b) => effects::out!(
                    "瀏覽器：{} {}（{}）",
                    b["kind"].as_str().unwrap_or(""),
                    b["version"].as_str().unwrap_or(""),
                    b["path"].as_str().unwrap_or("")
                ),
                None => effects::out!("瀏覽器：找不到 Chrome/Edge（跑 `meowse doctor` 看修法）"),
            }
            effects::out!(
                "狀態：{}（headless={}，CDP port={}，profile={}）",
                v["state"].as_str().unwrap_or("?"),
                v["headless"],
                v["port"],
                v["profileDir"].as_str().unwrap_or("")
            );
            if let Some(tabs) = v["tabs"].as_array() {
                for t in tabs {
                    effects::out!(
                        "  {} {} — {}",
                        if t["active"].as_bool().unwrap_or(false) { "*" } else { "-" },
                        t["title"].as_str().unwrap_or(""),
                        t["url"].as_str().unwrap_or("")
                    );
                }
            }
            if !v["lastError"].as_str().unwrap_or("").is_empty() {
                effects::out!("最近錯誤：{}（{}）", v["lastError"], v["lastHint"]);
            }
        }
        Some("open") => {
            let Some(url) = args.get(1).filter(|a| !a.starts_with("--")) else {
                effects::log!("用法：meowse browser open <url> [--headless] [--yes]");
                effects::process_exit(2);
            };
            let headless = args.iter().any(|a| a == "--headless");
            let yes = args.iter().any(|a| a == "--yes");
            // per-site 權限：deny 擋、ask 在終端問（--yes 跳過）
            let cfg = browser::load_config(home);
            let (host, permission) =
                browser::permission_for_url(&cfg, &browser::normalize_url(url));
            match permission.as_str() {
                "deny" => {
                    effects::log!("網站 {} 權限為 deny，已阻擋。到 Meowse 瀏覽器分頁調整權限。", host);
                    effects::process_exit(1);
                }
                "ask" if !yes => {
                    effects::log_plain!("首次造訪 {}，允許瀏覽器開啟？[y/N] ", host);
                    let _ = std::io::stdout().flush();
                    let mut line = String::new();
                    let _ = std::io::stdin().read_line(&mut line);
                    if !matches!(line.trim().to_lowercase().as_str(), "y" | "yes") {
                        effects::log!("已取消，未開啟。");
                        effects::process_exit(1);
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
                effects::out!("截圖已存 Library：{}", v["path"].as_str().unwrap_or(""));
                print_result(&v);
            }
            Err(e) => fail(e),
        },
        Some("close") => match mgr.stop("cli") {
            Ok(v) => effects::out!("{}", v["message"].as_str().unwrap_or("已關閉")),
            Err(e) => fail(e),
        },
        _ => {
            effects::log!("用法：meowse browser status|open <url> [--headless] [--yes]|extract|screenshot|close");
            effects::process_exit(2);
        }
    }
}
