// Phase3 拆分：自 src/v12.rs 機械搬移，行為不變。
#[allow(unused_imports)]
use super::*;


// ---- 聊天匯出匯入（ChatGPT / Claude / Gemini Takeout）----
#[derive(Clone, Default, Debug)]
pub struct ImportedChat {
    pub(crate) title: String,
    pub(crate) source: String,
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

const EMBED_DIM: usize = 384;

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

fn hex_to_rgb(hex: &str) -> Option<(u8, u8, u8)> {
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

fn relative_luminance(rgb: (u8, u8, u8)) -> f64 {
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

/// 主題色對比稽核（與 assets/app-base.css CSS 變數同步；AA 一般文字 4.5、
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
    pub(crate) owner: String,
    #[allow(dead_code)] // Phase3 窄化後顯露：保留供平台/未來呼叫，行為不變
    pub(crate) acquired_at: i64,
    pub(crate) expires_at: i64,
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

pub(crate) fn desktop_screenshot_command() -> Option<(String, Vec<String>)> {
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

#[allow(dead_code)] // Phase3 窄化後顯露：保留供平台/未來呼叫，行為不變
fn windows_screenshot_script() -> String {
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

pub(crate) fn clipboard_get_command() -> Option<(String, Vec<String>)> {
    #[cfg(target_os = "linux")]
    {
        if effects::env_var("WAYLAND_DISPLAY").is_ok() && which("wl-paste").is_some() {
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

pub(crate) fn clipboard_set_command() -> Option<(String, Vec<String>)> {
    #[cfg(target_os = "linux")]
    {
        if effects::env_var("WAYLAND_DISPLAY").is_ok() && which("wl-copy").is_some() {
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

pub(crate) fn window_list_command() -> Option<(String, Vec<String>)> {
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

pub(crate) fn run_capture(cmd: &str, args: &[String], stdin_text: Option<&str>) -> Result<String, String> {
    let mut child = effects::spawn_child(util::command_no_window(cmd)
        .args(args)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped()))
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
    let Ok(content) = effects::read_string(instance_lock_path(home)) else {
        return InstanceState::Free;
    };
    let Ok(v) = serde_json::from_str::<Value>(&content) else {
        return InstanceState::Stale;
    };
    let pid = v["pid"].as_u64().unwrap_or(0) as u32;
    let port = v["port"].as_u64().unwrap_or(0) as u16;
    if pid == 0 || pid == effects::process_id() {
        return InstanceState::Free;
    }
    if process_alive(pid) {
        InstanceState::Running { pid, port }
    } else {
        InstanceState::Stale
    }
}

pub fn write_instance_lock(home: &Path, port: u16) -> Result<(), String> {
    let v = json!({"pid": effects::process_id(), "port": port, "startedAt": util::now_ms()});
    effects::write_bytes(instance_lock_path(home), v.to_string()).map_err(|e| e.to_string())
}

pub fn process_alive(pid: u32) -> bool {
    #[cfg(target_os = "linux")]
    {
        effects::path_exists(&(Path::new(&format!("/proc/{}", pid))))
    }
    #[cfg(windows)]
    {
        effects::command_output(util::command_no_window("tasklist")
            .args(["/FI", &format!("PID eq {}", pid), "/NH"]))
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
