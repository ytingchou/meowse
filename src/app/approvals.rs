//! app::approvals — 核准卡與權限閘門（ask_help / browser / MCP / vault 引用）。
//! 自 src/app.rs 機械式拆出（v0.23.1）：方法本體逐字搬移，
//! 私有方法改 pub(super) 供 app 子模組互呼，行為不變。

#[allow(unused_imports)]
use super::*;

impl App {
    /// 跳「需要你幫忙」卡等使用者回覆（confirm 回 allow/deny；select 回選項文字；逾時/取消回 deny）
    pub(super) fn ask_help(&self, chat_id: &str, title: &str, message: &str, options: Option<Vec<&str>>) -> String {
        self.ask_help_scoped(chat_id, title, message, options, None, "meowse")
    }

    /// v0.9 核准卡（可帶 Always allow 範圍）：已授權同 scope 直接放行並記
    /// 歷史（source=always-allow，不跳卡）；未授權跳卡，卡上可選
    /// 「Always allow（僅此範圍）」；每次決定（allow/deny/timeout）都寫
    /// append-only 核准歷史（時間/標題/指令摘要/決定/來源/範圍）。
    /// scope=None 的卡（刪除/forget/憑證接管等）永遠逐次核准，不給 Always。
    pub(super) fn ask_help_scoped(&self, chat_id: &str, title: &str, message: &str,
                       options: Option<Vec<&str>>,
                       scope: Option<(&str, &str)>, source: &str) -> String {
        // v0.18 本地權限簡化：本地 confirm 預設自動放行不跳卡（公司離線前提）。
        // 例外保留：憑證接管（操作安全）、workflow 人工核准點（使用者設計）、
        // select 選項卡（需要使用者決策）、network 分享（scope 以 network: 開頭）。
        let keep_card = options.is_some()
            || title.contains("接管填入憑證")
            || title.contains("人工核准點")
            || scope.map(|(k, _)| k.starts_with("network:")).unwrap_or(false)
            || source == "network";
        if !keep_card {
            let local_approval = self.store.lock().unwrap_or_else(|e| e.into_inner()).db.config.local_approval;
            if !local_approval {
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                store.record_approval(title, message, "allow", "local-auto",
                    scope.map(|(k, _)| k).unwrap_or(""), chat_id);
                store.save();
                return "allow".into();
            }
        }
        if let Some((scope_key, _label)) = scope {
            let granted = self.store.lock().unwrap_or_else(|e| e.into_inner()).has_always_allow(scope_key);
            if granted {
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                store.record_approval(title, message, "allow", "always-allow",
                    scope_key, chat_id);
                store.save();
                return "allow".into();
            }
        }
        let help_id = util::new_id("help");
        let (tx, rx) = std::sync::mpsc::channel::<String>();
        self.gated_waiters.lock().unwrap_or_else(|e| e.into_inner()).insert(help_id.clone(), tx);
        let (method, opts) = match &options {
            Some(o) => ("select", o.iter().map(|x| json!(x)).collect::<Vec<_>>()),
            None => ("confirm", vec![]),
        };
        let help = json!({
            "id": help_id, "chatId": chat_id, "method": method,
            "title": title, "message": message,
            "options": opts, "ts": util::now_ms(),
            "scope": scope.map(|(k, _)| k).unwrap_or(""),
            "scopeLabel": scope.map(|(k, l)| {
                if l.is_empty() { crate::v09::scope_description(k) } else { l.to_string() }
            }).unwrap_or_default(),
            "source": source,
        });
        self.pending_helps.lock().unwrap_or_else(|e| e.into_inner()).insert(help_id.clone(), help.clone());
        self.persist_pending_helps();
        self.sync_desktop_pending();
        self.broadcast(
            if chat_id.is_empty() { "*" } else { chat_id },
            json!({"type":"help","chatId":chat_id,"help":help}),
        );
        self.broadcast("*", json!({"type":"notify","message": title, "level":"warning",
            "category":"approval","chatId":chat_id}));
        // 核准卡建立 → 原生通知；被抑制/不可用時落 Inbox（不漏掉需要人出手的事）
        // source 帶 help_id：不同核准卡不互相合併去重
        self.desktop_notify(title, message, NotifyKind::Approval, true,
            &format!("approval:{}", help_id));
        self.telegram_send_approval(&help_id, title, message);
        // v0.14 核准逾時提醒節奏：等 2 分鐘提醒一次、5 分鐘再提醒，
        // 10 分鐘逾時自動 deny（提醒走 interrupt 管道，免打擾仍送；
        // 環境變數可縮短供測試）
        let remind_ms: u64 = std::env::var("MEOWSE_APPROVAL_REMIND_MS")
            .ok().and_then(|v| v.parse().ok()).unwrap_or(120_000);
        let timeout_ms: u64 = std::env::var("MEOWSE_APPROVAL_TIMEOUT_MS")
            .ok().and_then(|v| v.parse().ok()).unwrap_or(600_000);
        let started = std::time::Instant::now();
        let mut reminders = 0u32;
        let answer = loop {
            let elapsed = started.elapsed().as_millis() as u64;
            if elapsed >= timeout_ms {
                break "timeout".to_string();
            }
            let wait = remind_ms.min(timeout_ms - elapsed).max(1);
            match rx.recv_timeout(Duration::from_millis(wait)) {
                Ok(a) => break a,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                    let elapsed = started.elapsed().as_millis() as u64;
                    if elapsed >= timeout_ms {
                        break "timeout".to_string();
                    }
                    reminders += 1;
                    if reminders <= 2 {
                        let mins = elapsed / 60_000;
                        self.broadcast("*", json!({"type":"notify",
                            "message": format!("🙋 核准還在等你（已等約 {} 分鐘）：{}", mins, title),
                            "level":"warning","category":"approval","chatId":chat_id}));
                        self.desktop_notify(
                            &format!("核准還在等你：{}", title),
                            &format!("已等待約 {} 分鐘，逾時將自動拒絕。{}", mins, message),
                            NotifyKind::Approval, false,
                            &format!("approval-remind:{}:{}", help_id, reminders));
                    }
                }
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                    break "timeout".to_string();
                }
            }
        };
        self.gated_waiters.lock().unwrap_or_else(|e| e.into_inner()).remove(&help_id);
        self.pending_helps.lock().unwrap_or_else(|e| e.into_inner()).remove(&help_id);
        self.persist_pending_helps();
        self.sync_desktop_pending();
        // 核准歷史（select 卡記選項文字；confirm 記 allow/deny/timeout）
        {
            let decision = match answer.as_str() {
                "allow" => "allow",
                "deny" => "deny",
                "timeout" => "timeout",
                other => other,
            };
            let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            store.record_approval(title, message, decision, source,
                scope.map(|(k, _)| k).unwrap_or(""), chat_id);
            store.save();
        }
        if answer == "timeout" { "deny".into() } else { answer }
    }

    /// v0.14 核准提醒節奏（extension 卡）：2 分鐘、5 分鐘各提醒一次，
    /// 卡片已被回答就停；最多兩次不洗版（env 可縮短供測試）
    pub(super) fn spawn_approval_reminders(self: &Arc<Self>, help_id: &str, title: &str,
                                message: &str, chat_id: &str) {
        let app = self.clone();
        let (hid, title, message, chat_id) = (
            help_id.to_string(), title.to_string(),
            message.to_string(), chat_id.to_string());
        std::thread::spawn(move || {
            let remind_ms: u64 = std::env::var("MEOWSE_APPROVAL_REMIND_MS")
                .ok().and_then(|v| v.parse().ok()).unwrap_or(120_000);
            for round in 1..=2u32 {
                std::thread::sleep(Duration::from_millis(
                    if round == 1 { remind_ms } else { remind_ms * 3 / 2 }));
                if !app.pending_helps.lock().unwrap_or_else(|e| e.into_inner()).contains_key(&hid) {
                    return;
                }
                let mins = remind_ms * round as u64 / 60_000;
                app.broadcast("*", json!({"type":"notify",
                    "message": format!("🙋 核准還在等你（已等約 {} 分鐘）：{}", mins, title),
                    "level":"warning","category":"approval","chatId":chat_id}));
                app.desktop_notify(
                    &format!("核准還在等你：{}", title),
                    &format!("已等待約 {} 分鐘。{}", mins, message),
                    NotifyKind::Approval, false,
                    &format!("approval-remind:{}:{}", hid, round));
            }
        });
    }

    /// 記錄一筆核准歷史（extension_ui_request 等非 ask_help 路徑用）
    pub(super) fn record_approval(&self, title: &str, command: &str, decision: &str,
                       source: &str, scope: &str, chat_id: &str) {
        let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
        store.record_approval(title, command, decision, source, scope, chat_id);
        store.save();
    }

    /// v0.7 Permissions 逐項權限讀取（connectors/websites/spaces/schedules）
    pub(super) fn permission_of(&self, group: &str, key: &str) -> String {
        self.store.lock().unwrap_or_else(|e| e.into_inner()).db.permissions[group][key]
            .as_str().unwrap_or("").to_string()
    }

    /// v0.7 通用權限閘門：deny 擋、ask 跳核准卡（背景直接擋）、allow/未設定放行
    pub(super) fn gate_permission(&self, group: &str, key: &str, chat_id: &str,
                       background: bool, label: &str) -> Result<(), String> {
        match self.permission_of(group, key).as_str() {
            "deny" => Err(format!("「{}」在 Permissions 設定為 Deny，已阻擋（到 Settings > Permissions 調整）", label)),
            "ask" => {
                if background {
                    return Err(format!("「{}」設定為 Ask，背景任務不能跳核准卡，已阻擋", label));
                }
                let scope = format!("permission:{}:{}", group, key);
                let answer = self.ask_help_scoped(chat_id, &format!("核准{}？", label),
                    &format!("agent 想執行「{}」（Permissions 設定為 Ask，每次需你核准）。", label),
                    None, Some((&scope, "")), "permissions");
                if answer == "allow" { Ok(()) }
                else { Err(format!("使用者未核准「{}」，未執行。不要重試，先向使用者說明。", label)) }
            }
            _ => Ok(()),
        }
    }

    /// v0.7 Spaces 逐項權限：deny 擋讀寫/state；ask 寫入/刪除/state 寫入跳核准卡（讀取放行，避免開檔就跳卡）
    pub(super) fn space_gate(&self, path: &str, write: bool) -> Result<(), String> {
        match self.permission_of("spaces", path).as_str() {
            "deny" => Err(format!("Space「{}」在 Permissions 設定為 Deny，已阻擋", path)),
            "ask" if write => self.gate_permission("spaces", path, "", false,
                &format!("寫入 Space {}", path)),
            _ => Ok(()),
        }
    }

    pub(super) fn browser_permissions_json(&self) -> Value {
        let cfg = self.store.lock().unwrap_or_else(|e| e.into_inner()).db.config.clone();
        json!({"visit": cfg.browser_visit, "download": cfg.browser_download,
               "upload": cfg.browser_upload, "credentialFill": cfg.browser_credential_fill})
    }

    /// v0.7 儲存 Settings>Browser 四權限（驗證值域；credentialFill 不接受 allow）
    pub(super) fn save_browser_permissions(&self, body: &Value) -> Result<(), String> {
        let pick = |keys: &[&str]| keys.iter().find_map(|k| body.get(*k).and_then(|v| v.as_str()));
        let nested = body.get("browserPermissions").cloned().unwrap_or(json!({}));
        let pick2 = |keys: &[&str]| pick(keys).or_else(||
            keys.iter().find_map(|k| nested.get(*k).and_then(|v| v.as_str())));
        let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
        let cfg = &mut store.db.config;
        for (val, slot, name, allowed) in [
            (pick2(&["visit", "browserVisit"]), &mut cfg.browser_visit, "造訪網站", vec!["allow", "ask", "deny"]),
            (pick2(&["download", "browserDownload"]), &mut cfg.browser_download, "下載檔案", vec!["allow", "ask", "deny"]),
            (pick2(&["upload", "browserUpload"]), &mut cfg.browser_upload, "上傳檔案", vec!["allow", "ask", "deny"]),
            (pick2(&["credentialFill", "browserCredentialFill", "credential"]), &mut cfg.browser_credential_fill, "填入憑證", vec!["ask", "deny"]),
        ] {
            if let Some(v) = val {
                if !allowed.contains(&v) {
                    return Err(format!("{}權限只能是 {}（填入憑證永不自動填，不接受 allow）",
                        name, allowed.join("/")));
                }
                *slot = v.to_string();
            }
        }
        store.log_activity("permissions", "更新 Browser 四權限");
        store.save();
        Ok(())
    }

    /// v0.9 下載事後閘門（不可預判下載）：Deny 移除；Ask 前景事後放行卡
    /// （拒絕移除）、背景移除+Inbox；Allow/已核准/手動放行。pub 供測試。
    pub fn download_posthoc_gate(&self, downloads: &Value, host: &str,
                                 chat_id: &str, background: bool, manual: bool,
                                 download_approved: bool, download_perm: &str)
        -> Result<(), BrowserError>
    {
        let remove_downloads = |app: &Self| -> Vec<String> {
            let mut removed = Vec::new();
            if let Some(list) = downloads.as_array() {
                for d in list {
                    if let Some(rel) = d.as_str() {
                        if let Some(name) = rel.rsplit('/').next() {
                            if !name.is_empty() && !name.contains("..") {
                                let f = app.home.join("workspace/library/downloads").join(name);
                                if fs::remove_file(&f).is_ok() { removed.push(name.to_string()); }
                            }
                        }
                    }
                }
            }
            removed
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
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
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
            let mut lease = self.browser_lease.lock().unwrap_or_else(|e| e.into_inner());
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
        let bp = self.store.lock().unwrap_or_else(|e| e.into_inner()).db.config.clone();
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
                return Ok(json!({"ok": true, "takeover": true,
                    "message": "使用者已接管填入憑證。請先 browser_extract 重新確認頁面狀態，不要假設已成功。"}));
            }
            return Err(BrowserError::denied("使用者未接管填入憑證，未執行".into()));
        }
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
        let mut download_approved = false;
        if !manual && likely_download {
            match bp.browser_download.as_str() {
                "deny" => return Err(BrowserError::denied(
                    "下載權限為 deny，已阻擋此下載動作（Settings > Browser 可調整）".into())),
                "allow" => download_approved = true,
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
                    download_approved = true;
                }
            }
        }
        // evaluate / upload 有自己的核准規則（涵蓋 per-site ask，不重複跳卡）
        let mut card_shown = false;
        if !manual && action == "evaluate" {
            match cfg.evaluate.as_str() {
                "off" => {
                    return Err(BrowserError::denied(
                        "browser_evaluate 已停用（瀏覽器分頁 evaluate 設定為 off）".into(),
                    ))
                }
                "allow" => {}
                _ => {
                    if background {
                        return Err(BrowserError::denied(
                            "browser_evaluate 需要核准，背景任務不能跳核准卡，已阻擋".into(),
                        ));
                    }
                    let expr = params["expression"].as_str().unwrap_or("");
                    let scope = format!("evaluate:{}", if host.is_empty() { "目前頁面" } else { &host });
                    let answer = self.ask_help_scoped(
                        chat_id,
                        "核准 browser_evaluate？",
                        &format!(
                            "agent 想在 {} 執行 JS（cookie/localStorage 已擋）：\n\n{}",
                            if host.is_empty() { "目前頁面" } else { &host },
                            expr.chars().take(600).collect::<String>()
                        ),
                        None, Some((&scope, "")), "browser-evaluate",
                    );
                    card_shown = true;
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
                card_shown = true; // 使用者明示 Allow：不跳卡（預設 Ask）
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
            card_shown = true;
            if answer != "allow" {
                return Err(BrowserError::denied("使用者未核准上傳，未執行".into()));
            }
            }
        }
        if !manual && !card_shown && permission == "ask" && !host.is_empty() {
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
                        let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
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
        let source = if manual { "user" } else { "agent" };
        match self.browser.action(action, &params, source) {
            Ok(mut v) => {
                // v0.8 agent 看截圖：includeImage 時把 PNG base64 一併回傳，
                // extension 以 Pi 圖片格式（type=image/data/mimeType）給模型
                if action == "screenshot" && params["includeImage"].as_bool() == Some(true) {
                    if let Some(rel) = v["libraryPath"].as_str().map(|x| x.to_string()) {
                        if let Ok(bytes) = fs::read(self.home.join(&rel)) {
                            if bytes.len() <= 4 * 1024 * 1024 {
                                v["image"] = json!({"type":"image",
                                    "data": browser::base64_encode(&bytes),
                                    "mimeType":"image/png"});
                                v["note"] = json!("截圖已存 Library 且圖片已回傳給你看；若你的模型看不到圖片內容，請誠實說明並改用 browser_extract，不要假裝看過。");
                            } else {
                                v["note"] = json!("截圖已存 Library，但檔案超過 4MB 未回傳圖片給模型；請用 browser_extract 理解頁面。");
                            }
                        }
                    }
                }
                if let Some(downloads) = v.get("downloads").cloned() {
                    self.download_posthoc_gate(&downloads, &host, chat_id,
                        background, manual, download_approved, &bp.browser_download)?;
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
                              "message": "使用者已接管並表示完成。請先 browser_extract 重新確認頁面狀態（是否已登入/已完成），再決定下一步；不要假設已成功。"}))
                } else {
                    Err(e)
                }
            }
            Err(e) => Err(e),
        }
    }

    /// MCP 呼叫（含權限閘門）：deny 擋、ask 跳需要你幫忙卡等待、背景 ask 直接擋
    pub fn mcp_call_gated(
        self: &Arc<Self>,
        server: &str,
        tool: &str,
        arguments: Value,
        chat_id: &str,
        background: bool,
    ) -> Result<Value, McpError> {
        // v0.5 Settings>Permissions 逐 connector deny 實際攔截
        {
            let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            if store.db.permissions["connectors"][server].as_str() == Some("deny") {
                return Err(McpError { kind: "denied".into(),
                    message: format!("Connector「{}」在 Permissions 設定為 Deny，已阻擋", server),
                    hint: "到 Settings > Permissions 調整。".into() });
            }
        }
        let cfg = self.mcp.find(server)?;
        if cfg.oauth {
            if let Err(e) = self.mcp_oauth_refresh_if_needed(server) {
                return Err(McpError { kind: "oauth".into(),
                    message: format!("MCP OAuth token 更新失敗：{}", e),
                    hint: "到 Settings > Connectors 重新 OAuth 登入。".into() });
            }
        }
        if !cfg.enabled {
            return Err(McpError {
                kind: "disabled".into(),
                message: format!("MCP server「{}」未啟用", server),
                hint: "到 Skills/MCP 分頁啟用後再試。".into(),
            });
        }
        if background && !cfg.allow_background {
            return Err(McpError {
                kind: "background_denied".into(),
                message: format!("MCP server「{}」未開放背景排程使用", server),
                hint: "在 MCP 管理頁開啟「背景排程可用」才允許排程/子代理呼叫。".into(),
            });
        }
        let tools = self.mcp.tools(server, false)?;
        let tool_def = tools
            .iter()
            .find(|t| t["name"].as_str() == Some(tool))
            .cloned()
            .ok_or_else(|| McpError {
                kind: "not_found".into(),
                message: format!("server「{}」沒有工具「{}」", server, tool),
                hint: "先用 mcp_list 確認工具名，不要捏造。".into(),
            })?;
        let tool_permission = tool_def["permission"].as_str().unwrap_or("ask").to_string();
        // v0.7 Permissions connector=Ask 真跳卡（即使工具本身 allow；最嚴格者勝）
        let connector_perm = self.permission_of("connectors", server);
        let permission = if tool_permission == "deny" { "deny".to_string() }
            else if tool_permission == "ask" || connector_perm == "ask" { "ask".to_string() }
            else { tool_permission };
        match permission.as_str() {
            "deny" => {
                return Err(McpError {
                    kind: "denied".into(),
                    message: format!("工具 {}.{} 權限為 deny，已阻擋", server, tool),
                    hint: "到 MCP 管理頁調整該工具權限。".into(),
                })
            }
            "ask" => {
                if background {
                    return Err(McpError {
                        kind: "background_denied".into(),
                        message: format!(
                            "工具 {}.{} 需要核准，背景任務不能跳核准卡，已阻擋",
                            server, tool
                        ),
                        hint: "在主對話手動執行，或把該工具權限改為 allow（請評估風險）。".into(),
                    });
                }
                let scope = format!("mcp:{}.{}", server, tool);
                let args_preview: String =
                    arguments.to_string().chars().take(500).collect();
                let answer = self.ask_help_scoped(chat_id,
                    &format!("核准 MCP 工具 {}.{}？{}", server, tool,
                        if connector_perm == "ask" { "（Connector 設定為 Ask）" } else { "" }),
                    &format!("{}（{}）\n\n參數：{}",
                        tool_def["description"].as_str().unwrap_or(""),
                        if tool_def["readOnly"].as_bool().unwrap_or(false) { "唯讀" } else { "寫入類" },
                        args_preview),
                    None, Some((&scope, "")), "mcp");
                if answer != "allow" {
                    return Err(McpError {
                        kind: "denied".into(),
                        message: format!("使用者未核准 {}.{}，未執行", server, tool),
                        hint: "不要重試同一呼叫；先向使用者說明再決定下一步。".into(),
                    });
                }
            }
            _ => {}
        }
        // v0.9 injection 圍欄：MCP 回傳文字是外部資料
        let mut result = self.mcp.call_raw(&cfg, tool, arguments)?;
        if let Some(content) = result.get_mut("result")
            .and_then(|r| r.get_mut("content")).and_then(|c| c.as_array_mut()) {
            for block in content.iter_mut() {
                if block["type"].as_str() == Some("text") {
                    if let Some(t) = block["text"].as_str().map(|x| x.to_string()) {
                        block["text"] = json!(crate::v09::fence_external(
                            &format!("mcp:{}.{}", server, tool), "", &t));
                    }
                }
            }
        }
        Ok(result)
    }

    /// v0.8 MCP resources/prompts 閘門（v0.9 改 scoped 核准卡+歷史）：
    /// connector deny/ask + capability 權限
    pub fn mcp_capability_gated(self: &Arc<Self>, server:&str, op:&str, chat_id:&str, background:bool) -> Result<crate::mcp::ServerCfg, McpError> {
        {
            let store=self.store.lock().unwrap_or_else(|e| e.into_inner());
            if store.db.permissions["connectors"][server].as_str()==Some("deny") {
                return Err(McpError{kind:"denied".into(),message:format!("Connector「{}」在 Permissions 設定為 Deny，已阻擋",server),hint:"到 Settings > Permissions 調整。".into()});
            }
        }
        let cfg=self.mcp.find(server)?;
        if !cfg.enabled { return Err(McpError{kind:"disabled".into(),message:format!("MCP server「{}」未啟用",server),hint:"到 MCP 管理頁啟用後再試。".into()}); }
        let perm=self.mcp.check_capability(&cfg,op,background)?;
        let connector_perm=self.permission_of("connectors",server);
        if perm=="ask" || connector_perm=="ask" {
            if background { return Err(McpError{kind:"background_denied".into(),message:format!("{}.{} 需要核准，背景任務已阻擋",server,op),hint:"在主對話手動執行。".into()}); }
            let scope=format!("mcp:{}.{}",server,op);
            let answer=self.ask_help_scoped(chat_id,&format!("核准 MCP {}.{}？",server,op),
                "唯讀操作，但權限設定為 Ask。",None,Some((&scope,"")),"mcp");
            if answer!="allow" { return Err(McpError{kind:"denied".into(),message:format!("使用者未核准 {}.{}，未執行",server,op),hint:"不要重試同一呼叫。".into()}); }
        }
        Ok(cfg)
    }

    // ---------- web_search / web_fetch ----------
    /// per-site 權限（沿用瀏覽器權限模型）：deny 擋、ask 跳卡（背景擋）、
    /// 本機位址抓頁預設 ask（防 agent 掃本機服務），逐站 allow 才放行
    pub(super) fn web_permission_gate(&self, url: &str, chat_id: &str, background: bool)
        -> Result<(), String>
    {
        let cfg = browser::load_config(&self.home);
        let (host, site_perm) = browser::permission_for_url(&cfg, url);
        let websites_perm = if host.is_empty() { String::new() }
            else { self.permission_of("websites", &host) };
        let bp_visit = self.store.lock().unwrap_or_else(|e| e.into_inner()).db.config.browser_visit.clone();
        if site_perm == "deny" || websites_perm == "deny" || bp_visit == "deny" {
            return Err(format!("網站 {} 造訪權限為 deny，已阻擋抓頁/搜尋", host));
        }
        if site_perm == "allow" || websites_perm == "allow" {
            // 本機位址：browser 模型 allow，但 web_fetch 需逐站明示 allow
            if browser::is_local_host(&host) && websites_perm != "allow" && site_perm != "allow" {
                // permission_for_url 對 local 回 allow；此處攔下走 ask
            } else {
                return Ok(());
            }
        }
        // ask 路徑（新網域 / 全域 ask / 本機未明示 allow）
        if background {
            return Err(format!(
                "網站 {} 尚未授權（ask），背景任務不能跳核准卡，已阻擋（blocked：等你在主對話核准一次或到 Permissions 設 Allow）",
                host));
        }
        let answer = self.ask_help(chat_id,
            &format!("允許抓取 {}？", host),
            &format!("agent 想搜尋/抓取 {} 的內容（新網站首次造訪預設需要你同意）。\n\n{}",
                host, browser::url_for_log(url)),
            Some(vec!["允許這次", "以後都允許造訪這個網站（可在設定撤銷）", "拒絕"]));
        match answer.as_str() {
            "允許這次" => Ok(()),
            "以後都允許造訪這個網站（可在設定撤銷）" => {
                let _ = self.browser.set_permission(&host, Some("allow"));
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(obj) = store.db.permissions["websites"].as_object_mut() {
                    obj.insert(host.clone(), json!("allow"));
                }
                store.save();
                Ok(())
            }
            _ => Err(format!("使用者未允許抓取 {}，未執行。不要重試，先向使用者說明。", host)),
        }
    }

    /// elicitation 輸入卡（input method）；回 None=取消/逾時
    pub(super) fn ask_help_input(&self, chat_id: &str, title: &str, message: &str) -> Option<String> {
        let help_id = util::new_id("help");
        let (tx, rx) = std::sync::mpsc::channel::<String>();
        self.gated_waiters.lock().unwrap_or_else(|e| e.into_inner()).insert(help_id.clone(), tx);
        let help = json!({
            "id": help_id, "chatId": chat_id, "method": "input",
            "title": title, "message": message, "options": [],
            "ts": util::now_ms(), "scope": "", "source": "mcp-elicitation",
        });
        self.pending_helps.lock().unwrap_or_else(|e| e.into_inner()).insert(help_id.clone(), help.clone());
        self.persist_pending_helps();
        self.sync_desktop_pending();
        self.broadcast("*", json!({"type":"help","chatId":chat_id,"help":help}));
        self.desktop_notify(title, message, NotifyKind::Approval, true, "mcp-elicitation");
        let answer = rx.recv_timeout(Duration::from_secs(600)).ok();
        self.gated_waiters.lock().unwrap_or_else(|e| e.into_inner()).remove(&help_id);
        self.pending_helps.lock().unwrap_or_else(|e| e.into_inner()).remove(&help_id);
        self.persist_pending_helps();
        self.sync_desktop_pending();
        match answer.as_deref() {
            Some("deny") | Some("timeout") | None => None,
            Some(text) => Some(text.to_string()),
        }
    }

    pub(super) fn expand_vault_refs_gated(&self, s: &str) -> Result<String, String> {
        // 先找出用到的條目，ask 權限逐一核准（背景 MCP 連線也會跳卡；
        // 使用者不在時逾時拒絕，不默默放行）
        let names: Vec<String> = {
            let mut out = Vec::new();
            let mut rest = s;
            while let Some(pos) = rest.find("vault:") {
                let tail = &rest[pos + 6..];
                let name: String = tail.chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
                    .collect();
                if !name.is_empty() && !out.contains(&name) {
                    out.push(name);
                }
                rest = &tail[1.min(tail.len())..];
            }
            out
        };
        for name in &names {
            // v0.21：Network 連線密鑰（kind=network）只供內部簽章，
            // 禁止經 vault: 引用展開給 MCP/agent（即使知道條目名）
            let (permission, is_network) = {
                let vault = self.vault.lock().unwrap_or_else(|e| e.into_inner());
                match vault.as_ref() {
                    Some((_, data)) => (data.get(name).map(|e| e.permission.clone()),
                        data.get(name).map(|e| e.kind.as_str()) == Some("network")),
                    None => (None, false),
                }
            };
            if is_network {
                return Err(format!(
                    "條目「{}」是 Network 連線密鑰，只供內部簽章，不可引用展開", name));
            }
            match permission.as_deref() {
                Some("ask") => {
                    let scope = format!("vault:{}", name);
                    let answer = self.ask_help_scoped(
                        "",
                        &format!("核准使用憑證「{}」？", name),
                        &format!("有程序要使用加密庫條目「{}」（權限 Ask）。值不會顯示給 agent，只注入連線。", name),
                        None,
                        Some((&scope, "")),
                        "vault",
                    );
                    if answer != "allow" {
                        return Err(format!("使用者未核准使用憑證「{}」", name));
                    }
                }
                Some(_) => {}
                None => {
                    return Err(if crate::v12::vault_exists(&self.home) {
                        format!("憑證庫未解鎖或沒有條目「{}」（設定＞資料＞憑證庫）", name)
                    } else {
                        "憑證庫尚未建立（設定＞資料＞憑證庫建立後新增條目）".into()
                    });
                }
            }
        }
        let vault = self.vault.lock().unwrap_or_else(|e| e.into_inner());
        let data = vault.as_ref().map(|(_, d)| d);
        let (expanded, _used) = crate::v12::expand_vault_refs(s, data)?;
        Ok(expanded)
    }

    pub(super) fn vault_resolve(&self, reference: &str) -> Result<String, String> {
        if reference.trim().starts_with("vault:") || !reference.trim().starts_with('$') {
            return self.expand_vault_refs_gated(&format!("vault:{}", reference.trim().trim_start_matches("vault:")));
        }
        let vault = self.vault.lock().unwrap_or_else(|e| e.into_inner());
        let data = vault.as_ref().map(|(_, d)| d);
        crate::v12::resolve_credential_ref(reference, data).map(|(v, _)| v)
    }

    /// agent 工具的 space 閘門：deny 擋、ask 寫入跳卡（背景直接擋，不掛等）、讀放行
    pub(super) fn agent_space_gate(&self, path: &str, write: bool, background: bool) -> Result<(), String> {
        match self.permission_of("spaces", path).as_str() {
            "deny" => Err(format!("Space「{}」在 Permissions 設定為 Deny，已阻擋", path)),
            "ask" if write && background => Err(format!(
                "Space「{}」設定為 Ask，背景任務不能跳核准卡寫入，已阻擋",
                path
            )),
            _ => self.space_gate(path, write),
        }
    }

}
