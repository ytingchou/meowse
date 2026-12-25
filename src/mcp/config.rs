// Phase3 拆分：自 src/mcp.rs 機械搬移，行為不變。
#[allow(unused_imports)]
use super::*;


pub(super) const PROTOCOL_VERSION: &str = "2025-03-26";

pub(crate) const MASK: &str = "••••••（已遮罩）";

const DEFAULT_RESULT_LIMIT: usize = 20_000;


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
const UNSUPPORTED_TLS_FIELDS: &[&str] = &["crlFile", "ocspStapling"];

pub(super) const TLS_UNSUPPORTED_NOTE: &str =
    "未支援自訂 CRL 檔與 OCSP stapling 強制檢查；mTLS client 憑證（clientCert/clientKey，Windows 用 PFX）與 revocationCheck（系統 CRL/OCSP 吊銷檢查）已支援。";


impl ServerCfg {
    pub(crate) fn transport(&self) -> &'static str {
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


pub(super) fn mask_secret(v: &str) -> String {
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
type VaultResolver = std::sync::Arc<dyn Fn(&str) -> Result<String, String> + Send + Sync>;

static VAULT_RESOLVER: std::sync::OnceLock<std::sync::Mutex<Option<VaultResolver>>> = std::sync::OnceLock::new();

pub(crate) fn set_vault_resolver(resolver: VaultResolver) {
    let cell = VAULT_RESOLVER.get_or_init(|| std::sync::Mutex::new(None));
    *cell.lock_recover() = Some(resolver);
}

pub(crate) fn expand_vault(s: &str) -> Result<String, McpError> {
    if !s.contains("vault:") {
        return Ok(s.to_string());
    }
    let cell = VAULT_RESOLVER.get_or_init(|| std::sync::Mutex::new(None));
    let resolver = cell.lock_recover().clone();
    match resolver {
        Some(r) => r(s).map_err(McpError::config),
        None => Err(McpError::config("設定含 vault: 引用但憑證庫未解鎖（Settings > Data > 憑證庫解鎖）".into())),
    }
}


/// v0.12 反向請求 context（app 注入 sampler/elicitor/roots）
static REVERSE_CTX: std::sync::OnceLock<std::sync::Mutex<Option<std::sync::Arc<crate::v12::ReverseContext>>>> = std::sync::OnceLock::new();

pub(crate) fn set_reverse_context(ctx: crate::v12::ReverseContext) {
    let cell = REVERSE_CTX.get_or_init(|| std::sync::Mutex::new(None));
    *cell.lock_recover() = Some(std::sync::Arc::new(ctx));
}

pub(super) fn handle_reverse(req: &Value) -> Value {
    let cell = REVERSE_CTX.get_or_init(|| std::sync::Mutex::new(None));
    let ctx = cell.lock_recover().clone();
    match ctx {
        Some(c) => crate::v12::handle_reverse_request(req, &c),
        None => {
            let fallback = crate::v12::ReverseContext { roots: vec![], sampler: None, elicitor: None };
            crate::v12::handle_reverse_request(req, &fallback)
        }
    }
}


/// 展開 $VAR / ${VAR} 環境變數引用；找不到變數明確報錯（不默默用空字串）
pub(super) fn expand_vars(s: &str) -> Result<String, McpError> {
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
            match effects::env_var(&name) {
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


pub(crate) fn config_path(home: &Path) -> PathBuf {
    home.join("mcp.json")
}


/// 載入設定；回傳 (servers, 檔案是否存在)。解析失敗回 Err（不默默當空設定）
pub fn load_config(home: &Path) -> Result<(Vec<ServerCfg>, bool), String> {
    let path = config_path(home);
    if !effects::path_exists(&(path)) {
        return Ok((vec![], false));
    }
    let text = effects::read_string(&path).map_err(|e| format!("讀不到 mcp.json：{}", e))?;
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
    pub(super) fn new(kind: &str, message: String, hint: &str) -> Self {
        McpError { kind: kind.into(), message, hint: hint.into() }
    }
    pub fn config(message: String) -> Self {
        Self::new("config", message, "檢查 mcp.json 設定後再測試連線。")
    }
    pub(crate) fn to_json(&self) -> Value {
        json!({"ok": false, "error": self.message, "errorKind": self.kind, "hint": self.hint})
    }
}


impl std::fmt::Display for McpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}（{}）", self.message, self.hint)
    }
}
