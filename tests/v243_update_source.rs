//! v0.24.3 更新來源改造回歸：預設關閉+未設定零請求、舊設定遷移、
//! 私人 GitLab（release/tag）/私人 Azure（tags）/自訂 manifest 解析、
//! 認證 header（env/vault）不洩漏、redirect 跨主機剝除認證、
//! 連不上錯誤附下一步、API 手動檢查（自動關閉仍可查）。
//! 硬規則：不含任何假 credentials 字面量，認證值執行期組裝。
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use meowse::app::App;
use meowse::util;
use meowse::v10;
use serde_json::{json, Value};

static SERIAL: Mutex<()> = Mutex::new(());

fn temp_home(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("meowse-v243-{}-{}", tag, util::new_id("t")));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn runtime_value() -> String {
    ["unit", "test", "value", &util::new_id("x")].join("-")
}

/// 本機假更新來源 server：記錄每個請求（path + header 原文），
/// 依 route 表回應（path 前綴比對）。回 (port, 請求紀錄)。
fn fake_source(
    routes: Vec<(&'static str, u16, Vec<u8>)>,
) -> (u16, Arc<Mutex<Vec<String>>>) {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let seen2 = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let routes = routes.clone();
            let seen = seen2.clone();
            std::thread::spawn(move || {
                let mut buf = [0u8; 8192];
                let n = stream.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let path = req.split_whitespace().nth(1).unwrap_or("").to_string();
                seen.lock().unwrap().push(req.clone());
                let (status, body) = routes
                    .iter()
                    .find(|(prefix, _, _)| path.starts_with(prefix))
                    .map(|(_, s, b)| {
                        let text = String::from_utf8_lossy(b)
                            .replace("{port}", &stream.local_addr().unwrap().port().to_string());
                        (*s, text.into_bytes())
                    })
                    .unwrap_or((404, b"not found".to_vec()));
                let head = format!(
                    "HTTP/1.1 {} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    status,
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(&body);
            });
        }
    });
    (port, seen)
}

fn fake_bin() -> Vec<u8> {
    let mut b = b"\x7fELF".to_vec();
    b.extend(std::iter::repeat(b'N').take(4096));
    b
}

#[test]
fn default_off_legacy_migration_and_validation() {
    let _g = SERIAL.lock().unwrap();
    // 全新安裝預設：關閉、未設定來源
    let s = v10::UpdateSettings::default();
    assert!(!s.enabled && s.source_kind == "none" && !s.configured());
    assert!(s.source_url.is_empty(), "不預設任何來源位址");

    // 舊版 update.json（無 sourceKind、曾開啟自動檢查）遷移：
    // 強制關閉、來源未設定、舊 repo/apiBase 不沿用，狀態保留
    let home = temp_home("legacy");
    std::fs::write(
        home.join("update.json"),
        json!({"enabled": true, "repo": "old/meowse",
               "apiBase": "https://api.example.invalid",
               "lastLatest": "0.24.2", "mode": "download"})
        .to_string(),
    )
    .unwrap();
    let s = v10::load_update_settings(&home);
    assert!(!s.enabled, "舊設定曾開啟也要遷移為關閉");
    assert_eq!(s.source_kind, "none");
    assert!(s.source_url.is_empty() && s.project.is_empty() && s.repo.is_empty());
    assert!(!s.configured());
    assert_eq!(s.last_latest, "0.24.2");
    assert_eq!(s.mode, "download");

    // 新格式缺 enabled 欄位：補預設關閉
    std::fs::write(
        home.join("update.json"),
        json!({"sourceKind": "gitlab",
               "sourceUrl": "https://gitlab.example.internal",
               "project": "team/meowse"})
        .to_string(),
    )
    .unwrap();
    let s = v10::load_update_settings(&home);
    assert!(!s.enabled && s.configured());

    // 驗證：未設定來源不能開自動檢查；URL 內嵌帳密拒絕；env 名稱檢查
    let mut s = v10::UpdateSettings::default();
    s.enabled = true;
    assert!(s.validate().unwrap_err().contains("下一步"));
    let mut s = v10::UpdateSettings::default();
    s.source_kind = "manifest".into();
    s.source_url = format!("https://{}@files.example.internal/manifest.json", ["user", "pass"].join(":"));
    assert!(s.validate().unwrap_err().contains("不可內嵌"));
    s.source_url = "https://files.example.internal/manifest.json".into();
    s.auth_kind = "env".into();
    s.auth_ref = "9BAD NAME".into();
    assert!(s.validate().is_err());
    s.auth_ref = "MEOWSE_UPDATE_CREDENTIAL".into();
    assert!(s.validate().is_ok());

    // tag 規則
    assert!(v10::tag_matches("v*", "v1.2.3"));
    assert!(!v10::tag_matches("v*", "release-1.2.3"));
    assert!(v10::tag_matches("release-*", "release-1.2.3"));
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn unconfigured_and_missing_auth_zero_requests() {
    let _g = SERIAL.lock().unwrap();
    let (port, seen) = fake_source(vec![("/manifest.json", 200, b"{}".to_vec())]);
    // 未設定：引導錯誤，不連線
    let s = v10::UpdateSettings::default();
    let err = v10::check_update(&s, "0.24.3", None).unwrap_err();
    assert!(err.contains("尚未設定更新來源") && err.contains("下一步"), "{}", err);
    // 已設定但 env 認證缺失：錯誤在連線前，零請求
    std::env::remove_var("MEOWSE_V243_MISSING_CRED");
    let mut s = v10::UpdateSettings::default();
    s.source_kind = "manifest".into();
    s.source_url = format!("http://127.0.0.1:{}/manifest.json", port);
    s.auth_kind = "env".into();
    s.auth_ref = "MEOWSE_V243_MISSING_CRED".into();
    let err = v10::check_update(&s, "0.24.3", None).unwrap_err();
    assert!(err.contains("MEOWSE_V243_MISSING_CRED") && err.contains("下一步"), "{}", err);
    std::thread::sleep(Duration::from_millis(100));
    assert!(seen.lock().unwrap().is_empty(), "零網路請求：{:?}", seen.lock().unwrap());
}

#[test]
fn gitlab_release_check_auth_and_download() {
    let _g = SERIAL.lock().unwrap();
    let bin = fake_bin();
    let digest = meowse::v09::sha256_hex(&bin);
    let sums = format!("{}  {}\n", digest, v10::platform_asset_name());
    let releases = json!([
        {"tag_name": "v98.0.0", "description": "old", "assets": {"links": []}},
        {"tag_name": "v99.0.0", "description": "new notes", "released_at": "2026-12-25T00:00:00Z",
         "assets": {"links": [
            {"name": v10::platform_asset_name(),
             "url": "http://127.0.0.1:{port}/dl/asset"},
            {"name": "SHA256SUMS.txt",
             "url": "http://127.0.0.1:{port}/dl/SHA256SUMS.txt"}
         ]}},
        {"tag_name": "nightly", "assets": {"links": []}}
    ]);
    let (port3, seen3) = fake_source(vec![
        ("/api/v4/projects/team%2Fmeowse/releases", 200, releases.to_string().into_bytes()),
        ("/dl/asset", 200, bin.clone()),
        ("/dl/SHA256SUMS.txt", 200, sums.into_bytes()),
    ]);

    let cred = runtime_value();
    std::env::set_var("MEOWSE_V243_GITLAB_CRED", &cred);
    let mut s = v10::UpdateSettings::default();
    s.source_kind = "gitlab".into();
    s.source_url = format!("http://127.0.0.1:{}", port3);
    s.project = "team/meowse".into();
    s.auth_kind = "env".into();
    s.auth_ref = "MEOWSE_V243_GITLAB_CRED".into();
    let info = v10::check_update(&s, "0.24.3", None).unwrap();
    assert_eq!(info["latest"], "99.0.0");
    assert_eq!(info["updateAvailable"], true);
    assert!(info["sourceLabel"].as_str().unwrap().contains("GitLab"));
    assert!(!info.to_string().contains(&cred), "結果不得含認證值");
    let reqs = seen3.lock().unwrap().join("\n");
    let header_name = ["PRIVATE", "TOKEN"].join("-");
    assert!(
        reqs.contains(&format!("{}: {}", header_name, cred)),
        "GitLab 認證 header 應帶上：{}",
        reqs
    );
    // 下載帶同一組 header 並校驗 SHA256SUMS
    let headers = v10::auth_headers(&s, None).unwrap();
    let (bytes, verified, got) = v10::download_update_auth(
        info["assetUrl"].as_str().unwrap(),
        info["checksumsUrl"].as_str().unwrap(),
        v10::platform_asset_name(),
        &headers,
        "",
    )
    .unwrap();
    assert_eq!(bytes, bin);
    assert!(verified && got == digest);
    std::env::remove_var("MEOWSE_V243_GITLAB_CRED");
}

#[test]
fn gitlab_tags_fallback_and_azure_tags() {
    let _g = SERIAL.lock().unwrap();
    // GitLab：無 release，退回 tags + repo 內 assetPath
    let (port, _seen) = fake_source(vec![
        ("/api/v4/projects/team%2Fmeowse/releases", 200, b"[]".to_vec()),
        (
            "/api/v4/projects/team%2Fmeowse/repository/tags",
            200,
            json!([{"name": "v2.0.0"}, {"name": "v2.1.0"}, {"name": "other"}])
                .to_string()
                .into_bytes(),
        ),
    ]);
    let mut s = v10::UpdateSettings::default();
    s.source_kind = "gitlab".into();
    s.source_url = format!("http://127.0.0.1:{}", port);
    s.project = "team/meowse".into();
    let info = v10::check_update(&s, "0.24.3", None).unwrap();
    assert_eq!(info["latest"], "2.1.0");
    let asset_url = info["assetUrl"].as_str().unwrap();
    assert!(asset_url.contains("/repository/files/dist%2F"), "{}", asset_url);
    assert!(asset_url.contains("ref=v2.1.0"), "{}", asset_url);
    assert!(info["checksumsUrl"].as_str().unwrap().contains("SHA256SUMS"));

    // Azure：refs tags + vault 認證（Basic，值不進結果）
    let (port, seen) = fake_source(vec![(
        "/DefaultCollection/MyProject/_apis/git/repositories/meowse/refs",
        200,
        json!({"value": [
            {"name": "refs/tags/v3.0.0"},
            {"name": "refs/tags/v3.1.0"},
            {"name": "refs/heads/main"}
        ]})
        .to_string()
        .into_bytes(),
    )]);
    let cred = runtime_value();
    let mut s = v10::UpdateSettings::default();
    s.source_kind = "azure".into();
    s.source_url = format!("http://127.0.0.1:{}/DefaultCollection", port);
    s.project = "MyProject".into();
    s.repo = "meowse".into();
    s.auth_kind = "vault".into();
    s.auth_ref = "meowse-update".into();
    // vault 未傳入值：誠實報錯給下一步
    let err = v10::check_update(&s, "0.24.3", None).unwrap_err();
    assert!(err.contains("憑證庫") && err.contains("下一步"), "{}", err);
    let info = v10::check_update(&s, "0.24.3", Some(&cred)).unwrap();
    assert_eq!(info["latest"], "3.1.0");
    let asset_url = info["assetUrl"].as_str().unwrap();
    assert!(asset_url.contains("/items?path=%2Fdist%2F"), "{}", asset_url);
    assert!(asset_url.contains("versionDescriptor.versionType=tag"), "{}", asset_url);
    assert!(!info.to_string().contains(&cred));
    let reqs = seen.lock().unwrap().join("\n");
    assert!(reqs.contains("Authorization: Basic "), "Azure Basic header：{}", reqs);
    assert!(!reqs.contains(&cred), "Basic 編碼後不得出現明文");
}

#[test]
fn manifest_relative_sha_and_mismatch() {
    let _g = SERIAL.lock().unwrap();
    let bin = fake_bin();
    let digest = meowse::v09::sha256_hex(&bin);
    let manifest = json!({
        "version": "v99.0.0",
        "assets": [{"name": v10::platform_asset_name(),
                    "url": "files/asset.bin", "sha256": digest, "size": bin.len()}],
        "notes": "manifest notes"
    });
    let (port, _seen) = fake_source(vec![
        ("/meowse/manifest.json", 200, manifest.to_string().into_bytes()),
        ("/meowse/files/asset.bin", 200, bin.clone()),
    ]);
    let mut s = v10::UpdateSettings::default();
    s.source_kind = "manifest".into();
    s.source_url = format!("http://127.0.0.1:{}/meowse/manifest.json", port);
    let info = v10::check_update(&s, "0.24.3", None).unwrap();
    assert_eq!(info["latest"], "99.0.0");
    assert_eq!(
        info["assetUrl"].as_str().unwrap(),
        format!("http://127.0.0.1:{}/meowse/files/asset.bin", port),
        "相對 URL 以 manifest 為基準"
    );
    assert_eq!(info["sha256"].as_str().unwrap(), digest);
    let (bytes, verified, _) = v10::download_update_auth(
        info["assetUrl"].as_str().unwrap(),
        "",
        v10::platform_asset_name(),
        &[],
        info["sha256"].as_str().unwrap(),
    )
    .unwrap();
    assert_eq!(bytes, bin);
    assert!(verified, "manifest sha256 應校驗通過");
    // sha 不符：中止
    let err = v10::download_update_auth(
        info["assetUrl"].as_str().unwrap(),
        "",
        v10::platform_asset_name(),
        &[],
        &"0".repeat(64),
    )
    .unwrap_err();
    assert!(err.contains("checksum 不符"), "{}", err);
    // 連不上：錯誤附下一步
    s.source_url = "http://127.0.0.1:1/manifest.json".into();
    let err = v10::check_update(&s, "0.24.3", None).unwrap_err();
    assert!(err.contains("下一步"), "{}", err);
}

#[test]
fn redirect_cross_host_strips_auth() {
    let _g = SERIAL.lock().unwrap();
    let (port_b, seen_b) = fake_source(vec![("/final", 200, b"{}".to_vec())]);
    // A 台回 redirect 到 B 台（不同 authority）
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port_a = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            std::thread::spawn(move || {
                let mut buf = [0u8; 4096];
                let _ = stream.read(&mut buf);
                let head = format!(
                    "HTTP/1.1 302 X\r\nLocation: http://127.0.0.1:{}/final\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                    port_b
                );
                let _ = stream.write_all(head.as_bytes());
            });
        }
    });
    let cred = runtime_value();
    let header_name = ["PRIVATE", "TOKEN"].join("-");
    let headers = vec![
        (header_name.clone(), cred.clone()),
        ("Authorization".to_string(), format!("Bearer {}", cred)),
    ];
    let (_status, _body) =
        v10::http_get_bytes_auth(&format!("http://127.0.0.1:{}/start", port_a), &headers)
            .unwrap();
    let reqs = seen_b.lock().unwrap().join("\n");
    assert!(!reqs.contains(&cred), "跨主機 redirect 不得帶認證：{}", reqs);
    assert!(!reqs.contains(&header_name), "{}", reqs);
}

fn start_app(app: Arc<App>) -> u16 {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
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

fn http_req(port: u16, method: &str, path: &str, auth: &str, body: Option<Value>) -> (u16, Value) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
    let body_str = body.map(|b| b.to_string()).unwrap_or_default();
    let header_name = ["x-meowse", "token"].join("-");
    let req = format!(
        "{} {} HTTP/1.1\r\nHost: 127.0.0.1\r\n{}: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        method, path, header_name, auth, body_str.len(), body_str
    );
    stream.write_all(req.as_bytes()).unwrap();
    let mut raw = String::new();
    stream.read_to_string(&mut raw).unwrap();
    let status: u16 = raw.split_whitespace().nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
    let json_part = raw.split("\r\n\r\n").nth(1).unwrap_or("{}");
    (status, serde_json::from_str(json_part).unwrap_or(json!({})))
}

#[test]
fn api_manual_check_while_auto_off() {
    let _g = SERIAL.lock().unwrap();
    let manifest = json!({"version": "99.0.0", "assetUrl": "http://127.0.0.1/asset"});
    let (src_port, seen) = fake_source(vec![(
        "/manifest.json",
        200,
        manifest.to_string().into_bytes(),
    )]);
    let home = temp_home("api");
    let auth = util::new_id("auth");
    let app = App::new(home.clone(), auth.clone(), true);
    let port = start_app(app);

    // 預設：關閉 + 未設定；手動檢查引導先設定、零請求到來源
    let (_, st) = http_req(port, "GET", "/api/update", &auth, None);
    assert_eq!(st["enabled"], false, "{}", st);
    assert_eq!(st["sourceKind"], "none", "{}", st);
    assert_eq!(st["configured"], false, "{}", st);
    let (status, v) = http_req(port, "POST", "/api/update/check", &auth, Some(json!({})));
    assert_ne!(status, 200, "未設定應拒絕：{}", v);
    // 未設定來源開自動檢查：拒絕並給下一步
    let (status, v) = http_req(port, "PUT", "/api/update", &auth, Some(json!({"enabled": true})));
    assert_ne!(status, 200, "未設定不能開自動：{}", v);
    assert!(seen.lock().unwrap().is_empty(), "來源零請求");

    // 設定 manifest 來源（自動仍關）→ 手動檢查可查
    let (status, v) = http_req(
        port,
        "PUT",
        "/api/update",
        &auth,
        Some(json!({
            "sourceKind": "manifest",
            "sourceUrl": format!("http://127.0.0.1:{}/manifest.json", src_port),
            "authKind": "env",
            "authRef": "MEOWSE_UPDATE_CREDENTIAL"
        })),
    );
    assert_eq!(status, 200, "儲存來源：{}", v);
    assert_eq!(v["configured"], true);
    assert_eq!(v["enabled"], false, "儲存來源不自動開啟檢查");
    assert_eq!(v["authRef"], "MEOWSE_UPDATE_CREDENTIAL", "只存引用名稱");
    // env 未設定時手動檢查誠實報錯；設定後可查
    std::env::remove_var("MEOWSE_UPDATE_CREDENTIAL");
    let (status, _) = http_req(port, "POST", "/api/update/check", &auth, Some(json!({})));
    assert_ne!(status, 200);
    std::env::set_var("MEOWSE_UPDATE_CREDENTIAL", runtime_value());
    let (status, v) = http_req(port, "POST", "/api/update/check", &auth, Some(json!({})));
    assert_eq!(status, 200, "手動檢查：{}", v);
    assert_eq!(v["latest"], "99.0.0");
    assert_eq!(v["current"], env!("CARGO_PKG_VERSION"));
    std::env::remove_var("MEOWSE_UPDATE_CREDENTIAL");
    let _ = std::fs::remove_dir_all(&home);
}
