// Phase3 拆分：自 src/app/settings.rs 機械搬移，行為不變。
#[allow(unused_imports)]
use super::*;


impl App {
    /// v0.7 桌面常駐設定（設定＞一般 桌面開關讀寫）：
    /// settings=desktop.json 五欄位；status=desktop-status.json 降級狀態；
    /// autostart 以 OS 實際狀態為準。
    pub(in crate::app) fn desktop_json(&self) -> Value {
        let settings = desktop::load_settings(&self.home);
        let status = effects::read_string(self.home.join("desktop-status.json"))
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
            "pendingApprovals": self.pending_helps.lock_recover().len(),
            "v12": {
                "vaultExists": crate::v12::vault_exists(&self.home),
                "vaultUnlocked": self.vault.lock_recover().is_some(),
                "locked": *self.idle_locked.lock_recover(),
                "telegramRunning": *self.telegram_running.lock_recover(),
                "imageModels": crate::v12::image_capable_models(&self.models.lock_recover()),
            },
        })
    }


    /// 儲存桌面設定：autostart 變更走 desktop::autostart_set 同步 OS；
    /// tray/hotkey 變更寫入 desktop.json，下次啟動生效（誠實回 notes）。
    pub(in crate::app) fn save_desktop(&self, body: &Value) -> Result<Value, String> {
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
            if let Some(shared) = self.desktop_shared.lock_recover().as_ref() {
                shared.paused.store(v, std::sync::atomic::Ordering::SeqCst);
                shared.write_status_file();
            }
        }
        desktop::save_settings(&self.home, &s)?;
        {
            let mut store = self.store.lock_recover();
            store.log_activity("desktop", "更新桌面常駐設定");
            store.save();
        }
        let mut out = self.desktop_json();
        out["ok"] = json!(true);
        out["notes"] = json!(notes);
        Ok(out)
    }


    // ---------- v0.10 更新機制（app 層）＋ v0.14 三檔模式/重啟接線 ----------
    pub(in crate::app) fn update_status_json(&self) -> Value {
        let s = crate::v10::load_update_settings(&self.home);
        let update_available = !s.last_latest.is_empty()
            && crate::v10::compare_versions(VERSION, &s.last_latest) < 0;
        let downloaded = update_available
            && s.downloaded_version == s.last_latest
            && crate::v10::staged_update_usable(&self.home, &s.downloaded_version);
        let pending = crate::v14::load_pending_update(&self.home);
        json!({"ok": true, "current": VERSION, "enabled": s.enabled,
            "sourceKind": s.source_kind, "sourceUrl": s.source_url,
            "project": s.project, "repo": s.repo,
            "tagPattern": s.tag_pattern, "assetPath": s.asset_path,
            "authKind": s.auth_kind, "authRef": s.auth_ref,
            "configured": s.configured(), "sourceLabel": s.source_label(),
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
            "note": "尋找更新版預設關閉，也不再預設連任何外部網站。先設定你自己的私人 GitLab、私人 Azure DevOps 或內網 manifest 位址，才可手動檢查；每日自動檢查要另外開啟。認證只填環境變數名稱或憑證庫條目名稱，不填值。更新模式：只通知（預設）/自動下載暫存/自動套用並由 supervisor 重啟（新版啟動失敗自動回退舊版）。自我更新會備份舊版並校驗 SHA256（來源有提供時）。"})
    }


    /// v0.24.3 認證解析：vault 條目值只在記憶體傳給 auth_headers，
    /// 不進設定檔/log/回傳。未設定來源時回 None，讓 check_update
    /// 先給「先設定來源」引導，不被憑證庫錯誤蓋掉。
    pub(super) fn update_vault_value(
        &self,
        s: &crate::v10::UpdateSettings,
    ) -> Result<Option<String>, String> {
        if s.auth_kind != "vault" || !s.configured() {
            return Ok(None);
        }
        let vault = self.vault.lock_recover();
        let (_pass, data) = vault.as_ref().ok_or_else(|| {
            format!(
                "憑證庫未解鎖，讀不到條目「{}」；下一步：到 設定＞資料 解鎖憑證庫，再檢查更新",
                s.auth_ref
            )
        })?;
        let entry = data.get(&s.auth_ref).ok_or_else(|| {
            format!(
                "憑證庫裡找不到條目「{}」；下一步：到 設定＞資料 新增該條目，或改認證方式",
                s.auth_ref
            )
        })?;
        Ok(Some(entry.value.clone()))
    }


    /// v0.14 下載新版並暫存（download/auto 模式與手動「下載」共用）：
    /// checksum 校驗後存 home/updates/，狀態進 Activity/Inbox/狀態列。
    pub(in crate::app) fn run_update_download(self: &Arc<Self>) -> Result<Value, String> {
        let s = crate::v10::load_update_settings(&self.home);
        let vault_value = self.update_vault_value(&s)?;
        let info = crate::v10::check_update(&s, VERSION, vault_value.as_deref())?;
        if info["updateAvailable"].as_bool() != Some(true) {
            return Err(format!("目前已是最新版（{}），不需下載", VERSION));
        }
        let latest = info["latest"].as_str().unwrap_or("").to_string();
        let headers = crate::v10::auth_headers(&s, vault_value.as_deref())?;
        let (bytes, verified, digest) = crate::v10::download_update_auth(
            info["assetUrl"].as_str().unwrap_or(""),
            info["checksumsUrl"].as_str().unwrap_or(""),
            info["assetName"].as_str().unwrap_or(""),
            &headers,
            info["sha256"].as_str().unwrap_or(""),
        )?;
        let path = crate::v10::stage_update_bytes(&self.home, &latest, &bytes)?;
        let mut s2 = crate::v10::load_update_settings(&self.home);
        s2.downloaded_version = latest.clone();
        s2.downloaded_at = util::now_ms();
        s2.last_latest = latest.clone();
        s2.last_error = String::new();
        let _ = crate::v10::save_update_settings(&self.home, &s2);
        {
            let mut store = self.store.lock_recover();
            store.log_activity("update", &format!(
                "新版 v{} 已下載暫存（{} bytes，checksum {}），尚未套用",
                latest, bytes.len(),
                if verified { "已校驗" } else { "來源未提供 SHA256 未校驗" }));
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
        effects::spawn_thread(|| {
            effects::pause(Duration::from_millis(500));
            effects::process_exit(crate::v14::RESTART_EXIT_CODE);
        });
        true
    }


    pub(in crate::app) fn run_update_check(&self) -> Result<Value, String> {
        let mut s = crate::v10::load_update_settings(&self.home);
        let result = self
            .update_vault_value(&s)
            .and_then(|v| crate::v10::check_update(&s, VERSION, v.as_deref()));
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
    pub(in crate::app) fn run_update_apply_opts(self: &Arc<Self>, restart: bool) -> Result<Value, String> {
        let s = crate::v10::load_update_settings(&self.home);
        let vault_value = self.update_vault_value(&s)?;
        let info = crate::v10::check_update(&s, VERSION, vault_value.as_deref())?;
        if info["updateAvailable"].as_bool() != Some(true) {
            return Err(format!("目前已是最新版（{}），不需更新", VERSION));
        }
        let headers = crate::v10::auth_headers(&s, vault_value.as_deref())?;
        let latest = info["latest"].as_str().unwrap_or("").to_string();
        let (bytes, verified, digest) =
            if s.downloaded_version == latest {
                match crate::v10::load_staged_update(&self.home, &latest) {
                    Some(staged) => {
                        let digest = crate::v09::sha256_hex(&staged);
                        (staged, true, digest)
                    }
                    None => crate::v10::download_update_auth(
                        info["assetUrl"].as_str().unwrap_or(""),
                        info["checksumsUrl"].as_str().unwrap_or(""),
                        info["assetName"].as_str().unwrap_or(""),
                        &headers,
                        info["sha256"].as_str().unwrap_or(""),
                    )?,
                }
            } else {
                crate::v10::download_update_auth(
                    info["assetUrl"].as_str().unwrap_or(""),
                    info["checksumsUrl"].as_str().unwrap_or(""),
                    info["assetName"].as_str().unwrap_or(""),
                    &headers,
                    info["sha256"].as_str().unwrap_or(""),
                )?
            };
        // MEOWSE_UPDATE_EXE：測試/特殊部署覆寫替換目標（預設目前執行檔）
        let exe = match effects::env_var("MEOWSE_UPDATE_EXE") {
            Ok(p) if !p.trim().is_empty() => std::path::PathBuf::from(p),
            _ => effects::current_exe()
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
            effects::log!("[update] 寫 update-pending.json 失敗：{}（回退需手動以備份還原）", e);
        }
        let restart_scheduled = restart && self.schedule_restart_after_update();
        {
            let mut store = self.store.lock_recover();
            store.log_activity("update", &format!(
                "自我更新 {} -> {}（checksum {}，舊版備份 {}），{}",
                VERSION, latest,
                if verified { "已校驗" } else { "來源未提供 SHA256 未校驗" },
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
                    if verified { "已校驗通過" } else { "來源未提供 SHA256，未校驗（誠實標示）" },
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


    pub(in crate::app) fn maybe_daily_update_check(self: &Arc<Self>, now: i64) {
        let s = crate::v10::load_update_settings(&self.home);
        // v0.24.3：自動檢查預設關；未設定來源也零請求、零 spawn
        if !s.enabled || !s.configured() || now - s.last_check_ms < 24 * 3600 * 1000 {
            return;
        }
        // 先寫 lastCheck 佔位，避免每 15 秒 tick 重複觸發
        let mut s2 = s.clone();
        s2.last_check_ms = now;
        let _ = crate::v10::save_update_settings(&self.home, &s2);
        let app = self.clone();
        effects::spawn_thread(move || {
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
                let mut store = app.store.lock_recover();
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
            let mut store = app.store.lock_recover();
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
            let mut vault = self.vault.lock_recover();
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
        let mut store = self.store.lock_recover();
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
            let store = self.store.lock_recover();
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
                if let Ok(content) = effects::read_string(s["path"].as_str().unwrap_or("")) {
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
        // 人設套用不依賴 schedules 存在（舊版包沒排程就默默不改名）
        {
            let empty: Vec<Value> = Vec::new();
            let schedules = package["schedules"].as_array().unwrap_or(&empty);
            let mut store = self.store.lock_recover();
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
            if apply_persona { store.sync_identity_file(); }
            store.log_activity("bot-template", &format!(
                "匯入 Bot 範本：技能 {}、排程 {}{}",
                imported_skills.len(), created_schedules.len(),
                if apply_persona { "、已套用人設" } else { "" }));
            store.save();
        }
        if apply_persona { self.broadcast_identity(); }
        Ok(json!({"ok": true,
            "importedSkills": imported_skills, "skippedSkills": skipped_skills,
            "createdSchedules": created_schedules, "skippedSchedules": skipped_schedules,
            "personaApplied": apply_persona,
            "message": "Bot 範本已匯入（同名技能/排程跳過不覆寫；匯入的排程預設停用，確認後再啟用）"}))
    }

}
