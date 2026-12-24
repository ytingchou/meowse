//! v0.23.1 E2E（黑箱）：真 binary 的 CLI 與程序生命週期。
//! 重構安全網——只斷言使用者看得到的行為（exit code/輸出/檔案效果/
//! 重啟後資料還在），不斷言內部實作。DEMO 模式、不連外網。

include!("v231_e2e_common.rs");

#[test]
fn cli_version_help_and_unknown_command() {
    let home = temp_home("cli-basic");
    let (code, out, _) = run_cli(&home, &["--version"], &[]);
    assert_eq!(code, 0);
    assert!(out.starts_with("meowse "), "version 輸出：{}", out);
    assert!(out.contains(env!("CARGO_PKG_VERSION")), "{}", out);

    let (code, out, _) = run_cli(&home, &["--help"], &[]);
    assert_eq!(code, 0);
    for needle in ["doctor", "ask", "export", "import", "--bind", "MEOWSE_HOME"] {
        assert!(out.contains(needle), "help 缺 {}：\n{}", needle, out);
    }

    // 不認識的指令：exit 2 + 誠實提示，不假裝啟動
    let (code, _out, err) = run_cli(&home, &["no-such-command"], &[]);
    assert_eq!(code, 2, "stderr：{}", err);
    assert!(err.contains("--help"), "{}", err);

    // ask 沒給問題：用法錯誤 exit 2
    let (code, _out, err) = run_cli(&home, &["ask"], &[]);
    assert_eq!(code, 2, "stderr：{}", err);
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn cli_doctor_and_status_offline_are_honest() {
    let home = temp_home("cli-doctor");
    let (code, out, err) = run_cli(&home, &["doctor"], &[]);
    assert_eq!(code, 0, "doctor 失敗：{}{}", out, err);
    assert!(out.contains("doctor"), "{}", out);
    assert!(out.contains("資料目錄"), "{}", out);

    // 服務沒跑時 status --json 誠實回 live=null，不捏造
    let (code, out, _) = run_cli(&home, &["status", "--json"], &[]);
    assert_eq!(code, 0, "{}", out);
    let v: Value = serde_json::from_str(&out).expect("status --json 應為 JSON");
    assert!(v["live"].is_null(), "離線應 live=null：{}", v);
    assert_eq!(v["version"], env!("CARGO_PKG_VERSION"));

    let (code, out, _) = run_cli(&home, &["status"], &[]);
    assert_eq!(code, 0);
    assert!(out.contains("離線"), "{}", out);
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn cli_ask_demo_answers_and_labels_demo() {
    let home = temp_home("cli-ask");
    let (code, out, err) = run_cli(&home, &["ask", "你好，介紹一下你自己"], &[]);
    assert_eq!(code, 0, "ask 失敗：{}{}", out, err);
    assert!(!out.trim().is_empty(), "ask 應有回答");
    // DEMO 必須誠實標示不是真 agent（stdout 或 stderr 至少一處）
    assert!(
        out.contains("DEMO") || err.contains("DEMO") || err.contains("示範"),
        "DEMO 未標示：out={} err={}",
        out,
        err
    );
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn cli_export_import_roundtrip_restores_data() {
    // A home 建資料 → export → B home import → B 起 server 看得到
    let home_a = temp_home("cli-export-a");
    let mut srv = Server::start_in(home_a.clone(), false);
    let (status, goal) = srv.post("/api/goals", json!({ "title": "備份還原目標" }));
    assert_eq!(status, 200, "{}", goal);
    srv.stop_keep_home();
    drop(srv);

    let backup = home_a.join("e2e-backup.json");
    let (code, out, err) = run_cli(&home_a, &["export", backup.to_str().unwrap()], &[]);
    assert_eq!(code, 0, "export 失敗：{}{}", out, err);
    let content = std::fs::read_to_string(&backup).unwrap();
    assert!(content.contains("備份還原目標"), "備份應含目標資料");

    let home_b = temp_home("cli-import-b");
    let (code, out, err) = run_cli(&home_b, &["import", backup.to_str().unwrap()], &[]);
    assert_eq!(code, 0, "import 失敗：{}{}", out, err);
    let srv_b = Server::start_in(home_b, false);
    let (status, goals) = srv_b.get("/api/goals");
    assert_eq!(status, 200);
    assert!(
        goals
            .as_array()
            .map(|a| a.iter().any(|g| g["title"] == "備份還原目標"))
            .unwrap_or(false),
        "還原後應看得到目標：{}",
        goals
    );
    let _ = std::fs::remove_dir_all(&home_a);
}

#[test]
fn cli_export_encrypted_needs_passphrase_and_roundtrips() {
    let home = temp_home("cli-enc");
    // 無 passphrase 環境變數 → 誠實失敗，不寫明文假裝加密
    let out_path = home.join("enc.json");
    let (code, _out, err) = run_cli(
        &home,
        &["export", out_path.to_str().unwrap(), "--encrypt"],
        &[("MEOWSE_BACKUP_PASSPHRASE", "")],
    );
    // 空字串可能被視為有給；只斷言「失敗」或「檔案不是明文備份」二選一的誠實行為
    if code == 0 {
        let c = std::fs::read_to_string(&out_path).unwrap_or_default();
        assert!(!c.contains("\"chats\""), "加密匯出不應是明文 JSON");
    } else {
        assert!(
            err.contains("MEOWSE_BACKUP_PASSPHRASE") || err.contains("密碼"),
            "{}",
            err
        );
    }

    // 有 passphrase（執行期產生）→ 加密匯出 → 同 passphrase 還原成功
    let pass = fresh_auth();
    let enc = home.join("enc2.json");
    let (code, out, err) = run_cli(
        &home,
        &["export", enc.to_str().unwrap(), "--encrypt"],
        &[("MEOWSE_BACKUP_PASSPHRASE", &pass)],
    );
    assert_eq!(code, 0, "加密匯出失敗：{}{}", out, err);
    let home_b = temp_home("cli-enc-b");
    let (code, out, err) = run_cli(
        &home_b,
        &["import", enc.to_str().unwrap()],
        &[("MEOWSE_BACKUP_PASSPHRASE", &pass)],
    );
    assert_eq!(code, 0, "加密還原失敗：{}{}", out, err);

    // 錯誤 passphrase → 還原失敗（不靜默成功）
    let wrong = fresh_auth();
    let home_c = temp_home("cli-enc-c");
    let (code, _out, _err) = run_cli(
        &home_c,
        &["import", enc.to_str().unwrap()],
        &[("MEOWSE_BACKUP_PASSPHRASE", &wrong)],
    );
    assert_ne!(code, 0, "錯誤密碼不應還原成功");
    for h in [&home, &home_b, &home_c] {
        let _ = std::fs::remove_dir_all(h);
    }
}

#[test]
fn server_restart_preserves_chats_goals_and_settings() {
    let home = temp_home("restart");
    let mut srv = Server::start_in(home.clone(), false);
    let (chat_id, _c) = srv.chat_with_reply("重啟後還要在");
    let (status, _g) = srv.post("/api/goals", json!({ "title": "重啟目標" }));
    assert_eq!(status, 200);
    let (status, _v) = srv.call(
        "PUT",
        "/api/identity",
        Some(json!({ "assistantName": "重啟喵" })),
    );
    assert_eq!(status, 200);
    srv.stop_keep_home();
    drop(srv);

    // 同 home 重啟：對話（含回覆）、目標、身分設定都還在
    let srv2 = Server::start_in(home.clone(), false);
    let (status, chat) = srv2.get(&format!("/api/chats/{}", chat_id));
    assert_eq!(status, 200, "重啟後對話消失：{}", chat);
    assert!(
        chat["messages"]
            .as_array()
            .map(|ms| ms.len() >= 2)
            .unwrap_or(false),
        "重啟後訊息應保留：{}",
        chat
    );
    let (_s, goals) = srv2.get("/api/goals");
    assert!(
        goals
            .as_array()
            .map(|a| a.iter().any(|g| g["title"] == "重啟目標"))
            .unwrap_or(false),
        "{}",
        goals
    );
    let (_s, id) = srv2.get("/api/identity");
    assert_eq!(id["assistantName"], "重啟喵", "{}", id);
}

#[test]
fn second_instance_same_home_is_refused_unless_allowed() {
    let home = temp_home("singleton");
    let srv = Server::start_in(home.clone(), false);
    // 同 home 第二實例：誠實提示已在執行並退出（不雙開搶資料）
    let port2 = free_port();
    let (code, out, err) = run_cli(
        &home,
        &[
            "--no-supervisor",
            "--no-open",
            "--no-tray",
            "--demo",
            "--bind",
            "127.0.0.1",
            "--port",
            &port2.to_string(),
        ],
        &[],
    );
    assert_eq!(code, 0, "第二實例應正常退出：{}{}", out, err);
    assert!(
        out.contains("已在執行") || err.contains("已在執行"),
        "應提示已在執行：{}{}",
        out,
        err
    );
    // 原實例不受影響
    assert!(http_probe(srv.port, "/api/health"));

    // --allow-multiple 明確允許第二實例（雙實例連線場景靠它或不同 home）
    let mut srv2 = Server::start_in_with(home.clone(), false, &["--allow-multiple"]);
    assert!(http_probe(srv2.port, "/api/health"));
    srv2.stop_keep_home();
    drop(srv2);
    drop(srv);
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn invalid_bind_address_refuses_to_start() {
    let home = temp_home("bad-bind");
    // 不合法綁定位址：直接停（exit 2），不靜默退回預設暴露區網
    let (code, _out, err) = run_cli(
        &home,
        &[
            "--no-supervisor",
            "--no-open",
            "--demo",
            "--bind",
            "192.168.1.10",
            "--port",
            &free_port().to_string(),
        ],
        &[],
    );
    assert_eq!(code, 2, "stderr：{}", err);
    assert!(!err.is_empty(), "應說明拒絕原因");
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn supervisor_serves_and_cli_stop_shuts_it_down() {
    let home = temp_home("supervisor");
    let mut srv = Server::start_in(home.clone(), true);
    let (status, health) = http_json(srv.port, "GET", "/api/health", None, None);
    assert_eq!(status, 200);
    assert_eq!(health["ok"], true);
    assert_eq!(health["supervised"], true, "supervisor 模式應標示：{}", health);

    // meowse stop → 服務正常退出、supervisor 不重啟
    let (code, out, err) = run_cli(&home, &["stop"], &[]);
    assert_eq!(code, 0, "stop 失敗：{}{}", out, err);
    let mut child = srv.child.take().unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    let exit = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) => {
                assert!(Instant::now() < deadline, "stop 後 supervisor 未在 20 秒內退出");
                std::thread::sleep(Duration::from_millis(150));
            }
            Err(e) => panic!("wait 失敗：{}", e),
        }
    };
    assert!(exit.success(), "stop 應正常退出：{}", exit);
    // 埠已釋放（真的停了，不是假裝）
    wait_for("埠釋放", 10, || !http_probe(srv.port, "/api/health"));
    srv.keep_home = true;
    drop(srv);
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn stale_stop_request_does_not_kill_next_start() {
    // 服務沒跑時先下 stop（寫請求檔），之後啟動不應被陳舊請求殺掉
    let home = temp_home("stale-stop");
    let (code, _out, _err) = run_cli(&home, &["stop"], &[]);
    assert_eq!(code, 0);
    let srv = Server::start_in(home.clone(), false);
    std::thread::sleep(Duration::from_millis(1500));
    assert!(
        http_probe(srv.port, "/api/health"),
        "陳舊 stop 請求不應殺掉新啟動的服務；log：{}",
        srv.log_tail()
    );
    drop(srv);
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn cli_mcp_list_and_autostart_status_do_not_crash() {
    let home = temp_home("cli-misc");
    let (code, out, err) = run_cli(&home, &["mcp", "list"], &[]);
    assert_eq!(code, 0, "mcp list 失敗：{}{}", out, err);
    let (code, out, err) = run_cli(&home, &["autostart", "status"], &[]);
    assert_eq!(code, 0, "autostart status 失敗：{}{}", out, err);
    assert!(out.contains("開機啟動"), "{}", out);
    // notify 缺參數 → 用法錯誤，不送出任何通知
    let (code, _out, _err) = run_cli(&home, &["notify"], &[]);
    assert_eq!(code, 2);
    let _ = std::fs::remove_dir_all(&home);
}
