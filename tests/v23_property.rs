//! v0.23 層3 property-based 測試：手寫 seeded RNG（xorshift64*，零新依賴），
//! 對 util / http / store / pi 公開 API 測不變量。seed 固定，失敗可重現：
//! 每個 property 印出 seed 與迭代序號，assert 訊息含反例輸入。
use meowse::{http, pi, store, util};
use std::collections::HashSet;

struct Rng(u64);
impl Rng {
    fn new(seed: u64) -> Self {
        Rng(seed | 1)
    }
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    fn range(&mut self, lo: i64, hi: i64) -> i64 {
        lo + self.below((hi - lo) as u64) as i64
    }
    fn bytes(&mut self, max: usize) -> Vec<u8> {
        let n = self.below(max as u64 + 1) as usize;
        (0..n).map(|_| self.next() as u8).collect()
    }
    fn text(&mut self, alphabet: &[char], max: usize) -> String {
        let n = self.below(max as u64 + 1) as usize;
        (0..n)
            .map(|_| alphabet[self.below(alphabet.len() as u64) as usize])
            .collect()
    }
}

const ITERS: usize = 2000;

// P1: civil_from_ms <-> ms_from_civil 往返（到分鐘精度）+ 欄位範圍
#[test]
fn p1_civil_roundtrip_and_ranges() {
    let mut rng = Rng::new(0xC111);
    for i in 0..ITERS {
        // 1970..2100
        let ms = rng.range(0, 4_102_444_800_000);
        let offset = rng.range(-720, 841);
        let c = util::civil_from_ms(ms, offset);
        assert!((1..=12).contains(&c.month), "seed iter {i} ms={ms} month={}", c.month);
        assert!((1..=31).contains(&c.day), "iter {i} day={}", c.day);
        assert!(c.hour < 24 && c.min < 60 && c.sec < 60 && c.weekday < 7, "iter {i}");
        let back = util::ms_from_civil(c.year, c.month, c.day, c.hour, c.min, offset);
        assert_eq!(back, ms - ms.rem_euclid(60_000), "iter {i} ms={ms} offset={offset}");
        // fmt_local / date_key 形狀與 parse_local 往返
        let fmt = util::fmt_local(ms, offset);
        assert_eq!(fmt.len(), 16, "iter {i} fmt={fmt}");
        assert_eq!(util::parse_local(&fmt, offset), Some(back), "iter {i} fmt={fmt}");
        assert_eq!(util::date_key(ms, offset), &fmt[..10], "iter {i}");
    }
}

// P2: cron_next 嚴格大於 after、分鐘對齊、且命中欄位；cron_valid 與之相容
#[test]
fn p2_cron_next_invariants() {
    let exprs = [
        "30 8 * * *", "*/15 * * * *", "0 9 * * 1", "5 0 1 * *",
        "10-20/5 3 * * 0", "0 12 * * 7", "59 23 31 12 *",
    ];
    let mut rng = Rng::new(0xC202);
    for i in 0..400 {
        let expr = exprs[rng.below(exprs.len() as u64) as usize];
        assert!(util::cron_valid(expr), "iter {i} expr={expr}");
        let after = rng.range(0, 1_800_000_000_000);
        let offset = [480i64, 0, -300][rng.below(3) as usize];
        let next = util::cron_next(expr, after, offset)
            .unwrap_or_else(|| panic!("iter {i} expr={expr} after={after} 應有下一次"));
        assert!(next > after, "iter {i} expr={expr} next={next} after={after}");
        assert_eq!(next.rem_euclid(60_000), 0, "iter {i} next 未分鐘對齊");
        // 最小性：(after, next) 之間不應再有命中（只抽查簡單每日式，避免 O(n) 爆炸）
        if expr == "30 8 * * *" {
            let c = util::civil_from_ms(next, offset);
            assert_eq!((c.hour, c.min), (8, 30), "iter {i}");
            assert!(next - after <= 86_400_000, "iter {i} 每日 cron 間隔 >1 天");
        }
    }
    // 已知限制（文件明載「最多往後找一年」）：Feb 29 排程若下個閏日在
    // 366 天搜尋窗外回 None，排程建立端須知此上限，不是靜默假裝有下一次。
    let after_2026_03 = util::ms_from_civil(2026, 3, 1, 0, 0, 480);
    assert_eq!(util::cron_next("0 0 29 2 *", after_2026_03, 480), None);
    let after_2027_12 = util::ms_from_civil(2027, 12, 1, 0, 0, 480);
    let leap = util::cron_next("0 0 29 2 *", after_2027_12, 480).unwrap();
    assert_eq!(util::fmt_local(leap, 480), "2028-02-29 00:00");
    for bad in ["99 * * * *", "* * *", "*/0 * * * *", "a b c d e", "0 25 * * *", "", "0 0 0 * *"] {
        assert!(!util::cron_valid(bad), "bad={bad:?} 不應 valid");
        assert_eq!(util::cron_next(bad, 0, 480), None, "bad={bad:?}");
    }
}

// P3: interval_ms / schedule_next 精確換算；非法輸入回 None
#[test]
fn p3_interval_and_schedule() {
    let mut rng = Rng::new(0xC303);
    for i in 0..ITERS {
        let n = rng.range(1, 100_000);
        let (expr, mult) = match rng.below(4) {
            0 => (format!("{n}m"), 60_000i64),
            1 => (format!("{n}h"), 3_600_000),
            2 => (format!("{n}d"), 86_400_000),
            _ => (format!("{n}"), 60_000),
        };
        assert_eq!(util::interval_ms(&expr), Some(n * mult), "iter {i} expr={expr}");
        let after = rng.range(0, 1_800_000_000_000);
        assert_eq!(
            util::schedule_next("interval", &expr, after, 480),
            Some(after + n * mult),
            "iter {i}"
        );
    }
    // mutation 抽查首輪漏掉的覆蓋：大寫單位與前後空白也應可用
    assert_eq!(util::interval_ms("2H"), Some(7_200_000));
    assert_eq!(util::interval_ms(" 30M "), Some(1_800_000));
    assert_eq!(util::interval_ms("1D"), Some(86_400_000));
    for bad in ["0m", "-5m", "abc", "", "1.5h", "m"] {
        assert_eq!(util::interval_ms(bad), None, "bad={bad:?}");
    }
    assert_eq!(util::schedule_next("nope", "30m", 0, 480), None);
}

// P4: url_encode/decode 往返 + 編碼字元集
#[test]
fn p4_url_codec_roundtrip() {
    let alphabet: Vec<char> = "abZ09 %+/=?&#喵斯中文~_-.".chars().collect();
    let mut rng = Rng::new(0xC404);
    for i in 0..ITERS {
        let s = rng.text(&alphabet, 40);
        let enc = http::url_encode(&s);
        assert!(
            enc.chars().all(|c| c.is_ascii_alphanumeric() || "-_.~/%".contains(c)),
            "iter {i} s={s:?} enc={enc:?}"
        );
        assert_eq!(http::url_decode(&enc), s, "iter {i} s={s:?} enc={enc:?}");
    }
}

// P5: parse_range 結果必在 [0,total) 且 start<=end；標準形精確值
#[test]
fn p5_parse_range_bounds() {
    let mut rng = Rng::new(0xC505);
    for i in 0..ITERS {
        let total = rng.below(10_000);
        let a = rng.below(12_000);
        let b = rng.below(12_000);
        let header = match rng.below(3) {
            0 => format!("bytes={a}-{b}"),
            1 => format!("bytes={a}-"),
            _ => format!("bytes=-{b}"),
        };
        if let Some((s, e)) = http::parse_range(&header, total) {
            assert!(total > 0 && s <= e && e < total, "iter {i} {header} total={total} -> ({s},{e})");
        }
        // 精確語意
        if total > 0 && a < total {
            assert_eq!(
                http::parse_range(&format!("bytes={a}-"), total),
                Some((a, total - 1)),
                "iter {i}"
            );
            if b >= a {
                assert_eq!(
                    http::parse_range(&format!("bytes={a}-{b}"), total),
                    Some((a, b.min(total - 1))),
                    "iter {i}"
                );
            }
        }
    }
    assert_eq!(http::parse_range("bytes=0-1", 0), None);
    assert_eq!(http::parse_range("bytes=0-1,3-4", 100), None, "多段不支援");
}

// P6: tokenize 已排序去重、為 tokenize_tf 的子集；ascii 詞全小寫
#[test]
fn p6_tokenize_sorted_dedup_subset() {
    let alphabet: Vec<char> = "Hello WORLD foo123 喵斯助理中文 test 測試 ".chars().collect();
    let mut rng = Rng::new(0xC606);
    for i in 0..ITERS {
        let s = rng.text(&alphabet, 60);
        let toks = store::tokenize(&s);
        let mut sorted = toks.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(toks, sorted, "iter {i} s={s:?}");
        let tf: HashSet<String> = store::tokenize_tf(&s).into_iter().collect();
        assert!(toks.iter().all(|t| tf.contains(t)), "iter {i} s={s:?} toks={toks:?}");
        assert!(
            toks.iter().filter(|t| t.is_ascii()).all(|t| t.chars().all(|c| !c.is_ascii_uppercase())),
            "iter {i} toks={toks:?}"
        );
    }
}

// P7: crc32 單 bit 翻轉必變；fnv 空輸入為 offset basis；gzip 頭尾契約
#[test]
fn p7_crc_fnv_gzip() {
    assert_eq!(util::crc32(b""), 0);
    assert_eq!(util::fnv1a64(b""), 0xcbf2_9ce4_8422_2325);
    let mut rng = Rng::new(0xC707);
    for i in 0..500 {
        let mut data = rng.bytes(300);
        if data.is_empty() {
            data.push(1);
        }
        let before = util::crc32(&data);
        let pos = rng.below(data.len() as u64) as usize;
        data[pos] ^= 1 << rng.below(8);
        assert_ne!(util::crc32(&data), before, "iter {i} 單 bit 翻轉 CRC 未變");
        let gz = util::gzip_compress(&data);
        assert_eq!(&gz[..3], &[0x1f, 0x8b, 8], "iter {i} gzip magic/CM");
        let n = gz.len();
        assert_eq!(
            u32::from_le_bytes(gz[n - 8..n - 4].try_into().unwrap()),
            util::crc32(&data),
            "iter {i} gzip trailer CRC"
        );
        assert_eq!(
            u32::from_le_bytes(gz[n - 4..].try_into().unwrap()) as usize,
            data.len(),
            "iter {i} gzip ISIZE"
        );
        // 壓不動時 stored 上限：原文 + 每 65535 一塊 5B + 18B 頭尾（寬鬆界）
        assert!(gz.len() <= data.len() + data.len() / 100 + 128, "iter {i} gzip 膨脹過大");
    }
}

// P8: escape_html 不留裸 < > "；& 只出現在實體中
#[test]
fn p8_escape_html_no_raw_markup() {
    let alphabet: Vec<char> = "<>&\"'abc 喵/script".chars().collect();
    let mut rng = Rng::new(0xC808);
    for i in 0..ITERS {
        let s = rng.text(&alphabet, 50);
        let out = util::escape_html(&s);
        assert!(!out.contains(['<', '>', '"']), "iter {i} s={s:?} out={out:?}");
        let stripped = out
            .replace("&amp;", "")
            .replace("&lt;", "")
            .replace("&gt;", "")
            .replace("&quot;", "");
        assert!(!stripped.contains('&'), "iter {i} out={out:?} 有裸 &");
    }
}

// P9: split_records 記錄非空、rest 無換行、重組等於原輸入（去空白行/CR 後）
#[test]
fn p9_split_records_reconstruction() {
    let mut rng = Rng::new(0xC909);
    for i in 0..ITERS {
        let lines: Vec<String> = (0..rng.below(8))
            .map(|_| {
                let body = rng.text(&"abc {}:\"012".chars().collect::<Vec<_>>(), 20);
                if rng.below(4) == 0 { format!("{body}\r") } else { body }
            })
            .collect();
        let tail = rng.text(&"xyz".chars().collect::<Vec<_>>(), 5);
        let buf = if lines.is_empty() {
            tail.clone()
        } else {
            format!("{}\n{}", lines.join("\n"), tail)
        };
        let (records, rest) = pi::split_records(&buf);
        assert!(!rest.contains('\n'), "iter {i} rest 含換行");
        assert_eq!(rest, tail, "iter {i} buf={buf:?}");
        assert!(records.iter().all(|r| !r.trim().is_empty()), "iter {i}");
        let expect: Vec<String> = lines
            .iter()
            .map(|l| l.trim_end_matches('\r').to_string())
            .filter(|l| !l.trim().is_empty())
            .collect();
        assert_eq!(records, expect, "iter {i} buf={buf:?}");
    }
}

// P10: classify 單調性（追加內容不從 deep 變 fast）；match_model 索引界內
#[test]
fn p10_classify_monotonic_and_match_bounds() {
    let alphabet: Vec<char> = "分析架構重構 hello 喵 \n`".chars().collect();
    let mut rng = Rng::new(0xCA10);
    for i in 0..1000 {
        let s = rng.text(&alphabet, 100);
        let extra = rng.text(&alphabet, 100);
        if util::classify(&s).0 {
            assert!(util::classify(&format!("{s}{extra}")).0, "iter {i} s={s:?}");
        }
    }
    assert!(util::match_model(&[], "opus").is_none());
    for i in 0..500 {
        let models: Vec<serde_json::Value> = (0..1 + rng.below(6))
            .map(|k| serde_json::json!({"provider":"p","id":format!("model-{k}"),"name":format!("Model {k}")}))
            .collect();
        let (idx, _reason) = util::match_model(&models, "opus 5.5").unwrap();
        assert!(idx < models.len(), "iter {i} idx={idx}");
    }
}

// P11: new_id 唯一且帶前綴
#[test]
fn p11_new_id_unique_prefixed() {
    let mut seen = HashSet::new();
    for _ in 0..5000 {
        let id = util::new_id("v23");
        assert!(id.starts_with("v23-"), "id={id}");
        assert!(seen.insert(id), "new_id 重複");
    }
}
