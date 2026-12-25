//! v0.17.1 測試：Library 選取 item 後的詳情/預覽版面重新設計。
//! 背景：舊詳情貼在列表下方（手機幾乎在畫面外）、標題只有完整路徑、
//! 操作全藏在卡片 ⋯ 選單、影片/DOCX/ZIP 被當文字硬讀成亂碼還給編輯鈕、
//! PDF/Space iframe 固定高度、無返回/上一個下一個/Esc、無資訊欄與
//! 版本歷史入口、資料庫列表與詳情混在同一頁。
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
fn detail_is_full_page_with_head_actions_and_info() {
    let h = index_html();
    // 整頁切換：renderLibrary 先判詳情，不再貼 #libPreview 在列表下方
    assert!(h.contains("if(state.libDetail){ await renderLibDetail(); return; }"));
    assert!(!h.contains("id=\"libPreview\""), "舊列表下方預覽容器應移除");
    // 標題列：返回（分類名）/名稱/類型徽章/位置/上一個下一個/關閉
    assert!(h.contains("lib-detail-head"));
    assert!(h.contains("id=\"libDetailBack\""));
    assert!(h.contains("lib-detail-badge"));
    assert!(h.contains("lib-detail-pos"));
    assert!(h.contains("id=\"libDetailPrev\""));
    assert!(h.contains("id=\"libDetailNext\""));
    assert!(h.contains("data-libclose"), "詳情應可關閉");
    // 主要操作一排可見
    for id in [
        "libActOpen",
        "libActDiscuss",
        "libActPin",
        "libActRename",
        "libActDownload",
        "libActDelete",
    ] {
        assert!(h.contains(id), "缺操作 {id}");
    }
    assert!(h.contains("在對話中討論"));
    assert!(h.contains("重新命名"));
    // 刪除需確認、進回收桶
    assert!(h.contains("confirmDialog(\"刪除檔案？\""));
    assert!(h.contains("已移入回收桶"));
    // 資訊欄：大小/修改時間/路徑複製/版本歷史可還原
    assert!(h.contains("lib-info-card"));
    assert!(h.contains("data-libcopy"), "路徑應可複製");
    assert!(h.contains("id=\"libVersions\""));
    assert!(h.contains("data-libvrestore"));
    assert!(h.contains("confirmDialog(\"還原這個版本？\""));
}

#[test]
fn detail_preview_dispatch_by_type_never_binary_as_text() {
    let h = index_html();
    // 影片/音檔用原生播放器，不再 fetch 文字
    assert!(h.contains("<video id=\"libPreviewVideo\""));
    assert!(h.contains("controls preload=\"metadata\""));
    assert!(h.contains("<audio src="));
    // 圖片有高度上限與尺寸資訊、可切實際大小
    assert!(h.contains("max-height:min(72dvh,900px)"));
    assert!(h.contains("libImgZoom"));
    // Space iframe 自適應高度、bridge id/路徑保留、開發者說明不外露
    assert!(h.contains("id=\"spaceFrame\""));
    assert!(h.contains("data-space-path="));
    assert!(h.contains("lib-preview-frame"));
    assert!(
        !h.contains("parent.postMessage({meowse:\"space-state\""),
        "postMessage 開發者說明不應顯示給使用者"
    );
    // PDF 直接串流檔案（不再 base64 dataUrl，標題不顯示亂碼）
    assert!(h.contains("isPdf"));
    assert!(!h.contains("r.dataUrl"), "PDF 不應再用 dataUrl 預覽");
    // 二進位格式誠實顯示無法內嵌預覽＋下載/討論，不給編輯
    assert!(h.contains("檔案無法內嵌預覽"));
    assert!(h.contains("LIB_TEXT_KINDS"), "文字預覽應白名單分流");
    // 預覽失敗誠實顯示原因＋下載＋重試
    assert!(h.contains("lib-preview-fail"));
    assert!(h.contains("libPreviewRetry"));
    assert!(h.contains("圖片載入失敗"));
    assert!(h.contains("影片無法播放"));
}

#[test]
fn detail_space_and_database_specific_panels() {
    let h = index_html();
    // Space 專屬：records/tables 筆數、actions 概覽、bridge 狀態
    assert!(h.contains("loadSpaceInfo"));
    assert!(h.contains("/api/spaces/data?path="));
    assert!(h.contains("lib-action-chip"));
    assert!(h.contains("Space 資料"));
    // 資料庫：列表卡片 → 詳情頁（schema/唯讀查詢/Execute/匯出保留）
    assert!(h.contains("data-dbcard-open"));
    assert!(h.contains("renderDbDetailPage"));
    assert!(h.contains("id=\"dbQueryBtn\""));
    assert!(h.contains("id=\"dbExecBtn\""));
    assert!(h.contains("id=\"dbExportBtn\""));
    assert!(h.contains("data-dbbrowse"));
    assert!(h.contains("data-dbcsv"));
    // 對話卡開啟資料庫直達詳情
    assert!(h.contains("libDbPending"));
}

#[test]
fn detail_keyboard_and_mobile_stacking() {
    let h = index_html();
    // Esc 返回列表、左右鍵切換（輸入中不攔截、邊界停用）
    assert!(h.contains("closeLibDetail()"));
    assert!(h.contains("libDetailStep(e.key===\"ArrowLeft\"?-1:1)"));
    assert!(h.contains("${idx<=0?\"disabled\":\"\"}"), "上一個邊界應停用");
    assert!(h.contains("${idx>=total-1?\"disabled\":\"\"}"), "下一個邊界應停用");
    // 手機上下堆疊、操作列橫向捲動不擠壓
    assert!(h.contains(".lib-detail-body{grid-template-columns:minmax(0,1fr)}"));
    assert!(h.contains(".lib-detail-actions{flex-wrap:nowrap;overflow-x:auto"));
    // 系統檔案唯讀：不顯示刪除/改名/編輯
    assert!(h.contains("const canDelete=!f.system"));
    assert!(h.contains("系統檔案（唯讀）"));
}

#[test]
fn range_parsing_for_video_streaming() {
    use meowse::http::parse_range;
    assert_eq!(parse_range("bytes=0-99", 1000), Some((0, 99)));
    assert_eq!(parse_range("bytes=100-", 1000), Some((100, 999)));
    assert_eq!(parse_range("bytes=-50", 1000), Some((950, 999)));
    assert_eq!(parse_range("bytes=0-9999", 1000), Some((0, 999)));
    assert_eq!(parse_range("bytes=1000-", 1000), None);
    assert_eq!(parse_range("bytes=50-40", 1000), None);
    assert_eq!(parse_range("bytes=0-10,20-30", 1000), None);
    assert_eq!(parse_range("items=0-10", 1000), None);
    assert_eq!(parse_range("bytes=0-", 0), None);
    assert_eq!(parse_range("bytes=-0", 1000), None);
}
