//! app::integrations — Telegram、workflow、MCP OAuth、媒體、Library 與 v12 API。
//! 自 src/app.rs 機械式拆出（v0.23.1）：方法本體逐字搬移，
//! 私有方法改 pub(super) 供 app 子模組互呼，行為不變。

#[allow(unused_imports)]
use super::*;

// ============================ v0.12 收尾版 ============================

impl App {
    pub(super) fn init_v12(self: &Arc<Self>) {
        // vault 引用解析器（MCP env/header 的 vault:name）
        let weak = Arc::downgrade(self);
        mcp::set_vault_resolver(Arc::new(move |s: &str| {
            let app = weak.upgrade().ok_or("app 已結束")?;
            app.expand_vault_refs_gated(s)
        }));
        // MCP 反向請求 context（roots/sampling/elicitation）
        let weak2 = Arc::downgrade(self);
        let weak3 = Arc::downgrade(self);
        let workspace = self.home.join("workspace");
        mcp::set_reverse_context(crate::v12::ReverseContext {
            roots: vec![
                (format!("file://{}", workspace.display()), "workspace".into()),
                (format!("file://{}", self.home.display()), "meowse-home".into()),
            ],
            sampler: Some(Arc::new(move |system: &str, prompt: &str| {
                let app = weak2.upgrade().ok_or("app 已結束")?;
                if app.demo {
                    return Err("Pi 未連接（DEMO 模式），sampling 不可用".into());
                }
                let full = if system.is_empty() {
                    prompt.to_string()
                } else {
                    format!("{}\n\n{}", system, prompt)
                };
                app.run_oneshot(&full, "fast").map(|(text, _)| text)
            })),
            elicitor: Some(Arc::new(move |message: &str, schema: &Value| {
                let app = weak3.upgrade().ok_or("app 已結束")?;
                let prompt = crate::v12::elicitation_prompt_text(message, schema);
                let answer = app.ask_help_input("", "MCP server 需要資訊", &prompt);
                match answer {
                    Some(text) => Ok(crate::v12::parse_elicitation_input(schema, &text)),
                    None => Err("使用者取消 elicitation".into()),
                }
            })),
        });
        // OS keychain 自動解鎖（選配；失敗安靜跳過，手動解鎖仍可）
        if crate::v12::vault_exists(&self.home) && self.vault.lock().unwrap_or_else(|e| e.into_inner()).is_none() {
            if let Some(pass) = crate::v12::keychain_load_passphrase(&self.home) {
                if let Ok(data) = crate::v12::vault_unlock(&self.home, &pass) {
                    *self.vault.lock().unwrap_or_else(|e| e.into_inner()) = Some((pass, data));
                }
            }
        }
        // v0.21：啟動遷移舊明文 Network 密鑰（keychain 自動解鎖成功才
        // 真遷移；否則只標 pending，解鎖 vault 時再遷移）
        let _ = self.migrate_network_secrets();
        self.telegram_ensure_thread();
    }

    // ---------- Telegram 通道 ----------
    pub(super) fn telegram_credential(&self, settings: &crate::v12::TelegramSettings) -> Result<String, String> {
        if settings.credential_ref.trim().is_empty() {
            return Err("Telegram 憑證引用未設定（把 bot 憑證存進加密庫，引用填 vault:telegram-bot）".into());
        }
        self.vault_resolve(&settings.credential_ref)
    }

    pub(super) fn telegram_ready(&self) -> Option<(crate::v12::V12Settings, String)> {
        let settings = crate::v12::load_v12_settings(&self.home);
        if !settings.telegram.enabled || settings.telegram.allowed_chat_ids.is_empty() {
            return None;
        }
        let credential = self.telegram_credential(&settings.telegram).ok()?;
        Some((settings, credential))
    }

    pub(super) fn telegram_ensure_thread(self: &Arc<Self>) {
        if *self.telegram_running.lock().unwrap_or_else(|e| e.into_inner()) {
            return;
        }
        if self.telegram_ready().is_none() {
            return;
        }
        *self.telegram_running.lock().unwrap_or_else(|e| e.into_inner()) = true;
        let app = self.clone();
        std::thread::spawn(move || {
            loop {
                let Some((mut settings, credential)) = app.telegram_ready() else {
                    break;
                };
                let offset = settings.telegram.last_update_id + 1;
                let body = json!({"offset": offset, "timeout": 25});
                match crate::v12::telegram_call(&settings.telegram, &credential, "getUpdates", &body, 35) {
                    Ok(v) => {
                        for msg in crate::v12::parse_telegram_updates(&v) {
                            if msg.update_id >= settings.telegram.last_update_id {
                                settings.telegram.last_update_id = msg.update_id;
                            }
                            app.telegram_handle_message(&settings, &credential, &msg);
                        }
                        settings.telegram.last_status = format!("輪詢中（{}）", util::now_ms());
                        let _ = crate::v12::save_v12_settings(&app.home, &settings);
                    }
                    Err(e) => {
                        settings.telegram.last_status = e;
                        let _ = crate::v12::save_v12_settings(&app.home, &settings);
                        std::thread::sleep(Duration::from_secs(10));
                    }
                }
            }
            *app.telegram_running.lock().unwrap_or_else(|e| e.into_inner()) = false;
        });
    }

    pub(super) fn telegram_handle_message(
        self: &Arc<Self>,
        settings: &crate::v12::V12Settings,
        credential: &str,
        msg: &crate::v12::TelegramMessage,
    ) {
        if !settings.telegram.allowed_chat_ids.contains(&msg.chat_id) {
            // 非白名單：完全不回應（不洩漏 bot 用途），只記 activity
            let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            store.log_activity("telegram", &format!("忽略非白名單 chat {} 的訊息", msg.chat_id));
            store.save();
            return;
        }
        let send = |text: &str| {
            let _ = crate::v12::telegram_call(
                &settings.telegram, credential, "sendMessage",
                &crate::v12::telegram_send_body(&msg.chat_id, text), 15,
            );
        };
        match crate::v12::parse_telegram_command(msg) {
            crate::v12::TelegramCommand::Ignore => {}
            crate::v12::TelegramCommand::Help => {
                send("Meowse 通道：直接傳訊息會進主對話；/status 看狀態；核准卡會以按鈕送出，也可用 /allow <id>、/deny <id>。");
            }
            crate::v12::TelegramCommand::Status => {
                let pending = self.pending_helps.lock().unwrap_or_else(|e| e.into_inner()).len();
                let running = self.store.lock().unwrap_or_else(|e| e.into_inner()).db.subagents.iter()
                    .filter(|x| x.status == "running").count();
                send(&format!("Meowse 運行中。待核准 {}、子代理執行中 {}。", pending, running));
            }
            crate::v12::TelegramCommand::Allow(id) => {
                self.telegram_answer_help(&id, true);
                if !msg.callback_id.is_empty() {
                    let _ = crate::v12::telegram_call(&settings.telegram, credential,
                        "answerCallbackQuery", &json!({"callback_query_id": msg.callback_id, "text": "已允許"}), 10);
                }
                send("✅ 已允許");
            }
            crate::v12::TelegramCommand::Deny(id) => {
                self.telegram_answer_help(&id, false);
                if !msg.callback_id.is_empty() {
                    let _ = crate::v12::telegram_call(&settings.telegram, credential,
                        "answerCallbackQuery", &json!({"callback_query_id": msg.callback_id, "text": "已拒絕"}), 10);
                }
                send("⛔ 已拒絕");
            }
            crate::v12::TelegramCommand::Chat(text) => {
                *self.telegram_last_inbound.lock().unwrap_or_else(|e| e.into_inner()) = util::now_ms();
                let main_id = {
                    let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                    store.db.chats.iter().find(|c| c.is_main).map(|c| c.id.clone())
                        .or_else(|| store.db.chats.first().map(|c| c.id.clone()))
                };
                let Some(main_id) = main_id else {
                    send("Meowse 尚無對話，請先在桌面 UI 開啟一次。");
                    return;
                };
                // 記住回覆目的地（chat_id -> telegram chat）
                {
                    let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                    store.log_activity("telegram", &format!("收到通道訊息（{} 字）", text.chars().count()));
                    store.save();
                }
                let resp = self.post_message(&main_id, &json!({"text": text, "mode": "auto"}));
                let _ = resp;
                send("收到，處理中…完成後回覆會送回這裡。");
            }
        }
    }

    pub(super) fn telegram_answer_help(&self, help_id: &str, allow: bool) {
        let target = if help_id.is_empty() {
            // 無 id：回答最早一張待核准卡
            self.pending_helps.lock().unwrap_or_else(|e| e.into_inner()).keys().next().cloned().unwrap_or_default()
        } else {
            help_id.to_string()
        };
        if target.is_empty() {
            return;
        }
        self.pending_helps.lock().unwrap_or_else(|e| e.into_inner()).remove(&target);
        self.persist_pending_helps();
        self.sync_desktop_pending();
        if let Some(tx) = self.gated_waiters.lock().unwrap_or_else(|e| e.into_inner()).remove(&target) {
            let _ = tx.send(if allow { "allow".into() } else { "deny".into() });
        }
        let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
        store.record_approval("Telegram 通道核准", &target,
            if allow { "allow" } else { "deny" }, "telegram", "", "");
        store.save();
    }

    pub(super) fn telegram_send_approval(&self, help_id: &str, title: &str, message: &str) {
        let Some((settings, credential)) = self.telegram_ready() else { return };
        for chat_id in &settings.telegram.allowed_chat_ids {
            let _ = crate::v12::telegram_call(
                &settings.telegram, &credential, "sendMessage",
                &crate::v12::telegram_approval_body(chat_id, help_id, title, message), 10,
            );
        }
    }

    pub(super) fn telegram_reply_if_linked(&self, chat_id: &str, text: &str) {
        // 主對話的回覆同步送回 Telegram（通道訊息進主對話的設計）
        let is_main = self.store.lock().unwrap_or_else(|e| e.into_inner()).db.chats.iter()
            .any(|c| c.id == chat_id && c.is_main);
        if !is_main {
            return;
        }
        // 只在通道訊息進來後 30 分鐘內同步回覆，避免桌面對話洗版 Telegram
        if util::now_ms() - *self.telegram_last_inbound.lock().unwrap_or_else(|e| e.into_inner()) > 30 * 60_000 {
            return;
        }
        let Some((settings, credential)) = self.telegram_ready() else { return };
        for tg_chat in &settings.telegram.allowed_chat_ids {
            let _ = crate::v12::telegram_call(
                &settings.telegram, &credential, "sendMessage",
                &crate::v12::telegram_send_body(tg_chat, text), 15,
            );
        }
    }

    // ---------- 週期工作（scheduler tick 呼叫） ----------
    pub(super) fn v12_periodic(self: &Arc<Self>, now: i64) {
        // v0.21.2 soak：通知流保留上限（Inbox/Feed/run_history）
        {
            let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            let before = (store.db.inbox.len(), store.db.feed.len());
            store.enforce_retention();
            if before != (store.db.inbox.len(), store.db.feed.len()) {
                store.save();
            }
        }
        // v0.21.2 soak：Network share imports 配額（最近 50 檔）
        {
            let dir = self.home.join("workspace/library/imports");
            if let Ok(rd) = fs::read_dir(&dir) {
                let mut files: Vec<(i64, std::path::PathBuf)> = rd.flatten()
                    .filter(|e| e.path().is_file())
                    .map(|e| (e.metadata().and_then(|m| m.modified()).ok()
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map(|d| d.as_millis() as i64).unwrap_or(0), e.path()))
                    .collect();
                files.sort();
                if files.len() > 50 {
                    for (_, path) in &files[..files.len() - 50] {
                        let _ = fs::remove_file(path);
                    }
                }
            }
        }
        let settings = crate::v12::load_v12_settings(&self.home);
        // 回收桶自動清理（預設 30 天）
        if settings.trash_retention_days > 0 {
            let cutoff = now - settings.trash_retention_days as i64 * 86_400_000;
            let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            let expired: Vec<Value> = store.db.trash.iter()
                .filter(|t| t["deletedAt"].as_i64().unwrap_or(now) < cutoff)
                .cloned().collect();
            if !expired.is_empty() {
                for item in &expired {
                    if let Some(rel) = item["trashPath"].as_str() {
                        let path = self.home.join(rel);
                        if path.starts_with(self.home.join("workspace")) {
                            let _ = fs::remove_file(&path);
                        }
                    }
                }
                store.db.trash.retain(|t| t["deletedAt"].as_i64().unwrap_or(now) >= cutoff);
                store.log_activity("trash", &format!("回收桶自動清理 {} 個超過 {} 天的檔案",
                    expired.len(), settings.trash_retention_days));
                store.save();
            }
        }
        // tracking 自動完成偵測（auto_check hook expr）
        {
            let candidates: Vec<Tracking> = {
                let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                store.db.tracking.iter()
                    .filter(|t| t.status == "active" && !t.auto_check.trim().is_empty())
                    .cloned().collect()
            };
            for item in candidates {
                let state = if item.auto_check.starts_with("mcp:") {
                    self.connector_hook_state(&item.auto_check)
                } else {
                    hook_state2(&self.home, &item.auto_check)
                };
                let done = matches!(state.as_str(), "running" | "reachable" | "exists")
                    || state.starts_with("contains:") || state.starts_with("mtime:");
                if done && !state.is_empty() {
                    let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(t) = store.db.tracking.iter_mut().find(|x| x.id == item.id) {
                        t.status = "done".into();
                        t.completed_at = Some(now);
                        t.logs.push(json!({"ts": now, "text": format!("自動完成偵測命中（{} -> {}）", item.auto_check, state)}));
                    }
                    store.db.inbox.insert(0, InboxItem {
                        id: util::new_id("inbox"),
                        title: format!("追蹤「{}」已自動完成", item.title),
                        body: format!("自動完成偵測條件命中：{}（狀態 {}）", item.auto_check, state),
                        source: "tracking-auto".into(), read: false, ts: now,
                    });
                    store.log_activity("tracking", &format!("追蹤「{}」自動完成", item.title));
                    store.save();
                    drop(store);
                    self.broadcast("*", json!({"type":"inbox"}));
                }
            }
        }
        // 預算警戒（每日/每月各提醒一次）
        {
            let (usage_days, offset) = {
                let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                (store.db.usage_days.clone(), store.db.config.timezone_offset_minutes)
            };
            let today = util::date_key(now, offset);
            let status = crate::v12::budget_status(&usage_days, &settings.budget, &today);
            let alerts = status["alerts"].as_array().cloned().unwrap_or_default();
            if !alerts.is_empty() {
                let month = &today[..7.min(today.len())];
                let mut s2 = settings.clone();
                let mut fire = false;
                if s2.budget.alerted_day != today {
                    s2.budget.alerted_day = today.clone();
                    fire = true;
                }
                if s2.budget.alerted_month != month {
                    s2.budget.alerted_month = month.to_string();
                    fire = true;
                }
                if fire {
                    let _ = crate::v12::save_v12_settings(&self.home, &s2);
                    let body = alerts.iter().filter_map(|a| a.as_str()).collect::<Vec<_>>().join("\n");
                    let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                    store.db.inbox.insert(0, InboxItem {
                        id: util::new_id("inbox"), title: "用量預算警戒".into(),
                        body: body.clone(), source: "budget".into(), read: false, ts: now,
                    });
                    store.log_activity("budget", &body);
                    store.save();
                    drop(store);
                    self.broadcast("*", json!({"type":"inbox"}));
                    self.desktop_notify("用量預算警戒", &body, NotifyKind::Info, false, "budget");
                }
            }
        }
        // token 自動輪替
        if settings.security.token_rotate_hours > 0 {
            let created = *self.token_created_at.lock().unwrap_or_else(|e| e.into_inner());
            if now - created > settings.security.token_rotate_hours as i64 * 3_600_000 {
                let new_token = util::random_token();
                *self.token_override.lock().unwrap_or_else(|e| e.into_inner()) = Some(new_token.clone());
                *self.token_created_at.lock().unwrap_or_else(|e| e.into_inner()) = now;
                // 新 token 只經本機 UI 事件送給已登入頁面，不寫日誌
                self.broadcast("*", json!({"type":"token-rotated","token":new_token}));
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                store.log_activity("security", "本機 API token 已自動輪替（舊 token 失效）");
                store.save();
            }
        }
        // blocked 排程自動解除（429/暫時性：冷卻 30 分鐘後清 blocked 讓它再跑）
        {
            let config_zone = self.store.lock().unwrap_or_else(|e| e.into_inner()).db.config.timezone_name.clone();
            let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            let mut changed = false;
            for sched in store.db.schedules.iter_mut() {
                if let Some((kind, _reason)) = schedule_blocked(sched) {
                    let last_blocked_ts = sched.run_history.iter().rev()
                        .find(|r| r["status"].as_str() == Some("blocked"))
                        .and_then(|r| r["ts"].as_i64()).unwrap_or(0);
                    if (kind.contains("429") || kind.contains("rate") || kind == "temporary")
                        && now - last_blocked_ts > 30 * 60_000
                    {
                        sched.run_history.insert(0, json!({
                            "ts": now, "status": "unblocked",
                            "summary": "暫時性 blocked 冷卻期滿，自動解除（下次排程照常執行）",
                        }));
                        sched.run_history.truncate(30);
                        if sched.next_run.is_none() && sched.enabled && sched.kind != "once" {
                            let zone = sched.timezone.clone();
                            let zone = if zone.is_empty() { config_zone.clone() } else { zone };
                            sched.next_run = crate::v11::schedule_next_zone(&sched.kind, &sched.expr, now, &zone);
                        }
                        changed = true;
                    }
                }
            }
            if changed {
                store.log_activity("schedule", "暫時性 blocked 排程已自動解除");
                store.save();
            }
        }
        // Telegram 通道確保運行（設定剛啟用時）
        self.telegram_ensure_thread();
    }

    /// connector hook：mcp:<server>:<tool>[:<json參數>]，唯讀工具輪詢，
    /// 狀態 = 結果 hash（變化觸發）。allowBackground 必須開。
    pub(super) fn connector_hook_state(&self, expr: &str) -> String {
        let rest = expr.strip_prefix("mcp:").unwrap_or("");
        let mut parts = rest.splitn(3, ':');
        let (Some(server), Some(tool)) = (parts.next(), parts.next()) else {
            return String::new();
        };
        let args: Value = parts.next()
            .and_then(|j| serde_json::from_str(j).ok())
            .unwrap_or(json!({}));
        let Ok(cfg) = self.mcp.find(server) else { return String::new() };
        if !cfg.enabled || !cfg.allow_background {
            return String::new();
        }
        // 只允許唯讀工具（查清單確認 annotation）
        let tools = self.mcp.tools(server, false).unwrap_or_default();
        let read_only = tools.iter()
            .find(|t| t["name"].as_str() == Some(tool))
            .map(|t| t["readOnly"].as_bool() == Some(true))
            .unwrap_or(false);
        if !read_only {
            return String::new();
        }
        match self.mcp.call_raw(&cfg, tool, args) {
            Ok(result) => {
                let text = result.to_string();
                format!("mcp:{}", &crate::v11::sha256_hex(text.as_bytes())[..16])
            }
            Err(_) => String::new(),
        }
    }

    // ---------- Workflow 引擎 ----------
    pub(super) fn workflow_run_start(self: &Arc<Self>, workflow_id: &str, chat_id: &str) -> Result<String, String> {
        let mut store = crate::v12::load_workflows(&self.home);
        let def = store.defs.iter().find(|d| d.id == workflow_id).cloned()
            .ok_or_else(|| format!("找不到 workflow「{}」（先 workflow_list 查）", workflow_id))?;
        crate::v12::validate_workflow(&def)?;
        let run = crate::v12::WorkflowRun {
            id: util::new_id("wfrun"),
            workflow_id: def.id.clone(),
            name: def.name.clone(),
            status: "running".into(),
            chat_id: chat_id.to_string(),
            started_at: util::now_ms(),
            finished_at: None,
            step_states: def.steps.iter().map(|s| {
                (s.id.clone(), json!({"status":"pending","attempts":0,"output":"","error":""}))
            }).collect(),
        };
        let run_id = run.id.clone();
        store.runs.insert(0, run);
        store.runs.truncate(50);
        crate::v12::save_workflows(&self.home, &store)?;
        let app = self.clone();
        let rid = run_id.clone();
        std::thread::spawn(move || app.workflow_execute(&rid));
        Ok(run_id)
    }

    pub(super) fn workflow_execute(self: &Arc<Self>, run_id: &str) {
        {
            let mut running = self.workflow_running.lock().unwrap_or_else(|e| e.into_inner());
            if running.contains(&run_id.to_string()) {
                return;
            }
            running.push(run_id.to_string());
        }
        loop {
            let store = crate::v12::load_workflows(&self.home);
            let Some(run) = store.runs.iter().find(|r| r.id == run_id).cloned() else { break };
            if run.status == "stopped" {
                break;
            }
            let Some(def) = store.defs.iter().find(|d| d.id == run.workflow_id).cloned() else { break };
            if let Some(terminal) = crate::v12::workflow_run_terminal(&def, &run) {
                self.workflow_finish(run_id, terminal);
                break;
            }
            let (ready, skipped) = crate::v12::workflow_ready_steps(&def, &run);
            if !skipped.is_empty() {
                let mut store = crate::v12::load_workflows(&self.home);
                if let Some(r) = store.runs.iter_mut().find(|r| r.id == run_id) {
                    for sid in &skipped {
                        r.step_states.insert(sid.clone(), json!({
                            "status":"skipped","attempts":0,"output":"",
                            "error":"條件不成立，跳過","finishedAt":util::now_ms(),
                        }));
                    }
                }
                let _ = crate::v12::save_workflows(&self.home, &store);
                continue;
            }
            if ready.is_empty() {
                // 等待中（依賴未完成或核准中）：短暫等待後重查
                std::thread::sleep(Duration::from_millis(500));
                continue;
            }
            // 平行執行 ready 步驟（上限 4）
            let mut handles = Vec::new();
            for sid in ready.iter().take(4) {
                let step = def.steps.iter().find(|s| &s.id == sid).unwrap().clone();
                let app = self.clone();
                let rid = run_id.to_string();
                let run_snapshot = run.clone();
                handles.push(std::thread::spawn(move || {
                    app.workflow_step_execute(&rid, &step, &run_snapshot);
                }));
            }
            for h in handles {
                let _ = h.join();
            }
        }
        self.workflow_running.lock().unwrap_or_else(|e| e.into_inner()).retain(|x| x != run_id);
    }

    pub(super) fn workflow_step_execute(self: &Arc<Self>, run_id: &str, step: &crate::v12::WorkflowStep, run: &crate::v12::WorkflowRun) {
        let set_state = |app: &App, value: Value| {
            // v0.15 S-8 原子 read-modify-write，平行步驟不互覆
            let _ = crate::v12::workflow_set_step_state(&app.home, run_id, &step.id, value);
            app.broadcast("*", json!({"type":"workflow","runId":run_id,"stepId":step.id}));
        };
        let attempts_so_far = run.step_states.get(&step.id)
            .and_then(|v| v["attempts"].as_u64()).unwrap_or(0) as u32;
        set_state(self, json!({"status":"running","attempts":attempts_so_far + 1,
            "output":"","error":"","startedAt":util::now_ms()}));
        let result: Result<String, String> = match step.kind.as_str() {
            "approval" => {
                {
                    let mut store = crate::v12::load_workflows(&self.home);
                    if let Some(r) = store.runs.iter_mut().find(|r| r.id == run_id) {
                        r.status = "waiting-approval".into();
                    }
                    let _ = crate::v12::save_workflows(&self.home, &store);
                }
                let answer = self.ask_help(&run.chat_id,
                    &format!("Workflow 核准點：{}", step.name),
                    &format!("工作流「{}」執行到人工核准點「{}」。允許後繼續後續步驟。", run.name, step.name),
                    None);
                {
                    let mut store = crate::v12::load_workflows(&self.home);
                    if let Some(r) = store.runs.iter_mut().find(|r| r.id == run_id) {
                        if r.status == "waiting-approval" {
                            r.status = "running".into();
                        }
                    }
                    let _ = crate::v12::save_workflows(&self.home, &store);
                }
                if answer == "allow" {
                    Ok("使用者已核准".into())
                } else {
                    Err("使用者未核准，工作流在此停止".into())
                }
            }
            "tool" => {
                let body = json!({"tool": step.tool, "arguments": step.arguments,
                    "chatId": run.chat_id, "background": true});
                self.agent_tool(&body).map(|v| v.to_string())
            }
            _ => {
                let prompt = crate::v12::workflow_render_prompt(step, run);
                let mode = if step.mode.is_empty() { "auto" } else { &step.mode };
                self.run_oneshot_ctx(&prompt, mode, true, &run.chat_id)
                    .map(|(text, _)| text)
            }
        };
        match result {
            Ok(output) => set_state(self, json!({"status":"done",
                "attempts":attempts_so_far + 1,
                "output":output.chars().take(20000).collect::<String>(),
                "error":"","finishedAt":util::now_ms()})),
            Err(e) => {
                if attempts_so_far < step.retries {
                    set_state(self, json!({"status":"pending",
                        "attempts":attempts_so_far + 1,"output":"",
                        "error":format!("第 {} 次失敗將重試：{}", attempts_so_far + 1, e)}));
                    std::thread::sleep(Duration::from_secs(2));
                } else {
                    set_state(self, json!({"status":"failed",
                        "attempts":attempts_so_far + 1,"output":"",
                        "error":e,"finishedAt":util::now_ms()}));
                }
            }
        }
    }

    pub(super) fn workflow_finish(self: &Arc<Self>, run_id: &str, status: &str) {
        let (name, chat_id) = {
            let mut store = crate::v12::load_workflows(&self.home);
            let mut info = (String::new(), String::new());
            if let Some(r) = store.runs.iter_mut().find(|r| r.id == run_id) {
                r.status = status.into();
                r.finished_at = Some(util::now_ms());
                info = (r.name.clone(), r.chat_id.clone());
            }
            let _ = crate::v12::save_workflows(&self.home, &store);
            info
        };
        let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
        store.db.inbox.insert(0, InboxItem {
            id: util::new_id("inbox"),
            title: format!("Workflow「{}」{}", name, if status == "done" { "完成" } else { "失敗" }),
            body: format!("執行 {} 狀態 {}，詳情見 Activity > Workflows。", run_id, status),
            source: "workflow".into(), read: false, ts: util::now_ms(),
        });
        store.log_activity("workflow", &format!("Workflow「{}」{}（{}）", name, status, run_id));
        store.save();
        drop(store);
        self.broadcast("*", json!({"type":"workflow","runId":run_id,"status":status}));
        self.broadcast("*", json!({"type":"inbox"}));
        if !chat_id.is_empty() {
            let _ = self.wake_chat(&chat_id, &format!(
                "[系統事件] Workflow「{}」已{}（run {}）。請用 workflow_status 查各步驟結果並彙整給使用者，不要假裝步驟內容。",
                name, if status == "done" { "完成" } else { "失敗" }, run_id));
        }
    }

    // ---------- v12 API ----------
    pub(super) fn handle_v12_api(self: &Arc<Self>, req: &Request, seg: &[&str]) -> Option<Response> {
        let body = req.json();
        let m = req.method.as_str();
        let err = |msg: &str| Response::json(400, &json!({"ok":false,"error":msg}));
        let ok = |v: Value| Response::json(200, &v);
        let resp = match (m, seg) {
            ("GET", ["api", "v12", "settings"]) => {
                let settings = crate::v12::load_v12_settings(&self.home);
                ok(json!({"ok": true, "settings": settings,
                    "vault": self.vault_status_json(),
                    "ttsEngines": crate::v12::detect_tts_engines().iter().map(|e| json!({
                        "name": e.name, "available": e.available, "detail": e.detail})).collect::<Vec<_>>(),
                    "imageModels": crate::v12::image_capable_models(&self.models.lock().unwrap_or_else(|e| e.into_inner())),
                    "keychainBackend": crate::v12::keychain_backend(),
                    "ffmpeg": crate::v12::ffmpeg_path("").map(|p| p.display().to_string()),
                    "contrastAudit": crate::v12::theme_contrast_audit(),
                }))
            }
            ("PUT", ["api", "v12", "settings"]) | ("POST", ["api", "v12", "settings"]) => {
                let mut settings = crate::v12::load_v12_settings(&self.home);
                if let Some(v) = body.get("telegram") {
                    if let Ok(t) = serde_json::from_value(v.clone()) {
                        let last = settings.telegram.last_update_id;
                        settings.telegram = t;
                        settings.telegram.last_update_id = last;
                    }
                }
                if let Some(v) = body.get("media") {
                    if let Ok(t) = serde_json::from_value(v.clone()) { settings.media = t; }
                }
                if let Some(v) = body.get("budget") {
                    if let Ok(t) = serde_json::from_value(v.clone()) { settings.budget = t; }
                }
                if let Some(v) = body.get("security") {
                    if let Ok(t) = serde_json::from_value(v.clone()) { settings.security = t; }
                }
                if let Some(v) = body["scheduleConcurrency"].as_u64() {
                    settings.schedule_concurrency = (v as usize).clamp(1, 16);
                }
                if let Some(v) = body["trashRetentionDays"].as_u64() {
                    settings.trash_retention_days = v;
                }
                match crate::v12::save_v12_settings(&self.home, &settings) {
                    Ok(()) => {
                        self.telegram_ensure_thread();
                        ok(json!({"ok": true, "settings": settings}))
                    }
                    Err(e) => err(&e),
                }
            }
            // ---- Vault ----
            ("GET", ["api", "v12", "vault"]) => ok(self.vault_status_json()),
            ("POST", ["api", "v12", "vault", "create"]) => {
                let pass = body["passphrase"].as_str().unwrap_or("");
                match crate::v12::vault_create(&self.home, pass) {
                    Ok(data) => {
                        *self.vault.lock().unwrap_or_else(|e| e.into_inner()) = Some((pass.to_string(), data));
                        let migration = self.migrate_network_secrets();
                        ok(json!({"ok": true, "networkSecretMigration": migration,
                            "message": "憑證庫已建立並解鎖。主密碼遺失無法還原，請妥善保管。"}))
                    }
                    Err(e) => err(&e),
                }
            }
            ("POST", ["api", "v12", "vault", "unlock"]) => {
                let pass = body["passphrase"].as_str().unwrap_or("");
                match crate::v12::vault_unlock(&self.home, pass) {
                    Ok(data) => {
                        *self.vault.lock().unwrap_or_else(|e| e.into_inner()) = Some((pass.to_string(), data));
                        *self.idle_locked.lock().unwrap_or_else(|e| e.into_inner()) = false;
                        let migration = self.migrate_network_secrets();
                        ok(json!({"ok": true, "networkSecretMigration": migration,
                            "message": "憑證庫已解鎖"}))
                    }
                    Err(e) => err(&e),
                }
            }
            ("POST", ["api", "v12", "vault", "lock"]) => {
                *self.vault.lock().unwrap_or_else(|e| e.into_inner()) = None;
                ok(json!({"ok": true, "message": "憑證庫已鎖定（記憶體明文已清除）"}))
            }
            ("POST", ["api", "v12", "vault", "entries"]) => {
                let name = body["name"].as_str().unwrap_or("");
                let kind = body["kind"].as_str().unwrap_or("generic");
                let value = body["value"].as_str().unwrap_or("");
                let permission = body["permission"].as_str().unwrap_or("ask");
                let mut vault = self.vault.lock().unwrap_or_else(|e| e.into_inner());
                match vault.as_mut() {
                    Some((pass, data)) => match data.upsert(name, kind, value, permission) {
                        Ok(entry) => {
                            let pass = pass.clone();
                            let data_clone = data.clone();
                            drop(vault);
                            match crate::v12::vault_save(&self.home, &pass, &data_clone) {
                                Ok(()) => ok(json!({"ok": true, "entry": {
                                    "name": entry.name, "kind": entry.kind,
                                    "masked": crate::v12::mask_value(&entry.value),
                                    "permission": entry.permission,
                                    "ref": format!("vault:{}", entry.name),
                                }})),
                                Err(e) => err(&e),
                            }
                        }
                        Err(e) => err(&e),
                    },
                    None => err("憑證庫未解鎖"),
                }
            }
            ("DELETE", ["api", "v12", "vault", "entries", name]) => {
                let mut vault = self.vault.lock().unwrap_or_else(|e| e.into_inner());
                // v0.21：Network 連線密鑰條目不可在此單獨刪（會讓連線失效
                // 且對方不知情）；請到設定＞連線刪除連線，條目會同步清。
                if vault.as_ref().and_then(|(_, d)| d.get(name))
                    .map(|e| e.kind.as_str()) == Some("network") {
                    return Some(err("這是 Network 連線密鑰條目，請到設定＞連線刪除該連線（條目會同步清除）"));
                }
                match vault.as_mut() {
                    Some((pass, data)) => {
                        if data.remove(name) {
                            let pass = pass.clone();
                            let data_clone = data.clone();
                            drop(vault);
                            match crate::v12::vault_save(&self.home, &pass, &data_clone) {
                                Ok(()) => ok(json!({"ok": true, "message": format!("條目 {} 已刪除", name)})),
                                Err(e) => err(&e),
                            }
                        } else {
                            err("找不到條目")
                        }
                    }
                    None => err("憑證庫未解鎖"),
                }
            }
            ("POST", ["api", "v12", "vault", "keychain"]) => {
                let enable = body["enable"].as_bool().unwrap_or(false);
                if enable {
                    let pass = self.vault.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|(p, _)| p.clone());
                    match pass {
                        Some(pass) => match crate::v12::keychain_store_passphrase(&self.home, &pass) {
                            Ok(msg) => ok(json!({"ok": true, "message": msg})),
                            Err(e) => err(&e),
                        },
                        None => err("先解鎖憑證庫再啟用 OS keychain 自動解鎖"),
                    }
                } else {
                    match crate::v12::keychain_clear_passphrase(&self.home) {
                        Ok(msg) => ok(json!({"ok": true, "message": msg})),
                        Err(e) => err(&e),
                    }
                }
            }
            ("POST", ["api", "v12", "vault", "change-passphrase"]) => {
                let new_pass = body["newPassphrase"].as_str().unwrap_or("");
                if new_pass.chars().count() < 8 {
                    return Some(err("新主密碼至少 8 個字元"));
                }
                let mut vault = self.vault.lock().unwrap_or_else(|e| e.into_inner());
                match vault.as_mut() {
                    Some((pass, data)) => {
                        let data_clone = data.clone();
                        match crate::v12::vault_save(&self.home, new_pass, &data_clone) {
                            Ok(()) => {
                                *pass = new_pass.to_string();
                                ok(json!({"ok": true, "message": "主密碼已變更（OS keychain 若有舊密碼請重新啟用）"}))
                            }
                            Err(e) => err(&e),
                        }
                    }
                    None => err("憑證庫未解鎖"),
                }
            }
            // ---- 安全：閒置鎖定解鎖 / token 輪替 ----
            ("GET", ["api", "v12", "security", "status"]) => ok(json!({
                "ok": true, "locked": *self.idle_locked.lock().unwrap_or_else(|e| e.into_inner()),
                "vaultExists": crate::v12::vault_exists(&self.home),
            })),
            ("POST", ["api", "v12", "security", "unlock"]) => {
                let pass = body["passphrase"].as_str().unwrap_or("");
                match crate::v12::vault_unlock(&self.home, pass) {
                    Ok(data) => {
                        *self.vault.lock().unwrap_or_else(|e| e.into_inner()) = Some((pass.to_string(), data));
                        *self.idle_locked.lock().unwrap_or_else(|e| e.into_inner()) = false;
                        *self.last_activity_at.lock().unwrap_or_else(|e| e.into_inner()) = util::now_ms();
                        let migration = self.migrate_network_secrets();
                        ok(json!({"ok": true, "networkSecretMigration": migration,
                            "message": "已解鎖"}))
                    }
                    Err(e) => err(&e),
                }
            }
            ("POST", ["api", "v12", "security", "rotate-token"]) => {
                let new_token = util::random_token();
                *self.token_override.lock().unwrap_or_else(|e| e.into_inner()) = Some(new_token.clone());
                *self.token_created_at.lock().unwrap_or_else(|e| e.into_inner()) = util::now_ms();
                ok(json!({"ok": true, "token": new_token,
                    "message": "token 已輪替，舊 token 立即失效；此頁面已更新，Pi extension 下次啟動 session 時取得新 token"}))
            }
            // ---- MCP OAuth ----
            ("POST", ["api", "v12", "mcp", "oauth", "start"]) => {
                let server = body["server"].as_str().unwrap_or("").to_string();
                match self.mcp_oauth_start(&server) {
                    Ok(v) => ok(v),
                    Err(e) => err(&e),
                }
            }
            ("GET", ["api", "v12", "mcp", "oauth", "status"]) => {
                let pending = self.oauth_pending.lock().unwrap_or_else(|e| e.into_inner()).clone();
                ok(json!({"ok": true, "pending": pending}))
            }
            // ---- Telegram ----
            ("POST", ["api", "v12", "telegram", "test"]) => {
                match self.telegram_ready() {
                    Some((settings, credential)) => {
                        match crate::v12::telegram_call(&settings.telegram, &credential, "getMe", &json!({}), 15) {
                            Ok(v) => ok(json!({"ok": true,
                                "bot": v["result"]["username"],
                                "message": format!("Telegram bot 連通：@{}", v["result"]["username"].as_str().unwrap_or("?"))})),
                            Err(e) => err(&e),
                        }
                    }
                    None => err("Telegram 未啟用、未設定白名單 chat id，或憑證庫未解鎖/條目不存在（誠實停用中）"),
                }
            }
            // ---- Workflow ----
            ("GET", ["api", "v12", "workflows"]) => {
                let store = crate::v12::load_workflows(&self.home);
                ok(json!({"ok": true, "defs": store.defs, "runs": store.runs}))
            }
            ("POST", ["api", "v12", "workflows"]) => {
                match self.workflow_save(&body) {
                    Ok(v) => ok(v),
                    Err(e) => err(&e),
                }
            }
            ("DELETE", ["api", "v12", "workflows", id]) => {
                let mut store = crate::v12::load_workflows(&self.home);
                store.defs.retain(|d| &d.id != id);
                match crate::v12::save_workflows(&self.home, &store) {
                    Ok(()) => ok(json!({"ok": true})),
                    Err(e) => err(&e),
                }
            }
            ("POST", ["api", "v12", "workflows", id, "run"]) => {
                let chat_id = body["chatId"].as_str().unwrap_or("");
                match self.workflow_run_start(id, chat_id) {
                    Ok(run_id) => ok(json!({"ok": true, "runId": run_id,
                        "message": "workflow 已在背景執行，狀態見 Activity > Workflows"})),
                    Err(e) => err(&e),
                }
            }
            ("POST", ["api", "v12", "workflow-runs", id, "stop"]) => {
                let mut store = crate::v12::load_workflows(&self.home);
                if let Some(r) = store.runs.iter_mut().find(|r| &r.id == id) {
                    r.status = "stopped".into();
                    r.finished_at = Some(util::now_ms());
                }
                match crate::v12::save_workflows(&self.home, &store) {
                    Ok(()) => ok(json!({"ok": true, "message": "已標記停止（執行中的步驟完成後不再續跑）"})),
                    Err(e) => err(&e),
                }
            }
            // ---- 媒體 ----
            ("POST", ["api", "v12", "media", "image"]) => {
                let prompt = body["prompt"].as_str().unwrap_or("");
                match self.media_image_generate(prompt, body["size"].as_str().unwrap_or(""), "") {
                    Ok(v) => ok(v),
                    Err(e) => err(&e),
                }
            }
            ("POST", ["api", "v12", "media", "tts"]) => {
                let text = body["text"].as_str().unwrap_or("");
                let settings = crate::v12::load_v12_settings(&self.home);
                match crate::v12::tts_synthesize_wav(text, &settings.media.tts_engine,
                    &settings.media.tts_voice, settings.media.tts_rate) {
                    Ok(wav) => {
                        let rel = format!("workspace/library/voice/tts-{}.wav", util::now_ms());
                        let path = self.home.join(&rel);
                        match util::atomic_write(&path, &wav) {
                            Ok(()) => ok(json!({"ok": true, "path": rel, "bytes": wav.len(),
                                "message": "本地 TTS 合成完成，音檔進 Library"})),
                            Err(e) => err(&e.to_string()),
                        }
                    }
                    Err(e) => err(&e),
                }
            }
            ("POST", ["api", "v12", "media", "podcast"]) => {
                let title = body["title"].as_str().unwrap_or("Podcast");
                let script = body["script"].as_str().unwrap_or("");
                match self.podcast_create(title, script) {
                    Ok(v) => ok(v),
                    Err(e) => err(&e),
                }
            }
            ("POST", ["api", "v12", "media", "video-frames"]) => {
                let rel = body["path"].as_str().unwrap_or("");
                match self.video_frames(rel, body["count"].as_u64().unwrap_or(6) as usize) {
                    Ok(v) => ok(v),
                    Err(e) => err(&e),
                }
            }
            // ---- 目標日誌單筆編輯/刪除 ----
            ("PATCH", ["api", "goals", id, "log", index]) => {
                let idx: usize = index.parse().unwrap_or(usize::MAX);
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                match store.db.goals.iter_mut().find(|g| &g.id == id) {
                    Some(g) if idx < g.logs.len() => {
                        if let Some(text) = body["text"].as_str() {
                            g.logs[idx]["text"] = json!(text);
                            g.logs[idx]["editedAt"] = json!(util::now_ms());
                        }
                        store.save();
                        ok(json!({"ok": true}))
                    }
                    Some(_) => err("日誌索引超出範圍"),
                    None => err("找不到目標"),
                }
            }
            ("DELETE", ["api", "goals", id, "log", index]) => {
                let idx: usize = index.parse().unwrap_or(usize::MAX);
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                match store.db.goals.iter_mut().find(|g| &g.id == id) {
                    Some(g) if idx < g.logs.len() => {
                        g.logs.remove(idx);
                        store.save();
                        ok(json!({"ok": true}))
                    }
                    Some(_) => err("日誌索引超出範圍"),
                    None => err("找不到目標"),
                }
            }
            // ---- Library 改名/用量/預覽/zip 解包 ----
            ("POST", ["api", "v12", "library", "rename"]) => {
                match self.library_rename(body["path"].as_str().unwrap_or(""),
                    body["newName"].as_str().unwrap_or("")) {
                    Ok(v) => ok(v),
                    Err(e) => err(&e),
                }
            }
            ("GET", ["api", "v12", "library", "usage"]) => ok(self.library_usage()),
            ("POST", ["api", "v12", "library", "preview"]) => {
                match self.library_preview(body["path"].as_str().unwrap_or("")) {
                    Ok(v) => ok(v),
                    Err(e) => err(&e),
                }
            }
            ("POST", ["api", "v12", "library", "unzip"]) => {
                match self.library_unzip(body["path"].as_str().unwrap_or("")) {
                    Ok(v) => ok(v),
                    Err(e) => err(&e),
                }
            }
            // ---- 聊天匯出 ZIP 匯入 ----
            ("POST", ["api", "v12", "import", "chat-zip"]) => {
                match self.import_chat_zip(&body) {
                    Ok(v) => ok(v),
                    Err(e) => err(&e),
                }
            }
            // ---- 預算 ----
            ("GET", ["api", "v12", "budget"]) => {
                let settings = crate::v12::load_v12_settings(&self.home);
                let (usage_days, offset) = {
                    let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                    (store.db.usage_days.clone(), store.db.config.timezone_offset_minutes)
                };
                let today = util::date_key(util::now_ms(), offset);
                ok(crate::v12::budget_status(&usage_days, &settings.budget, &today))
            }
            // ---- 桌面工具 ----
            ("POST", ["api", "v12", "desktop", "screenshot"]) => {
                match self.desktop_screenshot() {
                    Ok(v) => ok(v),
                    Err(e) => err(&e),
                }
            }
            ("GET", ["api", "v12", "desktop", "windows"]) => {
                // B6：5 秒快取，唯讀 GET 不每次 spawn powershell/wmctrl
                use std::sync::{Mutex as StdMutex, OnceLock};
                static CACHE: OnceLock<StdMutex<Option<(i64, Value)>>> = OnceLock::new();
                let cache = CACHE.get_or_init(|| StdMutex::new(None));
                let now = util::now_ms();
                let cached = cache.lock().unwrap_or_else(|e| e.into_inner()).clone()
                    .filter(|(ts, _)| now - ts < 5_000).map(|(_, v)| v);
                match cached {
                    Some(v) => ok(v),
                    None => match crate::v12::window_list_command() {
                    Some((cmd, args)) => match crate::v12::run_capture(&cmd, &args, None) {
                        Ok(out) => {
                            let v = json!({"ok": true, "cachedMs": 5000,
                                "windows": out.lines().map(|l| l.trim().to_string())
                                    .filter(|l| !l.is_empty()).collect::<Vec<_>>()});
                            *cache.lock().unwrap_or_else(|e| e.into_inner()) = Some((now, v.clone()));
                            ok(v)
                        }
                        Err(e) => err(&e),
                    },
                    None => err("找不到視窗列舉工具（Linux 需 wmctrl 或 xdotool）"),
                    },
                }
            }
            _ => return None,
        };
        Some(resp)
    }

    pub(super) fn vault_status_json(&self) -> Value {
        let vault = self.vault.lock().unwrap_or_else(|e| e.into_inner());
        json!({
            "ok": true,
            "exists": crate::v12::vault_exists(&self.home),
            "unlocked": vault.is_some(),
            "entries": vault.as_ref().map(|(_, d)| d.masked_list()).unwrap_or_default(),
            "keychainBackend": crate::v12::keychain_backend(),
            "note": "條目值永不回傳明文；引用方式 vault:名稱（MCP env/header、Telegram、ntfy、媒體生成）",
        })
    }

    pub(super) fn workflow_save(&self, body: &Value) -> Result<Value, String> {
        let mut def: crate::v12::WorkflowDef = serde_json::from_value(body.clone())
            .map_err(|e| format!("workflow 定義格式錯誤：{}", e))?;
        if def.id.is_empty() {
            def.id = util::new_id("wf");
            def.created_at = util::now_ms();
        }
        def.updated_at = util::now_ms();
        crate::v12::validate_workflow(&def)?;
        let mut store = crate::v12::load_workflows(&self.home);
        if let Some(existing) = store.defs.iter_mut().find(|d| d.id == def.id) {
            def.created_at = existing.created_at;
            *existing = def.clone();
        } else {
            store.defs.insert(0, def.clone());
        }
        crate::v12::save_workflows(&self.home, &store)?;
        Ok(json!({"ok": true, "workflow": def}))
    }

    // ---------- MCP OAuth 流程 ----------
    pub(super) fn mcp_oauth_start(self: &Arc<Self>, server: &str) -> Result<Value, String> {
        let cfg = self.mcp.find(server).map_err(|e| e.message)?;
        if cfg.url.trim().is_empty() {
            return Err("OAuth 只適用 HTTP MCP server（stdio 不需要）".into());
        }
        if self.vault.lock().unwrap_or_else(|e| e.into_inner()).is_none() {
            return Err("先建立並解鎖憑證庫（OAuth token 存加密庫）".into());
        }
        let meta = crate::v12::discover_oauth(&cfg.url, 15)?;
        let (verifier, challenge) = crate::v12::pkce_pair()?;
        let state = crate::v12::oauth_state()?;
        let (redirect_uri, rx) = crate::v12::start_oauth_callback(state.clone())?;
        let client_id = if !cfg.oauth_client_id.trim().is_empty() {
            cfg.oauth_client_id.clone()
        } else {
            crate::v12::register_client(&meta, &redirect_uri, 15)?
        };
        let scope = if !cfg.oauth_scope.trim().is_empty() {
            cfg.oauth_scope.clone()
        } else {
            meta.scopes_supported.join(" ")
        };
        let auth_url = crate::v12::authorization_url(
            &meta, &client_id, &redirect_uri, &state, &challenge, &scope, &cfg.url);
        self.oauth_pending.lock().unwrap_or_else(|e| e.into_inner())
            .insert(server.to_string(), "等待瀏覽器登入回呼".into());
        let app = self.clone();
        let server_name = server.to_string();
        std::thread::spawn(move || {
            let result = (|| -> Result<String, String> {
                let code = rx.recv_timeout(Duration::from_secs(300))
                    .map_err(|_| "OAuth 登入逾時（5 分鐘）".to_string())??;
                let mut tokens = crate::v12::exchange_code(
                    &meta, &client_id, &code, &redirect_uri, &verifier, &cfg.url, 15)?;
                tokens.client_id = client_id.clone();
                tokens.token_endpoint = meta.token_endpoint.clone();
                tokens.resource = cfg.url.clone();
                app.vault_store_oauth(&server_name, &tokens)?;
                app.mcp.invalidate();
                Ok(format!("MCP server「{}」OAuth 登入完成，token 已存加密庫", server_name))
            })();
            let message = match &result {
                Ok(m) => m.clone(),
                Err(e) => format!("OAuth 失敗：{}", e),
            };
            // B3：完成/失敗/逾時即清除 pending（結果已進 Inbox/Activity/通知），
            // GET status 不再永遠顯示舊 pending/結果
            app.oauth_pending.lock().unwrap_or_else(|e| e.into_inner()).remove(&server_name);
            let mut store = app.store.lock().unwrap_or_else(|e| e.into_inner());
            store.db.inbox.insert(0, InboxItem {
                id: util::new_id("inbox"), title: "MCP OAuth".into(),
                body: message.clone(), source: "mcp-oauth".into(),
                read: false, ts: util::now_ms(),
            });
            store.log_activity("mcp", &message);
            store.save();
            drop(store);
            app.broadcast("*", json!({"type":"inbox"}));
            app.desktop_notify("MCP OAuth", &message, NotifyKind::Info, false, "mcp-oauth");
        });
        Ok(json!({"ok": true, "authorizationUrl": auth_url,
            "message": "請在瀏覽器開啟授權連結完成登入；完成後 token 自動存入加密庫（5 分鐘內）"}))
    }

    pub(super) fn vault_store_oauth(&self, server: &str, tokens: &crate::v12::OAuthTokens) -> Result<(), String> {
        let mut vault = self.vault.lock().unwrap_or_else(|e| e.into_inner());
        let (pass, data) = vault.as_mut().ok_or("憑證庫未解鎖")?;
        data.upsert(&format!("oauth-{}", server), "oauth", &tokens.to_vault_value(), "allow")?;
        let pass = pass.clone();
        let data_clone = data.clone();
        drop(vault);
        crate::v12::vault_save(&self.home, &pass, &data_clone)
    }

    /// OAuth token 到期自動 refresh（MCP 連線前呼叫）
    pub fn mcp_oauth_refresh_if_needed(&self, server: &str) -> Result<(), String> {
        let name = format!("oauth-{}", server);
        let raw = {
            let vault = self.vault.lock().unwrap_or_else(|e| e.into_inner());
            vault.as_ref().and_then(|(_, d)| d.get(&name)).map(|e| e.value.clone())
        };
        let Some(raw) = raw else { return Ok(()) };
        let Some(tokens) = crate::v12::OAuthTokens::from_vault_value(&raw) else {
            return Ok(());
        };
        if !tokens.expired(util::now_ms()) {
            return Ok(());
        }
        let fresh = crate::v12::refresh_tokens(&tokens, 15)?;
        self.vault_store_oauth(server, &fresh)?;
        self.mcp.invalidate();
        Ok(())
    }

    // ---------- 媒體 ----------
    pub(super) fn media_image_generate(&self, prompt: &str, size: &str, chat_id: &str) -> Result<Value, String> {
        if prompt.trim().is_empty() {
            return Err("image_generate 需要 prompt".into());
        }
        let settings = crate::v12::load_v12_settings(&self.home);
        let image_models = crate::v12::image_capable_models(&self.models.lock().unwrap_or_else(|e| e.into_inner()));
        if settings.media.image_endpoint.trim().is_empty() {
            return Err(format!(
                "圖片生成不可用：Pi provider 無標準圖片生成 API{}。請在 設定＞一般 > 媒體生成設定 OpenAI 相容 endpoint + 模型 + 憑證引用後再試，不假裝已生成。",
                if image_models.is_empty() {
                    "，且目前模型清單沒有圖片模型".to_string()
                } else {
                    format!("（模型清單有圖片模型 {}，但 Pi RPC 無圖片生成通道）", image_models.join("、"))
                }
            ));
        }
        let credential = if settings.media.image_credential_ref.trim().is_empty() {
            String::new()
        } else {
            self.vault_resolve(&settings.media.image_credential_ref)?
        };
        let bytes = crate::v12::generate_image(&settings.media, &credential, prompt, size, 120)?;
        let rel = format!("workspace/library/media/image-{}.png", util::now_ms());
        util::atomic_write(&self.home.join(&rel), &bytes).map_err(|e| e.to_string())?;
        if !chat_id.is_empty() {
            let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(chat) = store.db.chats.iter_mut().find(|c| c.id == chat_id) {
                chat.messages.push(Msg {
                    id: util::new_id("msg"), role: "system".into(),
                    text: format!("圖片已生成：{}", rel), ts: util::now_ms(),
                    card: Some(json!({"type":"document","path":rel,"title":"生成圖片",
                        "format":"png","prompt":prompt})),
                    ..Default::default()
                });
                chat.updated_at = util::now_ms();
            }
            store.save();
            drop(store);
            self.broadcast(chat_id, json!({"type":"reload","chatId":chat_id}));
        }
        Ok(json!({"ok": true, "path": rel, "bytes": bytes.len(),
            "message": format!("圖片已生成進 Library：{}", rel)}))
    }

    pub(super) fn podcast_create(&self, title: &str, script: &str) -> Result<Value, String> {
        if script.trim().is_empty() {
            return Err("podcast_create 需要 script（腳本文字）".into());
        }
        let settings = crate::v12::load_v12_settings(&self.home);
        let segments = crate::v12::podcast_segments(script, 300);
        if segments.is_empty() {
            return Err("腳本切不出可朗讀段落".into());
        }
        let mut parts: Vec<Vec<u8>> = Vec::new();
        for segment in &segments {
            parts.push(crate::v12::tts_synthesize_wav(
                segment, &settings.media.tts_engine,
                &settings.media.tts_voice, settings.media.tts_rate)?);
        }
        let wav = crate::v12::wav_concat(&parts)?;
        let rel = format!("workspace/library/podcast/{}-{}.wav",
            util::now_ms(), slugify(title));
        util::atomic_write(&self.home.join(&rel), &wav).map_err(|e| e.to_string())?;
        // 腳本同步存 Library + Feed 帖（本地發布；公開 feed 需雲端託管，明說不做）
        let script_rel = format!("workspace/library/podcast/{}-{}.md",
            util::now_ms(), slugify(title));
        let _ = util::atomic_write(&self.home.join(&script_rel),
            format!("# {}\n\n{}", title, script).as_bytes());
        let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
        store.db.feed.insert(0, FeedItem {
            id: util::new_id("feed"), title: format!("🎙 {}", title),
            body: format!("Podcast 音檔已產生：{}\n腳本：{}\n（本地發布進 Library/Feed；公開 podcast feed 需雲端託管，Meowse 不假裝已上架）", rel, script_rel),
            source: "podcast".into(), ts: util::now_ms(),
            category: "Podcast".into(), kicker: "音訊".into(),
            why: "你要求產生的 podcast".into(), ..Default::default()
        });
        store.log_activity("podcast", &format!("Podcast「{}」產生 {} 段", title, segments.len()));
        store.save();
        Ok(json!({"ok": true, "path": rel, "scriptPath": script_rel,
            "segments": segments.len(), "bytes": wav.len(),
            "message": format!("Podcast 已產生：{}（{} 段本地 TTS 串接）", rel, segments.len())}))
    }

    pub(super) fn video_frames(&self, rel: &str, count: usize) -> Result<Value, String> {
        if !rel.starts_with("workspace/library/") || rel.contains("..") {
            return Err("只能抽 Library 內影片的幀".into());
        }
        let settings = crate::v11::load_v11_settings(&self.home);
        let ffmpeg = crate::v12::ffmpeg_path(&settings.voice.ffmpeg_path)
            .ok_or("找不到 ffmpeg（影片抽幀需要；安裝 ffmpeg 或在語音設定填路徑）。未抽幀，影片仍可當檔案引用。")?;
        let video = self.home.join(rel);
        if !video.is_file() {
            return Err(format!("找不到影片 {}", rel));
        }
        let out_rel = format!("workspace/library/video-frames/{}", util::now_ms());
        let frames = crate::v12::extract_video_frames(
            &ffmpeg, &video, &self.home.join(&out_rel), count)?;
        let rels: Vec<String> = frames.iter()
            .map(|f| f.strip_prefix(&self.home).unwrap_or(f).display().to_string())
            .collect();
        Ok(json!({"ok": true, "frames": rels,
            "message": format!("已抽 {} 張幀進 Library，agent 可用圖片附件路徑讀取", rels.len())}))
    }

    pub(super) fn desktop_screenshot(&self) -> Result<Value, String> {
        let rel = format!("workspace/library/screenshots/desktop-{}.png", util::now_ms());
        let path = self.home.join(&rel);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let (cmd, mut args) = crate::v12::desktop_screenshot_command()
            .ok_or("找不到截圖工具（Linux 需 gnome-screenshot/scrot/grim 任一）")?;
        #[cfg(windows)]
        {
            std::env::set_var("MEOWSE_SHOT_PATH", &path);
        }
        #[cfg(not(windows))]
        {
            args.push(path.display().to_string());
        }
        crate::v12::run_capture(&cmd, &args, None)?;
        if !path.is_file() {
            return Err("截圖工具執行完但檔案不存在（Wayland 可能需授權）".into());
        }
        Ok(json!({"ok": true, "path": rel, "message": format!("桌面截圖已存 Library：{}", rel)}))
    }

    // ---------- Library ----------
    pub(super) fn library_rename(&self, rel: &str, new_name: &str) -> Result<Value, String> {
        if !(rel.starts_with("workspace/library/") || rel.starts_with("workspace/spaces/"))
            || rel.contains("..")
        {
            return Err("只能改名 Library/Spaces 內檔案".into());
        }
        let safe = crate::v09::sanitize_attachment_name(new_name);
        if safe.is_empty() || safe.contains('/') {
            return Err("新檔名不合法".into());
        }
        let src = self.home.join(rel);
        if !src.is_file() {
            return Err(format!("找不到檔案 {}", rel));
        }
        let dest = src.parent().unwrap().join(&safe);
        if dest.exists() {
            return Err(format!("目標已存在：{}", safe));
        }
        fs::rename(&src, &dest).map_err(|e| e.to_string())?;
        let new_rel = dest.strip_prefix(&self.home).unwrap_or(&dest).display().to_string();
        // 釘選清單同步
        let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
        for pinned in store.db.pinned_files.iter_mut() {
            if pinned == rel {
                *pinned = new_rel.clone();
            }
        }
        store.save();
        Ok(json!({"ok": true, "path": new_rel, "message": format!("已改名為 {}", safe)}))
    }

    pub(super) fn library_usage(&self) -> Value {
        fn dir_size(path: &std::path::Path) -> (u64, u64) {
            let mut total = 0u64;
            let mut count = 0u64;
            if let Ok(entries) = fs::read_dir(path) {
                for entry in entries.flatten() {
                    let p = entry.path();
                    if p.is_dir() {
                        let (s, c) = dir_size(&p);
                        total += s;
                        count += c;
                    } else if let Ok(meta) = entry.metadata() {
                        total += meta.len();
                        count += 1;
                    }
                }
            }
            (total, count)
        }
        let mut sections = Vec::new();
        let mut grand = 0u64;
        for (name, rel) in [
            ("Library", "workspace/library"),
            ("Spaces", "workspace/spaces"),
            ("Uploads", "workspace/uploads"),
            ("回收桶", "workspace/.trash"),
            ("記憶", "memory"),
        ] {
            let (size, count) = dir_size(&self.home.join(rel));
            grand += size;
            sections.push(json!({"name": name, "path": rel, "bytes": size, "files": count}));
        }
        json!({"ok": true, "sections": sections, "totalBytes": grand})
    }

    pub(super) fn library_preview(&self, rel: &str) -> Result<Value, String> {
        // v0.17.1：spaces/uploads 內的 CSV/PDF 也可預覽（原只限 library）
        if !(rel.starts_with("workspace/library/")
            || rel.starts_with("workspace/spaces/")
            || rel.starts_with("workspace/uploads/"))
            || rel.contains("..")
        {
            return Err("只能預覽 Library 內檔案".into());
        }
        let path = self.home.join(rel);
        let lower = rel.to_lowercase();
        if lower.ends_with(".csv") {
            let text = fs::read_to_string(&path).map_err(|e| e.to_string())?;
            let rows = crate::v12::parse_csv_preview(&text, 100);
            return Ok(json!({"ok": true, "kind": "csv", "rows": rows,
                "message": format!("CSV 預覽前 {} 列", rows.len())}));
        }
        if lower.ends_with(".pdf") {
            let bytes = fs::read(&path).map_err(|e| e.to_string())?;
            if !bytes.starts_with(b"%PDF") {
                return Err("檔案不是合法 PDF".into());
            }
            // 內嵌預覽：base64 data 供前端 iframe/object 顯示
            if bytes.len() > 8 * 1024 * 1024 {
                return Ok(json!({"ok": true, "kind": "pdf", "tooLarge": true,
                    "bytes": bytes.len(), "message": "PDF 超過 8MB，請下載開啟"}));
            }
            return Ok(json!({"ok": true, "kind": "pdf", "bytes": bytes.len(),
                "dataUrl": format!("data:application/pdf;base64,{}",
                    browser::base64_encode(&bytes))}));
        }
        if lower.ends_with(".md") || lower.ends_with(".txt") || lower.ends_with(".json") {
            let text = fs::read_to_string(&path).map_err(|e| e.to_string())?;
            return Ok(json!({"ok": true, "kind": "text",
                "text": text.chars().take(20000).collect::<String>()}));
        }
        Err("此格式不支援內嵌預覽（支援 csv/pdf/md/txt/json），請下載開啟".into())
    }

    pub(super) fn library_unzip(&self, rel: &str) -> Result<Value, String> {
        if !rel.starts_with("workspace/library/") || rel.contains("..") {
            return Err("只能解包 Library 內 ZIP".into());
        }
        let data = fs::read(self.home.join(rel)).map_err(|e| e.to_string())?;
        let stem = std::path::Path::new(rel).file_stem().map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "unzipped".into());
        let dest_rel = format!("workspace/library/unzipped/{}-{}", util::now_ms(), slugify(&stem));
        let written = crate::v12::zip_extract(&data, &self.home.join(&dest_rel))?;
        Ok(json!({"ok": true, "dest": dest_rel, "files": written,
            "message": format!("已解包 {} 個檔案到 {}", written.len(), dest_rel)}))
    }

    pub(super) fn import_chat_zip(&self, body: &Value) -> Result<Value, String> {
        let data_b64 = body["data"].as_str().unwrap_or("");
        if data_b64.is_empty() {
            return Err("需要 ZIP 檔案內容（base64 data）".into());
        }
        let data = browser::base64_decode(data_b64).map_err(|e| format!("base64 解碼失敗：{}", e))?;
        if data.len() > 64 * 1024 * 1024 {
            return Err("ZIP 超過 64MB 上限".into());
        }
        let chats = crate::v12::parse_chat_export_zip(&data)?;
        let extract_memory = body["extractMemory"].as_bool() != Some(false);
        let mut imported = 0usize;
        let mut total_msgs = 0usize;
        let mut memory_text = String::new();
        {
            let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            for chat in &chats {
                let messages: Vec<Msg> = chat.messages.iter().map(|(role, text, ts)| Msg {
                    id: util::new_id("msg"), role: role.clone(), text: text.clone(),
                    ts: if *ts > 0 { *ts } else { util::now_ms() },
                    ..Default::default()
                }).collect();
                total_msgs += messages.len();
                if extract_memory {
                    for (role, text, _) in &chat.messages {
                        if role == "user" && memory_text.len() < 20000 {
                            memory_text.push_str(text);
                            memory_text.push('\n');
                        }
                    }
                }
                store.db.chats.push(Chat {
                    id: util::new_id("chat"),
                    title: format!("[{}] {}", chat.source, chat.title),
                    archived: true,
                    created_at: util::now_ms(),
                    updated_at: util::now_ms(),
                    messages,
                    ..Default::default()
                });
                imported += 1;
            }
            store.log_activity("import", &format!("匯入聊天匯出 {} 個對話、{} 則訊息", imported, total_msgs));
            store.save();
        }
        // 記憶萃取走既有 import_memory_extract 路徑（背景）
        let mut memory_note = String::new();
        if extract_memory && !memory_text.trim().is_empty() {
            match self.import_memory_extract(&memory_text, "chat-export-zip") {
                Ok(v) => memory_note = v["message"].as_str().unwrap_or("").to_string(),
                Err(e) => memory_note = format!("記憶萃取未完成：{}", e),
            }
        }
        Ok(json!({"ok": true, "chats": imported, "messages": total_msgs,
            "message": format!("已匯入 {} 個對話（封存狀態）、{} 則訊息。{}", imported, total_msgs, memory_note)}))
    }

}
