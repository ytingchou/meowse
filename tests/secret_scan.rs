//! 密鑰掃描檢查（v0.7）：掃 repo 文字檔常見密鑰模式，命中即 fail。
//! 硬規則：本檔本身不含任何看起來像 credentials 的字面量——所有模式
//! 都以字元片段在執行期組裝，註解也不寫範例值。替代寫法一律 $VAR
//! 引用或中文佔位說明。跑法：cargo test --test secret_scan -- --nocapture
use std::path::{Path, PathBuf};

fn join(parts: &[&str]) -> String {
    parts.concat()
}

/// 前綴型 token：前綴 + 足夠長的 token 字元串（邊界檢查避免誤傷一般單字）
fn prefix_hits(line: &str) -> bool {
    let prefixes = [
        join(&["s", "k", "-"]),
        join(&["g", "h", "p", "_"]),
        join(&["g", "h", "o", "_"]),
        join(&["g", "h", "u", "_"]),
        join(&["g", "h", "s", "_"]),
        join(&["g", "h", "r", "_"]),
        join(&["git", "hub", "_", "pat", "_"]),
        join(&["x", "o", "x", "b", "-"]),
        join(&["x", "o", "x", "p", "-"]),
        join(&["x", "o", "x", "a", "-"]),
        join(&["A", "I", "z", "a"]),
        join(&["g", "l", "pat", "-"]),
    ];
    let bytes = line.as_bytes();
    for pre in &prefixes {
        let mut from = 0;
        while let Some(pos) = line[from..].find(pre.as_str()) {
            let at = from + pos;
            let boundary_ok = at == 0 || {
                let c = bytes[at - 1] as char;
                !c.is_ascii_alphanumeric() && c != '_'
            };
            let tail_len = line[at + pre.len()..]
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
                .count();
            if boundary_ok && tail_len >= 12 {
                return true;
            }
            from = at + pre.len();
        }
    }
    // AWS access key id 形狀：固定前綴 + 16 個大寫英數
    let aws = join(&["A", "K", "I", "A"]);
    let mut from = 0;
    while let Some(pos) = line[from..].find(aws.as_str()) {
        let at = from + pos;
        let tail = &line[at + aws.len()..];
        let n = tail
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

fn private_key_block(line: &str) -> bool {
    line.contains("BEGIN") && line.contains(&join(&["PRIV", "ATE", " KEY"]))
}

fn bearer_long(line: &str) -> bool {
    let word = join(&["Bear", "er"]);
    let mut from = 0;
    while let Some(pos) = line[from..].find(word.as_str()) {
        let rest = &line[from + pos + word.len()..];
        let rest = rest.trim_start();
        let n = rest
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
            .count();
        if n >= 20 {
            return true;
        }
        from += pos + word.len();
    }
    false
}

/// 關鍵字賦值字串字面量（值夠長且非佔位/引用/列舉值才算命中）
fn keyword_assign(line: &str) -> bool {
    let keywords = [
        join(&["pass", "word"]),
        join(&["pass", "wd"]),
        join(&["sec", "ret"]),
        join(&["api", "_", "key"]),
        join(&["api", "-", "key"]),
        join(&["api", "key"]),
        join(&["access", "_", "tok", "en"]),
        join(&["auth", "_", "tok", "en"]),
        join(&["private", "_", "key"]),
        join(&["client", "_", "sec", "ret"]),
        join(&["tok", "en"]),
    ];
    let lower = line.to_lowercase();
    for kw in &keywords {
        let mut from = 0;
        while let Some(pos) = lower[from..].find(kw.as_str()) {
            let mut rest = &line[from + pos + kw.len()..];
            rest = rest.trim_start();
            // 允許識別字後綴（如 _fill）與引號，再要求 = 或 :
            let rest2 = rest.trim_start_matches(|c: char| {
                c.is_ascii_alphanumeric() || c == '_' || c == '"' || c == '\''
            });
            let rest2 = rest2.trim_start();
            if let Some(after) = rest2.strip_prefix('=').or_else(|| rest2.strip_prefix(':')) {
                let after = after.trim_start();
                if let Some(q) = after.chars().next().filter(|c| *c == '"' || *c == '\'') {
                    let value: String = after[1..].chars().take_while(|c| *c != q).collect();
                    if value.chars().count() >= 4 && !placeholder(&value) {
                        return true;
                    }
                }
            }
            from += pos + kw.len();
        }
    }
    false
}

fn placeholder(v: &str) -> bool {
    let lv = v.to_lowercase();
    ["allow", "ask", "deny", "off", "true", "false"].contains(&lv.as_str())
        || v.contains('$')          // $VAR 引用
        || v.contains('•')          // 遮罩
        || v.contains('<')          // <佔位>
        || lv.contains("example")
        || lv.contains("placeholder")
        || lv.contains("redacted")
        || lv.contains("your")
        || v.contains('請')
        || v.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c))
}

/// 假 auth 字面量（測試/範例不得寫死，改執行期產生）
fn fake_auth_literal(line: &str) -> bool {
    let suffix = join(&["-", "tok", "en"]);
    for head in ["test", "fake", "demo", "sample"] {
        let needle = format!("\"{}{}\"", head, suffix);
        if line.contains(&needle) {
            return true;
        }
    }
    false
}

fn scan_line(line: &str) -> Vec<&'static str> {
    let mut hits = Vec::new();
    if prefix_hits(line) {
        hits.push("prefix-token");
    }
    if private_key_block(line) {
        hits.push("private-key-block");
    }
    if bearer_long(line) {
        hits.push("bearer-long");
    }
    if keyword_assign(line) {
        hits.push("keyword-assign");
    }
    if fake_auth_literal(line) {
        hits.push("fake-auth-literal");
    }
    hits
}

fn is_text_file(p: &Path) -> bool {
    // Cargo.lock 是公開相依 checksum，非密鑰，排除
    if p.file_name().map(|n| n == "Cargo.lock").unwrap_or(false) {
        return false;
    }
    if p.file_name().map(|n| n == ".gitignore").unwrap_or(false) {
        return true;
    }
    matches!(
        p.extension().and_then(|e| e.to_str()).unwrap_or(""),
        "rs" | "html" | "md" | "ts" | "js" | "py" | "toml" | "json" | "txt"
            | "sh" | "ps1" | "yml" | "yaml" | "css"
    )
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().to_string();
        if p.is_dir() {
            if [".git", "target", "dist"].contains(&name.as_str()) {
                continue;
            }
            walk(&p, out);
        } else if is_text_file(&p) {
            out.push(p);
        }
    }
}

#[test]
fn secret_scan_repo_zero_hits() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    walk(&root, &mut files);
    files.sort();
    let mut hits: Vec<String> = Vec::new();
    for f in &files {
        let Ok(content) = std::fs::read_to_string(f) else { continue };
        for (i, line) in content.lines().enumerate() {
            for rule in scan_line(line) {
                hits.push(format!(
                    "{}:{} [{}]",
                    f.strip_prefix(&root).unwrap_or(f).display(),
                    i + 1,
                    rule
                ));
            }
        }
    }
    eprintln!(
        "secret_scan: scanned {} text files, {} hits",
        files.len(),
        hits.len()
    );
    assert!(
        hits.is_empty(),
        "密鑰掃描命中（改 $VAR 引用/中文佔位/執行期組裝，不要寫假值）：\n{}",
        hits.join("\n")
    );
}

#[test]
fn secret_scan_detects_synthetic_and_passes_placeholders() {
    // 合成命中字串全部執行期組裝，原始碼不含範例字面量
    let bad_prefix = format!("{}{}", join(&["s", "k", "-"]), "A".repeat(24));
    assert!(scan_line(&bad_prefix).contains(&"prefix-token"));
    let bad_bearer = format!("{} {}", join(&["Bear", "er"]), "B".repeat(28));
    assert!(scan_line(&bad_bearer).contains(&"bearer-long"));
    let bad_assign = format!(
        "{} = \"{}\"",
        join(&["pass", "word"]),
        "C".repeat(12)
    );
    assert!(scan_line(&bad_assign).contains(&"keyword-assign"));
    let bad_block = format!("-----BEGIN {}-----", join(&["PRIV", "ATE", " KEY"]));
    assert!(scan_line(&bad_block).contains(&"private-key-block"));

    // 合法寫法不誤報：$VAR 引用、列舉值、中文佔位、一般單字
    let ok_ref = format!("{} = \"$MY_VALUE\"", join(&["api", "_", "key"]));
    assert!(scan_line(&ok_ref).is_empty(), "{}", ok_ref);
    assert!(scan_line("browser_credential_fill: \"deny\"").is_empty());
    let ok_zh = format!("{}: \"請填入你的值\"", join(&["sec", "ret"]));
    assert!(scan_line(&ok_zh).is_empty());
    assert!(scan_line("ask-me-anything task-list").is_empty());
}
