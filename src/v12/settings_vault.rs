// Phase3 拆分：自 src/v12.rs 機械搬移，行為不變。
#[allow(unused_imports)]
use super::*;


// ============================ v12 設定 ============================

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase", default)]
pub(crate) struct TelegramSettings {
    pub(crate) enabled: bool,
    /// Bot API base（預設官方；自架 Bot API server 可改；測試用 fake server）
    pub(crate) api_base: String,
    /// 允許的 chat id（字串）；空 = 尚未綁定，任何訊息都不處理（誠實停用）
    pub(crate) allowed_chat_ids: Vec<String>,
    /// vault 條目名稱（bot 憑證存加密庫）；也可填 $VAR 環境變數引用
    pub(crate) credential_ref: String,
    pub(crate) last_update_id: i64,
    pub(crate) last_status: String,
}


#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct MediaSettings {
    /// OpenAI 相容圖片生成 endpoint（如 https://provider/v1/images/generations）；空=未設定
    pub(crate) image_endpoint: String,
    pub(crate) image_model: String,
    /// vault 條目名稱或 $VAR
    pub(crate) image_credential_ref: String,
    /// 本地 TTS：auto | espeak-ng | spd-say | say | windows-speech | browser
    pub(crate) tts_engine: String,
    pub(crate) tts_voice: String,
    pub(crate) tts_rate: f64, // 0.5..2.0，0=預設 1.0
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
    pub(crate) idle_lock_minutes: u64,
    /// 本機 API token 自動輪替小時（0=關）
    pub(crate) token_rotate_hours: u64,
}


#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct V12Settings {
    pub(crate) telegram: TelegramSettings,
    pub(crate) media: MediaSettings,
    pub(crate) budget: BudgetSettings,
    pub(crate) security: SecuritySettings,
    /// 排程併發上限（同時執行的排程數，預設 3）
    pub schedule_concurrency: usize,
    /// 回收桶自動清理天數（預設 30；0=不自動清）
    pub(crate) trash_retention_days: u64,
}


fn v12_settings_path(home: &Path) -> PathBuf {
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

pub(crate) fn save_v12_settings(home: &Path, s: &V12Settings) -> Result<(), String> {
    let text = serde_json::to_string_pretty(s).map_err(|e| e.to_string())?;
    util::atomic_write(&v12_settings_path(home), text.as_bytes()).map_err(|e| e.to_string())
}


// ============================ 加密憑證庫 Vault ============================
// 本地替代 Secure Vault：主密碼加密庫（XChaCha20-Poly1305 +
// PBKDF2-HMAC-SHA256 600k，與備份加密同引擎）。明文只存在記憶體；
// 落盤永遠是密文封裝。選配 OS keychain 自動解鎖（Linux secret-tool /
// Windows DPAPI）：預設關、首次解鎖後 UI 主動詢問、同意一次後
// 更新/重開免重輸。條目權限 ask=每次使用跳核准卡、allow=直接用。

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct VaultEntry {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) kind: String, // mcp | ntfy | telegram | media | oauth | generic
    pub value: String,
    pub permission: String, // ask | allow
    pub(crate) created_at: i64,
    pub(crate) updated_at: i64,
    pub(crate) last_used_at: i64,
}


#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct VaultData {
    pub(crate) entries: Vec<VaultEntry>,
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
    effects::write_bytes(&tmp, enc).map_err(|e| e.to_string())?;
    effects::move_path(&tmp, vault_path(home)).map_err(|e| e.to_string())
}

pub fn vault_unlock(home: &Path, passphrase: &str) -> Result<VaultData, String> {
    let content = effects::read_string(vault_path(home))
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
    pub(crate) fn remove(&mut self, name: &str) -> bool {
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

pub(crate) fn mask_value(v: &str) -> String {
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
        return effects::env_var(var)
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


// ---- OS keychain 自動解鎖（選配，需使用者同意一次）----
// Linux: secret-tool（libsecret，GNOME Keyring/KWallet secret service）
// Windows: DPAPI（ProtectedData，CurrentUser）經 PowerShell stdin 傳遞，
// 密文存 vault-key.dpapi。兩者都只存「主密碼」，不存條目本身。
// 條目名稱/檔名跨版本固定（不含版本號、不含 home 路徑），更新重開
// 讀的是同一條目；同意/停用/上次結果存 vault-autounlock.json
// （不含主密碼），讓失敗原因能顯示給使用者，不再安靜吞掉。
// 解鎖狀態本身只存記憶體：未啟用自動解鎖時，每次重開都要重輸
// 主密碼是預期行為，UI 必須在首次解鎖後主動詢問是否啟用。

/// Windows DPAPI 密文檔名（跨版本固定，勿改名，改名=舊條目失效）
pub const VAULT_DPAPI_FILE: &str = "vault-key.dpapi";
/// 自動解鎖狀態檔名（同意/停用/上次結果；不含主密碼）
pub const VAULT_AUTOUNLOCK_STATE_FILE: &str = "vault-autounlock.json";
/// Linux secret-tool 條目屬性（跨版本固定，勿改，改=舊條目失效）
pub const KEYCHAIN_ATTR_APPLICATION: &str = "meowse";
pub const KEYCHAIN_ATTR_KIND: &str = "vault-passphrase";

pub(crate) fn keychain_backend() -> &'static str {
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

pub(super) fn which(cmd: &str) -> Option<PathBuf> {
    let path = effects::env_var_os("PATH")?;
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
pub(crate) fn keychain_store_passphrase(home: &Path, passphrase: &str) -> Result<String, String> {
    let bin = which("secret-tool").ok_or_else(keychain_unavailable_reason_text)?;
    let mut child = effects::spawn_child(util::command_no_window(bin)
        .args(["store", "--label=Meowse Vault", "application", KEYCHAIN_ATTR_APPLICATION, "kind", KEYCHAIN_ATTR_KIND])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped()))
        .map_err(|e| e.to_string())?;
    child.stdin.take().unwrap().write_all(passphrase.as_bytes()).map_err(|e| e.to_string())?;
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(format!(
            "存入 OS keychain 失敗（secret-tool：{}）。下一步：確認桌面鑰匙圈（GNOME Keyring/KWallet）已解鎖後再按一次啟用；或維持每次手動輸入主密碼。",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    // 寫入後讀回驗證：避免「顯示已啟用、下次重開才發現讀不到」
    match keychain_load_passphrase_result(home) {
        Ok(Some(back)) if back == passphrase => {
            Ok("主密碼已存入 OS keychain（libsecret），下次啟動自動解鎖".into())
        }
        _ => Err("主密碼已寫入 OS keychain 但讀回驗證失敗，自動解鎖未啟用。下一步：確認鑰匙圈已解鎖後再試，或維持每次手動輸入主密碼。".into()),
    }
}

/// 讀保存的主密碼：Ok(None)=沒有條目（未啟用/已被清除）；
/// Err=後端出錯（找不到工具、鑰匙圈鎖定、DPAPI 解密失敗等），
/// 兩者必須分開，UI 才能白話說明，不能都當成「沒啟用」安靜跳過。
#[cfg(target_os = "linux")]
pub(crate) fn keychain_load_passphrase_result(_home: &Path) -> Result<Option<String>, String> {
    let bin = which("secret-tool").ok_or_else(keychain_unavailable_reason_text)?;
    let out = effects::command_output(util::command_no_window(bin)
        .args(["lookup", "application", KEYCHAIN_ATTR_APPLICATION, "kind", KEYCHAIN_ATTR_KIND]))
        .map_err(|e| format!("執行 secret-tool 失敗：{}", e))?;
    if !out.status.success() {
        // secret-tool 查無條目時 exit 非 0 且通常無 stderr；
        // 有 stderr 多半是 secret service 不可用/鑰匙圈鎖定。
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        if stderr.is_empty() {
            return Ok(None);
        }
        return Err(format!(
            "讀取 OS keychain 失敗（secret-tool：{}）。下一步：先解鎖桌面鑰匙圈（GNOME Keyring/KWallet）再重開 Meowse，或手動輸入主密碼解鎖後重新啟用自動解鎖。",
            stderr
        ));
    }
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if s.is_empty() { Ok(None) } else { Ok(Some(s)) }
}

#[cfg(target_os = "linux")]
pub(crate) fn keychain_clear_passphrase(_home: &Path) -> Result<String, String> {
    let bin = which("secret-tool").ok_or_else(keychain_unavailable_reason_text)?;
    let out = effects::command_output(util::command_no_window(bin)
        .args(["clear", "application", KEYCHAIN_ATTR_APPLICATION, "kind", KEYCHAIN_ATTR_KIND]))
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok("已清除 OS keychain 中的主密碼".into())
    } else {
        Err("清除 OS keychain 條目失敗（secret-tool clear）。下一步：解鎖桌面鑰匙圈後再按一次停用。".into())
    }
}


/// Windows DPAPI PowerShell 腳本（stdin 讀明文/base64，stdout 輸出結果；
/// 明文不進 argv、不進檔案）。公開供測試檢查腳本形狀。
#[allow(dead_code)] // Phase3 窄化後顯露：保留供平台/未來呼叫，行為不變
fn dpapi_script(protect: bool) -> String {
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
    let mut child = effects::spawn_child(util::command_no_window("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped()))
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
pub(crate) fn keychain_store_passphrase(home: &Path, passphrase: &str) -> Result<String, String> {
    let enc = run_powershell_stdin(&dpapi_script(true), passphrase).map_err(|e| format!(
        "用 Windows DPAPI 加密主密碼失敗（{}）。下一步：確認是以平常的 Windows 使用者帳號登入後再按一次啟用；或維持每次手動輸入主密碼。", e))?;
    effects::write_bytes(home.join(VAULT_DPAPI_FILE), enc.trim()).map_err(|e| e.to_string())?;
    // 寫入後讀回驗證：避免「顯示已啟用、下次重開才發現讀不到」
    match keychain_load_passphrase_result(home) {
        Ok(Some(back)) if back == passphrase => {
            Ok("主密碼已用 Windows DPAPI 加密保存（綁目前 Windows 使用者），下次啟動自動解鎖".into())
        }
        _ => Err("主密碼已用 DPAPI 保存但讀回驗證失敗，自動解鎖未啟用。下一步：確認以平常的 Windows 使用者帳號登入後再試，或維持每次手動輸入主密碼。".into()),
    }
}

#[cfg(windows)]
pub(crate) fn keychain_load_passphrase_result(home: &Path) -> Result<Option<String>, String> {
    let path = home.join(VAULT_DPAPI_FILE);
    if !path.is_file() {
        return Ok(None);
    }
    let enc = effects::read_string(&path)
        .map_err(|e| format!("讀取 DPAPI 保存檔失敗：{}", e))?;
    let s = run_powershell_stdin(&dpapi_script(false), enc.trim()).map_err(|_| {
        "Windows DPAPI 解密保存的主密碼失敗（常見原因：換了 Windows 使用者帳號或電腦、保存檔損壞）。下一步：手動輸入主密碼解鎖後，在設定＞資料按「重新啟用自動解鎖」修復。".to_string()
    })?;
    if s.is_empty() { Ok(None) } else { Ok(Some(s)) }
}

#[cfg(windows)]
pub(crate) fn keychain_clear_passphrase(home: &Path) -> Result<String, String> {
    let _ = effects::delete_file(home.join(VAULT_DPAPI_FILE));
    Ok("已清除 DPAPI 保存的主密碼".into())
}

#[cfg(not(any(target_os = "linux", windows)))]
pub(crate) fn keychain_store_passphrase(_home: &Path, _passphrase: &str) -> Result<String, String> {
    Err(keychain_unavailable_reason_text())
}

#[cfg(not(any(target_os = "linux", windows)))]
pub(crate) fn keychain_load_passphrase_result(_home: &Path) -> Result<Option<String>, String> {
    Err(keychain_unavailable_reason_text())
}

#[cfg(not(any(target_os = "linux", windows)))]
pub(crate) fn keychain_clear_passphrase(_home: &Path) -> Result<String, String> {
    Err(keychain_unavailable_reason_text())
}

/// keychain 後端是否可用（啟用前先講清楚，不等使用者按了才默默失敗）
pub fn keychain_available() -> bool {
    #[cfg(target_os = "linux")]
    {
        which("secret-tool").is_some()
    }
    #[cfg(windows)]
    {
        true
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        false
    }
}

/// 不可用時的白話原因＋下一步（可用時 None）
pub fn keychain_unavailable_reason() -> Option<String> {
    if keychain_available() {
        None
    } else {
        Some(keychain_unavailable_reason_text())
    }
}

fn keychain_unavailable_reason_text() -> String {
    #[cfg(target_os = "linux")]
    {
        "這台電腦找不到 secret-tool（libsecret），無法用 OS keychain 自動解鎖。下一步：安裝 libsecret-tools 並確認桌面鑰匙圈（GNOME Keyring/KWallet）可用，或維持每次重開手動輸入主密碼。".into()
    }
    #[cfg(not(target_os = "linux"))]
    {
        "此平台沒有 OS keychain 整合，無法自動解鎖。下一步：維持每次重開手動輸入主密碼（解鎖狀態只存記憶體，這是刻意的安全設計）。".into()
    }
}

/// 已保存條目是否存在（不讀內容）：Windows 看 DPAPI 檔；
/// Linux 不 lookup 就不知道（lookup 可能跳鑰匙圈解鎖框）回 None。
fn keychain_entry_present(home: &Path) -> Option<bool> {
    #[cfg(windows)]
    {
        Some(home.join(VAULT_DPAPI_FILE).is_file())
    }
    #[cfg(target_os = "linux")]
    {
        let _ = home;
        None
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        let _ = home;
        Some(false)
    }
}


// ---- 自動解鎖同意狀態與啟動嘗試 ----
// 狀態檔只記「使用者同意/拒絕/上次結果」，永不含主密碼。
// 沒有狀態檔但已有保存條目（舊版啟用、Windows DPAPI 檔還在）
// 視為已啟用：更新升級不該讓已啟用的人被重新詢問或失效。

#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct VaultAutoUnlockState {
    pub enabled: bool,
    /// 使用者選過「先不要/停用」：不再主動詢問（設定頁仍可啟用）
    pub declined: bool,
    /// unlocked | no-entry | stale-entry | backend-error | ""
    pub last_outcome: String,
    pub last_reason: String,
    pub updated_at: i64,
}

fn auto_unlock_state_path(home: &Path) -> PathBuf {
    home.join(VAULT_AUTOUNLOCK_STATE_FILE)
}

pub fn load_auto_unlock_state(home: &Path) -> VaultAutoUnlockState {
    let path = auto_unlock_state_path(home);
    if !path.is_file() {
        // 舊版相容：無狀態檔但保存條目還在 = 舊版已啟用
        let mut s = VaultAutoUnlockState::default();
        if keychain_entry_present(home) == Some(true) {
            s.enabled = true;
        }
        return s;
    }
    util::load_json_sidecar_or_default(&path)
}

fn save_auto_unlock_state(home: &Path, state: &VaultAutoUnlockState) {
    let mut s = state.clone();
    s.updated_at = util::now_ms();
    if let Ok(text) = serde_json::to_string_pretty(&s) {
        let _ = util::atomic_write(&auto_unlock_state_path(home), text.as_bytes());
    }
}

fn record_auto_unlock_outcome(home: &Path, outcome: &str, reason: &str) {
    let mut s = load_auto_unlock_state(home);
    s.last_outcome = outcome.to_string();
    s.last_reason = reason.to_string();
    save_auto_unlock_state(home, &s);
}

/// UI 狀態：設定頁顯示與「解鎖後要不要主動詢問」都看這份。
/// shouldPrompt 只在已解鎖（手上有主密碼可保存）、後端可用、
/// 未啟用且未拒絕過時成立；needsRepair 是已啟用但上次失敗。
pub fn auto_unlock_status_json(home: &Path, unlocked: bool) -> Value {
    let s = load_auto_unlock_state(home);
    let available = keychain_available();
    let failed = matches!(s.last_outcome.as_str(), "no-entry" | "stale-entry" | "backend-error");
    json!({
        "enabled": s.enabled,
        "declined": s.declined,
        "backend": keychain_backend(),
        "available": available,
        "unavailableReason": keychain_unavailable_reason(),
        "lastOutcome": s.last_outcome,
        "lastReason": s.last_reason,
        "shouldPrompt": vault_exists(home) && unlocked && available && !s.enabled && !s.declined,
        "needsRepair": s.enabled && failed,
    })
}

/// 啟用自動解鎖（store 可注入供測試；正式走 OS keychain/DPAPI）。
/// store 失敗就不標 enabled，錯誤白話回傳，不默默假裝成功。
pub fn auto_unlock_enable_with<F>(home: &Path, passphrase: &str, store: F) -> Result<String, String>
where
    F: FnOnce(&Path, &str) -> Result<String, String>,
{
    let msg = store(home, passphrase)?;
    let mut s = load_auto_unlock_state(home);
    s.enabled = true;
    s.declined = false;
    s.last_outcome = String::new();
    s.last_reason = String::new();
    save_auto_unlock_state(home, &s);
    Ok(msg)
}

pub fn auto_unlock_enable(home: &Path, passphrase: &str) -> Result<String, String> {
    auto_unlock_enable_with(home, passphrase, keychain_store_passphrase)
}

/// 停用：清保存條目＋記 declined（之後不再主動詢問，設定頁可再啟用）。
/// vault 是否解鎖不影響停用。
pub fn auto_unlock_disable_with<F>(home: &Path, clear: F) -> Result<String, String>
where
    F: FnOnce(&Path) -> Result<String, String>,
{
    let msg = clear(home)?;
    let mut s = load_auto_unlock_state(home);
    s.enabled = false;
    s.declined = true;
    s.last_outcome = String::new();
    s.last_reason = String::new();
    save_auto_unlock_state(home, &s);
    Ok(msg)
}

pub fn auto_unlock_disable(home: &Path) -> Result<String, String> {
    auto_unlock_disable_with(home, keychain_clear_passphrase)
}

/// 使用者在詢問對話框選「先不要」：只記 declined，不動保存條目。
/// 已啟用但上次失敗時選先不要 = 不再主動問修復（設定頁仍可修）。
pub fn auto_unlock_decline(home: &Path) {
    let mut s = load_auto_unlock_state(home);
    s.declined = true;
    save_auto_unlock_state(home, &s);
}

/// 改主密碼後刷新保存條目（舊版沒做：keychain 留舊密碼，
/// 下次重開自動解鎖安靜失敗）。未啟用回 None；刷新失敗記原因。
pub fn auto_unlock_refresh_with<F>(home: &Path, new_passphrase: &str, store: F) -> Option<Result<String, String>>
where
    F: FnOnce(&Path, &str) -> Result<String, String>,
{
    if !load_auto_unlock_state(home).enabled {
        return None;
    }
    Some(match store(home, new_passphrase) {
        Ok(msg) => {
            record_auto_unlock_outcome(home, "", "");
            Ok(msg)
        }
        Err(e) => {
            record_auto_unlock_outcome(home, "backend-error", &e);
            Err(e)
        }
    })
}

pub fn auto_unlock_refresh(home: &Path, new_passphrase: &str) -> Option<Result<String, String>> {
    auto_unlock_refresh_with(home, new_passphrase, keychain_store_passphrase)
}

#[derive(Clone, Debug, PartialEq)]
pub struct AutoUnlockOutcome {
    /// unlocked | not-enabled | no-vault | no-entry | stale-entry | backend-error
    pub code: String,
    /// 白話原因＋下一步（成功/未啟用時為空）；永不含主密碼
    pub reason: String,
}

/// 啟動時嘗試自動解鎖（load 可注入供測試模擬重開/條目失效）。
/// 未啟用時連 load 都不呼叫（Linux 不跳鑰匙圈框、Windows 不跑
/// PowerShell）；失敗把原因寫進狀態檔，設定頁/解鎖畫面看得到。
pub fn try_auto_unlock_with<F>(home: &Path, load: F) -> (AutoUnlockOutcome, Option<(String, VaultData)>)
where
    F: FnOnce(&Path) -> Result<Option<String>, String>,
{
    let outcome = |code: &str, reason: String| AutoUnlockOutcome { code: code.to_string(), reason };
    if !vault_exists(home) {
        return (outcome("no-vault", String::new()), None);
    }
    let state = load_auto_unlock_state(home);
    // 舊版相容：完全沒有狀態檔時（升級前就啟用、Linux 無法不讀
    // 條目就知道）照舊版行為探測一次；有條目就補記 enabled，
    // 沒條目就是從未啟用，等手動解鎖後 UI 詢問。有狀態檔且
    // 未啟用（拒絕/停用過）則連 load 都不呼叫。
    let legacy_probe = !state.enabled && !auto_unlock_state_path(home).is_file();
    if !state.enabled && !legacy_probe {
        return (outcome("not-enabled", String::new()), None);
    }
    match load(home) {
        Err(e) => {
            record_auto_unlock_outcome(home, "backend-error", &e);
            (outcome("backend-error", e), None)
        }
        Ok(None) if legacy_probe => (outcome("not-enabled", String::new()), None),
        Ok(None) => {
            let reason = "自動解鎖已啟用，但找不到保存的主密碼（可能被清除、換了電腦或 OS 帳號）。下一步：手動輸入主密碼解鎖後，在設定＞資料按「重新啟用自動解鎖」。".to_string();
            record_auto_unlock_outcome(home, "no-entry", &reason);
            (outcome("no-entry", reason), None)
        }
        Ok(Some(pass)) => {
            if legacy_probe {
                // 舊版已啟用：補記同意狀態，之後走正常路徑
                let mut s = load_auto_unlock_state(home);
                s.enabled = true;
                save_auto_unlock_state(home, &s);
            }
            match vault_unlock(home, &pass) {
                Ok(data) => {
                    record_auto_unlock_outcome(home, "unlocked", "");
                    (outcome("unlocked", String::new()), Some((pass, data)))
                }
                Err(_) => {
                    let reason = "保存的主密碼已失效（常見原因：改過主密碼、還原了舊備份）。下一步：手動輸入目前主密碼解鎖後，在設定＞資料按「重新啟用自動解鎖」修復。".to_string();
                    record_auto_unlock_outcome(home, "stale-entry", &reason);
                    (outcome("stale-entry", reason), None)
                }
            }
        }
    }
}

pub fn try_auto_unlock(home: &Path) -> (AutoUnlockOutcome, Option<(String, VaultData)>) {
    try_auto_unlock_with(home, keychain_load_passphrase_result)
}


// ============================ HTTP GET（OAuth discovery 用） ============================

pub(super) fn http_get_raw(url: &str, headers: &[(String, String)], timeout_secs: u64) -> Result<(u16, Vec<(String, String)>, Vec<u8>), String> {
    http_request_raw("GET", url, headers, &[], timeout_secs)
}

pub(crate) fn http_request_raw(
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
    let tcp = effects::tcp_connect_timeout(&addr, Duration::from_secs(timeout_secs))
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
        let ca_file = effects::env_var("MEOWSE_CA_FILE").ok().filter(|v| !v.trim().is_empty()).map(PathBuf::from);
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

pub(crate) fn decode_chunked_bytes(data: &[u8]) -> Vec<u8> {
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

pub(super) fn form_encode(pairs: &[(String, String)]) -> String {
    pairs.iter().map(|(k, v)| format!("{}={}", url_encode(k), url_encode(v))).collect::<Vec<_>>().join("&")
}

pub(super) fn parse_query(qs: &str) -> Vec<(String, String)> {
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
