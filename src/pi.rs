use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::util;

#[derive(Clone, Default)]
pub struct PiInfo {
pub found: bool,
pub path: String,
pub version: String,
pub error: String,
pub hint: String,
}

impl PiInfo {
pub fn to_json(&self) -> Value {
json!({"found": self.found, "path": self.path, "version": self.version,
"error": self.error, "hint": self.hint})
}
}

fn pi_names() -> Vec<&'static str> {
#[cfg(windows)]
{
vec!["pi.exe", "pi.cmd", "pi.bat", "pi"]
}
#[cfg(not(windows))]
{
vec!["pi"]
}
}

fn is_executable(p: &Path) -> bool {
if!p.is_file() {
return false;
}
#[cfg(unix)]
{
fs_mode(p) & 0o111!= 0
}
#[cfg(not(unix))]
{
true
}
}

#[cfg(unix)]
fn fs_mode(p: &Path) -> u32 {
use std::os::unix::fs::PermissionsExt;
std::fs::metadata(p).map(|m| m.permissions().mode()).unwrap_or(0)
}

/// 找 Pi：MEOWSE_PI 環境變數 > 設定檔 piPath > PATH > 常見安裝路徑。
/// 找不到時回傳明確原因與修法，絕不靜默降級。
pub fn find_pi(config_path: &str) -> PiInfo {
let mut tried: Vec<String> = Vec::new();
let mut candidates: Vec<PathBuf> = Vec::new();
if let Ok(p) = std::env::var("MEOWSE_PI") {
if!p.trim().is_empty() {
candidates.push(PathBuf::from(p));
}
}
if!config_path.trim().is_empty() {
candidates.push(PathBuf::from(config_path));
}
if let Ok(path_var) = std::env::var("PATH") {
for dir in std::env::split_paths(&path_var) {
for name in pi_names() {
candidates.push(dir.join(name));
}
}
}
let home = util::user_home();
#[allow(unused_mut)]
let mut common = vec![
home.join(".local/bin"),
home.join(".npm-global/bin"),
home.join(".bun/bin"),
PathBuf::from("/usr/local/bin"),
PathBuf::from("/opt/homebrew/bin"),
];
#[cfg(windows)]
{
if let Ok(appdata) = std::env::var("APPDATA") {
common.push(PathBuf::from(&appdata).join("npm"));
}
if let Ok(pf) = std::env::var("ProgramFiles") {
common.push(PathBuf::from(pf).join("nodejs"));
}
common.push(home.join("AppData/Roaming/npm"));
common.push(home.join(".bun/bin"));
}
for dir in common {
for name in pi_names() {
candidates.push(dir.join(name));
}
}

for cand in &candidates {
tried.push(cand.display().to_string());
if is_executable(cand) {
let version = pi_version(cand);
return PiInfo {
found: true,
path: cand.display().to_string(),
version,
error: String::new(),
hint: String::new(),
};
}
}
PiInfo {
found: false,
path: String::new(),
version: String::new(),
error: format!(
"找不到 Pi Coding Agent 執行檔（已查 PATH 與常見路徑共 {} 個位置）",
tried.len()
),
hint: "修法：1) 安裝 Pi（npm install -g @earendil-works/pi-coding-agent）並確認 `pi --version` 可執行；2) 或在設定頁填 piPath 完整路徑；3) 或設定環境變數 MEOWSE_PI=/path/to/pi。公司環境若 Pi 在非 PATH 目錄，請用第 2 或 3 種。".into(),
}
}

pub fn pi_version(path: &Path) -> String {
match Command::new(path).arg("--version").output() {
Ok(out) => {
let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
if s.is_empty() {
String::from_utf8_lossy(&out.stderr).trim().lines().next().unwrap_or("").to_string()
} else {
s.lines().next().unwrap_or("").to_string()
}
}
Err(e) => format!("（--version 執行失敗：{}）", e),
}
}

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
pub type HelpWaiters = Arc<Mutex<HashMap<String, Sender<Value>>>>;

enum Backend {
Pi {
stdin: Mutex<ChildStdin>,
pending: Arc<Mutex<HashMap<String, Sender<Value>>>>,
child: Mutex<Child>,
},
Demo {
waiters: HelpWaiters,
cb: EventCb,
},
}

pub struct Session {
backend: Backend,
pub is_demo: bool,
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
pub fn spawn_pi_env(
pi_path: &str,
home: &Path,
system_prompt: &str,
cb: EventCb,
envs: &[(String, String)],
) -> Result<Session, String> {
let _ = std::fs::create_dir_all(home.join("workspace"));
let _ = std::fs::create_dir_all(home.join("pi-sessions"));
let mut cmd = Command::new(pi_path);
cmd.arg("--mode")
.arg("rpc")
.arg("--append-system-prompt")
.arg(system_prompt)
.arg("--session-dir")
.arg(home.join("pi-sessions"))
.current_dir(home.join("workspace"))
.stdin(Stdio::piped())
.stdout(Stdio::piped())
.stderr(Stdio::piped());
for (k, v) in envs {
cmd.env(k, v);
}
let mut child = cmd
.spawn()
.map_err(|e| format!("啟動 Pi 失敗（{}）：{}", pi_path, e))?;
let stdin = child.stdin.take().ok_or("無法取得 Pi stdin")?;
let stdout = child.stdout.take().ok_or("無法取得 Pi stdout")?;
if let Some(mut stderr) = child.stderr.take() {
std::thread::spawn(move || {
let mut s = String::new();
let _ = stderr.read_to_string(&mut s);
if!s.trim().is_empty() {
eprintln!("[pi stderr] {}", s.trim().chars().take(2000).collect::<String>());
}
});
}
let pending: Arc<Mutex<HashMap<String, Sender<Value>>>> =
Arc::new(Mutex::new(HashMap::new()));
let pending2 = pending.clone();
std::thread::spawn(move || {
let mut reader = BufReader::new(stdout);
loop {
let mut raw: Vec<u8> = Vec::new();
match reader.read_until(b'\n', &mut raw) {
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
if let Some(tx) = pending2.lock().unwrap().remove(id) {
let _ = tx.send(v);
continue;
}
}
}
cb(v);
}
cb(json!({"type":"_session_closed"}));
});
Ok(Session {
backend: Backend::Pi {
stdin: Mutex::new(stdin),
pending,
child: Mutex::new(child),
},
is_demo: false,
})
}

pub fn spawn_demo(cb: EventCb, waiters: HelpWaiters) -> Session {
Session {
backend: Backend::Demo { waiters, cb},
is_demo: true,
}
}

fn write_line(&self, v: &Value) -> Result<(), String> {
match &self.backend {
Backend::Pi { stdin,..} => {
let mut w = stdin.lock().unwrap();
writeln!(w, "{}", v.to_string()).map_err(|e| format!("寫入 Pi stdin 失敗：{}", e))?;
w.flush().map_err(|e| e.to_string())
}
Backend::Demo {..} => Ok(()),
}
}

/// 送指令並等 response（demo 直接回成功）
pub fn request(&self, mut cmd: Value, timeout: Duration) -> Result<Value, String> {
match &self.backend {
Backend::Demo {..} => Ok(json!({"type":"response","success":true,"data":{}})),
Backend::Pi { pending,..} => {
let id = util::new_id("req");
cmd["id"] = json!(id);
let (tx, rx) = channel();
pending.lock().unwrap().insert(id.clone(), tx);
self.write_line(&cmd)?;
match rx.recv_timeout(timeout) {
Ok(v) => Ok(v),
Err(_) => {
pending.lock().unwrap().remove(&id);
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

pub fn fire(&self, cmd: Value) -> Result<(), String> {
self.write_line(&cmd)
}

pub fn prompt(&self, text: &str, images: &[Value], behavior: &str) -> Result<(), String> {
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
std::thread::spawn(move || demo_run(&cb, &waiters, &text));
Ok(())
}
}
}

pub fn steer(&self, text: &str) -> Result<(), String> {
self.fire(json!({"type":"steer","message":text}))
}
pub fn follow_up(&self, text: &str) -> Result<(), String> {
self.fire(json!({"type":"follow_up","message":text}))
}
pub fn abort(&self) -> Result<(), String> {
self.fire(json!({"type":"abort"}))
}
pub fn set_model(&self, provider: &str, model_id: &str) -> Result<Value, String> {
self.request(
json!({"type":"set_model","provider":provider,"modelId":model_id}),
Duration::from_secs(15),
)
}
pub fn set_thinking(&self, level: &str) -> Result<(), String> {
self.fire(json!({"type":"set_thinking_level","level":level}))
}
pub fn compact(&self) -> Result<Value, String> {
self.request(json!({"type":"compact"}), Duration::from_secs(120))
}
pub fn get_session_stats(&self) -> Result<Value, String> {
self.request(json!({"type":"get_session_stats"}), Duration::from_secs(15))
}
pub fn help_response(&self, resp: Value) -> Result<(), String> {
self.write_line(&resp)
}
pub fn kill(&self) {
if let Backend::Pi { child,..} = &self.backend {
let _ = child.lock().unwrap().kill();
}
}
}

/// DEMO echo agent：明確標示非真 agent，模擬串流/步驟/核准卡讓 UI 可體驗
fn demo_run(cb: &EventCb, waiters: &HelpWaiters, text: &str) {
let emit = |v: Value| cb(v);
emit(json!({"type":"agent_start"}));
emit(json!({"type":"turn_start"}));
emit(json!({"type":"message_start","message":{"role":"assistant","content":[]}}));
emit(json!({"type":"tool_execution_start","toolCallId":"demo-1","toolName":"read","args":{"path":"MEMORY.md"}}));
std::thread::sleep(Duration::from_millis(150));
emit(json!({"type":"tool_execution_end","toolCallId":"demo-1","toolName":"read",
"result":{"content":[{"type":"text","text":"(demo) 已讀取記憶"}]},"isError":false}));

let mut reply = format!(
"[DEMO 模式] 這是 echo agent，不是真 Pi。\n\n你說：「{}」\n\n接上真 Pi 後，我會用 Opus 5.5（deep）/ Sonnet 5.5（fast）回答並操作檔案。修法見上方橫幅。",
text.chars().take(300).collect::<String>()
);
if text.contains("危險") || text.to_lowercase().contains("danger") {
emit(json!({"type":"tool_execution_start","toolCallId":"demo-2","toolName":"bash","args":{"command":"rm -rf /tmp/demo"}}));
let help_id = util::new_id("help");
let (tx, rx) = channel::<Value>();
waiters.lock().unwrap().insert(help_id.clone(), tx);
emit(json!({"type":"extension_ui_request","id":help_id,"method":"confirm",
"title":"核准危險指令？","message":"bash: rm -rf /tmp/demo（DEMO 模擬核准卡）"}));
let confirmed = rx
.recv_timeout(Duration::from_secs(300))
.ok()
.and_then(|v| v.get("confirmed").and_then(|c| c.as_bool()))
.unwrap_or(false);
waiters.lock().unwrap().remove(&help_id);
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
std::thread::sleep(Duration::from_millis(20));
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

#[cfg(test)]
mod tests {
use super::*;

#[test]
fn framing_u2028_not_split() {
// U+2028 在 JSON 字串內合法，不可被當換行切開
let buf = "{\"type\":\"message_update\",\"delta\":\"a\u{2028}b\"}\n{\"type\":\"agent_end\"}\n{\"partial\"";
let (records, rest) = split_records(buf);
assert_eq!(records.len(), 2);
assert!(records[0].contains('\u{2028}'));
let v: Value = serde_json::from_str(&records[0]).unwrap();
assert_eq!(v["delta"], "a\u{2028}b");
assert_eq!(rest, "{\"partial\"");
// CRLF 容忍
let (records, _) = split_records("{\"a\":1}\r\n");
assert_eq!(records[0], "{\"a\":1}");
}
}
