//! app::settings — 設定、更新機制、connector/bot/排程範本與分享包、診斷包。
//! 自 src/app.rs 機械式拆出（v0.23.1）：方法本體逐字搬移，
//! 私有方法改 pub(super) 供 app 子模組互呼，行為不變。

#[allow(unused_imports)]
use super::*;

impl App {
    /// v0.7 桌面常駐設定（設定＞一般 桌面開關讀寫）：
    /// settings=desktop.json 五欄位；status=desktop-status.json 降級狀態；
    /// autostart 以 OS 實際狀態為準。
    pub(super) fn desktop_json(&self) -> Value {
        let settings = desktop::load_settings(&self.home);
        let status = fs::read_to_string(self.home.join("desktop-status.json"))
            .ok()
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
            .unwrap_or(Value::Null);
        let (auto_on, auto_detail) = desktop::autostart_status();
        json!({
            "settings": serde_json::to_value(&settings).unwrap_or(json!({})),
            "status": status,
            "autostart": {"enabled": auto_on, "detail": auto_detail},
            "platform": std::env::consts::OS,
            "sessionType": desktop::session_type(),
            "pendingApprovals": self.pending_helps.lock().unwrap_or_else(|e| e.into_inner()).len(),
            "v12": {
                "vaultExists": crate::v12::vault_exists(&self.home),
                "vaultUnlocked": self.vault.lock().unwrap_or_else(|e| e.into_inner()).is_some(),
                "locked": *self.idle_locked.lock().unwrap_or_else(|e| e.into_inner()),
                "telegramRunning": *self.telegram_running.lock().unwrap_or_else(|e| e.into_inner()),
                "imageModels": crate::v12::image_capable_models(&self.models.lock().unwrap_or_else(|e| e.into_inner())),
            },
        })
    }

    /// 儲存桌面設定：autostart 變更走 desktop::autostart_set 同步 OS；
    /// tray/hotkey 變更寫入 desktop.json，下次啟動生效（誠實回 notes）。
    pub(super) fn save_desktop(&self, body: &Value) -> Result<Value, String> {
        let mut notes: Vec<String> = Vec::new();
        if let Some(hk) = body["hotkey"].as_str() {
            desktop::parse_hotkey(hk)?;
        }
        let cur = desktop::load_settings(&self.home);
        if let Some(on) = body["autostart"].as_bool() {
            if on != cur.autostart {
                let detail = desktop::autostart_set(&self.home, on)?;
                notes.push(format!("開機啟動已{}：{}", if on { "開啟" } else { "關閉" }, detail));
            }
        }
        // autostart_set 會重寫 desktop.json，重新載入再套其他欄位避免覆蓋
        let mut s = desktop::load_settings(&self.home);
        if let Some(v) = body["trayEnabled"].as_bool() {
            if v != s.tray_enabled {
                notes.push("系統匣開關已儲存，下次啟動 Meowse 生效".into());
            }
            s.tray_enabled = v;
        }
        if let Some(v) = body["nativeNotifications"].as_bool() { s.native_notifications = v; }
        if let Some(v) = body["hotkey"].as_str() {
            if v != s.hotkey {
                notes.push("全域快捷鍵已儲存，下次啟動 Meowse 生效（Wayland 無標準全域快捷鍵，請用桌面環境自訂快捷鍵綁 meowse quick-chat）".into());
            }
            s.hotkey = v.to_string();
        }
        if let Some(v) = body["proactivePaused"].as_bool() {
            s.proactive_paused = v;
            if let Some(shared) = self.desktop_shared.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
                shared.paused.store(v, std::sync::atomic::Ordering::SeqCst);
                shared.write_status_file();
            }
        }
        desktop::save_settings(&self.home, &s)?;
        {
            let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            store.log_activity("desktop", "更新桌面常駐設定");
            store.save();
        }
        let mut out = self.desktop_json();
        out["ok"] = json!(true);
        out["notes"] = json!(notes);
        Ok(out)
    }

    // ---------- v0.10 更新機制（app 層）＋ v0.14 三檔模式/重啟接線 ----------
    pub(super) fn update_status_json(&self) -> Value {
        let s = crate::v10::load_update_settings(&self.home);
        let update_available = !s.last_latest.is_empty()
            && crate::v10::compare_versions(VERSION, &s.last_latest) < 0;
        let downloaded = update_available
            && s.downloaded_version == s.last_latest
            && crate::v10::staged_update_usable(&self.home, &s.downloaded_version);
        let pending = crate::v14::load_pending_update(&self.home);
        json!({"ok": true, "current": VERSION, "enabled": s.enabled,
            "repo": s.repo, "apiBase": s.api_base,
            "lastCheckMs": s.last_check_ms, "lastLatest": s.last_latest,
            "lastError": s.last_error,
            "offline": !s.last_error.is_empty(),
            "updateAvailable": update_available,
            "assetName": crate::v10::platform_asset_name(),
            "mode": s.mode,
            "downloaded": downloaded,
            "downloadedVersion": s.downloaded_version,
            "downloadedAt": s.downloaded_at,
            "lastAppliedVersion": s.last_applied_version,
            "pendingRestart": pending.is_some(),
            "pendingVersion": pending.as_ref().map(|p| p.to_version.clone()).unwrap_or_default(),
            "supervised": crate::v14::is_supervised(),
            "note": "每日自動檢查預設關閉（公司離線不非預期外連），可在本頁開啟。查 GitHub 最新 release；公司離線/防火牆擋外網時誠實報錯（lastError），請手動 sync 新版 binary。更新模式：只通知（預設）/自動下載暫存/自動套用並由 supervisor 重啟（新版啟動失敗自動回退舊版）。自我更新會備份舊版並校驗 SHA256SUMS。"})
    }

    /// v0.14 下載新版並暫存（download/auto 模式與手動「下載」共用）：
    /// checksum 校驗後存 home/updates/，狀態進 Activity/Inbox/狀態列。
    pub(super) fn run_update_download(self: &Arc<Self>) -> Result<Value, String> {
        let s = crate::v10::load_update_settings(&self.home);
        let info = crate::v10::check_update(&s, VERSION)?;
        if info["updateAvailable"].as_bool() != Some(true) {
            return Err(format!("目前已是最新版（{}），不需下載", VERSION));
        }
        let latest = info["latest"].as_str().unwrap_or("").to_string();
        let (bytes, verified, digest) = crate::v10::download_update(
            info["assetUrl"].as_str().unwrap_or(""),
            info["checksumsUrl"].as_str().unwrap_or(""),
            info["assetName"].as_str().unwrap_or(""),
        )?;
        let path = crate::v10::stage_update_bytes(&self.home, &latest, &bytes)?;
        let mut s2 = crate::v10::load_update_settings(&self.home);
        s2.downloaded_version = latest.clone();
        s2.downloaded_at = util::now_ms();
        s2.last_latest = latest.clone();
        s2.last_error = String::new();
        let _ = crate::v10::save_update_settings(&self.home, &s2);
        {
            let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            store.log_activity("update", &format!(
                "新版 v{} 已下載暫存（{} bytes，checksum {}），尚未套用",
                latest, bytes.len(),
                if verified { "已校驗" } else { "release 無 SHA256SUMS 未校驗" }));
            store.save();
        }
        self.publish_status();
        Ok(json!({"ok": true, "to": latest, "size": bytes.len(),
            "sha256": digest, "checksumVerified": verified,
            "stagedPath": path.display().to_string(), "downloaded": true,
            "message": format!("新版 v{} 已下載並校驗暫存，到 Settings 按「套用更新」生效", latest)}))
    }

    /// v0.14 套用後重啟：supervisor 模式以退出碼 75 請求帶新 binary 重啟
    /// （延遲讓 HTTP 回應先送出）；無 supervisor 誠實回報需手動重啟。
    pub(super) fn schedule_restart_after_update(&self) -> bool {
        if !crate::v14::is_supervised() {
            return false;
        }
        std::thread::spawn(|| {
            std::thread::sleep(Duration::from_millis(500));
            std::process::exit(crate::v14::RESTART_EXIT_CODE);
        });
        true
    }

    pub(super) fn run_update_check(&self) -> Result<Value, String> {
        let mut s = crate::v10::load_update_settings(&self.home);
        let result = crate::v10::check_update(&s, VERSION);
        s.last_check_ms = util::now_ms();
        match &result {
            Ok(v) => {
                s.last_latest = v["latest"].as_str().unwrap_or("").into();
                s.last_error = String::new();
            }
            Err(e) => {
                s.last_error = e.clone();
            }
        }
        let _ = crate::v10::save_update_settings(&self.home, &s);
        result
    }

    /// 套用更新：優先用已下載暫存包，否則即時下載；替換前寫
    /// update-pending.json 供 supervisor 回退/新版確認；supervisor 模式
    /// 自動重啟帶新 binary（restart=false 可只套用不重啟）。
    pub(super) fn run_update_apply_opts(self: &Arc<Self>, restart: bool) -> Result<Value, String> {
        let s = crate::v10::load_update_settings(&self.home);
        let info = crate::v10::check_update(&s, VERSION)?;
        if info["updateAvailable"].as_bool() != Some(true) {
            return Err(format!("目前已是最新版（{}），不需更新", VERSION));
        }
        let latest = info["latest"].as_str().unwrap_or("").to_string();
        let (bytes, verified, digest) =
            if s.downloaded_version == latest {
                match crate::v10::load_staged_update(&self.home, &latest) {
                    Some(staged) => {
                        let digest = crate::v09::sha256_hex(&staged);
                        (staged, true, digest)
                    }
                    None => crate::v10::download_update(
                        info["assetUrl"].as_str().unwrap_or(""),
                        info["checksumsUrl"].as_str().unwrap_or(""),
                        info["assetName"].as_str().unwrap_or(""),
                    )?,
                }
            } else {
                crate::v10::download_update(
                    info["assetUrl"].as_str().unwrap_or(""),
                    info["checksumsUrl"].as_str().unwrap_or(""),
                    info["assetName"].as_str().unwrap_or(""),
                )?
            };
        // MEOWSE_UPDATE_EXE：測試/特殊部署覆寫替換目標（預設目前執行檔）
        let exe = match std::env::var("MEOWSE_UPDATE_EXE") {
            Ok(p) if !p.trim().is_empty() => std::path::PathBuf::from(p),
            _ => std::env::current_exe()
                .map_err(|e| format!("找不到目前執行檔路徑：{}", e))?,
        };
        let backup = crate::v10::apply_update(&exe, &bytes, &latest)?;
        // pending 記錄：supervisor 帶新版重啟後，新版確認版本或崩潰回退
        let pending = crate::v14::PendingUpdate {
            from_version: VERSION.to_string(),
            to_version: latest.clone(),
            backup_path: backup.display().to_string(),
            exe_path: exe.display().to_string(),
            applied_at: util::now_ms(),
            attempted_at: 0,
        };
        if let Err(e) = crate::v14::save_pending_update(&self.home, &pending) {
            eprintln!("[update] 寫 update-pending.json 失敗：{}（回退需手動以備份還原）", e);
        }
        let restart_scheduled = restart && self.schedule_restart_after_update();
        {
            let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            store.log_activity("update", &format!(
                "自我更新 {} -> {}（checksum {}，舊版備份 {}），{}",
                VERSION, latest,
                if verified { "已校驗" } else { "release 無 SHA256SUMS 未校驗" },
                backup.display(),
                if restart_scheduled { "supervisor 自動重啟中" } else { "重啟後生效" }));
            store.db.inbox.insert(0, InboxItem {
                id: util::new_id("inbox"),
                title: if restart_scheduled {
                    format!("Meowse 已更新到 v{}，自動重啟中", latest)
                } else {
                    format!("Meowse 已更新到 v{}，請重啟", latest)
                },
                body: format!(
                    "新版 binary 已替換（{} bytes，sha256 {}…，checksum {}）。舊版備份：{}。{}若新版啟動失敗，supervisor 會自動回退舊版並通知。",
                    bytes.len(), &digest[..12.min(digest.len())],
                    if verified { "已校驗通過" } else { "release 無 SHA256SUMS，未校驗（誠實標示）" },
                    backup.display(),
                    if restart_scheduled {
                        "supervisor 正在帶新版重啟，稍後重新整理頁面。"
                    } else if crate::v14::is_supervised() {
                        "關閉並重新啟動 Meowse 後生效。"
                    } else {
                        "目前以 --no-supervisor 執行，關閉並重新啟動 Meowse 後生效。"
                    }),
                source: "update".into(), read: false, ts: util::now_ms(),
            });
            store.save();
        }
        self.broadcast("*", json!({"type": "inbox"}));
        self.publish_status();
        Ok(json!({"ok": true, "from": VERSION, "to": latest,
            "size": bytes.len(), "sha256": digest, "checksumVerified": verified,
            "backup": backup.display().to_string(), "restartRequired": true,
            "restartScheduled": restart_scheduled,
            "message": if restart_scheduled {
                format!("已更新到 v{}（舊版備份 {}），supervisor 自動重啟中", latest, backup.display())
            } else {
                format!("已更新到 v{}（舊版備份 {}），請重啟 Meowse 生效", latest, backup.display())
            }}))
    }

    pub(super) fn run_update_apply(self: &Arc<Self>) -> Result<Value, String> {
        self.run_update_apply_opts(true)
    }

    pub(super) fn maybe_daily_update_check(self: &Arc<Self>, now: i64) {
        let s = crate::v10::load_update_settings(&self.home);
        if !s.enabled || now - s.last_check_ms < 24 * 3600 * 1000 {
            return;
        }
        // 先寫 lastCheck 佔位，避免每 15 秒 tick 重複觸發
        let mut s2 = s.clone();
        s2.last_check_ms = now;
        let _ = crate::v10::save_update_settings(&self.home, &s2);
        let app = self.clone();
        std::thread::spawn(move || {
            // 離線/檢查失敗：run_update_check 已記 lastError 誠實顯示，不吵
            let Ok(info) = app.run_update_check() else { return };
            if info["updateAvailable"].as_bool() != Some(true) {
                return;
            }
            let latest = info["latest"].as_str().unwrap_or("").to_string();
            let settings = crate::v10::load_update_settings(&app.home);
            // v0.14 三檔模式：download 自動下載暫存、auto 自動套用+重啟
            // （失敗回退由 supervisor pending 機制處理）；notify 只通知
            let action_result = match settings.mode.as_str() {
                "download" if settings.downloaded_version != latest => {
                    Some(app.run_update_download().map(|_| ()))
                }
                "auto" => Some(app.run_update_apply().map(|_| ())),
                _ => None,
            };
            if let Some(Err(e)) = &action_result {
                let mut s3 = crate::v10::load_update_settings(&app.home);
                s3.last_error = e.clone();
                let _ = crate::v10::save_update_settings(&app.home, &s3);
                let mut store = app.store.lock().unwrap_or_else(|e| e.into_inner());
                store.log_activity("update", &format!(
                    "自動更新（模式 {}）失敗：{}", settings.mode, e));
                store.db.inbox.insert(0, InboxItem {
                    id: util::new_id("inbox"),
                    title: format!("Meowse 自動更新到 v{} 失敗", latest),
                    body: format!("{}。目前仍是 v{}，未替換或已回退。到 設定＞一般 檢查更新狀態（離線時請手動 sync）。", e, VERSION),
                    source: "update".into(), read: false, ts: util::now_ms(),
                });
                store.save();
                drop(store);
                app.broadcast("*", json!({"type": "inbox"}));
                app.desktop_notify("Meowse 自動更新失敗", e,
                    NotifyKind::Info, false, "update");
                app.publish_status();
                return;
            }
            let title = format!("Meowse 有新版 v{}", latest);
            let body = match settings.mode.as_str() {
                "download" => format!(
                    "目前 v{}，新版 v{} 已自動下載並校驗暫存。到 設定＞一般 按「套用更新」生效（supervisor 會自動重啟，失敗回退）。",
                    VERSION, latest),
                "auto" => format!(
                    "新版 v{} 已自動套用，supervisor 重啟後生效；啟動失敗會自動回退 v{}。",
                    latest, VERSION),
                _ => format!(
                    "目前 v{}，最新 v{}。到 設定＞一般 按「下載並更新」（會備份舊版+校驗 checksum，supervisor 自動重啟），或手動 sync 新版。",
                    VERSION, latest),
            };
            let mut store = app.store.lock().unwrap_or_else(|e| e.into_inner());
            if !store.db.inbox.iter().any(|i| i.title == title) {
                store.db.inbox.insert(0, InboxItem {
                    id: util::new_id("inbox"), title: title.clone(), body: body.clone(),
                    source: "update".into(), read: false, ts: util::now_ms(),
                });
                store.log_activity("update", &title);
                store.save();
                drop(store);
                app.broadcast("*", json!({"type": "inbox"}));
                app.desktop_notify(&title, &body, NotifyKind::Info, false, "update");
            }
            app.publish_status();
        });
    }

    pub(super) fn connector_server_value(cfg: &mcp::ServerCfg) -> Value {
        json!({
            "name": cfg.name, "command": cfg.command, "args": cfg.args,
            "env": cfg.env, "url": cfg.url, "headers": cfg.headers,
            "enabled": cfg.enabled, "allowBackground": cfg.allow_background,
            "timeoutSecs": cfg.timeout_secs, "resultLimitChars": cfg.result_limit_chars,
            "toolPermissions": cfg.tool_permissions,
            "caFile": cfg.ca_file, "tlsInsecureSkipVerify": cfg.tls_insecure_skip_verify,
            "clientCert": cfg.client_cert, "clientKey": cfg.client_key,
            "clientCertCredentialRef": cfg.client_cert_credential_ref,
            "revocationCheck": cfg.revocation_check,
            "oauth": cfg.oauth, "oauthClientId": cfg.oauth_client_id,
            "oauthScope": cfg.oauth_scope,
        })
    }

    pub(super) fn connector_export(&self, name: &str) -> Result<Value, String> {
        let cfg = self.mcp.find(name).map_err(|e| e.message)?;
        let package = crate::v20::connector_export_package(&Self::connector_server_value(&cfg))?;
        Ok(json!({"ok": true, "package": package,
            "message": "連接器分享包已產生（不含任何認證/密鑰，匯出前已掃描攔截）；對方匯入後在 UI 填自己的認證，熱載入生效不用重啟"}))
    }

    pub(super) fn connector_import(&self, package: &Value, credentials: &Value, name_override: &str,
                        overwrite: bool, enable: bool, test: bool) -> Result<Value, String> {
        // v0.20.1 先全部驗證（預覽/必填/名稱/同名/設定可解析）才寫憑證庫，
        // 避免匯入失敗卻已覆寫 vault 條目。enable 預設 false（路由層），
        // vault 條目權限預設 ask，包內 toolPermissions allow 已降 ask。
        let preview = crate::v20::connector_import_preview(package)?;
        let filled_map = credentials.as_object().cloned().unwrap_or_default();
        let mut server = crate::v20::connector_apply_credentials(package, &filled_map)?;
        let name = if name_override.trim().is_empty() {
            preview["name"].as_str().unwrap_or("").to_string()
        } else { name_override.trim().to_string() };
        if name.is_empty() { return Err("連接器名稱不可為空".into()); }
        server["name"] = json!(name);
        server["enabled"] = json!(enable);
        let (old, _) = self.mcp.servers().unwrap_or_default();
        if old.iter().any(|s| s.name == name) && !overwrite {
            return Err(format!("連接器「{}」已存在；改名匯入或勾選覆寫", name));
        }
        let mut list: Vec<Value> = old.iter()
            .filter(|s| s.name != name)
            .map(Self::connector_server_value).collect();
        list.push(server);
        let servers = mcp::servers_from_ui(&list, &old);
        if !servers.iter().any(|s| s.name == name) {
            return Err("連接器設定無法解析，未寫入任何資料".into());
        }
        let fields = preview["credentialFields"].as_array().cloned().unwrap_or_default();
        let needs_vault = fields.iter().any(|f| {
            filled_map.get(f["key"].as_str().unwrap_or(""))
                .and_then(|v| v.as_str()).map(|s| !s.is_empty()).unwrap_or(false)
        });
        if needs_vault {
            let mut vault = self.vault.lock().unwrap_or_else(|e| e.into_inner());
            let (pass, data) = vault.as_mut().ok_or(
                "憑證庫未解鎖：請先在設定＞資料建立/解鎖加密憑證庫，再匯入（認證只存憑證庫，不進設定檔）")?;
            for f in &fields {
                let key = f["key"].as_str().unwrap_or("");
                if let Some(val) = filled_map.get(key).and_then(|v| v.as_str()) {
                    if !val.is_empty() {
                        let entry = f["suggestedVaultName"].as_str().unwrap_or(key);
                        data.upsert(entry, "connector", val, "ask")?;
                    }
                }
            }
            let pass = pass.clone();
            let data_clone = data.clone();
            drop(vault);
            crate::v12::vault_save(&self.home, &pass, &data_clone)?;
        }
        mcp::save_config(&self.home, &servers)?;
        self.mcp.invalidate();
        let test_result = if test && enable {
            Some(self.mcp.test(&name))
        } else { None };
        Ok(json!({"ok": true, "name": name, "enabled": enable,
            "test": test_result, "mcp": self.mcp.list_json(),
            "message": format!("連接器「{}」已匯入並熱載入（不用重啟 Meowse）{}",
                name,
                if enable { "，已啟用" } else { "，目前停用，確認權限後再到連接器分頁啟用" })}))
    }

    pub(super) fn schedule_template_meta() -> Vec<Value> {
        let desc = |key: &str| match key {
            "morning-brief" => "每天早上整理今日重點、待辦與目標進度到 Feed",
            "patrol-morning" => "早上巡視逾期與需要提醒的事項",
            "patrol-noon" => "中午檢查今日待辦進度",
            "patrol-evening" => "晚上整理今日完成與明日預備",
            "weekly-review" => "週日晚回顧本週目標、完成事項與下週重點",
            "feed-daily" => "每天依 brief 產生一則 Feed 短帖",
            "ideas-daily" => "每天提出 3 個值得做的想法",
            "memory-extract" => "每天從對話萃取值得長期記住的事實",
            "memory-tidy" => "每週整理記憶去重與提升重要事實",
            _ => "",
        };
        let mut out: Vec<Value> = crate::store::schedule_templates().into_iter()
            .map(|(key, title, prompt, kind, expr, target, mode, cat)| json!({
                "key": key, "name": title, "description": desc(key), "prompt": prompt,
                "kind": kind, "expr": expr, "target": target, "mode": mode, "category": cat,
            })).collect();
        out.push(json!({"key":"meeting-reminder","name":"會議前提醒",
            "description":"平日早上檢查今天的會議與追蹤事項並提醒準備（本地版無行事曆整合，依追蹤/記憶判斷，沒有資料誠實說）",
            "prompt":"檢查追蹤事項與記憶中今天的會議/約定，整理時間、對象與需要準備的事項寫進收件匣。本地版沒有行事曆整合，只能依追蹤與記憶判斷；找不到就誠實說今天沒有已知的會議，不要捏造。",
            "kind":"cron","expr":"45 8 * * 1-5","target":"inbox","mode":"fast","category":"user"}));
        out.push(json!({"key":"daily-wrap","name":"每日收尾",
            "description":"下班前整理今日完成、未完與明日第一件事",
            "prompt":"每日收尾：整理今天完成的事、還沒做完的、明天第一件要做的事，寫進收件匣。沒有資料就誠實說沒有，不要捏造。",
            "kind":"cron","expr":"30 18 * * 1-5","target":"inbox","mode":"fast","category":"user"}));
        out.push(json!({"key":"overdue-patrol","name":"逾期巡視",
            "description":"每天檢查目標與追蹤有沒有逾期，逾期才提醒",
            "prompt":"檢查目標與追蹤事項有沒有逾期或即將到期；有逾期才寫進收件匣提醒並建議下一步，沒有就簡短回報一切正常。不要捏造期限。",
            "kind":"cron","expr":"0 10 * * *","target":"inbox","mode":"fast","category":"patrol"}));
        out.push(json!({"key":"focus-plan","name":"今日專注計畫",
            "description":"早上依目標與待辦排今天最重要的三件事",
            "prompt":"依目標、追蹤與記憶，排今天最重要的三件事與建議順序，寫進收件匣。資料不足就誠實說明並建議先補什麼，不要捏造待辦。",
            "kind":"cron","expr":"15 8 * * 1-5","target":"inbox","mode":"fast","category":"user"}));
        out
    }

    pub(super) fn apply_schedule_template(&self, key: &str, name_override: &str, expr_override: &str)
        -> Result<Value, String> {
        let meta = Self::schedule_template_meta().into_iter()
            .find(|m| m["key"].as_str() == Some(key))
            .ok_or_else(|| format!("未知排程範本「{}」", key))?;
        let title = if name_override.trim().is_empty() {
            meta["name"].as_str().unwrap_or(key).to_string()
        } else { name_override.trim().to_string() };
        let expr = if expr_override.trim().is_empty() {
            meta["expr"].as_str().unwrap_or("").to_string()
        } else { expr_override.trim().to_string() };
        let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
        // v0.20.1 同名自動加後綴（範本可重複套用，不卡死）
        let mut title = title;
        if store.db.schedules.iter().any(|s| s.name == title) {
            let base = title.clone();
            let mut n = 2;
            while store.db.schedules.iter().any(|s| s.name == format!("{}（{}）", base, n)) {
                n += 1;
            }
            title = format!("{}（{}）", base, n);
        }
        let kind = meta["kind"].as_str().unwrap_or("cron").to_string();
        let zone = store.db.config.timezone_name.clone();
        let sched = Schedule {
            id: util::new_id("sched"), name: title.clone(),
            prompt: meta["prompt"].as_str().unwrap_or("").into(),
            kind: kind.clone(), expr: expr.clone(), enabled: true,
            target: meta["target"].as_str().unwrap_or("inbox").into(),
            mode: meta["mode"].as_str().unwrap_or("fast").into(),
            next_run: crate::v11::schedule_next_zone(&kind, &expr, util::now_ms(), &zone),
            created_at: util::now_ms(),
            category: meta["category"].as_str().unwrap_or("user").into(),
            ..Default::default()
        };
        store.db.schedules.push(sched.clone());
        store.log_activity("schedule", &format!("套用排程範本「{}」", title));
        store.save();
        Ok(json!({"ok": true, "schedule": serde_json::to_value(&sched).unwrap_or(json!({})),
            "message": format!("排程「{}」已套用並啟用（{}）", title, expr)}))
    }

    pub(super) fn bot_template_presets() -> Vec<Value> {
        let skill = |name: &str, desc: &str, body: &str| json!({
            "name": name,
            "content": format!("---\nname: {}\ndescription: {}\nversion: 1\n---\n\n{}\n", name, desc, body),
        });
        vec![
            json!({"key":"morning-editor","name":"晨報主編","emoji":"📰","accent":"#ea580c",
                "tagline":"每天早上把世界整理成一頁給你",
                "persona":{"name":"晨報主編","emoji":"📰",
                    "personality":"像晨報主編：先給結論與今日重點，條列清楚、數字明確，不灌水；沒查證的事誠實標示。",
                    "avatar":{"color":"orange","bg":"soft","accessory":"none","expression":"default"}},
                "skills":[skill("morning-briefing","產生每日晨報：今日重點、待辦、目標進度",
                    "# 每日晨報\n\n1. 先讀 MEMORY.md 與 memory/ 最近筆記、目標與追蹤。\n2. 輸出：今日重點（最多 3 件）、待辦與期限、目標進度一句話。\n3. 沒有資料就誠實說沒有，不要捏造新聞或數字。\n4. 結尾給一個今天最值得先做的動作。")],
                "schedules":[{"name":"每日晨報","kind":"cron","expr":"30 8 * * *","target":"feed","mode":"fast",
                    "prompt":"產生今日晨報：讀 MEMORY.md 與 memory/ 最近筆記，整理今日重點、待辦、目標進度，輸出到 Feed。沒有資料就誠實說沒有，不要捏造。"}],
                "samplePrompts":["給我今天的晨報","這週有什麼期限要注意？"]}),
            json!({"key":"meeting-secretary","name":"會議祕書","emoji":"🗒️","accent":"#0f766e",
                "tagline":"開完會，決策與待辦自動整理好",
                "persona":{"name":"會議祕書","emoji":"🗒️",
                    "personality":"像會議祕書：記錄精確、決策與待辦分開、負責人與期限必問清楚；摘要先行。",
                    "avatar":{"color":"mint","bg":"mint","accessory":"none","expression":"default"}},
                "skills":[skill("meeting-notes","整理會議紀錄：決策、待辦、負責人、期限",
                    "# 會議紀錄整理\n\n1. 把筆記分成：議程、決策、待辦（負責人/期限）、未決問題。\n2. 待辦缺負責人或期限就標「待確認」，不要自己編。\n3. 決策寫成一句可執行的话，附理由一句。\n4. 結尾列出下次會議前要追的項目。")],
                "schedules":[{"name":"會議前提醒","kind":"cron","expr":"45 8 * * 1-5","target":"inbox","mode":"fast",
                    "prompt":"檢查追蹤事項與記憶中今天的會議/約定，整理時間、對象與需要準備的事項寫進收件匣。找不到就誠實說今天沒有已知的會議，不要捏造。"}],
                "samplePrompts":["整理剛才的會議筆記","把這段討論變成決策與待辦"]}),
            json!({"key":"project-driver","name":"專案推進者","emoji":"🚀","accent":"#6d5cff",
                "tagline":"盯進度、抓逾期、推下一步",
                "persona":{"name":"專案推進者","emoji":"🚀",
                    "personality":"像專案推進者：關注進度與卡點，逾期直接點名，永遠給下一步與負責人；不說空話。",
                    "avatar":{"color":"purple","bg":"lavender","accessory":"none","expression":"happy"}},
                "skills":[skill("project-push","專案進度追蹤：卡點、逾期、下一步",
                    "# 專案推進\n\n1. 讀目標與追蹤，列出進行中、逾期、卡住的項目。\n2. 每項給：現況一句、卡點、下一步動作與建議期限。\n3. 優先處理逾期最久與影響最大的。\n4. 不要捏造進度；資料不足就說需要更新什麼。")],
                "schedules":[
                    {"name":"逾期巡視","kind":"cron","expr":"0 10 * * *","target":"inbox","mode":"fast",
                     "prompt":"檢查目標與追蹤事項有沒有逾期或即將到期；有逾期才寫進收件匣提醒並建議下一步，沒有就簡短回報一切正常。"},
                    {"name":"每週回顧","kind":"cron","expr":"0 20 * * 0","target":"feed","mode":"deep",
                     "prompt":"產生本週回顧：目標進度、完成事項、記憶新增、下週重點，輸出到 Feed。"}],
                "samplePrompts":["專案現在卡在哪？","這週要推哪三件事？"]}),
            json!({"key":"research-assistant","name":"研究助理","emoji":"🔎","accent":"#2563eb",
                "tagline":"查證優先，結論附來源",
                "persona":{"name":"研究助理","emoji":"🔎",
                    "personality":"像研究助理：先查證再結論，引用來源編號，區分事實與推測；查不到就說查不到。",
                    "avatar":{"color":"blue","bg":"sky","accessory":"sunglasses","expression":"default"}},
                "skills":[skill("research-brief","研究簡報：查證、對照、結論附來源",
                    "# 研究簡報\n\n1. 先搜尋查證，至少兩個獨立來源對照。\n2. 輸出：結論先行、證據條列（附來源編號）、不確定之處。\n3. 區分事實、官方說法與推測，不要把推測寫成事實。\n4. 查不到就誠實說，並建議下一步查法。")],
                "schedules":[{"name":"Feed 每日產生","kind":"cron","expr":"0 7 * * *","target":"feed","mode":"fast",
                    "prompt":"依 Feed brief 產生一則 Feed 短帖：先搜尋查證，引用必須來自實際來源，沒有資料就誠實說沒有。"}],
                "samplePrompts":["研究這個主題並給結論","這兩個說法哪個可信？"]}),
        ]
    }

    pub(super) fn bot_package_export(&self, include_skills: bool, include_schedules: bool)
        -> Result<Value, String> {
        let (persona, schedules) = {
            let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            let cfg = &store.db.config;
            let persona = json!({
                "name": cfg.assistant_name, "emoji": cfg.assistant_emoji,
                "personality": cfg.personality, "avatar": cfg.avatar,
                "feedPrompt": cfg.feed_prompt, "accent": cfg.accent,
            });
            let schedules: Vec<Value> = if include_schedules {
                store.db.schedules.iter().map(|s| json!({
                    "name": s.name, "prompt": s.prompt, "kind": s.kind,
                    "expr": s.expr, "target": s.target, "mode": s.mode,
                    "category": s.category,
                })).collect()
            } else { Vec::new() };
            (persona, schedules)
        };
        let mut skills: Vec<Value> = Vec::new();
        if include_skills {
            for s in self.list_skills() {
                if s["source"].as_str() != Some("meowse") { continue; }
                if let Ok(content) = fs::read_to_string(s["path"].as_str().unwrap_or("")) {
                    skills.push(json!({"name": s["name"], "content": content}));
                }
            }
        }
        let package = json!({
            "kind": "meowse-bot", "version": 1,
            "persona": persona, "skills": skills, "schedules": schedules,
        });
        crate::v20::bot_package_validate(&package)?;
        Ok(json!({"ok": true, "package": package,
            "message": "Bot 範本包已產生（人設＋技能＋排程，不含密鑰/記憶/對話/個人資料，匯出前已掃描）"}))
    }

    pub(super) fn bot_package_import(&self, package: &Value, apply_persona: bool,
                          overwrite_skills: bool) -> Result<Value, String> {
        crate::v20::bot_package_validate(package)?;
        // v0.20.1 avatar 物件先驗證（不合法整包拒絕，不先匯入技能）
        let clean_avatar = if package["persona"]["avatar"].is_null() {
            None
        } else {
            Some(crate::store::Store::sanitize_avatar(&package["persona"]["avatar"])
                .map_err(|e| format!("Bot 包 avatar 不合法：{}", e))?)
        };
        let mut imported_skills: Vec<String> = Vec::new();
        let mut skipped_skills: Vec<String> = Vec::new();
        if let Some(skills) = package["skills"].as_array() {
            for s in skills {
                let name = s["name"].as_str().unwrap_or("");
                let content = s["content"].as_str().unwrap_or("");
                match self.skill_import(name, content, overwrite_skills) {
                    Ok(_) => imported_skills.push(name.to_string()),
                    Err(_) => skipped_skills.push(name.to_string()),
                }
            }
        }
        let mut created_schedules: Vec<String> = Vec::new();
        let mut skipped_schedules: Vec<String> = Vec::new();
        if let Some(schedules) = package["schedules"].as_array() {
            let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            for s in schedules {
                let title = s["name"].as_str().unwrap_or("").trim().to_string();
                if title.is_empty()
                    || store.db.schedules.iter().any(|x| x.name == title) {
                    skipped_schedules.push(title);
                    continue;
                }
                let kind = s["kind"].as_str().unwrap_or("cron").to_string();
                let expr = s["expr"].as_str().unwrap_or("").to_string();
                store.db.schedules.push(Schedule {
                    id: util::new_id("sched"), name: title.clone(),
                    prompt: s["prompt"].as_str().unwrap_or("").into(),
                    kind: kind.clone(), expr: expr.clone(),
                    // v0.20.1 匯入排程預設停用，確認內容後再啟用
                    enabled: false,
                    target: s["target"].as_str().unwrap_or("inbox").into(),
                    mode: s["mode"].as_str().unwrap_or("fast").into(),
                    next_run: None,
                    created_at: util::now_ms(),
                    category: s["category"].as_str().unwrap_or("user").into(),
                    ..Default::default()
                });
                created_schedules.push(title);
            }
            if apply_persona {
                let p = &package["persona"];
                let cfg = &mut store.db.config;
                if let Some(v) = p["name"].as_str() { if !v.is_empty() { cfg.assistant_name = v.into(); } }
                if let Some(v) = p["emoji"].as_str() { if !v.is_empty() { cfg.assistant_emoji = v.into(); } }
                if let Some(v) = p["personality"].as_str() { if !v.is_empty() { cfg.personality = v.into(); } }
                if let Some(av) = &clean_avatar { cfg.avatar = av.clone(); }
                if let Some(v) = p["feedPrompt"].as_str() { cfg.feed_prompt = v.into(); }
                if let Some(v) = p["accent"].as_str() { if !v.is_empty() { cfg.accent = v.into(); } }
            }
            store.log_activity("bot-template", &format!(
                "匯入 Bot 範本：技能 {}、排程 {}{}",
                imported_skills.len(), created_schedules.len(),
                if apply_persona { "、已套用人設" } else { "" }));
            store.save();
        }
        Ok(json!({"ok": true,
            "importedSkills": imported_skills, "skippedSkills": skipped_skills,
            "createdSchedules": created_schedules, "skippedSchedules": skipped_schedules,
            "personaApplied": apply_persona,
            "message": "Bot 範本已匯入（同名技能/排程跳過不覆寫；匯入的排程預設停用，確認後再啟用）"}))
    }

    pub(super) fn diagnostic_package(&self) -> Result<Value, String> {
        let (unread, sched_count, sched_missed, activity_kinds, identity_name) = {
            let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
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
            "pi": self.pi_info.lock().unwrap_or_else(|e| e.into_inner()).to_json(),
            "modelsCount": self.models.lock().unwrap_or_else(|e| e.into_inner()).len(),
            "modelsError": self.models_error.lock().unwrap_or_else(|e| e.into_inner()).clone(),
            "extensions": {
                "approval": util::user_home().join(".pi/agent/extensions/meowse-approval.ts").exists(),
                "mcp": util::user_home().join(".pi/agent/extensions/meowse-mcp.ts").exists(),
                "browser": util::user_home().join(".pi/agent/extensions/meowse-browser.ts").exists(),
                "agentTools": util::user_home().join(".pi/agent/extensions/meowse-agent-tools.ts").exists(),
            },
            "mcpServers": mcp_servers,
            "browser": self.browser.doctor_json(),
            "sqlite": crate::v13::doctor_json(&self.home),
            "schedules": {"count": sched_count, "missedTotal": sched_missed},
            "unreadInbox": unread,
            "sseSubscribers": self.subs.lock().unwrap_or_else(|e| e.into_inner()).iter()
                .filter(|(_, _, _, a)| a.load(std::sync::atomic::Ordering::SeqCst)).count(),
            "streamBuffers": self.streams.lock().unwrap_or_else(|e| e.into_inner()).len(),
            "pendingApprovals": self.pending_helps.lock().unwrap_or_else(|e| e.into_inner()).len(),
            "recentErrorKinds": activity_kinds,
            "vault": {"exists": crate::v12::vault_exists(&self.home),
                      "unlocked": self.vault.lock().unwrap_or_else(|e| e.into_inner()).is_some()},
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
            if self.vault.lock().unwrap_or_else(|e| e.into_inner()).is_some() { "已解鎖" } else { "未解鎖" });
        Ok(json!({"ok": true, "diagnostic": clean, "markdown": md,
            "message": "去敏診斷包已產生（版本/doctor 摘要/最近錯誤類別；不含密鑰與對話原文）"}))
    }

    pub(super) fn settings_export(&self) -> Result<Value, String> {
        let cfg = self.store.lock().unwrap_or_else(|e| e.into_inner()).db.config.clone();
        let cfg_value = serde_json::to_value(&cfg).unwrap_or(json!({}));
        let package = crate::v20::settings_export_filter(&cfg_value);
        crate::v20::package_scan_gate(&package)?;
        Ok(json!({"ok": true, "package": package,
            "message": "設定同步包已產生（外觀/身分/Feed/主動性/通知/瀏覽器權限/模型等；不含憑證、token、Network 身分與機器專屬路徑）"}))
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
        let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
        let cfg = &mut store.db.config;
        if want(&["appearance"]) && has("appearance") {
            let s = &secs["appearance"];
            if let Some(v) = s["theme"].as_str() { cfg.theme = v.into(); }
            if let Some(v) = s["accent"].as_str() { cfg.accent = v.into(); }
            if let Some(v) = s["language"].as_str() {
                if ["zh-TW", "en"].contains(&v) { cfg.language = v.into(); }
            }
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
        store.log_activity("settings", &format!("匯入設定同步包（{}）",
            if applied.is_empty() { "未套用任何區段".to_string() } else { applied.join("、") }));
        store.save();
        drop(store);
        self.broadcast("*", json!({"type": "config"}));
        Ok(json!({"ok": true, "appliedSections": applied, "skippedSections": skipped,
            "requestedSections": sections.map(|l| json!(l)).unwrap_or(json!(null)),
            "message": if applied.is_empty() {
                "未套用任何設定區段（sections 為空或包內無對應區段），現有設定未變更"
            } else {
                "設定已匯入並即時生效（模型/時區於下一回合對話套用）"
            }}))
    }

    pub(super) fn handle_v20_api(self: &Arc<Self>, req: &Request, seg: &[&str]) -> Option<Response> {
        let body = req.json();
        let m = req.method.as_str();
        let err = |msg: &str| Response::json(400, &json!({"ok":false,"error":msg}));
        let ok = |v: Value| Response::json(200, &v);
        let wrap = |r: Result<Value, String>| match r {
            Ok(v) => ok(v),
            Err(e) => err(&e),
        };
        let resp = match (m, seg) {
            ("POST", ["api", "skills", "reload"]) => ok(self.reload_skills()),
            ("GET", ["api", "v20", "templates"]) => ok(json!({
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
            })),
            ("POST", ["api", "v20", "spaces", "create"]) => wrap(
                self.create_space_template(body["template"].as_str().unwrap_or(""),
                                           body["name"].as_str().unwrap_or(""))),
            ("POST", ["api", "v20", "spaces", "export"]) => wrap(
                self.space_package_export(body["path"].as_str().unwrap_or(""),
                                          body["includeRecords"].as_bool().unwrap_or(false))),
            ("POST", ["api", "v20", "spaces", "preview"]) => wrap(
                Self::space_package_preview(&body["package"]).map(|mut v| { v["ok"] = json!(true); v })),
            ("POST", ["api", "v20", "spaces", "import"]) => wrap(
                self.space_package_import(&body["package"], body["name"].as_str().unwrap_or(""))),
            ("POST", ["api", "v20", "spaces", "customize"]) => wrap(
                self.customize_space(body["path"].as_str().unwrap_or(""),
                    body["title"].as_str(), body["subtitle"].as_str(), body["accent"].as_str())),
            ("POST", ["api", "v20", "connector", "export"]) => wrap(
                self.connector_export(body["name"].as_str().unwrap_or(""))),
            ("POST", ["api", "v20", "connector", "preview"]) => wrap(
                crate::v20::connector_import_preview(&body["package"])
                    .map(|mut v| { v["ok"] = json!(true); v })),
            ("POST", ["api", "v20", "connector", "import"]) => wrap(
                self.connector_import(&body["package"], &body["credentials"],
                    body["name"].as_str().unwrap_or(""),
                    body["overwrite"].as_bool().unwrap_or(false),
                    body["enable"].as_bool().unwrap_or(false),
                    body["test"].as_bool().unwrap_or(false))),
            ("POST", ["api", "v20", "bot", "export"]) => wrap(
                self.bot_package_export(body["includeSkills"].as_bool().unwrap_or(true),
                                        body["includeSchedules"].as_bool().unwrap_or(true))),
            ("POST", ["api", "v20", "bot", "preview"]) => wrap(
                crate::v20::bot_package_validate(&body["package"])
                    .map(|mut v| { v["ok"] = json!(true); v })),
            ("POST", ["api", "v20", "bot", "import"]) => wrap(
                self.bot_package_import(&body["package"],
                    body["applyPersona"].as_bool().unwrap_or(false),
                    body["overwriteSkills"].as_bool().unwrap_or(false))),
            ("POST", ["api", "v20", "bot", "apply-template"]) => {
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
            }
            ("GET", ["api", "v20", "schedule-templates"]) => ok(json!({
                "ok": true, "templates": Self::schedule_template_meta()})),
            ("POST", ["api", "v20", "schedule-templates", "apply"]) => wrap(
                self.apply_schedule_template(body["key"].as_str().unwrap_or(""),
                    body["name"].as_str().unwrap_or(""),
                    body["expr"].as_str().unwrap_or(""))),
            ("GET", ["api", "v20", "diagnostic"]) => wrap(self.diagnostic_package()),
            ("GET", ["api", "v20", "settings", "export"]) => wrap(self.settings_export()),
            ("POST", ["api", "v20", "settings", "preview"]) => {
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
            }
            ("POST", ["api", "v20", "settings", "import"]) => {
                // v0.21：區分「未帶 sections」（全部）與「sections: []」（不套用）
                let sections: Option<Vec<String>> = body.get("sections").map(|v| {
                    v.as_array().map(|a| a.iter()
                        .filter_map(|x| x.as_str().map(|s| s.to_string())).collect())
                        .unwrap_or_default()
                });
                wrap(self.settings_import(&body["package"], sections.as_deref()))
            }
            ("POST", ["api", "v20", "share", "network"]) => {
                // v0.22.4：分享包也受「先問我」規則管（先前此路由繞過，
                // 只靠 UI 確認框）；UI 確認後帶 approved=true。
                let conn_id = body["connectionId"].as_str().unwrap_or("");
                let rule = {
                    let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                    store.db.connections.iter().find(|c| c["id"].as_str() == Some(conn_id))
                        .map(|c| c["rule"].as_str().unwrap_or("ask").to_string())
                };
                if rule.as_deref() == Some("ask") && body["approved"].as_bool() != Some(true) {
                    err("分享規則為先問我：請主人確認要分享的內容後再送出")
                } else {
                    wrap(self.share_package_network(conn_id, &body["package"],
                        body["label"].as_str().unwrap_or("分享包"),
                        body["clientMsgId"].as_str().unwrap_or("")))
                }
            }
            ("GET", ["api", "v20", "share", "pending"]) => ok(json!({
                "ok": true, "pending": self.pending_shares()})),
            ("POST", ["api", "v20", "share", "pending", "get"]) => {
                let id = body["id"].as_str().unwrap_or("");
                let safe: String = id.chars()
                    .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect();
                if safe.is_empty() || safe != id {
                    return Some(err("待匯入分享包 id 不合法"));
                }
                let path = self.home.join(format!("workspace/library/imports/{}.json", safe));
                match fs::read_to_string(&path)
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
            }
            ("POST", ["api", "v20", "share", "pending", "delete"]) => {
                let id = body["id"].as_str().unwrap_or("");
                let safe: String = id.chars()
                    .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect();
                if safe.is_empty() || safe != id {
                    return Some(err("待匯入分享包 id 不合法"));
                }
                let path = self.home.join(format!("workspace/library/imports/{}.json", safe));
                match fs::remove_file(&path) {
                    Ok(()) => ok(json!({"ok": true})),
                    Err(_) => err("找不到待匯入分享包（可能已刪除）"),
                }
            }
            _ => return None,
        };
        Some(resp)
    }

}

pub(super) fn schedule_template(name: &str) -> Option<(&'static str, &'static str, &'static str, &'static str, &'static str, &'static str, &'static str)> {
    schedule_templates().into_iter().find(|t| t.0 == name)
        .map(|(_, title, prompt, kind, expr, target, mode, cat)| (title, prompt, kind, expr, target, mode, cat))
}
