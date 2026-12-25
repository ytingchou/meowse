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
        Ok(())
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


    pub fn search_chats(&self, q: &str, limit: usize) -> Vec<Value> {
        let q = q.trim();
        if q.is_empty() {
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
        // v0.8：bigram 倒排索引取候選 → 子字串驗證；排序/limit 語意同舊全掃
        // （對話 updatedAt 降冪、標題先於訊息、訊息新到舊）。
        let mut idx = self.chat_index.write_recover();
        idx.sync(&self.db);
        let live: HashMap<&str, (usize, &Chat)> = self.db.chats.iter().enumerate()
            .map(|(i, c)| (c.id.as_str(), (i, c))).collect();
        let mut hits: Vec<(i64, usize, usize, u32)> = Vec::new();
        for id in idx.candidates(&ql) {
            let doc = &idx.docs[id as usize];
            if !doc.alive || !doc.text_lower.contains(&ql) {
                continue;
            }
            let Some((order, chat)) = live.get(doc.chat_id.as_str()) else { continue };
            hits.push((chat.updated_at, *order, doc.pos, id));
        }
        hits.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)).then(b.2.cmp(&a.2)));
        hits.truncate(limit);
        hits.into_iter().filter_map(|(_, _, _, id)| {
            let doc = &idx.docs[id as usize];
            let (_, chat) = live.get(doc.chat_id.as_str())?;
            let sn = snippet(&doc.text)?;
            let ts = if doc.role == "title" { chat.updated_at } else { doc.ts };
            Some(json!({
                "chatId": chat.id, "chatTitle": chat.title, "archived": chat.archived,
                "msgId": doc.msg_id, "role": doc.role, "snippet": sn, "ts": ts}))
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


// ================= v0.8 倒排索引 =================
// 對話：字元 bigram（+unigram）postings → 候選文件 → 子字串驗證，
// 語意與舊全掃完全相同（片語子字串、排序、limit），miss 不再全掃。
// 記憶：token postings（含 tf）→ TF-IDF 計分，公式與 v0.6 相同。
// 增量：save() diff 告知變更對話只重建該對話；未 save 的直接改 db
// 由搜尋前 fingerprint sync 偵測；記憶檔以 (mtime,size) 簽名偵測。
// 刪除採 tombstone，dead>alive 時重建壓縮。

#[derive(Default)]
struct ChatDoc {
    chat_id: String,
    msg_id: String,
    role: String, // title | user | assistant | system
    text: String,
    text_lower: String,
    ts: i64,
    pos: usize, // 訊息序（title = usize::MAX，排序最前）
    alive: bool,
}


#[derive(Default)]
pub(crate) struct ChatIndex {
    docs: Vec<ChatDoc>,
    postings: HashMap<u64, Vec<u32>>,
    chat_docs: HashMap<String, Vec<u32>>,
    fingerprints: HashMap<String, u64>,
    dead: usize,
    /// sync 全量建過才做 save 增量更新；未建時增量是浪費（sync 會補齊）
    pub(super) built: bool,
    last_sig: (usize, i64, usize),
}


fn ngram_keys(text_lower: &str) -> Vec<u64> {
    let chars: Vec<char> = text_lower.chars().collect();
    let mut keys: Vec<u64> = Vec::with_capacity(chars.len() * 2);
    for &c in &chars {
        keys.push((1u64 << 63) | c as u64);
    }
    for w in chars.windows(2) {
        keys.push(((w[0] as u64) << 32) | w[1] as u64);
    }
    keys.sort_unstable();
    keys.dedup();
    keys
}


impl ChatIndex {
    fn add_doc(&mut self, doc: ChatDoc) {
        let id = self.docs.len() as u32;
        for key in ngram_keys(&doc.text_lower) {
            self.postings.entry(key).or_default().push(id);
        }
        self.chat_docs.entry(doc.chat_id.clone()).or_default().push(id);
        self.docs.push(doc);
    }

    pub(super) fn reindex_chat(&mut self, db: &Db, chat_id: &str) {
        self.reindex_chat_in(&db.chats, chat_id)
    }
    fn reindex_chat_in(&mut self, chats: &[Chat], chat_id: &str) {
        if let Some(old) = self.chat_docs.remove(chat_id) {
            for id in old {
                if self.docs[id as usize].alive {
                    self.docs[id as usize].alive = false;
                    // v0.21.2 soak：tombstone 立即釋放內文，增刪/改訊息不累積
                    self.docs[id as usize].text.clear();
                    self.docs[id as usize].text.shrink_to_fit();
                    self.docs[id as usize].text_lower.clear();
                    self.docs[id as usize].text_lower.shrink_to_fit();
                    self.dead += 1;
                }
            }
        }
        self.fingerprints.remove(chat_id);
        if let Some(chat) = chats.iter().find(|c| c.id == chat_id) {
            self.fingerprints.insert(chat_id.to_string(), search_fingerprint(chat));
            self.add_doc(ChatDoc {
                chat_id: chat.id.clone(),
                msg_id: String::new(),
                role: "title".into(),
                text: chat.title.clone(),
                text_lower: chat.title.to_lowercase(),
                ts: chat.updated_at,
                pos: usize::MAX,
                alive: true,
            });
            for (i, m) in chat.messages.iter().enumerate() {
                self.add_doc(ChatDoc {
                    chat_id: chat.id.clone(),
                    msg_id: m.id.clone(),
                    role: m.role.clone(),
                    text: m.text.clone(),
                    text_lower: m.text.to_lowercase(),
                    ts: m.ts,
                    pos: i,
                    alive: true,
                });
            }
        }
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
        // reindex 需要 Db 形狀查找；以暫時包裝避免複製對話內容
        let mut seen: HashSet<&str> = HashSet::new();
        for chat in chats {
            seen.insert(chat.id.as_str());
            let fp = search_fingerprint(chat);
            if self.fingerprints.get(&chat.id) != Some(&fp) {
                self.reindex_chat_in(chats, &chat.id);
            }
        }
        let removed: Vec<String> = self
            .fingerprints
            .keys()
            .filter(|id| !seen.contains(id.as_str()))
            .cloned()
            .collect();
        for id in removed {
            self.reindex_chat_in(chats, &id);
        }
        self.built = true;
        self.maybe_rebuild();
    }

    pub(super) fn maybe_rebuild(&mut self) {
        let alive = self.docs.len() - self.dead;
        if self.dead > alive && self.dead > 128 {
            let old_docs = std::mem::take(&mut self.docs);
            self.postings.clear();
            self.chat_docs.clear();
            self.dead = 0;
            for doc in old_docs {
                if doc.alive {
                    self.add_doc(doc);
                }
            }
        }
    }

    fn candidates(&self, q_lower: &str) -> Vec<u32> {
        let chars: Vec<char> = q_lower.chars().collect();
        if chars.is_empty() {
            return vec![];
        }
        if chars.len() == 1 {
            return self
                .postings
                .get(&((1u64 << 63) | chars[0] as u64))
                .cloned()
                .unwrap_or_default();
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


#[derive(Default)]
pub(super) struct MemDoc {
    pub(super) path: String,
    pub(super) line: usize,
    pub(super) text: String,
    pub(super) alive: bool,
}


#[derive(Default)]
pub(crate) struct MemIndex {
    pub(super) docs: Vec<MemDoc>,
    pub(super) postings: HashMap<String, Vec<(u32, u32)>>, // token -> [(doc, tf)]
    file_docs: HashMap<String, Vec<u32>>,
    file_sigs: HashMap<String, (i64, u64)>, // path -> (mtime_ms, size)
    pub(super) dead: usize,
}


impl MemIndex {
    fn tombstone_file(&mut self, path: &str) {
        if let Some(old) = self.file_docs.remove(path) {
            for id in old {
                if self.docs[id as usize].alive {
                    self.docs[id as usize].alive = false;
                    // v0.21.2 soak：tombstone 立即釋放內文，增刪/改訊息不累積
                    self.docs[id as usize].text.clear();
                    self.docs[id as usize].text.shrink_to_fit();
                    self.dead += 1;
                }
            }
        }
        self.file_sigs.remove(path);
    }

    pub(super) fn sync(&mut self, store: &Store) { self.sync_home(&store.home) }

    /// v0.20.1：只靠 home 路徑同步（預熱不需握 store 鎖）＋500ms 節流
    pub(crate) fn sync_home(&mut self, home: &Path) {
        // v0.20.1 節流靠下方 per-file (mtime,size) 簽章跳過未變檔案；
        // 不用時間節流，forget/save 後立刻搜尋必須反映最新內容。
        let mut seen: HashSet<String> = HashSet::new();
        for f in memory_files_in(home) {
            let rel = f["path"].as_str().unwrap_or("").to_string();
            if rel.ends_with("INDEX.md") {
                continue;
            }
            seen.insert(rel.clone());
            let meta = effects::metadata(home.join(&rel)).ok();
            let sig = (
                meta.as_ref()
                    .and_then(|m| m.modified().ok())
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_millis() as i64)
                    .unwrap_or(0),
                meta.map(|m| m.len()).unwrap_or(0),
            );
            if self.file_sigs.get(&rel) == Some(&sig) {
                continue;
            }
            self.tombstone_file(&rel);
            self.file_sigs.insert(rel.clone(), sig);
            if let Ok(content) = effects::read_string(home.join(&rel)) {
                for (i, line) in content.lines().enumerate() {
                    if line.trim().is_empty() {
                        continue;
                    }
                    let doc_id = self.docs.len() as u32;
                    let mut tf: HashMap<String, u32> = HashMap::new();
                    for t in tokenize_tf(line) {
                        *tf.entry(t).or_insert(0) += 1;
                    }
                    for (t, n) in tf {
                        self.postings.entry(t).or_default().push((doc_id, n));
                    }
                    self.file_docs.entry(rel.clone()).or_default().push(doc_id);
                    self.docs.push(MemDoc {
                        path: rel.clone(),
                        line: i + 1,
                        text: line.trim().to_string(),
                        alive: true,
                    });
                }
            }
        }
        let removed: Vec<String> = self
            .file_sigs
            .keys()
            .filter(|p| !seen.contains(*p))
            .cloned()
            .collect();
        for p in removed {
            self.tombstone_file(&p);
        }
        let alive = self.docs.len() - self.dead;
        if self.dead > alive && self.dead > 128 {
            // 重建：只保留 alive 文件與其 postings（重新分詞）
            let old = std::mem::take(&mut self.docs);
            self.postings.clear();
            self.file_docs.clear();
            self.dead = 0;
            for doc in old {
                if !doc.alive {
                    continue;
                }
                let doc_id = self.docs.len() as u32;
                let mut tf: HashMap<String, u32> = HashMap::new();
                for t in tokenize_tf(&doc.text) {
                    *tf.entry(t).or_insert(0) += 1;
                }
                for (t, n) in tf {
                    self.postings.entry(t).or_default().push((doc_id, n));
                }
                self.file_docs.entry(doc.path.clone()).or_default().push(doc_id);
                self.docs.push(doc);
            }
        }
    }
}


/// 分詞：中文（CJK）連續段切 bigram（單字段保留單字），英數連續段整詞小寫
pub fn tokenize(text: &str) -> Vec<String> {
    fn is_cjk(c: char) -> bool {
        ('\u{3400}'..='\u{9fff}').contains(&c) || ('\u{f900}'..='\u{faff}').contains(&c)
    }
    let mut out: Vec<String> = Vec::new();
    let mut cjk: Vec<char> = Vec::new();
    let mut word = String::new();
    let flush_cjk = |cjk: &mut Vec<char>, out: &mut Vec<String>| {
        if cjk.len() == 1 { out.push(cjk[0].to_string()); }
        for w in cjk.windows(2) { out.push(w.iter().collect()); }
        cjk.clear();
    };
    let flush_word = |word: &mut String, out: &mut Vec<String>| {
        if !word.is_empty() { out.push(std::mem::take(word)); }
    };
    for c in text.chars() {
        if is_cjk(c) {
            flush_word(&mut word, &mut out);
            cjk.push(c);
        } else if c.is_alphanumeric() {
            flush_cjk(&mut cjk, &mut out);
            word.extend(c.to_lowercase());
        } else {
            flush_cjk(&mut cjk, &mut out);
            flush_word(&mut word, &mut out);
        }
    }
    flush_cjk(&mut cjk, &mut out);
    flush_word(&mut word, &mut out);
    out.sort();
    out.dedup();
    // 注意：文件端 tf 需要重複詞——tokenize 去重會低估 tf；改由 tokenize_tf 處理文件
    out
}

/// 文件端分詞（保留重複，供 tf 計數）
pub fn tokenize_tf(text: &str) -> Vec<String> {
    fn is_cjk(c: char) -> bool {
        ('\u{3400}'..='\u{9fff}').contains(&c) || ('\u{f900}'..='\u{faff}').contains(&c)
    }
    let mut out: Vec<String> = Vec::new();
    let mut cjk: Vec<char> = Vec::new();
    let mut word = String::new();
    for c in text.chars() {
        if is_cjk(c) {
            if !word.is_empty() { out.push(std::mem::take(&mut word)); }
            cjk.push(c);
        } else if c.is_alphanumeric() {
            if cjk.len() == 1 { out.push(cjk[0].to_string()); }
            for w in cjk.windows(2) { out.push(w.iter().collect()); }
            cjk.clear();
            word.extend(c.to_lowercase());
        } else {
            if cjk.len() == 1 { out.push(cjk[0].to_string()); }
            for w in cjk.windows(2) { out.push(w.iter().collect()); }
            cjk.clear();
            if !word.is_empty() { out.push(std::mem::take(&mut word)); }
        }
    }
    if cjk.len() == 1 { out.push(cjk[0].to_string()); }
    for w in cjk.windows(2) { out.push(w.iter().collect()); }
    if !word.is_empty() { out.push(word); }
    out
}


/// 免打擾判斷：quiet_hours 形如 "22:00-08:00"（可跨夜）；空/格式錯視為不免打擾
pub fn in_quiet_hours(quiet: &str, now_ms: i64, offset_min: i64) -> bool {
    let parse = |t: &str| -> Option<i64> {
        let (h, m) = t.trim().split_once(':')?;
        Some(h.parse::<i64>().ok()? * 60 + m.parse::<i64>().ok()?)
    };
    let Some((a, b)) = quiet.split_once('-') else { return false };
    let (Some(start), Some(end)) = (parse(a), parse(b)) else { return false };
    if start == end { return false; }
    let civil = util::civil_from_ms(now_ms, offset_min);
    let cur = civil.hour as i64 * 60 + civil.min as i64;
    if start < end { cur >= start && cur < end } else { cur >= start || cur < end }
}
