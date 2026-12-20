use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};

use crate::util;

#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase", default)]
pub struct Config {
    pub deep_pattern: String,
    pub fast_pattern: String,
    pub thinking: String,
    pub timezone_offset_minutes: i64,
    pub pi_path: String,
    pub onboarded: bool,
    pub port: u16,
    /// v0.2 助理身分與外觀（舊 data.json 缺欄位時由 Default 補齊）
    pub assistant_name: String,
    pub assistant_emoji: String,
    pub personality: String,
    pub theme: String, // system | light | dark
}

impl Default for Config {
    fn default() -> Self {
        Config {
            deep_pattern: "opus 5.5".into(),
            fast_pattern: "sonnet 5.5".into(),
            thinking: "medium".into(),
            timezone_offset_minutes: 480,
            pi_path: String::new(),
            onboarded: false,
            port: 7788,
            assistant_name: "喵斯".into(),
            assistant_emoji: "🐱".into(),
            personality: "直接實用、先給結論、繁體中文".into(),
            theme: "system".into(),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Step {
    pub name: String,
    pub detail: String,
    pub status: String, // running | done | error
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Msg {
    pub id: String,
    pub role: String, // user | assistant | system
    pub text: String,
    pub steps: Vec<Step>,
    pub ts: i64,
    pub model: String,
    pub usage: Option<Value>,
    /// v0.2：emoji 反應（toggle 儲存）與引用回覆（被引用訊息 id + 摘要）
    pub reactions: Vec<String>,
    pub reply_to: String,
    pub reply_quote: String,
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Chat {
    pub id: String,
    pub title: String,
    pub archived: bool,
    pub created_at: i64,
    pub updated_at: i64,
    pub messages: Vec<Msg>,
    pub context_percent: f64,
    /// v0.2：composer 草稿（後端持久化）、釘選、主對話標記
    pub draft: String,
    pub pinned: bool,
    pub is_main: bool,
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Goal {
    pub id: String,
    pub title: String,
    pub detail: String,
    pub status: String, // active | done
    pub logs: Vec<Value>, // {ts,text}
    pub created_at: i64,
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Schedule {
    pub id: String,
    pub name: String,
    pub prompt: String,
    pub kind: String, // once | interval | cron
    pub expr: String,
    pub enabled: bool,
    pub target: String, // feed | inbox
    pub mode: String,   // auto | deep | fast
    pub next_run: Option<i64>,
    pub last_run: Option<i64>,
    pub missed: i64,
    pub created_at: i64,
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct FeedItem {
    pub id: String,
    pub title: String,
    pub body: String,
    pub source: String,
    pub ts: i64,
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Idea {
    pub id: String,
    pub title: String,
    pub body: String,
    pub status: String, // open | done | skipped
    pub ts: i64,
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct InboxItem {
    pub id: String,
    pub title: String,
    pub body: String,
    pub source: String,
    pub read: bool,
    pub ts: i64,
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Subagent {
    pub id: String,
    pub task: String,
    pub status: String, // running | done | failed
    pub result: String,
    pub steps: Vec<Step>,
    pub chat_id: String,
    pub created_at: i64,
    pub finished_at: Option<i64>,
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Db {
    pub config: Config,
    pub chats: Vec<Chat>,
    pub goals: Vec<Goal>,
    pub schedules: Vec<Schedule>,
    pub feed: Vec<FeedItem>,
    pub ideas: Vec<Idea>,
    pub inbox: Vec<InboxItem>,
    pub subagents: Vec<Subagent>,
    pub usage_days: Vec<Value>, // {date,tokens,cost,costKnown}
    pub routes: Vec<Value>,     // {ts,chatId,mode,model,reason}
    pub connectors: Vec<Value>,
}

pub fn default_connectors() -> Vec<Value> {
    vec![
        json!({"name":"browser","enabled":false,"command":"","note":"瀏覽器自動化（需自行接 MCP server，v0.1 僅設定框架）","status":"未連接"}),
        json!({"name":"fetch","enabled":false,"command":"","note":"網頁抓取（需自行接 MCP server，v0.1 僅設定框架）","status":"未連接"}),
        json!({"name":"mcp-custom","enabled":false,"command":"","note":"自訂 MCP server 指令範本","status":"未連接"}),
    ]
}

pub struct Store {
    pub home: PathBuf,
    pub db: Db,
}

impl Store {
    pub fn open(home: PathBuf) -> Store {
        let _ = fs::create_dir_all(&home);
        let path = home.join("data.json");
        let mut db: Db = fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        if db.connectors.is_empty() {
            db.connectors = default_connectors();
        }
        let store = Store { home, db };
        store.init_files();
        store
    }

    pub fn save(&self) {
        if let Ok(s) = serde_json::to_string_pretty(&self.db) {
            let _ = util::atomic_write(&self.home.join("data.json"), s.as_bytes());
        }
    }

    /// 建立目錄與範本檔（已存在不覆寫）
    pub fn init_files(&self) {
        for d in [
            "memory",
            "memory/people",
            "memory/groups",
            "workspace/spaces",
            "workspace/library",
            "workspace/uploads",
            "skills",
            "pi-sessions",
        ] {
            let _ = fs::create_dir_all(self.home.join(d));
        }
        let templates: [(&str, &str); 4] = [
            ("SOUL.md", "# SOUL.md — Meowse 的個性\n\n你是 Meowse（喵斯），使用者的個人助理。\n- 繁體中文、直接實用、先給結論。\n- 結果優先：過程摺疊成一行進度，只有真正擋住的決策才問使用者。\n- 誠實：沒驗證就說沒驗證，不假裝成功、不捏造資料。\n"),
            ("USER.md", "# USER.md — 使用者\n\n- 名字：\n- 時區：Asia/Taipei\n- 偏好：\n"),
            ("MEMORY.md", "# MEMORY.md — 長期記憶\n\n（重要事實、決策、偏好寫在這裡；每日細節寫 memory/YYYY-MM-DD.md）\n"),
            ("AGENTS.md", "# AGENTS.md — 工作規則\n\n- 交付物（HTML/Markdown/檔案）放到 workspace/spaces/ 或 workspace/library/，不要只貼在對話裡。\n- 學到重要事實時更新 MEMORY.md 或 memory/ 每日筆記；密鑰、密碼、token 絕不寫進記憶。\n- 破壞性操作（刪除、覆寫、對外傳送）先取得使用者核准。\n"),
        ];
        for (name, content) in templates {
            let p = self.home.join(name);
            if !p.exists() {
                let _ = fs::write(&p, content);
            }
        }
        // 內建 skills 範本（include_str，首次啟動複製到資料目錄，可自行修改）
        let skills: [(&str, &str); 5] = [
            ("morning-brief", include_str!("../skills/morning-brief/SKILL.md")),
            ("weekly-review", include_str!("../skills/weekly-review/SKILL.md")),
            ("file-organize", include_str!("../skills/file-organize/SKILL.md")),
            ("web-research", include_str!("../skills/web-research/SKILL.md")),
            ("memory-tidy", include_str!("../skills/memory-tidy/SKILL.md")),
        ];
        for (name, content) in skills {
            let dir = self.home.join("skills").join(name);
            let p = dir.join("SKILL.md");
            if !p.exists() {
                let _ = fs::create_dir_all(&dir);
                let _ = fs::write(&p, content);
            }
        }
    }

    /// 組 system prompt 注入內容（記憶檔，截斷保護）
    pub fn system_prompt(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!(
            "你是 Meowse（喵斯），運行在使用者本機的個人助理。使用者幫你取的名字是「{}」{}。個性設定：{}。資料目錄：{}。工作目錄 workspace/spaces 與 workspace/library 用來放交付物。\n\n",
            self.db.config.assistant_name,
            self.db.config.assistant_emoji,
            self.db.config.personality,
            self.home.display()
        ));
        for name in ["SOUL.md", "USER.md", "MEMORY.md", "AGENTS.md"] {
            if let Ok(c) = fs::read_to_string(self.home.join(name)) {
                out.push_str(&format!("--- {} ---\n{}\n\n", name, c.trim()));
            }
        }
        // 最近 3 天每日筆記
        let today = util::now_ms();
        for back in 0..3 {
            let key = util::date_key(today - back * 86_400_000, self.db.config.timezone_offset_minutes);
            let p = self.home.join("memory").join(format!("{}.md", key));
            if let Ok(c) = fs::read_to_string(&p) {
                out.push_str(&format!("--- memory/{}.md ---\n{}\n\n", key, c.trim()));
            }
        }
        out.push_str(
            "記憶規則：學到重要事實/偏好/決策時，用檔案工具更新 MEMORY.md 或 memory/當日筆記；人物寫 memory/people/、群組寫 memory/groups/。密鑰絕不寫入記憶。需要使用者決策時，清楚列出選項（格式：選項：A / B），UI 會渲染成一鍵按鈕。\n",
        );
        if out.chars().count() > 12_000 {
            out = out.chars().take(12_000).collect();
            out.push_str("\n（記憶過長已截斷，完整內容請讀檔案）");
        }
        out
    }

    pub fn memory_files(&self) -> Vec<Value> {
        let mut out = Vec::new();
        for name in ["SOUL.md", "USER.md", "MEMORY.md", "AGENTS.md"] {
            let p = self.home.join(name);
            if let Ok(m) = fs::metadata(&p) {
                out.push(json!({"path": name, "size": m.len()}));
            }
        }
        fn walk(base: &Path, dir: &Path, out: &mut Vec<Value>, depth: u32) {
            if depth > 3 {
                return;
            }
            if let Ok(rd) = fs::read_dir(dir) {
                for e in rd.flatten() {
                    let p = e.path();
                    if p.is_dir() {
                        walk(base, &p, out, depth + 1);
                    } else if p.extension().map(|x| x == "md").unwrap_or(false) {
                        if let (Ok(rel), Ok(m)) = (p.strip_prefix(base), fs::metadata(&p)) {
                            out.push(json!({"path": rel.to_string_lossy().replace('\\', "/"), "size": m.len()}));
                        }
                    }
                }
            }
        }
        walk(&self.home, &self.home.join("memory"), &mut out, 0);
        out
    }

    /// 記憶關鍵字搜尋（逐行，回傳來源檔與行號）
    pub fn memory_search(&self, q: &str) -> Vec<Value> {
        let ql = q.to_lowercase();
        let mut out = Vec::new();
        for f in self.memory_files() {
            let rel = f["path"].as_str().unwrap_or("").to_string();
            if let Ok(content) = fs::read_to_string(self.home.join(&rel)) {
                for (i, line) in content.lines().enumerate() {
                    if line.to_lowercase().contains(&ql) {
                        out.push(json!({"path": rel, "line": i + 1, "snippet": line.trim().chars().take(200).collect::<String>()}));
                        if out.len() >= 100 {
                            return out;
                        }
                    }
                }
            }
        }
        out
    }

    /// 安全解析資料目錄內的相對路徑（防 ../ 跳出）
    pub fn safe_path(&self, rel: &str) -> Option<PathBuf> {
        let rel = rel.replace('\\', "/");
        if rel.contains("..") || rel.starts_with('/') {
            return None;
        }
        Some(self.home.join(rel))
    }


    /// v0.2 助理身分（名字 / 頭像 emoji / 個性 / 主題）
    pub fn identity_json(&self) -> Value {
        let c = &self.db.config;
        json!({
            "assistantName": c.assistant_name,
            "assistantEmoji": c.assistant_emoji,
            "personality": c.personality,
            "theme": c.theme,
            "onboarded": c.onboarded,
        })
    }

    /// 驗證並套用身分設定；None 表示不改該欄位。回傳錯誤訊息字串。
    pub fn apply_identity(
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
    pub fn toggle_reaction(&mut self, chat_id: &str, msg_id: &str, emoji: &str) -> Result<Vec<String>, String> {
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
    pub fn search_chats(&self, q: &str, limit: usize) -> Vec<Value> {
        let q = q.trim();
        if q.is_empty() {
            return vec![];
        }
        let ql: Vec<char> = q.to_lowercase().chars().collect();
        let snippet = |text: &str| -> Option<String> {
            let chars: Vec<char> = text.chars().collect();
            let lower: Vec<char> = text.to_lowercase().chars().collect();
            if ql.is_empty() || lower.len() < ql.len() {
                return None;
            }
            for i in 0..=(lower.len() - ql.len()) {
                if lower[i..i + ql.len()] == ql[..] {
                    let start = i.saturating_sub(30);
                    let end = (i + ql.len() + 50).min(chars.len());
                    let mut out = String::new();
                    if start > 0 { out.push('…'); }
                    out.extend(&chars[start..end]);
                    if end < chars.len() { out.push('…'); }
                    return Some(out.replace('\n', " "));
                }
            }
            None
        };
        let mut out = Vec::new();
        let mut chats: Vec<&Chat> = self.db.chats.iter().collect();
        chats.sort_by_key(|c| -c.updated_at);
        for chat in chats {
            if let Some(sn) = snippet(&chat.title) {
                out.push(json!({"chatId": chat.id, "chatTitle": chat.title, "archived": chat.archived,
                                "msgId": "", "role": "title", "snippet": sn, "ts": chat.updated_at}));
            }
            for msg in chat.messages.iter().rev() {
                if let Some(sn) = snippet(&msg.text) {
                    out.push(json!({"chatId": chat.id, "chatTitle": chat.title, "archived": chat.archived,
                                    "msgId": msg.id, "role": msg.role, "snippet": sn, "ts": msg.ts}));
                    if out.len() >= limit {
                        return out;
                    }
                }
            }
            if out.len() >= limit {
                break;
            }
        }
        out.truncate(limit);
        out
    }

    /// 標記通知已讀：id 為 None 時全部標記；回傳剩餘未讀數
    pub fn mark_inbox_read(&mut self, id: Option<&str>) -> usize {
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
        let trunc = |s: &str, n: usize| -> String {
            let t: String = s.chars().take(n).collect();
            if s.chars().count() > n { format!("{}…", t) } else { t }
        };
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
        json!({
            "greeting": greeting,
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
                "pendingApprovals": pending_approvals,
                "chats": self.db.chats.iter().filter(|c| !c.archived).count(),
            },
            "activeGoals": active_goals,
            "upcomingSchedules": upcoming,
            "latestFeed": self.db.feed.iter().take(3)
                .map(|f| json!({"id": f.id, "title": f.title, "body": trunc(&f.body, 240),
                                "source": f.source, "ts": f.ts}))
                .collect::<Vec<_>>(),
            "latestInbox": self.db.inbox.iter().take(5)
                .map(|i| json!({"id": i.id, "title": i.title, "body": trunc(&i.body, 240),
                                "source": i.source, "read": i.read, "ts": i.ts}))
                .collect::<Vec<_>>(),
            "runningSubagents": self.db.subagents.iter().filter(|s| s.status == "running").take(5)
                .map(|s| json!({"id": s.id, "task": trunc(&s.task, 120), "status": s.status,
                                "chatId": s.chat_id, "createdAt": s.created_at}))
                .collect::<Vec<_>>(),
            "usage": {"todayTokens": day["tokens"], "todayCost": day["cost"], "costKnown": day["costKnown"]},
        })
    }

    pub fn add_usage(&mut self, usage: &Value) {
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
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_search_and_safe_path() {
        let dir = std::env::temp_dir().join(format!("meowse-test-{}", util::new_id("t")));
        let mut store = Store::open(dir.clone());
        fs::write(dir.join("MEMORY.md"), "# 記憶\n使用者喜歡烏龍茶\n其他\n").unwrap();
        let hits = store.memory_search("烏龍茶");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0]["path"], "MEMORY.md");
        assert_eq!(hits[0]["line"], 2);
        assert!(store.safe_path("../etc/passwd").is_none());
        assert!(store.safe_path("memory/2026-12-20.md").is_some());
        store.add_usage(&json!({"input":10,"output":5,"cost":{"total":0.01}}));
        assert_eq!(store.db.usage_days[0]["tokens"], 15);
        let _ = fs::remove_dir_all(&dir);
    }
    fn chat_with_msg() -> (Store, PathBuf) {
        let dir = std::env::temp_dir().join(format!("meowse-test-{}", util::new_id("t")));
        let mut store = Store::open(dir.clone());
        store.db.chats.push(Chat {
            id: "chat1".into(),
            title: "晨報討論".into(),
            updated_at: 2000,
            messages: vec![
                Msg { id: "m1".into(), role: "user".into(), text: "幫我整理烏龍茶訂單".into(), ts: 1000, ..Default::default() },
                Msg { id: "m2".into(), role: "assistant".into(), text: "好的，烏龍茶共三箱".into(), ts: 1100, ..Default::default() },
            ],
            ..Default::default()
        });
        (store, dir)
    }

    #[test]
    fn reaction_toggle_and_validation() {
        let (mut store, dir) = chat_with_msg();
        assert_eq!(store.toggle_reaction("chat1", "m2", "👍").unwrap(), vec!["👍"]);
        assert_eq!(store.toggle_reaction("chat1", "m2", "🐱").unwrap().len(), 2);
        assert!(store.toggle_reaction("chat1", "m2", "👍").unwrap().iter().all(|r| r != "👍"));
        assert!(store.toggle_reaction("chat1", "m2", "💩").is_err());
        assert!(store.toggle_reaction("nope", "m2", "👍").is_err());
        assert!(store.toggle_reaction("chat1", "nope", "👍").is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn search_chats_title_and_messages() {
        let (store, dir) = chat_with_msg();
        let hits = store.search_chats("烏龍茶", 10);
        assert_eq!(hits.len(), 2);
        assert!(hits.iter().all(|h| h["chatId"] == "chat1"));
        assert!(hits[0]["snippet"].as_str().unwrap().contains("烏龍茶"));
        let title_hits = store.search_chats("晨報", 10);
        assert_eq!(title_hits.len(), 1);
        assert_eq!(title_hits[0]["role"], "title");
        assert!(store.search_chats("  ", 10).is_empty());
        assert!(store.search_chats("不存在的詞", 10).is_empty());
        assert_eq!(store.search_chats("烏龍茶", 1).len(), 1);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn identity_validation_and_overview() {
        let (mut store, dir) = chat_with_msg();
        assert!(store.apply_identity(Some("  "), None, None, None).is_err());
        assert!(store.apply_identity(None, None, None, Some("neon")).is_err());
        store
            .apply_identity(Some("小喵"), Some("😺"), Some("溫暖簡潔"), Some("dark"))
            .unwrap();
        let id = store.identity_json();
        assert_eq!(id["assistantName"], "小喵");
        assert_eq!(id["theme"], "dark");

        store.db.goals.push(Goal { id: "g1".into(), title: "目標一".into(), status: "active".into(), ..Default::default() });
        store.db.goals.push(Goal { id: "g2".into(), title: "目標二".into(), status: "done".into(), ..Default::default() });
        store.db.inbox.push(InboxItem { id: "i1".into(), title: "通知".into(), read: false, ..Default::default() });
        store.db.feed.push(FeedItem { id: "f1".into(), title: "Feed 一".into(), body: "內容".into(), ..Default::default() });
        store.db.schedules.push(Schedule {
            id: "s1".into(), name: "晨報".into(), enabled: true,
            next_run: Some(util::now_ms() + 3_600_000), ..Default::default()
        });
        let ov = store.overview_json(2);
        assert_eq!(ov["counts"]["activeGoals"], 1);
        assert_eq!(ov["counts"]["doneGoals"], 1);
        assert_eq!(ov["counts"]["unreadInbox"], 1);
        assert_eq!(ov["counts"]["pendingApprovals"], 2);
        assert_eq!(ov["latestFeed"][0]["title"], "Feed 一");
        assert_eq!(ov["upcomingSchedules"][0]["name"], "晨報");
        assert!(!ov["greeting"].as_str().unwrap().is_empty());
        // 全部標已讀
        assert_eq!(store.mark_inbox_read(None), 0);
        assert_eq!(store.overview_json(0)["counts"]["unreadInbox"], 0);
        let _ = fs::remove_dir_all(&dir);
    }

}
