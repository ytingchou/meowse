//! v0.24.14 主動提醒對話＋一鍵選項。
//!
//! 依本機既有資料 deterministic 產生提醒（不外傳、不新增外部服務、
//! 不假裝 LLM 已理解）：
//! - due（到期）：追蹤事項到期/逾期、一次性排程即將執行。
//! - open（未結案）：目標久未更新、無期限追蹤久未處理。
//! - commitment（承諾/追蹤）：過往聊天與記憶檔裡的承諾句式規則萃取
//!   （「提醒我」「我會」「- [ ]」等），誠實標示來源。
//!
//! 防打擾：總開關（reminder_enabled，另受 proactive 總開關/頻率與
//! 免打擾時段約束）、每日上限、每類上限、同一事項冷卻期、逐類開關。
//! 使用者沉默不當同意：逾時不自動執行、不升級催促，冷卻期後最多
//! 以相同措辭再提醒一次。提醒本身不執行任何敏感動作；只有使用者
//! 點「好，現在處理」才帶回對話由 agent 依既有流程處理。

#[allow(unused_imports)]
use super::*;

pub const REMINDER_CATEGORIES: [&str; 3] = ["due", "open", "commitment"];

const HOUR_MS: i64 = 3_600_000;
const DAY_MS: i64 = 24 * HOUR_MS;
/// scheduler 自動掃描節流：每小時最多掃一次（手動檢查不受此限）。
const SCAN_THROTTLE_MS: i64 = HOUR_MS;
/// 聊天承諾至少沉澱這麼久才提醒（剛說完就提醒是打擾）。
const COMMITMENT_MIN_AGE_MS: i64 = 4 * HOUR_MS;
const COMMITMENT_MAX_AGE_MS: i64 = 60 * DAY_MS;
/// 目標/追蹤多久沒動靜算未結案。
const OPEN_STALE_MS: i64 = 7 * DAY_MS;
/// 到期提醒提前量。
const DUE_LEAD_MS: i64 = DAY_MS;

#[derive(Clone, Debug)]
pub struct ReminderCandidate {
    pub key: String,
    pub category: String,
    pub title: String,
    pub detail: String,
    pub source_label: String,
    pub source_ref: String,
    pub sensitive: bool,
    /// 排序權重：越小越優先（逾期最前）。
    pub rank: i64,
}

#[derive(Clone, Debug, Default)]
pub struct ReminderRun {
    pub sent: Vec<Reminder>,
    /// 未送出時的白話原因（關閉/免打擾/上限/節流/無事項）；有送出為空。
    pub reason: String,
}

#[derive(Clone, Debug)]
pub struct ReminderChoice {
    /// handle | defer | close | mute
    pub action: String,
    pub reminder: Reminder,
    pub confirm_text: String,
    /// 只有 handle 有值：帶回對話給 agent 的 prompt。
    pub wake_prompt: Option<String>,
}

/// 每類提醒的一鍵選項（label = 使用者可直接點選的回覆文字）。
pub fn reminder_options(category: &str) -> Vec<&'static str> {
    match category {
        "due" => vec![
            "好，現在處理",
            "稍後再提醒",
            "已經完成了，結案",
            "不要再提醒這類",
        ],
        "open" => vec![
            "好，現在處理",
            "稍後再提醒",
            "不用了，結案",
            "不要再提醒這類",
        ],
        _ => vec![
            "好，現在處理",
            "稍後再提醒",
            "不用了，結案",
            "不要再提醒這類",
        ],
    }
}

fn category_label(category: &str) -> &'static str {
    match category {
        "due" => "到期事項",
        "open" => "未結案事項",
        _ => "承諾/追蹤事項",
    }
}

/// 健康/財務等敏感內容：開頭中性，避免鎖屏預覽洩漏細節。
fn looks_sensitive(text: &str) -> bool {
    [
        "醫院", "醫生", "看診", "藥", "血壓", "血糖", "健康檢查", "貸款",
        "信貸", "信用卡", "帳單", "繳費", "付款", "薪水", "股票", "密碼",
    ]
    .iter()
    .any(|k| text.contains(k))
}

fn clip(text: &str, max: usize) -> String {
    let t = text.trim();
    if t.chars().count() <= max {
        t.to_string()
    } else {
        format!("{}…", t.chars().take(max).collect::<String>())
    }
}

/// 穩定短雜湊（去重鍵用，非密碼學）。
fn short_hash(text: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in text.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{:08x}", (h >> 32) as u32 ^ h as u32)
}

fn fmt_when(ms: i64, offset_min: i64) -> String {
    util::fmt_local(ms, offset_min)
}

impl Store {
    fn reminder_category_on(&self, category: &str) -> bool {
        self.db
            .config
            .reminder_categories
            .get(category)
            .copied()
            .unwrap_or(true)
    }

    /// 三類來源候選（純讀取，不改狀態）。已關閉的類不產生候選。
    pub fn reminder_candidates(&self, now_ms: i64) -> Vec<ReminderCandidate> {
        let mut out = Vec::new();
        if self.reminder_category_on("due") {
            self.due_candidates(now_ms, &mut out);
        }
        if self.reminder_category_on("open") {
            self.open_candidates(now_ms, &mut out);
        }
        if self.reminder_category_on("commitment") {
            self.commitment_candidates(now_ms, &mut out);
        }
        out.sort_by_key(|c| c.rank);
        out
    }

    fn due_candidates(&self, now_ms: i64, out: &mut Vec<ReminderCandidate>) {
        let offset = self.db.config.timezone_offset_minutes;
        for t in &self.db.tracking {
            if t.status == "done" {
                continue;
            }
            let Some(due) = t.due_at else { continue };
            if due > now_ms + DUE_LEAD_MS {
                continue;
            }
            let overdue = due < now_ms;
            out.push(ReminderCandidate {
                key: format!("tracking:{}", t.id),
                category: "due".into(),
                title: clip(&t.title, 60),
                detail: if overdue {
                    format!("已逾期（原定期限 {}）。", fmt_when(due, offset))
                } else {
                    format!("期限是 {}，快到了。", fmt_when(due, offset))
                },
                source_label: "追蹤事項".into(),
                source_ref: format!("tracking:{}", t.id),
                sensitive: looks_sensitive(&format!("{} {}", t.title, t.detail)),
                rank: if overdue { 0 } else { 10 },
            });
        }
        for s in &self.db.schedules {
            if !s.enabled || s.kind != "once" || is_proactive_category(&schedule_category(s)) {
                continue;
            }
            let Some(next) = s.next_run else { continue };
            if next < now_ms || next > now_ms + DUE_LEAD_MS {
                continue;
            }
            out.push(ReminderCandidate {
                key: format!("schedule:{}", s.id),
                category: "due".into(),
                title: clip(&s.name, 60),
                detail: format!(
                    "你設的一次性排程將在 {} 執行，先跟你確認還需要嗎？",
                    fmt_when(next, offset)
                ),
                source_label: "排程".into(),
                source_ref: format!("schedule:{}", s.id),
                sensitive: looks_sensitive(&format!("{} {}", s.name, s.prompt)),
                rank: 20,
            });
        }
    }

    fn open_candidates(&self, now_ms: i64, out: &mut Vec<ReminderCandidate>) {
        for g in &self.db.goals {
            if g.status == "done" || g.muted {
                continue;
            }
            let last = g
                .logs
                .iter()
                .filter_map(|l| l["ts"].as_i64())
                .max()
                .unwrap_or(g.created_at);
            if last == 0 || now_ms - last < OPEN_STALE_MS {
                continue;
            }
            let days = (now_ms - last) / DAY_MS;
            out.push(ReminderCandidate {
                key: format!("goal:{}", g.id),
                category: "open".into(),
                title: clip(&g.title, 60),
                detail: format!("這個目標已經 {} 天沒有新進度了，還要繼續推進嗎？", days),
                source_label: "目標".into(),
                source_ref: format!("goal:{}", g.id),
                sensitive: looks_sensitive(&format!("{} {}", g.title, g.detail)),
                rank: 30,
            });
        }
        for t in &self.db.tracking {
            if t.status == "done" || t.due_at.is_some() {
                continue;
            }
            if t.created_at == 0 || now_ms - t.created_at < OPEN_STALE_MS {
                continue;
            }
            let days = (now_ms - t.created_at) / DAY_MS;
            out.push(ReminderCandidate {
                key: format!("tracking-open:{}", t.id),
                category: "open".into(),
                title: clip(&t.title, 60),
                detail: format!("這件追蹤事項放了 {} 天還沒結案，要處理還是先結案？", days),
                source_label: "追蹤事項".into(),
                source_ref: format!("tracking:{}", t.id),
                sensitive: looks_sensitive(&format!("{} {}", t.title, t.detail)),
                rank: 40,
            });
        }
    }

    fn commitment_candidates(&self, now_ms: i64, out: &mut Vec<ReminderCandidate>) {
        self.chat_commitments(now_ms, out);
        self.memory_commitments(out);
    }

    fn chat_commitments(&self, now_ms: i64, out: &mut Vec<ReminderCandidate>) {
        const USER_MARKERS: [&str; 9] = [
            "提醒我", "記得提醒", "不要忘記", "別忘了", "要記得", "我答應",
            "我承諾", "待辦", "- [ ]",
        ];
        const ASSISTANT_MARKERS: [&str; 4] =
            ["我會提醒", "我會幫你盯", "我會追蹤", "我會記得提醒"];
        for chat in &self.db.chats {
            if chat.archived {
                continue;
            }
            for m in &chat.messages {
                let age = now_ms - m.ts;
                if m.ts == 0
                    || !(COMMITMENT_MIN_AGE_MS..=COMMITMENT_MAX_AGE_MS).contains(&age)
                {
                    continue;
                }
                let text = m.text.trim();
                let n = text.chars().count();
                if !(6..=200).contains(&n) || text.contains("[MEOWSE_") {
                    continue;
                }
                let hit = match m.role.as_str() {
                    "user" => USER_MARKERS.iter().any(|k| text.contains(k)),
                    "assistant" => ASSISTANT_MARKERS.iter().any(|k| text.contains(k)),
                    _ => false,
                };
                if !hit {
                    continue;
                }
                out.push(ReminderCandidate {
                    key: format!("chat:{}:{}", chat.id, m.id),
                    category: "commitment".into(),
                    title: clip(text, 60),
                    detail: "這是之前對話裡提到的事，怕你忘了，先提醒一下。".into(),
                    source_label: format!("對話「{}」", clip(&chat.title, 30)),
                    source_ref: format!("chat:{}:{}", chat.id, m.id),
                    sensitive: looks_sensitive(text),
                    rank: 50,
                });
            }
        }
    }

    fn memory_commitments(&self, out: &mut Vec<ReminderCandidate>) {
        const MARKERS: [&str; 6] = ["- [ ]", "待辦", "不要忘記", "承諾", "記得提醒", "提醒我"];
        let mut scanned = 0usize;
        for f in self.memory_files() {
            let rel = f["path"].as_str().unwrap_or("");
            // 只掃長期記憶與每日筆記，不掃身分/規則檔（那是設定不是承諾）
            if rel != "MEMORY.md" && !rel.starts_with("memory/") {
                continue;
            }
            if rel.ends_with("INDEX.md") || f["size"].as_i64().unwrap_or(0) > 262_144 {
                continue;
            }
            let content = effects::read_string(self.home.join(rel)).unwrap_or_default();
            for line in content.lines() {
                scanned += 1;
                if scanned > 20_000 {
                    return;
                }
                let t = line.trim().trim_start_matches("- ").trim();
                let t = t.strip_prefix("[ ]").map(|s| s.trim()).unwrap_or(t);
                let n = t.chars().count();
                if !(6..=160).contains(&n) || !MARKERS.iter().any(|k| line.contains(k)) {
                    continue;
                }
                out.push(ReminderCandidate {
                    key: format!("memory:{}:{}", rel, short_hash(t)),
                    category: "commitment".into(),
                    title: clip(t, 60),
                    detail: "這是記憶裡記著還沒結案的事，先提醒一下。".into(),
                    source_label: format!("記憶 {}", rel),
                    source_ref: format!("memory:{}", rel),
                    sensitive: looks_sensitive(t),
                    rank: 60,
                });
            }
        }
    }

    /// 同一事項是否還在冷卻/已結案（不重複追問）。
    fn reminder_blocked(&self, key: &str, now_ms: i64) -> bool {
        let cooldown = self.db.config.reminder_cooldown_hours.clamp(1, 24 * 30) * HOUR_MS;
        self.db.reminders.iter().any(|r| {
            r.key == key
                && (r.status == "closed"
                    || r.status == "muted"
                    || r.defer_until > now_ms
                    || now_ms - r.last_sent_at < cooldown)
        })
    }

    fn reminder_gate(&self, now_ms: i64, manual: bool) -> Option<String> {
        let cfg = &self.db.config;
        if !cfg.reminder_enabled {
            return Some("主動提醒已關閉（設定＞一般），不提醒".into());
        }
        if !cfg.proactive_enabled || cfg.proactive_frequency == "off" {
            return Some("主動訊息已關閉（設定＞一般），不提醒".into());
        }
        if cfg.reminder_daily_cap <= 0 {
            return Some("主動提醒每日上限設為 0，不提醒".into());
        }
        if !manual
            && in_quiet_hours(&cfg.quiet_hours, now_ms, cfg.timezone_offset_minutes)
        {
            return Some("免打擾時段，先不提醒".into());
        }
        if !manual
            && self.db.reminder_last_scan_at > 0
            && now_ms - self.db.reminder_last_scan_at < SCAN_THROTTLE_MS
        {
            return Some("剛掃描過，稍後再檢查".into());
        }
        None
    }

    /// 產生並送出提醒到主對話（附一鍵選項卡）+ Inbox。
    /// manual=true 為使用者按「現在檢查」：跳過免打擾與掃描節流，
    /// 但開關/上限/冷卻/逐類開關照樣生效。呼叫端負責 save。
    pub fn generate_reminders(&mut self, now_ms: i64, manual: bool) -> ReminderRun {
        if let Some(reason) = self.reminder_gate(now_ms, manual) {
            return ReminderRun { sent: vec![], reason };
        }
        self.db.reminder_last_scan_at = now_ms;
        // 每日計數與 proactive 共用 proactive_day 換日重置
        let today = util::date_key(now_ms, self.db.config.timezone_offset_minutes);
        if self.db.proactive_day != today {
            self.db.proactive_day = today;
            self.db.proactive_counts.clear();
        }
        let daily_cap = self.db.config.reminder_daily_cap.clamp(1, 20);
        // 每類上限：可設定；0 = 自動（每日上限一半向上取整），避免單類洗版
        let per_category_cap = if self.db.config.reminder_category_cap > 0 {
            self.db.config.reminder_category_cap.clamp(1, 20).min(daily_cap)
        } else {
            ((daily_cap + 1) / 2).max(1)
        };
        let mut sent = Vec::new();
        // 從未提醒過的事項優先於冷卻後重送，避免舊事項長期擠掉新事項
        let mut candidates = self.reminder_candidates(now_ms);
        candidates.sort_by_key(|c| {
            (self.db.reminders.iter().any(|r| r.key == c.key), c.rank)
        });
        for cand in candidates {
            let total = self.db.proactive_counts.get("reminder").copied().unwrap_or(0);
            if total >= daily_cap {
                break;
            }
            let cat_key = format!("reminder:{}", cand.category);
            let cat_count = self.db.proactive_counts.get(&cat_key).copied().unwrap_or(0);
            if cat_count >= per_category_cap || self.reminder_blocked(&cand.key, now_ms) {
                continue;
            }
            let reminder = self.deliver_reminder(&cand, now_ms);
            *self.db.proactive_counts.entry("reminder".into()).or_insert(0) += 1;
            *self.db.proactive_counts.entry(cat_key).or_insert(0) += 1;
            sent.push(reminder);
        }
        let reason = if sent.is_empty() {
            "目前沒有需要提醒的事（或都在冷卻/已達今日上限）".into()
        } else {
            String::new()
        };
        ReminderRun { sent, reason }
    }

    fn main_chat_id(&mut self, now_ms: i64) -> String {
        if let Some(c) = self.db.chats.iter().find(|c| c.is_main) {
            return c.id.clone();
        }
        if let Some(c) = self.db.chats.first() {
            return c.id.clone();
        }
        let id = util::new_id("chat");
        self.db.chats.push(Chat {
            id: id.clone(),
            title: "主對話".into(),
            is_main: true,
            created_at: now_ms,
            updated_at: now_ms,
            ..Default::default()
        });
        id
    }

    fn deliver_reminder(&mut self, cand: &ReminderCandidate, now_ms: i64) -> Reminder {
        let chat_id = self.main_chat_id(now_ms);
        let card_id = util::new_id("card");
        // 既有同 key 提醒重送：沿用紀錄、舊選項卡停用，避免兩張卡都能點
        let existing = self
            .db
            .reminders
            .iter()
            .position(|r| r.key == cand.key);
        let (reminder_id, old_card) = match existing {
            Some(i) => (self.db.reminders[i].id.clone(), self.db.reminders[i].card_id.clone()),
            None => (util::new_id("rem"), String::new()),
        };
        let headline = if cand.sensitive {
            "有一件你之前提到的事需要確認，細節在下面。".to_string()
        } else {
            format!("提醒你：{}", cand.title)
        };
        let body = format!(
            "{}\n\n{}\n（為什麼提醒：{}，來源：{}。不想再收到這類提醒，點下面選項即可。）",
            headline, cand.detail, category_label(&cand.category), cand.source_label
        );
        let question = if cand.sensitive {
            "要怎麼處理這件事？".to_string()
        } else {
            format!("「{}」要怎麼處理？", cand.title)
        };
        let card = json!({
            "type": "options", "id": card_id, "question": question,
            "options": reminder_options(&cand.category).iter()
                .map(|o| json!({"label": o, "value": o})).collect::<Vec<_>>(),
            "answered": Value::Null,
            "reminderId": reminder_id, "reminderCategory": cand.category,
        });
        if let Some(chat) = self.db.chats.iter_mut().find(|c| c.id == chat_id) {
            if !old_card.is_empty() {
                for m in chat.messages.iter_mut() {
                    if let Some(c) = m.card.as_mut() {
                        if c["id"].as_str() == Some(&old_card) && c["answered"].is_null() {
                            c["answered"] = json!("（已重新提醒）");
                        }
                    }
                }
            }
            chat.messages.push(Msg {
                id: util::new_id("msg"),
                role: "assistant".into(),
                text: body.clone(),
                ts: now_ms,
                card: Some(card),
                ..Default::default()
            });
            chat.updated_at = now_ms;
        }
        self.db.inbox.insert(
            0,
            InboxItem {
                id: util::new_id("inbox"),
                title: if cand.sensitive {
                    "有一件待確認事項".into()
                } else {
                    format!("提醒：{}", cand.title)
                },
                body: format!("{}（來源：{}）", cand.detail, cand.source_label),
                source: "reminder".into(),
                read: false,
                ts: now_ms,
            },
        );
        let reminder = Reminder {
            id: reminder_id,
            key: cand.key.clone(),
            category: cand.category.clone(),
            title: cand.title.clone(),
            body,
            source_label: cand.source_label.clone(),
            source_ref: cand.source_ref.clone(),
            status: "sent".into(),
            sensitive: cand.sensitive,
            chat_id,
            card_id,
            created_at: existing
                .map(|i| self.db.reminders[i].created_at)
                .unwrap_or(now_ms),
            last_sent_at: now_ms,
            defer_until: 0,
            chosen_option: String::new(),
            chosen_at: 0,
            send_count: existing.map(|i| self.db.reminders[i].send_count + 1).unwrap_or(1),
        };
        match existing {
            Some(i) => self.db.reminders[i] = reminder.clone(),
            None => self.db.reminders.push(reminder.clone()),
        }
        // 狀態清單保留上限：只留最近 200 筆（結案的先淘汰）
        if self.db.reminders.len() > 200 {
            self.db.reminders.sort_by_key(|r| r.last_sent_at);
            let excess = self.db.reminders.len() - 200;
            self.db.reminders.drain(..excess);
        }
        self.log_activity(
            "reminder",
            &format!("主動提醒（{}）：{}", category_label(&cand.category), cand.title),
        );
        reminder
    }

    /// 使用者點了一鍵選項：實際改狀態。handle 才回 wake_prompt，
    /// 其餘不喚醒 agent、不自動執行任何動作。呼叫端負責 save。
    pub fn apply_reminder_choice(
        &mut self,
        reminder_id: &str,
        value: &str,
        now_ms: i64,
    ) -> Result<ReminderChoice, String> {
        let action = match value.trim() {
            "好，現在處理" | "handle" => "handle",
            "稍後再提醒" | "defer" => "defer",
            "不用了，結案" | "已經完成了，結案" | "close" => "close",
            "不要再提醒這類" | "mute" => "mute",
            other => return Err(format!("不認識的提醒選項「{}」", other)),
        };
        let idx = self
            .db
            .reminders
            .iter()
            .position(|r| r.id == reminder_id)
            .ok_or("找不到這則提醒（可能已被清除）")?;
        let (category, title, source_label, source_ref) = {
            let r = &self.db.reminders[idx];
            (
                r.category.clone(),
                r.title.clone(),
                r.source_label.clone(),
                r.source_ref.clone(),
            )
        };
        let confirm_text = match action {
            "handle" => format!("好，我們現在處理「{}」。", title),
            "defer" => format!("好，「{}」明天再提醒你，期間不會重複追問。", title),
            "close" => self.close_reminder_source(&source_ref, &title, now_ms),
            _ => {
                self.db
                    .config
                    .reminder_categories
                    .insert(category.clone(), false);
                format!(
                    "好，之後不再提醒{}（設定＞一般可重新開啟）。",
                    category_label(&category)
                )
            }
        };
        let r = &mut self.db.reminders[idx];
        r.status = match action {
            "handle" => "handling",
            "defer" => "deferred",
            "close" => "closed",
            _ => "muted",
        }
        .into();
        r.defer_until = if action == "defer" { now_ms + DAY_MS } else { 0 };
        r.chosen_option = value.trim().to_string();
        r.chosen_at = now_ms;
        let reminder = r.clone();
        self.log_activity(
            "reminder",
            &format!("提醒選項「{}」：{}", value.trim(), title),
        );
        let wake_prompt = (action == "handle").then(|| {
            format!(
                "[主動提醒] 使用者選擇現在處理這件事：「{}」（{}，來源：{}）。\
                 請先確認現況與下一步，帶著使用者處理；涉及分享、對外傳送或\
                 不可逆動作時，依既有規則先問使用者，不要自行執行。",
                title,
                category_label(&category),
                source_label
            )
        });
        Ok(ReminderChoice {
            action: action.into(),
            reminder,
            confirm_text,
            wake_prompt,
        })
    }

    /// 結案的實際狀態變化：到期追蹤事項同步標完成；目標/承諾只關提醒，
    /// 不擅自把目標標完成（那是使用者的決定）。
    fn close_reminder_source(&mut self, source_ref: &str, title: &str, now_ms: i64) -> String {
        if let Some(tid) = source_ref.strip_prefix("tracking:") {
            if let Some(t) = self.db.tracking.iter_mut().find(|t| t.id == tid) {
                if t.status != "done" {
                    t.status = "done".into();
                    t.completed_at = Some(now_ms);
                    return format!("好，「{}」已結案，追蹤事項同步標為完成。", title);
                }
            }
        }
        format!("好，「{}」已結案，之後不再提醒這件。", title)
    }

    /// 提醒狀態快照（設定頁/API 顯示用）。
    pub fn reminders_json(&self) -> Value {
        let cfg = &self.db.config;
        json!({
            "enabled": cfg.reminder_enabled,
            "dailyCap": cfg.reminder_daily_cap,
            "categoryCap": cfg.reminder_category_cap,
            "cooldownHours": cfg.reminder_cooldown_hours,
            "categories": REMINDER_CATEGORIES.iter().map(|c| {
                json!({"key": c, "label": category_label(c),
                       "enabled": self.reminder_category_on(c)})
            }).collect::<Vec<_>>(),
            "sentToday": self.db.proactive_counts.get("reminder").copied().unwrap_or(0),
            "reminders": self.db.reminders.iter().rev().take(50)
                .map(|r| serde_json::to_value(r).unwrap_or(json!({})))
                .collect::<Vec<_>>(),
        })
    }
}
