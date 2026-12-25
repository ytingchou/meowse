//! app::approvals — 核准卡與權限閘門（ask_help / browser / MCP / vault 引用）。
//! 自 src/app.rs 機械式拆出（v0.23.1）：方法本體逐字搬移，
//! 私有方法改 pub(super) 供 app 子模組互呼，行為不變。

#[allow(unused_imports)]
use super::*;

mod browser_gate;
mod mcp_gate;

impl App {
    /// 跳「需要你幫忙」卡等使用者回覆（confirm 回 allow/deny；select 回選項文字；逾時/取消回 deny）
    pub(super) fn ask_help(&self, chat_id: &str, title: &str, message: &str, options: Option<Vec<&str>>) -> String {
        self.ask_help_scoped(chat_id, title, message, options, None, "meowse")
    }


/// Phase5：階段抽出（本體逐字搬移，行為不變）
fn ask_help_wait(&self, rx: std::sync::mpsc::Receiver<String>, help_id: &str, chat_id: &str, title: &str, message: &str, scope: Option<(&str, &str)>, source: &str) -> String {
        // v0.14 核准逾時提醒節奏：等 2 分鐘提醒一次、5 分鐘再提醒，
        // 10 分鐘逾時自動 deny（提醒走 interrupt 管道，免打擾仍送；
        // 環境變數可縮短供測試）
        let remind_ms: u64 = effects::env_var("MEOWSE_APPROVAL_REMIND_MS")
            .ok().and_then(|v| v.parse().ok()).unwrap_or(120_000);
        let timeout_ms: u64 = effects::env_var("MEOWSE_APPROVAL_TIMEOUT_MS")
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
        self.gated_waiters.lock_recover().remove(help_id);
        self.pending_helps.lock_recover().remove(help_id);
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
            let mut store = self.store.lock_recover();
            store.record_approval(title, message, decision, source,
                scope.map(|(k, _)| k).unwrap_or(""), chat_id);
            store.save();
        }
        if answer == "timeout" { "deny".into() } else { answer }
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
            let local_approval = self.store.lock_recover().db.config.local_approval;
            if !local_approval {
                let mut store = self.store.lock_recover();
                store.record_approval(title, message, "allow", "local-auto",
                    scope.map(|(k, _)| k).unwrap_or(""), chat_id);
                store.save();
                return "allow".into();
            }
        }
        if let Some((scope_key, _label)) = scope {
            let granted = self.store.lock_recover().has_always_allow(scope_key);
            if granted {
                let mut store = self.store.lock_recover();
                store.record_approval(title, message, "allow", "always-allow",
                    scope_key, chat_id);
                store.save();
                return "allow".into();
            }
        }
        let help_id = util::new_id("help");
        let (tx, rx) = std::sync::mpsc::channel::<String>();
        self.gated_waiters.lock_recover().insert(help_id.clone(), tx);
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
        self.pending_helps.lock_recover().insert(help_id.clone(), help.clone());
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
        self.ask_help_wait(rx, &help_id, chat_id, title, message, scope, source)
    }
    /// v0.14 核准提醒節奏（extension 卡）：2 分鐘、5 分鐘各提醒一次，
    /// 卡片已被回答就停；最多兩次不洗版（env 可縮短供測試）
    pub(super) fn spawn_approval_reminders(self: &Arc<Self>, help_id: &str, title: &str,
                                message: &str, chat_id: &str) {
        let app = self.clone();
        let (hid, title, message, chat_id) = (
            help_id.to_string(), title.to_string(),
            message.to_string(), chat_id.to_string());
        effects::spawn_thread(move || {
            let remind_ms: u64 = effects::env_var("MEOWSE_APPROVAL_REMIND_MS")
                .ok().and_then(|v| v.parse().ok()).unwrap_or(120_000);
            for round in 1..=2u32 {
                effects::pause(Duration::from_millis(
                    if round == 1 { remind_ms } else { remind_ms * 3 / 2 }));
                if !app.pending_helps.lock_recover().contains_key(&hid) {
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
        let mut store = self.store.lock_recover();
        store.record_approval(title, command, decision, source, scope, chat_id);
        store.save();
    }

    /// v0.7 Permissions 逐項權限讀取（connectors/websites/spaces/schedules）
    pub(super) fn permission_of(&self, group: &str, key: &str) -> String {
        self.store.lock_recover().db.permissions[group][key]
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
        let cfg = self.store.lock_recover().db.config.clone();
        json!({"visit": cfg.browser_visit, "download": cfg.browser_download,
               "upload": cfg.browser_upload, "credentialFill": cfg.browser_credential_fill})
    }

    /// v0.7 儲存 Settings>Browser 四權限（驗證值域；credentialFill 不接受 allow）
    pub(super) fn save_browser_permissions(&self, body: &Value) -> Result<(), String> {
        let pick = |keys: &[&str]| keys.iter().find_map(|k| body.get(*k).and_then(|v| v.as_str()));
        let nested = body.get("browserPermissions").cloned().unwrap_or(json!({}));
        let pick2 = |keys: &[&str]| pick(keys).or_else(||
            keys.iter().find_map(|k| nested.get(*k).and_then(|v| v.as_str())));
        let mut store = self.store.lock_recover();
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
        let bp_visit = self.store.lock_recover().db.config.browser_visit.clone();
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
                let mut store = self.store.lock_recover();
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
        self.gated_waiters.lock_recover().insert(help_id.clone(), tx);
        let help = json!({
            "id": help_id, "chatId": chat_id, "method": "input",
            "title": title, "message": message, "options": [],
            "ts": util::now_ms(), "scope": "", "source": "mcp-elicitation",
        });
        self.pending_helps.lock_recover().insert(help_id.clone(), help.clone());
        self.persist_pending_helps();
        self.sync_desktop_pending();
        self.broadcast("*", json!({"type":"help","chatId":chat_id,"help":help}));
        self.desktop_notify(title, message, NotifyKind::Approval, true, "mcp-elicitation");
        let answer = rx.recv_timeout(Duration::from_secs(600)).ok();
        self.gated_waiters.lock_recover().remove(&help_id);
        self.pending_helps.lock_recover().remove(&help_id);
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
                let vault = self.vault.lock_recover();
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
        let vault = self.vault.lock_recover();
        let data = vault.as_ref().map(|(_, d)| d);
        let (expanded, _used) = crate::v12::expand_vault_refs(s, data)?;
        Ok(expanded)
    }

    pub(super) fn vault_resolve(&self, reference: &str) -> Result<String, String> {
        if reference.trim().starts_with("vault:") || !reference.trim().starts_with('$') {
            return self.expand_vault_refs_gated(&format!("vault:{}", reference.trim().trim_start_matches("vault:")));
        }
        let vault = self.vault.lock_recover();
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
