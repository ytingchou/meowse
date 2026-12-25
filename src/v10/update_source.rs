// v0.24.3 更新來源改造：不再預設連 GitHub 找更新，自動檢查預設關閉。
// 來源由使用者自己設定：私人 GitLab / 私人 Azure DevOps / 自訂 manifest
// URL（內網靜態 JSON）。認證只走環境變數或加密憑證庫條目，設定檔只存
// 「引用名稱」，不存明文；錯誤訊息與 log 不印認證值，redirect 跨主機
// 自動剝除認證 header。所有網路副作用走 effects 閘門（tcp_connect_timeout）
// 與既有 OS TLS（mcp::connect_tls）。
#[allow(unused_imports)]
use super::*;

/// 更新設定（home/update.json）。enabled 只控制「每日自動檢查」；
/// 手動檢查/下載/套用是使用者當下動作，不受 enabled 影響，但必須先
/// 設定來源（source_kind != none 且欄位齊全），未設定時零網路請求。
#[derive(Clone, Debug)]
pub struct UpdateSettings {
    pub enabled: bool,
    /// none（未設定，預設）| gitlab | azure | manifest
    pub source_kind: String,
    /// gitlab/azure：服務基底位址；manifest：manifest JSON 完整 URL
    pub source_url: String,
    /// gitlab：群組/專案路徑；azure：專案名稱
    pub project: String,
    /// azure：repo 名稱（gitlab/manifest 不用）
    pub repo: String,
    /// tag 規則（glob，* 為萬用字元），預設 v*
    pub tag_pattern: String,
    /// repo 內執行檔路徑範本（{asset}/{tag}/{version} 可代入）
    pub asset_path: String,
    /// none | env（環境變數）| vault（加密憑證庫條目）
    pub auth_kind: String,
    /// 環境變數名稱或憑證庫條目名稱（只存名稱，不存值）
    pub auth_ref: String,
    pub last_check_ms: i64,
    pub last_latest: String,
    pub last_error: String,
    /// 更新模式三檔：notify（只通知，預設）| download | auto
    pub mode: String,
    pub downloaded_version: String,
    pub downloaded_at: i64,
    pub last_applied_version: String,
}

pub(crate) fn valid_update_mode(mode: &str) -> bool {
    ["notify", "download", "auto"].contains(&mode)
}

pub fn valid_source_kind(kind: &str) -> bool {
    ["none", "gitlab", "azure", "manifest"].contains(&kind)
}

pub fn valid_auth_kind(kind: &str) -> bool {
    ["none", "env", "vault"].contains(&kind)
}

impl Default for UpdateSettings {
    fn default() -> Self {
        UpdateSettings {
            // v0.24.3：預設關閉尋找更新版，且不預設任何來源位址；
            // 使用者自己在 設定＞一般 填私人 GitLab/Azure/manifest 後
            // 才可能連線（手動檢查，或另外開啟每日自動檢查）。
            enabled: false,
            source_kind: "none".into(),
            source_url: String::new(),
            project: String::new(),
            repo: String::new(),
            tag_pattern: "v*".into(),
            asset_path: "dist/{asset}".into(),
            auth_kind: "none".into(),
            auth_ref: String::new(),
            last_check_ms: 0,
            last_latest: String::new(),
            last_error: String::new(),
            mode: "notify".into(),
            downloaded_version: String::new(),
            downloaded_at: 0,
            last_applied_version: String::new(),
        }
    }
}

impl UpdateSettings {
    /// 來源是否已設定齊全（可連線）。未設定時呼叫端不得發任何請求。
    pub fn configured(&self) -> bool {
        if self.source_url.trim().is_empty() {
            return false;
        }
        match self.source_kind.as_str() {
            "gitlab" => !self.project.trim().is_empty(),
            "azure" => !self.project.trim().is_empty() && !self.repo.trim().is_empty(),
            "manifest" => true,
            _ => false,
        }
    }

    /// 白話來源標籤（UI/doctor/檢查結果顯示，不含認證）。
    pub fn source_label(&self) -> String {
        match self.source_kind.as_str() {
            "gitlab" => format!("私人 GitLab：{}/{}", self.source_url, self.project),
            "azure" => format!(
                "私人 Azure DevOps：{}/{}/{}",
                self.source_url, self.project, self.repo
            ),
            "manifest" => format!("自訂 manifest：{}", self.source_url),
            _ => "尚未設定更新來源".into(),
        }
    }

    /// 設定驗證（儲存與檢查前共用）。錯誤訊息附下一步。
    pub fn validate(&self) -> Result<(), String> {
        if !valid_source_kind(&self.source_kind) {
            return Err("更新來源只能是 none/gitlab/azure/manifest；請到 設定＞一般 重新選擇".into());
        }
        if !valid_auth_kind(&self.auth_kind) {
            return Err("認證方式只能是 none/env/vault；請到 設定＞一般 重新選擇".into());
        }
        if self.source_kind != "none" {
            validate_source_url(&self.source_url)?;
        }
        for (label, v) in [("專案路徑", &self.project), ("repo 名稱", &self.repo)] {
            if v.chars().any(|c| c.is_whitespace() || c.is_control()) {
                return Err(format!("{}不可含空白或控制字元，請修正後再儲存", label));
            }
        }
        if self.tag_pattern.trim().is_empty()
            || self.tag_pattern.chars().any(|c| c.is_whitespace() || c.is_control())
        {
            return Err("tag 規則不可為空或含空白（例如 v*）；請修正後再儲存".into());
        }
        if self.asset_path.starts_with('/')
            || self.asset_path.split('/').any(|seg| seg == "..")
        {
            return Err("repo 內執行檔路徑不可用絕對路徑或 ..（例如 dist/{asset}）".into());
        }
        match self.auth_kind.as_str() {
            "env" if !valid_env_name(&self.auth_ref) => {
                return Err("環境變數名稱不合法（英數與底線、不可數字開頭）；請填名稱本身，不要填值".into());
            }
            "vault" if !valid_vault_ref(&self.auth_ref) => {
                return Err("憑證庫條目名稱不合法（英數/-/_/.，1-64 字）；請填條目名稱，不要填值".into());
            }
            _ => {}
        }
        if self.enabled && !self.configured() {
            return Err("尚未設定更新來源，不能開啟每日自動檢查；下一步：先在 設定＞一般 填私人 GitLab/Azure/manifest 來源並儲存，再開啟自動檢查".into());
        }
        Ok(())
    }
}

fn validate_source_url(url: &str) -> Result<(), String> {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .ok_or("更新來源位址必須以 http:// 或 https:// 開頭（例如 https://gitlab.example.internal）")?;
    if url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("更新來源位址不可含空白，請修正後再儲存".into());
    }
    let authority = rest.split('/').next().unwrap_or("");
    if authority.is_empty() {
        return Err("更新來源位址缺主機名稱，請修正後再儲存".into());
    }
    if authority.contains('@') {
        return Err("更新來源位址不可內嵌帳號密碼；認證請改用環境變數或憑證庫條目".into());
    }
    Ok(())
}

fn valid_env_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && name.chars().next().map(|c| c.is_ascii_alphabetic() || c == '_').unwrap_or(false)
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn valid_vault_ref(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// 載入更新設定。舊版（v0.24.2 以前）update.json 沒有 sourceKind：
/// 視為未設定來源並強制關閉自動檢查——舊預設指向 GitHub，使用者已
/// 要求拿掉且預設關閉；舊 repo/apiBase 不沿用（語意不同），下次儲存
/// 時以新格式寫回。last*/downloaded 等狀態保留。
pub fn load_update_settings(home: &Path) -> UpdateSettings {
    let mut s = UpdateSettings::default();
    if let Some(text) = util::cached_file_text(&home.join("update.json")) {
        if let Ok(v) = serde_json::from_str::<Value>(&text) {
            load_update_fields(&mut s, &v);
        }
    }
    // 環境變數覆寫來源（公司部署/測試用；不寫回檔案、不開自動檢查）
    for (var, slot) in [
        ("MEOWSE_UPDATE_SOURCE_KIND", &mut s.source_kind),
        ("MEOWSE_UPDATE_SOURCE_URL", &mut s.source_url),
        ("MEOWSE_UPDATE_PROJECT", &mut s.project),
        ("MEOWSE_UPDATE_REPO", &mut s.repo),
    ] {
        if let Ok(val) = effects::env_var(var) {
            if !val.trim().is_empty() {
                *slot = val.trim().trim_end_matches('/').to_string();
            }
        }
    }
    if !valid_source_kind(&s.source_kind) {
        s.source_kind = "none".into();
        s.enabled = false;
    }
    s
}

fn load_update_fields(s: &mut UpdateSettings, v: &Value) {
    let legacy = v.get("sourceKind").is_none();
    if legacy {
        s.enabled = false;
        s.source_kind = "none".into();
    } else {
        if let Some(b) = v["enabled"].as_bool() {
            s.enabled = b;
        }
        if let Some(k) = v["sourceKind"].as_str() {
            s.source_kind = k.trim().into();
        }
        if let Some(u) = v["sourceUrl"].as_str() {
            s.source_url = u.trim().trim_end_matches('/').into();
        }
        if let Some(p) = v["project"].as_str() {
            s.project = p.trim().trim_matches('/').into();
        }
        if let Some(r) = v["repo"].as_str() {
            s.repo = r.trim().trim_matches('/').into();
        }
        if let Some(t) = v["tagPattern"].as_str() {
            if !t.trim().is_empty() {
                s.tag_pattern = t.trim().into();
            }
        }
        if let Some(a) = v["assetPath"].as_str() {
            if !a.trim().is_empty() {
                s.asset_path = a.trim().trim_start_matches('/').into();
            }
        }
        if let Some(k) = v["authKind"].as_str() {
            if valid_auth_kind(k.trim()) {
                s.auth_kind = k.trim().into();
            }
        }
        if let Some(r) = v["authRef"].as_str() {
            s.auth_ref = r.trim().into();
        }
    }
    s.last_check_ms = v["lastCheckMs"].as_i64().unwrap_or(0);
    s.last_latest = v["lastLatest"].as_str().unwrap_or("").into();
    s.last_error = v["lastError"].as_str().unwrap_or("").into();
    if let Some(m) = v["mode"].as_str() {
        if valid_update_mode(m) {
            s.mode = m.into();
        }
    }
    s.downloaded_version = v["downloadedVersion"].as_str().unwrap_or("").into();
    s.downloaded_at = v["downloadedAt"].as_i64().unwrap_or(0);
    s.last_applied_version = v["lastAppliedVersion"].as_str().unwrap_or("").into();
}

pub(crate) fn save_update_settings(home: &Path, s: &UpdateSettings) -> Result<(), String> {
    let v = json!({"enabled": s.enabled, "sourceKind": s.source_kind,
        "sourceUrl": s.source_url, "project": s.project, "repo": s.repo,
        "tagPattern": s.tag_pattern, "assetPath": s.asset_path,
        "authKind": s.auth_kind, "authRef": s.auth_ref,
        "lastCheckMs": s.last_check_ms, "lastLatest": s.last_latest,
        "lastError": s.last_error, "mode": s.mode,
        "downloadedVersion": s.downloaded_version, "downloadedAt": s.downloaded_at,
        "lastAppliedVersion": s.last_applied_version});
    util::atomic_write(
        &home.join("update.json"),
        serde_json::to_string_pretty(&v).unwrap().as_bytes(),
    )
    .map_err(|e| e.to_string())
}

/// 版本比較：回 -1/0/1（a<b / a==b / a>b）。容忍 v 前綴與 -suffix。
pub fn compare_versions(a: &str, b: &str) -> i32 {
    let parse = |s: &str| -> Vec<u64> {
        s.trim()
            .trim_start_matches('v')
            .split('-')
            .next()
            .unwrap_or("")
            .split('.')
            .map(|p| {
                p.chars()
                    .take_while(|c| c.is_ascii_digit())
                    .collect::<String>()
                    .parse::<u64>()
                    .unwrap_or(0)
            })
            .collect()
    };
    let (pa, pb) = (parse(a), parse(b));
    for i in 0..pa.len().max(pb.len()) {
        let (x, y) = (pa.get(i).copied().unwrap_or(0), pb.get(i).copied().unwrap_or(0));
        if x != y {
            return if x < y { -1 } else { 1 };
        }
    }
    0
}

/// 本平台執行檔檔名（與 dist/ 命名一致）。
pub fn platform_asset_name() -> &'static str {
    if cfg!(windows) {
        "meowse-windows-x86_64.exe"
    } else {
        "meowse-linux-x86_64"
    }
}

/// tag 是否符合規則（glob，* 萬用；無 * 則精確比對）。
pub fn tag_matches(pattern: &str, tag: &str) -> bool {
    if !pattern.contains('*') {
        return pattern == tag;
    }
    let parts: Vec<&str> = pattern.split('*').collect();
    let mut pos = 0usize;
    for (i, part) in parts.iter().enumerate() {
        if part.is_empty() {
            continue;
        }
        if i == 0 {
            if !tag.starts_with(part) {
                return false;
            }
            pos = part.len();
        } else if i == parts.len() - 1 {
            return tag[pos..].ends_with(part) && tag.len() - part.len() >= pos;
        } else {
            match tag[pos..].find(part) {
                Some(off) => pos += off + part.len(),
                None => return false,
            }
        }
    }
    true
}

/// 從 tag 取版本字串：找第一段數字開頭的點分版本（v1.2.3 / release-1.2.3）。
fn version_from_tag(tag: &str) -> String {
    let start = tag.find(|c: char| c.is_ascii_digit()).unwrap_or(tag.len());
    tag[start..]
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect::<String>()
        .trim_matches('.')
        .to_string()
}

/// 在 tag 清單挑符合規則的最高版本，回 (tag, version)。
fn pick_latest_tag<'a>(tags: &[&'a str], pattern: &str) -> Option<(&'a str, String)> {
    let mut best: Option<(&str, String)> = None;
    for tag in tags {
        if !tag_matches(pattern, tag) {
            continue;
        }
        let ver = version_from_tag(tag);
        if ver.is_empty() {
            continue;
        }
        let better = match &best {
            None => true,
            Some((_, bv)) => compare_versions(bv, &ver) < 0,
        };
        if better {
            best = Some((tag, ver));
        }
    }
    best
}

/// URL 路徑段編碼（專案路徑的 / 編成 %2F，GitLab API 需要）。
pub fn url_encode_segment(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

fn fill_asset_path(template: &str, asset: &str, tag: &str, version: &str) -> String {
    template
        .replace("{asset}", asset)
        .replace("{tag}", tag)
        .replace("{version}", version)
}

/// assetPath 同目錄的 SHA256SUMS.txt 路徑。
fn sums_sibling(asset_path: &str) -> String {
    match asset_path.rfind('/') {
        Some(i) => format!("{}/SHA256SUMS.txt", &asset_path[..i]),
        None => "SHA256SUMS.txt".into(),
    }
}

/// 認證 header 組裝。env 讀環境變數；vault 由呼叫端（app 層解鎖後）
/// 傳入值。值只進 header，不進 log/錯誤/回傳 JSON。
pub fn auth_headers(
    settings: &UpdateSettings,
    vault_value: Option<&str>,
) -> Result<Vec<(String, String)>, String> {
    let value = match settings.auth_kind.as_str() {
        "none" => return Ok(Vec::new()),
        "env" => effects::env_var(&settings.auth_ref)
            .ok()
            .filter(|v| !v.trim().is_empty())
            .ok_or_else(|| {
                format!(
                    "環境變數 {} 未設定或為空；下一步：在啟動 Meowse 的環境設定該變數後重啟，或到 設定＞一般 改認證方式",
                    settings.auth_ref
                )
            })?,
        "vault" => vault_value
            .filter(|v| !v.is_empty())
            .ok_or_else(|| {
                format!(
                    "憑證庫未解鎖或找不到條目「{}」；下一步：到 設定＞資料 解鎖憑證庫並確認條目存在，再檢查更新",
                    settings.auth_ref
                )
            })?
            .to_string(),
        _ => return Err("認證方式不合法；請到 設定＞一般 重新選擇".into()),
    };
    Ok(match settings.source_kind.as_str() {
        "gitlab" => vec![("PRIVATE-TOKEN".to_string(), value)],
        "azure" => vec![(
            "Authorization".to_string(),
            format!("Basic {}", b64_encode(format!(":{}", value).as_bytes())),
        )],
        _ => vec![("Authorization".to_string(), format!("Bearer {}", value))],
    })
}

fn b64_encode(data: &[u8]) -> String {
    const TABLE: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(TABLE[(n >> 18) as usize & 63] as char);
        out.push(TABLE[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { TABLE[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { TABLE[n as usize & 63] as char } else { '=' });
    }
    out
}

fn result_json(
    settings: &UpdateSettings,
    current: &str,
    tag: &str,
    latest: &str,
    asset_url: String,
    asset_size: i64,
    checksums_url: String,
    sha256: String,
    html_url: String,
    published_at: String,
    notes: String,
) -> Value {
    json!({
        "current": current,
        "latest": latest,
        "tag": tag,
        "updateAvailable": compare_versions(current, latest) < 0,
        "assetName": platform_asset_name(),
        "assetUrl": asset_url,
        "assetSize": asset_size,
        "checksumsUrl": checksums_url,
        "sha256": sha256,
        "htmlUrl": html_url,
        "publishedAt": published_at,
        "notes": notes.chars().take(2000).collect::<String>(),
        "sourceKind": settings.source_kind,
        "sourceLabel": settings.source_label(),
    })
}

/// 檢查更新（手動與每日自動共用）：未設定來源直接回引導錯誤、零請求。
/// vault_value 只在 auth_kind=vault 時由 app 層傳入。
pub fn check_update(
    settings: &UpdateSettings,
    current: &str,
    vault_value: Option<&str>,
) -> Result<Value, String> {
    if !settings.configured() {
        return Err("尚未設定更新來源，不會連線檢查；下一步：到 設定＞一般 填私人 GitLab、私人 Azure DevOps 或自訂 manifest 位址並儲存，再按檢查更新".into());
    }
    settings.validate()?;
    let headers = auth_headers(settings, vault_value)?;
    match settings.source_kind.as_str() {
        "gitlab" => check_gitlab(settings, current, &headers),
        "azure" => check_azure(settings, current, &headers),
        "manifest" => check_manifest(settings, current, &headers),
        _ => Err("尚未設定更新來源；下一步：到 設定＞一般 設定來源".into()),
    }
}

fn gitlab_file_url(settings: &UpdateSettings, path: &str, tag: &str) -> String {
    format!(
        "{}/api/v4/projects/{}/repository/files/{}/raw?ref={}",
        settings.source_url,
        url_encode_segment(&settings.project),
        url_encode_segment(path),
        url_encode_segment(tag)
    )
}

fn check_gitlab(
    settings: &UpdateSettings,
    current: &str,
    headers: &[(String, String)],
) -> Result<Value, String> {
    let base = format!(
        "{}/api/v4/projects/{}",
        settings.source_url,
        url_encode_segment(&settings.project)
    );
    let (_s, body) = http_get_bytes_auth(&format!("{}/releases?per_page=20", base), headers)?;
    let v: Value = serde_json::from_slice(&body)
        .map_err(|e| format!("GitLab releases 回應不是 JSON：{}；下一步：確認位址是 GitLab 服務基底（不是專案頁面）", e))?;
    let releases = v.as_array().cloned().unwrap_or_default();
    let tags: Vec<&str> = releases
        .iter()
        .filter_map(|r| r["tag_name"].as_str())
        .collect();
    if let Some((tag, latest)) = pick_latest_tag(&tags, &settings.tag_pattern) {
        let rel = releases
            .iter()
            .find(|r| r["tag_name"].as_str() == Some(tag))
            .cloned()
            .unwrap_or(json!({}));
        return Ok(parse_gitlab_release(settings, current, &rel, tag, &latest));
    }
    // 沒有 release：退回 tags 清單，執行檔走 repo 內 assetPath
    let (_s, body) = http_get_bytes_auth(
        &format!("{}/repository/tags?per_page=100", base),
        headers,
    )?;
    let v: Value = serde_json::from_slice(&body)
        .map_err(|e| format!("GitLab tags 回應不是 JSON：{}", e))?;
    let tag_list = v.as_array().cloned().unwrap_or_default();
    let names: Vec<&str> = tag_list.iter().filter_map(|t| t["name"].as_str()).collect();
    let (tag, latest) = pick_latest_tag(&names, &settings.tag_pattern).ok_or_else(|| {
        format!(
            "GitLab 專案 {} 找不到符合 tag 規則「{}」的 release/tag；下一步：確認已打版本 tag，或調整 tag 規則",
            settings.project, settings.tag_pattern
        )
    })?;
    let asset_path = fill_asset_path(&settings.asset_path, platform_asset_name(), tag, &latest);
    Ok(result_json(
        settings,
        current,
        tag,
        &latest,
        gitlab_file_url(settings, &asset_path, tag),
        0,
        gitlab_file_url(settings, &sums_sibling(&asset_path), tag),
        String::new(),
        format!("{}/{}/-/tags/{}", settings.source_url, settings.project, tag),
        String::new(),
        String::new(),
    ))
}

/// 解析 GitLab release 物件：assets.links 挑本平台檔與 SHA256SUMS.txt；
/// 沒有 link 時退回 repo 內 assetPath 原始檔。
pub fn parse_gitlab_release(
    settings: &UpdateSettings,
    current: &str,
    rel: &Value,
    tag: &str,
    latest: &str,
) -> Value {
    let asset_name = platform_asset_name();
    let mut asset_url = String::new();
    let mut checksums_url = String::new();
    if let Some(links) = rel["assets"]["links"].as_array() {
        for l in links {
            let name = l["name"].as_str().unwrap_or("");
            let url = l["url"].as_str().unwrap_or("");
            if name == asset_name {
                asset_url = url.into();
            }
            if name == "SHA256SUMS.txt" {
                checksums_url = url.into();
            }
        }
    }
    if asset_url.is_empty() {
        let asset_path = fill_asset_path(&settings.asset_path, asset_name, tag, latest);
        asset_url = gitlab_file_url(settings, &asset_path, tag);
        if checksums_url.is_empty() {
            checksums_url = gitlab_file_url(settings, &sums_sibling(&asset_path), tag);
        }
    }
    result_json(
        settings,
        current,
        tag,
        latest,
        asset_url,
        0,
        checksums_url,
        String::new(),
        format!("{}/{}/-/releases/{}", settings.source_url, settings.project, tag),
        rel["released_at"].as_str().unwrap_or("").into(),
        rel["description"].as_str().unwrap_or("").into(),
    )
}

fn azure_item_url(settings: &UpdateSettings, path: &str, tag: &str) -> String {
    format!(
        "{}/{}/_apis/git/repositories/{}/items?path={}&versionDescriptor.version={}&versionDescriptor.versionType=tag&download=true&api-version=7.1",
        settings.source_url,
        url_encode_segment(&settings.project),
        url_encode_segment(&settings.repo),
        url_encode_segment(&format!("/{}", path.trim_start_matches('/'))),
        url_encode_segment(tag)
    )
}

/// 解析 Azure DevOps refs 回應（tags），挑最高版本。
pub fn parse_azure_tags(
    settings: &UpdateSettings,
    current: &str,
    v: &Value,
) -> Result<Value, String> {
    let items = v["value"].as_array().cloned().unwrap_or_default();
    let names: Vec<String> = items
        .iter()
        .filter_map(|i| i["name"].as_str())
        .map(|n| n.trim_start_matches("refs/tags/").to_string())
        .collect();
    let refs: Vec<&str> = names.iter().map(|s| s.as_str()).collect();
    let (tag, latest) = pick_latest_tag(&refs, &settings.tag_pattern).ok_or_else(|| {
        format!(
            "Azure repo {}/{} 找不到符合 tag 規則「{}」的 tag；下一步：確認已打版本 tag 且執行檔已放進 repo 的 {}，或調整 tag 規則",
            settings.project, settings.repo, settings.tag_pattern, settings.asset_path
        )
    })?;
    let asset_path = fill_asset_path(&settings.asset_path, platform_asset_name(), tag, &latest);
    Ok(result_json(
        settings,
        current,
        tag,
        &latest,
        azure_item_url(settings, &asset_path, tag),
        0,
        azure_item_url(settings, &sums_sibling(&asset_path), tag),
        String::new(),
        format!(
            "{}/{}/_git/{}?version=GT{}",
            settings.source_url, settings.project, settings.repo, tag
        ),
        String::new(),
        String::new(),
    ))
}

fn check_azure(
    settings: &UpdateSettings,
    current: &str,
    headers: &[(String, String)],
) -> Result<Value, String> {
    let url = format!(
        "{}/{}/_apis/git/repositories/{}/refs?filter=tags/&api-version=7.1",
        settings.source_url,
        url_encode_segment(&settings.project),
        url_encode_segment(&settings.repo)
    );
    let (_s, body) = http_get_bytes_auth(&url, headers)?;
    let v: Value = serde_json::from_slice(&body).map_err(|e| {
        format!(
            "Azure DevOps 回應不是 JSON：{}；下一步：確認位址是組織/collection 基底（例如 https://azure.example.internal/DefaultCollection），專案與 repo 名稱正確",
            e
        )
    })?;
    parse_azure_tags(settings, current, &v)
}

/// 相對 URL 以 manifest 位址為基準解析。
fn resolve_relative(base_url: &str, maybe_relative: &str) -> String {
    if maybe_relative.starts_with("http://") || maybe_relative.starts_with("https://") {
        return maybe_relative.to_string();
    }
    if let Some(path) = maybe_relative.strip_prefix('/') {
        let origin = base_url
            .splitn(2, "://")
            .collect::<Vec<_>>();
        if origin.len() == 2 {
            let authority = origin[1].split('/').next().unwrap_or("");
            return format!("{}://{}/{}", origin[0], authority, path);
        }
        return maybe_relative.to_string();
    }
    match base_url.rfind('/') {
        Some(i) => format!("{}/{}", &base_url[..i], maybe_relative),
        None => maybe_relative.to_string(),
    }
}

/// 解析自訂 manifest JSON。格式（欄位擇一即可）：
/// {version|latest|tag, assets:[{name,url,sha256,size}], assetUrl,
///  sha256, checksumsUrl, notes, publishedAt, htmlUrl}；URL 可相對。
pub fn parse_manifest(
    settings: &UpdateSettings,
    current: &str,
    v: &Value,
) -> Result<Value, String> {
    let tag = ["tag", "tag_name", "version", "latest"]
        .iter()
        .find_map(|k| v[*k].as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if tag.is_empty() {
        return Err("manifest 缺 version/tag 欄位；下一步：確認 manifest JSON 格式（見 docs/update-source.zh-TW.md）".into());
    }
    let latest = version_from_tag(&tag);
    if latest.is_empty() {
        return Err(format!("manifest 版本「{}」看不懂；下一步：改成像 1.2.3 或 v1.2.3", tag));
    }
    let asset_name = platform_asset_name();
    let mut asset_url = String::new();
    let mut asset_size = 0i64;
    let mut sha256 = v["sha256"].as_str().unwrap_or("").trim().to_lowercase();
    if let Some(assets) = v["assets"].as_array() {
        for a in assets {
            if a["name"].as_str() == Some(asset_name) {
                asset_url = a["url"]
                    .as_str()
                    .or_else(|| a["downloadUrl"].as_str())
                    .unwrap_or("")
                    .into();
                asset_size = a["size"].as_i64().unwrap_or(0);
                if let Some(s) = a["sha256"].as_str() {
                    sha256 = s.trim().to_lowercase();
                }
            }
        }
    }
    if asset_url.is_empty() {
        asset_url = v["assetUrl"]
            .as_str()
            .or_else(|| v["downloadUrl"].as_str())
            .or_else(|| v["url"].as_str())
            .unwrap_or("")
            .into();
    }
    let checksums_url = v["checksumsUrl"].as_str().unwrap_or("");
    Ok(result_json(
        settings,
        current,
        &tag,
        &latest,
        if asset_url.is_empty() {
            String::new()
        } else {
            resolve_relative(&settings.source_url, &asset_url)
        },
        asset_size,
        if checksums_url.is_empty() {
            String::new()
        } else {
            resolve_relative(&settings.source_url, checksums_url)
        },
        sha256,
        v["htmlUrl"].as_str().unwrap_or("").into(),
        v["publishedAt"].as_str().unwrap_or("").into(),
        v["notes"]
            .as_str()
            .or_else(|| v["description"].as_str())
            .unwrap_or("")
            .into(),
    ))
}

fn check_manifest(
    settings: &UpdateSettings,
    current: &str,
    headers: &[(String, String)],
) -> Result<Value, String> {
    let (_s, body) = http_get_bytes_auth(&settings.source_url, headers)?;
    let v: Value = serde_json::from_slice(&body).map_err(|e| {
        format!(
            "manifest 回應不是 JSON：{}；下一步：確認位址指向 manifest JSON 檔本身",
            e
        )
    })?;
    parse_manifest(settings, current, &v)
}

/// 從 SHA256SUMS.txt 內容找某檔的 sha256（格式：<hex>  <檔名>）。
pub fn checksum_for(sums_text: &str, file_name: &str) -> Option<String> {
    for line in sums_text.lines() {
        let mut parts = line.split_whitespace();
        let (Some(hex), Some(name)) = (parts.next(), parts.next()) else { continue };
        let name = name.trim_start_matches('*');
        let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
        if base == file_name && hex.len() == 64 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
            return Some(hex.to_lowercase());
        }
    }
    None
}
