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
    let app = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/src/app.rs")).unwrap();
    assert!(app.contains("子任務回報"), "子任務回報文案未白話化");
    assert!(!app.contains("子代理回報（{}）"), "英文狀態仍直出");
}
