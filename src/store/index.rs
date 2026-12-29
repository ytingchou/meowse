// Phase3 拆分：自 src/store.rs 機械搬移，行為不變。
#[allow(unused_imports)]
use super::*;



/// Phase5：overview_json 截斷 helper（原 closure 本體逐字搬移）
fn overview_trunc(s: &str, n: usize) -> String {
    let t: String = s.chars().take(n).collect();
    if s.chars().count() > n { format!("{}…", t) } else { t }
}

impl Store {

    /// 驗證並套用身分設定；None 表示不改該欄位。回傳錯誤訊息字串。
    pub(crate) fn apply_identity(
        &mut self,
        name: Option<&str>,
        emoji: Option<&str>,
        personality: Option<&str>,
        theme: Option<&str>,
    ) -> Result<(), String> {
        if let Some(n) = name {
            let n = n.trim();
            if n.is_empty() || n.chars().count() > 24 {
                return Err("助理名字需為 1–24 字".into());
            }
            self.db.config.assistant_name = n.to_string();
        }
        if let Some(e) = emoji {
            let e = e.trim();
            if e.is_empty() || e.chars().count() > 4 {
                return Err("頭像 emoji 需為 1–4 個字元".into());
            }
            self.db.config.assistant_emoji = e.to_string();
        }
        if let Some(p) = personality {
            if p.chars().count() > 200 {
                return Err("個性描述最多 200 字".into());
            }
            self.db.config.personality = p.trim().to_string();
        }
        if let Some(t) = theme {
            if !["system", "light", "dark"].contains(&t) {
                return Err("theme 只能是 system / light / dark".into());
            }
            self.db.config.theme = t.to_string();
        }
        self.sync_identity_file();
        Ok(())
    }

    /// 把 config 的名字/emoji/個性同步回 IDENTITY.md 對應三行（只換
    /// `- 名字：`/`- 頭像：`/`- 個性：` 開頭的行，其餘使用者內容不動；
    /// 檔案不存在或沒有這些行就不建立/不硬塞）。system prompt 同時注入
    /// config 與 IDENTITY.md，兩處不一致會讓助理自稱舊名字。
    pub(crate) fn sync_identity_file(&self) {
        let path = self.home.join("IDENTITY.md");
        let Ok(content) = crate::effects::read_string(&path) else { return };
        let cfg = &self.db.config;
        let mut changed = false;
        let lines: Vec<String> = content.lines().map(|line| {
            let trimmed = line.trim_start();
            let replacement = if trimmed.starts_with("- 名字：") || trimmed.starts_with("- 名字:") {
                Some(format!("- 名字：{}", cfg.assistant_name))
            } else if trimmed.starts_with("- 頭像：") || trimmed.starts_with("- 頭像:") {
                Some(format!("- 頭像：{}", cfg.assistant_emoji))
            } else if trimmed.starts_with("- 個性：") || trimmed.starts_with("- 個性:") {
                Some(format!("- 個性：{}", cfg.personality))
            } else { None };
            match replacement {
                Some(r) if r != line => { changed = true; r }
                _ => line.to_string(),
            }
        }).collect();
        if changed {
            let mut out = lines.join("\n");
            if content.ends_with('\n') { out.push('\n'); }
            let _ = crate::effects::write_bytes(&path, out.as_bytes());
        }
    }


    /// toggle 一則訊息的 emoji 反應，回傳更新後的反應清單
    pub(crate) fn toggle_reaction(&mut self, chat_id: &str, msg_id: &str, emoji: &str) -> Result<Vec<String>, String> {
        const ALLOWED: [&str; 8] = ["👍", "❤️", "😂", "🎉", "👀", "🙏", "🐱", "🔥"];
        if !ALLOWED.contains(&emoji) {
            return Err(format!("不支援的反應：{}", emoji));
        }
        let chat = self
            .db
            .chats
            .iter_mut()
            .find(|c| c.id == chat_id)
            .ok_or("找不到對話")?;
        let msg = chat
            .messages
            .iter_mut()
            .find(|m| m.id == msg_id)
            .ok_or("找不到訊息")?;
        if let Some(i) = msg.reactions.iter().position(|r| r == emoji) {
            msg.reactions.remove(i);
        } else {
            msg.reactions.push(emoji.to_string());
        }
        Ok(msg.reactions.clone())
    }


    /// 跨對話搜尋（標題 + 訊息內容），回傳含摘要片段的命中清單
    /// v0.16 啟動背景預熱搜尋索引（首次搜尋不卡 1.6s）
    pub fn warm_search_index(&self) {
        let mut idx = self.chat_index.write_recover();
        idx.sync(&self.db);
    }

    pub fn search_index_docs(&self) -> usize {
        self.chat_index.read_recover().docs.len()
    }

    /// v0.24.1 索引瘦身量測/預算用：文件數、postings 條目、估算 bytes。
    pub fn search_index_stats(&self) -> Value {
        self.chat_index.read_recover().stats()
    }


    pub fn search_chats(&self, q: &str, limit: usize) -> Vec<Value> {
        let q = q.trim();
        if q.is_empty() || limit == 0 {
            return vec![];
        }
        let ql = q.to_lowercase();
        let ql_chars: Vec<char> = ql.chars().collect();
        let snippet = |text: &str| -> Option<String> {
            let chars: Vec<char> = text.chars().collect();
            let lower: Vec<char> = text.to_lowercase().chars().collect();
            if ql_chars.is_empty() || lower.len() < ql_chars.len() {
                return None;
            }
            for i in 0..=(lower.len() - ql_chars.len()) {
                if lower[i..i + ql_chars.len()] == ql_chars[..] {
                    let start = i.saturating_sub(30);
                    let end = (i + ql_chars.len() + 50).min(chars.len());
                    let mut out = String::new();
                    if start > 0 { out.push('…'); }
                    out.extend(&chars[start..end]);
                    if end < chars.len() { out.push('…'); }
                    return Some(out.replace('\n', " "));
                }
            }
            None
        };
        // v0.8 bigram 倒排取候選 → 子字串驗證；v0.24.1 doc 不存內文，
        // 驗證/snippet 回 Db 取原文（pos 定位），排序/limit 語意不變
        // （updatedAt 降冪、對話序、標題先於訊息、訊息新到舊），
        // top-k 用 select_nth 取代全排序（鍵為全序，結果逐筆相同）。
        let mut idx = self.chat_index.write_recover();
        idx.sync(&self.db);
        let live: HashMap<&str, (usize, &Chat)> = self.db.chats.iter().enumerate()
            .map(|(i, c)| (c.id.as_str(), (i, c))).collect();
        let mut hits: Vec<(i64, usize, usize, u32)> = Vec::new();
        // 候選 doc id 遞增、同對話文件多半相鄰：快取上次 chat 查找，
        // 避免每候選一次字串 HashMap 查詢（common 詞上萬候選）。
        let mut cached: Option<(u32, usize, &Chat)> = None;
        for id in idx.candidates(&ql) {
            let doc = &idx.docs[id as usize];
            if !doc.alive {
                continue;
            }
            let (order, chat) = match cached {
                Some((ci, o, c)) if ci == doc.chat_idx => (o, c),
                _ => {
                    let Some(chat_id) = idx.chat_ids.get(doc.chat_idx as usize) else { continue };
                    let Some((o, c)) = live.get(chat_id.as_str()) else { continue };
                    cached = Some((doc.chat_idx, *o, c));
                    (*o, *c)
                }
            };
            let text = if doc.pos == u32::MAX {
                chat.title.as_str()
            } else {
                match chat.messages.get(doc.pos as usize) {
                    Some(m) => m.text.as_str(),
                    None => continue,
                }
            };
            if !contains_lower(text, &ql, doc.has_cased) {
                continue;
            }
            let pos = if doc.pos == u32::MAX { usize::MAX } else { doc.pos as usize };
            hits.push((chat.updated_at, order, pos, id));
        }
        let cmp = |a: &(i64, usize, usize, u32), b: &(i64, usize, usize, u32)| {
            b.0.cmp(&a.0).then(a.1.cmp(&b.1)).then(b.2.cmp(&a.2))
        };
        if hits.len() > limit {
            hits.select_nth_unstable_by(limit - 1, cmp);
            hits.truncate(limit);
        }
        hits.sort_by(cmp);
        hits.into_iter().filter_map(|(_, _, _, id)| {
            let doc = &idx.docs[id as usize];
            let chat_id = idx.chat_ids.get(doc.chat_idx as usize)?;
            let (_, chat) = live.get(chat_id.as_str())?;
            if doc.pos == u32::MAX {
                let sn = snippet(&chat.title)?;
                Some(json!({
                    "chatId": chat.id, "chatTitle": chat.title, "archived": chat.archived,
                    "msgId": "", "role": "title", "snippet": sn, "ts": chat.updated_at}))
            } else {
                let m = chat.messages.get(doc.pos as usize)?;
                let sn = snippet(&m.text)?;
                Some(json!({
                    "chatId": chat.id, "chatTitle": chat.title, "archived": chat.archived,
                    "msgId": m.id, "role": m.role, "snippet": sn, "ts": m.ts}))
            }
        }).collect()
    }


    /// 標記通知已讀：id 為 None 時全部標記；回傳剩餘未讀數
    pub(crate) fn mark_inbox_read(&mut self, id: Option<&str>) -> usize {
        for item in self.db.inbox.iter_mut() {
            if id.map(|i| i == item.id).unwrap_or(true) {
                item.read = true;
            }
        }
        self.db.inbox.iter().filter(|i| !i.read).count()
    }


    /// 首頁「今日概覽」聚合（全部來自真實儲存資料，不假造）
    pub fn overview_json(&self, pending_approvals: usize) -> Value {
        let offset = self.db.config.timezone_offset_minutes;
        let now = util::now_ms();
        let civil = util::civil_from_ms(now, offset);
        let greeting = match civil.hour {
            5..=10 => "早安",
            11..=13 => "午安",
            14..=17 => "下午好",
            18..=22 => "晚安",
            _ => "夜深了",
        };
        let today = util::date_key(now, offset);
        let day = self
            .db
            .usage_days
            .iter()
            .find(|d| d["date"].as_str() == Some(today.as_str()))
            .cloned()
            .unwrap_or(json!({"tokens":0,"cost":0.0,"costKnown":false}));
        let (active_goals, upcoming) = self.overview_goals_upcoming();
        let today_json = self.overview_today_json(now, &civil, pending_approvals, &active_goals, &upcoming);
        json!({
            "greeting": greeting,
            "today": today_json,
            "date": today,
            "weekday": civil.weekday,
            "identity": self.identity_json(),
            "counts": {
                "activeGoals": self.db.goals.iter().filter(|g| g.status != "done").count(),
                "doneGoals": self.db.goals.iter().filter(|g| g.status == "done").count(),
                "enabledSchedules": self.db.schedules.iter().filter(|s| s.enabled).count(),
                "openIdeas": self.db.ideas.iter().filter(|i| i.status == "open").count(),
                "unreadInbox": self.db.inbox.iter().filter(|i| !i.read).count(),
                "runningSubagents": self.db.subagents.iter().filter(|s| s.status == "running").count(),
                "activeTracking": self.db.tracking.iter().filter(|t| t.status != "done").count(),
                "overdueTracking": self.db.tracking.iter().filter(|t| t.effective_status(now) == "overdue").count(),
                "pendingApprovals": pending_approvals,
                "chats": self.db.chats.iter().filter(|c| !c.archived).count(),
            },
            "activeGoals": active_goals,
            "upcomingSchedules": upcoming,
            "latestFeed": self.db.feed.iter().take(3)
                .map(|f| json!({"id": f.id, "title": f.title, "body": overview_trunc(&f.body, 240),
                                "source": f.source, "ts": f.ts}))
                .collect::<Vec<_>>(),
            "latestInbox": self.db.inbox.iter().take(5)
                .map(|i| json!({"id": i.id, "title": i.title, "body": overview_trunc(&i.body, 240),
                                "source": i.source, "read": i.read, "ts": i.ts}))
                .collect::<Vec<_>>(),
            "runningSubagents": self.db.subagents.iter().filter(|s| s.status == "running").take(5)
                .map(|s| json!({"id": s.id, "task": overview_trunc(&s.task, 120), "status": s.status,
                                "chatId": s.chat_id, "createdAt": s.created_at}))
                .collect::<Vec<_>>(),
            "overdueTracking": self.db.tracking.iter()
                .filter(|t| t.effective_status(now) == "overdue").take(5)
                .map(|t| t.to_json(now)).collect::<Vec<_>>(),
            "usage": {"todayTokens": day["tokens"], "todayCost": day["cost"], "costKnown": day["costKnown"]},
        })
    }

    /// Phase5：overview_json 階段抽出（本體逐字搬移）
    fn overview_goals_upcoming(&self) -> (Vec<Value>, Vec<Value>) {
        let active_goals: Vec<Value> = self
            .db
            .goals
            .iter()
            .filter(|g| g.status != "done")
            .take(5)
            .map(|g| json!({"id": g.id, "title": g.title, "status": g.status,
                            "logCount": g.logs.len(), "createdAt": g.created_at}))
            .collect();
        let mut upcoming: Vec<&Schedule> = self
            .db
            .schedules
            .iter()
            .filter(|s| s.enabled && s.next_run.is_some())
            .collect();
        upcoming.sort_by_key(|s| s.next_run.unwrap_or(i64::MAX));
        let upcoming: Vec<Value> = upcoming
            .iter()
            .take(5)
            .map(|s| json!({"id": s.id, "name": s.name, "nextRun": s.next_run,
                            "target": s.target, "missed": s.missed}))
            .collect();
        (active_goals, upcoming)
    }

    /// Phase5：overview_json 階段抽出（本體逐字搬移）
    fn overview_today_json(&self, now: i64, civil: &util::Civil, pending_approvals: usize,
        active_goals: &[Value], upcoming: &[Value]) -> Value {
        // v0.22 首頁「今天要做什麼」：晨報摘要＋到期/逾期＋待核准＋繼續上次對話＋情境 chip
        let due_soon: Vec<Value> = {
            let mut items: Vec<&Tracking> = self.db.tracking.iter()
                .filter(|t| t.status != "done")
                .filter(|t| t.due_at.map(|d| d <= now + 3 * 86_400_000).unwrap_or(false))
                .collect();
            items.sort_by_key(|t| t.due_at.unwrap_or(i64::MAX));
            items.iter().take(5).map(|t| t.to_json(now)).collect()
        };
        let mut recent: Vec<&Chat> = self.db.chats.iter().filter(|c| !c.archived).collect();
        recent.sort_by_key(|c| std::cmp::Reverse(c.updated_at));
        let recent_chats: Vec<Value> = recent.iter().take(3).map(|c| {
            let last = c.messages.last();
            json!({"id": c.id, "title": c.title, "updatedAt": c.updated_at,
                   "messageCount": c.messages.len(), "hasDraft": !c.draft.trim().is_empty(),
                   "lastRole": last.map(|m| m.role.clone()).unwrap_or_default(),
                   "snippet": last.map(|m| overview_trunc(&m.text.replace('\n', " "), 90)).unwrap_or_default()})
        }).collect();
        let resume = recent.iter().find(|c| !c.draft.trim().is_empty()
            || c.messages.last().map(|m| m.role == "user").unwrap_or(false))
            .map(|c| json!({"chatId": c.id, "title": c.title,
                "kind": if c.draft.trim().is_empty() { "unanswered" } else { "draft" },
                "snippet": overview_trunc(if c.draft.trim().is_empty() {
                    c.messages.last().map(|m| m.text.as_str()).unwrap_or("")
                } else { c.draft.as_str() }, 120),
                "updatedAt": c.updated_at}));
        let overdue_n = self.db.tracking.iter()
            .filter(|t| t.effective_status(now) == "overdue").count();
        let mut summary_parts: Vec<String> = Vec::new();
        if pending_approvals > 0 { summary_parts.push(format!("{} 件待你核准", pending_approvals)); }
        if overdue_n > 0 { summary_parts.push(format!("{} 件追蹤已逾期", overdue_n)); }
        else if !due_soon.is_empty() { summary_parts.push(format!("{} 件追蹤 3 天內到期", due_soon.len())); }
        let active_goal_n = self.db.goals.iter().filter(|g| g.status != "done").count();
        if active_goal_n > 0 { summary_parts.push(format!("{} 個目標進行中", active_goal_n)); }
        if let Some(s0) = upcoming.first() {
            summary_parts.push(format!("下一個排程「{}」", s0["name"].as_str().unwrap_or("")));
        }
        let summary = if summary_parts.is_empty() {
            "今天沒有待處理的事，可以直接開始一件新的。".to_string()
        } else { summary_parts.join(" · ") };
        let mut chips: Vec<Value> = Vec::new();
        let mut chip = |label: &str, text: String, send: bool| {
            chips.push(json!({"label": label, "text": text, "send": send}));
        };
        match civil.hour {
            5..=10 => chip("給我今日晨報", "給我今日晨報：先講今天最重要的事，再列待辦與風險。".into(), true),
            11..=16 => chip("整理下午進度", "整理目前進度：做完了什麼、卡在哪、下一步先做什麼？".into(), true),
            17..=22 => chip("收尾今天", "幫我收尾今天：整理完成事項、未完事項與明天第一件事。".into(), true),
            _ => chip("記下明天的事", "幫我記下明天要做的事：".into(), false),
        }
        if civil.weekday == 5 {
            chip("本週回顧", "做本週回顧：完成、未完成、下週優先順序。".into(), true);
        }
        if overdue_n > 0 {
            chip("處理逾期待辦", "列出已逾期的追蹤事項，依重要性排序並建議先處理哪件。".into(), true);
        }
        if pending_approvals > 0 {
            chip("看待核准", "說明目前待核准的事項與各自的風險。".into(), true);
        }
        if let Some(c0) = recent.first() {
            if !c0.messages.is_empty() {
                chip("繼續上次對話", format!("繼續「{}」：先摘要上次做到哪，再給下一步。", c0.title), true);
            }
        }
        chip("整理我的目標進度", "整理我的目標進度，指出最該推進的一個。".into(), true);
        let today_json = json!({
            "summary": summary,
            "dueTracking": due_soon,
            "activeGoals": active_goals.to_vec(),
            "pendingApprovals": pending_approvals,
            "upcomingSchedules": upcoming.to_vec(),
            "recentChats": recent_chats,
            "resume": resume,
            "chips": chips,
        });
        today_json
    }


    #[allow(dead_code)] // Phase3 窄化後顯露：保留供平台/未來呼叫，行為不變
    pub(super) fn add_usage(&mut self, usage: &Value) {
        self.add_usage_model(usage, "");
    }

    /// v0.12 用量依模型拆分（byModel 進 usage_days，供預算警戒）
    pub(crate) fn add_usage_model(&mut self, usage: &Value, model: &str) {
        let tokens = usage
            .get("totalTokens")
            .and_then(|v| v.as_i64())
            .unwrap_or_else(|| {
                usage.get("input").and_then(|v| v.as_i64()).unwrap_or(0)
                    + usage.get("output").and_then(|v| v.as_i64()).unwrap_or(0)
            });
        let cost = usage
            .get("cost")
            .and_then(|c| c.get("total"))
            .and_then(|v| v.as_f64());
        let key = util::date_key(util::now_ms(), self.db.config.timezone_offset_minutes);
        if let Some(day) = self
            .db
            .usage_days
            .iter_mut()
            .find(|d| d["date"].as_str() == Some(key.as_str()))
        {
            day["tokens"] = json!(day["tokens"].as_i64().unwrap_or(0) + tokens);
            if let Some(c) = cost {
                day["cost"] = json!(day["cost"].as_f64().unwrap_or(0.0) + c);
                day["costKnown"] = json!(true);
            }
        } else {
            self.db.usage_days.push(json!({
                "date": key, "tokens": tokens,
                "cost": cost.unwrap_or(0.0), "costKnown": cost.is_some()
            }));
        }
        if !model.trim().is_empty() {
            if let Some(day) = self.db.usage_days.iter_mut().find(|d| d["date"].as_str() == Some(key.as_str())) {
                if !day["byModel"].is_object() {
                    day["byModel"] = json!({});
                }
                let entry = day["byModel"].as_object_mut().unwrap()
                    .entry(model.to_string()).or_insert_with(|| json!({"tokens": 0, "cost": 0.0}));
                entry["tokens"] = json!(entry["tokens"].as_i64().unwrap_or(0) + tokens);
                if let Some(c) = cost {
                    entry["cost"] = json!(entry["cost"].as_f64().unwrap_or(0.0) + c);
                }
            }
        }
    }

}


// ================= v0.8 倒排索引（v0.24.1 瘦身） =================
// 對話：字元 bigram postings → 候選文件 → 子字串驗證，語意與舊全掃
// 完全相同（片語子字串、排序、limit），miss 不再全掃。
// v0.24.1 瘦身：doc 不再存 text + text_lower（每則訊息原本三份文字：
// Db 原文 + doc 兩份），只存 (chat_idx, pos, ts, text_hash) 32 bytes，
// 驗證/snippet 回 Db 以 pos 取原文；chat_id interning 成 u32；
// unigram postings 取消（單字查詢改掃 bigram key 聯集，單字元文件
// 例外保留 unigram key，否則查不到）；reindex 改逐位置增量
// （text_hash 比對，只重建變更/新增文件，改標題不再重建整段對話）。
// 記憶：token postings（含 tf）→ TF-IDF 計分，公式與 v0.6 相同。
// 增量：save() diff 告知變更對話只重建該對話；未 save 的直接改 db
// 由搜尋前 fingerprint sync 偵測；記憶檔以 (mtime,size) 簽名偵測。
// 刪除採 tombstone，dead>alive 時重建壓縮。

/// 文字是否含「小寫化會改變的非 ASCII 字元」（如 K→k、İ→i̇）：
/// 沒有時大小寫不敏感檢查可走零配置快速路徑且結果精確。
pub(super) fn has_cased_nonascii(text: &str) -> bool {
    text.chars().any(|c| {
        !c.is_ascii() && {
            let mut l = c.to_lowercase();
            l.next() != Some(c) || l.next().is_some()
        }
    })
}

/// 大小寫不敏感子字串檢查（ql 已小寫），與舊
/// text.to_lowercase().contains(ql) 語意相同、零配置快速路徑：
/// - ql 全 ASCII：位元組視窗 eq_ignore_ascii_case（ASCII 位元組
///   不會出現在多位元組序列內，對 UTF-8 文字安全）
/// - ql 非 ASCII：先直接 contains
/// 快速路徑未命中且文字含 cased 非 ASCII 字元時才配置 lowercase
/// 做精確檢查（has_cased 由索引文件預存，查詢不掃描判斷）。
pub(super) fn contains_lower(text: &str, ql: &str, has_cased: bool) -> bool {
    if ql.is_empty() {
        return true;
    }
    let fast = if ql.is_ascii() {
        let (t, q) = (text.as_bytes(), ql.as_bytes());
        q.len() <= t.len()
            && t.windows(q.len()).any(|w| w.eq_ignore_ascii_case(q))
    } else {
        text.contains(ql)
    };
    if fast {
        return true;
    }
    has_cased && text.to_lowercase().contains(ql)
}

#[derive(Clone, Copy)]
struct ChatDoc {
    chat_idx: u32,
    pos: u32, // 訊息序（title = u32::MAX，排序最前）
    ts: i64,
    text_hash: u64,
    alive: bool,
    has_cased: bool,
}

#[derive(Default)]
pub(crate) struct ChatIndex {
    docs: Vec<ChatDoc>,
    postings: HashMap<u64, Vec<u32>>,
    /// chat_id interning：idx -> id；chat_docs/fingerprints 以 idx 對齊
    chat_ids: Vec<String>,
    chat_id_map: HashMap<String, u32>,
    chat_docs: Vec<Vec<u32>>,
    fingerprints: Vec<Option<u64>>,
    dead: usize,
    /// sync 全量建過才做 save 增量更新；未建時增量是浪費（sync 會補齊）
    pub(super) built: bool,
    last_sig: (usize, i64, usize),
}

fn ngram_keys(text_lower: &str) -> Vec<u64> {
    let chars: Vec<char> = text_lower.chars().collect();
    let mut keys: Vec<u64> = Vec::with_capacity(chars.len());
    if chars.len() == 1 {
        // 單字元文件沒有 bigram，保留 unigram key 才查得到
        keys.push((1u64 << 63) | chars[0] as u64);
    }
    for w in chars.windows(2) {
        keys.push(((w[0] as u64) << 32) | w[1] as u64);
    }
    keys.sort_unstable();
    keys.dedup();
    keys
}

impl ChatIndex {
    fn intern(&mut self, chat_id: &str) -> u32 {
        if let Some(&i) = self.chat_id_map.get(chat_id) {
            return i;
        }
        let i = self.chat_ids.len() as u32;
        self.chat_ids.push(chat_id.to_string());
        self.chat_id_map.insert(chat_id.to_string(), i);
        self.chat_docs.push(Vec::new());
        self.fingerprints.push(None);
        i
    }

    fn add_doc(&mut self, chat_idx: u32, pos: u32, ts: i64, text: &str) -> u32 {
        let id = self.docs.len() as u32;
        for key in ngram_keys(&text.to_lowercase()) {
            self.postings.entry(key).or_default().push(id);
        }
        self.docs.push(ChatDoc {
            chat_idx, pos, ts,
            text_hash: hash_str(text, 0xcbf2_9ce4_8422_2325),
            alive: true,
            has_cased: has_cased_nonascii(text),
        });
        id
    }

    fn tombstone(&mut self, id: u32) {
        let doc = &mut self.docs[id as usize];
        if doc.alive {
            doc.alive = false;
            self.dead += 1;
        }
    }

    pub(super) fn reindex_chat(&mut self, db: &Db, chat_id: &str) {
        self.reindex_chat_in(&db.chats, chat_id)
    }

    /// 逐位置增量重建：位置 i 的文件 text_hash/ts 與目前內容相同就
    /// 沿用（postings 不動），不同才 tombstone + 新文件；append 只加
    /// 新文件，刪訊息/中段插入自然退化為受影響位置重建，結果正確。
    fn reindex_chat_in(&mut self, chats: &[Chat], chat_id: &str) {
        let idx = self.intern(chat_id);
        let Some(chat) = chats.iter().find(|c| c.id == chat_id) else {
            let old = std::mem::take(&mut self.chat_docs[idx as usize]);
            for id in old {
                self.tombstone(id);
            }
            self.fingerprints[idx as usize] = None;
            return;
        };
        self.fingerprints[idx as usize] = Some(search_fingerprint(chat));
        let old = std::mem::take(&mut self.chat_docs[idx as usize]);
        let mut new_docs: Vec<u32> = Vec::with_capacity(chat.messages.len() + 1);
        // 位置 0 = 標題，位置 i+1 = messages[i]
        for i in 0..=chat.messages.len() {
            let (pos, ts, text) = if i == 0 {
                (u32::MAX, chat.updated_at, chat.title.as_str())
            } else {
                let m = &chat.messages[i - 1];
                ((i - 1) as u32, m.ts, m.text.as_str())
            };
            let hash = hash_str(text, 0xcbf2_9ce4_8422_2325);
            let reuse = old.get(i).copied().filter(|&id| {
                let d = &self.docs[id as usize];
                // 標題 ts = updated_at 每回合變、搜尋時以 chat.updated_at
                // 為準，不比 ts，沿用時順手更新
                d.alive && d.text_hash == hash && (i == 0 || d.ts == ts)
            });
            match reuse {
                Some(id) => {
                    self.docs[id as usize].ts = ts;
                    new_docs.push(id);
                }
                None => {
                    if let Some(&old_id) = old.get(i) {
                        self.tombstone(old_id);
                    }
                    new_docs.push(self.add_doc(idx, pos, ts, text));
                }
            }
        }
        for &id in old.iter().skip(chat.messages.len() + 1) {
            self.tombstone(id);
        }
        self.chat_docs[idx as usize] = new_docs;
    }

    pub(super) fn sync(&mut self, db: &Db) { self.sync_chats(&db.chats, false) }

    /// v0.20.1 sync 節流：便宜簽章（對話數/最新更新/訊息總數）未變
    /// 就跳過全量指紋重算；有變立刻同步，不犧牲搜尋正確性。
    pub(crate) fn sync_chats(&mut self, chats: &[Chat], force: bool) {
        let sig = (chats.len(),
            chats.iter().map(|c| c.updated_at).max().unwrap_or(0),
            chats.iter().map(|c| c.messages.len()).sum::<usize>());
        if !force && self.built && sig == self.last_sig {
            return;
        }
        self.last_sig = sig;
        let mut seen: HashSet<&str> = HashSet::new();
        for chat in chats {
            seen.insert(chat.id.as_str());
            let fp = search_fingerprint(chat);
            let known = self.chat_id_map.get(&chat.id)
                .and_then(|&i| self.fingerprints[i as usize]);
            if known != Some(fp) {
                self.reindex_chat_in(chats, &chat.id);
            }
        }
        let removed: Vec<String> = self.chat_ids.iter().enumerate()
            .filter(|(i, id)| self.fingerprints[*i].is_some()
                && !seen.contains(id.as_str()))
            .map(|(_, id)| id.clone())
            .collect();
        for id in removed {
            self.reindex_chat_in(chats, &id);
        }
        self.built = true;
        self.maybe_rebuild();
    }

    /// v0.24.1 預熱分批：呼叫端短暫鎖 store clone 一批對話餵進來，
    /// 不再 clone 全部對話（啟動瞬間多一份 Db 文字 + arena 保留）。
    pub(crate) fn warm_add(&mut self, chats: &[Chat]) {
        for chat in chats {
            let fp = search_fingerprint(chat);
            let known = self.chat_id_map.get(&chat.id)
                .and_then(|&i| self.fingerprints[i as usize]);
            if known != Some(fp) {
                self.reindex_chat_in(chats, &chat.id);
            }
        }
    }

    pub(crate) fn warm_finish(&mut self, live_ids: &[String]) {
        let live: HashSet<&str> = live_ids.iter().map(|s| s.as_str()).collect();
        let removed: Vec<String> = self.chat_ids.iter().enumerate()
            .filter(|(i, id)| self.fingerprints[*i].is_some()
                && !live.contains(id.as_str()))
            .map(|(_, id)| id.clone())
            .collect();
        for id in removed {
            self.reindex_chat_in(&[], &id);
        }
        self.built = true;
        // 預熱期間對話可能被改（同長度編輯簽章不變）：哨兵簽章強制
        // 首次搜尋走 fingerprint sync 校正，不吃預熱快照的舊內容。
        self.last_sig = (usize::MAX, 0, 0);
        self.maybe_rebuild();
    }

    pub(super) fn maybe_rebuild(&mut self) {
        let alive = self.docs.len() - self.dead;
        if self.dead > alive && self.dead > 128 {
            // 壓縮：只留 alive 文件，postings 以 doc 記錄的
            // (chat_idx,pos) 無法重算 ngram（不存內文）——改以
            // postings 過濾 tombstone 並重編號 doc id。
            let mut remap: Vec<u32> = vec![u32::MAX; self.docs.len()];
            let mut new_docs: Vec<ChatDoc> = Vec::with_capacity(alive);
            for (old_id, doc) in self.docs.iter().enumerate() {
                if doc.alive {
                    remap[old_id] = new_docs.len() as u32;
                    new_docs.push(*doc);
                }
            }
            self.postings.retain(|_, list| {
                list.retain(|id| remap[*id as usize] != u32::MAX);
                for id in list.iter_mut() {
                    *id = remap[*id as usize];
                }
                !list.is_empty()
            });
            for docs in self.chat_docs.iter_mut() {
                docs.retain(|id| remap[*id as usize] != u32::MAX);
                for id in docs.iter_mut() {
                    *id = remap[*id as usize];
                }
            }
            self.docs = new_docs;
            self.dead = 0;
        }
    }

    fn candidates(&self, q_lower: &str) -> Vec<u32> {
        let chars: Vec<char> = q_lower.chars().collect();
        if chars.is_empty() {
            return vec![];
        }
        if chars.len() == 1 {
            // 無 unigram postings：掃 bigram key 取含此字元者聯集
            // + 單字元文件的 unigram key；排序去重後驗證。
            let c = chars[0] as u64;
            let mut out: Vec<u32> = Vec::new();
            for (key, list) in &self.postings {
                let hit = if key >> 63 == 1 {
                    key & 0xffff_ffff == c
                } else {
                    key >> 32 == c || key & 0xffff_ffff == c
                };
                if hit {
                    out.extend_from_slice(list);
                }
            }
            out.sort_unstable();
            out.dedup();
            return out;
        }
        let mut lists: Vec<&Vec<u32>> = Vec::new();
        for w in chars.windows(2) {
            let key = ((w[0] as u64) << 32) | w[1] as u64;
            match self.postings.get(&key) {
                Some(l) => lists.push(l),
                None => return vec![],
            }
        }
        lists.sort_by_key(|l| l.len());
        let (first, rest) = lists.split_first().unwrap();
        // postings 依 doc id 遞增（append-only），交集用 binary search
        first
            .iter()
            .copied()
            .filter(|id| rest.iter().all(|l| l.binary_search(id).is_ok()))
            .collect()
    }

    fn stats(&self) -> Value {
        let entries: usize = self.postings.values().map(|l| l.len()).sum();
        let est = self.docs.len() * std::mem::size_of::<ChatDoc>()
            + entries * 4
            + self.postings.len() * 56
            + self.chat_ids.iter().map(|s| s.len() + 32).sum::<usize>()
            + self.chat_docs.iter().map(|v| v.capacity() * 4 + 24).sum::<usize>();
        json!({"docs": self.docs.len(), "alive": self.docs.len() - self.dead,
            "dead": self.dead, "postingsKeys": self.postings.len(),
            "postingsEntries": entries, "estBytes": est})
    }
}

/// 搜尋指紋：標題＋訊息 id/長度/ts（不含內文 bytes，sync 成本低；
/// 經 save() 的變更由 diff 精確告知，同長度改文也正確）。
fn search_fingerprint(c: &Chat) -> u64 {
    let mut h = hash_str(&c.title, 0xcbf2_9ce4_8422_2325);
    h = hash_i64(c.messages.len() as i64, h);
    for m in &c.messages {
        h = hash_str(&m.id, h);
        h = hash_i64(m.text.len() as i64, h);
        h = hash_i64(m.ts, h);
    }
    h
}


