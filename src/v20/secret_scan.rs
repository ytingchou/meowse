// Phase3 拆分：自 src/v20.rs 機械搬移，行為不變。
#[allow(unused_imports)]
use super::*;


// ---------------------------------------------------------------------------
// 共用小工具
// ---------------------------------------------------------------------------

pub(super) fn compact_key(key: &str) -> String {
    key.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}


/// 鍵名是否疑似敏感。保守判定，但排除已知非密鑰欄位
/// （oauth 開關/client id/scope、clientCert 路徑、author、token 統計數等）。
pub(super) fn sensitive_key(key: &str) -> bool {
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


pub(super) fn is_placeholder(v: &str) -> bool {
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


pub(super) fn valid_ref_name(s: &str) -> bool {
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
pub(super) fn parse_reference(value: &str) -> Option<(String, &'static str, String)> {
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


pub(super) fn is_reference(value: &str) -> bool {
    parse_reference(value).is_some()
}



/// Phase5：階段抽出（本體逐字搬移，行為不變）
fn secret_prefix_hit(t: &str) -> bool {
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
    false
}

/// 值本身是否形似密鑰（不看鍵名）：PEM 私鑰標頭、Bearer/Basic 後接實值、
/// 常見前綴、JWT、URL 內嵌帳密、文字中的敏感賦值、長隨機字串。
pub(super) fn value_looks_secret(value: &str) -> bool {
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
    if secret_prefix_hit(t) { return true; }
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


pub(super) fn join_path(base: &str, key: &str) -> String {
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
