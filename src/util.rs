use crate::effects;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// v0.23.1 B7：非互動子程序在 Windows 加 CREATE_NO_WINDOW，
/// 避免無主控台常駐（autostart/匣）時閃黑窗。creation_flags 是覆寫
/// 語意：呼叫端若之後還要設其他旗標（如程序樹 CREATE_NEW_PROCESS_GROUP），
/// 須 OR 合併（見 v15::configure_child_tree_with_flags），不可再單獨呼叫本函式覆寫。
/// 非 Windows 為 no-op。⚠️ Windows 未實機驗證。
pub(crate) const CREATE_NO_WINDOW: u32 = 0x0800_0000;
pub(crate) fn hide_console_window(cmd: &mut std::process::Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    {
        let _ = cmd;
    }
}

/// 建非互動子程序 Command（已套 hide_console_window），串接用法不變。
pub(crate) fn command_no_window<S: AsRef<std::ffi::OsStr>>(program: S) -> std::process::Command {
    let mut cmd = effects::command(program);
    hide_console_window(&mut cmd);
    cmd
}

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

/// v0.20.1：OS 強亂數 token（Windows BCryptGenRandom / Unix /dev/urandom，
/// 經 v11::random_hex）。失敗回 Err，絕不退回時間/pid 弱亂數。
pub fn random_token_result() -> Result<String, String> {
    crate::v11::random_hex(16)
}

/// 相容舊呼叫端：強亂數失敗時 panic 拒絕繼續（不產生可預測 token）。
/// 啟動路徑請用 random_token_result 顯示錯誤後退出。
pub fn random_token() -> String {
    random_token_result().expect("OS 強亂數不可用，拒絕產生弱 token")
}

/// 資料目錄：MEOWSE_HOME 覆寫；Windows %APPDATA%\Meowse；其他 ~/.meowse
pub fn home_dir() -> PathBuf {
    if let Ok(h) = effects::env_var("MEOWSE_HOME") {
        if !h.trim().is_empty() {
            return PathBuf::from(h);
        }
    }
    #[cfg(windows)]
    {
        if let Ok(appdata) = effects::env_var("APPDATA") {
            return PathBuf::from(appdata).join("Meowse");
        }
    }
    let home = effects::env_var("HOME")
        .or_else(|_| effects::env_var("USERPROFILE"))
        .unwrap_or_else(|_| ".".to_string());
    PathBuf::from(home).join(".meowse")
}

pub(crate) fn user_home() -> PathBuf {
    let home = effects::env_var("HOME")
        .or_else(|_| effects::env_var("USERPROFILE"))
        .unwrap_or_else(|_| ".".to_string());
    PathBuf::from(home)
}

/// H4：小設定檔文字快取（mtime+size 失效，外部改檔自動重讀）。
/// status/publish 每請求重讀 supervisor/update/v11 設定檔的解法；
/// 只快取文字，解析仍每次做（小 JSON），語意不變。檔案不存在回 None
/// 且不快取（建立後下次即讀到）。
pub(crate) fn cached_file_text(path: &Path) -> Option<String> {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, (u64, i128, String)>>> = OnceLock::new();
    let meta = effects::metadata(path).ok()?;
    let mtime_ns = meta.modified().ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos() as i128).unwrap_or(0);
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some((size, mt, text)) = cache.lock_recover().get(path).cloned() {
        if size == meta.len() && mt == mtime_ns {
            return Some(text);
        }
    }
    let text = effects::read_string(path).ok()?;
    cache.lock_recover()
        .insert(path.to_path_buf(), (meta.len(), mtime_ns, text.clone()));
    Some(text)
}

/// 原子寫入：先寫暫存檔再 rename，避免寫一半當機毀損。
/// v0.15 (S-9)：暫存名含 pid + thread id 雜湊 + 全域計數 + 隨機段，
/// 同程序多執行緒並行寫同一路徑不再共用暫存檔互撞。
pub fn atomic_write(path: &Path, data: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            effects::ensure_dir_all(parent)?;
        }
    }
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let file_name = path.file_name().map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".to_string());
    let tid = format!("{:?}", std::thread::current().id());
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let tmp = parent.join(format!(
        "{}.tmp{}-{:x}-{}-{}",
        file_name,
        effects::process_id(),
        fnv1a64(tid.as_bytes()),
        n,
        &random_token()[..8]
    ));
    let write_tmp = (|| -> std::io::Result<()> {
        let mut f = effects::create_file(&tmp)?;
        f.write_all(data)?;
        f.sync_all().ok();
        Ok(())
    })();
    if let Err(e) = write_tmp {
        let _ = effects::delete_file(&tmp);
        return Err(e);
    }
    let r = effects::move_path(&tmp, path).or_else(|_| {
        // Windows 上 rename 不能覆寫既有檔案，先移除再 rename
        let _ = effects::delete_file(path);
        effects::move_path(&tmp, path)
    });
    match &r {
        Ok(()) => sync_dir(parent),
        Err(_) => { let _ = effects::delete_file(&tmp); }
    }
    r
}

// ---------- v0.15 (S-10)：sidecar 損壞備份共用 helper ----------
// sidecar 設定檔（v08/v11/v12/workflows 等）load 失敗不得靜默重置：
// 檔案存在但讀取/解析失敗時，先把壞檔搬到 `<name>.bak-<時間>` 保留證據
// 並 eprintln 通知，再回預設值；檔案不存在是正常首啟，不備份、不吵。

/// 把損壞的 sidecar 檔備份為同目錄 `<檔名>.bak-<now_ms>`（撞名加計數）。
/// 成功回傳備份路徑；原檔不存在或備份失敗回 None。優先 rename（壞檔
/// 離開原位，下次 load 不會重複備份、之後 save 寫全新檔），rename
/// 失敗（如唯讀目錄）退回 copy。
fn backup_corrupt_file(path: &Path) -> Option<PathBuf> {
    if !effects::path_exists(&(path)) {
        return None;
    }
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let file_name = path.file_name().map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".to_string());
    let stamp = now_ms();
    for attempt in 0..100u32 {
        let bak = if attempt == 0 {
            parent.join(format!("{}.bak-{}", file_name, stamp))
        } else {
            parent.join(format!("{}.bak-{}-{}", file_name, stamp, attempt))
        };
        if effects::path_exists(&(bak)) {
            continue;
        }
        if effects::move_path(path, &bak).is_ok() || effects::copy(path, &bak).is_ok() {
            effects::log!("[meowse] {} 損壞無法解析，已備份至 {}，改用預設值",
                path.display(), bak.display());
            sync_dir(parent);
            return Some(bak);
        }
        return None;
    }
    None
}

/// 讀 sidecar JSON：不存在回 None；存在但損壞先備份壞檔再回 None。
fn load_json_sidecar<T: serde::de::DeserializeOwned>(path: &Path) -> Option<T> {
    let text = match effects::read_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        Err(_) => {
            backup_corrupt_file(path);
            return None;
        }
    };
    match serde_json::from_str::<T>(&text) {
        Ok(v) => Some(v),
        Err(_) => {
            backup_corrupt_file(path);
            None
        }
    }
}

/// `load_json_sidecar` 的預設值版，供各 sidecar load 直接接。
pub fn load_json_sidecar_or_default<T: serde::de::DeserializeOwned + Default>(path: &Path) -> T {
    load_json_sidecar(path).unwrap_or_default()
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

// ---------- v0.8：CRC32 / FNV-1a / 手寫 DEFLATE gzip（零新依賴） ----------
// 選型：rusqlite/flate2 需下載 crate（公司離線、registry 只快取 serde），
// 且 SQLite C 交叉編譯 Windows 風險高；journal+gzip 手寫可控、binary 增量小。

/// CRC-32 (IEEE 802.3，多項式 0xEDB88320)，journal 紀錄與 gzip 尾共用。
pub fn crc32(data: &[u8]) -> u32 {
    static TABLE: std::sync::OnceLock<[u32; 256]> = std::sync::OnceLock::new();
    let table = TABLE.get_or_init(|| {
        let mut t = [0u32; 256];
        for (i, e) in t.iter_mut().enumerate() {
            let mut c = i as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            }
            *e = c;
        }
        t
    });
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc = table[((crc ^ b as u32) & 0xff) as usize] ^ (crc >> 8);
    }
    crc ^ 0xFFFF_FFFF
}

/// FNV-1a 64：entity 變更偵測與 ETag 用（非密碼學用途）。
pub fn fnv1a64(data: &[u8]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for &b in data {
        h ^= b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// fsync 目錄（讓 rename/create 本身落盤）；Windows 無此概念，忽略錯誤。
pub(crate) fn sync_dir(dir: &Path) {
    #[cfg(unix)]
    {
        if let Ok(f) = effects::open_file(dir) {
            let _ = f.sync_all();
        }
    }
    #[cfg(not(unix))]
    {
        let _ = dir;
    }
}

struct BitWriter {
    out: Vec<u8>,
    acc: u32,
    nbits: u32,
}
impl BitWriter {
    pub(super) fn new(cap: usize) -> Self {
        BitWriter { out: Vec::with_capacity(cap), acc: 0, nbits: 0 }
    }
    /// DEFLATE 位元序：一般欄位 LSB-first。
    fn bits(&mut self, val: u32, n: u32) {
        self.acc |= val << self.nbits;
        self.nbits += n;
        while self.nbits >= 8 {
            self.out.push((self.acc & 0xff) as u8);
            self.acc >>= 8;
            self.nbits -= 8;
        }
    }
    /// Huffman 碼在 DEFLATE 中以 MSB-first 寫入（位元反轉後走 LSB 通道）。
    fn huff(&mut self, code: u32, n: u32) {
        let rev = code.reverse_bits() >> (32 - n);
        self.bits(rev, n);
    }
    fn finish(mut self) -> Vec<u8> {
        if self.nbits > 0 {
            self.out.push((self.acc & 0xff) as u8);
        }
        self.out
    }
}

/// 固定 Huffman literal/length 碼（RFC 1951 §3.2.6）。
fn fixed_lit_code(sym: u16) -> (u32, u32) {
    match sym {
        0..=143 => (0x30 + sym as u32, 8),
        144..=255 => (0x190 + (sym as u32 - 144), 9),
        256..=279 => (sym as u32 - 256, 7),
        _ => (0xC0 + (sym as u32 - 280), 8),
    }
}
const LEN_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115,
    131, 163, 195, 227, 258,
];
const LEN_EXTRA: [u32; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u32; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12,
    13, 13,
];

/// DEFLATE 壓縮（單一固定 Huffman block + LZ77 hash-chain + lazy matching）。
/// 組裝後首頁 HTML 實測壓縮率見 tests/v08a；不做動態 Huffman（複雜度/收益比差，
/// 固定碼對 HTML/JSON 已接近 gzip -6 的九成效果）。
pub fn deflate_fixed(data: &[u8]) -> Vec<u8> {
    let mut w = BitWriter::new(data.len() / 3 + 64);
    w.bits(1, 1); // BFINAL
    w.bits(0b01, 2); // BTYPE=fixed
    if data.is_empty() {
        let (c, n) = fixed_lit_code(256);
        w.huff(c, n);
        return w.finish();
    }
    const HASH_BITS: u32 = 15;
    const HASH_SIZE: usize = 1 << HASH_BITS;
    let hash3 = |d: &[u8], i: usize| -> usize {
        let v = (d[i] as u32) << 16 | (d[i + 1] as u32) << 8 | d[i + 2] as u32;
        ((v.wrapping_mul(0x9E37_79B1)) >> (32 - HASH_BITS)) as usize
    };
    let mut head = vec![-1i32; HASH_SIZE];
    let mut prev = vec![-1i32; data.len()];
    let find_match = |head: &[i32], prev: &[i32], pos: usize| -> (usize, usize) {
        // 回傳 (len, dist)；len<3 表示無可用匹配
        if pos + 3 > data.len() {
            return (0, 0);
        }
        let max_len = (data.len() - pos).min(258);
        let mut best_len = 2usize;
        let mut best_dist = 0usize;
        let mut cand = head[hash3(data, pos)];
        let mut chain = 0;
        while cand >= 0 && chain < 1024 {
            let c = cand as usize;
            let dist = pos - c;
            if dist > 32768 {
                break;
            }
            // 先比尾端快速淘汰
            if data[c + best_len] == data[pos + best_len] && data[c] == data[pos] {
                let mut len = 0;
                while len < max_len && data[c + len] == data[pos + len] {
                    len += 1;
                }
                if len > best_len {
                    best_len = len;
                    best_dist = dist;
                    if len >= max_len || len >= 128 {
                        break;
                    }
                }
            }
            cand = prev[c];
            chain += 1;
        }
        if best_len >= 3 {
            (best_len, best_dist)
        } else {
            (0, 0)
        }
    };
    let insert = |head: &mut [i32], prev: &mut [i32], pos: usize| {
        if pos + 3 <= data.len() {
            let h = hash3(data, pos);
            prev[pos] = head[h];
            head[h] = pos as i32;
        }
    };
    let emit_match = |w: &mut BitWriter, len: usize, dist: usize| {
        let li = (0..29).rev().find(|&i| LEN_BASE[i] as usize <= len).unwrap();
        let (c, n) = fixed_lit_code(257 + li as u16);
        w.huff(c, n);
        if LEN_EXTRA[li] > 0 {
            w.bits((len - LEN_BASE[li] as usize) as u32, LEN_EXTRA[li]);
        }
        let di = (0..30).rev().find(|&i| DIST_BASE[i] as usize <= dist).unwrap();
        w.huff(di as u32, 5);
        if DIST_EXTRA[di] > 0 {
            w.bits((dist - DIST_BASE[di] as usize) as u32, DIST_EXTRA[di]);
        }
    };
    let mut pos = 0usize;
    while pos < data.len() {
        let (len, dist) = find_match(&head, &prev, pos);
        if len >= 3 {
            // lazy：下一個位置有更長匹配就先吐 literal
            insert(&mut head, &mut prev, pos);
            if pos + 1 < data.len() {
                let (len2, _) = find_match(&head, &prev, pos + 1);
                if len2 > len {
                    let (c, n) = fixed_lit_code(data[pos] as u16);
                    w.huff(c, n);
                    pos += 1;
                    continue;
                }
            }
            emit_match(&mut w, len, dist);
            for p in pos + 1..(pos + len).min(data.len()) {
                insert(&mut head, &mut prev, p);
            }
            pos += len;
        } else {
            insert(&mut head, &mut prev, pos);
            let (c, n) = fixed_lit_code(data[pos] as u16);
            w.huff(c, n);
            pos += 1;
        }
    }
    let (c, n) = fixed_lit_code(256);
    w.huff(c, n);
    w.finish()
}

/// gzip 包裝（RFC 1952）：header + DEFLATE + CRC32 + ISIZE。
/// 壓不動（隨機資料）時改 stored block，保證不比原文大太多。
pub fn gzip_compress(data: &[u8]) -> Vec<u8> {
    let deflated = deflate_fixed(data);
    let body = if deflated.len() < data.len() + data.len() / 100 + 64 {
        deflated
    } else {
        // stored blocks（每塊 ≤65535）
        let mut out = Vec::with_capacity(data.len() + data.len() / 65535 * 5 + 5);
        let mut chunks = data.chunks(65535).peekable();
        if data.is_empty() {
            out.extend_from_slice(&[1, 0, 0, 0xff, 0xff]);
        }
        while let Some(chunk) = chunks.next() {
            out.push(if chunks.peek().is_none() { 1 } else { 0 });
            out.extend_from_slice(&(chunk.len() as u16).to_le_bytes());
            out.extend_from_slice(&(!(chunk.len() as u16)).to_le_bytes());
            out.extend_from_slice(chunk);
        }
        out
    };
    let mut out = Vec::with_capacity(body.len() + 18);
    out.extend_from_slice(&[0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 255]); // ID1 ID2 CM FLG MTIME XFL OS
    out.extend_from_slice(&body);
    out.extend_from_slice(&crc32(data).to_le_bytes());
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out
}

/// Poison 復原鎖定：與 `.lock().unwrap_or_else(|e| e.into_inner())` 行為完全相同，
/// 統一 600+ 處重複模式（Phase2）。Mutex 用 lock_recover，
/// RwLock 用 read_recover / write_recover。
pub trait LockExt<T> {
    fn lock_recover(&self) -> std::sync::MutexGuard<'_, T>;
}
impl<T> LockExt<T> for std::sync::Mutex<T> {
    fn lock_recover(&self) -> std::sync::MutexGuard<'_, T> {
        self.lock().unwrap_or_else(|e| e.into_inner())
    }
}
pub(crate) trait RwLockExt<T> {
    fn read_recover(&self) -> std::sync::RwLockReadGuard<'_, T>;
    fn write_recover(&self) -> std::sync::RwLockWriteGuard<'_, T>;
}
impl<T> RwLockExt<T> for std::sync::RwLock<T> {
    fn read_recover(&self) -> std::sync::RwLockReadGuard<'_, T> {
        self.read().unwrap_or_else(|e| e.into_inner())
    }
    fn write_recover(&self) -> std::sync::RwLockWriteGuard<'_, T> {
        self.write().unwrap_or_else(|e| e.into_inner())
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
