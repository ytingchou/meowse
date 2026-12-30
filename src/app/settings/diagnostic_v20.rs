// Phase3 拆分：自 src/app/settings.rs 機械搬移，行為不變。
#[allow(unused_imports)]
use super::*;


impl App {

    pub(super) fn diagnostic_package(&self) -> Result<Value, String> {
        let (unread, sched_count, sched_missed, activity_kinds, identity_name) = {
            let store = self.store.lock_recover();
            let mut kinds: std::collections::BTreeMap<String, usize> = Default::default();
            for a in store.db.activity.iter().rev().take(200) {
                let k = a["kind"].as_str().unwrap_or("other").to_string();
                if k.contains("error") || k.contains("fail") || k == "network-in" {
                    *kinds.entry(k).or_default() += 1;
                }
            }
            (store.db.inbox.iter().filter(|i| !i.read).count(),
             store.db.schedules.len(),
             store.db.schedules.iter().map(|s| s.missed).sum::<i64>(),
             kinds,
             store.db.config.assistant_name.clone())
        };
        let _ = identity_name;
        let mcp_list = self.mcp.list_json();
        let mcp_servers: Vec<Value> = mcp_list["servers"].as_array()
            .map(|arr| arr.iter().map(|s| json!({
                "transport": s["transport"], "enabled": s["enabled"],
                "status": s["status"], "toolCount": s["toolCount"],
            })).collect()).unwrap_or_default();
        let raw = json!({
            "kind": "meowse-diagnostic", "version": 1,
            "generatedAt": util::now_ms(),
            "appVersion": VERSION, "demo": self.demo,
            "os": std::env::consts::OS, "arch": std::env::consts::ARCH,
            "home": self.home.display().to_string(),
            "pi": self.pi_info.lock_recover().to_json(),
            "modelsCount": self.models.lock_recover().len(),
            "modelsError": self.models_error.lock_recover().clone(),
            "extensions": {
                "approval": effects::path_exists(&(util::user_home().join(".pi/agent/extensions/meowse-approval.ts"))),
                "mcp": effects::path_exists(&(util::user_home().join(".pi/agent/extensions/meowse-mcp.ts"))),
                "browser": effects::path_exists(&(util::user_home().join(".pi/agent/extensions/meowse-browser.ts"))),
                "agentTools": effects::path_exists(&(util::user_home().join(".pi/agent/extensions/meowse-agent-tools.ts"))),
            },
            "mcpServers": mcp_servers,
            "browser": self.browser.doctor_json(),
            "sqlite": crate::v13::doctor_json(&self.home),
            "schedules": {"count": sched_count, "missedTotal": sched_missed},
            "unreadInbox": unread,
            "sseSubscribers": self.subs.lock_recover().iter()
                .filter(|(_, _, _, a)| a.load(std::sync::atomic::Ordering::SeqCst)).count(),
            "streamBuffers": self.streams.lock_recover().len(),
            "pendingApprovals": self.pending_helps.lock_recover().len(),
            "recentErrorKinds": activity_kinds,
            "vault": {"exists": crate::v12::vault_exists(&self.home),
                      "unlocked": self.vault.lock_recover().is_some()},
            "skills": {"count": self.list_skills().len(),
                       "enabled": self.list_skills().iter()
                           .filter(|s| s["enabled"].as_bool().unwrap_or(false)).count()},
        });
        let clean = crate::v20::sanitize_diagnostic(&raw, &self.home.display().to_string());
        crate::v20::package_scan_gate(&clean)?;
        let md = format!(
            "# Meowse 去敏診斷包\n\n- 版本：{}\n- 系統：{} / {}\n- DEMO 模式：{}\n- 模型數：{}\n- MCP 連接器：{} 個\n- 排程：{} 個（累計錯過 {} 次）\n- 未讀收件匣：{}\n- 憑證庫：{} / {}\n\n完整 JSON 見同包 diagnostic 欄位。本包不含密鑰、對話原文、記憶內容與個人資料；路徑已去敏、URL 已移除 query。\n",
            VERSION, std::env::consts::OS, std::env::consts::ARCH,
            if self.demo { "是" } else { "否" },
            clean["modelsCount"], mcp_servers.len(), sched_count, sched_missed, unread,
            if crate::v12::vault_exists(&self.home) { "已建立" } else { "未建立" },
            if self.vault.lock_recover().is_some() { "已解鎖" } else { "未解鎖" });
        Ok(json!({"ok": true, "diagnostic": clean, "markdown": md,
            "message": "去敏診斷包已產生（版本/doctor 摘要/最近錯誤類別；不含密鑰與對話原文）"}))
    }


    pub(super) fn settings_export(&self) -> Result<Value, String> {
        let cfg = self.store.lock_recover().db.config.clone();
        let cfg_value = serde_json::to_value(&cfg).unwrap_or(json!({}));
        let package = crate::v20::settings_export_filter(&cfg_value);
        crate::v20::package_scan_gate(&package)?;
        Ok(json!({"ok": true, "package": package,
            "message": "設定同步包已產生（外觀/身分/Feed/主動性/通知/瀏覽器權限/模型等；不含憑證、token、Network 身分與機器專屬路徑）"}))
    }



/// Phase5：階段抽出（本體逐字搬移，行為不變）
fn settings_import_basic(cfg: &mut Config, secs: &Value, sections: Option<&[String]>, applied: &mut Vec<String>) {
        let want = |names: &[&str]| match sections {
            None => true,
            Some(list) => list.iter().any(|s| names.contains(&s.as_str())),
        };
        let has = |name: &str| secs[name].is_object();
        if want(&["appearance"]) && has("appearance") {
            let s = &secs["appearance"];
            if let Some(v) = s["theme"].as_str() { cfg.theme = v.into(); }
            if let Some(v) = s["accent"].as_str() { cfg.accent = v.into(); }
            if let Some(v) = s["language"].as_str() {
                if ["zh-TW", "en"].contains(&v) { cfg.language = v.into(); }
            }
            if let Some(v) = s["autoScrollFollow"].as_bool() { cfg.auto_scroll_follow = v; }
            if let Some(v) = s["tabOrder"].as_array() {
                cfg.tab_order = v.iter().filter_map(|x| x.as_str().map(|t| t.to_string())).collect();
            }
            applied.push("appearance".into());
        }
        if want(&["identity"]) && has("identity") {
            let s = &secs["identity"];
            if let Some(v) = s["assistantName"].as_str() { if !v.is_empty() { cfg.assistant_name = v.into(); } }
            if let Some(v) = s["assistantEmoji"].as_str() { if !v.is_empty() { cfg.assistant_emoji = v.into(); } }
            if let Some(v) = s["personality"].as_str() { cfg.personality = v.into(); }
            if s["avatar"].is_object() {
                if let Ok(av) = crate::store::Store::sanitize_avatar(&s["avatar"]) {
                    cfg.avatar = av;
                }
            }
            applied.push("identity".into());
        }
        if want(&["feed"]) && has("feed") {
            if let Some(v) = secs["feed"]["feedPrompt"].as_str() { cfg.feed_prompt = v.into(); }
            applied.push("feed".into());
        }
        if want(&["proactive"]) && has("proactive") {
            let s = &secs["proactive"];
            if let Some(v) = s["proactiveEnabled"].as_bool() { cfg.proactive_enabled = v; }
            if let Some(v) = s["proactiveFrequency"].as_str() { cfg.proactive_frequency = v.into(); }
            if let Some(v) = s["proactiveTopics"].as_str() { cfg.proactive_topics = v.into(); }
            if let Some(v) = s["quietHours"].as_str() { cfg.quiet_hours = v.into(); }
            applied.push("proactive".into());
        }
        if want(&["notifications"]) && has("notifications") {
            let s = &secs["notifications"];
            if let Some(v) = s["notifications"].as_bool() { cfg.notifications = v; }
            if let Some(v) = s["permissionNotifications"].as_bool() { cfg.permission_notifications = v; }
            if let Some(obj) = s["notifyCategories"].as_object() {
                for (k, v) in obj {
                    if let Some(b) = v.as_bool() { cfg.notify_categories.insert(k.clone(), b); }
                }
            }
            applied.push("notifications".into());
        }
}

    /// v0.21 設定匯入逐區段：sections=None（請求未帶欄位）= 全部套用
    /// （舊版相容）；Some([]) = 明確不套用任何段（UI 全不勾選時不再
    /// 誤變成全部匯入）；Some([...]) = 只套用所列段，未知段名直接 Err
    /// 不靜默忽略。回傳 applied/skipped 供 UI 逐段呈現結果。
    pub(super) fn settings_import(&self, package: &Value, sections: Option<&[String]>)
        -> Result<Value, String> {
        if package["kind"].as_str() != Some("meowse-settings") {
            return Err("不是 Meowse 設定同步包（kind 應為 meowse-settings）".into());
        }
        crate::v20::package_scan_gate(package)?;
        // v0.20.1 段名統一：canonical = 匯出段名
        // appearance/identity/feed/proactive/notifications/models/locale/permissions；
        // 舊包 browser/model 視為 permissions/models+locale 的別名相容。
        const KNOWN: [&str; 10] = ["appearance", "identity", "feed", "proactive",
            "notifications", "models", "locale", "permissions", "browser", "model"];
        if let Some(list) = sections {
            let unknown: Vec<&str> = list.iter().map(|s| s.as_str())
                .filter(|s| !KNOWN.contains(s)).collect();
            if !unknown.is_empty() {
                return Err(format!("未知設定區段「{}」（可用：{}）",
                    unknown.join("、"),
                    "appearance/identity/feed/proactive/notifications/models/locale/permissions"));
            }
        }
        let want = |names: &[&str]| match sections {
            None => true,
            Some(list) => list.iter().any(|s| names.contains(&s.as_str())),
        };
        let secs = &package["sections"];
        let has = |name: &str| secs[name].is_object();
        let mut applied: Vec<String> = Vec::new();
        let mut store = self.store.lock_recover();
        let cfg = &mut store.db.config;
        Self::settings_import_basic(cfg, secs, sections, &mut applied);
        if want(&["models", "model"]) && (has("models") || has("model")) {
            let s = if has("models") { &secs["models"] } else { &secs["model"] };
            if let Some(v) = s["deepPattern"].as_str() { cfg.deep_pattern = v.into(); }
            if let Some(v) = s["fastPattern"].as_str() { cfg.fast_pattern = v.into(); }
            if let Some(v) = s["thinking"].as_str() { cfg.thinking = v.into(); }
            applied.push("models".into());
        }
        if want(&["locale", "model"]) && (has("locale") || has("model")) {
            let s = if has("locale") { &secs["locale"] } else { &secs["model"] };
            if let Some(v) = s["timezoneName"].as_str() {
                if crate::v11::valid_zone(v) {
                    cfg.timezone_name = v.into();
                    cfg.timezone_offset_minutes = crate::v11::offset_at(v, util::now_ms()).0;
                }
            }
            applied.push("locale".into());
        }
        if want(&["permissions", "browser", "model"])
            && (has("permissions") || has("browser") || has("model")) {
            // permissions 段含 localApproval + browser*；舊 browser/model 段相容
            let mut merged = serde_json::Map::new();
            for name in ["model", "browser", "permissions"] {
                if let Some(obj) = secs[name].as_object() {
                    for (k, v) in obj { merged.insert(k.clone(), v.clone()); }
                }
            }
            let s = Value::Object(merged);
            let valid = |v: Option<&str>| v.filter(|x| ["allow", "ask", "deny"].contains(x)).map(|x| x.to_string());
            if let Some(v) = valid(s["browserVisit"].as_str()) { cfg.browser_visit = v; }
            if let Some(v) = valid(s["browserDownload"].as_str()) { cfg.browser_download = v; }
            if let Some(v) = valid(s["browserUpload"].as_str()) { cfg.browser_upload = v; }
            if let Some(v) = s["browserCredentialFill"].as_str()
                .filter(|x| ["ask", "deny"].contains(x)) {
                cfg.browser_credential_fill = v.into();
            }
            if let Some(v) = s["localApproval"].as_bool() { cfg.local_approval = v; }
            applied.push("permissions".into());
        }
        // 逐區段結果：請求了但包內沒有/未請求的段都列 skipped，UI 可逐段呈現
        let canonical = ["appearance", "identity", "feed", "proactive",
            "notifications", "models", "locale", "permissions"];
        let skipped: Vec<&str> = canonical.iter().copied()
            .filter(|name| !applied.iter().any(|a| a == name)).collect();
        if applied.iter().any(|a| a == "identity") { store.sync_identity_file(); }
        store.log_activity("settings", &format!("匯入設定同步包（{}）",
            if applied.is_empty() { "未套用任何區段".to_string() } else { applied.join("、") }));
        store.save();
        drop(store);
        self.broadcast("*", json!({"type": "config"}));
        self.broadcast_identity();
        Ok(json!({"ok": true, "appliedSections": applied, "skippedSections": skipped,
            "requestedSections": sections.map(|l| json!(l)).unwrap_or(json!(null)),
            "message": if applied.is_empty() {
                "未套用任何設定區段（sections 為空或包內無對應區段），現有設定未變更"
            } else {
                "設定已匯入並即時生效（模型/時區於下一回合對話套用）"
            }}))
    }


    pub(in crate::app) fn handle_v20_api(self: &Arc<Self>, req: &Request, seg: &[&str]) -> Option<Response> {
        if let Some(r) = self.handle_v20_api_a(req, seg) { return Some(r); }
        if let Some(r) = self.handle_v20_api_b(req, seg) { return Some(r); }
        if let Some(r) = self.handle_v20_api_c(req, seg) { return Some(r); }
        if let Some(r) = self.handle_v20_api_d(req, seg) { return Some(r); }
        if let Some(r) = self.handle_v20_api_e(req, seg) { return Some(r); }
        None
    }

    /// Phase5：handle_v20_api 分組 1/5（arm 逐字搬移，順序不變）
    fn handle_v20_api_a(self: &Arc<Self>, req: &Request, seg: &[&str]) -> Option<Response> {
        let body = req.json();
        let m = req.method.as_str();
        let err = |msg: &str| Response::json(400, &json!({"ok":false,"error":msg}));
        let ok = |v: Value| Response::json(200, &v);
        let wrap = |r: Result<Value, String>| match r {
            Ok(v) => ok(v),
            Err(e) => err(&e),
        };
        match (m, seg) {
            ("POST", ["api", "skills", "reload"]) => Some(ok(self.reload_skills())),
            ("GET", ["api", "v20", "templates"]) => Some(ok(json!({
                "ok": true, "spaces": Self::space_template_meta(),
                "bots": Self::bot_template_presets().iter().map(|b| json!({
                    "key": b["key"], "name": b["name"], "emoji": b["emoji"],
                    "accent": b["accent"], "tagline": b["tagline"],
                    "persona": b["persona"], "samplePrompts": b["samplePrompts"],
                    "skillCount": b["skills"].as_array().map(|a| a.len()).unwrap_or(0),
                    "scheduleCount": b["schedules"].as_array().map(|a| a.len()).unwrap_or(0),
                    "schedules": b["schedules"],
                })).collect::<Vec<_>>(),
                "schedules": Self::schedule_template_meta(),
            }))),
            ("POST", ["api", "v20", "spaces", "create"]) => Some(wrap(
                self.create_space_template(body["template"].as_str().unwrap_or(""),
                                           body["name"].as_str().unwrap_or("")))),
            ("POST", ["api", "v20", "spaces", "export"]) => Some(wrap(
                self.space_package_export(body["path"].as_str().unwrap_or(""),
                                          body["includeRecords"].as_bool().unwrap_or(false)))),
            ("POST", ["api", "v20", "spaces", "preview"]) => Some(wrap(
                Self::space_package_preview(&body["package"]).map(|mut v| { v["ok"] = json!(true); v }))),
            ("POST", ["api", "v20", "spaces", "import"]) => Some(wrap(
                self.space_package_import(&body["package"], body["name"].as_str().unwrap_or("")))),
            ("POST", ["api", "v20", "spaces", "customize"]) => Some(wrap(
                self.customize_space(body["path"].as_str().unwrap_or(""),
                    body["title"].as_str(), body["subtitle"].as_str(), body["accent"].as_str()))),
            ("POST", ["api", "v20", "connector", "export"]) => Some(wrap(
                self.connector_export(body["name"].as_str().unwrap_or("")))),
            ("POST", ["api", "v20", "connector", "preview"]) => Some(wrap(
                crate::v20::connector_import_preview(&body["package"])
                    .map(|mut v| { v["ok"] = json!(true); v }))),
            ("POST", ["api", "v20", "connector", "import"]) => Some(wrap(
                self.connector_import(&body["package"], &body["credentials"],
                    body["name"].as_str().unwrap_or(""),
                    body["overwrite"].as_bool().unwrap_or(false),
                    body["enable"].as_bool().unwrap_or(false),
                    body["test"].as_bool().unwrap_or(false)))),
            ("POST", ["api", "v20", "bot", "export"]) => Some(wrap(
                self.bot_package_export(body["includeSkills"].as_bool().unwrap_or(true),
                                        body["includeSchedules"].as_bool().unwrap_or(true)))),
            ("POST", ["api", "v20", "bot", "preview"]) => Some(wrap(
                crate::v20::bot_package_validate(&body["package"])
                    .map(|mut v| { v["ok"] = json!(true); v }))),
            ("POST", ["api", "v20", "bot", "import"]) => Some(wrap(
                self.bot_package_import(&body["package"],
                    body["applyPersona"].as_bool().unwrap_or(false),
                    body["overwriteSkills"].as_bool().unwrap_or(false)))),
            _ => None,
        }
    }

    /// Phase5：handle_v20_api 分組 2/5（arm 逐字搬移，順序不變）
    fn handle_v20_api_b(self: &Arc<Self>, req: &Request, seg: &[&str]) -> Option<Response> {
        let body = req.json();
        let m = req.method.as_str();
        let err = |msg: &str| Response::json(400, &json!({"ok":false,"error":msg}));
        let ok = |v: Value| Response::json(200, &v);
        let wrap = |r: Result<Value, String>| match r {
            Ok(v) => ok(v),
            Err(e) => err(&e),
        };
        match (m, seg) {
            ("POST", ["api", "v20", "bot", "apply-template"]) => Some({
                let key = body["key"].as_str().unwrap_or("");
                match Self::bot_template_presets().into_iter()
                    .find(|b| b["key"].as_str() == Some(key)) {
                    Some(preset) => {
                        let package = json!({"kind": "meowse-bot", "version": 1,
                            "persona": preset["persona"], "skills": preset["skills"],
                            "schedules": preset["schedules"]});
                        wrap(self.bot_package_import(&package,
                            body["applyPersona"].as_bool().unwrap_or(true), false))
                    }
                    None => err("未知 Bot 範本"),
                }
            }),
            ("GET", ["api", "v20", "schedule-templates"]) => Some(ok(json!({
                "ok": true, "templates": Self::schedule_template_meta()}))),
            ("POST", ["api", "v20", "schedule-templates", "apply"]) => Some(wrap(
                self.apply_schedule_template(body["key"].as_str().unwrap_or(""),
                    body["name"].as_str().unwrap_or(""),
                    body["expr"].as_str().unwrap_or("")))),
            ("GET", ["api", "v20", "diagnostic"]) => Some(wrap(self.diagnostic_package())),
            ("GET", ["api", "v20", "settings", "export"]) => Some(wrap(self.settings_export())),
            _ => None,
        }
    }

    /// Phase5：handle_v20_api 分組 3/5（arm 逐字搬移，順序不變）
    fn handle_v20_api_c(self: &Arc<Self>, req: &Request, seg: &[&str]) -> Option<Response> {
        let body = req.json();
        let m = req.method.as_str();
        let err = |msg: &str| Response::json(400, &json!({"ok":false,"error":msg}));
        let ok = |v: Value| Response::json(200, &v);
        let wrap = |r: Result<Value, String>| match r {
            Ok(v) => ok(v),
            Err(e) => err(&e),
        };
        match (m, seg) {
            ("POST", ["api", "v20", "settings", "preview"]) => self.handle_v20_api_c_arm1(req, seg),
            ("POST", ["api", "v20", "settings", "import"]) => Some({
                // v0.21：區分「未帶 sections」（全部）與「sections: []」（不套用）
                let sections: Option<Vec<String>> = body.get("sections").map(|v| {
                    v.as_array().map(|a| a.iter()
                        .filter_map(|x| x.as_str().map(|s| s.to_string())).collect())
                        .unwrap_or_default()
                });
                wrap(self.settings_import(&body["package"], sections.as_deref()))
            }),
            _ => None,
        }
    }

    /// Phase5：handle_v20_api_c arm 抽出（本體逐字搬移）
    fn handle_v20_api_c_arm1(self: &Arc<Self>, req: &Request, _seg: &[&str]) -> Option<Response> {
        let body = req.json();
        let err = |msg: &str| Response::json(400, &json!({"ok":false,"error":msg}));
        let ok = |v: Value| Response::json(200, &v);
        Some({
                let pkg = &body["package"];
                if pkg["kind"].as_str() != Some("meowse-settings") {
                    err("不是 Meowse 設定同步包")
                } else if let Err(e) = crate::v20::package_scan_gate(pkg) {
                    // 預覽也不回顯疑似密鑰內容
                    err(&e)
                } else {
                    // v0.21 逐區段預覽：canonical 順序 + 標籤 + 欄位數，
                    // UI 可逐段勾選後把 sections 陣列送 import；
                    // sections/detail 維持舊形狀相容。
                    let labels = [("appearance", "外觀"), ("identity", "身分"),
                        ("feed", "Feed"), ("proactive", "主動性"),
                        ("notifications", "通知"), ("models", "模型"),
                        ("locale", "時區"), ("permissions", "權限")];
                    let available: Vec<Value> = labels.iter().map(|(name, label)| {
                        let present = pkg["sections"][name].is_object()
                            || (*name == "models" && pkg["sections"]["model"].is_object())
                            || (*name == "locale" && pkg["sections"]["model"].is_object())
                            || (*name == "permissions" && (pkg["sections"]["browser"].is_object()
                                || pkg["sections"]["model"].is_object()));
                        json!({"name": name, "label": label, "present": present,
                            "fieldCount": pkg["sections"][name].as_object()
                                .map(|o| o.len()).unwrap_or(0)})
                    }).collect();
                    let sections: Vec<String> = pkg["sections"].as_object()
                        .map(|o| o.keys().cloned().collect()).unwrap_or_default();
                    ok(json!({"ok": true, "sections": sections,
                        "availableSections": available, "detail": pkg["sections"],
                        "note": "匯入時 sections 帶所選區段陣列；空陣列=不套用任何段，不帶欄位=全部套用"}))
                }
            })
    }

    /// Phase5：handle_v20_api 分組 4/5（arm 逐字搬移，順序不變）
    fn handle_v20_api_d(self: &Arc<Self>, req: &Request, seg: &[&str]) -> Option<Response> {
        let body = req.json();
        let m = req.method.as_str();
        let err = |msg: &str| Response::json(400, &json!({"ok":false,"error":msg}));
        let ok = |v: Value| Response::json(200, &v);
        let wrap = |r: Result<Value, String>| match r {
            Ok(v) => ok(v),
            Err(e) => err(&e),
        };
        match (m, seg) {
            ("POST", ["api", "v20", "share", "network"]) => Some({
                // v0.22.4：分享包也受「先問我」規則管（先前此路由繞過，
                // 只靠 UI 確認框）；UI 確認後帶 approved=true。
                let conn_id = body["connectionId"].as_str().unwrap_or("");
                let conn = {
                    let store = self.store.lock_recover();
                    store.db.connections.iter().find(|c| c["id"].as_str() == Some(conn_id)).cloned()
                };
                let pkg_text = json!({"kind": "meowse-share",
                    "package": body["package"]}).to_string();
                let gate = match &conn {
                    Some(c) => crate::app::network::auto::send_gate(c,
                        "share-package", &pkg_text,
                        body["approved"].as_bool() == Some(true)),
                    None => Err("找不到連線".into()),
                };
                if let Err(e) = gate {
                    err(&e)
                } else {
                    wrap(self.share_package_network(conn_id, &body["package"],
                        body["label"].as_str().unwrap_or("分享包"),
                        body["clientMsgId"].as_str().unwrap_or("")))
                }
            }),
            ("GET", ["api", "v20", "share", "pending"]) => Some(ok(json!({
                "ok": true, "pending": self.pending_shares()}))),
            ("POST", ["api", "v20", "share", "pending", "get"]) => self.handle_v20_api_d_arm1(req, seg),
            _ => None,
        }
    }

    /// Phase5：handle_v20_api_d arm 抽出（本體逐字搬移）
    fn handle_v20_api_d_arm1(self: &Arc<Self>, req: &Request, _seg: &[&str]) -> Option<Response> {
        let body = req.json();
        let err = |msg: &str| Response::json(400, &json!({"ok":false,"error":msg}));
        let ok = |v: Value| Response::json(200, &v);
        Some({
                let id = body["id"].as_str().unwrap_or("");
                let safe: String = id.chars()
                    .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect();
                if safe.is_empty() || safe != id {
                    return Some(err("待匯入分享包 id 不合法"));
                }
                let path = self.home.join(format!("workspace/library/imports/{}.json", safe));
                match effects::read_string(&path)
                    .ok().and_then(|c| serde_json::from_str::<Value>(&c).ok()) {
                    Some(v) if v["package"].is_object()
                        && v["package"]["kind"].as_str()
                            .map(|k| k.starts_with("meowse-")).unwrap_or(false) => {
                        ok(json!({"ok": true, "label": v["label"],
                            "from": v["from"], "package": v["package"],
                            "packageKind": v["package"]["kind"],
                            "packageName": v["package"]["name"].as_str()
                                .or_else(|| v["package"]["persona"]["name"].as_str())
                                .unwrap_or("")}))
                    }
                    Some(_) => err("這個待匯入分享包內容不完整（package 缺失），請丟棄後請對方重傳"),
                    None => err("找不到待匯入分享包"),
                }
            })
    }

    /// Phase5：handle_v20_api 分組 5/5（arm 逐字搬移，順序不變）
    fn handle_v20_api_e(self: &Arc<Self>, req: &Request, seg: &[&str]) -> Option<Response> {
        let body = req.json();
        let m = req.method.as_str();
        let err = |msg: &str| Response::json(400, &json!({"ok":false,"error":msg}));
        let ok = |v: Value| Response::json(200, &v);
        match (m, seg) {
            ("POST", ["api", "v20", "share", "pending", "delete"]) => Some({
                let id = body["id"].as_str().unwrap_or("");
                let safe: String = id.chars()
                    .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect();
                if safe.is_empty() || safe != id {
                    return Some(err("待匯入分享包 id 不合法"));
                }
                let path = self.home.join(format!("workspace/library/imports/{}.json", safe));
                match effects::delete_file(&path) {
                    Ok(()) => ok(json!({"ok": true})),
                    Err(_) => err("找不到待匯入分享包（可能已刪除）"),
                }
            }),
            _ => None,
        }
    }

}


pub(in crate::app) fn schedule_template(name: &str) -> Option<(&'static str, &'static str, &'static str, &'static str, &'static str, &'static str, &'static str)> {
    schedule_templates().into_iter().find(|t| t.0 == name)
        .map(|(_, title, prompt, kind, expr, target, mode, cat)| (title, prompt, kind, expr, target, mode, cat))
}
