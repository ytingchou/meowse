// Phase3 拆分：自 src/v11.rs 機械搬移，行為不變。
#[allow(unused_imports)]
use super::*;


// ============================ IANA 時區 / DST ============================
// 內建常用時區規則（美/歐/澳/紐 DST 規則 + 亞洲固定偏移），不依賴系統
// tzdata（Windows 無 IANA 資料庫）。未知名稱誠實拒絕並列出支援清單；
// 也接受 UTC+HH:MM 固定偏移寫法。DST 跳變：不存在的本地時間（gap）
// 往後移一小時、重複的本地時間（overlap）取第一次（DST 側），cron 在
// overlap 只觸發一次。

#[derive(Clone, Copy, PartialEq)]
enum DstBasis {
    LocalStd,
    LocalDst,
    Utc,
}


#[derive(Clone, Copy)]
struct DstRule {
    month: u32,
    week: u32, // 1..4 第 n 個，5 = 最後一個
    weekday: u32, // 0=週日
    hour: u32,
    minute: u32,
    basis: DstBasis,
}


#[derive(Clone, Copy)]
struct ZoneDef {
    std_offset_min: i64,
    std_abbr: &'static str,
    dst: Option<(i64, &'static str, DstRule, DstRule, bool)>, // (offset, abbr, start, end, southern)
}


const fn us_dst() -> (DstRule, DstRule) {
    (
        DstRule { month: 3, week: 2, weekday: 0, hour: 2, minute: 0, basis: DstBasis::LocalStd },
        DstRule { month: 11, week: 1, weekday: 0, hour: 2, minute: 0, basis: DstBasis::LocalDst },
    )
}

const fn eu_dst() -> (DstRule, DstRule) {
    (
        DstRule { month: 3, week: 5, weekday: 0, hour: 1, minute: 0, basis: DstBasis::Utc },
        DstRule { month: 10, week: 5, weekday: 0, hour: 1, minute: 0, basis: DstBasis::Utc },
    )
}


fn zone_def(name: &str) -> Option<ZoneDef> {
    let (us_s, us_e) = us_dst();
    let (eu_s, eu_e) = eu_dst();
    let fixed = |_name, off, abbr| ZoneDef { std_offset_min: off, std_abbr: abbr, dst: None };
    let dst_zone = |_name, std_off, std_abbr, dst_off, dst_abbr, start, end, southern| ZoneDef {
        std_offset_min: std_off,
        std_abbr,
        dst: Some((dst_off, dst_abbr, start, end, southern)),
    };
    Some(match name {
        "UTC" => fixed("UTC", 0, "UTC"),
        "Asia/Taipei" => fixed("Asia/Taipei", 480, "CST"),
        "Asia/Tokyo" => fixed("Asia/Tokyo", 540, "JST"),
        "Asia/Shanghai" => fixed("Asia/Shanghai", 480, "CST"),
        "Asia/Hong_Kong" => fixed("Asia/Hong_Kong", 480, "HKT"),
        "Asia/Singapore" => fixed("Asia/Singapore", 480, "SGT"),
        "Asia/Seoul" => fixed("Asia/Seoul", 540, "KST"),
        "Asia/Bangkok" => fixed("Asia/Bangkok", 420, "ICT"),
        "Asia/Kolkata" => fixed("Asia/Kolkata", 330, "IST"),
        "Asia/Dubai" => fixed("Asia/Dubai", 240, "GST"),
        "America/New_York" => dst_zone("America/New_York", -300, "EST", -240, "EDT", us_s, us_e, false),
        "America/Toronto" => dst_zone("America/Toronto", -300, "EST", -240, "EDT", us_s, us_e, false),
        "America/Chicago" => dst_zone("America/Chicago", -360, "CST", -300, "CDT", us_s, us_e, false),
        "America/Denver" => dst_zone("America/Denver", -420, "MST", -360, "MDT", us_s, us_e, false),
        "America/Los_Angeles" => dst_zone("America/Los_Angeles", -480, "PST", -420, "PDT", us_s, us_e, false),
        "America/Vancouver" => dst_zone("America/Vancouver", -480, "PST", -420, "PDT", us_s, us_e, false),
        "America/Anchorage" => dst_zone("America/Anchorage", -540, "AKST", -480, "AKDT", us_s, us_e, false),
        "Europe/London" => dst_zone("Europe/London", 0, "GMT", 60, "BST", eu_s, eu_e, false),
        "Europe/Berlin" => dst_zone("Europe/Berlin", 60, "CET", 120, "CEST", eu_s, eu_e, false),
        "Europe/Paris" => dst_zone("Europe/Paris", 60, "CET", 120, "CEST", eu_s, eu_e, false),
        "Australia/Sydney" => dst_zone(
            "Australia/Sydney", 600, "AEST", 660, "AEDT",
            DstRule { month: 10, week: 1, weekday: 0, hour: 2, minute: 0, basis: DstBasis::LocalStd },
            DstRule { month: 4, week: 1, weekday: 0, hour: 3, minute: 0, basis: DstBasis::LocalDst },
            true,
        ),
        "Pacific/Auckland" => dst_zone(
            "Pacific/Auckland", 720, "NZST", 780, "NZDT",
            DstRule { month: 9, week: 5, weekday: 0, hour: 2, minute: 0, basis: DstBasis::LocalStd },
            DstRule { month: 4, week: 1, weekday: 0, hour: 3, minute: 0, basis: DstBasis::LocalDst },
            true,
        ),
        _ => return None,
    })
}


pub(crate) fn known_zones() -> Vec<&'static str> {
    vec![
        "UTC", "Asia/Taipei", "Asia/Tokyo", "Asia/Shanghai", "Asia/Hong_Kong",
        "Asia/Singapore", "Asia/Seoul", "Asia/Bangkok", "Asia/Kolkata", "Asia/Dubai",
        "America/New_York", "America/Toronto", "America/Chicago", "America/Denver",
        "America/Los_Angeles", "America/Vancouver", "America/Anchorage",
        "Europe/London", "Europe/Berlin", "Europe/Paris",
        "Australia/Sydney", "Pacific/Auckland",
    ]
}


/// 解析 UTC+HH:MM / UTC-HH:MM 固定偏移
fn parse_fixed_offset(name: &str) -> Option<i64> {
    let rest = name.strip_prefix("UTC")?;
    if rest.is_empty() {
        return Some(0);
    }
    let (sign, rest) = if let Some(r) = rest.strip_prefix('+') {
        (1i64, r)
    } else if let Some(r) = rest.strip_prefix('-') {
        (-1i64, r)
    } else {
        return None;
    };
    let (h, m) = match rest.split_once(':') {
        Some((h, m)) => (h.parse::<i64>().ok()?, m.parse::<i64>().ok()?),
        None => (rest.parse::<i64>().ok()?, 0),
    };
    if !(0..=14).contains(&h) || !(0..60).contains(&m) {
        return None;
    }
    Some(sign * (h * 60 + m))
}


pub fn valid_zone(name: &str) -> bool {
    zone_def(name).is_some() || parse_fixed_offset(name).is_some()
}


fn nth_weekday_day(year: i64, month: u32, week: u32, weekday: u32) -> u32 {
    let first_ms = util::ms_from_civil(year, month, 1, 0, 0, 0);
    let first_wd = util::civil_from_ms(first_ms, 0).weekday;
    let delta = (weekday + 7 - first_wd) % 7;
    let first_occurrence = 1 + delta;
    if week >= 5 {
        // 最後一個：往後加週直到跨月
        let mut day = first_occurrence;
        loop {
            let next = day + 7;
            let c = util::civil_from_ms(util::ms_from_civil(year, month, next, 0, 0, 0), 0);
            if c.month != month {
                return day;
            }
            day = next;
        }
    } else {
        first_occurrence + (week - 1) * 7
    }
}


fn transition_utc_ms(def: &ZoneDef, rule: &DstRule, year: i64, dst_offset: i64) -> i64 {
    let day = nth_weekday_day(year, rule.month, rule.week, rule.weekday);
    let offset = match rule.basis {
        DstBasis::LocalStd => def.std_offset_min,
        DstBasis::LocalDst => dst_offset,
        DstBasis::Utc => 0,
    };
    util::ms_from_civil(year, rule.month, day, rule.hour, rule.minute, offset)
}


/// 某時刻在該時區的 (offset 分鐘, 縮寫, 是否 DST)
pub fn offset_at(zone: &str, ms: i64) -> (i64, String, bool) {
    if let Some(off) = parse_fixed_offset(zone) {
        if zone_def(zone).is_none() {
            return (off, format!("UTC{:+03}:{:02}", off / 60, (off % 60).abs()), false);
        }
    }
    let def = match zone_def(zone) {
        Some(d) => d,
        None => return (480, "CST".into(), false), // 未知名稱 fallback 台北（valid_zone 先擋）
    };
    let Some((dst_off, dst_abbr, start_rule, end_rule, southern)) = def.dst else {
        return (def.std_offset_min, def.std_abbr.to_string(), false);
    };
    // 以 UTC 年份估算（轉換點不在年初/年末，足夠）
    let year = util::civil_from_ms(ms, 0).year;
    let start = transition_utc_ms(&def, &start_rule, year, dst_off);
    let end = transition_utc_ms(&def, &end_rule, year, dst_off);
    let is_dst = if southern {
        ms >= start || ms < end
    } else {
        ms >= start && ms < end
    };
    if is_dst {
        (dst_off, dst_abbr.to_string(), true)
    } else {
        (def.std_offset_min, def.std_abbr.to_string(), false)
    }
}


pub fn civil_in_zone(zone: &str, ms: i64) -> (util::Civil, i64, String, bool) {
    let (off, abbr, is_dst) = offset_at(zone, ms);
    (util::civil_from_ms(ms, off), off, abbr, is_dst)
}


pub fn fmt_in_zone(zone: &str, ms: i64) -> String {
    let (c, _off, abbr, _) = civil_in_zone(zone, ms);
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02} {} ({})",
        c.year, c.month, c.day, c.hour, c.min, abbr, zone
    )
}


/// 本地牆鐘時間 -> UTC ms。回傳 (ms, 註記)；gap 往後移、overlap 取第一次。
pub fn ms_from_civil_zone(
    zone: &str,
    y: i64,
    mo: u32,
    d: u32,
    h: u32,
    mi: u32,
) -> (i64, &'static str) {
    let def = match zone_def(zone) {
        Some(d) => d,
        None => {
            let off = parse_fixed_offset(zone).unwrap_or(480);
            return (util::ms_from_civil(y, mo, d, h, mi, off), "");
        }
    };
    let Some((dst_off, _, _, _, _)) = def.dst else {
        return (util::ms_from_civil(y, mo, d, h, mi, def.std_offset_min), "");
    };
    let cand_dst = util::ms_from_civil(y, mo, d, h, mi, dst_off);
    let cand_std = util::ms_from_civil(y, mo, d, h, mi, def.std_offset_min);
    let dst_valid = offset_at(zone, cand_dst).0 == dst_off;
    let std_valid = offset_at(zone, cand_std).0 == def.std_offset_min;
    match (dst_valid, std_valid) {
        (true, true) => (cand_dst.min(cand_std), "overlap-first"),
        (true, false) => (cand_dst, ""),
        (false, true) => (cand_std, ""),
        (false, false) => {
            // gap：不存在的牆鐘時間，往後移 gap 長度（= 用 std offset 換算的結果）
            (cand_std.max(cand_dst), "gap-shifted")
        }
    }
}


fn parse_local_zone(s: &str, zone: &str) -> Option<(i64, &'static str)> {
    let s = s.trim().replace('T', " ");
    let mut parts = s.split_whitespace();
    let date = parts.next()?;
    let time = parts.next().unwrap_or("09:00");
    let d: Vec<i64> = date.split('-').filter_map(|x| x.parse().ok()).collect();
    let t: Vec<u32> = time.split(':').filter_map(|x| x.parse().ok()).collect();
    if d.len() != 3 || t.is_empty() {
        return None;
    }
    Some(ms_from_civil_zone(
        zone,
        d[0],
        d[1] as u32,
        d[2] as u32,
        t[0],
        *t.get(1).unwrap_or(&0),
    ))
}


/// cron 下一次（在指定時區牆鐘評估；gap 跳過、overlap 只觸發第一次）
pub fn cron_next_zone(expr: &str, after_ms: i64, zone: &str) -> Option<i64> {
    if !util::cron_valid(expr) {
        return None;
    }
    let f: Vec<&str> = expr.split_whitespace().collect();
    // 重用 util 的欄位解析語意：逐分鐘掃描，以 civil 比對
    let parse_set = |field: &str, min: u32, max: u32| -> Vec<bool> {
        let mut set = vec![false; (max + 1) as usize];
        for part in field.split(',') {
            let (range, step) = match part.split_once('/') {
                Some((r, s)) => (r, s.parse::<u32>().unwrap_or(1)),
                None => (part, 1),
            };
            let (lo, hi) = if range == "*" {
                (min, max)
            } else if let Some((a, b)) = range.split_once('-') {
                (a.parse().unwrap_or(min), b.parse().unwrap_or(max))
            } else {
                let v: u32 = range.parse().unwrap_or(min);
                (v, v)
            };
            let mut v = lo;
            while v <= hi && v <= max {
                set[v as usize] = true;
                v += step.max(1);
            }
        }
        set
    };
    let mins = parse_set(f[0], 0, 59);
    let hours = parse_set(f[1], 0, 23);
    let doms = parse_set(f[2], 1, 31);
    let months = parse_set(f[3], 1, 12);
    let dows = parse_set(f[4], 0, 7);
    let dom_restricted = f[2] != "*";
    let dow_restricted = f[4] != "*";
    let mut t = (after_ms / 60_000 + 1) * 60_000;
    for _ in 0..(366 * 24 * 60) {
        let (c, _, _, _) = civil_in_zone(zone, t);
        let dow_ok = dows[c.weekday as usize] || (c.weekday == 0 && dows[7]);
        let day_ok = if dom_restricted && dow_restricted {
            doms[c.day as usize] || dow_ok
        } else {
            doms[c.day as usize] && dow_ok
        };
        if mins[c.min as usize] && hours[c.hour as usize] && months[c.month as usize] && day_ok {
            // overlap 第二次出現同一牆鐘時間：跳過（只觸發第一次）
            let (prev, _, _, _) = civil_in_zone(zone, t - 3_600_000);
            let same_wall = prev.year == c.year && prev.month == c.month && prev.day == c.day
                && prev.hour == c.hour && prev.min == c.min;
            if !same_wall {
                return Some(t);
            }
        }
        t += 60_000;
    }
    None
}


/// 依排程種類 + 時區算下一次執行
pub(crate) fn schedule_next_zone(kind: &str, expr: &str, after_ms: i64, zone: &str) -> Option<i64> {
    match kind {
        "cron" => cron_next_zone(expr, after_ms, zone),
        "interval" => util::interval_ms(expr).map(|iv| after_ms + iv),
        "once" => {
            if let Ok(ts) = expr.trim().parse::<i64>() {
                Some(ts)
            } else {
                parse_local_zone(expr, zone).map(|(ms, _)| ms)
            }
        }
        _ => None,
    }
}


/// 跨時區顯示：同一時刻在多個時區的牆鐘時間
pub(crate) fn zone_time_json(ms: i64, zones: &[&str]) -> Value {
    let mut map = serde_json::Map::new();
    for z in zones {
        let (c, off, abbr, is_dst) = civil_in_zone(z, ms);
        map.insert(
            z.to_string(),
            json!({
                "local": format!("{:04}-{:02}-{:02} {:02}:{:02}", c.year, c.month, c.day, c.hour, c.min),
                "abbr": abbr,
                "offsetMinutes": off,
                "isDst": is_dst,
                "display": fmt_in_zone(z, ms),
            }),
        );
    }
    Value::Object(map)
}


// ============================ v0.11 設定（ntfy / 區網 / 備份 / 語音） ============================

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase", default)]
pub struct NtfySettings {
    pub enabled: bool,
    pub server: String,
    pub topic: String,
    /// approval | schedule | patrol（巡邏含主動類）
    pub events: Vec<String>,
    pub quiet_bypass_approval: bool,
    /// ntfy server 需要驗證時，填「環境變數名稱」（值不落盤）
    pub auth_env: String,
    pub last_status: String,
    pub last_sent_at: i64,
}

impl Default for NtfySettings {
    fn default() -> Self {
        NtfySettings {
            enabled: false,
            server: "https://ntfy.sh".into(),
            topic: String::new(),
            events: vec!["approval".into(), "schedule".into(), "patrol".into()],
            quiet_bypass_approval: true,
            auth_env: String::new(),
            last_status: String::new(),
            last_sent_at: 0,
        }
    }
}


#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase", default)]
pub struct LanSettings {
    pub enabled: bool,
    pub port: u16,
    pub use_tls: bool,
}

impl Default for LanSettings {
    fn default() -> Self {
        LanSettings { enabled: false, port: 7789, use_tls: true }
    }
}


#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase", default)]
pub struct BackupSettings {
    pub auto_enabled: bool,
    pub interval_hours: i64,
    pub keep: usize,
    pub(crate) last_auto_at: i64,
    pub(crate) last_status: String,
}

impl Default for BackupSettings {
    fn default() -> Self {
        BackupSettings {
            auto_enabled: false,
            interval_hours: 24,
            keep: 7,
            last_auto_at: 0,
            last_status: String::new(),
        }
    }
}


#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct VoiceSettings {
    pub whisper_path: String,
    pub model_path: String,
    pub ffmpeg_path: String,
    pub language: String, // 空 = zh
}


#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct V11Settings {
    pub ntfy: NtfySettings,
    pub lan: LanSettings,
    pub backup: BackupSettings,
    pub voice: VoiceSettings,
}


fn v11_settings_path(home: &Path) -> PathBuf {
    home.join("v11-settings.json")
}


pub fn load_v11_settings(home: &Path) -> V11Settings {
    util::cached_file_text(&v11_settings_path(home))
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}


pub fn save_v11_settings(home: &Path, s: &V11Settings) -> Result<(), String> {
    let text = serde_json::to_string_pretty(s).map_err(|e| e.to_string())?;
    util::atomic_write(&v11_settings_path(home), text.as_bytes())
        .map_err(|e| format!("寫入 v11-settings.json 失敗：{}", e))
}
