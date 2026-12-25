//! app::memory — 記憶維護：tidy / relationships / goals / profile / 萃取匯入。
//! 自 src/app.rs 機械式拆出（v0.23.1）：方法本體逐字搬移，
//! 私有方法改 pub(super) 供 app 子模組互呼，行為不變。

#[allow(unused_imports)]
use super::*;

impl App {
    /// v0.10 語意整理：Pi fast 模型（Sonnet 5.5 pattern，mode=fast 路由）
    /// 結構化 JSON -> 逐字引用驗證後套用。無 Pi/DEMO/解析失敗降級規則式
    /// 並寫 skipped 明示；矛盾只記錄提醒不自動改（避免改壞記憶）。
    pub(super) fn semantic_tidy(self: &Arc<Self>, recent_msgs: &[(String, String, String, i64)],
                     date: &str, changes: &mut Vec<String>,
                     reminders: &mut Vec<String>, skipped: &mut Vec<String>)
    {
        if self.demo {
            skipped.push("語意整理降級：DEMO/無 Pi，只做規則式整理（接上 Pi 後自動用 fast 模型語意整理）".into());
            return;
        }
        let memory_md = effects::read_string(self.home.join("MEMORY.md")).unwrap_or_default();
        let profile_md = effects::read_string(self.home.join("memory/PROFILE.md")).unwrap_or_default();
        let people_index = {
            let store = self.store.lock_recover();
            store.people_groups_index("people")
        };
        let user_msgs: Vec<String> = recent_msgs.iter()
            .filter(|m| m.1 == "user").map(|m| m.2.clone()).collect();
        let prompt = crate::v10::semantic_prompt(&memory_md, &profile_md, &people_index, &user_msgs);
        let text = match self.run_oneshot(&prompt, "fast") {
            Ok((t, _steps)) => t,
            Err(e) => {
                skipped.push(format!(
                    "語意整理降級：Pi fast 模型呼叫失敗（{}），本次只做規則式整理", e));
                return;
            }
        };
        let plan = match crate::v10::parse_semantic_plan(&text) {
            Ok(p) => p,
            Err(e) => {
                skipped.push(format!(
                    "語意整理降級：模型輸出不合格（{}），本次只做規則式整理，未套用任何語意變更", e));
                return;
            }
        };
        self.semantic_apply_merges(&plan, &memory_md, date, changes, skipped);
        self.semantic_apply_contradictions(&plan, changes, reminders);
        self.semantic_apply_preferences(&plan, date, changes);
        self.semantic_apply_relationships(&plan, date, changes);
        self.semantic_apply_alignment(&plan, date, changes);
        if plan.merges.is_empty() && plan.contradictions.is_empty()
            && plan.preferences.is_empty() && plan.relationships.is_empty()
            && plan.alignment.is_empty()
        {
            changes.push("語意整理：fast 模型檢查完成，無需合併/矛盾/新偏好（誠實記錄已跑）".into());
        }
    }

    /// Phase5：semantic_tidy 階段抽出（本體逐字搬移）
    fn semantic_apply_merges(self: &Arc<Self>, plan: &crate::v10::SemanticPlan, memory_md: &str, date: &str, changes: &mut Vec<String>, skipped: &mut Vec<String>) {
        // 1) 合併（逐字引用驗證；套用前封存原文）
        if !plan.merges.is_empty() {
            let (new_content, removed, merge_skipped) =
                crate::v10::apply_semantic_merges(&memory_md, &plan);
            for s in merge_skipped {
                skipped.push(s);
            }
            if removed > 0 {
                let bak_rel = format!("memory/topics/memory-before-semantic-{}.md.bak", date);
                let _ = effects::ensure_dir_all(self.home.join("memory/topics"));
                let _ = util::atomic_write(&self.home.join(&bak_rel), memory_md.as_bytes());
                if util::atomic_write(&self.home.join("MEMORY.md"), new_content.as_bytes()).is_ok() {
                    changes.push(format!(
                        "語意合併：MEMORY.md 移除 {} 條語意重複事實（原文封存 {}）",
                        removed, bak_rel));
                }
            }
        }
    }

    /// Phase5：semantic_tidy 階段抽出（本體逐字搬移）
    fn semantic_apply_contradictions(&self, plan: &crate::v10::SemanticPlan, changes: &mut Vec<String>, reminders: &mut Vec<String>) {
        // 2) 矛盾：只提醒不自動改
        for (a, b, note) in &plan.contradictions {
            reminders.push(format!(
                "記憶矛盾待確認：「{}」vs「{}」{}（未自動修改，請在對話中確認哪個正確）",
                a.chars().take(60).collect::<String>(),
                b.chars().take(60).collect::<String>(),
                if note.is_empty() { String::new() } else { format!("（{}）", note) }));
        }
        if !plan.contradictions.is_empty() {
            changes.push(format!(
                "語意矛盾偵測：{} 組矛盾已提醒（未自動修改記憶）",
                plan.contradictions.len()));
        }
    }

    /// Phase5：semantic_tidy 階段抽出（本體逐字搬移）
    fn semantic_apply_preferences(self: &Arc<Self>, plan: &crate::v10::SemanticPlan, date: &str, changes: &mut Vec<String>) {
        // 3) 新偏好 -> PROFILE（去重）
        if !plan.preferences.is_empty() {
            let rel = "memory/PROFILE.md";
            let prev = effects::read_string(self.home.join(rel)).unwrap_or_default();
            let mut additions: Vec<String> = Vec::new();
            for p in &plan.preferences {
                if !prev.contains(p.as_str())
                    && !additions.iter().any(|a: &String| a.contains(p.as_str()))
                {
                    additions.push(format!("- {}（來源：語意整理，{}）", p, date));
                }
            }
            if !additions.is_empty() {
                let header = if prev.trim().is_empty() {
                    "# PROFILE — 偏好與工作方式（alignment 摘要，自我改進維護）

"
                } else { "" };
                let content = format!("{}{}
{}
", header, prev.trim_end(), additions.join("
"));
                if util::atomic_write(&self.home.join(rel), content.as_bytes()).is_ok() {
                    changes.push(format!(
                        "語意偏好：PROFILE.md 新增 {} 條（fast 模型萃取，已注入 system prompt）",
                        additions.len()));
                }
            }
        }
    }

    /// Phase5：semantic_tidy 階段抽出（本體逐字搬移）
    fn semantic_apply_relationships(self: &Arc<Self>, plan: &crate::v10::SemanticPlan, date: &str, changes: &mut Vec<String>) {
        // 4) relationships 補充（既有頁補筆記；新頁建立並標來源）
        for (name, relation, note) in &plan.relationships {
            let file = format!("{}.md", slugify(name));
            if file == ".md" { continue; }
            let path = self.home.join("memory/people").join(&file);
            if effects::path_exists(&(path)) {
                if note.is_empty() { continue; }
                let content = effects::read_string(&path).unwrap_or_default();
                if content.contains(note.as_str()) { continue; }
                let mut updated = content.clone();
                if !updated.contains("## 語意整理補充") {
                    updated.push_str("
## 語意整理補充
");
                }
                updated.push_str(&format!("- {}：{}
", date, note));
                if util::atomic_write(&path, updated.as_bytes()).is_ok() {
                    changes.push(format!(
                        "語意 relationships：memory/people/{} 補充（{}）", file, date));
                }
            } else {
                let _ = effects::ensure_dir_all(path.parent().unwrap());
                let body = format!(
                    "# {}

- 關係：{}
- 來源：語意整理（{}，請核對）
{}
",
                    name,
                    if relation.is_empty() { "（待確認）" } else { relation },
                    date,
                    if note.is_empty() { String::new() } else { format!("- {}
", note) });
                if util::atomic_write(&path, body.as_bytes()).is_ok() {
                    changes.push(format!(
                        "語意 relationships：新建 memory/people/{}（{}）", file, name));
                }
            }
        }
    }

    /// Phase5：semantic_tidy 階段抽出（本體逐字搬移）
    fn semantic_apply_alignment(self: &Arc<Self>, plan: &crate::v10::SemanticPlan, date: &str, changes: &mut Vec<String>) {
        // 5) alignment 一句話 -> PROFILE 頂部區塊（取代舊句）
        if !plan.alignment.is_empty() {
            let rel = "memory/PROFILE.md";
            let prev = effects::read_string(self.home.join(rel)).unwrap_or_default();
            let marker = "## 對齊摘要（語意整理）";
            let section = format!("{}
- {}（{}）
", marker, plan.alignment, date);
            let new_content = if let Some(pos) = prev.find(marker) {
                let rest = &prev[pos + marker.len()..];
                let tail = match rest.find("
## ") {
                    Some(i) => &rest[i + 1..],
                    None => "",
                };
                format!("{}{}{}", &prev[..pos], section, tail)
            } else if prev.trim().is_empty() {
                format!("# PROFILE — 偏好與工作方式（alignment 摘要，自我改進維護）

{}", section)
            } else {
                format!("{}
{}", prev.trim_end(), section)
            };
            if new_content != prev
                && util::atomic_write(&self.home.join(rel), new_content.as_bytes()).is_ok()
            {
                changes.push("語意 alignment：PROFILE.md 對齊摘要已更新（fast 模型合成）".into());
            }
        }
    }

    /// v0.11 語意品味摘要：fast 模型歸納主題，證據標題逐字驗證才寫入 TASTE.md
    pub(super) fn semantic_taste(self: &Arc<Self>, changes: &mut Vec<String>, skipped: &mut Vec<String>) {
        let taste = self.store.lock_recover().db.taste.clone();
        if taste.len() < 3 {
            return;
        }
        if self.demo {
            skipped.push("語意品味摘要跳過：DEMO/無 Pi（規則式主題彙整照常維護）".into());
            return;
        }
        let prompt = crate::v11::build_semantic_taste_prompt(&taste);
        match self.run_oneshot_ctx(&prompt, "fast", true, "") {
            Ok((text, _)) => {
                let (accepted, rejected) = crate::v11::validate_semantic_taste(&text, &taste);
                if accepted.is_empty() {
                    skipped.push(format!(
                        "語意品味摘要未套用：模型輸出無合格行（丟棄 {} 行，證據驗證不過）",
                        rejected
                    ));
                    return;
                }
                let store = self.store.lock_recover();
                store.write_taste_profile_semantic(Some(&accepted.join("\n")));
                changes.push(format!(
                    "語意品味摘要：TASTE.md 更新 {} 條主題（證據逐字驗證，丟棄 {} 行不合格）",
                    accepted.len(),
                    rejected
                ));
            }
            Err(e) => {
                skipped.push(format!("語意品味摘要跳過：fast 模型失敗（{}）", e));
            }
        }
    }

    pub(super) fn tidy_memory_files(&self, date: &str, changes: &mut Vec<String>) {
        let mut files: Vec<String> = vec!["MEMORY.md".into()];
        if let Ok(rd) = effects::read_dir(self.home.join("memory")) {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                if name.ends_with(".md") && name != "NOTES.md" && name != "PROFILE.md"
                    && !name.starts_with("imported-") {
                    files.push(format!("memory/{}", name));
                }
            }
        }
        files.sort();
        for rel in files {
            let path = self.home.join(&rel);
            let Ok(content) = effects::read_string(&path) else { continue };
            // 去重（bullet 行正規化）+ MEMORY.md claim 出處標記
            let mut seen: Vec<String> = Vec::new();
            let mut out_lines: Vec<String> = Vec::new();
            let mut deduped = 0usize;
            let mut claimed = 0usize;
            for line in content.lines() {
                let t = line.trim();
                let is_bullet = t.starts_with("- ") || t.starts_with("* ");
                if is_bullet {
                    let norm = t.trim_start_matches(['-', '*', ' '])
                        .split("（").next().unwrap_or(t).trim().to_lowercase();
                    if norm.chars().count() >= 4 && seen.contains(&norm) {
                        deduped += 1;
                        continue;
                    }
                    seen.push(norm);
                    if rel == "MEMORY.md" && !t.contains("來源") && !t.contains("claim:") {
                        out_lines.push(format!("{} <!-- claim: source=unmarked; marked={} -->",
                            line.trim_end(), date));
                        claimed += 1;
                        continue;
                    }
                }
                out_lines.push(line.to_string());
            }
            let mut new_content = out_lines.join("\n");
            if !new_content.ends_with('\n') { new_content.push('\n'); }
            if deduped > 0 || claimed > 0 {
                let _ = util::atomic_write(&path, new_content.as_bytes());
                if deduped > 0 {
                    changes.push(format!("記憶去重：{} 移除 {} 條重複 bullet", rel, deduped));
                }
                if claimed > 0 {
                    changes.push(format!("claim 出處標記：{} {} 條未標來源事實已標 claim: source=unmarked（{}）",
                        rel, claimed, date));
                }
            }
            // 長文件拆 topic（>6000 字元且 >=2 個 ## 段）
            let current = effects::read_string(&path).unwrap_or_default();
            if current.chars().count() > 6000 && rel.starts_with("memory/") {
                if let Some(n) = self.split_long_memory(&rel, &current, date) {
                    changes.push(format!(
                        "長文件拆 topic：{} 拆成 {} 個 memory/topics/ 檔，原文封存 .bak、原檔改索引",
                        rel, n));
                }
            }
        }
    }

    pub(super) fn split_long_memory(&self, rel: &str, content: &str, date: &str) -> Option<usize> {
        let stem = rel.trim_start_matches("memory/").trim_end_matches(".md").to_string();
        let mut preamble: Vec<String> = Vec::new();
        let mut sections: Vec<(String, Vec<String>)> = Vec::new();
        for line in content.lines() {
            if let Some(h) = line.strip_prefix("## ") {
                sections.push((h.trim().to_string(), vec![line.to_string()]));
            } else if let Some((_, lines)) = sections.last_mut() {
                lines.push(line.to_string());
            } else {
                preamble.push(line.to_string());
            }
        }
        if sections.len() < 2 { return None; }
        let dir = self.home.join("memory/topics").join(&stem);
        let _ = effects::ensure_dir_all(&dir);
        // 原文封存（.bak 不進記憶搜尋/注入）
        let bak_rel = format!("memory/topics/{}-original-{}.md.bak", stem, date);
        let _ = util::atomic_write(&self.home.join(&bak_rel), content.as_bytes());
        let mut index = preamble.join("\n");
        if !index.ends_with('\n') { index.push('\n'); }
        index.push_str(&format!("\n（{} 自我改進拆分：原文封存 {}）\n", date, bak_rel));
        for (i, (title, lines)) in sections.iter().enumerate() {
            let slug = slugify(title);
            let file = format!("{:02}-{}.md", i + 1,
                if slug.is_empty() { "topic".to_string() } else { slug });
            let _ = util::atomic_write(&dir.join(&file),
                format!("{}\n", lines.join("\n")).as_bytes());
            index.push_str(&format!("- [{}](topics/{}/{})\n", title, stem, file));
        }
        let _ = util::atomic_write(&self.home.join(rel), index.as_bytes());
        Some(sections.len())
    }

    pub(super) fn maintain_relationships(&self, msgs: &[(String, String, String, i64)],
                              date: &str, offset: i64, changes: &mut Vec<String>)
    {
        // 既有 people/groups 頁：近期提及更新
        for sub in ["people", "groups"] {
            let dir = self.home.join("memory").join(sub);
            let Ok(rd) = effects::read_dir(&dir) else { continue };
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                if !name.ends_with(".md") || name == "INDEX.md" { continue; }
                let content = effects::read_string(e.path()).unwrap_or_default();
                let title = content.lines().next().unwrap_or("")
                    .trim_start_matches('#').trim().to_string();
                if title.chars().count() < 2 { continue; }
                for (chat_id, role, text, ts) in msgs {
                    if role != "user" || !text.contains(&title) { continue; }
                    let snippet: String = text.chars().take(120).collect();
                    if content.contains(&snippet) { continue; }
                    let day = util::date_key(*ts, offset);
                    let mut updated = content.clone();
                    if !updated.contains("## 最近提及") {
                        updated.push_str("\n## 最近提及\n");
                    }
                    updated.push_str(&format!("- {}（對話 {}）：{}\n", day, chat_id, snippet));
                    let _ = util::atomic_write(&e.path(), updated.as_bytes());
                    changes.push(format!("relationships：memory/{}/{} 補最近提及（{}）",
                        sub, name, day));
                    break; // 每頁每日最多補一筆，避免灌爆
                }
            }
        }
        // 新關係提及建頁
        for (chat_id, role, text, _ts) in msgs {
            if role != "user" { continue; }
            for (name, relation, sub) in extract_relations(text) {
                let file = format!("{}.md", slugify(&name));
                if file == ".md" { continue; }
                let path = self.home.join("memory").join(sub).join(&file);
                if effects::path_exists(&(path)) { continue; }
                let content = format!(
                    "# {}\n\n- 關係：{}\n- 來源：對話 {}（{} 自我改進萃取，請核對）\n\n## 最近提及\n- {}：{}\n",
                    name, relation, chat_id, date, date,
                    text.chars().take(120).collect::<String>());
                let _ = effects::ensure_dir_all(path.parent().unwrap());
                if util::atomic_write(&path, content.as_bytes()).is_ok() {
                    changes.push(format!("relationships：新建 memory/{}/{}（{}：{}）",
                        sub, file, relation, name));
                }
            }
        }
        // INDEX 重生（注入用）
        let store = self.store.lock_recover();
        let _ = store.people_groups_index("people");
        let _ = store.people_groups_index("groups");
    }

    pub(super) fn maintain_goals(&self, goals: &[Goal], now: i64, date: &str,
                      changes: &mut Vec<String>, reminders: &mut Vec<String>)
    {
        let mut lines = vec![format!("# 目標進度彙整（{} 自我改進）\n", date)];
        for g in goals {
            let last_ts = g.logs.iter()
                .filter_map(|l| l["ts"].as_i64()).max().unwrap_or(g.created_at);
            let last_text = g.logs.last()
                .and_then(|l| l["text"].as_str()).unwrap_or("（尚無日誌）");
            lines.push(format!("- [{}] {}：{} 筆日誌，最近 {}：{}",
                g.status, g.title, g.logs.len(),
                util::date_key(last_ts, 480),
                last_text.chars().take(100).collect::<String>()));
            if g.status == "active" && !g.muted && now - last_ts > 14 * 86_400_000 {
                reminders.push(format!("「{}」已 {} 天未更新",
                    g.title, (now - last_ts) / 86_400_000));
            }
        }
        if goals.is_empty() {
            lines.push("- （尚無目標）".into());
        }
        let rel = "memory/topics/goals-summary.md";
        let content = lines.join("\n") + "\n";
        let prev = effects::read_string(self.home.join(rel)).unwrap_or_default();
        // 只比內容（忽略日期行）避免每日假變更
        let strip_date = |s: &str| s.lines().skip(1).collect::<Vec<_>>().join("\n");
        if strip_date(&prev) != strip_date(&content) {
            let _ = effects::ensure_dir_all(self.home.join("memory/topics"));
            let _ = util::atomic_write(&self.home.join(rel), content.as_bytes());
            changes.push(format!("goals 維護：進度彙整更新 {}（{} 個目標）", rel, goals.len()));
        }
    }

    pub(super) fn maintain_profile(&self, msgs: &[(String, String, String, i64)],
                        personality: &str, topics: &str, feed: &str,
                        date: &str, changes: &mut Vec<String>)
    {
        let rel = "memory/PROFILE.md";
        let prev = effects::read_string(self.home.join(rel)).unwrap_or_default();
        let mut additions: Vec<String> = Vec::new();
        let mut consider = |line: String| {
            let norm = line.trim().to_lowercase();
            if norm.chars().count() >= 4
                && !prev.to_lowercase().contains(&norm)
                && !additions.iter().any(|a: &String| a.to_lowercase().contains(&norm))
            {
                additions.push(line);
            }
        };
        if !personality.trim().is_empty() {
            consider(format!("- 個性設定：{}（來源：Settings，{}）", personality.trim(), date));
        }
        if !topics.trim().is_empty() {
            consider(format!("- 主動主題：{}（來源：Settings，{}）", topics.trim(), date));
        }
        if !feed.trim().is_empty() {
            consider(format!("- Feed brief：{}（來源：Settings，{}）",
                feed.trim().chars().take(160).collect::<String>(), date));
        }
        for (chat_id, role, text, _ts) in msgs {
            if role != "user" { continue; }
            for sentence in text.split(['。', '\n', '；']) {
                let s = sentence.trim();
                if ["我喜歡", "我不喜歡", "我偏好", "我的習慣", "請用", "不要用",
                    "希望你", "以後都", "記得我"].iter().any(|k| s.contains(k))
                    && s.chars().count() >= 6 && s.chars().count() <= 160
                {
                    consider(format!("- {}（來源：對話 {}，{}）", s, chat_id, date));
                }
            }
        }
        if additions.is_empty() { return; }
        let header = if prev.trim().is_empty() {
            "# PROFILE — 偏好與工作方式（alignment 摘要，自我改進維護）\n\n"
        } else { "" };
        let content = format!("{}{}\n{}\n", header, prev.trim_end(), additions.join("\n"));
        if util::atomic_write(&self.home.join(rel), content.as_bytes()).is_ok() {
            changes.push(format!("alignment：PROFILE.md 新增 {} 條偏好/工作方式（已注入 system prompt）",
                additions.len()));
        }
    }

    pub(super) fn skill_suggestions(&self, msgs: &[(String, String, String, i64)],
                         date: &str, changes: &mut Vec<String>)
    {
        let skills = self.list_skills();
        let user_texts: Vec<&str> = msgs.iter()
            .filter(|m| m.1 == "user").map(|m| m.2.as_str()).collect();
        let mut suggestions: Vec<String> = Vec::new();
        for sk in &skills {
            let name = sk["name"].as_str().unwrap_or("");
            let desc = sk["description"].as_str().unwrap_or("");
            let hits = user_texts.iter()
                .filter(|t| t.contains(name)
                    || desc.split([' ', '、', '，']).any(|w| w.chars().count() >= 3 && t.contains(w)))
                .count();
            if hits == 0 && user_texts.len() >= 5 {
                suggestions.push(format!(
                    "- skill「{}」近 14 天對話未被觸發：考慮在 SKILL.md description 補觸發詞/範例，或確認是否還需要（只建議，未自動改）",
                    name));
            }
        }
        // 重複請求但無 skill 命中 -> 建議新 skill
        let mut freq: HashMap<String, usize> = HashMap::new();
        for t in &user_texts {
            let key: String = t.trim().chars().take(12).collect();
            if key.chars().count() >= 6 { *freq.entry(key).or_default() += 1; }
        }
        for (key, n) in freq.iter().filter(|(_, n)| **n >= 3) {
            suggestions.push(format!(
                "- 重複請求「{}…」出現 {} 次：考慮做成 skill 固定流程（只建議，未自動建立）",
                key, n));
        }
        suggestions.sort();
        suggestions.dedup();
        let rel = "memory/skill-suggestions.md";
        let content = format!("# Skill 改進建議（{}，只建議不自動改）\n\n{}\n",
            date,
            if suggestions.is_empty() { "- （目前無建議）".to_string() }
            else { suggestions.join("\n") });
        let prev = effects::read_string(self.home.join(rel)).unwrap_or_default();
        let strip_date = |s: &str| s.lines().skip(1).collect::<Vec<_>>().join("\n");
        if strip_date(&prev) != strip_date(&content) {
            let _ = util::atomic_write(&self.home.join(rel), content.as_bytes());
            changes.push(format!("skill 改進建議：更新 {}（{} 條，只建議未改 skill）",
                rel, suggestions.len()));
        }
    }


/// Phase5：階段抽出（本體逐字搬移，行為不變）
fn classify_import_lines(content: &str) -> (Vec<String>, Vec<String>, Vec<String>, Vec<(String, String, &'static str)>) {
        // 萃取：bullet 事實、偏好句、人物關係、目標行
        let mut facts: Vec<String> = Vec::new();
        let mut prefs: Vec<String> = Vec::new();
        let mut goal_titles: Vec<String> = Vec::new();
        let mut people: Vec<(String, String, &'static str)> = Vec::new();
        for line in content.lines() {
            let t = line.trim().trim_start_matches(['-', '*', ' ']).trim();
            if t.chars().count() < 4 || t.starts_with('#') { continue; }
            if let Some(g) = t.strip_prefix("目標：").or_else(|| t.strip_prefix("目標:")) {
                if !g.trim().is_empty() { goal_titles.push(g.trim().to_string()); }
                continue;
            }
            if ["我喜歡", "我不喜歡", "我偏好", "我的習慣", "請用", "不要用", "希望你"]
                .iter().any(|k| t.contains(k)) {
                prefs.push(t.to_string());
            } else if line.trim_start().starts_with(['-', '*']) {
                facts.push(t.to_string());
            }
            for rel3 in extract_relations(t) {
                if !people.contains(&rel3) { people.push(rel3); }
            }
        }
        facts.truncate(50);
        (facts, prefs, goal_titles, people)
}

    /// 匯入萃取：原文封存 + 事實/偏好/人物/目標真萃取並注入
    pub fn import_memory_extract(&self, content: &str, source: &str)
        -> Result<Value, String>
    {
        let date = util::date_key(util::now_ms(), 480);
        let rel = format!("memory/imported-{}.md", date);
        let path = self.home.join(&rel);
        let prev = effects::read_string(&path).unwrap_or_default();
        let archived = format!("{}\n\n## 匯入自 {}（{}）\n\n{}\n",
            prev, source, date, content);
        util::atomic_write(&path, archived.as_bytes()).map_err(|e| e.to_string())?;
        let (facts, prefs, goal_titles, people) = Self::classify_import_lines(content);
        let (added_facts, skipped_facts) = {
            let mut store = self.store.lock_recover();
            let r = store.append_extracted_facts(&facts, &format!("匯入自 {}", source));
            store.save();
            r
        };
        // 偏好 -> PROFILE
        let mut added_prefs = 0usize;
        if !prefs.is_empty() {
            let profile_rel = "memory/PROFILE.md";
            let prev_p = effects::read_string(self.home.join(profile_rel)).unwrap_or_default();
            let mut additions: Vec<String> = Vec::new();
            for p in &prefs {
                if !prev_p.contains(p.as_str()) {
                    additions.push(format!("- {}（來源：匯入自 {}，{}）", p, source, date));
                }
            }
            if !additions.is_empty() {
                let header = if prev_p.trim().is_empty() {
                    "# PROFILE — 偏好與工作方式（alignment 摘要，自我改進維護）\n\n"
                } else { "" };
                let _ = util::atomic_write(&self.home.join(profile_rel),
                    format!("{}{}\n{}\n", header, prev_p.trim_end(),
                        additions.join("\n")).as_bytes());
                added_prefs = additions.len();
            }
        }
        // 人物 -> people/groups 頁
        let mut added_people = 0usize;
        for (name, relation, sub) in &people {
            let file = format!("{}.md", slugify(name));
            if file == ".md" { continue; }
            let p = self.home.join("memory").join(sub).join(&file);
            if effects::path_exists(&(p)) { continue; }
            let _ = effects::ensure_dir_all(p.parent().unwrap());
            let body = format!("# {}\n\n- 關係：{}\n- 來源：匯入自 {}（{}）\n",
                name, relation, source, date);
            if util::atomic_write(&p, body.as_bytes()).is_ok() { added_people += 1; }
        }
        // 目標 -> Goals（同名不重複）
        let mut added_goals = 0usize;
        {
            let mut store = self.store.lock_recover();
            for title in &goal_titles {
                if store.db.goals.iter().any(|g| &g.title == title) { continue; }
                store.db.goals.insert(0, Goal {
                    id: util::new_id("goal"), title: title.clone(),
                    detail: format!("匯入自 {}（{}）", source, date),
                    status: "active".into(), logs: vec![],
                    created_at: util::now_ms(), parent_id: String::new(),
                    sort_order: 0, muted: false,
                });
                added_goals += 1;
            }
            let _ = store.people_groups_index("people");
            let _ = store.people_groups_index("groups");
            store.log_activity("memory", &format!(
                "匯入萃取（{}）：事實 +{}、偏好 +{}、人物 +{}、目標 +{}",
                source, added_facts, added_prefs, added_people, added_goals));
            store.save();
        }
        // NOTES 記一筆
        let notes_rel = "memory/NOTES.md";
        let prev_n = effects::read_string(self.home.join(notes_rel)).unwrap_or_default();
        let header = if prev_n.trim().is_empty() {
            "# NOTES — 自我改進變更紀錄\n\n"
        } else { "" };
        let _ = util::atomic_write(&self.home.join(notes_rel), format!(
            "{}{}\n## {} 匯入萃取（{}）\n- 原文封存 {}\n- 事實進 MEMORY.md +{}（去重跳過 {}）、偏好進 PROFILE.md +{}、人物頁 +{}、目標 +{}\n",
            header, prev_n, date, source, rel,
            added_facts, skipped_facts, added_prefs, added_people, added_goals).as_bytes());
        Ok(json!({"ok": true, "path": rel, "source": source,
            "extracted": {"facts": added_facts, "factsSkipped": skipped_facts,
                "preferences": added_prefs, "people": added_people,
                "goals": added_goals},
            "message": format!("匯入完成：原文封存 {}，萃取事實 {} 條進 MEMORY.md、偏好 {} 條進 PROFILE、人物 {}、目標 {}；下一則訊息重新注入生效。",
                rel, added_facts, added_prefs, added_people, added_goals)}))
    }

}

/// 解析 Ideas 卡片行「標題｜說明」（容忍 - / * / 編號前綴）
pub fn parse_idea_lines(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for line in text.lines() {
        let l = line.trim().trim_start_matches(['-', '*', ' ']).trim();
        let l = l.split_once(". ").map(|(_, rest)| rest).unwrap_or(l);
        if let Some((t, b)) = l.split_once(['｜', '|']) {
            let (t, b) = (t.trim().to_string(), b.trim().to_string());
            if !t.is_empty() && t.chars().count() <= 80 && !b.is_empty() {
                out.push((t, b));
            }
        }
        if out.len() >= 5 { break; }
    }
    out
}

/// 解析萃取事實行（- 開頭，排除標題/空行）
pub fn parse_fact_lines(text: &str) -> Vec<String> {
    text.lines()
        .map(|l| l.trim())
        .filter(|l| l.starts_with('-') || l.starts_with('*'))
        .map(|l| l.trim_start_matches(['-', '*', ' ']).trim().to_string())
        .filter(|l| l.chars().count() >= 4)
        .take(30)
        .collect()
}
