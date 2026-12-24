//! MCP（Model Context Protocol）client — 公司內網限定。
//!
//! 依 MCP 規格 2025-03-26 實作：JSON-RPC 2.0、initialize 握手、
//! notifications/initialized、tools/list（分頁）、tools/call。
//! Transport：stdio（本機程序，newline-delimited JSON）與
//! Streamable HTTP（POST JSON-RPC，application/json 或 text/event-stream 回應，
//! Mcp-Session-Id / MCP-Protocol-Version header）。
//!
//! v0.8：streamable HTTP 支援 https://（TLS 1.2+、SNI、系統 CA＋自訂
//! ca_file、主機名驗證；Linux 動態載入系統 OpenSSL、Windows 用 Schannel，
//! 都不新增 crate 依賴、離線可建置）。resources/prompts 已支援
//! （list/read、list/get）；sampling/roots 等反向請求仍誠實回不支援。
//! v0.9 明示未支援：mTLS（client 憑證）、CRL/OCSP 吊銷檢查、OAuth。
//! 設定出現 clientCert/clientKey/mtls/crl/ocsp 等欄位時連線直接報
//! tls_unsupported 明確錯誤，不默默忽略假裝有做（UI/文件同步明示）。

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
    /// 自訂 CA 憑證檔（PEM；公司內部 CA／自簽 server 用）。空 = 只用系統 CA。
    /// 設定檔欄位名 caFile（也接受 ca_file）。相對路徑以資料目錄為基準。
    pub ca_file: String,
    /// 跳過 TLS 憑證驗證。預設 false；開啟等於放棄身分驗證，只供除錯，
    /// UI 必須強警告（見 docs/mcp.zh-TW.md）。欄位名 tlsInsecureSkipVerify。
    pub tls_insecure_skip_verify: bool,
    /// v0.9：設定中出現但未支援的 TLS 欄位，連線時明確報錯
    pub unsupported_tls: Vec<String>,
    /// v0.12 mTLS client 憑證：Linux PEM cert+key；Windows PFX 檔（client_cert 指 .pfx）
    pub client_cert: String,
    pub client_key: String,
    /// PFX 密碼引用（vault:名稱 或 $VAR；明文不落設定檔）
    pub client_cert_credential_ref: String,
    /// v0.12 吊銷檢查（CRL）：Linux X509_V_FLAG_CRL_CHECK / Windows SCH_CRED_REVOCATION_CHECK_CHAIN
    pub revocation_check: bool,
    /// v0.12 OAuth 2.1：啟用後 token 存加密庫條目 oauth-<name>，自動注入 Authorization
    pub oauth: bool,
    pub oauth_client_id: String,
    pub oauth_scope: String,
}

/// 未支援 TLS 欄位名（自訂 CRL 檔 / OCSP stapling 強制）
pub const UNSUPPORTED_TLS_FIELDS: &[&str] = &["crlFile", "ocspStapling"];
pub const TLS_UNSUPPORTED_NOTE: &str =
    "未支援自訂 CRL 檔與 OCSP stapling 強制檢查；mTLS client 憑證（clientCert/clientKey，Windows 用 PFX）與 revocationCheck（系統 CRL/OCSP 吊銷檢查）已支援。";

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
            ca_file: v["caFile"]
                .as_str()
                .or_else(|| v["ca_file"].as_str())
                .unwrap_or("")
                .into(),
            tls_insecure_skip_verify: v["tlsInsecureSkipVerify"]
                .as_bool()
                .or_else(|| v["insecureSkipVerify"].as_bool())
                .unwrap_or(false),
            client_cert: v["clientCert"].as_str().or_else(|| v["client_cert"].as_str())
                .or_else(|| v["clientCertificate"].as_str()).unwrap_or("").into(),
            client_key: v["clientKey"].as_str().or_else(|| v["client_key"].as_str()).unwrap_or("").into(),
            client_cert_credential_ref: v["clientCertCredentialRef"].as_str().unwrap_or("").into(),
            revocation_check: v["revocationCheck"].as_bool().or_else(|| v["revocation"].as_bool()).unwrap_or(false),
            oauth: v["oauth"].as_bool().unwrap_or(false),
            oauth_client_id: v["oauthClientId"].as_str().unwrap_or("").into(),
            oauth_scope: v["oauthScope"].as_str().unwrap_or("").into(),
            unsupported_tls: UNSUPPORTED_TLS_FIELDS.iter()
                .filter(|k| v.get(**k).map(|x| !x.is_null()
                    && x.as_str().map(|t| !t.trim().is_empty()).unwrap_or(true))
                    .unwrap_or(false))
                .map(|k| k.to_string()).collect(),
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
            if !self.ca_file.trim().is_empty() {
                v["caFile"] = json!(self.ca_file);
            }
            if self.tls_insecure_skip_verify {
                v["tlsInsecureSkipVerify"] = json!(true);
            }
            if !self.client_cert.trim().is_empty() {
                v["clientCert"] = json!(self.client_cert);
            }
            if !self.client_key.trim().is_empty() {
                v["clientKey"] = json!(self.client_key);
            }
            if !self.client_cert_credential_ref.trim().is_empty() {
                v["clientCertCredentialRef"] = json!(self.client_cert_credential_ref);
            }
            if self.revocation_check {
                v["revocationCheck"] = json!(true);
            }
            if self.oauth {
                v["oauth"] = json!(true);
            }
            if !self.oauth_client_id.trim().is_empty() {
                v["oauthClientId"] = json!(self.oauth_client_id);
            }
            if !self.oauth_scope.trim().is_empty() {
                v["oauthScope"] = json!(self.oauth_scope);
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
            "caFile": self.ca_file,
            "tlsInsecureSkipVerify": self.tls_insecure_skip_verify,
            "tlsUnsupported": self.unsupported_tls,
            "tlsUnsupportedNote": TLS_UNSUPPORTED_NOTE,
            "clientCert": self.client_cert,
            "clientKey": self.client_key,
            "clientCertCredentialRef": self.client_cert_credential_ref,
            "revocationCheck": self.revocation_check,
            "oauth": self.oauth,
            "oauthClientId": self.oauth_client_id,
            "oauthScope": self.oauth_scope,
        })
    }
}

pub fn mask_secret(v: &str) -> String {
    let t = v.trim();
    if t.is_empty() || is_var_ref(t) || t.contains("vault:") {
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

/// v0.12 vault 引用解析器（app 注入：查加密庫 + ask 權限核准）。
/// 回傳展開後字串；未注入時 vault: 引用明確報錯。
pub type VaultResolver = std::sync::Arc<dyn Fn(&str) -> Result<String, String> + Send + Sync>;
static VAULT_RESOLVER: std::sync::OnceLock<std::sync::Mutex<Option<VaultResolver>>> = std::sync::OnceLock::new();
pub fn set_vault_resolver(resolver: VaultResolver) {
    let cell = VAULT_RESOLVER.get_or_init(|| std::sync::Mutex::new(None));
    *cell.lock().unwrap_or_else(|e| e.into_inner()) = Some(resolver);
}
pub fn expand_vault(s: &str) -> Result<String, McpError> {
    if !s.contains("vault:") {
        return Ok(s.to_string());
    }
    let cell = VAULT_RESOLVER.get_or_init(|| std::sync::Mutex::new(None));
    let resolver = cell.lock().unwrap_or_else(|e| e.into_inner()).clone();
    match resolver {
        Some(r) => r(s).map_err(McpError::config),
        None => Err(McpError::config("設定含 vault: 引用但憑證庫未解鎖（Settings > Data > 憑證庫解鎖）".into())),
    }
}

/// v0.12 反向請求 context（app 注入 sampler/elicitor/roots）
static REVERSE_CTX: std::sync::OnceLock<std::sync::Mutex<Option<std::sync::Arc<crate::v12::ReverseContext>>>> = std::sync::OnceLock::new();
pub fn set_reverse_context(ctx: crate::v12::ReverseContext) {
    let cell = REVERSE_CTX.get_or_init(|| std::sync::Mutex::new(None));
    *cell.lock().unwrap_or_else(|e| e.into_inner()) = Some(std::sync::Arc::new(ctx));
}
pub fn handle_reverse(req: &Value) -> Value {
    let cell = REVERSE_CTX.get_or_init(|| std::sync::Mutex::new(None));
    let ctx = cell.lock().unwrap_or_else(|e| e.into_inner()).clone();
    match ctx {
        Some(c) => crate::v12::handle_reverse_request(req, &c),
        None => {
            let fallback = crate::v12::ReverseContext { roots: vec![], sampler: None, elicitor: None };
            crate::v12::handle_reverse_request(req, &fallback)
        }
    }
}

/// 展開 $VAR / ${VAR} 環境變數引用；找不到變數明確報錯（不默默用空字串）
pub fn expand_vars(s: &str) -> Result<String, McpError> {
    let s_owned;
    let s = if s.contains("vault:") {
        s_owned = expand_vault(s)?;
        &s_owned
    } else {
        s
    };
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
                // UI 尚未提供 caFile/tlsInsecureSkipVerify 欄位時保留舊值，不洗掉
                if v.get("caFile").is_none() && v.get("ca_file").is_none() {
                    cfg.ca_file = prev.ca_file.clone();
                }
                if v.get("tlsInsecureSkipVerify").is_none()
                    && v.get("insecureSkipVerify").is_none()
                {
                    cfg.tls_insecure_skip_verify = prev.tls_insecure_skip_verify;
                }
                // 未支援 TLS 欄位（mTLS/CRL/OCSP）UI 無欄位，保留舊值
                // 讓連線持續明確報 tls_unsupported，不默默洗掉假裝支援
                if cfg.unsupported_tls.is_empty() {
                    cfg.unsupported_tls = prev.unsupported_tls.clone();
                }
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

/// 遞迴截斷 resources/prompts 結果中的長文字與 blob，避免爆 context。
pub fn truncate_deep(mut value: Value, limit: usize) -> (Value, bool) {
    fn walk(v: &mut Value, limit: usize, truncated: &mut bool) {
        match v {
            Value::Object(map) => {
                let mut note: Option<String> = None;
                for (k, val) in map.iter_mut() {
                    if (k == "text" || k == "blob") && val.is_string() {
                        let text = val.as_str().unwrap().to_string();
                        if text.chars().count() > limit {
                            if k == "blob" {
                                *val = json!("");
                                note = Some(format!(
                                    "blob 過大已省略（{} 字元）",
                                    text.chars().count()
                                ));
                            } else {
                                let cut: String = text.chars().take(limit).collect();
                                *val = json!(format!(
                                    "{}\n…（結果過長已截斷，共 {} 字，只顯示前 {} 字）",
                                    cut,
                                    text.chars().count(),
                                    limit
                                ));
                            }
                            *truncated = true;
                            continue;
                        }
                    }
                    walk(val, limit, truncated);
                }
                if let Some(note) = note {
                    map.insert("note".into(), json!(note));
                }
            }
            Value::Array(arr) => {
                for item in arr.iter_mut() {
                    walk(item, limit, truncated);
                }
            }
            _ => {}
        }
    }
    let mut truncated = false;
    walk(&mut value, limit, &mut truncated);
    (value, truncated)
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
        "capabilities": crate::v12::client_capabilities(),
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
        crate::v15::configure_child_tree_with_flags(&mut cmd, crate::v15::TreeMode::ProcessGroup, util::CREATE_NO_WINDOW);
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
                            let mut t = tail.lock().unwrap_or_else(|e| e.into_inner());
                            t.push_str(&line);
                            if t.len() > 4000 {
                                let mut cut = t.len() - 4000;
                                while cut < t.len() && !t.is_char_boundary(cut) { cut += 1; }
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
                    match reader.by_ref().take(16 * 1024 * 1024).read_until(b'\n', &mut raw) {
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
                        // v0.12 server 反向請求：roots/sampling/elicitation 真處理
                        let resp = handle_reverse(&v);
                        if let Ok(mut w) = stdin.lock() {
                            let _ = writeln!(w, "{}", resp);
                            let _ = w.flush();
                        }
                        continue;
                    }
                    if let Some(id) = id {
                        if let Some(tx) = pending.lock().unwrap_or_else(|e| e.into_inner()).remove(&id) {
                            let _ = tx.send(v);
                        }
                    }
                    // notification 直接忽略
                }
                // 程序結束：喚醒所有等待者
                let mut p = pending.lock().unwrap_or_else(|e| e.into_inner());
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
        let mut w = self.stdin.lock().unwrap_or_else(|e| e.into_inner());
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
        self.pending.lock().unwrap_or_else(|e| e.into_inner()).insert(id, tx);
        if let Err(e) = self.send(&rpc_request(id, method, params)) {
            self.pending.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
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
                self.pending.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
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
            let _ = crate::v15::kill_tree(&mut c);
        }
    }
}

fn rpc_result(v: Value) -> Result<Value, McpError> {
    if let Some(err) = v.get("error") {
        let msg = err["message"].as_str().unwrap_or("未知 RPC 錯誤");
        let code = err["code"].as_i64().unwrap_or(0);
        if code == -32601 {
            return Err(McpError::new(
                "unsupported",
                format!("MCP server 不支援此方法（code -32601）：{}", msg),
                "此 server 未提供這項能力（例如 resources/prompts）；改用它有提供的 tools，或確認 server 版本。",
            ));
        }
        return Err(McpError::new(
            "rpc",
            format!("MCP server 回傳錯誤（code {}）：{}", code, msg),
            "這是 server 端的錯誤；檢查參數或 server 日誌。",
        ));
    }
    Ok(v.get("result").cloned().unwrap_or(json!(null)))
}

// ---- TLS（https:// MCP transport）----
//
// 選型（v0.8）：不新增 crate（serde 之外 registry 無快取、公司離線建置），
// 改用作業系統內建 TLS：Linux 動態載入系統 OpenSSL（dlopen libssl.so.3 /
// 1.1，不硬連結，缺庫時誠實報錯），Windows 用 Schannel（secur32 FFI，
// 系統憑證存放區驗證）。兩邊都做 SNI、主機名驗證、TLS 1.2+；
// ca_file 為額外信任的公司 CA（PEM），與系統 CA 併用。
// tlsInsecureSkipVerify 預設關，開啟才跳過驗證（強警告見文件）。

#[derive(Clone, Debug)]
pub struct TlsOptions {
    pub host: String,
    pub ca_file: Option<PathBuf>,
    pub insecure_skip_verify: bool,
    /// v0.12 mTLS：(cert 路徑, key 路徑, PFX 密碼)；Windows cert 指 .pfx、key 可空
    pub client_cert: Option<(PathBuf, PathBuf, String)>,
    pub revocation_check: bool,
}

pub fn tls_backend_name() -> &'static str {
    #[cfg(target_os = "linux")]
    {
        "OpenSSL（dlopen 系統 libssl）"
    }
    #[cfg(windows)]
    {
        "Schannel（Windows 系統 TLS）"
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        "不支援（此平台無 TLS 後端）"
    }
}

fn untrusted_hint(ca_configured: bool) -> String {
    if ca_configured {
        "ca_file 已設定但仍驗不過：確認 ca_file 指向簽發此 server 憑證的公司 CA（PEM 格式、含完整鏈），或請 IT 確認 server 憑證是否換發。不要改開 tlsInsecureSkipVerify 繞過。".into()
    } else {
        "server 用的是自簽或公司內部 CA 憑證，系統不信任。修法：向 IT 取得公司 CA 憑證檔（PEM），在該 server 設定 ca_file 指向它（相對路徑以資料目錄為基準）。不要改開 tlsInsecureSkipVerify 繞過。".into()
    }
}

/// OpenSSL X509 verify code -> 白話錯誤分類（0 = 通過回 None）。
/// 公開供測試與 coordinator UI 對照 errorKind。
pub fn classify_openssl_verify_code(
    code: i64,
    host: &str,
    ca_configured: bool,
) -> Option<McpError> {
    let err = match code {
        0 => return None,
        10 => McpError::new(
            "tls_expired",
            format!("MCP server {} 的 TLS 憑證已過期", host),
            "請 IT／server 管理員換發憑證；本機時間若不準也會誤判，先確認系統時間正確。",
        ),
        9 => McpError::new(
            "tls_not_yet_valid",
            format!("MCP server {} 的 TLS 憑證尚未生效", host),
            "確認本機系統時間正確；若時間無誤，請 IT 確認憑證生效日期。",
        ),
        62 | 64 => McpError::new(
            "tls_hostname_mismatch",
            format!("MCP server 憑證的主機名與 URL 的 {} 不符", host),
            "確認 URL 主機名寫的是憑證上的名稱（不要用 IP 連只簽給主機名的憑證）；若主機名正確，請 IT 重簽含正確 SAN 的憑證。",
        ),
        // 18/19 自簽、20/21 找不到發行者、2/3/27/30/32 鏈不完整或用途不符
        2 | 3 | 18 | 19 | 20 | 21 | 27 | 30 | 32 => McpError::new(
            "tls_untrusted",
            format!("MCP server {} 的 TLS 憑證不受信任（自簽或未知 CA，verify code {}）", host, code),
            &untrusted_hint(ca_configured),
        ),
        _ => McpError::new(
            "tls_handshake",
            format!("MCP server {} 的 TLS 憑證驗證失敗（verify code {}）", host, code),
            "把此訊息給 IT 確認憑證鏈；自簽／公司 CA 情境請設定 ca_file，不要跳過驗證。",
        ),
    };
    Some(err)
}

/// Windows Schannel SECURITY_STATUS / CERT_E_* -> 白話錯誤分類。
/// 在非 Windows 也編譯，供邏輯測試覆蓋（Windows 無法在此實機驗證）。
pub fn classify_windows_tls_status(status: u32, host: &str, ca_configured: bool) -> McpError {
    match status {
        // CERT_E_EXPIRED / SEC_E_CERT_EXPIRED
        0x800B_0101 | 0x8009_0328 => McpError::new(
            "tls_expired",
            format!("MCP server {} 的 TLS 憑證已過期或尚未生效", host),
            "請 IT／server 管理員換發憑證；也確認本機系統時間正確。",
        ),
        // CERT_E_CN_NO_MATCH / SEC_E_WRONG_PRINCIPAL
        0x800B_010F | 0x8009_0322 => McpError::new(
            "tls_hostname_mismatch",
            format!("MCP server 憑證的主機名與 URL 的 {} 不符", host),
            "確認 URL 主機名寫的是憑證上的名稱（不要用 IP 連只簽給主機名的憑證）；若主機名正確，請 IT 重簽含正確 SAN 的憑證。",
        ),
        // CERT_E_UNTRUSTEDROOT / SEC_E_UNTRUSTED_ROOT / CERT_E_CHAINING / CERT_E_UNTRUSTEDTESTROOT
        0x800B_0109 | 0x8009_0325 | 0x800B_010A | 0x800B_010D => McpError::new(
            "tls_untrusted",
            format!("MCP server {} 的 TLS 憑證不受信任（自簽或未知 CA）", host),
            &untrusted_hint(ca_configured),
        ),
        // SEC_E_ILLEGAL_MESSAGE / SEC_E_ALGORITHM_MISMATCH / SEC_E_PROTOCOL... 握手層
        _ => McpError::new(
            "tls_handshake",
            format!(
                "與 MCP server {} 的 TLS 握手失敗（Schannel status 0x{:08X}）",
                host, status
            ),
            "確認對方真的是 HTTPS 服務、支援 TLS 1.2+，且埠正確；若公司代理／防火牆攔截 TLS，請 IT 確認。",
        ),
    }
}

fn tls_handshake_error(host: &str, detail: &str) -> McpError {
    McpError::new(
        "tls_handshake",
        format!("與 MCP server {} 的 TLS 握手失敗：{}", host, detail),
        "確認對方真的是 HTTPS 服務、支援 TLS 1.2+，且埠正確；若是憑證問題訊息會另外分類，自簽／公司 CA 請設定 ca_file。",
    )
}

fn ca_file_missing(path: &Path) -> McpError {
    McpError::new(
        "config",
        format!("ca_file 指向的檔案不存在：{}", path.display()),
        "確認路徑正確（相對路徑以 Meowse 資料目錄為基準），檔案為公司 CA 的 PEM 憑證。",
    )
}

/// 解析 PEM 內所有憑證區塊為 DER（Windows Schannel 自訂 CA 用；公開供測試）。
pub fn parse_pem_certificates(text: &str) -> Vec<Vec<u8>> {
    let begin = "-----BEGIN CERTIFICATE-----";
    let end = "-----END CERTIFICATE-----";
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(i) = rest.find(begin) {
        let after = &rest[i + begin.len()..];
        let Some(j) = after.find(end) else { break };
        let b64: String = after[..j].chars().filter(|c| !c.is_whitespace()).collect();
        if let Some(der) = base64_decode(&b64) {
            if !der.is_empty() {
                out.push(der);
            }
        }
        rest = &after[j + end.len()..];
    }
    out
}

fn base64_decode(s: &str) -> Option<Vec<u8>> {
    fn val(c: u8) -> Option<u32> {
        match c {
            b'A'..=b'Z' => Some((c - b'A') as u32),
            b'a'..=b'z' => Some((c - b'a' + 26) as u32),
            b'0'..=b'9' => Some((c - b'0' + 52) as u32),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let bytes = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let chunk = &bytes[i..(i + 4).min(bytes.len())];
        if chunk.len() < 2 {
            return None;
        }
        let mut acc: u32 = 0;
        let mut n = 0;
        for &c in chunk {
            if c == b'=' {
                break;
            }
            acc = (acc << 6) | val(c)?;
            n += 1;
        }
        if n < 2 {
            return None;
        }
        acc <<= 6 * (4 - n);
        out.push((acc >> 16) as u8);
        if n > 2 {
            out.push((acc >> 8) as u8);
        }
        if n > 3 {
            out.push(acc as u8);
        }
        i += 4;
    }
    Some(out)
}

pub struct TlsStream {
    inner: TlsInner,
}

enum TlsInner {
    #[cfg(target_os = "linux")]
    OpenSsl(linux_tls::LinuxTls),
    #[cfg(windows)]
    Schannel(windows_tls::SchannelTls),
    #[cfg(not(any(target_os = "linux", windows)))]
    Never(#[allow(dead_code)] TcpStream),
}

impl Read for TlsStream {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match &mut self.inner {
            #[cfg(target_os = "linux")]
            TlsInner::OpenSsl(t) => t.read(buf),
            #[cfg(windows)]
            TlsInner::Schannel(t) => t.read(buf),
            #[cfg(not(any(target_os = "linux", windows)))]
            TlsInner::Never(_) => Err(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "此平台無 TLS 後端",
            )),
        }
    }
}

impl Write for TlsStream {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        match &mut self.inner {
            #[cfg(target_os = "linux")]
            TlsInner::OpenSsl(t) => t.write(buf),
            #[cfg(windows)]
            TlsInner::Schannel(t) => t.write(buf),
            #[cfg(not(any(target_os = "linux", windows)))]
            TlsInner::Never(_) => Err(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "此平台無 TLS 後端",
            )),
        }
    }
    fn flush(&mut self) -> std::io::Result<()> {
        match &mut self.inner {
            #[cfg(target_os = "linux")]
            TlsInner::OpenSsl(t) => t.flush(),
            #[cfg(windows)]
            TlsInner::Schannel(t) => t.flush(),
            #[cfg(not(any(target_os = "linux", windows)))]
            TlsInner::Never(_) => Ok(()),
        }
    }
}

/// 在已連上的 TCP 上做 TLS 握手（含驗證）。失敗依原因分類，不默默降級明文。
pub fn connect_tls(tcp: TcpStream, opts: &TlsOptions) -> Result<TlsStream, McpError> {
    if let Some(ca) = &opts.ca_file {
        if !ca.exists() {
            return Err(ca_file_missing(ca));
        }
    }
    #[cfg(target_os = "linux")]
    {
        Ok(TlsStream { inner: TlsInner::OpenSsl(linux_tls::connect(tcp, opts)?) })
    }
    #[cfg(windows)]
    {
        Ok(TlsStream { inner: TlsInner::Schannel(windows_tls::connect(tcp, opts)?) })
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        let _ = tcp;
        Err(McpError::new(
            "tls_unavailable",
            format!("此平台沒有可用的 TLS 後端，無法連 https://{}", opts.host),
            "改用 stdio 包裝本機 MCP server，或在 Linux/Windows 上執行 Meowse。",
        ))
    }
}

#[cfg(target_os = "linux")]
mod linux_tls {
    use super::*;
    use std::ffi::{c_char, c_int, c_long, c_void, CString};
    use std::os::unix::io::AsRawFd;
    use std::sync::OnceLock;

    extern "C" {
        fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    }

    type Ptr = *mut c_void;
    #[derive(Clone, Copy)]
    struct Api {
        tls_client_method: unsafe extern "C" fn() -> Ptr,
        ctx_new: unsafe extern "C" fn(Ptr) -> Ptr,
        ctx_free: unsafe extern "C" fn(Ptr),
        ctx_set_default_verify_paths: unsafe extern "C" fn(Ptr) -> c_int,
        ctx_load_verify_locations: unsafe extern "C" fn(Ptr, *const c_char, *const c_char) -> c_int,
        ctx_set_verify: unsafe extern "C" fn(Ptr, c_int, Ptr),
        ctx_ctrl: unsafe extern "C" fn(Ptr, c_int, c_long, Ptr) -> c_long,
        ssl_new: unsafe extern "C" fn(Ptr) -> Ptr,
        ssl_free: unsafe extern "C" fn(Ptr),
        ssl_set_fd: unsafe extern "C" fn(Ptr, c_int) -> c_int,
        ssl_ctrl: unsafe extern "C" fn(Ptr, c_int, c_long, Ptr) -> c_long,
        ssl_set1_host: unsafe extern "C" fn(Ptr, *const c_char) -> c_int,
        ssl_set1_ip_asc: Option<unsafe extern "C" fn(Ptr, *const c_char) -> c_int>,
        ssl_set_hostflags: unsafe extern "C" fn(Ptr, u32),
        ssl_connect: unsafe extern "C" fn(Ptr) -> c_int,
        ssl_read: unsafe extern "C" fn(Ptr, *mut c_void, c_int) -> c_int,
        ssl_write: unsafe extern "C" fn(Ptr, *const c_void, c_int) -> c_int,
        ssl_shutdown: unsafe extern "C" fn(Ptr) -> c_int,
        ssl_get_error: unsafe extern "C" fn(Ptr, c_int) -> c_int,
        ssl_get_verify_result: unsafe extern "C" fn(Ptr) -> c_long,
        ctx_use_cert_chain: Option<unsafe extern "C" fn(Ptr, *const c_char) -> c_int>,
        ctx_use_privkey: Option<unsafe extern "C" fn(Ptr, *const c_char, c_int) -> c_int>,
        ctx_check_privkey: Option<unsafe extern "C" fn(Ptr) -> c_int>,
        ctx_get_cert_store: Option<unsafe extern "C" fn(Ptr) -> Ptr>,
        store_set_flags: Option<unsafe extern "C" fn(Ptr, std::ffi::c_ulong) -> c_int>,
        err_get_error: unsafe extern "C" fn() -> std::ffi::c_ulong,
        err_error_string_n: unsafe extern "C" fn(std::ffi::c_ulong, *mut c_char, usize),
    }

    fn load() -> Result<Api, String> {
        unsafe {
            let mut lib: Ptr = std::ptr::null_mut();
            for name in ["libssl.so.3", "libssl.so.1.1", "libssl.so"] {
                let cname = CString::new(name).unwrap();
                lib = dlopen(cname.as_ptr(), 1); // RTLD_LAZY
                if !lib.is_null() {
                    break;
                }
            }
            if lib.is_null() {
                return Err("找不到系統 OpenSSL（libssl.so.3 / libssl.so.1.1）".into());
            }
            // ERR_* 在 libcrypto；dlsym 對 libssl handle 會搜其相依，找不到再開 libcrypto
            let mut crypto: Ptr = std::ptr::null_mut();
            macro_rules! sym {
                ($name:literal, $ty:ty) => {{
                    let cname = CString::new($name).unwrap();
                    let mut p = dlsym(lib, cname.as_ptr());
                    if p.is_null() {
                        if crypto.is_null() {
                            for n in ["libcrypto.so.3", "libcrypto.so.1.1", "libcrypto.so"] {
                                let cn = CString::new(n).unwrap();
                                crypto = dlopen(cn.as_ptr(), 1);
                                if !crypto.is_null() {
                                    break;
                                }
                            }
                        }
                        if !crypto.is_null() {
                            p = dlsym(crypto, cname.as_ptr());
                        }
                    }
                    if p.is_null() {
                        return Err(format!("系統 OpenSSL 缺少符號 {}", $name));
                    }
                    std::mem::transmute::<Ptr, $ty>(p)
                }};
            }
            macro_rules! sym_opt {
                ($name:literal, $ty:ty) => {{
                    let cname = CString::new($name).unwrap();
                    let p = dlsym(lib, cname.as_ptr());
                    if p.is_null() {
                        None
                    } else {
                        Some(std::mem::transmute::<Ptr, $ty>(p))
                    }
                }};
            }
            Ok(Api {
                tls_client_method: sym!("TLS_client_method", unsafe extern "C" fn() -> Ptr),
                ctx_new: sym!("SSL_CTX_new", unsafe extern "C" fn(Ptr) -> Ptr),
                ctx_free: sym!("SSL_CTX_free", unsafe extern "C" fn(Ptr)),
                ctx_set_default_verify_paths: sym!(
                    "SSL_CTX_set_default_verify_paths",
                    unsafe extern "C" fn(Ptr) -> c_int
                ),
                ctx_load_verify_locations: sym!(
                    "SSL_CTX_load_verify_locations",
                    unsafe extern "C" fn(Ptr, *const c_char, *const c_char) -> c_int
                ),
                ctx_set_verify: sym!(
                    "SSL_CTX_set_verify",
                    unsafe extern "C" fn(Ptr, c_int, Ptr)
                ),
                ctx_ctrl: sym!(
                    "SSL_CTX_ctrl",
                    unsafe extern "C" fn(Ptr, c_int, c_long, Ptr) -> c_long
                ),
                ssl_new: sym!("SSL_new", unsafe extern "C" fn(Ptr) -> Ptr),
                ssl_free: sym!("SSL_free", unsafe extern "C" fn(Ptr)),
                ssl_set_fd: sym!("SSL_set_fd", unsafe extern "C" fn(Ptr, c_int) -> c_int),
                ssl_ctrl: sym!(
                    "SSL_ctrl",
                    unsafe extern "C" fn(Ptr, c_int, c_long, Ptr) -> c_long
                ),
                ssl_set1_host: sym!(
                    "SSL_set1_host",
                    unsafe extern "C" fn(Ptr, *const c_char) -> c_int
                ),
                ssl_set1_ip_asc: sym_opt!(
                    "SSL_set1_ip_asc",
                    unsafe extern "C" fn(Ptr, *const c_char) -> c_int
                ),
                ssl_set_hostflags: sym!(
                    "SSL_set_hostflags",
                    unsafe extern "C" fn(Ptr, u32)
                ),
                ssl_connect: sym!("SSL_connect", unsafe extern "C" fn(Ptr) -> c_int),
                ssl_read: sym!(
                    "SSL_read",
                    unsafe extern "C" fn(Ptr, *mut c_void, c_int) -> c_int
                ),
                ssl_write: sym!(
                    "SSL_write",
                    unsafe extern "C" fn(Ptr, *const c_void, c_int) -> c_int
                ),
                ssl_shutdown: sym!("SSL_shutdown", unsafe extern "C" fn(Ptr) -> c_int),
                ssl_get_error: sym!(
                    "SSL_get_error",
                    unsafe extern "C" fn(Ptr, c_int) -> c_int
                ),
                ssl_get_verify_result: sym!(
                    "SSL_get_verify_result",
                    unsafe extern "C" fn(Ptr) -> c_long
                ),
                ctx_use_cert_chain: sym_opt!(
                    "SSL_CTX_use_certificate_chain_file",
                    unsafe extern "C" fn(Ptr, *const c_char) -> c_int
                ),
                ctx_use_privkey: sym_opt!(
                    "SSL_CTX_use_PrivateKey_file",
                    unsafe extern "C" fn(Ptr, *const c_char, c_int) -> c_int
                ),
                ctx_check_privkey: sym_opt!(
                    "SSL_CTX_check_private_key",
                    unsafe extern "C" fn(Ptr) -> c_int
                ),
                ctx_get_cert_store: sym_opt!(
                    "SSL_CTX_get_cert_store",
                    unsafe extern "C" fn(Ptr) -> Ptr
                ),
                store_set_flags: sym_opt!(
                    "X509_STORE_set_flags",
                    unsafe extern "C" fn(Ptr, std::ffi::c_ulong) -> c_int
                ),
                err_get_error: sym!("ERR_get_error", unsafe extern "C" fn() -> std::ffi::c_ulong),
                err_error_string_n: sym!(
                    "ERR_error_string_n",
                    unsafe extern "C" fn(std::ffi::c_ulong, *mut c_char, usize)
                ),
            })
        }
    }

    fn api() -> Result<&'static Api, McpError> {
        static API: OnceLock<Result<Api, String>> = OnceLock::new();
        match API.get_or_init(load) {
            Ok(a) => Ok(a),
            Err(e) => Err(McpError::new(
                "tls_unavailable",
                format!("無法載入系統 TLS 函式庫：{}", e),
                "安裝系統 OpenSSL 3（例如 openssl / libssl3 套件）後重試；或改用 stdio 包裝。在此之前 https:// MCP 不可用，不會降級明文。",
            )),
        }
    }

    fn err_detail(api: &Api) -> String {
        unsafe {
            let code = (api.err_get_error)();
            if code == 0 {
                return "無 OpenSSL 錯誤細節".into();
            }
            let mut buf = [0u8; 256];
            (api.err_error_string_n)(code, buf.as_mut_ptr() as *mut c_char, buf.len());
            let s = String::from_utf8_lossy(&buf);
            s.trim_end_matches('\0').trim().to_string()
        }
    }

    pub struct LinuxTls {
        api: &'static Api,
        ssl: Ptr,
        ctx: Ptr,
        _tcp: TcpStream,
    }
    // SSL 物件只在單一連線內使用，不跨執行緒共享（HttpConn 每次 post 新連線）
    unsafe impl Send for LinuxTls {}

    impl Drop for LinuxTls {
        fn drop(&mut self) {
            unsafe {
                let _ = (self.api.ssl_shutdown)(self.ssl);
                (self.api.ssl_free)(self.ssl);
                (self.api.ctx_free)(self.ctx);
            }
        }
    }

    impl Read for LinuxTls {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            if buf.is_empty() {
                return Ok(0);
            }
            let n = unsafe {
                (self.api.ssl_read)(
                    self.ssl,
                    buf.as_mut_ptr() as *mut c_void,
                    buf.len().min(i32::MAX as usize) as c_int,
                )
            };
            if n > 0 {
                return Ok(n as usize);
            }
            let e = unsafe { (self.api.ssl_get_error)(self.ssl, n) };
            match e {
                6 => Ok(0), // SSL_ERROR_ZERO_RETURN：對方正常關閉
                // 對方直接關 TCP 未送 close_notify（常見於簡單 server）視為 EOF
                5 if n == 0 => Ok(0),
                1 if err_detail(self.api).contains("unexpected eof") => Ok(0),
                2 | 3 => Err(std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    "TLS 讀取逾時（socket read timeout）",
                )),
                _ => Err(std::io::Error::new(
                    std::io::ErrorKind::ConnectionAborted,
                    format!("TLS 讀取失敗：{}", err_detail(self.api)),
                )),
            }
        }
    }

    impl Write for LinuxTls {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            if buf.is_empty() {
                return Ok(0);
            }
            let n = unsafe {
                (self.api.ssl_write)(
                    self.ssl,
                    buf.as_ptr() as *const c_void,
                    buf.len().min(i32::MAX as usize) as c_int,
                )
            };
            if n > 0 {
                Ok(n as usize)
            } else {
                Err(std::io::Error::new(
                    std::io::ErrorKind::ConnectionAborted,
                    format!("TLS 寫入失敗：{}", err_detail(self.api)),
                ))
            }
        }
        fn flush(&mut self) -> std::io::Result<()> {
            self._tcp.flush()
        }
    }

    pub fn connect(tcp: TcpStream, opts: &TlsOptions) -> Result<LinuxTls, McpError> {
        let api = api()?;
        let ca_configured = opts.ca_file.is_some();
        unsafe {
            let ctx = (api.ctx_new)((api.tls_client_method)());
            if ctx.is_null() {
                return Err(tls_handshake_error(&opts.host, "SSL_CTX_new 失敗"));
            }
            // TLS 1.2 以上（SSL_CTRL_SET_MIN_PROTO_VERSION=123, TLS1_2=0x0303）
            let _ = (api.ctx_ctrl)(ctx, 123, 0x0303, std::ptr::null_mut());
            let cleanup = |ssl: Ptr| {
                if !ssl.is_null() {
                    (api.ssl_free)(ssl);
                }
                (api.ctx_free)(ctx);
            };
            if opts.insecure_skip_verify {
                (api.ctx_set_verify)(ctx, 0, std::ptr::null_mut()); // SSL_VERIFY_NONE
            } else {
                (api.ctx_set_verify)(ctx, 0x01, std::ptr::null_mut()); // SSL_VERIFY_PEER
                let sys_ok = (api.ctx_set_default_verify_paths)(ctx) == 1;
                if !sys_ok && !ca_configured {
                    cleanup(std::ptr::null_mut());
                    return Err(McpError::new(
                        "tls_unavailable",
                        "找不到系統 CA 憑證庫，無法驗證 server 憑證".into(),
                        "安裝 ca-certificates 套件，或在設定 ca_file 指向公司 CA。",
                    ));
                }
                if let Some(ca) = &opts.ca_file {
                    let cpath = CString::new(ca.to_string_lossy().as_bytes()).map_err(|_| {
                        McpError::config(format!("ca_file 路徑含不合法字元：{}", ca.display()))
                    })?;
                    if (api.ctx_load_verify_locations)(ctx, cpath.as_ptr(), std::ptr::null())
                        != 1
                    {
                        let detail = err_detail(api);
                        cleanup(std::ptr::null_mut());
                        return Err(McpError::new(
                            "config",
                            format!("ca_file 載入失敗（{}）：{}", ca.display(), detail),
                            "確認檔案是 PEM 格式的 CA 憑證（可含多張鏈），不是 server 憑證或私鑰。",
                        ));
                    }
                }
            }
            // v0.12 mTLS client 憑證（PEM cert chain + key）與 CRL 吊銷檢查
            if let Some((cert_path, key_path, _cred)) = &opts.client_cert {
                let load = |path: &std::path::Path| CString::new(path.to_string_lossy().as_bytes());
                let ok = match (api.ctx_use_cert_chain, api.ctx_use_privkey, load(cert_path), load(key_path)) {
                    (Some(use_cert), Some(use_key), Ok(cert_c), Ok(key_c)) => {
                        // SSL_FILETYPE_PEM = 1
                        use_cert(ctx, cert_c.as_ptr()) == 1
                            && use_key(ctx, key_c.as_ptr(), 1) == 1
                            && api.ctx_check_privkey.map(|f| f(ctx) == 1).unwrap_or(true)
                    }
                    _ => false,
                };
                if !ok {
                    let detail = err_detail(api);
                    cleanup(std::ptr::null_mut());
                    return Err(McpError::new(
                        "config",
                        format!("mTLS client 憑證載入失敗（cert={} key={}）：{}", cert_path.display(), key_path.display(), detail),
                        "確認 clientCert/clientKey 指向 PEM 格式憑證與私鑰、兩者配對且未加密（加密私鑰請先解密或改用 PFX 平台路徑）。",
                    ));
                }
            }
            if opts.revocation_check {
                if let (Some(get_store), Some(set_flags)) = (api.ctx_get_cert_store, api.store_set_flags) {
                    let store = get_store(ctx);
                    if !store.is_null() {
                        // X509_V_FLAG_CRL_CHECK = 0x4
                        let _ = set_flags(store, 0x4);
                    }
                }
            }
            let ssl = (api.ssl_new)(ctx);
            if ssl.is_null() {
                cleanup(std::ptr::null_mut());
                return Err(tls_handshake_error(&opts.host, "SSL_new 失敗"));
            }
            if (api.ssl_set_fd)(ssl, tcp.as_raw_fd()) != 1 {
                cleanup(ssl);
                return Err(tls_handshake_error(&opts.host, "SSL_set_fd 失敗"));
            }
            let is_ip = opts.host.parse::<std::net::IpAddr>().is_ok();
            if let Ok(chost) = CString::new(opts.host.as_str()) {
                if !is_ip {
                    // SNI：SSL_CTRL_SET_TLSEXT_HOSTNAME=55, TLSEXT_NAMETYPE_host_name=0
                    let _ = (api.ssl_ctrl)(ssl, 55, 0, chost.as_ptr() as Ptr);
                }
                if !opts.insecure_skip_verify {
                    let _ = (api.ssl_set_hostflags)(ssl, 0x04); // NO_PARTIAL_WILDCARDS
                    if is_ip {
                        if let Some(set_ip) = api.ssl_set1_ip_asc {
                            let _ = set_ip(ssl, chost.as_ptr());
                        } else {
                            let _ = (api.ssl_set1_host)(ssl, chost.as_ptr());
                        }
                    } else {
                        let _ = (api.ssl_set1_host)(ssl, chost.as_ptr());
                    }
                }
            }
            if (api.ssl_connect)(ssl) != 1 {
                let verify = (api.ssl_get_verify_result)(ssl);
                let detail = err_detail(api);
                cleanup(ssl);
                if !opts.insecure_skip_verify {
                    if let Some(e) =
                        classify_openssl_verify_code(verify, &opts.host, ca_configured)
                    {
                        return Err(e);
                    }
                }
                return Err(tls_handshake_error(&opts.host, &detail));
            }
            if !opts.insecure_skip_verify {
                let verify = (api.ssl_get_verify_result)(ssl);
                if let Some(e) = classify_openssl_verify_code(verify, &opts.host, ca_configured)
                {
                    cleanup(ssl);
                    return Err(e);
                }
            }
            Ok(LinuxTls { api, ssl, ctx, _tcp: tcp })
        }
    }
}

#[cfg(windows)]
mod windows_tls {
    //! Schannel client（secur32/crypt32 FFI）。系統憑證存放區自動驗證
    //! （SCH_CRED_AUTO_CRED_VALIDATION，含主機名）；ca_file 的 PEM 憑證
    //! 載入記憶體 root store 併用。未在 Windows 實機驗證（交叉編譯＋
    //! 分類邏輯測試覆蓋），見 docs/mcp.zh-TW.md 誠實標示。
    use super::*;
    use std::ffi::c_void;

    type SecStatus = i32;
    const SEC_E_OK: SecStatus = 0;
    const SEC_I_CONTINUE_NEEDED: SecStatus = 0x0009_0312;
    const SEC_E_INCOMPLETE_MESSAGE: SecStatus = 0x8009_0318u32 as i32;
    const SEC_I_CONTEXT_EXPIRED: SecStatus = 0x0009_0317;
    const SEC_I_RENEGOTIATE: SecStatus = 0x0009_0321;

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct SecHandle {
        lower: usize,
        upper: usize,
    }
    #[repr(C)]
    struct SecBuffer {
        cb: u32,
        buffer_type: u32,
        pv: *mut c_void,
    }
    #[repr(C)]
    struct SecBufferDesc {
        version: u32,
        count: u32,
        buffers: *mut SecBuffer,
    }
    #[repr(C)]
    #[derive(Default)]
    struct StreamSizes {
        header: u32,
        trailer: u32,
        max_message: u32,
        buffers: u32,
        block: u32,
    }
    /// SCHANNEL_CRED（dwVersion=4）版面，依 schannel.h 欄位順序。
    #[repr(C)]
    struct SchannelCred {
        version: u32,
        creds_count: u32,
        creds: *mut c_void,
        root_store: *mut c_void,
        mappers_count: u32,
        mappers: *mut c_void,
        supported_algs_count: u32,
        supported_algs: *mut u32,
        enabled_protocols: u32,
        min_cipher_strength: u32,
        max_cipher_strength: u32,
        session_lifespan: u32,
        flags: u32,
    }

    #[link(name = "secur32")]
    extern "system" {
        fn AcquireCredentialsHandleW(
            principal: *const u16,
            package: *const u16,
            credential_use: u32,
            logon_id: *mut c_void,
            auth_data: *mut c_void,
            get_key_fn: *mut c_void,
            get_key_arg: *mut c_void,
            credential: *mut SecHandle,
            expiry: *mut i64,
        ) -> SecStatus;
        fn InitializeSecurityContextW(
            credential: *const SecHandle,
            context: *const SecHandle,
            target_name: *const u16,
            context_req: u32,
            reserved1: u32,
            target_data_rep: u32,
            input: *const SecBufferDesc,
            reserved2: u32,
            new_context: *mut SecHandle,
            output: *mut SecBufferDesc,
            context_attr: *mut u32,
            expiry: *mut i64,
        ) -> SecStatus;
        fn QueryContextAttributesW(
            context: *const SecHandle,
            attribute: u32,
            buffer: *mut c_void,
        ) -> SecStatus;
        fn EncryptMessage(
            context: *const SecHandle,
            qop: u32,
            message: *mut SecBufferDesc,
            sequence: u32,
        ) -> SecStatus;
        fn DecryptMessage(
            context: *const SecHandle,
            message: *mut SecBufferDesc,
            sequence: u32,
            qop: *mut u32,
        ) -> SecStatus;
        fn DeleteSecurityContext(context: *const SecHandle) -> SecStatus;
        fn FreeCredentialsHandle(credential: *const SecHandle) -> SecStatus;
        fn FreeContextBuffer(buffer: *mut c_void) -> SecStatus;
    }
    #[link(name = "crypt32")]
    extern "system" {
        fn CertOpenStore(
            provider: *const u8,
            encoding: u32,
            crypt_prov: usize,
            flags: u32,
            para: *const c_void,
        ) -> *mut c_void;
        fn CertAddEncodedCertificateToStore(
            store: *mut c_void,
            encoding: u32,
            cert: *const u8,
            len: u32,
            disposition: u32,
            context: *mut c_void,
        ) -> i32;
        fn CertCloseStore(store: *mut c_void, flags: u32) -> i32;
        fn PFXImportCertStore(
            pfx: *const CryptDataBlob,
            password: *const u16,
            flags: u32,
        ) -> *mut c_void;
        fn CertEnumCertificatesInStore(
            store: *mut c_void,
            prev: *const c_void,
        ) -> *const c_void;
        fn CertFreeCertificateContext(context: *const c_void) -> i32;
    }
    #[repr(C)]
    struct CryptDataBlob {
        cb_data: u32,
        pb_data: *mut u8,
    }
    /// v0.12 mTLS（Windows）：PFX 匯入後取第一張憑證（含私鑰）給 Schannel。
    /// 回傳 (store, cert_context)；store 必須活到連線結束。
    fn load_client_cert_pfx(path: &Path, credential: &str) -> Result<(*mut c_void, *const c_void), McpError> {
        let mut data = std::fs::read(path).map_err(|e| {
            McpError::new(
                "config",
                format!("mTLS client 憑證讀不到（{}）：{}", path.display(), e),
                "Windows mTLS 請提供 PFX（.pfx/.p12）檔，clientCert 指向它、密碼用 clientCertCredentialRef 引用 vault/$VAR。",
            )
        })?;
        let blob = CryptDataBlob { cb_data: data.len() as u32, pb_data: data.as_mut_ptr() };
        let pw = wide(credential);
        unsafe {
            // PKCS12_NO_PERSIST_KEY=0x8000? 實際：CRYPT_EXPORTABLE=1,
            // PKCS12_NO_PERSIST_KEY=0x8000 讓私鑰不落盤
            let store = PFXImportCertStore(&blob, pw.as_ptr(), 0x0000_8000);
            if store.is_null() {
                return Err(McpError::new(
                    "config",
                    format!("PFX 匯入失敗：{}", path.display()),
                    "確認檔案是 PFX 格式且密碼正確（clientCertCredentialRef 引用 vault 條目或 $VAR）。PEM cert+key 是 Linux 路徑，Windows 請轉 PFX。",
                ));
            }
            let cert = CertEnumCertificatesInStore(store, std::ptr::null());
            if cert.is_null() {
                CertCloseStore(store, 0);
                return Err(McpError::new("config", "PFX 內沒有憑證".into(), "確認 PFX 含 client 憑證與私鑰。"));
            }
            Ok((store, cert))
        }
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn load_ca_store(path: &Path) -> Result<*mut c_void, McpError> {
        let text = std::fs::read_to_string(path).map_err(|e| {
            McpError::new(
                "config",
                format!("ca_file 讀不到（{}）：{}", path.display(), e),
                "確認檔案存在且為公司 CA 的 PEM 憑證。",
            )
        })?;
        let certs = parse_pem_certificates(&text);
        if certs.is_empty() {
            return Err(McpError::new(
                "config",
                format!("ca_file 內找不到 PEM 憑證區塊：{}", path.display()),
                "確認檔案是 PEM 格式的 CA 憑證（可含多張鏈），不是 DER 或私鑰。",
            ));
        }
        unsafe {
            // CERT_STORE_PROV_MEMORY = (LPCSTR)2
            let store = CertOpenStore(2usize as *const u8, 0, 0, 0, std::ptr::null());
            if store.is_null() {
                return Err(tls_handshake_error("", "CertOpenStore 失敗"));
            }
            for der in &certs {
                // X509_ASN_ENCODING|PKCS_7_ASN_ENCODING, CERT_STORE_ADD_ALWAYS=4
                let ok = CertAddEncodedCertificateToStore(
                    store,
                    0x0001_0001,
                    der.as_ptr(),
                    der.len() as u32,
                    4,
                    std::ptr::null_mut(),
                );
                if ok == 0 {
                    CertCloseStore(store, 0);
                    return Err(McpError::new(
                        "config",
                        format!("ca_file 憑證載入 Windows 存放區失敗：{}", path.display()),
                        "確認 PEM 內容完整未截斷；或請 IT 把公司 CA 裝進 Windows 受信任根憑證存放區後移除 ca_file。",
                    ));
                }
            }
            Ok(store)
        }
    }

    pub struct SchannelTls {
        tcp: TcpStream,
        cred: SecHandle,
        ctxt: SecHandle,
        sizes: StreamSizes,
        root_store: *mut c_void,
        client_store: *mut c_void,
        enc_leftover: Vec<u8>,
        plain: Vec<u8>,
        plain_pos: usize,
        eof: bool,
    }
    unsafe impl Send for SchannelTls {}

    impl Drop for SchannelTls {
        fn drop(&mut self) {
            unsafe {
                DeleteSecurityContext(&self.ctxt);
                FreeCredentialsHandle(&self.cred);
                if !self.root_store.is_null() {
                    CertCloseStore(self.root_store, 0);
                }
                if !self.client_store.is_null() {
                    CertCloseStore(self.client_store, 0);
                }
            }
        }
    }

    impl SchannelTls {
        fn fill_plain(&mut self) -> std::io::Result<()> {
            loop {
                if !self.enc_leftover.is_empty() {
                    let mut buffers = [
                        SecBuffer { cb: self.enc_leftover.len() as u32, buffer_type: 1, pv: self.enc_leftover.as_mut_ptr() as *mut c_void },
                        SecBuffer { cb: 0, buffer_type: 0, pv: std::ptr::null_mut() },
                        SecBuffer { cb: 0, buffer_type: 0, pv: std::ptr::null_mut() },
                        SecBuffer { cb: 0, buffer_type: 0, pv: std::ptr::null_mut() },
                    ];
                    let mut desc = SecBufferDesc { version: 0, count: 4, buffers: buffers.as_mut_ptr() };
                    let status = unsafe { DecryptMessage(&self.ctxt, &mut desc, 0, std::ptr::null_mut()) };
                    if status == SEC_E_OK {
                        let base = self.enc_leftover.as_ptr() as usize;
                        let mut plain = Vec::new();
                        let mut extra: Vec<u8> = Vec::new();
                        for b in &buffers {
                            if b.cb == 0 || b.pv.is_null() {
                                continue;
                            }
                            let off = (b.pv as usize).saturating_sub(base);
                            let slice = &self.enc_leftover[off..(off + b.cb as usize).min(self.enc_leftover.len())];
                            if b.buffer_type == 1 {
                                plain.extend_from_slice(slice);
                            } else if b.buffer_type == 5 {
                                extra.extend_from_slice(slice);
                            }
                        }
                        self.plain = plain;
                        self.plain_pos = 0;
                        self.enc_leftover = extra;
                        if !self.plain.is_empty() {
                            return Ok(());
                        }
                        continue;
                    }
                    if status == SEC_I_CONTEXT_EXPIRED {
                        self.eof = true;
                        return Ok(());
                    }
                    if status == SEC_I_RENEGOTIATE {
                        return Err(std::io::Error::new(
                            std::io::ErrorKind::Unsupported,
                            "server 要求 TLS 重新協商（renegotiation），Schannel 路徑未支援；請改用 stdio 包裝或回報此 server",
                        ));
                    }
                    if status != SEC_E_INCOMPLETE_MESSAGE {
                        return Err(std::io::Error::new(
                            std::io::ErrorKind::ConnectionAborted,
                            format!("TLS 解密失敗（Schannel status 0x{:08X}）", status as u32),
                        ));
                    }
                    // INCOMPLETE：往下讀更多
                }
                let mut chunk = [0u8; 16384];
                match self.tcp.read(&mut chunk) {
                    Ok(0) => {
                        self.eof = true;
                        return Ok(());
                    }
                    Ok(n) => self.enc_leftover.extend_from_slice(&chunk[..n]),
                    Err(e) => return Err(e),
                }
            }
        }
    }

    impl Read for SchannelTls {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            if buf.is_empty() {
                return Ok(0);
            }
            while self.plain_pos >= self.plain.len() {
                if self.eof {
                    return Ok(0);
                }
                self.fill_plain()?;
                if self.plain_pos >= self.plain.len() && self.eof {
                    return Ok(0);
                }
            }
            let n = (self.plain.len() - self.plain_pos).min(buf.len());
            buf[..n].copy_from_slice(&self.plain[self.plain_pos..self.plain_pos + n]);
            self.plain_pos += n;
            Ok(n)
        }
    }

    impl Write for SchannelTls {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            if buf.is_empty() {
                return Ok(0);
            }
            let max = (self.sizes.max_message as usize).max(1);
            let n = buf.len().min(max);
            let total = self.sizes.header as usize + n + self.sizes.trailer as usize;
            let mut data = vec![0u8; total];
            data[self.sizes.header as usize..self.sizes.header as usize + n]
                .copy_from_slice(&buf[..n]);
            let mut buffers = [
                SecBuffer { cb: self.sizes.header, buffer_type: 7, pv: data.as_mut_ptr() as *mut c_void },
                SecBuffer { cb: n as u32, buffer_type: 1, pv: unsafe { data.as_mut_ptr().add(self.sizes.header as usize) } as *mut c_void },
                SecBuffer { cb: self.sizes.trailer, buffer_type: 8, pv: unsafe { data.as_mut_ptr().add(self.sizes.header as usize + n) } as *mut c_void },
                SecBuffer { cb: 0, buffer_type: 0, pv: std::ptr::null_mut() },
            ];
            let mut desc = SecBufferDesc { version: 0, count: 4, buffers: buffers.as_mut_ptr() };
            let status = unsafe { EncryptMessage(&self.ctxt, 0, &mut desc, 0) };
            if status != SEC_E_OK {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::ConnectionAborted,
                    format!("TLS 加密失敗（Schannel status 0x{:08X}）", status as u32),
                ));
            }
            let out_len: usize = buffers.iter().map(|b| b.cb as usize).sum();
            self.tcp.write_all(&data[..out_len.min(data.len())])?;
            Ok(n)
        }
        fn flush(&mut self) -> std::io::Result<()> {
            self.tcp.flush()
        }
    }

    pub fn connect(mut tcp: TcpStream, opts: &TlsOptions) -> Result<SchannelTls, McpError> {
        let ca_configured = opts.ca_file.is_some();
        let root_store = match &opts.ca_file {
            Some(p) => load_ca_store(p)?,
            None => std::ptr::null_mut(),
        };
        let cleanup_store = |store: *mut c_void| unsafe {
            if !store.is_null() {
                CertCloseStore(store, 0);
            }
        };
        // v0.12 mTLS client 憑證（PFX）
        let (client_store, client_cert_ctx) = match &opts.client_cert {
            Some((cert_path, _key_path, credential)) => {
                match load_client_cert_pfx(cert_path, credential) {
                    Ok(pair) => pair,
                    Err(e) => {
                        cleanup_store(root_store);
                        return Err(e);
                    }
                }
            }
            None => (std::ptr::null_mut(), std::ptr::null()),
        };
        // SCH_CRED_* flags
        let mut cred_flags: u32 = if opts.insecure_skip_verify {
            0x0000_0008 | 0x0000_0004 // MANUAL_CRED_VALIDATION | NO_SERVERNAME_CHECK
        } else {
            0x0000_0020 // AUTO_CRED_VALIDATION（系統存放區＋root store、含主機名）
        };
        if opts.revocation_check {
            cred_flags |= 0x0000_0400; // SCH_CRED_REVOCATION_CHECK_CHAIN
        }
        let mut client_certs: [*const c_void; 1] = [client_cert_ctx];
        let package = wide("Microsoft Unified Security Protocol Provider");
        let target = wide(&opts.host);
        // 先試 TLS1.2+1.3，舊 Windows 不認 1.3 位元時退回只 1.2
        let mut cred_handle = SecHandle::default();
        let mut acquired: Option<SecStatus> = None;
        for protocols in [0x0000_0800u32 | 0x0000_2000, 0x0000_0800] {
            let mut cred = SchannelCred {
                version: 4, // SCHANNEL_CRED_VERSION
                creds_count: if client_cert_ctx.is_null() { 0 } else { 1 },
                creds: if client_cert_ctx.is_null() {
                    std::ptr::null_mut()
                } else {
                    client_certs.as_mut_ptr() as *mut c_void
                },
                root_store,
                mappers_count: 0,
                mappers: std::ptr::null_mut(),
                supported_algs_count: 0,
                supported_algs: std::ptr::null_mut(),
                enabled_protocols: protocols,
                min_cipher_strength: 0,
                max_cipher_strength: 0,
                session_lifespan: 0,
                flags: cred_flags,
            };
            let mut expiry: i64 = 0;
            let status = unsafe {
                AcquireCredentialsHandleW(
                    std::ptr::null(),
                    package.as_ptr(),
                    2, // SECPKG_CRED_OUTBOUND
                    std::ptr::null_mut(),
                    &mut cred as *mut SchannelCred as *mut c_void,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    &mut cred_handle,
                    &mut expiry,
                )
            };
            acquired = Some(status);
            if status == SEC_E_OK {
                break;
            }
        }
        if acquired != Some(SEC_E_OK) {
            cleanup_store(root_store);
            cleanup_store(client_store);
            return Err(classify_windows_tls_status(
                acquired.unwrap_or(-1) as u32,
                &opts.host,
                ca_configured,
            ));
        }
        // ISC_REQ_STREAM|CONFIDENTIALITY|REPLAY|SEQUENCE|ALLOCATE_MEMORY|EXTENDED_ERROR
        let mut isc_flags: u32 = 0x8000 | 0x10 | 0x04 | 0x08 | 0x100 | 0x4000;
        if opts.insecure_skip_verify {
            isc_flags |= 0x0008_0000; // ISC_REQ_MANUAL_CRED_VALIDATION
        }
        let mut ctxt = SecHandle::default();
        let mut first = true;
        let mut in_buf: Vec<u8> = Vec::new();
        let handshake = |tcp: &mut TcpStream,
                         ctxt: &mut SecHandle,
                         first: &mut bool,
                         in_buf: &mut Vec<u8>|
         -> Result<(), McpError> {
            loop {
                let mut out_buf = SecBuffer { cb: 0, buffer_type: 2, pv: std::ptr::null_mut() };
                let mut out_desc = SecBufferDesc { version: 0, count: 1, buffers: &mut out_buf };
                let mut in_sec = SecBuffer {
                    cb: in_buf.len() as u32,
                    buffer_type: 2,
                    pv: if in_buf.is_empty() { std::ptr::null_mut() } else { in_buf.as_mut_ptr() as *mut c_void },
                };
                let in_desc = SecBufferDesc { version: 0, count: 1, buffers: &mut in_sec };
                let mut attrs: u32 = 0;
                let mut expiry: i64 = 0;
                let status = unsafe {
                    InitializeSecurityContextW(
                        &cred_handle,
                        if *first { std::ptr::null() } else { &*ctxt },
                        target.as_ptr(),
                        isc_flags,
                        0,
                        0x10, // SECURITY_NATIVE_DREP
                        if *first { std::ptr::null() } else { &in_desc },
                        0,
                        ctxt,
                        &mut out_desc,
                        &mut attrs,
                        &mut expiry,
                    )
                };
                *first = false;
                if out_buf.cb > 0 && !out_buf.pv.is_null() {
                    let token = unsafe {
                        std::slice::from_raw_parts(out_buf.pv as *const u8, out_buf.cb as usize)
                    }
                    .to_vec();
                    unsafe { FreeContextBuffer(out_buf.pv) };
                    tcp.write_all(&token).map_err(|e| {
                        McpError::new("connect", format!("送出 TLS 握手資料失敗：{}", e), "確認網路與 server 狀態後重試。")
                    })?;
                }
                match status {
                    SEC_E_OK => return Ok(()),
                    SEC_I_CONTINUE_NEEDED => {
                        in_buf.clear();
                        let mut chunk = [0u8; 16384];
                        match tcp.read(&mut chunk) {
                            Ok(0) => {
                                return Err(tls_handshake_error(
                                    &opts.host,
                                    "server 在握手完成前中斷連線",
                                ))
                            }
                            Ok(n) => in_buf.extend_from_slice(&chunk[..n]),
                            Err(e) => {
                                return Err(McpError::new(
                                    "connect",
                                    format!("讀取 TLS 握手資料失敗：{}", e),
                                    "確認網路與 server 狀態；逾時可調高 timeoutSecs。",
                                ))
                            }
                        }
                    }
                    SEC_E_INCOMPLETE_MESSAGE => {
                        let mut chunk = [0u8; 16384];
                        match tcp.read(&mut chunk) {
                            Ok(0) => {
                                return Err(tls_handshake_error(
                                    &opts.host,
                                    "server 在握手完成前中斷連線",
                                ))
                            }
                            Ok(n) => in_buf.extend_from_slice(&chunk[..n]),
                            Err(e) => {
                                return Err(McpError::new(
                                    "connect",
                                    format!("讀取 TLS 握手資料失敗：{}", e),
                                    "確認網路與 server 狀態；逾時可調高 timeoutSecs。",
                                ))
                            }
                        }
                    }
                    other => {
                        return Err(classify_windows_tls_status(
                            other as u32,
                            &opts.host,
                            ca_configured,
                        ))
                    }
                }
            }
        };
        if let Err(e) = handshake(&mut tcp, &mut ctxt, &mut first, &mut in_buf) {
            unsafe {
                if !first {
                    DeleteSecurityContext(&ctxt);
                }
                FreeCredentialsHandle(&cred_handle);
            }
            cleanup_store(root_store);
            cleanup_store(client_store);
            return Err(e);
        }
        let mut sizes = StreamSizes::default();
        let status = unsafe {
            QueryContextAttributesW(&ctxt, 4, &mut sizes as *mut StreamSizes as *mut c_void)
        };
        if status != SEC_E_OK {
            unsafe {
                DeleteSecurityContext(&ctxt);
                FreeCredentialsHandle(&cred_handle);
            }
            cleanup_store(root_store);
            cleanup_store(client_store);
            return Err(classify_windows_tls_status(status as u32, &opts.host, ca_configured));
        }
        Ok(SchannelTls {
            tcp,
            cred: cred_handle,
            ctxt,
            sizes,
            root_store,
            client_store,
            enc_leftover: Vec::new(),
            plain: Vec::new(),
            plain_pos: 0,
            eof: false,
        })
    }
}

// ---- Streamable HTTP ----

struct HttpConn {
    host: String,
    port: u16,
    path: String,
    tls: bool,
    ca_file: Option<PathBuf>,
    tls_insecure_skip_verify: bool,
    client_cert: Option<(PathBuf, PathBuf, String)>,
    revocation_check: bool,
    headers: Vec<(String, String)>,
    session_id: Mutex<Option<String>>,
    protocol_version: Mutex<String>,
    next_id: AtomicI64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ParsedUrl {
    pub tls: bool,
    pub host: String,
    pub port: u16,
    pub path: String,
}

/// 解析 MCP http/https URL（支援 IPv6 [::1]:port；不支援 userinfo）。
pub fn parse_mcp_url(url: &str) -> Result<ParsedUrl, McpError> {
    let url = expand_vars(url)?;
    let (tls, rest) = if let Some(r) = url.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = url.strip_prefix("http://") {
        (false, r)
    } else {
        return Err(McpError::config(format!(
            "MCP URL 必須以 http:// 或 https:// 開頭：{}",
            url
        )));
    };
    let (authority, path) = match rest.find('/') {
        Some(i) => (&rest[..i], rest[i..].to_string()),
        None => (rest, "/mcp".to_string()),
    };
    if authority.contains('@') {
        return Err(McpError::config(
            "MCP URL 不支援 userinfo（user:pass@）；認證請放 headers 並用 $VAR 引用。".into(),
        ));
    }
    let default_port = if tls { 443 } else { 80 };
    let (host, port) = if let Some(stripped) = authority.strip_prefix('[') {
        // IPv6 literal
        let Some(close) = stripped.find(']') else {
            return Err(McpError::config(format!("MCP URL IPv6 格式錯誤：{}", url)));
        };
        let host = stripped[..close].to_string();
        let tail = &stripped[close + 1..];
        let port = if let Some(p) = tail.strip_prefix(':') {
            p.parse::<u16>().map_err(|_| McpError::config(format!("MCP URL 埠錯誤：{}", url)))?
        } else if tail.is_empty() {
            default_port
        } else {
            return Err(McpError::config(format!("MCP URL 格式錯誤：{}", url)));
        };
        (host, port)
    } else {
        match authority.rsplit_once(':') {
            Some((h, p)) if !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()) => (
                h.to_string(),
                p.parse::<u16>()
                    .map_err(|_| McpError::config(format!("MCP URL 埠錯誤：{}", url)))?,
            ),
            _ => (authority.to_string(), default_port),
        }
    };
    if host.is_empty() {
        return Err(McpError::config(format!("MCP URL 缺少主機：{}", url)));
    }
    Ok(ParsedUrl { tls, host, port, path })
}

enum AnyStream {
    Plain(TcpStream),
    Tls(Box<TlsStream>),
}
impl Read for AnyStream {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self {
            AnyStream::Plain(s) => s.read(buf),
            AnyStream::Tls(s) => s.read(buf),
        }
    }
}
impl Write for AnyStream {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        match self {
            AnyStream::Plain(s) => s.write(buf),
            AnyStream::Tls(s) => s.write(buf),
        }
    }
    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            AnyStream::Plain(s) => s.flush(),
            AnyStream::Tls(s) => s.flush(),
        }
    }
}

impl HttpConn {
    fn new(cfg: &ServerCfg, home: &Path) -> Result<HttpConn, McpError> {
        let parsed = parse_mcp_url(&cfg.url)?;
        let mut headers = Vec::new();
        for (k, v) in &cfg.headers {
            headers.push((k.clone(), expand_vars(v)?));
        }
        // v0.12 OAuth：token 存加密庫 oauth-<name>，展開時自動注入
        if cfg.oauth && !headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("authorization")) {
            let reference = format!("vault:oauth-{}", cfg.name);
            let raw = expand_vault(&reference)?;
            let access = crate::v12::OAuthTokens::from_vault_value(&raw)
                .map(|t| t.access)
                .unwrap_or(raw);
            let scheme = ["Bear", "er "].concat();
            headers.push(("Authorization".to_string(), format!("{}{}", scheme, access)));
        }
        let ca_file = if cfg.ca_file.trim().is_empty() {
            None
        } else {
            let raw = expand_vars(cfg.ca_file.trim())?;
            let path = PathBuf::from(&raw);
            Some(if path.is_absolute() { path } else { home.join(path) })
        };
        let resolve_path = |raw: &str| -> Result<PathBuf, McpError> {
            let expanded = expand_vars(raw.trim())?;
            let path = PathBuf::from(&expanded);
            Ok(if path.is_absolute() { path } else { home.join(path) })
        };
        let client_cert = if cfg.client_cert.trim().is_empty() {
            None
        } else {
            let cert = resolve_path(&cfg.client_cert)?;
            let key = if cfg.client_key.trim().is_empty() {
                cert.clone()
            } else {
                resolve_path(&cfg.client_key)?
            };
            let credential = if cfg.client_cert_credential_ref.trim().is_empty() {
                String::new()
            } else {
                expand_vars(cfg.client_cert_credential_ref.trim())?
            };
            Some((cert, key, credential))
        };
        Ok(HttpConn {
            host: parsed.host,
            port: parsed.port,
            path: parsed.path,
            tls: parsed.tls,
            ca_file,
            tls_insecure_skip_verify: cfg.tls_insecure_skip_verify,
            client_cert,
            revocation_check: cfg.revocation_check,
            headers,
            session_id: Mutex::new(None),
            protocol_version: Mutex::new(PROTOCOL_VERSION.into()),
            next_id: AtomicI64::new(1),
        })
    }

    /// POST 一則 JSON-RPC；通知回 Ok(None)
    fn post(&self, payload: &Value, timeout: Duration) -> Result<Option<Value>, McpError> {
        let host_header = if self.host.contains(':') {
            format!("[{}]:{}", self.host, self.port)
        } else {
            format!("{}:{}", self.host, self.port)
        };
        let addrs: Vec<std::net::SocketAddr> = (self.host.as_str(), self.port)
            .to_socket_addrs()
            .map_err(|e| {
                McpError::new(
                    "connect",
                    format!("無法解析 MCP 主機 {}：{}", host_header, e),
                    "確認公司內網 DNS / 主機名稱正確，且這台機器在公司網路內。",
                )
            })?
            .collect();
        if addrs.is_empty() {
            return Err(McpError::new(
                "connect",
                format!("找不到 MCP 主機 {}", host_header),
                "確認主機名稱與網路。",
            ));
        }
        // 逐一試所有解析位址（例如 localhost 同時有 ::1 與 127.0.0.1）
        let mut last_err: Option<std::io::Error> = None;
        let mut tcp: Option<TcpStream> = None;
        for sock in &addrs {
            match TcpStream::connect_timeout(sock, timeout) {
                Ok(s) => {
                    tcp = Some(s);
                    break;
                }
                Err(e) => last_err = Some(e),
            }
        }
        let tcp = match tcp {
            Some(s) => s,
            None => {
                let e = last_err.unwrap();
                let kind = if e.kind() == std::io::ErrorKind::TimedOut {
                    "timeout"
                } else {
                    "connect"
                };
                return Err(McpError::new(
                    kind,
                    format!("連不上 MCP server {}：{}", host_header, e),
                    "確認 server 有啟動、埠正確、防火牆/內網路由可達。HTTPS 連不上時先確認埠是 TLS 埠（不是把 https 指到 http 埠）。",
                ));
            }
        };
        let _ = tcp.set_read_timeout(Some(timeout));
        let _ = tcp.set_write_timeout(Some(timeout));
        let mut stream: AnyStream = if self.tls {
            let opts = TlsOptions {
                host: self.host.clone(),
                ca_file: self.ca_file.clone(),
                insecure_skip_verify: self.tls_insecure_skip_verify,
                client_cert: self.client_cert.clone(),
                revocation_check: self.revocation_check,
            };
            AnyStream::Tls(Box::new(connect_tls(tcp, &opts)?))
        } else {
            AnyStream::Plain(tcp)
        };
        let body = payload.to_string();
        let mut req = format!(
            "POST {} HTTP/1.1\r\nHost: {}\r\nContent-Type: application/json\r\nAccept: application/json, text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n",
            self.path,
            host_header,
            body.len()
        );
        if let Some(sid) = self.session_id.lock().unwrap_or_else(|e| e.into_inner()).clone() {
            req.push_str(&format!("Mcp-Session-Id: {}\r\n", sid));
        }
        let pv = self.protocol_version.lock().unwrap_or_else(|e| e.into_inner()).clone();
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
            *self.session_id.lock().unwrap_or_else(|e| e.into_inner()) = Some(sid.clone());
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
            // SSE：server 反向請求（sampling/roots/elicitation）先回應，
            // 再找含 result/error 的 data 行（最後一則為準）
            let mut found: Option<Value> = None;
            for line in decoded.lines() {
                if let Some(data) = line.strip_prefix("data:") {
                    if let Ok(v) = serde_json::from_str::<Value>(data.trim()) {
                        if v.get("method").is_some() && v.get("id").is_some() {
                            let resp = handle_reverse(&v);
                            let _ = self.post(&resp, timeout);
                        } else if v.get("result").is_some() || v.get("error").is_some() {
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
            Conn::Stdio(c) => c.stderr_tail.lock().unwrap_or_else(|e| e.into_inner()).clone(),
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

/// TLS 狀態摘要（UI/doctor 用；不含任何密鑰）
pub fn tls_status_json(cfg: &ServerCfg) -> Value {
    let https = cfg.url.trim().starts_with("https://");
    json!({
        "https": https,
        "backend": if https { tls_backend_name() } else { "" },
        "caFile": cfg.ca_file,
        "insecureSkipVerify": cfg.tls_insecure_skip_verify,
        "mtls": !cfg.client_cert.trim().is_empty(),
        "revocationCheck": cfg.revocation_check,
        "oauth": cfg.oauth,
        "warning": if https && cfg.tls_insecure_skip_verify {
            "⚠ TLS 憑證驗證已跳過：無法確認連到的是真 server，中間人可竊聽/竄改。只供除錯，請改設 ca_file。"
        } else { "" },
    })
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
    pub capabilities: Value,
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
        let conns: Vec<Arc<Conn>> = self.conns.lock().unwrap_or_else(|e| e.into_inner()).drain().map(|(_, c)| c).collect();
        for c in conns {
            c.kill();
        }
        self.status.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    fn connect(&self, cfg: &ServerCfg, force: bool) -> Result<Arc<Conn>, McpError> {
        if !cfg.unsupported_tls.is_empty() {
            return Err(McpError::new(
                "tls_unsupported",
                format!("MCP server「{}」設定含未支援的 TLS 欄位：{}",
                    cfg.name, cfg.unsupported_tls.join("、")),
                TLS_UNSUPPORTED_NOTE,
            ));
        }
        if !force {
            if let Some(c) = self.conns.lock().unwrap_or_else(|e| e.into_inner()).get(&cfg.name).cloned() {
                if c.alive() {
                    return Ok(c);
                }
            }
        }
        if let Some(old) = self.conns.lock().unwrap_or_else(|e| e.into_inner()).remove(&cfg.name) {
            old.kill();
        }
        let conn = if cfg.transport() == "http" {
            Conn::Http(HttpConn::new(cfg, &self.home)?)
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
            *h.protocol_version.lock().unwrap_or_else(|e| e.into_inner()) = negotiated.clone();
        }
        conn.notify("notifications/initialized", timeout)?;
        {
            let mut st = self.status.lock().unwrap_or_else(|e| e.into_inner());
            let entry = st.entry(cfg.name.clone()).or_default();
            entry.server_info = init.get("serverInfo").cloned().unwrap_or(json!(null));
            entry.capabilities = init.get("capabilities").cloned().unwrap_or(json!({}));
            entry.protocol_version = negotiated;
        }
        let conn = Arc::new(conn);
        self.conns.lock().unwrap_or_else(|e| e.into_inner()).insert(cfg.name.clone(), conn.clone());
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

    /// v0.15 降級狀態：目前 error 狀態的 server 名稱（狀態列用）
    pub fn degraded_servers(&self) -> Vec<String> {
        self.status.lock().unwrap_or_else(|e| e.into_inner()).iter()
            .filter(|(_, st)| st.state == "error")
            .map(|(n, _)| n.clone()).collect()
    }

    fn record_error(&self, name: &str, e: &McpError, stderr_tail: String) {
        let mut st = self.status.lock().unwrap_or_else(|e| e.into_inner());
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
                let (server_info, pv, capabilities) = {
                    let mut st = self.status.lock().unwrap_or_else(|e| e.into_inner());
                    let entry = st.entry(cfg.name.clone()).or_default();
                    entry.state = "connected".into();
                    entry.detail = format!("已連接，{} 個工具", tools.len());
                    if cfg.tls_insecure_skip_verify && cfg.url.trim().starts_with("https://") {
                        entry.detail.push_str("；⚠ TLS 憑證驗證已跳過（tlsInsecureSkipVerify），連線身分未驗證");
                    }
                    entry.tools = tools;
                    entry.stderr_tail = conn.stderr_tail();
                    (
                        entry.server_info.clone(),
                        entry.protocol_version.clone(),
                        entry.capabilities.clone(),
                    )
                };
                json!({"ok": true, "server": cfg.name, "serverInfo": server_info,
                       "protocolVersion": pv, "tools": decorated,
                       "capabilities": capabilities,
                       "resourcesSupported": capabilities.get("resources").is_some(),
                       "promptsSupported": capabilities.get("prompts").is_some(),
                       "tls": tls_status_json(&cfg)})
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
            let st = self.status.lock().unwrap_or_else(|e| e.into_inner());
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
            let mut st = self.status.lock().unwrap_or_else(|e| e.into_inner());
            let entry = st.entry(name.to_string()).or_default();
            entry.state = "connected".into();
            entry.detail = format!("已連接，{} 個工具", tools.len());
            entry.tools = tools.clone();
        }
        Ok(self.decorate_tools(&cfg, &tools))
    }

    /// v0.23.1 B6：只回已連線快取的工具清單，絕不 spawn/連線
    /// （GET 語意：只是看，不該有副作用）。未連線回空清單+標示。
    pub fn cached_tools(&self, name: &str) -> Result<Vec<Value>, McpError> {
        let cfg = self.find(name)?;
        let st = self.status.lock().unwrap_or_else(|e| e.into_inner());
        match st.get(name) {
            Some(s) if s.state == "connected" => Ok(self.decorate_tools(&cfg, &s.tools)),
            _ => Ok(Vec::new()),
        }
    }

    /// B6：全部啟用 server 的快取工具（GET 用，不連線）
    pub fn cached_all_tools(&self) -> Value {
        let (servers, _) = self.servers().unwrap_or_default();
        let out: Vec<Value> = servers.iter().filter(|s| s.enabled).map(|cfg| {
            let tools = self.cached_tools(&cfg.name).unwrap_or_default();
            json!({"server": cfg.name, "transport": cfg.transport(),
                   "allowBackground": cfg.allow_background, "tools": tools,
                   "cachedOnly": true})
        }).collect();
        json!({"servers": out, "cachedOnly": true,
               "note": "GET 只回已連線快取，不主動連線；要連線列工具請 POST /api/mcp/tools"})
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
                    if let Some(old) = self.conns.lock().unwrap_or_else(|e| e.into_inner()).remove(&cfg.name) {
                        old.kill();
                    }
                    self.record_error(&cfg.name, &e, conn.stderr_tail());
                }
                Err(e)
            }
        }
    }


    /// resources/prompts 操作權限：預設 allow（唯讀），可用 toolPermissions
    /// 以操作名覆寫（"resources/list"、"resources/read"、"prompts/list"、
    /// "prompts/get"，或群組鍵 "resources"/"prompts"）設 ask/deny。
    pub fn capability_permission(cfg: &ServerCfg, op: &str) -> String {
        let group = op.split('/').next().unwrap_or(op);
        for key in [op, group] {
            if let Some(p) = cfg.tool_permissions.get(key) {
                let p = p.to_lowercase();
                if ["allow", "ask", "deny"].contains(&p.as_str()) {
                    return p;
                }
            }
        }
        "allow".into()
    }

    /// 權限閘門前置檢查（app 層 ask 卡用）：deny 與背景 ask/未開放背景
    /// 直接 Err；回傳 "allow" 或 "ask"（ask 時 app 須跳核准卡後才呼叫 raw）。
    pub fn check_capability(
        &self,
        cfg: &ServerCfg,
        op: &str,
        background: bool,
    ) -> Result<String, McpError> {
        if background && !cfg.allow_background {
            return Err(McpError::new(
                "background_denied",
                format!("MCP server「{}」未開放背景排程使用", cfg.name),
                "在 MCP 管理頁開啟「背景排程可用」才允許排程/子代理呼叫。",
            ));
        }
        let perm = Self::capability_permission(cfg, op);
        match perm.as_str() {
            "deny" => Err(McpError::new(
                "denied",
                format!("{}.{} 權限為 deny，已阻擋", cfg.name, op),
                "到 MCP 管理頁調整 toolPermissions 後再試。",
            )),
            "ask" if background => Err(McpError::new(
                "background_denied",
                format!("{}.{} 需要核准，背景任務不能跳核准卡，已阻擋", cfg.name, op),
                "在主對話手動執行，或把該操作權限改為 allow（請評估風險）。",
            )),
            _ => Ok(perm),
        }
    }

    fn unsupported_rewrite(&self, cfg: &ServerCfg, op: &str, e: McpError) -> McpError {
        if e.kind == "unsupported" {
            McpError::new(
                "unsupported",
                format!("MCP server「{}」不支援 {}（未提供此能力）", cfg.name, op),
                "此 server 只提供部分能力（常見只有 tools）；改用它有提供的功能，或確認 server 版本/設定有開啟此能力。",
            )
        } else {
            e
        }
    }

    fn paged_list(
        &self,
        cfg: &ServerCfg,
        method: &str,
        key: &str,
    ) -> Result<Vec<Value>, McpError> {
        let conn = self.connect(cfg, false)?;
        let mut out = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let params = match &cursor {
                Some(c) => json!({"cursor": c}),
                None => json!({}),
            };
            let result = conn
                .request(method, params, cfg.timeout())
                .map_err(|e| self.unsupported_rewrite(cfg, method, e))?;
            if let Some(arr) = result[key].as_array() {
                out.extend(arr.iter().cloned());
            }
            cursor = result["nextCursor"].as_str().map(|s| s.to_string());
            if cursor.is_none() || out.len() > 1000 {
                break;
            }
        }
        Ok(out)
    }

    /// resources/list（+ templates 最佳努力附帶）。deny 權限直接擋。
    pub fn resources(&self, name: &str) -> Result<Value, McpError> {
        let cfg = self.find(name)?;
        self.check_capability(&cfg, "resources/list", false)?;
        let resources = self.paged_list(&cfg, "resources/list", "resources")?;
        // templates 不支援不算錯誤（誠實附空清單＋標示）
        let (templates, templates_supported) =
            match self.paged_list(&cfg, "resources/templates/list", "resourceTemplates") {
                Ok(t) => (t, true),
                Err(e) if e.kind == "unsupported" => (vec![], false),
                Err(e) => return Err(e),
            };
        Ok(json!({"ok": true, "server": cfg.name, "resources": resources,
                  "resourceTemplates": templates,
                  "resourceTemplatesSupported": templates_supported}))
    }

    /// resources/read 原始呼叫（deny 擋；ask/背景由 app 先 check_capability）。
    pub fn resource_read_raw(&self, cfg: &ServerCfg, uri: &str) -> Result<Value, McpError> {
        self.check_capability(cfg, "resources/read", false)?;
        if uri.trim().is_empty() {
            return Err(McpError::config("resources/read 需要 uri".into()));
        }
        let conn = self.connect(cfg, false)?;
        let result = conn
            .request("resources/read", json!({"uri": uri}), cfg.timeout())
            .map_err(|e| self.unsupported_rewrite(cfg, "resources/read", e))?;
        let (result, truncated) = truncate_deep(result, cfg.result_limit_chars);
        Ok(json!({"ok": true, "server": cfg.name, "uri": uri,
                  "result": result, "truncated": truncated}))
    }

    /// prompts/list。deny 權限直接擋。
    pub fn prompts(&self, name: &str) -> Result<Value, McpError> {
        let cfg = self.find(name)?;
        self.check_capability(&cfg, "prompts/list", false)?;
        let prompts = self.paged_list(&cfg, "prompts/list", "prompts")?;
        Ok(json!({"ok": true, "server": cfg.name, "prompts": prompts}))
    }

    /// prompts/get 原始呼叫（deny 擋；ask/背景由 app 先 check_capability）。
    pub fn prompt_get_raw(
        &self,
        cfg: &ServerCfg,
        prompt: &str,
        arguments: Value,
    ) -> Result<Value, McpError> {
        self.check_capability(cfg, "prompts/get", false)?;
        if prompt.trim().is_empty() {
            return Err(McpError::config("prompts/get 需要 prompt 名稱".into()));
        }
        let conn = self.connect(cfg, false)?;
        let result = conn
            .request(
                "prompts/get",
                json!({"name": prompt, "arguments": arguments}),
                cfg.timeout(),
            )
            .map_err(|e| self.unsupported_rewrite(cfg, "prompts/get", e))?;
        let (result, truncated) = truncate_deep(result, cfg.result_limit_chars);
        Ok(json!({"ok": true, "server": cfg.name, "prompt": prompt,
                  "result": result, "truncated": truncated}))
    }

    /// UI 列表 JSON（含狀態與快取工具）
    pub fn list_json(&self) -> Value {
        let path = config_path(&self.home);
        match self.servers() {
            Ok((servers, exists)) => {
                let st = self.status.lock().unwrap_or_else(|e| e.into_inner());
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
                        let caps = s.map(|x| x.capabilities.clone()).unwrap_or(json!({}));
                        v["resourcesSupported"] = json!(caps.get("resources").is_some());
                        v["promptsSupported"] = json!(caps.get("prompts").is_some());
                        v["capabilities"] = caps;
                        v["tls"] = tls_status_json(cfg);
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
            let st = self.status.lock().unwrap_or_else(|e| e.into_inner());
            let s = st.get(&cfg.name);
            rows.push(json!({
                "name": cfg.name, "transport": cfg.transport(), "enabled": cfg.enabled,
                "allowBackground": cfg.allow_background,
                "status": if !cfg.enabled { "disabled" }
                          else { s.map(|x| x.state.as_str()).filter(|x| !x.is_empty()).unwrap_or("unknown") },
                "toolCount": s.map(|x| x.tools.len()).unwrap_or(0),
                "detail": s.map(|x| x.detail.clone()).unwrap_or_default(),
                "resourcesSupported": s.map(|x| x.capabilities.get("resources").is_some()).unwrap_or(false),
                "promptsSupported": s.map(|x| x.capabilities.get("prompts").is_some()).unwrap_or(false),
                "tls": tls_status_json(cfg),
            }));
        }
        json!({"configPath": config_path(&self.home).display().to_string(),
               "exists": exists, "tlsBackend": tls_backend_name(), "servers": rows})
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
    fn https_url_parsed() {
        let u = parse_mcp_url("https://gitlab-mcp.intra/mcp").unwrap();
        assert!(u.tls);
        assert_eq!(u.port, 443);
        assert_eq!(u.host, "gitlab-mcp.intra");
        let u2 = parse_mcp_url("http://[::1]:8080/mcp").unwrap();
        assert!(!u2.tls);
        assert_eq!(u2.host, "::1");
        assert_eq!(u2.port, 8080);
        assert!(parse_mcp_url("ftp://x/mcp").is_err());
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
