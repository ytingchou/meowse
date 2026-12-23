//! v0.16.2 測試：agent 錯誤浮現（message_end / assistantMessageEvent
//! error / agent_end 三情境）、診斷記錄、extension schema 硬化、
//! doctor 診斷與 uninstall-extension。
//! 硬規則：不含任何 credentials 字面量（auth 執行期產生）。

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;

use meowse::app::App;
use meowse::http::{Request, Response};
use meowse::{util, v162};
use serde_json::{json, Value};

static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn tmp_home(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("meowse-v162-{}-{}", tag, util::new_id("t")));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn req(method: &str, path: &str, auth: &str, body: Value) -> Request {
    let mut headers = HashMap::new();
    headers.insert(["x-meowse", "token"].join("-"), auth.to_string());
    Request {
        method: method.into(),
        path: path.into(),
        http_version: "HTTP/1.1".into(),
        query: HashMap::new(),
        headers,
        body: body.to_string().into_bytes(),
        peer: "127.0.0.1".into(),
    }
}

fn resp_json(resp: Response) -> Value {
    match resp {
        Response::Bytes { body, .. } => serde_json::from_slice(&body).unwrap_or(json!({})),
        Response::Sse(_) => json!({}),
    }
}

#[test]
fn error_extraction_three_sources() {
    // 1) message_end stopReason=error + errorMessage
    let msg = json!({"role":"assistant","content":[],"stopReason":"error",
                     "errorMessage":"provider 拒絕工具 schema"});
    assert_eq!(v162::error_from_message(&msg).unwrap(), "provider 拒絕工具 schema");
    // 正常結束不誤報
    let ok = json!({"role":"assistant","content":[],"stopReason":"stop"});
    assert!(v162::error_from_message(&ok).is_none());
    // aborted
    let aborted = json!({"role":"assistant","content":[],"stopReason":"aborted"});
    assert!(v162::error_from_message(&aborted).unwrap().contains("aborted"));

    // 2) assistantMessageEvent type=error（泛型搜 errorMessage/message/reason）
    let delta = json!({"type":"error","reason":"error",
                       "error":{"role":"assistant","errorMessage":"upstream 502"}});
    assert_eq!(v162::error_from_assistant_event(&delta).unwrap(), "upstream 502");
    let delta2 = json!({"type":"error","error":{"message":"連線失敗"}});
    assert_eq!(v162::error_from_assistant_event(&delta2).unwrap(), "連線失敗");
    let delta3 = json!({"type":"text_delta","delta":"hi"});
    assert!(v162::error_from_assistant_event(&delta3).is_none());

    // 3) agent_end messages 最後一則 assistant
    let ev = json!({"type":"agent_end","messages":[
        {"role":"user","content":"hi"},
        {"role":"assistant","content":[],"stopReason":"error",
         "errorMessage":"quota exceeded"}]});
    assert_eq!(v162::error_from_agent_end(&ev).unwrap(), "quota exceeded");
    let ev_ok = json!({"type":"agent_end","messages":[
        {"role":"assistant","content":[],"stopReason":"stop"}]});
    assert!(v162::error_from_agent_end(&ev_ok).is_none());

    // 泛型錯誤不覆蓋具體錯誤；具體可覆蓋泛型
    assert_eq!(
        v162::merge_error("upstream 502", "stopReason=error（provider 未給 errorMessage）"),
        "upstream 502"
    );
    assert_eq!(
        v162::merge_error("provider 回報 error（無詳細訊息）", "quota exceeded"),
        "quota exceeded"
    );

    // 去敏：長英數串遮罩、截斷
    let long = format!("失敗 {}", "A".repeat(40));
    let s = v162::sanitize_error(&long);
    assert!(s.contains("已遮罩") && !s.contains(&"A".repeat(40)), "{}", s);

    // 格式化：原因＋下一步含 uninstall-extension / doctor
    let text = v162::format_agent_error("provider 拒絕工具 schema");
    assert!(text.contains("⚠️ agent 出錯：provider 拒絕工具 schema"));
    assert!(text.contains("uninstall-extension") && text.contains("doctor"));
}

#[test]
fn extension_schema_hardened_and_counts() {
    let mut total = 0;
    for (name, src) in v162::EXTENSIONS {
        assert!(src.contains(&format!("Meowse extension version: {}", env!("CARGO_PKG_VERSION"))), "{} 缺版本標記", name);
        assert!(!src.contains("Type.Any"), "{} 仍含 Type.Any（空 schema）", name);
        assert!(!src.contains("Type.Record"), "{} 仍含 Type.Record（patternProperties）", name);
        assert!(!src.contains("items: {}"), "{} 仍含空 items", name);
        assert!(v162::parse_risk_scan(src).is_empty(), "{} parse 風險：{:?}",
                name, v162::parse_risk_scan(src));
        assert!(v162::schema_risk_scan(src).is_empty(), "{} schema 風險", name);
        total += v162::count_tools(src);
    }
    // agent-tools 69 + browser 13 + mcp 6，approval 無工具（v0.20 新增 5 個 meowse_ 工具）
    assert_eq!(total, 88, "工具總數");
    for (name, src) in v162::EXTENSIONS.iter().skip(1) {
        assert!(src.contains("additionalProperties: false"), "{} 頂層應明示", name);
        assert!(src.contains("additionalProperties: true"), "{} object 欄位應明示", name);
        assert!(src.contains("anyOf"), "{} array items 應為 anyOf 聯集", name);
    }
    // parse 風險掃描能抓提前結束模式
    let bad = "/**\n * space_records_*/, space_actions_*\n */\ncode();\n";
    assert!(!v162::parse_risk_scan(bad).is_empty());
}

#[test]
fn doctor_lines_and_uninstall() {
    let dir = tmp_home("ext");
    // 未安裝
    let lines = v162::extension_doctor_lines(&dir);
    assert!(lines.iter().any(|l| l.contains("meowse-approval.ts：未安裝")), "{:?}", lines);
    assert!(lines.iter().any(|l| l.contains("工具總數") && l.contains("88")), "{:?}", lines);
    let (lines, removed, failed) = v162::uninstall_extensions(&dir);
    assert_eq!((removed, failed), (0, 0));
    assert!(lines.iter().all(|l| l.contains("未安裝")));

    // 安裝內建版 + 一個手改舊版（parse 風險）
    for (name, content) in v162::EXTENSIONS {
        std::fs::write(dir.join(name), content).unwrap();
    }
    std::fs::write(
        dir.join("meowse-mcp.ts"),
        "/**\n * records_*/, actions_*\n */\nconst x = 1;\n",
    )
    .unwrap();
    let lines = v162::extension_doctor_lines(&dir);
    assert!(lines.iter().any(|l| l.contains("meowse-approval.ts：已安裝")
        && l.contains(&format!("v{}", env!("CARGO_PKG_VERSION"))) && l.contains("與內建相同")
        && l.contains("bytes")), "{:?}", lines);
    assert!(lines.iter().any(|l| l.contains("meowse-mcp.ts：已安裝")
        && l.contains("與內建不同") && l.contains("parse error 風險")), "{:?}", lines);

    // uninstall 誠實列出並真的移除
    let (lines, removed, failed) = v162::uninstall_extensions(&dir);
    assert_eq!((removed, failed), (4, 0));
    assert_eq!(lines.iter().filter(|l| l.contains("已移除")).count(), 4);
    for (name, _) in v162::EXTENSIONS {
        assert!(!dir.join(name).exists(), "{} 應已移除", name);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn cli_uninstall_extension() {
    let home = tmp_home("cli");
    let ext_dir = home.join(".pi/agent/extensions");
    std::fs::create_dir_all(&ext_dir).unwrap();
    for (name, content) in v162::EXTENSIONS {
        std::fs::write(ext_dir.join(name), content).unwrap();
    }
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_meowse"))
        .arg("uninstall-extension")
        .env("HOME", &home)
        .env("USERPROFILE", &home)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "stdout={} stderr={}", stdout,
            String::from_utf8_lossy(&out.stderr));
    assert!(stdout.contains("已移除 4 個 extension"), "{}", stdout);
    for (name, _) in v162::EXTENSIONS {
        assert!(!ext_dir.join(name).exists());
    }
    // 再跑一次：誠實說沒有找到，exit 0
    let out2 = std::process::Command::new(env!("CARGO_BIN_EXE_meowse"))
        .arg("uninstall-extension")
        .env("HOME", &home)
        .env("USERPROFILE", &home)
        .output()
        .unwrap();
    assert!(out2.status.success());
    assert!(String::from_utf8_lossy(&out2.stdout).contains("沒有找到"));
    // --help 有同步
    let help = std::process::Command::new(env!("CARGO_BIN_EXE_meowse"))
        .arg("--help")
        .output()
        .unwrap();
    assert!(String::from_utf8_lossy(&help.stdout).contains("uninstall-extension"));
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn fake_pi_error_scenarios_surface_in_chat() {
    let _guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let fake = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tools/fake-pi.py");
    let home = tmp_home("chat");
    let wrapper = home.join("fake-pi");
    std::fs::write(
        &wrapper,
        format!("#!/bin/sh\nexec python3 \"{}\" \"$@\"\n", fake.display()),
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    std::env::set_var("MEOWSE_PI", wrapper.display().to_string());
    std::fs::write(
        home.join("data.json"),
        json!({"chats":[{"id":"main","title":"主對話","isMain":true,
                         "updatedAt":1000,"lastReadAt":1000,"messages":[]}]})
        .to_string(),
    )
    .unwrap();
    let auth = util::new_id("t");
    let app = App::new(home.clone(), auth.clone(), false);
    assert!(!app.demo, "fake-pi 應被偵測");

    let scenarios = [
        ("[[meowse-err-message-end]] 你好", "拒絕工具 schema"),
        ("[[meowse-err-assistant-event]] 你好", "upstream 502"),
        ("[[meowse-err-agent-end]] 你好", "quota exceeded"),
        ("[[meowse-err-partial]] 你好", "中途斷線"),
    ];
    for (i, (prompt, expect)) in scenarios.iter().enumerate() {
        let r = resp_json(app.handle(req(
            "POST",
            "/api/chats/main/messages",
            &auth,
            json!({"text": prompt}),
        )));
        assert_eq!(r["ok"], true, "送出失敗：{}", r);
        // 等 assistant 訊息落地（finalize）
        let mut text = String::new();
        for _ in 0..100 {
            let chat = resp_json(app.handle(req("GET", "/api/chats/main", &auth, json!({}))));
            let assistants: Vec<&Value> = chat["messages"]
                .as_array()
                .map(|a| a.iter().filter(|m| m["role"] == "assistant").collect())
                .unwrap_or_default();
            if assistants.len() > i {
                text = assistants[i]["text"].as_str().unwrap_or("").to_string();
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        assert!(text.contains(expect), "情境 {} 訊息應含原因「{}」，實際：{}", i, expect, text);
        assert_ne!(text.trim(), "（agent 沒有輸出文字）", "不可只剩空文字文案");
        if i < 3 {
            assert!(text.contains("⚠️ agent 出錯"), "情境 {}：{}", i, text);
            assert!(text.contains("uninstall-extension"), "情境 {} 應給下一步：{}", i, text);
        } else {
            assert!(text.contains("這是部分回覆"), "部分文字應保留：{}", text);
            assert!(text.contains("附註"), "有文字也有錯誤應附註：{}", text);
        }
    }

    // 診斷記錄：Activity 有 agent_error、Inbox 有出錯通知
    let activity = resp_json(app.handle(req("GET", "/api/activity", &auth, json!({}))));
    let act_text = activity.to_string();
    assert!(act_text.contains("agent_error"), "Activity 應記診斷：{}", act_text);
    assert!(act_text.contains("stopReason=error"), "診斷應含 stopReason：{}", act_text);
    assert!(act_text.contains("message_end"), "診斷應含事件計數：{}", act_text);
    let inbox = resp_json(app.handle(req("GET", "/api/inbox", &auth, json!({}))));
    assert!(inbox.to_string().contains("agent 出錯"), "Inbox 應有出錯通知：{}", inbox);

    // oneshot 路徑：無文字＋錯誤回 Err 帶原因
    let err = match app.run_oneshot("[[meowse-err-message-end]] 做事", "fast") {
        Ok((text, _)) => panic!("oneshot 出錯應回 Err，實際 Ok：{}", text),
        Err(e) => e,
    };
    assert!(err.contains("拒絕工具 schema") && err.contains("uninstall-extension"), "{}", err);

    std::env::remove_var("MEOWSE_PI");
    let _ = std::fs::remove_dir_all(&home);
}
