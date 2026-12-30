//! app::api_settings — config / update / backup / approvals 等設定路由（Phase2 自 handle_api 按領域抽出）。
//! arm pattern 與本體逐字搬移，僅以 Some(...) 包裝回傳、
//! `return X` 改 `return Some(X)`；未命中回 None 由 handle_api 續派。

#[allow(unused_imports)]
use super::*;
use super::api::{api_err, api_ok, ApiCtx};

impl App {
    /// config / usage（Phase2 自 handle_api 抽出，arm 本體逐字搬移）
    pub(super) fn api_config(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let ok = api_ok;
        match (ctx.req.method.as_str(), ctx.seg) {
            ("GET", ["api", "config"]) => Some({
                let cfg = self.store.lock_recover().db.config.clone();
                ok(json!({
                    "deepPattern": cfg.deep_pattern, "fastPattern": cfg.fast_pattern,
                    "thinking": cfg.thinking, "timezoneOffsetMinutes": cfg.timezone_offset_minutes,
                    "timezoneName": cfg.timezone_name,
                    "knownZones": crate::v11::known_zones(),
                    "timezoneNow": crate::v11::zone_time_json(util::now_ms(), &[cfg.timezone_name.as_str()]),
                    "piPath": cfg.pi_path, "onboarded": cfg.onboarded, "port": cfg.port,
                    "bindAddr": cfg.bind_addr,
                    "assistantName": cfg.assistant_name, "assistantEmoji": cfg.assistant_emoji, "avatar": cfg.avatar,
                    "personality": cfg.personality, "theme": cfg.theme,
                    "feedPrompt": cfg.feed_prompt, "accent": cfg.accent, "language": cfg.language,
                    "proactiveEnabled": cfg.proactive_enabled, "proactiveFrequency": cfg.proactive_frequency,
                    "proactiveTopics": cfg.proactive_topics, "quietHours": cfg.quiet_hours,
                    "reminderEnabled": cfg.reminder_enabled, "reminderDailyCap": cfg.reminder_daily_cap,
                    "reminderCategoryCap": cfg.reminder_category_cap,
                    "reminderCooldownHours": cfg.reminder_cooldown_hours,
                    "reminderCategories": cfg.reminder_categories,
                    "notifications": cfg.notifications, "tabOrder": cfg.tab_order,
                    "permissionNotifications": cfg.permission_notifications, "localApproval": cfg.local_approval,
                    "notifyCategories": cfg.notify_categories, "advancedFeatures": cfg.advanced_features,
                    "autoScrollFollow": cfg.auto_scroll_follow,
                    "browserPermissions": {"visit": cfg.browser_visit,
                        "download": cfg.browser_download, "upload": cfg.browser_upload,
                        "credentialFill": cfg.browser_credential_fill},
                }))
            }),
            ("PUT", ["api", "config"]) | ("POST", ["api", "onboarding"]) => Some(self.api_put_config(ctx)),
            ("GET", ["api", "usage"]) => Some({
                let store = self.store.lock_recover();
                let total_tokens: i64 = store.db.usage_days.iter().map(|d| d["tokens"].as_i64().unwrap_or(0)).sum();
                let total_cost: f64 = store.db.usage_days.iter().map(|d| d["cost"].as_f64().unwrap_or(0.0)).sum();
                let cost_known = store.db.usage_days.iter().any(|d| d["costKnown"].as_bool() == Some(true));
                ok(json!({
                    "days": store.db.usage_days, "routes": store.db.routes,
                    "totalTokens": total_tokens, "totalCost": total_cost, "costKnown": cost_known,
                }))
            }),
            _ => None,
        }
    }

    /// desktop / permissions（Phase2 自 handle_api 抽出，arm 本體逐字搬移）
    pub(super) fn api_permissions(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let body = &ctx.body;
        let err = api_err;
        let ok = api_ok;
        match (ctx.req.method.as_str(), ctx.seg) {
            // ---------- v0.7 桌面常駐設定 / 語音訊息 ----------
            ("GET", ["api", "desktop"]) => Some(ok(self.desktop_json())),
            ("PUT", ["api", "desktop"]) | ("POST", ["api", "desktop"]) => Some({
                match self.save_desktop(&body) {
                    Ok(v) => ok(v),
                    Err(e) => err(&e),
                }
            }),
            ("GET", ["api", "permissions"]) => Some({
                // 先算需 store 鎖的 browser 權限，避免持鎖重入死結
                let browser_permissions = self.browser_permissions_json();
                let browser_sites = self.browser.status_json()["sites"].clone();
                let store=self.store.lock_recover();
                ok(json!({"permissions":store.db.permissions,
                          "browserSites": browser_sites,
                          "browserPermissions": browser_permissions,
                          "alwaysAllow": store.db.always_allow,
                          "approvalHistoryCount": store.db.approval_history.len()}))
            }),
            ("PUT", ["api", "permissions"]) | ("POST", ["api", "permissions"]) => self.api_permissions_arm1(ctx),
            _ => None,
        }
    }

    /// Phase5：api_permissions arm 抽出（本體逐字搬移）
    fn api_permissions_arm1(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let body = &ctx.body;
        let err = api_err;
        let ok = api_ok;
        Some({
                let (permissions, note) = {
                    let mut store=self.store.lock_recover();
                    let note = if body["reset"].as_bool()==Some(true){
                        store.db.permissions=json!({"connectors":{},"websites":{},"spaces":{},"schedules":{}});
                        let n = store.db.always_allow.len();
                        store.db.always_allow.clear();
                        store.record_approval("Reset approvals to defaults",
                            &format!("逐項權限回預設並撤銷 {} 筆 Always allow", n),
                            "reset", "settings", "", "");
                        format!("權限已重設為預設並撤銷 {} 筆 Always allow", n)
                    } else if let Some(p)=body.get("permissions") {
                        if let Some(msg) = validate_permissions(p) {
                            return Some( err(&msg));
                        }
                        store.db.permissions=p.clone();
                        "逐項權限設定已更新".to_string()
                    } else {
                        "權限設定已更新".to_string()
                    };
                    store.log_activity("permissions",&note); store.save();
                    (store.db.permissions.clone(), note)
                };
                self.permission_event_notify("權限變更", &note);
                ok(json!({"ok":true,"permissions":permissions}))
            })
    }

    /// update / service / agent / reset / timezone（Phase2 自 handle_api 抽出，arm 本體逐字搬移）
    pub(super) fn api_update_service(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        if let Some(r) = self.api_update_service_a(ctx) { return Some(r); }
        if let Some(r) = self.api_update_service_b(ctx) { return Some(r); }
        if let Some(r) = self.api_update_service_c(ctx) { return Some(r); }
        None
    }

    /// Phase5：api_update_service 分組 1/3（arm 逐字搬移，順序不變）
    fn api_update_service_a(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let body = &ctx.body;
        let err = api_err;
        let ok = api_ok;
        match (ctx.req.method.as_str(), ctx.seg) {
            ("GET", ["api", "update"]) => Some(ok(self.update_status_json())),
            ("PUT", ["api", "update"]) => Some({
                let mut settings = crate::v10::load_update_settings(&self.home);
                if let Some(b) = body["enabled"].as_bool() { settings.enabled = b; }
                // v0.24.3 更新來源欄位：允許清空（回到未設定），儲存前驗證
                for (key, slot) in [
                    ("sourceKind", &mut settings.source_kind),
                    ("sourceUrl", &mut settings.source_url),
                    ("project", &mut settings.project),
                    ("repo", &mut settings.repo),
                    ("tagPattern", &mut settings.tag_pattern),
                    ("assetPath", &mut settings.asset_path),
                    ("authKind", &mut settings.auth_kind),
                    ("authRef", &mut settings.auth_ref),
                ] {
                    if let Some(v) = body[key].as_str() {
                        *slot = v.trim().trim_end_matches('/').to_string();
                    }
                }
                if settings.tag_pattern.is_empty() { settings.tag_pattern = "v*".into(); }
                if settings.asset_path.is_empty() { settings.asset_path = "dist/{asset}".into(); }
                if let Some(m) = body["mode"].as_str() {
                    if !crate::v10::valid_update_mode(m) {
                        return Some( err("更新模式只能是 notify（只通知）/ download（自動下載）/ auto（自動套用重啟）"));
                    }
                    settings.mode = m.into();
                }
                if let Err(e) = settings.validate() {
                    return Some( err(&e));
                }
                match crate::v10::save_update_settings(&self.home, &settings) {
                    Ok(()) => {
                        self.publish_status();
                        ok(self.update_status_json())
                    }
                    Err(e) => err(&e),
                }
            }),
            ("POST", ["api", "update", "check"]) => Some({
                let app = self.clone();
                // 網路檢查可能慢：同步跑但有 timeout（http_get_bytes 10s 連線）
                match app.run_update_check() {
                    Ok(v) => ok(v),
                    Err(e) => err(&e),
                }
            }),
            ("POST", ["api", "update", "download"]) => Some({
                match self.run_update_download() {
                    Ok(v) => ok(v),
                    Err(e) => err(&e),
                }
            }),
            ("POST", ["api", "update", "apply"]) => Some({
                let restart = body["restart"].as_bool().unwrap_or(true);
                match self.run_update_apply_opts(restart) {
                    Ok(v) => ok(v),
                    Err(e) => err(&e),
                }
            }),
            _ => None,
        }
    }

    /// Phase5：api_update_service 分組 2/3（arm 逐字搬移，順序不變）
    fn api_update_service_b(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let body = &ctx.body;
        let err = api_err;
        let ok = api_ok;
        match (ctx.req.method.as_str(), ctx.seg) {
            ("POST", ["api", "service", "restart"]) => Some({
                if crate::v14::is_supervised() {
                    let mut store = self.store.lock_recover();
                    store.log_activity("service", "使用者從 UI 請求重啟服務（supervisor 帶起）");
                    store.save();
                    drop(store);
                    effects::spawn_thread(|| {
                        effects::pause(Duration::from_millis(400));
                        effects::process_exit(crate::v14::RESTART_EXIT_CODE);
                    });
                    ok(json!({"ok": true, "restartScheduled": true,
                        "message": "服務重啟中，稍後重新整理頁面"}))
                } else {
                    err("目前以 --no-supervisor 執行，無法自動重啟；請手動關閉後重新啟動 Meowse")
                }
            }),
            ("POST", ["api", "service", "stop"]) => Some({
                let mut store = self.store.lock_recover();
                store.log_activity("service", "使用者從 UI 停止服務（supervisor 不重啟）");
                store.save();
                drop(store);
                effects::spawn_thread(|| {
                    effects::pause(Duration::from_millis(400));
                    effects::process_exit(0);
                });
                ok(json!({"ok": true, "message": "服務停止中（正常退出，supervisor 不會重啟）"}))
            }),
            ("POST", ["api", "agent", "tools"]) => Some({
                // v0.6 Agent 工具閉環（extension 經此 API；token 已在 handle() 驗證）
                match self.agent_tool(&body) {
                    Ok(v) => ok(v),
                    Err(e) => err(&e),
                }
            }),
            ("POST", ["api", "reset"]) => Some({
                if body["confirm"].as_str()!=Some("RESET"){ return Some( err("需要輸入 RESET 確認")); }
                let mut store=self.store.lock_recover();
                store.reset_data(); store.seed_intro(); store.save();
                ok(json!({"ok":true}))
            }),
            _ => None,
        }
    }

    /// Phase5：api_update_service 分組 3/3（arm 逐字搬移，順序不變）
    fn api_update_service_c(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let req = ctx.req;
        let err = api_err;
        let ok = api_ok;
        match (ctx.req.method.as_str(), ctx.seg) {
            ("GET", ["api", "timezone"]) => Some({
                let zone = req.query.get("zone").cloned()
                    .unwrap_or_else(|| self.store.lock_recover().db.config.timezone_name.clone());
                if !crate::v11::valid_zone(&zone) {
                    return Some( err(&format!("時區「{}」不支援。支援：{}", zone,
                        crate::v11::known_zones().join("、"))));
                }
                let ms = req.query.get("ms").and_then(|v| v.parse::<i64>().ok())
                    .unwrap_or_else(util::now_ms);
                ok(json!({
                    "ok": true, "zone": zone, "ms": ms,
                    "display": crate::v11::fmt_in_zone(&zone, ms),
                    "zones": crate::v11::zone_time_json(ms, &[zone.as_str(), "Asia/Taipei", "UTC"]),
                    "knownZones": crate::v11::known_zones(),
                }))
            }),
            _ => None,
        }
    }

    /// backup / export / import / voice（Phase2 自 handle_api 抽出，arm 本體逐字搬移）
    pub(super) fn api_backup(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        if let Some(r) = self.api_backup_a(ctx) { return Some(r); }
        if let Some(r) = self.api_backup_b(ctx) { return Some(r); }
        None
    }

    /// Phase5：api_backup 分組 1/2（arm 逐字搬移，順序不變）
    fn api_backup_a(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let body = &ctx.body;
        let err = api_err;
        let ok = api_ok;
        match (ctx.req.method.as_str(), ctx.seg) {
            ("POST", ["api", "export"]) => self.api_backup_a_arm1(ctx),
            ("POST", ["api", "import"]) => Some({
                let content = body["content"].as_str().unwrap_or("");
                let pass = body["passphrase"].as_str().unwrap_or("");
                match self.import_any(content, pass) {
                    Ok(v) => ok(v),
                    Err(e) => err(&e),
                }
            }),
            ("GET", ["api", "backup", "status"]) => Some(ok(self.backup_status())),
            ("POST", ["api", "backup", "preview"]) => Some({
                match self.backup_preview(body["content"].as_str().unwrap_or(""),
                                          body["passphrase"].as_str().unwrap_or("")) {
                    Ok(v) => ok(v),
                    Err(e) => err(&e),
                }
            }),
            ("POST", ["api", "backup", "dry-run"]) => Some({
                match self.backup_dry_run(body["content"].as_str().unwrap_or(""),
                                          body["passphrase"].as_str().unwrap_or("")) {
                    Ok(v) => ok(v),
                    Err(e) => err(&e),
                }
            }),
            ("POST", ["api", "voice"]) => Some(match self.save_voice_message(&body) {
                Ok(v) => ok(v),
                Err(e) => err(&e),
            }),
            _ => None,
        }
    }

    /// Phase5：api_backup_a arm 抽出（本體逐字搬移）
    fn api_backup_a_arm1(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let body = &ctx.body;
        let err = api_err;
        let ok = api_ok;
        Some({
                // v0.11：body.passphrase 非空 = 加密匯出（密碼不落盤/不入日誌）
                let pass = body["passphrase"].as_str().unwrap_or("");
                let offset = self.store.lock_recover().db.config.timezone_offset_minutes;
                if pass.is_empty() {
                    match self.export_json() {
                        Ok(content) => ok(json!({
                            "filename": format!("meowse-backup-{}.json", util::date_key(util::now_ms(), offset)),
                            "content": content,
                            "encrypted": false,
                        })),
                        Err(e) => err(&e),
                    }
                } else {
                    match self.export_json().and_then(|plain| {
                        crate::v11::encrypt_backup(&plain, pass)
                    }) {
                        Ok(content) => ok(json!({
                            "filename": format!("meowse-backup-encrypted-{}.json", util::date_key(util::now_ms(), offset)),
                            "content": content,
                            "encrypted": true,
                        })),
                        Err(e) => err(&e),
                    }
                }
            })
    }

    /// Phase5：api_backup 分組 2/2（arm 逐字搬移，順序不變）
    fn api_backup_b(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let body = &ctx.body;
        let err = api_err;
        let ok = api_ok;
        match (ctx.req.method.as_str(), ctx.seg) {
            ("GET", ["api", "voice", "status"]) => Some({
                let settings = crate::v11::load_v11_settings(&self.home);
                ok(crate::v11::voice_status_json(&self.home, &settings.voice))
            }),
            ("POST", ["api", "voice", "transcribe"]) => Some({
                let rel = body["path"].as_str().unwrap_or("").to_string();
                if !rel.starts_with("workspace/library/") || rel.contains("..") {
                    return Some( err("只能轉錄 Library 內的音檔"));
                }
                let settings = crate::v11::load_v11_settings(&self.home);
                match crate::v11::transcribe_file(&self.home, &settings.voice, &self.home.join(&rel)) {
                    Ok(text) => ok(json!({"ok": true, "transcript": text,
                        "transcriptStatus": "whisper 離線轉錄完成"})),
                    Err(e) => err(&e),
                }
            }),
            _ => None,
        }
    }

    /// cards（Phase2 自 handle_api 抽出，arm 本體逐字搬移）
    pub(super) fn api_cards(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        if let Some(r) = self.api_cards_a(ctx) { return Some(r); }
        if let Some(r) = self.api_cards_b(ctx) { return Some(r); }
        None
    }

    /// Phase5：api_cards 分組 1/2（arm 逐字搬移，順序不變）
    fn api_cards_a(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        match (ctx.req.method.as_str(), ctx.seg) {
            ("POST", ["api", "cards", "options", "answer"]) => self.api_cards_a_arm1(ctx),
            _ => None,
        }
    }

    /// Phase5：api_cards_a arm 抽出（本體逐字搬移）
    fn api_cards_a_arm1(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let body = &ctx.body;
        let err = api_err;
        let ok = api_ok;
        Some({
                // 選項卡一鍵回覆：標 answered 持久化 + 真送回 agent（wake）
                let chat_id = body["chatId"].as_str().unwrap_or("").to_string();
                let card_id = body["cardId"].as_str().unwrap_or("").to_string();
                let value = body["value"].as_str().unwrap_or("").trim().to_string();
                if chat_id.is_empty() || card_id.is_empty() || value.is_empty() {
                    return Some( err("需要 chatId、cardId、value"));
                }
                let mut found = false;
                let mut already = false;
                let mut reminder_id = String::new();
                let mut choice: Option<crate::store::ReminderChoice> = None;
                let mut choice_err = String::new();
                {
                    let mut store = self.store.lock_recover();
                    if let Some(chat) = store.db.chats.iter_mut().find(|c| c.id == chat_id) {
                        for card in chat.messages.iter_mut()
                            .filter_map(|m| m.card.as_mut())
                            .filter(|card| card["id"].as_str() == Some(&card_id)
                                && card["type"].as_str() == Some("options"))
                        {
                            found = true;
                            if !card["answered"].is_null() { already = true; }
                            if let Some(rid) = card["reminderId"].as_str() {
                                reminder_id = rid.to_string();
                            }
                            card["answered"] = json!(value);
                            card["answeredAt"] = json!(util::now_ms());
                        }
                        if found && !already {
                            chat.messages.push(Msg {
                                id: util::new_id("msg"), role: "user".into(),
                                text: value.clone(), ts: util::now_ms(),
                                ..Default::default()
                            });
                            chat.updated_at = util::now_ms();
                        }
                    }
                    // v0.24.14 主動提醒選項：先實際改提醒狀態（結案/延後/
                    // 關閉該類），確認訊息 deterministic 附上，不靠 agent
                    if found && !already && !reminder_id.is_empty() {
                        match store.apply_reminder_choice(
                            &reminder_id, &value, util::now_ms()) {
                            Ok(c) => {
                                if let Some(chat) = store.db.chats.iter_mut()
                                    .find(|c| c.id == chat_id) {
                                    chat.messages.push(Msg {
                                        id: util::new_id("msg"),
                                        role: "assistant".into(),
                                        text: c.confirm_text.clone(),
                                        ts: util::now_ms(),
                                        ..Default::default()
                                    });
                                    chat.updated_at = util::now_ms();
                                }
                                choice = Some(c);
                            }
                            Err(e) => choice_err = e,
                        }
                    }
                    store.save();
                }
                if !found { return Some( err("找不到選項卡（可能已被刪除）")); }
                if already { return Some( err("這張選項卡已回答過")); }
                if !choice_err.is_empty() { return Some( err(&choice_err)); }
                self.broadcast(&chat_id, json!({"type":"reload","chatId":chat_id}));
                // 提醒選項只有「好，現在處理」才喚醒 agent；其餘狀態已改完，
                // 不自動執行、不打擾（沉默/延後/結案都到此為止）
                if let Some(c) = choice {
                    return Some(match c.wake_prompt {
                        Some(prompt) => match self.wake_chat(&chat_id, &prompt) {
                            Ok(how) => ok(json!({"ok":true,"value":value,
                                "action":c.action,"routed":how})),
                            Err(e) => err(&format!(
                                "已記錄選擇，但喚醒 agent 失敗：{}（可直接在對話裡說要處理）", e)),
                        },
                        None => ok(json!({"ok":true,"value":value,
                            "action":c.action,"routed":"reminder-state"})),
                    });
                }
                match self.wake_chat(&chat_id, &format!(
                    "[選項卡回覆] 使用者選擇：{}\n請依此選擇繼續，不要再問同一題。", value)) {
                    Ok(how) => ok(json!({"ok":true,"value":value,"routed":how})),
                    Err(e) => err(&format!("已記錄選擇但喚醒 agent 失敗：{}", e)),
                }
            })
    }

    /// Phase5：api_cards 分組 2/2（arm 逐字搬移，順序不變）
    fn api_cards_b(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let body = &ctx.body;
        let err = api_err;
        let ok = api_ok;
        match (ctx.req.method.as_str(), ctx.seg) {
            ("POST", ["api", "cards", "widget", "state"]) => Some({
                let chat_id = body["chatId"].as_str().unwrap_or("").to_string();
                let card_id = body["cardId"].as_str().unwrap_or("").to_string();
                let state = body.get("state").cloned().unwrap_or(json!({}));
                if chat_id.is_empty() || card_id.is_empty() || !state.is_object() {
                    return Some( err("需要 chatId、cardId、state（物件）"));
                }
                if state.to_string().len() > 65_536 {
                    return Some( err("widget state 上限 64KB"));
                }
                let mut found = false;
                {
                    let mut store = self.store.lock_recover();
                    if let Some(chat) = store.db.chats.iter_mut().find(|c| c.id == chat_id) {
                        for card in chat.messages.iter_mut()
                            .filter_map(|m| m.card.as_mut())
                            .filter(|card| card["id"].as_str() == Some(&card_id)
                                && card["type"].as_str() == Some("widget"))
                        {
                            card["state"] = state.clone();
                            found = true;
                        }
                    }
                    if found {
                        store.save();
                    }
                }
                if found {
                    ok(json!({"ok": true}))
                } else {
                    err("找不到 widget 卡片")
                }
            }),
            _ => None,
        }
    }

    /// approvals / activity / self-improve（Phase2 自 handle_api 抽出，arm 本體逐字搬移）
    pub(super) fn api_approvals_activity(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        if let Some(r) = self.api_approvals_activity_a(ctx) { return Some(r); }
        if let Some(r) = self.api_approvals_activity_b(ctx) { return Some(r); }
        None
    }

    /// Phase5：api_approvals_activity 分組 1/2（arm 逐字搬移，順序不變）
    fn api_approvals_activity_a(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let body = &ctx.body;
        let err = api_err;
        let ok = api_ok;
        match (ctx.req.method.as_str(), ctx.seg) {
            ("GET", ["api", "approvals"]) => Some({
                let store = self.store.lock_recover();
                ok(json!({
                    "pending": self.pending_helps.lock_recover().values().cloned().collect::<Vec<_>>(),
                    "history": store.db.approval_history.iter().take(100).cloned().collect::<Vec<_>>(),
                    "historyCount": store.db.approval_history.len(),
                    "alwaysAllow": store.db.always_allow,
                }))
            }),
            ("POST", ["api", "approvals", "history", "clear"]) => Some({
                // 清除核准歷史需明確確認，清除後留一筆紀錄（不可默默清）
                if body["confirm"].as_str() != Some("CLEAR") {
                    return Some( err("清除核准歷史需要輸入 CLEAR 確認（清除後會留一筆清除紀錄）"));
                }
                let mut store = self.store.lock_recover();
                let n = store.clear_approval_history("settings");
                store.log_activity("approval", &format!("清除核准歷史 {} 筆（留清除紀錄）", n));
                store.save();
                ok(json!({"ok":true,"cleared":n,
                          "history":store.db.approval_history}))
            }),
            ("POST", ["api", "approvals", "always-allow", "revoke"]) => Some({
                let key = body["id"].as_str().or_else(|| body["scope"].as_str())
                    .unwrap_or("").to_string();
                if key.is_empty() { return Some( err("需要 id 或 scope")); }
                let (revoked, always_allow) = {
                    let mut store = self.store.lock_recover();
                    let revoked = store.revoke_always_allow(&key);
                    if revoked {
                        store.record_approval("撤銷 Always allow", &key,
                            "revoked", "settings", &key, "");
                        store.log_activity("approval", &format!("撤銷 Always allow：{}", key));
                    }
                    store.save();
                    (revoked, store.db.always_allow.clone())
                };
                if revoked {
                    self.permission_event_notify("撤銷 Always allow", &key);
                }
                ok(json!({"ok":true,"revoked":revoked,
                          "alwaysAllow":always_allow}))
            }),
            ("GET", ["api", "activity"]) => Some({
                let store=self.store.lock_recover();
                ok(json!({"activity":store.db.activity,"subagents":store.db.subagents,
                          "approvalHistory":store.db.approval_history.iter().take(50).cloned().collect::<Vec<_>>(),
                          "alwaysAllow":store.db.always_allow,
                          "schedules":store.db.schedules.iter().map(schedule_value_summary).collect::<Vec<_>>(),"inbox":store.db.inbox.iter().take(20).cloned().collect::<Vec<_>>(),
                          "notifications": self.recent_notifications.lock_recover().clone(),
                          "tracking": store.db.tracking.iter().map(|t| t.to_json(util::now_ms())).collect::<Vec<_>>()}))
            }),
            _ => None,
        }
    }

    /// Phase5：api_approvals_activity 分組 2/2（arm 逐字搬移，順序不變）
    fn api_approvals_activity_b(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let body = &ctx.body;
        let err = api_err;
        let ok = api_ok;
        match (ctx.req.method.as_str(), ctx.seg) {
            ("POST", ["api", "activity", "stop"]) => Some({
                let chat_id=body["chatId"].as_str().unwrap_or("");
                let sub_id=body["subagentId"].as_str().unwrap_or("");
                if !chat_id.is_empty() {
                    if let Some(s)=self.sessions.lock_recover().get(chat_id){ let _=s.abort(); }
                }
                if !sub_id.is_empty() {
                    return Some( ok(self.stop_subagent(sub_id)));
                }
                ok(json!({"ok":true}))
            }),
            ("GET", ["api", "self-improve"]) => Some(ok(self.self_improve_json())),
            ("POST", ["api", "self-improve", "run"]) => Some({
                let report = self.run_self_improve(true);
                ok(report)
            }),
            ("PUT", ["api", "self-improve", "settings"])
            | ("POST", ["api", "self-improve", "settings"]) => Some({
                match self.save_v08_settings(&body) {
                    Ok(v) => ok(v),
                    Err(e) => err(&e),
                }
            }),
            ("GET", ["api", "self-improve", "notes"]) => Some({
                let content = effects::read_string(self.home.join("memory/NOTES.md"))
                    .unwrap_or_default();
                ok(json!({"ok":true,"path":"memory/NOTES.md","content":content}))
            }),
            _ => None,
        }
    }
}

/// Phase3 深度攤平：逐項權限值只能是 allow/ask/deny，回第一個違規訊息。
fn validate_permissions(p: &Value) -> Option<String> {
    for group in ["connectors", "websites", "spaces", "schedules"] {
        if let Some(obj) = p[group].as_object() {
            for (k, v) in obj {
                if !["allow", "ask", "deny"].contains(&v.as_str().unwrap_or("")) {
                    return Some(format!("權限 {}/{} 只能是 allow/ask/deny", group, k));
                }
            }
        }
    }
    None
}


impl App {
    /// Phase3 深度攤平：PUT config / onboarding arm 本體抽出。
    fn api_put_config(&self, ctx: &ApiCtx) -> Response {
        let seg = ctx.seg;
        let body = &ctx.body;
        let err = api_err;
        let ok = api_ok;
        // 主 server 綁定位址：只允許 0.0.0.0（區網可達，預設）或
        // 127.0.0.1（只限本機）；不合法整筆拒絕，不靜默忽略，
        // 免得使用者以為已收回本機、實際仍區網可達。重啟生效。
        if let Some(v) = body.get("bindAddr") {
            match v.as_str().and_then(crate::http::normalize_bind_addr) {
                Some(_) => {}
                None => return err("綁定位址只允許 0.0.0.0（區網可達）或 127.0.0.1（只限本機）"),
            }
        }
        if let Err(e) = self.save_browser_permissions(&body) {
            return err(&e);
        }
        {
            let mut store = self.store.lock_recover();
            {
                let cfg = &mut store.db.config;
                if let Some(v) = body["deepPattern"].as_str() { cfg.deep_pattern = v.into(); }
                if let Some(v) = body["fastPattern"].as_str() { cfg.fast_pattern = v.into(); }
                if let Some(v) = body["thinking"].as_str() { cfg.thinking = v.into(); }
                if let Some(v) = body["timezoneOffsetMinutes"].as_i64() { cfg.timezone_offset_minutes = v; }
                if let Some(v) = body["timezoneName"].as_str() {
                    if crate::v11::valid_zone(v) {
                        cfg.timezone_name = v.into();
                        cfg.timezone_offset_minutes =
                            crate::v11::offset_at(v, util::now_ms()).0;
                    }
                }
                if let Some(v) = body["piPath"].as_str() { cfg.pi_path = v.into(); }
                if let Some(v) = body["bindAddr"].as_str()
                    .and_then(crate::http::normalize_bind_addr) { cfg.bind_addr = v; }
                if let Some(v) = body["feedPrompt"].as_str() { cfg.feed_prompt = v.into(); }
                if let Some(v) = body["accent"].as_str() { cfg.accent = v.into(); }
                if let Some(v) = body["language"].as_str() {
                    if ["zh-TW", "en"].contains(&v) { cfg.language = v.into(); }
                }
                if let Some(v) = body["proactiveEnabled"].as_bool() { cfg.proactive_enabled = v; }
                if let Some(v) = body["proactiveFrequency"].as_str() { cfg.proactive_frequency = v.into(); }
                if let Some(v) = body["proactiveTopics"].as_str() { cfg.proactive_topics = v.into(); }
                // v0.24.14 主動提醒：開關/每日上限（0–20）/冷卻小時（1–720）/逐類開關
                if let Some(v) = body["reminderEnabled"].as_bool() { cfg.reminder_enabled = v; }
                if let Some(v) = body["reminderDailyCap"].as_i64() {
                    cfg.reminder_daily_cap = v.clamp(0, 20);
                }
                if let Some(v) = body["reminderCategoryCap"].as_i64() {
                    cfg.reminder_category_cap = v.clamp(0, 20);
                }
                if let Some(v) = body["reminderCooldownHours"].as_i64() {
                    cfg.reminder_cooldown_hours = v.clamp(1, 720);
                }
                if let Some(obj) = body["reminderCategories"].as_object() {
                    for (k, v) in obj.iter().filter(|(k, _)| {
                        ["due", "open", "commitment"].contains(&k.as_str())
                    }) {
                        if let Some(b) = v.as_bool() {
                            cfg.reminder_categories.insert(k.clone(), b);
                        }
                    }
                }
                if let Some(v) = body["quietHours"].as_str() { cfg.quiet_hours = v.into(); }
                if let Some(v) = body["notifications"].as_bool() { cfg.notifications = v; }
                if let Some(v) = body["permissionNotifications"].as_bool() { cfg.permission_notifications = v; }
                if let Some(v) = body["localApproval"].as_bool() { cfg.local_approval = v; }
                if let Some(v) = body["autoScrollFollow"].as_bool() { cfg.auto_scroll_follow = v; }
                if let Some(obj) = body["notifyCategories"].as_object() {
                    for (k, v) in obj.iter().filter(|(k, _)| {
                        ["approval","schedule","patrol","feed","ideas","update","system"]
                            .contains(&k.as_str())
                    }) {
                        if let Some(b) = v.as_bool() {
                            cfg.notify_categories.insert(k.clone(), b);
                        }
                    }
                }
                if let Some(v) = body["tabOrder"].as_array() { cfg.tab_order = v.iter().filter_map(|x|x.as_str().map(|t|t.to_string())).collect(); }
                if let Some(obj) = body["advancedFeatures"].as_object() {
                    for (k, v) in obj.iter().filter(|(k, _)| {
                        ["feedIdeas","workflowEditor","notifyChannels","manualModelMode","databases"]
                            .contains(&k.as_str())
                    }) {
                        if let Some(b) = v.as_bool() {
                            cfg.advanced_features.insert(k.clone(), b);
                        }
                    }
                }
                if seg == ["api", "onboarding"] {
                    cfg.onboarded = true;
                }
            }
            // 身分欄位走同一套驗證（錯誤時忽略該欄位，細節由 /api/identity 回報）
            let _ = store.apply_identity(
                body["assistantName"].as_str(), body["assistantEmoji"].as_str(),
                body["personality"].as_str(), body["theme"].as_str(),
            );
            store.save();
        }
        // 身分欄位（onboarding/設定同步走這條）變更即時推播，免重整
        if ["assistantName", "assistantEmoji", "personality", "theme"]
            .iter().any(|k| body.get(k).is_some()) {
            self.broadcast_identity();
        }
        // piPath 可能變了，重新偵測
        let pi_path = self.store.lock_recover().db.config.pi_path.clone();
        *self.pi_info.lock_recover() = pi::find_pi(&pi_path);
        ok(self.status_json())
    }
}