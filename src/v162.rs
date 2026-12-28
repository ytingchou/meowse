//! v0.16.2：agent 錯誤浮現與 extension 診斷。
//!
//! 背景：install-extension 後每句只顯示「（agent 沒有輸出文字）」——
//! Pi/provider 出錯時錯誤藏在 message_end 的 stopReason/errorMessage、
//! assistantMessageEvent 的 error 型別、agent_end 的 messages 裡，
//! 舊版全部忽略。本模組負責把這些錯誤萃取、去敏、格式化成使用者
//! 看得懂的原因＋下一步，並提供 extension 安裝狀態/parse 風險掃描
//! 與 uninstall（workaround：先移除 extension 回復一般對話）。

use crate::effects;
use serde_json::Value;
use std::path::{Path, PathBuf};

/// 四個 extension（檔名, 內建內容）。install/uninstall/doctor 共用單一來源。
pub const EXTENSIONS: [(&str, &str); 4] = [
    ("meowse-approval.ts", include_str!("../extensions/meowse-approval.ts")),
    ("meowse-mcp.ts", include_str!("../extensions/meowse-mcp.ts")),
    ("meowse-browser.ts", include_str!("../extensions/meowse-browser.ts")),
    ("meowse-agent-tools.ts", include_str!("../extensions/meowse-agent-tools.ts")),
];

pub fn extension_dir() -> PathBuf {
    crate::util::user_home().join(".pi/agent/extensions")
}

/// 錯誤摘要去敏＋截斷：長英數串（疑似金鑰/識別碼）遮罩、壓空白、截 400 字。
pub fn sanitize_error(raw: &str) -> String {
    let mut out = String::new();
    let mut run = String::new();
    let flush = |run: &mut String, out: &mut String| {
        if run.chars().count() >= 28 {
            out.push_str("‹已遮罩›");
        } else {
            out.push_str(run);
        }
        run.clear();
    };
    for c in raw.chars() {
        if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '+' | '/' | '=') {
            run.push(c);
        } else {
            flush(&mut run, &mut out);
            out.push(if c.is_whitespace() { ' ' } else { c });
        }
    }
    flush(&mut run, &mut out);
    let collapsed = out.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut s: String = collapsed.chars().take(400).collect();
    if collapsed.chars().count() > 400 {
        s.push('…');
    }
    s
}

fn find_string_key(v: &Value, key: &str, depth: usize) -> Option<String> {
    if depth > 4 {
        return None;
    }
    match v {
        Value::Object(map) => {
            if let Some(s) = map.get(key).and_then(|x| x.as_str()) {
                if !s.trim().is_empty() {
                    return Some(s.to_string());
                }
            }
            for child in map.values() {
                if let Some(s) = find_string_key(child, key, depth + 1) {
                    return Some(s);
                }
            }
            None
        }
        Value::Array(items) => items.iter().find_map(|c| find_string_key(c, key, depth + 1)),
        _ => None,
    }
}

/// 泛型錯誤文字萃取：errorMessage 優先，其次 error（字串或物件內的
/// message/errorMessage），再 message，最後 reason。
pub(crate) fn generic_error_text(v: &Value) -> Option<String> {
    if let Some(s) = find_string_key(v, "errorMessage", 0) {
        return Some(sanitize_error(&s));
    }
    if let Some(err) = v.get("error") {
        if let Some(s) = err.as_str() {
            if !s.trim().is_empty() {
                return Some(sanitize_error(s));
            }
        } else if err.is_object() {
            if let Some(s) = find_string_key(err, "message", 0) {
                return Some(sanitize_error(&s));
            }
        }
    }
    if let Some(s) = v.get("message").and_then(|m| m.as_str()) {
        if !s.trim().is_empty() {
            return Some(sanitize_error(s));
        }
    }
    if let Some(reason) = v.get("reason").and_then(|r| r.as_str()) {
        return Some(match reason {
            "aborted" => "回合被中止（stopReason=aborted）".to_string(),
            "error" => "provider 回報 error（無詳細訊息）".to_string(),
            other if !other.trim().is_empty() => sanitize_error(other),
            _ => return None,
        });
    }
    None
}

/// message_end 的 assistant message：stopReason=error/aborted 或帶
/// errorMessage 時回傳錯誤摘要；正常結束回 None。
pub fn error_from_message(msg: &Value) -> Option<String> {
    let stop = msg.get("stopReason").and_then(|s| s.as_str()).unwrap_or("");
    let has_error_message = find_string_key(msg, "errorMessage", 0).is_some();
    if stop != "error" && stop != "aborted" && !has_error_message {
        return None;
    }
    if let Some(s) = generic_error_text(msg) {
        // aborted 且無 errorMessage 時 generic 會給 reason 文案或 None
        if stop == "aborted" && !has_error_message {
            return Some("回合被中止（stopReason=aborted）".to_string());
        }
        return Some(s);
    }
    Some(match stop {
        "aborted" => "回合被中止（stopReason=aborted）".to_string(),
        _ => "stopReason=error（provider 未給 errorMessage）".to_string(),
    })
}

/// message_update 的 assistantMessageEvent type=error。
pub fn error_from_assistant_event(delta: &Value) -> Option<String> {
    if delta.get("type").and_then(|t| t.as_str()) != Some("error") {
        return None;
    }
    Some(
        generic_error_text(delta)
            .unwrap_or_else(|| "provider 回報 error（無詳細訊息）".to_string()),
    )
}

/// agent_end：messages 最後一則 assistant 的錯誤，或事件本身的錯誤欄位。
pub fn error_from_agent_end(ev: &Value) -> Option<String> {
    if let Some(messages) = ev.get("messages").and_then(|m| m.as_array()) {
        for msg in messages.iter().rev() {
            if msg.get("role").and_then(|r| r.as_str()) == Some("assistant") {
                if let Some(e) = error_from_message(msg) {
                    return Some(e);
                }
                break;
            }
        }
    }
    // 事件層級 errorMessage（部分 Pi 版本放在 agent_end 本身）
    find_string_key(ev, "errorMessage", 0).map(|s| sanitize_error(&s))
}

/// 是否為「無詳細訊息」的泛型錯誤（不應覆蓋先前更具體的錯誤）。
fn is_generic_error(s: &str) -> bool {
    s.contains("無詳細訊息") || s.contains("未給 errorMessage")
}

/// 把新錯誤併入既有錯誤：具體的取代泛型的；同等具體以最新為準。
pub fn merge_error(existing: &str, new: &str) -> String {
    if new.trim().is_empty() {
        return existing.to_string();
    }
    if !existing.trim().is_empty() && is_generic_error(new) && !is_generic_error(existing) {
        return existing.to_string();
    }
    new.to_string()
}

/// 無文字＋有錯誤時的完整訊息：原因＋下一步。
pub fn format_agent_error(error: &str) -> String {
    if error.contains("aborted") {
        return format!("⚠️ agent 出錯：{}\n\n這一回合被中止，沒有產生回覆。直接重送一次即可；若不是你按的停止，請把這段原因貼回報。", error);
    }
    let hint = if error.contains("400")
        || error.contains("web_search_20")
        || error.contains("web_fetch_20")
        || error.contains("server tool")
    {
        "\n提示：錯誤含 400/server tool，可能是工具名撞 provider 保留名（如舊版 web_search/web_fetch 撞 Anthropic server tool，每請求 400）。重跑 `meowse install-extension` 裝 v0.16.3+（已改名 meowse_web_search/meowse_web_fetch）再試；`meowse doctor` 會掃描已安裝 extension 的保留名撞名。\n"
    } else {
        ""
    };
    format!(
        "⚠️ agent 出錯：{}{}\n下一步（照順序試）：\n\
         1. 跑 `meowse uninstall-extension` 移除四個 meowse-*.ts extension（核准閘門也會一併移除），重啟 Meowse 後送一句話——若一般對話恢復，問題就是 extension（工具 schema 被 provider 拒絕或載入期錯誤）；之後跑 `meowse install-extension` 可裝回新版。\n\
         2. 跑 `meowse doctor` 看四個 extension 的安裝狀態/版本/parse 風險與模型路由。\n\
         3. 把上面「agent 出錯」的原因原文貼回報（已截斷去敏）；若移除 extension 後仍出錯，是 Pi/provider 本身的問題。",
        error, hint
    )
}

/// 有文字＋有錯誤時的附註（接在部分文字後）。
pub(crate) fn format_error_note(error: &str) -> String {
    format!(
        "\n\n⚠️ 附註：本回合同時發生錯誤：{}（上方文字可能不完整）。若每句都這樣，先跑 `meowse uninstall-extension` 驗證是否 extension 引起，再跑 `meowse doctor`，並把原因貼回報。",
        error
    )
}

/// 回合事件診斷摘要（寫 Activity 用）：事件型別計數、stopReason、錯誤。
pub(crate) fn turn_diagnostic(
    counts: &[(String, usize)],
    stop_reason: &str,
    text_chars: usize,
    error: &str,
) -> String {
    let events = if counts.is_empty() {
        "（無事件）".to_string()
    } else {
        counts
            .iter()
            .map(|(k, n)| format!("{}×{}", k, n))
            .collect::<Vec<_>>()
            .join(", ")
    };
    format!(
        "回合診斷：事件 [{}]；stopReason={}；文字 {} 字；錯誤：{}",
        events,
        if stop_reason.is_empty() { "（無）" } else { stop_reason },
        text_chars,
        if error.is_empty() { "（無）" } else { error }
    )
}

/// block comment 提前結束風險掃描（v0.16.1 parse error 的同類問題）：
/// 註解續行（* 開頭）中途出現 */ 且後面還有文字、星號行落在註解外、
/// 或 block comment 未結束，都回報行號。
pub fn parse_risk_scan(src: &str) -> Vec<String> {
    let mut risks = Vec::new();
    let mut in_block = false;
    for (i, line) in src.lines().enumerate() {
        let trimmed = line.trim_start();
        if in_block && trimmed.starts_with('*') && !trimmed.starts_with("*/") {
            if let Some(p) = trimmed.find("*/") {
                if !trimmed[p + 2..].trim().is_empty() {
                    risks.push(format!(
                        "第 {} 行註解內含 */ 且後面還有文字，block comment 會提前結束（parse error 風險）",
                        i + 1
                    ));
                }
            }
        }
        if trimmed.starts_with('*') && !in_block && !trimmed.starts_with("*/") {
            risks.push(format!(
                "第 {} 行星號行不在 block comment 內，註解可能已被提前結束",
                i + 1
            ));
        }
        let mut rest = line;
        loop {
            if in_block {
                match rest.find("*/") {
                    Some(p) => {
                        in_block = false;
                        rest = &rest[p + 2..];
                    }
                    None => break,
                }
            } else {
                match rest.find("/*") {
                    Some(p) => {
                        in_block = true;
                        rest = &rest[p + 2..];
                    }
                    None => break,
                }
            }
        }
    }
    if in_block {
        risks.push("block comment 未結束（檔案結尾仍在註解內）".to_string());
    }
    risks
}

/// 舊版 schema 風險標記（嚴格 provider 可能拒絕的寫法）。
pub fn schema_risk_scan(src: &str) -> Vec<String> {
    let mut risks = Vec::new();
    if src.contains("Type.Any") {
        risks.push("含 Type.Any（空 schema，嚴格 provider 可能拒絕）".to_string());
    }
    if src.contains("Type.Record") {
        risks.push("含 Type.Record（patternProperties，嚴格 provider 可能拒絕）".to_string());
    }
    if src.contains("items: {}") {
        risks.push("含 items: {}（空 items schema，嚴格 provider 可能拒絕）".to_string());
    }
    risks
}

/// provider 保留 / server tool 名稱（v0.16.3 實機教訓）：function tool
/// 若與這些同名，LLM/provider 可能誤轉為 server tool（如 web_search
/// 被轉成不支援的 web_search_20250305）而每請求 400。註冊名不得等於
/// 清單任一項；v0.24.4 起所有 Meowse 工具一律加 meowse_ 前綴，
/// 同時避開其他 Pi extension 的全域裸名（如 pi-hermes-memory 的
/// memory_search/memory_add/session_search）。
pub const RESERVED_TOOL_NAMES: &[&str] = &[
    // Anthropic server tools / 官方工具名
    "web_search", "web_fetch", "computer", "bash", "text_editor",
    "code_execution", "memory", "str_replace_editor", "str_replace_based_edit_tool",
    // OpenAI hosted / server tools
    "file_search", "code_interpreter", "computer_use_preview", "image_generation",
    "web_search_preview", "mcp", "shell", "local_shell", "apply_patch",
    "function_call", "tool_search",
    // 其他常見保留名
    "google_search", "url_context", "retrieval", "search", "fetch",
];

/// 從 extension 原始碼萃取註冊工具名：reg("name", ...)、
/// regTool("name", ...) 與 registerTool({ name: "name", label: ... })
/// / reg({ name: "name", label: ... }) 寫法（Phase5 註冊閘門）。
pub fn registered_tool_names(src: &str) -> Vec<String> {
    let mut names = Vec::new();
    for prefix in ["reg(\"", "regTool(\""] {
        let mut rest = src;
        while let Some(p) = rest.find(prefix) {
            let after = &rest[p + prefix.len()..];
            if let Some(end) = after.find('"') {
                let name = &after[..end];
                if !name.is_empty()
                    && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
                {
                    names.push(name.to_string());
                }
            }
            rest = &rest[p + prefix.len()..];
        }
    }
    let lines: Vec<&str> = src.lines().collect();
    for (i, line) in lines.iter().enumerate() {
        let t = line.trim_start();
        if let Some(after) = t.strip_prefix("name: \"") {
            if let Some(end) = after.find('"') {
                let name = &after[..end];
                // 下一行是 label: 才算 registerTool 註冊（排除 schema 欄位 name: "string"）
                let next_is_label = lines
                    .get(i + 1)
                    .map(|l| l.trim_start().starts_with("label:"))
                    .unwrap_or(false);
                if next_is_label
                    && !name.is_empty()
                    && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
                {
                    names.push(name.to_string());
                }
            }
        }
    }
    names
}

/// 工具名撞名掃描：provider 保留名、或未加 meowse_ 命名空間的舊註冊
/// 都回報。後者會與其他 Pi extension 共用全域工具表時撞名/覆蓋；
/// 典型例是舊版 Meowse 與 pi-hermes-memory 都註冊 memory_search。
pub fn reserved_name_scan(src: &str) -> Vec<String> {
    registered_tool_names(src)
        .into_iter()
        .filter_map(|n| {
            if RESERVED_TOOL_NAMES.contains(&n.as_str()) {
                Some(format!(
                    "工具名 {} 撞 provider 保留/server tool 名稱（可能每請求 400），請改名並重跑 `meowse install-extension`",
                    n
                ))
            } else if !n.starts_with("meowse_") {
                Some(format!(
                    "工具名 {} 未加 meowse_ 命名空間，可能與其他 Pi extension 撞名/覆蓋（例如 pi-hermes-memory 的 memory_search），請重跑 `meowse install-extension` 更新",
                    n
                ))
            } else {
                None
            }
        })
        .collect()
}

/// extension 原始碼註冊的工具數（registerTool 直接註冊 + reg() 輔助註冊；
/// reg 輔助本身含一處 registerTool，需扣掉）。
pub fn count_tools(src: &str) -> usize {
    let direct = src.matches("registerTool({").count();
    let via_reg = src.matches("reg(\"").count();
    // Phase5 註冊閘門：reg({ name, label }) 直接註冊 + regTool("name", ...)
    // 輔助註冊（regTool 定義內含一處 reg({，需扣掉）。
    let reg_obj = src.matches("reg({").count();
    let reg_tool = src.matches("regTool(\"").count();
    let mut total = direct + via_reg + reg_obj + reg_tool;
    if via_reg > 0 && direct > 0 {
        total -= 1;
    }
    if reg_tool > 0 && reg_obj > 0 {
        total -= 1;
    }
    total
}

fn extension_version(src: &str) -> Option<String> {
    for line in src.lines().take(40) {
        if let Some(p) = line.find("Meowse extension version:") {
            let v = line[p + "Meowse extension version:".len()..].trim();
            if !v.is_empty() {
                return Some(v.to_string());
            }
        }
    }
    None
}

/// doctor 用：四個 extension 是否安裝、版本/大小、與內建是否相同、
/// parse/schema 風險、工具總數。
pub fn extension_doctor_lines(dir: &Path) -> Vec<String> {
    let mut lines = vec![format!("extension 目錄：{}", dir.display())];
    let mut total_tools = 0usize;
    for (name, bundled) in EXTENSIONS {
        total_tools += count_tools(bundled);
        let path = dir.join(name);
        match effects::read_string(&path) {
            Ok(installed) => {
                let version = extension_version(&installed)
                    .map(|v| format!("v{}", v))
                    .unwrap_or_else(|| "版本未知（舊版無版本標記）".to_string());
                let same = if installed == bundled {
                    "與內建相同".to_string()
                } else {
                    "與內建不同（舊版或手改過，建議重跑 `meowse install-extension`）".to_string()
                };
                let mut risks = parse_risk_scan(&installed);
                risks.extend(schema_risk_scan(&installed));
                risks.extend(reserved_name_scan(&installed));
                let risk_text = if risks.is_empty() {
                    "parse/schema/工具名撞名風險：無".to_string()
                } else {
                    format!("⚠️ 風險：{}", risks.join("；"))
                };
                lines.push(format!(
                    "  - {}：已安裝（{}，{} bytes，{}；{}）",
                    name,
                    version,
                    installed.len(),
                    same,
                    risk_text
                ));
            }
            Err(_) => {
                lines.push(format!(
                    "  - {}：未安裝（跑 `meowse install-extension` 安裝）",
                    name
                ));
            }
        }
    }
    lines.push(format!(
        "extension 工具總數（內建）：{} 個（agent-tools {} + browser {} + mcp {}；approval 無工具，只做核准閘門）。若 provider 拒絕工具 schema，症狀是每句都出錯/無輸出——先跑 `meowse uninstall-extension` 驗證。",
        total_tools,
        count_tools(EXTENSIONS[3].1),
        count_tools(EXTENSIONS[2].1),
        count_tools(EXTENSIONS[1].1),
    ));
    lines
}

/// 移除四個 meowse-*.ts。回傳 (逐檔說明, 移除數, 失敗數)，誠實列出。
pub fn uninstall_extensions(dir: &Path) -> (Vec<String>, usize, usize) {
    let mut lines = Vec::new();
    let mut removed = 0usize;
    let mut failed = 0usize;
    for (name, _) in EXTENSIONS {
        let path = dir.join(name);
        if !effects::path_exists(&(path)) {
            lines.push(format!("未安裝（略過）：{}", path.display()));
            continue;
        }
        match effects::delete_file(&path) {
            Ok(()) => {
                removed += 1;
                lines.push(format!("已移除：{}", path.display()));
            }
            Err(e) => {
                failed += 1;
                lines.push(format!("移除失敗：{}（{}）", path.display(), e));
            }
        }
    }
    (lines, removed, failed)
}
