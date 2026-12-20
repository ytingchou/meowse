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
    /// v0.5 Muse 1:1：Feed brief、主題色、語言、主動設定、入門內容種子
    pub feed_prompt: String,
    pub accent: String,
    pub language: String,
    pub proactive_enabled: bool,
    pub proactive_frequency: String, // daily | twice-daily | weekly | off
    pub proactive_topics: String,
    pub quiet_hours: String, // 如 22:00-08:00
    pub notifications: bool,
    pub seeded_intro: bool,
    /// v0.6：主動排程 seed flag（刪掉/關掉不復活）
    pub seeded_proactive: bool,
    pub tab_order: Vec<String>,
    /// v0.7 Settings>Browser 四權限（allow|ask|deny；credential 僅 ask|deny，永不自動填）
    pub browser_visit: String,
    pub browser_download: String,
    pub browser_upload: String,
    pub browser_credential_fill: String,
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
            theme: "light".into(),
            feed_prompt: String::new(),
            accent: "#2563eb".into(),
            language: "zh-TW".into(),
            proactive_enabled: true,
            proactive_frequency: "medium".into(),
            proactive_topics: String::new(),
            quiet_hours: "22:00-08:00".into(),
            notifications: true,
            seeded_intro: false,
            seeded_proactive: false,
            browser_visit: "ask".into(),
            browser_download: "ask".into(),
            browser_upload: "ask".into(),
            browser_credential_fill: "deny".into(),
            tab_order: vec!["chat".into(),"feed".into(),"ideas".into(),"goals".into(),"library".into()],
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
    /// v0.6：結構化卡片（如排程卡 {type:"schedule",id,name,nextRun,kind,expr}）
    pub card: Option<Value>,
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
    pub parent_id: String,
    pub sort_order: i64,
    pub muted: bool,
}

/// v0.7 tracking：獨立於目標的期限追蹤（到期/逾期/完成偵測）
#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Tracking {
    pub id: String,
    pub title: String,
    pub detail: String,
    pub status: String, // active | done（overdue 為依 due_at 計算的呈現狀態）
    pub due_at: Option<i64>,
    pub created_at: i64,
    pub completed_at: Option<i64>,
    pub chat_id: String,
    pub goal_id: String,
    pub logs: Vec<Value>, // {ts,text}
}
impl Tracking {
    pub fn effective_status(&self, now_ms: i64) -> String {
        if self.status == "done" { "done".into() }
        else if self.due_at.map(|d| d < now_ms).unwrap_or(false) { "overdue".into() }
        else { "active".into() }
    }
    pub fn to_json(&self, now_ms: i64) -> Value {
        let mut v = serde_json::to_value(self).unwrap_or(json!({}));
        v["effectiveStatus"] = json!(self.effective_status(now_ms));
        v["overdue"] = json!(self.effective_status(now_ms) == "overdue");
        v
    }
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
    pub chat_id: String,
    pub goal_id: String,
    pub run_history: Vec<Value>, // {ts,status,summary,attempt}
    pub hook_state: String,
    /// v0.6：patrol|feed|ideas|memory-extract|goal-checkin|user（舊資料空字串以名稱推斷）
    pub category: String,
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct FeedItem {
    pub id: String,
    pub title: String,
    pub body: String,
    pub source: String,
    pub ts: i64,
    pub loved: bool,
    pub category: String,
    pub kicker: String,
    pub why: String,
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Idea {
    pub id: String,
    pub title: String,
    pub body: String,
    pub status: String, // open | done | skipped
    pub ts: i64,
    pub expires_at: i64,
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
    pub status: String, // running | done | failed | stopped
    pub result: String,
    pub context: String,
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
    pub tracking: Vec<Tracking>,
    pub schedules: Vec<Schedule>,
    pub feed: Vec<FeedItem>,
    pub ideas: Vec<Idea>,
    pub inbox: Vec<InboxItem>,
    pub subagents: Vec<Subagent>,
    pub usage_days: Vec<Value>, // {date,tokens,cost,costKnown}
    pub routes: Vec<Value>,     // {ts,chatId,mode,model,reason}
    pub connectors: Vec<Value>,
    pub pinned_files: Vec<String>,
    pub trash: Vec<Value>, // {path,trashPath,deletedAt,name}
    pub permissions: Value, // {connectors:{},websites:{},spaces:{},schedules:{}}
    pub taste: Vec<Value>, // {ts,kind,title}
    pub activity: Vec<Value>, // {ts,kind,text}
    /// v0.6 主動層狀態：巡邏快照/每日計數/安靜回顧
    pub patrol_snapshot: String,
    pub patrol_day: String,
    pub patrol_count: i64,
    pub quiet_review_day: String,
    pub quiet_review_count: i64,
    pub last_quiet_review_at: i64,
    /// v0.7 主動頻率上限涵蓋 feed/ideas/extract：每日逐分類計數
    pub proactive_day: String,
    pub proactive_counts: std::collections::BTreeMap<String, i64>,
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
        // v0.6 頻率值遷移：daily/twice-daily/weekly -> high/medium/low
        db.config.proactive_frequency = match db.config.proactive_frequency.as_str() {
            "daily" => "high".into(),
            "twice-daily" => "medium".into(),
            "weekly" => "low".into(),
            other => other.to_string(),
        };
        let mut store = Store { home, db };
        store.init_files();
        store.seed_intro();
        store.seed_proactive();
        store.save();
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
        let templates: [(&str, &str); 5] = [
            ("SOUL.md", "# SOUL.md — Meowse 的個性\n\n你是 Meowse（喵斯），使用者的個人助理。\n- 繁體中文、直接實用、先給結論。\n- 結果優先：過程摺疊成一行進度，只有真正擋住的決策才問使用者。\n- 誠實：沒驗證就說沒驗證，不假裝成功、不捏造資料。\n"),
            ("USER.md", "# USER.md — 使用者\n\n- 名字：\n- 時區：Asia/Taipei\n- 偏好：\n"),
            ("MEMORY.md", "# MEMORY.md — 長期記憶\n\n（重要事實、決策、偏好寫在這裡；每日細節寫 memory/YYYY-MM-DD.md）\n"),
            ("IDENTITY.md", "# IDENTITY.md — 身分\n\n- 名字：喵斯（Meowse）\n- 頭像：🐱\n- 個性：直接實用、先給結論、繁體中文\n"),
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

    /// people/groups INDEX 自動生成（掃目錄；內容有變才寫檔，避免 mtime 抖動）
    pub fn people_groups_index(&self, sub: &str) -> String {
        let dir = self.home.join("memory").join(sub);
        let mut entries: Vec<(String, String)> = Vec::new();
        if let Ok(rd) = fs::read_dir(&dir) {
            for e in rd.flatten() {
                let path = e.path();
                let name = path.file_name().unwrap_or_default().to_string_lossy().to_string();
                if !name.ends_with(".md") || name == "INDEX.md" { continue; }
                let content = fs::read_to_string(&path).unwrap_or_default();
                let summary = content.lines().map(|l| l.trim().trim_start_matches('#').trim())
                    .find(|l| !l.is_empty()).unwrap_or("").chars().take(120).collect::<String>();
                entries.push((name, summary));
            }
        }
        entries.sort();
        let title = if sub == "people" { "人物索引" } else { "群組索引" };
        let mut out = format!("# {}（自動生成，勿手改）\n", title);
        if entries.is_empty() { out.push_str("（尚無）\n"); }
        for (name, summary) in &entries {
            out.push_str(&format!("- memory/{}/{}：{}\n", sub, name, summary));
        }
        let index_path = dir.join("INDEX.md");
        if fs::read_to_string(&index_path).ok().as_deref() != Some(out.as_str()) {
            let _ = fs::create_dir_all(&dir);
            let _ = util::atomic_write(&index_path, out.as_bytes());
        }
        out
    }

    /// 記憶檔簽名（路徑+mtime+size）：session 刷新偵測用
    pub fn memory_signature(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        for f in self.memory_files() {
            let rel = f["path"].as_str().unwrap_or("");
            if rel.ends_with("INDEX.md") { continue; }
            let mtime = fs::metadata(self.home.join(rel)).ok()
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as i64).unwrap_or(0);
            parts.push(format!("{}:{}:{}", rel, mtime, f["size"].as_i64().unwrap_or(0)));
        }
        parts.join("|")
    }

    /// 組 system prompt：規則段最前不截斷；各檔配額、超額保尾段（新事實優先）並標示
    pub fn system_prompt(&self) -> String {
        fn quota_section(name: &str, content: &str, quota: usize) -> String {
            let c = content.trim();
            let n = c.chars().count();
            if n <= quota {
                format!("--- {} ---\n{}\n\n", name, c)
            } else {
                let tail: String = c.chars().skip(n - quota).collect();
                format!("--- {}（過長已截斷：保留最後 {} 字元，新事實優先；完整內容請用 memory_search 或讀檔）---\n…{}\n\n", name, quota, tail)
            }
        }
        let mut out = String::new();
        // 規則段最前、永不截斷
        out.push_str(&format!(
            "你是 Meowse（喵斯），運行在使用者本機的個人助理。使用者幫你取的名字是「{}」{}。個性設定：{}。資料目錄：{}。工作目錄 workspace/spaces 與 workspace/library 用來放交付物。\n",
            self.db.config.assistant_name, self.db.config.assistant_emoji,
            self.db.config.personality, self.home.display()
        ));
        out.push_str("記憶與工具規則（最優先）：\n\
            - 學到重要事實/偏好/決策時，用 memory_save 存（會去重）；人物/群組細節寫 memory/people/、memory/groups/ 檔案。密鑰、密碼、token 絕不寫入記憶。\n\
            - 回答涉及過去事實而注入內容沒有時，先用 memory_search 查（真 TF-IDF，回片段+來源檔+行號），查不到就誠實說不知道，不要捏造。\n\
            - 使用者說「記得/提醒我/每天/每週/定時」時，用 schedule_create 真建立排程（不要只口頭答應）；改排程用 schedule_list 找到 id 再 schedule_update；刪排程用 schedule_delete（會跳確認卡）。\n\
            - 使用者要你忘記某事時用 memory_forget（會跳確認卡列範圍，使用者確認才刪），不要自己刪檔假裝忘記。\n\
            - 長期想達成的事用 goal_create 建目標（進度用 goal_log、完成用 goal_complete、先 goal_list 查 id，不要捏造）；有明確期限/到期要盯的事用 tracking_create（到期未完成會標逾期，完成用 tracking_complete）。目標是方向、tracking 是期限，兩者不要混用。\n\
            - 可獨立平行查證/整理的子任務用 subagent_spawn 派背景子代理（附 context 摘要），不要等它、不要假裝已完成；結果會 handoff 回主對話/Inbox，使用者可真 Stop。\n\
            - 使用者說「少寫/多寫某主題」是改 Feed 口味：用 feed_prompt_get 先讀、feed_prompt_set 更新 brief（保留原 brief 其他部分），不要只口頭答應；指定寫一則用 feed_unit_create。想法卡用 ideas_list 查、ideas_act 執行/略過/完成。\n\
            - 記憶檔在對話中途被更新時，下一則訊息會重啟 session 重新注入（你會看到最新記憶；不要引用舊版）。\n\
            - 需要使用者決策時，清楚列出選項（格式：選項：A / B），UI 會渲染成一鍵按鈕。\n\n");
        for (name, quota) in [("IDENTITY.md", 800usize), ("SOUL.md", 1500), ("USER.md", 1500),
                              ("AGENTS.md", 1500), ("MEMORY.md", 4000)] {
            if let Ok(c) = fs::read_to_string(self.home.join(name)) {
                out.push_str(&quota_section(name, &c, quota));
            }
        }
        // 最近 3 天每日筆記（各配額、保尾）
        let today = util::now_ms();
        for back in 0..3 {
            let key = util::date_key(today - back * 86_400_000, self.db.config.timezone_offset_minutes);
            let p = self.home.join("memory").join(format!("{}.md", key));
            if let Ok(c) = fs::read_to_string(&p) {
                out.push_str(&quota_section(&format!("memory/{}.md", key), &c, 1200));
            }
        }
        out.push_str(&quota_section("memory/people/INDEX.md（自動生成）", &self.people_groups_index("people"), 1000));
        out.push_str(&quota_section("memory/groups/INDEX.md（自動生成）", &self.people_groups_index("groups"), 600));
        out
    }

    pub fn log_activity(&mut self, kind: &str, text: &str) {
        self.db.activity.insert(0, json!({"ts":util::now_ms(),"kind":kind,"text":text}));
        self.db.activity.truncate(300);
    }
    /// v0.7 taste 訊號統一入口（love/unlove/delete/discuss/idea-skip…），上限 100
    pub fn record_taste(&mut self, kind: &str, title: &str) {
        self.db.taste.insert(0, json!({"ts":util::now_ms(),"kind":kind,"title":title}));
        self.db.taste.truncate(100);
    }
    /// v0.5：首次啟動種 Getting started 入門帖 + starter ideas（刪了不復活）
    pub fn seed_intro(&mut self) {
        if self.db.config.seeded_intro { return; }
        self.db.config.seeded_intro = true;
        let now = util::now_ms();
        if self.db.feed.is_empty() {
            for (i,(t,b)) in [
                ("歡迎來到 Meowse","這是你的 Feed：喵斯依你的 brief 在背景寫的短帖。點上方 Edit 寫下你想看什麼，再按 Generate 立即產生一則。"),
                ("五個分頁","Chat 聊天、Feed 短帖、Ideas 建議卡、Goals 目標、Library 成果與檔案。點聊天上方頭像看 Activity／Approvals／Identity。"),
                ("記憶與排程","重要事實寫進 MEMORY.md（Identity 分頁可編輯）；排程在 Activity 的 Upcoming 管理，結果會回到對話或 Feed。"),
            ].iter().enumerate() {
                self.db.feed.push(FeedItem{ id:util::new_id("feed"), title:t.to_string(), body:b.to_string(),
                    source:"intro".into(), ts:now-(i as i64)*1000, loved:false,
                    category:"Getting started".into(), kicker:"Getting started".into(), why:"新用戶入門帖".into() });
            }
        }
        if self.db.ideas.is_empty() {
            for (t,b) in [("做一份晨報","整理今天行程、目標與待辦，給我一份晨報。"),
                          ("整理桌面檔案","幫我盤點 workspace 檔案並提出分類建議，先預覽不動檔。"),
                          ("建立第一個目標","陪我定一個本週目標，拆成可追蹤的進度。")] {
                self.db.ideas.push(Idea{ id:util::new_id("idea"), title:t.into(), body:b.into(),
                    status:"open".into(), ts:now, expires_at:now+14*86_400_000 });
            }
        }
    }
    /// 刪除自己訊息（Muse：只能刪自己的、不能編輯）
    pub fn delete_own_message(&mut self, chat_id:&str, msg_id:&str)->Result<(),String>{
        let chat=self.db.chats.iter_mut().find(|c|c.id==chat_id).ok_or("找不到對話")?;
        let pos=chat.messages.iter().position(|m|m.id==msg_id).ok_or("找不到訊息")?;
        if chat.messages[pos].role!="user" { return Err("只能刪除自己的訊息".into()); }
        chat.messages.remove(pos); Ok(())
    }
    /// Reset：清資料保留設定與身分（Data Controls）
    pub fn reset_data(&mut self){
        self.db.chats.clear(); self.db.goals.clear(); self.db.tracking.clear(); self.db.schedules.clear();
        self.db.feed.clear(); self.db.ideas.clear(); self.db.inbox.clear();
        self.db.subagents.clear(); self.db.usage_days.clear(); self.db.routes.clear();
        self.db.taste.clear(); self.db.activity.clear(); self.db.trash.clear();
        self.db.config.seeded_intro=false;
        self.db.config.seeded_proactive=false;
        self.db.patrol_snapshot.clear(); self.db.patrol_count=0; self.db.quiet_review_count=0; self.db.last_quiet_review_at=0;
        self.log_activity("reset","已 Reset 資料（保留設定）");
    }
    /// forget 掃描範圍（與 UI 文案一致）：記憶檔、對話標題/訊息/草稿/steps、Feed、Goals（標題/描述/logs）、
    /// Ideas、Inbox、排程（名稱/prompt）、子代理、Activity、taste、trash 紀錄、workspace/spaces|library|uploads 與 skills 的文字檔。
    /// 不含：已匯出備份、Pi session 檔、回收桶實體檔、二進位檔——回報時列為殘留風險。
    pub fn forget_scan(&self, q: &str) -> Vec<Value> {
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
            if let Ok(c) = fs::read_to_string(self.home.join(&rel)) { out.push((rel, c)); }
        }
        fn walk(base: &Path, dir: &Path, out: &mut Vec<(String, String)>, depth: u32) {
            if depth > 4 { return; }
            if let Ok(rd) = fs::read_dir(dir) {
                for e in rd.flatten() {
                    let p = e.path();
                    if p.is_dir() {
                        let n = p.file_name().unwrap_or_default().to_string_lossy().to_string();
                        if n == ".trash" || n == ".versions" || n == ".state" { continue; }
                        walk(base, &p, out, depth + 1);
                    } else {
                        let ext = p.extension().and_then(|x| x.to_str()).unwrap_or("").to_lowercase();
                        if ["md","txt","json","html","htm","csv","log"].contains(&ext.as_str())
                            && fs::metadata(&p).map(|m| m.len() < 2_000_000).unwrap_or(false) {
                            if let (Ok(rel), Ok(c)) = (p.strip_prefix(base), fs::read_to_string(&p)) {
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
    pub fn forget_delete(&mut self, q: &str) -> usize {
        self.forget_delete_report(q)["removed"].as_u64().unwrap_or(0) as usize
    }
    /// 真刪除 + 擴大範圍重掃驗證；回報真實數字與殘留清單
    pub fn forget_delete_report(&mut self, q: &str) -> Value {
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
        // INDEX 重生（源頭已刪，索引不再含關鍵字）
        let _ = self.people_groups_index("people");
        let _ = self.people_groups_index("groups");
        let residual = self.forget_scan(q);
        json!({"removed": removed, "remaining": residual.len(), "residual": residual,
               "note": "已匯出備份、Pi session 檔、回收桶實體檔與二進位檔不在掃描範圍，無法保證全清；同義表述（未含關鍵字）也掃不到。"})
    }
    pub fn memory_files(&self) -> Vec<Value> {
        let mut out = Vec::new();
        for name in ["MEMORY.md", "SOUL.md", "IDENTITY.md", "USER.md", "AGENTS.md"] {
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

    /// 真 TF-IDF 記憶搜尋：中文 bigram + 英數詞分詞、多詞查詢、IDF 排序。
    /// 文件單位=行；score = Σ (1+ln tf)·idf × 命中詞比例加權 + 整串片語加分。
    pub fn memory_search(&self, q: &str) -> Vec<Value> {
        self.memory_search_limit(q, 100).0
    }
    pub fn memory_search_limit(&self, q: &str, limit: usize) -> (Vec<Value>, bool, usize) {
        let terms = tokenize(q);
        if terms.is_empty() { return (vec![], false, 0); }
        // 收集文件（行）
        let mut docs: Vec<(String, usize, String, Vec<String>)> = Vec::new();
        for f in self.memory_files() {
            let rel = f["path"].as_str().unwrap_or("").to_string();
            if rel.ends_with("INDEX.md") { continue; }
            if let Ok(content) = fs::read_to_string(self.home.join(&rel)) {
                for (i, line) in content.lines().enumerate() {
                    if line.trim().is_empty() { continue; }
                    docs.push((rel.clone(), i + 1, line.trim().to_string(), tokenize_tf(line)));
                }
            }
        }
        let n = docs.len().max(1) as f64;
        let mut df: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
        for t in &terms {
            let c = docs.iter().filter(|d| d.3.iter().any(|x| x == t)).count();
            df.insert(t.as_str(), c);
        }
        let ql = q.trim().to_lowercase();
        let mut scored: Vec<Value> = Vec::new();
        for (rel, line_no, text, toks) in &docs {
            let mut score = 0.0f64;
            let mut matched = 0usize;
            for t in &terms {
                let tf = toks.iter().filter(|x| *x == t).count();
                if tf > 0 {
                    matched += 1;
                    let idf = ((n + 1.0) / (*df.get(t.as_str()).unwrap_or(&0) as f64 + 1.0)).ln() + 1.0;
                    score += (1.0 + (tf as f64).ln()) * idf;
                }
            }
            if matched == 0 { continue; }
            score *= 0.5 + 0.5 * (matched as f64 / terms.len() as f64);
            if ql.chars().count() >= 2 && text.to_lowercase().contains(&ql) { score += 2.0; }
            scored.push(json!({"path": rel, "line": line_no,
                "score": (score * 1000.0).round() / 1000.0, "method": "tfidf-bigram",
                "matchedTerms": matched, "totalTerms": terms.len(),
                "snippet": text.chars().take(200).collect::<String>()}));
        }
        scored.sort_by(|a, b| b["score"].as_f64().unwrap_or(0.0)
            .partial_cmp(&a["score"].as_f64().unwrap_or(0.0)).unwrap_or(std::cmp::Ordering::Equal));
        let total = scored.len();
        let truncated = total > limit;
        scored.truncate(limit);
        for v in scored.iter_mut() {
            v["truncated"] = json!(truncated);
            v["totalMatches"] = json!(total);
        }
        (scored, truncated, total)
    }

    /// memory_save：去重後寫 MEMORY.md 或當日筆記；已存在回報 exists
    pub fn memory_save(&self, text: &str, target: &str, source: &str) -> Value {
        let text = text.trim();
        if text.is_empty() { return json!({"ok":false,"error":"記憶內容不可為空"}); }
        let norm = |t: &str| t.trim().trim_start_matches(['-','*',' ']).to_lowercase();
        let rel = if target == "daily" {
            format!("memory/{}.md", util::date_key(util::now_ms(), self.db.config.timezone_offset_minutes))
        } else { "MEMORY.md".to_string() };
        let path = self.home.join(&rel);
        let prev = fs::read_to_string(&path).unwrap_or_default();
        if prev.lines().any(|l| norm(l) == norm(text) || norm(l).contains(&norm(text))) {
            return json!({"ok":true,"exists":true,"path":rel,"message":"這條記憶已存在，未重複寫入"});
        }
        let date = util::date_key(util::now_ms(), self.db.config.timezone_offset_minutes);
        let line = format!("- {}（{}，來源：{}）", text, date, if source.is_empty() { "對話" } else { source });
        let _ = util::atomic_write(&path, format!("{}\n{}\n", prev.trim_end(), line).as_bytes());
        json!({"ok":true,"exists":false,"path":rel,"message":"已存入記憶"})
    }

    /// 背景萃取寫入：事實逐條去重寫當日筆記 + 提升 MEMORY.md，附來源對話 id 與日期
    pub fn append_extracted_facts(&self, facts: &[String], source_chat_id: &str) -> (usize, usize) {
        let mut added = 0usize;
        let mut skipped = 0usize;
        for fact in facts {
            let f = fact.trim().trim_start_matches(['-','*',' ']).trim();
            if f.chars().count() < 4 { skipped += 1; continue; }
            let r1 = self.memory_save(f, "daily", &format!("萃取自對話 {}", source_chat_id));
            let r2 = self.memory_save(f, "memory", &format!("萃取自對話 {}", source_chat_id));
            if r1["exists"].as_bool() == Some(true) && r2["exists"].as_bool() == Some(true) {
                skipped += 1;
            } else { added += 1; }
        }
        (added, skipped)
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
                "activeTracking": self.db.tracking.iter().filter(|t| t.status != "done").count(),
                "overdueTracking": self.db.tracking.iter().filter(|t| t.effective_status(now) == "overdue").count(),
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
            "overdueTracking": self.db.tracking.iter()
                .filter(|t| t.effective_status(now) == "overdue").take(5)
                .map(|t| t.to_json(now)).collect::<Vec<_>>(),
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

/// 頻率 → 每日巡邏次數上限（v0.7：預設 medium=3 對齊 seed 早/午/晚三巡邏，
/// 不再讓晚間永遠被 cap 跳過；high=6 容許額外巡邏）
pub fn patrol_daily_cap(freq: &str) -> i64 {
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
pub fn proactive_daily_cap(freq: &str, cat: &str) -> i64 {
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
        return Err(format!("parent 目標「{}」不存在，拒絕設定（先用 goal_list 確認 id）", parent_id));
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
pub fn feed_why(brief: &str, topics: &str, taste: &[Value], source: &str) -> String {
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
pub fn schedule_category(s: &Schedule) -> String {
    if !s.category.is_empty() { return s.category.clone(); }
    let n = s.name.as_str();
    if n.starts_with("主動巡視") { "patrol".into() }
    else if n == "Feed 每日產生" { "feed".into() }
    else if n == "Ideas 每日策展" { "ideas".into() }
    else if n == "每日記憶萃取" { "memory-extract".into() }
    else if n.starts_with("目標 check-in") { "goal-checkin".into() }
    else { "user".into() }
}
pub fn is_proactive_category(cat: &str) -> bool {
    ["patrol", "feed", "ideas", "memory-extract", "quiet-review"].contains(&cat)
}

/// 內建範本：(key, 名稱, prompt, kind, expr, target, mode, category)
pub fn schedule_templates() -> Vec<(&'static str, &'static str, &'static str, &'static str, &'static str, &'static str, &'static str, &'static str)> {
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
    pub fn seed_proactive(&mut self) -> Vec<String> {
        if self.db.config.seeded_proactive { return vec![]; }
        self.db.config.seeded_proactive = true;
        let enabled = self.db.config.proactive_enabled
            && self.db.config.proactive_frequency != "off";
        let offset = self.db.config.timezone_offset_minutes;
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
                next_run: util::schedule_next(kind, expr, util::now_ms(), offset),
                created_at: util::now_ms(), category: cat.into(), ..Default::default()
            });
            created.push(title.into());
        }
        if !created.is_empty() {
            self.db.inbox.insert(0, InboxItem {
                id: util::new_id("inbox"),
                title: "主動功能已啟用（v0.6）".into(),
                body: format!("已{}主動排程：{}。巡邏只在有變化時通知；免打擾時段只進 Inbox 不跳通知。可在 Settings > General 一鍵關閉主動訊息，或在 Activity 逐個暫停排程。",
                    if enabled { "啟用" } else { "建立但依你的設定保持停用" }, created.join("、")),
                source: "proactive-seed".into(), read: false, ts: util::now_ms(),
            });
            self.log_activity("proactive", &format!("seed 主動排程：{}", created.join("、")));
        }
        created
    }

    /// 主動 gate：回 Err(原因) 表示本次跳過（不跑 agent）。manual=true 時使用者手動執行不受頻率上限，
    /// 但 proactive 全關與目標 mute 仍擋（設定必須真的生效；要跑先改設定）。
    pub fn proactive_gate(&mut self, sched: &Schedule, now_ms: i64, manual: bool) -> Result<(), String> {
        let cat = schedule_category(sched);
        if cat == "goal-checkin" || !sched.goal_id.is_empty() {
            if let Some(g) = self.db.goals.iter().find(|g| g.id == sched.goal_id) {
                if g.muted { return Err(format!("目標「{}」已靜音提醒，跳過 check-in", g.title)); }
            }
        }
        if is_proactive_category(&cat) {
            if !self.db.config.proactive_enabled || self.db.config.proactive_frequency == "off" {
                return Err("主動訊息已關閉（Settings > General），跳過主動排程".into());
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
    pub fn should_notify(&self, now_ms: i64) -> bool {
        self.db.config.notifications
            && !in_quiet_hours(&self.db.config.quiet_hours, now_ms, self.db.config.timezone_offset_minutes)
    }

    /// 巡邏狀態快照（目標進度/非巡邏排程結果/未讀/記憶檔）：排除巡邏自身避免自我觸發
    pub fn patrol_snapshot(&self) -> String {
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
            .filter(|i| !i.read && i.source != "patrol" && i.source != "proactive-seed")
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
    pub fn patrol_diff_summary(old: &str, new: &str) -> Vec<String> {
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
    pub fn quiet_review_due(&mut self, now_ms: i64) -> Result<(), String> {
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
    pub fn mark_quiet_review(&mut self, now_ms: i64) {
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
            out.push_str(&format!("\n\nFeed brief（使用者設定真值）：{}\n口味回饋（love/discuss 多寫類似、skip/delete 少寫）：{}",
                if brief.is_empty() { "依記憶與目標挑值得注意的事" } else { brief },
                if taste.is_empty() { "（尚無）".into() } else { taste }));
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
        store.db.inbox.clear(); store.db.inbox.push(InboxItem { id: "i1".into(), title: "通知".into(), read: false, ..Default::default() });
        store.db.feed.clear(); store.db.feed.push(FeedItem { id: "f1".into(), title: "Feed 一".into(), body: "內容".into(), ..Default::default() });
        store.db.schedules.clear(); store.db.schedules.push(Schedule {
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

    #[test]
    fn v05_seed_delete_reset_forget() {
        let (mut store, dir) = chat_with_msg();
        store.db.config.seeded_intro=false; store.db.feed.clear(); store.db.ideas.clear();
        store.seed_intro();
        assert_eq!(store.db.feed.len(),3);
        assert!(store.db.feed.iter().all(|f|f.category=="Getting started"));
        assert_eq!(store.db.ideas.len(),3);
        store.seed_intro(); assert_eq!(store.db.feed.len(),3); // 不重種
        // 刪自己訊息：chat_with_msg 有 user m1? 依 fixture 找 user 訊息
        let uid=store.db.chats[0].messages.iter().find(|m|m.role=="user").map(|m|m.id.clone());
        if let Some(uid)=uid{ assert!(store.delete_own_message("chat1",&uid).is_ok()); }
        let aid=store.db.chats[0].messages.iter().find(|m|m.role!="user").map(|m|m.id.clone());
        if let Some(aid)=aid{ assert!(store.delete_own_message("chat1",&aid).is_err()); }
        // forget
        std::fs::write(dir.join("MEMORY.md"),"喜歡烏龍茶\n其他事\n").unwrap();
        assert!(!store.forget_scan("烏龍茶").is_empty());
        assert!(store.forget_delete("烏龍茶")>=1);
        assert!(store.forget_scan("烏龍茶").iter().all(|v|v["where"]!="MEMORY.md"));
        store.reset_data();
        assert!(store.db.chats.is_empty() && store.db.feed.is_empty());
        let _ = fs::remove_dir_all(&dir);
    }
    fn temp_store(tag: &str) -> (Store, PathBuf) {
        let dir = std::env::temp_dir().join(format!("meowse-v06-{}-{}", tag, util::new_id("t")));
        let store = Store::open(dir.clone());
        (store, dir)
    }

    #[test]
    fn v06_tfidf_ranking_chinese_multiterm_and_cap() {
        let (store, dir) = temp_store("tfidf");
        // 相關文件：同時含烏龍茶+訂單且重複；不相關：只含常見詞
        let mut mem = String::from("# 記憶\n使用者喜歡喝茶\n今天天氣很好適合喝茶\n烏龍茶訂單已確認，烏龍茶訂單共三箱\n");
        for i in 0..150 { mem.push_str(&format!("烏龍茶紀錄第 {} 筆\n", i)); }
        fs::write(dir.join("MEMORY.md"), &mem).unwrap();
        let hits = store.memory_search("烏龍茶 訂單");
        assert!(!hits.is_empty());
        assert!(hits[0]["snippet"].as_str().unwrap().contains("訂單已確認"),
            "多詞相關文件應排第一，實際 {:?}", hits[0]);
        assert_eq!(hits[0]["method"], "tfidf-bigram");
        // cap：上限正確 + 截斷標示
        let (capped, truncated, total) = store.memory_search_limit("烏龍茶", 10);
        assert_eq!(capped.len(), 10);
        assert!(truncated && total > 100, "total={}", total);
        assert_eq!(capped[0]["truncated"], true);
        assert_eq!(capped[0]["totalMatches"], total);
        let hits100 = store.memory_search("烏龍茶");
        assert_eq!(hits100.len(), 100, "預設 cap 100 不可溢出（舊 bug 回 1095 筆）");
        // 英數詞 + 中文 bigram 分詞
        assert!(tokenize("Rust 排程工具").contains(&"rust".to_string()));
        assert!(tokenize("排程工具").contains(&"排程".to_string()));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn v06_forget_deletes_goals_and_expanded_scope() {
        let (mut store, dir) = temp_store("forget");
        let kw = "秘密專案X";
        fs::write(dir.join("MEMORY.md"), format!("喜歡烏龍茶\n{} 的細節\n", kw)).unwrap();
        fs::create_dir_all(dir.join("workspace/spaces")).unwrap();
        fs::write(dir.join("workspace/spaces/note.md"), format!("{} 草稿\n保留行\n", kw)).unwrap();
        store.db.chats.push(Chat { id: "c1".into(), title: format!("{} 討論", kw),
            messages: vec![Msg { id: "m1".into(), role: "user".into(),
                text: format!("聊聊{}", kw), ..Default::default() }],
            draft: format!("{} 草稿", kw), ..Default::default() });
        store.db.goals.push(Goal { id: "g1".into(), title: format!("完成{}", kw),
            detail: "細節".into(), status: "active".into(), ..Default::default() });
        store.db.goals.push(Goal { id: "g2".into(), title: "保留目標".into(),
            logs: vec![json!({"ts":1,"text":format!("提到{}",kw)}), json!({"ts":2,"text":"正常日誌"})],
            status: "active".into(), ..Default::default() });
        store.db.ideas.push(Idea { id: "i1".into(), title: kw.into(), ..Default::default() });
        store.db.inbox.push(InboxItem { id: "n1".into(), title: kw.into(), ..Default::default() });
        store.db.schedules.push(Schedule { id: "s1".into(), name: "提醒".into(),
            prompt: format!("提醒{}", kw), enabled: true, ..Default::default() });
        let scan = store.forget_scan(kw);
        assert!(scan.iter().any(|m| m["where"] == "Goals" && m["action"] == "刪除整個目標"), "scan: {:?}", scan);
        assert!(scan.iter().any(|m| m["where"].as_str().unwrap_or("").starts_with("排程")));
        assert!(scan.iter().any(|m| m["where"].as_str().unwrap_or("").contains("workspace/spaces")));
        let report = store.forget_delete_report(kw);
        assert!(report["removed"].as_u64().unwrap() >= 8, "report: {}", report);
        assert_eq!(report["remaining"], 0, "擴大範圍重掃應為 0，殘留 {:?}", report["residual"]);
        assert!(store.db.goals.iter().all(|g| g.id != "g1"), "Goals 副本真刪");
        assert_eq!(store.db.goals[0].logs.len(), 1, "只刪命中 log");
        let sc = store.db.schedules.iter().find(|x| x.id == "s1").unwrap();
        assert!(!sc.enabled && !sc.prompt.contains(kw));
        assert_eq!(store.db.chats[0].title, "（已忘記）");
        assert!(store.db.ideas.iter().all(|i| !i.title.contains(kw)) && store.db.inbox.iter().all(|i| !i.title.contains(kw)));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn v06_proactive_gate_quiet_mute_off_cap_and_seed() {
        let (mut store, dir) = temp_store("gate");
        // seed：巡邏早/午/晚 + feed + ideas + extract 預設啟用，flag 防復活
        let cats: Vec<String> = store.db.schedules.iter().map(schedule_category).collect();
        for c in ["patrol", "feed", "ideas", "memory-extract"] {
            assert!(cats.iter().any(|x| x == c), "缺 seed 分類 {}", c);
        }
        assert_eq!(cats.iter().filter(|c| *c == "patrol").count(), 3);
        assert!(store.db.schedules.iter().filter(|s| is_proactive_category(&schedule_category(s))).all(|s| s.enabled));
        assert!(store.db.inbox.iter().any(|i| i.source == "proactive-seed"), "首次 seed 要 Inbox 告知");
        store.db.schedules.retain(|s| schedule_category(s) != "patrol");
        assert!(store.seed_proactive().is_empty(), "刪掉不復活");
        // 免打擾：22:00-08:00，本地 23:30 不通知、10:00 通知
        store.db.config.quiet_hours = "22:00-08:00".into();
        store.db.config.notifications = true;
        let offset = store.db.config.timezone_offset_minutes;
        let night = util::ms_from_civil(2026, 12, 20, 23, 30, offset);
        let day = util::ms_from_civil(2026, 12, 20, 10, 0, offset);
        assert!(in_quiet_hours("22:00-08:00", night, offset));
        assert!(!in_quiet_hours("22:00-08:00", day, offset));
        assert!(!store.should_notify(night), "免打擾不發瀏覽器通知");
        assert!(store.should_notify(day));
        // mute 目標跳過 check-in
        store.db.goals.push(Goal { id: "gm".into(), title: "靜音目標".into(),
            status: "active".into(), muted: true, ..Default::default() });
        let checkin = Schedule { id: "sc".into(), name: "目標 check-in：靜音目標".into(),
            goal_id: "gm".into(), category: "goal-checkin".into(), ..Default::default() };
        assert!(store.proactive_gate(&checkin, day, false).unwrap_err().contains("靜音"));
        // proactive 關閉巡邏不跑
        let patrol = Schedule { id: "sp".into(), name: "主動巡視（早）".into(),
            category: "patrol".into(), ..Default::default() };
        store.db.config.proactive_enabled = false;
        assert!(store.proactive_gate(&patrol, day, false).is_err());
        // frequency cap：low 每日 1 次
        store.db.config.proactive_enabled = true;
        store.db.config.proactive_frequency = "low".into();
        store.db.patrol_day = String::new(); store.db.patrol_count = 0; store.db.proactive_day = String::new(); store.db.proactive_counts.clear();
        assert!(store.proactive_gate(&patrol, day, false).is_ok());
        assert!(store.proactive_gate(&patrol, day, false).unwrap_err().contains("上限"));
        assert_eq!(patrol_daily_cap("low"), 1);
        assert_eq!(patrol_daily_cap("medium"), 3, "medium 對齊早午晚三巡邏");
        assert_eq!(patrol_daily_cap("high"), 6);
        // topics 注入
        store.db.config.proactive_topics = "目標逾期".into();
        let augmented = store.augment_proactive_prompt(&patrol, "巡視");
        assert!(augmented.contains("目標逾期"));
        // feed brief+taste 真值注入 / ideas 去重清單注入
        store.db.config.feed_prompt = "AI 半導體".into();
        store.db.taste.push(json!({"ts":1,"kind":"love","title":"晶片新聞"}));
        let feed_sched = Schedule { category: "feed".into(), ..Default::default() };
        let fp = store.augment_proactive_prompt(&feed_sched, "產生 Feed");
        assert!(fp.contains("AI 半導體") && fp.contains("晶片新聞") && fp.contains("目標逾期"), "{}", fp);
        store.db.ideas.push(Idea { id: "ix".into(), title: "既有想法".into(), ..Default::default() });
        let ideas_sched = Schedule { category: "ideas".into(), ..Default::default() };
        let ip = store.augment_proactive_prompt(&ideas_sched, "策展");
        assert!(ip.contains("既有想法"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn v06_injection_quota_tail_index_rules_first() {
        let (store, dir) = temp_store("inject");
        let mut mem = String::from("# MEMORY\n");
        for i in 0..300 { mem.push_str(&format!("舊事實第 {} 條，填充填充填充\n", i)); }
        mem.push_str("最新事實：使用者改喝綠茶\n");
        fs::write(dir.join("MEMORY.md"), &mem).unwrap();
        fs::write(dir.join("memory/people/mom.md"), "# 媽媽\n喜歡園藝\n").unwrap();
        fs::write(dir.join("memory/groups/team.md"), "# 團隊\n每週站會\n").unwrap();
        let prompt = store.system_prompt();
        assert!(prompt.find("記憶與工具規則").unwrap() < prompt.find("MEMORY.md").unwrap(),
            "規則段最前");
        assert!(prompt.contains("最新事實：使用者改喝綠茶"), "超額保尾段新事實");
        assert!(prompt.contains("過長已截斷"), "截斷要標示");
        assert!(prompt.contains("memory/people/mom.md"), "people INDEX 注入");
        assert!(prompt.contains("memory/groups/team.md"), "groups INDEX 注入");
        assert!(dir.join("memory/people/INDEX.md").exists(), "INDEX 自動生成寫檔");
        assert!(prompt.contains("IDENTITY.md"), "IDENTITY 納入注入");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn v06_extract_dedupe_and_memory_save_exists() {
        let (store, dir) = temp_store("extract");
        let facts = vec!["使用者喜歡烏龍茶".to_string(), "每週五做回顧".to_string()];
        let (added, skipped) = store.append_extracted_facts(&facts, "chat-123");
        assert_eq!((added, skipped), (2, 0));
        let (added2, skipped2) = store.append_extracted_facts(&facts, "chat-123");
        assert_eq!((added2, skipped2), (0, 2), "萃取去重");
        let daily = fs::read_to_string(dir.join(format!("memory/{}.md",
            util::date_key(util::now_ms(), store.db.config.timezone_offset_minutes)))).unwrap();
        assert!(daily.contains("chat-123"), "附來源對話 id");
        let r = store.memory_save("使用者喜歡烏龍茶", "memory", "對話");
        assert_eq!(r["exists"], true);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn v06_quiet_review_due_and_patrol_diff() {
        let (mut store, dir) = temp_store("quiet");
        let now = util::now_ms();
        store.db.config.quiet_hours = "00:00-00:00".into();
        store.db.chats.push(Chat { id: "c1".into(), title: "聊".into(),
            updated_at: now - 5 * 3_600_000, ..Default::default() });
        assert!(store.quiet_review_due(now).is_ok(), "閒置 >4h 應到期");
        store.mark_quiet_review(now);
        assert!(store.quiet_review_due(now).is_err(), "同閒置期只跑一次");
        // 免打擾擋
        store.db.last_quiet_review_at = 0;
        store.db.config.quiet_hours = "00:00-23:59".into();
        assert!(store.quiet_review_due(now).is_err());
        // patrol diff
        let snap1 = store.patrol_snapshot();
        assert!(Store::patrol_diff_summary(&snap1, &snap1).is_empty(), "無變化 diff 空");
        store.db.goals.push(Goal { id: "g9".into(), title: "新目標".into(),
            status: "active".into(), ..Default::default() });
        let snap2 = store.patrol_snapshot();
        assert!(!Store::patrol_diff_summary(&snap1, &snap2).is_empty(), "有變化 diff 非空");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn v07_cap_parent_why_tracking() {
        let (mut store, dir) = temp_store("v07");
        // cap：medium 巡邏 3 次全過（早午晚）、第 4 次擋；feed/ideas/extract 也計入
        store.db.config.proactive_enabled = true;
        store.db.config.proactive_frequency = "medium".into();
        let day = util::ms_from_civil(2026, 12, 20, 10, 0,
            store.db.config.timezone_offset_minutes);
        let patrol = Schedule { category: "patrol".into(), ..Default::default() };
        for _ in 0..3 {
            assert!(store.proactive_gate(&patrol, day, false).is_ok(),
                "medium 早午晚三巡邏不應被 cap 跳過");
        }
        assert!(store.proactive_gate(&patrol, day, false).unwrap_err().contains("上限"));
        assert!(store.proactive_gate(&patrol, day, true).is_ok(), "manual 不受 cap");
        for cat in ["feed", "ideas", "memory-extract"] {
            let sched = Schedule { category: cat.into(), ..Default::default() };
            assert!(store.proactive_gate(&sched, day, false).is_ok());
            assert!(store.proactive_gate(&sched, day, false).is_ok());
            assert!(store.proactive_gate(&sched, day, false).is_err(),
                "{} 應計入頻率上限", cat);
        }
        assert_eq!(proactive_daily_cap("medium", "feed"), 2);
        assert_eq!(patrol_daily_cap("medium"), 3);
        // parent 驗證
        store.db.goals.push(Goal { id: "ga".into(), title: "A".into(), ..Default::default() });
        store.db.goals.push(Goal { id: "gb".into(), title: "B".into(),
            parent_id: "ga".into(), ..Default::default() });
        assert!(validate_goal_parent(&store.db.goals, "gc", "ga").is_ok());
        assert!(validate_goal_parent(&store.db.goals, "gc", "").is_ok());
        assert!(validate_goal_parent(&store.db.goals, "gc", "nope").is_err());
        assert!(validate_goal_parent(&store.db.goals, "ga", "gb").is_err(), "循環");
        assert!(validate_goal_parent(&store.db.goals, "ga", "ga").is_err(), "自己");
        // why 真內容
        let why = feed_why("少寫 crypto", "半導體",
            &[json!({"kind":"delete","title":"幣圈新聞"})], "排程");
        assert!(why.contains("少寫 crypto") && why.contains("delete:幣圈新聞")
            && why.contains("半導體") && why.contains("排程"), "{}", why);
        // tracking 逾期計算
        let t = Tracking { id: "t1".into(), title: "x".into(), status: "active".into(),
            due_at: Some(1000), ..Default::default() };
        assert_eq!(t.effective_status(2000), "overdue");
        assert_eq!(t.to_json(2000)["overdue"], true);
        let done = Tracking { status: "done".into(), due_at: Some(1000), ..Default::default() };
        assert_eq!(done.effective_status(2000), "done");
        let _ = fs::remove_dir_all(&dir);
    }
}
