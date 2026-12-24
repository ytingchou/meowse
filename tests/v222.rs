/// v0.23.1 app.rs 拆成 src/app.rs + src/app/*.rs 子模組，合併讀取。
fn app_src() -> String {
    let root = env!("CARGO_MANIFEST_DIR");
    let mut out = std::fs::read_to_string(format!("{root}/src/app.rs")).unwrap();
    let mut names: Vec<_> = std::fs::read_dir(format!("{root}/src/app"))
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "rs"))
        .collect();
    names.sort();
    assert!(!names.is_empty(), "src/app/ 應有子模組 .rs");
    for f in names {
        out.push_str(&std::fs::read_to_string(&f).unwrap());
    }
    out
}

#[test]
fn v222_nudge_and_background_monitor_hooks() {
    let html = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/index.html")).unwrap();
    for needle in [
        "runBar", "nudgeBtn", "催進度", "nudgeProgress", "請助理回報進度",
        "不要中斷正在做的工作", "背景子任務", "data-retrysub", "跑很久了，可能卡住",
        "Enter 插話", "Alt+Enter 排隊",
    ] {
        assert!(html.contains(needle), "index.html 缺 {}", needle);
    }
    let app = app_src();
    assert!(app.contains("子任務回報"), "子任務回報文案未白話化");
    assert!(!app.contains("子代理回報（{}）"), "英文狀態仍直出");
}
