//! v0.23 層3 fuzz harness：固定 seed、可重現、零新依賴。
//! 對 JSON/HTTP/協定 parser 餵隨機與畸形輸入，斷言不 panic 且維持基本不變量。
//! http::parse_request 為私有，故 HTTP 目標走公開入口 serve_bind 黑箱 socket。
use meowse::{http, pi, store, util, v09, v10, v11, v20};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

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
}

/// 種子語料變異：截斷 / byte 翻轉 / 插入有趣 byte / 重複片段
fn mutate(rng: &mut Rng, seed: &[u8]) -> Vec<u8> {
    let mut out = seed.to_vec();
    for _ in 0..1 + rng.below(6) {
        match rng.below(4) {
            0 if !out.is_empty() => {
                let at = rng.below(out.len() as u64) as usize;
                out[at] ^= 1 << rng.below(8);
            }
            1 if !out.is_empty() => {
                let keep = rng.below(out.len() as u64 + 1) as usize;
                out.truncate(keep);
            }
            2 => {
                const INTERESTING: &[u8] = b"\n\r\x00\"{}[]:,0123456789-*/%+ =";
                let at = rng.below(out.len() as u64 + 1) as usize;
                out.insert(at, INTERESTING[rng.below(INTERESTING.len() as u64) as usize]);
            }
            _ if out.len() > 2 => {
                let at = rng.below(out.len() as u64) as usize;
                let chunk: Vec<u8> = out[at..(at + 8).min(out.len())].to_vec();
                out.extend_from_slice(&chunk);
            }
            _ => {}
        }
    }
    out
}

// F1: Pi RPC JSONL — split_records + 每行 JSON 解析不 panic，rest 無換行
#[test]
fn f1_fuzz_pi_jsonl_split_records() {
    let seeds: Vec<&[u8]> = vec![
        b"{\"type\":\"response\",\"success\":true,\"data\":{}}\n{\"type\":\"agent_start\"}\n",
        b"{\"type\":\"message_update\",\"delta\":\"hello\"}\r\n\r\n{\"type\":\"agent_end\"}",
        b"\n\n\n",
        b"not json at all\n{\"broken\":\n",
    ];
    let mut rng = Rng::new(0xF101);
    for i in 0..4000 {
        let seed = seeds[rng.below(seeds.len() as u64) as usize];
        let data = mutate(&mut rng, seed);
        let text = String::from_utf8_lossy(&data);
        let (records, rest) = pi::split_records(&text);
        assert!(!rest.contains('\n'), "iter {i} rest 含換行");
        for r in &records {
            assert!(!r.trim().is_empty() && !r.contains('\n'), "iter {i} record={r:?}");
            // 解析失敗可接受（呼叫端忽略壞行），panic 不可
            let _ = serde_json::from_str::<serde_json::Value>(r);
        }
    }
}

// F2: HTTP 公開元件 — url_decode / parse_range / accepts_gzip / Request::json / bind 正規化
#[test]
fn f2_fuzz_http_components() {
    let seeds: Vec<&[u8]> = vec![
        b"bytes=0-499", b"gzip, deflate;q=0", b"%E5%96%B5%E5%96%B5+%2B%",
        b"{\"a\":[1,2,{\"b\":\"c\"}]}", b"127.0.0.1", b"bytes=-100",
    ];
    let mut rng = Rng::new(0xF202);
    for i in 0..4000 {
        let seed = seeds[rng.below(seeds.len() as u64) as usize];
        let data = mutate(&mut rng, seed);
        let text = String::from_utf8_lossy(&data).into_owned();
        let _ = http::url_decode(&text);
        let _ = http::url_encode(&text);
        let total = rng.below(100_000);
        if let Some((s, e)) = http::parse_range(&text, total) {
            assert!(s <= e && e < total, "iter {i} text={text:?} total={total}");
        }
        if let Some(addr) = http::normalize_bind_addr(&text) {
            assert!(addr == "0.0.0.0" || addr == "127.0.0.1", "iter {i} addr={addr}");
        }
        let mut headers = std::collections::HashMap::new();
        headers.insert("accept-encoding".to_string(), text.clone());
        let req = http::Request {
            method: "GET".into(),
            path: "/".into(),
            http_version: "HTTP/1.1".into(),
            query: Default::default(),
            headers,
            body: data.clone(),
            peer: "127.0.0.1".into(),
        };
        let _ = http::accepts_gzip(&req);
        let _ = req.json(); // 壞 JSON 回 {}，不 panic
        let _ = req.header("Accept-Encoding");
    }
}

// F3: HTTP 黑箱 — 畸形請求打公開 server，之後正常請求仍 200
#[test]
fn f3_fuzz_http_server_blackbox() {
    let handler: http::Handler = Arc::new(|req: http::Request| {
        http::Response::json(200, &serde_json::json!({"ok": true, "path": req.path}))
    });
    let mut last_err = String::new();
    let mut started: Option<(u16, Arc<AtomicBool>)> = None;
    for _ in 0..8 {
        let probe = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = probe.local_addr().unwrap().port();
        drop(probe);
        let stop = Arc::new(AtomicBool::new(false));
        let stop2 = stop.clone();
        let h = handler.clone();
        std::thread::spawn(move || {
            let _ = http::serve_bind("127.0.0.1", port, h, stop2, None);
        });
        // 等 server 起來
        let mut ok = false;
        for _ in 0..50 {
            if TcpStream::connect(("127.0.0.1", port)).is_ok() {
                ok = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        if ok {
            started = Some((port, stop));
            break;
        }
        last_err = format!("port {port} 起不來");
        stop.store(true, Ordering::SeqCst);
    }
    let (port, stop) = started.unwrap_or_else(|| panic!("server 無法啟動: {last_err}"));

    let send = |payload: &[u8]| -> Vec<u8> {
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        s.set_write_timeout(Some(Duration::from_secs(3))).unwrap();
        let _ = s.write_all(payload);
        let _ = s.shutdown(std::net::Shutdown::Write);
        let mut buf = Vec::new();
        let _ = s.read_to_end(&mut buf);
        buf
    };

    let mut rng = Rng::new(0xF303);
    let seeds: Vec<Vec<u8>> = vec![
        b"GET /api/state HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n".to_vec(),
        b"POST /api/x HTTP/1.1\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello".to_vec(),
        b"GET /%E5%96%B5?q=a+b HTTP/1.0\r\n\r\n".to_vec(),
    ];
    for _ in 0..120 {
        let seed = &seeds[rng.below(seeds.len() as u64) as usize];
        let _ = send(&mutate(&mut rng, seed)); // 回應任意/關閉皆可，不可拖死 server
    }
    // 定向畸形：超長 header 行、超大 Content-Length、header 過多、非 UTF-8
    let _ = send(format!("GET / HTTP/1.1\r\nX: {}\r\n\r\n", "a".repeat(70_000)).as_bytes());
    let huge = send(b"POST / HTTP/1.1\r\nContent-Length: 999999999\r\nConnection: close\r\n\r\n");
    assert!(
        String::from_utf8_lossy(&huge).contains("413"),
        "超大 body 應 413，實得 {:?}",
        String::from_utf8_lossy(&huge[..huge.len().min(120)])
    );
    let many = (0..150).map(|i| format!("X-H{i}: v\r\n")).collect::<String>();
    let _ = send(format!("GET / HTTP/1.1\r\n{many}\r\n").as_bytes());
    let _ = send(&[0xff, 0xfe, 0x00, 0x01, b'\n', b'\n']);
    let _ = send(b"");

    // fuzz 後 server 仍健康
    let resp = send(b"GET /alive HTTP/1.1\r\nConnection: close\r\n\r\n");
    let text = String::from_utf8_lossy(&resp);
    assert!(text.contains("200") && text.contains("\"ok\":true"), "fuzz 後應 200，實得 {text:?}");
    stop.store(true, Ordering::SeqCst);
}

// F4: util 時間/排程 parser 變異不 panic；cron_next 只在 valid 時呼叫並限量
#[test]
fn f4_fuzz_util_parsers() {
    let seeds: Vec<&[u8]> = vec![
        b"2026-12-24 08:30", b"30 8 * * *", b"*/15 9-17 * * 1-5", b"2h",
        b"2026-02-29T23:59", b"0 0 31 2 *",
    ];
    let mut rng = Rng::new(0xF404);
    let mut cron_calls = 0;
    for _ in 0..4000 {
        let seed = seeds[rng.below(seeds.len() as u64) as usize];
        let data = mutate(&mut rng, seed);
        let text = String::from_utf8_lossy(&data).into_owned();
        let _ = util::parse_local(&text, 480);
        let _ = util::interval_ms(&text);
        let _ = util::schedule_next("once", &text, 0, 480);
        let _ = util::schedule_next("interval", &text, 0, 480);
        if util::cron_valid(&text) && cron_calls < 200 {
            cron_calls += 1;
            if let Some(next) = util::cron_next(&text, 1_700_000_000_000, 480) {
                assert!(next > 1_700_000_000_000 && next % 60_000 == 0, "expr={text:?}");
            }
        }
    }
}

// F5: DER / PEM / 憑證 parser 隨機 bytes 不 panic；ct_eq 與 == 一致
#[test]
fn f5_fuzz_der_pem_cert() {
    let mut rng = Rng::new(0xF505);
    for i in 0..4000 {
        let mut data = rng.bytes(200);
        // 半數加上 SEQUENCE 開頭提高深層解析覆蓋
        if i % 2 == 0 && data.len() > 4 {
            data[0] = 0x30;
            data[1] = 0x82;
        }
        if let Some((_node, used)) = v11::der_read(&data) {
            assert!(used <= data.len(), "iter {i} used={used}");
        }
        let _ = v11::der_children(&data);
        let _ = v11::parse_cert_der(&data);
        let _ = v11::parse_p256_private_key_der(&data);
        let text = String::from_utf8_lossy(&data).into_owned();
        let _ = v11::pem_decode_all(&text);
        let other = rng.bytes(32);
        assert_eq!(v11::ct_eq(&data, &other), data == other, "iter {i}");
    }
}

// F6: JSON Value 變異餵 v20 閘門 / v09 卡片驗證 / store 文字 parser 不 panic
#[test]
fn f6_fuzz_json_gates_and_text_parsers() {
    let seeds: Vec<&[u8]> = vec![
        br#"{"kind":"bot","name":"x","items":[{"title":"a"}]}"#,
        br#"{"config":{"theme":"dark"},"connectors":[]}"#,
        br#"{"title":"t","options":["a","b"],"question":"q?"}"#,
    ];
    let mut rng = Rng::new(0xF606);
    for _ in 0..3000 {
        let seed = seeds[rng.below(seeds.len() as u64) as usize];
        let data = mutate(&mut rng, seed);
        let text = String::from_utf8_lossy(&data).into_owned();
        let value: serde_json::Value =
            serde_json::from_slice(&data).unwrap_or(serde_json::json!({"raw": text}));
        let _ = v20::secret_scan(&value);
        let _ = v20::package_scan_gate(&value);
        let _ = v20::connector_import_preview(&value);
        let _ = v20::bot_package_validate(&value);
        let _ = v20::sanitize_diagnostic(&value, "/home/example");
        let _ = v20::settings_export_filter(&value);
        for kind in ["list", "agenda", "options", "nope"] {
            let _ = v09::validate_card(kind, &value);
        }
        let _ = store::tokenize(&text);
        let _ = store::tokenize_tf(&text);
        let _ = store::in_quiet_hours(&text, 1_700_000_000_000, 480);
        let name = v09::sanitize_attachment_name(&text);
        assert!(!name.is_empty() && !name.contains('/') && !name.contains('\\'));
        let (merged, cursor) = v09::dictation_insert(&text, 3, 1, "插入");
        assert!(cursor <= merged.chars().count());
        let _ = v10::parse_skill_meta(&text);
        let _ = v10::valid_skill_name(&text);
        let _ = v10::compare_versions(&text, "0.22.4");
        let _ = v10::checksum_for(&text, "meowse");
    }
}
