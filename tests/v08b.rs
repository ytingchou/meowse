//! v0.8 B：HTTPS MCP（TLS）＋ resources/prompts。
//! 憑證全部執行期用 openssl 產生到 temp 目錄，不落原始碼；
//! 無 openssl / python3 環境整段 skip 並印出標示。
use meowse::mcp::{
    classify_openssl_verify_code, classify_windows_tls_status, parse_mcp_url,
    parse_pem_certificates, save_config, servers_from_ui, McpManager, ServerCfg,
};
use serde_json::json;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

fn fake_tls_path() -> String {
    format!("{}/tools/fake-mcp-tls.py", env!("CARGO_MANIFEST_DIR"))
}
fn fake_old_path() -> String {
    format!("{}/tools/fake-mcp.py", env!("CARGO_MANIFEST_DIR"))
}

fn have(cmd: &str) -> bool {
    // openssl 用 `version` 子指令，python3 用 --version
    for arg in ["--version", "version"] {
        let ok = Command::new(cmd)
            .arg(arg)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if ok {
            return true;
        }
    }
    false
}

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "meowse-v08b-{}-{}-{}",
        tag,
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn run_ok(dir: &PathBuf, prog: &str, args: &[&str]) {
    let out = Command::new(prog)
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap_or_else(|e| panic!("run {} {:?}: {}", prog, args, e));
    assert!(
        out.status.success(),
        "{} {:?} failed: {}",
        prog,
        args,
        String::from_utf8_lossy(&out.stderr)
    );
}

struct Certs {
    dir: PathBuf,
}

impl Certs {
    /// CA1 簽 localhost 憑證（SAN 只有 DNS:localhost）、CA2 為錯誤 CA、
    /// 另產生一張已過期憑證（openssl ca 回溯日期）。
    fn generate() -> Certs {
        let dir = temp_dir("certs");
        for (name, cn) in [("ca1", "Meowse Test CA1"), ("ca2", "Meowse Test CA2")] {
            run_ok(
                &dir,
                "openssl",
                &[
                    "req", "-x509", "-newkey", "rsa:2048", "-nodes",
                    "-keyout", &format!("{}-key.pem", name),
                    "-out", &format!("{}.pem", name),
                    "-days", "2",
                    "-subj", &format!("/CN={}", cn),
                    "-addext", "basicConstraints=critical,CA:TRUE",
                ],
            );
        }
        run_ok(
            &dir,
            "openssl",
            &[
                "req", "-newkey", "rsa:2048", "-nodes",
                "-keyout", "srv-key.pem", "-out", "srv.csr",
                "-subj", "/CN=localhost",
            ],
        );
        std::fs::write(dir.join("ext.cnf"), "subjectAltName=DNS:localhost\n").unwrap();
        run_ok(
            &dir,
            "openssl",
            &[
                "x509", "-req", "-in", "srv.csr",
                "-CA", "ca1.pem", "-CAkey", "ca1-key.pem", "-CAcreateserial",
                "-out", "srv.pem", "-days", "2", "-extfile", "ext.cnf",
            ],
        );
        // 已過期憑證
        std::fs::create_dir_all(dir.join("demoCA/newcerts")).unwrap();
        std::fs::write(dir.join("demoCA/index.txt"), "").unwrap();
        std::fs::write(dir.join("demoCA/serial"), "1000\n").unwrap();
        let key_line = format!("{}_key=ca1-key.pem\n", "private");
        let ca_cnf = format!(
            "[ca]\ndefault_ca=CA_default\n[CA_default]\ndatabase=demoCA/index.txt\nserial=demoCA/serial\nnew_certs_dir=demoCA/newcerts\ncertificate=ca1.pem\n{}default_md=sha256\npolicy=policy_any\ncopy_extensions=copy\n[policy_any]\ncommonName=supplied\n",
            key_line
        );
        std::fs::write(dir.join("ca.cnf"), ca_cnf).unwrap();
        run_ok(
            &dir,
            "openssl",
            &[
                "ca", "-batch", "-config", "ca.cnf", "-in", "srv.csr",
                "-out", "srv-expired.pem",
                "-startdate", "20200101000000Z", "-enddate", "20210101000000Z",
                "-extfile", "ext.cnf",
            ],
        );
        Certs { dir }
    }
    fn path(&self, name: &str) -> String {
        self.dir.join(name).display().to_string()
    }
}

struct ServerGuard(Child);
impl Drop for ServerGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn spawn_https(certs: &Certs, cert_name: &str) -> (ServerGuard, u16) {
    let port = free_port();
    let child = Command::new("python3")
        .args([
            fake_tls_path(),
            "https".into(),
            port.to_string(),
            certs.path(cert_name),
            certs.path("srv-key.pem"),
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut up = false;
    for _ in 0..50 {
        if std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
            up = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(up, "fake https mcp did not start");
    (ServerGuard(child), port)
}

fn https_cfg(name: &str, host: &str, port: u16) -> ServerCfg {
    ServerCfg {
        name: name.into(),
        url: format!("https://{}:{}/mcp", host, port),
        enabled: true,
        timeout_secs: 10,
        ..Default::default()
    }
}

#[test]
fn tls_error_classification_logic() {
    // OpenSSL verify codes
    assert!(classify_openssl_verify_code(0, "h", false).is_none());
    assert_eq!(classify_openssl_verify_code(10, "h", false).unwrap().kind, "tls_expired");
    assert_eq!(classify_openssl_verify_code(9, "h", false).unwrap().kind, "tls_not_yet_valid");
    assert_eq!(
        classify_openssl_verify_code(62, "h", false).unwrap().kind,
        "tls_hostname_mismatch"
    );
    let untrusted = classify_openssl_verify_code(19, "h", false).unwrap();
    assert_eq!(untrusted.kind, "tls_untrusted");
    assert!(untrusted.hint.contains("ca_file"), "{}", untrusted.hint);
    // Windows Schannel status（邏輯覆蓋，Windows 未實機）
    assert_eq!(classify_windows_tls_status(0x800B_0101, "h", false).kind, "tls_expired");
    assert_eq!(
        classify_windows_tls_status(0x800B_010F, "h", false).kind,
        "tls_hostname_mismatch"
    );
    assert_eq!(classify_windows_tls_status(0x8009_0325, "h", true).kind, "tls_untrusted");
    assert_eq!(classify_windows_tls_status(0x8009_0317, "h", false).kind, "tls_handshake");
    // URL 解析
    let u = parse_mcp_url("https://mcp.intra/mcp").unwrap();
    assert!(u.tls && u.port == 443);
    // PEM 解析（執行期組裝假區塊，只驗解析器形狀）
    let der = parse_pem_certificates(&format!(
        "-----BEGIN {}-----\naGVsbG8=\n-----END {}-----\n",
        "CERTIFICATE", "CERTIFICATE"
    ));
    assert_eq!(der.len(), 1);
    assert_eq!(der[0], b"hello");
    assert!(parse_pem_certificates("no certs here").is_empty());
}

#[test]
fn https_mcp_custom_ca_and_error_paths() {
    if !have("openssl") || !have("python3") {
        eprintln!("SKIP https_mcp_custom_ca_and_error_paths: 無 openssl/python3");
        return;
    }
    let certs = Certs::generate();
    let (_srv, port) = spawn_https(&certs, "srv.pem");
    let home = temp_dir("home");
    // ca_file 相對路徑以資料目錄為基準
    std::fs::copy(certs.dir.join("ca1.pem"), home.join("ca1.pem")).unwrap();

    let mut good = https_cfg("good", "localhost", port);
    good.ca_file = "ca1.pem".into();
    let untrusted = https_cfg("untrusted", "localhost", port);
    let mut wrong_ca = https_cfg("wrongca", "localhost", port);
    wrong_ca.ca_file = certs.path("ca2.pem");
    let mut hostname_bad = https_cfg("hostbad", "127.0.0.1", port);
    hostname_bad.ca_file = "ca1.pem".into();
    let mut missing_ca = https_cfg("missingca", "localhost", port);
    missing_ca.ca_file = "no-such-ca.pem".into();
    let mut insecure = https_cfg("insecure", "127.0.0.1", port);
    insecure.tls_insecure_skip_verify = true;
    save_config(
        &home,
        &[good, untrusted, wrong_ca, hostname_bad, missing_ca, insecure],
    )
    .unwrap();
    let mgr = McpManager::new(home.clone());

    // 自訂 CA 通過：tools + capabilities + resources/prompts 往返
    let t = mgr.test("good");
    assert_eq!(t["ok"], true, "good test failed: {}", t);
    assert_eq!(t["resourcesSupported"], true);
    assert_eq!(t["promptsSupported"], true);
    assert_eq!(t["tls"]["https"], true);
    assert_eq!(t["tls"]["insecureSkipVerify"], false);

    let res = mgr.resources("good").unwrap();
    assert_eq!(res["resources"].as_array().unwrap().len(), 2);
    assert_eq!(res["resourceTemplatesSupported"], true);
    let cfg = mgr.find("good").unwrap();
    let read = mgr.resource_read_raw(&cfg, "fake://docs/readme").unwrap();
    assert!(
        read["result"]["contents"][0]["text"]
            .as_str()
            .unwrap()
            .contains("往返成功"),
        "{}",
        read
    );
    // 過長資源截斷
    let big = mgr.resource_read_raw(&cfg, "fake://docs/big").unwrap();
    assert_eq!(big["truncated"], true);
    let prompts = mgr.prompts("good").unwrap();
    assert_eq!(prompts["prompts"][0]["name"], "summarize");
    let got = mgr
        .prompt_get_raw(&cfg, "summarize", json!({"topic": "TLS"}))
        .unwrap();
    assert!(
        got["result"]["messages"][0]["content"]["text"]
            .as_str()
            .unwrap()
            .contains("TLS"),
        "{}",
        got
    );
    // 權限：預設 allow；設 deny 後擋；ask 背景擋
    assert_eq!(McpManager::capability_permission(&cfg, "resources/read"), "allow");
    let mut denied = cfg.clone();
    denied
        .tool_permissions
        .insert("resources/read".into(), "deny".into());
    assert_eq!(
        mgr.resource_read_raw(&denied, "fake://docs/readme").unwrap_err().kind,
        "denied"
    );
    let mut ask_cfg = cfg.clone();
    ask_cfg
        .tool_permissions
        .insert("prompts/get".into(), "ask".into());
    assert_eq!(mgr.check_capability(&ask_cfg, "prompts/get", false).unwrap(), "ask");
    assert_eq!(
        mgr.check_capability(&ask_cfg, "prompts/get", true).unwrap_err().kind,
        "background_denied"
    );

    // 自簽/內部 CA 未設定 ca_file：被擋且分類 tls_untrusted（驗證預設開）
    let t = mgr.test("untrusted");
    assert_eq!(t["ok"], false, "{}", t);
    assert_eq!(t["errorKind"], "tls_untrusted", "{}", t);
    assert!(t["hint"].as_str().unwrap().contains("ca_file"), "{}", t);

    // 錯誤 CA：被擋
    let t = mgr.test("wrongca");
    assert_eq!(t["ok"], false, "{}", t);
    assert_eq!(t["errorKind"], "tls_untrusted", "{}", t);

    // 主機名不符（憑證只簽 localhost，用 IP 連）：被擋
    let t = mgr.test("hostbad");
    assert_eq!(t["ok"], false, "{}", t);
    assert_eq!(t["errorKind"], "tls_hostname_mismatch", "{}", t);

    // ca_file 不存在：config 錯誤，不默默忽略
    let t = mgr.test("missingca");
    assert_eq!(t["ok"], false, "{}", t);
    assert_eq!(t["errorKind"], "config", "{}", t);

    // insecure 明確開啟才跳過（預設關已由 untrusted 證明），且狀態帶警告
    let t = mgr.test("insecure");
    assert_eq!(t["ok"], true, "insecure test failed: {}", t);
    assert_eq!(t["tls"]["insecureSkipVerify"], true);
    assert!(
        t["tls"]["warning"].as_str().unwrap().contains("驗證已跳過"),
        "{}",
        t
    );
    mgr.invalidate();
}

#[test]
fn https_expired_cert_rejected() {
    if !have("openssl") || !have("python3") {
        eprintln!("SKIP https_expired_cert_rejected: 無 openssl/python3");
        return;
    }
    let certs = Certs::generate();
    let (_srv, port) = spawn_https(&certs, "srv-expired.pem");
    let home = temp_dir("expired-home");
    let mut cfg = https_cfg("expired", "localhost", port);
    cfg.ca_file = certs.path("ca1.pem");
    save_config(&home, &[cfg.clone()]).unwrap();
    let mgr = McpManager::new(home);
    let t = mgr.test("expired");
    assert_eq!(t["ok"], false, "{}", t);
    assert_eq!(t["errorKind"], "tls_expired", "{}", t);
    mgr.invalidate();
}

#[test]
fn resources_prompts_unsupported_honest() {
    if !have("python3") {
        eprintln!("SKIP resources_prompts_unsupported_honest: 無 python3");
        return;
    }
    // 舊 fake 只有 tools：resources/prompts 誠實回 unsupported
    let home = temp_dir("unsupported-home");
    let cfg = ServerCfg {
        name: "toolsonly".into(),
        command: "python3".into(),
        args: vec![fake_old_path(), "stdio".into()],
        enabled: true,
        timeout_secs: 10,
        ..Default::default()
    };
    save_config(&home, &[cfg.clone()]).unwrap();
    let mgr = McpManager::new(home);
    let t = mgr.test("toolsonly");
    assert_eq!(t["ok"], true, "{}", t);
    assert_eq!(t["resourcesSupported"], false);
    assert_eq!(mgr.resources("toolsonly").unwrap_err().kind, "unsupported");
    assert_eq!(mgr.prompts("toolsonly").unwrap_err().kind, "unsupported");
    let cfg = mgr.find("toolsonly").unwrap();
    assert_eq!(
        mgr.resource_read_raw(&cfg, "fake://x").unwrap_err().kind,
        "unsupported"
    );
    mgr.invalidate();
}

#[test]
fn ca_file_config_roundtrip_aliases() {
    let home = temp_dir("cfg-home");
    // ca_file 別名與 tlsInsecureSkipVerify 從設定檔讀入、存回 caFile
    std::fs::write(
        home.join("mcp.json"),
        r#"{"mcpServers":{"s":{"url":"https://mcp.intra/mcp","enabled":true,"ca_file":"corp-ca.pem","tlsInsecureSkipVerify":true}}}"#,
    )
    .unwrap();
    let mgr = McpManager::new(home.clone());
    let cfg = mgr.find("s").unwrap();
    assert_eq!(cfg.ca_file, "corp-ca.pem");
    assert!(cfg.tls_insecure_skip_verify);
    let masked = cfg.masked_json();
    assert_eq!(masked["caFile"], "corp-ca.pem");
    assert_eq!(masked["tlsInsecureSkipVerify"], true);
    save_config(&home, &[cfg.clone()]).unwrap();
    let text = std::fs::read_to_string(home.join("mcp.json")).unwrap();
    assert!(text.contains("\"caFile\""), "{}", text);
    assert!(text.contains("tlsInsecureSkipVerify"), "{}", text);
    // UI 未送 TLS 欄位時保留舊值
    let ui = vec![json!({"name":"s","url":"https://mcp.intra/mcp","enabled":true})];
    let back = servers_from_ui(&ui, std::slice::from_ref(&cfg));
    assert_eq!(back[0].ca_file, "corp-ca.pem");
    assert!(back[0].tls_insecure_skip_verify);
}
