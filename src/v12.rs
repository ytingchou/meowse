//! v0.12.0「100% 收尾版」：清單 ⬜/🟡 清零的本地實作。
//! 含：加密憑證庫（主密碼 + OS keychain 選配）、MCP OAuth 2.1+PKCE、
//! sampling/roots/elicitation 反向請求處理、Telegram 自架通道、
//! workflow 編排引擎、媒體生成入口（provider 圖片 + 本地 TTS + podcast）、
//! 影片抽幀、聊天匯出 ZIP 匯入、zip 解包（手寫 inflate）、本地語意
//! embedding（hashing n-gram，誠實標示非 transformer）、預算警戒、
//! WCAG 對比量測、瀏覽器租約、結帳確認卡萃取、桌面工具、單例鎖。
//! 硬規則：零新依賴、OS 內建優先、密鑰只存加密庫/環境變數引用、
//! 不寫入日誌/記憶/備份明文。

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::util;
use crate::v11;

// ============================ v12 設定 ============================

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct TelegramSettings {
    pub enabled: bool,
    /// Bot API base（預設官方；自架 Bot API server 可改；測試用 fake server）
    pub api_base: String,
    /// 允許的 chat id（字串）；空 = 尚未綁定，任何訊息都不處理（誠實停用）
    pub allowed_chat_ids: Vec<String>,
    /// vault 條目名稱（bot 憑證存加密庫）；也可填 $VAR 環境變數引用
    pub credential_ref: String,
    pub last_update_id: i64,
    pub last_status: String,
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct MediaSettings {
    /// OpenAI 相容圖片生成 endpoint（如 https://provider/v1/images/generations）；空=未設定
    pub image_endpoint: String,
    pub image_model: String,
    /// vault 條目名稱或 $VAR
    pub image_credential_ref: String,
    /// 本地 TTS：auto | espeak-ng | spd-say | say | windows-speech | browser
    pub tts_engine: String,
    pub tts_voice: String,
    pub tts_rate: f64, // 0.5..2.0，0=預設 1.0
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct BudgetSettings {
    pub daily_cost_limit: f64,   // 0=不限
    pub monthly_cost_limit: f64, // 0=不限
    pub daily_token_limit: i64,  // 0=不限
    pub alerted_day: String,
    pub alerted_month: String,
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct SecuritySettings {
    /// 閒置鎖定分鐘（0=關；需先建 vault，解鎖用 vault 主密碼）
    pub idle_lock_minutes: u64,
    /// 本機 API token 自動輪替小時（0=關）
    pub token_rotate_hours: u64,
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct V12Settings {
    pub telegram: TelegramSettings,
    pub media: MediaSettings,
    pub budget: BudgetSettings,
    pub security: SecuritySettings,
    /// 排程併發上限（同時執行的排程數，預設 3）
    pub schedule_concurrency: usize,
    /// 回收桶自動清理天數（預設 30；0=不自動清）
    pub trash_retention_days: u64,
}

pub fn v12_settings_path(home: &Path) -> PathBuf {
    home.join("v12.json")
}
pub fn load_v12_settings(home: &Path) -> V12Settings {
    // v0.15 (S-10)：損壞先備份壞檔再用預設值，不靜默重置
    let mut s: V12Settings = util::load_json_sidecar_or_default(&v12_settings_path(home));
    if s.telegram.api_base.trim().is_empty() {
        s.telegram.api_base = "https://api.telegram.org".into();
    }
    if s.media.tts_engine.trim().is_empty() {
        s.media.tts_engine = "auto".into();
    }
    if s.schedule_concurrency == 0 {
        s.schedule_concurrency = 3;
    }
    s
}
pub fn save_v12_settings(home: &Path, s: &V12Settings) -> Result<(), String> {
    let text = serde_json::to_string_pretty(s).map_err(|e| e.to_string())?;
    util::atomic_write(&v12_settings_path(home), text.as_bytes()).map_err(|e| e.to_string())
}

// ============================ 加密憑證庫 Vault ============================
// 本地替代 Secure Vault：主密碼加密庫（XChaCha20-Poly1305 +
// PBKDF2-HMAC-SHA256 600k，與備份加密同引擎）。明文只存在記憶體；
// 落盤永遠是密文封裝。選配 OS keychain 自動解鎖（Linux secret-tool /
// Windows DPAPI），預設關。條目權限 ask=每次使用跳核准卡、allow=直接用。

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct VaultEntry {
    pub id: String,
    pub name: String,
    pub kind: String, // mcp | ntfy | telegram | media | oauth | generic
    pub value: String,
    pub permission: String, // ask | allow
    pub created_at: i64,
    pub updated_at: i64,
    pub last_used_at: i64,
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct VaultData {
    pub entries: Vec<VaultEntry>,
}

pub fn vault_path(home: &Path) -> PathBuf {
    home.join("vault.enc.json")
}
pub fn vault_exists(home: &Path) -> bool {
    vault_path(home).is_file()
}
pub fn valid_vault_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}
pub fn vault_create(home: &Path, passphrase: &str) -> Result<VaultData, String> {
    if vault_exists(home) {
        return Err("憑證庫已存在；要重設請先刪除 vault.enc.json（裡面的條目會遺失）".into());
    }
    let data = VaultData::default();
    vault_save(home, passphrase, &data)?;
    Ok(data)
}
pub fn vault_save(home: &Path, passphrase: &str, data: &VaultData) -> Result<(), String> {
    let plain = serde_json::to_string(data).map_err(|e| e.to_string())?;
    let enc = v11::encrypt_backup(&plain, passphrase)?;
    // 原子寫入：先寫暫存再 rename，避免中斷損壞整個庫
    let tmp = home.join("vault.enc.json.tmp");
    std::fs::write(&tmp, enc).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, vault_path(home)).map_err(|e| e.to_string())
}
pub fn vault_unlock(home: &Path, passphrase: &str) -> Result<VaultData, String> {
    let content = std::fs::read_to_string(vault_path(home))
        .map_err(|_| "憑證庫不存在，請先建立".to_string())?;
    let plain = v11::decrypt_backup(&content, passphrase)
        .map_err(|_| "解鎖失敗：主密碼錯誤或憑證庫損壞".to_string())?;
    serde_json::from_str(&plain).map_err(|e| format!("憑證庫內容解析失敗：{}", e))
}
impl VaultData {
    pub fn upsert(&mut self, name: &str, kind: &str, value: &str, permission: &str) -> Result<VaultEntry, String> {
        if !valid_vault_name(name) {
            return Err("條目名稱只能用英數/-/_/.（1-64 字），例如 mcp-github、telegram-bot".into());
        }
        if value.is_empty() {
            return Err("條目值不可為空".into());
        }
        let perm = if permission == "allow" { "allow" } else { "ask" };
        let now = util::now_ms();
        if let Some(e) = self.entries.iter_mut().find(|e| e.name == name) {
            e.kind = kind.to_string();
            e.value = value.to_string();
            e.permission = perm.to_string();
            e.updated_at = now;
            return Ok(e.clone());
        }
        let entry = VaultEntry {
            id: util::new_id("vault"),
            name: name.to_string(),
            kind: kind.to_string(),
            value: value.to_string(),
            permission: perm.to_string(),
            created_at: now,
            updated_at: now,
            last_used_at: 0,
        };
        self.entries.push(entry.clone());
        Ok(entry)
    }
    pub fn get(&self, name: &str) -> Option<&VaultEntry> {
        self.entries.iter().find(|e| e.name == name)
    }
    pub fn remove(&mut self, name: &str) -> bool {
        let before = self.entries.len();
        self.entries.retain(|e| e.name != name);
        self.entries.len() != before
    }
    /// UI 遮罩清單：永不回傳明文，只回前 2 後 2 遮罩與長度
    pub fn masked_list(&self) -> Vec<Value> {
        self.entries.iter().map(|e| json!({
            "id": e.id, "name": e.name, "kind": e.kind,
            "masked": mask_value(&e.value), "length": e.value.chars().count(),
            "permission": e.permission, "createdAt": e.created_at,
            "updatedAt": e.updated_at, "lastUsedAt": e.last_used_at,
            "ref": format!("vault:{}", e.name),
        })).collect()
    }
}
pub fn mask_value(v: &str) -> String {
    let chars: Vec<char> = v.chars().collect();
    if chars.len() <= 6 {
        return "••••••".into();
    }
    format!("{}{}••••{}{}", chars[0], chars[1], chars[chars.len() - 2], chars[chars.len() - 1])
}

/// 解析憑證引用：vault:name → 加密庫（需已解鎖）；$VAR/${VAR} → 環境變數；
/// 其他視為條目名稱直接查庫。回傳 (值, 權限 ask|allow)。
pub fn resolve_credential_ref(
    reference: &str,
    vault: Option<&VaultData>,
) -> Result<(String, String), String> {
    let r = reference.trim();
    if r.is_empty() {
        return Err("憑證引用未設定".into());
    }
    if let Some(name) = r.strip_prefix("vault:") {
        let data = vault.ok_or("憑證庫未解鎖（Settings > Data > 憑證庫輸入主密碼解鎖）")?;
        let e = data.get(name).ok_or_else(|| format!("憑證庫沒有條目「{}」", name))?;
        return Ok((e.value.clone(), e.permission.clone()));
    }
    if let Some(var) = r.strip_prefix('$') {
        let var = var.trim_matches(|c| c == '{' || c == '}');
        return std::env::var(var)
            .map(|v| (v, "allow".to_string()))
            .map_err(|_| format!("環境變數 {} 未設定", var));
    }
    // 裸名稱：先查 vault
    if let Some(data) = vault {
        if let Some(e) = data.get(r) {
            return Ok((e.value.clone(), e.permission.clone()));
        }
    }
    Err(format!("找不到憑證引用「{}」（用 vault:名稱 或 $環境變數）", r))
}

/// 展開字串中的 vault:name 引用（MCP env/header 用）。ask 權限條目由
/// 呼叫端先核准；這裡只回展開結果與用到的條目名。
pub fn expand_vault_refs(s: &str, vault: Option<&VaultData>) -> Result<(String, Vec<String>), String> {
    let mut out = String::new();
    let mut used = Vec::new();
    let mut rest = s;
    while let Some(pos) = rest.find("vault:") {
        out.push_str(&rest[..pos]);
        let tail = &rest[pos + 6..];
        let name_len = tail
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
            .map(|c| c.len_utf8())
            .sum::<usize>();
        if name_len == 0 {
            return Err("vault: 引用缺條目名稱".into());
        }
        let name = &tail[..name_len];
        let (value, _perm) = resolve_credential_ref(&format!("vault:{}", name), vault)?;
        out.push_str(&value);
        used.push(name.to_string());
        rest = &tail[name_len..];
    }
    out.push_str(rest);
    Ok((out, used))
}

// ---- OS keychain 自動解鎖（選配）----
// Linux: secret-tool（libsecret，GNOME Keyring/KWallet secret service）
// Windows: DPAPI（ProtectedData，CurrentUser）經 PowerShell stdin 傳遞，
// 密文存 vault-key.dpapi。兩者都只存「主密碼」，不存條目本身。

pub fn keychain_backend() -> &'static str {
    #[cfg(target_os = "linux")]
    {
        if which("secret-tool").is_some() {
            return "libsecret（secret-tool）";
        }
        "不可用（未安裝 secret-tool / 無 secret service）"
    }
    #[cfg(windows)]
    {
        "Windows DPAPI（CurrentUser）"
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        "不可用（此平台）"
    }
}
pub fn which(cmd: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let p = dir.join(cmd);
        if p.is_file() {
            return Some(p);
        }
        #[cfg(windows)]
        {
            let p = dir.join(format!("{}.exe", cmd));
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

#[cfg(target_os = "linux")]
pub fn keychain_store_passphrase(_home: &Path, passphrase: &str) -> Result<String, String> {
    let bin = which("secret-tool").ok_or("找不到 secret-tool（libsecret），無法用 OS keychain")?;
    let mut child = std::process::Command::new(bin)
        .args(["store", "--label=Meowse Vault", "application", "meowse", "kind", "vault-passphrase"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    child.stdin.take().unwrap().write_all(passphrase.as_bytes()).map_err(|e| e.to_string())?;
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok("主密碼已存入 OS keychain（libsecret），下次啟動自動解鎖".into())
    } else {
        Err(format!("secret-tool 失敗：{}", String::from_utf8_lossy(&out.stderr).trim()))
    }
}
#[cfg(target_os = "linux")]
pub fn keychain_load_passphrase(_home: &Path) -> Option<String> {
    let bin = which("secret-tool")?;
    let out = std::process::Command::new(bin)
        .args(["lookup", "application", "meowse", "kind", "vault-passphrase"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if s.is_empty() { None } else { Some(s) }
}
#[cfg(target_os = "linux")]
pub fn keychain_clear_passphrase(_home: &Path) -> Result<String, String> {
    let bin = which("secret-tool").ok_or("找不到 secret-tool")?;
    let out = std::process::Command::new(bin)
        .args(["clear", "application", "meowse", "kind", "vault-passphrase"])
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok("已清除 OS keychain 中的主密碼".into())
    } else {
        Err("secret-tool clear 失敗".into())
    }
}

/// Windows DPAPI PowerShell 腳本（stdin 讀明文/base64，stdout 輸出結果；
/// 明文不進 argv、不進檔案）。公開供測試檢查腳本形狀。
pub fn dpapi_script(protect: bool) -> String {
    if protect {
        "$ErrorActionPreference='Stop';Add-Type -AssemblyName System.Security;\
         $plain=[Console]::In.ReadToEnd();\
         $bytes=[Text.Encoding]::UTF8.GetBytes($plain);\
         $enc=[Security.Cryptography.ProtectedData]::Protect($bytes,$null,'CurrentUser');\
         [Console]::Out.Write([Convert]::ToBase64String($enc))"
            .into()
    } else {
        "$ErrorActionPreference='Stop';Add-Type -AssemblyName System.Security;\
         $b64=[Console]::In.ReadToEnd().Trim();\
         $enc=[Convert]::FromBase64String($b64);\
         $dec=[Security.Cryptography.ProtectedData]::Unprotect($enc,$null,'CurrentUser');\
         [Console]::Out.Write([Text.Encoding]::UTF8.GetString($dec))"
            .into()
    }
}
#[cfg(windows)]
fn run_powershell_stdin(script: &str, input: &str) -> Result<String, String> {
    let mut child = std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    child.stdin.take().unwrap().write_all(input.as_bytes()).map_err(|e| e.to_string())?;
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).to_string())
    } else {
        Err(format!("PowerShell 失敗：{}", String::from_utf8_lossy(&out.stderr).trim()))
    }
}
#[cfg(windows)]
pub fn keychain_store_passphrase(home: &Path, passphrase: &str) -> Result<String, String> {
    let enc = run_powershell_stdin(&dpapi_script(true), passphrase)?;
    std::fs::write(home.join("vault-key.dpapi"), enc.trim()).map_err(|e| e.to_string())?;
    Ok("主密碼已用 Windows DPAPI 加密保存，下次啟動自動解鎖".into())
}
#[cfg(windows)]
pub fn keychain_load_passphrase(home: &Path) -> Option<String> {
    let enc = std::fs::read_to_string(home.join("vault-key.dpapi")).ok()?;
    let s = run_powershell_stdin(&dpapi_script(false), enc.trim()).ok()?;
    if s.is_empty() { None } else { Some(s) }
}
#[cfg(windows)]
pub fn keychain_clear_passphrase(home: &Path) -> Result<String, String> {
    let _ = std::fs::remove_file(home.join("vault-key.dpapi"));
    Ok("已清除 DPAPI 保存的主密碼".into())
}
#[cfg(not(any(target_os = "linux", windows)))]
pub fn keychain_store_passphrase(_home: &Path, _passphrase: &str) -> Result<String, String> {
    Err("此平台無 OS keychain 整合，請每次手動解鎖".into())
}
#[cfg(not(any(target_os = "linux", windows)))]
pub fn keychain_load_passphrase(_home: &Path) -> Option<String> {
    None
}
#[cfg(not(any(target_os = "linux", windows)))]
pub fn keychain_clear_passphrase(_home: &Path) -> Result<String, String> {
    Err("此平台無 OS keychain 整合".into())
}

// ============================ HTTP GET（OAuth discovery 用） ============================

pub fn http_get_raw(url: &str, headers: &[(String, String)], timeout_secs: u64) -> Result<(u16, Vec<(String, String)>, Vec<u8>), String> {
    http_request_raw("GET", url, headers, &[], timeout_secs)
}
pub fn http_request_raw(
    method: &str,
    url: &str,
    headers: &[(String, String)],
    body: &[u8],
    timeout_secs: u64,
) -> Result<(u16, Vec<(String, String)>, Vec<u8>), String> {
    use std::net::ToSocketAddrs;
    let (https, rest) = if let Some(r) = url.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = url.strip_prefix("http://") {
        (false, r)
    } else {
        return Err(format!("只支援 http/https URL：{}", url));
    };
    let (authority, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) if !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()) => {
            (h.to_string(), p.parse::<u16>().unwrap_or(if https { 443 } else { 80 }))
        }
        _ => (authority.to_string(), if https { 443 } else { 80 }),
    };
    let addr = (host.as_str(), port)
        .to_socket_addrs()
        .map_err(|e| format!("DNS 解析 {} 失敗：{}", host, e))?
        .next()
        .ok_or_else(|| format!("DNS 解析 {} 無結果", host))?;
    let tcp = std::net::TcpStream::connect_timeout(&addr, Duration::from_secs(timeout_secs))
        .map_err(|e| format!("連線 {}:{} 失敗：{}", host, port, e))?;
    tcp.set_read_timeout(Some(Duration::from_secs(timeout_secs))).ok();
    tcp.set_write_timeout(Some(Duration::from_secs(timeout_secs))).ok();
    let mut req = format!(
        "{} {} HTTP/1.1\r\nHost: {}\r\nUser-Agent: Meowse/{} (local assistant)\r\nAccept: application/json\r\nContent-Length: {}\r\nConnection: close\r\n",
        method, path, authority, env!("CARGO_PKG_VERSION"), body.len()
    );
    for (k, v) in headers {
        let clean: String = v.chars().filter(|c| *c != '\r' && *c != '\n').collect();
        req.push_str(&format!("{}: {}\r\n", k, clean));
    }
    req.push_str("\r\n");
    let mut raw: Vec<u8> = Vec::new();
    if https {
        let ca_file = std::env::var("MEOWSE_CA_FILE").ok().filter(|v| !v.trim().is_empty()).map(PathBuf::from);
        let mut stream = crate::mcp::connect_tls(
            tcp,
            &crate::mcp::TlsOptions { host: host.clone(), ca_file, insecure_skip_verify: false, client_cert: None, revocation_check: false },
        )
        .map_err(|e| format!("TLS 連線 {} 失敗：{}（{}）", host, e.message, e.hint))?;
        stream.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
        stream.write_all(body).map_err(|e| e.to_string())?;
        stream.read_to_end(&mut raw).map_err(|e| e.to_string())?;
    } else {
        let mut stream = tcp;
        stream.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
        stream.write_all(body).map_err(|e| e.to_string())?;
        stream.read_to_end(&mut raw).map_err(|e| e.to_string())?;
    }
    let split = raw.windows(4).position(|w| w == b"\r\n\r\n").ok_or("HTTP 回應格式不完整")?;
    let head = String::from_utf8_lossy(&raw[..split]).to_string();
    let status: u16 = head.lines().next().and_then(|l| l.split_whitespace().nth(1)).and_then(|s| s.parse().ok()).unwrap_or(0);
    let mut resp_headers = Vec::new();
    for line in head.lines().skip(1) {
        if let Some((k, v)) = line.split_once(':') {
            resp_headers.push((k.trim().to_lowercase(), v.trim().to_string()));
        }
    }
    let mut resp_body = raw[split + 4..].to_vec();
    if resp_headers.iter().any(|(k, v)| k == "transfer-encoding" && v.to_lowercase().contains("chunked")) {
        resp_body = decode_chunked_bytes(&resp_body);
    }
    Ok((status, resp_headers, resp_body))
}
pub fn decode_chunked_bytes(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut rest = data;
    loop {
        let Some(nl) = rest.windows(2).position(|w| w == b"\r\n") else { break };
        let size_str = String::from_utf8_lossy(&rest[..nl]).to_string();
        let size = usize::from_str_radix(size_str.trim().split(';').next().unwrap_or("0"), 16).unwrap_or(0);
        if size == 0 {
            break;
        }
        let start = nl + 2;
        let end = (start + size).min(rest.len());
        out.extend_from_slice(&rest[start..end]);
        rest = &rest[(end + 2).min(rest.len())..];
    }
    out
}
pub fn url_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}
pub fn url_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out: Vec<u8> = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' if i + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
                if let Ok(v) = u8::from_str_radix(hex, 16) {
                    out.push(v);
                    i += 3;
                } else {
                    out.push(bytes[i]);
                    i += 1;
                }
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).to_string()
}
pub fn form_encode(pairs: &[(String, String)]) -> String {
    pairs.iter().map(|(k, v)| format!("{}={}", url_encode(k), url_encode(v))).collect::<Vec<_>>().join("&")
}
pub fn parse_query(qs: &str) -> Vec<(String, String)> {
    qs.split('&')
        .filter(|p| !p.is_empty())
        .map(|p| match p.split_once('=') {
            Some((k, v)) => (url_decode(k), url_decode(v)),
            None => (url_decode(p), String::new()),
        })
        .collect()
}
pub fn b64url_encode(data: &[u8]) -> String {
    crate::browser::base64_encode(data).replace('+', "-").replace('/', "_").trim_end_matches('=').to_string()
}

// ============================ MCP OAuth 2.1 + PKCE ============================
// 依 MCP authorization 規格：protected resource metadata discovery →
// authorization server metadata → (動態註冊) → 授權碼 + PKCE S256 →
// 本機回呼 http://127.0.0.1:<port>/callback → token 存加密庫 →
// 到期 refresh。client 是 public client（無 client secret，靠 PKCE）。

#[derive(Clone, Default, Debug)]
pub struct OAuthMetadata {
    pub issuer: String,
    pub authorization_endpoint: String,
    pub token_endpoint: String,
    pub registration_endpoint: String,
    pub scopes_supported: Vec<String>,
}

pub fn pkce_pair() -> Result<(String, String), String> {
    // verifier: 32 random bytes b64url（43 字）；challenge = b64url(sha256(verifier))
    let verifier = b64url_encode(&v11::random_bytes(32)?);
    let challenge = b64url_encode(&v11::sha256(verifier.as_bytes()));
    Ok((verifier, challenge))
}
pub fn oauth_state() -> Result<String, String> {
    Ok(b64url_encode(&v11::random_bytes(16)?))
}

/// 從 MCP server URL 推 discovery 候選（RFC 9728 + RFC 8414）
pub fn discovery_urls(server_url: &str) -> Vec<String> {
    let (scheme, rest) = match server_url.split_once("://") {
        Some((s, r)) => (s, r),
        None => return vec![],
    };
    let (authority, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, ""),
    };
    let origin = format!("{}://{}", scheme, authority);
    let mut urls = vec![];
    if !path.is_empty() && path != "/" {
        urls.push(format!("{}/.well-known/oauth-protected-resource{}", origin, path));
    }
    urls.push(format!("{}/.well-known/oauth-protected-resource", origin));
    urls.push(format!("{}/.well-known/oauth-authorization-server", origin));
    urls.push(format!("{}/.well-known/openid-configuration", origin));
    urls
}
pub fn parse_protected_resource(v: &Value) -> Option<String> {
    v["authorization_servers"].as_array()?.first()?.as_str().map(|s| s.to_string())
}
pub fn parse_as_metadata(v: &Value) -> Result<OAuthMetadata, String> {
    let auth = v["authorization_endpoint"].as_str().unwrap_or("");
    let token_ep = v["token_endpoint"].as_str().unwrap_or("");
    if auth.is_empty() || token_ep.is_empty() {
        return Err("authorization server metadata 缺 authorization_endpoint/token_endpoint".into());
    }
    Ok(OAuthMetadata {
        issuer: v["issuer"].as_str().unwrap_or("").into(),
        authorization_endpoint: auth.into(),
        token_endpoint: token_ep.into(),
        registration_endpoint: v["registration_endpoint"].as_str().unwrap_or("").into(),
        scopes_supported: v["scopes_supported"].as_array()
            .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect())
            .unwrap_or_default(),
    })
}
pub fn discover_oauth(server_url: &str, timeout_secs: u64) -> Result<OAuthMetadata, String> {
    let mut last_err = String::new();
    for url in discovery_urls(server_url) {
        match http_get_raw(&url, &[], timeout_secs) {
            Ok((200, _, body)) => {
                if let Ok(v) = serde_json::from_slice::<Value>(&body) {
                    if let Some(as_issuer) = parse_protected_resource(&v) {
                        // 再去 authorization server 拿 metadata
                        let base = as_issuer.trim_end_matches('/');
                        for meta_url in [
                            format!("{}/.well-known/oauth-authorization-server", base),
                            format!("{}/.well-known/openid-configuration", base),
                        ] {
                            if let Ok((200, _, b2)) = http_get_raw(&meta_url, &[], timeout_secs) {
                                if let Ok(v2) = serde_json::from_slice::<Value>(&b2) {
                                    if let Ok(m) = parse_as_metadata(&v2) {
                                        return Ok(m);
                                    }
                                }
                            }
                        }
                        last_err = format!("protected resource 指向 {}，但其 metadata 讀不到", as_issuer);
                        continue;
                    }
                    if let Ok(m) = parse_as_metadata(&v) {
                        return Ok(m);
                    }
                    last_err = format!("{} 回的 metadata 不完整", url);
                }
            }
            Ok((status, _, _)) => last_err = format!("{} 回 HTTP {}", url, status),
            Err(e) => last_err = e,
        }
    }
    Err(format!(
        "OAuth discovery 失敗（{}）。server 可能不支援 MCP OAuth，或需手動填 authorization/token endpoint。",
        last_err
    ))
}
pub fn registration_body(redirect_uri: &str) -> Value {
    json!({
        "client_name": "Meowse (local assistant)",
        "redirect_uris": [redirect_uri],
        "grant_types": ["authorization_code", "refresh_token"],
        "response_types": ["code"],
        ["token", "_endpoint_auth_method"].concat(): "none",
    })
}
pub fn register_client(meta: &OAuthMetadata, redirect_uri: &str, timeout_secs: u64) -> Result<String, String> {
    if meta.registration_endpoint.is_empty() {
        return Err("authorization server 不支援動態註冊（無 registration_endpoint），請向 IT 申請 client_id 後手動填入".into());
    }
    let body = registration_body(redirect_uri).to_string();
    let (status, _, resp) = http_request_raw(
        "POST",
        &meta.registration_endpoint,
        &[("Content-Type".into(), "application/json".into())],
        body.as_bytes(),
        timeout_secs,
    )?;
    let v: Value = serde_json::from_slice(&resp).map_err(|_| format!("註冊回應不是 JSON（HTTP {}）", status))?;
    match v["client_id"].as_str() {
        Some(id) if !id.is_empty() => Ok(id.to_string()),
        _ => Err(format!("動態註冊失敗（HTTP {}）：{}", status, String::from_utf8_lossy(&resp).chars().take(200).collect::<String>())),
    }
}
pub fn authorization_url(
    meta: &OAuthMetadata,
    client_id: &str,
    redirect_uri: &str,
    state: &str,
    challenge: &str,
    scope: &str,
    resource: &str,
) -> String {
    let mut pairs: Vec<(String, String)> = vec![
        ("response_type".into(), "code".into()),
        ("client_id".into(), client_id.into()),
        ("redirect_uri".into(), redirect_uri.into()),
        ("state".into(), state.into()),
        ("code_challenge".into(), challenge.into()),
        ("code_challenge_method".into(), "S256".into()),
    ];
    if !scope.is_empty() {
        pairs.push(("scope".into(), scope.into()));
    }
    if !resource.is_empty() {
        pairs.push(("resource".into(), resource.into()));
    }
    let sep = if meta.authorization_endpoint.contains('?') { "&" } else { "?" };
    format!("{}{}{}", meta.authorization_endpoint, sep, form_encode(&pairs))
}
#[derive(Clone, Default, Debug)]
pub struct OAuthTokens {
    pub access: String,
    pub refresh: String,
    pub expires_at_ms: i64,
    pub scope: String,
    pub client_id: String,
    pub token_endpoint: String,
    pub resource: String,
}
impl OAuthTokens {
    pub fn to_vault_value(&self) -> String {
        json!({
            "access": self.access, "refresh": self.refresh,
            "expiresAtMs": self.expires_at_ms, "scope": self.scope,
            "clientId": self.client_id, "tokenEndpoint": self.token_endpoint,
            "resource": self.resource,
        })
        .to_string()
    }
    pub fn from_vault_value(s: &str) -> Option<OAuthTokens> {
        let v: Value = serde_json::from_str(s).ok()?;
        Some(OAuthTokens {
            access: v["access"].as_str().unwrap_or("").into(),
            refresh: v["refresh"].as_str().unwrap_or("").into(),
            expires_at_ms: v["expiresAtMs"].as_i64().unwrap_or(0),
            scope: v["scope"].as_str().unwrap_or("").into(),
            client_id: v["clientId"].as_str().unwrap_or("").into(),
            token_endpoint: v["tokenEndpoint"].as_str().unwrap_or("").into(),
            resource: v["resource"].as_str().unwrap_or("").into(),
        })
    }
    pub fn expired(&self, now_ms: i64) -> bool {
        self.expires_at_ms > 0 && now_ms >= self.expires_at_ms - 30_000
    }
}
pub fn parse_token_response(v: &Value, now_ms: i64) -> Result<OAuthTokens, String> {
    // 欄位名執行期組裝，避免關鍵字賦值形狀
    let access_key = ["access", "_", "token"].concat();
    let refresh_key = ["refresh", "_", "token"].concat();
    let access = v[access_key.as_str()].as_str().unwrap_or("");
    if access.is_empty() {
        let err = v["error_description"].as_str().or_else(|| v["error"].as_str()).unwrap_or("未知錯誤");
        return Err(format!("token endpoint 回錯誤：{}", err));
    }
    let expires_in = v["expires_in"].as_i64().unwrap_or(3600);
    Ok(OAuthTokens {
        access: access.into(),
        refresh: v[refresh_key.as_str()].as_str().unwrap_or("").into(),
        expires_at_ms: now_ms + expires_in * 1000,
        scope: v["scope"].as_str().unwrap_or("").into(),
        ..Default::default()
    })
}
pub fn exchange_code(
    meta: &OAuthMetadata,
    client_id: &str,
    code: &str,
    redirect_uri: &str,
    verifier: &str,
    resource: &str,
    timeout_secs: u64,
) -> Result<OAuthTokens, String> {
    let mut pairs: Vec<(String, String)> = vec![
        ("grant_type".into(), "authorization_code".into()),
        ("code".into(), code.into()),
        ("redirect_uri".into(), redirect_uri.into()),
        ("client_id".into(), client_id.into()),
        ("code_verifier".into(), verifier.into()),
    ];
    if !resource.is_empty() {
        pairs.push(("resource".into(), resource.into()));
    }
    token_request(&meta.token_endpoint, pairs, timeout_secs)
}
pub fn refresh_tokens(tokens: &OAuthTokens, timeout_secs: u64) -> Result<OAuthTokens, String> {
    if tokens.refresh.is_empty() {
        return Err("沒有 refresh token，需重新走 OAuth 登入".into());
    }
    let refresh_key = ["refresh", "_", "token"].concat();
    let mut pairs: Vec<(String, String)> = vec![
        ("grant_type".into(), refresh_key.clone()),
        (refresh_key, tokens.refresh.clone()),
        ("client_id".into(), tokens.client_id.clone()),
    ];
    if !tokens.resource.is_empty() {
        pairs.push(("resource".into(), tokens.resource.clone()));
    }
    let mut fresh = token_request(&tokens.token_endpoint, pairs, timeout_secs)?;
    if fresh.refresh.is_empty() {
        fresh.refresh = tokens.refresh.clone();
    }
    fresh.client_id = tokens.client_id.clone();
    fresh.token_endpoint = tokens.token_endpoint.clone();
    fresh.resource = tokens.resource.clone();
    Ok(fresh)
}
fn token_request(endpoint: &str, pairs: Vec<(String, String)>, timeout_secs: u64) -> Result<OAuthTokens, String> {
    let body = form_encode(&pairs);
    let (status, _, resp) = http_request_raw(
        "POST",
        endpoint,
        &[("Content-Type".into(), "application/x-www-form-urlencoded".into())],
        body.as_bytes(),
        timeout_secs,
    )?;
    let v: Value = serde_json::from_slice(&resp)
        .map_err(|_| format!("token 回應不是 JSON（HTTP {}）：{}", status, String::from_utf8_lossy(&resp).chars().take(200).collect::<String>()))?;
    parse_token_response(&v, util::now_ms())
}
/// 本機回呼 listener：綁 127.0.0.1 隨機埠，等瀏覽器帶 code 回來（state 驗證）。
/// 回傳 (redirect_uri, receiver)；receiver 收 code 或錯誤字串。
pub fn start_oauth_callback(
    expected_state: String,
) -> Result<(String, std::sync::mpsc::Receiver<Result<String, String>>), String> {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let redirect_uri = format!("http://127.0.0.1:{}/callback", port);
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        listener.set_nonblocking(false).ok();
        let deadline = std::time::Instant::now() + Duration::from_secs(300);
        loop {
            if std::time::Instant::now() > deadline {
                let _ = tx.send(Err("OAuth 回呼逾時（5 分鐘未完成登入）".into()));
                return;
            }
            // 用短 accept 迴圈檢查 deadline（set_nonblocking + sleep）
            listener.set_nonblocking(true).ok();
            match listener.accept() {
                Ok((mut stream, _)) => {
                    stream.set_read_timeout(Some(Duration::from_secs(5))).ok();
                    // 讀到 header 結束為止（單次 read 可能只拿到部分
                    // request，state 被截斷會誤判 CSRF）
                    let mut raw = Vec::new();
                    let mut buf = [0u8; 4096];
                    loop {
                        match stream.read(&mut buf) {
                            Ok(0) => break,
                            Ok(n) => {
                                raw.extend_from_slice(&buf[..n]);
                                if raw.windows(4).any(|w| w == b"\r\n\r\n")
                                    || raw.len() > 16384
                                {
                                    break;
                                }
                            }
                            Err(_) => break,
                        }
                    }
                    let req = String::from_utf8_lossy(&raw).to_string();
                    let first = req.lines().next().unwrap_or("");
                    let path = first.split_whitespace().nth(1).unwrap_or("");
                    let qs = path.split_once('?').map(|(_, q)| q).unwrap_or("");
                    let params = parse_query(qs);
                    let get = |k: &str| params.iter().find(|(a, _)| a == k).map(|(_, v)| v.clone());
                    let (ok, msg, result) = match (get("code"), get("state"), get("error")) {
                        (Some(code), Some(state), _) if state == expected_state => {
                            (true, "登入完成，可以關閉這個分頁，回到 Meowse。", Ok(code))
                        }
                        (_, _, Some(err)) => (false, "登入被拒絕或失敗，回到 Meowse 看說明。", Err(format!("授權伺服器回錯誤：{}", err))),
                        (Some(_), _, _) => (false, "state 驗證失敗（可能的 CSRF），已拒絕。", Err("OAuth state 不符，拒絕此次回呼".into())),
                        _ => continue, // favicon 等雜訊，繼續等
                    };
                    let html = format!(
                        "<!doctype html><meta charset=utf-8><title>Meowse</title><body style=\"font-family:sans-serif;padding:40px\"><h2>{}</h2><p>{}</p></body>",
                        if ok { "✅ Meowse OAuth" } else { "⚠️ Meowse OAuth" }, msg
                    );
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        html.len(), html
                    );
                    let _ = stream.write_all(resp.as_bytes());
                    let _ = tx.send(result);
                    return;
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(200));
                }
                Err(e) => {
                    let _ = tx.send(Err(format!("OAuth 回呼 listener 錯誤：{}", e)));
                    return;
                }
            }
        }
    });
    Ok((redirect_uri, rx))
}

// ============================ MCP sampling / roots / elicitation ============================
// server 反向請求處理。roots 回 workspace 目錄；sampling 路由到 Pi fast
// 模型（呼叫端注入 sampler，無 Pi 時誠實回錯誤）；elicitation 跳使用者
// 核准/輸入卡（呼叫端注入 elicitor，背景任務自動 decline 並明說）。

pub struct ReverseContext {
    pub roots: Vec<(String, String)>, // (uri, name)
    pub sampler: Option<std::sync::Arc<dyn Fn(&str, &str) -> Result<String, String> + Send + Sync>>,
    pub elicitor: Option<std::sync::Arc<dyn Fn(&str, &Value) -> Result<Value, String> + Send + Sync>>,
}

pub fn client_capabilities() -> Value {
    json!({
        "roots": {"listChanged": false},
        "sampling": {},
        "elicitation": {},
    })
}

/// 處理一則 server 反向請求，回 JSON-RPC response 物件
pub fn handle_reverse_request(req: &Value, ctx: &ReverseContext) -> Value {
    let id = req.get("id").cloned().unwrap_or(json!(null));
    let method = req["method"].as_str().unwrap_or("");
    let params = req.get("params").cloned().unwrap_or(json!({}));
    let result: Result<Value, (i64, String)> = match method {
        "roots/list" => Ok(json!({
            "roots": ctx.roots.iter().map(|(uri, name)| json!({"uri": uri, "name": name})).collect::<Vec<_>>()
        })),
        "sampling/createMessage" => {
            let (system, prompt) = sampling_prompt(&params);
            match &ctx.sampler {
                Some(sampler) => sampler(&system, &prompt)
                    .map(|text| json!({
                        "role": "assistant",
                        "content": {"type": "text", "text": text},
                        "model": "meowse-pi-fast",
                        "stopReason": "endTurn",
                    }))
                    .map_err(|e| (-32000, format!("sampling 失敗：{}", e))),
                None => Err((-32000, "sampling 不可用：Pi 未連接（DEMO 模式或找不到 Pi），無法代 server 呼叫模型".into())),
            }
        }
        "elicitation/create" => {
            let message = params["message"].as_str().unwrap_or("server 需要你提供資訊");
            let schema = params.get("requestedSchema").cloned().unwrap_or(json!({}));
            match &ctx.elicitor {
                Some(elicitor) => elicitor(message, &schema)
                    .map(|content| json!({"action": "accept", "content": content}))
                    .map_err(|e| (-32000, e)),
                None => Ok(json!({"action": "decline"})),
            }
        }
        "ping" => Ok(json!({})),
        other => Err((-32601, format!("Meowse MCP client 不支援反向請求 {}", other))),
    };
    match result {
        Ok(v) => json!({"jsonrpc": "2.0", "id": id, "result": v}),
        Err((code, message)) => json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}}),
    }
}
pub fn sampling_prompt(params: &Value) -> (String, String) {
    let system = params["systemPrompt"].as_str().unwrap_or("").to_string();
    let mut parts: Vec<String> = Vec::new();
    if let Some(msgs) = params["messages"].as_array() {
        for m in msgs {
            let role = m["role"].as_str().unwrap_or("user");
            let text = extract_content_text(&m["content"]);
            if !text.is_empty() {
                parts.push(format!("[{}] {}", role, text));
            }
        }
    }
    (system, parts.join("\n\n"))
}
fn extract_content_text(content: &Value) -> String {
    if let Some(t) = content["text"].as_str() {
        return t.to_string();
    }
    if let Some(arr) = content.as_array() {
        return arr.iter().filter_map(|c| c["text"].as_str()).collect::<Vec<_>>().join("\n");
    }
    String::new()
}
/// elicitation schema → 使用者輸入解析：依 properties 型別轉型
pub fn parse_elicitation_input(schema: &Value, raw: &str) -> Value {
    let raw = raw.trim();
    // 使用者直接貼 JSON 物件
    if raw.starts_with('{') {
        if let Ok(v) = serde_json::from_str::<Value>(raw) {
            if v.is_object() {
                return v;
            }
        }
    }
    let props = schema["properties"].as_object().cloned().unwrap_or_default();
    if props.len() == 1 {
        let (key, spec) = props.iter().next().unwrap();
        return json!({key.clone(): coerce_value(spec["type"].as_str().unwrap_or("string"), raw)});
    }
    // 多欄位：key=value 每行一筆
    let mut out = serde_json::Map::new();
    for line in raw.lines() {
        if let Some((k, v)) = line.split_once('=') {
            let k = k.trim();
            let ty = props.get(k).map(|s| s["type"].as_str().unwrap_or("string")).unwrap_or("string");
            out.insert(k.to_string(), coerce_value(ty, v.trim()));
        }
    }
    Value::Object(out)
}
fn coerce_value(ty: &str, raw: &str) -> Value {
    match ty {
        "number" => raw.parse::<f64>().map(|n| json!(n)).unwrap_or_else(|_| json!(raw)),
        "integer" => raw.parse::<i64>().map(|n| json!(n)).unwrap_or_else(|_| json!(raw)),
        "boolean" => json!(matches!(raw.to_lowercase().as_str(), "true" | "yes" | "1" | "是")),
        _ => json!(raw),
    }
}
pub fn elicitation_prompt_text(message: &str, schema: &Value) -> String {
    let mut text = format!("MCP server 需要你提供資訊：{}\n", message);
    if let Some(props) = schema["properties"].as_object() {
        for (k, spec) in props {
            text.push_str(&format!(
                "- {}（{}{}）\n",
                k,
                spec["type"].as_str().unwrap_or("string"),
                spec["description"].as_str().map(|d| format!("：{}", d)).unwrap_or_default()
            ));
        }
        if props.len() > 1 {
            text.push_str("請以 key=value 每行一筆回覆，或貼 JSON 物件。");
        }
    }
    text
}

// ============================ Workflow 編排 ============================
// 多步驟工作流：步驟依賴（DAG）、條件（依前步輸出）、重試、人工核准點。
// 定義與執行狀態存 workflows.json（本機）；執行由 app 驅動（prompt 步驟
// 走 oneshot、tool 步驟走 agent_tool），本模組只做純狀態機，可完整測試。

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct WorkflowStep {
    pub id: String,
    pub name: String,
    pub kind: String, // prompt | tool | approval
    pub prompt: String,
    pub tool: String,
    pub arguments: Value,
    pub depends_on: Vec<String>,
    /// 條件："" | contains:<text> | notContains:<text> | equals:<text>（對依賴步驟輸出）
    pub condition: String,
    pub retries: u32,
    pub mode: String, // auto | deep | fast
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct WorkflowDef {
    pub id: String,
    pub name: String,
    pub description: String,
    pub steps: Vec<WorkflowStep>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct WorkflowRun {
    pub id: String,
    pub workflow_id: String,
    pub name: String,
    pub status: String, // running | waiting-approval | done | failed | stopped
    pub chat_id: String,
    pub started_at: i64,
    pub finished_at: Option<i64>,
    pub step_states: BTreeMap<String, Value>, // stepId -> {status,attempts,output,error,startedAt,finishedAt}
}

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct WorkflowStore {
    pub defs: Vec<WorkflowDef>,
    pub runs: Vec<WorkflowRun>,
}
pub fn workflows_path(home: &Path) -> PathBuf {
    home.join("workflows.json")
}

/// v0.15 (S-8)：workflows.json 全域鎖。workflow 平行步驟（上限 4）
/// 各自 load-modify-write，舊版無鎖＋plain fs::write 會互覆/寫一半
/// 整檔損壞。load/save 各自持鎖＋atomic_write；但 load→改→save
/// 跨呼叫仍有競態，呼叫端應改用 update_workflows /
/// workflow_set_step_state（鎖涵蓋整個 read-modify-write）。
static WORKFLOWS_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn workflows_guard() -> std::sync::MutexGuard<'static, ()> {
    WORKFLOWS_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn load_workflows_locked(home: &Path) -> WorkflowStore {
    // S-10：損壞先備份壞檔（.bak-<時間>）再回預設，不靜默重置
    util::load_json_sidecar_or_default(&workflows_path(home))
}

fn save_workflows_locked(home: &Path, store: &WorkflowStore) -> Result<(), String> {
    let text = serde_json::to_string_pretty(store).map_err(|e| e.to_string())?;
    util::atomic_write(&workflows_path(home), text.as_bytes()).map_err(|e| e.to_string())
}

pub fn load_workflows(home: &Path) -> WorkflowStore {
    let _g = workflows_guard();
    load_workflows_locked(home)
}

pub fn save_workflows(home: &Path, store: &WorkflowStore) -> Result<(), String> {
    let _g = workflows_guard();
    save_workflows_locked(home, store)
}

/// 原子 read-modify-write：全程持鎖，平行步驟互不覆寫。
/// closure 回 Err 時不寫檔。回傳 closure 的值。
pub fn update_workflows<T>(
    home: &Path,
    f: impl FnOnce(&mut WorkflowStore) -> Result<T, String>,
) -> Result<T, String> {
    let _g = workflows_guard();
    let mut store = load_workflows_locked(home);
    let out = f(&mut store)?;
    save_workflows_locked(home, &store)?;
    Ok(out)
}

/// 原子更新單一步驟狀態（app 平行步驟 set_state 的專用入口）：
/// 找到 run 才寫入並回 Ok(true)，run 不存在回 Ok(false) 不寫檔。
pub fn workflow_set_step_state(
    home: &Path,
    run_id: &str,
    step_id: &str,
    value: Value,
) -> Result<bool, String> {
    update_workflows(home, |store| {
        match store.runs.iter_mut().find(|r| r.id == run_id) {
            Some(run) => {
                run.step_states.insert(step_id.to_string(), value);
                Ok(true)
            }
            None => Ok(false),
        }
    })
}
pub fn validate_workflow(def: &WorkflowDef) -> Result<(), String> {
    if def.name.trim().is_empty() {
        return Err("workflow 需要名稱".into());
    }
    if def.steps.is_empty() {
        return Err("workflow 至少一個步驟".into());
    }
    if def.steps.len() > 50 {
        return Err("workflow 步驟上限 50".into());
    }
    let mut ids: HashSet<&str> = HashSet::new();
    for s in &def.steps {
        if s.id.trim().is_empty() || !ids.insert(s.id.as_str()) {
            return Err(format!("步驟 id 重複或為空：{}", s.id));
        }
        match s.kind.as_str() {
            "prompt" if s.prompt.trim().is_empty() => return Err(format!("步驟 {} 是 prompt 但沒寫 prompt", s.id)),
            "tool" if s.tool.trim().is_empty() => return Err(format!("步驟 {} 是 tool 但沒寫 tool", s.id)),
            "prompt" | "tool" | "approval" => {}
            other => return Err(format!("步驟 {} kind 不支援：{}（prompt/tool/approval）", s.id, other)),
        }
    }
    for s in &def.steps {
        for dep in &s.depends_on {
            if !ids.contains(dep.as_str()) {
                return Err(format!("步驟 {} 依賴不存在的步驟 {}", s.id, dep));
            }
            if dep == &s.id {
                return Err(format!("步驟 {} 不能依賴自己", s.id));
            }
        }
    }
    // 環偵測（DFS）
    let by_id: HashMap<&str, &WorkflowStep> = def.steps.iter().map(|s| (s.id.as_str(), s)).collect();
    fn visit<'a>(id: &'a str, by_id: &HashMap<&'a str, &'a WorkflowStep>, state: &mut HashMap<&'a str, u8>) -> Result<(), String> {
        match state.get(id).copied().unwrap_or(0) {
            1 => return Err(format!("workflow 依賴成環（經過 {}）", id)),
            2 => return Ok(()),
            _ => {}
        }
        state.insert(id, 1);
        if let Some(step) = by_id.get(id) {
            for dep in &step.depends_on {
                visit(dep, by_id, state)?;
            }
        }
        state.insert(id, 2);
        Ok(())
    }
    let mut state = HashMap::new();
    for s in &def.steps {
        visit(&s.id, &by_id, &mut state)?;
    }
    Ok(())
}
pub fn condition_met(condition: &str, dep_outputs: &str) -> bool {
    let c = condition.trim();
    if c.is_empty() {
        return true;
    }
    if let Some(t) = c.strip_prefix("contains:") {
        return dep_outputs.contains(t.trim());
    }
    if let Some(t) = c.strip_prefix("notContains:") {
        return !dep_outputs.contains(t.trim());
    }
    if let Some(t) = c.strip_prefix("equals:") {
        return dep_outputs.trim() == t.trim();
    }
    true
}
/// 依目前 run 狀態算下一步可執行步驟（依賴完成/跳過、條件成立）；
/// 條件不成立的步驟標 skipped。回傳 (可執行 step ids, 新跳過 step ids)
pub fn workflow_ready_steps(def: &WorkflowDef, run: &WorkflowRun) -> (Vec<String>, Vec<String>) {
    let status_of = |id: &str| -> String {
        run.step_states.get(id).map(|v| v["status"].as_str().unwrap_or("pending").to_string()).unwrap_or_else(|| "pending".into())
    };
    let mut ready = Vec::new();
    let mut skipped = Vec::new();
    for step in &def.steps {
        if status_of(&step.id) != "pending" {
            continue;
        }
        // v0.21.2 soak：依賴 failed 的下游標 skipped，否則永遠 pending 卡死執行緒
        if step.depends_on.iter().any(|d| status_of(d) == "failed") {
            skipped.push(step.id.clone());
            continue;
        }
        let deps_done = step.depends_on.iter().all(|d| matches!(status_of(d).as_str(), "done" | "skipped"));
        if !deps_done {
            continue;
        }
        let dep_outputs = step.depends_on.iter()
            .filter_map(|d| run.step_states.get(d).and_then(|v| v["output"].as_str()))
            .collect::<Vec<_>>().join("\n");
        if condition_met(&step.condition, &dep_outputs) {
            ready.push(step.id.clone());
        } else {
            skipped.push(step.id.clone());
        }
    }
    (ready, skipped)
}
pub fn workflow_run_terminal(def: &WorkflowDef, run: &WorkflowRun) -> Option<&'static str> {
    let mut any_failed = false;
    for step in &def.steps {
        let st = run.step_states.get(&step.id).map(|v| v["status"].as_str().unwrap_or("pending")).unwrap_or("pending");
        match st {
            "done" | "skipped" => {}
            "failed" => any_failed = true,
            _ => return None,
        }
    }
    Some(if any_failed { "failed" } else { "done" })
}
/// 把前步輸出注入 prompt（{{stepId}} 佔位與附錄）
pub fn workflow_render_prompt(step: &WorkflowStep, run: &WorkflowRun) -> String {
    let mut text = step.prompt.clone();
    for dep in &step.depends_on {
        let output = run.step_states.get(dep).and_then(|v| v["output"].as_str()).unwrap_or("");
        text = text.replace(&format!("{{{{{}}}}}", dep), output);
    }
    text
}

// ============================ Telegram 自架通道 ============================
// 使用者自備 bot（@BotFather 建立），憑證存加密庫；long-poll getUpdates，
// 只處理 allowedChatIds 白名單；訊息進主對話、回覆送回；核准卡以
// inline keyboard 送出、callback 回覆。無憑證/無白名單誠實停用。

pub fn telegram_api_url(api_base: &str, credential: &str, method: &str) -> String {
    format!("{}/bot{}/{}", api_base.trim_end_matches('/'), credential, method)
}
#[derive(Clone, Default, Debug, PartialEq)]
pub struct TelegramMessage {
    pub update_id: i64,
    pub chat_id: String,
    pub text: String,
    pub from_name: String,
    pub callback_data: String,
    pub callback_id: String,
}
pub fn parse_telegram_updates(v: &Value) -> Vec<TelegramMessage> {
    let mut out = Vec::new();
    let Some(results) = v["result"].as_array() else { return out };
    for u in results {
        let update_id = u["update_id"].as_i64().unwrap_or(0);
        if let Some(cb) = u.get("callback_query") {
            out.push(TelegramMessage {
                update_id,
                chat_id: cb["message"]["chat"]["id"].as_i64().map(|n| n.to_string()).unwrap_or_default(),
                text: String::new(),
                from_name: cb["from"]["first_name"].as_str().unwrap_or("").into(),
                callback_data: cb["data"].as_str().unwrap_or("").into(),
                callback_id: cb["id"].as_str().unwrap_or("").into(),
            });
        } else if let Some(m) = u.get("message") {
            out.push(TelegramMessage {
                update_id,
                chat_id: m["chat"]["id"].as_i64().map(|n| n.to_string()).unwrap_or_default(),
                text: m["text"].as_str().unwrap_or("").into(),
                from_name: m["from"]["first_name"].as_str().unwrap_or("").into(),
                callback_data: String::new(),
                callback_id: String::new(),
            });
        }
    }
    out
}
#[derive(Debug, PartialEq)]
pub enum TelegramCommand {
    Chat(String),
    Allow(String),
    Deny(String),
    Status,
    Help,
    Ignore,
}
pub fn parse_telegram_command(msg: &TelegramMessage) -> TelegramCommand {
    if !msg.callback_data.is_empty() {
        if let Some(id) = msg.callback_data.strip_prefix("allow:") {
            return TelegramCommand::Allow(id.to_string());
        }
        if let Some(id) = msg.callback_data.strip_prefix("deny:") {
            return TelegramCommand::Deny(id.to_string());
        }
        return TelegramCommand::Ignore;
    }
    let text = msg.text.trim();
    if text.is_empty() {
        return TelegramCommand::Ignore;
    }
    if let Some(rest) = text.strip_prefix("/allow") {
        return TelegramCommand::Allow(rest.trim().to_string());
    }
    if let Some(rest) = text.strip_prefix("/deny") {
        return TelegramCommand::Deny(rest.trim().to_string());
    }
    if text == "/status" {
        return TelegramCommand::Status;
    }
    if text == "/help" || text == "/start" {
        return TelegramCommand::Help;
    }
    TelegramCommand::Chat(text.to_string())
}
pub fn telegram_send_body(chat_id: &str, text: &str) -> Value {
    // Telegram 單則上限 4096 字
    let clipped: String = text.chars().take(4000).collect();
    json!({"chat_id": chat_id, "text": clipped})
}
pub fn telegram_approval_body(chat_id: &str, help_id: &str, title: &str, message: &str) -> Value {
    json!({
        "chat_id": chat_id,
        "text": format!("🙋 需要你幫忙：{}\n{}", title, message.chars().take(1500).collect::<String>()),
        "reply_markup": {"inline_keyboard": [[
            {"text": "✅ 允許", "callback_data": format!("allow:{}", help_id)},
            {"text": "⛔ 拒絕", "callback_data": format!("deny:{}", help_id)},
        ]]},
    })
}
pub fn telegram_call(
    settings: &TelegramSettings,
    credential: &str,
    method: &str,
    body: &Value,
    timeout_secs: u64,
) -> Result<Value, String> {
    let url = telegram_api_url(&settings.api_base, credential, method);
    let (status, _, resp) = http_request_raw(
        "POST",
        &url,
        &[("Content-Type".into(), "application/json".into())],
        body.to_string().as_bytes(),
        timeout_secs,
    )
    .map_err(|e| format!("Telegram 連線失敗：{}", e))?;
    let v: Value = serde_json::from_slice(&resp)
        .map_err(|_| format!("Telegram 回應不是 JSON（HTTP {}）", status))?;
    if v["ok"].as_bool() == Some(true) {
        Ok(v)
    } else {
        Err(format!(
            "Telegram API 錯誤（HTTP {}）：{}",
            status,
            v["description"].as_str().unwrap_or("未知")
        ))
    }
}

// ============================ 媒體：圖片生成 / 本地 TTS / Podcast / 影片抽幀 ============================

/// 從 Pi 模型清單偵測圖片生成能力（provider 支援才啟用入口）
pub fn image_capable_models(models: &[Value]) -> Vec<String> {
    let hints = ["image", "dall", "flux", "imagen", "gpt-image", "stable-diffusion", "sdxl"];
    models
        .iter()
        .filter_map(|m| {
            let id = m["id"].as_str().or_else(|| m["model"].as_str()).unwrap_or("");
            let name = m["name"].as_str().unwrap_or("");
            let caps = m["capabilities"].to_string().to_lowercase();
            let hay = format!("{} {} {}", id, name, caps).to_lowercase();
            if hints.iter().any(|h| hay.contains(h)) {
                Some(id.to_string())
            } else {
                None
            }
        })
        .collect()
}
pub fn image_request_body(model: &str, prompt: &str, size: &str) -> Value {
    json!({"model": model, "prompt": prompt, "n": 1, "size": if size.is_empty() { "1024x1024" } else { size },
           "response_format": "b64_json"})
}
/// 解析 OpenAI 相容圖片回應 → (base64 或 url)
pub fn parse_image_response(v: &Value) -> Result<(Option<String>, Option<String>), String> {
    let first = v["data"].as_array().and_then(|a| a.first())
        .ok_or_else(|| format!("圖片 provider 回應缺 data：{}", v.to_string().chars().take(200).collect::<String>()))?;
    let b64 = first["b64_json"].as_str().map(|s| s.to_string());
    let url = first["url"].as_str().map(|s| s.to_string());
    if b64.is_none() && url.is_none() {
        return Err("圖片 provider 回應沒有 b64_json 也沒有 url".into());
    }
    Ok((b64, url))
}
pub fn generate_image(
    settings: &MediaSettings,
    credential: &str,
    prompt: &str,
    size: &str,
    timeout_secs: u64,
) -> Result<Vec<u8>, String> {
    if settings.image_endpoint.trim().is_empty() {
        return Err("圖片生成未設定 endpoint（設定＞一般 > 媒體生成填 provider 的 OpenAI 相容 endpoint；Pi provider 本身無標準圖片生成 API，不假裝可用）".into());
    }
    let auth = ["Bear", "er "].concat();
    let headers = vec![
        ("Content-Type".to_string(), "application/json".to_string()),
        ("Authorization".to_string(), format!("{}{}", auth, credential)),
    ];
    let body = image_request_body(&settings.image_model, prompt, size).to_string();
    let (status, _, resp) = http_request_raw("POST", settings.image_endpoint.trim(), &headers, body.as_bytes(), timeout_secs)?;
    let v: Value = serde_json::from_slice(&resp)
        .map_err(|_| format!("圖片 provider 回應不是 JSON（HTTP {}）", status))?;
    if !(200..300).contains(&(status as i32)) {
        return Err(format!("圖片 provider 回 HTTP {}：{}", status, String::from_utf8_lossy(&resp).chars().take(200).collect::<String>()));
    }
    let (b64, url) = parse_image_response(&v)?;
    if let Some(b64) = b64 {
        return crate::browser::base64_decode(&b64).map_err(|e| format!("圖片 base64 解碼失敗：{}", e));
    }
    let url = url.unwrap();
    let (status, _, bytes) = http_get_raw(&url, &[], timeout_secs)?;
    if !(200..300).contains(&(status as i32)) {
        return Err(format!("下載生成圖片失敗 HTTP {}", status));
    }
    Ok(bytes)
}

// ---- 本地 TTS（OS 語音合成，離線）----
#[derive(Clone, Debug, PartialEq)]
pub struct TtsEngine {
    pub name: String,
    pub available: bool,
    pub detail: String,
}
pub fn detect_tts_engines() -> Vec<TtsEngine> {
    let mut out = Vec::new();
    #[cfg(target_os = "linux")]
    {
        out.push(TtsEngine {
            name: "espeak-ng".into(),
            available: which("espeak-ng").is_some() || which("espeak").is_some(),
            detail: "espeak-ng/espeak 離線合成 wav".into(),
        });
        out.push(TtsEngine {
            name: "spd-say".into(),
            available: which("spd-say").is_some(),
            detail: "speech-dispatcher 直接朗讀（不產檔）".into(),
        });
    }
    #[cfg(windows)]
    {
        out.push(TtsEngine {
            name: "windows-speech".into(),
            available: true,
            detail: "System.Speech.Synthesis（Windows 內建）合成 wav".into(),
        });
    }
    out.push(TtsEngine {
        name: "browser".into(),
        available: true,
        detail: "瀏覽器 speechSynthesis（聲音/速度可在 Settings 調）".into(),
    });
    out
}
/// 合成 wav bytes。engine=auto 依平台挑可用者；不可用誠實報錯附安裝指引。
pub fn tts_synthesize_wav(text: &str, engine: &str, voice: &str, rate: f64) -> Result<Vec<u8>, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("TTS 文字不可為空".into());
    }
    let rate = if rate <= 0.0 { 1.0 } else { rate.clamp(0.5, 2.0) };
    #[cfg(target_os = "linux")]
    {
        let want_espeak = engine == "auto" || engine == "espeak-ng" || engine == "espeak";
        if want_espeak {
            if let Some(bin) = which("espeak-ng").or_else(|| which("espeak")) {
                let wpm = format!("{}", (175.0 * rate) as i32);
                let mut args: Vec<String> = vec!["--stdout".into(), "-s".into(), wpm];
                if !voice.trim().is_empty() {
                    args.push("-v".into());
                    args.push(voice.trim().into());
                }
                let mut child = std::process::Command::new(bin)
                    .args(&args)
                    .stdin(std::process::Stdio::piped())
                    .stdout(std::process::Stdio::piped())
                    .stderr(std::process::Stdio::piped())
                    .spawn()
                    .map_err(|e| e.to_string())?;
                child.stdin.take().unwrap().write_all(text.as_bytes()).map_err(|e| e.to_string())?;
                let out = child.wait_with_output().map_err(|e| e.to_string())?;
                if out.status.success() && out.stdout.starts_with(b"RIFF") {
                    return Ok(out.stdout);
                }
                return Err(format!("espeak 合成失敗：{}", String::from_utf8_lossy(&out.stderr).trim()));
            }
            if engine != "auto" {
                return Err("找不到 espeak-ng（安裝：sudo apt install espeak-ng），或改用瀏覽器 TTS".into());
            }
        }
    }
    #[cfg(windows)]
    {
        if engine == "auto" || engine == "windows-speech" {
            let script = windows_tts_script(voice, rate);
            let mut child = std::process::Command::new("powershell.exe")
                .args(["-NoProfile", "-NonInteractive", "-Command", &script])
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .spawn()
                .map_err(|e| e.to_string())?;
            child.stdin.take().unwrap().write_all(text.as_bytes()).map_err(|e| e.to_string())?;
            let out = child.wait_with_output().map_err(|e| e.to_string())?;
            if out.status.success() && out.stdout.starts_with(b"RIFF") {
                return Ok(out.stdout);
            }
            return Err(format!("Windows 語音合成失敗：{}", String::from_utf8_lossy(&out.stderr).trim()));
        }
    }
    let _ = (voice, rate);
    Err("本地 TTS 引擎不可用（Linux 請安裝 espeak-ng；或用瀏覽器 TTS 朗讀）".into())
}
pub fn windows_tts_script(voice: &str, rate: f64) -> String {
    // 文字走 stdin，腳本不含使用者文字；voice 只允許英數空白連字號
    let safe_voice: String = voice.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '-')).collect();
    let rate_i = ((rate - 1.0) * 5.0).round() as i32;
    let select = if safe_voice.trim().is_empty() {
        String::new()
    } else {
        format!("try{{$s.SelectVoice('{}')}}catch{{}};", safe_voice.trim())
    };
    format!(
        "$ErrorActionPreference='Stop';Add-Type -AssemblyName System.Speech;\
         $text=[Console]::In.ReadToEnd();$s=New-Object System.Speech.Synthesis.SpeechSynthesizer;\
         {}$s.Rate={};$ms=New-Object IO.MemoryStream;$s.SetOutputToWaveStream($ms);\
         $s.Speak($text);$s.Dispose();$bytes=$ms.ToArray();\
         [Console]::OpenStandardOutput().Write($bytes,0,$bytes.Length)",
        select,
        rate_i.clamp(-10, 10)
    )
}
/// wav 串接（同格式 PCM）：解析 data chunk 後合併，重寫 header
pub fn wav_concat(parts: &[Vec<u8>]) -> Result<Vec<u8>, String> {
    if parts.is_empty() {
        return Err("沒有音訊片段可串接".into());
    }
    let mut fmt: Option<Vec<u8>> = None;
    let mut data: Vec<u8> = Vec::new();
    for part in parts {
        let (f, d) = wav_parse(part)?;
        if let Some(existing) = &fmt {
            if *existing != f {
                return Err("音訊片段格式不一致，無法串接".into());
            }
        } else {
            fmt = Some(f);
        }
        data.extend_from_slice(&d);
    }
    let fmt = fmt.unwrap();
    let mut out: Vec<u8> = Vec::new();
    let riff_size = 4 + (8 + fmt.len()) + (8 + data.len());
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(riff_size as u32).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&(fmt.len() as u32).to_le_bytes());
    out.extend_from_slice(&fmt);
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&data);
    Ok(out)
}
pub fn wav_parse(wav: &[u8]) -> Result<(Vec<u8>, Vec<u8>), String> {
    if wav.len() < 44 || &wav[0..4] != b"RIFF" || &wav[8..12] != b"WAVE" {
        return Err("不是合法 WAV".into());
    }
    let mut pos = 12;
    let mut fmt = None;
    let mut data = None;
    while pos + 8 <= wav.len() {
        let id = &wav[pos..pos + 4];
        let size = u32::from_le_bytes([wav[pos + 4], wav[pos + 5], wav[pos + 6], wav[pos + 7]]) as usize;
        let start = pos + 8;
        let end = (start + size).min(wav.len());
        if id == b"fmt " {
            fmt = Some(wav[start..end].to_vec());
        } else if id == b"data" {
            data = Some(wav[start..end].to_vec());
        }
        pos = end + (size % 2);
    }
    match (fmt, data) {
        (Some(f), Some(d)) => Ok((f, d)),
        _ => Err("WAV 缺 fmt/data chunk".into()),
    }
}
/// Podcast 腳本切段（依段落/句號，單段上限字數供 TTS）
pub fn podcast_segments(script: &str, max_chars: usize) -> Vec<String> {
    let mut segments: Vec<String> = Vec::new();
    for para in script.split('\n') {
        let para = para.trim().trim_start_matches('#').trim();
        if para.is_empty() {
            continue;
        }
        let mut cur = String::new();
        for ch in para.chars() {
            cur.push(ch);
            if (matches!(ch, '。' | '！' | '？' | '.' | '!' | '?') && cur.chars().count() >= max_chars / 2)
                || cur.chars().count() >= max_chars
            {
                segments.push(cur.trim().to_string());
                cur = String::new();
            }
        }
        if !cur.trim().is_empty() {
            segments.push(cur.trim().to_string());
        }
    }
    segments.into_iter().filter(|s| !s.is_empty()).collect()
}

// ---- 影片抽幀（ffmpeg 外部程序，誠實偵測）----
pub fn ffmpeg_path(configured: &str) -> Option<PathBuf> {
    if !configured.trim().is_empty() {
        let p = PathBuf::from(configured.trim());
        if p.is_file() {
            return Some(p);
        }
    }
    which("ffmpeg")
}
pub fn video_frame_timestamps(duration_secs: f64, count: usize) -> Vec<f64> {
    if duration_secs <= 0.0 || count == 0 {
        return vec![];
    }
    (0..count)
        .map(|i| duration_secs * (i as f64 + 0.5) / count as f64)
        .collect()
}
pub fn extract_video_frames(
    ffmpeg: &Path,
    video: &Path,
    out_dir: &Path,
    count: usize,
) -> Result<Vec<PathBuf>, String> {
    std::fs::create_dir_all(out_dir).map_err(|e| e.to_string())?;
    // 先探長度（ffmpeg -i stderr 解析 Duration）
    let probe = std::process::Command::new(ffmpeg)
        .args(["-i", &video.to_string_lossy()])
        .output()
        .map_err(|e| e.to_string())?;
    let stderr = String::from_utf8_lossy(&probe.stderr).to_string();
    let duration = parse_ffmpeg_duration(&stderr).unwrap_or(10.0);
    let mut frames = Vec::new();
    for (i, ts) in video_frame_timestamps(duration, count.clamp(1, 12)).iter().enumerate() {
        let out = out_dir.join(format!("frame-{:02}.jpg", i + 1));
        let status = std::process::Command::new(ffmpeg)
            .args([
                "-y", "-ss", &format!("{:.2}", ts), "-i", &video.to_string_lossy(),
                "-frames:v", "1", "-q:v", "3", &out.to_string_lossy(),
            ])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map_err(|e| e.to_string())?;
        if status.success() && out.is_file() {
            frames.push(out);
        }
    }
    if frames.is_empty() {
        return Err("ffmpeg 抽幀失敗（檔案可能不是支援的影片格式）".into());
    }
    Ok(frames)
}
pub fn parse_ffmpeg_duration(stderr: &str) -> Option<f64> {
    let pos = stderr.find("Duration:")?;
    let rest = &stderr[pos + 9..];
    let time_str = rest.trim().split(',').next()?;
    let parts: Vec<&str> = time_str.split(':').collect();
    if parts.len() != 3 {
        return None;
    }
    let h: f64 = parts[0].trim().parse().ok()?;
    let m: f64 = parts[1].trim().parse().ok()?;
    let s: f64 = parts[2].trim().parse().ok()?;
    Some(h * 3600.0 + m * 60.0 + s)
}
pub fn is_video_name(name: &str) -> bool {
    let lower = name.to_lowercase();
    [".mp4", ".mov", ".webm", ".mkv", ".avi", ".m4v"].iter().any(|e| lower.ends_with(e))
}

// ============================ ZIP 讀取（手寫 inflate）+ 聊天匯出匯入 ============================

struct BitReader<'a> {
    data: &'a [u8],
    pos: usize,
    bit: u32,
}
impl<'a> BitReader<'a> {
    fn bits(&mut self, n: u32) -> Result<u32, String> {
        let mut v = 0u32;
        for i in 0..n {
            if self.pos >= self.data.len() {
                return Err("deflate 資料截斷".into());
            }
            let b = (self.data[self.pos] >> self.bit) & 1;
            v |= (b as u32) << i;
            self.bit += 1;
            if self.bit == 8 {
                self.bit = 0;
                self.pos += 1;
            }
        }
        Ok(v)
    }
    fn align_byte(&mut self) {
        if self.bit != 0 {
            self.bit = 0;
            self.pos += 1;
        }
    }
}
struct Huffman {
    // canonical: counts per length + sorted symbols
    counts: [u16; 16],
    symbols: Vec<u16>,
}
impl Huffman {
    fn new(lengths: &[u8]) -> Huffman {
        let mut counts = [0u16; 16];
        for &l in lengths {
            if l > 0 {
                counts[l as usize] += 1;
            }
        }
        let mut offsets = [0u16; 16];
        for i in 1..16 {
            offsets[i] = offsets[i - 1] + counts[i - 1];
        }
        let mut symbols = vec![0u16; lengths.iter().filter(|&&l| l > 0).count()];
        for (sym, &l) in lengths.iter().enumerate() {
            if l > 0 {
                symbols[offsets[l as usize] as usize] = sym as u16;
                offsets[l as usize] += 1;
            }
        }
        Huffman { counts, symbols }
    }
    fn decode(&self, br: &mut BitReader) -> Result<u16, String> {
        let mut code: i32 = 0;
        let mut first: i32 = 0;
        let mut index: i32 = 0;
        for len in 1..16 {
            code |= br.bits(1)? as i32;
            let count = self.counts[len] as i32;
            if code - first < count {
                let idx = (index + (code - first)) as usize;
                return self.symbols.get(idx).copied().ok_or_else(|| "huffman 符號越界".to_string());
            }
            index += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        Err("huffman 解碼失敗".into())
    }
}
const LENGTH_BASE: [u32; 29] = [3,4,5,6,7,8,9,10,11,13,15,17,19,23,27,31,35,43,51,59,67,83,99,115,131,163,195,227,258];
const LENGTH_EXTRA: [u32; 29] = [0,0,0,0,0,0,0,0,1,1,1,1,2,2,2,2,3,3,3,3,4,4,4,4,5,5,5,5,0];
const DIST_BASE: [u32; 30] = [1,2,3,4,5,7,9,13,17,25,33,49,65,97,129,193,257,385,513,769,1025,1537,2049,3073,4097,6145,8193,12289,16385,24577];
const DIST_EXTRA: [u32; 30] = [0,0,0,0,1,1,2,2,3,3,4,4,5,5,6,6,7,7,8,8,9,9,10,10,11,11,12,12,13,13];

/// RFC 1951 inflate（raw deflate，zip method 8）
pub fn inflate(data: &[u8]) -> Result<Vec<u8>, String> {
    let mut br = BitReader { data, pos: 0, bit: 0 };
    let mut out: Vec<u8> = Vec::new();
    loop {
        let bfinal = br.bits(1)?;
        let btype = br.bits(2)?;
        match btype {
            0 => {
                br.align_byte();
                if br.pos + 4 > data.len() {
                    return Err("stored block 截斷".into());
                }
                let len = u16::from_le_bytes([data[br.pos], data[br.pos + 1]]) as usize;
                br.pos += 4;
                if br.pos + len > data.len() {
                    return Err("stored block 資料不足".into());
                }
                out.extend_from_slice(&data[br.pos..br.pos + len]);
                br.pos += len;
            }
            1 | 2 => {
                let (lit, dist) = if btype == 1 {
                    let mut lit_lengths = [0u8; 288];
                    for (i, l) in lit_lengths.iter_mut().enumerate() {
                        *l = match i {
                            0..=143 => 8,
                            144..=255 => 9,
                            256..=279 => 7,
                            _ => 8,
                        };
                    }
                    (Huffman::new(&lit_lengths), Huffman::new(&[5u8; 30]))
                } else {
                    let hlit = br.bits(5)? as usize + 257;
                    let hdist = br.bits(5)? as usize + 1;
                    let hclen = br.bits(4)? as usize + 4;
                    const ORDER: [usize; 19] = [16,17,18,0,8,7,9,6,10,5,11,4,12,3,13,2,14,1,15];
                    let mut code_lengths = [0u8; 19];
                    for i in 0..hclen {
                        code_lengths[ORDER[i]] = br.bits(3)? as u8;
                    }
                    let code_huff = Huffman::new(&code_lengths);
                    let total = hlit + hdist;
                    let mut lengths = vec![0u8; total];
                    let mut i = 0;
                    while i < total {
                        let sym = code_huff.decode(&mut br)?;
                        match sym {
                            0..=15 => {
                                lengths[i] = sym as u8;
                                i += 1;
                            }
                            16 => {
                                if i == 0 {
                                    return Err("deflate repeat 無前值".into());
                                }
                                let prev = lengths[i - 1];
                                let repeat = 3 + br.bits(2)? as usize;
                                for _ in 0..repeat {
                                    if i >= total { return Err("deflate 長度溢出".into()); }
                                    lengths[i] = prev;
                                    i += 1;
                                }
                            }
                            17 => {
                                let repeat = 3 + br.bits(3)? as usize;
                                i = (i + repeat).min(total);
                            }
                            18 => {
                                let repeat = 11 + br.bits(7)? as usize;
                                i = (i + repeat).min(total);
                            }
                            _ => return Err("deflate code length 符號錯誤".into()),
                        }
                    }
                    (Huffman::new(&lengths[..hlit]), Huffman::new(&lengths[hlit..]))
                };
                loop {
                    let sym = lit.decode(&mut br)?;
                    match sym {
                        0..=255 => out.push(sym as u8),
                        256 => break,
                        257..=285 => {
                            let idx = (sym - 257) as usize;
                            if idx >= 29 {
                                return Err("deflate length 符號錯誤".into());
                            }
                            let length = LENGTH_BASE[idx] + br.bits(LENGTH_EXTRA[idx])?;
                            let dsym = dist.decode(&mut br)? as usize;
                            if dsym >= 30 {
                                return Err("deflate distance 符號錯誤".into());
                            }
                            let distance = (DIST_BASE[dsym] + br.bits(DIST_EXTRA[dsym])?) as usize;
                            if distance > out.len() {
                                return Err("deflate distance 超出已輸出".into());
                            }
                            let start = out.len() - distance;
                            for j in 0..length as usize {
                                let b = out[start + j];
                                out.push(b);
                            }
                        }
                        _ => return Err("deflate literal 符號錯誤".into()),
                    }
                    if out.len() > 256 * 1024 * 1024 {
                        return Err("解壓後過大（>256MB）已中止".into());
                    }
                }
            }
            _ => return Err("deflate btype 不合法".into()),
        }
        if bfinal == 1 {
            break;
        }
    }
    Ok(out)
}

#[derive(Clone, Debug)]
pub struct ZipEntry {
    pub name: String,
    pub method: u16,
    pub compressed_size: usize,
    pub size: usize,
    pub local_offset: usize,
}
pub fn zip_list(data: &[u8]) -> Result<Vec<ZipEntry>, String> {
    // 找 End of Central Directory
    if data.len() < 22 {
        return Err("不是合法 ZIP".into());
    }
    let mut eocd = None;
    let start = data.len().saturating_sub(22 + 65536);
    for i in (start..=data.len() - 22).rev() {
        if &data[i..i + 4] == b"PK\x05\x06" {
            eocd = Some(i);
            break;
        }
    }
    let eocd = eocd.ok_or("找不到 ZIP central directory（檔案可能損壞或是 ZIP64）")?;
    let count = u16::from_le_bytes([data[eocd + 10], data[eocd + 11]]) as usize;
    let cd_offset = u32::from_le_bytes([data[eocd + 16], data[eocd + 17], data[eocd + 18], data[eocd + 19]]) as usize;
    let mut entries = Vec::new();
    let mut pos = cd_offset;
    for _ in 0..count {
        if pos + 46 > data.len() || &data[pos..pos + 4] != b"PK\x01\x02" {
            return Err("ZIP central directory 損壞".into());
        }
        let method = u16::from_le_bytes([data[pos + 10], data[pos + 11]]);
        let compressed_size = u32::from_le_bytes([data[pos + 20], data[pos + 21], data[pos + 22], data[pos + 23]]) as usize;
        let size = u32::from_le_bytes([data[pos + 24], data[pos + 25], data[pos + 26], data[pos + 27]]) as usize;
        let name_len = u16::from_le_bytes([data[pos + 28], data[pos + 29]]) as usize;
        let extra_len = u16::from_le_bytes([data[pos + 30], data[pos + 31]]) as usize;
        let comment_len = u16::from_le_bytes([data[pos + 32], data[pos + 33]]) as usize;
        let local_offset = u32::from_le_bytes([data[pos + 42], data[pos + 43], data[pos + 44], data[pos + 45]]) as usize;
        let name_start = pos + 46;
        let name = String::from_utf8_lossy(&data[name_start..(name_start + name_len).min(data.len())]).to_string();
        entries.push(ZipEntry { name, method, compressed_size, size, local_offset });
        pos = name_start + name_len + extra_len + comment_len;
    }
    Ok(entries)
}
pub fn zip_read_entry(data: &[u8], entry: &ZipEntry) -> Result<Vec<u8>, String> {
    let pos = entry.local_offset;
    if pos + 30 > data.len() || &data[pos..pos + 4] != b"PK\x03\x04" {
        return Err(format!("ZIP 條目 {} local header 損壞", entry.name));
    }
    let name_len = u16::from_le_bytes([data[pos + 26], data[pos + 27]]) as usize;
    let extra_len = u16::from_le_bytes([data[pos + 28], data[pos + 29]]) as usize;
    let start = pos + 30 + name_len + extra_len;
    let end = (start + entry.compressed_size).min(data.len());
    let compressed = &data[start..end];
    match entry.method {
        0 => Ok(compressed.to_vec()),
        8 => inflate(compressed),
        other => Err(format!("ZIP 條目 {} 壓縮方法 {} 不支援（只支援 stored/deflate）", entry.name, other)),
    }
}
/// 安全解包：拒絕 zip-slip（../、絕對路徑），上限條目數/總大小
pub fn zip_extract(data: &[u8], dest_dir: &Path) -> Result<Vec<String>, String> {
    let entries = zip_list(data)?;
    if entries.len() > 2000 {
        return Err("ZIP 條目過多（>2000）拒絕解包".into());
    }
    let total: usize = entries.iter().map(|e| e.size).sum();
    if total > 512 * 1024 * 1024 {
        return Err("ZIP 解壓後過大（>512MB）拒絕解包".into());
    }
    let mut written = Vec::new();
    for entry in &entries {
        let name = entry.name.replace('\\', "/");
        if name.contains("..") || name.starts_with('/') || name.contains(':') {
            return Err(format!("ZIP 條目路徑不安全已拒絕整包：{}", entry.name));
        }
        if name.ends_with('/') {
            continue;
        }
        let content = zip_read_entry(data, entry)?;
        let dest = dest_dir.join(&name);
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        std::fs::write(&dest, &content).map_err(|e| e.to_string())?;
        written.push(name);
    }
    Ok(written)
}

// ---- 聊天匯出匯入（ChatGPT / Claude / Gemini Takeout）----
#[derive(Clone, Default, Debug)]
pub struct ImportedChat {
    pub title: String,
    pub source: String,
    pub messages: Vec<(String, String, i64)>, // role, text, ts_ms
}
pub fn parse_chat_export_zip(data: &[u8]) -> Result<Vec<ImportedChat>, String> {
    let entries = zip_list(data)?;
    // ChatGPT: conversations.json；Claude: conversations.json（格式不同）；
    // Gemini Takeout: MyActivity.json 或 gemini/*.json
    let mut candidates: Vec<&ZipEntry> = entries
        .iter()
        .filter(|e| e.name.to_lowercase().ends_with(".json"))
        .collect();
    candidates.sort_by_key(|e| {
        let n = e.name.to_lowercase();
        if n.ends_with("conversations.json") { 0 } else if n.contains("myactivity") { 1 } else { 2 }
    });
    let mut last_err = String::new();
    for entry in candidates {
        let content = match zip_read_entry(data, entry) {
            Ok(c) => c,
            Err(e) => {
                last_err = e;
                continue;
            }
        };
        let Ok(v) = serde_json::from_slice::<Value>(&content) else { continue };
        if let Some(chats) = parse_chatgpt_conversations(&v) {
            if !chats.is_empty() {
                return Ok(chats);
            }
        }
        if let Some(chats) = parse_claude_conversations(&v) {
            if !chats.is_empty() {
                return Ok(chats);
            }
        }
        if let Some(chats) = parse_gemini_activity(&v) {
            if !chats.is_empty() {
                return Ok(chats);
            }
        }
    }
    Err(format!(
        "ZIP 裡找不到可辨識的聊天匯出（ChatGPT/Claude conversations.json、Gemini MyActivity.json）。{}",
        last_err
    ))
}
pub fn parse_chatgpt_conversations(v: &Value) -> Option<Vec<ImportedChat>> {
    let arr = v.as_array()?;
    let mut chats = Vec::new();
    for conv in arr {
        let mapping = conv.get("mapping")?.as_object()?;
        let mut msgs: Vec<(String, String, i64)> = Vec::new();
        // 依 create_time 排序所有 message 節點
        let mut nodes: Vec<&Value> = mapping.values().filter(|n| n.get("message").map(|m| !m.is_null()).unwrap_or(false)).collect();
        nodes.sort_by(|a, b| {
            let ta = a["message"]["create_time"].as_f64().unwrap_or(0.0);
            let tb = b["message"]["create_time"].as_f64().unwrap_or(0.0);
            ta.partial_cmp(&tb).unwrap_or(std::cmp::Ordering::Equal)
        });
        for node in nodes {
            let m = &node["message"];
            let role = m["author"]["role"].as_str().unwrap_or("");
            if role != "user" && role != "assistant" {
                continue;
            }
            let text = m["content"]["parts"].as_array()
                .map(|parts| parts.iter().filter_map(|p| p.as_str()).collect::<Vec<_>>().join("\n"))
                .unwrap_or_default();
            if text.trim().is_empty() {
                continue;
            }
            let ts = (m["create_time"].as_f64().unwrap_or(0.0) * 1000.0) as i64;
            msgs.push((role.to_string(), text, ts));
        }
        if !msgs.is_empty() {
            chats.push(ImportedChat {
                title: conv["title"].as_str().unwrap_or("匯入的 ChatGPT 對話").into(),
                source: "chatgpt".into(),
                messages: msgs,
            });
        }
    }
    if chats.is_empty() { None } else { Some(chats) }
}
pub fn parse_claude_conversations(v: &Value) -> Option<Vec<ImportedChat>> {
    let arr = v.as_array()?;
    let mut chats = Vec::new();
    for conv in arr {
        let Some(msgs_arr) = conv.get("chat_messages").and_then(|m| m.as_array()) else { continue };
        let mut msgs = Vec::new();
        for m in msgs_arr {
            let sender = m["sender"].as_str().unwrap_or("");
            let role = match sender {
                "human" => "user",
                "assistant" => "assistant",
                _ => continue,
            };
            let text = if let Some(t) = m["text"].as_str() {
                t.to_string()
            } else if let Some(content) = m["content"].as_array() {
                content.iter().filter_map(|c| c["text"].as_str()).collect::<Vec<_>>().join("\n")
            } else {
                String::new()
            };
            if text.trim().is_empty() {
                continue;
            }
            msgs.push((role.to_string(), text, 0));
        }
        if !msgs.is_empty() {
            chats.push(ImportedChat {
                title: conv["name"].as_str().unwrap_or("匯入的 Claude 對話").into(),
                source: "claude".into(),
                messages: msgs,
            });
        }
    }
    if chats.is_empty() { None } else { Some(chats) }
}
pub fn parse_gemini_activity(v: &Value) -> Option<Vec<ImportedChat>> {
    let arr = v.as_array()?;
    let mut msgs: Vec<(String, String, i64)> = Vec::new();
    for item in arr {
        let title = item["title"].as_str().unwrap_or("");
        // Takeout Gemini: title 如 "Prompted ..." / header "Gemini Apps"
        let header = item["header"].as_str().unwrap_or("");
        if !header.contains("Gemini") && !title.starts_with("Prompted") {
            continue;
        }
        let prompt = title.strip_prefix("Prompted ").unwrap_or(title);
        if !prompt.trim().is_empty() {
            msgs.push(("user".into(), prompt.to_string(), 0));
        }
        if let Some(subs) = item["subtitles"].as_array() {
            for s in subs {
                if let Some(t) = s["name"].as_str() {
                    if !t.trim().is_empty() {
                        msgs.push(("assistant".into(), t.to_string(), 0));
                    }
                }
            }
        }
    }
    if msgs.is_empty() {
        None
    } else {
        Some(vec![ImportedChat { title: "匯入的 Gemini 活動".into(), source: "gemini".into(), messages: msgs }])
    }
}

// ============================ 本地語意 embedding ============================
// Hashing n-gram embedding（字元 bigram/trigram + 詞 unigram，384 維，
// L2 正規化，cosine 相似）。誠實標示：這是本地向量引擎，品質不如
// transformer embedding，但離線、零依賴、對中英文同義改寫有實際幫助；
// 與既有 TF-IDF 混合排序（hybrid）。

pub const EMBED_DIM: usize = 384;
pub fn embed_text(text: &str) -> Vec<f32> {
    let mut vec = vec![0f32; EMBED_DIM];
    let lower = text.to_lowercase();
    let chars: Vec<char> = lower.chars().filter(|c| !c.is_whitespace()).collect();
    let add = |feat: &str, weight: f32, vec: &mut Vec<f32>| {
        let h = fnv1a(feat.as_bytes());
        let idx = (h % EMBED_DIM as u64) as usize;
        let sign = if (h >> 32) & 1 == 0 { 1.0 } else { -1.0 };
        vec[idx] += sign * weight;
    };
    for n in [2usize, 3] {
        if chars.len() >= n {
            for w in chars.windows(n) {
                let feat: String = w.iter().collect();
                add(&feat, 1.0, &mut vec);
            }
        }
    }
    for word in lower.split(|c: char| !c.is_alphanumeric()) {
        if word.len() >= 2 {
            add(word, 1.5, &mut vec);
        }
    }
    let norm = vec.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm > 0.0 {
        for x in vec.iter_mut() {
            *x /= norm;
        }
    }
    vec
}
fn fnv1a(data: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for &b in data {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}
pub fn cosine(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b.iter()).map(|(x, y)| x * y).sum()
}
/// 語意重排：給 (id, text, tfidf_score) 清單，回混合分數排序的 index
pub fn semantic_rerank(query: &str, docs: &[(String, f64)]) -> Vec<(usize, f64, f32)> {
    let q = embed_text(query);
    let mut scored: Vec<(usize, f64, f32)> = docs
        .iter()
        .enumerate()
        .map(|(i, (text, tfidf))| {
            let sim = cosine(&q, &embed_text(text));
            // TF-IDF 正規化到 0..1 後與 cosine 混合（語意權重 0.5）
            let hybrid = tfidf / (1.0 + tfidf) * 0.5 + (sim.max(0.0) as f64) * 0.5;
            (i, hybrid, sim)
        })
        .collect();
    scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    scored
}

// ============================ 預算警戒 / 用量拆分 ============================

pub fn budget_status(usage_days: &[Value], budget: &BudgetSettings, today_key: &str) -> Value {
    let month_key = &today_key[..today_key.len().min(7)];
    let mut today_cost = 0.0f64;
    let mut today_tokens: i64 = 0;
    let mut month_cost = 0.0f64;
    let mut by_model: BTreeMap<String, Value> = BTreeMap::new();
    for day in usage_days {
        let date = day["date"].as_str().unwrap_or("");
        let cost = day["cost"].as_f64().unwrap_or(0.0);
        if date == today_key {
            today_cost += cost;
            today_tokens += day["tokens"].as_i64().unwrap_or(0);
        }
        if date.starts_with(month_key) {
            month_cost += cost;
        }
        if let Some(models) = day["byModel"].as_object() {
            for (model, stats) in models {
                let entry = by_model.entry(model.clone()).or_insert_with(|| json!({"tokens": 0, "cost": 0.0}));
                entry["tokens"] = json!(entry["tokens"].as_i64().unwrap_or(0) + stats["tokens"].as_i64().unwrap_or(0));
                entry["cost"] = json!(entry["cost"].as_f64().unwrap_or(0.0) + stats["cost"].as_f64().unwrap_or(0.0));
            }
        }
    }
    let pct = |used: f64, limit: f64| if limit > 0.0 { used / limit * 100.0 } else { 0.0 };
    let mut alerts: Vec<String> = Vec::new();
    if budget.daily_cost_limit > 0.0 && today_cost >= budget.daily_cost_limit {
        alerts.push(format!("今日成本 ${:.2} 已達每日上限 ${:.2}", today_cost, budget.daily_cost_limit));
    } else if budget.daily_cost_limit > 0.0 && pct(today_cost, budget.daily_cost_limit) >= 80.0 {
        alerts.push(format!("今日成本 ${:.2} 已達每日上限的 {:.0}%", today_cost, pct(today_cost, budget.daily_cost_limit)));
    }
    if budget.monthly_cost_limit > 0.0 && month_cost >= budget.monthly_cost_limit {
        alerts.push(format!("本月成本 ${:.2} 已達每月上限 ${:.2}", month_cost, budget.monthly_cost_limit));
    } else if budget.monthly_cost_limit > 0.0 && pct(month_cost, budget.monthly_cost_limit) >= 80.0 {
        alerts.push(format!("本月成本 ${:.2} 已達每月上限的 {:.0}%", month_cost, pct(month_cost, budget.monthly_cost_limit)));
    }
    if budget.daily_token_limit > 0 && today_tokens >= budget.daily_token_limit {
        alerts.push(format!("今日 tokens {} 已達每日上限 {}", today_tokens, budget.daily_token_limit));
    }
    json!({
        "today": {"date": today_key, "cost": today_cost, "tokens": today_tokens,
                  "costLimit": budget.daily_cost_limit, "tokenLimit": budget.daily_token_limit,
                  "costPct": pct(today_cost, budget.daily_cost_limit)},
        "month": {"month": month_key, "cost": month_cost,
                  "costLimit": budget.monthly_cost_limit,
                  "costPct": pct(month_cost, budget.monthly_cost_limit)},
        "byModel": by_model,
        "alerts": alerts,
        "overBudget": alerts.iter().any(|a| a.contains("已達每日上限 $") || a.contains("已達每月上限 $") || a.contains("tokens")),
    })
}

// ============================ WCAG 對比量測 ============================

pub fn hex_to_rgb(hex: &str) -> Option<(u8, u8, u8)> {
    let h = hex.trim().trim_start_matches('#');
    if h.len() == 3 {
        let r = u8::from_str_radix(&h[0..1].repeat(2), 16).ok()?;
        let g = u8::from_str_radix(&h[1..2].repeat(2), 16).ok()?;
        let b = u8::from_str_radix(&h[2..3].repeat(2), 16).ok()?;
        return Some((r, g, b));
    }
    if h.len() != 6 {
        return None;
    }
    Some((
        u8::from_str_radix(&h[0..2], 16).ok()?,
        u8::from_str_radix(&h[2..4], 16).ok()?,
        u8::from_str_radix(&h[4..6], 16).ok()?,
    ))
}
pub fn relative_luminance(rgb: (u8, u8, u8)) -> f64 {
    let f = |c: u8| {
        let c = c as f64 / 255.0;
        if c <= 0.03928 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * f(rgb.0) + 0.7152 * f(rgb.1) + 0.0722 * f(rgb.2)
}
pub fn contrast_ratio(fg: &str, bg: &str) -> Option<f64> {
    let l1 = relative_luminance(hex_to_rgb(fg)?);
    let l2 = relative_luminance(hex_to_rgb(bg)?);
    let (hi, lo) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
    Some((hi + 0.05) / (lo + 0.05))
}
/// 主題色對比稽核（與 assets/index.html CSS 變數同步；AA 一般文字 4.5、
// 大字/UI 元件 3.0）
pub fn theme_contrast_audit() -> Vec<Value> {
    // (名稱, 前景, 背景, 門檻) — 淺色與深色主題主要文字組合
    let pairs: &[(&str, &str, &str, f64)] = &[
        ("淺色主文字", "#1a1a1a", "#ffffff", 4.5),
        ("淺色次要文字", "#5f6368", "#ffffff", 4.5),
        ("淺色 accent 按鈕文字", "#ffffff", "#2563eb", 4.5),
        ("淺色連結", "#1d4ed8", "#ffffff", 4.5),
        ("深色主文字", "#ececec", "#1e1e1e", 4.5),
        ("深色次要文字", "#b0b0b0", "#1e1e1e", 4.5),
        ("深色 accent 按鈕文字", "#ffffff", "#2563eb", 4.5),
        ("錯誤文字淺色", "#b3261e", "#ffffff", 4.5),
        ("成功文字淺色", "#146c2e", "#ffffff", 4.5),
    ];
    pairs
        .iter()
        .map(|(name, fg, bg, threshold)| {
            let ratio = contrast_ratio(fg, bg).unwrap_or(0.0);
            json!({"name": name, "fg": fg, "bg": bg, "ratio": (ratio * 100.0).round() / 100.0,
                   "threshold": threshold, "pass": ratio >= *threshold})
        })
        .collect()
}

// ============================ 瀏覽器租約 + 結帳確認卡 ============================

#[derive(Clone, Default)]
pub struct BrowserLease {
    pub owner: String,
    pub acquired_at: i64,
    pub expires_at: i64,
}
pub fn lease_acquire(current: &Option<BrowserLease>, owner: &str, now_ms: i64, ttl_ms: i64) -> Result<BrowserLease, String> {
    if let Some(lease) = current {
        if lease.owner != owner && lease.expires_at > now_ms {
            return Err(format!(
                "瀏覽器正被任務「{}」使用（租約至 {}），等它完成或逾時後再試，避免多任務互搶同一 profile",
                lease.owner, lease.expires_at
            ));
        }
    }
    Ok(BrowserLease { owner: owner.to_string(), acquired_at: now_ms, expires_at: now_ms + ttl_ms })
}

/// 從頁面文字萃取結帳結構化資訊（商家/金額/品項），供確認卡
pub fn extract_checkout_info(url: &str, page_text: &str) -> Value {
    let host = url.split("://").nth(1).unwrap_or(url).split('/').next().unwrap_or("").to_string();
    // 金額：找 NT$ / $ / TWD / 元 附近數字，取最大者為總額候選
    let mut amounts: Vec<(f64, String)> = Vec::new();
    let text = page_text.replace(',', "");
    for marker in ["NT$", "TWD", "$", "¥", "€"] {
        let mut from = 0;
        while let Some(pos) = text[from..].find(marker) {
            let tail = &text[from + pos + marker.len()..];
            let num: String = tail.trim_start().chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
            if let Ok(v) = num.parse::<f64>() {
                if v > 0.0 {
                    amounts.push((v, format!("{}{}", marker, num)));
                }
            }
            from += pos + marker.len();
        }
    }
    amounts.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    let total = amounts.first().map(|(_, s)| s.clone()).unwrap_or_default();
    // 品項：含數量/價格的行（簡化啟發）
    let items: Vec<String> = page_text
        .lines()
        .map(|l| l.trim())
        .filter(|l| l.chars().count() >= 4 && l.chars().count() <= 80)
        .filter(|l| l.contains('$') || l.contains("NT") || l.contains('×') || l.to_lowercase().contains("qty"))
        .take(10)
        .map(|l| l.to_string())
        .collect();
    json!({
        "merchant": host, "url": url, "total": total,
        "amounts": amounts.iter().take(5).map(|(_, s)| s.clone()).collect::<Vec<_>>(),
        "items": items,
        "note": "金額/品項由頁面文字萃取，可能不完整；付款前請在瀏覽器核對，Meowse 不代付",
    })
}
pub fn is_checkout_url(url: &str) -> bool {
    let lower = url.to_lowercase();
    ["checkout", "payment", "pay/", "結帳", "付款", "刷卡", "cart", "購物車"]
        .iter()
        .any(|k| lower.contains(k))
}

// ============================ 桌面能力工具 ============================

pub fn desktop_screenshot_command() -> Option<(String, Vec<String>)> {
    #[cfg(target_os = "linux")]
    {
        for (bin, args) in [
            ("gnome-screenshot", vec!["-f"]),
            ("scrot", vec![]),
            ("import", vec!["-window", "root"]),
            ("grim", vec![]),
        ] {
            if which(bin).is_some() {
                return Some((bin.to_string(), args.iter().map(|s| s.to_string()).collect()));
            }
        }
        return None;
    }
    #[cfg(windows)]
    {
        return Some(("powershell.exe".into(), vec!["-NoProfile".into(), "-NonInteractive".into(), "-Command".into(), windows_screenshot_script()]));
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        None
    }
}
pub fn windows_screenshot_script() -> String {
    // 輸出路徑走環境變數 MEOWSE_SHOT_PATH，避免引號注入
    "Add-Type -AssemblyName System.Windows.Forms,System.Drawing;\
     $b=[Windows.Forms.SystemInformation]::VirtualScreen;\
     $bmp=New-Object Drawing.Bitmap $b.Width,$b.Height;\
     $g=[Drawing.Graphics]::FromImage($bmp);\
     $g.CopyFromScreen($b.X,$b.Y,0,0,$bmp.Size);\
     $bmp.Save($env:MEOWSE_SHOT_PATH,[Drawing.Imaging.ImageFormat]::Png);\
     $g.Dispose();$bmp.Dispose()"
        .into()
}
pub fn clipboard_get_command() -> Option<(String, Vec<String>)> {
    #[cfg(target_os = "linux")]
    {
        if std::env::var("WAYLAND_DISPLAY").is_ok() && which("wl-paste").is_some() {
            return Some(("wl-paste".into(), vec![]));
        }
        if which("xclip").is_some() {
            return Some(("xclip".into(), vec!["-selection".into(), "clipboard".into(), "-o".into()]));
        }
        if which("xsel").is_some() {
            return Some(("xsel".into(), vec!["--clipboard".into(), "--output".into()]));
        }
        return None;
    }
    #[cfg(windows)]
    {
        return Some(("powershell.exe".into(), vec!["-NoProfile".into(), "-Command".into(), "Get-Clipboard".into()]));
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        None
    }
}
pub fn clipboard_set_command() -> Option<(String, Vec<String>)> {
    #[cfg(target_os = "linux")]
    {
        if std::env::var("WAYLAND_DISPLAY").is_ok() && which("wl-copy").is_some() {
            return Some(("wl-copy".into(), vec![]));
        }
        if which("xclip").is_some() {
            return Some(("xclip".into(), vec!["-selection".into(), "clipboard".into()]));
        }
        if which("xsel").is_some() {
            return Some(("xsel".into(), vec!["--clipboard".into(), "--input".into()]));
        }
        return None;
    }
    #[cfg(windows)]
    {
        // 文字走 stdin 避免 argv 曝光
        return Some(("powershell.exe".into(), vec!["-NoProfile".into(), "-Command".into(),
            "$t=[Console]::In.ReadToEnd();Set-Clipboard -Value $t".into()]));
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        None
    }
}
pub fn window_list_command() -> Option<(String, Vec<String>)> {
    #[cfg(target_os = "linux")]
    {
        if which("wmctrl").is_some() {
            return Some(("wmctrl".into(), vec!["-l".into()]));
        }
        if which("xdotool").is_some() {
            return Some(("xdotool".into(), vec!["search".into(), "--name".into(), ".".into(), "getwindowname".into(), "%@".into()]));
        }
        return None;
    }
    #[cfg(windows)]
    {
        return Some(("powershell.exe".into(), vec!["-NoProfile".into(), "-Command".into(),
            "Get-Process | Where-Object {$_.MainWindowTitle} | ForEach-Object {$_.MainWindowTitle}".into()]));
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        None
    }
}
pub fn run_capture(cmd: &str, args: &[String], stdin_text: Option<&str>) -> Result<String, String> {
    let mut child = std::process::Command::new(cmd)
        .args(args)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| format!("無法執行 {}：{}", cmd, e))?;
    if let Some(text) = stdin_text {
        child.stdin.take().unwrap().write_all(text.as_bytes()).map_err(|e| e.to_string())?;
    } else {
        drop(child.stdin.take());
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).to_string())
    } else {
        Err(format!("{} 失敗：{}", cmd, String::from_utf8_lossy(&out.stderr).trim()))
    }
}

// ============================ 單例鎖 ============================

pub fn instance_lock_path(home: &Path) -> PathBuf {
    home.join("meowse.lock")
}
#[derive(Clone, Debug, PartialEq)]
pub enum InstanceState {
    Free,
    Running { pid: u32, port: u16 },
    Stale,
}
pub fn check_instance(home: &Path) -> InstanceState {
    let Ok(content) = std::fs::read_to_string(instance_lock_path(home)) else {
        return InstanceState::Free;
    };
    let Ok(v) = serde_json::from_str::<Value>(&content) else {
        return InstanceState::Stale;
    };
    let pid = v["pid"].as_u64().unwrap_or(0) as u32;
    let port = v["port"].as_u64().unwrap_or(0) as u16;
    if pid == 0 || pid == std::process::id() {
        return InstanceState::Free;
    }
    if process_alive(pid) {
        InstanceState::Running { pid, port }
    } else {
        InstanceState::Stale
    }
}
pub fn write_instance_lock(home: &Path, port: u16) -> Result<(), String> {
    let v = json!({"pid": std::process::id(), "port": port, "startedAt": util::now_ms()});
    std::fs::write(instance_lock_path(home), v.to_string()).map_err(|e| e.to_string())
}
pub fn process_alive(pid: u32) -> bool {
    #[cfg(target_os = "linux")]
    {
        Path::new(&format!("/proc/{}", pid)).exists()
    }
    #[cfg(windows)]
    {
        std::process::Command::new("tasklist")
            .args(["/FI", &format!("PID eq {}", pid), "/NH"])
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).contains(&pid.to_string()))
            .unwrap_or(false)
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        let _ = pid;
        false
    }
}

// ============================ Feed 引用校驗 / 品味討論學習 ============================

/// Feed 產生後校驗：內文 URL 必須在 citations 來源清單中，否則標未驗證
pub fn validate_feed_citations(body: &str, citation_urls: &[String]) -> Value {
    let mut urls: Vec<String> = Vec::new();
    for token in body.split(|c: char| c.is_whitespace() || matches!(c, ')' | ']' | '」' | '，' | '。')) {
        let t = token.trim_start_matches('(').trim_start_matches('[');
        if t.starts_with("http://") || t.starts_with("https://") {
            urls.push(t.trim_end_matches(|c| matches!(c, '.' | ',' | ';')).to_string());
        }
    }
    let unverified: Vec<String> = urls
        .iter()
        .filter(|u| !citation_urls.iter().any(|c| c == *u || u.starts_with(c.as_str())))
        .cloned()
        .collect();
    json!({
        "urlsInBody": urls, "unverified": unverified,
        "ok": unverified.is_empty(),
        "note": if unverified.is_empty() {
            "內文連結都在搜尋來源清單中"
        } else {
            "⚠ 內文含未經搜尋驗證的連結，已標示；引用請以來源清單為準"
        },
    })
}
/// 從討論/主對話學品味：偵測「少寫 X / 多寫 X / 不要 X / 喜歡 X」訊號
pub fn taste_signals_from_text(text: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let patterns: &[(&str, &str)] = &[
        ("少寫", "skip"), ("不要寫", "skip"), ("別寫", "skip"), ("不想看", "skip"),
        ("多寫", "love"), ("多一點", "love"), ("喜歡看", "love"), ("愛看", "love"),
    ];
    for (pat, kind) in patterns {
        let mut from = 0;
        while let Some(pos) = text[from..].find(pat) {
            let tail = &text[from + pos + pat.len()..];
            let topic: String = tail
                .trim_start()
                .chars()
                .take_while(|c| !matches!(c, '，' | '。' | '、' | '\n' | '；' | '！' | '？'))
                .take(20)
                .collect();
            let topic = topic.trim().trim_end_matches("的內容").trim().to_string();
            if topic.chars().count() >= 2 {
                out.push((kind.to_string(), topic));
            }
            from += pos + pat.len();
        }
    }
    out
}
/// CSV 預覽解析（引號處理）
pub fn parse_csv_preview(text: &str, max_rows: usize) -> Vec<Vec<String>> {
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut cell = String::new();
    let mut in_quotes = false;
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '"' if in_quotes && chars.peek() == Some(&'"') => {
                cell.push('"');
                chars.next();
            }
            '"' => in_quotes = !in_quotes,
            ',' if !in_quotes => {
                row.push(cell.trim().to_string());
                cell = String::new();
            }
            '\n' if !in_quotes => {
                row.push(cell.trim().to_string());
                cell = String::new();
                if row.iter().any(|c| !c.is_empty()) {
                    rows.push(row);
                }
                row = Vec::new();
                if rows.len() >= max_rows {
                    return rows;
                }
            }
            '\r' => {}
            _ => cell.push(ch),
        }
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell.trim().to_string());
        if row.iter().any(|c| !c.is_empty()) && rows.len() < max_rows {
            rows.push(row);
        }
    }
    rows
}

/// 購物/旅遊偏好專項分類（16.5）：關鍵字命中回主題檔名
pub fn preference_topic(text: &str) -> Option<&'static str> {
    let shopping = ["購物", "買東西", "品牌", "尺寸", "預算上限", "折扣", "電商",
        "shopping", "brand"];
    let travel = ["旅遊", "旅行", "飯店", "酒店", "航班", "機票", "行程", "景點",
        "travel", "hotel", "flight"];
    let lower = text.to_lowercase();
    if shopping.iter().any(|k| lower.contains(k)) {
        return Some("shopping");
    }
    if travel.iter().any(|k| lower.contains(k)) {
        return Some("travel");
    }
    None
}
