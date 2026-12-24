//! app::backup — 備份匯出/匯入、驗證與自動備份。
//! 自 src/app.rs 機械式拆出（v0.23.1）：方法本體逐字搬移，
//! 私有方法改 pub(super) 供 app 子模組互呼，行為不變。

#[allow(unused_imports)]
use super::*;

impl App {
    /// 每日版本檢查（scheduler tick 呼叫）：啟用且距上次 >24h 才查；
    /// 有新版進 Inbox（同版只通知一次）；離線只記 lastError 不吵。
    /// v0.11 排程自動加密備份：到期且記憶體中有密碼才跑；
    /// 無密碼/失敗時通知一次（Inbox + 原生/ntfy），不默默失敗。
    pub(super) fn maybe_auto_backup(self: &Arc<Self>, now: i64) {
        let settings = crate::v11::load_v11_settings(&self.home);
        if !settings.backup.auto_enabled {
            return;
        }
        let interval_ms = settings.backup.interval_hours.max(1) * 3_600_000;
        if now - settings.backup.last_auto_at < interval_ms {
            return;
        }
        // 先標記嘗試時間，避免每 15 秒重複失敗通知
        let mut s2 = settings.clone();
        s2.backup.last_auto_at = now;
        let _ = crate::v11::save_v11_settings(&self.home, &s2);
        let app = self.clone();
        std::thread::spawn(move || {
            match app.run_auto_backup() {
                Ok(msg) => {
                    let mut s3 = crate::v11::load_v11_settings(&app.home);
                    s3.backup.last_status = msg.clone();
                    let _ = crate::v11::save_v11_settings(&app.home, &s3);
                    let mut store = app.store.lock().unwrap_or_else(|e| e.into_inner());
                    store.log_activity("backup", &msg);
                    store.save();
                }
                Err(e) => {
                    let mut s3 = crate::v11::load_v11_settings(&app.home);
                    s3.backup.last_status = format!("自動備份失敗：{}", e);
                    let _ = crate::v11::save_v11_settings(&app.home, &s3);
                    let mut store = app.store.lock().unwrap_or_else(|e| e.into_inner());
                    store.db.inbox.insert(0, InboxItem {
                        id: util::new_id("inbox"),
                        title: "自動加密備份失敗".into(),
                        body: format!("{}。到 設定＞資料 檢查備份密碼（重啟後需重新輸入，密碼不落盤）與自動備份設定。", e),
                        source: "backup".into(), read: false, ts: util::now_ms(),
                    });
                    store.log_activity("backup", &format!("自動備份失敗：{}", e));
                    store.save();
                    drop(store);
                    app.broadcast("*", json!({"type":"inbox"}));
                    app.desktop_notify("自動加密備份失敗", &e, NotifyKind::Info, false, "schedule");
                }
            }
        });
    }

    /// 執行一次自動加密備份（寫 home/backups/，保留份數清理）
    pub fn run_auto_backup(&self) -> Result<String, String> {
        let passphrase = self
            .backup_passphrase
            .lock()
            .unwrap()
            .clone()
            .ok_or("自動備份密碼未設定（只存記憶體，重啟後需在 Settings 重新輸入）")?;
        let settings = crate::v11::load_v11_settings(&self.home);
        let plain = self.export_json()?;
        let encrypted = crate::v11::encrypt_backup(&plain, &passphrase)?;
        let dir = self.home.join("backups");
        std::fs::create_dir_all(&dir).map_err(|e| format!("建立 backups 目錄失敗：{}", e))?;
        let offset = self.store.lock().unwrap_or_else(|e| e.into_inner()).db.config.timezone_offset_minutes;
        let name = format!(
            "meowse-auto-backup-{}-{}.json",
            util::date_key(util::now_ms(), offset),
            util::now_ms()
        );
        util::atomic_write(&dir.join(&name), encrypted.as_bytes())
            .map_err(|e| format!("寫入自動備份失敗：{}", e))?;
        let removed = crate::v11::prune_auto_backups(&dir, settings.backup.keep);
        Ok(format!(
            "自動加密備份完成：backups/{}（{} bytes，保留 {} 份，清理舊備份 {} 份）",
            name,
            encrypted.len(),
            settings.backup.keep,
            removed
        ))
    }

    /// v0.7 備份含 workspace：db（含設定）+ 記憶 + workspace/spaces|library|
    /// uploads|.trash|.versions + skills + memory/ 全部檔案 + desktop 設定。
    /// 二進位以 base64 打包，逐檔 size+SHA-1 checksum 與整體 checksum 供
    /// 匯入完整性驗證。密鑰遮罩維持：connectors/MCP 只出遮罩版，$VAR 引用
    /// 原樣保留（不還原明文，匯入也不寫 mcp.json）。
    pub fn export_json(&self) -> Result<String, String> {
        let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
        let mut memory = serde_json::Map::new();
        for f in store.memory_files() {
            let rel = f["path"].as_str().unwrap_or("").to_string();
            if let Ok(c) = fs::read_to_string(self.home.join(&rel)) {
                memory.insert(rel, json!(c));
            }
        }
        let mut db_value = serde_json::to_value(&store.db).map_err(|e| e.to_string())?;
        if let Some(conns) = db_value.get_mut("connectors") {
            *conns = mask_value(conns);
        }
        // v0.21：備份不含 Network 共享密鑰明文（加密備份也一樣剝除，
        // 避免備份檔成為密鑰外洩面）。只留 secretRef/secretStorage：
        // 同機還原且 vault 條目還在→連線可續用；換機/條目遺失→需重新配對。
        let mut stripped_network = 0usize;
        if let Some(list) = db_value.get_mut("connections").and_then(|v| v.as_array_mut()) {
            for c in list.iter_mut() {
                if let Some(obj) = c.as_object_mut() {
                    if obj.remove("secret").is_some() {
                        stripped_network += 1;
                        // 剝除後若無 vault 引用，還原端誠實標 none（需重新配對）
                        if !obj.get("secretRef").and_then(|v| v.as_str())
                            .map(|x| !x.is_empty()).unwrap_or(false) {
                            obj.insert("secretStorage".into(), json!("none"));
                        }
                    }
                    obj.remove("secretStorageNote");
                    obj.remove("usedNonces");
                    obj.remove("recentMsgTs");
                }
            }
        }
        drop(store);
        // v0.13 備份前 checkpoint 所有 .db（databases + space data.db），單檔一致
        crate::v13::checkpoint_all(&self.home);
        let files = collect_backup_files(&self.home);
        let mut entries: Vec<Value> = Vec::new();
        let mut total: u64 = 0;
        let mut overall_input: Vec<u8> = Vec::new();
        for rel in &files {
            let data = fs::read(self.home.join(rel)).unwrap_or_default();
            let sum = sha1_hex(&data);
            total += data.len() as u64;
            overall_input.extend_from_slice(rel.as_bytes());
            overall_input.extend_from_slice(sum.as_bytes());
            entries.push(json!({"path": rel, "size": data.len(),
                                "checksum": sum,
                                "data": browser::base64_encode(&data)}));
        }
        let v = json!({
            "app": "meowse", "version": VERSION, "exportedAt": util::now_ms(),
            "db": db_value,
            "memory": memory,
            "workspace": {
                "files": entries,
                "fileCount": files.len(),
                "totalBytes": total,
                "checksum": sha1_hex(&overall_input),
                "note": "含 workspace/spaces（含 space data.db）、library（含語音）、uploads、.trash、.versions、databases（使用者 SQLite .db）、skills、memory/ 全部檔案。匯入衝突策略：同路徑覆蓋（覆蓋前先把現況完整備份為 backup-before-import-*.json）；本機有、備份沒有的檔案保留不刪。瀏覽器 profile/登入狀態與 Pi session 不在備份內。",
            },
            "settings": {
                "desktop": serde_json::to_value(desktop::load_settings(&self.home))
                    .unwrap_or(json!({})),
                "note": "desktop 設定匯入會寫回 desktop.json，但不會自動同步 OS 開機啟動註冊；換機後請在 設定＞一般 重新切換開機啟動。",
            },
            "networkNote": format!("Network 連線共享密鑰不入備份（本次剝除 {} 筆明文欄位；vault 條目本身也不在備份內）。同機還原且憑證庫條目還在時連線可續用；換機或條目遺失需刪除連線重新配對。", stripped_network),
            "mcp": self.mcp.list_json(),
            "mcpNote": "MCP 設定為遮罩版，密鑰未匯出；匯入不會還原 mcp.json，請在新機器重新填寫或用 $VAR 引用。",
            "browser": {
                "sites": browser::load_config(&self.home).sites,
                "evaluate": browser::load_config(&self.home).evaluate,
                "headless": browser::load_config(&self.home).headless,
            },
            "browserNote": "只匯出 per-site 權限與 evaluate/headless 設定；瀏覽器 profile 與登入狀態不匯出（留在本機 browser-profile）。",
        });
        serde_json::to_string_pretty(&v).map_err(|e| e.to_string())
    }

    /// 匯入還原：先驗證 workspace 完整性（檔案數/逐檔 size+checksum/整體
    /// checksum），不合格整包拒絕、不動現況；通過後先備份現況，再寫回
    /// db/記憶/browser/desktop/workspace 檔案。回傳還原摘要。
    /// 匯入入口：加密備份先解密驗證（錯密碼整包拒絕、不動現況），明文走原路徑
    pub fn import_any(&self, content: &str, passphrase: &str) -> Result<Value, String> {
        let (plain, encrypted) = Self::decrypt_backup_if_needed(content, passphrase)?;
        let mut v = self.import_json(&plain)?;
        if encrypted { v["decrypted"] = json!(true); }
        Ok(v)
    }

    pub(super) fn decrypt_backup_if_needed(content: &str, passphrase: &str)
        -> Result<(String, bool), String> {
        if crate::v11::is_encrypted_backup(content) {
            if passphrase.is_empty() {
                return Err("這是加密備份，還原需要輸入建立時密碼".into());
            }
            Ok((crate::v11::decrypt_backup(content, passphrase)?, true))
        } else {
            Ok((content.to_string(), false))
        }
    }

    /// v0.21 還原預覽：解密（若加密）+ 完整性驗證 + 內容摘要，
    /// 不修改任何現況。供 UI 引導流程第一步（看清要還原什麼）。
    pub fn backup_preview(&self, content: &str, passphrase: &str) -> Result<Value, String> {
        let (plain, encrypted) = Self::decrypt_backup_if_needed(content, passphrase)?;
        let checked = Self::validate_backup(&plain)?;
        Ok(self.backup_summary(&checked, encrypted, false))
    }

    /// v0.21 還原演練（dry-run）：完整驗證 + 模擬還原計畫
    /// （會覆寫哪些檔、本機獨有保留多少、警告清單），不寫入任何資料。
    /// 引導流程：preview → dry-run → 使用者確認 → /api/import。
    pub fn backup_dry_run(&self, content: &str, passphrase: &str) -> Result<Value, String> {
        let (plain, encrypted) = Self::decrypt_backup_if_needed(content, passphrase)?;
        let checked = Self::validate_backup(&plain)?;
        Ok(self.backup_summary(&checked, encrypted, true))
    }

    pub(super) fn backup_summary(&self, checked: &ValidatedBackup, encrypted: bool, dry_run: bool) -> Value {
        let v = &checked.value;
        let count = |key: &str| v["db"][key].as_array().map(|a| a.len()).unwrap_or(0);
        let conns = v["db"]["connections"].as_array().cloned().unwrap_or_default();
        let legacy_plain = conns.iter()
            .filter(|c| c["secret"].as_str().map(|s| !s.is_empty()).unwrap_or(false)).count();
        let with_ref = conns.iter()
            .filter(|c| c["secretRef"].as_str().map(|s| !s.is_empty()).unwrap_or(false)).count();
        let mut warnings: Vec<String> = Vec::new();
        if !checked.has_workspace {
            warnings.push("舊版備份不含 workspace：只還原 db/記憶/設定，交付物檔案未還原".into());
        }
        if legacy_plain > 0 {
            warnings.push(format!(
                "備份含 {} 筆舊版 Network 明文密鑰：還原後會嘗試遷移進憑證庫（未解鎖時標示待遷移）；此備份檔本身請妥善保管或刪除", legacy_plain));
        }
        if with_ref > 0 {
            warnings.push(format!(
                "{} 筆 Network 連線只帶 vault 引用：同機且憑證庫條目還在可續用，換機需重新配對", with_ref));
        }
        warnings.push("MCP/connector 密鑰為遮罩版，不還原；換機需重新填寫或用 $VAR/vault 引用".into());
        warnings.push("desktop 開機啟動註冊不自動同步，還原後請在設定＞一般重新切換".into());
        // 模擬覆寫計畫（dry-run 與 preview 共用；只 stat 不寫入）
        let mut overwrite: Vec<String> = Vec::new();
        let mut fresh = 0usize;
        for (rel, _) in &checked.files {
            if self.home.join(rel).exists() { overwrite.push(rel.clone()); } else { fresh += 1; }
        }
        let local_only = collect_backup_files(&self.home).iter()
            .filter(|rel| !checked.files.iter().any(|(r, _)| r == *rel)).count();
        json!({
            "ok": true, "dryRun": dry_run, "willModify": false,
            "encrypted": encrypted,
            "appVersion": v["version"], "exportedAt": v["exportedAt"],
            "hasWorkspace": checked.has_workspace,
            "counts": {
                "chats": count("chats"), "goals": count("goals"),
                "tracking": count("tracking"), "schedules": count("schedules"),
                "feed": count("feed"), "ideas": count("ideas"),
                "inbox": count("inbox"), "connections": conns.len(),
                "memoryFiles": v["memory"].as_object().map(|o| o.len()).unwrap_or(0),
            },
            "workspace": {
                "fileCount": checked.files.len(),
                "totalBytes": checked.files.iter().map(|(_, d)| d.len()).sum::<usize>(),
                "wouldOverwrite": overwrite.len(),
                "wouldCreate": fresh,
                "localOnlyKept": local_only,
                "overwriteSample": overwrite.iter().take(20).collect::<Vec<_>>(),
            },
            "network": {"connections": conns.len(), "withVaultRef": with_ref,
                        "legacyPlaintext": legacy_plain},
            "checks": [
                {"name": "格式", "ok": true, "detail": "Meowse 備份格式正確"},
                {"name": "完整性", "ok": true,
                 "detail": if checked.has_workspace {
                     "workspace 逐檔 size/checksum 與整體 checksum 驗證通過"
                 } else { "無 workspace 段，跳過檔案完整性驗證（舊版備份）" }},
                {"name": "db 可解析", "ok": true, "detail": "db 結構可還原"},
                {"name": "密鑰", "ok": legacy_plain == 0,
                 "detail": if legacy_plain == 0 { "備份不含 Network 明文密鑰" }
                           else { "備份含舊版明文密鑰，見警告" }},
            ],
            "warnings": warnings,
            "nextStep": if dry_run {
                "演練通過且未修改任何資料；確認後呼叫 POST /api/import 正式還原（還原前會自動備份現況）"
            } else {
                "預覽完成且未修改任何資料；建議先 POST /api/backup/dry-run 演練，再正式還原"
            },
        })
    }

    /// v0.21 備份狀態總覽（引導 UI 用）：自動備份設定/上次結果、
    /// backups/ 現有備份清單、vault 與 Network 密鑰存放狀態。
    pub fn backup_status(&self) -> Value {
        let settings = crate::v11::load_v11_settings(&self.home);
        let mut files: Vec<Value> = Vec::new();
        if let Ok(rd) = fs::read_dir(self.home.join("backups")) {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                if name.ends_with(".json") {
                    let meta = e.metadata().ok();
                    files.push(json!({"name": name,
                        "bytes": meta.as_ref().map(|m| m.len()).unwrap_or(0)}));
                }
            }
        }
        files.sort_by(|a, b| b["name"].as_str().cmp(&a["name"].as_str()));
        let (conn_total, conn_vault, conn_plain) = {
            let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            let total = store.db.connections.len();
            let plain = store.db.connections.iter()
                .filter(|c| c["secret"].as_str().map(|s| !s.is_empty()).unwrap_or(false)).count();
            let vaulted = store.db.connections.iter()
                .filter(|c| c["secretRef"].as_str().map(|s| !s.is_empty()).unwrap_or(false)).count();
            (total, vaulted, plain)
        };
        json!({
            "ok": true,
            "autoBackup": {
                "enabled": settings.backup.auto_enabled,
                "intervalHours": settings.backup.interval_hours,
                "keep": settings.backup.keep,
                "lastAutoAt": settings.backup.last_auto_at,
                "lastStatus": settings.backup.last_status,
                "passphraseSet": self.backup_passphrase.lock()
                    .unwrap_or_else(|e| e.into_inner()).is_some(),
                "note": "自動備份密碼只存記憶體，重啟後需重新輸入；備份寫入 backups/ 且為加密格式",
            },
            "backupFiles": files,
            "vault": {"exists": crate::v12::vault_exists(&self.home),
                      "unlocked": self.vault.lock().unwrap_or_else(|e| e.into_inner()).is_some()},
            "networkSecrets": {"connections": conn_total, "inVault": conn_vault,
                               "plaintextPending": conn_plain},
            "guide": [
                "匯出：POST /api/export（帶 passphrase=加密備份；不含 Network/MCP 明文密鑰）",
                "還原預覽：POST /api/backup/preview（只看摘要，不修改）",
                "還原演練：POST /api/backup/dry-run（完整驗證+覆寫計畫，不修改）",
                "正式還原：POST /api/import（還原前自動備份現況為 backup-before-import-*.json）",
            ],
        })
    }

    /// 備份完整驗證（preview/dry-run/import 共用）：格式、workspace
    /// 逐檔 size/checksum、整體 checksum、db 可解析。不合格整包拒絕。
    pub(super) fn validate_backup(content: &str) -> Result<ValidatedBackup, String> {
        let v: Value = serde_json::from_str(content).map_err(|e| format!("備份檔解析失敗：{}", e))?;
        if v["app"].as_str() != Some("meowse") {
            return Err("這不是 Meowse 備份檔".into());
        }
        // ---- 完整性驗證（舊版備份無 workspace 段：相容還原並明示）----
        let mut verified: Vec<(String, Vec<u8>)> = Vec::new();
        let has_workspace = v.get("workspace").is_some();
        if let Some(ws) = v.get("workspace") {
            let files = ws["files"].as_array()
                .ok_or("備份 workspace.files 格式錯誤")?;
            if ws["fileCount"].as_u64() != Some(files.len() as u64) {
                return Err(format!("備份完整性驗證失敗：fileCount {} 與實際檔案數 {} 不符，未還原",
                    ws["fileCount"], files.len()));
            }
            let mut overall_input: Vec<u8> = Vec::new();
            for f in files {
                let rel = f["path"].as_str().unwrap_or("").to_string();
                if !backup_path_allowed(&rel) {
                    return Err(format!("備份含不合法路徑「{}」，未還原", rel));
                }
                let data = browser::base64_decode(f["data"].as_str().unwrap_or(""))
                    .map_err(|e| format!("備份檔案 {} base64 損壞：{}，未還原", rel, e))?;
                if f["size"].as_u64() != Some(data.len() as u64) {
                    return Err(format!("備份完整性驗證失敗：{} 大小不符，未還原", rel));
                }
                let sum = sha1_hex(&data);
                if f["checksum"].as_str() != Some(sum.as_str()) {
                    return Err(format!("備份完整性驗證失敗：{} checksum 不符，未還原", rel));
                }
                overall_input.extend_from_slice(rel.as_bytes());
                overall_input.extend_from_slice(sum.as_bytes());
                verified.push((rel, data));
            }
            if ws["checksum"].as_str() != Some(sha1_hex(&overall_input).as_str()) {
                return Err("備份完整性驗證失敗：整體 checksum 不符，未還原".into());
            }
        }
        // db 必須可解析才算驗證通過（preview/dry-run 也擋壞 db）
        let _: Db = serde_json::from_value(v["db"].clone())
            .map_err(|e| format!("備份 db 結構損壞，未還原：{}", e))?;
        Ok(ValidatedBackup { value: v, files: verified, has_workspace })
    }

    pub fn import_json(&self, content: &str) -> Result<Value, String> {
        let checked = Self::validate_backup(content)?;
        let v = checked.value;
        let verified = checked.files;
        let has_workspace = checked.has_workspace;
        let db: Db = serde_json::from_value(v["db"].clone()).map_err(|e| e.to_string())?;
        // ---- 覆蓋前備份現況（衝突策略：同路徑覆蓋、本機多餘檔案保留）----
        let backup = self.export_json()?;
        let backup_name = format!("backup-before-import-{}.json", util::now_ms());
        let _ = util::atomic_write(&self.home.join(&backup_name), backup.as_bytes());
        {
            let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            store.db = db;
            store.save();
        }
        if let Some(b) = v.get("browser") {
            let mut cfg = browser::load_config(&self.home);
            if let Some(sites) = b["sites"].as_object() {
                cfg.sites = sites
                    .iter()
                    .filter_map(|(k, val)| val.as_str().map(|p| (k.clone(), p.to_string())))
                    .collect();
            }
            if let Some(e) = b["evaluate"].as_str() {
                if ["ask", "off", "allow"].contains(&e) {
                    cfg.evaluate = e.to_string();
                }
            }
            if let Some(h) = b["headless"].as_bool() {
                cfg.headless = h;
            }
            let _ = browser::save_config(&self.home, &cfg);
        }
        if let Some(memory) = v["memory"].as_object() {
            let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            for (rel, c) in memory {
                if let (Some(p), Some(text)) = (store.safe_path(rel), c.as_str()) {
                    let _ = util::atomic_write(&p, text.as_bytes());
                }
            }
        }
        // workspace 檔案寫回（已驗證）
        let mut restored = 0usize;
        for (rel, data) in &verified {
            util::atomic_write(&self.home.join(rel), data)
                .map_err(|e| format!("還原檔案 {} 失敗：{}", rel, e))?;
            if rel.ends_with(".db") {
                // 清掉舊 WAL/SHM，避免與還原後主檔不一致
                let _ = fs::remove_file(self.home.join(format!("{}-wal", rel)));
                let _ = fs::remove_file(self.home.join(format!("{}-shm", rel)));
            }
            restored += 1;
        }
        // desktop 設定寫回（不自動同步 OS 開機啟動，見 export note）
        if let Some(d) = v["settings"]["desktop"].as_object() {
            if let Ok(s) = serde_json::from_value::<desktop::DesktopSettings>(
                Value::Object(d.clone()))
            {
                let _ = desktop::save_settings(&self.home, &s);
                if let Some(shared) = self.desktop_shared.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
                    shared.paused.store(s.proactive_paused,
                        std::sync::atomic::Ordering::SeqCst);
                }
            }
        }
        {
            let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            store.log_activity("backup", &format!(
                "匯入還原完成：workspace 檔案 {} 個（現況已備份 {}）", restored, backup_name));
            store.save();
        }
        // v0.21 還原後 Network 密鑰狀態：舊備份明文→嘗試遷移進 vault；
        // secretRef 指向不存在條目（vault 已解鎖可查）→標 vault-entry-missing
        let migration = self.migrate_network_secrets();
        {
            // 先收引用（store 鎖）再查 vault，避免鎖順序相反
            let refs: Vec<(String, String)> = {
                let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                store.db.connections.iter().filter_map(|c| {
                    let reference = c["secretRef"].as_str().filter(|x| !x.is_empty())?;
                    if c["secret"].as_str().map(|x| !x.is_empty()).unwrap_or(false) {
                        return None;
                    }
                    Some((c["id"].as_str().unwrap_or("").to_string(),
                          reference.strip_prefix("vault:").unwrap_or(reference).to_string()))
                }).collect()
            };
            let missing: Vec<String> = {
                let vault = self.vault.lock().unwrap_or_else(|e| e.into_inner());
                match vault.as_ref() {
                    Some((_, data)) => refs.into_iter()
                        .filter(|(_, name)| data.get(name).is_none())
                        .map(|(id, _)| id).collect(),
                    None => Vec::new(),
                }
            };
            if !missing.is_empty() {
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                for c in store.db.connections.iter_mut() {
                    if missing.iter().any(|id| c["id"].as_str() == Some(id.as_str())) {
                        c["secretStorage"] = json!("vault-entry-missing");
                        c["secretStorageNote"] = json!(
                            "還原後憑證庫缺少此連線密鑰條目（換機或條目已刪），請刪除連線重新配對");
                    }
                }
                store.save();
            }
        }
        Ok(json!({"ok": true, "restoredFiles": restored,
                  "hasWorkspace": has_workspace,
                  "backupBeforeImport": backup_name,
                  "networkSecretMigration": migration,
                  "note": if has_workspace {
                      "已還原 db/記憶/workspace/skills/desktop 設定；同路徑已覆蓋、本機多餘檔案保留；MCP 密鑰未還原（遮罩版），開機啟動需在 Settings 重新切換。"
                  } else {
                      "舊版備份不含 workspace：只還原 db/記憶/設定，交付物檔案未還原。"
                  }}))
    }

}

/// 已通過完整驗證的備份（preview/dry-run/import 共用）
pub(super) struct ValidatedBackup {
    value: Value,
    files: Vec<(String, Vec<u8>)>,
    has_workspace: bool,
}

/// 備份收集根目錄（相對 home）；memory/ 全檔、skills 全檔、workspace 五區
pub(super) fn collect_backup_files(home: &std::path::Path) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    fn walk(home: &std::path::Path, dir: &std::path::Path,
            out: &mut Vec<String>, depth: u32) {
        if depth > 8 { return; }
        if let Ok(rd) = fs::read_dir(dir) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(home, &p, out, depth + 1);
                } else if let Ok(rel) = p.strip_prefix(home) {
                    let rel = rel.to_string_lossy().replace('\\', "/");
                    // WAL 已 checkpoint 併回主檔；-wal/-shm 不入備份（避免不一致還原）
                    if rel.ends_with(".db-wal") || rel.ends_with(".db-shm") { continue; }
                    out.push(rel);
                }
            }
        }
    }
    for root in ["workspace/spaces", "workspace/library", "workspace/uploads",
                 "workspace/.trash", "workspace/.versions", "workspace/databases",
                 "skills", "memory"] {
        walk(home, &home.join(root), &mut out, 0);
    }
    out.sort();
    out.dedup();
    out
}

/// 匯入路徑白名單：只允許備份根目錄內的相對路徑
pub(super) fn backup_path_allowed(rel: &str) -> bool {
    if rel.contains("..") || rel.contains('\\') || rel.starts_with('/') {
        return false;
    }
    ["workspace/spaces/", "workspace/library/", "workspace/uploads/",
     "workspace/.trash/", "workspace/.versions/", "workspace/databases/",
     "skills/", "memory/"]
        .iter().any(|p| rel.starts_with(p))
}

pub(super) fn sha1_hex(data: &[u8]) -> String {
    browser::sha1(data).iter().map(|b| format!("{:02x}", b)).collect()
}

pub(super) fn mask_value(v: &Value) -> Value {
    match v {
        Value::Object(map) => {
            let mut out = serde_json::Map::new();
            for (k, val) in map {
                let lk = k.to_lowercase();
                if (lk.contains("key") || lk.contains("token") || lk.contains("secret") || lk.contains("password"))
                    && val.as_str().map(|s| !s.is_empty()).unwrap_or(false)
                {
                    out.insert(k.clone(), json!("••••••（已遮罩）"));
                } else {
                    out.insert(k.clone(), mask_value(val));
                }
            }
            Value::Object(out)
        }
        Value::Array(a) => Value::Array(a.iter().map(mask_value).collect()),
        other => other.clone(),
    }
}
