//! app::api_v11 — v11 settings / cert / backup 路由（Phase2 自 handle_api 按領域抽出）。
//! arm pattern 與本體逐字搬移，僅以 Some(...) 包裝回傳、
//! `return X` 改 `return Some(X)`；未命中回 None 由 handle_api 續派。

#[allow(unused_imports)]
use super::*;
use super::api::{api_err, api_ok, ApiCtx};

impl App {
    /// v11 路由（第 1 組）（Phase2 自 handle_api 抽出，arm 本體逐字搬移）
    pub(super) fn api_v11_1(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        if let Some(r) = self.api_v11_1_a(ctx) { return Some(r); }
        if let Some(r) = self.api_v11_1_b(ctx) { return Some(r); }
        if let Some(r) = self.api_v11_1_c(ctx) { return Some(r); }
        None
    }

    /// Phase5：api_v11_1 分組 1/3（arm 逐字搬移，順序不變）
    fn api_v11_1_a(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let ok = api_ok;
        match (ctx.req.method.as_str(), ctx.seg) {
            ("GET", ["api", "v11", "settings"]) => Some({
                let settings = crate::v11::load_v11_settings(&self.home);
                ok(json!({
                    "ok": true,
                    "settings": serde_json::to_value(&settings).unwrap_or(json!({})),
                    "lan": self.lan_status_json(),
                    "voice": crate::v11::voice_status_json(&self.home, &settings.voice),
                    "backupPassphraseSet": self.backup_passphrase.lock_recover().is_some(),
                }))
            }),
            _ => None,
        }
    }

    /// Phase5：api_v11_1 分組 2/3（arm 逐字搬移，順序不變）
    fn api_v11_1_b(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        match (ctx.req.method.as_str(), ctx.seg) {
            ("PUT", ["api", "v11", "settings"]) | ("POST", ["api", "v11", "settings"]) => self.api_v11_1_b_arm1(ctx),
            _ => None,
        }
    }

    /// Phase5：api_v11_1_b arm 抽出（本體逐字搬移）
    fn api_v11_1_b_arm1(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let body = &ctx.body;
        let err = api_err;
        let ok = api_ok;
        Some({
                let mut settings = crate::v11::load_v11_settings(&self.home);
                if let Some(n) = body.get("ntfy") {
                    if let Some(v) = n["enabled"].as_bool() { settings.ntfy.enabled = v; }
                    if let Some(v) = n["server"].as_str() { settings.ntfy.server = v.trim().into(); }
                    if let Some(v) = n["topic"].as_str() {
                        let topic = v.trim().to_string();
                        if !topic.is_empty() && !crate::v11::valid_ntfy_topic(&topic) {
                            return Some( err("ntfy topic 格式不合法（英數/-/_，1-64 字；topic 等同密碼，建議用產生按鈕）"));
                        }
                        settings.ntfy.topic = topic;
                    }
                    if let Some(v) = n["events"].as_array() {
                        settings.ntfy.events = v.iter()
                            .filter_map(|x| x.as_str().map(|t| t.to_string()))
                            .filter(|e| ["approval", "schedule", "patrol"].contains(&e.as_str()))
                            .collect();
                    }
                    if let Some(v) = n["quietBypassApproval"].as_bool() {
                        settings.ntfy.quiet_bypass_approval = v;
                    }
                    if let Some(v) = n["authEnv"].as_str() { settings.ntfy.auth_env = v.trim().into(); }
                }
                let mut lan_changed = false;
                if let Some(l) = body.get("lan") {
                    if let Some(v) = l["enabled"].as_bool() {
                        if v != settings.lan.enabled { lan_changed = true; }
                        settings.lan.enabled = v;
                    }
                    if let Some(v) = l["port"].as_u64() {
                        if v == 0 || v > 65535 { return Some( err("區網埠需為 1-65535")); }
                        if v as u16 != settings.lan.port { lan_changed = true; }
                        settings.lan.port = v as u16;
                    }
                    if let Some(v) = l["useTls"].as_bool() {
                        if v != settings.lan.use_tls { lan_changed = true; }
                        settings.lan.use_tls = v;
                    }
                }
                if let Some(b) = body.get("backup") {
                    if let Some(v) = b["autoEnabled"].as_bool() { settings.backup.auto_enabled = v; }
                    if let Some(v) = b["intervalHours"].as_i64() {
                        settings.backup.interval_hours = v.clamp(1, 24 * 30);
                    }
                    if let Some(v) = b["keep"].as_u64() {
                        settings.backup.keep = (v as usize).clamp(1, 100);
                    }
                }
                if let Some(v) = body.get("voice") {
                    if let Some(x) = v["whisperPath"].as_str() { settings.voice.whisper_path = x.trim().into(); }
                    if let Some(x) = v["modelPath"].as_str() { settings.voice.model_path = x.trim().into(); }
                    if let Some(x) = v["ffmpegPath"].as_str() { settings.voice.ffmpeg_path = x.trim().into(); }
                    if let Some(x) = v["language"].as_str() { settings.voice.language = x.trim().into(); }
                }
                if let Err(e) = crate::v11::save_v11_settings(&self.home, &settings) {
                    return Some( err(&e));
                }
                let mut lan_note = String::new();
                if lan_changed {
                    self.stop_lan_server();
                    if settings.lan.enabled {
                        match self.start_lan_server() {
                            Ok(_) => lan_note = "區網存取已開啟".into(),
                            Err(e) => return Some( err(&format!("設定已存，但區網啟動失敗：{}", e))),
                        }
                    } else {
                        lan_note = "區網存取已關閉（裝置 token 同時失效）".into();
                    }
                }
                ok(json!({
                    "ok": true,
                    "settings": serde_json::to_value(&settings).unwrap_or(json!({})),
                    "lan": self.lan_status_json(),
                    "voice": crate::v11::voice_status_json(&self.home, &settings.voice),
                    "message": if lan_note.is_empty() { "已儲存".into() } else { lan_note },
                }))
            })
    }

    /// Phase5：api_v11_1 分組 3/3（arm 逐字搬移，順序不變）
    fn api_v11_1_c(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let body = &ctx.body;
        let err = api_err;
        let ok = api_ok;
        match (ctx.req.method.as_str(), ctx.seg) {
            ("POST", ["api", "v11", "ntfy", "topic"]) => Some({
                match crate::v11::generate_ntfy_topic() {
                    Ok(topic) => ok(json!({"ok": true, "topic": topic})),
                    Err(e) => err(&e),
                }
            }),
            ("POST", ["api", "v11", "ntfy", "test"]) => self.api_v11_1_c_arm1(ctx),
            ("POST", ["api", "v11", "lan", "tokens"]) => Some({
                let name = body["name"].as_str().unwrap_or("");
                match crate::v11::create_lan_token(&self.home, name) {
                    Ok((id, plain)) => {
                        let mut store = self.store.lock_recover();
                        store.log_activity("lan", &format!("建立區網裝置 token「{}」", name));
                        store.save();
                        ok(json!({"ok": true, "id": id, "token": plain,
                            "note": "明文只顯示這一次，請貼到手機瀏覽器網址 ?token=<redacted> 之後加到主畫面；遺失就撤銷重建。"}))
                    }
                    Err(e) => err(&e),
                }
            }),
            _ => None,
        }
    }

    /// Phase5：api_v11_1_c arm 抽出（本體逐字搬移）
    fn api_v11_1_c_arm1(self: &Arc<Self>, _ctx: &ApiCtx) -> Option<Response> {
        let err = api_err;
        let ok = api_ok;
        Some({
                let settings = crate::v11::load_v11_settings(&self.home);
                // 測試訊息不受免打擾/事件開關擋（使用者主動按的），但 topic/server 必填
                match crate::v11::ntfy_publish(
                    &settings.ntfy,
                    "Meowse 測試通知",
                    "ntfy 設定成功。之後核准/排程/巡邏通知會送到這個 topic。",
                    3,
                    "cat",
                ) {
                    Ok(msg) => {
                        let mut s2 = crate::v11::load_v11_settings(&self.home);
                        s2.ntfy.last_status = msg.clone();
                        s2.ntfy.last_sent_at = util::now_ms();
                        let _ = crate::v11::save_v11_settings(&self.home, &s2);
                        ok(json!({"ok": true, "message": msg}))
                    }
                    Err(e) => err(&e),
                }
            })
    }

    /// v11 路由（第 2 組）（Phase2 自 handle_api 抽出，arm 本體逐字搬移）
    pub(super) fn api_v11_2(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        if let Some(r) = self.api_v11_2_a(ctx) { return Some(r); }
        if let Some(r) = self.api_v11_2_b(ctx) { return Some(r); }
        None
    }

    /// Phase5：api_v11_2 分組 1/2（arm 逐字搬移，順序不變）
    fn api_v11_2_a(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let body = &ctx.body;
        let err = api_err;
        let ok = api_ok;
        match (ctx.req.method.as_str(), ctx.seg) {
            ("POST", ["api", "v11", "lan", "tokens", "revoke"]) => Some({
                let id = body["id"].as_str().unwrap_or("");
                match crate::v11::revoke_lan_token(&self.home, id) {
                    Ok(true) => ok(json!({"ok": true, "revoked": true,
                        "tokens": crate::v11::lan_tokens_public(&self.home)})),
                    Ok(false) => err("找不到此 token 或已撤銷"),
                    Err(e) => err(&e),
                }
            }),
            ("POST", ["api", "v11", "cert", "generate"]) => self.api_v11_2_a_arm1(ctx),
            ("POST", ["api", "v11", "cert", "import"]) => Some({
                let cert_pem = body["certPem"].as_str().unwrap_or("");
                let key_pem = body["keyPem"].as_str().unwrap_or("");
                if cert_pem.is_empty() || key_pem.is_empty() {
                    return Some( err("需要 certPem 與 keyPem（EC P-256）"));
                }
                match crate::v11::import_cert(&self.home, cert_pem, key_pem) {
                    Ok(info) => {
                        let was_running = self.lan_stop.lock_recover().is_some();
                        if was_running {
                            self.stop_lan_server();
                            let _ = self.start_lan_server();
                        }
                        ok(json!({"ok": true, "cert": crate::v11::cert_info_json(&info),
                            "message": "憑證已匯入並驗證配對"}))
                    }
                    Err(e) => err(&e),
                }
            }),
            _ => None,
        }
    }

    /// Phase5：api_v11_2_a arm 抽出（本體逐字搬移）
    fn api_v11_2_a_arm1(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let body = &ctx.body;
        let err = api_err;
        let ok = api_ok;
        Some({
                let cn = body["cn"].as_str().unwrap_or("Meowse LAN");
                let days = body["days"].as_i64().unwrap_or(825);
                let mut sans: Vec<String> = body["sans"]
                    .as_array()
                    .map(|a| a.iter().filter_map(|x| x.as_str().map(|t| t.to_string())).collect())
                    .unwrap_or_default();
                if sans.is_empty() {
                    sans = vec!["localhost".into(), "127.0.0.1".into()];
                    sans.extend(crate::v11::lan_ipv4_addresses());
                }
                match crate::v11::generate_and_store_cert(&self.home, cn, &sans, days) {
                    Ok(info) => {
                        // 區網運行中需重啟才換新憑證
                        let was_running = self.lan_stop.lock_recover().is_some();
                        if was_running {
                            self.stop_lan_server();
                            let _ = self.start_lan_server();
                        }
                        ok(json!({"ok": true, "cert": crate::v11::cert_info_json(&info),
                            "message": "自簽憑證已產生（home/tls/）。瀏覽器會警告，核對 SHA-256 指紋後再信任。"}))
                    }
                    Err(e) => err(&e),
                }
            })
    }

    /// Phase5：api_v11_2 分組 2/2（arm 逐字搬移，順序不變）
    fn api_v11_2_b(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let body = &ctx.body;
        let err = api_err;
        let ok = api_ok;
        match (ctx.req.method.as_str(), ctx.seg) {
            ("POST", ["api", "v11", "backup", "passphrase"]) => Some({
                let pass = body["passphrase"].as_str().unwrap_or("");
                if pass.is_empty() {
                    *self.backup_passphrase.lock_recover() = None;
                    ok(json!({"ok": true, "passphraseSet": false,
                        "message": "自動備份密碼已清除（記憶體）"}))
                } else if pass.chars().count() < 8 {
                    err("備份密碼至少 8 個字元")
                } else {
                    *self.backup_passphrase.lock_recover() = Some(pass.to_string());
                    ok(json!({"ok": true, "passphraseSet": true,
                        "message": "自動備份密碼已設定（只存記憶體，重啟後需重新輸入）"}))
                }
            }),
            ("POST", ["api", "v11", "backup", "run"]) => Some({
                match self.run_auto_backup() {
                    Ok(msg) => {
                        let mut s2 = crate::v11::load_v11_settings(&self.home);
                        s2.backup.last_status = msg.clone();
                        s2.backup.last_auto_at = util::now_ms();
                        let _ = crate::v11::save_v11_settings(&self.home, &s2);
                        ok(json!({"ok": true, "message": msg}))
                    }
                    Err(e) => err(&e),
                }
            }),
            _ => None,
        }
    }
}
