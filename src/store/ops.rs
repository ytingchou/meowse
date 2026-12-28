// Phase3 拆分：自 src/store.rs 機械搬移，行為不變。
#[allow(unused_imports)]
use super::*;


impl Store {
    /// v0.11 TASTE.md v2：主題彙整 + 語意摘要（semantic=None 時保留既有語意段，
    /// 避免每次 taste 訊號把自我改進產生的語意摘要洗掉）
    pub(crate) fn write_taste_profile_semantic(&self, semantic: Option<&str>) {
        let date = util::date_key(util::now_ms(), self.db.config.timezone_offset_minutes);
        let preserved: Option<String> = if semantic.is_none() {
            let old = effects::read_string(self.home.join("memory/TASTE.md")).unwrap_or_default();
            let lines: Vec<&str> = old
                .lines()
                .filter(|l| l.starts_with("- 偏好：") || l.starts_with("- 反感："))
                .collect();
            if lines.is_empty() { None } else { Some(lines.join("\n")) }
        } else {
            None
        };
        let md = crate::v11::taste_profile_md_v2(
            &self.db.taste,
            &date,
            util::now_ms(),
            semantic.or(preserved.as_deref()),
        );
        let _ = effects::ensure_dir_all(self.home.join("memory"));
        let _ = util::atomic_write(&self.home.join("memory/TASTE.md"), md.as_bytes());
    }

    pub(crate) fn taste_profile_summary(&self) -> String {
        let base = crate::v09::taste_profile_summary(&self.db.taste);
        let (liked, disliked) = crate::v11::taste_topics(&self.db.taste, util::now_ms());
        if liked.is_empty() && disliked.is_empty() {
            return base;
        }
        let fmt_topics = |v: &[(String, f64, Vec<String>)]| {
            v.iter().take(5).map(|(t, s, _)| format!("{}({:.1})", t, s)).collect::<Vec<_>>().join("、")
        };
        format!(
            "{}；主題彙整偏好：{}；反感：{}",
            base,
            if liked.is_empty() { "（無）".into() } else { fmt_topics(&liked) },
            if disliked.is_empty() { "（無）".into() } else { fmt_topics(&disliked) },
        )
    }

    /// v0.11 claim 出處全覆蓋：掃記憶檔舊條列回填 claim（出處未知誠實標記）。
    /// 回傳新建數；冪等（重跑不重複）。
    pub(crate) fn backfill_claims(&mut self) -> usize {
        let mut files: Vec<(String, String)> = Vec::new();
        for f in self.memory_files() {
            let rel = f["path"].as_str().unwrap_or("").to_string();
            if rel.ends_with("TASTE.md") || rel.ends_with("NOTES.md") {
                continue;
            }
            if let Ok(content) = effects::read_string(self.home.join(&rel)) {
                files.push((rel, content));
            }
        }
        let date = util::date_key(util::now_ms(), self.db.config.timezone_offset_minutes);
        let new_claims =
            crate::v11::backfill_claims_from_files(&files, &self.db.claims, &date);
        let n = new_claims.len();
        for c in new_claims {
            self.db.claims.push(c);
        }
        if n > 0 {
            self.log_activity("memory", &format!("claim 出處回填：舊記憶補建 {} 筆（原始出處未知標記）", n));
        }
        n
    }


    // ---------- v0.9 核准歷史 / Always allow ----------
    /// append-only 核准歷史：只增不改（清除走專用確認流程並留紀錄；
    /// forget 命中時遮罩文字，隱私優先於 append-only）。
    pub fn record_approval(&mut self, title: &str, command: &str, decision: &str,
                           source: &str, scope: &str, chat_id: &str) {
        self.db.approval_history.insert(0, json!({
            "id": util::new_id("appr"), "ts": util::now_ms(),
            "title": title.chars().take(200).collect::<String>(),
            "command": command.chars().take(500).collect::<String>(),
            "decision": decision, "source": source, "scope": scope,
            "chatId": chat_id,
        }));
    }

    pub fn has_always_allow(&self, scope: &str) -> bool {
        !scope.is_empty() && self.db.always_allow.iter()
            .any(|g| g["scope"].as_str() == Some(scope))
    }

    /// 建立 Always allow 授權（同 scope 去重）；回傳 grant
    pub fn grant_always_allow(&mut self, scope: &str, source: &str) -> Value {
        if let Some(g) = self.db.always_allow.iter()
            .find(|g| g["scope"].as_str() == Some(scope))
        {
            return g.clone();
        }
        let grant = json!({
            "id": util::new_id("grant"), "scope": scope,
            "label": crate::v09::scope_description(scope),
            "createdAt": util::now_ms(), "source": source,
        });
        self.db.always_allow.insert(0, grant.clone());
        grant
    }

    /// 撤銷 Always allow（id 或 scope）；回傳是否真的撤銷
    pub fn revoke_always_allow(&mut self, id_or_scope: &str) -> bool {
        let before = self.db.always_allow.len();
        self.db.always_allow.retain(|g| {
            g["id"].as_str() != Some(id_or_scope)
                && g["scope"].as_str() != Some(id_or_scope)
        });
        self.db.always_allow.len() != before
    }

    /// 清除核准歷史（呼叫端必須先確認）：清完留一筆清除紀錄，不假裝沒發生
    pub fn clear_approval_history(&mut self, source: &str) -> usize {
        let n = self.db.approval_history.len();
        self.db.approval_history.clear();
        self.record_approval("清除核准歷史", &format!("清除 {} 筆核准歷史", n),
            "cleared", source, "", "");
        n
    }

    /// v0.5：首次啟動種 Getting started 入門帖 + starter ideas（刪了不復活）
    pub(crate) fn seed_intro(&mut self) {
        if self.db.config.seeded_intro { return; }
        self.db.config.seeded_intro = true;
        let now = util::now_ms();
        if self.db.feed.is_empty() {
            for (i,(t,b)) in [
                ("歡迎來到 Meowse","這是你的 Feed：喵斯依你的需求在背景寫的短帖。點上方「編輯」寫下你想看什麼，再按「產生」立即產生一則。"),
                ("五個分頁","Chat 聊天、Feed 短帖、Ideas 建議卡、Goals 目標、Library 成果與檔案。點聊天上方頭像看活動／待核准／身分。"),
                ("記憶與排程","重要事實寫進 MEMORY.md（身分分頁可編輯）；排程在狀態面板的「即將到來」管理，結果會回到對話或 Feed。"),
            ].iter().enumerate() {
                self.db.feed.push(FeedItem{ id:util::new_id("feed"), title:t.to_string(), body:b.to_string(),
                    source:"intro".into(), ts:now-(i as i64)*1000, loved:false,
                    category:"入門".into(), kicker:"入門".into(), why:"新用戶入門帖".into(), ..Default::default() });
            }
        }
        if self.db.ideas.is_empty() {
            for (t,b) in [("做一份晨報","整理今天行程、目標與待辦，給我一份晨報。"),
                          ("整理桌面檔案","幫我盤點 workspace 檔案並提出分類建議，先預覽不動檔。"),
                          ("建立第一個目標","陪我定一個本週目標，拆成可追蹤的進度。")] {
                self.db.ideas.push(Idea{ id:util::new_id("idea"), title:t.into(), body:b.into(),
                    status:"open".into(), ts:now, expires_at:now+14*86_400_000, ..Default::default() });
            }
        }
    }

    /// 刪除自己訊息（Muse：只能刪自己的、不能編輯）
    pub(crate) fn delete_own_message(&mut self, chat_id:&str, msg_id:&str)->Result<(),String>{
        let chat=self.db.chats.iter_mut().find(|c|c.id==chat_id).ok_or("找不到對話")?;
        let pos=chat.messages.iter().position(|m|m.id==msg_id).ok_or("找不到訊息")?;
        if chat.messages[pos].role!="user" { return Err("只能刪除自己的訊息".into()); }
        chat.messages.remove(pos); Ok(())
    }

    /// Reset：清資料保留設定與身分（Data Controls）
    pub(crate) fn reset_data(&mut self){
        self.db.chats.clear(); self.db.goals.clear(); self.db.tracking.clear(); self.db.schedules.clear();
        self.db.feed.clear(); self.db.ideas.clear(); self.db.inbox.clear();
        self.db.subagents.clear(); self.db.usage_days.clear(); self.db.routes.clear();
        self.db.taste.clear(); self.db.activity.clear(); self.db.trash.clear();
        self.db.claims.clear();
        // 核准歷史/Always allow 不隨 Reset 消失（信任紀錄）；Reset 本身留一筆
        self.record_approval("Reset 資料", "使用者 Reset（保留核准歷史與 Always allow 授權）",
            "reset", "settings", "", "");
        self.db.config.seeded_intro=false;
        self.db.config.seeded_proactive=false;
        self.db.patrol_snapshot.clear(); self.db.patrol_count=0; self.db.quiet_review_count=0; self.db.last_quiet_review_at=0;
        self.log_activity("reset","已 Reset 資料（保留設定）");
    }

    /// forget 掃描範圍（與 UI 文案一致）：記憶檔、對話標題/訊息/草稿/steps、Feed、Goals（標題/描述/logs）、
    /// Ideas、Inbox、排程（名稱/prompt）、子代理、Activity、taste、trash 紀錄、workspace/spaces|library|uploads 與 skills 的文字檔。
    /// 不含：已匯出備份、Pi session 檔、回收桶實體檔、二進位檔——回報時列為殘留風險。
    pub(crate) fn forget_scan(&self, q: &str) -> Vec<Value> {
        let ql = q.to_lowercase();
        let mut out = Vec::new();
        if q.trim().is_empty() { return out; }
        let hit = |t: &str| t.to_lowercase().contains(&ql);
        let snip = |t: &str| t.trim().chars().take(160).collect::<String>();
        for (rel, content) in self.forget_text_files() {
            for (i, line) in content.lines().enumerate() {
                if hit(line) { out.push(json!({"where":rel,"line":i+1,"snippet":snip(line),"action":"刪除該行"})); }
            }
        }
        for c in &self.db.chats {
            if hit(&c.title) { out.push(json!({"where":format!("對話標題：{}",c.title),"line":0,"snippet":c.title,"action":"標題改為（已忘記）"})); }
            if hit(&c.draft) { out.push(json!({"where":format!("對話草稿：{}",c.title),"line":0,"snippet":snip(&c.draft),"action":"清除草稿"})); }
            for m in &c.messages {
                if hit(&m.text) || hit(&m.reply_quote) || m.steps.iter().any(|st| hit(&st.name) || hit(&st.detail)) {
                    out.push(json!({"where":format!("對話：{}",c.title),"line":0,"snippet":snip(&m.text),"action":"刪除整則訊息"}));
                }
            }
        }
        for f in &self.db.feed { if hit(&f.title) || hit(&f.body) {
            out.push(json!({"where":"Feed","line":0,"snippet":f.title,"action":"刪除整帖"})); } }
        for g in &self.db.goals {
            if hit(&g.title) || hit(&g.detail) {
                out.push(json!({"where":"Goals","line":0,"snippet":g.title,"action":"刪除整個目標"}));
            } else {
                for l in &g.logs { if hit(l["text"].as_str().unwrap_or("")) {
                    out.push(json!({"where":format!("Goals 日誌：{}",g.title),"line":0,"snippet":snip(l["text"].as_str().unwrap_or("")),"action":"刪除該筆日誌"})); } }
            }
        }
        for t in &self.db.tracking { if hit(&t.title) || hit(&t.detail) {
            out.push(json!({"where":"Tracking","line":0,"snippet":t.title,"action":"刪除追蹤"})); } }
        for i in &self.db.ideas { if hit(&i.title) || hit(&i.body) {
            out.push(json!({"where":"Ideas","line":0,"snippet":i.title,"action":"刪除卡片"})); } }
        for i in &self.db.inbox { if hit(&i.title) || hit(&i.body) {
            out.push(json!({"where":"Inbox","line":0,"snippet":i.title,"action":"刪除通知"})); } }
        for sc in &self.db.schedules { if hit(&sc.name) || hit(&sc.prompt) {
            out.push(json!({"where":format!("排程：{}",sc.name),"line":0,"snippet":snip(&sc.prompt),"action":"停用並清除名稱/prompt（防復活）"})); } }
        for sa in &self.db.subagents { if hit(&sa.task) || hit(&sa.result) {
            out.push(json!({"where":"子代理","line":0,"snippet":snip(&sa.task),"action":"刪除紀錄"})); } }
        for a in &self.db.activity { if hit(a["text"].as_str().unwrap_or("")) {
            out.push(json!({"where":"Activity","line":0,"snippet":snip(a["text"].as_str().unwrap_or("")),"action":"刪除紀錄"})); } }
        for t in &self.db.trash { if hit(t["name"].as_str().unwrap_or("")) || hit(t["path"].as_str().unwrap_or("")) {
            out.push(json!({"where":"回收桶紀錄","line":0,"snippet":t["name"],"action":"刪除紀錄（實體檔在回收桶，需另行永久刪除）"})); } }
        out
    }

    /// forget 可掃的文字檔（相對路徑, 內容）；二進位/過大檔跳過並由回報列殘留
    fn forget_text_files(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        for f in self.memory_files() {
            let rel = f["path"].as_str().unwrap_or("").to_string();
            if rel.ends_with("INDEX.md") { continue; } // 自動生成，刪源頭後重生
            if let Ok(c) = effects::read_string(self.home.join(&rel)) { out.push((rel, c)); }
        }
        fn walk(base: &Path, dir: &Path, out: &mut Vec<(String, String)>, depth: u32) {
            if depth > 4 { return; }
            if let Ok(rd) = effects::read_dir(dir) {
                for e in rd.flatten() {
                    let p = e.path();
                    if p.is_dir() {
                        let n = p.file_name().unwrap_or_default().to_string_lossy().to_string();
                        if n == ".trash" || n == ".versions" || n == ".state" { continue; }
                        walk(base, &p, out, depth + 1);
                    } else {
                        let ext = p.extension().and_then(|x| x.to_str()).unwrap_or("").to_lowercase();
                        if ["md","txt","json","html","htm","csv","log"].contains(&ext.as_str())
                            && effects::metadata(&p).map(|m| m.len() < 2_000_000).unwrap_or(false) {
                            if let (Ok(rel), Ok(c)) = (p.strip_prefix(base), effects::read_string(&p)) {
                                out.push((rel.to_string_lossy().replace('\\', "/"), c));
                            }
                        }
                    }
                }
            }
        }
        for d in ["workspace/spaces", "workspace/library", "workspace/uploads", "skills"] {
            walk(&self.home, &self.home.join(d), &mut out, 0);
        }
        out
    }

    #[allow(dead_code)] // Phase3 窄化後顯露：保留供平台/未來呼叫，行為不變
    pub(super) fn forget_delete(&mut self, q: &str) -> usize {
        self.forget_delete_report(q)["removed"].as_u64().unwrap_or(0) as usize
    }

    /// 真刪除 + 擴大範圍重掃驗證；回報真實數字與殘留清單
    pub(crate) fn forget_delete_report(&mut self, q: &str) -> Value {
        let ql = q.to_lowercase();
        let hit = |t: &str| t.to_lowercase().contains(&ql);
        let mut removed = 0usize;
        for (rel, content) in self.forget_text_files() {
            let mut kept: Vec<&str> = Vec::new();
            for line in content.lines() {
                if hit(line) { removed += 1; } else { kept.push(line); }
            }
            let _ = util::atomic_write(&self.home.join(&rel), kept.join("\n").as_bytes());
        }
        for c in &mut self.db.chats {
            if hit(&c.title) { c.title = "（已忘記）".into(); removed += 1; }
            if hit(&c.draft) { c.draft.clear(); removed += 1; }
            let before = c.messages.len();
            c.messages.retain(|m| !(hit(&m.text) || hit(&m.reply_quote)
                || m.steps.iter().any(|st| hit(&st.name) || hit(&st.detail))));
            removed += before - c.messages.len();
        }
        let before = self.db.feed.len();
        self.db.feed.retain(|f| !(hit(&f.title) || hit(&f.body)));
        removed += before - self.db.feed.len();
        // Goals：標題/描述命中刪整個目標；只有 logs 命中刪該筆 log
        let before = self.db.goals.len();
        self.db.goals.retain(|g| !(hit(&g.title) || hit(&g.detail)));
        removed += before - self.db.goals.len();
        for g in &mut self.db.goals {
            let b = g.logs.len();
            g.logs.retain(|l| !hit(l["text"].as_str().unwrap_or("")));
            removed += b - g.logs.len();
        }
        let before = self.db.tracking.len();
        self.db.tracking.retain(|t| !(hit(&t.title) || hit(&t.detail)));
        removed += before - self.db.tracking.len();
        let before = self.db.ideas.len();
        self.db.ideas.retain(|i| !(hit(&i.title) || hit(&i.body)));
        removed += before - self.db.ideas.len();
        let before = self.db.inbox.len();
        self.db.inbox.retain(|i| !(hit(&i.title) || hit(&i.body)));
        removed += before - self.db.inbox.len();
        for sc in &mut self.db.schedules {
            if hit(&sc.name) || hit(&sc.prompt) {
                sc.enabled = false; sc.name = "（已忘記）".into(); sc.prompt = "（已忘記）".into();
                removed += 1;
            }
        }
        let before = self.db.subagents.len();
        self.db.subagents.retain(|sa| !(hit(&sa.task) || hit(&sa.result)));
        removed += before - self.db.subagents.len();
        let before = self.db.activity.len();
        self.db.activity.retain(|a| !hit(a["text"].as_str().unwrap_or("")));
        removed += before - self.db.activity.len();
        let before = self.db.taste.len();
        self.db.taste.retain(|t| !hit(t["title"].as_str().unwrap_or("")));
        removed += before - self.db.taste.len();
        let before = self.db.trash.len();
        self.db.trash.retain(|t| !(hit(t["name"].as_str().unwrap_or("")) || hit(t["path"].as_str().unwrap_or(""))));
        removed += before - self.db.trash.len();
        // v0.9 claim 出處鏈：命中刪 claim；核准歷史命中遮罩文字（append-only
        // 讓位隱私），並留一筆 forget 紀錄說明遮罩過
        let before = self.db.claims.len();
        self.db.claims.retain(|c| !hit(c["text"].as_str().unwrap_or("")));
        removed += before - self.db.claims.len();
        let mut masked = 0usize;
        for a in &mut self.db.approval_history {
            for key in ["title", "command"] {
                if hit(a[key].as_str().unwrap_or("")) {
                    a[key] = json!("（已依 forget 刪除）");
                    masked += 1;
                }
            }
        }
        if masked > 0 {
            removed += masked;
            self.record_approval("forget 遮罩核准歷史",
                &format!("forget 遮罩 {} 處核准歷史文字", masked),
                "forget", "memory", "", "");
        }
        self.write_taste_profile();
        // INDEX 重生（源頭已刪，索引不再含關鍵字）
        let _ = self.people_groups_index("people");
        let _ = self.people_groups_index("groups");
        let residual = self.forget_scan(q);
        json!({"removed": removed, "remaining": residual.len(), "residual": residual,
               "note": "已匯出備份、Pi session 檔、回收桶實體檔與二進位檔不在掃描範圍，無法保證全清；同義表述（未含關鍵字）也掃不到。"})
    }

    pub(crate) fn memory_files(&self) -> Vec<Value> { memory_files_in(&self.home) }

}


pub(crate) fn memory_files_in(home: &Path) -> Vec<Value> {
        let mut out = Vec::new();
        for name in ["MEMORY.md", "SOUL.md", "IDENTITY.md", "USER.md", "AGENTS.md"] {
            let p = home.join(name);
            if let Ok(m) = effects::metadata(&p) {
                out.push(json!({"path": name, "size": m.len()}));
            }
        }
        fn walk(base: &Path, dir: &Path, out: &mut Vec<Value>, depth: u32) {
            if depth > 3 {
                return;
            }
            if let Ok(rd) = effects::read_dir(dir) {
                for e in rd.flatten() {
                    let p = e.path();
                    if p.is_dir() {
                        walk(base, &p, out, depth + 1);
                    } else if p.extension().map(|x| x == "md").unwrap_or(false) {
                        if let (Ok(rel), Ok(m)) = (p.strip_prefix(base), effects::metadata(&p)) {
                            out.push(json!({"path": rel.to_string_lossy().replace('\\', "/"), "size": m.len()}));
                        }
                    }
                }
            }
        }
        walk(home, &home.join("memory"), &mut out, 0);
        out
}


impl Store {

    /// 真 TF-IDF 記憶搜尋：中文 bigram + 英數詞分詞、多詞查詢、IDF 排序。
    /// 文件單位=行；score = Σ (1+ln tf)·idf × 命中詞比例加權 + 整串片語加分。
    pub fn memory_search(&self, q: &str) -> Vec<Value> {
        self.memory_search_limit(q, 100).0
    }

    pub fn memory_search_limit(&self, q: &str, limit: usize) -> (Vec<Value>, bool, usize) {
        let terms = tokenize(q);
        if terms.is_empty() { return (vec![], false, 0); }
        // v0.8：倒排索引（postings 含 tf），只碰命中文件，不再全掃讀檔。
        // 計分公式與 v0.6 完全相同。
        let mut idx = self.mem_index.write_recover();
        idx.sync(self);
        let n = (idx.docs.len() - idx.dead).max(1) as f64;
        let ql = q.trim().to_lowercase();
        // doc -> (score, matched)
        let mut acc: HashMap<u32, (f64, usize)> = HashMap::new();
        for t in &terms {
            let Some(postings) = idx.postings.get(t) else { continue };
            let df = postings.iter().filter(|(id, _)| idx.docs[*id as usize].alive).count();
            let idf = ((n + 1.0) / (df as f64 + 1.0)).ln() + 1.0;
            for (id, tf) in postings {
                if !idx.docs[*id as usize].alive { continue; }
                let e = acc.entry(*id).or_insert((0.0, 0));
                e.0 += (1.0 + (*tf as f64).ln()) * idf;
                e.1 += 1;
            }
        }
        // v0.24.1：先計分排序取 top-k，Value/snippet 只建給回傳筆數
        // （舊版對全部命中建 Value + to_lowercase，common 詞數千筆全付）。
        // 片語加分用 contains_lower 零配置檢查，公式/排序語意不變。
        let mut scored: Vec<(f64, u32, usize)> = Vec::with_capacity(acc.len());
        for (id, (mut score, matched)) in acc {
            let doc = &idx.docs[id as usize];
            score *= 0.5 + 0.5 * (matched as f64 / terms.len() as f64);
            if ql.chars().count() >= 2 && contains_lower(&doc.text, &ql, doc.has_cased) { score += 2.0; }
            scored.push((score, id, matched));
        }
        // 分數降冪；同分以文件序（檔案/行序）穩定排序，與舊全掃一致
        let cmp = |a: &(f64, u32, usize), b: &(f64, u32, usize)| {
            b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal).then(a.1.cmp(&b.1))
        };
        let total = scored.len();
        let truncated = total > limit;
        if limit > 0 && total > limit {
            scored.select_nth_unstable_by(limit - 1, cmp);
            scored.truncate(limit);
        }
        scored.sort_by(cmp);
        let mut out: Vec<Value> = scored.into_iter().take(limit).map(|(score, id, matched)| {
            let doc = &idx.docs[id as usize];
            json!({"path": idx.doc_path(doc), "line": doc.line,
                "score": (score * 1000.0).round() / 1000.0, "method": "tfidf-bigram",
                "matchedTerms": matched, "totalTerms": terms.len(),
                "snippet": doc.text.chars().take(200).collect::<String>()})
        }).collect();
        for v in out.iter_mut() {
            v["truncated"] = json!(truncated);
            v["totalMatches"] = json!(total);
        }
        (out, truncated, total)
    }


    /// meowse_memory_save：去重後寫 MEMORY.md 或當日筆記；已存在回報 exists。
    /// v0.9：同時建 claim 出處鏈（來源對話/日期/檔案），可查可糾正。
    #[allow(dead_code)] // Phase3 窄化後顯露：保留供平台/未來呼叫，行為不變
    pub(super) fn memory_save(&mut self, text: &str, target: &str, source: &str) -> Value {
        self.memory_save_claim(text, target, source, "")
    }

    pub(crate) fn memory_save_claim(&mut self, text: &str, target: &str, source: &str,
                             source_chat_id: &str) -> Value {
        let text = text.trim();
        if text.is_empty() { return json!({"ok":false,"error":"記憶內容不可為空"}); }
        let norm = |t: &str| t.trim().trim_start_matches(['-','*',' ']).to_lowercase();
        let rel = if target == "daily" {
            format!("memory/{}.md", util::date_key(util::now_ms(), self.db.config.timezone_offset_minutes))
        } else { "MEMORY.md".to_string() };
        let path = self.home.join(&rel);
        let prev = effects::read_string(&path).unwrap_or_default();
        if prev.lines().any(|l| norm(l) == norm(text) || norm(l).contains(&norm(text))) {
            return json!({"ok":true,"exists":true,"path":rel,"message":"這條記憶已存在，未重複寫入"});
        }
        let date = util::date_key(util::now_ms(), self.db.config.timezone_offset_minutes);
        let claim_id = util::new_id("claim");
        let line = format!("- {}（{}，來源：{}，claim:{}）", text, date,
            if source.is_empty() { "對話" } else { source }, claim_id);
        let _ = util::atomic_write(&path, format!("{}\n{}\n", prev.trim_end(), line).as_bytes());
        self.db.claims.insert(0, json!({
            "id": claim_id, "text": text, "path": rel.clone(),
            "source": if source.is_empty() { "對話" } else { source },
            "sourceChatId": source_chat_id, "date": date,
            "createdAt": util::now_ms(), "status": "active",
            "supersedes": "", "supersededBy": "",
        }));
        json!({"ok":true,"exists":false,"path":rel,"claimId":claim_id,
               "message":"已存入記憶（附 claim 出處，可用 meowse_memory_explain 查、meowse_memory_correct 糾正）"})
    }

    /// claim 出處查詢（meowse_memory_explain 等價）：id 精確或文字關鍵字
    pub(crate) fn claim_explain(&self, query: &str) -> Vec<Value> {
        let q = query.trim().to_lowercase();
        self.db.claims.iter()
            .filter(|c| q.is_empty()
                || c["id"].as_str().unwrap_or("").to_lowercase() == q
                || c["text"].as_str().unwrap_or("").to_lowercase().contains(&q))
            .take(20).cloned().collect()
    }

    /// 糾正 claim：舊 claim 標 superseded（保留出處鏈不刪），新事實寫入
    /// MEMORY.md 並建新 claim 連回舊 claim。
    pub(crate) fn claim_correct(&mut self, claim_id: &str, new_text: &str,
                         source: &str, source_chat_id: &str) -> Result<Value, String> {
        let new_text = new_text.trim();
        if new_text.is_empty() { return Err("更正內容不可為空".into()); }
        let pos = self.db.claims.iter().position(|c| c["id"].as_str() == Some(claim_id))
            .ok_or_else(|| format!("找不到 claim「{}」（先用 meowse_memory_explain 查）", claim_id))?;
        if self.db.claims[pos]["status"].as_str() == Some("superseded") {
            return Err(format!("claim「{}」已被取代，請糾正最新版 claim", claim_id));
        }
        let date = util::date_key(util::now_ms(), self.db.config.timezone_offset_minutes);
        let new_id = util::new_id("claim");
        let path = self.home.join("MEMORY.md");
        let prev = effects::read_string(&path).unwrap_or_default();
        let line = format!("- {}（{}，來源：{}，claim:{}，更正 claim:{}）",
            new_text, date, if source.is_empty() { "對話" } else { source },
            new_id, claim_id);
        let _ = util::atomic_write(&path,
            format!("{}\n{}\n", prev.trim_end(), line).as_bytes());
        self.db.claims[pos]["status"] = json!("superseded");
        self.db.claims[pos]["supersededBy"] = json!(new_id);
        let claim = json!({
            "id": new_id, "text": new_text, "path": "MEMORY.md",
            "source": if source.is_empty() { "對話" } else { source },
            "sourceChatId": source_chat_id, "date": date,
            "createdAt": util::now_ms(), "status": "active",
            "supersedes": claim_id, "supersededBy": "",
        });
        self.db.claims.insert(0, claim.clone());
        Ok(json!({"ok":true,"claim":claim,
                  "message":format!("已更正：舊 claim {} 標 superseded（保留出處），新 claim {} 生效", claim_id, new_id)}))
    }


    /// 背景萃取寫入：事實逐條去重寫當日筆記 + 提升 MEMORY.md，附來源對話 id 與日期
    pub(crate) fn append_extracted_facts(&mut self, facts: &[String], source_chat_id: &str) -> (usize, usize) {
        let mut added = 0usize;
        let mut skipped = 0usize;
        for fact in facts {
            let f = fact.trim().trim_start_matches(['-','*',' ']).trim();
            if f.chars().count() < 4 { skipped += 1; continue; }
            let r1 = self.memory_save_claim(f, "daily", &format!("萃取自對話 {}", source_chat_id), source_chat_id);
            let r2 = self.memory_save_claim(f, "memory", &format!("萃取自對話 {}", source_chat_id), source_chat_id);
            if r1["exists"].as_bool() == Some(true) && r2["exists"].as_bool() == Some(true) {
                skipped += 1;
            } else { added += 1; }
        }
        (added, skipped)
    }

    /// v0.20.1 安全解析資料目錄內的相對路徑：
    /// 拒絕絕對路徑、Windows 磁碟前綴（C:/）、UNC（//server）、NUL；
    /// lexically 正規化 ./ ../（跳出根目錄即拒）；最後 canonicalize
    /// 既有部分並確認仍在 home 內（擋 symlink 目錄逃逸，含寫入新檔）。
    pub fn safe_path(&self, rel: &str) -> Option<PathBuf> {
        let rel = rel.replace('\\', "/");
        if rel.is_empty() || rel.contains('\0') || rel.starts_with('/') {
            return None;
        }
        let bytes = rel.as_bytes();
        if bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic() {
            return None; // C:/ D:\\ 等磁碟前綴
        }
        let mut parts: Vec<&str> = Vec::new();
        for part in rel.split('/') {
            match part {
                "" | "." => {}
                ".." => {
                    if parts.pop().is_none() {
                        return None;
                    }
                }
                _ => parts.push(part),
            }
        }
        if parts.is_empty() {
            return None;
        }
        let joined = parts.iter().fold(self.home.clone(), |acc, part| acc.join(part));
        // canonicalize 檢查：找最深既有祖先，解析 symlink 後須在 home 內
        let home_canon = effects::canonicalize(&self.home).unwrap_or_else(|_| self.home.clone());
        let mut ancestor = joined.as_path();
        let mut suffix: Vec<std::ffi::OsString> = Vec::new();
        loop {
            if let Ok(canon) = effects::canonicalize(ancestor) {
                if !canon.starts_with(&home_canon) {
                    return None;
                }
                let mut out = canon;
                for part in suffix.iter().rev() {
                    out.push(part);
                }
                return Some(out);
            }
            suffix.push(ancestor.file_name()?.to_os_string());
            ancestor = ancestor.parent()?;
        }
    }


    /// 相對路徑詞彙正規化：解 `.`/`..`（逃出根回 None）、反斜線轉 /。
    /// 前綴檢查必須在正規化之後，否則
    /// `workspace/library/../../evil.md` 會通過前綴卻寫到 home 根。
    fn normalize_rel(rel: &str) -> Option<String> {
        let rel = rel.replace('\\', "/");
        if rel.is_empty() || rel.contains('\0') || rel.starts_with('/') {
            return None;
        }
        let bytes = rel.as_bytes();
        if bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic() {
            return None;
        }
        let mut parts: Vec<&str> = Vec::new();
        for part in rel.split('/') {
            match part {
                "" | "." => {}
                ".." => {
                    if parts.pop().is_none() {
                        return None;
                    }
                }
                _ => parts.push(part),
            }
        }
        if parts.is_empty() {
            return None;
        }
        Some(parts.join("/"))
    }


    /// safe_path + 限子目錄（prefix 以 / 結尾或為完整檔名）。
    /// 先正規化再驗前綴，且 canonical 結果須仍在該前綴目錄內
    /// （symlink 逃逸一併擋）。
    pub(crate) fn safe_path_in(&self, rel: &str, prefixes: &[&str]) -> Option<PathBuf> {
        let norm = Self::normalize_rel(rel)?;
        let matched = prefixes.iter().find(|pre| {
            let pre_norm = pre.trim_end_matches('/');
            norm == pre_norm || norm.starts_with(&format!("{}/", pre_norm))
        })?;
        let resolved = self.safe_path(&norm)?;
        // canonical 含納檢查：前綴目錄（或完整檔名）的 canonical 位置
        let home_canon = effects::canonicalize(&self.home).unwrap_or_else(|_| self.home.clone());
        let prefix_rel = matched.trim_end_matches('/');
        let prefix_abs = home_canon.join(prefix_rel);
        let prefix_canon = effects::canonicalize(&prefix_abs).unwrap_or(prefix_abs);
        if resolved == prefix_canon || resolved.starts_with(&prefix_canon) {
            Some(resolved)
        } else {
            None
        }
    }



    /// v0.2 助理身分（名字 / 頭像 emoji / 個性 / 主題）
    pub(crate) fn identity_json(&self) -> Value {
        let c = &self.db.config;
        json!({
            "assistantName": c.assistant_name,
            "assistantEmoji": c.assistant_emoji,
            "avatar": c.avatar,
            "personality": c.personality,
            "theme": c.theme,
            "onboarded": c.onboarded,
        })
    }


    /// v0.18 avatar spec 驗證/清洗：只留已知欄位與合法值，image 限 data URL 大小
    pub(crate) fn sanitize_avatar(v: &Value) -> Result<Value, String> {
        let obj = v.as_object().ok_or("avatar 需為物件")?;
        let mut out = json!({});
        let pick = |key: &str, allowed: &[&str], out: &mut Value| -> Result<(), String> {
            if let Some(x) = obj.get(key) {
                let x = x.as_str().ok_or(format!("avatar.{} 需為字串", key))?;
                let hex = x.len() == 7 && x.starts_with('#')
                    && x[1..].chars().all(|c| c.is_ascii_hexdigit());
                if !allowed.contains(&x) && !hex {
                    return Err(format!("avatar.{} 不支援的值：{}", key, x));
                }
                out[key] = json!(x);
            }
            Ok(())
        };
        pick("color", &["orange","gray","black","white","pink","blue","mint","purple"], &mut out)?;
        pick("bg", &["soft","sky","mint","pink","lavender","gray"], &mut out)?;
        pick("accessory", &["none","sunglasses","bow","hat","scarf"], &mut out)?;
        pick("expression", &["default","happy","sleepy"], &mut out)?;
        if let Some(img) = obj.get("image") {
            let img = img.as_str().ok_or("avatar.image 需為字串")?;
            if !img.is_empty() {
                if !img.starts_with("data:image/") || img.len() > 400_000 {
                    return Err("avatar.image 需為 data:image URL 且小於 400KB".into());
                }
                out["image"] = json!(img);
            }
        }
        Ok(out)
    }


    pub(crate) fn apply_avatar(&mut self, v: &Value, merge: bool) -> Result<Value, String> {
        let clean = Self::sanitize_avatar(v)?;
        if merge {
            let mut cur = self.db.config.avatar.clone();
            if !cur.is_object() { cur = json!({}); }
            for (k, val) in clean.as_object().unwrap() {
                cur[k] = val.clone();
            }
            // image 空字串 = 移除上傳圖，回到 SVG 貓
            if v.get("image").and_then(|x| x.as_str()) == Some("") {
                if let Some(o) = cur.as_object_mut() { o.remove("image"); }
            }
            self.db.config.avatar = cur;
        } else {
            self.db.config.avatar = clean;
        }
        Ok(self.db.config.avatar.clone())
    }

}
