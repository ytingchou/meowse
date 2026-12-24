//! app::schedule — 排程引擎、hook 觸發、自我改進排程與排程驗證。
//! 自 src/app.rs 機械式拆出（v0.23.1）：方法本體逐字搬移，
//! 私有方法改 pub(super) 供 app 子模組互呼，行為不變。

#[allow(unused_imports)]
use super::*;
use super::backup::sha1_hex;

/// v0.23.1 B2：排程 running 登記收斂到 execute_schedule_opts 入口 RAII。
/// 所有觸發路徑（定時/手動/agent/hook/解除阻擋/錯過補跑/中斷補跑/公開
/// execute_schedule）一律經此登記；Drop（含 panic unwind/early return）
/// 必清除，不殘留。已在執行中則 claim 失敗、第二份直接不跑（防重疊）。
struct SchedRunningGuard {
    app: Arc<App>,
    id: String,
}
impl SchedRunningGuard {
    fn claim(app: &Arc<App>, id: &str) -> Option<Self> {
        let mut running = app.sched_running.lock().unwrap_or_else(|e| e.into_inner());
        if running.iter().any(|x| x == id) {
            return None;
        }
        running.push(id.to_string());
        Some(Self { app: app.clone(), id: id.to_string() })
    }
}
impl Drop for SchedRunningGuard {
    fn drop(&mut self) {
        self.app.sched_running.lock().unwrap_or_else(|e| e.into_inner())
            .retain(|x| x != &self.id);
    }
}

impl App {
    /// v0.6：once 錯過補跑一次並標示遲到（不作廢）；週期排程跳下一次並記 missed
    pub(super) fn check_missed_schedules(self: &Arc<Self>) {
        // v0.8 中斷補跑：上次程序結束時仍 running 的 run 先標 interrupted，
        // 依 v08 設定補跑一次或誠實標示（不靜默消失）
        self.recover_interrupted_runs();
        let now = util::now_ms();
        let mut late_once: Vec<Schedule> = Vec::new();
        let mut missed_periodic = 0usize;
        {
            let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            let config_zone = store.db.config.timezone_name.clone();
            for s in store.db.schedules.iter_mut() {
                if !s.enabled { continue; }
                if let Some(next) = s.next_run {
                    if next < now - 60_000 {
                        s.missed += 1;
                        if s.kind == "once" {
                            s.enabled = false;
                            s.next_run = None;
                            s.last_run = Some(now);
                            late_once.push(s.clone());
                        } else if s.kind != "hook" {
                            let zone = effective_zone(s, &config_zone);
                            s.next_run = crate::v11::schedule_next_zone(&s.kind, &s.expr, now, &zone);
                            missed_periodic += 1;
                        }
                    }
                }
            }
            if !late_once.is_empty() || missed_periodic > 0 {
                store.db.inbox.insert(0, InboxItem {
                    id: util::new_id("inbox"),
                    title: "有排程在 Meowse 未執行期間錯過".into(),
                    body: format!("一次性排程 {} 個已補跑一次（結果標示遲到）{}；週期排程 {} 個已排到下一次（不連續補跑）。電腦關機期間排程不會執行。",
                        late_once.len(),
                        if late_once.is_empty() { String::new() } else {
                            format!("：{}", late_once.iter().map(|x| x.name.as_str()).collect::<Vec<_>>().join("、"))
                        },
                        missed_periodic),
                    source: "scheduler".into(), read: false, ts: now,
                });
                store.save();
            }
        }
        for sched in late_once {
            let app = self.clone();
            std::thread::spawn(move || app.execute_schedule_opts(&sched, true, false));
        }
    }

    pub fn scheduler_loop(self: Arc<Self>) {
        loop {
            std::thread::sleep(Duration::from_secs(15));
            // v0.14 狀態列定期校準（排程/巡邏/子代理起訖、更新狀態變化）
            self.publish_status();
            { let _ = self.sessions.lock().unwrap_or_else(|e| e.into_inner()).reap_idle(util::now_ms()); }
            let now = util::now_ms();
            // v0.7 匣「暫停主動」旗標（desktop.json proactivePaused）：暫停時
            // 不跑安靜回顧，主動類排程在 execute_schedule_opts 被 gate 跳過；
            // 使用者自己的排程與 hook 不受影響。
            let proactive_paused = desktop::load_settings(&self.home).proactive_paused;
            // v0.6 對話安靜後回顧（閒置 >4h、非免打擾、每日上限依 frequency）
            if !proactive_paused {
                let due = {
                    let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                    match store.quiet_review_due(now) {
                        Ok(()) => { store.mark_quiet_review(now); store.save(); true }
                        Err(_) => false,
                    }
                };
                if due {
                    let app = self.clone();
                    std::thread::spawn(move || app.run_quiet_review());
                }
            }
            // v0.10 每日版本檢查（可關；離線誠實記 lastError 不吵使用者，
            // 有新版才進 Inbox 一次/版）
            self.maybe_daily_update_check(now);
            // v0.11 時區 offset 同步（DST 換季後舊路徑的 date_key/免打擾跟上）
            {
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                let current = crate::v11::offset_at(&store.db.config.timezone_name, now).0;
                if store.db.config.timezone_offset_minutes != current {
                    store.db.config.timezone_offset_minutes = current;
                    store.save();
                }
            }
            self.maybe_auto_backup(now);
            self.v12_periodic(now);
            // v0.8 event hooks：file:/proc:/net: + window:/debounce: 前綴
            // （時間窗外不觸發也不更新基準；去抖動等狀態穩定才觸發）
            {
                let offset = self.store.lock().unwrap_or_else(|e| e.into_inner()).db.config.timezone_offset_minutes;
                let hooks: Vec<Schedule> = {
                    let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                    store.db.schedules.iter()
                        .filter(|x| x.enabled && x.kind == "hook").cloned().collect()
                };
                let mut fired: Vec<Schedule> = Vec::new();
                for sch in hooks {
                    let parsed = parse_hook_expr(&sch.expr);
                    if let Some((a, b)) = parsed.window {
                        if !in_time_window(now, offset, a, b) { continue; }
                    }
                    let state = if parsed.inner.starts_with("mcp:") {
                        self.connector_hook_state(&parsed.inner)
                    } else {
                        hook_state2(&self.home, &parsed.inner)
                    };
                    if state.is_empty() { continue; }
                    if sch.hook_state.is_empty() {
                        // 首次只建基準，不觸發
                        let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                        if let Some(x) = store.db.schedules.iter_mut().find(|x| x.id == sch.id) {
                            x.hook_state = state;
                        }
                        store.save();
                        continue;
                    }
                    if state == sch.hook_state {
                        // 保留 pending 紀錄的 last_fired（去抖動防連發跨觸發有效）
                        continue;
                    }
                    if !hook_should_fire(&parsed.inner, &sch.hook_state, &state) {
                        // 非目標轉換（如 proc 啟動、net 斷線）：更新基準不觸發
                        let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                        if let Some(x) = store.db.schedules.iter_mut().find(|x| x.id == sch.id) {
                            x.hook_state = state;
                        }
                        store.save();
                        self.hook_pending.lock().unwrap_or_else(|e| e.into_inner()).remove(&sch.id);
                        continue;
                    }
                    // 去抖動：狀態需穩定 debounce 秒才觸發；抖動中重置計時
                    let debounce_ms = parsed.debounce_secs as i64 * 1000;
                    let ready = {
                        let mut pending = self.hook_pending.lock().unwrap_or_else(|e| e.into_inner());
                        let entry = pending.entry(sch.id.clone())
                            .or_insert_with(|| (state.clone(), now, 0));
                        if entry.0 != state {
                            entry.0 = state.clone();
                            entry.1 = now;
                        }
                        hook_debounce_ready(entry.1, now, debounce_ms, entry.2)
                    };
                    if !ready { continue; }
                    {
                        let mut pending = self.hook_pending.lock().unwrap_or_else(|e| e.into_inner());
                        let e = pending.entry(sch.id.clone())
                            .or_insert_with(|| (state.clone(), now, 0));
                        e.0 = state.clone();
                        e.2 = now;
                    }
                    let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(x) = store.db.schedules.iter_mut().find(|x| x.id == sch.id) {
                        x.hook_state = state;
                        x.last_run = Some(now);
                    }
                    store.save();
                    drop(store);
                    fired.push(sch);
                }
                for sch in fired {
                    let app = self.clone();
                    std::thread::spawn(move || app.execute_schedule_opts(&sch, false, false));
                }
            }
            let due: Vec<Schedule> = {
                let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                store
                    .db
                    .schedules
                    .iter()
                    .filter(|s| s.enabled && s.next_run.map(|n| n <= now).unwrap_or(false))
                    .cloned()
                    .collect()
            };
            let concurrency_cap = crate::v12::load_v12_settings(&self.home).schedule_concurrency.max(1);
            // B2：登記收斂到 execute 入口 RAII；本 tick 已派發數本地計入
            // 併發上限（spawn 後執行緒未必已 claim，不可只看 sched_running）
            let mut dispatched: Vec<String> = Vec::new();
            for sched in due {
                {
                    let running = self.sched_running.lock().unwrap_or_else(|e| e.into_inner());
                    if running.contains(&sched.id) || dispatched.contains(&sched.id) {
                        continue;
                    }
                    // v0.12 併發上限：超過上限的排程留在 due，下個 tick 再跑（不推進 next_run、不遺失）
                    if running.len() + dispatched.len() >= concurrency_cap {
                        continue;
                    }
                    dispatched.push(sched.id.clone());
                }
                // 先推進 next_run，避免重複觸發
                {
                    let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                    let config_zone = store.db.config.timezone_name.clone();
                    if let Some(s) = store.db.schedules.iter_mut().find(|s| s.id == sched.id) {
                        s.last_run = Some(now);
                        if s.kind == "once" {
                            s.enabled = false;
                            s.next_run = None;
                        } else {
                            let zone = effective_zone(s, &config_zone);
                            s.next_run = crate::v11::schedule_next_zone(&s.kind, &s.expr, now, &zone);
                        }
                    }
                    store.save();
                }
                let app = self.clone();
                std::thread::spawn(move || app.execute_schedule_opts(&sched, false, false));
            }
        }
    }

    pub fn execute_schedule(self: &Arc<Self>, sched: &Schedule) {
        self.execute_schedule_opts(sched, false, false)
    }

    /// v0.6 排程執行：proactive gate（開關/頻率/mute）→ 巡邏快照 diff → topics/brief/taste 注入
    /// → 失敗退避重試一次 → 誠實通知（失敗寫「執行失敗」+原因；免打擾只落 Inbox 不跳通知）
    pub fn execute_schedule_opts(self: &Arc<Self>, sched: &Schedule, late: bool, manual: bool) {
        // B2 RAII 登記：已在執行中（任何路徑）第二份不重疊跑
        let Some(_running_guard) = SchedRunningGuard::claim(self, &sched.id) else {
            return;
        };
        let cat = schedule_category(sched);
        let now = util::now_ms();
        // v0.8 自我改進每日工作：規則式本機整理（無 Pi 也跑、不假裝 AI 改寫），
        // 依 proactive 設定與 v08 開關；手動執行視為使用者主動，不受開關擋
        if cat == "self-improve" {
            self.execute_self_improve(sched, late, manual);
            return;
        }
        self.mark_schedule_running(sched);
        // v0.7 Permissions 逐排程：deny 一律不跑（含手動）；ask 不自動跑（進 Inbox
        // 提醒手動執行，手動點擊即核准）；allow/未設定照常
        match self.permission_of("schedules", &sched.id).as_str() {
            "deny" => {
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                set_blocked_history(&mut store, &sched.id, "permission-deny",
                    "Permissions 設定為 Deny，未執行（解除：到 Settings > Permissions 改為 Allow/Ask，再按解除）");
                store.log_activity("schedule", &format!("排程「{}」被 Permissions Deny 阻擋", sched.name));
                store.save();
                drop(store);
                self.broadcast("*", json!({"type":"notify",
                    "message": format!("排程「{}」被 Permissions Deny 阻擋，未執行", sched.name),
                    "level":"error"}));
                return;
            }
            "ask" if !manual => {
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                set_blocked_history(&mut store, &sched.id, "approval",
                    "Permissions 設定為 Ask，未自動執行（解除：在 Activity 按「解除並立即執行」即核准，或改為 Allow）");
                store.db.inbox.insert(0, InboxItem { id: util::new_id("inbox"),
                    title: format!("排程「{}」等待核准（Ask）", sched.name),
                    body: "此排程在 Permissions 設定為 Ask，本次未自動執行。到 Activity 手動執行即核准，或改為 Allow。".into(),
                    source: "schedule".into(), read: false, ts: now });
                store.save();
                drop(store);
                self.broadcast("*", json!({"type":"inbox"}));
                self.broadcast("*", json!({"type":"notify",
                    "message": format!("排程「{}」設定為 Ask，等待你手動核准", sched.name),
                    "level":"warning"}));
                // 已落 Inbox 等核准；原生通知被抑制時不重複落 Inbox
                self.desktop_notify(
                    &format!("排程「{}」等待核准（Ask）", sched.name),
                    "到 Activity 手動執行即核准，或改為 Allow。",
                    NotifyKind::Approval, false, "schedule");
                return;
            }
            _ => {}
        }
        // v0.7 匣暫停主動：desktop.json proactivePaused=true 時主動類排程
        // 不自動跑（手動執行即視為使用者主動，不擋）；記 skipped 不假裝跑過
        if !manual && is_proactive_category(&cat)
            && desktop::load_settings(&self.home).proactive_paused
        {
            let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            set_blocked_history(&mut store, &sched.id, "condition",
                "主動功能已暫停（系統匣/桌面設定 proactivePaused），未執行（解除：取消暫停主動後按解除）");
            store.log_activity("schedule",
                &format!("排程「{}」因主動暫停跳過", sched.name));
            store.save();
            return;
        }
        // gate
        {
            let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            if let Err(reason) = store.proactive_gate(sched, now, manual) {
                set_blocked_history(&mut store, &sched.id, "condition",
                    &format!("{}（條件成立或改設定後按解除）", reason));
                store.log_activity("schedule", &format!("排程「{}」跳過：{}", sched.name, reason));
                store.save();
                return;
            }
            store.save();
        }
        // 巡邏變化偵測：無變化不跑 agent、不通知，只記 Activity
        let mut patrol_diff: Vec<String> = Vec::new();
        if cat == "patrol" {
            let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            let snapshot = store.patrol_snapshot();
            patrol_diff = Store::patrol_diff_summary(&store.db.patrol_snapshot.clone(), &snapshot);
            store.db.patrol_snapshot = snapshot;
            if patrol_diff.is_empty() {
                set_history(&mut store, &sched.id, json!({"ts":now,"status":"skipped","summary":"巡邏無變化，未通知","attempt":0}));
                store.log_activity("patrol", &format!("巡邏「{}」無變化，未通知", sched.name));
                store.save();
                return;
            }
            store.save();
        }
        // 每日萃取：DEMO/無 Pi 誠實跳過
        if cat == "memory-extract" && self.demo {
            let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            set_blocked_history(&mut store, &sched.id, "condition",
                "DEMO/無 Pi，記憶萃取無法執行（解除：裝好 Pi 後按解除並立即執行）");
            store.log_activity("memory", "每日記憶萃取跳過（DEMO/無 Pi）");
            store.save();
            return;
        }
        // 組 prompt（topics/brief/taste 真值注入 + 巡邏 diff + 萃取逐字稿）
        let prompt = {
            let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            let mut p = store.augment_proactive_prompt(sched, &sched.prompt);
            if cat == "patrol" {
                p.push_str(&format!("\n\n本次巡邏偵測到的變化：{}。只針對變化提醒，不要泛泛而談。",
                    patrol_diff.join("、")));
            }
            if cat == "memory-extract" {
                let offset = store.db.config.timezone_offset_minutes;
                let today = util::date_key(now, offset);
                let mut transcript = String::new();
                let mut sources: Vec<String> = Vec::new();
                for c in &store.db.chats {
                    for m in &c.messages {
                        if util::date_key(m.ts, offset) == today && (m.role == "user" || m.role == "assistant") {
                            transcript.push_str(&format!("[{}] {}: {}\n", c.id, m.role,
                                m.text.chars().take(500).collect::<String>()));
                            if !sources.contains(&c.id) { sources.push(c.id.clone()); }
                        }
                    }
                }
                if transcript.trim().is_empty() {
                    drop(store);
                    let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                    set_history(&mut store, &sched.id, json!({"ts":now,"status":"skipped","summary":"今日無對話，無可萃取","attempt":0}));
                    store.log_activity("memory", "每日記憶萃取：今日無對話，跳過");
                    store.save();
                    return;
                }
                p.push_str(&format!("\n\n今日對話逐字稿（來源對話 {}）：\n{}\n\n輸出格式：每行一條事實，以「- 」開頭；只寫值得長期記住的事實/偏好/決策，密鑰絕不寫；沒有就輸出空行，不要捏造。",
                    sources.join("、"), transcript.chars().take(12000).collect::<String>()));
            }
            p
        };
        // 失敗退避重試一次
        let delay_ms: u64 = std::env::var("MEOWSE_RETRY_DELAY_MS").ok()
            .and_then(|v| v.parse().ok()).unwrap_or(10_000);
        let (outcome, attempts) = run_with_retry(|| self.run_oneshot_ctx(&prompt, &sched.mode, true, &sched.chat_id), delay_ms);
        let late_tag = if late { "（遲到補跑）" } else { "" };
        // 分類落地
        let (ok_run, title, body) = match &outcome {
            Ok((text, _)) => {
                match cat.as_str() {
                    "ideas" => {
                        let cards = parse_idea_lines(text);
                        let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                        let existing: Vec<String> = store.db.ideas.iter()
                            .map(|i| i.title.trim().to_lowercase()).collect();
                        let mut added = 0usize;
                        for (t, b) in &cards {
                            if existing.contains(&t.trim().to_lowercase()) { continue; }
                            store.db.ideas.insert(0, Idea { id: util::new_id("idea"),
                                title: t.clone(), body: b.clone(), status: "open".into(),
                                ts: util::now_ms(), expires_at: util::now_ms() + 14 * 86_400_000, ..Default::default() });
                            added += 1;
                        }
                        store.save();
                        drop(store);
                        if added == 0 {
                            (false, format!("{}{}（執行失敗）", sched.name, late_tag),
                             "Ideas 每日策展未產出可解析的新卡片（格式需「標題｜說明」或全部與既有重複），未假裝成功。".to_string())
                        } else {
                            (true, format!("{}{}", sched.name, late_tag),
                             format!("已產出 {} 張 Ideas 卡片（去重後）。", added))
                        }
                    }
                    "memory-extract" => {
                        let facts = parse_fact_lines(text);
                        let source = {
                            let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                            store.db.chats.iter().max_by_key(|c| c.updated_at)
                                .map(|c| c.id.clone()).unwrap_or_default()
                        };
                        let (added, skipped) = self.store.lock().unwrap_or_else(|e| e.into_inner())
                            .append_extracted_facts(&facts, &source);
                        (true, format!("{}{}", sched.name, late_tag),
                         format!("記憶萃取完成：新增 {} 條、去重跳過 {} 條（寫入當日筆記 + MEMORY.md，附來源對話 id 與日期）。", added, skipped))
                    }
                    "patrol" => (true, format!("巡邏提醒{}", late_tag),
                        format!("變化：{}\n\n{}", patrol_diff.join("、"), text)),
                    _ => (true, format!("{}{}", sched.name, late_tag), text.clone()),
                }
            }
            Err(e) => (false, format!("{}{}（執行失敗）", sched.name, late_tag),
                       format!("排程沒跑完（已自動重試 {} 次）：{}", attempts, e)),
        };
        // v0.8 citations：本次執行收集的來源附到結果（Feed/Inbox/對話都看得到）
        let mut body = body;
        let sched_citations = self.take_citations(
            if sched.chat_id.is_empty() { "__background__" } else { &sched.chat_id });
        if ok_run && !sched_citations.is_empty() {
            body.push_str("\n\n來源：\n");
            for (i, c) in sched_citations.iter().enumerate() {
                body.push_str(&format!("[{}] {} — {}\n", i + 1,
                    c["title"].as_str().unwrap_or("（無標題）"),
                    c["url"].as_str().unwrap_or("")));
            }
        }
        let summary: String = body.chars().take(160).collect();
        let mut landed_inbox = false;
        let should_notify = {
            let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            set_history(&mut store, &sched.id, json!({"ts":util::now_ms(),
                "status": if ok_run { "done" } else { "failed" },
                "summary": summary, "attempt": attempts, "late": late}));
            store.log_activity("schedule", &format!("排程「{}」{}{}", sched.name,
                if ok_run { "完成" } else { "執行失敗" }, late_tag));
            // 落地：feed/ideas 類進各自頁；chat 不存在 fallback Inbox；失敗一律進 Inbox
            let target = if !ok_run { "inbox" }
                else if cat == "feed" { "feed" }
                else if cat == "ideas" { "inbox" }
                else { sched.target.as_str() };
            let mut delivered_to_chat = false;
            if target == "chat" && !sched.chat_id.is_empty() {
                if let Some(chat) = store.db.chats.iter_mut().find(|c| c.id == sched.chat_id) {
                    let mut m = Msg { id: util::new_id("msg"), role: "assistant".into(),
                        text: format!("**{}**\n\n{}", title, body), steps: vec![], ts: util::now_ms(),
                        ..Default::default() };
                    attach_citations(&mut m, sched_citations.clone());
                    chat.messages.push(m);
                    chat.updated_at = util::now_ms();
                    delivered_to_chat = true;
                }
            }
            if !delivered_to_chat {
                if target == "feed" {
                    let why = feed_why(&store.db.config.feed_prompt.clone(),
                        &store.db.config.proactive_topics.clone(), &store.db.taste.clone(),
                        &format!("排程「{}」", sched.name));
                    store.db.feed.insert(0, FeedItem { id: util::new_id("feed"), title: title.clone(),
                        body: body.clone(), source: format!("schedule:{}", sched.name), ts: util::now_ms(),
                        category: "排程".into(), kicker: sched.name.clone(), why, ..Default::default() });
                } else {
                    // inbox（含 chat 已刪 fallback）
                    landed_inbox = true;
                    store.db.inbox.insert(0, InboxItem { id: util::new_id("inbox"), title: title.clone(),
                        body: body.clone(), source: if cat == "patrol" { "patrol".into() } else { "schedule".into() },
                        read: false, ts: util::now_ms() });
                }
            }
            store.save();
            store.should_notify(util::now_ms())
        };
        self.broadcast("*", json!({"type":"inbox"}));
        if sched.target == "chat" && !sched.chat_id.is_empty() {
            self.broadcast(&sched.chat_id, json!({"type":"reload","chatId":sched.chat_id}));
        }
        // 誠實通知：成功依免打擾/通知開關；失敗 error 一律跳通知（不只 Inbox 靜默，
        // 免打擾也跳；僅 notifications 總開關關閉時不跳）
        let notifications_on = self.store.lock().unwrap_or_else(|e| e.into_inner()).db.config.notifications;
        if ok_run && should_notify {
            self.broadcast("*", json!({"type":"notify",
                "message": format!("排程「{}」已完成{}", sched.name, late_tag), "level":"info",
                "category": if cat == "patrol" { "patrol" } else { "schedule" },
                "chatId": sched.chat_id}));
        } else if !ok_run && notifications_on {
            self.broadcast("*", json!({"type":"notify",
                "message": format!("排程「{}」執行失敗：{}", sched.name,
                    body.chars().take(120).collect::<String>()), "level":"error",
                "category":"schedule","chatId":sched.chat_id}));
        }
        // v0.7 原生通知：排程結果（巡邏變化用 Patrol 種類，受主動暫停/免打擾
        // 閘門）；被抑制/不可用且結果未落 Inbox 時補落 Inbox，不漏訊息
        if (ok_run && should_notify) || (!ok_run && notifications_on) {
            let kind = if cat == "patrol" { NotifyKind::Patrol } else { NotifyKind::Schedule };
            self.desktop_notify(&title, &summary, kind, !landed_inbox,
                if cat == "patrol" { "patrol" } else { "schedule" });
        }
    }

    /// 對話安靜後回顧：背景整理萃取記憶/待跟進，結果只進 Inbox 不吵人；DEMO 誠實跳過
    pub fn run_quiet_review(self: &Arc<Self>) {
        if self.demo {
            let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            store.log_activity("proactive", "安靜後回顧跳過（DEMO/無 Pi）");
            store.save();
            return;
        }
        let (prompt, source) = {
            let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            let topics = store.db.config.proactive_topics.trim().to_string();
            let recent: Vec<String> = store.db.chats.iter()
                .max_by_key(|c| c.updated_at)
                .map(|c| c.messages.iter().rev().take(20).rev()
                    .map(|m| format!("{}: {}", m.role, m.text.chars().take(400).collect::<String>()))
                    .collect())
                .unwrap_or_default();
            let source = store.db.chats.iter().max_by_key(|c| c.updated_at)
                .map(|c| c.id.clone()).unwrap_or_default();
            (format!("[MEOWSE_QUIET_REVIEW] 對話已安靜超過 4 小時。整理最近對話：值得長期記住的事實每行一條以「- 事實：」開頭；待跟進事項每行一條以「- 待跟進：」開頭。{}不要捏造。\n\n{}",
                if topics.is_empty() { String::new() } else { format!("主動主題：{}。", topics) },
                recent.join("\n")), source)
        };
        match self.run_oneshot_ctx(&prompt, "fast", true, "") {
            Ok((text, _)) => {
                let facts: Vec<String> = parse_fact_lines(&text).into_iter()
                    .filter_map(|l| l.strip_prefix("事實：").map(|x| x.to_string())).collect();
                let (added, skipped) = self.store.lock().unwrap_or_else(|e| e.into_inner())
                    .append_extracted_facts(&facts, &source);
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                store.db.inbox.insert(0, InboxItem { id: util::new_id("inbox"),
                    title: "安靜後回顧".into(),
                    body: format!("{}\n\n（記憶萃取：新增 {} 條、去重跳過 {} 條）", text, added, skipped),
                    source: "quiet-review".into(), read: false, ts: util::now_ms() });
                store.log_activity("proactive", "安靜後回顧完成，結果進 Inbox");
                store.save();
                drop(store);
                self.broadcast("*", json!({"type":"inbox"})); // 只亮徽章，不跳通知
            }
            Err(e) => {
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                store.db.inbox.insert(0, InboxItem { id: util::new_id("inbox"),
                    title: "安靜後回顧執行失敗".into(),
                    body: format!("執行失敗：{}", e),
                    source: "quiet-review".into(), read: false, ts: util::now_ms() });
                store.log_activity("proactive", &format!("背景整理這次沒完成，不影響對話與記憶；下次安靜時會再試。原因：{}", e));
                let notify = store.db.config.notifications;
                store.save();
                drop(store);
                self.broadcast("*", json!({"type":"inbox"}));
                if notify {
                    self.broadcast("*", json!({"type":"notify",
                        "message": format!("背景整理這次沒完成，不影響對話與記憶；下次安靜時會再試。原因：{}", e), "level":"error"}));
                }
            }
        }
    }

    // ---------- 排程強化：running / interrupted ----------
    pub(super) fn mark_schedule_running(&self, sched: &Schedule) {
        let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(s) = store.db.schedules.iter_mut().find(|x| x.id == sched.id) {
            // 已有 running（重入）不重複標
            if s.run_history.first().map(|h| h["status"].as_str()) != Some(Some("running")) {
                s.run_history.insert(0, json!({"ts": util::now_ms(),
                    "status": "running", "summary": "執行中（中斷時重啟會標 interrupted）",
                    "attempt": 1, "runId": util::new_id("run")}));
                s.run_history.truncate(30);
            }
        }
        store.save();
    }

    pub(super) fn recover_interrupted_runs(self: &Arc<Self>) {
        let rerun_enabled = load_v08_settings(&self.home)["rerunInterrupted"]
            .as_bool().unwrap_or(true);
        let mut rerun: Vec<Schedule> = Vec::new();
        let mut interrupted_names: Vec<String> = Vec::new();
        {
            let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            let ids: Vec<String> = store.db.schedules.iter()
                .filter(|s| s.run_history.first()
                    .map(|h| h["status"].as_str()) == Some(Some("running")))
                .map(|s| s.id.clone()).collect();
            for id in ids {
                let sched = store.db.schedules.iter().find(|s| s.id == id).cloned();
                let Some(sched) = sched else { continue };
                interrupted_names.push(sched.name.clone());
                set_history(&mut store, &id, json!({"ts": util::now_ms(),
                    "status": "interrupted",
                    "summary": if rerun_enabled {
                        "上次執行中斷（程式重啟），重啟時中斷，已補跑一次"
                    } else {
                        "上次執行中斷（程式重啟），重啟時中斷（設定為不補跑）"
                    },
                    "attempt": 1}));
                if rerun_enabled {
                    // once 中斷：enabled 已被派發關閉，補跑用克隆直接執行
                    rerun.push(sched);
                }
            }
            if !interrupted_names.is_empty() {
                store.db.inbox.insert(0, InboxItem {
                    id: util::new_id("inbox"),
                    title: "有排程執行中斷".into(),
                    body: format!("排程「{}」在上次 Meowse 結束時仍在執行，已標 interrupted{}。",
                        interrupted_names.join("、"),
                        if rerun_enabled { "並補跑一次（結果另行通知）" }
                        else { "（v08 設定為不補跑，可在 Activity 手動執行）" }),
                    source: "scheduler".into(), read: false, ts: util::now_ms(),
                });
                store.log_activity("schedule",
                    &format!("中斷排程標記：{}", interrupted_names.join("、")));
                store.save();
            }
        }
        for sched in rerun {
            let app = self.clone();
            std::thread::spawn(move || app.execute_schedule_opts(&sched, true, false));
        }
    }

    // ---------- 自我改進 ----------
    pub(super) fn ensure_self_improve_schedule(&self) {
        let mut settings = load_v08_settings(&self.home);
        if settings["selfImproveSeeded"].as_bool() == Some(true) { return; }
        settings["selfImproveSeeded"] = json!(true);
        let _ = save_v08_settings_file(&self.home, &settings);
        let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
        if store.db.schedules.iter().any(|s| schedule_category(s) == "self-improve") {
            return;
        }
        let enabled = settings["selfImproveEnabled"].as_bool().unwrap_or(true)
            && store.db.config.proactive_enabled
            && store.db.config.proactive_frequency != "off";
        let zone = store.db.config.timezone_name.clone();
        store.db.schedules.push(Schedule {
            id: util::new_id("sched"),
            name: "自我改進（每日整理）".into(),
            prompt: "[MEOWSE_SELF_IMPROVE] 規則式整理：記憶去重/拆 topic/claim 出處、people/groups 維護、目標進度與停滯提醒、PROFILE 對齊摘要、skill 改進建議（只建議）。每項變更記 memory/NOTES.md。".into(),
            kind: "cron".into(), expr: "30 3 * * *".into(),
            enabled, target: "inbox".into(), mode: "fast".into(),
            next_run: crate::v11::schedule_next_zone("cron", "30 3 * * *", util::now_ms(), &zone),
            created_at: util::now_ms(), category: "self-improve".into(),
            ..Default::default()
        });
        store.log_activity("self-improve",
            "建立每日自我改進排程（03:30，依 proactive 設定啟用/停用，Activity 可關）");
        store.save();
    }

    pub(super) fn execute_self_improve(self: &Arc<Self>, sched: &Schedule, late: bool, manual: bool) {
        let now = util::now_ms();
        let settings = load_v08_settings(&self.home);
        let (proactive_on, freq_off) = {
            let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            (store.db.config.proactive_enabled,
             store.db.config.proactive_frequency == "off")
        };
        if !manual && (settings["selfImproveEnabled"].as_bool() != Some(true)
            || !proactive_on || freq_off)
        {
            let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            set_blocked_history(&mut store, &sched.id, "condition",
                "自我改進已關閉或主動訊息關閉，未執行（解除：在 Activity 開啟自我改進後按解除）");
            store.save();
            return;
        }
        self.mark_schedule_running(sched);
        let report = self.run_self_improve(manual);
        let changes = report["changes"].as_array().map(|a| a.len()).unwrap_or(0);
        let reminders = report["reminders"].as_array().cloned().unwrap_or_default();
        let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
        set_history(&mut store, &sched.id, json!({"ts": util::now_ms(),
            "status": "done",
            "summary": format!("自我改進完成：{} 項變更、{} 個提醒（明細 memory/NOTES.md）{}",
                changes, reminders.len(), if late { "（遲到補跑）" } else { "" }),
            "attempt": 1, "late": late}));
        if changes > 0 || !reminders.is_empty() {
            store.db.inbox.insert(0, InboxItem {
                id: util::new_id("inbox"),
                title: "自我改進每日整理".into(),
                body: format!("{} 項變更、{} 個提醒。明細見 memory/NOTES.md（Identity 記憶檔案可看）。{}",
                    changes, reminders.len(),
                    if reminders.is_empty() { String::new() }
                    else { format!("\n提醒：{}", reminders.iter()
                        .filter_map(|r| r.as_str()).collect::<Vec<_>>().join("；")) }),
                source: "self-improve".into(), read: false, ts: now,
            });
        }
        store.log_activity("self-improve",
            &format!("自我改進完成：{} 項變更", changes));
        store.save();
        drop(store);
        self.broadcast("*", json!({"type": "inbox"}));
    }

    pub(super) fn self_improve_json(&self) -> Value {
        let settings = load_v08_settings(&self.home);
        let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
        let sched = store.db.schedules.iter()
            .find(|s| schedule_category(s) == "self-improve")
            .map(schedule_value);
        let notes = fs::read_to_string(self.home.join("memory/NOTES.md"))
            .unwrap_or_default();
        let tail: String = notes.chars()
            .skip(notes.chars().count().saturating_sub(3000)).collect();
        json!({"ok": true, "settings": settings, "schedule": sched,
            "notesPath": "memory/NOTES.md", "notesTail": tail,
            "profilePath": "memory/PROFILE.md",
            "note": "規則式整理打底（去重/拆檔/出處標記/關係與目標維護/對齊摘要/skill 建議）＋ Pi fast 語意整理（合併/矛盾/偏好/relationships/alignment，逐字引用驗證才套用）；無 Pi 時降級規則式並在 NOTES 明示；每項變更記 NOTES。"})
    }

    pub(super) fn save_v08_settings(&self, body: &Value) -> Result<Value, String> {
        let mut settings = load_v08_settings(&self.home);
        if let Some(v) = body["selfImproveEnabled"].as_bool() {
            settings["selfImproveEnabled"] = json!(v);
        }
        if let Some(v) = body["rerunInterrupted"].as_bool() {
            settings["rerunInterrupted"] = json!(v);
        }
        save_v08_settings_file(&self.home, &settings)?;
        // 同步自我改進排程啟用狀態
        let enabled = settings["selfImproveEnabled"].as_bool().unwrap_or(true);
        let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
        for s in store.db.schedules.iter_mut() {
            if schedule_category(s) == "self-improve" { s.enabled = enabled; }
        }
        store.log_activity("self-improve",
            &format!("更新 v08 設定（自我改進 {}、中斷補跑 {}）",
                if enabled { "開" } else { "關" },
                if settings["rerunInterrupted"].as_bool().unwrap_or(true) { "開" } else { "關" }));
        store.save();
        drop(store);
        Ok(json!({"ok": true, "settings": settings}))
    }

    /// 自我改進主體（規則式）：回 report {changes, reminders, skipped, notesPath}
    pub fn run_self_improve(self: &Arc<Self>, manual: bool) -> Value {
        let now = util::now_ms();
        let offset = self.store.lock().unwrap_or_else(|e| e.into_inner()).db.config.timezone_offset_minutes;
        let date = util::date_key(now, offset);
        let mut changes: Vec<String> = Vec::new();
        let mut reminders: Vec<String> = Vec::new();
        let mut skipped: Vec<String> = Vec::new();
        // v0.10 語意整理在規則式之後跑（見下方 semantic_tidy）；
        // 無 Pi/DEMO 時降級規則式並明示，不假裝語意整理過。
        let semantic_mode = if self.demo { "rules-only" } else { "semantic+rules" };
        // 快照：近期對話、目標、設定
        let (recent_msgs, goals, cfg_personality, cfg_topics, cfg_feed) = {
            let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            let mut msgs: Vec<(String, String, String, i64)> = Vec::new(); // chatId, role, text, ts
            for c in &store.db.chats {
                for m in &c.messages {
                    if now - m.ts < 14 * 86_400_000 {
                        msgs.push((c.id.clone(), m.role.clone(), m.text.clone(), m.ts));
                    }
                }
            }
            msgs.sort_by_key(|x| x.3);
            (msgs, store.db.goals.clone(), store.db.config.personality.clone(),
             store.db.config.proactive_topics.clone(), store.db.config.feed_prompt.clone())
        };
        // 1) 記憶整理：去重 + claim 出處標記 + 長文件拆 topic
        self.tidy_memory_files(&date, &mut changes);
        // 2) relationships：people/groups 從對話更新
        self.maintain_relationships(&recent_msgs, &date, offset, &mut changes);
        // 3) goals：進度彙整 + 停滯提醒
        self.maintain_goals(&goals, now, &date, &mut changes, &mut reminders);
        // 4) alignment PROFILE
        self.maintain_profile(&recent_msgs, &cfg_personality, &cfg_topics, &cfg_feed,
            &date, &mut changes);
        // 5) skill 改進建議（只建議）
        self.skill_suggestions(&recent_msgs, &date, &mut changes);
        // 6) v0.10 語意整理（Pi fast 模型 Sonnet 5.5 pattern）：記憶合併/
        // 矛盾偵測/偏好/relationships/alignment；無 Pi 或輸出不合格降級
        // 規則式並寫入 skipped 明示。變更一樣記 NOTES（下方 changes）。
        self.semantic_tidy(&recent_msgs, &date, &mut changes, &mut reminders, &mut skipped);
        // 7) v0.11 claim 出處全覆蓋：舊記憶條列回填 claim（出處未知誠實標記）
        {
            let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            let n = store.backfill_claims();
            if n > 0 {
                changes.push(format!(
                    "claim 出處回填：舊記憶補建 {} 筆 claim（原始出處未知標記，可用 memory_explain 查）",
                    n
                ));
                store.save();
            }
        }
        // 8) v0.11 語意品味摘要（fast 模型 + 證據逐字驗證；無 Pi 明示跳過）
        self.semantic_taste(&mut changes, &mut skipped);
        // NOTES 紀錄（每項變更可查；無變更也記檢查範圍）
        let notes_rel = "memory/NOTES.md";
        let prev = fs::read_to_string(self.home.join(notes_rel)).unwrap_or_default();
        let mut section = format!("\n## {} 自我改進（{}）\n",
            date, if manual { "手動" } else { "每日排程" });
        if changes.is_empty() {
            section.push_str("- 無變更（已檢查：記憶去重/拆 topic/claim 出處、people/groups、目標、PROFILE、skill 建議）\n");
        } else {
            for c in &changes { section.push_str(&format!("- {}\n", c)); }
        }
        for r in &reminders { section.push_str(&format!("- 提醒：{}\n", r)); }
        for s in &skipped { section.push_str(&format!("- 跳過：{}\n", s)); }
        let header = if prev.trim().is_empty() {
            "# NOTES — 自我改進變更紀錄\n\n（每日背景整理每項變更記在這裡，可查可還原線索；原文封存路徑一併註明）\n"
        } else { "" };
        let _ = util::atomic_write(&self.home.join(notes_rel),
            format!("{}{}{}", header, prev, section).as_bytes());
        {
            let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            // 停滯提醒進 Inbox（7 天內同標題去重）
            for r in &reminders {
                let title = format!("目標停滯提醒：{}", r);
                let dup = store.db.inbox.iter().any(|i| i.title == title
                    && now - i.ts < 7 * 86_400_000);
                if !dup {
                    store.db.inbox.insert(0, InboxItem {
                        id: util::new_id("inbox"), title,
                        body: "自我改進檢查發現此目標久未更新。進 Goals 補一筆進度、調整或完成它；不想被提醒可在目標上靜音。".into(),
                        source: "self-improve".into(), read: false, ts: now,
                    });
                }
            }
            store.log_activity("self-improve",
                &format!("自我改進{}：{} 項變更、{} 個提醒（NOTES 已記）",
                    if manual { "（手動）" } else { "" }, changes.len(), reminders.len()));
            store.save();
        }
        json!({"ok": true, "date": date, "manual": manual, "mode": semantic_mode,
            "changes": changes, "reminders": reminders, "skipped": skipped,
            "notesPath": notes_rel,
            "message": format!("自我改進完成：{} 項變更、{} 個提醒，明細在 memory/NOTES.md",
                changes.len(), reminders.len())})
    }

}

/// 失敗退避重試一次（history 記錄 attempt）；回傳 (結果, 嘗試次數)
pub fn run_with_retry<T, F: FnMut() -> Result<T, String>>(mut f: F, delay_ms: u64) -> (Result<T, String>, usize) {
    match f() {
        Ok(v) => (Ok(v), 1),
        Err(_) => {
            if delay_ms > 0 { std::thread::sleep(Duration::from_millis(delay_ms)); }
            (f(), 2)
        }
    }
}

/// dueAt 解析：毫秒數字或 "YYYY-MM-DD HH:MM" 本地時間；null/缺省 = 無期限
pub fn parse_due_at(v: &Value, offset_min: i64) -> Result<Option<i64>, String> {
    match v {
        Value::Null => Ok(None),
        Value::Number(n) => Ok(n.as_i64()),
        Value::String(s) if s.trim().is_empty() => Ok(None),
        Value::String(s) => util::parse_local(s.trim(), offset_min)
            .map(Some)
            .ok_or_else(|| format!("dueAt「{}」無法解析：用毫秒或「YYYY-MM-DD HH:MM」", s)),
        _ => Err("dueAt 需為毫秒數字或「YYYY-MM-DD HH:MM」".into()),
    }
}

/// 排程參數驗證（白話錯誤）；回傳 next_run
pub fn validate_schedule(kind: &str, expr: &str, offset_min: i64) -> Result<Option<i64>, String> {
    if expr.trim().is_empty() {
        return Err("排程表達式不可為空：cron 如「30 8 * * *」、interval 如「30m/2h」、once 如「2026-12-21 09:00」、hook 如「file:memory/notes.md」".into());
    }
    match kind {
        "cron" => {
            if !util::cron_valid(expr) {
                return Err(format!("cron 表達式「{}」不合法：需要 5 欄（分 時 日 月 週），如「30 8 * * *」", expr));
            }
            Ok(util::schedule_next(kind, expr, util::now_ms(), offset_min))
        }
        "interval" => match util::interval_ms(expr) {
            Some(_) => Ok(util::schedule_next(kind, expr, util::now_ms(), offset_min)),
            None => Err(format!("interval 表達式「{}」不合法：如「30m」「2h」「1d」", expr)),
        },
        "once" => match util::schedule_next(kind, expr, util::now_ms(), offset_min) {
            Some(ts) if ts > util::now_ms() - 60_000 => Ok(Some(ts)),
            Some(_) => Err("once 時間已過去，請給未來時間（如「2026-12-21 09:00」）".into()),
            None => Err(format!("once 時間「{}」無法解析：格式「YYYY-MM-DD HH:MM」", expr)),
        },
        "hook" => validate_hook_expr(expr).map(|_| None),
        other => Err(format!("排程類型「{}」不支援：只能是 once / interval / cron / hook", other)),
    }
}

/// v0.11 排程驗證（時區版）：zone 空 = config 時區；未知 IANA 名稱誠實拒絕
pub fn validate_schedule_zone(
    kind: &str,
    expr: &str,
    zone: &str,
) -> Result<Option<i64>, String> {
    if !crate::v11::valid_zone(zone) {
        return Err(format!(
            "時區「{}」不支援。支援：{}，或 UTC+HH:MM 固定偏移",
            zone,
            crate::v11::known_zones().join("、")
        ));
    }
    if expr.trim().is_empty() {
        return Err("排程表達式不可為空：cron 如「30 8 * * *」、interval 如「30m/2h」、once 如「2026-12-21 09:00」、hook 如「file:memory/notes.md」".into());
    }
    match kind {
        "cron" => {
            if !util::cron_valid(expr) {
                return Err(format!("cron 表達式「{}」不合法：需要 5 欄（分 時 日 月 週），如「30 8 * * *」", expr));
            }
            Ok(crate::v11::schedule_next_zone(kind, expr, util::now_ms(), zone))
        }
        "interval" => match util::interval_ms(expr) {
            Some(_) => Ok(crate::v11::schedule_next_zone(kind, expr, util::now_ms(), zone)),
            None => Err(format!("interval 表達式「{}」不合法：如「30m」「2h」「1d」", expr)),
        },
        "once" => match crate::v11::schedule_next_zone(kind, expr, util::now_ms(), zone) {
            Some(ts) if ts > util::now_ms() - 60_000 => Ok(Some(ts)),
            Some(_) => Err("once 時間已過去，請給未來時間（如「2026-12-21 09:00」）".into()),
            None => Err(format!("once 時間「{}」無法解析：格式「YYYY-MM-DD HH:MM」", expr)),
        },
        "hook" => validate_hook_expr(expr).map(|_| None),
        other => Err(format!("排程類型「{}」不支援：只能是 once / interval / cron / hook", other)),
    }
}

/// 排程有效時區（排程專屬優先，否則 config）
pub fn effective_zone(sched: &Schedule, config_zone: &str) -> String {
    if sched.timezone.trim().is_empty() {
        config_zone.to_string()
    } else {
        sched.timezone.clone()
    }
}

// =====================================================================
// v0.8（子代理 C）：自我改進 + 搜尋/citations + 排程強化
// 邊界：不改 store.rs/mcp.rs/pi.rs/http.rs；citations 存 Msg.card.sources、
// blocked/running/interrupted 存 Schedule.run_history、v08 設定存 sidecar
// v08-settings.json。需 store 配合清單見回報（PROFILE 注入、Msg.citations
// 專用欄位、Schedule.blocked 欄位、category self-improve 進 proactive gate）。
// =====================================================================

/// v08 sidecar 設定（store Config 無此欄位，先存 home/v08-settings.json）
pub fn load_v08_settings(home: &std::path::Path) -> Value {
    let mut v = fs::read_to_string(home.join("v08-settings.json"))
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .unwrap_or_else(|| json!({}));
    if v.get("selfImproveEnabled").is_none() { v["selfImproveEnabled"] = json!(true); }
    if v.get("rerunInterrupted").is_none() { v["rerunInterrupted"] = json!(true); }
    if v.get("selfImproveSeeded").is_none() { v["selfImproveSeeded"] = json!(false); }
    v
}

pub(super) fn save_v08_settings_file(home: &std::path::Path, v: &Value) -> Result<(), String> {
    util::atomic_write(&home.join("v08-settings.json"),
        serde_json::to_string_pretty(v).unwrap_or_default().as_bytes())
        .map_err(|e| e.to_string())
}

/// blocked 狀態推導：最新 run_history 為 blocked 即阻擋中（回 kind+reason）
pub fn schedule_blocked(s: &Schedule) -> Option<(String, String)> {
    let h = s.run_history.first()?;
    // status=blocked（核准/deny）或 skipped+blockedKind（條件類，相容舊 history 語意）
    if h["status"].as_str() == Some("blocked")
        || (h["status"].as_str() == Some("skipped") && h.get("blockedKind").is_some()) {
        Some((
            h["blockedKind"].as_str().unwrap_or("condition").to_string(),
            h["summary"].as_str().unwrap_or("已阻擋").to_string(),
        ))
    } else {
        None
    }
}

/// 排程對外 JSON：補 blocked/blockedReason/running/interrupted 衍生欄位
pub fn schedule_value(s: &Schedule) -> Value {
    let mut v = serde_json::to_value(s).unwrap_or(json!({}));
    let blocked = schedule_blocked(s);
    v["blocked"] = json!(blocked.is_some());
    v["blockedKind"] = json!(blocked.as_ref().map(|(k, _)| k.clone()));
    v["blockedReason"] = json!(blocked.map(|(_, r)| r));
    let latest = s.run_history.first().map(|h| h["status"].as_str().unwrap_or("").to_string())
        .unwrap_or_default();
    v["running"] = json!(latest == "running");
    v["interrupted"] = json!(latest == "interrupted");
    // v0.11 跨時區顯示：下次執行在排程時區與台北時間的牆鐘
    if let Some(next) = s.next_run {
        let zone = if s.timezone.trim().is_empty() { "Asia/Taipei" } else { s.timezone.as_str() };
        v["nextRunDisplay"] = json!(crate::v11::fmt_in_zone(zone, next));
        v["nextRunZones"] = crate::v11::zone_time_json(next, &[zone, "Asia/Taipei", "UTC"]);
    }
    v
}

/// H5 列表摘要版：runHistory 只帶最近一筆（列表顯示用）+
/// runHistoryTotal；完整歷史走 GET /api/schedules/{id} 或 ?full=1。
/// 其餘欄位與 schedule_value 逐一相同。
pub fn schedule_value_summary(s: &Schedule) -> Value {
    let total = s.run_history.len();
    let mut slim = s.clone();
    slim.run_history.truncate(1);
    let mut v = schedule_value(&slim);
    v["runHistoryTotal"] = json!(total);
    v
}

/// 寫 run_history：若最新是 running 標記則取代它（完成/阻擋/跳過都收尾）
pub(super) fn set_history(store: &mut Store, sched_id: &str, entry: Value) {
    if let Some(s) = store.db.schedules.iter_mut().find(|x| x.id == sched_id) {
        if s.run_history.first().map(|h| h["status"].as_str()) == Some(Some("running")) {
            s.run_history[0] = entry;
        } else {
            s.run_history.insert(0, entry);
        }
        s.run_history.truncate(30);
    }
}

pub(super) fn set_blocked_history(store: &mut Store, sched_id: &str, kind: &str, reason: &str) {
    // 條件類（暫停/頻率/mute/等 Pi）status 維持 skipped + blockedKind，
    // 核准/deny 類 status=blocked；兩者 UI 都顯示 blocked+解除
    let status = if kind == "condition" { "skipped" } else { "blocked" };
    set_history(store, sched_id, json!({"ts": util::now_ms(), "status": status,
        "blockedKind": kind, "summary": reason, "attempt": 0}));
}

// ---------- hook 強化 ----------
pub struct ParsedHook {
    pub window: Option<(u16, u16)>, // 分鐘（本地）
    pub debounce_secs: u64,
    pub inner: String,
}

/// expr 可帶前綴（; 分隔）：window:HH:MM-HH:MM;debounce:<秒>;file:.../proc:.../net:...
pub fn parse_hook_expr(expr: &str) -> ParsedHook {
    let mut window = None;
    let mut debounce_secs = 0u64;
    let mut rest = expr.trim().to_string();
    loop {
        if let Some(r) = rest.strip_prefix("window:") {
            if let Some((w, tail)) = r.split_once(';') {
                if let Some((a, b)) = w.split_once('-') {
                    window = parse_hhmm(a).zip(parse_hhmm(b));
                }
                rest = tail.trim().to_string();
                continue;
            }
        }
        if let Some(r) = rest.strip_prefix("debounce:") {
            if let Some((d, tail)) = r.split_once(';') {
                debounce_secs = d.trim().parse().unwrap_or(0);
                rest = tail.trim().to_string();
                continue;
            }
        }
        break;
    }
    ParsedHook { window, debounce_secs, inner: rest }
}

pub(super) fn parse_hhmm(s: &str) -> Option<u16> {
    let (h, m) = s.trim().split_once(':')?;
    let h: u16 = h.parse().ok()?;
    let m: u16 = m.parse().ok()?;
    if h < 24 && m < 60 { Some(h * 60 + m) } else { None }
}

pub fn in_time_window(now_ms: i64, offset_min: i64, start: u16, end: u16) -> bool {
    let c = util::civil_from_ms(now_ms, offset_min);
    let cur = (c.hour as u16) * 60 + c.min as u16;
    if start <= end { cur >= start && cur < end }
    else { cur >= start || cur < end } // 跨夜窗
}

/// 去抖動判定：狀態穩定滿 debounce 且距上次觸發至少 debounce（防連發）
pub fn hook_debounce_ready(pending_since: i64, now: i64, debounce_ms: i64,
                           last_fired: i64) -> bool {
    now - pending_since >= debounce_ms
        && (last_fired == 0 || now - last_fired >= debounce_ms)
}

/// 目標轉換判定：proc 只在結束、net 只在變可達、file 任意變化（含刪除/建立）
pub fn hook_should_fire(inner: &str, prev: &str, new: &str) -> bool {
    if prev == new { return false; }
    if inner.starts_with("proc:") {
        prev == "running" && new == "absent"
    } else if inner.starts_with("net:") {
        prev == "unreachable" && new == "reachable"
    } else {
        true
    }
}

pub fn validate_hook_expr(expr: &str) -> Result<(), String> {
    let parsed = parse_hook_expr(expr);
    let inner = parsed.inner.as_str();
    let ok = if let Some(rest) = inner.strip_prefix("file:") {
        !rest.is_empty() && !rest.contains("..")
    } else if let Some(rest) = inner.strip_prefix("proc:") {
        rest.strip_prefix("pid:").map(|p| p.parse::<u32>().is_ok()).unwrap_or(false)
            || rest.strip_prefix("name:").map(|n| !n.trim().is_empty()).unwrap_or(false)
    } else if let Some(rest) = inner.strip_prefix("mcp:") {
        // v0.12 connector hook：mcp:<server>:<唯讀工具>[:<json參數>]
        let mut parts = rest.splitn(3, ':');
        matches!((parts.next(), parts.next()), (Some(a), Some(b)) if !a.is_empty() && !b.is_empty())
    } else if let Some(rest) = inner.strip_prefix("net:") {
        rest.rsplit_once(':')
            .map(|(h, p)| !h.is_empty() && p.parse::<u16>().is_ok()).unwrap_or(false)
    } else {
        false
    };
    if ok {
        Ok(())
    } else {
        Err("hook 表達式需為 mcp:<server>:<唯讀工具>、file:<相對路徑>[:contains:<文字>]、proc:pid:<pid>、proc:name:<程序名>、net:<host:port>，可加前綴 window:HH:MM-HH:MM; 與 debounce:<秒>;（file 只能看 Meowse 資料目錄內）".into())
    }
}

/// hook 狀態字串：file 含刪除（absent）與 contains 內容雜湊（內容變再觸發）；
/// proc running/absent；net reachable/unreachable
pub fn hook_state2(home: &std::path::Path, inner: &str) -> String {
    if let Some(rest) = inner.strip_prefix("proc:") {
        return if process_running(rest) { "running".into() } else { "absent".into() };
    }
    if let Some(rest) = inner.strip_prefix("net:") {
        return if net_reachable(rest) { "reachable".into() } else { "unreachable".into() };
    }
    let Some(rest) = inner.strip_prefix("file:") else { return String::new() };
    let (rel, needle) = match rest.split_once(":contains:") {
        Some((a, b)) => (a, Some(b.to_string())),
        None => (rest, None),
    };
    if rel.contains("..") { return String::new(); }
    let path = home.join(rel);
    match needle {
        Some(n) => match fs::read_to_string(&path) {
            Ok(c) => {
                if c.contains(&n) {
                    format!("contains:{}:{}", n, sha1_hex(c.as_bytes()))
                } else {
                    "absent".into()
                }
            }
            Err(_) => "absent".into(),
        },
        None => match fs::metadata(&path) {
            Ok(m) => m.modified().ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| format!("mtime:{}", d.as_millis()))
                .unwrap_or_else(|| "exists".into()),
            Err(_) => "absent".into(),
        },
    }
}

pub(super) fn process_running(spec: &str) -> bool {
    if let Some(pid) = spec.strip_prefix("pid:") {
        let Ok(pid) = pid.trim().parse::<u32>() else { return false };
        #[cfg(target_os = "linux")]
        {
            return std::path::Path::new(&format!("/proc/{}", pid)).exists();
        }
        #[cfg(target_os = "windows")]
        {
            return util::command_no_window("tasklist")
                .args(["/FI", &format!("PID eq {}", pid), "/NH"])
                .output()
                .map(|o| String::from_utf8_lossy(&o.stdout).contains(&pid.to_string()))
                .unwrap_or(false);
        }
        #[cfg(not(any(target_os = "linux", target_os = "windows")))]
        {
            let _ = pid;
            return false;
        }
    }
    if let Some(name) = spec.strip_prefix("name:") {
        let name = name.trim();
        #[cfg(target_os = "linux")]
        {
            if let Ok(rd) = fs::read_dir("/proc") {
                for e in rd.flatten() {
                    if e.file_name().to_string_lossy().chars().all(|c| c.is_ascii_digit()) {
                        if let Ok(comm) = fs::read_to_string(e.path().join("comm")) {
                            if comm.trim() == name { return true; }
                        }
                    }
                }
            }
            return false;
        }
        #[cfg(target_os = "windows")]
        {
            return util::command_no_window("tasklist")
                .args(["/FI", &format!("IMAGENAME eq {}", name), "/NH"])
                .output()
                .map(|o| String::from_utf8_lossy(&o.stdout)
                    .to_lowercase().contains(&name.to_lowercase()))
                .unwrap_or(false);
        }
        #[cfg(not(any(target_os = "linux", target_os = "windows")))]
        {
            let _ = name;
            return false;
        }
    }
    false
}

pub(super) fn net_reachable(spec: &str) -> bool {
    use std::net::ToSocketAddrs;
    let Ok(mut addrs) = spec.trim().to_socket_addrs() else { return false };
    match addrs.next() {
        Some(addr) => std::net::TcpStream::connect_timeout(
            &addr, Duration::from_millis(700)).is_ok(),
        None => false,
    }
}
