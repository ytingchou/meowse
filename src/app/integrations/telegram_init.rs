// Phase3 拆分：自 src/app/integrations.rs 機械搬移，行為不變。
#[allow(unused_imports)]
use super::*;


// ============================ v0.12 收尾版 ============================

impl App {
    pub(in crate::app) fn init_v12(self: &Arc<Self>) {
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
        if crate::v12::vault_exists(&self.home) && self.vault.lock_recover().is_none() {
            if let Some(pass) = crate::v12::keychain_load_passphrase(&self.home) {
                if let Ok(data) = crate::v12::vault_unlock(&self.home, &pass) {
                    *self.vault.lock_recover() = Some((pass, data));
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
        if *self.telegram_running.lock_recover() {
            return;
        }
        if self.telegram_ready().is_none() {
            return;
        }
        *self.telegram_running.lock_recover() = true;
        let app = self.clone();
        effects::spawn_thread(move || {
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
                        effects::pause(Duration::from_secs(10));
                    }
                }
            }
            *app.telegram_running.lock_recover() = false;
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
            let mut store = self.store.lock_recover();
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
                let pending = self.pending_helps.lock_recover().len();
                let running = self.store.lock_recover().db.subagents.iter()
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
                *self.telegram_last_inbound.lock_recover() = util::now_ms();
                let main_id = {
                    let store = self.store.lock_recover();
                    store.db.chats.iter().find(|c| c.is_main).map(|c| c.id.clone())
                        .or_else(|| store.db.chats.first().map(|c| c.id.clone()))
                };
                let Some(main_id) = main_id else {
                    send("Meowse 尚無對話，請先在桌面 UI 開啟一次。");
                    return;
                };
                // 記住回覆目的地（chat_id -> telegram chat）
                {
                    let mut store = self.store.lock_recover();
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
            self.pending_helps.lock_recover().keys().next().cloned().unwrap_or_default()
        } else {
            help_id.to_string()
        };
        if target.is_empty() {
            return;
        }
        self.pending_helps.lock_recover().remove(&target);
        self.persist_pending_helps();
        self.sync_desktop_pending();
        if let Some(tx) = self.gated_waiters.lock_recover().remove(&target) {
            let _ = tx.send(if allow { "allow".into() } else { "deny".into() });
        }
        let mut store = self.store.lock_recover();
        store.record_approval("Telegram 通道核准", &target,
            if allow { "allow" } else { "deny" }, "telegram", "", "");
        store.save();
    }


    pub(in crate::app) fn telegram_send_approval(&self, help_id: &str, title: &str, message: &str) {
        let Some((settings, credential)) = self.telegram_ready() else { return };
        for chat_id in &settings.telegram.allowed_chat_ids {
            let _ = crate::v12::telegram_call(
                &settings.telegram, &credential, "sendMessage",
                &crate::v12::telegram_approval_body(chat_id, help_id, title, message), 10,
            );
        }
    }


    pub(in crate::app) fn telegram_reply_if_linked(&self, chat_id: &str, text: &str) {
        // 主對話的回覆同步送回 Telegram（通道訊息進主對話的設計）
        let is_main = self.store.lock_recover().db.chats.iter()
            .any(|c| c.id == chat_id && c.is_main);
        if !is_main {
            return;
        }
        // 只在通道訊息進來後 30 分鐘內同步回覆，避免桌面對話洗版 Telegram
        if util::now_ms() - *self.telegram_last_inbound.lock_recover() > 30 * 60_000 {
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
    pub(in crate::app) fn v12_periodic(self: &Arc<Self>, now: i64) {
        self.periodic_retention();
        self.periodic_imports_quota();
        let settings = crate::v12::load_v12_settings(&self.home);
        self.periodic_trash(now, &settings);
        self.periodic_tracking(now);
        self.periodic_budget(now, &settings);
        self.periodic_token_rotate(now, &settings);
        self.periodic_unblock(now);
        // Telegram 通道確保運行（設定剛啟用時）
        self.telegram_ensure_thread();
    }

    /// Phase5：v12_periodic 階段抽出（本體逐字搬移）
    fn periodic_retention(self: &Arc<Self>) {
        // v0.21.2 soak：通知流保留上限（Inbox/Feed/run_history）
        {
            let mut store = self.store.lock_recover();
            let before = (store.db.inbox.len(), store.db.feed.len());
            store.enforce_retention();
            if before != (store.db.inbox.len(), store.db.feed.len()) {
                store.save();
            }
        }
    }

    /// Phase5：v12_periodic 階段抽出（本體逐字搬移）
    fn periodic_imports_quota(self: &Arc<Self>) {
        // v0.21.2 soak：Network share imports 配額（最近 50 檔）
        {
            let dir = self.home.join("workspace/library/imports");
            if let Ok(rd) = effects::read_dir(&dir) {
                let mut files: Vec<(i64, std::path::PathBuf)> = rd.flatten()
                    .filter(|e| e.path().is_file())
                    .map(|e| (e.metadata().and_then(|m| m.modified()).ok()
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map(|d| d.as_millis() as i64).unwrap_or(0), e.path()))
                    .collect();
                files.sort();
                if files.len() > 50 {
                    for (_, path) in &files[..files.len() - 50] {
                        let _ = effects::delete_file(path);
                    }
                }
            }
        }
    }

    /// Phase5：v12_periodic 階段抽出（本體逐字搬移）
    fn periodic_trash(self: &Arc<Self>, now: i64, settings: &crate::v12::V12Settings) {
        // 回收桶自動清理（預設 30 天）
        if settings.trash_retention_days > 0 {
            let cutoff = now - settings.trash_retention_days as i64 * 86_400_000;
            let mut store = self.store.lock_recover();
            let expired: Vec<Value> = store.db.trash.iter()
                .filter(|t| t["deletedAt"].as_i64().unwrap_or(now) < cutoff)
                .cloned().collect();
            if !expired.is_empty() {
                for item in &expired {
                    if let Some(rel) = item["trashPath"].as_str() {
                        let path = self.home.join(rel);
                        if path.starts_with(self.home.join("workspace")) {
                            let _ = effects::delete_file(&path);
                        }
                    }
                }
                store.db.trash.retain(|t| t["deletedAt"].as_i64().unwrap_or(now) >= cutoff);
                store.log_activity("trash", &format!("回收桶自動清理 {} 個超過 {} 天的檔案",
                    expired.len(), settings.trash_retention_days));
                store.save();
            }
        }
    }

    /// Phase5：v12_periodic 階段抽出（本體逐字搬移）
    fn periodic_tracking(self: &Arc<Self>, now: i64) {
        // tracking 自動完成偵測（auto_check hook expr）
        {
            let candidates: Vec<Tracking> = {
                let store = self.store.lock_recover();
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
                    let mut store = self.store.lock_recover();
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
    }

    /// Phase5：v12_periodic 階段抽出（本體逐字搬移）
    fn periodic_budget(self: &Arc<Self>, now: i64, settings: &crate::v12::V12Settings) {
        // 預算警戒（每日/每月各提醒一次）
        {
            let (usage_days, offset) = {
                let store = self.store.lock_recover();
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
                    let mut store = self.store.lock_recover();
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
    }

    /// Phase5：v12_periodic 階段抽出（本體逐字搬移）
    fn periodic_token_rotate(self: &Arc<Self>, now: i64, settings: &crate::v12::V12Settings) {
        // token 自動輪替
        if settings.security.token_rotate_hours > 0 {
            let created = *self.token_created_at.lock_recover();
            if now - created > settings.security.token_rotate_hours as i64 * 3_600_000 {
                let new_token = util::random_token();
                *self.token_override.lock_recover() = Some(new_token.clone());
                *self.token_created_at.lock_recover() = now;
                // 新 token 只經本機 UI 事件送給已登入頁面，不寫日誌
                self.broadcast("*", json!({"type":"token-rotated","token":new_token}));
                let mut store = self.store.lock_recover();
                store.log_activity("security", "本機 API token 已自動輪替（舊 token 失效）");
                store.save();
            }
        }
    }

    /// Phase5：v12_periodic 階段抽出（本體逐字搬移）
    fn periodic_unblock(self: &Arc<Self>, now: i64) {
        // blocked 排程自動解除（429/暫時性：冷卻 30 分鐘後清 blocked 讓它再跑）
        {
            let config_zone = self.store.lock_recover().db.config.timezone_name.clone();
            let mut store = self.store.lock_recover();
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
    }


    /// connector hook：mcp:<server>:<tool>[:<json參數>]，唯讀工具輪詢，
    /// 狀態 = 結果 hash（變化觸發）。allowBackground 必須開。
    pub(in crate::app) fn connector_hook_state(&self, expr: &str) -> String {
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
    pub(in crate::app) fn workflow_run_start(self: &Arc<Self>, workflow_id: &str, chat_id: &str) -> Result<String, String> {
        let mut store = crate::v12::load_workflows(&self.home);
        let def = store.defs.iter().find(|d| d.id == workflow_id).cloned()
            .ok_or_else(|| format!("找不到 workflow「{}」（先 meowse_workflow_list 查）", workflow_id))?;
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
        effects::spawn_thread(move || app.workflow_execute(&rid));
        Ok(run_id)
    }


    pub(super) fn workflow_execute(self: &Arc<Self>, run_id: &str) {
        {
            let mut running = self.workflow_running.lock_recover();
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
                effects::pause(Duration::from_millis(500));
                continue;
            }
            // 平行執行 ready 步驟（上限 4）
            let mut handles = Vec::new();
            for sid in ready.iter().take(4) {
                let step = def.steps.iter().find(|s| &s.id == sid).unwrap().clone();
                let app = self.clone();
                let rid = run_id.to_string();
                let run_snapshot = run.clone();
                handles.push(effects::spawn_thread(move || {
                    app.workflow_step_execute(&rid, &step, &run_snapshot);
                }));
            }
            for h in handles {
                let _ = h.join();
            }
        }
        self.workflow_running.lock_recover().retain(|x| x != run_id);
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
                    effects::pause(Duration::from_secs(2));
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
        let mut store = self.store.lock_recover();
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
                "[系統事件] Workflow「{}」已{}（run {}）。請用 meowse_workflow_status 查各步驟結果並彙整給使用者，不要假裝步驟內容。",
                name, if status == "done" { "完成" } else { "失敗" }, run_id));
        }
    }


    // ---------- v12 API ----------
    /// Phase2：只做分派，領域實作在 api_v12_* 方法。
    pub(in crate::app) fn handle_v12_api(self: &Arc<Self>, req: &Request, seg: &[&str]) -> Option<Response> {
        let ctx = ApiCtx { req, seg, body: req.json() };
        self.api_v12_settings(&ctx)
            .or_else(|| self.api_v12_vault(&ctx))
            .or_else(|| self.api_v12_media(&ctx))
    }

}
