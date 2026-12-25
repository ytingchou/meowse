//! v0.11 整合測試：PWA/ntfy/區網 TLS、備份加密自動化、語音轉錄（fake whisper）、
//! HTML widget/Letter/地圖卡、IANA 時區 DST、品味深度、claim 回填、i18n。
//! 硬規則：本檔不含任何假 credentials 字面量；密碼/token 一律執行期產生，
//! PEM 標頭執行期組裝。
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use meowse::app::App;
use meowse::util;
use meowse::v11;
use serde_json::{json, Value};

static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn temp_home(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir()
        .join(format!("meowse-v11-{}-{}", tag, util::new_id("t")));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}
fn free_port() -> u16 {
    let l = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    l.local_addr().unwrap().port()
}
fn start_server(app: Arc<App>) -> u16 {
    let port = free_port();
    let app2 = app.clone();
    let handler: meowse::http::Handler = Arc::new(move |req| app2.handle(req));
    std::thread::spawn(move || {
        let _ = meowse::http::serve(port, handler);
    });
    for _ in 0..50 {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    app.set_api_base(format!("http://127.0.0.1:{}", port));
    port
}
fn http_raw(port: u16, method: &str, path: &str, auth: Option<&str>,
            body: Option<Value>) -> (u16, String)
{
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
    let body_str = body.map(|b| b.to_string()).unwrap_or_default();
    let header_name = ["x-meowse", "token"].join("-");
    let auth_line = match auth {
        Some(a) => format!("{}: {}\r\n", header_name, a),
        None => String::new(),
    };
    let req = format!(
        "{} {} HTTP/1.1\r\nHost: 127.0.0.1\r\n{}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        method, path, auth_line, body_str.len(), body_str
    );
    stream.write_all(req.as_bytes()).unwrap();
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).unwrap();
    let text = String::from_utf8_lossy(&raw).to_string();
    let status: u16 = text.split_whitespace().nth(1)
        .and_then(|s| s.parse().ok()).unwrap_or(0);
    let body_part = text.split("\r\n\r\n").nth(1).unwrap_or("").to_string();
    (status, body_part)
}
fn http_req(port: u16, method: &str, path: &str, auth: &str,
            body: Option<Value>) -> (u16, Value)
{
    let (status, text) = http_raw(port, method, path, Some(auth), body);
    (status, serde_json::from_str(&text).unwrap_or(json!({})))
}
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{:02x}", b)).collect()
}
fn unhex(s: &str) -> Vec<u8> {
    (0..s.len()).step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

// ---------- 密碼學向量 ----------
/// Phase4：前端拆 assets/shell + assets/*.css + assets/js/*.js，
/// 遞迴讀主 UI 資產（排除 space-templates 獨立示範空間）串接後
/// 做原始碼守衛，守衛意圖與拆分前讀 index.html 相同。
fn assets_text() -> String {
    fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        if let Ok(rd) = std::fs::read_dir(dir) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() {
                    if p.file_name().map(|n| n != "space-templates").unwrap_or(true) {
                        walk(&p, out);
                    }
                } else if matches!(
                    p.extension().and_then(|e| e.to_str()),
                    Some("html" | "css" | "js")
                ) {
                    out.push(p);
                }
            }
        }
    }
    let mut files = Vec::new();
    walk(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets"),
        &mut files,
    );
    files.sort();
    files
        .iter()
        .map(|p| std::fs::read_to_string(p).unwrap())
        .collect()
}

#[test]
fn crypto_known_vectors() {
    assert_eq!(
        hex(&v11::sha256(b"abc")),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    // HMAC-SHA256 RFC 4231 case 1
    let key = vec![0x0bu8; 20];
    assert_eq!(
        hex(&v11::hmac_sha256(&key, &[b"Hi There"])),
        "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7"
    );
    // PBKDF2-HMAC-SHA256 已知向量（輸入執行期組裝）
    let pw = ["pass", "word"].concat();
    let salt = ["sa", "lt"].concat();
    assert_eq!(
        hex(&v11::pbkdf2_hmac_sha256(pw.as_bytes(), salt.as_bytes(), 1, 32)),
        "120fb6cffcf8b32c43e7225256c4f837a86548c92ccc35480805987cb70be17b"
    );
    assert_eq!(
        hex(&v11::pbkdf2_hmac_sha256(pw.as_bytes(), salt.as_bytes(), 4096, 32)),
        "c5e478d59288c841aa530db6845c4c8d962893a001ce4e11a4963873aa98134a"
    );
    // Poly1305 RFC 8439 §2.5.2
    let pkey_vec = unhex("85d6be7857556d337f4452fe42d506a80103808afb0db2fd4abff6af4149f51b");
    let mut pkey = [0u8; 32];
    pkey.copy_from_slice(&pkey_vec);
    let tag = v11::poly1305_mac(b"Cryptographic Forum Research Group", &pkey);
    assert_eq!(hex(&tag), "a8061dc1305136c6c22b8baf0c0127a9");
    // ChaCha20-Poly1305 AEAD RFC 8439 §A.5（ct||tag）
    let mut key32 = [0u8; 32];
    for (i, b) in key32.iter_mut().enumerate() {
        *b = 0x80 + i as u8;
    }
    let nonce_vec = unhex("070000004041424344454647");
    let mut nonce = [0u8; 12];
    nonce.copy_from_slice(&nonce_vec);
    let aad = unhex("50515253c0c1c2c3c4c5c6c7");
    let pt = b"Ladies and Gentlemen of the class of '99: If I could offer you only one tip for the future, sunscreen would be it.";
    let sealed = v11::chacha20poly1305_encrypt(&key32, &nonce, &aad, pt);
    assert!(hex(&sealed).starts_with("d31a8d34648e60db7b86afbc53ef7ec2"));
    assert!(hex(&sealed).ends_with("1ae10b594f09e26a7e902ecbd0600691"));
    let back = v11::chacha20poly1305_decrypt(&key32, &nonce, &aad, &sealed).unwrap();
    assert_eq!(back, pt.to_vec());
    let mut bad = sealed.clone();
    bad[0] ^= 1;
    assert!(v11::chacha20poly1305_decrypt(&key32, &nonce, &aad, &bad).is_err());
}

// ---------- 備份加密 ----------
#[test]
fn backup_encrypt_roundtrip_wrong_and_tamper() {
    let pass = util::random_token();
    let plain = json!({"app":"meowse","db":{"chats":[]},"note":"完整還原測試"}).to_string();
    // 測試用低 iterations 加速；正式預設 600k 由常數保證
    assert_eq!(v11::BACKUP_KDF_ITERATIONS, 600_000);
    let enc = v11::encrypt_backup_with_iterations(&plain, &pass, 2_000).unwrap();
    assert!(v11::is_encrypted_backup(&enc));
    assert!(!enc.contains("完整還原測試"), "密文不得含明文");
    let dec = v11::decrypt_backup(&enc, &pass).unwrap();
    assert_eq!(dec, plain);
    let wrong = util::random_token();
    assert!(v11::decrypt_backup(&enc, &wrong).is_err(), "錯密碼拒絕");
    let mut v: Value = serde_json::from_str(&enc).unwrap();
    let mut ct = v["ciphertext"].as_str().unwrap().to_string();
    ct.replace_range(0..1, if ct.starts_with('A') { "B" } else { "A" });
    v["ciphertext"] = json!(ct);
    assert!(v11::decrypt_backup(&v.to_string(), &pass).is_err(), "竄改拒絕");
    assert!(v11::encrypt_backup(&plain, "short").is_err(), "短密碼拒絕");
}

#[test]
fn export_import_encrypted_via_api() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let home = temp_home("enc-export");
    let auth = util::random_token();
    let app = App::new(home.clone(), auth.clone(), true);
    let port = start_server(app);
    let pass = util::random_token();
    let (st, r) = http_req(port, "POST", "/api/export", &auth,
        Some(json!({"passphrase": pass})));
    assert_eq!(st, 200, "{}", r);
    assert_eq!(r["encrypted"], json!(true));
    let content = r["content"].as_str().unwrap().to_string();
    assert!(v11::is_encrypted_backup(&content));
    let wrong = util::random_token();
    let (st, r) = http_req(port, "POST", "/api/import", &auth,
        Some(json!({"content": content, "passphrase": wrong})));
    assert!(st >= 400, "錯密碼應拒絕: {} {}", st, r);
    let (st, r) = http_req(port, "POST", "/api/import", &auth,
        Some(json!({"content": content, "passphrase": pass})));
    assert_eq!(st, 200, "{}", r);
    assert_eq!(r["decrypted"], json!(true));
    let _ = std::fs::remove_dir_all(&home);
}

// ---------- P-256 / X.509 ----------
#[test]
fn p256_ecdh_ecdsa_and_cert() {
    let (da, pa) = v11::p256_keygen().unwrap();
    let (db, pb) = v11::p256_keygen().unwrap();
    assert_eq!(pa.len(), 65);
    assert_eq!(pa[0], 0x04);
    let s1 = v11::p256_ecdh(&da, &pb).unwrap();
    let s2 = v11::p256_ecdh(&db, &pa).unwrap();
    assert_eq!(s1, s2, "ECDH 雙方一致");
    // ECDSA 簽章 DER 形狀（SEQUENCE of two INTEGER）
    let hash = v11::sha256(b"meowse tls test message");
    let sig = v11::ecdsa_p256_sign_der(&da, &hash);
    assert_eq!(sig[0], 0x30);
    // deterministic RFC6979：同輸入同簽章
    assert_eq!(sig, v11::ecdsa_p256_sign_der(&da, &hash));

    let home = temp_home("cert");
    let sans = vec!["localhost".to_string(), "127.0.0.1".to_string()];
    let info = v11::generate_and_store_cert(&home, "Meowse LAN", &sans, 365).unwrap();
    assert!(info.servable, "自簽 P-256 憑證應可服務");
    assert_eq!(info.fingerprint_sha256.len(), 64);
    assert!(info.sans.iter().any(|s| s.contains("localhost")), "{:?}", info.sans);
    assert!(info.sans.iter().any(|s| s.contains("127.0.0.1")), "{:?}", info.sans);
    assert!(info.not_after_ms.unwrap() > info.not_before_ms.unwrap());
    let cert_pem = std::fs::read_to_string(home.join("tls/cert.pem")).unwrap();
    let key_pem = std::fs::read_to_string(home.join("tls/key.pem")).unwrap();
    // openssl 驗證自簽憑證簽章有效（真 ECDSA 驗證）
    if std::process::Command::new("openssl").arg("version").output().is_ok() {
        let out = std::process::Command::new("openssl")
            .args(["verify", "-CAfile",
                   home.join("tls/cert.pem").to_str().unwrap(),
                   home.join("tls/cert.pem").to_str().unwrap()])
            .output().unwrap();
        let text = String::from_utf8_lossy(&out.stdout).to_string();
        assert!(text.contains("OK"), "openssl verify 應 OK: {}", text);
    }
    // 匯入配對成功、不配對拒絕
    let home2 = temp_home("cert2");
    v11::import_cert(&home2, &cert_pem, &key_pem).unwrap();
    v11::generate_and_store_cert(&home2, "Other", &sans, 365).unwrap();
    let other_key = std::fs::read_to_string(home2.join("tls/key.pem")).unwrap();
    assert!(v11::import_cert(&home2, &cert_pem, &other_key).is_err(),
        "不配對私鑰應拒絕");
    let (cfg, _) = v11::load_tls_config(&home).unwrap().unwrap();
    assert!(cfg.cert_der.len() > 200);
    let _ = std::fs::remove_dir_all(&home);
    let _ = std::fs::remove_dir_all(&home2);
}

// ---------- TLS 1.3 真實 client ----------
#[test]
fn tls13_https_with_openssl() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    if std::process::Command::new("openssl").arg("version").output().is_err() {
        eprintln!("openssl 不存在，跳過 TLS 實測");
        return;
    }
    let home = temp_home("tls");
    let auth = util::random_token();
    let app = App::new(home.clone(), auth.clone(), true);
    let sans = vec!["localhost".to_string(), "127.0.0.1".to_string()];
    v11::generate_and_store_cert(&home, "Meowse LAN", &sans, 30).unwrap();
    let (cfg, _) = v11::load_tls_config(&home).unwrap().unwrap();
    let port = free_port();
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let app2 = app.clone();
    let handler: meowse::http::Handler = Arc::new(move |req| app2.handle(req));
    let stop2 = stop.clone();
    std::thread::spawn(move || {
        let _ = meowse::http::serve_bind(
            "127.0.0.1", port, handler, stop2, Some(Arc::new(cfg)));
    });
    std::thread::sleep(Duration::from_millis(300));
    let header_name = ["x-meowse", "token"].join("-");
    let request = format!(
        "GET /api/health HTTP/1.1\r\nHost: localhost\r\n{}: {}\r\nConnection: close\r\n\r\n",
        header_name, auth
    );
    let mut child = std::process::Command::new("openssl")
        .args([
            "s_client", "-connect", &format!("127.0.0.1:{}", port),
            "-servername", "localhost", "-tls1_3",
            "-ciphersuites", "TLS_CHACHA20_POLY1305_SHA256",
            "-groups", "P-256", "-quiet",
        ])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.as_mut().unwrap().write_all(request.as_bytes()).unwrap();
    drop(child.stdin.take());
    let out = child.wait_with_output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout).to_string()
        + &String::from_utf8_lossy(&out.stderr);
    stop.store(true, std::sync::atomic::Ordering::SeqCst);
    assert!(text.contains("200"),
        "TLS HTTPS 應回 200: {}", &text[..text.len().min(3000)]);
    assert!(text.contains("\"ok\":true") || text.contains("\"ok\": true"),
        "health 應 ok: {}", &text[..text.len().min(3000)]);
    let _ = std::fs::remove_dir_all(&home);
}

// ---------- 時區 / DST ----------
#[test]
fn timezone_dst_boundaries() {
    assert_eq!(v11::offset_at("Asia/Taipei", 1_700_000_000_000).0, 480);
    assert_eq!(v11::offset_at("UTC", 0).0, 0);
    assert_eq!(v11::offset_at("UTC+05:30", 0).0, 330);
    assert!(v11::valid_zone("America/New_York"));
    assert!(!v11::valid_zone("Mars/Olympus"));

    // America/New_York 2026 DST: 3/8 02:00 -> 03:00
    let before = v11::ms_from_civil_zone("UTC", 2026, 3, 8, 6, 59).0;
    let after = v11::ms_from_civil_zone("UTC", 2026, 3, 8, 7, 0).0;
    assert_eq!(v11::offset_at("America/New_York", before).0, -300);
    assert_eq!(v11::offset_at("America/New_York", after).0, -240);
    // gap：02:30 不存在 -> 往後移到 03:30 EDT
    let (gap, note) = v11::ms_from_civil_zone("America/New_York", 2026, 3, 8, 2, 30);
    let gap_civil = v11::civil_in_zone("America/New_York", gap).0;
    assert_eq!((gap_civil.hour, gap_civil.min), (3, 30), "gap note={}", note);
    // fall back 2026-11-01 01:30 重複 -> 取第一次（EDT, 05:30 UTC）
    let overlap = v11::ms_from_civil_zone("America/New_York", 2026, 11, 1, 1, 30).0;
    assert_eq!(v11::offset_at("America/New_York", overlap).0, -240);
    let overlap_utc = v11::civil_in_zone("UTC", overlap).0;
    assert_eq!((overlap_utc.hour, overlap_utc.min), (5, 30));

    // cron overlap 只觸發一次：每日 01:30，11/1 後下一次是 11/2
    let first = v11::cron_next_zone("30 1 * * *", overlap - 60_000, "America/New_York")
        .unwrap();
    assert_eq!(first, overlap);
    let next = v11::cron_next_zone("30 1 * * *", first, "America/New_York").unwrap();
    let nc = v11::civil_in_zone("America/New_York", next).0;
    assert_eq!((nc.month, nc.day, nc.hour), (11, 2, 1));
    // cron gap 跳過：每日 02:30，3/8 不存在 -> 3/9
    let mar7 = v11::ms_from_civil_zone("America/New_York", 2026, 3, 7, 12, 0).0;
    let gap_next = v11::cron_next_zone("30 2 * * *", mar7, "America/New_York").unwrap();
    let gc = v11::civil_in_zone("America/New_York", gap_next).0;
    assert_eq!((gc.month, gc.day, gc.hour, gc.min), (3, 9, 2, 30));

    // Europe / Australia
    let summer = v11::ms_from_civil_zone("UTC", 2026, 7, 1, 12, 0).0;
    let winter = v11::ms_from_civil_zone("UTC", 2026, 1, 15, 12, 0).0;
    assert_eq!(v11::offset_at("Europe/London", summer).0, 60);
    assert_eq!(v11::offset_at("Europe/London", winter).0, 0);
    assert_eq!(v11::offset_at("Europe/Berlin", summer).0, 120);
    assert_eq!(v11::offset_at("Europe/Berlin", winter).0, 60);
    assert_eq!(v11::offset_at("Australia/Sydney", winter).0, 660);
    assert_eq!(v11::offset_at("Australia/Sydney", summer).0, 600);

    // 跨時區顯示
    let ms = v11::ms_from_civil_zone("Asia/Taipei", 2026, 12, 21, 9, 0).0;
    let ny = v11::civil_in_zone("America/New_York", ms).0;
    assert_eq!((ny.month, ny.day, ny.hour), (12, 20, 20));
    assert!(v11::fmt_in_zone("Asia/Taipei", ms).contains("2026-12-21 09:00"));
}

// ---------- ntfy ----------
#[test]
fn ntfy_gating_and_publish() {
    let mut ntfy = v11::NtfySettings::default();
    ntfy.enabled = true;
    ntfy.topic = "meowse-test-topic".into();
    assert!(v11::ntfy_should_send(&ntfy, "schedule", true).is_err(),
        "免打擾 schedule 不送");
    assert!(v11::ntfy_should_send(&ntfy, "approval", true).is_ok(),
        "approval 預設 bypass 免打擾");
    ntfy.quiet_bypass_approval = false;
    assert!(v11::ntfy_should_send(&ntfy, "approval", true).is_err());
    ntfy.quiet_bypass_approval = true;
    ntfy.events = vec!["approval".into()];
    assert!(v11::ntfy_should_send(&ntfy, "patrol", false).is_err(),
        "事件關閉不送");
    assert!(v11::ntfy_should_send(&ntfy, "approval", false).is_ok());
    ntfy.enabled = false;
    assert!(v11::ntfy_should_send(&ntfy, "approval", false).is_err());
    ntfy.enabled = true;
    ntfy.events = vec!["approval".into(), "schedule".into(), "patrol".into()];

    // fake ntfy server
    let port = free_port();
    let listener = std::net::TcpListener::bind(("127.0.0.1", port)).unwrap();
    let captured = Arc::new(std::sync::Mutex::new(String::new()));
    let cap2 = captured.clone();
    std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            stream.set_read_timeout(Some(Duration::from_secs(5))).ok();
            let mut data = Vec::new();
            let mut buf = [0u8; 4096];
            loop {
                match stream.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        data.extend_from_slice(&buf[..n]);
                        let text = String::from_utf8_lossy(&data).to_string();
                        if let Some(pos) = text.find("\r\n\r\n") {
                            let head = &text[..pos];
                            let want: usize = head.lines()
                                .find_map(|l| l.to_lowercase()
                                    .strip_prefix("content-length:")
                                    .and_then(|v| v.trim().parse().ok()))
                                .unwrap_or(0);
                            if text.len() - (pos + 4) >= want {
                                break;
                            }
                        }
                    }
                    Err(_) => break,
                }
            }
            *cap2.lock().unwrap() = String::from_utf8_lossy(&data).to_string();
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}");
        }
    });
    ntfy.server = format!("http://127.0.0.1:{}", port);
    v11::ntfy_publish(&ntfy, "需要核准", "刪除檔案？", 5, "warning").unwrap();
    std::thread::sleep(Duration::from_millis(200));
    let req = captured.lock().unwrap().clone();
    assert!(req.starts_with("POST /meowse-test-topic"), "{}", req);
    assert!(req.contains("Priority: 5"), "{}", req);
    assert!(req.contains("需要核准"), "中文標題保真在 body: {}", req);
    assert!(req.contains("刪除檔案？"), "{}", req);
}

// ---------- PWA shell ----------
#[test]
fn pwa_shell_public_api_protected() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let home = temp_home("pwa");
    let auth = util::random_token();
    let app = App::new(home.clone(), auth.clone(), true);
    let port = start_server(app);
    let (st, body) = http_raw(port, "GET", "/", None, None);
    assert_eq!(st, 200);
    assert!(body.contains("manifest.webmanifest"), "shell 含 manifest 連結");
    assert!(body.contains("theme-color"));
    let (st, body) = http_raw(port, "GET", "/manifest.webmanifest", None, None);
    assert_eq!(st, 200);
    let manifest: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(manifest["display"], json!("standalone"));
    assert!(manifest["icons"].as_array().unwrap().len() >= 2);
    let (st, body) = http_raw(port, "GET", "/sw.js", None, None);
    assert_eq!(st, 200);
    assert!(body.contains("/api/"), "SW 明示 API 不快取");
    assert!(body.contains("meowse-shell"));
    // icon PNG 簽章與尺寸
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream.write_all(b"GET /icon-192.png HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n")
        .unwrap();
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).unwrap();
    let pos = raw.windows(8).position(|w| w == b"\x89PNG\r\n\x1a\n").unwrap();
    let png = &raw[pos..];
    assert_eq!(&png[12..16], b"IHDR");
    let w = u32::from_be_bytes([png[16], png[17], png[18], png[19]]);
    let h = u32::from_be_bytes([png[20], png[21], png[22], png[23]]);
    assert_eq!((w, h), (192, 192));
    let (st, _) = http_raw(port, "GET", "/api/status", None, None);
    assert_eq!(st, 401, "API 未授權仍 401");
    let _ = std::fs::remove_dir_all(&home);
}

// ---------- 區網 token ----------
#[test]
fn lan_token_lifecycle() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let home = temp_home("lan");
    let auth = util::random_token();
    let app = App::new(home.clone(), auth.clone(), true);
    let port = start_server(app.clone());
    let (st, r) = http_req(port, "POST", "/api/v11/lan/tokens", &auth,
        Some(json!({"name": "測試手機"})));
    assert_eq!(st, 200, "{}", r);
    let device = r["token"].as_str().unwrap().to_string();
    let stored = std::fs::read_to_string(home.join("lan-tokens.json")).unwrap();
    assert!(!stored.contains(&device), "明文 token 不得落盤");
    // LAN 未開：裝置 token 不生效
    let (st, _) = http_req(port, "GET", "/api/status", &device, None);
    assert_eq!(st, 401);
    // 開 LAN（HTTP 模式測 token 路徑；TLS 另有 openssl 實測）
    let lan_port = free_port();
    let (st, r) = http_req(port, "PUT", "/api/v11/settings", &auth,
        Some(json!({"lan": {"enabled": true, "port": lan_port, "useTls": false}})));
    assert_eq!(st, 200, "{}", r);
    std::thread::sleep(Duration::from_millis(400));
    let (st, _) = http_req(lan_port, "GET", "/api/status", &device, None);
    assert_eq!(st, 200, "LAN 開啟後裝置 token 可用");
    let (st, _) = http_raw(lan_port, "GET", "/api/status", None, None);
    assert_eq!(st, 401, "無 token 仍拒絕");
    // 撤銷後失效
    let (_, r) = http_req(port, "GET", "/api/v11/settings", &auth, None);
    let token_id = r["lan"]["tokens"][0]["id"].as_str().unwrap().to_string();
    let (st, _) = http_req(port, "POST", "/api/v11/lan/tokens/revoke", &auth,
        Some(json!({"id": token_id})));
    assert_eq!(st, 200);
    let (st, _) = http_req(lan_port, "GET", "/api/status", &device, None);
    assert_eq!(st, 401, "撤銷後裝置 token 失效");
    let (st, _) = http_req(port, "PUT", "/api/v11/settings", &auth,
        Some(json!({"lan": {"enabled": false}})));
    assert_eq!(st, 200);
    let _ = std::fs::remove_dir_all(&home);
}

// ---------- 語音轉錄（fake whisper） ----------
#[cfg(unix)]
#[test]
fn voice_fake_whisper_transcribe() {
    use std::os::unix::fs::PermissionsExt;
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let home = temp_home("voice");
    let fake = home.join("whisper-cli");
    std::fs::write(&fake, "#!/bin/sh\n\
        if [ \"$1\" = \"--help\" ]; then echo 'usage: -m MODEL -f FILE -otxt -of OUT'; exit 0; fi\n\
        out=\"\"\n\
        while [ $# -gt 0 ]; do if [ \"$1\" = \"-of\" ]; then shift; out=\"$1\"; fi; shift; done\n\
        printf '這是離線轉錄結果' > \"$out.txt\"\n").unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let model = home.join("ggml-base.bin");
    std::fs::write(&model, b"fake-model").unwrap();
    let wav = home.join("clip.wav");
    std::fs::write(&wav, b"RIFF....WAVEfmt ").unwrap();

    let mut voice = v11::VoiceSettings::default();
    voice.whisper_path = fake.to_string_lossy().to_string();
    voice.model_path = model.to_string_lossy().to_string();
    let status = v11::voice_status(&home, &voice);
    assert!(status.ready, "missing={:?}", status.missing);
    assert_eq!(status.whisper_flavor, "cpp");
    let text = v11::transcribe_file(&home, &voice, &wav).unwrap();
    assert_eq!(text, "這是離線轉錄結果");

    // 缺模型誠實報錯
    voice.model_path = home.join("nope.bin").to_string_lossy().to_string();
    let status = v11::voice_status(&home, &voice);
    assert!(!status.ready);
    assert!(!status.missing.is_empty());
    assert!(v11::transcribe_file(&home, &voice, &wav).is_err());
    let _ = std::fs::remove_dir_all(&home);
}

// ---------- 卡片 ----------
#[test]
fn cards_validate_agent_tool_and_widget_state() {
    let w = v11::validate_card_v11("widget", &json!({
        "title": "計數器",
        "html": "<button onclick=\"meowseWidget.setState({n:(meowseWidget.getState().n||0)+1})\">+1</button>",
        "state": {"n": 3}
    })).unwrap();
    assert_eq!(w["type"], json!("widget"));
    assert_eq!(w["state"]["n"], json!(3));
    assert!(v11::validate_card_v11("widget", &json!({"title": "x"})).is_err());
    let l = v11::validate_card_v11("letter", &json!({
        "title": "週報", "subtitle": "Goal briefing", "date": "2026-12-21",
        "body": "本週進展…", "sections": [{"heading": "下一步", "body": "繼續"}]
    })).unwrap();
    assert_eq!(l["type"], json!("letter"));
    assert!(v11::validate_card_v11("letter", &json!({"title": "x"})).is_err());
    let m = v11::validate_card_v11("map", &json!({
        "title": "台北101", "lat": 25.0339, "lon": 121.5645,
        "markers": [{"lat": 25.0339, "lon": 121.5645, "label": "101"}]
    })).unwrap();
    assert!(m["osmUrl"].as_str().unwrap().contains("openstreetmap.org"), "{}", m);
    assert!(m["googleUrl"].as_str().unwrap().contains("google.com/maps"), "{}", m);
    assert!(v11::validate_card_v11("map", &json!({"lat": 999, "lon": 0})).is_err());

    // agent 工具出卡 + widget state 持久化
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let home = temp_home("widget");
    let auth = util::random_token();
    let app = App::new(home.clone(), auth.clone(), true);
    let port = start_server(app.clone());
    let (st, chat) = http_req(port, "POST", "/api/chats", &auth,
        Some(json!({"title": "widget 測試"})));
    assert_eq!(st, 200, "{}", chat);
    let chat_id = chat["id"].as_str().unwrap().to_string();
    let out = app.agent_tool(&json!({
        "tool": "card_widget", "chatId": chat_id,
        "arguments": {"title": "計數器", "html": "<b>hi</b>", "state": {"n": 1}}
    })).unwrap();
    let card_id = out["card"]["id"].as_str().unwrap().to_string();
    app.agent_tool(&json!({
        "tool": "card_letter", "chatId": chat_id,
        "arguments": {"title": "簡報", "body": "內容"}
    })).unwrap();
    app.agent_tool(&json!({
        "tool": "card_map", "chatId": chat_id,
        "arguments": {"title": "地圖", "lat": 25.0, "lon": 121.5}
    })).unwrap();
    let (st, r) = http_req(port, "POST", "/api/cards/widget/state", &auth,
        Some(json!({"chatId": chat_id, "cardId": card_id, "state": {"n": 42}})));
    assert_eq!(st, 200, "{}", r);
    let (st, r) = http_req(port, "GET",
        &format!("/api/chats/{}", chat_id), &auth, None);
    assert_eq!(st, 200, "{}", r);
    let messages = r["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 3, "三張卡都進對話: {}", r);
    let widget_msg = messages.iter()
        .find(|m| m["card"]["type"] == json!("widget")).unwrap();
    assert_eq!(widget_msg["card"]["state"]["n"], json!(42),
        "widget state 應持久化");
    let _ = std::fs::remove_dir_all(&home);
}

// ---------- 品味深度 / claim 回填 ----------
#[test]
fn taste_topics_and_semantic_validation() {
    let now = util::now_ms();
    let signals = vec![
        json!({"kind":"love","title":"台積電法說重點","ts":now}),
        json!({"kind":"love","title":"台積電擴產計畫","ts":now}),
        json!({"kind":"discuss","title":"台積電與輝達合作","ts":now}),
        json!({"kind":"unlove","title":"娛樂八卦整理","ts":now}),
        json!({"kind":"delete","title":"娛樂八卦彙整","ts":now}),
    ];
    let (liked, disliked) = v11::taste_topics(&signals, now);
    assert!(!liked.is_empty(), "應有喜歡主題");
    assert!(liked.iter().any(|(tok, score, _)| tok.contains("台積") && *score > 0.0),
        "liked={:?}", liked);
    assert!(!disliked.is_empty(), "應有反感主題: {:?}", disliked);
    let reply = "偏好：半導體產業動態｜證據：台積電法說重點\n\
                 偏好：捏造的偏好｜證據：不存在的標題\n\
                 這行格式不對";
    let (accepted, dropped) = v11::validate_semantic_taste(reply, &signals);
    assert_eq!(accepted.len(), 1);
    assert_eq!(dropped, 2);
    assert!(accepted[0].contains("半導體產業動態"));
}

#[test]
fn claim_backfill_idempotent() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let home = temp_home("claims");
    let auth = util::random_token();
    let app = App::new(home.clone(), auth.clone(), true);
    let port = start_server(app);
    let mem_dir = home.join("memory");
    std::fs::create_dir_all(&mem_dir).unwrap();
    std::fs::write(mem_dir.join("2026-12-01.md"),
        "# 2026-12-01\n\n- 使用者偏好繁體中文回覆\n- 雙胞胎二零二四年出生\n").unwrap();
    let (st, r) = http_req(port, "POST", "/api/memory/claims/backfill", &auth,
        Some(json!({})));
    assert_eq!(st, 200, "{}", r);
    assert!(r["added"].as_u64().unwrap() >= 2, "{}", r);
    // 出處未知誠實標記（經匯出查核 db.claims）
    let (st, r) = http_req(port, "POST", "/api/export", &auth, Some(json!({})));
    assert_eq!(st, 200);
    let content = r["content"].as_str().unwrap();
    assert!(content.contains("原始出處未知"), "claim 出處應誠實標記未知");
    // 冪等
    let (st, r) = http_req(port, "POST", "/api/memory/claims/backfill", &auth,
        Some(json!({})));
    assert_eq!(st, 200);
    assert_eq!(r["added"], json!(0), "冪等: {}", r);
    let _ = std::fs::remove_dir_all(&home);
}

// ---------- 自動備份 ----------
#[test]
fn auto_backup_run_prune_and_no_passphrase() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let home = temp_home("autobackup");
    let auth = util::random_token();
    let app = App::new(home.clone(), auth.clone(), true);
    let port = start_server(app);
    let (st, r) = http_req(port, "POST", "/api/v11/backup/run", &auth, Some(json!({})));
    assert!(st >= 400, "無密碼應誠實失敗: {} {}", st, r);
    let pass = util::random_token();
    let (st, _) = http_req(port, "POST", "/api/v11/backup/passphrase", &auth,
        Some(json!({"passphrase": pass})));
    assert_eq!(st, 200);
    let (st, r) = http_req(port, "POST", "/api/v11/backup/run", &auth, Some(json!({})));
    assert_eq!(st, 200, "{}", r);
    let dir = home.join("backups");
    let files: Vec<_> = std::fs::read_dir(&dir).unwrap()
        .filter_map(|e| e.ok()).collect();
    assert_eq!(files.len(), 1);
    let content = std::fs::read_to_string(files[0].path()).unwrap();
    let plain = v11::decrypt_backup(&content, &pass).unwrap();
    assert!(plain.contains("\"meowse\""));
    // 密碼不落盤
    for entry in walk(&home) {
        if let Ok(text) = std::fs::read_to_string(&entry) {
            assert!(!text.contains(&pass), "密碼不得落盤: {:?}", entry);
        }
    }
    // prune
    for i in 0..5 {
        std::fs::write(dir.join(format!("meowse-auto-backup-2026-01-0{}-1.json", i)), "{}")
            .unwrap();
    }
    let removed = v11::prune_auto_backups(&dir, 2);
    assert!(removed >= 3);
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
    let _ = std::fs::remove_dir_all(&home);
}
fn walk(dir: &PathBuf) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(entries) = std::fs::read_dir(dir) {
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                out.extend(walk(&p));
            } else {
                out.push(p);
            }
        }
    }
    out
}

// ---------- i18n ----------
#[test]
fn i18n_keys_match_and_major_pages_use_them() {
    let index = assets_text();
    let zh_start = index.find("\"zh-TW\":{").unwrap() + 9;
    let en_pos = index.find("\"en\":{").unwrap();
    let en_start = en_pos + 6;
    let en_end = index[en_start..].find("};").unwrap() + en_start;
    let keys = |seg: &str| -> std::collections::BTreeSet<String> {
        let mut out = std::collections::BTreeSet::new();
        for part in seg.split(',') {
            let part = part.trim().trim_start_matches('{');
            if let Some((k, _)) = part.split_once(':') {
                let k = k.trim().trim_matches('"');
                if !k.is_empty()
                    && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                {
                    out.insert(k.to_string());
                }
            }
        }
        out
    };
    let zh = keys(&index[zh_start..en_pos]);
    let en = keys(&index[en_start..en_end]);
    assert_eq!(zh, en, "zh/en i18n key 必須一致");
    assert!(index.contains("\"setGeneral\""), "Settings nav 應使用 setGeneral key");
    for key in ["feedSub", "ideasSub", "goalsSub", "tracking", "trash",
                "timezone", "ntfy", "lan", "backup"] {
        assert!(zh.contains(key), "缺 i18n key {}", key);
        assert!(index.contains(&format!("t(\"{}\")", key)),
            "主要頁面應使用 t(\"{}\")", key);
    }
    for needle in ["widget-frame", "sandbox=\"allow-scripts\"", "letter-card",
                   "map-svg", "meowseWidget", "browserTranscript",
                   "manifest.webmanifest", "serviceWorker"] {
        assert!(index.contains(needle), "index 缺 {}", needle);
    }
}
