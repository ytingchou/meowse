// Phase3 拆分：自 src/browser.rs 機械搬移（原 mod tests），行為不變。
use super::*;

#[test]
fn sha1_and_base64_known_vectors() {
    // RFC 3174 / RFC 6455 範例
    let digest = sha1(b"abc");
    let hex: String = digest.iter().map(|b| format!("{:02x}", b)).collect();
    assert_eq!(hex, "a9993e364706816aba3e25717850c26c9cd0d89d");
    let accept = base64_encode(&sha1(b"dGhlIHNhbXBsZSBub25jZQ==258EAFA5-E914-47DA-95CA-C5AB0DC85B11"));
    assert_eq!(accept, "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=");
    assert_eq!(base64_encode(b"hello"), "aGVsbG8=");
    assert_eq!(base64_decode("aGVsbG8=").unwrap(), b"hello");
    assert_eq!(base64_decode(&base64_encode(&[0u8, 1, 2, 250, 251, 252])).unwrap(),
               vec![0, 1, 2, 250, 251, 252]);
    assert!(base64_decode("!!!").is_err());
}

#[test]
fn ws_frame_roundtrip_masking_and_lengths() {
    // 小 payload + masking
    let frame = encode_frame(1, b"hello", Some([1, 2, 3, 4]));
    assert_eq!(frame[1] & 0x80, 0x80, "client frame 必須 masking");
    let (decoded, consumed) = decode_frame(&frame).unwrap();
    assert_eq!(consumed, frame.len());
    assert!(decoded.fin);
    assert_eq!(decoded.opcode, 1);
    assert_eq!(decoded.payload, b"hello");
    // 中 payload（126 擴展長度）不 masking（server 方向）
    let payload = vec![b'x'; 300];
    let frame = encode_frame(2, &payload, None);
    let (decoded, _) = decode_frame(&frame).unwrap();
    assert_eq!(decoded.payload.len(), 300);
    // 大 payload（127 擴展長度）+ masking
    let payload = vec![b'y'; 70_000];
    let frame = encode_frame(1, &payload, Some([9, 8, 7, 6]));
    let (decoded, consumed) = decode_frame(&frame).unwrap();
    assert_eq!(consumed, frame.len());
    assert_eq!(decoded.payload, payload);
    // 資料不足回 None
    assert!(decode_frame(&frame[..10]).is_none());
    assert!(decode_frame(&[]).is_none());
}

#[test]
fn ws_fragmentation_and_ping_pong_frames() {
    // 手工組 fragmented message：text(fin=0,"hel") + continuation(fin=1,"lo") + ping
    let mut f1 = encode_frame(1, b"hel", None);
    f1[0] &= 0x7f; // fin=0
    let f2 = encode_frame(0, b"lo", None);
    let ping = encode_frame(9, b"hb", None);
    let pong = encode_frame(10, b"hb", Some([1, 1, 1, 1]));
    let mut buf = Vec::new();
    buf.extend_from_slice(&f1);
    buf.extend_from_slice(&ping);
    buf.extend_from_slice(&f2);
    let (a, n) = decode_frame(&buf).unwrap();
    assert!(!a.fin && a.opcode == 1 && a.payload == b"hel");
    buf.drain(..n);
    let (b, n) = decode_frame(&buf).unwrap();
    assert_eq!(b.opcode, 9);
    assert_eq!(b.payload, b"hb");
    buf.drain(..n);
    let (c, _) = decode_frame(&buf).unwrap();
    assert!(c.fin && c.opcode == 0 && c.payload == b"lo");
    // pong 回應 frame 可解
    let (p, _) = decode_frame(&pong).unwrap();
    assert_eq!(p.opcode, 10);
    assert_eq!(p.payload, b"hb");
}

#[test]
fn permission_defaults_and_explicit() {
    let mut cfg = BrowserConfig::default();
    // 新網域預設 ask
    assert_eq!(permission_for_url(&cfg, "https://example.com/a").1, "ask");
    assert_eq!(permission_for_url(&cfg, "https://sub.example.com:8443/a").0, "sub.example.com");
    // localhost / data / about 預設 allow
    assert_eq!(permission_for_url(&cfg, "http://127.0.0.1:8080/x").1, "allow");
    assert_eq!(permission_for_url(&cfg, "http://localhost/x").1, "allow");
    assert_eq!(permission_for_url(&cfg, "data:text/html,hi").1, "allow");
    assert_eq!(permission_for_url(&cfg, "about:blank").1, "allow");
    // 明確設定優先（含 localhost deny 也照擋）
    cfg.sites.insert("example.com".into(), "allow".into());
    cfg.sites.insert("127.0.0.1".into(), "deny".into());
    assert_eq!(permission_for_url(&cfg, "https://example.com/").1, "allow");
    assert_eq!(permission_for_url(&cfg, "http://127.0.0.1:9/").1, "deny");
}

#[test]
fn password_and_sensitive_detection() {
    assert!(is_sensitive_field("password", "", "", ""));
    assert!(is_sensitive_field("text", "cc-number", "", ""));
    assert!(is_sensitive_field("text", "one-time-code", "", ""));
    assert!(is_sensitive_field("text", "", "user_password", ""));
    assert!(is_sensitive_field("tel", "", "", "cardNumber"));
    assert!(!is_sensitive_field("text", "username", "user", "user"));
    assert!(!is_sensitive_field("email", "email", "email", ""));
    assert!(!is_sensitive_field("search", "", "q", ""));
}

#[test]
fn evaluate_guard_blocks_storage() {
    assert!(evaluate_guard("document.cookie").is_err());
    assert!(evaluate_guard("localStorage.getItem('x')").is_err());
    assert!(evaluate_guard("window.sessionStorage.length").is_err());
    assert!(evaluate_guard("indexedDB.open('db')").is_err());
    assert!(evaluate_guard("document . cookie").is_err());
    assert!(evaluate_guard("document.title").is_ok());
    assert!(evaluate_guard("document.querySelectorAll('a').length").is_ok());
}

#[test]
fn attach_only_localhost() {
    assert_eq!(validate_attach("127.0.0.1:9222").unwrap(), ("127.0.0.1".into(), 9222));
    assert!(validate_attach("localhost:9222").is_ok());
    assert!(validate_attach("[::1]:9222").is_ok());
    assert!(validate_attach("192.168.1.10:9222").is_err());
    assert!(validate_attach("example.com:9222").is_err());
    assert!(validate_attach("9222").is_err());
}

#[test]
fn url_host_and_log_scrubbing() {
    assert_eq!(url_host("https://User@Example.COM:443/a?b=1"), "example.com");
    assert_eq!(url_host("http://[::1]:8080/"), "::1");
    assert_eq!(url_host("data:text/html,x"), "data");
    assert_eq!(url_for_log("https://example.com/a?token=secret#x"), "https://example.com/a");
    assert_eq!(normalize_url("example.com"), "https://example.com");
    assert_eq!(normalize_url("127.0.0.1:8080/x"), "http://127.0.0.1:8080/x");
    assert_eq!(normalize_url("https://example.com"), "https://example.com");
}
