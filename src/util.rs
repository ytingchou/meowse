use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

static COUNTER: AtomicU64 = AtomicU64::new(0);

pub fn new_id(prefix: &str) -> String {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let t = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{}-{:x}-{:x}", prefix, t, n)
}

pub fn random_token() -> String {
    // 本機隨機 token：優先讀 OS 亂數，失敗時退回時間雜湊（僅 localhost 使用）
    let mut buf = [0u8; 16];
    let ok = fs::File::open("/dev/urandom")
        .and_then(|mut f| {
            use std::io::Read;
            f.read_exact(&mut buf)
        })
        .is_ok();
    if !ok {
        let t = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let mut x = t ^ ((std::process::id() as u128) << 64);
        for b in buf.iter_mut() {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            *b = (x & 0xff) as u8;
        }
    }
    buf.iter().map(|b| format!("{:02x}", b)).collect()
}

/// 資料目錄：MEOWSE_HOME 覆寫；Windows %APPDATA%\Meowse；其他 ~/.meowse
pub fn home_dir() -> PathBuf {
    if let Ok(h) = std::env::var("MEOWSE_HOME") {
        if !h.trim().is_empty() {
            return PathBuf::from(h);
        }
    }
    #[cfg(windows)]
    {
        if let Ok(appdata) = std::env::var("APPDATA") {
            return PathBuf::from(appdata).join("Meowse");
        }
    }
    let home = std::env::var("HOME")
        .or_else(|_| std::env::var("USERPROFILE"))
        .unwrap_or_else(|_| ".".to_string());
    PathBuf::from(home).join(".meowse")
}

pub fn user_home() -> PathBuf {
    let home = std::env::var("HOME")
        .or_else(|_| std::env::var("USERPROFILE"))
        .unwrap_or_else(|_| ".".to_string());
    PathBuf::from(home)
}

/// 原子寫入：先寫暫存檔再 rename，避免寫一半當機毀損
pub fn atomic_write(path: &Path, data: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(data)?;
        f.sync_all().ok();
    }
    fs::rename(&tmp, path).or_else(|_| {
        // Windows 上 rename 不能覆寫既有檔案，先移除再 rename
        let _ = fs::remove_file(path);
        fs::rename(&tmp, path)
    })
}

// ---------- 時間（無外部 crate；以固定時區偏移計算，預設 UTC+8，可在設定改） ----------

pub struct Civil {
    pub year: i64,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub min: u32,
    pub sec: u32,
    pub weekday: u32, // 0=週日
}

pub fn civil_from_ms(ms: i64, offset_min: i64) -> Civil {
    let local = ms + offset_min * 60_000;
    let days = local.div_euclid(86_400_000);
    let rem = local.rem_euclid(86_400_000);
    // Howard Hinnant civil_from_days
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = if m <= 2 { y + 1 } else { y };
    Civil {
        year,
        month: m,
        day: d,
        hour: (rem / 3_600_000) as u32,
        min: ((rem / 60_000) % 60) as u32,
        sec: ((rem / 1000) % 60) as u32,
        weekday: (days + 4).rem_euclid(7) as u32, // 1970-01-01 週四
    }
}

pub fn ms_from_civil(y: i64, mo: u32, d: u32, h: u32, mi: u32, offset_min: i64) -> i64 {
    // days_from_civil (Hinnant)
    let yy = if mo <= 2 { y - 1 } else { y };
    let era = yy.div_euclid(400);
    let yoe = yy.rem_euclid(400);
    let mp = if mo > 2 { mo - 3 } else { mo + 9 } as i64;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    days * 86_400_000 + (h as i64 * 60 + mi as i64) * 60_000 - offset_min * 60_000
}

pub fn fmt_local(ms: i64, offset_min: i64) -> String {
    let c = civil_from_ms(ms, offset_min);
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}",
        c.year, c.month, c.day, c.hour, c.min
    )
}

pub fn date_key(ms: i64, offset_min: i64) -> String {
    let c = civil_from_ms(ms, offset_min);
    format!("{:04}-{:02}-{:02}", c.year, c.month, c.day)
}

/// 解析 "YYYY-MM-DD HH:MM"（本地時間，依 offset）
pub fn parse_local(s: &str, offset_min: i64) -> Option<i64> {
    let s = s.trim().replace('T', " ");
    let mut parts = s.split_whitespace();
    let date = parts.next()?;
    let time = parts.next().unwrap_or("09:00");
    let d: Vec<i64> = date.split('-').filter_map(|x| x.parse().ok()).collect();
    let t: Vec<u32> = time.split(':').filter_map(|x| x.parse().ok()).collect();
    if d.len() != 3 || t.is_empty() {
        return None;
    }
    Some(ms_from_civil(
        d[0],
        d[1] as u32,
        d[2] as u32,
        t[0],
        *t.get(1).unwrap_or(&0),
        offset_min,
    ))
}

// ---------- 簡易 cron（5 欄：分 時 日 月 週；支援 * , - /） ----------

fn cron_field(expr: &str, min: u32, max: u32) -> Option<Vec<bool>> {
    let mut set = vec![false; (max + 1) as usize];
    for part in expr.split(',') {
        let (range, step) = match part.split_once('/') {
            Some((r, s)) => (r, s.parse::<u32>().ok()?),
            None => (part, 1),
        };
        if step == 0 {
            return None;
        }
        let (lo, hi) = if range == "*" {
            (min, max)
        } else if let Some((a, b)) = range.split_once('-') {
            (a.parse().ok()?, b.parse().ok()?)
        } else {
            let v: u32 = range.parse().ok()?;
            (v, v)
        };
        if lo < min || hi > max || lo > hi {
            return None;
        }
        let mut v = lo;
        while v <= hi {
            set[v as usize] = true;
            v += step;
        }
    }
    Some(set)
}

pub fn cron_valid(expr: &str) -> bool {
    let f: Vec<&str> = expr.split_whitespace().collect();
    f.len() == 5
        && cron_field(f[0], 0, 59).is_some()
        && cron_field(f[1], 0, 23).is_some()
        && cron_field(f[2], 1, 31).is_some()
        && cron_field(f[3], 1, 12).is_some()
        && cron_field(f[4], 0, 7).is_some()
}

/// 下一次 cron 執行時間（嚴格大於 after_ms），最多往後找一年
pub fn cron_next(expr: &str, after_ms: i64, offset_min: i64) -> Option<i64> {
    let f: Vec<&str> = expr.split_whitespace().collect();
    if f.len() != 5 {
        return None;
    }
    let mins = cron_field(f[0], 0, 59)?;
    let hours = cron_field(f[1], 0, 23)?;
    let doms = cron_field(f[2], 1, 31)?;
    let months = cron_field(f[3], 1, 12)?;
    let dows = cron_field(f[4], 0, 7)?;
    let dom_restricted = f[2] != "*";
    let dow_restricted = f[4] != "*";
    // 對齊到下一分鐘
    let mut t = (after_ms / 60_000 + 1) * 60_000;
    for _ in 0..(366 * 24 * 60) {
        let c = civil_from_ms(t, offset_min);
        let dow_ok = dows[c.weekday as usize] || (c.weekday == 0 && dows[7]);
        let day_ok = if dom_restricted && dow_restricted {
            doms[c.day as usize] || dow_ok // 標準 cron 語意：兩者都限制時取 OR
        } else {
            doms[c.day as usize] && dow_ok
        };
        if mins[c.min as usize] && hours[c.hour as usize] && months[c.month as usize] && day_ok {
            return Some(t);
        }
        t += 60_000;
    }
    None
}

/// interval 表達式： "30"（分鐘）/ "30m" / "2h" / "1d" -> 毫秒
pub fn interval_ms(expr: &str) -> Option<i64> {
    let s = expr.trim().to_lowercase();
    let (num, mult) = if let Some(x) = s.strip_suffix('m') {
        (x, 60_000i64)
    } else if let Some(x) = s.strip_suffix('h') {
        (x, 3_600_000)
    } else if let Some(x) = s.strip_suffix('d') {
        (x, 86_400_000)
    } else {
        (s.as_str(), 60_000)
    };
    let n: i64 = num.trim().parse().ok()?;
    if n <= 0 {
        return None;
    }
    Some(n * mult)
}

/// 依排程種類算下一次執行
pub fn schedule_next(kind: &str, expr: &str, after_ms: i64, offset_min: i64) -> Option<i64> {
    match kind {
        "cron" => cron_next(expr, after_ms, offset_min),
        "interval" => interval_ms(expr).map(|iv| after_ms + iv),
        "once" => {
            if let Ok(ts) = expr.trim().parse::<i64>() {
                Some(ts)
            } else {
                parse_local(expr, offset_min)
            }
        }
        _ => None,
    }
}

// ---------- 模型模糊匹配與複雜度路由 ----------

fn normalize(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect()
}

/// 從 Pi 可用模型中依 pattern（如 "opus 5.5"）模糊匹配。
/// 回傳 (index, 理由)。不發明 model id：只從清單裡挑。
pub fn match_model(models: &[serde_json::Value], pattern: &str) -> Option<(usize, String)> {
    if models.is_empty() {
        return None;
    }
    let tokens: Vec<String> = pattern
        .split_whitespace()
        .map(normalize)
        .filter(|t| !t.is_empty())
        .collect();
    let mut best: Option<(i32, usize)> = None;
    for (i, m) in models.iter().enumerate() {
        let hay = normalize(&format!(
            "{} {} {}",
            m.get("provider").and_then(|v| v.as_str()).unwrap_or(""),
            m.get("id").and_then(|v| v.as_str()).unwrap_or(""),
            m.get("name").and_then(|v| v.as_str()).unwrap_or("")
        ));
        let mut score = 0i32;
        for t in &tokens {
            if hay.contains(t.as_str()) {
                score += if t.chars().all(|c| c.is_ascii_digit()) {
                    3 // 版本號權重高
                } else {
                    5 // 家族名（opus/sonnet）權重最高
                };
            }
        }
        if best.map(|(bs, _)| score > bs).unwrap_or(true) {
            best = Some((score, i));
        }
    }
    let (score, idx) = best?;
    if score == 0 {
        // pattern 完全沒命中：fallback Pi 清單第一個（通常是預設），誠實標示
        return Some((0, format!("pattern「{}」未命中任何模型，改用清單第一個", pattern)));
    }
    let full = tokens.iter().all(|t| {
        let m = &models[idx];
        normalize(&format!(
            "{} {}",
            m.get("id").and_then(|v| v.as_str()).unwrap_or(""),
            m.get("name").and_then(|v| v.as_str()).unwrap_or("")
        ))
        .contains(t.as_str())
    });
    Some((
        idx,
        if full {
            format!("完整命中 pattern「{}」", pattern)
        } else {
            format!("部分命中 pattern「{}」（版本可能不同）", pattern)
        },
    ))
}

/// 複雜度路由：回傳 (是否 deep, 理由)
pub fn classify(text: &str) -> (bool, String) {
    let lower = text.to_lowercase();
    let mut score = 0;
    let mut reasons: Vec<&str> = Vec::new();
    if text.chars().count() > 800 {
        score += 2;
        reasons.push("長輸入");
    }
    if text.matches("```").count() >= 2 {
        score += 1;
        reasons.push("含程式碼區塊");
    }
    let deep_kw = [
        "架構", "重構", "設計", "分析", "研究", "調查", "規劃", "計畫", "策略", "除錯",
        "debug", "implement", "refactor", "architecture", "多步驟", "完整實作", "從頭",
        "比較", "評估", "為什麼", "根因", "遷移", "效能", "安全審查",
    ];
    let hits = deep_kw.iter().filter(|k| lower.contains(**k)).count();
    if hits >= 2 {
        score += 2;
        reasons.push("多個複雜任務關鍵字");
    } else if hits == 1 {
        score += 1;
        reasons.push("複雜任務關鍵字");
    }
    if text.lines().count() > 15 {
        score += 1;
        reasons.push("多行需求");
    }
    if score >= 2 {
        (true, format!("deep：{}", reasons.join("、")))
    } else {
        (false, "fast：一般任務".to_string())
    }
}

pub fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn civil_roundtrip() {
        // 2026-12-20 19:12 台北時間
        let ms = ms_from_civil(2026, 12, 20, 19, 12, 480);
        let c = civil_from_ms(ms, 480);
        assert_eq!((c.year, c.month, c.day, c.hour, c.min), (2026, 12, 20, 19, 12));
        assert_eq!(c.weekday, 0); // 2026-12-20 是週日
        assert_eq!(fmt_local(ms, 480), "2026-12-20 19:12");
        assert_eq!(parse_local("2026-12-20 19:12", 480), Some(ms));
    }

    #[test]
    fn cron_next_daily() {
        let after = ms_from_civil(2026, 12, 20, 19, 12, 480);
        let next = cron_next("30 8 * * *", after, 480).unwrap();
        assert_eq!(fmt_local(next, 480), "2026-12-21 08:30");
        // 每週一 9:00
        let next = cron_next("0 9 * * 1", after, 480).unwrap();
        assert_eq!(fmt_local(next, 480), "2026-12-21 09:00");
        assert!(cron_valid("*/15 * * * *"));
        assert!(!cron_valid("99 * * * *"));
        assert!(!cron_valid("* * *"));
    }

    #[test]
    fn interval_parse() {
        assert_eq!(interval_ms("30m"), Some(1_800_000));
        assert_eq!(interval_ms("2h"), Some(7_200_000));
        assert_eq!(interval_ms("45"), Some(2_700_000));
        assert_eq!(interval_ms("0m"), None);
        assert_eq!(interval_ms("abc"), None);
    }

    #[test]
    fn model_matching() {
        let models = vec![
            json!({"provider":"litellm","id":"claude-sonnet-5-5","name":"Claude Sonnet 5.5"}),
            json!({"provider":"litellm","id":"claude-opus-5-5","name":"Claude Opus 5.5"}),
            json!({"provider":"other","id":"gpt-x","name":"GPT X"}),
        ];
        assert_eq!(match_model(&models, "opus 5.5").unwrap().0, 1);
        assert_eq!(match_model(&models, "sonnet 5.5").unwrap().0, 0);
        // 只有舊版 opus 時仍選 opus（部分命中）
        let old = vec![
            json!({"provider":"a","id":"claude-sonnet-4","name":"Sonnet 4"}),
            json!({"provider":"a","id":"claude-opus-4","name":"Opus 4"}),
        ];
        let (idx, reason) = match_model(&old, "opus 5.5").unwrap();
        assert_eq!(idx, 1);
        assert!(reason.contains("部分命中"));
        assert!(match_model(&[], "opus").is_none());
    }

    #[test]
    fn classify_routing() {
        assert!(!classify("幫我把這句話翻成英文").0);
        assert!(classify("請分析架構並重構整個模組，比較兩種策略").0);
        assert!(classify(&"長".repeat(900)).0);
    }
}
