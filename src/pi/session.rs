//! Phase5：pi RPC session（自 pi.rs 逐字搬移，行為不變）。
use crate::effects;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Stdio};
use std::sync::mpsc::{channel, Sender};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::util;
use crate::util::LockExt;
use super::discover::pi_command;

/// JSONL framing：只以 LF(\n) 切分，U+2028/U+2029 是 JSON 字串內合法字元，不可切。
/// 回傳 (完整紀錄, 剩餘未完成部分)
pub fn split_records(buf: &str) -> (Vec<String>, String) {
let mut records = Vec::new();
let mut rest = buf;
while let Some(idx) = rest.find('\n') {
let mut line = &rest[..idx];
if line.ends_with('\r') {
line = &line[..line.len() - 1];
}
if!line.trim().is_empty() {
records.push(line.to_string());
}
rest = &rest[idx + 1..];
}
(records, rest.to_string())
}

pub type EventCb = Arc<dyn Fn(Value) + Send + Sync>;
pub(crate) type HelpWaiters = Arc<Mutex<HashMap<String, Sender<Value>>>>;

enum Backend {
Pi {
stdin: Mutex<ChildStdin>,
pending: Arc<Mutex<HashMap<String, Sender<Value>>>>,
/// Option：kill 時取出所有權 wait 回收，避免 zombie（v0.8）。
/// Arc 與 reader 執行緒共享：Pi 自行結束時 reader EOF 後 wait 回收。
child: Arc<Mutex<Option<Child>>>,
},
Demo {
waiters: HelpWaiters,
cb: EventCb,
},
}

pub struct Session {
backend: Backend,
pub is_demo: bool,
/// v0.8 生命週期：最後活動（prompt/事件）、目前模型（set_model 跳過）、存活旗標
last_activity_ms: Arc<AtomicI64>,
last_model: Mutex<Option<(String, String)>>,
model_skips: AtomicU64,
alive: Arc<AtomicBool>,
/// v0.15：agent 執行中（agent_start..agent_end），LRU/閒置回收不淘汰
busy: Arc<AtomicBool>,
}


/// Phase5：spawn_pi_env reader 迴圈抽出（closure 本體逐字搬移）
fn pi_reader_loop(stdout: std::process::ChildStdout, pending2: Arc<Mutex<HashMap<String, Sender<Value>>>>, activity2: Arc<AtomicI64>, alive2: Arc<AtomicBool>, busy2: Arc<AtomicBool>, cb: EventCb, child_for_reader: Arc<Mutex<Option<Child>>>) {
let mut reader = BufReader::new(stdout);
loop {
let mut raw: Vec<u8> = Vec::new();
match reader.by_ref().take(16 * 1024 * 1024).read_until(b'\n', &mut raw) {
Ok(0) => break, // EOF
Ok(_) => {}
Err(_) => break,
}
// 只以 LF 切分（read_until 已保證）；U+2028 不會被切開
let line = String::from_utf8_lossy(&raw);
let line = line.trim_end_matches(['\n', '\r']);
if line.trim().is_empty() {
continue;
}
let v: Value = match serde_json::from_str(line) {
Ok(v) => v,
Err(_) => continue,
};
if v.get("type").and_then(|t| t.as_str()) == Some("response") {
if let Some(id) = v.get("id").and_then(|i| i.as_str()) {
if let Some(tx) = pending2.lock_recover().remove(id) {
let _ = tx.send(v);
continue;
}
}
}
activity2.store(util::now_ms(), Ordering::SeqCst);
match v.get("type").and_then(|t| t.as_str()) {
Some("agent_start") => busy2.store(true, Ordering::SeqCst),
Some("agent_end") => busy2.store(false, Ordering::SeqCst),
_ => {}
}
cb(v);
}
// EOF：排空 pending，等待中的 request 立刻得到錯誤而非等逾時
alive2.store(false, Ordering::SeqCst);
busy2.store(false, Ordering::SeqCst);
{
let mut waiters = pending2.lock_recover();
for (_, tx) in waiters.drain() {
let _ = tx.send(json!({"type":"response","success":false,"error":"Pi session 已結束"}));
}
}
cb(json!({"type":"_session_closed"}));
// Pi 自行結束（或 stdin 關閉後退出）：wait 回收，不留 zombie。
// kill() 路徑已先取出 child，這裡拿到 None 不重複 wait。
if let Some(mut c) = child_for_reader.lock_recover().take() {
let _ = c.wait();
}
}

impl Session {
/// 啟動真 Pi RPC session
pub fn spawn_pi(
pi_path: &str,
home: &Path,
system_prompt: &str,
cb: EventCb,
) -> Result<Session, String> {
Self::spawn_pi_env(pi_path, home, system_prompt, cb, &[])
}

/// spawn_pi + 額外環境變數（Meowse MCP extension 用 MEOWSE_API/TOKEN/CHAT_ID）
pub(crate) fn spawn_pi_env(
pi_path: &str,
home: &Path,
system_prompt: &str,
cb: EventCb,
envs: &[(String, String)],
) -> Result<Session, String> {
let _ = effects::ensure_dir_all(home.join("workspace"));
let _ = effects::ensure_dir_all(home.join("pi-sessions"));
let session_dir = home.join("pi-sessions");
let session_dir_s = session_dir.display().to_string();
let mut cmd = pi_command(pi_path, &["--mode", "rpc", "--append-system-prompt", system_prompt, "--session-dir", &session_dir_s]);
cmd.current_dir(home.join("workspace"))
.stdin(Stdio::piped())
.stdout(Stdio::piped())
.stderr(Stdio::piped());
for (k, v) in envs {
cmd.env(k, v);
}
crate::v15::configure_child_tree_with_flags(&mut cmd, crate::v15::TreeMode::ProcessGroup, util::CREATE_NO_WINDOW);
let mut child = effects::spawn_child(&mut cmd)
.map_err(|e| format!("啟動 Pi 失敗（{}）：{}", pi_path, e))?;
let stdin = child.stdin.take().ok_or("無法取得 Pi stdin")?;
let stdout = child.stdout.take().ok_or("無法取得 Pi stdout")?;
if let Some(mut stderr) = child.stderr.take() {
effects::spawn_thread(move || {
let mut s = String::new();
let _ = stderr.by_ref().take(64 * 1024).read_to_string(&mut s);
// v0.21.2 soak：持續 drain 丟棄，pipe 不塞滿假死 Pi
let mut sink = [0u8; 8192];
loop {
    match stderr.read(&mut sink) { Ok(0) | Err(_) => break, Ok(_) => {} }
}
if!s.trim().is_empty() {
effects::log!("[pi stderr] {}", s.trim().chars().take(2000).collect::<String>());
}
});
}
let child = Arc::new(Mutex::new(Some(child)));
let child_for_reader = child.clone();
let pending: Arc<Mutex<HashMap<String, Sender<Value>>>> =
Arc::new(Mutex::new(HashMap::new()));
let pending2 = pending.clone();
let last_activity_ms = Arc::new(AtomicI64::new(util::now_ms()));
let activity2 = last_activity_ms.clone();
let alive = Arc::new(AtomicBool::new(true));
let alive2 = alive.clone();
let busy = Arc::new(AtomicBool::new(false));
let busy2 = busy.clone();
effects::spawn_thread(move || pi_reader_loop(stdout, pending2, activity2, alive2, busy2, cb, child_for_reader));
Ok(Session {
backend: Backend::Pi {
stdin: Mutex::new(stdin),
pending,
child,
},
is_demo: false,
last_activity_ms,
last_model: Mutex::new(None),
model_skips: AtomicU64::new(0),
alive,
busy,
})
}

pub fn spawn_demo(cb: EventCb, waiters: HelpWaiters) -> Session {
Session {
backend: Backend::Demo { waiters, cb},
is_demo: true,
last_activity_ms: Arc::new(AtomicI64::new(util::now_ms())),
last_model: Mutex::new(None),
model_skips: AtomicU64::new(0),
alive: Arc::new(AtomicBool::new(true)),
busy: Arc::new(AtomicBool::new(false)),
}
}

/// v0.8：最後活動時間（epoch ms），LRU/閒置回收判斷用
fn last_activity_ms(&self) -> i64 {
self.last_activity_ms.load(Ordering::SeqCst)
}
fn is_busy(&self) -> bool { self.busy.load(Ordering::SeqCst) }
#[allow(dead_code)] // Phase3 窄化後顯露：保留供平台/未來呼叫，行為不變
fn set_busy(&self, b: bool) { self.busy.store(b, Ordering::SeqCst); }
pub(crate) fn idle_ms(&self, now_ms: i64) -> i64 {
now_ms - self.last_activity_ms()
}
fn touch(&self) {
self.last_activity_ms.store(util::now_ms(), Ordering::SeqCst);
}
/// 程序是否仍存活（demo 恆 true；kill 後或 Pi 自行結束為 false）
pub fn is_alive(&self) -> bool {
if self.is_demo {
return self.alive.load(Ordering::SeqCst);
}
if !self.alive.load(Ordering::SeqCst) {
return false;
}
if let Backend::Pi { child, .. } = &self.backend {
let mut guard = child.lock_recover();
match guard.as_mut() {
Some(c) => match c.try_wait() {
Ok(Some(_)) => {
self.alive.store(false, Ordering::SeqCst);
false
}
Ok(None) => true,
Err(_) => false,
},
None => false,
}
} else {
false
}
}
pub fn child_pid(&self) -> Option<u32> {
if let Backend::Pi { child, .. } = &self.backend {
child.lock_recover().as_ref().map(|c| c.id())
} else {
None
}
}
/// set_model 同模型跳過次數（診斷/測試用）
pub fn model_skips(&self) -> u64 {
self.model_skips.load(Ordering::SeqCst)
}

fn write_line(&self, v: &Value) -> Result<(), String> {
match &self.backend {
Backend::Pi { stdin,..} => {
let mut w = stdin.lock_recover();
writeln!(w, "{}", v.to_string()).map_err(|e| format!("寫入 Pi stdin 失敗：{}", e))?;
w.flush().map_err(|e| e.to_string())
}
Backend::Demo {..} => Ok(()),
}
}

/// 送指令並等 response（demo 直接回成功）
pub fn request(&self, mut cmd: Value, timeout: Duration) -> Result<Value, String> {
self.touch();
match &self.backend {
Backend::Demo {..} => Ok(json!({"type":"response","success":true,"data":{}})),
Backend::Pi { pending,..} => {
let id = util::new_id("req");
cmd["id"] = json!(id);
let (tx, rx) = channel();
pending.lock_recover().insert(id.clone(), tx);
self.write_line(&cmd)?;
match rx.recv_timeout(timeout) {
Ok(v) => Ok(v),
Err(_) => {
pending.lock_recover().remove(&id);
Err(format!(
"Pi 指令 {} 逾時（{} 秒無回應）",
cmd.get("type").and_then(|t| t.as_str()).unwrap_or("?"),
timeout.as_secs()
))
}
}
}
}
}

pub(crate) fn fire(&self, cmd: Value) -> Result<(), String> {
self.touch();
self.write_line(&cmd)
}

pub fn prompt(&self, text: &str, images: &[Value], behavior: &str) -> Result<(), String> {
self.touch();
self.busy.store(true, Ordering::SeqCst);
match &self.backend {
Backend::Pi {..} => {
let mut cmd = json!({"type":"prompt","message":text});
if!images.is_empty() {
cmd["images"] = json!(images);
}
if behavior == "steer" || behavior == "followUp" {
cmd["streamingBehavior"] = json!(behavior);
}
let resp = self.request(cmd, Duration::from_secs(30))?;
if resp.get("success").and_then(|s| s.as_bool()) == Some(false) {
return Err(resp
.get("error")
.and_then(|e| e.as_str())
.unwrap_or("Pi 拒絕 prompt")
.to_string());
}
Ok(())
}
Backend::Demo { cb, waiters} => {
let cb = cb.clone();
let waiters = waiters.clone();
let text = text.to_string();
let busy = self.busy.clone();
effects::spawn_thread(move || { demo_run(&cb, &waiters, &text); busy.store(false, Ordering::SeqCst); });
Ok(())
}
}
}

pub(crate) fn steer(&self, text: &str) -> Result<(), String> {
self.fire(json!({"type":"steer","message":text}))
}
pub(crate) fn follow_up(&self, text: &str) -> Result<(), String> {
self.fire(json!({"type":"follow_up","message":text}))
}
pub(crate) fn abort(&self) -> Result<(), String> {
self.busy.store(false, Ordering::SeqCst);
self.fire(json!({"type":"abort"}))
}
pub fn set_model(&self, provider: &str, model_id: &str) -> Result<Value, String> {
// v0.8：同模型跳過 RPC（每則訊息少一次往返）；失敗時清除記錄下次重送
{
let last = self.last_model.lock_recover();
if last.as_ref().map(|(p, m)| p == provider && m == model_id).unwrap_or(false) {
self.model_skips.fetch_add(1, Ordering::SeqCst);
return Ok(json!({"type":"response","success":true,"skipped":true,
"data":{"provider":provider,"modelId":model_id}}));
}
}
let resp = self.request(
json!({"type":"set_model","provider":provider,"modelId":model_id}),
Duration::from_secs(15),
);
match &resp {
Ok(v) if v.get("success").and_then(|s| s.as_bool()) != Some(false) => {
*self.last_model.lock_recover() = Some((provider.to_string(), model_id.to_string()));
}
_ => {
*self.last_model.lock_recover() = None;
}
}
resp
}
pub(crate) fn set_thinking(&self, level: &str) -> Result<(), String> {
self.fire(json!({"type":"set_thinking_level","level":level}))
}
pub fn compact(&self) -> Result<Value, String> {
self.request(json!({"type":"compact"}), Duration::from_secs(120))
}
pub(crate) fn get_session_stats(&self) -> Result<Value, String> {
self.request(json!({"type":"get_session_stats"}), Duration::from_secs(15))
}
pub(crate) fn help_response(&self, resp: Value) -> Result<(), String> {
self.write_line(&resp)
}
/// v0.8：kill 後 wait 回收（舊版只 kill 留 zombie，排程/子代理長期累積）。
/// wait 交給背景 reaper 執行緒：呼叫端不阻塞——stop 路徑必須先標記
/// stopped 再讓完成路徑看到，同步 wait 會讓完成路徑搶先覆寫狀態。
/// 程序最終仍被回收（reaper 阻塞 wait）。可重複呼叫（冪等）。
pub fn kill(&self) {
self.alive.store(false, Ordering::SeqCst);
if let Backend::Pi { child, .. } = &self.backend {
let taken = child.lock_recover().take();
if let Some(mut c) = taken {
effects::spawn_thread(move || {
let _ = crate::v15::kill_tree(&mut c);
});
}
}
}
}

// 注意：刻意不實作 Drop kill——app 的 _session_closed 以 chat_id 移除
// sessions map，舊 session 的 EOF 可能晚於新 session 入 map，移除的其實
// 是新 session；若 Drop 再 kill 會殺掉正在跑的新 session（v07 重放測試
// 實測）。回收靠：顯式 kill()（stop/refresh/oneshot/probe 都有呼叫）
// + reader EOF wait（stdin 關閉後 Pi 退出即回收）。

/// v0.8 session LRU + 閒置回收池：上限與閒置門檻可設定，
/// insert/get 更新使用時間，淘汰時真 kill（wait 回收）。
/// app.rs 目前自管 HashMap，改用此池即得回收（見回報清單）。
pub struct SessionPool {
/// id -> (session, last_used_ms, 使用序號)；LRU 以序號判（ms 粒度會同分）
map: HashMap<String, (Arc<Session>, i64, u64)>,
max_sessions: usize,
idle_limit_ms: i64,
seq: u64,
}

impl SessionPool {
pub fn new(max_sessions: usize, idle_limit_ms: i64) -> SessionPool {
SessionPool {
map: HashMap::new(),
max_sessions: max_sessions.max(1),
idle_limit_ms,
seq: 0,
}
}
/// 預設：最多 8 個常駐 session、閒置 30 分鐘回收
pub(crate) fn default_limits() -> SessionPool {
SessionPool::new(8, 30 * 60 * 1000)
}
pub fn len(&self) -> usize {
self.map.len()
}
pub fn is_empty(&self) -> bool {
self.map.is_empty()
}
pub fn contains(&self, id: &str) -> bool {
self.map.contains_key(id)
}
pub fn get(&mut self, id: &str) -> Option<Arc<Session>> {
let now = util::now_ms();
self.seq += 1;
let seq = self.seq;
match self.map.get_mut(id) {
Some((session, last_used, used_seq)) => {
if !session.is_alive() {
let dead = self.map.remove(id).map(|(s, _, _)| s);
if let Some(s) = dead {
s.kill();
}
return None;
}
*last_used = now;
*used_seq = seq;
Some(session.clone())
}
None => None,
}
}
/// 放入 session；回傳被淘汰（已 kill）的 id 清單。
/// 先回收閒置逾時，再依 LRU 淘汰至上限（不淘汰剛放入的）。
pub fn insert(&mut self, id: String, session: Arc<Session>) -> Vec<String> {
let now = util::now_ms();
self.seq += 1;
let seq = self.seq;
if let Some((old, _, _)) = self.map.insert(id.clone(), (session, now, seq)) {
old.kill();
}
let mut evicted = self.reap_idle_except(now, Some(&id));
while self.map.len() > self.max_sessions {
let lru = self
.map
.iter()
.filter(|(k, (s, _, _))| *k != &id && !s.is_busy())
.min_by_key(|(_, (_, _, used_seq))| *used_seq)
.map(|(k, _)| k.clone());
match lru {
Some(victim) => {
if let Some((s, _, _)) = self.map.remove(&victim) {
s.kill();
evicted.push(victim);
}
}
None => break,
}
}
evicted
}
pub(crate) fn remove(&mut self, id: &str) -> Option<Arc<Session>> {
self.map.remove(id).map(|(s, _, _)| s)
}
/// 回收閒置逾時或已死亡的 session；回傳被回收 id（已 kill）
pub fn reap_idle(&mut self, now_ms: i64) -> Vec<String> {
self.reap_idle_except(now_ms, None)
}
fn reap_idle_except(&mut self, now_ms: i64, except: Option<&str>) -> Vec<String> {
let victims: Vec<String> = self
.map
.iter()
.filter(|(k, (s, last_used, _))| {
Some(k.as_str()) != except
&& !s.is_busy()
&& (now_ms - *last_used > self.idle_limit_ms
|| s.idle_ms(now_ms) > self.idle_limit_ms
|| !s.is_alive())
})
.map(|(k, _)| k.clone())
.collect();
for v in &victims {
if let Some((s, _, _)) = self.map.remove(v) {
s.kill();
}
}
victims
}
}

/// DEMO echo agent：明確標示非真 agent，模擬串流/步驟/核准卡讓 UI 可體驗
fn demo_run(cb: &EventCb, waiters: &HelpWaiters, text: &str) {
let emit = |v: Value| cb(v);
emit(json!({"type":"agent_start"}));
emit(json!({"type":"turn_start"}));
emit(json!({"type":"message_start","message":{"role":"assistant","content":[]}}));
emit(json!({"type":"tool_execution_start","toolCallId":"demo-1","toolName":"read","args":{"path":"MEMORY.md"}}));
effects::pause(Duration::from_millis(150));
emit(json!({"type":"tool_execution_end","toolCallId":"demo-1","toolName":"read",
"result":{"content":[{"type":"text","text":"(demo) 已讀取記憶"}]},"isError":false}));

let mut reply = format!(
"[DEMO 模式] 這是 echo agent，不是真 Pi。\n\n你說：「{}」\n\n接上真 Pi 後，我會用 Opus 5.5（deep）/ Sonnet 5.5（fast）回答並操作檔案。修法見上方橫幅。",
text.chars().take(300).collect::<String>()
);
let demo_ps = text.to_lowercase().contains("powershell") || text.contains("Remove-Item");
if text.contains("危險") || text.to_lowercase().contains("danger") || demo_ps {
let demo_cmd = if demo_ps { "Remove-Item -Recurse -Force C:\\demo" } else { "rm -rf /tmp/demo" };
emit(json!({"type":"tool_execution_start","toolCallId":"demo-2","toolName":"bash","args":{"command":demo_cmd}}));
let help_id = util::new_id("help");
let (tx, rx) = channel::<Value>();
waiters.lock_recover().insert(help_id.clone(), tx);
emit(json!({"type":"extension_ui_request","id":help_id,"method":"confirm",
"title":"核准危險指令？","message":format!("bash: {}（DEMO 模擬核准卡）", demo_cmd)}));
let confirmed = rx
.recv_timeout(Duration::from_secs(300))
.ok()
.and_then(|v| v.get("confirmed").and_then(|c| c.as_bool()))
.unwrap_or(false);
waiters.lock_recover().remove(&help_id);
emit(json!({"type":"tool_execution_end","toolCallId":"demo-2","toolName":"bash",
"result":{"content":[{"type":"text","text": if confirmed {"(demo) 已核准，模擬執行完成"} else {"(demo) 已阻擋，未執行"}}]},
"isError":!confirmed}));
reply.push_str(if confirmed {
"\n\n危險指令已核准（DEMO 模擬，未真的執行）。"
} else {
"\n\n危險指令已被你阻擋，未執行。"
});
}
// 串流輸出
let mut acc = String::new();
for chunk in reply.chars().collect::<Vec<_>>().chunks(12) {
let s: String = chunk.iter().collect();
acc.push_str(&s);
emit(json!({"type":"message_update","assistantMessageEvent":{"type":"text_delta","contentIndex":0,"delta":s}}));
effects::pause(Duration::from_millis(20));
}
let est_tokens = (text.chars().count() + acc.chars().count()) as i64 / 2 + 10;
emit(json!({"type":"message_end","message":{"role":"assistant",
"content":[{"type":"text","text":acc}],
"usage":{"input":est_tokens/2,"output":est_tokens/2,"cacheRead":0,"cacheWrite":0,"totalTokens":est_tokens},
"stopReason":"stop"}}));
emit(json!({"type":"turn_end","message":{},"toolResults":[]}));
emit(json!({"type":"agent_end","messages":[],"willRetry":false}));
emit(json!({"type":"agent_settled"}));
}

/// 探測可用模型：短暫啟動 Pi RPC 問 get_available_models
pub fn probe_models(pi_path: &str, home: &Path) -> Result<Vec<Value>, String> {
let cb: EventCb = Arc::new(|_| {});
let session = Session::spawn_pi(pi_path, home, "", cb)?;
let resp = session.request(json!({"type":"get_available_models"}), Duration::from_secs(20));
session.kill();
let resp = resp?;
if resp.get("success").and_then(|s| s.as_bool()) == Some(false) {
return Err(resp
.get("error")
.and_then(|e| e.as_str())
.unwrap_or("get_available_models 失敗")
.to_string());
}
Ok(resp
.get("data")
.and_then(|d| d.get("models"))
.and_then(|m| m.as_array())
.cloned()
.unwrap_or_default())
}

