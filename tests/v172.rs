//! v0.17.2 測試：左側欄漢堡選單點了沒反應。
//! 根因：showMenu 建立選單後，開啟它的那次 click 繼續冒泡到
//! document，document 的「點外面關選單」handler 立刻把剛開的
//! 選單關掉。railMenu（漢堡）與 attachBtn（附件）都中招；
//! 有 stopPropagation 的呼叫點（對話 ⋯、Library ⋯）則正常。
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
fn menu_open_click_does_not_close_itself() {
    let h = index_html();
    // showMenu 標記「剛開啟」，document handler 擋下同一次事件派發
    assert!(h.contains("menuJustOpened"), "缺剛開啟標記");
    assert!(
        h.contains("if(menuJustOpened)return;"),
        "document click handler 應擋下開啟選單的那次 click"
    );
    assert!(
        h.contains("requestAnimationFrame(()=>{menuJustOpened=false})"),
        "標記應在下一幀解除，之後點外面照常關閉"
    );
}

#[test]
fn hamburger_and_attach_toggle_menu() {
    let h = index_html();
    // 漢堡選單：stopPropagation＋再點一次關閉（toggle）
    let rail = h.split("railMenu\").onclick").nth(1).unwrap();
    assert!(rail[..200].contains("stopPropagation"));
    assert!(rail[..200].contains("if(openMenuEl){closeMenu();return}"));
    // 附件鈕同病同修
    let attach = h.split("attachBtn\").onclick").nth(1).unwrap();
    assert!(attach[..200].contains("stopPropagation"));
    assert!(attach[..200].contains("if(openMenuEl){closeMenu();return}"));
}

#[test]
fn drawer_toggles_with_aria_and_esc() {
    let h = index_html();
    assert!(h.contains("function setDrawer(open)"));
    assert!(h.contains("aria-expanded"));
    assert!(
        h.contains("setDrawer(!$(\"#chatPanel\").classList.contains(\"open\"))"),
        "drawer 漢堡應可開可關"
    );
    assert!(
        h.contains("else if($(\"#chatPanel\").classList.contains(\"open\"))setDrawer(false);"),
        "Esc 應關閉 drawer"
    );
}
