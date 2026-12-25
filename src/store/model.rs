// Phase3 拆分：自 src/store.rs 機械搬移，行為不變。
#[allow(unused_imports)]
use super::*;


#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase", default)]
pub struct Config {
    pub deep_pattern: String,
    pub fast_pattern: String,
    pub thinking: String,
    pub timezone_offset_minutes: i64,
    /// v0.11 IANA 時區名稱（DST 規則引擎）；offset 欄位同步為目前偏移供舊路徑使用
    pub timezone_name: String,
    pub pi_path: String,
    pub onboarded: bool,
    pub port: u16,
    /// 主 server 綁定位址：預設 "0.0.0.0"（區網可達，靠隨機 token 保護）；
    /// 改 "127.0.0.1" = 只限本機。舊 data.json 缺欄位時由 Default 補 0.0.0.0。
    /// 與 v11 區網 listener（lan.enabled/port/useTls，預設關）是兩回事，互不影響。
    pub bind_addr: String,
    /// v0.2 助理身分與外觀（舊 data.json 缺欄位時由 Default 補齊）
    pub assistant_name: String,
    pub assistant_emoji: String,
    /// v0.18 animated avatar spec {color,bg,accessory,expression,image?}
    pub avatar: Value,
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
    /// v0.14 權限變更通知（Always allow 建立/撤銷、逐項權限變更）可關；
    /// 關閉只停通知，Activity/核准歷史照記
    pub permission_notifications: bool,
    /// v0.14 通知逐類開關（approval/schedule/patrol/feed/ideas/update/
    /// system）；缺鍵 = 開。關閉只停打擾（toast/桌面/ntfy），Inbox/
    /// 徽章/狀態列照累積可查
    pub notify_categories: std::collections::BTreeMap<String, bool>,
    pub seeded_intro: bool,
    /// v0.6：主動排程 seed flag（刪掉/關掉不復活）
    pub seeded_proactive: bool,
    pub tab_order: Vec<String>,
    /// v0.7 Settings>Browser 四權限（allow|ask|deny；credential 僅 ask|deny，永不自動填）
    pub browser_visit: String,
    pub browser_download: String,
    pub browser_upload: String,
    pub browser_credential_fill: String,
    /// v0.18 本地權限簡化：預設 false = 本地操作不跳核准卡（公司離線前提）；
    /// 權限控管只針對 Meowse Network 分享。true 才恢復本地核准閘門。
    pub local_approval: bool,
    /// v0.19 Meowse Network：本機助理身分與對外位址（區網/可達位址）
    pub network_peer_id: String,
    pub network_owner_name: String,
    pub network_endpoint: String,
    /// v0.22 功能收斂：進階功能開關（缺鍵 = 隱藏）。鍵：feedIdeas /
    /// workflowEditor / notifyChannels / manualModelMode / databases。
    /// 只影響介面顯示，資料與 API 不刪；開回即恢復入口。
    pub advanced_features: std::collections::BTreeMap<String, bool>,
}


impl Config {
    pub fn advanced_enabled(&self, key: &str) -> bool {
        self.advanced_features.get(key).copied().unwrap_or(false)
    }
}


impl Default for Config {
    fn default() -> Self {
        Config {
            deep_pattern: "opus 5.5".into(),
            fast_pattern: "sonnet 5.5".into(),
            thinking: "medium".into(),
            timezone_offset_minutes: 480,
            timezone_name: "Asia/Taipei".into(),
            pi_path: String::new(),
            onboarded: false,
            port: 7788,
            bind_addr: "0.0.0.0".into(),
            assistant_name: "喵斯".into(),
            assistant_emoji: "🐱".into(),
            avatar: json!({}),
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
            permission_notifications: true,
            notify_categories: std::collections::BTreeMap::new(),
            seeded_intro: false,
            seeded_proactive: false,
            browser_visit: "allow".into(),
            browser_download: "allow".into(),
            browser_upload: "allow".into(),
            browser_credential_fill: "deny".into(),
            local_approval: false,
            network_peer_id: String::new(),
            network_owner_name: String::new(),
            network_endpoint: String::new(),
            tab_order: vec!["chat".into(),"today".into(),"goals".into(),"library".into(),"feed".into(),"ideas".into()],
            advanced_features: std::collections::BTreeMap::new(),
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
    /// v0.9：附件落盤 metadata [{name,path,mimeType,size,sha256,kind}]
    /// （二進位正確落 Library，重開還在；agent 依 path 讀檔）
    pub attachments: Vec<Value>,
    /// v0.22 送出冪等鍵（前端產生）：重試/重連重送同鍵不重複記訊息、不重複執行
    pub client_id: String,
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
    /// v0.14：最後已讀時間（對話列表未讀徽章；0 = 舊資料，視為全已讀）
    pub last_read_at: i64,
    /// v0.22 回合狀態持久化："" | "running" | "interrupted"。
    /// 重啟時 running → interrupted（誠實標示未完成，不假裝還在跑、也不默默消失）。
    pub turn_state: String,
    pub turn_started_at: i64,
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
    /// v0.12 自動完成偵測條件（hook expr，如 file:...:contains:done / mcp:server:tool）
    pub auto_check: String,
}

impl Tracking {
    pub(super) fn effective_status(&self, now_ms: i64) -> String {
        if self.status == "done" { "done".into() }
        else if self.due_at.map(|d| d < now_ms).unwrap_or(false) { "overdue".into() }
        else { "active".into() }
    }
    pub(crate) fn to_json(&self, now_ms: i64) -> Value {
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
    /// v0.11：排程專屬 IANA 時區（空字串 = 用 config.timezone_name）
    pub timezone: String,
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
    /// v0.12 Feed 內 idea 帖連結的 idea id（空=一般帖）
    pub idea_id: String,
    /// v0.12 引用校驗結果摘要
    pub citation_note: String,
}


#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Idea {
    pub(crate) id: String,
    pub(crate) title: String,
    pub(crate) body: String,
    pub(crate) status: String, // open | done | skipped
    pub(crate) ts: i64,
    pub(crate) expires_at: i64,
    /// v0.12 來源鏈與理由、執行中的子代理 id（進度細節）
    pub(crate) rationale: String,
    pub(crate) sources: Vec<Value>,
    pub(crate) run_subagent_id: String,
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
    pub(crate) id: String,
    pub(crate) task: String,
    pub(crate) status: String, // running | done | failed | stopped
    pub(crate) result: String,
    pub(crate) context: String,
    pub(crate) steps: Vec<Step>,
    pub(crate) chat_id: String,
    pub(crate) created_at: i64,
    pub(crate) finished_at: Option<i64>,
    /// v0.12 即時進度（串流輸出尾段，SSE 推送 + Activity 顯示）
    pub(crate) progress: String,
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
    /// v0.9 核准歷史 append-only [{id,ts,title,command,decision,source,scope,chatId}]
    /// Activity 可查、不可隨手清（清除需確認且留紀錄）；forget 命中時遮罩文字
    pub approval_history: Vec<Value>,
    /// v0.9 Always allow 授權 [{id,scope,label,createdAt,source}]
    pub always_allow: Vec<Value>,
    /// v0.9 記憶 claim 出處鏈 [{id,text,path,source,sourceChatId,date,createdAt,
    /// status(active|superseded),supersedes,supersededBy}]
    pub claims: Vec<Value>,
    /// v0.19 Meowse Network 連線 [{id,peerId,ownerName,assistantName,endpoint,
    /// secretRef,secretStorage,rule(ask|coordination|work),blocked,createdAt,
    /// lastSeenAt,chatId}]；v0.21 起共享密鑰存加密憑證庫（kind=network），
    /// 這裡只留引用。舊資料 secret 明文欄位相容讀取，vault 解鎖後自動
    /// 遷移清除；vault 不可用時明文暫留並標 plaintext-pending-vault。
    pub connections: Vec<Value>,
    /// v0.19 待接受邀請 [{codeHash,expiresAt,used}]
    pub network_invites: Vec<Value>,
    /// v0.8 journal：快照已包含的最後 journal seq（舊 data.json 無此欄=0）。
    /// 注意：Chat 新增欄位時必須同步 chat_fingerprint，否則該欄位變更不會落盤。
    #[serde(rename = "_seq", default)]
    pub seq: u64,
}


pub(super) fn default_connectors() -> Vec<Value> {
    vec![
        json!({"name":"browser","enabled":false,"command":"","note":"瀏覽器自動化（需自行接 MCP server，v0.1 僅設定框架）","status":"未連接"}),
        json!({"name":"fetch","enabled":false,"command":"","note":"網頁抓取（需自行接 MCP server，v0.1 僅設定框架）","status":"未連接"}),
        json!({"name":"mcp-custom","enabled":false,"command":"","note":"自訂 MCP server 指令範本","status":"未連接"}),
    ]
}


pub struct Store {
    pub home: PathBuf,
    pub db: Db,
    /// v0.8 資料層狀態（journal baseline/seq/計數）；save(&self) 簽名不變，
    /// app.rs 直接改 db 後呼叫 save() 的既有用法全部相容。
    pub(super) persist: Mutex<PersistState>,
    pub(super) chat_index: std::sync::Arc<RwLock<ChatIndex>>,
    pub(super) mem_index: std::sync::Arc<RwLock<MemIndex>>,
    /// v0.20.1 data.json 損壞保護：唯讀模式（save 拒絕覆寫）
    pub(super) read_only_corrupt: bool,
}


// ================= v0.8 資料層：append-only journal + compact 快照 =================
// 選型取捨：SQLite（rusqlite）需下載 crate＋C 函式庫交叉編譯 Windows，
// 公司離線 registry 只快取 serde/serde_json，風險與收益不成比例；
// 手寫 journal 零新依賴、binary 增量小、格式可人工查核。
// 檔案：data.json = compact 快照（維持 Db JSON 形狀；v0.9 起 main/desktop
// 一律經 load_db_readonly 快照+journal 重播精確讀取，不再直讀舊快照）、
// data.journal.jsonl = 每行「crc32hex + 空格 + JSON」
// 的 entity-level 變更紀錄、data.meta.json = 快照雜湊（偵測外部改寫）、
// data.json.bak-v07 = 遷移前原檔備份。
// 崩潰安全：append 後 sync_data；torn write 由 crc/JSON 驗證偵測並截斷
// 至最後完整紀錄；compaction 先原子替換快照、再寫 meta、最後截斷
// journal，任一步崩潰重播皆安全（ops 為 upsert/delete/order/field，
// 重複套用結果相同）。

pub const JOURNAL_FILE: &str = "data.journal.jsonl";

pub(super) const META_FILE: &str = "data.meta.json";

pub(super) const BAK_FILE: &str = "data.json.bak-v07";


#[derive(Default)]
pub(super) struct Baseline {
    coll: HashMap<&'static str, HashMap<String, u64>>,
    order: HashMap<&'static str, Vec<String>>,
    fields: HashMap<&'static str, u64>,
}


pub(super) struct PersistState {
    pub(super) baseline: Baseline,
    pub(super) seq: u64,
    pub(super) journal_bytes: u64,
    pub(super) journal_entries: u64,
    pub(super) snapshot_bytes: u64,
    /// 遷移驗證失敗時回退舊行為（全檔 pretty 原子寫），不冒資料風險
    pub(super) legacy_fallback: bool,
    /// v0.15 (S-12)：最近一次 save 失敗訊息（成功後清除）。
    /// save() 簽名不變（168+ 呼叫端），失敗改由此查詢 / try_save 回傳。
    pub(super) last_save_error: Option<String>,
    pub(super) read_only_corrupt: bool,
    /// v0.20.1 上次寫入 drafts.json sidecar 的內容（未變不重寫）
    pub(super) last_drafts: Vec<u8>,
}


/// 快速雜湊（8 bytes 一步的 FxHash 變體）：entity 變更偵測用，非密碼學。
fn fast_hash(data: &[u8], mut h: u64) -> u64 {
    let mut chunks = data.chunks_exact(8);
    for c in &mut chunks {
        h = (h.rotate_left(5) ^ u64::from_le_bytes(c.try_into().unwrap()))
            .wrapping_mul(0x517c_c1b7_2722_0a95);
    }
    for &b in chunks.remainder() {
        h = (h.rotate_left(5) ^ b as u64).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
    h ^ data.len() as u64
}

pub(super) fn hash_str(s: &str, h: u64) -> u64 {
    fast_hash(s.as_bytes(), h ^ 0x9e37_79b9)
}

pub(super) fn hash_i64(v: i64, h: u64) -> u64 {
    fast_hash(&v.to_le_bytes(), h)
}


/// Chat 全欄位指紋（避免每次 save 序列化全部對話）。
/// ⚠️ Chat/Msg/Step 新增欄位必須同步這裡與下方欄位清單常數，
/// 否則該欄位變更不會落盤（S-13：last_read_at 曾漏）。
/// tests/v15_store.rs 會比對序列化欄位與清單，漏了就 fail。
pub const CHAT_FINGERPRINT_FIELDS: &[&str] = &[
    "id", "title", "archived", "createdAt", "updatedAt", "messages",
    "contextPercent", "draft", "pinned", "isMain", "lastReadAt",
    "turnState", "turnStartedAt",
];

pub const MSG_FINGERPRINT_FIELDS: &[&str] = &[
    "id", "role", "text", "steps", "ts", "model", "usage", "reactions",
    "replyTo", "replyQuote", "card", "attachments", "clientId",
];

pub const STEP_FINGERPRINT_FIELDS: &[&str] = &["name", "detail", "status"];


pub fn chat_fingerprint(c: &Chat) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    h = hash_str(&c.id, h);
    h = hash_str(&c.title, h);
    h = hash_i64(c.archived as i64, h);
    h = hash_i64(c.created_at, h);
    h = hash_i64(c.updated_at, h);
    h = fast_hash(&c.context_percent.to_bits().to_le_bytes(), h);
    // v0.20.1 draft 不進指紋：草稿走 drafts.json sidecar，
    // autosave 不再觸發整段對話 upsert（寫入放大主因）。
    h = hash_i64(c.pinned as i64, h);
    h = hash_i64(c.is_main as i64, h);
    h = hash_i64(c.last_read_at, h);
    h = hash_str(&c.turn_state, h);
    h = hash_i64(c.turn_started_at, h);
    h = hash_i64(c.messages.len() as i64, h);
    for m in &c.messages {
        h = hash_str(&m.id, h);
        h = hash_str(&m.role, h);
        h = hash_str(&m.text, h);
        h = hash_i64(m.ts, h);
        h = hash_str(&m.model, h);
        h = hash_str(&m.reply_to, h);
        h = hash_str(&m.reply_quote, h);
        h = hash_str(&m.client_id, h);
        h = hash_i64(m.reactions.len() as i64, h);
        for r in &m.reactions {
            h = hash_str(r, h);
        }
        h = hash_i64(m.steps.len() as i64, h);
        for st in &m.steps {
            h = hash_str(&st.name, h);
            h = hash_str(&st.detail, h);
            h = hash_str(&st.status, h);
        }
        h = hash_i64(m.usage.is_some() as i64, h);
        if let Some(u) = &m.usage {
            h = fast_hash(u.to_string().as_bytes(), h);
        }
        h = hash_i64(m.card.is_some() as i64, h);
        if let Some(card) = &m.card {
            h = fast_hash(card.to_string().as_bytes(), h);
        }
        h = hash_i64(m.attachments.len() as i64, h);
        for a in &m.attachments {
            h = fast_hash(a.to_string().as_bytes(), h);
        }
    }
    h
}


fn entity_hash<T: Serialize>(v: &T) -> (u64, Vec<u8>) {
    let bytes = serde_json::to_vec(v).unwrap_or_default();
    (fast_hash(&bytes, 0xcbf2_9ce4_8422_2325), bytes)
}


fn diff_coll<T: Serialize>(
    name: &'static str,
    items: &[T],
    id_of: impl Fn(&T) -> &str,
    fingerprint: Option<impl Fn(&T) -> u64>,
    baseline: &Baseline,
    ops: &mut Vec<String>,
    new_coll: &mut HashMap<String, u64>,
    changed_ids: &mut Vec<String>,
    build_ops: bool,
) -> Vec<String> {
    let old = baseline.coll.get(name);
    let mut order: Vec<String> = Vec::with_capacity(items.len());
    for item in items {
        let id = id_of(item);
        order.push(id.to_string());
        let (hash, bytes) = match &fingerprint {
            Some(f) => (f(item), Vec::new()),
            None => entity_hash(item),
        };
        new_coll.insert(id.to_string(), hash);
        if build_ops && old.and_then(|m| m.get(id)) != Some(&hash) {
            let raw = if bytes.is_empty() {
                serde_json::to_vec(item).unwrap_or_default()
            } else {
                bytes
            };
            ops.push(format!(
                "{{\"op\":\"upsert\",\"coll\":\"{}\",\"id\":{},\"v\":{}}}",
                name,
                serde_json::to_string(id).unwrap_or_else(|_| "\"\"".into()),
                String::from_utf8_lossy(&raw)
            ));
            changed_ids.push(id.to_string());
        }
    }
    if build_ops {
      if let Some(old_map) = old {
        for id in old_map.keys() {
            if !new_coll.contains_key(id) {
                ops.push(format!(
                    "{{\"op\":\"delete\",\"coll\":\"{}\",\"id\":{}}}",
                    name,
                    serde_json::to_string(id).unwrap_or_else(|_| "\"\"".into())
                ));
                changed_ids.push(id.clone());
            }
        }
      }
    }
    if build_ops && baseline.order.get(name) != Some(&order) {
        ops.push(format!(
            "{{\"op\":\"order\",\"coll\":\"{}\",\"ids\":{}}}",
            name,
            serde_json::to_string(&order).unwrap_or_else(|_| "[]".into())
        ));
    }
    order
}


fn diff_field<T: Serialize>(
    name: &'static str,
    value: &T,
    baseline: &Baseline,
    ops: &mut Vec<String>,
    new_fields: &mut HashMap<&'static str, u64>,
    build_ops: bool,
) {
    let (hash, bytes) = entity_hash(value);
    new_fields.insert(name, hash);
    if build_ops && baseline.fields.get(name) != Some(&hash) {
        ops.push(format!(
            "{{\"op\":\"field\",\"name\":\"{}\",\"v\":{}}}",
            name,
            String::from_utf8_lossy(&bytes)
        ));
    }
}


/// 計算 db 相對 baseline 的全部 ops 與新 baseline；回傳 (ops, new_baseline, 變更的 chat id)
pub(super) fn compute_diff(db: &Db, baseline: &Baseline, build_ops: bool) -> (Vec<String>, Baseline, Vec<String>) {
    let mut ops: Vec<String> = Vec::new();
    let mut nb = Baseline::default();
    let mut changed_chats: Vec<String> = Vec::new();
    let mut sink: Vec<String> = Vec::new();
    macro_rules! coll {
        ($name:literal, $items:expr, $changed:expr) => {{
            let mut m = HashMap::new();
            let order = diff_coll(
                $name,
                $items,
                |x| x.id.as_str(),
                None::<fn(&_) -> u64>,
                baseline,
                &mut ops,
                &mut m,
                $changed,
                build_ops,
            );
            nb.coll.insert($name, m);
            nb.order.insert($name, order);
        }};
    }
    {
        let mut m = HashMap::new();
        let order = diff_coll(
            "chats",
            &db.chats,
            |x: &Chat| x.id.as_str(),
            Some(chat_fingerprint as fn(&Chat) -> u64),
            baseline,
            &mut ops,
            &mut m,
            &mut changed_chats,
            build_ops,
        );
        nb.coll.insert("chats", m);
        nb.order.insert("chats", order);
    }
    coll!("goals", &db.goals, &mut sink);
    coll!("tracking", &db.tracking, &mut sink);
    coll!("schedules", &db.schedules, &mut sink);
    coll!("feed", &db.feed, &mut sink);
    coll!("ideas", &db.ideas, &mut sink);
    coll!("inbox", &db.inbox, &mut sink);
    coll!("subagents", &db.subagents, &mut sink);
    diff_field("config", &db.config, baseline, &mut ops, &mut nb.fields, build_ops);
    diff_field("usageDays", &db.usage_days, baseline, &mut ops, &mut nb.fields, build_ops);
    diff_field("routes", &db.routes, baseline, &mut ops, &mut nb.fields, build_ops);
    diff_field("connectors", &db.connectors, baseline, &mut ops, &mut nb.fields, build_ops);
    diff_field("pinnedFiles", &db.pinned_files, baseline, &mut ops, &mut nb.fields, build_ops);
    diff_field("trash", &db.trash, baseline, &mut ops, &mut nb.fields, build_ops);
    diff_field("permissions", &db.permissions, baseline, &mut ops, &mut nb.fields, build_ops);
    diff_field("taste", &db.taste, baseline, &mut ops, &mut nb.fields, build_ops);
    diff_field("activity", &db.activity, baseline, &mut ops, &mut nb.fields, build_ops);
    diff_field("patrolSnapshot", &db.patrol_snapshot, baseline, &mut ops, &mut nb.fields, build_ops);
    diff_field("patrolDay", &db.patrol_day, baseline, &mut ops, &mut nb.fields, build_ops);
    diff_field("patrolCount", &db.patrol_count, baseline, &mut ops, &mut nb.fields, build_ops);
    diff_field("quietReviewDay", &db.quiet_review_day, baseline, &mut ops, &mut nb.fields, build_ops);
    diff_field("quietReviewCount", &db.quiet_review_count, baseline, &mut ops, &mut nb.fields, build_ops);
    diff_field("lastQuietReviewAt", &db.last_quiet_review_at, baseline, &mut ops, &mut nb.fields, build_ops);
    diff_field("proactiveDay", &db.proactive_day, baseline, &mut ops, &mut nb.fields, build_ops);
    diff_field("proactiveCounts", &db.proactive_counts, baseline, &mut ops, &mut nb.fields, build_ops);
    diff_field("approvalHistory", &db.approval_history, baseline, &mut ops, &mut nb.fields, build_ops);
    diff_field("alwaysAllow", &db.always_allow, baseline, &mut ops, &mut nb.fields, build_ops);
    diff_field("claims", &db.claims, baseline, &mut ops, &mut nb.fields, build_ops);
    // v0.20.1 Network 連線/邀請必須進 journal，否則重啟遺失（快照 compaction 前）
    diff_field("connections", &db.connections, baseline, &mut ops, &mut nb.fields, build_ops);
    diff_field("networkInvites", &db.network_invites, baseline, &mut ops, &mut nb.fields, build_ops);
    (ops, nb, changed_chats)
}


pub(super) fn apply_op(db: &mut Db, op: &Value) {
    if apply_op_a(db, op) { return; }
    if apply_op_b(db, op) { return; }
}

/// Phase5：apply_op 分組 1/2（arm 逐字搬移，順序不變）
fn apply_op_a(db: &mut Db, op: &Value) -> bool {
    let kind = op["op"].as_str().unwrap_or("");
    match kind {
        "upsert" | "delete" | "order" => return apply_op_a_arm1(db, op),
        _ => return false,
    }
}

/// Phase5：apply_op_a arm 抽出（本體逐字搬移）
fn apply_op_a_arm1(db: &mut Db, op: &Value) -> bool {
    let kind = op["op"].as_str().unwrap_or("");

            let coll = op["coll"].as_str().unwrap_or("");
            macro_rules! apply_coll {
                ($field:ident, $ty:ty) => {
                    match kind {
                        "upsert" => {
                            if let Ok(item) = serde_json::from_value::<$ty>(op["v"].clone()) {
                                upsert_by_id(&mut db.$field, item, |x| &x.id);
                            }
                        }
                        "delete" => {
                            let id = op["id"].as_str().unwrap_or("");
                            db.$field.retain(|x| x.id != id);
                        }
                        _ => {
                            if let Some(ids) = op["ids"].as_array() {
                                let pos: HashMap<&str, usize> = ids
                                    .iter()
                                    .enumerate()
                                    .filter_map(|(i, v)| v.as_str().map(|s| (s, i)))
                                    .collect();
                                sort_by_pos(&mut db.$field, &pos, |x| &x.id);
                            }
                        }
                    }
                };
            }
            match coll {
                "chats" => apply_coll!(chats, Chat),
                "goals" => apply_coll!(goals, Goal),
                "tracking" => apply_coll!(tracking, Tracking),
                "schedules" => apply_coll!(schedules, Schedule),
                "feed" => apply_coll!(feed, FeedItem),
                "ideas" => apply_coll!(ideas, Idea),
                "inbox" => apply_coll!(inbox, InboxItem),
                "subagents" => apply_coll!(subagents, Subagent),
                _ => {}
            }
    true
}

/// Phase5：apply_op 分組 2/2（arm 逐字搬移，順序不變）
fn apply_op_b(db: &mut Db, op: &Value) -> bool {
    let kind = op["op"].as_str().unwrap_or("");
    match kind {
        "field" => {
            let v = op["v"].clone();
            macro_rules! apply_field {
                ($field:ident, $ty:ty) => {
                    if let Ok(x) = serde_json::from_value::<$ty>(v) {
                        db.$field = x;
                    }
                };
            }
            match op["name"].as_str().unwrap_or("") {
                "config" => apply_field!(config, Config),
                "usageDays" => apply_field!(usage_days, Vec<Value>),
                "routes" => apply_field!(routes, Vec<Value>),
                "connectors" => apply_field!(connectors, Vec<Value>),
                "pinnedFiles" => apply_field!(pinned_files, Vec<String>),
                "trash" => apply_field!(trash, Vec<Value>),
                "permissions" => db.permissions = v,
                "taste" => apply_field!(taste, Vec<Value>),
                "activity" => apply_field!(activity, Vec<Value>),
                "patrolSnapshot" => apply_field!(patrol_snapshot, String),
                "patrolDay" => apply_field!(patrol_day, String),
                "patrolCount" => apply_field!(patrol_count, i64),
                "quietReviewDay" => apply_field!(quiet_review_day, String),
                "quietReviewCount" => apply_field!(quiet_review_count, i64),
                "lastQuietReviewAt" => apply_field!(last_quiet_review_at, i64),
                "proactiveDay" => apply_field!(proactive_day, String),
                "proactiveCounts" => {
                    apply_field!(proactive_counts, std::collections::BTreeMap<String, i64>)
                }
                "approvalHistory" => apply_field!(approval_history, Vec<Value>),
                "alwaysAllow" => apply_field!(always_allow, Vec<Value>),
                "claims" => apply_field!(claims, Vec<Value>),
                "connections" => apply_field!(connections, Vec<Value>),
                "networkInvites" => apply_field!(network_invites, Vec<Value>),
                _ => {}
            }
        }
        _ => return false,
    }
    true
}

/// Phase3 深度攤平：journal upsert（同 id 取代、否則 append）。
fn upsert_by_id<T>(coll: &mut Vec<T>, item: T, id_of: impl Fn(&T) -> &str) {
    if let Some(slot) = coll.iter_mut().find(|x| id_of(x) == id_of(&item)) {
        *slot = item;
    } else {
        coll.push(item);
    }
}

/// Phase3 深度攤平：journal order 依 ids 位置排序（不在表內者殿後）。
fn sort_by_pos<T>(coll: &mut [T], pos: &HashMap<&str, usize>, id_of: impl Fn(&T) -> &str) {
    coll.sort_by_key(|x| pos.get(id_of(x)).copied().unwrap_or(usize::MAX));
}
