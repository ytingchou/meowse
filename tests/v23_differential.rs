//! v0.23 層3 differential test：同一輸入走兩條路徑/兩份實作對照。
//! 含：搜尋分詞兩實作、SHA-256 兩實作、序列化往返、排序/排列不變、
//! cron 與暴力掃描、url codec 與參考實作、split_records 整批 vs 增量。
use meowse::{http, pi, store, util, v09, v10, v11};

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

// D1: 搜尋分詞 — tokenize 應等於 tokenize_tf 排序去重（兩實作語意對照）
#[test]
fn d1_tokenize_vs_tokenize_tf() {
    let alphabet: Vec<char> = "Hello world 喵斯助理 中文測試 abc123 Foo ".chars().collect();
    let mut rng = Rng::new(0xD101);
    for i in 0..2000 {
        let s = rng.text(&alphabet, 80);
        let mut expect = store::tokenize_tf(&s);
        expect.sort();
        expect.dedup();
        assert_eq!(store::tokenize(&s), expect, "iter {i} s={s:?}");
    }
}

// D2: SHA-256 兩份手寫實作（v09 附件 checksum / v11 加密層）必須一致
#[test]
fn d2_sha256_two_implementations_agree() {
    // 已知向量（FIPS 180-4 範例）
    assert_eq!(
        v09::sha256_hex(b""),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(
        v11::sha256_hex(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    let mut rng = Rng::new(0xD202);
    for i in 0..500 {
        // 含跨 block 邊界長度（55/56/64/119/120）
        let len = [0usize, 1, 55, 56, 57, 63, 64, 65, 119, 120, 128][i % 11] + (i / 11) % 3;
        let data: Vec<u8> = (0..len).map(|_| rng.next() as u8).collect();
        assert_eq!(v09::sha256_hex(&data), v11::sha256_hex(&data), "iter {i} len={len}");
        assert_eq!(v11::sha256(&data).len(), 32);
    }
}

// D3: 序列化往返 — Config/Db 預設值 JSON 往返兩次穩定（第二次起 idempotent）
#[test]
fn d3_store_serde_roundtrip_idempotent() {
    let cfg = store::Config::default();
    let v1 = serde_json::to_value(&cfg).unwrap();
    let cfg2: store::Config = serde_json::from_value(v1.clone()).unwrap();
    let v2 = serde_json::to_value(&cfg2).unwrap();
    assert_eq!(v1, v2, "Config 往返不穩定");
    // camelCase 契約抽查
    for key in ["deepPattern", "fastPattern", "bindAddr", "timezoneName", "networkPeerId"] {
        assert!(v1.get(key).is_some(), "Config JSON 缺 {key}");
    }
    // 缺欄位舊資料以 Default 補齊，再往返穩定
    let old: store::Config = serde_json::from_value(serde_json::json!({"port": 9999})).unwrap();
    assert_eq!(old.port, 9999);
    let w1 = serde_json::to_value(&old).unwrap();
    let old2: store::Config = serde_json::from_value(w1.clone()).unwrap();
    assert_eq!(w1, serde_json::to_value(&old2).unwrap());
}

// D4: cron_next vs 測試內暴力分鐘掃描（簡單欄位式參考實作）
#[test]
fn d4_cron_next_vs_brute_force() {
    fn field_ok(expr: &str, v: u32) -> bool {
        expr.split(',').any(|part| {
            let (range, step) = match part.split_once('/') {
                Some((r, s)) => (r, s.parse::<u32>().unwrap()),
                None => (part, 1),
            };
            let (lo, hi) = if range == "*" {
                (0, 59)
            } else if let Some((a, b)) = range.split_once('-') {
                (a.parse().unwrap(), b.parse().unwrap())
            } else {
                let x: u32 = range.parse().unwrap();
                (x, x)
            };
            v >= lo && v <= hi && (v - lo) % step == 0
        })
    }
    let mut rng = Rng::new(0xD404);
    for i in 0..200 {
        let minute = rng.below(60);
        let hour = rng.below(24);
        let expr = format!("{minute} {hour} * * *");
        let after = (rng.below(1_800_000_000) as i64) * 1000;
        let got = util::cron_next(&expr, after, 480).unwrap();
        // 暴力：逐分鐘找第一個命中（最多 2 天）
        let mut t = (after / 60_000 + 1) * 60_000;
        let expect = loop {
            let c = util::civil_from_ms(t, 480);
            if field_ok(&minute.to_string(), c.min) && c.hour as u64 == hour {
                break t;
            }
            t += 60_000;
            assert!(t - after <= 2 * 86_400_000, "iter {i} 暴力掃描超界");
        };
        assert_eq!(got, expect, "iter {i} expr={expr} after={after}");
    }
}

// D5: url_encode vs 參考實作；parse_range vs 參考實作
#[test]
fn d5_url_and_range_vs_reference() {
    fn ref_encode(s: &str) -> String {
        let mut out = String::new();
        for b in s.bytes() {
            if b.is_ascii_alphanumeric() || b"-_.~/".contains(&b) {
                out.push(b as char);
            } else {
                out.push_str(&format!("%{b:02X}"));
            }
        }
        out
    }
    let alphabet: Vec<char> = "ab %+/=?喵~".chars().collect();
    let mut rng = Rng::new(0xD505);
    for i in 0..1000 {
        let s = rng.text(&alphabet, 30);
        assert_eq!(http::url_encode(&s), ref_encode(&s), "iter {i} s={s:?}");
        let total = 1 + rng.below(5000);
        let a = rng.below(6000);
        let b = rng.below(6000);
        let expect = if a >= total || b < a {
            None
        } else {
            Some((a, b.min(total - 1)))
        };
        assert_eq!(
            http::parse_range(&format!("bytes={a}-{b}"), total),
            expect,
            "iter {i} a={a} b={b} total={total}"
        );
    }
}

// D6: split_records 整批 vs 任意切塊增量餵入，記錄序列必須相同
#[test]
fn d6_split_records_batch_vs_incremental() {
    let mut rng = Rng::new(0xD606);
    for i in 0..500 {
        let lines: Vec<String> = (0..rng.below(10))
            .map(|k| format!("{{\"type\":\"ev{k}\",\"n\":{}}}", rng.below(100)))
            .collect();
        let wire = if lines.is_empty() {
            String::new()
        } else {
            format!("{}\n", lines.join("\n"))
        };
        let (batch, rest) = pi::split_records(&wire);
        assert!(rest.is_empty(), "iter {i}");
        // 增量：隨機切塊，rest 帶到下一塊
        let mut acc = String::new();
        let mut got: Vec<String> = Vec::new();
        let bytes = wire.as_bytes();
        let mut pos = 0;
        while pos < bytes.len() {
            let step = 1 + rng.below(17) as usize;
            let end = (pos + step).min(bytes.len());
            // wire 為 ASCII，切點安全
            acc.push_str(&wire[pos..end]);
            let (recs, r) = pi::split_records(&acc);
            got.extend(recs);
            acc = r;
            pos = end;
        }
        assert_eq!(got, batch, "iter {i} wire={wire:?}");
        assert!(acc.is_empty(), "iter {i}");
    }
}

// D7: match_model 排列不變（唯一最佳時，洗牌後選到同一模型）；排序穩定對照
#[test]
fn d7_match_model_permutation_invariant() {
    let base = vec![
        serde_json::json!({"provider":"p","id":"claude-sonnet-5-5","name":"Sonnet 5.5"}),
        serde_json::json!({"provider":"p","id":"claude-opus-5-5","name":"Opus 5.5"}),
        serde_json::json!({"provider":"p","id":"other-x","name":"Other X"}),
    ];
    let mut rng = Rng::new(0xD707);
    for _ in 0..200 {
        let mut models = base.clone();
        // Fisher-Yates
        for k in (1..models.len()).rev() {
            let j = rng.below(k as u64 + 1) as usize;
            models.swap(k, j);
        }
        let (idx, _) = util::match_model(&models, "opus 5.5").unwrap();
        assert_eq!(models[idx]["id"], "claude-opus-5-5", "洗牌後應仍選 opus");
        let (idx, _) = util::match_model(&models, "sonnet 5.5").unwrap();
        assert_eq!(models[idx]["id"], "claude-sonnet-5-5");
    }
}

// D8: compare_versions 反對稱/自反；ct_eq vs ==；gzip 確定性
#[test]
fn d8_version_compare_and_determinism() {
    let mut rng = Rng::new(0xD808);
    for i in 0..1000 {
        let a = format!("{}.{}.{}", rng.below(3), rng.below(30), rng.below(30));
        let b = format!("{}.{}.{}", rng.below(3), rng.below(30), rng.below(30));
        assert_eq!(
            v10::compare_versions(&a, &b).signum(),
            -v10::compare_versions(&b, &a).signum(),
            "iter {i} a={a} b={b}"
        );
        assert_eq!(v10::compare_versions(&a, &a), 0, "iter {i}");
        let data = rng.bytes(200);
        assert_eq!(util::gzip_compress(&data), util::gzip_compress(&data), "iter {i} gzip 非確定");
        assert_eq!(util::deflate_fixed(&data), util::deflate_fixed(&data), "iter {i}");
        let other = rng.bytes(200);
        assert_eq!(v11::ct_eq(&data, &other), data == other, "iter {i}");
    }
}

// D9: 時間兩路徑 — fmt_local/parse_local 與 civil/ms_from_civil 一致
#[test]
fn d9_time_two_paths_agree() {
    let mut rng = Rng::new(0xD909);
    for i in 0..1000 {
        let ms = (rng.below(4_000_000_000) as i64) * 1000;
        let offset = [480i64, 0, 540, -480][rng.below(4) as usize];
        let via_fmt = util::parse_local(&util::fmt_local(ms, offset), offset).unwrap();
        let c = util::civil_from_ms(ms, offset);
        let via_civil = util::ms_from_civil(c.year, c.month, c.day, c.hour, c.min, offset);
        assert_eq!(via_fmt, via_civil, "iter {i} ms={ms} offset={offset}");
        assert_eq!(util::schedule_next("once", &ms.to_string(), 0, offset), Some(ms));
    }
}
