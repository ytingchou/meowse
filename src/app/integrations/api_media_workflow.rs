// Phase3 拆分：自 src/app/integrations.rs 機械搬移，行為不變。
#[allow(unused_imports)]
use super::*;


// ============================ v0.12 收尾版 ============================

impl App {

    /// v12 settings / security / mcp oauth / telegram（Phase2 自 handle_v12_api 抽出，arm 本體逐字搬移）
    pub(super) fn api_v12_settings(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        if let Some(r) = self.api_v12_settings_a(ctx) { return Some(r); }
        if let Some(r) = self.api_v12_settings_b(ctx) { return Some(r); }
        None
    }

    /// Phase5：api_v12_settings 分組 1/2（arm 逐字搬移，順序不變）
    fn api_v12_settings_a(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let ok = api_ok;
        match (ctx.req.method.as_str(), ctx.seg) {
            ("GET", ["api", "v12", "settings"]) => Some({
                let settings = crate::v12::load_v12_settings(&self.home);
                ok(json!({"ok": true, "settings": settings,
                    "vault": self.vault_status_json(),
                    "ttsEngines": crate::v12::detect_tts_engines().iter().map(|e| json!({
                        "name": e.name, "available": e.available, "detail": e.detail})).collect::<Vec<_>>(),
                    "imageModels": crate::v12::image_capable_models(&self.models.lock_recover()),
                    "keychainBackend": crate::v12::keychain_backend(),
                    "ffmpeg": crate::v12::ffmpeg_path("").map(|p| p.display().to_string()),
                    "contrastAudit": crate::v12::theme_contrast_audit(),
                }))
            }),
            ("PUT", ["api", "v12", "settings"]) | ("POST", ["api", "v12", "settings"]) => self.api_v12_settings_a_arm1(ctx),
            ("GET", ["api", "v12", "security", "status"]) => Some(ok(json!({
                "ok": true, "locked": *self.idle_locked.lock_recover(),
                "vaultExists": crate::v12::vault_exists(&self.home),
            }))),
            _ => None,
        }
    }

    /// Phase5：api_v12_settings_a arm 抽出（本體逐字搬移）
    fn api_v12_settings_a_arm1(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let body = &ctx.body;
        let err = api_err;
        let ok = api_ok;
        Some({
                let mut settings = crate::v12::load_v12_settings(&self.home);
                if let Some(v) = body.get("telegram") {
                    if let Ok(t) = serde_json::from_value(v.clone()) {
                        let last = settings.telegram.last_update_id;
                        settings.telegram = t;
                        settings.telegram.last_update_id = last;
                    }
                }
                if let Some(v) = body.get("media") {
                    if let Ok(t) = serde_json::from_value(v.clone()) { settings.media = t; }
                }
                if let Some(v) = body.get("budget") {
                    if let Ok(t) = serde_json::from_value(v.clone()) { settings.budget = t; }
                }
                if let Some(v) = body.get("security") {
                    if let Ok(t) = serde_json::from_value(v.clone()) { settings.security = t; }
                }
                if let Some(v) = body["scheduleConcurrency"].as_u64() {
                    settings.schedule_concurrency = (v as usize).clamp(1, 16);
                }
                if let Some(v) = body["trashRetentionDays"].as_u64() {
                    settings.trash_retention_days = v;
                }
                match crate::v12::save_v12_settings(&self.home, &settings) {
                    Ok(()) => {
                        self.telegram_ensure_thread();
                        ok(json!({"ok": true, "settings": settings}))
                    }
                    Err(e) => err(&e),
                }
            })
    }

    /// Phase5：api_v12_settings 分組 2/2（arm 逐字搬移，順序不變）
    fn api_v12_settings_b(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let body = &ctx.body;
        let err = api_err;
        let ok = api_ok;
        match (ctx.req.method.as_str(), ctx.seg) {
            ("POST", ["api", "v12", "security", "unlock"]) => Some({
                let pass = body["passphrase"].as_str().unwrap_or("");
                match crate::v12::vault_unlock(&self.home, pass) {
                    Ok(data) => {
                        *self.vault.lock_recover() = Some((pass.to_string(), data));
                        *self.idle_locked.lock_recover() = false;
                        *self.last_activity_at.lock_recover() = util::now_ms();
                        let migration = self.migrate_network_secrets();
                        ok(json!({"ok": true, "networkSecretMigration": migration,
                            "autoUnlock": crate::v12::auto_unlock_status_json(&self.home, true),
                            "message": "已解鎖"}))
                    }
                    Err(e) => err(&e),
                }
            }),
            ("POST", ["api", "v12", "security", "rotate-token"]) => Some({
                let new_token = util::random_token();
                *self.token_override.lock_recover() = Some(new_token.clone());
                *self.token_created_at.lock_recover() = util::now_ms();
                ok(json!({"ok": true, "token": new_token,
                    "message": "token 已輪替，舊 token 立即失效；此頁面已更新，Pi extension 下次啟動 session 時取得新 token"}))
            }),
            ("POST", ["api", "v12", "mcp", "oauth", "start"]) => Some({
                let server = body["server"].as_str().unwrap_or("").to_string();
                match self.mcp_oauth_start(&server) {
                    Ok(v) => ok(v),
                    Err(e) => err(&e),
                }
            }),
            ("GET", ["api", "v12", "mcp", "oauth", "status"]) => Some({
                let pending = self.oauth_pending.lock_recover().clone();
                ok(json!({"ok": true, "pending": pending}))
            }),
            ("POST", ["api", "v12", "telegram", "test"]) => Some({
                match self.telegram_ready() {
                    Some((settings, credential)) => {
                        match crate::v12::telegram_call(&settings.telegram, &credential, "getMe", &json!({}), 15) {
                            Ok(v) => ok(json!({"ok": true,
                                "bot": v["result"]["username"],
                                "message": format!("Telegram bot 連通：@{}", v["result"]["username"].as_str().unwrap_or("?"))})),
                            Err(e) => err(&e),
                        }
                    }
                    None => err("Telegram 未啟用、未設定白名單 chat id，或憑證庫未解鎖/條目不存在（誠實停用中）"),
                }
            }),
            _ => None,
        }
    }


    /// v12 vault（Phase2 自 handle_v12_api 抽出，arm 本體逐字搬移）
    pub(super) fn api_v12_vault(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        if let Some(r) = self.api_v12_vault_a(ctx) { return Some(r); }
        if let Some(r) = self.api_v12_vault_b(ctx) { return Some(r); }
        None
    }

    /// Phase5：api_v12_vault 分組 1/2（arm 逐字搬移，順序不變）
    fn api_v12_vault_a(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let body = &ctx.body;
        let err = api_err;
        let ok = api_ok;
        match (ctx.req.method.as_str(), ctx.seg) {
            ("GET", ["api", "v12", "vault"]) => Some(ok(self.vault_status_json())),
            ("POST", ["api", "v12", "vault", "create"]) => Some({
                let pass = body["passphrase"].as_str().unwrap_or("");
                match crate::v12::vault_create(&self.home, pass) {
                    Ok(data) => {
                        *self.vault.lock_recover() = Some((pass.to_string(), data));
                        let migration = self.migrate_network_secrets();
                        ok(json!({"ok": true, "networkSecretMigration": migration,
                            "autoUnlock": crate::v12::auto_unlock_status_json(&self.home, true),
                            "message": "憑證庫已建立並解鎖。主密碼遺失無法還原，請妥善保管。"}))
                    }
                    Err(e) => err(&e),
                }
            }),
            ("POST", ["api", "v12", "vault", "unlock"]) => Some({
                let pass = body["passphrase"].as_str().unwrap_or("");
                match crate::v12::vault_unlock(&self.home, pass) {
                    Ok(data) => {
                        *self.vault.lock_recover() = Some((pass.to_string(), data));
                        *self.idle_locked.lock_recover() = false;
                        let migration = self.migrate_network_secrets();
                        ok(json!({"ok": true, "networkSecretMigration": migration,
                            "autoUnlock": crate::v12::auto_unlock_status_json(&self.home, true),
                            "message": "憑證庫已解鎖"}))
                    }
                    Err(e) => err(&e),
                }
            }),
            ("POST", ["api", "v12", "vault", "lock"]) => Some({
                *self.vault.lock_recover() = None;
                ok(json!({"ok": true, "message": "憑證庫已鎖定（記憶體明文已清除）"}))
            }),
            ("POST", ["api", "v12", "vault", "entries"]) => Some(self.api_vault_entry_upsert(body)),
            ("DELETE", ["api", "v12", "vault", "entries", name]) => self.api_v12_vault_a_arm1(ctx, name),
            _ => None,
        }
    }

    /// Phase5：api_v12_vault_a arm 抽出（本體逐字搬移）
    fn api_v12_vault_a_arm1(self: &Arc<Self>, _ctx: &ApiCtx, name: &&str) -> Option<Response> {
        let err = api_err;
        let ok = api_ok;
        Some({
                let mut vault = self.vault.lock_recover();
                // v0.21：Network 連線密鑰條目不可在此單獨刪（會讓連線失效
                // 且對方不知情）；請到設定＞連線刪除連線，條目會同步清。
                if vault.as_ref().and_then(|(_, d)| d.get(name))
                    .map(|e| e.kind.as_str()) == Some("network") {
                    return Some(err("這是 Network 連線密鑰條目，請到設定＞連線刪除該連線（條目會同步清除）"));
                }
                let Some((pass, data)) = vault.as_mut() else {
                    return Some(err("憑證庫未解鎖"));
                };
                if !data.remove(name) {
                    return Some(err("找不到條目"));
                }
                let pass = pass.clone();
                let data_clone = data.clone();
                drop(vault);
                match crate::v12::vault_save(&self.home, &pass, &data_clone) {
                    Ok(()) => ok(json!({"ok": true, "message": format!("條目 {} 已刪除", name)})),
                    Err(e) => err(&e),
                }
            })
    }

    /// Phase5：api_v12_vault 分組 2/2（arm 逐字搬移，順序不變）
    fn api_v12_vault_b(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let body = &ctx.body;
        let err = api_err;
        let ok = api_ok;
        match (ctx.req.method.as_str(), ctx.seg) {
            ("POST", ["api", "v12", "vault", "keychain"]) => Some({
                // enable=true 啟用（需已解鎖）；enable=false 停用（不需解鎖）；
                // decline=true 只記「先不要」，之後不再主動詢問
                let unlocked = self.vault.lock_recover().is_some();
                if body["decline"].as_bool().unwrap_or(false) {
                    crate::v12::auto_unlock_decline(&self.home);
                    ok(json!({"ok": true, "message": "好，之後不再主動詢問；想啟用時到設定＞資料按「記住這台裝置自動解鎖」即可",
                        "autoUnlock": crate::v12::auto_unlock_status_json(&self.home, unlocked)}))
                } else if body["enable"].as_bool().unwrap_or(false) {
                    let pass = self.vault.lock_recover().as_ref().map(|(p, _)| p.clone());
                    match pass {
                        Some(pass) => match crate::v12::auto_unlock_enable(&self.home, &pass) {
                            Ok(msg) => ok(json!({"ok": true, "message": msg,
                                "autoUnlock": crate::v12::auto_unlock_status_json(&self.home, true)})),
                            Err(e) => err(&e),
                        },
                        None => err("先輸入主密碼解鎖憑證庫，才能啟用自動解鎖（要保存的就是這組主密碼）"),
                    }
                } else {
                    match crate::v12::auto_unlock_disable(&self.home) {
                        Ok(msg) => ok(json!({"ok": true,
                            "message": format!("{}。之後每次重開 Meowse 都要手動輸入主密碼；想恢復自動解鎖隨時可在這裡再啟用。", msg),
                            "autoUnlock": crate::v12::auto_unlock_status_json(&self.home, unlocked)})),
                        Err(e) => err(&e),
                    }
                }
            }),
            ("POST", ["api", "v12", "vault", "change-passphrase"]) => Some({
                let new_pass = body["newPassphrase"].as_str().unwrap_or("");
                if new_pass.chars().count() < 8 {
                    return Some(err("新主密碼至少 8 個字元"));
                }
                let mut vault = self.vault.lock_recover();
                let Some((pass, data)) = vault.as_mut() else {
                    return Some(err("憑證庫未解鎖"));
                };
                let data_clone = data.clone();
                match crate::v12::vault_save(&self.home, new_pass, &data_clone) {
                    Ok(()) => {
                        *pass = new_pass.to_string();
                        drop(vault);
                        // 已啟用自動解鎖就同步刷新保存條目，
                        // 不留舊密碼害下次重開自動解鎖失效
                        let message = match crate::v12::auto_unlock_refresh(&self.home, new_pass) {
                            Some(Ok(_)) => "主密碼已變更，自動解鎖保存的密碼也已同步更新，下次重開照樣免輸入".to_string(),
                            Some(Err(e)) => format!("主密碼已變更，但自動解鎖保存更新失敗：{}（下次重開請手動輸入新主密碼，再按重新啟用修復）", e),
                            None => "主密碼已變更".to_string(),
                        };
                        ok(json!({"ok": true, "message": message,
                            "autoUnlock": crate::v12::auto_unlock_status_json(&self.home, true)}))
                    }
                    Err(e) => err(&e),
                }
            }),
            _ => None,
        }
    }


    /// v12 workflows / media / library / budget / desktop（Phase2 自 handle_v12_api 抽出，arm 本體逐字搬移）
    pub(super) fn api_v12_media(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        if let Some(r) = self.api_v12_media_a(ctx) { return Some(r); }
        if let Some(r) = self.api_v12_media_b(ctx) { return Some(r); }
        if let Some(r) = self.api_v12_media_c(ctx) { return Some(r); }
        if let Some(r) = self.api_v12_media_d(ctx) { return Some(r); }
        None
    }

    /// Phase5：api_v12_media 分組 1/4（arm 逐字搬移，順序不變）
    fn api_v12_media_a(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let body = &ctx.body;
        let err = api_err;
        let ok = api_ok;
        match (ctx.req.method.as_str(), ctx.seg) {
            ("GET", ["api", "v12", "workflows"]) => Some({
                let store = crate::v12::load_workflows(&self.home);
                ok(json!({"ok": true, "defs": store.defs, "runs": store.runs}))
            }),
            ("POST", ["api", "v12", "workflows"]) => Some({
                match self.workflow_save(&body) {
                    Ok(v) => ok(v),
                    Err(e) => err(&e),
                }
            }),
            ("DELETE", ["api", "v12", "workflows", id]) => Some({
                let mut store = crate::v12::load_workflows(&self.home);
                store.defs.retain(|d| &d.id != id);
                match crate::v12::save_workflows(&self.home, &store) {
                    Ok(()) => ok(json!({"ok": true})),
                    Err(e) => err(&e),
                }
            }),
            ("POST", ["api", "v12", "workflows", id, "run"]) => Some({
                let chat_id = body["chatId"].as_str().unwrap_or("");
                match self.workflow_run_start(id, chat_id) {
                    Ok(run_id) => ok(json!({"ok": true, "runId": run_id,
                        "message": "workflow 已在背景執行，狀態見 Activity > Workflows"})),
                    Err(e) => err(&e),
                }
            }),
            ("POST", ["api", "v12", "workflow-runs", id, "stop"]) => Some({
                let mut store = crate::v12::load_workflows(&self.home);
                if let Some(r) = store.runs.iter_mut().find(|r| &r.id == id) {
                    r.status = "stopped".into();
                    r.finished_at = Some(util::now_ms());
                }
                match crate::v12::save_workflows(&self.home, &store) {
                    Ok(()) => ok(json!({"ok": true, "message": "已標記停止（執行中的步驟完成後不再續跑）"})),
                    Err(e) => err(&e),
                }
            }),
            ("POST", ["api", "v12", "media", "image"]) => Some({
                let prompt = body["prompt"].as_str().unwrap_or("");
                match self.media_image_generate(prompt, body["size"].as_str().unwrap_or(""), "") {
                    Ok(v) => ok(v),
                    Err(e) => err(&e),
                }
            }),
            _ => None,
        }
    }

    /// Phase5：api_v12_media 分組 2/4（arm 逐字搬移，順序不變）
    fn api_v12_media_b(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let body = &ctx.body;
        let err = api_err;
        let ok = api_ok;
        match (ctx.req.method.as_str(), ctx.seg) {
            ("POST", ["api", "v12", "media", "tts"]) => Some({
                let text = body["text"].as_str().unwrap_or("");
                let settings = crate::v12::load_v12_settings(&self.home);
                match crate::v12::tts_synthesize_wav(text, &settings.media.tts_engine,
                    &settings.media.tts_voice, settings.media.tts_rate) {
                    Ok(wav) => {
                        let rel = format!("workspace/library/voice/tts-{}.wav", util::now_ms());
                        let path = self.home.join(&rel);
                        match util::atomic_write(&path, &wav) {
                            Ok(()) => ok(json!({"ok": true, "path": rel, "bytes": wav.len(),
                                "message": "本地 TTS 合成完成，音檔進 Library"})),
                            Err(e) => err(&e.to_string()),
                        }
                    }
                    Err(e) => err(&e),
                }
            }),
            ("POST", ["api", "v12", "media", "podcast"]) => Some({
                let title = body["title"].as_str().unwrap_or("Podcast");
                let script = body["script"].as_str().unwrap_or("");
                match self.podcast_create(title, script) {
                    Ok(v) => ok(v),
                    Err(e) => err(&e),
                }
            }),
            ("POST", ["api", "v12", "media", "video-frames"]) => Some({
                let rel = body["path"].as_str().unwrap_or("");
                match self.video_frames(rel, body["count"].as_u64().unwrap_or(6) as usize) {
                    Ok(v) => ok(v),
                    Err(e) => err(&e),
                }
            }),
            ("PATCH", ["api", "goals", id, "log", index]) => Some({
                let idx: usize = index.parse().unwrap_or(usize::MAX);
                let mut store = self.store.lock_recover();
                match store.db.goals.iter_mut().find(|g| &g.id == id) {
                    Some(g) if idx < g.logs.len() => {
                        if let Some(text) = body["text"].as_str() {
                            g.logs[idx]["text"] = json!(text);
                            g.logs[idx]["editedAt"] = json!(util::now_ms());
                        }
                        store.save();
                        ok(json!({"ok": true}))
                    }
                    Some(_) => err("日誌索引超出範圍"),
                    None => err("找不到目標"),
                }
            }),
            _ => None,
        }
    }

    /// Phase5：api_v12_media 分組 3/4（arm 逐字搬移，順序不變）
    fn api_v12_media_c(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let body = &ctx.body;
        let err = api_err;
        let ok = api_ok;
        match (ctx.req.method.as_str(), ctx.seg) {
            ("DELETE", ["api", "goals", id, "log", index]) => Some({
                let idx: usize = index.parse().unwrap_or(usize::MAX);
                let mut store = self.store.lock_recover();
                match store.db.goals.iter_mut().find(|g| &g.id == id) {
                    Some(g) if idx < g.logs.len() => {
                        g.logs.remove(idx);
                        store.save();
                        ok(json!({"ok": true}))
                    }
                    Some(_) => err("日誌索引超出範圍"),
                    None => err("找不到目標"),
                }
            }),
            ("POST", ["api", "v12", "library", "rename"]) => Some({
                match self.library_rename(body["path"].as_str().unwrap_or(""),
                    body["newName"].as_str().unwrap_or("")) {
                    Ok(v) => ok(v),
                    Err(e) => err(&e),
                }
            }),
            ("GET", ["api", "v12", "library", "usage"]) => Some(ok(self.library_usage())),
            ("POST", ["api", "v12", "library", "preview"]) => Some({
                match self.library_preview(body["path"].as_str().unwrap_or("")) {
                    Ok(v) => ok(v),
                    Err(e) => err(&e),
                }
            }),
            ("POST", ["api", "v12", "library", "unzip"]) => Some({
                match self.library_unzip(body["path"].as_str().unwrap_or("")) {
                    Ok(v) => ok(v),
                    Err(e) => err(&e),
                }
            }),
            ("POST", ["api", "v12", "import", "chat-zip"]) => Some({
                match self.import_chat_zip(&body) {
                    Ok(v) => ok(v),
                    Err(e) => err(&e),
                }
            }),
            ("GET", ["api", "v12", "budget"]) => Some({
                let settings = crate::v12::load_v12_settings(&self.home);
                let (usage_days, offset) = {
                    let store = self.store.lock_recover();
                    (store.db.usage_days.clone(), store.db.config.timezone_offset_minutes)
                };
                let today = util::date_key(util::now_ms(), offset);
                ok(crate::v12::budget_status(&usage_days, &settings.budget, &today))
            }),
            ("POST", ["api", "v12", "desktop", "screenshot"]) => Some({
                match self.desktop_screenshot() {
                    Ok(v) => ok(v),
                    Err(e) => err(&e),
                }
            }),
            _ => None,
        }
    }

    /// Phase5：api_v12_media 分組 4/4（arm 逐字搬移，順序不變）
    fn api_v12_media_d(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let err = api_err;
        let ok = api_ok;
        match (ctx.req.method.as_str(), ctx.seg) {
            ("GET", ["api", "v12", "desktop", "windows"]) => Some({
                // B6：5 秒快取，唯讀 GET 不每次 spawn powershell/wmctrl
                use std::sync::{Mutex as StdMutex, OnceLock};
                static CACHE: OnceLock<StdMutex<Option<(i64, Value)>>> = OnceLock::new();
                let cache = CACHE.get_or_init(|| StdMutex::new(None));
                let now = util::now_ms();
                let cached = cache.lock_recover().clone()
                    .filter(|(ts, _)| now - ts < 5_000).map(|(_, v)| v);
                if let Some(v) = cached {
                    return Some(ok(v));
                }
                let Some((cmd, args)) = crate::v12::window_list_command() else {
                    return Some(err("找不到視窗列舉工具（Linux 需 wmctrl 或 xdotool）"));
                };
                match crate::v12::run_capture(&cmd, &args, None) {
                    Ok(out) => {
                        let windows: Vec<String> = out.lines().map(|l| l.trim().to_string())
                            .filter(|l| !l.is_empty()).collect();
                        let v = json!({"ok": true, "cachedMs": 5000, "windows": windows});
                        *cache.lock_recover() = Some((now, v.clone()));
                        ok(v)
                    }
                    Err(e) => err(&e),
                }
            }),
            _ => None,
        }
    }


    pub(super) fn vault_status_json(&self) -> Value {
        let vault = self.vault.lock_recover();
        json!({
            "ok": true,
            "exists": crate::v12::vault_exists(&self.home),
            "unlocked": vault.is_some(),
            "entries": vault.as_ref().map(|(_, d)| d.masked_list()).unwrap_or_default(),
            "keychainBackend": crate::v12::keychain_backend(),
            "autoUnlock": crate::v12::auto_unlock_status_json(&self.home, vault.is_some()),
            "note": "條目值永不回傳明文；引用方式 vault:名稱（MCP env/header、Telegram、ntfy、媒體生成）",
        })
    }


    pub(in crate::app) fn workflow_save(&self, body: &Value) -> Result<Value, String> {
        let mut def: crate::v12::WorkflowDef = serde_json::from_value(body.clone())
            .map_err(|e| format!("workflow 定義格式錯誤：{}", e))?;
        if def.id.is_empty() {
            def.id = util::new_id("wf");
            def.created_at = util::now_ms();
        }
        def.updated_at = util::now_ms();
        crate::v12::validate_workflow(&def)?;
        let mut store = crate::v12::load_workflows(&self.home);
        if let Some(existing) = store.defs.iter_mut().find(|d| d.id == def.id) {
            def.created_at = existing.created_at;
            *existing = def.clone();
        } else {
            store.defs.insert(0, def.clone());
        }
        crate::v12::save_workflows(&self.home, &store)?;
        Ok(json!({"ok": true, "workflow": def}))
    }


    // ---------- MCP OAuth 流程 ----------
    pub(super) fn mcp_oauth_start(self: &Arc<Self>, server: &str) -> Result<Value, String> {
        let cfg = self.mcp.find(server).map_err(|e| e.message)?;
        if cfg.url.trim().is_empty() {
            return Err("OAuth 只適用 HTTP MCP server（stdio 不需要）".into());
        }
        if self.vault.lock_recover().is_none() {
            return Err("先建立並解鎖憑證庫（OAuth token 存加密庫）".into());
        }
        let meta = crate::v12::discover_oauth(&cfg.url, 15)?;
        let (verifier, challenge) = crate::v12::pkce_pair()?;
        let state = crate::v12::oauth_state()?;
        let (redirect_uri, rx) = crate::v12::start_oauth_callback(state.clone())?;
        let client_id = if !cfg.oauth_client_id.trim().is_empty() {
            cfg.oauth_client_id.clone()
        } else {
            crate::v12::register_client(&meta, &redirect_uri, 15)?
        };
        let scope = if !cfg.oauth_scope.trim().is_empty() {
            cfg.oauth_scope.clone()
        } else {
            meta.scopes_supported.join(" ")
        };
        let auth_url = crate::v12::authorization_url(
            &meta, &client_id, &redirect_uri, &state, &challenge, &scope, &cfg.url);
        self.oauth_pending.lock_recover()
            .insert(server.to_string(), "等待瀏覽器登入回呼".into());
        let app = self.clone();
        let server_name = server.to_string();
        effects::spawn_thread(move || {
            let result = (|| -> Result<String, String> {
                let code = rx.recv_timeout(Duration::from_secs(300))
                    .map_err(|_| "OAuth 登入逾時（5 分鐘）".to_string())??;
                let mut tokens = crate::v12::exchange_code(
                    &meta, &client_id, &code, &redirect_uri, &verifier, &cfg.url, 15)?;
                tokens.client_id = client_id.clone();
                tokens.token_endpoint = meta.token_endpoint.clone();
                tokens.resource = cfg.url.clone();
                app.vault_store_oauth(&server_name, &tokens)?;
                app.mcp.invalidate();
                Ok(format!("MCP server「{}」OAuth 登入完成，token 已存加密庫", server_name))
            })();
            let message = match &result {
                Ok(m) => m.clone(),
                Err(e) => format!("OAuth 失敗：{}", e),
            };
            // B3：完成/失敗/逾時即清除 pending（結果已進 Inbox/Activity/通知），
            // GET status 不再永遠顯示舊 pending/結果
            app.oauth_pending.lock_recover().remove(&server_name);
            let mut store = app.store.lock_recover();
            store.db.inbox.insert(0, InboxItem {
                id: util::new_id("inbox"), title: "MCP OAuth".into(),
                body: message.clone(), source: "mcp-oauth".into(),
                read: false, ts: util::now_ms(),
            });
            store.log_activity("mcp", &message);
            store.save();
            drop(store);
            app.broadcast("*", json!({"type":"inbox"}));
            app.desktop_notify("MCP OAuth", &message, NotifyKind::Info, false, "mcp-oauth");
        });
        Ok(json!({"ok": true, "authorizationUrl": auth_url,
            "message": "請在瀏覽器開啟授權連結完成登入；完成後 token 自動存入加密庫（5 分鐘內）"}))
    }


    pub(super) fn vault_store_oauth(&self, server: &str, tokens: &crate::v12::OAuthTokens) -> Result<(), String> {
        let mut vault = self.vault.lock_recover();
        let (pass, data) = vault.as_mut().ok_or("憑證庫未解鎖")?;
        data.upsert(&format!("oauth-{}", server), "oauth", &tokens.to_vault_value(), "allow")?;
        let pass = pass.clone();
        let data_clone = data.clone();
        drop(vault);
        crate::v12::vault_save(&self.home, &pass, &data_clone)
    }


    /// OAuth token 到期自動 refresh（MCP 連線前呼叫）
    pub(in crate::app) fn mcp_oauth_refresh_if_needed(&self, server: &str) -> Result<(), String> {
        let name = format!("oauth-{}", server);
        let raw = {
            let vault = self.vault.lock_recover();
            vault.as_ref().and_then(|(_, d)| d.get(&name)).map(|e| e.value.clone())
        };
        let Some(raw) = raw else { return Ok(()) };
        let Some(tokens) = crate::v12::OAuthTokens::from_vault_value(&raw) else {
            return Ok(());
        };
        if !tokens.expired(util::now_ms()) {
            return Ok(());
        }
        let fresh = crate::v12::refresh_tokens(&tokens, 15)?;
        self.vault_store_oauth(server, &fresh)?;
        self.mcp.invalidate();
        Ok(())
    }


    // ---------- 媒體 ----------
    pub(in crate::app) fn media_image_generate(&self, prompt: &str, size: &str, chat_id: &str) -> Result<Value, String> {
        if prompt.trim().is_empty() {
            return Err("meowse_image_generate 需要 prompt".into());
        }
        let settings = crate::v12::load_v12_settings(&self.home);
        let image_models = crate::v12::image_capable_models(&self.models.lock_recover());
        if settings.media.image_endpoint.trim().is_empty() {
            return Err(format!(
                "圖片生成不可用：Pi provider 無標準圖片生成 API{}。請在 設定＞一般 > 媒體生成設定 OpenAI 相容 endpoint + 模型 + 憑證引用後再試，不假裝已生成。",
                if image_models.is_empty() {
                    "，且目前模型清單沒有圖片模型".to_string()
                } else {
                    format!("（模型清單有圖片模型 {}，但 Pi RPC 無圖片生成通道）", image_models.join("、"))
                }
            ));
        }
        let credential = if settings.media.image_credential_ref.trim().is_empty() {
            String::new()
        } else {
            self.vault_resolve(&settings.media.image_credential_ref)?
        };
        let bytes = crate::v12::generate_image(&settings.media, &credential, prompt, size, 120)?;
        let rel = format!("workspace/library/media/image-{}.png", util::now_ms());
        util::atomic_write(&self.home.join(&rel), &bytes).map_err(|e| e.to_string())?;
        if !chat_id.is_empty() {
            let mut store = self.store.lock_recover();
            if let Some(chat) = store.db.chats.iter_mut().find(|c| c.id == chat_id) {
                chat.messages.push(Msg {
                    id: util::new_id("msg"), role: "system".into(),
                    text: format!("圖片已生成：{}", rel), ts: util::now_ms(),
                    card: Some(json!({"type":"document","path":rel,"title":"生成圖片",
                        "format":"png","prompt":prompt})),
                    ..Default::default()
                });
                chat.updated_at = util::now_ms();
            }
            store.save();
            drop(store);
            self.broadcast(chat_id, json!({"type":"reload","chatId":chat_id}));
        }
        Ok(json!({"ok": true, "path": rel, "bytes": bytes.len(),
            "message": format!("圖片已生成進 Library：{}", rel)}))
    }


    pub(in crate::app) fn podcast_create(&self, title: &str, script: &str) -> Result<Value, String> {
        if script.trim().is_empty() {
            return Err("meowse_podcast_create 需要 script（腳本文字）".into());
        }
        let settings = crate::v12::load_v12_settings(&self.home);
        let segments = crate::v12::podcast_segments(script, 300);
        if segments.is_empty() {
            return Err("腳本切不出可朗讀段落".into());
        }
        let mut parts: Vec<Vec<u8>> = Vec::new();
        for segment in &segments {
            parts.push(crate::v12::tts_synthesize_wav(
                segment, &settings.media.tts_engine,
                &settings.media.tts_voice, settings.media.tts_rate)?);
        }
        let wav = crate::v12::wav_concat(&parts)?;
        let rel = format!("workspace/library/podcast/{}-{}.wav",
            util::now_ms(), slugify(title));
        util::atomic_write(&self.home.join(&rel), &wav).map_err(|e| e.to_string())?;
        // 腳本同步存 Library + Feed 帖（本地發布；公開 feed 需雲端託管，明說不做）
        let script_rel = format!("workspace/library/podcast/{}-{}.md",
            util::now_ms(), slugify(title));
        let _ = util::atomic_write(&self.home.join(&script_rel),
            format!("# {}\n\n{}", title, script).as_bytes());
        let mut store = self.store.lock_recover();
        store.db.feed.insert(0, FeedItem {
            id: util::new_id("feed"), title: format!("🎙 {}", title),
            body: format!("Podcast 音檔已產生：{}\n腳本：{}\n（本地發布進 Library/Feed；公開 podcast feed 需雲端託管，Meowse 不假裝已上架）", rel, script_rel),
            source: "podcast".into(), ts: util::now_ms(),
            category: "Podcast".into(), kicker: "音訊".into(),
            why: "你要求產生的 podcast".into(), ..Default::default()
        });
        store.log_activity("podcast", &format!("Podcast「{}」產生 {} 段", title, segments.len()));
        store.save();
        Ok(json!({"ok": true, "path": rel, "scriptPath": script_rel,
            "segments": segments.len(), "bytes": wav.len(),
            "message": format!("Podcast 已產生：{}（{} 段本地 TTS 串接）", rel, segments.len())}))
    }


    pub(super) fn video_frames(&self, rel: &str, count: usize) -> Result<Value, String> {
        if !rel.starts_with("workspace/library/") || rel.contains("..") {
            return Err("只能抽 Library 內影片的幀".into());
        }
        let settings = crate::v11::load_v11_settings(&self.home);
        let ffmpeg = crate::v12::ffmpeg_path(&settings.voice.ffmpeg_path)
            .ok_or("找不到 ffmpeg（影片抽幀需要；安裝 ffmpeg 或在語音設定填路徑）。未抽幀，影片仍可當檔案引用。")?;
        let video = self.home.join(rel);
        if !video.is_file() {
            return Err(format!("找不到影片 {}", rel));
        }
        let out_rel = format!("workspace/library/video-frames/{}", util::now_ms());
        let frames = crate::v12::extract_video_frames(
            &ffmpeg, &video, &self.home.join(&out_rel), count)?;
        let rels: Vec<String> = frames.iter()
            .map(|f| f.strip_prefix(&self.home).unwrap_or(f).display().to_string())
            .collect();
        Ok(json!({"ok": true, "frames": rels,
            "message": format!("已抽 {} 張幀進 Library，agent 可用圖片附件路徑讀取", rels.len())}))
    }


    pub(in crate::app) fn desktop_screenshot(&self) -> Result<Value, String> {
        let rel = format!("workspace/library/screenshots/desktop-{}.png", util::now_ms());
        let path = self.home.join(&rel);
        if let Some(parent) = path.parent() {
            effects::ensure_dir_all(parent).map_err(|e| e.to_string())?;
        }
        #[allow(unused_mut)]
        let (cmd, mut args) = crate::v12::desktop_screenshot_command()
            .ok_or("找不到截圖工具（Linux 需 gnome-screenshot/scrot/grim 任一）")?;
        #[cfg(windows)]
        {
            effects::env_set_var("MEOWSE_SHOT_PATH", &path);
        }
        #[cfg(not(windows))]
        {
            args.push(path.display().to_string());
        }
        crate::v12::run_capture(&cmd, &args, None)?;
        if !path.is_file() {
            return Err("截圖工具執行完但檔案不存在（Wayland 可能需授權）".into());
        }
        Ok(json!({"ok": true, "path": rel, "message": format!("桌面截圖已存 Library：{}", rel)}))
    }


    // ---------- Library ----------
    pub(super) fn library_rename(&self, rel: &str, new_name: &str) -> Result<Value, String> {
        if !(rel.starts_with("workspace/library/") || rel.starts_with("workspace/spaces/"))
            || rel.contains("..")
        {
            return Err("只能改名 Library/Spaces 內檔案".into());
        }
        let safe = crate::v09::sanitize_attachment_name(new_name);
        if safe.is_empty() || safe.contains('/') {
            return Err("新檔名不合法".into());
        }
        let src = self.home.join(rel);
        if !src.is_file() {
            return Err(format!("找不到檔案 {}", rel));
        }
        let dest = src.parent().unwrap().join(&safe);
        if effects::path_exists(&(dest)) {
            return Err(format!("目標已存在：{}", safe));
        }
        effects::move_path(&src, &dest).map_err(|e| e.to_string())?;
        let new_rel = dest.strip_prefix(&self.home).unwrap_or(&dest).display().to_string();
        // 釘選清單同步
        let mut store = self.store.lock_recover();
        for pinned in store.db.pinned_files.iter_mut() {
            if pinned == rel {
                *pinned = new_rel.clone();
            }
        }
        store.save();
        Ok(json!({"ok": true, "path": new_rel, "message": format!("已改名為 {}", safe)}))
    }

}


impl App {
    /// Phase3 深度攤平：vault entries upsert arm 本體抽出。
    fn api_vault_entry_upsert(&self, body: &Value) -> Response {
        let err = api_err;
        let ok = api_ok;
        let name = body["name"].as_str().unwrap_or("");
        let kind = body["kind"].as_str().unwrap_or("generic");
        let value = body["value"].as_str().unwrap_or("");
        let permission = body["permission"].as_str().unwrap_or("ask");
        let mut vault = self.vault.lock_recover();
        match vault.as_mut() {
            Some((pass, data)) => match data.upsert(name, kind, value, permission) {
                Ok(entry) => {
                    let pass = pass.clone();
                    let data_clone = data.clone();
                    drop(vault);
                    match crate::v12::vault_save(&self.home, &pass, &data_clone) {
                        Ok(()) => ok(json!({"ok": true, "entry": {
                            "name": entry.name, "kind": entry.kind,
                            "masked": crate::v12::mask_value(&entry.value),
                            "permission": entry.permission,
                            "ref": format!("vault:{}", entry.name),
                        }})),
                        Err(e) => err(&e),
                    }
                }
                Err(e) => err(&e),
            },
            None => err("憑證庫未解鎖"),
        }
    }
}