//! v0.19.2 體感改善批次回歸測試（靜態 UI 斷言）。
//! 硬規則：不含任何 credentials 字面量。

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

fn html() -> String {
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
fn composer_two_row_send_stop_separate() {
    let h = html();
    // 兩列佈局：輸入框獨佔第一列，工具列第二列
    assert!(h.contains("#composer #input{order:-1;flex:1 1 100%"), "composer 未兩列");
    assert!(h.contains(r##"id="stopBtn""##), "缺獨立停止鈕");
    assert!(h.contains("#composer.running #stopBtn{display:flex}"), "停止鈕未依執行狀態顯示");
    // 送出鈕永遠是送出，不再同鈕切換停止
    assert!(!h.contains("icon(r&&!hasText?\"stop\":\"send\")"), "送出/停止仍同鈕");
    assert!(h.contains(r##"$("#sendBtn").disabled=!hasText"##), "空輸入未停用送出");
    // 模式選單繁中
    for label in [">自動</option>", ">深入</option>", ">快速</option>"] {
        assert!(h.contains(label), "模式標籤未繁中：{label}");
    }
}

#[test]
fn optimistic_send_rolls_back_and_restores_input() {
    let h = html();
    assert!(h.contains("function restoreFailedSend("), "缺失敗還原函式");
    assert!(
        h.contains("state.chat.messages=state.chat.messages.filter(m=>m.id!==tmpId)"),
        "失敗未移除樂觀泡泡"
    );
    assert!(h.contains("訊息已還原到輸入框，沒有送出"), "錯誤卡未說明已還原");
    assert!(
        h.contains("if(input.value.trim()||state.attachments.length)guard(sendFromInput())"),
        "重試未走還原後的輸入/附件"
    );
}

#[test]
fn library_toolbar_keyboard_and_error_states() {
    let h = html();
    // v0.20.1 手機工具列兩列（搜尋獨佔第一列），不再橫向捲動藏功能
    assert!(h.contains(".lib-toolbar{flex-wrap:wrap"), "手機工具列未改兩列");
    // 卡片鍵盤可達
    assert!(h.contains(r##"tabindex="0" role="button" aria-label="開啟"##), "卡片不可 Tab 聚焦");
    assert!(h.contains("card.onkeydown="), "卡片缺 Enter/空白開啟");
    assert!(h.contains(".lib-card:focus-visible"), "卡片缺焦點框");
    // 載入/錯誤狀態
    assert!(h.contains("bindRetry(main,loadLibrary)"), "Library 載入失敗無重試");
    assert!(h.contains("bindRetry($(\"#libMain\"),renderLibrary)"), "回收桶載入失敗無重試");
    // 詳情操作列不溢出
    assert!(h.contains(".lib-detail-actions{flex-wrap:nowrap;overflow-x:auto"), "詳情操作列手機溢出");
}

#[test]
fn palette_grouped_and_errors_surfaced() {
    let h = html();
    assert!(h.contains("pal-group"), "指令面板未分組");
    for group in ["group:\"導覽\"", "group:\"對話\"", "group:\"目標\"", "group:\"Library 檔案\"", "group:\"動作\""] {
        assert!(h.contains(group), "缺分組：{group}");
    }
    assert!(h.contains("Promise.allSettled"), "搜尋未逐路結算");
    assert!(h.contains("載入失敗，點此重試"), "搜尋錯誤被吞");
    assert!(!h.contains("}catch(e){}\n    items.push({icon:\"send\""), "舊吞錯路徑仍在");
}

#[test]
fn inbox_direct_entry_and_badge_semantics() {
    let h = html();
    // Chat 徽章 = 對話未讀；收件匣徽章獨立
    assert!(h.contains("function chatUnreadCount()"), "缺對話未讀計算");
    assert!(h.contains("aria-label=\"對話未讀"), "Chat 徽章語意未標明");
    assert!(h.contains(r##"id="railInbox""##), "缺收件匣入口");
    assert!(h.contains("function openInbox()"), "缺收件匣直達");
    assert!(h.contains(r##"id="inboxSection""##), "收件匣區塊無錨點");
    assert!(h.contains("還有 ${act.inbox.length-10} 則未顯示"), "收件匣截斷無提示");
    // 名稱統一收件匣（排程送達選項）
    assert!(h.contains(r##"<option value="inbox">收件匣</option>"##));
}

#[test]
fn settings_panes_traditional_chinese_no_emoji_titles() {
    let h = html();
    for gone in [
        "<h3>Browser</h3>",
        "<h3>Connectors</h3>",
        ">Available</button>",
        ">Connected</button>",
        ">Connect</button>",
        ">Disconnect</button>",
        "<h4>Import memory",
        "<h4>Forget ",
        "<h4>Export your information",
        "<h4>Reset</h4>",
        "🙋 核准等待",
        "🕐 排程",
        "👀 背景巡邏",
        "📰 Feed",
        "💡 Ideas",
        "⚠ 跳過 TLS",
    ] {
        assert!(!h.contains(gone), "設定仍殘留：{gone}");
    }
    for kept in ["<h3>瀏覽器</h3>", "<h3>連接器</h3>", "先問我", "斷開連接", "<h4>清除資料</h4>"] {
        assert!(h.contains(kept), "缺繁中標籤：{kept}");
    }
}

#[test]
fn home_overview_collapsed() {
    // v0.22 首頁改晨報式「今天要做什麼」（取代摺疊概覽卡）
    let h = html();
    assert!(h.contains("今天要做什麼"), "首頁缺今天簡報");
    assert!(h.contains("today-grid"), "首頁缺簡報卡片區");
    assert!(h.contains("繼續上次對話"), "首頁缺繼續上次對話");
}

#[test]
fn proactive_and_memory_hints() {
    let h = html();
    // 排程錯過提示（白話＋本地限制誠實標示）
    assert!(h.contains("曾在 Meowse 未執行期間錯過"), "缺錯過排程提示");
    assert!(h.contains("電腦關機期間排程不會執行"), "未誠實標示本地限制");
    // 記憶搜尋：命中數/耗時/無命中建議/錯誤重試
    assert!(h.contains("依相關程度排序"), "記憶搜尋缺命中提示");
    assert!(h.contains("查不到就是記憶裡沒有，不會捏造"), "無命中缺誠實提示");
    assert!(h.contains("bindRetry(box,runMemSearch)"), "記憶搜尋失敗無重試");
    // 後端錯過通知含排程名稱
    let app = app_src();
    assert!(app.contains("不連續補跑"), "後端錯過通知未說明補跑規則");
}
