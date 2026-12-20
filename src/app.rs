use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::http::{Request, Response};
use crate::pi::{self, EventCb, HelpWaiters, PiInfo, Session};
use crate::store::*;
use crate::util;

#[derive(Default, Clone)]
struct StreamBuf {
    text: String,
    steps: Vec<Step>,
    usage: Option<Value>,
    model: String,
    running: bool,
    gen: u64,
    queue_pending: usize,
}

pub struct App {
    pub home: PathBuf,
    pub token: String,
    store: Mutex<Store>,
    sessions: Mutex<HashMap<String, Arc<Session>>>,
    streams: Mutex<HashMap<String, StreamBuf>>,
    subs: Mutex<Vec<(String, Sender<String>)>>, // (chatId 或 "*", sender)
    help_waiters: HelpWaiters,
    pub pi_info: Mutex<PiInfo>,
    models: Mutex<Vec<Value>>,
    models_error: Mutex<String>,
    pub demo: bool,
    sched_running: Mutex<Vec<String>>,
    /// v0.2：等待使用者回覆的核准/選擇/輸入卡（helpId -> 卡片內容）
    pending_helps: Mutex<HashMap<String, Value>>,
}

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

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
        let pi_info = pi::find_pi(&store.db.config.pi_path);
        let demo = force_demo || !pi_info.found;
        let app = Arc::new(App {
            home,
            token,
            store: Mutex::new(store),
            sessions: Mutex::new(HashMap::new()),
            streams: Mutex::new(HashMap::new()),
            subs: Mutex::new(Vec::new()),
            help_waiters: Arc::new(Mutex::new(HashMap::new())),
            pi_info: Mutex::new(pi_info),
            models: Mutex::new(Vec::new()),
            models_error: Mutex::new(String::new()),
            demo,
            sched_running: Mutex::new(Vec::new()),
            pending_helps: Mutex::new(HashMap::new()),
        });
        app.check_missed_schedules();
        app.refresh_models_async();
        app
    }

    fn refresh_models_async(self: &Arc<Self>) {
        if self.demo {
            // DEMO 模式提供假模型清單，明確標示 fake
            *self.models.lock().unwrap() = vec![
                json!({"provider":"demo","id":"demo-opus-5.5","name":"DEMO Opus 5.5（假）"}),
                json!({"provider":"demo","id":"demo-sonnet-5.5","name":"DEMO Sonnet 5.5（假）"}),
            ];
            return;
        }
        let app = self.clone();
        std::thread::spawn(move || {
            let path = app.pi_info.lock().unwrap().path.clone();
            match pi::probe_models(&path, &app.home) {
                Ok(models) => {
                    *app.models.lock().unwrap() = models;
                    *app.models_error.lock().unwrap() = String::new();
                }
                Err(e) => {
                    *app.models_error.lock().unwrap() = e;
                }
            }
        });
    }

    fn broadcast(&self, chat_id: &str, v: Value) {
        let s = v.to_string();
        let mut subs = self.subs.lock().unwrap();
        subs.retain(|(cid, tx)| {
            if cid == "*" || cid == chat_id {
                tx.send(s.clone()).is_ok()
            } else {
                true
            }
        });
    }

    fn routing(&self) -> Value {
        let models = self.models.lock().unwrap().clone();
        let cfg = self.store.lock().unwrap().db.config.clone();
        let pick = |pattern: &str| -> Value {
            match util::match_model(&models, pattern) {
                Some((i, reason)) => {
                    let m = &models[i];
                    json!({"provider": m["provider"], "id": m["id"], "name": m["name"], "reason": reason})
                }
                None => json!(null),
            }
        };
        json!({
            "deep": pick(&cfg.deep_pattern),
            "fast": pick(&cfg.fast_pattern),
            "deepPattern": cfg.deep_pattern,
            "fastPattern": cfg.fast_pattern,
            "thinking": cfg.thinking,
        })
    }

    /// 依 mode 選模型：回傳 (provider, id, 顯示名, 理由)
    fn resolve_model(&self, mode: &str, text: &str) -> (String, String, String, String) {
        let (deep, reason) = match mode {
            "deep" => (true, "使用者手動選 deep".to_string()),
            "fast" => (false, "使用者手動選 fast".to_string()),
            _ => util::classify(text),
        };
        let cfg = self.store.lock().unwrap().db.config.clone();
        let pattern = if deep { &cfg.deep_pattern } else { &cfg.fast_pattern };
        let models = self.models.lock().unwrap().clone();
        match util::match_model(&models, pattern) {
            Some((i, mreason)) => {
                let m = &models[i];
                (
                    m["provider"].as_str().unwrap_or("").to_string(),
                    m["id"].as_str().unwrap_or("").to_string(),
                    m["name"].as_str().unwrap_or(m["id"].as_str().unwrap_or("")).to_string(),
                    format!("{}；{}", reason, mreason),
                )
            }
            None => (String::new(), String::new(), "Pi 預設模型".into(), format!("{}；尚無模型清單，用 Pi 預設", reason)),
        }
    }

    fn ensure_session(self: &Arc<Self>, chat_id: &str) -> Result<Arc<Session>, String> {
        if let Some(s) = self.sessions.lock().unwrap().get(chat_id) {
            return Ok(s.clone());
        }
        let app = self.clone();
        let cid = chat_id.to_string();
        let cb: EventCb = Arc::new(move |v| app.on_agent_event(&cid, v));
        let session = if self.demo {
            Session::spawn_demo(cb, self.help_waiters.clone())
        } else {
            let path = self.pi_info.lock().unwrap().path.clone();
            let prompt = self.store.lock().unwrap().system_prompt();
            Session::spawn_pi(&path, &self.home, &prompt, cb)?
        };
        let session = Arc::new(session);
        self.sessions
            .lock()
            .unwrap()
            .insert(chat_id.to_string(), session.clone());
        Ok(session)
    }

    fn on_agent_event(self: &Arc<Self>, chat_id: &str, ev: Value) {
        let ty = ev.get("type").and_then(|t| t.as_str()).unwrap_or("").to_string();
        match ty.as_str() {
            "agent_start" => {
                let mut streams = self.streams.lock().unwrap();
                let buf = streams.entry(chat_id.to_string()).or_default();
                buf.running = true;
                buf.gen += 1;
                self.broadcast(chat_id, json!({"type":"running","chatId":chat_id,"running":true}));
            }
            "message_update" => {
                if let Some(delta) = ev.get("assistantMessageEvent") {
                    let dt = delta.get("type").and_then(|t| t.as_str()).unwrap_or("");
                    let text = delta.get("delta").and_then(|d| d.as_str()).unwrap_or("");
                    if dt == "text_delta" && !text.is_empty() {
                        self.streams
                            .lock()
                            .unwrap()
                            .entry(chat_id.to_string())
                            .or_default()
                            .text
                            .push_str(text);
                        self.broadcast(chat_id, json!({"type":"delta","chatId":chat_id,"text":text}));
                    } else if dt == "thinking_delta" && !text.is_empty() {
                        self.broadcast(chat_id, json!({"type":"thinking","chatId":chat_id,"text":text}));
                    }
                }
            }
            "tool_execution_start" | "tool_execution_end" => {
                let name = ev.get("toolName").and_then(|t| t.as_str()).unwrap_or("tool").to_string();
                let detail: String = if ty == "tool_execution_start" {
                    ev.get("args").map(|a| a.to_string().chars().take(300).collect()).unwrap_or_default()
                } else {
                    ev.get("result")
                        .and_then(|r| r.get("content"))
                        .and_then(|c| c.as_array())
                        .and_then(|a| a.first())
                        .and_then(|b| b.get("text"))
                        .and_then(|t| t.as_str())
                        .unwrap_or("")
                        .chars()
                        .take(500)
                        .collect()
                };
                let status = if ty == "tool_execution_start" {
                    "running"
                } else if ev.get("isError").and_then(|e| e.as_bool()) == Some(true) {
                    "error"
                } else {
                    "done"
                };
                let mut streams = self.streams.lock().unwrap();
                let buf = streams.entry(chat_id.to_string()).or_default();
                if ty == "tool_execution_start" {
                    buf.steps.push(Step { name: name.clone(), detail: detail.clone(), status: status.into() });
                } else if let Some(step) = buf.steps.iter_mut().rev().find(|s| s.name == name && s.status == "running") {
                    step.status = status.into();
                    if !detail.is_empty() {
                        step.detail = detail.clone();
                    }
                } else {
                    buf.steps.push(Step { name: name.clone(), detail: detail.clone(), status: status.into() });
                }
                drop(streams);
                self.broadcast(
                    chat_id,
                    json!({"type":"tool","chatId":chat_id,"step":{"name":name,"detail":detail,"status":status}}),
                );
            }
            "extension_ui_request" => {
                let method = ev.get("method").and_then(|m| m.as_str()).unwrap_or("");
                if ["select", "confirm", "input", "editor"].contains(&method) {
                    if let Some(hid) = ev.get("id").and_then(|i| i.as_str()) {
                        self.pending_helps.lock().unwrap().insert(hid.to_string(), json!({
                            "id": hid, "chatId": chat_id, "method": method,
                            "title": ev.get("title").cloned().unwrap_or(json!("需要你幫忙")),
                            "message": ev.get("message").cloned().unwrap_or(json!("")),
                            "options": ev.get("options").cloned().unwrap_or(json!([])),
                            "ts": util::now_ms(),
                        }));
                    }
                    self.broadcast(
                        chat_id,
                        json!({"type":"help","chatId":chat_id,"help":{
                            "id": ev["id"], "method": method,
                            "title": ev.get("title").cloned().unwrap_or(json!("需要你幫忙")),
                            "message": ev.get("message").cloned().unwrap_or(json!("")),
                            "options": ev.get("options").cloned().unwrap_or(json!([])),
                            "placeholder": ev.get("placeholder").cloned().unwrap_or(json!("")),
                            "prefill": ev.get("prefill").cloned().unwrap_or(json!("")),
                        }}),
                    );
                } else if method == "notify" {
                    self.broadcast(
                        chat_id,
                        json!({"type":"notify","message":ev.get("message").cloned().unwrap_or(json!("")),
                               "level":ev.get("notifyType").cloned().unwrap_or(json!("info"))}),
                    );
                }
            }
            "message_end" => {
                if let Some(msg) = ev.get("message") {
                    if msg.get("role").and_then(|r| r.as_str()) == Some("assistant") {
                        let mut streams = self.streams.lock().unwrap();
                        let buf = streams.entry(chat_id.to_string()).or_default();
                        if let Some(usage) = msg.get("usage") {
                            buf.usage = Some(usage.clone());
                        }
                        if buf.text.is_empty() {
                            if let Some(content) = msg.get("content").and_then(|c| c.as_array()) {
                                for block in content {
                                    if block.get("type").and_then(|t| t.as_str()) == Some("text") {
                                        if let Some(t) = block.get("text").and_then(|t| t.as_str()) {
                                            buf.text.push_str(t);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            "queue_update" => {
                let steering = ev.get("steering").cloned().unwrap_or(json!([]));
                let follow = ev.get("followUp").cloned().unwrap_or(json!([]));
                let pending = steering.as_array().map(|a| a.len()).unwrap_or(0)
                    + follow.as_array().map(|a| a.len()).unwrap_or(0);
                self.streams
                    .lock()
                    .unwrap()
                    .entry(chat_id.to_string())
                    .or_default()
                    .queue_pending = pending;
                self.broadcast(
                    chat_id,
                    json!({"type":"queue","chatId":chat_id,"steering":steering,"followUp":follow}),
                );
            }
            "compaction_start" => {
                self.broadcast(chat_id, json!({"type":"notify","message":"正在壓縮 context…","level":"info"}));
            }
            "compaction_end" => {
                self.broadcast(chat_id, json!({"type":"notify","message":"context 壓縮完成","level":"info"}));
            }
            "auto_retry_start" => {
                self.broadcast(
                    chat_id,
                    json!({"type":"notify","message":format!("暫時性錯誤，自動重試中（第 {} 次）",
                        ev.get("attempt").and_then(|a| a.as_i64()).unwrap_or(1)),"level":"warning"}),
                );
            }
            "extension_error" => {
                self.broadcast(
                    chat_id,
                    json!({"type":"error","chatId":chat_id,
                           "message":format!("extension 錯誤：{}", ev.get("error").and_then(|e| e.as_str()).unwrap_or(""))}),
                );
            }
            "agent_end" => {
                // agent_settled 才是真正結束；若舊版 Pi 沒發 settled，延遲後兜底 finalize
                let gen = self.streams.lock().unwrap().get(chat_id).map(|b| b.gen).unwrap_or(0);
                let app = self.clone();
                let cid = chat_id.to_string();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(1500));
                    let should = {
                        let streams = app.streams.lock().unwrap();
                        streams
                            .get(&cid)
                            .map(|b| b.running && b.gen == gen && b.queue_pending == 0)
                            .unwrap_or(false)
                    };
                    if should {
                        app.finalize(&cid);
                    }
                });
            }
            "agent_settled" => self.finalize(chat_id),
            "_session_closed" => {
                self.sessions.lock().unwrap().remove(chat_id);
                let running = self
                    .streams
                    .lock()
                    .unwrap()
                    .get(chat_id)
                    .map(|b| b.running)
                    .unwrap_or(false);
                if running {
                    self.broadcast(
                        chat_id,
                        json!({"type":"error","chatId":chat_id,"message":"Pi session 已結束（程序退出）。下一則訊息會重新啟動。"}),
                    );
                    self.finalize(chat_id);
                }
            }
            _ => {}
        }
    }

    fn finalize(&self, chat_id: &str) {
        let buf = {
            let mut streams = self.streams.lock().unwrap();
            match streams.get_mut(chat_id) {
                Some(b) if b.running => {
                    let taken = StreamBuf {
                        text: std::mem::take(&mut b.text),
                        steps: std::mem::take(&mut b.steps),
                        usage: b.usage.take(),
                        model: b.model.clone(),
                        running: false,
                        gen: b.gen,
                        queue_pending: 0,
                    };
                    b.running = false;
                    taken
                }
                _ => return,
            }
        };
        let msg = Msg {
            id: util::new_id("msg"),
            role: "assistant".into(),
            text: if buf.text.trim().is_empty() {
                "（agent 沒有輸出文字）".into()
            } else {
                buf.text.clone()
            },
            steps: buf.steps.clone(),
            ts: util::now_ms(),
            model: buf.model.clone(),
            usage: buf.usage.clone(),
            ..Default::default()
        };
        {
            let mut store = self.store.lock().unwrap();
            if let Some(usage) = &buf.usage {
                store.add_usage(usage);
            }
            if let Some(chat) = store.db.chats.iter_mut().find(|c| c.id == chat_id) {
                chat.messages.push(msg.clone());
                chat.updated_at = util::now_ms();
            }
            store.save();
        }
        self.broadcast(chat_id, json!({"type":"done","chatId":chat_id,"message":msg}));
        self.broadcast(chat_id, json!({"type":"running","chatId":chat_id,"running":false}));
    }

    /// 一次性任務（排程/子代理/CLI ask）：獨立 session，核准卡自動取消並記錄
    pub fn run_oneshot(self: &Arc<Self>, task: &str, mode: &str) -> Result<(String, Vec<Step>), String> {
        #[derive(Default)]
        struct Collect {
            text: String,
            steps: Vec<Step>,
            notes: Vec<String>,
        }
        let collect = Arc::new(Mutex::new(Collect::default()));
        let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
        let holder: Arc<Mutex<Option<Arc<Session>>>> = Arc::new(Mutex::new(None));
        let (c2, h2, d2) = (collect.clone(), holder.clone(), done_tx.clone());
        let cb: EventCb = Arc::new(move |ev: Value| {
            let ty = ev.get("type").and_then(|t| t.as_str()).unwrap_or("");
            match ty {
                "message_update" => {
                    if let Some(delta) = ev.get("assistantMessageEvent") {
                        if delta.get("type").and_then(|t| t.as_str()) == Some("text_delta") {
                            if let Some(t) = delta.get("delta").and_then(|d| d.as_str()) {
                                c2.lock().unwrap().text.push_str(t);
                            }
                        }
                    }
                }
                "tool_execution_start" => {
                    c2.lock().unwrap().steps.push(Step {
                        name: ev.get("toolName").and_then(|t| t.as_str()).unwrap_or("tool").into(),
                        detail: ev.get("args").map(|a| a.to_string().chars().take(300).collect()).unwrap_or_default(),
                        status: "running".into(),
                    });
                }
                "tool_execution_end" => {
                    let name = ev.get("toolName").and_then(|t| t.as_str()).unwrap_or("tool");
                    let mut c = c2.lock().unwrap();
                    if let Some(s) = c.steps.iter_mut().rev().find(|s| s.name == name && s.status == "running") {
                        s.status = if ev.get("isError").and_then(|e| e.as_bool()) == Some(true) {
                            "error".into()
                        } else {
                            "done".into()
                        };
                    }
                }
                "extension_ui_request" => {
                    let method = ev.get("method").and_then(|m| m.as_str()).unwrap_or("");
                    if ["select", "confirm", "input", "editor"].contains(&method) {
                        c2.lock().unwrap().notes.push(format!(
                            "背景任務遇到核准/決策（{}），已自動取消以免卡住，請在主對話手動處理。",
                            ev.get("title").and_then(|t| t.as_str()).unwrap_or(method)
                        ));
                        if let Some(session) = h2.lock().unwrap().as_ref() {
                            let _ = session.help_response(json!({
                                "type":"extension_ui_response",
                                "id": ev.get("id").cloned().unwrap_or(json!("")),
                                "cancelled": true
                            }));
                        }
                    }
                }
                "message_end" => {
                    if let Some(msg) = ev.get("message") {
                        if msg.get("role").and_then(|r| r.as_str()) == Some("assistant") {
                            if let Some(usage) = msg.get("usage") {
                                // usage 由呼叫端在完成後統一記帳（見下方）
                                c2.lock().unwrap().notes.push(format!("__usage__{}", usage));
                            }
                        }
                    }
                }
                "agent_settled" | "_session_closed" => {
                    let _ = d2.send(());
                }
                "agent_end" => {
                    let d3 = d2.clone();
                    std::thread::spawn(move || {
                        std::thread::sleep(Duration::from_millis(1500));
                        let _ = d3.send(());
                    });
                }
                _ => {}
            }
        });
        let session = if self.demo {
            Arc::new(Session::spawn_demo(cb, self.help_waiters.clone()))
        } else {
            let path = self.pi_info.lock().unwrap().path.clone();
            let prompt = self.store.lock().unwrap().system_prompt();
            Arc::new(Session::spawn_pi(&path, &self.home, &prompt, cb)?)
        };
        *holder.lock().unwrap() = Some(session.clone());
        let (provider, model_id, _name, _reason) = self.resolve_model(mode, task);
        if !provider.is_empty() && !self.demo {
            let _ = session.set_model(&provider, &model_id);
        }
        let thinking = self.store.lock().unwrap().db.config.thinking.clone();
        let _ = session.set_thinking(&thinking);
        session.prompt(task, &[], "prompt")?;
        let result = done_rx.recv_timeout(Duration::from_secs(900));
        session.kill();
        if result.is_err() {
            return Err("背景任務逾時（15 分鐘）".into());
        }
        let c = collect.lock().unwrap();
        let mut text = c.text.clone();
        for note in &c.notes {
            if let Some(u) = note.strip_prefix("__usage__") {
                if let Ok(usage) = serde_json::from_str::<Value>(u) {
                    let mut store = self.store.lock().unwrap();
                    store.add_usage(&usage);
                    store.save();
                }
            } else {
                text.push_str(&format!("\n\n⚠️ {}", note));
            }
        }
        if text.trim().is_empty() {
            text = "（任務完成，但 agent 沒有輸出文字）".into();
        }
        Ok((text, c.steps.clone()))
    }

    fn spawn_subagent(self: &Arc<Self>, task: String, chat_id: String) -> String {
        let id = util::new_id("sub");
        {
            let mut store = self.store.lock().unwrap();
            store.db.subagents.insert(
                0,
                Subagent {
                    id: id.clone(),
                    task: task.clone(),
                    status: "running".into(),
                    result: String::new(),
                    steps: vec![],
                    chat_id: chat_id.clone(),
                    created_at: util::now_ms(),
                    finished_at: None,
                },
            );
            store.save();
        }
        let app = self.clone();
        let sid = id.clone();
        std::thread::spawn(move || {
            let outcome = app.run_oneshot(&task, "auto");
            let (status, result, steps) = match outcome {
                Ok((text, steps)) => ("done", text, steps),
                Err(e) => ("failed", format!("子代理失敗：{}", e), vec![]),
            };
            {
                let mut store = app.store.lock().unwrap();
                if let Some(s) = store.db.subagents.iter_mut().find(|s| s.id == sid) {
                    s.status = status.into();
                    s.result = result.clone();
                    s.steps = steps;
                    s.finished_at = Some(util::now_ms());
                }
                store.db.inbox.insert(
                    0,
                    InboxItem {
                        id: util::new_id("inbox"),
                        title: format!("子代理{}：{}", if status == "done" { "完成" } else { "失敗" },
                                       task.chars().take(40).collect::<String>()),
                        body: result.clone(),
                        source: "subagent".into(),
                        read: false,
                        ts: util::now_ms(),
                    },
                );
                if !chat_id.is_empty() {
                    if let Some(chat) = store.db.chats.iter_mut().find(|c| c.id == chat_id) {
                        chat.messages.push(Msg {
                            id: util::new_id("msg"),
                            role: "system".into(),
                            text: format!("🤖 子代理回報（{}）：\n\n{}", status, result),
                            steps: vec![],
                            ts: util::now_ms(),
                            model: String::new(),
                            usage: None,
                            ..Default::default()
                        });
                        chat.updated_at = util::now_ms();
                    }
                }
                store.save();
            }
            app.broadcast("*", json!({"type":"inbox"}));
            app.broadcast(&chat_id, json!({"type":"subagent","subagent":{"id":sid,"status":status}}));
            if !chat_id.is_empty() {
                app.broadcast(&chat_id, json!({"type":"reload","chatId":chat_id}));
            }
        });
        id
    }

    fn check_missed_schedules(&self) {
        let now = util::now_ms();
        let mut store = self.store.lock().unwrap();
        let offset = store.db.config.timezone_offset_minutes;
        let mut changed = false;
        for s in store.db.schedules.iter_mut() {
            if s.enabled {
                if let Some(next) = s.next_run {
                    if next < now - 60_000 {
                        s.missed += 1;
                        changed = true;
                        if s.kind == "once" {
                            s.enabled = false;
                            s.next_run = None;
                        } else {
                            s.next_run = util::schedule_next(&s.kind, &s.expr, now, offset);
                        }
                    }
                }
            }
        }
        if changed {
            store.db.inbox.insert(
                0,
                InboxItem {
                    id: util::new_id("inbox"),
                    title: "有排程在 Meowse 未執行期間錯過".into(),
                    body: "已在排程頁標示 missed 次數；週期排程已自動排下一次，一次性排程已停用。".into(),
                    source: "scheduler".into(),
                    read: false,
                    ts: now,
                },
            );
            store.save();
        }
    }

    pub fn scheduler_loop(self: Arc<Self>) {
        loop {
            std::thread::sleep(Duration::from_secs(15));
            let now = util::now_ms();
            let due: Vec<Schedule> = {
                let store = self.store.lock().unwrap();
                store
                    .db
                    .schedules
                    .iter()
                    .filter(|s| s.enabled && s.next_run.map(|n| n <= now).unwrap_or(false))
                    .cloned()
                    .collect()
            };
            for sched in due {
                {
                    let mut running = self.sched_running.lock().unwrap();
                    if running.contains(&sched.id) {
                        continue;
                    }
                    running.push(sched.id.clone());
                }
                // 先推進 next_run，避免重複觸發
                {
                    let mut store = self.store.lock().unwrap();
                    let offset = store.db.config.timezone_offset_minutes;
                    if let Some(s) = store.db.schedules.iter_mut().find(|s| s.id == sched.id) {
                        s.last_run = Some(now);
                        if s.kind == "once" {
                            s.enabled = false;
                            s.next_run = None;
                        } else {
                            s.next_run = util::schedule_next(&s.kind, &s.expr, now, offset);
                        }
                    }
                    store.save();
                }
                let app = self.clone();
                std::thread::spawn(move || {
                    app.execute_schedule(&sched);
                    app.sched_running.lock().unwrap().retain(|x| x != &sched.id);
                });
            }
        }
    }

    fn execute_schedule(self: &Arc<Self>, sched: &Schedule) {
        let outcome = self.run_oneshot(&sched.prompt, &sched.mode);
        let (title, body) = match outcome {
            Ok((text, _)) => (sched.name.clone(), text),
            Err(e) => (format!("{}（失敗）", sched.name), format!("排程執行失敗：{}", e)),
        };
        let mut store = self.store.lock().unwrap();
        if sched.target == "inbox" {
            store.db.inbox.insert(
                0,
                InboxItem {
                    id: util::new_id("inbox"),
                    title,
                    body,
                    source: "schedule".into(),
                    read: false,
                    ts: util::now_ms(),
                },
            );
        } else {
            store.db.feed.insert(
                0,
                FeedItem {
                    id: util::new_id("feed"),
                    title,
                    body,
                    source: format!("schedule:{}", sched.name),
                    ts: util::now_ms(),
                },
            );
        }
        store.save();
        drop(store);
        self.broadcast("*", json!({"type":"inbox"}));
        self.broadcast("*", json!({"type":"notify","message":format!("排程「{}」已完成", sched.name),"level":"info"}));
    }

    fn status_json(&self) -> Value {
        let store = self.store.lock().unwrap();
        let today = util::date_key(util::now_ms(), store.db.config.timezone_offset_minutes);
        let day = store
            .db
            .usage_days
            .iter()
            .find(|d| d["date"].as_str() == Some(today.as_str()))
            .cloned()
            .unwrap_or(json!({"tokens":0,"cost":0.0,"costKnown":false}));
        let unread = store.db.inbox.iter().filter(|i| !i.read).count();
        let onboarded = store.db.config.onboarded;
        drop(store);
        json!({
            "version": VERSION,
            "demo": self.demo,
            "pi": self.pi_info.lock().unwrap().to_json(),
            "models": self.models.lock().unwrap().clone(),
            "modelsError": self.models_error.lock().unwrap().clone(),
            "routing": self.routing(),
            "onboarded": onboarded,
            "home": self.home.display().to_string(),
            "usage": {"todayTokens": day["tokens"], "todayCost": day["cost"], "costKnown": day["costKnown"]},
            "unreadInbox": unread,
            "identity": self.store.lock().unwrap().identity_json(),
            "pendingApprovals": self.pending_helps.lock().unwrap().len(),
        })
    }

    fn authorized(&self, req: &Request) -> bool {
        req.query.get("token").map(|t| t == &self.token).unwrap_or(false)
            || req.header("x-meowse-token").map(|t| t == self.token).unwrap_or(false)
    }

    pub fn handle(self: &Arc<Self>, req: Request) -> Response {
        if req.path == "/api/health" {
            return Response::json(200, &json!({"ok":true,"version":VERSION}));
        }
        if !self.authorized(&req) {
            return Response::text(
                401,
                "Meowse：需要 token。請用啟動時印出的完整 URL 開啟（?token=...）。",
            );
        }
        let seg: Vec<&str> = req.path.trim_matches('/').split('/').filter(|s| !s.is_empty()).collect();
        match (req.method.as_str(), seg.as_slice()) {
            ("GET", []) => Response::html(include_str!("../assets/index.html")),
            ("GET", ["api", "status"]) => Response::json(200, &self.status_json()),
            ("GET", ["api", "events"]) => {
                let (tx, rx) = crate::http::sse_channel();
                let chat = req.query.get("chat").cloned().unwrap_or_else(|| "*".into());
                self.subs.lock().unwrap().push((chat, tx));
                Response::Sse(rx)
            }
            _ => self.handle_api(&req, &seg),
        }
    }

    fn handle_api(self: &Arc<Self>, req: &Request, seg: &[&str]) -> Response {
        let body = req.json();
        let m = req.method.as_str();
        let err = |msg: &str| Response::json(400, &json!({"ok":false,"error":msg}));
        let ok = |v: Value| Response::json(200, &v);

        match (m, seg) {
            // ---------- 對話 ----------
            ("GET", ["api", "chats"]) => {
                let store = self.store.lock().unwrap();
                let streams = self.streams.lock().unwrap();
                let mut list: Vec<Value> = store
                    .db
                    .chats
                    .iter()
                    .map(|c| {
                        json!({"id":c.id,"title":c.title,"archived":c.archived,
                               "updatedAt":c.updated_at,"messageCount":c.messages.len(),
                               "pinned":c.pinned,"isMain":c.is_main,"hasDraft":!c.draft.is_empty(),
                               "preview":c.messages.last().map(|m| m.text.chars().take(60).collect::<String>()).unwrap_or_default(),
                               "running": streams.get(&c.id).map(|b| b.running).unwrap_or(false)})
                    })
                    .collect();
                list.sort_by(|a, b| {
                    let key = |c: &Value| (c["isMain"].as_bool().unwrap_or(false),
                                            c["pinned"].as_bool().unwrap_or(false),
                                            c["updatedAt"].as_i64().unwrap_or(0));
                    key(b).cmp(&key(a))
                });
                ok(json!(list))
            }
            ("POST", ["api", "chats"]) => {
                let mut store = self.store.lock().unwrap();
                let chat = Chat {
                    id: util::new_id("chat"),
                    title: body["title"].as_str().unwrap_or("新對話").to_string(),
                    archived: false,
                    created_at: util::now_ms(),
                    updated_at: util::now_ms(),
                    messages: vec![],
                    context_percent: 0.0,
                    draft: String::new(),
                    pinned: body["pinned"].as_bool().unwrap_or(false),
                    is_main: store.db.chats.is_empty() || body["isMain"].as_bool().unwrap_or(false),
                };
                if chat.is_main {
                    for c in store.db.chats.iter_mut() { c.is_main = false; }
                }
                store.db.chats.push(chat.clone());
                store.save();
                ok(serde_json::to_value(chat).unwrap())
            }
            ("GET", ["api", "chats", id]) => {
                let store = self.store.lock().unwrap();
                match store.db.chats.iter().find(|c| &c.id == id) {
                    Some(c) => {
                        let mut v = serde_json::to_value(c).unwrap();
                        v["running"] = json!(self
                            .streams
                            .lock()
                            .unwrap()
                            .get(*id)
                            .map(|b| b.running)
                            .unwrap_or(false));
                        ok(v)
                    }
                    None => err("找不到對話"),
                }
            }
            ("PATCH", ["api", "chats", id]) => {
                let mut store = self.store.lock().unwrap();
                if let Some(c) = store.db.chats.iter_mut().find(|c| &c.id == id) {
                    if let Some(t) = body["title"].as_str() {
                        c.title = t.to_string();
                    }
                    if let Some(a) = body["archived"].as_bool() {
                        c.archived = a;
                    }
                    if let Some(v) = body["pinned"].as_bool() {
                        c.pinned = v;
                    }
                    if let Some(v) = body["draft"].as_str() {
                        c.draft = v.chars().take(20_000).collect();
                    }
                    if body["isMain"].as_bool() == Some(true) {
                        for other in store.db.chats.iter_mut() { other.is_main = false; }
                        if let Some(c) = store.db.chats.iter_mut().find(|c| &c.id == id) {
                            c.is_main = true;
                            c.archived = false;
                        }
                    }
                    store.save();
                    ok(json!({"ok":true}))
                } else {
                    err("找不到對話")
                }
            }
            ("DELETE", ["api", "chats", id]) => {
                if let Some(s) = self.sessions.lock().unwrap().remove(*id) {
                    s.kill();
                }
                let mut store = self.store.lock().unwrap();
                store.db.chats.retain(|c| &c.id != id);
                store.save();
                ok(json!({"ok":true}))
            }
            ("POST", ["api", "chats", id, "messages"]) => self.post_message(id, &body),
            ("POST", ["api", "chats", id, "abort"]) => {
                if let Some(s) = self.sessions.lock().unwrap().get(*id) {
                    let _ = s.abort();
                }
                ok(json!({"ok":true}))
            }
            ("POST", ["api", "chats", id, "regenerate"]) => {
                let last_user = {
                    let store = self.store.lock().unwrap();
                    store
                        .db
                        .chats
                        .iter()
                        .find(|c| &c.id == id)
                        .and_then(|c| c.messages.iter().rev().find(|m| m.role == "user"))
                        .map(|m| m.text.clone())
                };
                match last_user {
                    Some(text) => self.post_message(
                        id,
                        &json!({"text":text,"mode":body["mode"].as_str().unwrap_or("auto"),"regenerate":true}),
                    ),
                    None => err("沒有可重新產生的使用者訊息"),
                }
            }
            ("POST", ["api", "chats", id, "compact"]) => {
                let session = self.sessions.lock().unwrap().get(*id).cloned();
                match session {
                    Some(s) => match s.compact() {
                        Ok(resp) => {
                            // 順便更新 context 用量
                            if let Ok(stats) = s.get_session_stats() {
                                if let Some(pct) = stats
                                    .get("data")
                                    .and_then(|d| d.get("contextUsage"))
                                    .and_then(|c| c.get("percent"))
                                    .and_then(|p| p.as_f64())
                                {
                                    let mut store = self.store.lock().unwrap();
                                    if let Some(c) = store.db.chats.iter_mut().find(|c| &c.id == id) {
                                        c.context_percent = pct;
                                    }
                                    store.save();
                                }
                            }
                            ok(json!({"ok":true,"result":resp.get("data").cloned().unwrap_or(json!(null))}))
                        }
                        Err(e) => err(&e),
                    },
                    None => err("此對話尚無 agent session（先送一則訊息）"),
                }
            }
            ("POST", ["api", "chats", id, "track"]) => {
                let text = body["text"].as_str().unwrap_or("").trim().to_string();
                if text.is_empty() {
                    return err("追蹤內容不可為空");
                }
                let mut store = self.store.lock().unwrap();
                let goal = Goal {
                    id: util::new_id("goal"),
                    title: text.chars().take(60).collect(),
                    detail: format!("來自對話 {} 的追蹤事項", id),
                    status: "active".into(),
                    logs: vec![json!({"ts":util::now_ms(),"text":"建立追蹤"})],
                    created_at: util::now_ms(),
                };
                store.db.goals.insert(0, goal.clone());
                store.save();
                ok(serde_json::to_value(goal).unwrap())
            }
            ("POST", ["api", "help"]) => {
                let chat_id = body["chatId"].as_str().unwrap_or("");
                let help_id = body["helpId"].as_str().unwrap_or("");
                let mut resp = json!({"type":"extension_ui_response","id":help_id});
                if body["cancelled"].as_bool() == Some(true) {
                    resp["cancelled"] = json!(true);
                } else if let Some(c) = body["confirmed"].as_bool() {
                    resp["confirmed"] = json!(c);
                } else if let Some(v) = body["value"].as_str() {
                    resp["value"] = json!(v);
                }
                self.pending_helps.lock().unwrap().remove(help_id);
                // DEMO waiter 優先
                if let Some(tx) = self.help_waiters.lock().unwrap().remove(help_id) {
                    let _ = tx.send(resp);
                    return ok(json!({"ok":true}));
                }
                if let Some(s) = self.sessions.lock().unwrap().get(chat_id).cloned() {
                    match s.help_response(resp) {
                        Ok(()) => ok(json!({"ok":true})),
                        Err(e) => err(&e),
                    }
                } else {
                    err("找不到對應 session（核准卡可能已逾時）")
                }
            }

            // ---------- v0.2 首頁概覽 / 搜尋 / 身分 / 反應 / 草稿 / Doctor ----------
            ("GET", ["api", "overview"]) => {
                let pending = self.pending_helps.lock().unwrap().len();
                ok(self.store.lock().unwrap().overview_json(pending))
            }
            ("GET", ["api", "search"]) => {
                let q = req.query.get("q").cloned().unwrap_or_default();
                let limit = req.query.get("limit").and_then(|v| v.parse::<usize>().ok())
                    .unwrap_or(30).min(100);
                ok(json!({"query": q, "results": self.store.lock().unwrap().search_chats(&q, limit)}))
            }
            ("GET", ["api", "identity"]) => ok(self.store.lock().unwrap().identity_json()),
            ("PUT", ["api", "identity"]) | ("POST", ["api", "identity"]) => {
                let mut store = self.store.lock().unwrap();
                match store.apply_identity(
                    body["assistantName"].as_str(),
                    body["assistantEmoji"].as_str(),
                    body["personality"].as_str(),
                    body["theme"].as_str(),
                ) {
                    Ok(()) => { store.save(); ok(store.identity_json()) }
                    Err(e) => err(&e),
                }
            }
            ("POST", ["api", "chats", id, "messages", msg_id, "reaction"]) => {
                let emoji = body["emoji"].as_str().unwrap_or("");
                let mut store = self.store.lock().unwrap();
                match store.toggle_reaction(id, msg_id, emoji) {
                    Ok(reactions) => {
                        store.save();
                        ok(json!({"ok": true, "reactions": reactions}))
                    }
                    Err(e) => err(&e),
                }
            }
            ("PUT", ["api", "chats", id, "draft"]) | ("POST", ["api", "chats", id, "draft"]) => {
                let mut store = self.store.lock().unwrap();
                if let Some(c) = store.db.chats.iter_mut().find(|c| &c.id == id) {
                    c.draft = body["draft"].as_str().unwrap_or("").chars().take(20_000).collect();
                    store.save();
                    ok(json!({"ok": true}))
                } else { err("找不到對話") }
            }
            ("POST", ["api", "inbox", "read-all"]) => {
                let mut store = self.store.lock().unwrap();
                let unread = store.mark_inbox_read(None);
                store.save();
                self.broadcast("*", json!({"type":"inbox"}));
                ok(json!({"ok": true, "unread": unread}))
            }
            ("GET", ["api", "doctor"]) => {
                // 先取出 store 資料並釋放鎖，避免 routing() 再次 lock 死結
                let (identity, unread) = {
                    let store = self.store.lock().unwrap();
                    (store.identity_json(),
                     store.db.inbox.iter().filter(|i| !i.read).count())
                };
                let ext = util::user_home().join(".pi/agent/extensions/meowse-approval.ts");
                ok(json!({
                    "version": VERSION,
                    "demo": self.demo,
                    "home": self.home.display().to_string(),
                    "homeExists": self.home.exists(),
                    "pi": self.pi_info.lock().unwrap().to_json(),
                    "modelsCount": self.models.lock().unwrap().len(),
                    "modelsError": self.models_error.lock().unwrap().clone(),
                    "routing": self.routing(),
                    "identity": identity,
                    "approvalExtensionInstalled": ext.exists(),
                    "approvalExtensionPath": ext.display().to_string(),
                    "unreadInbox": unread,
                    "pendingApprovals": self.pending_helps.lock().unwrap().len(),
                    "pendingHelps": self.pending_helps.lock().unwrap().values().cloned().collect::<Vec<_>>(),
                }))
            }
            ("POST", ["api", "feed", "generate"]) => {
                // 背景產生一則 Feed（真跑 agent；DEMO 模式為 echo 並在標題標示）
                let prompt = body["prompt"].as_str().unwrap_or(
                    "產生一則今日 Feed：讀 MEMORY.md 與最近筆記，整理值得注意的重點。沒有資料就誠實說沒有，不要捏造。"
                ).to_string();
                let app = self.clone();
                std::thread::spawn(move || {
                    let (title, body_text) = match app.run_oneshot(&prompt, "fast") {
                        Ok((text, _)) => (format!("今日 Feed{}", if app.demo { "（DEMO）" } else { "" }), text),
                        Err(e) => ("Feed 產生失敗".to_string(), format!("產生失敗：{}", e)),
                    };
                    {
                        let mut store = app.store.lock().unwrap();
                        store.db.feed.insert(0, FeedItem {
                            id: util::new_id("feed"), title, body: body_text,
                            source: "manual-generate".into(), ts: util::now_ms(),
                        });
                        store.save();
                    }
                    app.broadcast("*", json!({"type":"inbox"}));
                    app.broadcast("*", json!({"type":"notify","message":"Feed 已產生新的一則","level":"info"}));
                });
                ok(json!({"ok": true, "message": "已在背景產生 Feed，完成後會通知"}))
            }
            // ---------- 目標 ----------
            ("GET", ["api", "goals"]) => {
                ok(serde_json::to_value(&self.store.lock().unwrap().db.goals).unwrap())
            }
            ("POST", ["api", "goals"]) => {
                let mut store = self.store.lock().unwrap();
                let goal = Goal {
                    id: util::new_id("goal"),
                    title: body["title"].as_str().unwrap_or("未命名目標").into(),
                    detail: body["detail"].as_str().unwrap_or("").into(),
                    status: "active".into(),
                    logs: vec![],
                    created_at: util::now_ms(),
                };
                store.db.goals.insert(0, goal.clone());
                store.save();
                ok(serde_json::to_value(goal).unwrap())
            }
            ("PATCH", ["api", "goals", id]) => {
                let mut store = self.store.lock().unwrap();
                if let Some(g) = store.db.goals.iter_mut().find(|g| &g.id == id) {
                    if let Some(t) = body["title"].as_str() { g.title = t.into(); }
                    if let Some(d) = body["detail"].as_str() { g.detail = d.into(); }
                    if let Some(s) = body["status"].as_str() { g.status = s.into(); }
                    store.save();
                    ok(json!({"ok":true}))
                } else { err("找不到目標") }
            }
            ("DELETE", ["api", "goals", id]) => {
                let mut store = self.store.lock().unwrap();
                store.db.goals.retain(|g| &g.id != id);
                store.save();
                ok(json!({"ok":true}))
            }
            ("POST", ["api", "goals", id, "log"]) => {
                let mut store = self.store.lock().unwrap();
                if let Some(g) = store.db.goals.iter_mut().find(|g| &g.id == id) {
                    g.logs.push(json!({"ts":util::now_ms(),"text":body["text"].as_str().unwrap_or("")}));
                    store.save();
                    ok(json!({"ok":true}))
                } else { err("找不到目標") }
            }
            // ---------- 排程 ----------
            ("GET", ["api", "schedules"]) => {
                ok(serde_json::to_value(&self.store.lock().unwrap().db.schedules).unwrap())
            }
            ("POST", ["api", "schedules", "template"]) => {
                let name = body["name"].as_str().unwrap_or("");
                match schedule_template(name) {
                    Some((title, prompt, kind, expr, target, mode)) => {
                        let mut store = self.store.lock().unwrap();
                        if store.db.schedules.iter().any(|s| s.name == title) {
                            return err("此範本排程已存在");
                        }
                        let offset = store.db.config.timezone_offset_minutes;
                        let sched = Schedule {
                            id: util::new_id("sched"),
                            name: title.into(),
                            prompt: prompt.into(),
                            kind: kind.into(),
                            expr: expr.into(),
                            enabled: true,
                            target: target.into(),
                            mode: mode.into(),
                            next_run: util::schedule_next(kind, expr, util::now_ms(), offset),
                            last_run: None,
                            missed: 0,
                            created_at: util::now_ms(),
                        };
                        store.db.schedules.push(sched.clone());
                        store.save();
                        ok(serde_json::to_value(sched).unwrap())
                    }
                    None => err("未知範本"),
                }
            }
            ("POST", ["api", "schedules"]) => {
                let kind = body["kind"].as_str().unwrap_or("cron").to_string();
                let expr = body["expr"].as_str().unwrap_or("").to_string();
                let mut store = self.store.lock().unwrap();
                let offset = store.db.config.timezone_offset_minutes;
                let next = util::schedule_next(&kind, &expr, util::now_ms(), offset);
                if next.is_none() {
                    return err("排程表達式無法解析（cron 需 5 欄、interval 如 30m/2h、once 如 2026-12-21 09:00）");
                }
                let sched = Schedule {
                    id: util::new_id("sched"),
                    name: body["name"].as_str().unwrap_or("未命名排程").into(),
                    prompt: body["prompt"].as_str().unwrap_or("").into(),
                    kind,
                    expr,
                    enabled: body["enabled"].as_bool().unwrap_or(true),
                    target: body["target"].as_str().unwrap_or("feed").into(),
                    mode: body["mode"].as_str().unwrap_or("auto").into(),
                    next_run: next,
                    last_run: None,
                    missed: 0,
                    created_at: util::now_ms(),
                };
                store.db.schedules.push(sched.clone());
                store.save();
                ok(serde_json::to_value(sched).unwrap())
            }
            ("PATCH", ["api", "schedules", id]) => {
                let mut store = self.store.lock().unwrap();
                let offset = store.db.config.timezone_offset_minutes;
                if let Some(s) = store.db.schedules.iter_mut().find(|s| &s.id == id) {
                    if let Some(v) = body["name"].as_str() { s.name = v.into(); }
                    if let Some(v) = body["prompt"].as_str() { s.prompt = v.into(); }
                    if let Some(v) = body["kind"].as_str() { s.kind = v.into(); }
                    if let Some(v) = body["expr"].as_str() { s.expr = v.into(); }
                    if let Some(v) = body["enabled"].as_bool() { s.enabled = v; }
                    if let Some(v) = body["target"].as_str() { s.target = v.into(); }
                    if let Some(v) = body["mode"].as_str() { s.mode = v.into(); }
                    s.next_run = util::schedule_next(&s.kind.clone(), &s.expr.clone(), util::now_ms(), offset);
                    store.save();
                    ok(json!({"ok":true}))
                } else { err("找不到排程") }
            }
            ("DELETE", ["api", "schedules", id]) => {
                let mut store = self.store.lock().unwrap();
                store.db.schedules.retain(|s| &s.id != id);
                store.save();
                ok(json!({"ok":true}))
            }
            ("POST", ["api", "schedules", id, "run"]) => {
                let sched = self
                    .store
                    .lock()
                    .unwrap()
                    .db
                    .schedules
                    .iter()
                    .find(|s| &s.id == id)
                    .cloned();
                match sched {
                    Some(s) => {
                        let app = self.clone();
                        std::thread::spawn(move || app.execute_schedule(&s));
                        ok(json!({"ok":true,"message":"已在背景執行，完成後進 Feed/Inbox"}))
                    }
                    None => err("找不到排程"),
                }
            }
            // ---------- Feed / Ideas / Inbox ----------
            ("GET", ["api", "feed"]) => ok(serde_json::to_value(&self.store.lock().unwrap().db.feed).unwrap()),
            ("POST", ["api", "feed"]) => {
                let mut store = self.store.lock().unwrap();
                let item = FeedItem {
                    id: util::new_id("feed"),
                    title: body["title"].as_str().unwrap_or("").into(),
                    body: body["body"].as_str().unwrap_or("").into(),
                    source: "manual".into(),
                    ts: util::now_ms(),
                };
                store.db.feed.insert(0, item.clone());
                store.save();
                ok(serde_json::to_value(item).unwrap())
            }
            ("DELETE", ["api", "feed", id]) => {
                let mut store = self.store.lock().unwrap();
                store.db.feed.retain(|f| &f.id != id);
                store.save();
                ok(json!({"ok":true}))
            }
            ("GET", ["api", "ideas"]) => ok(serde_json::to_value(&self.store.lock().unwrap().db.ideas).unwrap()),
            ("POST", ["api", "ideas"]) => {
                let mut store = self.store.lock().unwrap();
                let item = Idea {
                    id: util::new_id("idea"),
                    title: body["title"].as_str().unwrap_or("").into(),
                    body: body["body"].as_str().unwrap_or("").into(),
                    status: "open".into(),
                    ts: util::now_ms(),
                };
                store.db.ideas.insert(0, item.clone());
                store.save();
                ok(serde_json::to_value(item).unwrap())
            }
            ("PATCH", ["api", "ideas", id]) => {
                let mut store = self.store.lock().unwrap();
                if let Some(i) = store.db.ideas.iter_mut().find(|i| &i.id == id) {
                    if let Some(s) = body["status"].as_str() { i.status = s.into(); }
                    store.save();
                    ok(json!({"ok":true}))
                } else { err("找不到 idea") }
            }
            ("DELETE", ["api", "ideas", id]) => {
                let mut store = self.store.lock().unwrap();
                store.db.ideas.retain(|i| &i.id != id);
                store.save();
                ok(json!({"ok":true}))
            }
            ("POST", ["api", "ideas", id, "run"]) => {
                let idea = {
                    let mut store = self.store.lock().unwrap();
                    let found = store.db.ideas.iter_mut().find(|i| &i.id == id).map(|i| {
                        i.status = "done".into();
                        (i.title.clone(), i.body.clone())
                    });
                    store.save();
                    found
                };
                match idea {
                    Some((title, body_text)) => {
                        let task = format!("執行這個想法：{}\n\n{}", title, body_text);
                        let sid = self.spawn_subagent(task, String::new());
                        ok(json!({"ok":true,"subagentId":sid}))
                    }
                    None => err("找不到 idea"),
                }
            }
            ("GET", ["api", "inbox"]) => ok(serde_json::to_value(&self.store.lock().unwrap().db.inbox).unwrap()),
            ("PATCH", ["api", "inbox", id]) => {
                let mut store = self.store.lock().unwrap();
                if let Some(i) = store.db.inbox.iter_mut().find(|i| &i.id == id) {
                    if let Some(r) = body["read"].as_bool() { i.read = r; }
                    store.save();
                    ok(json!({"ok":true}))
                } else { err("找不到 inbox 項目") }
            }
            ("DELETE", ["api", "inbox", id]) => {
                let mut store = self.store.lock().unwrap();
                store.db.inbox.retain(|i| &i.id != id);
                store.save();
                ok(json!({"ok":true}))
            }
            // ---------- 子代理 ----------
            ("GET", ["api", "subagents"]) => {
                ok(serde_json::to_value(&self.store.lock().unwrap().db.subagents).unwrap())
            }
            ("POST", ["api", "subagents"]) => {
                let task = body["task"].as_str().unwrap_or("").trim().to_string();
                if task.is_empty() {
                    return err("任務不可為空");
                }
                let sid = self.spawn_subagent(task, body["chatId"].as_str().unwrap_or("").into());
                ok(json!({"ok":true,"id":sid}))
            }
            // ---------- 成果庫 ----------
            ("GET", ["api", "spaces"]) => ok(json!(self.list_spaces())),
            ("GET", ["api", "spaces", "file"]) => {
                let rel = req.query.get("path").cloned().unwrap_or_default();
                let store = self.store.lock().unwrap();
                match store.safe_path(&rel) {
                    Some(p) if p.is_file() => {
                        let data = fs::read(&p).unwrap_or_default();
                        let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
                        let ct = match ext.as_str() {
                            "html" | "htm" => "text/html; charset=utf-8",
                            "md" | "txt" | "json" | "csv" | "log" => "text/plain; charset=utf-8",
                            "png" => "image/png",
                            "jpg" | "jpeg" => "image/jpeg",
                            "gif" => "image/gif",
                            "svg" => "image/svg+xml",
                            "pdf" => "application/pdf",
                            _ => "application/octet-stream",
                        };
                        let mut headers = vec![];
                        if req.query.get("download").map(|d| d == "1").unwrap_or(false) {
                            headers.push((
                                "Content-Disposition".into(),
                                format!("attachment; filename=\"{}\"", p.file_name().unwrap_or_default().to_string_lossy()),
                            ));
                        }
                        Response::Bytes {
                            status: 200,
                            content_type: ct.into(),
                            body: data,
                            extra_headers: headers,
                        }
                    }
                    _ => err("檔案不存在或路徑不合法"),
                }
            }
            // ---------- 記憶 ----------
            ("GET", ["api", "memory", "files"]) => {
                ok(json!(self.store.lock().unwrap().memory_files()))
            }
            ("GET", ["api", "memory", "file"]) => {
                let rel = req.query.get("path").cloned().unwrap_or_default();
                let store = self.store.lock().unwrap();
                match store.safe_path(&rel) {
                    Some(p) => match fs::read_to_string(&p) {
                        Ok(c) => ok(json!({"path":rel,"content":c})),
                        Err(_) => err("讀不到檔案"),
                    },
                    None => err("路徑不合法"),
                }
            }
            ("PUT", ["api", "memory", "file"]) => {
                let rel = body["path"].as_str().unwrap_or("").to_string();
                let store = self.store.lock().unwrap();
                match store.safe_path(&rel) {
                    Some(p) => {
                        match util::atomic_write(&p, body["content"].as_str().unwrap_or("").as_bytes()) {
                            Ok(()) => ok(json!({"ok":true})),
                            Err(e) => err(&e.to_string()),
                        }
                    }
                    None => err("路徑不合法"),
                }
            }
            ("GET", ["api", "memory", "search"]) => {
                let q = req.query.get("q").cloned().unwrap_or_default();
                if q.trim().is_empty() {
                    return ok(json!([]));
                }
                ok(json!(self.store.lock().unwrap().memory_search(&q)))
            }
            // ---------- Skills / Connectors / 設定 ----------
            ("GET", ["api", "skills"]) => ok(json!(self.list_skills())),
            ("GET", ["api", "connectors"]) => {
                let store = self.store.lock().unwrap();
                ok(json!(store.db.connectors.iter().map(mask_value).collect::<Vec<_>>()))
            }
            ("PUT", ["api", "connectors"]) => {
                let mut store = self.store.lock().unwrap();
                if let Some(list) = body["connectors"].as_array() {
                    store.db.connectors = list.clone();
                    store.save();
                    ok(json!({"ok":true}))
                } else {
                    err("格式錯誤")
                }
            }
            ("GET", ["api", "config"]) => {
                let cfg = self.store.lock().unwrap().db.config.clone();
                ok(json!({
                    "deepPattern": cfg.deep_pattern, "fastPattern": cfg.fast_pattern,
                    "thinking": cfg.thinking, "timezoneOffsetMinutes": cfg.timezone_offset_minutes,
                    "piPath": cfg.pi_path, "onboarded": cfg.onboarded, "port": cfg.port,
                    "assistantName": cfg.assistant_name, "assistantEmoji": cfg.assistant_emoji,
                    "personality": cfg.personality, "theme": cfg.theme,
                }))
            }
            ("PUT", ["api", "config"]) | ("POST", ["api", "onboarding"]) => {
                {
                    let mut store = self.store.lock().unwrap();
                    {
                        let cfg = &mut store.db.config;
                        if let Some(v) = body["deepPattern"].as_str() { cfg.deep_pattern = v.into(); }
                        if let Some(v) = body["fastPattern"].as_str() { cfg.fast_pattern = v.into(); }
                        if let Some(v) = body["thinking"].as_str() { cfg.thinking = v.into(); }
                        if let Some(v) = body["timezoneOffsetMinutes"].as_i64() { cfg.timezone_offset_minutes = v; }
                        if let Some(v) = body["piPath"].as_str() { cfg.pi_path = v.into(); }
                        if seg == ["api", "onboarding"] {
                            cfg.onboarded = true;
                        }
                    }
                    // 身分欄位走同一套驗證（錯誤時忽略該欄位，細節由 /api/identity 回報）
                    let _ = store.apply_identity(
                        body["assistantName"].as_str(), body["assistantEmoji"].as_str(),
                        body["personality"].as_str(), body["theme"].as_str(),
                    );
                    store.save();
                }
                // piPath 可能變了，重新偵測
                let pi_path = self.store.lock().unwrap().db.config.pi_path.clone();
                *self.pi_info.lock().unwrap() = pi::find_pi(&pi_path);
                ok(self.status_json())
            }
            ("GET", ["api", "usage"]) => {
                let store = self.store.lock().unwrap();
                let total_tokens: i64 = store.db.usage_days.iter().map(|d| d["tokens"].as_i64().unwrap_or(0)).sum();
                let total_cost: f64 = store.db.usage_days.iter().map(|d| d["cost"].as_f64().unwrap_or(0.0)).sum();
                let cost_known = store.db.usage_days.iter().any(|d| d["costKnown"].as_bool() == Some(true));
                ok(json!({
                    "days": store.db.usage_days, "routes": store.db.routes,
                    "totalTokens": total_tokens, "totalCost": total_cost, "costKnown": cost_known,
                }))
            }
            // ---------- 匯出 / 匯入 ----------
            ("POST", ["api", "export"]) => match self.export_json() {
                Ok(content) => ok(json!({
                    "filename": format!("meowse-backup-{}.json", util::date_key(util::now_ms(), 480)),
                    "content": content,
                })),
                Err(e) => err(&e),
            },
            ("POST", ["api", "import"]) => {
                let content = body["content"].as_str().unwrap_or("");
                match self.import_json(content) {
                    Ok(()) => ok(json!({"ok":true})),
                    Err(e) => err(&e),
                }
            }
            _ => Response::json(404, &json!({"ok":false,"error":"找不到此 API"})),
        }
    }

    fn post_message(self: &Arc<Self>, chat_id: &str, body: &Value) -> Response {
        let text = body["text"].as_str().unwrap_or("").trim().to_string();
        let mode = body["mode"].as_str().unwrap_or("auto").to_string();
        let behavior = body["behavior"].as_str().unwrap_or("prompt").to_string();
        if text.is_empty() && body["images"].as_array().map(|a| a.is_empty()).unwrap_or(true) {
            return Response::json(400, &json!({"ok":false,"error":"訊息不可為空"}));
        }
        // 檔案附件：存 workspace/uploads，把路徑附在 prompt
        let mut prompt_text = text.clone();
        if let Some(files) = body["files"].as_array() {
            for f in files {
                let name = f["name"].as_str().unwrap_or("attachment.txt");
                let safe: String = name.chars().filter(|c| c.is_alphanumeric() || "._-".contains(*c)).collect();
                let rel = format!("workspace/uploads/{}-{}", util::now_ms(), safe);
                let path = self.home.join(&rel);
                let _ = util::atomic_write(&path, f["text"].as_str().unwrap_or("").as_bytes());
                prompt_text.push_str(&format!("\n\n[附件檔案：{}（請用檔案工具讀取）]", path.display()));
            }
        }
        let images: Vec<Value> = body["images"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|img| {
                        json!({"type":"image","data":img["data"],"mimeType":img["mimeType"].as_str().unwrap_or("image/png")})
                    })
                    .collect()
            })
            .unwrap_or_default();

        let running = self
            .streams
            .lock()
            .unwrap()
            .get(chat_id)
            .map(|b| b.running)
            .unwrap_or(false);

        // 記錄使用者訊息（regenerate 不重複記）
        if body["regenerate"].as_bool() != Some(true) {
            let mut store = self.store.lock().unwrap();
            if let Some(chat) = store.db.chats.iter_mut().find(|c| c.id == chat_id) {
                let prefix = match behavior.as_str() {
                    "steer" => "↪ 插話：",
                    "followUp" => "⏭ 排隊：",
                    _ => "",
                };
                chat.messages.push(Msg {
                    id: util::new_id("msg"),
                    role: "user".into(),
                    text: format!("{}{}", prefix, text),
                    steps: vec![],
                    ts: util::now_ms(),
                    model: String::new(),
                    usage: None,
                    reactions: vec![],
                    reply_to: body["replyTo"].as_str().unwrap_or("").to_string(),
                    reply_quote: body["replyQuote"].as_str().unwrap_or("")
                        .chars().take(300).collect(),
                });
                chat.draft.clear();
                if chat.title == "新對話" && chat.messages.len() <= 2 {
                    chat.title = text.chars().take(30).collect();
                }
                chat.updated_at = util::now_ms();
            } else {
                return Response::json(404, &json!({"ok":false,"error":"找不到對話"}));
            }
            store.save();
        }

        let session = match self.ensure_session(chat_id) {
            Ok(s) => s,
            Err(e) => {
                return Response::json(
                    500,
                    &json!({"ok":false,"error":format!("無法啟動 agent：{}。請檢查 Pi 安裝（meowse doctor）。", e)}),
                )
            }
        };

        if running && behavior == "steer" {
            return match session.steer(&prompt_text) {
                Ok(()) => Response::json(200, &json!({"ok":true,"routed":"steer 已排入"})),
                Err(e) => Response::json(500, &json!({"ok":false,"error":e})),
            };
        }
        if running && behavior == "followUp" {
            return match session.follow_up(&prompt_text) {
                Ok(()) => Response::json(200, &json!({"ok":true,"routed":"follow-up 已排入佇列"})),
                Err(e) => Response::json(500, &json!({"ok":false,"error":e})),
            };
        }

        // 模型路由
        let (provider, model_id, model_name, reason) = self.resolve_model(&mode, &text);
        if !provider.is_empty() && !self.demo {
            if let Err(e) = session.set_model(&provider, &model_id) {
                self.broadcast(
                    chat_id,
                    json!({"type":"notify","message":format!("切換模型失敗（{}），沿用目前模型", e),"level":"warning"}),
                );
            }
        }
        let thinking = body["thinking"].as_str()
            .filter(|t| ["off","minimal","low","medium","high","xhigh","max"].contains(t))
            .map(|t| t.to_string())
            .unwrap_or_else(|| self.store.lock().unwrap().db.config.thinking.clone());
        let _ = session.set_thinking(&thinking);
        {
            let mut store = self.store.lock().unwrap();
            store.db.routes.insert(
                0,
                json!({"ts":util::now_ms(),"chatId":chat_id,"mode":mode,
                       "model":format!("{}/{}", provider, model_id),"reason":reason}),
            );
            store.db.routes.truncate(100);
            store.save();
        }
        {
            let mut streams = self.streams.lock().unwrap();
            let buf = streams.entry(chat_id.to_string()).or_default();
            buf.model = if self.demo {
                format!("{}（DEMO）", model_name)
            } else {
                model_name.clone()
            };
            buf.running = true;
        }
        match session.prompt(&prompt_text, &images, "prompt") {
            Ok(()) => Response::json(
                200,
                &json!({"ok":true,"routed":format!("{}（{}）", model_name, reason)}),
            ),
            Err(e) => {
                self.streams
                    .lock()
                    .unwrap()
                    .entry(chat_id.to_string())
                    .or_default()
                    .running = false;
                Response::json(500, &json!({"ok":false,"error":e}))
            }
        }
    }

    fn list_spaces(&self) -> Vec<Value> {
        let mut out = Vec::new();
        fn walk(home: &PathBuf, dir: &PathBuf, out: &mut Vec<Value>, depth: u32) {
            if depth > 3 {
                return;
            }
            if let Ok(rd) = fs::read_dir(dir) {
                for e in rd.flatten() {
                    let p = e.path();
                    if p.is_dir() {
                        walk(home, &p, out, depth + 1);
                    } else if let (Ok(rel), Ok(m)) = (p.strip_prefix(home), fs::metadata(&p)) {
                        let ext = p.extension().and_then(|x| x.to_str()).unwrap_or("").to_lowercase();
                        out.push(json!({
                            "name": p.file_name().unwrap_or_default().to_string_lossy(),
                            "path": rel.to_string_lossy().replace('\\', "/"),
                            "size": m.len(),
                            "mtime": m.modified().ok()
                                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                                .map(|d| d.as_millis() as i64).unwrap_or(0),
                            "kind": ext,
                        }));
                    }
                }
            }
        }
        walk(&self.home, &self.home.join("workspace/spaces"), &mut out, 0);
        walk(&self.home, &self.home.join("workspace/library"), &mut out, 0);
        out.sort_by_key(|f| -f["mtime"].as_i64().unwrap_or(0));
        out
    }

    fn list_skills(&self) -> Vec<Value> {
        let mut out = Vec::new();
        let dirs = [
            (self.home.join("skills"), "meowse"),
            (util::user_home().join(".pi/agent/skills"), "pi"),
        ];
        for (dir, source) in dirs {
            if let Ok(rd) = fs::read_dir(&dir) {
                for e in rd.flatten() {
                    let p = e.path();
                    let skill_md = if p.is_dir() { p.join("SKILL.md") } else { p.clone() };
                    if skill_md.file_name().map(|n| n == "SKILL.md").unwrap_or(false) && skill_md.is_file() {
                        let content = fs::read_to_string(&skill_md).unwrap_or_default();
                        let (name, desc) = parse_skill_frontmatter(&content);
                        out.push(json!({
                            "name": if name.is_empty() {
                                p.file_name().unwrap_or_default().to_string_lossy().to_string()
                            } else { name },
                            "description": desc,
                            "path": skill_md.display().to_string(),
                            "source": source,
                        }));
                    }
                }
            }
        }
        out
    }

    pub fn export_json(&self) -> Result<String, String> {
        let store = self.store.lock().unwrap();
        let mut memory = serde_json::Map::new();
        for f in store.memory_files() {
            let rel = f["path"].as_str().unwrap_or("").to_string();
            if let Ok(c) = fs::read_to_string(self.home.join(&rel)) {
                memory.insert(rel, json!(c));
            }
        }
        let v = json!({
            "app": "meowse", "version": VERSION, "exportedAt": util::now_ms(),
            "db": serde_json::to_value(&store.db).map_err(|e| e.to_string())?,
            "memory": memory,
        });
        serde_json::to_string_pretty(&v).map_err(|e| e.to_string())
    }

    pub fn import_json(&self, content: &str) -> Result<(), String> {
        let v: Value = serde_json::from_str(content).map_err(|e| format!("備份檔解析失敗：{}", e))?;
        if v["app"].as_str() != Some("meowse") {
            return Err("這不是 Meowse 備份檔".into());
        }
        // 先備份現況
        let backup = self.export_json()?;
        let _ = util::atomic_write(
            &self.home.join(format!("backup-before-import-{}.json", util::now_ms())),
            backup.as_bytes(),
        );
        let db: Db = serde_json::from_value(v["db"].clone()).map_err(|e| e.to_string())?;
        {
            let mut store = self.store.lock().unwrap();
            store.db = db;
            store.save();
        }
        if let Some(memory) = v["memory"].as_object() {
            let store = self.store.lock().unwrap();
            for (rel, c) in memory {
                if let (Some(p), Some(text)) = (store.safe_path(rel), c.as_str()) {
                    let _ = util::atomic_write(&p, text.as_bytes());
                }
            }
        }
        Ok(())
    }
}

fn parse_skill_frontmatter(content: &str) -> (String, String) {
    let mut name = String::new();
    let mut desc = String::new();
    if content.starts_with("---") {
        for line in content.lines().skip(1) {
            if line.trim() == "---" {
                break;
            }
            if let Some(v) = line.strip_prefix("name:") {
                name = v.trim().trim_matches('"').to_string();
            }
            if let Some(v) = line.strip_prefix("description:") {
                desc = v.trim().trim_matches('"').to_string();
            }
        }
    }
    (name, desc)
}

/// 遮罩疑似密鑰欄位（key/token/secret/password）再回給 UI
fn mask_value(v: &Value) -> Value {
    match v {
        Value::Object(map) => {
            let mut out = serde_json::Map::new();
            for (k, val) in map {
                let lk = k.to_lowercase();
                if (lk.contains("key") || lk.contains("token") || lk.contains("secret") || lk.contains("password"))
                    && val.as_str().map(|s| !s.is_empty()).unwrap_or(false)
                {
                    out.insert(k.clone(), json!("••••••（已遮罩）"));
                } else {
                    out.insert(k.clone(), mask_value(val));
                }
            }
            Value::Object(out)
        }
        Value::Array(a) => Value::Array(a.iter().map(mask_value).collect()),
        other => other.clone(),
    }
}

/// 內建排程範本：(名稱, prompt, kind, expr, target, mode)
fn schedule_template(name: &str) -> Option<(&'static str, &'static str, &'static str, &'static str, &'static str, &'static str)> {
    match name {
        "morning-brief" => Some((
            "每日晨報",
            "產生今日晨報：讀 MEMORY.md 與 memory/ 最近筆記，整理今日重點、待辦、目標進度，輸出到 Feed。沒有資料就誠實說沒有，不要捏造。",
            "cron", "30 8 * * *", "feed", "fast",
        )),
        "patrol-morning" => Some((
            "主動巡視（早）",
            "巡視：檢查目標與追蹤事項有沒有逾期或需要提醒的，有才寫進 Inbox，沒有就簡短回報一切正常。",
            "cron", "0 9 * * *", "inbox", "fast",
        )),
        "patrol-noon" => Some((
            "主動巡視（午）",
            "巡視：檢查今日待辦進度與未讀事項，有需要使用者處理的寫進 Inbox。",
            "cron", "30 12 * * *", "inbox", "fast",
        )),
        "patrol-evening" => Some((
            "主動巡視（晚）",
            "巡視：整理今日完成事項與明日預備，寫進 Inbox。",
            "cron", "30 21 * * *", "inbox", "fast",
        )),
        "weekly-review" => Some((
            "每週回顧",
            "產生本週回顧：目標進度、完成事項、記憶新增、下週重點，輸出到 Feed。",
            "cron", "0 20 * * 0", "feed", "deep",
        )),
        "memory-tidy" => Some((
            "記憶整理",
            "整理記憶：讀 MEMORY.md 與 memory/ 筆記，去重、把過時資訊標記、重要事實提升到 MEMORY.md。修改前先列出計畫，密鑰絕不寫入。",
            "cron", "0 22 * * 0", "inbox", "deep",
        )),
        _ => None,
    }
}
