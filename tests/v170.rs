//! v0.17.0 測試：Library 版面重新設計（前端靜態守衛）。
//! 背景（公司實機）：Library 排版奇怪又不方便——標題與分類導覽
//! 重複兩份、中英混雜、卡片顯示完整路徑且無日期、選單掉到卡片
//! 底部、無「全部／已釘選」、手機只剩 chips。
//! 硬規則：不含任何 credentials 字面量。

fn index_html() -> String {
    assets_text()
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
fn library_single_nav_with_all_and_pinned() {
    let h = index_html();
    // 單一導覽來源：libSections 同時供桌面側欄與手機 tabs
    assert!(h.contains("function libSections()"), "缺 libSections");
    assert!(h.contains("[\"all\""), "缺全部分類");
    assert!(h.contains("[\"pinned\""), "缺已釘選分類");
    assert!(h.contains("libSection:\"all\""), "預設應為全部");
    // 舊的重複 chips 列已移除
    assert!(!h.contains("data-libsec2"), "重複 chips 導覽未移除");
    // 分類計數
    assert!(h.contains("function libCounts()"), "缺分類計數");
    assert!(h.contains("class=\"cnt\""), "側欄應顯示計數");
}

#[test]
fn library_cards_show_type_size_date_and_menu_top_right() {
    let h = index_html();
    assert!(h.contains("function fmtBytes("), "大小應格式化 KB/MB");
    assert!(h.contains("type-badge"), "卡片應有類型徽章");
    assert!(h.contains("fmtTime(f.mtime)"), "卡片應顯示修改時間");
    assert!(
        h.contains(".lib-card [data-libmenu]{position:absolute;top:8px;right:8px"),
        "選單應固定卡片右上"
    );
    assert!(h.contains("pin-mark"), "釘選標記應獨立顯示");
}

#[test]
fn library_toolbar_search_sort_view_and_empty_states() {
    let h = index_html();
    assert!(h.contains("lib-toolbar"), "缺工具列");
    assert!(
        h.contains("f.path.toLowerCase().includes(q)"),
        "搜尋應含路徑"
    );
    assert!(h.contains("meowse-lib-grid"), "檢視偏好應記住");
    assert!(h.contains("lib-empty"), "缺空狀態引導");
    assert!(h.contains("libClearSearch"), "搜尋無結果應可清除");
    assert!(h.contains("data-libclose"), "預覽應可關閉");
}

#[test]
fn library_mobile_nav_is_horizontal_tabs() {
    let h = index_html();
    assert!(
        h.contains(".lib-layout{flex-direction:column}"),
        "手機版 Library 應改直向堆疊"
    );
    assert!(
        !h.contains("#libSide{display:none}"),
        "手機版不應把分類導覽藏掉"
    );
}
