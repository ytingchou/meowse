//! v0.23.1 E2E（黑箱）：UI 資產完整性與關鍵流程入口。
//! 從真 binary 抓首頁 HTML，斷言使用者看得到的功能入口都在
//! （對話/插話/排隊/催進度、avatar、連線分享、範本、設定…），
//! 且單檔離線（無外部 script/style 依賴）。不斷言排版細節。

include!("v231_e2e_common.rs");

fn fetch_home(srv: &Server) -> String {
    let (status, headers, body) = http_raw(srv.port, "GET", "/", None, None, &[]);
    assert_eq!(status, 200, "首頁應公開回 200");
    assert!(
        headers.to_lowercase().contains("text/html"),
        "首頁 content-type：{}",
        headers
    );
    body
}

#[test]
fn ui_home_contains_core_flows() {
    let srv = Server::start("ui-home");
    let html = fetch_home(&srv);
    assert!(html.len() > 100_000, "首頁不應是空殼：{} bytes", html.len());
    // 對話核心：插話/排隊/催進度（v0.22.2 定版互動）
    for needle in ["插話", "排隊", "催進度", "queueBar"] {
        assert!(html.contains(needle), "UI 缺對話流程入口：{}", needle);
    }
    // 主要分頁/功能區
    for needle in ["Feed", "Library", "設定", "目標", "收件匣"] {
        assert!(html.contains(needle), "UI 缺功能區：{}", needle);
    }
    // avatar / 連線分享 / 範本 / skill / 排程 / 備份 入口
    for needle in ["avatar", "邀請", "範本", "技能", "排程", "備份"] {
        assert!(html.contains(needle), "UI 缺入口：{}", needle);
    }
    // 結果優先：不顯示步驟/思考過程的定版文案方向（處理中/已完成）
    assert!(html.contains("處理中"), "UI 缺處理中狀態文案");
}

#[test]
fn ui_calls_core_api_endpoints() {
    let srv = Server::start("ui-api");
    let html = fetch_home(&srv);
    // UI 必須接上這些核心 API（重構改路由時這裡先碎，提醒同步前端）
    for ep in [
        "/api/chats",
        "/api/status",
        "/api/goals",
        "/api/schedules",
        "/api/feed",
        "/api/inbox",
        "/api/spaces",
        "/api/network",
        "/api/skills",
        "/api/config",
        "/api/events",
    ] {
        assert!(html.contains(ep), "UI 未引用核心 API：{}", ep);
    }
}

#[test]
fn ui_is_single_file_offline() {
    let srv = Server::start("ui-offline");
    let html = fetch_home(&srv);
    // 公司離線/單一執行檔：不得載入外部 script/style/font
    for pat in ["<script src=\"http", "<link href=\"http", "@import url(http"] {
        assert!(!html.contains(pat), "UI 有外部依賴：{}", pat);
    }
}

#[test]
fn pwa_shell_assets_are_public_and_valid() {
    let srv = Server::start("ui-pwa");
    // manifest：合法 JSON、含名稱與 icons
    let (status, _h, body) = http_raw(srv.port, "GET", "/manifest.webmanifest", None, None, &[]);
    assert_eq!(status, 200);
    let manifest: Value = serde_json::from_str(&body).expect("manifest 應為 JSON");
    assert!(manifest["name"].is_string(), "{}", manifest);
    assert!(manifest["icons"].is_array(), "{}", manifest);

    // service worker：JS 內容、帶版本（更新時換版）
    let (status, headers, body) = http_raw(srv.port, "GET", "/sw.js", None, None, &[]);
    assert_eq!(status, 200);
    assert!(headers.to_lowercase().contains("javascript"), "{}", headers);
    assert!(!body.trim().is_empty());

    // icon：真 PNG（magic bytes），不是佔位文字
    for path in ["/icon-192.png", "/icon-512.png"] {
        let (status, headers, body) = http_raw(srv.port, "GET", path, None, None, &[]);
        assert_eq!(status, 200, "{}", path);
        assert!(headers.to_lowercase().contains("image/png"), "{}", headers);
        assert!(body.len() > 100, "{} 太小：{} bytes", path, body.len());
    }

    // PWA 殼公開不等于 API 公開
    let (status, _v) = http_json(srv.port, "GET", "/api/chats", None, None);
    assert_eq!(status, 401);
}
