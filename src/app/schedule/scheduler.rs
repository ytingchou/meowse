// Phase3 拆分：自 src/app/schedule.rs 機械搬移，行為不變。
#[allow(unused_imports)]
use super::*;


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
        let mut running = app.sched_running.lock_recover();
        if running.iter().any(|x| x == id) {
            return None;
        }
        running.push(id.to_string());
        Some(Self { app: app.clone(), id: id.to_string() })
    }
}

impl Drop for SchedRunningGuard {
    fn drop(&mut self) {
        self.app.sched_running.lock_recover()
            .retain(|x| x != &self.id);
    }
}


impl App {
    /// v0.6：once 錯過補跑一次並標示遲到（不作廢）；週期排程跳下一次並記 missed
    pub(in crate::app) fn check_missed_schedules(self: &Arc<Self>) {
        // v0.8 中斷補跑：上次程序結束時仍 running 的 run 先標 interrupted，
        // 依 v08 設定補跑一次或誠實標示（不靜默消失）
        self.recover_interrupted_runs();
        let now = util::now_ms();
        let mut late_once: Vec<Schedule> = Vec::new();
        let mut missed_periodic = 0usize;
        {
            let mut store = self.store.lock_recover();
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
            effects::spawn_thread(move || app.execute_schedule_opts(&sched, true, false));
        }
    }


    pub fn scheduler_loop(self: Arc<Self>) {
        loop {
            effects::pause(Duration::from_secs(15));
            // v0.14 狀態列定期校準（排程/巡邏/子代理起訖、更新狀態變化）
            self.publish_status();
            { let _ = self.sessions.lock_recover().reap_idle(util::now_ms()); }
            let now = util::now_ms();
            // v0.7 匣「暫停主動」旗標（desktop.json proactivePaused）：暫停時
            // 不跑安靜回顧，主動類排程在 execute_schedule_opts 被 gate 跳過；
            // 使用者自己的排程與 hook 不受影響。
            let proactive_paused = desktop::load_settings(&self.home).proactive_paused;
            self.scheduler_quiet_review(now, proactive_paused);
            // v0.24.14 主動提醒對話：每小時最多掃一次（store 內節流），
            // 匣暫停主動/免打擾/上限/冷卻都在 generate_reminders 把關；
            // 只送提醒＋選項卡，不自動執行任何動作
            if !proactive_paused {
                let chat_ids: Vec<String> = {
                    let mut store = self.store.lock_recover();
                    let run = store.generate_reminders(now, false);
                    if !run.sent.is_empty() {
                        store.save();
                    }
                    run.sent.iter().map(|r| r.chat_id.clone()).collect()
                };
                for chat_id in &chat_ids {
                    self.broadcast(chat_id, json!({"type":"reload","chatId":chat_id}));
                }
                if !chat_ids.is_empty() {
                    self.publish_status();
                }
            }
            // v0.10 每日版本檢查（可關；離線誠實記 lastError 不吵使用者，
            // 有新版才進 Inbox 一次/版）
            self.maybe_daily_update_check(now);
            self.scheduler_tz_sync(now);
            self.maybe_auto_backup(now);
            self.v12_periodic(now);
            self.scheduler_hooks_tick(now);
            self.scheduler_due_dispatch(now);
        }
    }

    /// Phase5：scheduler_loop 階段抽出（本體逐字搬移）
    fn scheduler_quiet_review(self: &Arc<Self>, now: i64, proactive_paused: bool) {
        // v0.6 對話安靜後回顧（閒置 >4h、非免打擾、每日上限依 frequency）
        if !proactive_paused {
            let due = {
                let mut store = self.store.lock_recover();
                match store.quiet_review_due(now) {
                    Ok(()) => { store.mark_quiet_review(now); store.save(); true }
                    Err(_) => false,
                }
            };
            if due {
                let app = self.clone();
                effects::spawn_thread(move || app.run_quiet_review());
            }
        }
    }

    /// Phase5：scheduler_loop 階段抽出（本體逐字搬移）
    fn scheduler_tz_sync(self: &Arc<Self>, now: i64) {
        // v0.11 時區 offset 同步（DST 換季後舊路徑的 date_key/免打擾跟上）
        {
            let mut store = self.store.lock_recover();
            let current = crate::v11::offset_at(&store.db.config.timezone_name, now).0;
            if store.db.config.timezone_offset_minutes != current {
                store.db.config.timezone_offset_minutes = current;
                store.save();
            }
        }
    }

    /// Phase5：scheduler_loop 階段抽出（本體逐字搬移）
    fn scheduler_hooks_tick(self: &Arc<Self>, now: i64) {
        // v0.8 event hooks：file:/proc:/net: + window:/debounce: 前綴
        // （時間窗外不觸發也不更新基準；去抖動等狀態穩定才觸發）
        {
            let offset = self.store.lock_recover().db.config.timezone_offset_minutes;
            let hooks: Vec<Schedule> = {
                let store = self.store.lock_recover();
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
                    let mut store = self.store.lock_recover();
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
                    let mut store = self.store.lock_recover();
                    if let Some(x) = store.db.schedules.iter_mut().find(|x| x.id == sch.id) {
                        x.hook_state = state;
                    }
                    store.save();
                    self.hook_pending.lock_recover().remove(&sch.id);
                    continue;
                }
                // 去抖動：狀態需穩定 debounce 秒才觸發；抖動中重置計時
                let debounce_ms = parsed.debounce_secs as i64 * 1000;
                let ready = {
                    let mut pending = self.hook_pending.lock_recover();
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
                    let mut pending = self.hook_pending.lock_recover();
                    let e = pending.entry(sch.id.clone())
                        .or_insert_with(|| (state.clone(), now, 0));
                    e.0 = state.clone();
                    e.2 = now;
                }
                let mut store = self.store.lock_recover();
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
                effects::spawn_thread(move || app.execute_schedule_opts(&sch, false, false));
            }
        }
    }

    /// Phase5：scheduler_loop 階段抽出（本體逐字搬移）
    fn scheduler_due_dispatch(self: &Arc<Self>, now: i64) {
        let due: Vec<Schedule> = {
            let store = self.store.lock_recover();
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
                let running = self.sched_running.lock_recover();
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
                let mut store = self.store.lock_recover();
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
            effects::spawn_thread(move || app.execute_schedule_opts(&sched, false, false));
        }
    }


    #[allow(dead_code)] // Phase3 窄化後顯露：保留供平台/未來呼叫，行為不變
    fn execute_schedule(self: &Arc<Self>, sched: &Schedule) {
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
        let Some(patrol_diff) = self.schedule_gate(sched, &cat, now, late, manual) else { return; };
        let Some(prompt) = self.schedule_prompt(sched, &cat, now, &patrol_diff) else { return; };
        // 失敗退避重試一次
        let delay_ms: u64 = effects::env_var("MEOWSE_RETRY_DELAY_MS").ok()
            .and_then(|v| v.parse().ok()).unwrap_or(10_000);
        let (outcome, attempts) = run_with_retry(|| self.run_oneshot_ctx(&prompt, &sched.mode, true, &sched.chat_id), delay_ms);
        let late_tag = if late { "（遲到補跑）" } else { "" };
        let (ok_run, title, body) = self.schedule_classify(sched, &cat, &outcome, attempts, late_tag, &patrol_diff);
        self.schedule_land_notify(sched, &cat, ok_run, title, body, attempts, late, late_tag);
    }


    /// 排程閘門（self-improve/權限/暫停/proactive/巡邏/萃取 DEMO）；None=不跑，Some=巡邏 diff（Phase2 自 execute_schedule_opts 抽出，本體逐字搬移）
    pub(super) fn schedule_gate(self: &Arc<Self>, sched: &Schedule, cat: &str, now: i64, late: bool, manual: bool) -> Option<Vec<String>> {
        // v0.8 自我改進每日工作：規則式本機整理（無 Pi 也跑、不假裝 AI 改寫），
        // 依 proactive 設定與 v08 開關；手動執行視為使用者主動，不受開關擋
        if cat == "self-improve" {
            self.execute_self_improve(sched, late, manual);
            return None;
        }
        self.mark_schedule_running(sched);
        // v0.7 Permissions 逐排程：deny 一律不跑（含手動）；ask 不自動跑（進 Inbox
        // 提醒手動執行，手動點擊即核准）；allow/未設定照常
        match self.permission_of("schedules", &sched.id).as_str() {
            "deny" => {
                let mut store = self.store.lock_recover();
                set_blocked_history(&mut store, &sched.id, "permission-deny",
                    "Permissions 設定為 Deny，未執行（解除：到 Settings > Permissions 改為 Allow/Ask，再按解除）");
                store.log_activity("schedule", &format!("排程「{}」被 Permissions Deny 阻擋", sched.name));
                store.save();
                drop(store);
                self.broadcast("*", json!({"type":"notify",
                    "message": format!("排程「{}」被 Permissions Deny 阻擋，未執行", sched.name),
                    "level":"error"}));
                return None;
            }
            "ask" if !manual => {
                let mut store = self.store.lock_recover();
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
                return None;
            }
            _ => {}
        }
        // v0.7 匣暫停主動：desktop.json proactivePaused=true 時主動類排程
        // 不自動跑（手動執行即視為使用者主動，不擋）；記 skipped 不假裝跑過
        if !manual && is_proactive_category(&cat)
            && desktop::load_settings(&self.home).proactive_paused
        {
            let mut store = self.store.lock_recover();
            set_blocked_history(&mut store, &sched.id, "condition",
                "主動功能已暫停（系統匣/桌面設定 proactivePaused），未執行（解除：取消暫停主動後按解除）");
            store.log_activity("schedule",
                &format!("排程「{}」因主動暫停跳過", sched.name));
            store.save();
            return None;
        }
        // gate
        {
            let mut store = self.store.lock_recover();
            if let Err(reason) = store.proactive_gate(sched, now, manual) {
                set_blocked_history(&mut store, &sched.id, "condition",
                    &format!("{}（條件成立或改設定後按解除）", reason));
                store.log_activity("schedule", &format!("排程「{}」跳過：{}", sched.name, reason));
                store.save();
                return None;
            }
            store.save();
        }
        // 巡邏變化偵測：無變化不跑 agent、不通知，只記 Activity
        let mut patrol_diff: Vec<String> = Vec::new();
        if cat == "patrol" {
            let mut store = self.store.lock_recover();
            let snapshot = store.patrol_snapshot();
            patrol_diff = Store::patrol_diff_summary(&store.db.patrol_snapshot.clone(), &snapshot);
            store.db.patrol_snapshot = snapshot;
            if patrol_diff.is_empty() {
                set_history(&mut store, &sched.id, json!({"ts":now,"status":"skipped","summary":"巡邏無變化，未通知","attempt":0}));
                store.log_activity("patrol", &format!("巡邏「{}」無變化，未通知", sched.name));
                store.save();
                return None;
            }
            store.save();
        }
        // 每日萃取：DEMO/無 Pi 誠實跳過
        if cat == "memory-extract" && self.demo {
            let mut store = self.store.lock_recover();
            set_blocked_history(&mut store, &sched.id, "condition",
                "DEMO/無 Pi，記憶萃取無法執行（解除：裝好 Pi 後按解除並立即執行）");
            store.log_activity("memory", "每日記憶萃取跳過（DEMO/無 Pi）");
            store.save();
            return None;
        }
        Some(patrol_diff)
    }


    /// 組 prompt（topics/brief/taste 注入 + 巡邏 diff + 萃取逐字稿）；None=跳過（Phase2 自 execute_schedule_opts 抽出，本體逐字搬移）
    pub(super) fn schedule_prompt(self: &Arc<Self>, sched: &Schedule, cat: &str, now: i64, patrol_diff: &[String]) -> Option<String> {
        // 組 prompt（topics/brief/taste 真值注入 + 巡邏 diff + 萃取逐字稿）
        let prompt = {
            let store = self.store.lock_recover();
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
                    let mut store = self.store.lock_recover();
                    set_history(&mut store, &sched.id, json!({"ts":now,"status":"skipped","summary":"今日無對話，無可萃取","attempt":0}));
                    store.log_activity("memory", "每日記憶萃取：今日無對話，跳過");
                    store.save();
                    return None;
                }
                p.push_str(&format!("\n\n今日對話逐字稿（來源對話 {}）：\n{}\n\n輸出格式：每行一條事實，以「- 」開頭；只寫值得長期記住的事實/偏好/決策，密鑰絕不寫；沒有就輸出空行，不要捏造。",
                    sources.join("、"), transcript.chars().take(12000).collect::<String>()));
            }
            p
        };
        Some(prompt)
    }


    /// 分類落地結果（ideas/memory-extract/patrol/一般）（Phase2 自 execute_schedule_opts 抽出，本體逐字搬移）
    pub(super) fn schedule_classify(self: &Arc<Self>, sched: &Schedule, cat: &str, outcome: &Result<(String, Vec<Step>), String>, attempts: usize, late_tag: &str, patrol_diff: &[String]) -> (bool, String, String) {
        // 分類落地
        match outcome {
            Ok((text, _)) => {
                match cat {
                    "ideas" => {
                        let cards = parse_idea_lines(text);
                        let mut store = self.store.lock_recover();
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
                            let store = self.store.lock_recover();
                            store.db.chats.iter().max_by_key(|c| c.updated_at)
                                .map(|c| c.id.clone()).unwrap_or_default()
                        };
                        let (added, skipped) = self.store.lock_recover()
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
        }
    }


    /// citations 附來源 + 落地（chat/feed/inbox）+ 通知（Phase2 自 execute_schedule_opts 抽出，本體逐字搬移）
    pub(super) fn schedule_land_notify(self: &Arc<Self>, sched: &Schedule, cat: &str, ok_run: bool, title: String, body: String, attempts: usize, late: bool, late_tag: &str) {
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
            let mut store = self.store.lock_recover();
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
        let notifications_on = self.store.lock_recover().db.config.notifications;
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
            let mut store = self.store.lock_recover();
            store.log_activity("proactive", "安靜後回顧跳過（DEMO/無 Pi）");
            store.save();
            return;
        }
        let (prompt, source) = {
            let store = self.store.lock_recover();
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
                let (added, skipped) = self.store.lock_recover()
                    .append_extracted_facts(&facts, &source);
                let mut store = self.store.lock_recover();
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
                let mut store = self.store.lock_recover();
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
        let mut store = self.store.lock_recover();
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
            let mut store = self.store.lock_recover();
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
            effects::spawn_thread(move || app.execute_schedule_opts(&sched, true, false));
        }
    }


    // ---------- 自我改進 ----------
    pub(in crate::app) fn ensure_self_improve_schedule(&self) {
        let mut settings = load_v08_settings(&self.home);
        if settings["selfImproveSeeded"].as_bool() == Some(true) { return; }
        settings["selfImproveSeeded"] = json!(true);
        let _ = save_v08_settings_file(&self.home, &settings);
        let mut store = self.store.lock_recover();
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

}
