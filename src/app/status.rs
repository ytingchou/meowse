//! app::status — 狀態聚合 / 通知 / 桌面常駐接線 / 模型與路由。
//! 自 src/app.rs 機械式拆出（v0.23.1）：方法本體逐字搬移，
//! 私有方法改 pub(super) 供 app 子模組互呼，行為不變。

#[allow(unused_imports)]
use super::*;

impl App {
    pub(super) fn refresh_models_async(self: &Arc<Self>) {
        if self.demo {
            // DEMO 模式提供假模型清單，明確標示 fake
            *self.models.lock().unwrap_or_else(|e| e.into_inner()) = vec![
                json!({"provider":"demo","id":"demo-opus-5.5","name":"DEMO Opus 5.5（假）"}),
                json!({"provider":"demo","id":"demo-sonnet-5.5","name":"DEMO Sonnet 5.5（假）"}),
            ];
            return;
        }
        let app = self.clone();
        std::thread::spawn(move || {
            let path = app.pi_info.lock().unwrap_or_else(|e| e.into_inner()).path.clone();
            match pi::probe_models(&path, &app.home) {
                Ok(models) => {
                    *app.models.lock().unwrap_or_else(|e| e.into_inner()) = models;
                    *app.models_error.lock().unwrap_or_else(|e| e.into_inner()) = String::new();
                }
                Err(e) => {
                    *app.models_error.lock().unwrap_or_else(|e| e.into_inner()) = e;
                }
            }
        });
    }

    pub(super) fn broadcast(&self, chat_id: &str, v: Value) {
        if v["type"].as_str() == Some("notify") {
            // v0.14 toast 合併/去重：同訊息 30 秒內只跳一次，歷史計數
            // 合併（失敗類訊息 5 分鐘窗，避免洗版）；歷史帶類別/等級/
            // chatId 供 Activity 查核與點擊直達
            let message = v["message"].as_str().unwrap_or("").to_string();
            let category = v["category"].as_str().unwrap_or("system").to_string();
            let level = crate::v14::notify_level(&category, &category, &message);
            let window = crate::v14::coalesce_window_ms(level, &message);
            let now = util::now_ms();
            let key = format!("toast|{}", message);
            let duplicate = {
                let mut seen = self.notify_seen.lock().unwrap_or_else(|e| e.into_inner());
                // v0.21.2 soak：去重表只留合併窗內（最長 5 分鐘），unique 標題不再無界累積
                seen.retain(|_, (first, _)| now - *first < 5 * 60_000);
                match seen.get_mut(&key) {
                    Some((first, count)) if now - *first < window => {
                        *count += 1;
                        true
                    }
                    _ => {
                        seen.insert(key, (now, 1));
                        false
                    }
                }
            };
            {
                let mut notes = self.recent_notifications.lock().unwrap_or_else(|e| e.into_inner());
                if duplicate {
                    if let Some(n) = notes.iter_mut().find(|n| n["message"] == message) {
                        let c = n["count"].as_i64().unwrap_or(1) + 1;
                        n["count"] = json!(c);
                        n["ts"] = json!(now);
                    }
                } else {
                    notes.insert(0, json!({"ts": now,
                        "message": message,
                        "level": v["level"].as_str().unwrap_or("info"),
                        "category": category,
                        "notifyLevel": level,
                        "chatId": v["chatId"].as_str().unwrap_or(chat_id),
                        "count": 1}));
                    notes.truncate(50);
                }
            }
            if duplicate {
                return; // 已合併，不再跳 toast
            }
        }
        let s = v.to_string();
        // v0.20.1 路由：全域事件（chat_id="*"）送所有訂閱者；對話事件送
        // 該對話訂閱者與全域訂閱者。token 輪替含新主 token，只送本機
        // loopback 訂閱，絕不送 LAN 裝置。佇列滿（慢訂閱）即斷開該訂閱。
        let local_only = v["type"].as_str() == Some("token-rotated");
        let mut subs = self.subs.lock().unwrap_or_else(|e| e.into_inner());
        subs.retain(|(cid, tx, local, alive)| {
            if !alive.load(std::sync::atomic::Ordering::SeqCst) {
                return false;
            }
            if local_only && !local {
                return true;
            }
            if sse_route_matches(cid, chat_id) {
                tx.try_send(s.clone()).is_ok()
            } else {
                true
            }
        });
    }

    pub(super) fn routing(&self) -> Value {
        let models = self.models.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let cfg = self.store.lock().unwrap_or_else(|e| e.into_inner()).db.config.clone();
        let pick = |pattern: &str| -> Value {
            match util::match_model(&models, pattern) {
                Some((i, reason)) => {
                    let m = &models[i];
                    json!({"provider": m["provider"], "id": m["id"], "name": m["name"], "reason": reason})
                }
                None => json!(null),
            }
        };
        json!({
            "deep": pick(&cfg.deep_pattern),
            "fast": pick(&cfg.fast_pattern),
            "deepPattern": cfg.deep_pattern,
            "fastPattern": cfg.fast_pattern,
            "thinking": cfg.thinking,
        })
    }

    /// 依 mode 選模型：回傳 (provider, id, 顯示名, 理由)
    pub(super) fn resolve_model(&self, mode: &str, text: &str) -> (String, String, String, String) {
        let (deep, reason) = match mode {
            "deep" => (true, "使用者手動選 deep".to_string()),
            "fast" => (false, "使用者手動選 fast".to_string()),
            _ => util::classify(text),
        };
        let cfg = self.store.lock().unwrap_or_else(|e| e.into_inner()).db.config.clone();
        let pattern = if deep { &cfg.deep_pattern } else { &cfg.fast_pattern };
        let models = self.models.lock().unwrap_or_else(|e| e.into_inner()).clone();
        match util::match_model(&models, pattern) {
            Some((i, mreason)) => {
                let m = &models[i];
                (
                    m["provider"].as_str().unwrap_or("").to_string(),
                    m["id"].as_str().unwrap_or("").to_string(),
                    m["name"].as_str().unwrap_or(m["id"].as_str().unwrap_or("")).to_string(),
                    format!("{}；{}", reason, mreason),
                )
            }
            None => (String::new(), String::new(), "Pi 預設模型".into(), format!("{}；尚無模型清單，用 Pi 預設", reason)),
        }
    }

    pub fn set_api_base(&self, base: String) {
        *self.api_base.lock().unwrap_or_else(|e| e.into_inner()) = base;
    }

    /// v0.7 main 啟動桌面常駐後 attach：待核准數同步進匣 tooltip/選單，
    /// 並把 desktop.json 的 proactivePaused 同步進 shared.paused。
    pub fn attach_desktop(&self, shared: Arc<desktop::DesktopShared>) {
        shared.paused.store(
            desktop::load_settings(&self.home).proactive_paused,
            std::sync::atomic::Ordering::SeqCst,
        );
        *self.desktop_shared.lock().unwrap_or_else(|e| e.into_inner()) = Some(shared);
        self.sync_desktop_pending();
    }

    /// 待核准數寫入 DesktopShared.pending（匣顯示）；未 attach 時 no-op。
    pub(super) fn sync_desktop_pending(&self) {
        let n = self.pending_helps.lock().unwrap_or_else(|e| e.into_inner()).len();
        if let Some(shared) = self.desktop_shared.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            shared.pending.store(n, std::sync::atomic::Ordering::SeqCst);
            shared.write_status_file();
        }
        self.publish_status();
    }

    /// v0.14 服務狀態聚合（/api/status 的 service 段 + 狀態列 headline）：
    /// 服務/supervisor/健康/版本/更新/核准數/子代理/排程/巡邏一次給齊。
    pub(super) fn service_status_json(&self) -> Value {
        // H4：不 clone 全部排程（含 run_history）——只需要在鎖內
        // 依 running id 計數/判 patrol
        let running_ids = self.sched_running.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let (subagents_running, unread, schedules_running, patrol_running, save_error, pending_plain) = {
            let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            let mut schedules_running = 0usize;
            let mut patrol_running = false;
            for id in &running_ids {
                match store.db.schedules.iter().find(|s| &s.id == id) {
                    Some(s) if schedule_category(s) == "patrol" => patrol_running = true,
                    _ => schedules_running += 1,
                }
            }
            (
                store.db.subagents.iter().filter(|s| s.status == "running").count(),
                store.db.inbox.iter().filter(|i| !i.read).count(),
                schedules_running,
                patrol_running,
                store.last_save_error(),
                store.db.connections.iter()
                    .filter(|c| c["secret"].as_str().map(|s| !s.is_empty()).unwrap_or(false)).count(),
            )
        };
        let supervisor = crate::v14::load_supervisor_state(&self.home);
        let supervised = crate::v14::is_supervised();
        // 子程序活著時服務就是 running；supervisor 狀態檔的 backoff/
        // circuit-open 只會在子程序不在時出現，但若狀態檔顯示那些狀態
        // 且子程序 pid 不是我們，誠實呈現（例如剛被拉起、狀態未更新）。
        let service_state = match &supervisor {
            Some(s) if (s.state == "circuit-open" || s.state == "stopped")
                && s.child_pid != std::process::id() => s.state.clone(),
            Some(s) if (s.state == "backoff" || s.state == "restarting")
                && s.child_pid != std::process::id()
                && util::now_ms() - s.updated_at < 120_000 => s.state.clone(),
            _ => "running".to_string(),
        };
        let update = self.update_status_json();
        // v0.15 降級狀態（A-10）：DEMO/vault 鎖定/自動備份密碼失效/MCP 錯誤
        let mut degraded: Vec<String> = Vec::new();
        if self.demo { degraded.push("DEMO 模式（非真 Pi）".into()); }
        if crate::v12::vault_exists(&self.home)
            && self.vault.lock().unwrap_or_else(|e| e.into_inner()).is_none() {
            degraded.push("憑證庫未解鎖".into());
        }
        {
            let v11 = crate::v11::load_v11_settings(&self.home);
            if v11.backup.auto_enabled
                && self.backup_passphrase.lock().unwrap_or_else(|e| e.into_inner()).is_none() {
                degraded.push("自動備份密碼未設定（重啟後需重輸）".into());
            }
        }
        for name in self.mcp.degraded_servers() {
            degraded.push(format!("MCP {} 連線錯誤", name));
        }
        {
            if pending_plain > 0 {
                degraded.push(format!(
                    "{} 條 Network 連線密鑰仍為明文（建立/解鎖憑證庫後自動遷移加密）", pending_plain));
            }
        }
        let pending_approvals = self.pending_helps.lock().unwrap_or_else(|e| e.into_inner()).len();
        let inputs = crate::v14::StatusInputs {
            pending_approvals,
            service_state: service_state.clone(),
            supervised,
            update_available: update["updateAvailable"].as_bool().unwrap_or(false),
            update_latest: update["lastLatest"].as_str().unwrap_or("").to_string(),
            update_downloaded: update["downloaded"].as_bool().unwrap_or(false),
            pending_restart: update["pendingRestart"].as_bool().unwrap_or(false),
            subagents_running,
            schedules_running,
            patrol_running,
            chats_running: self.streams.lock().unwrap_or_else(|e| e.into_inner()).values()
                .filter(|b| b.running).count(),
        };
        json!({
            "state": service_state,
            "supervised": supervised,
            "supervisor": supervisor.as_ref().map(|s| serde_json::to_value(s).unwrap_or(json!({}))).unwrap_or_else(|| json!({"enabled": false, "state": "unknown", "note": "尚無 supervisor 狀態檔（--no-supervisor 啟動或尚未以 supervisor 模式啟動過）"})),
            "health": {
                "ok": true,
                "version": VERSION,
                "startedAt": self.started_at,
                "uptimeMs": (util::now_ms() - self.started_at).max(0),
                "demo": self.demo,
                "piFound": self.pi_info.lock().unwrap_or_else(|e| e.into_inner()).found,
            },
            "version": VERSION,
            "update": update,
            "pendingApprovals": pending_approvals,
            "subagentsRunning": subagents_running,
            "chatsRunning": inputs.chats_running,
            "schedulesRunning": schedules_running,
            "patrolRunning": patrol_running,
            "unreadInbox": unread,
            "sseSubscribers": self.subs.lock().unwrap_or_else(|e| e.into_inner()).iter()
                .filter(|(_, _, _, a)| a.load(std::sync::atomic::Ordering::SeqCst)).count(),
            "streamBuffers": self.streams.lock().unwrap_or_else(|e| e.into_inner()).len(),
            "saveError": save_error.clone().unwrap_or_default(),
            "degraded": degraded,
            "headline": match &save_error {
                // v0.15 寫入失敗是最高優先警示（磁碟滿等），不假裝正常
                Some(e) => json!({"kind":"save-error","label":"⚠️ 資料寫入失敗",
                    "detail": format!("最近一次存檔未落盤：{}。請檢查磁碟空間/權限，修復前新資料可能遺失。", e)}),
                None if !degraded.is_empty()
                    && crate::v14::headline(&inputs)["kind"] == "idle" => json!({
                    "kind":"degraded","label":format!("⚠️ {}", degraded[0]),
                    "detail": degraded.join("；")}),
                None => crate::v14::headline(&inputs),
            },
        })
    }

    /// v0.14 狀態變化推送：headline 變化才 SSE 廣播 {type:"status"} 並同步
    /// 匣 tooltip；重要變化（重啟中/離線/有新版等）另送桌面+ntfy 通知
    /// （免打擾/總開關由 desktop_notify 既有閘門處理，核准不重複通知）。
    pub(super) fn publish_status(&self) {
        let service = self.service_status_json();
        let headline = &service["headline"];
        let key = format!("{}:{}", headline["kind"].as_str().unwrap_or(""),
            headline["label"].as_str().unwrap_or(""));
        let (changed, first) = {
            let mut last = self.last_headline_key.lock().unwrap_or_else(|e| e.into_inner());
            if *last == key {
                (false, false)
            } else {
                let first = last.is_empty();
                *last = key;
                (true, first)
            }
        };
        if let Some(shared) = self.desktop_shared.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            shared.set_status_line(headline["label"].as_str().unwrap_or("").to_string());
        }
        if !changed {
            return;
        }
        self.broadcast("*", json!({"type": "status", "service": service.clone()}));
        let kind = headline["kind"].as_str().unwrap_or("");
        if !first && crate::v14::headline_is_important(kind) {
            self.desktop_notify(
                headline["label"].as_str().unwrap_or("Meowse 狀態變化"),
                headline["detail"].as_str().unwrap_or(""),
                NotifyKind::Info, false, "service");
        }
    }

    /// v0.14 權限事件整合：Always allow 建立/撤銷、逐項權限變更進
    /// Activity（呼叫端已寫）＋通知（permissionNotifications 可關；
    /// 免打擾/總開關由 desktop_notify 閘門處理）。
    pub(super) fn permission_event_notify(&self, title: &str, body: &str) {
        let enabled = self.store.lock().unwrap_or_else(|e| e.into_inner()).db.config.permission_notifications;
        if enabled {
            self.desktop_notify(title, body, NotifyKind::Info, false, "permissions");
        }
        self.publish_status();
    }

    /// v0.15 中斷回復：重啟後 workflow/子代理不卡 running、核准卡不消失。
    /// 子代理/workflow run 標 interrupted（可由使用者重跑）；上次未決的
    /// 核准卡（pending-helps.json 持久化）標過期、寫核准歷史、進 Inbox。
    pub(super) fn recover_interrupted_work(&self) {
        let mut notes: Vec<(String, String)> = Vec::new();
        {
            let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            let mut changed = false;
            for sa in store.db.subagents.iter_mut() {
                if sa.status == "running" {
                    sa.status = "interrupted".into();
                    sa.finished_at = Some(util::now_ms());
                    if sa.result.is_empty() {
                        sa.result = "服務重啟時中斷，未完成。可重新派工。".into();
                    }
                    notes.push((
                        "子任務因重啟中斷".into(),
                        format!("任務「{}」在服務重啟時中斷，尚未完成；到活動頁按「重跑」可重新執行。", sa.task),
                    ));
                    changed = true;
                }
            }
            // v0.22 未完成回合：重啟前 running 的對話誠實標 interrupted
            for c in store.db.chats.iter_mut() {
                if c.turn_state == "running" {
                    c.turn_state = "interrupted".into();
                    notes.push((
                        "對話回合因重啟中斷".into(),
                        format!("「{}」有一輪在服務重啟時未完成，已標記中斷；回到該對話可一鍵繼續，不會自動重送。", c.title),
                    ));
                    changed = true;
                }
            }
            // 未決核准卡過期
            let helps_path = self.home.join("pending-helps.json");
            if let Ok(text) = std::fs::read_to_string(&helps_path) {
                if let Ok(list) = serde_json::from_str::<Vec<Value>>(&text) {
                    for h in &list {
                        let title = h["title"].as_str().unwrap_or("核准").to_string();
                        let message = h["message"].as_str().unwrap_or("").to_string();
                        store.record_approval(
                            &title, &message, "interrupted",
                            h["source"].as_str().unwrap_or(""),
                            h["scope"].as_str().unwrap_or(""),
                            h["chatId"].as_str().unwrap_or(""),
                        );
                        notes.push((
                            "核准卡因重啟過期".into(),
                            format!("「{}」在服務重啟時尚未決定，已標過期並記入核准歷史；需要時請重新觸發。", title),
                        ));
                        changed = true;
                    }
                }
                let _ = std::fs::remove_file(&helps_path);
            }
            for (title, body) in &notes {
                store.log_activity("interrupted-recovery", title);
                store.db.inbox.insert(0, InboxItem {
                    id: util::new_id("inbox"),
                    title: title.clone(),
                    body: body.clone(),
                    source: "interrupted-recovery".into(),
                    read: false,
                    ts: util::now_ms(),
                });
            }
            if changed {
                store.save();
            }
        }
        // workflow runs
        let mut wf = crate::v12::load_workflows(&self.home);
        let mut wf_changed = false;
        for run in wf.runs.iter_mut() {
            if run.status == "running" || run.status == "waiting-approval" {
                run.status = "interrupted".into();
                run.finished_at = Some(util::now_ms());
                for (_, st) in run.step_states.iter_mut() {
                    if st["status"].as_str() == Some("running") {
                        st["status"] = json!("interrupted");
                        st["error"] = json!("服務重啟時中斷");
                    }
                }
                notes.push((
                    "Workflow 因重啟中斷".into(),
                    format!("「{}」在服務重啟時中斷，重啟時中斷了，尚未完成；需要時可重新執行。", run.name),
                ));
                wf_changed = true;
            }
        }
        if wf_changed {
            let _ = crate::v12::save_workflows(&self.home, &wf);
            let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            for (title, body) in notes.iter().skip(notes.len().saturating_sub(1)) {
                let _ = (title, body);
            }
            store.log_activity("interrupted-recovery", "Workflow 中斷回復");
            store.save();
        }
        for (title, body) in &notes {
            self.desktop_notify(title, body, NotifyKind::Info, false, "interrupted-recovery");
        }
    }

    /// v0.15 未決核准卡持久化（重啟回復用；決策後移除）
    pub(super) fn persist_pending_helps(&self) {
        let list: Vec<Value> = self.pending_helps.lock().unwrap_or_else(|e| e.into_inner()).values().cloned().collect();
        let path = self.home.join("pending-helps.json");
        if list.is_empty() {
            let _ = std::fs::remove_file(&path);
        } else if let Ok(text) = serde_json::to_string(&list) {
            let _ = util::atomic_write(&path, text.as_bytes());
        }
    }

    /// v0.14 啟動時消費 supervisor 事件佇列 + 確認待確認更新。
    /// 重啟後狀態回復沿用既有機制（check_missed_schedules 的 missed/
    /// 中斷 run、草稿持久化），這裡只負責事件落地與通知。
    pub(super) fn consume_service_events(self: &Arc<Self>) {
        // v0.15 A-4 更新確認延後到健康：pending.to == 目前版本只代表
        // 新版啟動了，不代表健康。存活滿健康期（預設 60 秒，與
        // supervisor healthy_ms 對齊）才清除 pending 並確認；健康期內
        // 崩潰 pending 還在，supervisor 仍可回退舊版。
        // 降版相容性明說：回退 binary 不回退資料，新版寫入的新欄位
        // 舊版以 serde default 忽略，可能遺失新版期間的部分狀態。
        if let Some(p) = crate::v14::load_pending_update(&self.home) {
            if p.to_version == VERSION {
                let app = self.clone();
                std::thread::spawn(move || {
                    let healthy_ms: u64 = std::env::var("MEOWSE_UPDATE_HEALTHY_MS")
                        .ok().and_then(|v| v.parse().ok()).unwrap_or(60_000);
                    std::thread::sleep(Duration::from_millis(healthy_ms));
                    // 期間若 pending 已被回退流程處理，不重複確認
                    match crate::v14::load_pending_update(&app.home) {
                        Some(cur) if cur.to_version == VERSION => {}
                        _ => return,
                    }
                    crate::v14::clear_pending_update(&app.home);
                    let mut s = crate::v10::load_update_settings(&app.home);
                    s.last_applied_version = p.to_version.clone();
                    if s.downloaded_version == p.to_version {
                        s.downloaded_version = String::new();
                        s.downloaded_at = 0;
                    }
                    s.last_error = String::new();
                    let _ = crate::v10::save_update_settings(&app.home, &s);
                    let title = format!("Meowse 已更新到 v{}", p.to_version);
                    let body = format!(
                        "新版 v{} 已存活滿健康期並確認（舊版 v{}，備份 {}）。",
                        p.to_version, p.from_version, p.backup_path);
                    {
                        let mut store = app.store.lock().unwrap_or_else(|e| e.into_inner());
                        store.log_activity("update-confirmed", &title);
                        store.db.inbox.insert(0, InboxItem {
                            id: util::new_id("inbox"),
                            title: title.clone(), body: body.clone(),
                            source: "update-confirmed".into(),
                            read: false, ts: util::now_ms(),
                        });
                        store.save();
                    }
                    app.desktop_notify(&title, &body, NotifyKind::Info, false, "service");
                    app.publish_status();
                });
            }
            // attempted 且版本回到 from：supervisor 已回退並留事件，不重複
            // 未 attempted 且版本 == from：已套用待重啟，保留 pending
        }
        let events = crate::v14::take_service_events(&self.home);
        if events.is_empty() {
            return;
        }
        let mut notes: Vec<(String, String)> = Vec::new();
        {
            let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            for ev in &events {
                let title = ev["title"].as_str().unwrap_or("服務事件").to_string();
                let body = ev["body"].as_str().unwrap_or("").to_string();
                let kind = ev["kind"].as_str().unwrap_or("service").to_string();
                store.log_activity(&kind, &title);
                store.db.inbox.insert(0, InboxItem {
                    id: util::new_id("inbox"),
                    title: title.clone(),
                    body: body.clone(),
                    source: kind,
                    read: false,
                    ts: ev["ts"].as_i64().unwrap_or_else(util::now_ms),
                });
                notes.push((title, body));
            }
            store.save();
        }
        for (title, body) in notes {
            // 已落 Inbox，通知被抑制時不重複落 Inbox
            self.desktop_notify(&title, &body, NotifyKind::Info, false, "service");
        }
    }

    /// v0.7 原生通知鉤子：核准卡建立/排程結果/巡邏變化呼叫。
    /// Suppressed/Unavailable 時落 Inbox（inbox_on_miss=false 表示呼叫端
    /// 已把結果落 Inbox，避免重複）；回傳 outcome 說明供 log/Activity 查核。
    /// v0.11 ntfy 推送（背景執行緒，不阻塞呼叫端；結果寫回設定 last_status）
    pub(super) fn ntfy_dispatch(&self, title: &str, body: &str, kind: NotifyKind, source: &str) {
        let settings = crate::v11::load_v11_settings(&self.home);
        let event = match kind {
            NotifyKind::Approval => "approval",
            _ => {
                if source.contains("patrol") || source.contains("proactive") {
                    "patrol"
                } else {
                    "schedule"
                }
            }
        };
        let (quiet_hours, offset, notifications_on) = {
            let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            (
                store.db.config.quiet_hours.clone(),
                crate::v11::offset_at(&store.db.config.timezone_name, util::now_ms()).0,
                store.db.config.notifications,
            )
        };
        // v0.14 通知總開關同時管 ntfy（先前只管桌面通知）；服務/更新/
        // 權限事件歸入 schedule 事件類，既有 ntfy 事件設定直接生效
        if !notifications_on {
            return;
        }
        let in_quiet = in_quiet_hours(&quiet_hours, util::now_ms(), offset);
        if let Err(reason) = crate::v11::ntfy_should_send(&settings.ntfy, event, in_quiet) {
            // 未啟用/免打擾是正常狀態，不吵；只在啟用但設定錯誤時記錄
            if settings.ntfy.enabled && !reason.contains("免打擾") && !reason.contains("未開啟") {
                let mut s2 = crate::v11::load_v11_settings(&self.home);
                s2.ntfy.last_status = format!("未送出：{}", reason);
                let _ = crate::v11::save_v11_settings(&self.home, &s2);
            }
            return;
        }
        let priority = match event {
            "approval" => 5,
            "patrol" => 2,
            _ => 3,
        };
        let tags = match event {
            "approval" => "warning",
            "patrol" => "eyes",
            _ => "calendar",
        };
        let home = self.home.clone();
        let ntfy = settings.ntfy.clone();
        let title = title.to_string();
        let body = body.to_string();
        std::thread::spawn(move || {
            let result = crate::v11::ntfy_publish(&ntfy, &title, &body, priority, tags);
            let mut s2 = crate::v11::load_v11_settings(&home);
            match result {
                Ok(msg) => {
                    s2.ntfy.last_status = msg;
                    s2.ntfy.last_sent_at = util::now_ms();
                }
                Err(e) => {
                    s2.ntfy.last_status = format!("送出失敗：{}", e);
                }
            }
            let _ = crate::v11::save_v11_settings(&home, &s2);
        });
    }

    pub(super) fn desktop_notify(&self, title: &str, body: &str, kind: NotifyKind,
                      inbox_on_miss: bool, source: &str) -> String {
        // v0.14 精巧通知：逐類開關＋合併去重。關閉/合併時不打擾
        // （桌面/ntfy 都停），但 inbox_on_miss 仍落地累積可查；
        // quiet 類（巡邏/Feed/Ideas）本來就不走這裡打擾，路由表見
        // v14::notify_channels。免打擾由 desktop::notify 與 ntfy 閘門
        // 處理（interrupt 核准繞免打擾、尊重總開關）。
        let category = crate::v14::notify_category(source);
        let level = crate::v14::notify_level(category, source, title);
        let category_enabled = {
            let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            store.db.config.notify_categories.get(category).copied().unwrap_or(true)
                && (category != "system"
                    || source != "permissions"
                    || store.db.config.permission_notifications)
        };
        let now = util::now_ms();
        let window = crate::v14::coalesce_window_ms(level, title);
        let key = format!("{}|{}", source, title);
        let coalesced_count = {
            let mut seen = self.notify_seen.lock().unwrap_or_else(|e| e.into_inner());
            seen.retain(|_, (first, _)| now - *first < 5 * 60_000);
            match seen.get_mut(&key) {
                Some((first, count)) if now - *first < window => {
                    *count += 1;
                    Some(*count)
                }
                _ => {
                    seen.insert(key, (now, 1));
                    None
                }
            }
        };
        if !category_enabled || coalesced_count.is_some() {
            let desc = if !category_enabled {
                format!("通知類別「{}」已關閉，只累積 Inbox/徽章", category)
            } else {
                format!("同類通知已合併（窗內第 {} 次，不重複打擾）",
                    coalesced_count.unwrap_or(1))
            };
            if inbox_on_miss {
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                store.db.inbox.insert(0, InboxItem {
                    id: util::new_id("inbox"),
                    title: title.to_string(),
                    body: format!("{}\n\n（{}）", body, desc),
                    source: source.split(':').next().unwrap_or(source).to_string(),
                    read: false, ts: now,
                });
                store.save();
                drop(store);
                self.broadcast("*", json!({"type":"inbox"}));
            }
            return desc;
        }
        self.ntfy_dispatch(title, body, kind, source);
        let outcome = desktop::notify(&self.home, title, body, kind);
        let desc = outcome.describe();
        if inbox_on_miss && !matches!(outcome, NotifyOutcome::Delivered(_)) {
            let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            store.db.inbox.insert(0, InboxItem {
                id: util::new_id("inbox"),
                title: title.to_string(),
                body: format!("{}\n\n（{}）", body, desc),
                source: source.split(':').next().unwrap_or(source).to_string(),
                read: false, ts: util::now_ms(),
            });
            store.save();
            drop(store);
            self.broadcast("*", json!({"type":"inbox"}));
        }
        desc
    }

    pub(super) fn status_json(&self) -> Value {
        let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
        let today = util::date_key(util::now_ms(), store.db.config.timezone_offset_minutes);
        let day = store
            .db
            .usage_days
            .iter()
            .find(|d| d["date"].as_str() == Some(today.as_str()))
            .cloned()
            .unwrap_or(json!({"tokens":0,"cost":0.0,"costKnown":false}));
        let unread = store.db.inbox.iter().filter(|i| !i.read).count();
        let onboarded = store.db.config.onboarded;
        drop(store);
        json!({
            "version": VERSION,
            "demo": self.demo,
            "pi": self.pi_info.lock().unwrap_or_else(|e| e.into_inner()).to_json(),
            "models": self.models.lock().unwrap_or_else(|e| e.into_inner()).clone(),
            "modelsError": self.models_error.lock().unwrap_or_else(|e| e.into_inner()).clone(),
            "routing": self.routing(),
            "onboarded": onboarded,
            "home": self.home.display().to_string(),
            "usage": {"todayTokens": day["tokens"], "todayCost": day["cost"], "costKnown": day["costKnown"]},
            "unreadInbox": unread,
            "sseSubscribers": self.subs.lock().unwrap_or_else(|e| e.into_inner()).iter()
                .filter(|(_, _, _, a)| a.load(std::sync::atomic::Ordering::SeqCst)).count(),
            "streamBuffers": self.streams.lock().unwrap_or_else(|e| e.into_inner()).len(),
            "identity": self.store.lock().unwrap_or_else(|e| e.into_inner()).identity_json(),
            "pendingApprovals": self.pending_helps.lock().unwrap_or_else(|e| e.into_inner()).len(),
            // v0.14 服務聚合（supervisor/健康/更新/核准/子代理/排程/headline）
            "service": self.service_status_json(),
            "v12": {
                "vaultExists": crate::v12::vault_exists(&self.home),
                "vaultUnlocked": self.vault.lock().unwrap_or_else(|e| e.into_inner()).is_some(),
                "locked": *self.idle_locked.lock().unwrap_or_else(|e| e.into_inner()),
                "telegramRunning": *self.telegram_running.lock().unwrap_or_else(|e| e.into_inner()),
                "imageModels": crate::v12::image_capable_models(&self.models.lock().unwrap_or_else(|e| e.into_inner())),
            },
        })
    }

}
