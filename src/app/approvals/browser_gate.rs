//! Phase5：自 approvals.rs 逐字搬移（行為不變）。
#[allow(unused_imports)]
use crate::app::*;

/// Phase2：browser_action_gated 各閘門階段共用狀態（介面不外洩）。
struct BrowserGate {
    cfg: browser::BrowserConfig,
    target_url: Option<String>,
    host: String,
    permission: String,
    bp: Config,
    download_approved: bool,
    card_shown: bool,
}


impl App {
    /// v0.9 下載事後閘門（不可預判下載）：Deny 移除；Ask 前景事後放行卡
    /// （拒絕移除）、背景移除+Inbox；Allow/已核准/手動放行。pub 供測試。
    pub fn download_posthoc_gate(&self, downloads: &Value, host: &str,
                                 chat_id: &str, background: bool, manual: bool,
                                 download_approved: bool, download_perm: &str)
        -> Result<(), BrowserError>
    {
        let remove_downloads = |app: &Self| -> Vec<String> {
            downloads.as_array().map(|list| {
                list.iter()
                    .filter_map(|d| d.as_str())
                    .filter_map(|rel| rel.rsplit('/').next())
                    .filter(|name| !name.is_empty() && !name.contains(".."))
                    .filter(|name| {
                        let f = app.home.join("workspace/library/downloads").join(name);
                        effects::delete_file(&f).is_ok()
                    })
                    .map(|name| name.to_string())
                    .collect()
            }).unwrap_or_default()
        };
        if !manual && !download_approved && download_perm == "deny" {
            let removed = remove_downloads(self);
            self.record_approval("下載被 Deny 阻擋（事後移除）",
                &format!("{} 下載 {}", host, removed.join("、")),
                "deny", "browser-download",
                &format!("download:{}", host), chat_id);
            self.broadcast("*", json!({"type":"notify",
                "message": format!("下載權限為 deny，已移除 agent 下載的檔案：{}", removed.join("、")),
                "level":"error"}));
            return Err(BrowserError::denied(format!(
                "下載權限為 deny：已移除本次下載進 Library 的檔案（{}）", removed.join("、"))));
        }
        if !manual && !download_approved && download_perm != "allow" {
            if background {
                let removed = remove_downloads(self);
                let mut store = self.store.lock_recover();
                store.db.inbox.insert(0, InboxItem {
                    id: util::new_id("inbox"),
                    title: "背景下載已被移除（Ask 未核准）".into(),
                    body: format!("背景任務從 {} 下載了 {}，下載權限為 Ask 且背景不能跳卡，檔案已移除。到主對話核准一次或在 Settings > Browser 改 Allow 後再下載。",
                        if host.is_empty() { "目前頁面" } else { host }, removed.join("、")),
                    source: "browser-download".into(), read: false,
                    ts: util::now_ms(),
                });
                store.record_approval("背景下載事後移除（Ask）",
                    &format!("{} 下載 {}", host, removed.join("、")),
                    "deny", "browser-download",
                    &format!("download:{}", host), chat_id);
                store.save();
                drop(store);
                self.broadcast("*", json!({"type":"inbox"}));
                return Err(BrowserError::denied(format!(
                    "下載權限為 Ask：背景下載不可預判且不能跳卡，已移除檔案（{}）並通知使用者", removed.join("、"))));
            }
            let scope = format!("download:{}", if host.is_empty() { "目前頁面" } else { host });
            let answer = self.ask_help_scoped(chat_id, "核准保留下載檔案？",
                &format!("agent 已從 {} 下載檔案到 Library（事前無法預判這次動作會下載）：{}。允許保留，或拒絕並移除檔案。",
                    if host.is_empty() { "目前頁面" } else { host }, downloads),
                None, Some((&scope, "")), "browser-download-posthoc");
            if answer != "allow" {
                let removed = remove_downloads(self);
                self.broadcast("*", json!({"type":"notify",
                    "message": format!("你拒絕了下載，已移除檔案：{}", removed.join("、")),
                    "level":"error"}));
                return Err(BrowserError::denied(format!(
                    "使用者未核准保留下載，已移除檔案（{}）。不要重試，先向使用者說明。", removed.join("、"))));
            }
        }
        self.broadcast("*", json!({"type":"notify",
            "message": format!("瀏覽器下載完成進 Library：{}", downloads),
            "level":"info"}));
        Ok(())
    }

    /// 瀏覽器動作（含權限閘門）：per-site allow/ask/deny、evaluate 模式、上傳必核准、
    /// password/結帳接管卡。manual=true 為使用者在 UI 親自操作，跳過 per-site ask（deny 仍擋 agent，不擋本人）。
    /// Phase2：租約與權限計算留在本體，各閘門拆為 gate_* 階段方法。
    pub fn browser_action_gated(
        self: &Arc<Self>,
        action: &str,
        params: Value,
        chat_id: &str,
        background: bool,
        manual: bool,
    ) -> Result<Value, BrowserError> {

        // v0.12 per-task 租約：同一時間只有一個任務操作瀏覽器（5 分鐘 TTL 續租）
        if !manual {
            let owner = if chat_id.is_empty() { "background".to_string() } else { chat_id.to_string() };
            let now = util::now_ms();
            let mut lease = self.browser_lease.lock_recover();
            match crate::v12::lease_acquire(&lease, &owner, now, 300_000) {
                Ok(new_lease) => *lease = Some(new_lease),
                Err(e) => return Err(BrowserError::denied(e)),
            }
        }
        let cfg = browser::load_config(&self.home);
        // 目標 URL：導航類看參數，其餘看目前分頁
        let target_url = match action {
            "open" | "navigate" | "new_tab" => params["url"]
                .as_str()
                .map(|u| browser::normalize_url(u)),
            _ => self.browser.current_url(),
        };
        let (host, site_permission) = match &target_url {
            Some(u) => browser::permission_for_url(&cfg, u),
            None => (String::new(), "allow".to_string()),
        };
        // v0.7 Settings>Browser 四權限真生效（造訪/下載/上傳/填憑證）
        let bp = self.store.lock_recover().db.config.clone();
        let websites_perm = if host.is_empty() { String::new() }
            else { self.permission_of("websites", &host) };
        // 造訪有效權限：任一 deny 硬擋；逐站 allow 覆寫全域 ask；其餘 ask 跳卡
        let permission = if site_permission == "deny" || websites_perm == "deny"
            || bp.browser_visit == "deny" {
            "deny".to_string()
        } else if site_permission == "allow" || websites_perm == "allow" {
            "allow".to_string()
        } else if site_permission == "ask" || websites_perm == "ask"
            || bp.browser_visit == "ask" {
            "ask".to_string()
        } else { "allow".to_string() };
        if !manual && permission == "deny" {
            return Err(BrowserError::denied(format!(
                "網站 {} 造訪權限為 deny（全域/逐站設定），已阻擋瀏覽器動作 {}",
                host, action
            )));
        }
        let mut gate = BrowserGate {
            cfg, target_url, host, permission, bp,
            download_approved: false, card_shown: false,
        };
        if let Some(v) = self.gate_sensitive_credential(&mut gate, action, &params, chat_id, background, manual)? {
            return Ok(v);
        }
        self.gate_download(&mut gate, action, &params, chat_id, background, manual)?;
        self.gate_evaluate_upload(&mut gate, action, &params, chat_id, background, manual)?;
        self.gate_visit_ask(&mut gate, action, &params, chat_id, background, manual)?;
        self.browser_execute_gated(&mut gate, action, &params, chat_id, background, manual)
    }

    /// 填憑證敏感欄位閘門（Phase2 自 browser_action_gated 抽出，本體逐字搬移）
    fn gate_sensitive_credential(
        self: &Arc<Self>, gate: &mut BrowserGate, action: &str, params: &Value,
        chat_id: &str, background: bool, manual: bool,
    ) -> Result<Option<Value>, BrowserError> {
        let bp = &gate.bp;
        // 填憑證：selector/text 命中敏感欄位關鍵字時，deny 直接擋（不跳接管卡），
        // ask 走接管卡（agent 永不自己填；allow 值域已被設定層拒絕）
        let sensitive_hint = ["password", "passwd", "otp", "cvv", "cvc", "card-number",
            "cardnumber", "verification-code", "one-time-code", "cc-"]
            .iter().any(|k| {
                params["selector"].as_str().unwrap_or("").to_lowercase().contains(k)
                || params["text"].as_str().unwrap_or("").to_lowercase().contains(k)
            });
        if !manual && sensitive_hint && ["type", "click", "select", "key"].contains(&action) {
            if bp.browser_credential_fill == "deny" {
                return Err(BrowserError::denied(
                    "填入憑證權限為 deny：agent 不碰密碼/驗證碼/信用卡欄位，已阻擋（Settings > Browser 可改 Ask 接管）".into()));
            }
            if background {
                return Err(BrowserError::denied(
                    "敏感欄位需要使用者接管，背景任務不能跳卡，已阻擋".into()));
            }
            let answer = self.ask_help(chat_id, "🙋 需要你幫忙：請接管填入憑證",
                "agent 遇到密碼/驗證碼/信用卡欄位，依「填入憑證=Ask」停下。請切換到瀏覽器視窗自己填；完成後按「允許」我再 extract 確認，不要把憑證告訴 agent。", None);
            if answer == "allow" {
                return Ok(Some(json!({"ok": true, "takeover": true,
                    "message": "使用者已接管填入憑證。請先 meowse_browser_extract 重新確認頁面狀態，不要假設已成功。"})));
            }
            return Err(BrowserError::denied("使用者未接管填入憑證，未執行".into()));
        }
        Ok(None)
    }

    /// 下載事前閘門（Phase2 自 browser_action_gated 抽出，本體逐字搬移）
    fn gate_download(
        self: &Arc<Self>, gate: &mut BrowserGate, action: &str, params: &Value,
        chat_id: &str, background: bool, manual: bool,
    ) -> Result<(), BrowserError> {
        let target_url = &gate.target_url;
        let host = &gate.host;
        let bp = &gate.bp;
        // 下載：可預判的下載（URL 副檔名/params.download/click 文字含下載）事前閘門；
        // 不可預判者事後檢查（見下方 Ok 分支，deny 會移除已落 Library 的檔）
        let likely_download = params["download"].as_bool() == Some(true)
            || target_url.as_deref().map(|u| {
                let path = u.split(['?', '#']).next().unwrap_or("").to_lowercase();
                [".pdf", ".zip", ".csv", ".xlsx", ".docx", ".pptx", ".exe", ".dmg",
                 ".tar", ".gz", ".png", ".jpg", ".mp4"].iter().any(|e| path.ends_with(e))
            }).unwrap_or(false)
            || (action == "click" && ["下載", "download"].iter().any(|k|
                params["text"].as_str().unwrap_or("").to_lowercase().contains(k)));
        if !manual && likely_download {
            match bp.browser_download.as_str() {
                "deny" => return Err(BrowserError::denied(
                    "下載權限為 deny，已阻擋此下載動作（Settings > Browser 可調整）".into())),
                "allow" => gate.download_approved = true,
                _ => {
                    if background {
                        return Err(BrowserError::denied(
                            "下載需要核准（Ask），背景任務不能跳卡，已阻擋".into()));
                    }
                    let scope = format!("download:{}", if host.is_empty() { "目前頁面" } else { &host });
                    let answer = self.ask_help_scoped(chat_id, "核准下載檔案？",
                        &format!("agent 想從 {} 下載檔案到 Library（{}）。",
                            if host.is_empty() { "目前頁面" } else { &host }, action),
                        None, Some((&scope, "")), "browser-download");
                    if answer != "allow" {
                        return Err(BrowserError::denied("使用者未核准下載，未執行".into()));
                    }
                    gate.download_approved = true;
                }
            }
        }
        Ok(())
    }

    /// evaluate / upload 核准閘門（Phase2 自 browser_action_gated 抽出，本體逐字搬移）
    fn gate_evaluate_upload(
        self: &Arc<Self>, gate: &mut BrowserGate, action: &str, params: &Value,
        chat_id: &str, background: bool, manual: bool,
    ) -> Result<(), BrowserError> {
        let cfg = &gate.cfg;
        let host = &gate.host;
        let bp = &gate.bp;
        // evaluate / upload 有自己的核准規則（涵蓋 per-site ask，不重複跳卡）
        if !manual && action == "evaluate" {
            match cfg.evaluate.as_str() {
                "off" => {
                    return Err(BrowserError::denied(
                        "meowse_browser_evaluate 已停用（瀏覽器分頁 evaluate 設定為 off）".into(),
                    ))
                }
                "allow" => {}
                _ => {
                    if background {
                        return Err(BrowserError::denied(
                            "meowse_browser_evaluate 需要核准，背景任務不能跳核准卡，已阻擋".into(),
                        ));
                    }
                    let expr = params["expression"].as_str().unwrap_or("");
                    let scope = format!("evaluate:{}", if host.is_empty() { "目前頁面" } else { &host });
                    let answer = self.ask_help_scoped(
                        chat_id,
                        "核准 meowse_browser_evaluate？",
                        &format!(
                            "agent 想在 {} 執行 JS（cookie/localStorage 已擋）：\n\n{}",
                            if host.is_empty() { "目前頁面" } else { &host },
                            expr.chars().take(600).collect::<String>()
                        ),
                        None, Some((&scope, "")), "browser-evaluate",
                    );
                    gate.card_shown = true;
                    if answer != "allow" {
                        return Err(BrowserError::denied("使用者未核准 evaluate，未執行".into()));
                    }
                }
            }
        }
        if !manual && action == "upload" {
            if bp.browser_upload == "deny" {
                return Err(BrowserError::denied(
                    "上傳權限為 deny，已阻擋上傳（Settings > Browser 可調整）".into()));
            }
            if bp.browser_upload == "allow" {
                gate.card_shown = true; // 使用者明示 Allow：不跳卡（預設 Ask）
            } else {
            if background {
                return Err(BrowserError::denied(
                    "上傳檔案需要核准，背景任務不能跳核准卡，已阻擋".into(),
                ));
            }
            let scope = format!("upload:{}", if host.is_empty() { "目前頁面" } else { &host });
            let answer = self.ask_help_scoped(
                chat_id,
                "核准上傳檔案？",
                &format!(
                    "agent 想把本機檔案上傳到 {}：\n{}",
                    if host.is_empty() { "目前頁面" } else { &host },
                    params["path"].as_str().unwrap_or("")
                ),
                None, Some((&scope, "")), "browser-upload",
            );
            gate.card_shown = true;
            if answer != "allow" {
                return Err(BrowserError::denied("使用者未核准上傳，未執行".into()));
            }
            }
        }
        Ok(())
    }

    /// 造訪 ask 核准閘門（Phase2 自 browser_action_gated 抽出，本體逐字搬移）
    fn gate_visit_ask(
        self: &Arc<Self>, gate: &mut BrowserGate, action: &str, _params: &Value,
        chat_id: &str, background: bool, manual: bool,
    ) -> Result<(), BrowserError> {
        let target_url = &gate.target_url;
        let host = &gate.host;
        let permission = &gate.permission;
        if !manual && !gate.card_shown && permission == "ask" && !host.is_empty() {
            if background {
                return Err(BrowserError::denied(format!(
                    "網站 {} 尚未授權（ask），背景任務不能跳核准卡，已阻擋",
                    host
                )));
            }
            let scope = format!("website:{}", host);
            let answer = self.ask_help_scoped(
                chat_id,
                &format!("允許瀏覽器造訪 {}？", host),
                &format!(
                    "agent 想對 {} 執行 {}。首次造訪新網站預設需要你同意；之後可在「瀏覽器」分頁改權限或撤銷。{}",
                    host,
                    action,
                    target_url.as_deref().map(|u| format!("\n\n{}", browser::url_for_log(u))).unwrap_or_default()
                ),
                Some(vec!["允許這次", "以後都允許造訪這個網站（可在設定撤銷）", "拒絕"]),
                Some((&scope, "")), "browser-visit",
            );
            match answer.as_str() {
                "允許這次" => {}
                "以後都允許造訪這個網站（可在設定撤銷）" => {
                    let _ = self.browser.set_permission(&host, Some("allow"));
                    {
                        let mut store = self.store.lock_recover();
                        store.grant_always_allow(&scope, "browser-visit");
                        store.log_activity("approval",
                            &format!("建立 Always allow：{}", crate::v09::scope_description(&scope)));
                        store.save();
                    }
                    self.permission_event_notify("建立 Always allow",
                        &crate::v09::scope_description(&scope));
                }
                _ => {
                    return Err(BrowserError::denied(format!(
                        "使用者未允許造訪 {}，未執行",
                        host
                    )))
                }
            }
        }
        Ok(())
    }

    /// 執行瀏覽器動作與事後處理（截圖/下載/圍欄/接管卡）（Phase2 自 browser_action_gated 抽出，本體逐字搬移）
    fn browser_execute_gated(
        self: &Arc<Self>, gate: &mut BrowserGate, action: &str, params: &Value,
        chat_id: &str, background: bool, manual: bool,
    ) -> Result<Value, BrowserError> {
        let host = &gate.host;
        let bp = &gate.bp;
        let source = if manual { "user" } else { "agent" };
        match self.browser.action(action, &params, source) {
            Ok(mut v) => {
                // v0.8 agent 看截圖：includeImage 時把 PNG base64 一併回傳，
                // extension 以 Pi 圖片格式（type=image/data/mimeType）給模型
                if action == "screenshot" && params["includeImage"].as_bool() == Some(true) {
                    if let Some(bytes) = v["libraryPath"].as_str()
                        .and_then(|rel| effects::read_bytes(self.home.join(rel)).ok())
                    {
                            if bytes.len() <= 4 * 1024 * 1024 {
                                v["image"] = json!({"type":"image",
                                    "data": browser::base64_encode(&bytes),
                                    "mimeType":"image/png"});
                                v["note"] = json!("截圖已存 Library 且圖片已回傳給你看；若你的模型看不到圖片內容，請誠實說明並改用 meowse_browser_extract，不要假裝看過。");
                            } else {
                                v["note"] = json!("截圖已存 Library，但檔案超過 4MB 未回傳圖片給模型；請用 meowse_browser_extract 理解頁面。");
                            }
                    }
                }
                if let Some(downloads) = v.get("downloads").cloned() {
                    self.download_posthoc_gate(&downloads, &host, chat_id,
                        background, manual, gate.download_approved, &bp.browser_download)?;
                }
                // v0.9 injection 圍欄：extract 擷取的頁面文字是外部資料
                if action == "extract" && !manual {
                    if let Some(text) = v.get("text").and_then(|t| t.as_str()).map(|x| x.to_string()) {
                        let url = v["url"].as_str().unwrap_or("").to_string();
                        v["text"] = json!(crate::v09::fence_external("browser-extract", &url, &text));
                        v["externalContent"] = json!(true);
                    }
                }
                self.broadcast("*", json!({"type":"browser","action":action}));
                Ok(v)
            }
            Err(e) if e.kind == "takeover" && !manual => {
                if bp.browser_credential_fill == "deny" {
                    return Err(BrowserError::denied(format!(
                        "填入憑證權限為 deny，不跳接管卡、agent 不碰敏感欄位：{}", e.message)));
                }
                if background {
                    self.broadcast("*", json!({"type":"notify",
                        "message": format!("瀏覽器需要你接管：{}", e.message),
                        "level":"warning"}));
                    return Err(e);
                }
                // v0.12 結帳結構化確認卡：萃取商家/金額/品項附在接管卡
                let checkout_note = {
                    let url = self.browser.current_url().unwrap_or_default();
                    if crate::v12::is_checkout_url(&url) {
                        let info = crate::v12::extract_checkout_info(&url, &e.message);
                        format!(
                            "\n\n🧾 結帳確認（頁面萃取，付款前請核對）：\n商家：{}\n總額候選：{}\n品項：{}\n{}",
                            info["merchant"].as_str().unwrap_or(""),
                            if info["total"].as_str().unwrap_or("").is_empty() { "（萃取不到，請看瀏覽器）" } else { info["total"].as_str().unwrap() },
                            info["items"].as_array().map(|a| a.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join("；")).unwrap_or_default(),
                            info["note"].as_str().unwrap_or("")
                        )
                    } else {
                        String::new()
                    }
                };
                let answer = self.ask_help(
                    chat_id,
                    "🙋 需要你幫忙：請接管瀏覽器",
                    &format!(
                        "{}{}\n\n請切換到瀏覽器視窗自己完成（登入/驗證碼/付款 agent 不碰）。完成後按「允許」我再繼續；按「拒絕」就停在這裡。",
                        e.message, checkout_note
                    ),
                    None,
                );
                if answer == "allow" {
                    Ok(json!({"ok": true, "takeover": true,
                              "message": "使用者已接管並表示完成。請先 meowse_browser_extract 重新確認頁面狀態（是否已登入/已完成），再決定下一步；不要假設已成功。"}))
                } else {
                    Err(e)
                }
            }
            Err(e) => Err(e),
        }

    }


}
