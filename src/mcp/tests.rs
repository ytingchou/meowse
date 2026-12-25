// Phase3 拆分：自 src/mcp.rs 機械搬移（原 mod tests），行為不變。
use super::*;

fn fake_path() -> String {
    format!("{}/tools/fake-mcp.py", env!("CARGO_MANIFEST_DIR"))
}

fn temp_home(tag: &str) -> PathBuf {
    let dir = effects::temp_dir().join(format!("meowse-mcp-test-{}-{}", tag, effects::process_id()));
    let _ = effects::ensure_dir_all(&dir);
    dir
}

#[test]
fn var_expansion_and_masking() {
    effects::env_set_var("MEOWSE_TEST_TOKEN_X", "s3cret");
    assert_eq!(expand_vars("Bearer $MEOWSE_TEST_TOKEN_X").unwrap(), "Bearer s3cret");
    assert_eq!(expand_vars("${MEOWSE_TEST_TOKEN_X}").unwrap(), "s3cret");
    assert!(expand_vars("$MEOWSE_NOT_SET_XYZ").is_err());
    assert_eq!(mask_secret("$MEOWSE_TEST_TOKEN_X"), "$MEOWSE_TEST_TOKEN_X");
    assert_eq!(mask_secret("Bearer $MEOWSE_TEST_TOKEN_X"), "Bearer $MEOWSE_TEST_TOKEN_X");
    assert_eq!(mask_secret("plain-secret"), MASK);
}

#[test]
fn permission_classification() {
    let cfg = ServerCfg::default();
    let read = json!({"name": "search_issues", "annotations": {"readOnlyHint": true}});
    let write = json!({"name": "create_issue"});
    let unknown = json!({"name": "frobnicate"});
    let destructive =
        json!({"name": "get_and_purge", "annotations": {"destructiveHint": true}});
    assert_eq!(effective_permission(&cfg, &read), "allow");
    assert_eq!(effective_permission(&cfg, &write), "ask");
    assert_eq!(effective_permission(&cfg, &unknown), "ask");
    assert_eq!(effective_permission(&cfg, &destructive), "ask");
    let mut cfg2 = ServerCfg::default();
    cfg2.tool_permissions.insert("create_issue".into(), "deny".into());
    assert_eq!(effective_permission(&cfg2, &write), "deny");
}

#[test]
fn config_roundtrip_masked_preserve() {
    let home = temp_home("cfg");
    let mut cfg = ServerCfg {
        name: "gitlab".into(),
        url: "http://gitlab-mcp.intra/mcp".into(),
        enabled: true,
        timeout_secs: 30,
        ..Default::default()
    };
    cfg.headers.insert("Authorization".into(), "Bearer $GITLAB_TOKEN".into());
    cfg.headers.insert("X-Api-Key".into(), "plainkey".into());
    save_config(&home, &[cfg]).unwrap();
    let (loaded, exists) = load_config(&home).unwrap();
    assert!(exists);
    assert_eq!(loaded.len(), 1);
    assert!(!loaded[0].allow_background);
    let masked = loaded[0].masked_json();
    assert_eq!(masked["headers"]["Authorization"], "Bearer $GITLAB_TOKEN");
    assert_eq!(masked["headers"]["X-Api-Key"], MASK);
    // UI 送回遮罩值 -> 保留原值
    let ui = vec![json!({"name":"gitlab","url":"http://gitlab-mcp.intra/mcp","enabled":true,
        "headers":{"Authorization":"Bearer $GITLAB_TOKEN","X-Api-Key":MASK}})];
    let back = servers_from_ui(&ui, &loaded);
    assert_eq!(back[0].headers["X-Api-Key"], "plainkey");
}

#[test]
fn stdio_fake_server_integration() {
    let home = temp_home("stdio");
    let cfg = ServerCfg {
        name: "fake".into(),
        command: "python3".into(),
        args: vec![fake_path(), "stdio".into()],
        enabled: true,
        timeout_secs: 10,
        ..Default::default()
    };
    save_config(&home, &[cfg]).unwrap();
    let mgr = McpManager::new(home);
    let t = mgr.test("fake");
    assert_eq!(t["ok"], true, "test failed: {}", t);
    let tools = t["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 3);
    let search = tools.iter().find(|x| x["name"] == "search_issues").unwrap();
    assert_eq!(search["permission"], "allow");
    let create = tools.iter().find(|x| x["name"] == "create_issue").unwrap();
    assert_eq!(create["permission"], "ask");
    let cfg = mgr.find("fake").unwrap();
    let out = mgr.call_raw(&cfg, "search_issues", json!({"query": "bug"})).unwrap();
    assert_eq!(out["ok"], true);
    let text = out["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("bug"), "{}", text);
    // 會出錯的工具 -> rpc error 分類
    let err = mgr.call_raw(&cfg, "explode", json!({})).unwrap_err();
    assert_eq!(err.kind, "rpc");
    mgr.invalidate();
}

#[test]
fn http_fake_server_integration() {
    // 找空埠
    let listener = effects::tcp_listen("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let mut child = effects::spawn_child(effects::command("python3")
        .args([fake_path(), "http".into(), port.to_string()])
        .stdout(Stdio::null())
        .stderr(Stdio::null()))
        .unwrap();
    // 等 server 起來
    let mut up = false;
    for _ in 0..50 {
        if effects::tcp_connect(("127.0.0.1", port)).is_ok() {
            up = true;
            break;
        }
        effects::pause(Duration::from_millis(100));
    }
    assert!(up, "fake http mcp did not start");
    let home = temp_home("http");
    let cfg = ServerCfg {
        name: "fakehttp".into(),
        url: format!("http://127.0.0.1:{}/mcp", port),
        enabled: true,
        timeout_secs: 10,
        ..Default::default()
    };
    save_config(&home, &[cfg]).unwrap();
    let mgr = McpManager::new(home);
    let t = mgr.test("fakehttp");
    assert_eq!(t["ok"], true, "http test failed: {}", t);
    assert_eq!(t["tools"].as_array().unwrap().len(), 3);
    let cfg = mgr.find("fakehttp").unwrap();
    // tools/call 走 SSE 回應
    let out = mgr.call_raw(&cfg, "search_issues", json!({"query": "x"})).unwrap();
    assert_eq!(out["ok"], true);
    // 404 分類
    let mut bad = cfg.clone();
    bad.name = "bad".into();
    bad.url = format!("http://127.0.0.1:{}/nope", port);
    save_config(&mgr.home, &[cfg.clone(), bad]).unwrap();
    let t2 = mgr.test("bad");
    assert_eq!(t2["ok"], false);
    assert_eq!(t2["errorKind"], "not_found");
    let _ = child.kill();
    let _ = child.wait();
}

#[test]
fn https_url_parsed() {
    let u = parse_mcp_url("https://gitlab-mcp.intra/mcp").unwrap();
    assert!(u.tls);
    assert_eq!(u.port, 443);
    assert_eq!(u.host, "gitlab-mcp.intra");
    let u2 = parse_mcp_url("http://[::1]:8080/mcp").unwrap();
    assert!(!u2.tls);
    assert_eq!(u2.host, "::1");
    assert_eq!(u2.port, 8080);
    assert!(parse_mcp_url("ftp://x/mcp").is_err());
}

#[test]
fn truncate_long_result() {
    let long = "x".repeat(5000);
    let (out, truncated) =
        truncate_result(json!({"content":[{"type":"text","text":long}]}), 1000);
    assert!(truncated);
    assert!(out["content"][0]["text"].as_str().unwrap().contains("已截斷"));
}
