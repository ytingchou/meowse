//! Phase5：pi RPC session（自 pi.rs 逐字搬移，行為不變）。
use crate::effects;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Stdio};
use std::sync::mpsc::{channel, Sender};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::util;
use crate::util::LockExt;
use super::discover::{is_batch, pi_command};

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
/// v0.24.6：stderr 尾巴（持續 drain 保留最後一段），pipe closed /
/// 啟動即結束時撈出來給白話錯誤訊息，不讓使用者只看到 os error。
stderr_tail: Arc<Mutex<String>>,
/// v0.24.6：長 system prompt 改走檔案傳遞時的暫存檔（meowse 命名
/// 空間、session 結束/kill 時刪除）；inline 傳遞時為 None。
prompt_file: Option<PathBuf>,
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
fn pi_reader_loop(stdout: std::process::ChildStdout, pending2: Arc<Mutex<HashMap<String, Sender<Value>>>>, activity2: Arc<AtomicI64>, alive2: Arc<AtomicBool>, busy2: Arc<AtomicBool>, cb: EventCb, child_for_reader: Arc<Mutex<Option<Child>>>, prompt_file: Option<PathBuf>) {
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
// v0.24.6：session 結束就刪 system prompt 暫存檔（含記憶內容，不留殘檔）
if let Some(f) = &prompt_file {
let _ = effects::delete_file(f);
}
}

/// v0.24.6 Pi 啟動計畫：命令列只放短參數，長 system prompt 改走檔案。
/// 根因：舊版把整段 system prompt（記憶配額上限合計逾 20,000 字元）
/// 直接塞進 `--append-system-prompt <全文>` 命令列參數；Windows 上 pi
/// 常是 pi.cmd shim 經 cmd.exe 啟動，cmd 命令列上限 8191 字元，超限
/// cmd 直接擋下（"The command line is too long."）、Pi 啟動即結束，
/// Meowse 寫 stdin 就遇到 pipe closed（os error 232）。
/// 修法：先估算完整命令列長度（含 cmd /C 包裝），在保守上限
/// effects::CMD_LINE_SAFE_LIMIT（7000）內維持 inline 傳遞（舊行為）；
/// 超限改把 prompt 寫入 meowse 命名空間暫存檔，命令列只傳檔案路徑
/// ——Pi 的 --append-system-prompt 接受「文字或既有檔案路徑，傳路徑
/// 讀檔案內容」（Pi CLI 文件/args 說明 "Append text or file contents"）。
/// 內容完整傳遞、不截斷；檔案在 session 結束/kill 時刪除。
pub struct PiSpawnPlan {
pub args: Vec<String>,
/// Some = prompt 改走此暫存檔（呼叫端負責寫入與清理）
pub prompt_file: Option<PathBuf>,
/// 估算的完整命令列長度（字元，含 cmd 包裝，保守高估）
pub cmd_line_len: usize,
}

/// 純函式（Linux 上可測 Windows .cmd 行為）：決定 inline 或檔案傳遞。
/// force_file=true 用於「inline 啟動即失敗後降級重試一次」。
pub fn plan_pi_spawn(
pi_path: &str,
session_dir: &Path,
system_prompt: &str,
prompt_file_candidate: &Path,
force_file: bool,
) -> PiSpawnPlan {
let session_dir_s = session_dir.display().to_string();
let batch = is_batch(Path::new(pi_path));
let inline_args: Vec<String> = vec![
"--mode".into(), "rpc".into(),
"--append-system-prompt".into(), system_prompt.to_string(),
"--session-dir".into(), session_dir_s.clone(),
];
let inline_refs: Vec<&str> = inline_args.iter().map(|a| a.as_str()).collect();
let inline_len = effects::estimated_cmd_line_len(pi_path, &inline_refs, batch);
if !force_file && inline_len <= effects::CMD_LINE_SAFE_LIMIT {
return PiSpawnPlan { args: inline_args, prompt_file: None, cmd_line_len: inline_len };
}
let file_s = prompt_file_candidate.display().to_string();
let file_args: Vec<String> = vec![
"--mode".into(), "rpc".into(),
"--append-system-prompt".into(), file_s,
"--session-dir".into(), session_dir_s,
];
let file_refs: Vec<&str> = file_args.iter().map(|a| a.as_str()).collect();
let file_len = effects::estimated_cmd_line_len(pi_path, &file_refs, batch);
PiSpawnPlan {
args: file_args,
prompt_file: Some(prompt_file_candidate.to_path_buf()),
cmd_line_len: file_len,
}
}

/// 清掉陳舊的 meowse system prompt 暫存檔（程序崩潰殘留，含記憶內容）：
/// 只刪 meowse-system-prompt-*.md 且修改時間超過 24 小時者，
/// 不碰其他 session 正在用的檔案。失敗一律忽略（best effort）。
fn sweep_stale_prompt_files(session_dir: &Path) {
let Ok(entries) = effects::read_dir(session_dir) else { return };
let cutoff = std::time::SystemTime::now() - Duration::from_secs(24 * 3600);
for entry in entries.flatten() {
let path = entry.path();
let name = entry.file_name().to_string_lossy().to_string();
if !(name.starts_with("meowse-system-prompt-") && name.ends_with(".md")) {
continue;
}
let stale = effects::metadata(&path)
.and_then(|m| m.modified())
.map(|t| t < cutoff)
.unwrap_or(false);
if stale {
let _ = effects::delete_file(&path);
}
}
}

/// 寫 system prompt 暫存檔：內容含記憶，Unix 收緊為 0600；
/// Windows 靠資料目錄本身的 ACL（與 MEMORY.md 等同級保護）。
fn write_prompt_file(path: &Path, system_prompt: &str) -> Result<(), String> {
effects::write_bytes(path, system_prompt.as_bytes()).map_err(|e| {
format!(
"system prompt 太長需改走檔案傳遞，但暫存檔寫入失敗（{}）：{}。下一步：確認資料目錄可寫、磁碟空間足夠後重開對話；內容沒有被截斷送出。",
path.display(), e
)
})?;
#[cfg(unix)]
{
use std::os::unix::fs::PermissionsExt;
let _ = effects::set_file_permissions(path, std::fs::Permissions::from_mode(0o600));
}
Ok(())
}

/// stderr 尾巴擷取：持續 drain（pipe 不塞滿假死 Pi），只保留最後一段。
fn spawn_stderr_tail(mut stderr: std::process::ChildStderr) -> Arc<Mutex<String>> {
let tail = Arc::new(Mutex::new(String::new()));
let tail2 = tail.clone();
effects::spawn_thread(move || {
let mut buf = [0u8; 4096];
loop {
match stderr.read(&mut buf) {
Ok(0) | Err(_) => break,
Ok(n) => {
let chunk = String::from_utf8_lossy(&buf[..n]).to_string();
let mut t = tail2.lock_recover();
t.push_str(&chunk);
// 保留最後約 4000 字元（在字元邊界截尾）
let count = t.chars().count();
if count > 4000 {
*t = t.chars().skip(count - 4000).collect();
}
}
}
}
let t = tail2.lock_recover().clone();
if !t.trim().is_empty() {
effects::log!("[pi stderr] {}", t.trim().chars().take(2000).collect::<String>());
}
});
tail
}

/// 等 stderr 尾巴有內容（子程序剛結束、drain 執行緒可能還沒讀完），
/// 最多等約 500ms；已有內容或逾時就回目前尾巴。
fn wait_stderr_tail(tail: &Arc<Mutex<String>>) -> String {
for _ in 0..50 {
let t = tail.lock_recover().clone();
if !t.trim().is_empty() {
return t;
}
effects::pause(Duration::from_millis(10));
}
tail.lock_recover().clone()
}

/// Pi 啟動即結束的白話錯誤：說明可能原因 + stderr 尾巴 + 下一步。
fn pi_early_exit_error(pi_path: &str, status: &str, stderr_tail: &str, cmd_line_len: usize) -> String {
let tail = stderr_tail.trim();
let tail_part = if tail.is_empty() {
"Pi 沒有留下錯誤輸出。".to_string()
} else {
format!("Pi 的錯誤輸出尾巴：{}", tail.chars().take(1000).collect::<String>())
};
format!(
"Pi 啟動後立刻結束（{}，{}），訊息送不出去。可能原因：Pi 本身啟動失敗、設定或 extension 出錯，或 Windows 命令列太長被 cmd 擋下。本次命令列長度約 {} 字元（守門上限 {}）。{} 下一步：重開對話再送一次；若反覆發生，跑 meowse doctor 確認 Pi 路徑與版本，並把這段錯誤回報。",
pi_path, status, cmd_line_len, effects::CMD_LINE_SAFE_LIMIT, tail_part
)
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
Self::spawn_pi_env_attempt(pi_path, home, system_prompt, cb, envs, false)
}

/// 啟動嘗試：inline 傳遞且啟動即失敗（疑似命令列太長被 cmd 擋下）時，
/// 自動降級改走檔案傳遞重試一次（force_file），不無限迴圈；
/// 已是檔案傳遞（命令列已短）仍失敗就直接白話報錯。
fn spawn_pi_env_attempt(
pi_path: &str,
home: &Path,
system_prompt: &str,
cb: EventCb,
envs: &[(String, String)],
force_file: bool,
) -> Result<Session, String> {
let _ = effects::ensure_dir_all(home.join("workspace"));
let _ = effects::ensure_dir_all(home.join("pi-sessions"));
let session_dir = home.join("pi-sessions");
sweep_stale_prompt_files(&session_dir);
let prompt_candidate = session_dir.join(format!(
"meowse-system-prompt-{}-{}.md",
effects::process_id(),
util::new_id("sp")
));
let plan = plan_pi_spawn(pi_path, &session_dir, system_prompt, &prompt_candidate, force_file);
if plan.cmd_line_len > effects::CMD_LINE_SAFE_LIMIT {
// 連檔案路徑版都超限（路徑異常長）：明確報錯，不 spawn、不截斷
return Err(format!(
"Pi 啟動命令列太長（估算 {} 字元，守門上限 {}），已取消啟動以免被 Windows cmd 擋下。可能原因：Pi 路徑或資料目錄路徑異常長。下一步：把 Meowse 資料目錄或 Pi 移到較短路徑後重試。",
plan.cmd_line_len,
effects::CMD_LINE_SAFE_LIMIT
));
}
if let Some(f) = &plan.prompt_file {
write_prompt_file(f, system_prompt)?;
}
let arg_refs: Vec<&str> = plan.args.iter().map(|a| a.as_str()).collect();
let mut cmd = pi_command(pi_path, &arg_refs);
cmd.current_dir(home.join("workspace"))
.stdin(Stdio::piped())
.stdout(Stdio::piped())
.stderr(Stdio::piped());
for (k, v) in envs {
cmd.env(k, v);
}
crate::v15::configure_child_tree_with_flags(&mut cmd, crate::v15::TreeMode::ProcessGroup, util::CREATE_NO_WINDOW);
let mut child = match effects::spawn_child(&mut cmd) {
Ok(c) => c,
Err(e) => {
if let Some(f) = &plan.prompt_file {
let _ = effects::delete_file(f);
}
// spawn 本身因命令列太長失敗且還沒降級過：改走檔案重試一次
let too_long = e.raw_os_error() == Some(206)
|| e.to_string().to_ascii_lowercase().contains("too long");
if too_long && plan.prompt_file.is_none() && !force_file {
return Self::spawn_pi_env_attempt(pi_path, home, system_prompt, cb, envs, true);
}
return Err(format!("啟動 Pi 失敗（{}）：{}。下一步：跑 meowse doctor 確認 Pi 路徑與版本。", pi_path, e));
}
};
let stdin = child.stdin.take().ok_or("無法取得 Pi stdin")?;
let stdout = child.stdout.take().ok_or("無法取得 Pi stdout")?;
let stderr_tail = match child.stderr.take() {
Some(se) => spawn_stderr_tail(se),
None => Arc::new(Mutex::new(String::new())),
};
// 早期退出偵測：cmd 命令列太長 / Pi 設定錯誤都會在啟動瞬間結束。
// 短暫輪詢（約 150ms）；還活著就照常進 RPC，結束了就撈 stderr
// 白話報錯（或降級檔案傳遞重試一次），不要等寫 stdin 才爆 pipe。
let mut early_status: Option<String> = None;
for _ in 0..15 {
match child.try_wait() {
Ok(Some(st)) => {
early_status = Some(format!("結束代碼 {}", st));
break;
}
Ok(None) => effects::pause(Duration::from_millis(10)),
Err(_) => break,
}
}
if let Some(status) = early_status {
let tail = wait_stderr_tail(&stderr_tail);
if let Some(f) = &plan.prompt_file {
let _ = effects::delete_file(f);
}
drop(stdin);
drop(stdout);
let _ = child.wait();
// inline 傳遞失敗：疑似命令列問題，降級檔案傳遞重試一次（有上限）
if plan.prompt_file.is_none() && !force_file {
return Self::spawn_pi_env_attempt(pi_path, home, system_prompt, cb, envs, true);
}
return Err(pi_early_exit_error(pi_path, &status, &tail, plan.cmd_line_len));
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
let prompt_file = plan.prompt_file.clone();
effects::spawn_thread(move || pi_reader_loop(stdout, pending2, activity2, alive2, busy2, cb, child_for_reader, prompt_file));
Ok(Session {
backend: Backend::Pi {
stdin: Mutex::new(stdin),
pending,
child,
stderr_tail,
prompt_file: plan.prompt_file,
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
Backend::Pi { stdin, .. } => {
let result = {
let mut w = stdin.lock_recover();
writeln!(w, "{}", v.to_string()).and_then(|_| w.flush())
};
match result {
Ok(()) => Ok(()),
Err(e) => Err(self.pi_write_error(&e)),
}
}
Backend::Demo {..} => Ok(()),
}
}

/// v0.24.6：寫 Pi stdin 失敗的白話錯誤。pipe closed（Windows os
/// error 232 / Unix BrokenPipe）代表 Pi 已結束：標記 session 死亡、
/// 確認子程序狀態、撈 stderr 尾巴，說明可能原因與下一步；
/// 不 panic、不假死等回應。其他寫入錯誤也附 stderr 尾巴。
fn pi_write_error(&self, e: &std::io::Error) -> String {
let broken = effects::is_broken_pipe(e);
if broken {
self.alive.store(false, Ordering::SeqCst);
self.busy.store(false, Ordering::SeqCst);
}
let (status, tail) = match &self.backend {
Backend::Pi { child, stderr_tail, .. } => {
let status = {
let mut guard = child.lock_recover();
match guard.as_mut() {
Some(c) => match c.try_wait() {
Ok(Some(st)) => format!("Pi 已結束（{}）", st),
Ok(None) => "Pi 程序還在，但已不讀訊息".to_string(),
Err(_) => "Pi 狀態不明".to_string(),
},
None => "Pi 已結束".to_string(),
}
};
(status, wait_stderr_tail(stderr_tail))
}
Backend::Demo { .. } => (String::new(), String::new()),
};
let tail = tail.trim();
let tail_part = if tail.is_empty() {
String::new()
} else {
format!(" Pi 的錯誤輸出尾巴：{}", tail.chars().take(1000).collect::<String>())
};
if broken {
format!(
"訊息送不出去：Pi 已結束、連線管線已關閉（{}；{}）。可能原因：Pi 啟動失敗（例如 Windows 命令列太長被 cmd 擋下、extension 或設定出錯）或 Pi 被關閉。{} 下一步：重開對話再送一次（新 session 會用短命令列啟動）；若反覆發生，跑 meowse doctor 並把這段錯誤回報。",
e, status, tail_part
)
} else {
format!("寫入 Pi stdin 失敗：{}（{}）。{} 下一步：重開對話再送一次。", e, status, tail_part)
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
if let Err(e) = self.write_line(&cmd) {
pending.lock_recover().remove(&id);
return Err(e);
}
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
let resp = match self.request(cmd, Duration::from_secs(30)) {
Ok(r) => r,
Err(e) => {
self.busy.store(false, Ordering::SeqCst);
return Err(e);
}
};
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
if let Backend::Pi { child, prompt_file, .. } = &self.backend {
if let Some(f) = prompt_file {
let _ = effects::delete_file(f);
}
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

