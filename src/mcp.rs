//! MCP（Model Context Protocol）client — 公司內網限定。
//!
//! 依 MCP 規格 2025-03-26 實作：JSON-RPC 2.0、initialize 握手、
//! notifications/initialized、tools/list（分頁）、tools/call。
//! Transport：stdio（本機程序，newline-delimited JSON）與
//! Streamable HTTP（POST JSON-RPC，application/json 或 text/event-stream 回應，
//! Mcp-Session-Id / MCP-Protocol-Version header）。
//!
//! 誠實限制：手寫 HTTP client 只支援 http://（內網明文）；https:// 需要 TLS
//! 函式庫，v0.3 不引入（交叉編譯與離線部署成本），會明確報錯並給替代路徑。
//! 只支援 tools；resources/prompts 未支援。

use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::util;

pub const PROTOCOL_VERSION: &str = "2025-03-26";
pub const MASK: &str = "••••••（已遮罩）";
pub const DEFAULT_RESULT_LIMIT: usize = 20_000;

// ---------------------------------------------------------------------------
// 設定
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Default)]
pub struct ServerCfg {
    pub name: String,
    pub command: String,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
    pub url: String,
    pub headers: BTreeMap<String, String>,
    pub enabled: bool,
    pub allow_background: bool,
    pub timeout_secs: u64,
    pub result_limit_chars: usize,
    pub tool_permissions: BTreeMap<String, String>, // allow | ask | deny
}

impl ServerCfg {
    pub fn transport(&self) -> &'static str {
        if !self.url.trim().is_empty() {
            "http"
        } else {
            "stdio"
        }
    }
    pub fn timeout(&self) -> Duration {
        Duration::from_secs(self.timeout_secs.clamp(1, 600))
    }
    fn from_value(name: &str, v: &Value) -> ServerCfg {
        let str_map = |key: &str| -> BTreeMap<String, String> {
            v.get(key)
                .and_then(|m| m.as_object())
                .map(|o| {
                    o.iter()
                        .filter_map(|(k, val)| val.as_str().map(|s| (k.clone(), s.to_string())))
                        .collect()
                })
                .unwrap_or_default()
        };
        ServerCfg {
            name: name.to_string(),
            command: v["command"].as_str().unwrap_or("").into(),
            args: v["args"]
                .as_array()
                .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect())
                .unwrap_or_default(),
            env: str_map("env"),
            url: v["url"].as_str().unwrap_or("").into(),
            headers: str_map("headers"),
            enabled: v["enabled"].as_bool().unwrap_or(false),
            allow_background: v["allowBackground"].as_bool().unwrap_or(false),
            timeout_secs: v["timeoutSecs"].as_u64().unwrap_or(30),
            result_limit_chars: v["resultLimitChars"]
                .as_u64()
                .map(|n| (n as usize).clamp(500, 200_000))
                .unwrap_or(DEFAULT_RESULT_LIMIT),
            tool_permissions: str_map("toolPermissions"),
        }
    }
    fn to_value(&self) -> Value {
        let mut v = json!({
            "enabled": self.enabled,
            "allowBackground": self.allow_background,
            "timeoutSecs": self.timeout_secs,
            "resultLimitChars": self.result_limit_chars,
        });
        if self.transport() == "http" {
            v["url"] = json!(self.url);
            if !self.headers.is_empty() {
                v["headers"] = json!(self.headers);
            }
        } else {
            v["command"] = json!(self.command);
            if !self.args.is_empty() {
                v["args"] = json!(self.args);
            }
            if !self.env.is_empty() {
                v["env"] = json!(self.env);
            }
        }
        if !self.tool_permissions.is_empty() {
            v["toolPermissions"] = json!(self.tool_permissions);
        }
        v
    }
    /// 回給 UI 的遮罩版：env/header 非 $VAR 引用的值一律遮罩
    pub fn masked_json(&self) -> Value {
        let mask_map = |m: &BTreeMap<String, String>| -> Value {
            let mut out = serde_json::Map::new();
            for (k, val) in m {
                out.insert(k.clone(), json!(mask_secret(val)));
            }
            Value::Object(out)
        };
        json!({
            "name": self.name,
            "transport": self.transport(),
            "enabled": self.enabled,
            "allowBackground": self.allow_background,
            "command": self.command,
            "args": self.args,
            "env": mask_map(&self.env),
            "url": self.url,
            "headers": mask_map(&self.headers),
            "timeoutSecs": self.timeout_secs,
            "resultLimitChars": self.result_limit_chars,
            "toolPermissions": self.tool_permissions,
        })
    }
}

pub fn mask_secret(v: &str) -> String {
    let t = v.trim();
    if t.is_empty() || is_var_ref(t) {
        v.to_string()
    } else {
        MASK.to_string()
    }
}

fn is_var_ref(s: &str) -> bool {
    // 整串就是 $VAR 或 ${VAR}，或以 Bearer $VAR 形式引用
    let check = |x: &str| -> bool {
        if let Some(rest) = x.strip_prefix("${") {
            rest.ends_with('}')
                && rest[..rest.len() - 1]
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_')
        } else if let Some(rest) = x.strip_prefix('$') {
            !rest.is_empty() && rest.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        } else {
            false
        }
    };
    check(s) || s.rsplit(' ').next().map(check).unwrap_or(false) && !s.contains(|c: char| c == '.' || c == '-')
}

/// 展開 $VAR / ${VAR} 環境變數引用；找不到變數明確報錯（不默默用空字串）
pub fn expand_vars(s: &str) -> Result<String, McpError> {
    let mut out = String::new();
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '$' && i + 1 < chars.len() {
            if chars[i + 1] == '$' {
                out.push('$');
                i += 2;
                continue;
            }
            let (name, next) = if chars[i + 1] == '{' {
                let mut j = i + 2;
                let mut name = String::new();
                while j < chars.len() && chars[j] != '}' {
                    name.push(chars[j]);
                    j += 1;
                }
                if j >= chars.len() {
                    return Err(McpError::config(format!("環境變數引用格式錯誤：{}", s)));
                }
                (name, j + 1)
            } else if chars[i + 1].is_ascii_alphabetic() || chars[i + 1] == '_' {
                let mut j = i + 1;
                let mut name = String::new();
                while j < chars.len() && (chars[j].is_ascii_alphanumeric() || chars[j] == '_') {
                    name.push(chars[j]);
                    j += 1;
                }
                (name, j)
            } else {
                out.push('$');
                i += 1;
                continue;
            };
            match std::env::var(&name) {
                Ok(v) => out.push_str(&v),
                Err(_) => {
                    return Err(McpError::config(format!(
                        "環境變數 {} 未設定（設定檔引用了 ${}）。請在啟動 Meowse 前設定該變數，密鑰不要明文寫進 mcp.json。",
                        name, name
                    )))
                }
            }
            i = next;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    Ok(out)
}

pub fn config_path(home: &Path) -> PathBuf {
    home.join("mcp.json")
}

/// 載入設定；回傳 (servers, 檔案是否存在)。解析失敗回 Err（不默默當空設定）
pub fn load_config(home: &Path) -> Result<(Vec<ServerCfg>, bool), String> {
    let path = config_path(home);
    if !path.exists() {
        return Ok((vec![], false));
    }
    let text = std::fs::read_to_string(&path).map_err(|e| format!("讀不到 mcp.json：{}", e))?;
    if text.trim().is_empty() {
        return Ok((vec![], true));
    }
    let v: Value =
        serde_json::from_str(&text).map_err(|e| format!("mcp.json 解析失敗：{}", e))?;
    let servers = v
        .get("mcpServers")
        .and_then(|m| m.as_object())
        .ok_or("mcp.json 格式錯誤：需要 {\"mcpServers\": {名稱: {...}}}")?;
    let mut out: Vec<ServerCfg> = servers
        .iter()
        .map(|(name, cfg)| ServerCfg::from_value(name, cfg))
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok((out, true))
}

pub fn save_config(home: &Path, servers: &[ServerCfg]) -> Result<(), String> {
    let mut map = serde_json::Map::new();
    for s in servers {
        if s.name.trim().is_empty() {
            return Err("MCP server 名稱不可為空".into());
        }
        map.insert(s.name.clone(), s.to_value());
    }
    let v = json!({ "mcpServers": Value::Object(map) });
    let text = serde_json::to_string_pretty(&v).map_err(|e| e.to_string())?;
    util::atomic_write(&config_path(home), text.as_bytes()).map_err(|e| e.to_string())
}

/// UI 送回的 server 陣列 -> ServerCfg；遮罩值保留舊設定原值
pub fn servers_from_ui(list: &[Value], old: &[ServerCfg]) -> Vec<ServerCfg> {
    list.iter()
        .filter_map(|v| {
            let name = v["name"].as_str()?.trim().to_string();
            if name.is_empty() {
                return None;
            }
            let mut cfg = ServerCfg::from_value(&name, v);
            if let Some(prev) = old.iter().find(|o| o.name == name) {
                for (k, val) in cfg.env.iter_mut() {
                    if val == MASK {
                        if let Some(orig) = prev.env.get(k) {
                            *val = orig.clone();
                        }
                    }
                }
                for (k, val) in cfg.headers.iter_mut() {
                    if val == MASK {
                        if let Some(orig) = prev.headers.get(k) {
                            *val = orig.clone();
                        }
                    }
                }
            }
            Some(cfg)
        })
        .collect()
}

// ---------------------------------------------------------------------------
// 錯誤分類（白話修法）
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct McpError {
    pub kind: String,
    pub message: String,
    pub hint: String,
}

impl McpError {
    fn new(kind: &str, message: String, hint: &str) -> Self {
        McpError { kind: kind.into(), message, hint: hint.into() }
    }
    pub fn config(message: String) -> Self {
        Self::new("config", message, "檢查 mcp.json 設定後再測試連線。")
    }
    pub fn to_json(&self) -> Value {
        json!({"ok": false, "error": self.message, "errorKind": self.kind, "hint": self.hint})
    }
}

impl std::fmt::Display for McpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}（{}）", self.message, self.hint)
    }
}

// ---------------------------------------------------------------------------
// 工具分類與權限
// ---------------------------------------------------------------------------

const READ_HINTS: &[&str] = &[
    "get", "list", "search", "read", "query", "fetch", "describe", "show", "view", "count",
    "check", "status", "find", "lookup", "inspect", "load", "download",
];
const WRITE_HINTS: &[&str] = &[
    "create", "update", "delete", "write", "send", "post", "put", "patch", "remove", "add",
    "edit", "execute", "run", "trigger", "merge", "close", "assign", "comment", "upload",
    "import", "insert", "drop", "move", "rename", "approve", "reject", "transition",
];

/// 判斷工具是否唯讀：annotations 優先，其次名稱動詞；不明預設當寫入（安全）
pub fn tool_is_read_only(tool: &Value) -> bool {
    let ann = tool.get("annotations");
    if let Some(b) = ann.and_then(|a| a.get("destructiveHint")).and_then(|v| v.as_bool()) {
        if b {
            return false;
        }
    }
    if let Some(b) = ann.and_then(|a| a.get("readOnlyHint")).and_then(|v| v.as_bool()) {
        return b;
    }
    let name = tool["name"].as_str().unwrap_or("").to_lowercase();
    let tokens: Vec<&str> = name.split(|c: char| !c.is_ascii_alphanumeric()).collect();
    if tokens.iter().any(|t| WRITE_HINTS.contains(t)) {
        return false;
    }
    tokens.iter().any(|t| READ_HINTS.contains(t))
}

/// 有效權限：per-tool 設定優先；預設讀 allow、寫 ask
pub fn effective_permission(cfg: &ServerCfg, tool: &Value) -> String {
    let name = tool["name"].as_str().unwrap_or("");
    if let Some(p) = cfg.tool_permissions.get(name) {
        let p = p.to_lowercase();
        if ["allow", "ask", "deny"].contains(&p.as_str()) {
            return p;
        }
    }
    if tool_is_read_only(tool) {
        "allow".into()
    } else {
        "ask".into()
    }
}

/// 截斷工具結果避免爆 context；回傳 (結果, 是否截斷)
pub fn truncate_result(mut result: Value, limit: usize) -> (Value, bool) {
    let mut truncated = false;
    if let Some(content) = result.get_mut("content").and_then(|c| c.as_array_mut()) {
        for block in content.iter_mut() {
            if let Some(text) = block.get_mut("text").and_then(|t| t.as_str().map(|s| s.to_string())) {
                if text.chars().count() > limit {
                    let cut: String = text.chars().take(limit).collect();
                    block["text"] = json!(format!(
                        "{}\n…（結果過長已截斷，共 {} 字，只顯示前 {} 字）",
                        cut,
                        text.chars().count(),
                        limit
                    ));
                    truncated = true;
                }
            }
            // 圖片等大型 base64 不進 context
            if block.get("type").and_then(|t| t.as_str()) == Some("image") {
                if let Some(data) = block.get("data").and_then(|d| d.as_str()) {
                    if data.len() > 200_000 {
                        block["data"] = json!("");
                        block["note"] = json!("圖片過大已省略");
                        truncated = true;
                    }
                }
            }
        }
    }
    if let Some(sc) = result.get("structuredContent") {
        let s = sc.to_string();
        if s.chars().count() > limit {
            let cut: String = s.chars().take(limit).collect();
            result["structuredContent"] = json!(format!("{}…（已截斷）", cut));
            truncated = true;
        }
    }
    (result, truncated)
}

// ---------------------------------------------------------------------------
// JSON-RPC 連線（stdio / streamable HTTP）
// ---------------------------------------------------------------------------

fn rpc_request(id: i64, method: &str, params: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
}

fn initialize_params() -> Value {
    json!({
        "protocolVersion": PROTOCOL_VERSION,
        "capabilities": {},
        "clientInfo": {"name": "meowse", "version": env!("CARGO_PKG_VERSION")},
    })
}

struct StdioConn {
    child: Mutex<Child>,
    stdin: Arc<Mutex<ChildStdin>>,
    pending: Arc<Mutex<HashMap<i64, Sender<Value>>>>,
    next_id: AtomicI64,
    stderr_tail: Arc<Mutex<String>>,
}

impl StdioConn {
    fn spawn(cfg: &ServerCfg) -> Result<StdioConn, McpError> {
        if cfg.command.trim().is_empty() {
            return Err(McpError::config(format!(
                "server「{}」沒有 command 也沒有 url",
                cfg.name
            )));
        }
        let mut cmd = Command::new(expand_vars(&cfg.command)?);
        for a in &cfg.args {
            cmd.arg(expand_vars(a)?);
        }
        for (k, v) in &cfg.env {
            cmd.env(k, expand_vars(v)?);
        }
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = cmd.spawn().map_err(|e| {
            McpError::new(
                "spawn",
                format!("無法啟動 MCP server「{}」的指令 {}：{}", cfg.name, cfg.command, e),
                "確認指令存在於 PATH 或填完整路徑；Windows 上 .cmd/.bat 需填完整檔名。",
            )
        })?;
        let stdin = Arc::new(Mutex::new(child.stdin.take().ok_or_else(|| {
            McpError::new("spawn", "無法取得 MCP server stdin".into(), "重試測試連線。")
        })?));
        let stdout = child.stdout.take().ok_or_else(|| {
            McpError::new("spawn", "無法取得 MCP server stdout".into(), "重試測試連線。")
        })?;
        let stderr_tail = Arc::new(Mutex::new(String::new()));
        if let Some(stderr) = child.stderr.take() {
            let tail = stderr_tail.clone();
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stderr);
                let mut line = String::new();
                loop {
                    line.clear();
                    match reader.read_line(&mut line) {
                        Ok(0) | Err(_) => break,
                        Ok(_) => {
                            let mut t = tail.lock().unwrap();
                            t.push_str(&line);
                            if t.len() > 4000 {
                                let cut = t.len() - 4000;
                                *t = t[cut..].to_string();
                            }
                        }
                    }
                }
            });
        }
        let pending: Arc<Mutex<HashMap<i64, Sender<Value>>>> =
            Arc::new(Mutex::new(HashMap::new()));
        {
            let pending = pending.clone();
            let stdin = stdin.clone();
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stdout);
                loop {
                    let mut raw: Vec<u8> = Vec::new();
                    use std::io::BufRead as _;
                    match reader.read_until(b'\n', &mut raw) {
                        Ok(0) | Err(_) => break,
                        Ok(_) => {}
                    }
                    let line = String::from_utf8_lossy(&raw);
                    let line = line.trim();
                    if line.is_empty() {
                        continue;
                    }
                    let v: Value = match serde_json::from_str(line) {
                        Ok(v) => v,
                        Err(_) => continue, // 非 JSON 行忽略（server 雜訊）
                    };
                    let id = v.get("id").and_then(|i| i.as_i64());
                    if v.get("method").is_some() && id.is_some() {
                        // server 反向請求（sampling/roots 等）：誠實回 method not found
                        let resp = json!({"jsonrpc":"2.0","id":id,
                            "error":{"code":-32601,"message":"Meowse MCP client 不支援此反向請求"}});
                        if let Ok(mut w) = stdin.lock() {
                            let _ = writeln!(w, "{}", resp);
                            let _ = w.flush();
                        }
                        continue;
                    }
                    if let Some(id) = id {
                        if let Some(tx) = pending.lock().unwrap().remove(&id) {
                            let _ = tx.send(v);
                        }
                    }
                    // notification 直接忽略
                }
                // 程序結束：喚醒所有等待者
                let mut p = pending.lock().unwrap();
                for (_, tx) in p.drain() {
                    let _ = tx.send(json!({"_meowse_dead": true}));
                }
            });
        }
        Ok(StdioConn {
            child: Mutex::new(child),
            stdin,
            pending,
            next_id: AtomicI64::new(1),
            stderr_tail,
        })
    }

    fn alive(&self) -> bool {
        self.child
            .lock()
            .map(|mut c| matches!(c.try_wait(), Ok(None)))
            .unwrap_or(false)
    }

    fn send(&self, v: &Value) -> Result<(), McpError> {
        let mut w = self.stdin.lock().unwrap();
        writeln!(w, "{}", v).map_err(|e| {
            McpError::new(
                "process_died",
                format!("寫入 MCP server stdin 失敗：{}", e),
                "server 程序可能已結束；重新測試連線會重啟它，並看 stderr 尾巴找原因。",
            )
        })?;
        w.flush().map_err(|e| {
            McpError::new("process_died", format!("MCP server stdin flush 失敗：{}", e), "重新測試連線。")
        })
    }

    fn request(&self, method: &str, params: Value, timeout: Duration) -> Result<Value, McpError> {
        if !self.alive() {
            return Err(McpError::new(
                "process_died",
                "MCP server 程序已結束".into(),
                "重新測試連線會重啟；stderr 尾巴通常有死亡原因。",
            ));
        }
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = channel();
        self.pending.lock().unwrap().insert(id, tx);
        if let Err(e) = self.send(&rpc_request(id, method, params)) {
            self.pending.lock().unwrap().remove(&id);
            return Err(e);
        }
        match rx.recv_timeout(timeout) {
            Ok(v) => {
                if v.get("_meowse_dead").is_some() {
                    Err(McpError::new(
                        "process_died",
                        "MCP server 程序在回應前結束".into(),
                        "看 stderr 尾巴找原因；重新測試連線會重啟。",
                    ))
                } else {
                    rpc_result(v)
                }
            }
            Err(_) => {
                self.pending.lock().unwrap().remove(&id);
                Err(McpError::new(
                    "timeout",
                    format!("MCP {} 逾時（{} 秒）", method, timeout.as_secs()),
                    "server 可能忙碌或卡住；可在設定調高 timeoutSecs，或檢查 server 狀態。",
                ))
            }
        }
    }

    fn notify(&self, method: &str) -> Result<(), McpError> {
        self.send(&json!({"jsonrpc": "2.0", "method": method}))
    }

    fn kill(&self) {
        if let Ok(mut c) = self.child.lock() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

fn rpc_result(v: Value) -> Result<Value, McpError> {
    if let Some(err) = v.get("error") {
        let msg = err["message"].as_str().unwrap_or("未知 RPC 錯誤");
        let code = err["code"].as_i64().unwrap_or(0);
        return Err(McpError::new(
            "rpc",
            format!("MCP server 回傳錯誤（code {}）：{}", code, msg),
            "這是 server 端的錯誤；檢查參數或 server 日誌。",
        ));
    }
    Ok(v.get("result").cloned().unwrap_or(json!(null)))
}

// ---- Streamable HTTP ----

struct HttpConn {
    host: String,
    port: u16,
    path: String,
    headers: Vec<(String, String)>,
    session_id: Mutex<Option<String>>,
    protocol_version: Mutex<String>,
    next_id: AtomicI64,
}

fn parse_http_url(url: &str) -> Result<(String, u16, String), McpError> {
    let url = expand_vars(url)?;
    if url.starts_with("https://") {
        return Err(McpError::new(
            "https_unsupported",
            format!("v0.3 的手寫 HTTP client 不支援 HTTPS：{}", url),
            "公司內網若只有 HTTPS：先用 stdio 方式在本機跑 MCP server，或請內網管理員開 http 埠；TLS 支援在後續版本評估。",
        ));
    }
    let rest = url.strip_prefix("http://").ok_or_else(|| {
        McpError::config(format!("MCP URL 必須以 http:// 開頭：{}", url))
    })?;
    let (authority, path) = match rest.find('/') {
        Some(i) => (&rest[..i], rest[i..].to_string()),
        None => (rest, "/mcp".to_string()),
    };
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) if p.chars().all(|c| c.is_ascii_digit()) => {
            (h.to_string(), p.parse::<u16>().unwrap_or(80))
        }
        _ => (authority.to_string(), 80),
    };
    if host.is_empty() {
        return Err(McpError::config(format!("MCP URL 缺少主機：{}", url)));
    }
    Ok((host, port, path))
}

impl HttpConn {
    fn new(cfg: &ServerCfg) -> Result<HttpConn, McpError> {
        let (host, port, path) = parse_http_url(&cfg.url)?;
        let mut headers = Vec::new();
        for (k, v) in &cfg.headers {
            headers.push((k.clone(), expand_vars(v)?));
        }
        Ok(HttpConn {
            host,
            port,
            path,
            headers,
            session_id: Mutex::new(None),
            protocol_version: Mutex::new(PROTOCOL_VERSION.into()),
            next_id: AtomicI64::new(1),
        })
    }

    /// POST 一則 JSON-RPC；通知回 Ok(None)
    fn post(&self, payload: &Value, timeout: Duration) -> Result<Option<Value>, McpError> {
        let addr = format!("{}:{}", self.host, self.port);
        let sock = addr
            .to_socket_addrs()
            .map_err(|e| {
                McpError::new(
                    "connect",
                    format!("無法解析 MCP 主機 {}：{}", addr, e),
                    "確認公司內網 DNS / 主機名稱正確，且這台機器在公司網路內。",
                )
            })?
            .next()
            .ok_or_else(|| {
                McpError::new("connect", format!("找不到 MCP 主機 {}", addr), "確認主機名稱與網路。")
            })?;
        let mut stream = TcpStream::connect_timeout(&sock, timeout).map_err(|e| {
            let kind = if e.kind() == std::io::ErrorKind::TimedOut { "timeout" } else { "connect" };
            McpError::new(
                kind,
                format!("連不上 MCP server {}：{}", addr, e),
                "確認 server 有啟動、埠正確、防火牆/內網路由可達。",
            )
        })?;
        let _ = stream.set_read_timeout(Some(timeout));
        let _ = stream.set_write_timeout(Some(timeout));
        let body = payload.to_string();
        let mut req = format!(
            "POST {} HTTP/1.1\r\nHost: {}\r\nContent-Type: application/json\r\nAccept: application/json, text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n",
            self.path,
            addr,
            body.len()
        );
        if let Some(sid) = self.session_id.lock().unwrap().clone() {
            req.push_str(&format!("Mcp-Session-Id: {}\r\n", sid));
        }
        let pv = self.protocol_version.lock().unwrap().clone();
        req.push_str(&format!("MCP-Protocol-Version: {}\r\n", pv));
        for (k, v) in &self.headers {
            // header 值可能含密鑰，只寫進請求、不進 log
            req.push_str(&format!("{}: {}\r\n", k, v));
        }
        req.push_str("\r\n");
        req.push_str(&body);
        stream.write_all(req.as_bytes()).map_err(|e| {
            McpError::new("connect", format!("送出 MCP 請求失敗：{}", e), "重新測試連線。")
        })?;

        let mut raw = Vec::new();
        let mut buf = [0u8; 8192];
        loop {
            match stream.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    raw.extend_from_slice(&buf[..n]);
                    if raw.len() > 32 * 1024 * 1024 {
                        return Err(McpError::new(
                            "protocol",
                            "MCP 回應過大（>32MB）已中止".into(),
                            "檢查 server 是否回傳異常大量資料。",
                        ));
                    }
                }
                Err(e) => {
                    let kind =
                        if e.kind() == std::io::ErrorKind::WouldBlock
                            || e.kind() == std::io::ErrorKind::TimedOut
                        {
                            "timeout"
                        } else {
                            "connect"
                        };
                    return Err(McpError::new(
                        kind,
                        format!("讀取 MCP 回應失敗：{}", e),
                        "server 可能逾時或中斷；調高 timeoutSecs 或檢查 server 狀態。",
                    ));
                }
            }
        }
        let text = String::from_utf8_lossy(&raw).to_string();
        let (head, resp_body) = text
            .split_once("\r\n\r\n")
            .ok_or_else(|| McpError::new("protocol", "MCP HTTP 回應格式錯誤".into(), "確認 URL 指向 MCP endpoint（通常 /mcp）。"))?;
        let status: u16 = head
            .lines()
            .next()
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        let mut resp_headers: HashMap<String, String> = HashMap::new();
        for line in head.lines().skip(1) {
            if let Some((k, v)) = line.split_once(':') {
                resp_headers.insert(k.trim().to_lowercase(), v.trim().to_string());
            }
        }
        if let Some(sid) = resp_headers.get("mcp-session-id") {
            *self.session_id.lock().unwrap() = Some(sid.clone());
        }
        let decoded = if resp_headers
            .get("transfer-encoding")
            .map(|v| v.to_lowercase().contains("chunked"))
            .unwrap_or(false)
        {
            decode_chunked(resp_body)
        } else {
            resp_body.to_string()
        };
        match status {
            200..=299 => {}
            401 => {
                return Err(McpError::new(
                    "unauthorized",
                    "MCP server 回 401 未授權".into(),
                    "檢查 headers 的認證（建議用 $VAR 引用 token），或向內網管理員確認存取權限。",
                ))
            }
            403 => {
                return Err(McpError::new(
                    "forbidden",
                    "MCP server 回 403 禁止存取".into(),
                    "帳號/token 權限不足，或來源 IP 不在允許清單；向內網管理員確認。",
                ))
            }
            404 => {
                return Err(McpError::new(
                    "not_found",
                    format!("MCP endpoint 不存在（404）：{}", self.path),
                    "確認 URL 路徑（streamable HTTP 通常是 /mcp）。",
                ))
            }
            _ => {
                return Err(McpError::new(
                    "http",
                    format!("MCP server 回 HTTP {}：{}", status, decoded.chars().take(300).collect::<String>()),
                    "看 server 日誌；確認 URL 與 server 版本支援 streamable HTTP。",
                ))
            }
        }
        if status == 202 || decoded.trim().is_empty() {
            return Ok(None);
        }
        let ctype = resp_headers.get("content-type").cloned().unwrap_or_default();
        if ctype.contains("text/event-stream") {
            // SSE：找含 result/error 的 data 行（最後一則為準）
            let mut found: Option<Value> = None;
            for line in decoded.lines() {
                if let Some(data) = line.strip_prefix("data:") {
                    if let Ok(v) = serde_json::from_str::<Value>(data.trim()) {
                        if v.get("result").is_some() || v.get("error").is_some() {
                            found = Some(v);
                        }
                    }
                }
            }
            return match found {
                Some(v) => Ok(Some(v)),
                None => Err(McpError::new(
                    "protocol",
                    "MCP SSE 回應中找不到 JSON-RPC 結果".into(),
                    "server 的 streamable HTTP 實作可能不完整；確認 server 版本。",
                )),
            };
        }
        let v: Value = serde_json::from_str(decoded.trim()).map_err(|e| {
            McpError::new(
                "protocol",
                format!("MCP 回應不是合法 JSON：{}", e),
                "確認 URL 指向 MCP endpoint，不是一般網頁。",
            )
        })?;
        Ok(Some(v))
    }

    fn request(&self, method: &str, params: Value, timeout: Duration) -> Result<Value, McpError> {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        match self.post(&rpc_request(id, method, params), timeout)? {
            Some(v) => rpc_result(v),
            None => Err(McpError::new(
                "protocol",
                format!("MCP {} 沒有回傳結果", method),
                "server 可能只回 202；確認 streamable HTTP 實作完整。",
            )),
        }
    }

    fn notify(&self, method: &str, timeout: Duration) -> Result<(), McpError> {
        let _ = self.post(&json!({"jsonrpc": "2.0", "method": method}), timeout)?;
        Ok(())
    }
}

fn decode_chunked(body: &str) -> String {
    let mut out = String::new();
    let mut rest = body;
    loop {
        let Some(nl) = rest.find("\r\n") else { break };
        let size = usize::from_str_radix(rest[..nl].trim(), 16).unwrap_or(0);
        if size == 0 {
            break;
        }
        let start = nl + 2;
        let end = (start + size).min(rest.len());
        out.push_str(&rest[start..end]);
        rest = &rest[(end + 2).min(rest.len())..];
    }
    out
}

enum Conn {
    Stdio(StdioConn),
    Http(HttpConn),
}

impl Conn {
    fn request(&self, method: &str, params: Value, timeout: Duration) -> Result<Value, McpError> {
        match self {
            Conn::Stdio(c) => c.request(method, params, timeout),
            Conn::Http(c) => c.request(method, params, timeout),
        }
    }
    fn notify(&self, method: &str, timeout: Duration) -> Result<(), McpError> {
        match self {
            Conn::Stdio(c) => c.notify(method),
            Conn::Http(c) => c.notify(method, timeout),
        }
    }
    fn stderr_tail(&self) -> String {
        match self {
            Conn::Stdio(c) => c.stderr_tail.lock().unwrap().clone(),
            Conn::Http(_) => String::new(),
        }
    }
    fn alive(&self) -> bool {
        match self {
            Conn::Stdio(c) => c.alive(),
            Conn::Http(_) => true,
        }
    }
    fn kill(&self) {
        if let Conn::Stdio(c) = self {
            c.kill();
        }
    }
}

// ---------------------------------------------------------------------------
// Manager：連線池 + 狀態 + 工具清單快取
// ---------------------------------------------------------------------------

#[derive(Clone, Default)]
pub struct ServerStatus {
    pub state: String, // unknown | connected | error
    pub detail: String,
    pub tools: Vec<Value>,
    pub server_info: Value,
    pub protocol_version: String,
    pub stderr_tail: String,
}

pub struct McpManager {
    pub home: PathBuf,
    conns: Mutex<HashMap<String, Arc<Conn>>>,
    status: Mutex<HashMap<String, ServerStatus>>,
}

impl McpManager {
    pub fn new(home: PathBuf) -> McpManager {
        McpManager { home, conns: Mutex::new(HashMap::new()), status: Mutex::new(HashMap::new()) }
    }

    pub fn servers(&self) -> Result<(Vec<ServerCfg>, bool), String> {
        load_config(&self.home)
    }

    pub fn find(&self, name: &str) -> Result<ServerCfg, McpError> {
        let (servers, _) = self.servers().map_err(McpError::config)?;
        servers
            .into_iter()
            .find(|s| s.name == name)
            .ok_or_else(|| McpError::config(format!("找不到 MCP server「{}」", name)))
    }

    /// 設定變更後清掉連線與狀態（stdio 程序 kill，下次使用重連）
    pub fn invalidate(&self) {
        let conns: Vec<Arc<Conn>> = self.conns.lock().unwrap().drain().map(|(_, c)| c).collect();
        for c in conns {
            c.kill();
        }
        self.status.lock().unwrap().clear();
    }

    fn connect(&self, cfg: &ServerCfg, force: bool) -> Result<Arc<Conn>, McpError> {
        if !force {
            if let Some(c) = self.conns.lock().unwrap().get(&cfg.name).cloned() {
                if c.alive() {
                    return Ok(c);
                }
            }
        }
        if let Some(old) = self.conns.lock().unwrap().remove(&cfg.name) {
            old.kill();
        }
        let conn = if cfg.transport() == "http" {
            Conn::Http(HttpConn::new(cfg)?)
        } else {
            Conn::Stdio(StdioConn::spawn(cfg)?)
        };
        let timeout = cfg.timeout();
        let init = conn.request("initialize", initialize_params(), timeout).map_err(|e| {
            conn.kill();
            e
        })?;
        let negotiated = init["protocolVersion"]
            .as_str()
            .unwrap_or(PROTOCOL_VERSION)
            .to_string();
        if let Conn::Http(h) = &conn {
            *h.protocol_version.lock().unwrap() = negotiated.clone();
        }
        conn.notify("notifications/initialized", timeout)?;
        {
            let mut st = self.status.lock().unwrap();
            let entry = st.entry(cfg.name.clone()).or_default();
            entry.server_info = init.get("serverInfo").cloned().unwrap_or(json!(null));
            entry.protocol_version = negotiated;
        }
        let conn = Arc::new(conn);
        self.conns.lock().unwrap().insert(cfg.name.clone(), conn.clone());
        Ok(conn)
    }

    fn list_tools_conn(&self, cfg: &ServerCfg, conn: &Conn) -> Result<Vec<Value>, McpError> {
        let mut tools = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let params = match &cursor {
                Some(c) => json!({"cursor": c}),
                None => json!({}),
            };
            let result = conn.request("tools/list", params, cfg.timeout())?;
            if let Some(arr) = result["tools"].as_array() {
                tools.extend(arr.iter().cloned());
            }
            cursor = result["nextCursor"].as_str().map(|s| s.to_string());
            if cursor.is_none() || tools.len() > 1000 {
                break;
            }
        }
        Ok(tools)
    }

    fn decorate_tools(&self, cfg: &ServerCfg, tools: &[Value]) -> Vec<Value> {
        tools
            .iter()
            .map(|t| {
                json!({
                    "name": t["name"],
                    "description": t["description"].as_str().unwrap_or(""),
                    "inputSchema": t.get("inputSchema").cloned().unwrap_or(json!({"type":"object"})),
                    "annotations": t.get("annotations").cloned().unwrap_or(json!(null)),
                    "readOnly": tool_is_read_only(t),
                    "permission": effective_permission(cfg, t),
                    "server": cfg.name,
                })
            })
            .collect()
    }

    fn record_error(&self, name: &str, e: &McpError, stderr_tail: String) {
        let mut st = self.status.lock().unwrap();
        let entry = st.entry(name.to_string()).or_default();
        entry.state = "error".into();
        entry.detail = format!("{}（{}）", e.message, e.hint);
        if !stderr_tail.is_empty() {
            entry.stderr_tail = stderr_tail;
        }
    }

    /// 測試連線：強制重連 + initialize + tools/list
    pub fn test(&self, name: &str) -> Value {
        let cfg = match self.find(name) {
            Ok(c) => c,
            Err(e) => return e.to_json(),
        };
        match self.connect(&cfg, true).and_then(|conn| {
            let tools = self.list_tools_conn(&cfg, &conn)?;
            Ok((conn, tools))
        }) {
            Ok((conn, tools)) => {
                let decorated = self.decorate_tools(&cfg, &tools);
                let (server_info, pv) = {
                    let mut st = self.status.lock().unwrap();
                    let entry = st.entry(cfg.name.clone()).or_default();
                    entry.state = "connected".into();
                    entry.detail = format!("已連接，{} 個工具", tools.len());
                    entry.tools = tools;
                    entry.stderr_tail = conn.stderr_tail();
                    (entry.server_info.clone(), entry.protocol_version.clone())
                };
                json!({"ok": true, "server": cfg.name, "serverInfo": server_info,
                       "protocolVersion": pv, "tools": decorated})
            }
            Err(e) => {
                let tail = self
                    .conns
                    .lock()
                    .unwrap()
                    .get(name)
                    .map(|c| c.stderr_tail())
                    .unwrap_or_default();
                self.record_error(name, &e, tail.clone());
                let mut v = e.to_json();
                v["server"] = json!(name);
                v["stderrTail"] = json!(tail);
                v
            }
        }
    }

    /// 取得某 server 工具清單（必要時連線；已連線用快取，force 重新列）
    pub fn tools(&self, name: &str, force: bool) -> Result<Vec<Value>, McpError> {
        let cfg = self.find(name)?;
        if !force {
            let st = self.status.lock().unwrap();
            if let Some(s) = st.get(name) {
                if s.state == "connected" && !s.tools.is_empty() {
                    return Ok(self.decorate_tools(&cfg, &s.tools));
                }
            }
        }
        let conn = self.connect(&cfg, false)?;
        let tools = self.list_tools_conn(&cfg, &conn).map_err(|e| {
            self.record_error(name, &e, conn.stderr_tail());
            e
        })?;
        {
            let mut st = self.status.lock().unwrap();
            let entry = st.entry(name.to_string()).or_default();
            entry.state = "connected".into();
            entry.detail = format!("已連接，{} 個工具", tools.len());
            entry.tools = tools.clone();
        }
        Ok(self.decorate_tools(&cfg, &tools))
    }

    /// 所有啟用 server 的工具（給 agent mcp_list）；連不上的誠實標示錯誤
    pub fn all_tools(&self) -> Value {
        let (servers, _) = self.servers().unwrap_or_default();
        let mut out = Vec::new();
        for cfg in servers.iter().filter(|s| s.enabled) {
            match self.tools(&cfg.name, false) {
                Ok(tools) => out.push(json!({
                    "server": cfg.name, "transport": cfg.transport(),
                    "allowBackground": cfg.allow_background, "tools": tools,
                })),
                Err(e) => out.push(json!({
                    "server": cfg.name, "transport": cfg.transport(),
                    "allowBackground": cfg.allow_background, "tools": [],
                    "error": e.message, "errorKind": e.kind, "hint": e.hint,
                })),
            }
        }
        json!({"servers": out})
    }

    /// 原始呼叫（權限判定由呼叫端做完）；結果截斷
    pub fn call_raw(
        &self,
        cfg: &ServerCfg,
        tool: &str,
        arguments: Value,
    ) -> Result<Value, McpError> {
        let conn = self.connect(cfg, false)?;
        let params = json!({"name": tool, "arguments": arguments});
        match conn.request("tools/call", params, cfg.timeout()) {
            Ok(result) => {
                let (result, truncated) = truncate_result(result, cfg.result_limit_chars);
                Ok(json!({"ok": true, "server": cfg.name, "tool": tool,
                          "result": result, "truncated": truncated}))
            }
            Err(e) => {
                if e.kind == "process_died" || e.kind == "connect" {
                    if let Some(old) = self.conns.lock().unwrap().remove(&cfg.name) {
                        old.kill();
                    }
                    self.record_error(&cfg.name, &e, conn.stderr_tail());
                }
                Err(e)
            }
        }
    }

    /// UI 列表 JSON（含狀態與快取工具）
    pub fn list_json(&self) -> Value {
        let path = config_path(&self.home);
        match self.servers() {
            Ok((servers, exists)) => {
                let st = self.status.lock().unwrap();
                let list: Vec<Value> = servers
                    .iter()
                    .map(|cfg| {
                        let mut v = cfg.masked_json();
                        let s = st.get(&cfg.name);
                        let (state, detail, tools) = if !cfg.enabled {
                            ("disabled", "未啟用".to_string(), vec![])
                        } else if let Some(s) = s {
                            (
                                if s.state.is_empty() { "unknown" } else { s.state.as_str() },
                                s.detail.clone(),
                                self.decorate_tools(cfg, &s.tools),
                            )
                        } else {
                            ("unknown", "尚未測試連線".to_string(), vec![])
                        };
                        v["status"] = json!(state);
                        v["statusDetail"] = json!(detail);
                        v["toolCount"] = json!(tools.len());
                        v["tools"] = json!(tools);
                        v["serverInfo"] =
                            s.map(|x| x.server_info.clone()).unwrap_or(json!(null));
                        v["protocolVersion"] =
                            json!(s.map(|x| x.protocol_version.clone()).unwrap_or_default());
                        v["stderrTail"] =
                            json!(s.map(|x| x.stderr_tail.clone()).unwrap_or_default());
                        v
                    })
                    .collect();
                json!({"configPath": path.display().to_string(), "exists": exists,
                       "parseError": "", "servers": list})
            }
            Err(e) => json!({"configPath": path.display().to_string(), "exists": true,
                             "parseError": e, "servers": []}),
        }
    }

    /// doctor 用摘要（不主動連線，只報設定與已知狀態；test=true 時逐一測啟用者）
    pub fn doctor_json(&self, test: bool) -> Value {
        let (servers, exists) = self.servers().unwrap_or_default();
        let mut rows = Vec::new();
        for cfg in &servers {
            if test && cfg.enabled {
                let _ = self.test(&cfg.name);
            }
            let st = self.status.lock().unwrap();
            let s = st.get(&cfg.name);
            rows.push(json!({
                "name": cfg.name, "transport": cfg.transport(), "enabled": cfg.enabled,
                "allowBackground": cfg.allow_background,
                "status": if !cfg.enabled { "disabled" }
                          else { s.map(|x| x.state.as_str()).filter(|x| !x.is_empty()).unwrap_or("unknown") },
                "toolCount": s.map(|x| x.tools.len()).unwrap_or(0),
                "detail": s.map(|x| x.detail.clone()).unwrap_or_default(),
            }));
        }
        json!({"configPath": config_path(&self.home).display().to_string(),
               "exists": exists, "servers": rows})
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake_path() -> String {
        format!("{}/tools/fake-mcp.py", env!("CARGO_MANIFEST_DIR"))
    }

    fn temp_home(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("meowse-mcp-test-{}-{}", tag, std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        dir
    }

    #[test]
    fn var_expansion_and_masking() {
        std::env::set_var("MEOWSE_TEST_TOKEN_X", "s3cret");
        assert_eq!(expand_vars("Bearer $MEOWSE_TEST_TOKEN_X").unwrap(), "Bearer s3cret");
        assert_eq!(expand_vars("${MEOWSE_TEST_TOKEN_X}").unwrap(), "s3cret");
        assert!(expand_vars("$MEOWSE_NOT_SET_XYZ").is_err());
        assert_eq!(mask_secret("$MEOWSE_TEST_TOKEN_X"), "$MEOWSE_TEST_TOKEN_X");
        assert_eq!(mask_secret("Bearer $MEOWSE_TEST_TOKEN_X"), "Bearer $MEOWSE_TEST_TOKEN_X");
        assert_eq!(mask_secret("plain-secret"), MASK);
    }

    #[test]
    fn permission_classification() {
        let cfg = ServerCfg::default();
        let read = json!({"name": "search_issues", "annotations": {"readOnlyHint": true}});
        let write = json!({"name": "create_issue"});
        let unknown = json!({"name": "frobnicate"});
        let destructive =
            json!({"name": "get_and_purge", "annotations": {"destructiveHint": true}});
        assert_eq!(effective_permission(&cfg, &read), "allow");
        assert_eq!(effective_permission(&cfg, &write), "ask");
        assert_eq!(effective_permission(&cfg, &unknown), "ask");
        assert_eq!(effective_permission(&cfg, &destructive), "ask");
        let mut cfg2 = ServerCfg::default();
        cfg2.tool_permissions.insert("create_issue".into(), "deny".into());
        assert_eq!(effective_permission(&cfg2, &write), "deny");
    }

    #[test]
    fn config_roundtrip_masked_preserve() {
        let home = temp_home("cfg");
        let mut cfg = ServerCfg {
            name: "gitlab".into(),
            url: "http://gitlab-mcp.intra/mcp".into(),
            enabled: true,
            timeout_secs: 30,
            ..Default::default()
        };
        cfg.headers.insert("Authorization".into(), "Bearer $GITLAB_TOKEN".into());
        cfg.headers.insert("X-Api-Key".into(), "plainkey".into());
        save_config(&home, &[cfg]).unwrap();
        let (loaded, exists) = load_config(&home).unwrap();
        assert!(exists);
        assert_eq!(loaded.len(), 1);
        assert!(!loaded[0].allow_background);
        let masked = loaded[0].masked_json();
        assert_eq!(masked["headers"]["Authorization"], "Bearer $GITLAB_TOKEN");
        assert_eq!(masked["headers"]["X-Api-Key"], MASK);
        // UI 送回遮罩值 -> 保留原值
        let ui = vec![json!({"name":"gitlab","url":"http://gitlab-mcp.intra/mcp","enabled":true,
            "headers":{"Authorization":"Bearer $GITLAB_TOKEN","X-Api-Key":MASK}})];
        let back = servers_from_ui(&ui, &loaded);
        assert_eq!(back[0].headers["X-Api-Key"], "plainkey");
    }

    #[test]
    fn stdio_fake_server_integration() {
        let home = temp_home("stdio");
        let cfg = ServerCfg {
            name: "fake".into(),
            command: "python3".into(),
            args: vec![fake_path(), "stdio".into()],
            enabled: true,
            timeout_secs: 10,
            ..Default::default()
        };
        save_config(&home, &[cfg]).unwrap();
        let mgr = McpManager::new(home);
        let t = mgr.test("fake");
        assert_eq!(t["ok"], true, "test failed: {}", t);
        let tools = t["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 3);
        let search = tools.iter().find(|x| x["name"] == "search_issues").unwrap();
        assert_eq!(search["permission"], "allow");
        let create = tools.iter().find(|x| x["name"] == "create_issue").unwrap();
        assert_eq!(create["permission"], "ask");
        let cfg = mgr.find("fake").unwrap();
        let out = mgr.call_raw(&cfg, "search_issues", json!({"query": "bug"})).unwrap();
        assert_eq!(out["ok"], true);
        let text = out["result"]["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("bug"), "{}", text);
        // 會出錯的工具 -> rpc error 分類
        let err = mgr.call_raw(&cfg, "explode", json!({})).unwrap_err();
        assert_eq!(err.kind, "rpc");
        mgr.invalidate();
    }

    #[test]
    fn http_fake_server_integration() {
        // 找空埠
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let mut child = Command::new("python3")
            .args([fake_path(), "http".into(), port.to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        // 等 server 起來
        let mut up = false;
        for _ in 0..50 {
            if TcpStream::connect(("127.0.0.1", port)).is_ok() {
                up = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        assert!(up, "fake http mcp did not start");
        let home = temp_home("http");
        let cfg = ServerCfg {
            name: "fakehttp".into(),
            url: format!("http://127.0.0.1:{}/mcp", port),
            enabled: true,
            timeout_secs: 10,
            ..Default::default()
        };
        save_config(&home, &[cfg]).unwrap();
        let mgr = McpManager::new(home);
        let t = mgr.test("fakehttp");
        assert_eq!(t["ok"], true, "http test failed: {}", t);
        assert_eq!(t["tools"].as_array().unwrap().len(), 3);
        let cfg = mgr.find("fakehttp").unwrap();
        // tools/call 走 SSE 回應
        let out = mgr.call_raw(&cfg, "search_issues", json!({"query": "x"})).unwrap();
        assert_eq!(out["ok"], true);
        // 404 分類
        let mut bad = cfg.clone();
        bad.name = "bad".into();
        bad.url = format!("http://127.0.0.1:{}/nope", port);
        save_config(&mgr.home, &[cfg.clone(), bad]).unwrap();
        let t2 = mgr.test("bad");
        assert_eq!(t2["ok"], false);
        assert_eq!(t2["errorKind"], "not_found");
        let _ = child.kill();
        let _ = child.wait();
    }

    #[test]
    fn https_rejected_honestly() {
        let err = parse_http_url("https://gitlab-mcp.intra/mcp").unwrap_err();
        assert_eq!(err.kind, "https_unsupported");
    }

    #[test]
    fn truncate_long_result() {
        let long = "x".repeat(5000);
        let (out, truncated) =
            truncate_result(json!({"content":[{"type":"text","text":long}]}), 1000);
        assert!(truncated);
        assert!(out["content"][0]["text"].as_str().unwrap().contains("已截斷"));
    }
}
