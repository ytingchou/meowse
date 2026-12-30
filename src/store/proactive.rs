// Phase3 拆分：自 src/store.rs 機械搬移，行為不變。
#[allow(unused_imports)]
use super::*;


/// 頻率 → 每日巡邏次數上限（v0.7：預設 medium=3 對齊 seed 早/午/晚三巡邏，
/// 不再讓晚間永遠被 cap 跳過；high=6 容許額外巡邏）
pub(super) fn patrol_daily_cap(freq: &str) -> i64 {
    match freq {
        "off" => 0,
        "low" | "weekly" => 1,
        "medium" | "twice-daily" => 3,
        "high" | "daily" => 6,
        _ => 3,
    }
}

/// v0.7 頻率上限逐分類：feed/ideas/memory-extract 也計入（各有每日上限，
/// medium 每類 2 次容許一次重試/手動補產；manual 執行不受限見 proactive_gate）
pub(super) fn proactive_daily_cap(freq: &str, cat: &str) -> i64 {
    if cat == "patrol" { return patrol_daily_cap(freq); }
    match freq {
        "off" => 0,
        "low" | "weekly" => 1,
        "medium" | "twice-daily" => 2,
        "high" | "daily" => 4,
        _ => 2,
    }
}

/// v0.7 goal parent 驗證：parent 必須存在、不可是自己、不可形成循環
pub fn validate_goal_parent(goals: &[Goal], goal_id: &str, parent_id: &str) -> Result<(), String> {
    if parent_id.is_empty() { return Ok(()); }
    if parent_id == goal_id && !goal_id.is_empty() {
        return Err("目標不可把自己設為 parent".into());
    }
    if !goals.iter().any(|g| g.id == parent_id) {
        return Err(format!("parent 目標「{}」不存在，拒絕設定（先用 meowse_goal_list 確認 id）", parent_id));
    }
    // 沿 parent 鏈往上走，遇到 goal_id 即循環；步數上限防既有壞資料無限迴圈
    let mut cur = parent_id.to_string();
    for _ in 0..goals.len() + 1 {
        if cur == goal_id && !goal_id.is_empty() {
            return Err("parent 設定會形成循環（子目標不可成為祖先的 parent），已拒絕".into());
        }
        match goals.iter().find(|g| g.id == cur) {
            Some(g) if !g.parent_id.is_empty() => cur = g.parent_id.clone(),
            _ => return Ok(()),
        }
    }
    Err("parent 鏈異常（疑似既有循環），已拒絕".into())
}

/// v0.7 Feed Why 真內容：依 brief/topics/taste/來源組出可查核的產生理由
pub(crate) fn feed_why(brief: &str, topics: &str, taste: &[Value], source: &str) -> String {
    let brief_s = if brief.trim().is_empty() { "（未設定 brief，依記憶與目標挑重點）".to_string() }
        else { format!("brief「{}」", brief.trim().chars().take(60).collect::<String>()) };
    let topics_s = if topics.trim().is_empty() { String::new() }
        else { format!("；主動主題「{}」", topics.trim().chars().take(40).collect::<String>()) };
    let taste_s = if taste.is_empty() { "尚無口味回饋".to_string() } else {
        let kinds: Vec<String> = taste.iter().take(5)
            .map(|t| format!("{}:{}", t["kind"].as_str().unwrap_or(""),
                t["title"].as_str().unwrap_or("").chars().take(20).collect::<String>()))
            .collect();
        format!("參考口味回饋 {}", kinds.join("、"))
    };
    format!("依你的 Feed {} 產生{}；{}；來源：{}", brief_s, topics_s, taste_s, source)
}


/// 排程分類（新欄位優先，舊資料以名稱推斷）
pub(crate) fn schedule_category(s: &Schedule) -> String {
    if !s.category.is_empty() { return s.category.clone(); }
    let n = s.name.as_str();
    if n.starts_with("主動巡視") { "patrol".into() }
    else if n == "Feed 每日產生" { "feed".into() }
    else if n == "Ideas 每日策展" { "ideas".into() }
    else if n == "每日記憶萃取" { "memory-extract".into() }
    else if n.starts_with("目標 check-in") { "goal-checkin".into() }
    else { "user".into() }
}

pub(crate) fn is_proactive_category(cat: &str) -> bool {
    ["patrol", "feed", "ideas", "memory-extract", "quiet-review"].contains(&cat)
}


/// 內建範本：(key, 名稱, prompt, kind, expr, target, mode, category)
pub(crate) fn schedule_templates() -> Vec<(&'static str, &'static str, &'static str, &'static str, &'static str, &'static str, &'static str, &'static str)> {
    vec![
        ("morning-brief", "每日晨報", "產生今日晨報：讀 MEMORY.md 與 memory/ 最近筆記，整理今日重點、待辦、目標進度，輸出到 Feed。沒有資料就誠實說沒有，不要捏造。", "cron", "30 8 * * *", "feed", "fast", "user"),
        ("patrol-morning", "主動巡視（早）", "[MEOWSE_PATROL] 巡視：檢查目標與追蹤事項有沒有逾期或需要提醒的，有才寫進 Inbox，沒有就簡短回報一切正常。", "cron", "0 9 * * *", "inbox", "fast", "patrol"),
        ("patrol-noon", "主動巡視（午）", "[MEOWSE_PATROL] 巡視：檢查今日待辦進度與未讀事項，有需要使用者處理的寫進 Inbox。", "cron", "30 12 * * *", "inbox", "fast", "patrol"),
        ("patrol-evening", "主動巡視（晚）", "[MEOWSE_PATROL] 巡視：整理今日完成事項與明日預備，寫進 Inbox。", "cron", "30 21 * * *", "inbox", "fast", "patrol"),
        ("weekly-review", "每週回顧", "產生本週回顧：目標進度、完成事項、記憶新增、下週重點，輸出到 Feed。", "cron", "0 20 * * 0", "feed", "deep", "user"),
        ("feed-daily", "Feed 每日產生", "[MEOWSE_FEED] 依 Feed brief 產生一則 Feed 短帖：讀 MEMORY.md、目標與最近筆記，引用必須來自實際來源，沒有資料就誠實說沒有。", "cron", "0 7 * * *", "feed", "fast", "feed"),
        ("ideas-daily", "Ideas 每日策展", "[MEOWSE_IDEAS] 依記憶、目標與近期對話，提出 3 個值得做的想法，每行一個，格式：標題｜說明。不要重複已略過或已存在的想法。", "cron", "30 7 * * *", "ideas", "fast", "ideas"),
        ("memory-extract", "每日記憶萃取", "[MEOWSE_EXTRACT] 從今日對話萃取值得長期記住的事實/偏好/決策，每行一條。", "cron", "0 23 * * *", "inbox", "fast", "memory-extract"),
        ("memory-tidy", "記憶整理", "整理記憶：讀 MEMORY.md 與 memory/ 筆記，去重、把過時資訊標記、重要事實提升到 MEMORY.md。修改前先列出計畫，密鑰絕不寫入。", "cron", "0 22 * * 0", "inbox", "deep", "user"),
    ]
}


impl Store {
    /// v0.6 首次/升級 seed 主動排程（flag 防重複與復活；既有同名範本只補 category 不改啟用狀態）
    pub(super) fn seed_proactive(&mut self) -> Vec<String> {
        if self.db.config.seeded_proactive { return vec![]; }
        self.db.config.seeded_proactive = true;
        let enabled = self.db.config.proactive_enabled
            && self.db.config.proactive_frequency != "off";
        let mut created: Vec<String> = Vec::new();
        for (key, title, prompt, kind, expr, target, mode, cat) in schedule_templates() {
            if !["patrol-morning","patrol-noon","patrol-evening","feed-daily","ideas-daily","memory-extract"].contains(&key) {
                continue;
            }
            if let Some(existing) = self.db.schedules.iter_mut().find(|s| s.name == title) {
                if existing.category.is_empty() { existing.category = cat.into(); }
                continue;
            }
            self.db.schedules.push(Schedule {
                id: util::new_id("sched"), name: title.into(), prompt: prompt.into(),
                kind: kind.into(), expr: expr.into(), enabled, target: target.into(),
                mode: mode.into(),
                next_run: crate::v11::schedule_next_zone(kind, expr, util::now_ms(), &self.db.config.timezone_name),
                created_at: util::now_ms(), category: cat.into(), ..Default::default()
            });
            created.push(title.into());
        }
        if !created.is_empty() {
            self.db.inbox.insert(0, InboxItem {
                id: util::new_id("inbox"),
                title: "主動功能已啟用（v0.6）".into(),
                body: format!("已{}主動排程：{}。巡邏只在有變化時通知；免打擾時段只進 Inbox 不跳通知。可在設定＞一般一鍵關閉主動訊息，或在狀態面板逐個暫停排程。",
                    if enabled { "啟用" } else { "建立但依你的設定保持停用" }, created.join("、")),
                source: "proactive-seed".into(), read: false, ts: util::now_ms(),
            });
            self.log_activity("proactive", &format!("seed 主動排程：{}", created.join("、")));
        }
        created
    }

    /// 主動 gate：回 Err(原因) 表示本次跳過（不跑 agent）。manual=true 時使用者手動執行不受頻率上限，
    /// 但 proactive 全關與目標 mute 仍擋（設定必須真的生效；要跑先改設定）。
    pub(crate) fn proactive_gate(&mut self, sched: &Schedule, now_ms: i64, manual: bool) -> Result<(), String> {
        let cat = schedule_category(sched);
        if cat == "goal-checkin" || !sched.goal_id.is_empty() {
            if let Some(g) = self.db.goals.iter().find(|g| g.id == sched.goal_id) {
                if g.muted { return Err(format!("目標「{}」已靜音提醒，跳過 check-in", g.title)); }
            }
        }
        if is_proactive_category(&cat) {
            if !self.db.config.proactive_enabled || self.db.config.proactive_frequency == "off" {
                return Err("主動訊息已關閉（設定＞一般），跳過主動排程".into());
            }
            if !manual {
                // v0.7：上限涵蓋 patrol/feed/ideas/memory-extract 逐分類計數
                let today = util::date_key(now_ms, self.db.config.timezone_offset_minutes);
                if self.db.proactive_day != today {
                    self.db.proactive_day = today.clone();
                    self.db.proactive_counts.clear();
                }
                let cap = proactive_daily_cap(&self.db.config.proactive_frequency, &cat);
                let count = self.db.proactive_counts.get(&cat).copied().unwrap_or(0);
                if count >= cap {
                    return Err(format!("今日{}已達頻率上限（{} 次），跳過",
                        match cat.as_str() { "patrol" => "巡邏", "feed" => "Feed 產生",
                            "ideas" => "Ideas 策展", "memory-extract" => "記憶萃取", _ => "主動任務" }, cap));
                }
                self.db.proactive_counts.insert(cat.clone(), count + 1);
                // 相容欄位同步（舊 UI/診斷讀 patrol_count）
                if cat == "patrol" { self.db.patrol_day = today; self.db.patrol_count = count + 1; }
            }
        }
        Ok(())
    }

    /// 是否可跳瀏覽器通知：免打擾內不跳（結果只落 Inbox）；notifications 關閉不跳
    pub(crate) fn should_notify(&self, now_ms: i64) -> bool {
        self.db.config.notifications
            && !in_quiet_hours(&self.db.config.quiet_hours, now_ms, self.db.config.timezone_offset_minutes)
    }

    /// 巡邏狀態快照（目標進度/非巡邏排程結果/未讀/記憶檔）：排除巡邏自身避免自我觸發
    pub(crate) fn patrol_snapshot(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        for g in &self.db.goals {
            parts.push(format!("goal:{}:{}:{}:{}", g.id, g.status, g.logs.len(),
                g.logs.last().map(|l| l["ts"].as_i64().unwrap_or(0)).unwrap_or(0)));
        }
        for s in &self.db.schedules {
            if schedule_category(s) == "patrol" { continue; }
            parts.push(format!("sched:{}:{}:{}", s.id,
                s.run_history.first().map(|h| h["ts"].as_i64().unwrap_or(0)).unwrap_or(0),
                s.run_history.first().and_then(|h| h["status"].as_str()).unwrap_or("")));
        }
        let unread: Vec<&str> = self.db.inbox.iter()
            .filter(|i| !i.read && i.source != "patrol" && i.source != "proactive-seed"
                && i.source != "reminder")
            .map(|i| i.id.as_str()).collect();
        parts.push(format!("unread:{}", unread.join(",")));
        for t in &self.db.tracking {
            parts.push(format!("tracking:{}:{}:{}", t.id, t.effective_status(util::now_ms()),
                t.due_at.unwrap_or(0)));
        }
        parts.push(format!("ideas-open:{}", self.db.ideas.iter().filter(|i| i.status == "open").count()));
        parts.push(format!("memory:{}", self.memory_signature()));
        parts.join("\n")
    }
    /// 快照 diff 摘要（給巡邏 prompt 與 Inbox 說明變化在哪）
    pub(crate) fn patrol_diff_summary(old: &str, new: &str) -> Vec<String> {
        if old.is_empty() { return vec!["首次巡邏（建立基準快照）".into()]; }
        let old_set: std::collections::HashSet<&str> = old.lines().collect();
        let mut out = Vec::new();
        for line in new.lines() {
            if !old_set.contains(line) {
                let label = if line.starts_with("goal:") { "目標進度有變化" }
                    else if line.starts_with("sched:") { "排程執行結果有更新" }
                    else if line.starts_with("unread:") { "未讀事項有變化" }
                    else if line.starts_with("tracking:") { "追蹤事項到期/狀態有變化" }
                    else if line.starts_with("ideas-open:") { "Ideas 數量有變化" }
                    else if line.starts_with("memory:") { "記憶有新事實" }
                    else { "狀態有變化" };
                if !out.iter().any(|x: &String| x == label) { out.push(label.into()); }
            }
        }
        out
    }

    /// 對話安靜後回顧是否到期：最後對話閒置 >4 小時、非免打擾、每日上限依 frequency、
    /// 同一閒置期只跑一次（last_quiet_review_at 晚於最後對話更新即跳過）
    pub(crate) fn quiet_review_due(&mut self, now_ms: i64) -> Result<(), String> {
        if !self.db.config.proactive_enabled || self.db.config.proactive_frequency == "off" {
            return Err("主動訊息已關閉".into());
        }
        if in_quiet_hours(&self.db.config.quiet_hours, now_ms, self.db.config.timezone_offset_minutes) {
            return Err("免打擾時段".into());
        }
        let last_chat = self.db.chats.iter().map(|c| c.updated_at).max().unwrap_or(0);
        if last_chat == 0 { return Err("尚無對話".into()); }
        if now_ms - last_chat < 4 * 3_600_000 { return Err("對話閒置未滿 4 小時".into()); }
        if self.db.last_quiet_review_at >= last_chat { return Err("本閒置期已回顧過".into()); }
        let today = util::date_key(now_ms, self.db.config.timezone_offset_minutes);
        if self.db.quiet_review_day != today { self.db.quiet_review_day = today; self.db.quiet_review_count = 0; }
        if self.db.quiet_review_count >= patrol_daily_cap(&self.db.config.proactive_frequency) {
            return Err("今日安靜回顧已達頻率上限".into());
        }
        Ok(())
    }
    pub(crate) fn mark_quiet_review(&mut self, now_ms: i64) {
        let today = util::date_key(now_ms, self.db.config.timezone_offset_minutes);
        if self.db.quiet_review_day != today { self.db.quiet_review_day = today; self.db.quiet_review_count = 0; }
        self.db.quiet_review_count += 1;
        self.db.last_quiet_review_at = now_ms;
    }

    /// 主動 prompt 注入：topics + feed brief/taste + ideas 去重清單（真值注入，非範本空話）
    pub fn augment_proactive_prompt(&self, sched: &Schedule, base: &str) -> String {
        let cat = schedule_category(sched);
        let mut out = base.to_string();
        let topics = self.db.config.proactive_topics.trim();
        if is_proactive_category(&cat) && !topics.is_empty() {
            out.push_str(&format!("\n\n使用者主動主題（優先關注）：{}", topics));
        }
        if cat == "feed" {
            let brief = self.db.config.feed_prompt.trim();
            let taste = self.db.taste.iter().take(10)
                .map(|t| format!("{}:{}", t["kind"].as_str().unwrap_or(""), t["title"].as_str().unwrap_or("")))
                .collect::<Vec<_>>().join("；");
            out.push_str(&format!("\n\nFeed brief（使用者設定真值）：{}\n口味回饋（love/discuss 多寫類似、skip/delete 少寫）：{}\n品味摘要（memory/TASTE.md）：{}",
                if brief.is_empty() { "依記憶與目標挑值得注意的事" } else { brief },
                if taste.is_empty() { "（尚無）".into() } else { taste },
                self.taste_profile_summary()));
        }
        if cat == "ideas" {
            let existing: Vec<&str> = self.db.ideas.iter().map(|i| i.title.as_str()).collect();
            let skipped: Vec<String> = self.db.taste.iter()
                .filter(|t| t["kind"].as_str() == Some("idea-skip"))
                .map(|t| t["title"].as_str().unwrap_or("").to_string()).collect();
            out.push_str(&format!("\n\n已存在想法（不要重複）：{}\n已略過主題（不要再提）：{}",
                if existing.is_empty() { "（無）".into() } else { existing.join("、") },
                if skipped.is_empty() { "（無）".into() } else { skipped.join("、") }));
        }
        out
    }
}
