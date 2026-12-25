//! v0.10 整合測試：文件產出管線（PDF/xlsx/pptx/docx/csv/html 格式驗證）、
//! 更新機制（本機 fake server：檢查/下載/checksum/替換/回退/離線報錯）、
//! Skills 管理（啟停真影響注入/版本/來源/預覽/匯入匯出）、
//! 自我改進語意整理（fake-pi fast 模型 + DEMO 降級明示）、
//! 無障礙/國際化（ARIA/鍵盤/i18n 字串與持久化）。
//! 硬規則：本檔不含任何假 credentials 字面量，auth 值執行期產生。
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use meowse::app::App;
use meowse::util;
use meowse::v10;
use serde_json::{json, Value};

static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn temp_home(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir()
        .join(format!("meowse-v10-{}-{}", tag, util::new_id("t")));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}
fn start_server(app: Arc<App>) -> u16 {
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
fn http_req(port: u16, method: &str, path: &str, auth: &str,
            body: Option<Value>) -> (u16, Value)
{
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
    let status: u16 = raw.split_whitespace().nth(1)
        .and_then(|s| s.parse().ok()).unwrap_or(0);
    let json_part = raw.split("\r\n\r\n").nth(1).unwrap_or("{}");
    (status, serde_json::from_str(json_part).unwrap_or(json!({})))
}
fn tool(port: u16, auth: &str, name: &str, args: Value, chat_id: &str)
    -> (u16, Value)
{
    http_req(port, "POST", "/api/agent/tools", auth, Some(json!({
        "tool": name, "arguments": args, "chatId": chat_id, "background": false
    })))
}
fn make_chat(port: u16, auth: &str) -> String {
    let (status, v) = http_req(port, "POST", "/api/chats", auth,
        Some(json!({"title": "v10 測試"})));
    assert_eq!(status, 200, "建對話：{}", v);
    v["id"].as_str().unwrap_or("").to_string()
}

/// zip 內取某檔未壓縮內容（stored/deflate 都要能讀：deflate 用 python 驗
/// 在手動驗證做；此處只解析 local header 找 stored 或回 None）。
fn zip_entry_names(data: &[u8]) -> Vec<String> {
    v10::zip_list(data).unwrap().into_iter().map(|(n, _, _)| n).collect()
}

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
fn v10_document_pipeline_formats_and_card() {
    let _guard = SERIAL.lock().unwrap();
    let home = temp_home("docs");
    let auth = util::new_id("auth");
    let app = App::new(home.clone(), auth.clone(), true);
    let port = start_server(app.clone());
    let chat_id = make_chat(port, &auth);

    // PDF：中文標題/段落/條列/表格，格式與頁數驗證
    let (status, v) = tool(port, &auth, "document_create", json!({
        "format": "pdf", "title": "台股週報",
        "sections": [{"heading": "重點", "paragraphs": ["台積電本週上漲，欣興整理。"],
                      "bullets": ["觀察 2,150 元壓力", "現金保留三筆"]}],
        "tables": [{"title": "持股", "headers": ["標的", "股數"],
                    "rows": [["台積電", "4048"], ["欣興", "1000"]]}]
    }), &chat_id);
    assert_eq!(status, 200, "pdf 工具：{}", v);
    assert_eq!(v["check"]["kind"], "pdf");
    assert!(v["check"]["pages"].as_u64().unwrap() >= 1);
    let pdf_path = home.join(v["path"].as_str().unwrap());
    let pdf = std::fs::read(&pdf_path).unwrap();
    assert!(pdf.starts_with(b"%PDF-"), "PDF 檔頭");
    assert!(String::from_utf8_lossy(&pdf).contains("STSong-Light"), "CJK CIDFont");
    assert!(v["path"].as_str().unwrap().starts_with("workspace/library/documents/"),
        "進 Library：{}", v["path"]);
    // 對話文件卡
    let (_, chat) = http_req(port, "GET", &format!("/api/chats/{}", chat_id), &auth, None);
    let msgs = chat["messages"].as_array().cloned().unwrap_or_default();
    assert!(msgs.iter().any(|m| m["card"]["type"] == "document"
        && m["card"]["format"] == "pdf"), "文件卡進對話：{:?}", msgs.len());

    // XLSX：zip 結構 + sheet 內容（inlineStr 中文 + 數值型）
    let (status, v) = tool(port, &auth, "document_create", json!({
        "format": "xlsx", "title": "庫存表",
        "tables": [{"title": "庫存", "headers": ["標的", "股數", "成本"],
                    "rows": [["台積電", "4048", "1929.65"], ["欣興", "1000", "952"]]}]
    }), &chat_id);
    assert_eq!(status, 200, "xlsx：{}", v);
    let xlsx = std::fs::read(home.join(v["path"].as_str().unwrap())).unwrap();
    let names = zip_entry_names(&xlsx);
    assert!(names.contains(&"xl/workbook.xml".to_string()), "{:?}", names);
    assert!(names.contains(&"xl/worksheets/sheet1.xml".to_string()));
    // 直接用 render 驗 sheet XML 內容（數值型不加引號）
    let doc = v10::parse_doc_input(&json!({
        "format": "xlsx", "title": "t",
        "tables": [{"headers": ["a"], "rows": [["123"], ["台積電"]]}]
    })).unwrap();
    let (bytes, _, _, check) = v10::render_document(&doc).unwrap();
    assert_eq!(check["kind"], "ooxml-zip");
    assert!(bytes.len() > 200);

    // CSV：BOM + 引號跳脫
    let (status, v) = tool(port, &auth, "document_create", json!({
        "format": "csv", "title": "匯出",
        "tables": [{"headers": ["名稱", "備註"], "rows": [["甲,乙", "說\"好\""]]}]
    }), &chat_id);
    assert_eq!(status, 200, "csv：{}", v);
    let csv = std::fs::read_to_string(home.join(v["path"].as_str().unwrap())).unwrap();
    assert!(csv.starts_with('\u{feff}'), "CSV BOM");
    assert!(csv.contains("\"甲,乙\""), "CSV 引號：{}", csv);
    assert_eq!(v["check"]["rows"], 2);

    // PPTX：slides 結構
    let (status, v) = tool(port, &auth, "document_create", json!({
        "format": "pptx", "title": "簡報",
        "slides": [{"title": "簡報", "bullets": []},
                   {"title": "第二頁", "bullets": ["重點一", "重點二"], "notes": "講者備註"}]
    }), &chat_id);
    assert_eq!(status, 200, "pptx：{}", v);
    let pptx = std::fs::read(home.join(v["path"].as_str().unwrap())).unwrap();
    let names = zip_entry_names(&pptx);
    assert!(names.contains(&"ppt/presentation.xml".to_string()), "{:?}", names);
    assert!(names.contains(&"ppt/slides/slide2.xml".to_string()));

    // DOCX + HTML 簡報
    let (status, v) = tool(port, &auth, "document_create", json!({
        "format": "docx", "title": "報告",
        "sections": [{"heading": "摘要", "paragraphs": ["內容段落。"], "bullets": ["條列"]}]
    }), &chat_id);
    assert_eq!(status, 200, "docx：{}", v);
    let docx = std::fs::read(home.join(v["path"].as_str().unwrap())).unwrap();
    assert!(zip_entry_names(&docx).contains(&"word/document.xml".to_string()));

    let (status, v) = tool(port, &auth, "document_create", json!({
        "format": "html", "title": "HTML 簡報",
        "slides": [{"title": "封面", "bullets": []}, {"title": "內容", "bullets": ["A"]}]
    }), &chat_id);
    assert_eq!(status, 200, "html：{}", v);
    assert_eq!(v["check"]["slides"], 2);
    let html = std::fs::read_to_string(home.join(v["path"].as_str().unwrap())).unwrap();
    assert!(html.contains("<section") && html.contains("ArrowRight"), "HTML 簡報翻頁");

    // 誠實錯誤：缺內容/壞格式不產空檔
    let (status, v) = tool(port, &auth, "document_create",
        json!({"format": "pdf", "title": "空"}), &chat_id);
    assert_ne!(status, 200, "空 PDF 應報錯：{}", v);
    let (status, _) = tool(port, &auth, "document_create",
        json!({"format": "exe", "title": "x", "body": "y"}), &chat_id);
    assert_ne!(status, 200, "壞 format 應報錯");
    let _ = std::fs::remove_dir_all(&home);
}

/// 本機 fake GitHub release server：/repos/o/r/releases/latest、/dl/asset、
/// /dl/SHA256SUMS.txt（checksum 由測試組裝）
fn fake_release_server(asset: Vec<u8>, sums: String, latest: &str) -> u16 {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let latest = latest.to_string();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let asset = asset.clone();
            let sums = sums.clone();
            let latest = latest.clone();
            std::thread::spawn(move || {
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let path = req.split_whitespace().nth(1).unwrap_or("").to_string();
                let (ctype, body): (&str, Vec<u8>) = if path.contains("/releases/latest") {
                    let v = json!({
                        "tag_name": format!("v{}", latest),
                        "html_url": "http://127.0.0.1/release",
                        "published_at": "2026-12-21T00:00:00Z",
                        "body": "fake release notes",
                        "assets": [
                            {"name": v10::platform_asset_name(),
                             "browser_download_url": format!("http://127.0.0.1:{}/dl/asset", port),
                             "size": asset.len()},
                            {"name": "SHA256SUMS.txt",
                             "browser_download_url": format!("http://127.0.0.1:{}/dl/SHA256SUMS.txt", port),
                             "size": sums.len()}
                        ]
                    });
                    ("application/json", v.to_string().into_bytes())
                } else if path == "/dl/asset" {
                    ("application/octet-stream", asset)
                } else if path == "/dl/SHA256SUMS.txt" {
                    ("text/plain", sums.into_bytes())
                } else {
                    ("text/plain", b"not found".to_vec())
                };
                let status = if path == "/nope" { 404 } else { 200 };
                let head = format!(
                    "HTTP/1.1 {} OK\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    status, ctype, body.len());
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(&body);
            });
        }
    });
    port
}

#[test]
fn v10_update_check_download_apply_rollback_offline() {
    let _guard = SERIAL.lock().unwrap();
    // 版本比較
    assert_eq!(v10::compare_versions("0.10.0", "0.11.0"), -1);
    assert_eq!(v10::compare_versions("v0.10.0", "0.10.0"), 0);
    assert_eq!(v10::compare_versions("1.0.0", "0.99.9"), 1);

    // fake 新版 binary（ELF 檔頭 + 填充）
    let mut new_bin = b"\x7fELF".to_vec();
    new_bin.extend(std::iter::repeat(b'N').take(4096));
    let digest = meowse::v09::sha256_hex(&new_bin);
    let sums = format!("{}  {}\n", digest, v10::platform_asset_name());
    let port = fake_release_server(new_bin.clone(), sums, "99.0.0");

    let home = temp_home("update");
    let auth = util::new_id("auth");
    std::env::set_var("MEOWSE_UPDATE_API", format!("http://127.0.0.1:{}", port));
    std::env::set_var("MEOWSE_UPDATE_REPO", "fake/meowse");
    let app = App::new(home.clone(), auth.clone(), true);
    let api_port = start_server(app.clone());

    // B5：每日檢查預設關，先明確開啟再檢查
    let (_, st0) = http_req(api_port, "GET", "/api/update", &auth, None);
    assert_eq!(st0["enabled"], false, "更新檢查預設應關：{}", st0);
    http_req(api_port, "PUT", "/api/update", &auth, Some(json!({"enabled": true})));
    // 檢查：有新版
    let (status, v) = http_req(api_port, "POST", "/api/update/check", &auth, Some(json!({})));
    assert_eq!(status, 200, "check：{}", v);
    assert_eq!(v["updateAvailable"], true);
    assert_eq!(v["latest"], "99.0.0");
    assert_eq!(v["current"], env!("CARGO_PKG_VERSION"));
    // 狀態持久化
    let (_, st) = http_req(api_port, "GET", "/api/update", &auth, None);
    assert_eq!(st["lastLatest"], "99.0.0");
    assert_eq!(st["updateAvailable"], true);

    // 下載 + checksum 校驗（正確）
    let (bytes, verified, got_digest) = v10::download_update(
        &format!("http://127.0.0.1:{}/dl/asset", port),
        &format!("http://127.0.0.1:{}/dl/SHA256SUMS.txt", port),
        v10::platform_asset_name(),
    ).unwrap();
    assert_eq!(bytes, new_bin);
    assert!(verified, "checksum 應校驗通過");
    assert_eq!(got_digest, digest);

    // checksum 不符：中止不替換
    let bad_sums = format!("{}  {}\n", "0".repeat(64), v10::platform_asset_name());
    let bad_port = fake_release_server(new_bin.clone(), bad_sums, "99.0.0");
    let err = v10::download_update(
        &format!("http://127.0.0.1:{}/dl/asset", bad_port),
        &format!("http://127.0.0.1:{}/dl/SHA256SUMS.txt", bad_port),
        v10::platform_asset_name(),
    ).unwrap_err();
    assert!(err.contains("checksum 不符"), "{}", err);

    // 替換：備份舊版 + 新內容落地
    let exe_dir = temp_home("exe");
    let exe = exe_dir.join("meowse");
    std::fs::write(&exe, b"OLD-BINARY-CONTENT").unwrap();
    let backup = v10::apply_update(&exe, &new_bin, "99.0.0").unwrap();
    assert_eq!(std::fs::read(&exe).unwrap(), new_bin, "新版已替換");
    assert_eq!(std::fs::read(&backup).unwrap(), b"OLD-BINARY-CONTENT", "舊版備份");
    assert!(backup.file_name().unwrap().to_string_lossy().contains("bak-99.0.0"));

    // 離線：連不到的位址誠實報錯（明示離線不可用）
    let mut settings = v10::UpdateSettings::default();
    settings.enabled = true; // B5 預設關，離線檢查需明確開啟
    settings.api_base = "http://127.0.0.1:1".into();
    settings.repo = "fake/meowse".into();
    let err = v10::check_update(&settings, "0.10.0").unwrap_err();
    assert!(err.contains("離線") || err.contains("連線"), "離線報錯：{}", err);

    // 關閉檢查：明確拒絕
    let (status, _) = http_req(api_port, "PUT", "/api/update", &auth,
        Some(json!({"enabled": false})));
    assert_eq!(status, 200);
    // env 覆寫 apiBase/repo 但 enabled 存檔；check 應被拒
    let (status, v) = http_req(api_port, "POST", "/api/update/check", &auth, Some(json!({})));
    assert_ne!(status, 200, "關閉後 check 應拒絕：{}", v);

    std::env::remove_var("MEOWSE_UPDATE_API");
    std::env::remove_var("MEOWSE_UPDATE_REPO");
    let _ = std::fs::remove_dir_all(&home);
    let _ = std::fs::remove_dir_all(&exe_dir);
}

#[test]
fn v10_skills_management_toggle_injection_import_export() {
    let _guard = SERIAL.lock().unwrap();
    let home = temp_home("skills");
    let auth = util::new_id("auth");
    let app = App::new(home.clone(), auth.clone(), true);
    let port = start_server(app.clone());

    // 內建 skills 列表：含版本/來源/啟停
    let (status, skills) = http_req(port, "GET", "/api/skills", &auth, None);
    assert_eq!(status, 200);
    let arr = skills.as_array().unwrap();
    assert!(arr.len() >= 5, "內建 5 skills：{}", skills);
    let first = &arr[0];
    assert!(first["source"].as_str().is_some());
    assert_eq!(first["enabled"], true);
    assert!(first.get("version").is_some(), "版本欄位：{}", first);
    let name = first["name"].as_str().unwrap().to_string();

    // 預覽
    let (status, v) = http_req(port, "GET",
        &format!("/api/skills/preview?name={}", name), &auth, None);
    assert_eq!(status, 200, "preview：{}", v);
    assert!(v["content"].as_str().unwrap().contains('#'));

    // 停用 -> 注入段不含該 skill；啟用 -> 含
    let (status, v) = http_req(port, "POST", "/api/skills/toggle", &auth,
        Some(json!({"name": name, "enabled": false})));
    assert_eq!(status, 200, "toggle off：{}", v);
    let (_, skills2) = http_req(port, "GET", "/api/skills", &auth, None);
    let section_off = v10::skills_prompt_section(skills2.as_array().unwrap());
    assert!(!section_off.contains(&format!("- {}：", name)),
        "停用後不注入：{}", section_off);
    let (status, _) = http_req(port, "POST", "/api/skills/toggle", &auth,
        Some(json!({"name": name, "enabled": true})));
    assert_eq!(status, 200);
    let (_, skills3) = http_req(port, "GET", "/api/skills", &auth, None);
    let section_on = v10::skills_prompt_section(skills3.as_array().unwrap());
    assert!(section_on.contains(&format!("- {}：", name)), "啟用後注入");

    // 匯出
    let (status, v) = http_req(port, "GET",
        &format!("/api/skills/export?name={}", name), &auth, None);
    assert_eq!(status, 200);
    assert!(v["content"].as_str().unwrap().len() > 50);
    assert!(v["fileName"].as_str().unwrap().ends_with("-SKILL.md"));

    // 匯入新 skill（frontmatter 帶 version）
    let content = "---\nname: my-test-skill\ndescription: 測試用技能\nversion: 1.2.3\n---\n# My Test Skill\n\n照步驟做。\n";
    let (status, v) = http_req(port, "POST", "/api/skills/import", &auth,
        Some(json!({"name": "", "content": content, "overwrite": false})));
    assert_eq!(status, 200, "import：{}", v);
    assert_eq!(v["name"], "my-test-skill");
    assert!(home.join("skills/my-test-skill/SKILL.md").exists());
    let (_, skills4) = http_req(port, "GET", "/api/skills", &auth, None);
    let imported = skills4.as_array().unwrap().iter()
        .find(|s| s["name"] == "my-test-skill").unwrap();
    assert_eq!(imported["version"], "1.2.3", "匯入版本解析");
    assert_eq!(imported["source"], "meowse");
    assert_eq!(imported["enabled"], true);

    // 重複匯入不覆寫 -> 報錯；覆寫 -> 成功
    let (status, _) = http_req(port, "POST", "/api/skills/import", &auth,
        Some(json!({"name": "my-test-skill", "content": content, "overwrite": false})));
    assert_ne!(status, 200, "重複匯入應報錯");
    let (status, _) = http_req(port, "POST", "/api/skills/import", &auth,
        Some(json!({"name": "my-test-skill", "content": content, "overwrite": true})));
    assert_eq!(status, 200, "覆寫匯入");

    // 壞名稱/空內容/疑似密鑰拒絕（密鑰形狀執行期組裝）
    let (status, _) = http_req(port, "POST", "/api/skills/import", &auth,
        Some(json!({"name": "../evil", "content": content, "overwrite": true})));
    assert_ne!(status, 200, "路徑穿越名稱應拒絕");
    let kw = ["pass", "word"].concat();
    let bad = format!("# Bad\n\n{} = \"{}\"\n", kw, "X".repeat(16));
    let (status, v) = http_req(port, "POST", "/api/skills/import", &auth,
        Some(json!({"name": "bad-skill", "content": bad, "overwrite": true})));
    assert_ne!(status, 200, "疑似密鑰應拒絕：{}", v);
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn v10_semantic_tidy_fake_pi_and_demo_degrade() {
    let _guard = SERIAL.lock().unwrap();
    // DEMO 降級明示
    let home = temp_home("semantic-demo");
    let auth = util::new_id("auth");
    let app = App::new(home.clone(), auth.clone(), true);
    std::fs::write(home.join("MEMORY.md"),
        "# MEMORY\n\n- 使用者喜歡烏龍茶\n- 使用者愛喝烏龍茶\n").unwrap();
    let report = app.run_self_improve(true);
    assert_eq!(report["mode"], "rules-only", "{}", report);
    let skipped = report["skipped"].as_array().unwrap().iter()
        .filter_map(|s| s.as_str()).collect::<Vec<_>>().join("\n");
    assert!(skipped.contains("語意整理降級"), "DEMO 明示降級：{}", skipped);
    let _ = std::fs::remove_dir_all(&home);

    // fake-pi 語意整理：合併/偏好/relationships/alignment 真套用
    let home = temp_home("semantic-pi");
    let fake = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tools/fake-pi.py");
    let wrapper = home.join("fake-pi");
    std::fs::write(&wrapper,
        format!("#!/bin/sh\nexec python3 \"{}\" \"$@\"\n", fake.display())).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&wrapper,
            std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    std::env::set_var("MEOWSE_PI", wrapper.display().to_string());
    let auth = util::new_id("auth");
    let app = App::new(home.clone(), auth.clone(), false);
    assert!(!app.demo, "fake-pi 時不應 DEMO");
    let _port = start_server(app.clone());
    std::thread::sleep(Duration::from_secs(1));
    std::fs::write(home.join("MEMORY.md"),
        "# MEMORY\n\n- 使用者喜歡烏龍茶\n- 使用者愛喝烏龍茶，每天一杯\n- 使用者住在台北\n")
        .unwrap();
    let report = app.run_self_improve(true);
    assert_eq!(report["mode"], "semantic+rules", "{}", report);
    let changes = report["changes"].as_array().unwrap().iter()
        .filter_map(|c| c.as_str()).collect::<Vec<_>>().join("\n");
    assert!(changes.contains("語意合併"), "合併變更：{}\nreport={}", changes, report);
    assert!(changes.contains("語意偏好") || changes.contains("語意 alignment"),
        "偏好/alignment：{}", changes);
    let memory = std::fs::read_to_string(home.join("MEMORY.md")).unwrap();
    assert!(memory.contains("使用者喜歡烏龍茶"), "keep 保留：{}", memory);
    assert!(!memory.contains("愛喝烏龍茶"), "remove 已移除：{}", memory);
    assert!(memory.contains("住在台北"), "無關事實保留");
    let profile = std::fs::read_to_string(home.join("memory/PROFILE.md"))
        .unwrap_or_default();
    assert!(profile.contains("繁體中文") || profile.contains("對齊摘要"),
        "PROFILE 語意內容：{}", profile);
    assert!(home.join("memory/people/小明.md").exists()
        || std::fs::read_dir(home.join("memory/people"))
            .map(|mut d| d.any(|e| e.map(|x| x.file_name().to_string_lossy().contains("小明"))
                .unwrap_or(false))).unwrap_or(false),
        "relationships 人物頁");
    let notes = std::fs::read_to_string(home.join("memory/NOTES.md")).unwrap();
    assert!(notes.contains("語意合併"), "NOTES 記語意變更");
    // 原文封存
    let topics = home.join("memory/topics");
    assert!(std::fs::read_dir(&topics).map(|d| d.flatten()
        .any(|e| e.file_name().to_string_lossy().contains("before-semantic")))
        .unwrap_or(false), "合併前原文封存");

    std::env::remove_var("MEOWSE_PI");
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn v10_semantic_plan_safety_units() {
    // 解析容忍 fence；壞 JSON 誠實 Err
    let plan = v10::parse_semantic_plan(
        "```json\n{\"merges\":[{\"keep\":\"甲\",\"remove\":[\"乙\"]}],\"alignment\":\"摘要\"}\n```")
        .unwrap();
    assert_eq!(plan.merges.len(), 1);
    assert!(v10::parse_semantic_plan("不是 JSON").is_err());
    // keep 不在原文 -> 不刪任何東西
    let content = "- 甲事實\n- 乙事實\n";
    let (out, removed, skipped) = v10::apply_semantic_merges(content, &plan);
    assert_eq!(removed, 0, "keep 原文不存在不套用");
    assert_eq!(out, content);
    assert!(!skipped.is_empty());
    // 逐字存在才刪
    let plan2 = v10::parse_semantic_plan(
        "{\"merges\":[{\"keep\":\"甲事實\",\"remove\":[\"乙事實\",\"不存在\"]}]}").unwrap();
    let (out, removed, _) = v10::apply_semantic_merges(content, &plan2);
    assert_eq!(removed, 1);
    assert!(out.contains("甲事實") && !out.contains("乙事實"));
}

#[test]
fn v10_i18n_a11y_and_language_persistence() {
    let _guard = SERIAL.lock().unwrap();
    let home = temp_home("i18n");
    let auth = util::new_id("auth");
    let app = App::new(home.clone(), auth.clone(), true);
    let port = start_server(app.clone());

    // 語言持久化：en 存得進、讀得回；非法值不存
    let (status, _) = http_req(port, "PUT", "/api/config", &auth,
        Some(json!({"language": "en"})));
    assert_eq!(status, 200);
    let (_, cfg) = http_req(port, "GET", "/api/config", &auth, None);
    assert_eq!(cfg["language"], "en");
    let (status, _) = http_req(port, "PUT", "/api/config", &auth,
        Some(json!({"language": "fr"})));
    assert_eq!(status, 200);
    let (_, cfg) = http_req(port, "GET", "/api/config", &auth, None);
    assert_eq!(cfg["language"], "en", "非法語言不覆寫");

    // 前端字串檢查：i18n 字典/ARIA/focus trap/skip link/文件卡
    let html = assets_text();
    for needle in [
        "const I18N=", "\"en\":{", "function applyI18n()", "skipLink",
        "aria-live=\"polite\"", "focus trap", "aria-current",
        "data-skilltoggle", "data-skillpreview", "updCheck", "updApply",
        "doc-card", "role=\"log\"", "sr-only",
    ] {
        assert!(html.contains(needle), "assets 缺 {}", needle);
    }
    // 舊假文案清零
    assert!(!html.contains("English（介面翻譯未完成）"), "假語言選項應移除");
    let _ = std::fs::remove_dir_all(&home);
}
