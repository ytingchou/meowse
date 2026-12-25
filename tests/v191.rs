//! v0.19.1 介面殘項修復回歸測試（靜態 UI 斷言）。
//! 硬規則：不含任何 credentials 字面量。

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
fn vault_has_entry_in_data_pane_and_wording_matches() {
    let h = html();
    // P0：資料分頁有憑證庫容器且真的呼叫 renderVaultSection
    assert!(h.contains(r##"id="vaultSection""##), "資料分頁缺憑證庫入口容器");
    assert!(
        h.contains(r##"renderVaultSection($("#vaultSection"),seq)"##),
        "setData 未接上 renderVaultSection"
    );
    // 指向文案與實際入口一致，不再指向不存在的 Data 分頁
    assert!(!h.contains("Data 分頁"), "仍有指向 Data 分頁的舊文案");
    assert!(h.contains("設定＞資料＞加密憑證庫"), "文案未指向實際入口");
    // 憑證庫載入失敗有 inline 錯誤＋重試，不是靜默消失
    assert!(h.contains("bindRetry(body,()=>renderVaultSection(body,seq))"));
}

#[test]
fn load_failures_show_inline_error_with_retry() {
    let h = html();
    for needle in [
        "bindRetry(box,loadFeed)",
        "bindRetry(box,loadIdeas)",
        "bindRetry(box,loadGoals)",
        "bindRetry(box,loadBrowser)",
        "bindRetry(body,renderSetPane)",
        "bindRetry(body,renderStatusPanel)",
        "function errorCard(",
        "data-retry",
    ] {
        assert!(h.contains(needle), "缺 inline 錯誤重試：{needle}");
    }
}

#[test]
fn confirm_and_form_dialogs_always_resolve_on_escape() {
    let h = html();
    // v0.23.1 F8 改版：beginModal 統一存 {res,fallback,trigger}，
    // confirm fallback=false、表單/choice fallback=null，語意等價；
    // 巢狀開啟先 settle 前一個（不懸掛），取消不還原 trigger。
    assert!(h.contains("modalPending={res,fallback,trigger:lastTrigger}"), "modalPending 形狀");
    assert!(h.contains("beginModal(res,false)"), "confirm 缺取消 fallback");
    assert!(h.contains("beginModal(res,null)"), "表單缺取消 fallback");
    assert!(h.contains("if(modalPending)settleModal(modalPending.fallback)"), "巢狀對話框未先 settle 前一個");
    assert!(h.contains("value!==false&&value!==null"), "取消仍還原 trigger（F8 退回）");
    assert!(h.contains("function settleModal("), "缺 settleModal");
    assert!(
        h.contains(r##"e.key==="Escape"&&$("#modalOverlay").classList.contains("open")"##),
        "Esc 未結算對話框 Promise"
    );
    assert!(h.contains("function formDialog("), "缺 Muse 風格表單對話框");
    assert!(h.contains("async function promptDialog("), "缺 promptDialog");
    // 原生 prompt() 全數移除（installPrompt.prompt 除外）
    for line in h.lines() {
        let t = line.trim();
        assert!(
            !t.contains("=prompt(") && !t.contains(" prompt("),
            "仍有原生 prompt：{t}"
        );
    }
}

#[test]
fn pane_switch_race_guards_and_busy_guard() {
    let h = html();
    assert!(h.contains("const seq=++state.setSeq"), "設定分頁缺序號");
    assert!(h.contains("const seq=++state.spSeq"), "狀態面板缺序號");
    assert!(
        h.matches("seq!==state.setSeq").count() >= 6,
        "設定子分頁序號守衛不足"
    );
    assert!(
        h.matches("seq!==state.spSeq").count() >= 3,
        "狀態子分頁序號守衛不足"
    );
    // 統一防重複送出
    assert!(h.contains("function busyStart(") && h.contains("function busyEnd("));
    assert!(h.contains(r##"b.dataset.busy==="1""##), "第二次點擊未擋下");
}

#[test]
fn goals_mobile_actions_and_touch_reorder() {
    let h = html();
    assert!(h.contains(r##"data-gact="up""##) && h.contains(r##"data-gact="down""##));
    assert!(h.contains("async function moveGoal("), "缺上移/下移排序");
    assert!(h.contains("goal-secondary") && h.contains("goal-more"));
    assert!(h.contains(".goal-card .card-actions .goal-secondary{display:none}"));
}

#[test]
fn schedule_hints_empty_states_doctor_and_instant_save() {
    let h = html();
    // 排程類型提示切換
    assert!(h.contains("NS_HINTS") && h.contains(r##"$("#nsKind").onchange=nsSync"##));
    // 空狀態統一
    assert!(h.contains("function emptyState("));
    assert!(!h.contains("lib-empty\"><strong"), "仍有舊空狀態規格");
    assert!(h.matches("emptyState(").count() >= 8, "空狀態未統一套用");
    // Doctor 結構化，不再直接倒 JSON
    assert!(h.contains("function doctorHtml("));
    assert!(h.contains("技術細節（原始資料）"));
    assert!(!h.contains("JSON.stringify(doctor,null,2).slice(0,4000)"));
    assert!(!h.contains("JSON.stringify(d,null,2).slice(0,4000)"));
    // General 分組＋即時儲存（舊儲存按鈕移除）
    for gone in ["cfgSave", "ntfySave", "voiceSave", "tgSave", "mediaSave",
                 "budgetSave", "secSave", "deskHotkeySave", "brCfgSave", "abSave"] {
        assert!(!h.contains(gone), "仍有舊儲存按鈕 {gone}，儲存模型不一致");
    }
    assert!(h.contains("設定即時儲存"), "缺即時儲存說明");
    assert!(h.contains("data-gennav"), "General 缺分組導覽");
    assert!(h.matches("set-group").count() >= 8, "進階設定未拆分組");
    // ntfy 說明乾淨無亂碼字元
    assert!(h.contains("手機安裝 ntfy app 並訂閱同一個 topic"));
    assert!(!h.contains('\u{fffd}'), "UI 含亂碼替代字元");
}
