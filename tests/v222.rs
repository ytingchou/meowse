/// v0.23.1 app.rs 拆成 src/app.rs + src/app/*.rs 子模組，合併讀取。
fn app_src() -> String {
    let root = env!("CARGO_MANIFEST_DIR");
    let mut out = std::fs::read_to_string(format!("{root}/src/app.rs")).unwrap();
    // Phase3：子模組再拆子目錄，遞迴收集 .rs（守衛意圖不變）
    fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        if let Ok(rd) = std::fs::read_dir(dir) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() { walk(&p, out); }
                else if p.extension().is_some_and(|x| x == "rs") { out.push(p); }
            }
        }
    }
    let mut names: Vec<std::path::PathBuf> = Vec::new();
    walk(&std::path::Path::new(&format!("{root}/src/app")), &mut names);
    names.sort();
    assert!(!names.is_empty(), "src/app/ 應有子模組 .rs");
    for f in names {
        out.push_str(&std::fs::read_to_string(&f).unwrap());
    }
    out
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
fn v222_nudge_and_background_monitor_hooks() {
    let html = assets_text();
    for needle in [
        "runBar", "nudgeBtn", "催進度", "nudgeProgress", "請助理回報進度",
        "不要中斷正在做的工作", "背景子任務", "data-retrysub", "跑很久了，可能卡住",
        "Enter 插話", "Alt+Enter 排隊",
    ] {
        assert!(html.contains(needle), "assets 缺 {}", needle);
    }
    let app = app_src();
    assert!(app.contains("子任務回報"), "子任務回報文案未白話化");
    assert!(!app.contains("子代理回報（{}）"), "英文狀態仍直出");
}
