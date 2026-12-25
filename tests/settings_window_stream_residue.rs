//! 回歸：1) 左下設定／設定＞一般每點一次開一個新 Chrome 空視窗
//! （Windows chrome.exe --version 會開新視窗，/api/doctor 每次重探）；
//! 2) 對話完成後狀態列閒置、對話內「···處理中」殘留
//! （pending rAF 在 clearStreamBubble 後把泡泡畫回來）。

use meowse::browser::BrowserManager;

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
fn doctor_reuses_cached_detection_and_never_probes_repeatedly() {
    if std::env::var("MEOWSE_BROWSER").map(|v| !v.trim().is_empty()).unwrap_or(false) {
        eprintln!("skip: MEOWSE_BROWSER 已設定，偵測路徑由環境決定");
        return;
    }
    let home = std::env::temp_dir().join(format!(
        "meowse-doctor-probe-{}-{}",
        std::process::id(),
        meowse::util::new_id("t")
    ));
    std::fs::create_dir_all(&home).unwrap();
    let count = home.join("spawns.log");
    let fake = home.join("fake-chrome");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::write(
            &fake,
            format!(
                "#!/bin/sh\necho probe >> {}\necho FakeChrome 1.0\n",
                count.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    #[cfg(not(unix))]
    std::fs::write(&fake, "not a real browser").unwrap();
    std::fs::write(
        home.join("browser.json"),
        serde_json::json!({"browserPath": fake.display().to_string()}).to_string(),
    )
    .unwrap();

    let mgr = BrowserManager::new(home.clone());
    // 設定＞一般每次渲染都打 /api/doctor；連打三次只准探測一次
    // （Windows 連一次都不准執行瀏覽器，--version 會開新視窗）。
    for _ in 0..3 {
        let d = mgr.doctor_json();
        assert_eq!(d["browserFound"], true, "doctor 應找到設定的瀏覽器: {}", d);
    }
    let _ = mgr.status_json();
    let spawns = std::fs::read_to_string(&count)
        .map(|s| s.lines().count())
        .unwrap_or(0);
    #[cfg(windows)]
    assert_eq!(spawns, 0, "Windows 不可執行瀏覽器探版本（會開新視窗）");
    #[cfg(not(windows))]
    assert_eq!(spawns, 1, "doctor/status 應共用快取偵測，只探測一次");
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn windows_version_probe_and_stream_raf_guards_present() {
    // Phase3：browser.rs 拆子模組，合併讀取 facade + src/browser/*.rs
    let mut browser = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/src/browser.rs"
    ))
    .unwrap();
    {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/src/browser");
        let mut names: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "rs"))
            .collect();
        names.sort();
        for f in names {
            browser.push_str(&std::fs::read_to_string(&f).unwrap());
        }
    }
    // exe_version 在 Windows 直接留空，不 spawn chrome.exe --version
    let exe_version = browser
        .split("fn exe_version")
        .nth(1)
        .unwrap()
        .split("fn candidate_paths")
        .next()
        .unwrap();
    assert!(
        exe_version.contains("#[cfg(windows)]"),
        "exe_version 缺 Windows 不執行守衛"
    );
    // doctor_json 走快取偵測，不每次 detect_browser 重探
    let doctor = browser
        .split("pub fn doctor_json")
        .nth(1)
        .unwrap()
        .split("pub fn start")
        .next()
        .unwrap();
    assert!(doctor.contains("self.detected()"), "doctor_json 未用快取偵測");
    assert!(
        !doctor.contains("detect_browser("),
        "doctor_json 仍每次重新偵測瀏覽器"
    );

    let html = assets_text();
    // clearStreamBubble 取消 pending rAF；paintStreamNow 在非 running 時不畫
    let clear = html
        .split("function clearStreamBubble()")
        .nth(1)
        .unwrap()
        .split("let runTimer")
        .next()
        .unwrap();
    assert!(
        clear.contains("cancelAnimationFrame(streamRaf)"),
        "clearStreamBubble 未取消 pending rAF，處理中泡泡會復活"
    );
    let paint = html
        .split("function paintStreamNow()")
        .nth(1)
        .unwrap()
        .split("function clearStreamBubble")
        .next()
        .unwrap();
    assert!(
        paint.contains("if(!state.running)return"),
        "paintStreamNow 缺非 running 守衛"
    );
}
