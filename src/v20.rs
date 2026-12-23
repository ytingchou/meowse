//! Meowse v0.20 分享包核心邏輯（純函式，serde_json::Value 進出，不碰檔案系統）。
//!
//! 涵蓋：連接器（MCP server）分享包匯出/匯入預覽/套用憑證、通用密鑰掃描
//! 攔截、診斷去敏、設定同步白名單、bot 範本包驗證。整合端負責 API/UI 與
//! 把使用者填的憑證值存進憑證庫；本模組永遠不回傳、不保留密鑰明文，
//! 設定中只留 vault:<名稱> 引用。
//!
//! 安全原則：
//! - 匯出走白名單欄位，未知欄位一律不進包（列入 removedFields 註記）。
//! - env/header 的引用（$VAR、vault:名稱，含 "Bearer vault:名稱" 嵌入形式）
//!   與明文實值都轉成 credentialFields，接收端自己填、自己存憑證庫。
//! - 匯出後必跑 secret_scan，有命中直接 Err 攔截，不產生半成品包。
//! - 匯入預覽與 bot 預覽只回摘要與鍵名，不回任何值。

use serde_json::{json, Map, Value};

// ---------------------------------------------------------------------------
// 共用小工具
// ---------------------------------------------------------------------------

fn compact_key(key: &str) -> String {
    key.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// 鍵名是否疑似敏感。保守判定，但排除已知非密鑰欄位
/// （oauth 開關/client id/scope、clientCert 路徑、author、token 統計數等）。
pub fn sensitive_key(key: &str) -> bool {
    let k = compact_key(key);
    if k.is_empty() {
        return false;
    }
    // 已知非密鑰欄位
    const EXEMPT: &[&str] = &[
        "oauth",
        "oauthclientid",
        "oauthscope",
        "clientcert",
        "cafile",
        "author",
        "authors",
        "authority",
        "credentialfields",
        "suggestedvaultname",
        "removedfields",
        "browsercredentialfill",
        "tokens",
        "tokencount",
        "tokenusage",
        "monkey",
        "hotkey",
        "keyboard",
        "keybinding",
        "keybindings",
        "keyword",
        "keywords",
    ];
    if EXEMPT.contains(&k.as_str()) {
        return false;
    }
    // oauth* 除非同時帶 secret/token/password 字樣，視為非密鑰設定
    if k.starts_with("oauth")
        && !k.contains("secret")
        && !k.contains("token")
        && !k.contains("password")
    {
        return false;
    }
    const NEEDLES: &[&str] = &[
        "password",
        "passwd",
        "passphrase",
        "secret",
        "token",
        "apikey",
        "credential",
        "private",
        "authorization",
        "cookie",
        "sessionid",
        "bearer",
        "signature",
        "accesskey",
        "encryptionkey",
        "signingkey",
    ];
    if NEEDLES.iter().any(|n| k.contains(n)) {
        return true;
    }
    if k.contains("auth") {
        return true;
    }
    if k == "pwd" || k.ends_with("pwd") {
        return true;
    }
    // *Key 結尾（clientKey、X-Api-Key、sessionKey…）；單獨的 "key" 不算
    // （credentialFields 的 key 欄位是鍵名本身，不是密鑰）
    if k.len() > 3 && k.ends_with("key") {
        return true;
    }
    false
}

fn is_placeholder(v: &str) -> bool {
    let t = v.trim();
    if t.is_empty() {
        return true;
    }
    let lower = t.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "allow" | "ask" | "deny" | "true" | "false" | "off" | "on" | "yes" | "no"
            | "example" | "placeholder" | "changeme" | "[已移除]"
    ) {
        return true;
    }
    if t.chars().all(|c| c == '•' || c == '*') {
        return true;
    }
    if t.starts_with('<') && t.ends_with('>') {
        return true;
    }
    if lower.starts_with("your-") || lower.starts_with("your_") {
        return true;
    }
    if t.contains("請填") || t.contains("請輸入") {
        return true;
    }
    false
}

fn valid_ref_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

fn valid_var_name(s: &str) -> bool {
    !s.is_empty()
        && s.chars().next().map(|c| c.is_ascii_alphabetic() || c == '_').unwrap_or(false)
        && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// 解析「純引用」值：$VAR、${VAR}、vault:名稱，以及帶前綴的形式
/// （如 Bearer 後接引用）。回傳 (prefix, 引用種類, 引用名稱)。
/// prefix 含結尾空白（如 "Bearer "），無前綴時為空字串。
fn parse_reference(value: &str) -> Option<(String, &'static str, String)> {
    let t = value.trim();
    // 直接引用
    if let Some(name) = t.strip_prefix("vault:") {
        if valid_ref_name(name) {
            return Some((String::new(), "vault", name.to_string()));
        }
        return None;
    }
    if let Some(rest) = t.strip_prefix("${") {
        if let Some(name) = rest.strip_suffix('}') {
            if valid_var_name(name) {
                return Some((String::new(), "env", name.to_string()));
            }
        }
        return None;
    }
    if let Some(name) = t.strip_prefix('$') {
        if valid_var_name(name) {
            return Some((String::new(), "env", name.to_string()));
        }
        return None;
    }
    // 前綴 + 引用：前綴只能是英文字母與空白（如 Bearer / Token / Basic 不適用，
    // Basic 後接的是編碼實值而非引用，仍允許引用形式以便轉換）
    if let Some(idx) = t.rfind(' ') {
        let (prefix, rest) = t.split_at(idx + 1);
        let prefix_trim = prefix.trim();
        if !prefix_trim.is_empty()
            && prefix_trim.chars().all(|c| c.is_ascii_alphabetic() || c == ' ')
        {
            if let Some((_, kind, name)) = parse_reference(rest) {
                return Some((prefix.to_string(), kind, name));
            }
        }
    }
    None
}

fn is_reference(value: &str) -> bool {
    parse_reference(value).is_some()
}

/// 值本身是否形似密鑰（不看鍵名）：PEM 私鑰標頭、Bearer/Basic 後接實值、
/// 常見前綴、JWT、URL 內嵌帳密、文字中的敏感賦值、長隨機字串。
pub fn value_looks_secret(value: &str) -> bool {
    let t = value.trim();
    if t.is_empty() || is_placeholder(t) || is_reference(t) {
        return false;
    }
    // PEM 私鑰區塊（字串執行期組裝，避免原始碼出現完整標頭字面量）
    let pem_word = ["PRIV", "ATE KEY"].concat();
    if t.contains("BEGIN ") && t.contains(&pem_word) {
        return true;
    }
    // Bearer / Basic 後接實值（引用形式已在上方排除）
    let lower = t.to_ascii_lowercase();
    for scheme in ["bearer ", "basic "] {
        let mut from = 0;
        while let Some(pos) = lower[from..].find(scheme) {
            let rest = t[from + pos + scheme.len()..].trim_start();
            if !rest.starts_with('$') && !rest.starts_with("vault:") {
                let n = rest
                    .chars()
                    .take_while(|c| {
                        c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '+' | '/' | '=')
                    })
                    .count();
                if n >= 8 {
                    return true;
                }
            }
            from += pos + scheme.len();
        }
    }
    // 常見前綴模式（前綴字串執行期組裝）
    let prefixes: Vec<String> = [
        ["s", "k", "-"].concat(),
        ["s", "k", "_", "live", "_"].concat(),
        ["r", "k", "_", "live", "_"].concat(),
        ["g", "h", "p", "_"].concat(),
        ["g", "h", "o", "_"].concat(),
        ["g", "h", "u", "_"].concat(),
        ["g", "h", "s", "_"].concat(),
        ["g", "h", "r", "_"].concat(),
        ["git", "hub", "_", "pat", "_"].concat(),
        ["x", "o", "x", "b", "-"].concat(),
        ["x", "o", "x", "p", "-"].concat(),
        ["x", "o", "x", "a", "-"].concat(),
        ["A", "I", "z", "a"].concat(),
        ["g", "l", "pat", "-"].concat(),
    ]
    .to_vec();
    let bytes = t.as_bytes();
    for pre in &prefixes {
        let mut from = 0;
        while let Some(pos) = t[from..].find(pre.as_str()) {
            let at = from + pos;
            let boundary_ok = at == 0 || {
                let c = bytes[at - 1] as char;
                !c.is_ascii_alphanumeric() && c != '_'
            };
            let tail = t[at + pre.len()..]
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
                .count();
            if boundary_ok && tail >= 12 {
                return true;
            }
            from = at + pre.len();
        }
    }
    // AWS access key id 形狀
    let aws = ["A", "K", "I", "A"].concat();
    let mut from = 0;
    while let Some(pos) = t[from..].find(aws.as_str()) {
        let at = from + pos;
        let n = t[at + aws.len()..]
            .chars()
            .take_while(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
            .count();
        if n >= 16 {
            return true;
        }
        from = at + aws.len();
    }
    // URL 內嵌帳密 scheme://user:pass@
    if let Some(scheme_end) = t.find("://") {
        let after = &t[scheme_end + 3..];
        let authority = after.split(['/', '?', '#']).next().unwrap_or("");
        if let Some(at) = authority.rfind('@') {
            let userinfo = &authority[..at];
            if let Some(colon) = userinfo.find(':') {
                let pw = &userinfo[colon + 1..];
                if !pw.is_empty() && !pw.starts_with('$') {
                    return true;
                }
            }
        }
    }
    // 文字中的敏感賦值（如 --api-key=實值、query 的 token=實值）
    if assignment_looks_secret(t) {
        return true;
    }
    // JWT 形狀與長隨機字串：逐段檢查
    for seg in t.split(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ',' | ';' | '(' | ')' | '[' | ']' | '{' | '}' | '<' | '>')) {
        let seg = seg.trim_matches(|c: char| matches!(c, '.' | ':' | '|' ));
        if seg.len() < 20 || seg.contains("://") {
            continue;
        }
        if is_jwt_shape(seg) || is_long_random(seg) {
            return true;
        }
    }
    false
}

fn assignment_looks_secret(t: &str) -> bool {
    let lower = t.to_ascii_lowercase();
    const WORDS: &[&str] = &[
        "password", "passwd", "passphrase", "secret", "token", "api-key", "api_key",
        "apikey", "access-key", "access_key", "private-key", "private_key",
        "client-secret", "client_secret", "authorization",
    ];
    for word in WORDS {
        let mut from = 0;
        while let Some(pos) = lower[from..].find(word) {
            let at = from + pos;
            let rest = &t[at + word.len()..];
            let rest = rest.trim_start_matches(|c: char| {
                c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '"' | '\'')
            });
            let rest = rest.trim_start();
            if let Some(after) = rest.strip_prefix('=').or_else(|| rest.strip_prefix(':')) {
                let after = after.trim_start().trim_start_matches(['"', '\'']);
                // Bearer/Basic 形式已另行檢查，這裡跳過避免把 scheme 當值
                let after_lower = after.to_ascii_lowercase();
                if after_lower.starts_with("bearer ") || after_lower.starts_with("basic ") {
                    from = at + word.len();
                    continue;
                }
                let val: String = after
                    .chars()
                    .take_while(|c| {
                        !c.is_whitespace() && !matches!(c, '"' | '\'' | '&' | ',' | ';' | ')' | ']')
                    })
                    .collect();
                if val.chars().count() >= 6 && !is_placeholder(&val) && !is_reference(&val) {
                    return true;
                }
            }
            from = at + word.len();
        }
    }
    false
}

fn is_jwt_shape(seg: &str) -> bool {
    let head = ["e", "y", "J"].concat();
    if !seg.starts_with(&head) {
        return false;
    }
    let parts: Vec<&str> = seg.split('.').collect();
    parts.len() == 3
        && parts.iter().all(|p| {
            p.len() >= 4
                && p.chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        })
        && seg.len() >= 30
}

fn is_long_random(seg: &str) -> bool {
    if seg.len() < 28 {
        return false;
    }
    if !seg
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '+' | '/' | '=' | '.'))
    {
        return false;
    }
    // 純 hex（hash 形狀 32/40/64）不以形狀判定；鍵名敏感時仍會被攔
    if seg.chars().all(|c| c.is_ascii_hexdigit())
        && matches!(seg.len(), 32 | 40 | 64)
    {
        return false;
    }
    // UUID 形狀不攔
    if seg.len() == 36 && seg.matches('-').count() == 4 {
        return false;
    }
    let upper = seg.chars().filter(|c| c.is_ascii_uppercase()).count();
    let lower = seg.chars().filter(|c| c.is_ascii_lowercase()).count();
    let digit = seg.chars().filter(|c| c.is_ascii_digit()).count();
    upper >= 2 && lower >= 2 && digit >= 2
}

fn join_path(base: &str, key: &str) -> String {
    if !key.is_empty()
        && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        format!("{}.{}", base, key)
    } else {
        format!("{}[{:?}]", base, key)
    }
}

// ---------------------------------------------------------------------------
// 1. secret_scan
// ---------------------------------------------------------------------------

/// 遞迴掃描鍵名與字串值，偵測疑似密鑰。回傳問題路徑清單（不含密鑰本身）。
/// 引用（$VAR / vault:名稱，含 Bearer 前綴形式）、遮罩與佔位值不算命中。
pub fn secret_scan(value: &Value) -> Vec<String> {
    let mut out = Vec::new();
    scan_walk(value, "$", &mut out);
    out.sort();
    out.dedup();
    out
}

fn scan_walk(value: &Value, path: &str, out: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            for (k, v) in map {
                // 鍵名本身形似密鑰：路徑不寫出鍵名，避免掃描結果洩密
                if value_looks_secret(k) {
                    out.push(format!("{}.<疑似密鑰鍵名>", path));
                    continue;
                }
                let child = join_path(path, k);
                if sensitive_key(k) {
                    match v {
                        Value::String(s) => {
                            let t = s.trim();
                            if !t.is_empty() && !is_placeholder(t) && !is_reference(t) {
                                out.push(child.clone());
                            }
                        }
                        Value::Number(_) => out.push(child.clone()),
                        Value::Object(_) | Value::Array(_) => {
                            // 容器本身不算，往內掃
                        }
                        _ => {}
                    }
                }
                scan_walk(v, &child, out);
            }
        }
        Value::Array(arr) => {
            for (i, v) in arr.iter().enumerate() {
                scan_walk(v, &format!("{}[{}]", path, i), out);
            }
        }
        Value::String(s) => {
            if value_looks_secret(s) {
                out.push(path.to_string());
            }
        }
        _ => {}
    }
}

/// 5. 通用匯出前掃描攔截（bot/設定/診斷包共用）。
pub fn package_scan_gate(package: &Value) -> Result<(), String> {
    let hits = secret_scan(package);
    if hits.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "匯出攔截：內容疑似含有密鑰（{} 處），請改用憑證庫引用後再匯出。位置：{}",
            hits.len(),
            hits.join("、")
        ))
    }
}

// ---------------------------------------------------------------------------
// 2. 連接器分享包匯出
// ---------------------------------------------------------------------------

fn sanitize_vault_name(raw: &str) -> String {
    let mut out = String::new();
    let mut last_dash = false;
    for c in raw.chars() {
        if c.is_ascii_alphanumeric() || c == '_' || c == '.' {
            out.push(c.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash && !out.is_empty() {
            out.push('-');
            last_dash = true;
        }
    }
    let out = out.trim_matches(['-', '.', '_']).to_string();
    let out: String = out.chars().take(64).collect();
    let out = out.trim_matches(['-', '.', '_']).to_string();
    if out.is_empty() {
        "credential".to_string()
    } else {
        out
    }
}

/// 把一個 MCP server 設定（mcp.json 條目或 UI masked 形狀，含 name）
/// 轉成可分享包。明文實值不進包；引用與敏感值轉 credentialFields。
pub fn connector_export_package(server: &Value) -> Result<Value, String> {
    let obj = server
        .as_object()
        .ok_or("連接器設定格式錯誤：需要物件")?;
    let name = obj
        .get("name")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or("連接器設定缺少 name，無法匯出分享包")?;
    if value_looks_secret(&name) {
        return Err("連接器名稱疑似含有密鑰，請改名後再匯出".into());
    }
    let url = obj.get("url").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    let command = obj
        .get("command")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let transport = if !url.is_empty() {
        "http"
    } else if !command.is_empty() {
        "stdio"
    } else {
        return Err("連接器設定缺少 command 或 url，無法匯出分享包".into());
    };

    let mut removed: Vec<String> = Vec::new();
    let mut out_server = Map::new();
    out_server.insert(
        "enabled".into(),
        json!(obj.get("enabled").and_then(|v| v.as_bool()).unwrap_or(false)),
    );
    out_server.insert(
        "allowBackground".into(),
        json!(obj.get("allowBackground").and_then(|v| v.as_bool()).unwrap_or(false)),
    );
    if let Some(n) = obj.get("timeoutSecs").and_then(|v| v.as_u64()) {
        out_server.insert("timeoutSecs".into(), json!(n.clamp(1, 600)));
    }
    // 實際欄位是 resultLimitChars；相容舊稱 maxResultChars，輸出統一前者
    if let Some(n) = obj
        .get("resultLimitChars")
        .or_else(|| obj.get("maxResultChars"))
        .and_then(|v| v.as_u64())
    {
        out_server.insert("resultLimitChars".into(), json!(n.clamp(500, 200_000)));
    }
    if let Some(tp) = obj.get("toolPermissions").and_then(|v| v.as_object()) {
        let mut clean = Map::new();
        for (tool, perm) in tp {
            if let Some(p) = perm.as_str() {
                let p = p.to_ascii_lowercase();
                if ["allow", "ask", "deny"].contains(&p.as_str()) {
                    clean.insert(tool.clone(), json!(p));
                }
            }
        }
        if !clean.is_empty() {
            out_server.insert("toolPermissions".into(), Value::Object(clean));
        }
    }

    // 機器專屬 / 帳號專屬欄位：一律移除並註記（不進包）
    for field in [
        "caFile",
        "ca_file",
        "clientCert",
        "client_cert",
        "clientCertificate",
        "clientKey",
        "client_key",
        "clientCertCredentialRef",
        "tlsInsecureSkipVerify",
        "insecureSkipVerify",
        "crlFile",
        "ocspStapling",
        "oauth",
        "oauthClientId",
        "oauthScope",
    ] {
        if let Some(v) = obj.get(field) {
            let present = match v {
                Value::String(s) => !s.trim().is_empty(),
                Value::Bool(b) => *b,
                Value::Null => false,
                _ => true,
            };
            if present {
                removed.push(field.to_string());
            }
        }
    }

    let mut credential_fields: Vec<Value> = Vec::new();
    // 同一原始引用（同 vault 名 / 同 $VAR）共用同一個 suggestedVaultName，
    // 接收端只需填一次
    let mut ref_names: Vec<(String, String)> = Vec::new();
    let mut used_names: Vec<String> = Vec::new();

    if transport == "stdio" {
        if value_looks_secret(&command) {
            return Err("command 疑似含有密鑰，請改走 env 憑證欄位後再匯出".into());
        }
        out_server.insert("command".into(), json!(command));
        let args: Vec<String> = obj
            .get("args")
            .and_then(|v| v.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(|s| s.to_string()))
                    .collect()
            })
            .unwrap_or_default();
        // args 中的明文密鑰無法轉 credentialField（scope 只有 env/header），直接攔
        let mut i = 0;
        while i < args.len() {
            let a = &args[i];
            if value_looks_secret(a) {
                return Err(format!(
                    "args[{}] 疑似含有明文密鑰，分享包不收；請改走 env 憑證欄位",
                    i
                ));
            }
            let flag = a.trim_start_matches('-');
            if a.starts_with('-') && sensitive_key(flag) {
                if let Some(next) = args.get(i + 1) {
                    let t = next.trim();
                    if !t.is_empty() && !is_reference(t) && !is_placeholder(t) {
                        return Err(format!(
                            "args[{}] 是敏感參數且後接明文值，分享包不收；請改走 env 憑證欄位",
                            i
                        ));
                    }
                }
            }
            i += 1;
        }
        if !args.is_empty() {
            out_server.insert("args".into(), json!(args));
        }
        let env = export_kv_map(
            obj.get("env"),
            "env",
            &name,
            &mut credential_fields,
            &mut ref_names,
            &mut used_names,
        )?;
        if !env.is_empty() {
            out_server.insert("env".into(), Value::Object(env));
        }
    } else {
        let clean_url = clean_export_url(&url, &mut removed)?;
        out_server.insert("url".into(), json!(clean_url));
        if let Some(b) = obj.get("revocationCheck").and_then(|v| v.as_bool()) {
            if b {
                out_server.insert("revocationCheck".into(), json!(true));
            }
        }
        let headers = export_kv_map(
            obj.get("headers"),
            "header",
            &name,
            &mut credential_fields,
            &mut ref_names,
            &mut used_names,
        )?;
        if !headers.is_empty() {
            out_server.insert("headers".into(), Value::Object(headers));
        }
    }

    // 白名單以外、且未在上方處理的欄位：不進包，註記移除
    const KNOWN: &[&str] = &[
        "name", "description", "transport", "command", "args", "env", "url",
        "headers", "enabled", "allowBackground", "timeoutSecs",
        "resultLimitChars", "maxResultChars", "toolPermissions", "revocationCheck",
        "caFile", "ca_file", "clientCert", "client_cert", "clientCertificate",
        "clientKey", "client_key", "clientCertCredentialRef",
        "tlsInsecureSkipVerify", "insecureSkipVerify", "crlFile", "ocspStapling",
        "oauth", "oauthClientId", "oauthScope", "tlsUnsupported",
        "tlsUnsupportedNote",
    ];
    for key in obj.keys() {
        if !KNOWN.contains(&key.as_str()) && !removed.contains(key) {
            removed.push(key.clone());
        }
    }
    removed.sort();
    removed.dedup();

    let mut package = Map::new();
    package.insert("kind".into(), json!("meowse-connector"));
    package.insert("version".into(), json!(1));
    package.insert("name".into(), json!(name));
    if let Some(desc) = obj.get("description").and_then(|v| v.as_str()) {
        let desc = desc.trim();
        if !desc.is_empty() {
            if value_looks_secret(desc) {
                return Err("description 疑似含有密鑰，請移除後再匯出".into());
            }
            package.insert("description".into(), json!(desc));
        }
    }
    package.insert("transport".into(), json!(transport));
    package.insert("server".into(), Value::Object(out_server));
    package.insert("credentialFields".into(), Value::Array(credential_fields));
    package.insert("removedFields".into(), json!(removed));
    let package = Value::Object(package);
    // 最後防線：整包掃描，命中就攔截不產包
    package_scan_gate(&package)?;
    Ok(package)
}

fn clean_export_url(url: &str, removed: &mut Vec<String>) -> Result<String, String> {
    let t = url.trim();
    if !(t.starts_with("http://") || t.starts_with("https://")) {
        return Err("url 必須是 http:// 或 https:// 開頭".into());
    }
    if value_looks_secret(t) && t.contains('@') {
        return Err("url 疑似內嵌帳密，分享包不收；請改走 header 憑證欄位".into());
    }
    // 移除 fragment 與敏感 query 參數，其餘保留
    let no_frag = t.split('#').next().unwrap_or(t);
    if no_frag.len() != t.len() {
        removed.push("url.fragment".into());
    }
    if let Some(qpos) = no_frag.find('?') {
        let (base, query) = no_frag.split_at(qpos);
        let mut kept: Vec<String> = Vec::new();
        for pair in query[1..].split('&').filter(|p| !p.is_empty()) {
            let (k, v) = match pair.split_once('=') {
                Some((k, v)) => (k, v),
                None => (pair, ""),
            };
            if sensitive_key(k) || value_looks_secret(v) {
                removed.push(format!("url.query.{}", k));
            } else {
                kept.push(pair.to_string());
            }
        }
        if kept.is_empty() {
            return Ok(base.to_string());
        }
        return Ok(format!("{}?{}", base, kept.join("&")));
    }
    Ok(no_frag.to_string())
}

#[allow(clippy::too_many_arguments)]
fn export_kv_map(
    input: Option<&Value>,
    scope: &str,
    server_name: &str,
    credential_fields: &mut Vec<Value>,
    ref_names: &mut Vec<(String, String)>,
    used_names: &mut Vec<String>,
) -> Result<Map<String, Value>, String> {
    let mut out = Map::new();
    let Some(map) = input.and_then(|v| v.as_object()) else {
        if input.is_some() && !input.unwrap().is_null() {
            return Err(format!("{} 格式錯誤：需要物件（鍵值對）", scope));
        }
        return Ok(out);
    };
    // 排序確保輸出穩定
    let mut keys: Vec<&String> = map.keys().collect();
    keys.sort();
    for key in keys {
        let raw = &map[key];
        let Some(value) = raw.as_str() else {
            return Err(format!("{} 的 {} 值必須是字串", scope, key));
        };
        let t = value.trim();
        if t.contains("vault:") && parse_reference(t).is_none() {
            return Err(format!(
                "{} 的 {} 是複雜嵌入引用，分享包只支援「前綴 + vault:名稱」形式，請先整理設定",
                scope, key
            ));
        }
        if let Some((prefix, kind, ref_name)) = parse_reference(t) {
            let suggested = suggested_name(
                server_name,
                key,
                Some(&format!("{}:{}", kind, ref_name)),
                ref_names,
                used_names,
            );
            credential_fields.push(credential_field(scope, key, true, &prefix, &suggested));
            out.insert(key.clone(), json!(format!("{}vault:{}", prefix, suggested)));
            continue;
        }
        if t.is_empty() {
            if sensitive_key(key) {
                // 空的敏感欄位：仍給憑證欄位（非必填），設定保留空字串，
                // 接收端填了才由 apply 改寫為 vault 引用
                let suggested =
                    suggested_name(server_name, key, None, ref_names, used_names);
                credential_fields.push(credential_field(scope, key, false, "", &suggested));
            }
            out.insert(key.clone(), json!(""));
            continue;
        }
        if sensitive_key(key) || value_looks_secret(t) {
            // 明文實值：不進包，轉憑證欄位；保留 Bearer/Basic/Token 前綴
            let prefix = detect_scheme_prefix(t);
            let suggested = suggested_name(server_name, key, None, ref_names, used_names);
            credential_fields.push(credential_field(scope, key, true, &prefix, &suggested));
            out.insert(key.clone(), json!(format!("{}vault:{}", prefix, suggested)));
            continue;
        }
        // 非敏感明文（如 NODE_ENV=production）：保留
        out.insert(key.clone(), json!(value));
    }
    Ok(out)
}

fn detect_scheme_prefix(t: &str) -> String {
    if let Some(idx) = t.find(' ') {
        let head = &t[..idx];
        if ["bearer", "basic", "token"]
            .contains(&head.to_ascii_lowercase().as_str())
        {
            return format!("{} ", head);
        }
    }
    String::new()
}

fn suggested_name(
    server_name: &str,
    key: &str,
    ref_key: Option<&str>,
    ref_names: &mut Vec<(String, String)>,
    used_names: &mut Vec<String>,
) -> String {
    if let Some(rk) = ref_key {
        if let Some((_, existing)) = ref_names.iter().find(|(k, _)| k == rk) {
            return existing.clone();
        }
    }
    let base = sanitize_vault_name(&format!("{}-{}", server_name, key));
    let mut candidate = base.clone();
    let mut n = 2;
    while used_names.contains(&candidate) {
        candidate = format!("{}-{}", base, n);
        n += 1;
    }
    used_names.push(candidate.clone());
    if let Some(rk) = ref_key {
        ref_names.push((rk.to_string(), candidate.clone()));
    }
    candidate
}

fn credential_field(
    scope: &str,
    key: &str,
    required: bool,
    prefix: &str,
    suggested: &str,
) -> Value {
    json!({
        "scope": scope,
        "key": key,
        "label": key,
        "required": required,
        "prefix": prefix,
        "suggestedVaultName": suggested,
    })
}

// ---------------------------------------------------------------------------
// 3. 連接器匯入預覽 / 4. 套用憑證
// ---------------------------------------------------------------------------

struct ParsedPackage {
    name: String,
    description: Option<String>,
    transport: String,
    server: Map<String, Value>,
    credential_fields: Vec<Value>,
    removed_fields: Vec<String>,
}

fn parse_connector_package(package: &Value) -> Result<ParsedPackage, String> {
    let obj = package
        .as_object()
        .ok_or("分享包格式錯誤：需要 JSON 物件")?;
    if obj.get("kind").and_then(|v| v.as_str()) != Some("meowse-connector") {
        return Err("分享包格式錯誤：kind 必須是 meowse-connector".into());
    }
    if obj.get("version").and_then(|v| v.as_u64()) != Some(1) {
        return Err("分享包版本不支援：只支援 version 1".into());
    }
    let name = obj
        .get("name")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or("分享包缺少 name")?;
    let transport = obj
        .get("transport")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    if transport != "stdio" && transport != "http" {
        return Err("分享包 transport 必須是 stdio 或 http".into());
    }
    let server = obj
        .get("server")
        .and_then(|v| v.as_object())
        .ok_or("分享包缺少 server 設定")?
        .clone();
    if transport == "stdio" {
        let cmd = server.get("command").and_then(|v| v.as_str()).unwrap_or("");
        if cmd.trim().is_empty() {
            return Err("分享包 server 缺少 command".into());
        }
    } else {
        let url = server.get("url").and_then(|v| v.as_str()).unwrap_or("");
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            return Err("分享包 server 的 url 必須是 http:// 或 https:// 開頭".into());
        }
    }
    let mut fields: Vec<Value> = Vec::new();
    let mut seen: Vec<(String, String)> = Vec::new();
    if let Some(arr) = obj.get("credentialFields") {
        let arr = arr
            .as_array()
            .ok_or("分享包 credentialFields 格式錯誤：需要陣列")?;
        for f in arr {
            let fo = f
                .as_object()
                .ok_or("分享包 credentialFields 每項必須是物件")?;
            let scope = fo.get("scope").and_then(|v| v.as_str()).unwrap_or("");
            if scope != "env" && scope != "header" {
                return Err("分享包 credentialFields 的 scope 必須是 env 或 header".into());
            }
            let key = fo
                .get("key")
                .and_then(|v| v.as_str())
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .ok_or("分享包 credentialFields 缺少 key")?;
            if seen.contains(&(scope.to_string(), key.clone())) {
                return Err(format!("分享包 credentialFields 重複：{} {}", scope, key));
            }
            seen.push((scope.to_string(), key.clone()));
            let suggested = fo
                .get("suggestedVaultName")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            if !valid_ref_name(&suggested) {
                return Err(format!(
                    "分享包 credentialFields 的 suggestedVaultName 不合法（{}）",
                    key
                ));
            }
            let prefix = fo
                .get("prefix")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            if prefix.len() > 32 || prefix.contains('\n') || value_looks_secret(&prefix) {
                return Err(format!("分享包 credentialFields 的 prefix 不合法（{}）", key));
            }
            fields.push(json!({
                "scope": scope,
                "key": key,
                "label": fo.get("label").and_then(|v| v.as_str()).unwrap_or(&key),
                "required": fo.get("required").and_then(|v| v.as_bool()).unwrap_or(true),
                "prefix": prefix,
                "suggestedVaultName": suggested,
            }));
        }
    }
    let removed_fields: Vec<String> = obj
        .get("removedFields")
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();
    // 包內若藏明文密鑰（手改包），預覽/套用一律拒絕，只報路徑不報值
    package_scan_gate(package)?;
    Ok(ParsedPackage {
        name,
        description: obj
            .get("description")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string()),
        transport,
        server,
        credential_fields: fields,
        removed_fields,
    })
}

/// 驗證分享包並回傳預覽摘要（不含任何密鑰值；包內藏明文密鑰直接拒絕）。
pub fn connector_import_preview(package: &Value) -> Result<Value, String> {
    let p = parse_connector_package(package)?;
    let mut warnings: Vec<String> = Vec::new();
    let endpoint = if p.transport == "http" {
        p.server.get("url").and_then(|v| v.as_str()).unwrap_or("").to_string()
    } else {
        p.server.get("command").and_then(|v| v.as_str()).unwrap_or("").to_string()
    };
    if p.transport == "stdio" {
        if endpoint.chars().any(|c| matches!(c, ';' | '&' | '|' | '`' | '\n')) {
            warnings.push("command 含有 shell 特殊字元，請確認來源可信".into());
        }
        if endpoint.starts_with('/') || endpoint.contains(":\\") {
            warnings.push("command 是絕對路徑，換機器可能需要調整".into());
        }
    } else if endpoint.starts_with("http://")
        && !endpoint.contains("localhost")
        && !endpoint.contains("127.0.0.1")
    {
        warnings.push("url 使用未加密的 http，憑證可能在傳輸中被看見".into());
    }
    let allow_background = p
        .server
        .get("allowBackground")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    if allow_background {
        warnings.push("此連接器允許背景執行（allowBackground）".into());
    }
    if p.server
        .get("tlsInsecureSkipVerify")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
    {
        warnings.push("此連接器要求跳過 TLS 憑證驗證，匯入時會移除此設定".into());
    }
    let tool_permissions = p
        .server
        .get("toolPermissions")
        .cloned()
        .unwrap_or_else(|| json!({}));
    if let Some(tp) = tool_permissions.as_object() {
        let allow_count = tp
            .values()
            .filter(|v| v.as_str() == Some("allow"))
            .count();
        if allow_count > 0 {
            warnings.push(format!(
                "有 {} 個工具在包內設為 allow，匯入時會降為 ask（由你重新決定）",
                allow_count
            ));
        }
    }
    if !p.removed_fields.is_empty() {
        warnings.push(format!(
            "匯出端移除了這些機器專屬欄位，匯入後需自行補：{}",
            p.removed_fields.join("、")
        ));
    }
    let required_count = p
        .credential_fields
        .iter()
        .filter(|f| f["required"].as_bool().unwrap_or(false))
        .count();
    if required_count > 0 {
        warnings.push(format!("需要填寫 {} 個憑證欄位才能啟用", required_count));
    }
    let keys_of = |field: &str| -> Vec<String> {
        let mut ks: Vec<String> = p
            .server
            .get(field)
            .and_then(|v| v.as_object())
            .map(|m| m.keys().cloned().collect())
            .unwrap_or_default();
        ks.sort();
        ks
    };
    let args: Vec<String> = p
        .server
        .get("args")
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();
    let mut preview = Map::new();
    preview.insert("name".into(), json!(p.name));
    if let Some(desc) = &p.description {
        preview.insert("description".into(), json!(desc));
    }
    preview.insert("transport".into(), json!(p.transport));
    preview.insert("endpoint".into(), json!(endpoint));
    preview.insert("args".into(), json!(args));
    preview.insert("envKeys".into(), json!(keys_of("env")));
    preview.insert("headerKeys".into(), json!(keys_of("headers")));
    preview.insert("credentialFields".into(), Value::Array(p.credential_fields));
    preview.insert("toolPermissions".into(), tool_permissions);
    preview.insert("allowBackground".into(), json!(allow_background));
    preview.insert("removedFields".into(), json!(p.removed_fields));
    preview.insert("warnings".into(), json!(warnings));
    Ok(Value::Object(preview))
}

/// 套用使用者填的憑證：filled 是 credentialField key -> 值。
/// 整合端負責先把值存進憑證庫（條目名 = suggestedVaultName）；
/// 本函式只驗證必填並把設定中的引用對齊 suggestedVaultName，
/// 回傳可寫入 mcp.json 的 server 設定（只含 vault: 引用，不含填入的值）。
/// 匯入預設 enabled=false，確認無誤後再由使用者啟用。
pub fn connector_apply_credentials(
    package: &Value,
    filled: &Map<String, Value>,
) -> Result<Value, String> {
    let p = parse_connector_package(package)?;
    // 必填驗證（只報 key，不報值）
    let mut missing: Vec<String> = Vec::new();
    for f in &p.credential_fields {
        let key = f["key"].as_str().unwrap_or("");
        let required = f["required"].as_bool().unwrap_or(true);
        let filled_ok = filled
            .get(key)
            .and_then(|v| v.as_str())
            .map(|s| !s.trim().is_empty())
            .unwrap_or(false);
        if required && !filled_ok {
            missing.push(key.to_string());
        }
    }
    if !missing.is_empty() {
        return Err(format!(
            "必填憑證尚未填寫：{}",
            missing.join("、")
        ));
    }

    // 白名單重組 server 設定，危險/機器專屬欄位不帶入
    let mut out = Map::new();
    out.insert("name".into(), json!(p.name));
    out.insert("enabled".into(), json!(false));
    out.insert(
        "allowBackground".into(),
        json!(p.server.get("allowBackground").and_then(|v| v.as_bool()).unwrap_or(false)),
    );
    if let Some(n) = p.server.get("timeoutSecs").and_then(|v| v.as_u64()) {
        out.insert("timeoutSecs".into(), json!(n.clamp(1, 600)));
    }
    if let Some(n) = p
        .server
        .get("resultLimitChars")
        .or_else(|| p.server.get("maxResultChars"))
        .and_then(|v| v.as_u64())
    {
        out.insert("resultLimitChars".into(), json!(n.clamp(500, 200_000)));
    }
    if p.transport == "stdio" {
        out.insert(
            "command".into(),
            json!(p.server.get("command").and_then(|v| v.as_str()).unwrap_or("")),
        );
        if let Some(args) = p.server.get("args").and_then(|v| v.as_array()) {
            let args: Vec<Value> = args
                .iter()
                .filter(|a| a.is_string())
                .cloned()
                .collect();
            if !args.is_empty() {
                out.insert("args".into(), Value::Array(args));
            }
        }
    } else {
        out.insert(
            "url".into(),
            json!(p.server.get("url").and_then(|v| v.as_str()).unwrap_or("")),
        );
        if p.server
            .get("revocationCheck")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
        {
            out.insert("revocationCheck".into(), json!(true));
        }
    }
    // env / headers：先複製包內設定，再依 credentialFields 對齊引用
    for (field, scope) in [("env", "env"), ("headers", "header")] {
        let mut map: Map<String, Value> = p
            .server
            .get(field)
            .and_then(|v| v.as_object())
            .map(|m| {
                m.iter()
                    .filter(|(_, v)| v.is_string())
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect()
            })
            .unwrap_or_default();
        for f in &p.credential_fields {
            if f["scope"].as_str() != Some(scope) {
                continue;
            }
            let key = f["key"].as_str().unwrap_or("");
            let prefix = f["prefix"].as_str().unwrap_or("");
            let suggested = f["suggestedVaultName"].as_str().unwrap_or("");
            let is_filled = filled
                .get(key)
                .and_then(|v| v.as_str())
                .map(|s| !s.trim().is_empty())
                .unwrap_or(false);
            let current_empty = map
                .get(key)
                .and_then(|v| v.as_str())
                .map(|s| s.trim().is_empty())
                .unwrap_or(false);
            if is_filled || !current_empty {
                map.insert(
                    key.to_string(),
                    json!(format!("{}vault:{}", prefix, suggested)),
                );
            }
            // 非必填且未填、原設定為空：保留空字串，不指向不存在的憑證條目
        }
        if !map.is_empty() {
            out.insert(field.into(), Value::Object(map));
        }
    }
    if let Some(tp) = p.server.get("toolPermissions").and_then(|v| v.as_object()) {
        let mut clean = Map::new();
        for (tool, perm) in tp {
            if let Some(perm) = perm.as_str() {
                let perm = perm.to_ascii_lowercase();
                if ["allow", "ask", "deny"].contains(&perm.as_str()) {
                    // v0.20.1 包內 allow 一律降 ask（匯入端重新決定）
                    let perm = if perm == "allow" { "ask".to_string() } else { perm };
                    clean.insert(tool.clone(), json!(perm));
                }
            }
        }
        if !clean.is_empty() {
            out.insert("toolPermissions".into(), Value::Object(clean));
        }
    }
    let out = Value::Object(out);
    package_scan_gate(&out)?;
    Ok(out)
}

// ---------------------------------------------------------------------------
// 6. 診斷去敏
// ---------------------------------------------------------------------------

const DIAGNOSTIC_MAX_CHARS: usize = 500;

/// 遞迴去敏：home 路徑換 ~、疑似密鑰鍵值換 "[已移除]"、
/// 長字串截斷、URL 移除 query 與 fragment。
pub fn sanitize_diagnostic(value: &Value, home: &str) -> Value {
    match value {
        Value::Object(map) => {
            let mut out = Map::new();
            for (k, v) in map {
                let key = sanitize_string(k, home, false);
                if sensitive_key(k) && !v.is_boolean() && !v.is_null() {
                    out.insert(key, json!("[已移除]"));
                } else {
                    out.insert(key, sanitize_diagnostic(v, home));
                }
            }
            Value::Object(out)
        }
        Value::Array(arr) => Value::Array(
            arr.iter().map(|v| sanitize_diagnostic(v, home)).collect(),
        ),
        Value::String(s) => json!(sanitize_string(s, home, true)),
        other => other.clone(),
    }
}

fn sanitize_string(s: &str, home: &str, check_secret: bool) -> String {
    if check_secret && value_looks_secret(s) {
        return "[已移除]".to_string();
    }
    let mut out = s.to_string();
    let home = home.trim().trim_end_matches(['/', '\\']);
    if !home.is_empty() {
        out = out.replace(home, "~");
        // Windows 路徑的另一種斜線寫法也換
        let alt = if home.contains('\\') {
            home.replace('\\', "/")
        } else {
            home.replace('/', "\\")
        };
        if alt != home {
            out = out.replace(&alt, "~");
        }
    }
    out = strip_url_queries(&out);
    if out.chars().count() > DIAGNOSTIC_MAX_CHARS {
        let total = out.chars().count();
        let cut: String = out.chars().take(DIAGNOSTIC_MAX_CHARS).collect();
        out = format!("{}…（已截斷，共 {} 字）", cut, total);
    }
    out
}

fn strip_url_queries(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    loop {
        let pos = ["http://", "https://"]
            .iter()
            .filter_map(|scheme| rest.find(scheme).map(|p| (p, scheme.len())))
            .min_by_key(|(p, _)| *p);
        let Some((p, scheme_len)) = pos else {
            out.push_str(rest);
            break;
        };
        out.push_str(&rest[..p + scheme_len]);
        let after = &rest[p + scheme_len..];
        // URL 段到空白或引號為止
        let end = after
            .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | ')' | ']'))
            .unwrap_or(after.len());
        let url = &after[..end];
        let clean = url.split(['?', '#']).next().unwrap_or(url);
        out.push_str(clean);
        rest = &after[end..];
    }
    out
}

// ---------------------------------------------------------------------------
// 7. 設定同步白名單
// ---------------------------------------------------------------------------

/// 白名單式挑出可同步設定。輸入為 Config JSON（camelCase）或含 config 的
/// Db JSON。明確排除 port、piPath、network 身分與 endpoint、ntfy/telegram
/// 憑證引用、seeded 旗標等機器專屬欄位（白名單以外一律不進）。
/// 字串值疑似密鑰者直接略過該欄位（本函式不回 Err）。
pub fn settings_export_filter(config: &Value) -> Value {
    // 接受 Db 形狀：{config: {...}, chats: [...]} 時取 config 段
    let source: &Value = match config.get("config") {
        Some(inner)
            if inner.is_object()
                && config.get("assistantName").is_none()
                && config.get("theme").is_none() =>
        {
            inner
        }
        _ => config,
    };
    let get_str = |key: &str| -> Option<Value> {
        source
            .get(key)
            .and_then(|v| v.as_str())
            .filter(|s| !value_looks_secret(s))
            .map(|s| json!(s))
    };
    let get_bool = |key: &str| -> Option<Value> {
        source.get(key).and_then(|v| v.as_bool()).map(|b| json!(b))
    };
    let get_num = |key: &str| -> Option<Value> {
        source.get(key).and_then(|v| v.as_i64()).map(|n| json!(n))
    };

    let mut appearance = Map::new();
    for key in ["theme", "accent", "language"] {
        if let Some(v) = get_str(key) {
            appearance.insert(key.into(), v);
        }
    }
    if let Some(arr) = source.get("tabOrder").and_then(|v| v.as_array()) {
        let tabs: Vec<Value> = arr
            .iter()
            .filter_map(|x| x.as_str())
            .filter(|s| s.len() <= 32 && !value_looks_secret(s))
            .map(|s| json!(s))
            .collect();
        if !tabs.is_empty() {
            appearance.insert("tabOrder".into(), Value::Array(tabs));
        }
    }

    let mut identity = Map::new();
    for key in ["assistantName", "assistantEmoji", "personality"] {
        if let Some(v) = get_str(key) {
            identity.insert(key.into(), v);
        }
    }
    // avatar 只留短字串規格欄位；image（data URL / 本機路徑）不進同步包
    if let Some(avatar) = source.get("avatar").and_then(|v| v.as_object()) {
        let mut clean = Map::new();
        for key in ["color", "bg", "accessory", "expression", "emoji"] {
            if let Some(s) = avatar.get(key).and_then(|v| v.as_str()) {
                if s.len() <= 64 && !value_looks_secret(s) {
                    clean.insert(key.into(), json!(s));
                }
            }
        }
        if !clean.is_empty() {
            identity.insert("avatar".into(), Value::Object(clean));
        }
    }

    let mut feed = Map::new();
    if let Some(v) = get_str("feedPrompt") {
        feed.insert("feedPrompt".into(), v);
    }

    let mut proactive = Map::new();
    if let Some(v) = get_bool("proactiveEnabled") {
        proactive.insert("proactiveEnabled".into(), v);
    }
    for key in ["proactiveFrequency", "proactiveTopics", "quietHours"] {
        if let Some(v) = get_str(key) {
            proactive.insert(key.into(), v);
        }
    }

    let mut notifications = Map::new();
    for key in ["notifications", "permissionNotifications"] {
        if let Some(v) = get_bool(key) {
            notifications.insert(key.into(), v);
        }
    }
    if let Some(cats) = source.get("notifyCategories").and_then(|v| v.as_object()) {
        let mut clean = Map::new();
        for (k, v) in cats {
            if let Some(b) = v.as_bool() {
                clean.insert(k.clone(), json!(b));
            }
        }
        if !clean.is_empty() {
            notifications.insert("notifyCategories".into(), Value::Object(clean));
        }
    }

    let mut models = Map::new();
    for key in ["deepPattern", "fastPattern", "thinking"] {
        if let Some(v) = get_str(key) {
            models.insert(key.into(), v);
        }
    }

    let mut locale = Map::new();
    if let Some(v) = get_str("timezoneName") {
        locale.insert("timezoneName".into(), v);
    }
    if let Some(v) = get_num("timezoneOffsetMinutes") {
        locale.insert("timezoneOffsetMinutes".into(), v);
    }

    let mut permissions = Map::new();
    if let Some(v) = get_bool("localApproval") {
        permissions.insert("localApproval".into(), v);
    }
    for key in [
        "browserVisit",
        "browserDownload",
        "browserUpload",
        "browserCredentialFill",
    ] {
        if let Some(s) = source.get(key).and_then(|v| v.as_str()) {
            let s = s.to_ascii_lowercase();
            if ["allow", "ask", "deny"].contains(&s.as_str()) {
                permissions.insert(key.into(), json!(s));
            }
        }
    }

    let mut sections = Map::new();
    sections.insert("appearance".into(), Value::Object(appearance));
    sections.insert("identity".into(), Value::Object(identity));
    sections.insert("feed".into(), Value::Object(feed));
    sections.insert("proactive".into(), Value::Object(proactive));
    sections.insert("notifications".into(), Value::Object(notifications));
    sections.insert("models".into(), Value::Object(models));
    sections.insert("locale".into(), Value::Object(locale));
    sections.insert("permissions".into(), Value::Object(permissions));

    json!({
        "kind": "meowse-settings",
        "version": 1,
        "sections": Value::Object(sections),
    })
}

// ---------------------------------------------------------------------------
// 8. bot 範本包驗證
// ---------------------------------------------------------------------------

const PERSONAL_KEYS: &[&str] = &[
    "memory",
    "chats",
    "goals",
    "tracking",
    "inbox",
    "connections",
    "vault",
    "chatid",
    "goalid",
    "peerid",
    "networkpeerid",
    "networkendpoint",
];

fn find_personal_key(value: &Value, path: &str) -> Option<String> {
    match value {
        Value::Object(map) => {
            for (k, v) in map {
                if PERSONAL_KEYS.contains(&compact_key(k).as_str()) {
                    return Some(join_path(path, k));
                }
                if let Some(found) = find_personal_key(v, &join_path(path, k)) {
                    return Some(found);
                }
            }
            None
        }
        Value::Array(arr) => {
            for (i, v) in arr.iter().enumerate() {
                if let Some(found) = find_personal_key(v, &format!("{}[{}]", path, i)) {
                    return Some(found);
                }
            }
            None
        }
        _ => None,
    }
}

/// 驗證 bot 範本包並回預覽摘要（技能/排程只回名稱與數量，不回內容）。
/// 含個人資料欄位（memory/chats/goals/tracking/inbox/connections/vault 等）
/// 或疑似密鑰者直接拒絕。
pub fn bot_package_validate(package: &Value) -> Result<Value, String> {
    let obj = package
        .as_object()
        .ok_or("bot 包格式錯誤：需要 JSON 物件")?;
    if obj.get("kind").and_then(|v| v.as_str()) != Some("meowse-bot") {
        return Err("bot 包格式錯誤：kind 必須是 meowse-bot".into());
    }
    if obj.get("version").and_then(|v| v.as_u64()) != Some(1) {
        return Err("bot 包版本不支援：只支援 version 1".into());
    }
    if let Some(path) = find_personal_key(package, "$") {
        return Err(format!(
            "bot 包含有個人資料欄位（{}），範本包只能含人設、技能與排程範本",
            path
        ));
    }
    package_scan_gate(package)?;

    let persona = obj
        .get("persona")
        .and_then(|v| v.as_object())
        .ok_or("bot 包缺少 persona")?;
    let persona_name = persona
        .get("name")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or("bot 包 persona 缺少 name")?;
    let emoji = persona
        .get("emoji")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let personality = persona
        .get("personality")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    if personality.chars().count() > 20_000 {
        return Err("bot 包 persona.personality 過長（上限 20000 字）".into());
    }
    if let Some(avatar) = persona.get("avatar") {
        if !avatar.is_object() && !avatar.is_string() {
            return Err("bot 包 persona.avatar 格式錯誤".into());
        }
        if let Some(s) = avatar.as_str() {
            if s.len() > 512 {
                return Err("bot 包 persona.avatar 過長，不接受內嵌圖片資料".into());
            }
        }
    }

    let mut warnings: Vec<String> = Vec::new();
    if personality.trim().is_empty() {
        warnings.push("persona.personality 為空，匯入後助理個性會用預設值".into());
    }

    let empty_arr: Vec<Value> = Vec::new();
    let skills_arr = match obj.get("skills") {
        Some(v) => v.as_array().ok_or("bot 包 skills 格式錯誤：需要陣列")?,
        None => &empty_arr,
    };
    if skills_arr.len() > 100 {
        return Err("bot 包技能數量過多（上限 100）".into());
    }
    let mut skill_names: Vec<String> = Vec::new();
    for (i, skill) in skills_arr.iter().enumerate() {
        let so = skill
            .as_object()
            .ok_or_else(|| format!("bot 包 skills[{}] 格式錯誤：需要物件", i))?;
        let sname = so
            .get("name")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| format!("bot 包 skills[{}] 缺少 name", i))?;
        let content = so
            .get("content")
            .and_then(|v| v.as_str())
            .ok_or_else(|| format!("bot 包技能「{}」缺少 content", sname))?;
        if content.chars().count() > 200_000 {
            return Err(format!("bot 包技能「{}」content 過長（上限 200000 字）", sname));
        }
        skill_names.push(sname);
    }

    let schedules_arr = match obj.get("schedules") {
        Some(v) => v.as_array().ok_or("bot 包 schedules 格式錯誤：需要陣列")?,
        None => &empty_arr,
    };
    if schedules_arr.len() > 100 {
        return Err("bot 包排程數量過多（上限 100）".into());
    }
    let mut schedule_summaries: Vec<Value> = Vec::new();
    for (i, sched) in schedules_arr.iter().enumerate() {
        let so = sched
            .as_object()
            .ok_or_else(|| format!("bot 包 schedules[{}] 格式錯誤：需要物件", i))?;
        let sname = so
            .get("name")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| format!("bot 包 schedules[{}] 缺少 name", i))?;
        let expr = so.get("expr").and_then(|v| v.as_str()).unwrap_or("");
        let prompt = so.get("prompt").and_then(|v| v.as_str()).unwrap_or("");
        if expr.trim().is_empty() && prompt.trim().is_empty() {
            return Err(format!(
                "bot 包排程「{}」缺少 expr 或 prompt",
                sname
            ));
        }
        let target = so.get("target").and_then(|v| v.as_str()).unwrap_or("");
        if !target.is_empty() && !["feed", "inbox"].contains(&target) {
            warnings.push(format!(
                "排程「{}」的 target「{}」不是 feed/inbox，匯入時需確認",
                sname, target
            ));
        }
        schedule_summaries.push(json!({
            "name": sname,
            "expr": expr,
            "target": target,
            "hasPrompt": !prompt.trim().is_empty(),
        }));
    }

    Ok(json!({
        "name": persona_name,
        "emoji": emoji,
        "personalityChars": personality.chars().count(),
        "skillCount": skill_names.len(),
        "scheduleCount": schedule_summaries.len(),
        "skills": skill_names,
        "schedules": schedule_summaries,
        "warnings": warnings,
    }))
}
