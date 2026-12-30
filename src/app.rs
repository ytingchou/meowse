//! app — App 本體與公開 API facade。
//! v0.23.1 拆分：領域實作在 src/app/*.rs 子模組（chat / network /
//! schedule / space / settings / api / agent_tools / approvals /
//! status / memory / backup / web / integrations），本檔只留
//! App/StreamBuf 定義、VERSION、SSE/agent-token 規則與 App::new。
//! 子模組以 `use super::*` 共用下方 pub(crate) imports，私有方法
//! 以 pub(super) 互呼；公開路徑 meowse::app::* 不變。

pub(crate) use serde_json::{json, Value};
pub(crate) use std::collections::HashMap;
pub(crate) use std::path::PathBuf;
pub(crate) use std::sync::mpsc::{Sender, SyncSender};
pub(crate) use std::sync::{Arc, Mutex};
pub(crate) use std::time::Duration;

pub(crate) use crate::effects;
pub(crate) use crate::browser::{self, BrowserError, BrowserManager};
pub(crate) use crate::desktop::{self, NotifyKind, NotifyOutcome};
pub(crate) use crate::http::{Request, Response};
pub(crate) use crate::mcp::{self, McpError, McpManager};
pub(crate) use crate::pi::{self, EventCb, HelpWaiters, PiInfo, Session};
pub(crate) use crate::store::*;
pub(crate) use crate::util::{self, LockExt, RwLockExt};

mod agent_tools;
mod api;
mod api_chats;
mod api_network_ext;
mod api_plan;
mod api_settings;
mod api_spaces;
mod api_tools;
mod api_v11;
mod approvals;
mod backup;
mod chat;
mod integrations;
mod memory;
mod network;
mod schedule;
mod settings;
mod space;
mod status;
mod web;

// 公開 API 保持不變：自由函式/型別自子模組 re-export（meowse::app::*）。
pub use self::memory::{parse_fact_lines, parse_idea_lines};
pub use self::schedule::{
    effective_zone, hook_debounce_ready, hook_should_fire, hook_state2,
    in_time_window, load_v08_settings, parse_due_at, parse_hook_expr,
    run_with_retry, schedule_blocked, schedule_value, schedule_value_summary,
    validate_hook_expr,
    validate_schedule, validate_schedule_zone, ParsedHook,
};
pub use self::network::presence::network_backoff_ms;
pub use self::space::{slugify, space_bridge_op, validate_space_state_path};
pub use self::web::{
    attach_citations, extract_relations, html_to_text, http_fetch,
    https_fetch, parse_search_results, url_encode, FetchedPage,
};

/// Phase3 狀態機顯式化：錯誤來源（原字串狀態，僅內部比較/清除）。
#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub(super) enum ErrorKind {
    #[default]
    None,
    /// 後續成功 message_end 可清除
    Provider,
    Extension,
    Session,
}

#[derive(Default, Clone)]
struct StreamBuf {
    text: String,
    steps: Vec<Step>,
    usage: Option<Value>,
    model: String,
    running: bool,
    gen: u64,
    queue_pending: usize,
    /// v0.22 插話/排隊內容（切換/重整後佇列狀態可還原，不只靠 SSE 事件）
    queue_steering: Vec<String>,
    queue_follow_up: Vec<String>,
    /// v0.16.4：已收到 agent_end（等 agent_settled/佇列排空才 finalize；
    /// 舊版只靠 1.5 秒兜底且 queue_pending 卡住就永遠 running——藍點與
    /// loading「...」殘留實機回報）
    ended: bool,
    /// v0.16.4：agent_end willRetry（自動重試中，不可 finalize）
    will_retry: bool,
    /// v0.16.2：本回合錯誤摘要（provider/extension/session），finalize 浮現
    error: String,
    /// 錯誤來源（Phase3 enum 化，原字串 provider/extension/session）
    error_kind: ErrorKind,
    /// v0.16.2：最後一則 assistant message_end 的 stopReason
    stop_reason: String,
    /// v0.16.2：回合事件型別計數（依首次出現順序，診斷用）
    event_counts: Vec<(String, usize)>,
}

impl StreamBuf {
    fn note_event(&mut self, ty: &str) {
        if ty.is_empty() {
            return;
        }
        if let Some((_, n)) = self.event_counts.iter_mut().find(|(k, _)| k == ty) {
            *n += 1;
        } else {
            self.event_counts.push((ty.to_string(), 1));
        }
    }
    pub(super) fn set_error(&mut self, kind: ErrorKind, error: &str) {
        let merged = crate::v162::merge_error(&self.error, error);
        if merged != self.error {
            self.error = merged;
            self.error_kind = kind;
        }
    }
}

pub struct App {
    pub home: PathBuf,
    pub token: String,
    store: Mutex<Store>,
    sessions: Mutex<pi::SessionPool>,
    /// v0.6：session 建立時的記憶簽名（mtime 變更 → 下一則訊息重啟 session）
    session_sigs: Mutex<HashMap<String, String>>,
    streams: Mutex<HashMap<String, StreamBuf>>,
    /// (chatId 或 "*", sender, 是否本機 loopback 訂閱)；token 輪替只送本機
    subs: Mutex<Vec<(String, SyncSender<String>, bool, std::sync::Arc<std::sync::atomic::AtomicBool>)>>,
    /// v0.20.1 agent 範圍受限短期 token：token -> 到期 ms（只准 agent/tools 等端點）
    agent_tokens: Mutex<HashMap<String, i64>>,
    /// v0.20.1 受限開啟連結：token -> (目錄範圍, 入口檔, 到期 ms)；
    /// v0.24.8 HTML/MD 目錄範圍供相對資源，單檔連結範圍為空字串
    file_tokens: Mutex<HashMap<String, (String, String, i64)>>,
    /// v0.20.1 Network hello 限流：peer IP -> (次數, 視窗起點)
    hello_attempts: Mutex<HashMap<String, (u32, i64)>>,
    help_waiters: HelpWaiters,
    pub pi_info: Mutex<PiInfo>,
    models: Mutex<Vec<Value>>,
    models_error: Mutex<String>,
    pub demo: bool,
    sched_running: Mutex<Vec<String>>,
    /// v0.2：等待使用者回覆的核准/選擇/輸入卡（helpId -> 卡片內容）
    pending_helps: Mutex<HashMap<String, Value>>,
    /// v0.3：公司內 MCP client + 核准等待者 + 本機 API base（給 Pi extension）
    pub mcp: Arc<McpManager>,
    /// v0.4：本機瀏覽器自動化（CDP 直連 Chrome/Edge）
    pub browser: Arc<BrowserManager>,
    /// 核准卡等待者（MCP ask / 瀏覽器 per-site / evaluate / upload / 接管共用）
    gated_waiters: Mutex<HashMap<String, Sender<String>>>,
    api_base: Mutex<String>,
    /// v0.7 子代理真 Stop：subagent id -> Pi session handle（kill 用）
    subagent_sessions: Mutex<pi::SessionPool>,
    /// v0.7 最近通知（供 UI/Activity 查核 error 是否真跳通知）
    recent_notifications: Mutex<Vec<Value>>,
    /// v0.14 通知合併/去重：key（source|title 或 toast message）-> (首次時間, 次數)
    notify_seen: Mutex<HashMap<String, (i64, i64)>>,
    /// v0.7 桌面常駐共享狀態（main 啟動匣後 attach；待核准數寫入 pending）
    desktop_shared: Mutex<Option<Arc<desktop::DesktopShared>>>,
    /// v0.8 citations：web_search/web_fetch 收集的來源（chatId -> sources），
    /// finalize / 排程落地時附到訊息 card.sources 持久化
    pending_citations: Mutex<HashMap<String, Vec<Value>>>,
    /// v0.8 hook 去抖動：schedule id -> (待確認狀態, 首次看到時間, 上次觸發時間)
    hook_pending: Mutex<HashMap<String, (String, i64, i64)>>,
    /// v0.11 區網 listener 停止旗標（None = 未啟動）
    lan_stop: Mutex<Option<Arc<std::sync::atomic::AtomicBool>>>,
    /// v0.11 自動備份密碼（只存記憶體，絕不落盤；重啟後需重新設定）
    backup_passphrase: Mutex<Option<String>>,
    /// v0.11 授權失敗限流：peer IP -> (次數, 視窗起點 ms)
    auth_failures: Mutex<HashMap<String, (u32, i64)>>,
    /// v0.12 加密憑證庫（主密碼+資料只存記憶體；None=未解鎖）
    vault: Mutex<Option<(String, crate::v12::VaultData)>>,
    /// v0.12 token 輪替覆寫（None=用啟動 token）
    token_override: Mutex<Option<String>>,
    token_created_at: Mutex<i64>,
    last_activity_at: Mutex<i64>,
    idle_locked: Mutex<bool>,
    /// v0.12 Telegram 輪詢執行緒旗標
    telegram_running: Mutex<bool>,
    telegram_last_inbound: Mutex<i64>,
    /// v0.12 瀏覽器 per-task 租約
    browser_lease: Mutex<Option<crate::v12::BrowserLease>>,
    /// v0.12 workflow 執行中 run id 集合
    workflow_running: Mutex<Vec<String>>,
    /// v0.12 OAuth 進行中流程狀態（server -> 說明）
    oauth_pending: Mutex<HashMap<String, String>>,
    /// v0.14 服務啟動時間（/api/health 與狀態聚合 uptime）
    started_at: i64,
    /// v0.14 上次推送的狀態列 headline key（kind+label，變化才 SSE/通知）
    last_headline_key: Mutex<String>,
    /// v0.16 搜尋索引預熱中（首次搜尋進度提示）
    search_warming: std::sync::atomic::AtomicBool,
    /// v0.24.12 主 server 實際綁定位址+port（邀請位址自動偵測用）
    serve_addr: Mutex<Option<(String, u16)>>,
    /// v0.24.12 連線狀態探測結果（connId -> presence，記憶體即可）
    network_presence: Mutex<HashMap<String, Value>>,
    presence_loop_started: std::sync::atomic::AtomicBool,
}

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// v0.20.1 SSE 路由規則（可單測）：全域事件送全部；對話事件送該對話＋全域訂閱。
pub fn sse_route_matches(subscriber_chat: &str, event_chat: &str) -> bool {
    event_chat == "*" || subscriber_chat == "*" || subscriber_chat == event_chat
}

/// v0.20.1 agent 短期 token 只准這些端點（extension 實際呼叫面）。
pub fn agent_token_allowed(method: &str, path: &str) -> bool {
    method == "POST" && matches!(path,
        "/api/agent/tools" | "/api/browser/action" | "/api/mcp/call"
        | "/api/mcp/tools" | "/api/mcp/resources" | "/api/mcp/resource-read"
        | "/api/mcp/prompts" | "/api/mcp/prompt-get")
}

impl App {
    pub fn new(home: PathBuf, token: String, force_demo: bool) -> Arc<App> {
        let mut store = Store::open(home.clone());
        // v0.2：確保恰有一個主對話（舊資料自動把最早建立的標為主對話）
        if !store.db.chats.is_empty() && !store.db.chats.iter().any(|c| c.is_main) {
            let first = store.db.chats.iter().enumerate()
                .min_by_key(|(_, c)| c.created_at).map(|(i, _)| i).unwrap_or(0);
            store.db.chats[first].is_main = true;
            store.save();
        }
        let pi_info = pi::find_pi_fast(&store.db.config.pi_path);
        let demo = force_demo || !pi_info.found;
        let app = Arc::new(App {
            home: home.clone(),
            token,
            store: Mutex::new(store),
            sessions: Mutex::new(pi::SessionPool::default_limits()),
            session_sigs: Mutex::new(HashMap::new()),
            streams: Mutex::new(HashMap::new()),
            subs: Mutex::new(Vec::new()),
            agent_tokens: Mutex::new(HashMap::new()),
            file_tokens: Mutex::new(HashMap::new()),
            hello_attempts: Mutex::new(HashMap::new()),
            help_waiters: Arc::new(Mutex::new(HashMap::new())),
            pi_info: Mutex::new(pi_info),
            models: Mutex::new(Vec::new()),
            models_error: Mutex::new(String::new()),
            demo,
            sched_running: Mutex::new(Vec::new()),
            pending_helps: Mutex::new(HashMap::new()),
            mcp: Arc::new(McpManager::new(home.clone())),
            browser: Arc::new(BrowserManager::new(home.clone())),
            gated_waiters: Mutex::new(HashMap::new()),
            api_base: Mutex::new(String::new()),
            subagent_sessions: Mutex::new(pi::SessionPool::default_limits()),
            recent_notifications: Mutex::new(Vec::new()),
            notify_seen: Mutex::new(HashMap::new()),
            desktop_shared: Mutex::new(None),
            pending_citations: Mutex::new(HashMap::new()),
            hook_pending: Mutex::new(HashMap::new()),
            lan_stop: Mutex::new(None),
            backup_passphrase: Mutex::new(None),
            auth_failures: Mutex::new(HashMap::new()),
            vault: Mutex::new(None),
            token_override: Mutex::new(None),
            token_created_at: Mutex::new(util::now_ms()),
            last_activity_at: Mutex::new(util::now_ms()),
            idle_locked: Mutex::new(false),
            telegram_running: Mutex::new(false),
            telegram_last_inbound: Mutex::new(0),
            browser_lease: Mutex::new(None),
            workflow_running: Mutex::new(Vec::new()),
            oauth_pending: Mutex::new(HashMap::new()),
            started_at: util::now_ms(),
            last_headline_key: Mutex::new(String::new()),
            search_warming: std::sync::atomic::AtomicBool::new(true),
            serve_addr: Mutex::new(None),
            network_presence: Mutex::new(HashMap::new()),
            presence_loop_started: std::sync::atomic::AtomicBool::new(false),
        });
        // v0.14 消費 supervisor 事件（崩潰重啟/熔斷/更新回退）進
        // Activity/Inbox + 通知；確認待確認更新（新版版本吻合才算成功）
        app.recover_interrupted_work();
        app.consume_service_events();
        // v0.20.1 背景預熱對話＋記憶索引：只短暫借 store 取 Arc/home/對話
        // 快照，建索引期間不握 store 鎖；完成前搜尋 API 標 indexing
        {
            let (chat_idx, mem_idx, home) = app.store
                .lock_recover().index_handles();
            let app2 = app.clone();
            effects::spawn_thread(move || {
                mem_idx.write_recover().sync_home(&home);
                // v0.24.1 分批預熱：每批短暫鎖 store clone 32 個對話，
                // 不 clone 全庫、不長時間握鎖擋 API。
                let mut start = 0usize;
                loop {
                    let batch = app2.store.lock_recover()
                        .clone_chats_batch(start, 32);
                    if batch.is_empty() {
                        break;
                    }
                    start += batch.len();
                    chat_idx.write_recover().warm_add(&batch);
                }
                let live = app2.store.lock_recover().chat_ids();
                chat_idx.write_recover().warm_finish(&live);
                app2.search_warming.store(false, std::sync::atomic::Ordering::SeqCst);
            });
        }
        app.ensure_self_improve_schedule();
        app.check_missed_schedules();
        app.refresh_models_async();
        app.init_v12();
        // v0.13 範例記帳 space（已存在不覆寫；SQLite 缺庫誠實跳過，doctor 報修法）
        let _ = crate::v13::ensure_example_space(&app.home);
        app
    }
}
