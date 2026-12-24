//! app::network — Meowse Network 連線、邀請、簽章訊息與區網 listener。
//! 自 src/app.rs 機械式拆出（v0.23.1）：方法本體逐字搬移，
//! 私有方法改 pub(super) 供 app 子模組互呼，行為不變。

#[allow(unused_imports)]
use super::*;

impl App {
    pub(super) fn authorized(&self, req: &Request) -> bool {
        let presented = req
            .query
            .get("token")
            .cloned()
            .or_else(|| req.header("x-meowse-token").map(|t| t.to_string()))
            .unwrap_or_default();
        if presented.is_empty() {
            // 受限開啟連結不帶主 token，ftoken 檢查在下方仍須執行
            if !(req.method == "GET" && req.path == "/api/spaces/file"
                && req.query.contains_key("ftoken")) {
                return false;
            }
        }
        let current = self.token_override.lock().unwrap_or_else(|e| e.into_inner()).clone()
            .unwrap_or_else(|| self.token.clone());
        if crate::v11::ct_eq(presented.as_bytes(), current.as_bytes()) {
            return true;
        }
        // v0.20.1 agent 範圍受限短期 token：只准白名單端點
        if agent_token_allowed(&req.method, &req.path) {
            let now = util::now_ms();
            let mut map = self.agent_tokens.lock().unwrap_or_else(|e| e.into_inner());
            map.retain(|_, exp| *exp > now);
            if map.contains_key(&presented) {
                return true;
            }
        }
        // v0.20.1 Space 受限開啟連結：只准該檔 GET（ftoken 參數）
        if req.method == "GET" && req.path == "/api/spaces/file" {
            if let Some(ft) = req.query.get("ftoken") {
                let want = req.query.get("path").cloned().unwrap_or_default();
                let now = util::now_ms();
                let mut map = self.file_tokens.lock().unwrap_or_else(|e| e.into_inner());
                map.retain(|_, (_, exp)| *exp > now);
                if let Some((path, _)) = map.get(ft) {
                    if *path == want {
                        return true;
                    }
                }
            }
        }
        // v0.11 區網裝置 token：只在區網模式開啟時生效，可撤銷
        let settings = crate::v11::load_v11_settings(&self.home);
        if settings.lan.enabled {
            if let Some(id) = crate::v11::verify_lan_token(&self.home, &presented) {
                crate::v11::touch_lan_token(&self.home, &id);
                return true;
            }
        }
        false
    }

    /// 授權失敗限流：同 IP 一分鐘內失敗 20 次後暫時拒絕（防區網暴力猜 token）
    pub(super) fn auth_rate_limited(&self, peer: &str) -> bool {
        let now = util::now_ms();
        let mut map = self.auth_failures.lock().unwrap_or_else(|e| e.into_inner());
        map.retain(|_, (_, start)| now - *start <= 60_000);
        let entry = map.entry(peer.to_string()).or_insert((0, now));
        entry.0 >= 20
    }

    pub(super) fn record_auth_failure(&self, peer: &str) {
        let now = util::now_ms();
        let mut map = self.auth_failures.lock().unwrap_or_else(|e| e.into_inner());
        map.retain(|_, (_, start)| now - *start <= 60_000);
        let entry = map.entry(peer.to_string()).or_insert((0, now));
        entry.0 += 1;
    }

    /// v0.11 啟動區網 listener（0.0.0.0:lan.port，TLS 預設開、無憑證自動自簽）
    pub fn start_lan_server(self: &Arc<Self>) -> Result<Value, String> {
        if self.lan_stop.lock().unwrap_or_else(|e| e.into_inner()).is_some() {
            return Ok(self.lan_status_json());
        }
        let settings = crate::v11::load_v11_settings(&self.home);
        let port = settings.lan.port;
        let tls = if settings.lan.use_tls {
            match crate::v11::load_tls_config(&self.home)? {
                Some((cfg, _info)) => Some(Arc::new(cfg)),
                None => {
                    // 首次啟用自動產生自簽憑證（SAN 含本機與區網 IP）
                    let mut sans = vec!["localhost".to_string(), "127.0.0.1".to_string()];
                    sans.extend(crate::v11::lan_ipv4_addresses());
                    crate::v11::generate_and_store_cert(&self.home, "Meowse LAN", &sans, 825)?;
                    let (cfg, _info) = crate::v11::load_tls_config(&self.home)?
                        .ok_or("憑證產生後載入失敗")?;
                    Some(Arc::new(cfg))
                }
            }
        } else {
            None
        };
        // 先試綁確認埠可用，再交給 serve_bind
        {
            let probe = std::net::TcpListener::bind(("0.0.0.0", port))
                .map_err(|e| format!("區網埠 {} 無法綁定：{}（換一個埠再試）", port, e))?;
            drop(probe);
        }
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let app = self.clone();
        let handler: crate::http::Handler =
            Arc::new(move |req: Request| -> Response { app.handle(req) });
        let stop2 = stop.clone();
        std::thread::spawn(move || {
            let _ = crate::http::serve_bind("0.0.0.0", port, handler, stop2, tls);
        });
        *self.lan_stop.lock().unwrap_or_else(|e| e.into_inner()) = Some(stop);
        {
            let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            store.log_activity(
                "lan",
                &format!(
                    "區網存取已開啟：0.0.0.0:{}（{}）",
                    port,
                    if settings.lan.use_tls { "HTTPS 自簽" } else { "HTTP 明文" }
                ),
            );
            store.save();
        }
        Ok(self.lan_status_json())
    }

    pub fn stop_lan_server(&self) {
        if let Some(stop) = self.lan_stop.lock().unwrap_or_else(|e| e.into_inner()).take() {
            stop.store(true, std::sync::atomic::Ordering::SeqCst);
            let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            store.log_activity("lan", "區網存取已關閉");
            store.save();
        }
    }

    pub fn lan_status_json(&self) -> Value {
        let settings = crate::v11::load_v11_settings(&self.home);
        let running = self.lan_stop.lock().unwrap_or_else(|e| e.into_inner()).is_some();
        let scheme = if settings.lan.use_tls { "https" } else { "http" };
        let mut urls: Vec<String> = crate::v11::lan_ipv4_addresses()
            .iter()
            .map(|ip| format!("{}://{}:{}/", scheme, ip, settings.lan.port))
            .collect();
        urls.push(format!("{}://127.0.0.1:{}/", scheme, settings.lan.port));
        let cert = match crate::v11::load_tls_config(&self.home) {
            Ok(Some((_, info))) => crate::v11::cert_info_json(&info),
            Ok(None) => json!(null),
            Err(e) => json!({"error": e}),
        };
        json!({
            "enabled": settings.lan.enabled,
            "running": running,
            "port": settings.lan.port,
            "useTls": settings.lan.use_tls,
            "urls": urls,
            "cert": cert,
            "tokens": crate::v11::lan_tokens_public(&self.home),
            "warning": "⚠️ 區網模式開啟後，同一網路的裝置可用裝置 token 存取全部對話/記憶/排程。只在信任的網路開啟；token 外洩立即撤銷；自簽憑證瀏覽器會警告，核對指紋後再繼續。公司網路請先確認資安政策。",
        })
    }

    // ================= v0.19 Meowse Network（助理連線） =================
    // 本地優先：同區網/VPN 直連，無雲端 relay；雙方需有可達位址（區網模式
    // 或自架反向代理）。邀請碼一次性（只存 hash、24h 過期）；連線後訊息以
    // 共享密鑰 HMAC-SHA256 簽章（ts+nonce 防重放）；分享規則預設 ask（先問主人）。
    // v0.21：共享密鑰移入加密憑證庫（條目 network-<connId>-<hash>，kind=network），
    // 連線只留 secretRef + secretStorage；vault 未建立/未解鎖時無法加密，
    // 明文暫留並標 plaintext-pending-vault，解鎖/建立 vault 時自動遷移；
    // 遷移成功才清 data.json 明文並強制 compaction 截斷 journal（舊明文
    // 不殘留在 journal 歷史行），失敗保留明文並誠實標示。

    /// 連線密鑰在 vault 的條目名（確定性；hash 後綴防 sanitized 碰撞）
    pub(super) fn network_vault_entry_name(conn_id: &str) -> String {
        let clean: String = conn_id.chars()
            .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') { c } else { '-' })
            .take(40).collect();
        let hash = crate::v09::sha256_hex(conn_id.as_bytes());
        format!("network-{}-{}", clean.trim_matches('-'), &hash[..8])
    }

    /// 把一筆連線密鑰寫入 vault（需已解鎖）。先寫克隆再落盤，落盤成功
    /// 才換記憶體——失敗時記憶體與磁碟都不變，呼叫端可安全保留明文。
    pub(super) fn vault_store_network_secret(&self, conn_id: &str, value: &str) -> Result<String, String> {
        let name = Self::network_vault_entry_name(conn_id);
        let mut vault = self.vault.lock().unwrap_or_else(|e| e.into_inner());
        let (pass, data) = vault.as_mut().ok_or_else(|| {
            if crate::v12::vault_exists(&self.home) {
                "憑證庫未解鎖".to_string()
            } else {
                "憑證庫尚未建立".to_string()
            }
        })?;
        let mut next = data.clone();
        next.upsert(&name, "network", value, "allow")?;
        crate::v12::vault_save(&self.home, pass, &next)?;
        *data = next;
        Ok(format!("vault:{}", name))
    }

    /// 移除連線在 vault 的密鑰條目（斷線/被新連線取代時）。
    /// 回傳是否已移除（vault 未解鎖時回 false，條目留待解鎖後手動清）。
    pub(super) fn vault_remove_network_secret(&self, conn_id: &str) -> bool {
        let name = Self::network_vault_entry_name(conn_id);
        let mut vault = self.vault.lock().unwrap_or_else(|e| e.into_inner());
        let Some((pass, data)) = vault.as_mut() else { return false };
        if data.get(&name).is_none() { return true; }
        let mut next = data.clone();
        next.remove(&name);
        match crate::v12::vault_save(&self.home, pass, &next) {
            Ok(()) => { *data = next; true }
            Err(_) => false,
        }
    }

    /// 新連線落盤前決定密鑰存放：vault 可用→只留 secretRef；
    /// 不可用→明文暫留 + 誠實標示（不假裝已加密）。
    pub(super) fn apply_network_secret_storage(&self, conn: &mut Value, value: &str) {
        let conn_id = conn["id"].as_str().unwrap_or("").to_string();
        match self.vault_store_network_secret(&conn_id, value) {
            Ok(reference) => {
                if let Some(obj) = conn.as_object_mut() { obj.remove("secret"); }
                conn["secretRef"] = json!(reference);
                conn["secretStorage"] = json!("vault");
                if let Some(obj) = conn.as_object_mut() { obj.remove("secretStorageNote"); }
            }
            Err(e) => {
                conn["secret"] = json!(value);
                conn["secretStorage"] = json!("plaintext-pending-vault");
                conn["secretStorageNote"] = json!(format!(
                    "共享密鑰暫以明文存於本機 data.json（{}）；建立/解鎖憑證庫後自動遷移加密。請保護資料目錄權限。", e));
            }
        }
    }

    /// 簽章/驗證讀密鑰：優先 vault secretRef；舊資料明文 secret 相容；
    /// 兩者皆無或 vault 未解鎖/條目遺失→誠實 Err（不以空字串簽章）。
    pub(super) fn network_secret_for(&self, conn: &Value) -> Result<String, String> {
        if let Some(reference) = conn["secretRef"].as_str().filter(|s| !s.is_empty()) {
            let name = reference.strip_prefix("vault:").unwrap_or(reference);
            let vault = self.vault.lock().unwrap_or_else(|e| e.into_inner());
            return match vault.as_ref() {
                Some((_, data)) => data.get(name).map(|e| e.value.clone())
                    .ok_or_else(|| format!(
                        "憑證庫缺少此連線的密鑰條目「{}」（可能已刪除或還原自其他機器），請刪除連線重新配對", name)),
                None => Err(if crate::v12::vault_exists(&self.home) {
                    "憑證庫未解鎖，無法使用連線密鑰（設定＞資料＞憑證庫解鎖後重試）".into()
                } else {
                    "憑證庫不存在但連線引用了 vault 密鑰，請刪除連線重新配對".into()
                }),
            };
        }
        match conn["secret"].as_str().filter(|s| !s.is_empty()) {
            Some(v) => Ok(v.to_string()),
            None => Err("此連線沒有可用密鑰（備份還原不含密鑰），請刪除連線重新配對".into()),
        }
    }

    /// 舊明文密鑰遷移：啟動（keychain 自動解鎖後）、vault 建立/解鎖、
    /// 備份還原後呼叫。vault 不可用→只標 pending 不動明文；
    /// 可用→整批寫 vault 成功後才清明文 + compaction 截斷 journal。
    pub(super) fn migrate_network_secrets(&self) -> Value {
        let pending: Vec<(String, String)> = {
            let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            store.db.connections.iter().filter_map(|c| {
                let v = c["secret"].as_str().filter(|s| !s.is_empty())?;
                Some((c["id"].as_str().unwrap_or("").to_string(), v.to_string()))
            }).collect()
        };
        if pending.is_empty() {
            return json!({"migrated": 0, "pending": 0, "journalPurged": true});
        }
        // 整批寫入 vault（克隆→落盤→換記憶體；任一步失敗整批不遷移）
        let batch: Result<Vec<(String, String)>, String> = (|| {
            let mut vault = self.vault.lock().unwrap_or_else(|e| e.into_inner());
            let (pass, data) = vault.as_mut().ok_or_else(|| {
                if crate::v12::vault_exists(&self.home) {
                    "憑證庫未解鎖".to_string()
                } else {
                    "憑證庫尚未建立".to_string()
                }
            })?;
            let mut next = data.clone();
            let mut refs = Vec::new();
            for (conn_id, value) in &pending {
                let name = Self::network_vault_entry_name(conn_id);
                next.upsert(&name, "network", value, "allow")?;
                refs.push((conn_id.clone(), format!("vault:{}", name)));
            }
            crate::v12::vault_save(&self.home, pass, &next)?;
            *data = next;
            Ok(refs)
        })();
        match batch {
            Ok(refs) => {
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                for (conn_id, reference) in &refs {
                    if let Some(c) = store.db.connections.iter_mut()
                        .find(|c| c["id"].as_str() == Some(conn_id.as_str())) {
                        if let Some(obj) = c.as_object_mut() {
                            obj.remove("secret");
                            obj.remove("secretStorageNote");
                        }
                        c["secretRef"] = json!(reference);
                        c["secretStorage"] = json!("vault");
                    }
                }
                store.log_activity("network", &format!(
                    "已把 {} 條連線共享密鑰遷移進加密憑證庫，data.json 明文已清除", refs.len()));
                let save_ok = store.try_save().is_ok();
                // 強制 compaction：截斷含舊明文的 journal 歷史行
                let purged = save_ok && store.try_compact().is_ok();
                json!({"migrated": refs.len(), "pending": 0, "journalPurged": purged,
                       "note": if purged { "明文已清除（含 journal 歷史行）" }
                               else { "密鑰已進憑證庫、data.json 明文已清除，但 journal 截斷失敗，舊明文可能殘留在 data.journal.jsonl，請檢查磁碟後重啟再試" }})
            }
            Err(e) => {
                // 失敗保留明文並誠實標示（只補標記，不動密鑰本身）
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                let mut changed = false;
                for c in store.db.connections.iter_mut() {
                    if c["secret"].as_str().map(|s| !s.is_empty()).unwrap_or(false)
                        && c["secretStorage"].as_str() != Some("plaintext-pending-vault") {
                        c["secretStorage"] = json!("plaintext-pending-vault");
                        c["secretStorageNote"] = json!(format!(
                            "共享密鑰暫以明文存於本機 data.json（{}）；建立/解鎖憑證庫後自動遷移加密。請保護資料目錄權限。", e));
                        changed = true;
                    }
                }
                if changed { store.save(); }
                json!({"migrated": 0, "pending": pending.len(), "journalPurged": false,
                       "note": format!("密鑰遷移未執行（{}），明文保留並已標示", e)})
            }
        }
    }

    pub(super) fn network_identity(&self) -> (String, String, String) {
        let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
        if store.db.config.network_peer_id.is_empty() {
            store.db.config.network_peer_id = format!("peer-{}", util::new_id(""));
            store.save();
        }
        (store.db.config.network_peer_id.clone(),
         store.db.config.network_owner_name.clone(),
         store.db.config.assistant_name.clone())
    }

    pub(super) fn network_public(&self) -> Value {
        let (peer_id, owner, assistant) = self.network_identity();
        // 先取 vault 狀態再握 store 鎖，避免與遷移路徑鎖順序相反
        let vault_unlocked = self.vault.lock().unwrap_or_else(|e| e.into_inner()).is_some();
        let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
        let conns: Vec<Value> = store.db.connections.iter().map(|c| json!({
            "id": c["id"], "peerId": c["peerId"], "ownerName": c["ownerName"],
            "assistantName": c["assistantName"], "endpoint": c["endpoint"],
            "rule": c["rule"], "blocked": c["blocked"], "createdAt": c["createdAt"],
            "lastSeenAt": c["lastSeenAt"], "chatId": c["chatId"],
            "secretStorage": c["secretStorage"].as_str().unwrap_or(
                if c["secretRef"].as_str().map(|s| !s.is_empty()).unwrap_or(false) { "vault" }
                else if c["secret"].as_str().map(|s| !s.is_empty()).unwrap_or(false) { "plaintext-pending-vault" }
                else { "none" }),
            "secretRef": c["secretRef"],
        })).collect();
        let pending_plain = conns.iter()
            .filter(|c| c["secretStorage"].as_str() == Some("plaintext-pending-vault")).count();
        let secret_note = if pending_plain > 0 {
            format!("注意：{} 條連線的共享密鑰暫以明文存於本機 data.json（憑證庫未建立/未解鎖），建立/解鎖憑證庫後會自動遷移加密；請保護資料目錄權限，疑似外洩請封鎖並重新連線換密鑰。", pending_plain)
        } else if conns.is_empty() {
            "連線共享密鑰會存入加密憑證庫（需先建立/解鎖憑證庫；未解鎖時暫以明文保存並標示，解鎖後自動遷移）。".to_string()
        } else {
            "連線共享密鑰已存入加密憑證庫，data.json 只留引用；憑證庫未解鎖時無法簽章/驗證訊息。疑似外洩請封鎖並重新連線換密鑰。".to_string()
        };
        json!({"peerId": peer_id, "ownerName": owner, "assistantName": assistant,
               "endpoint": store.db.config.network_endpoint, "connections": conns,
               "vaultExists": crate::v12::vault_exists(&self.home),
               "vaultUnlocked": vault_unlocked,
               "note": format!("本地優先直連（同區網/VPN 或可達位址），無雲端 relay；雙方離線或位址不可達時訊息送不到，不假裝跟雲端相同。{}", secret_note)})
    }

    pub(super) fn network_create_invite(&self, endpoint: &str) -> Result<Value, String> {
        let endpoint = endpoint.trim().trim_end_matches('/').to_string();
        if !(endpoint.starts_with("http://") || endpoint.starts_with("https://")) {
            return Err("請填對方能連到的你的位址（例如區網 http://192.168.1.10:7789）".into());
        }
        let (peer_id, owner, assistant) = self.network_identity();
        let code = crate::v11::random_hex(16)?;
        let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
        store.db.config.network_endpoint = endpoint.clone();
        store.db.network_invites.retain(|i| i["expiresAt"].as_i64().unwrap_or(0) > util::now_ms() && i["used"].as_bool() != Some(true));
        store.db.network_invites.push(json!({
            "codeHash": crate::v09::sha256_hex(code.as_bytes()),
            "expiresAt": util::now_ms() + 24 * 3600 * 1000, "used": false,
        }));
        store.save();
        let invite = json!({"v": 1, "endpoint": endpoint, "code": code,
            "peerId": peer_id, "ownerName": owner, "assistantName": assistant});
        let encoded = crate::browser::base64_encode(invite.to_string().as_bytes());
        Ok(json!({"ok": true, "invite": format!("meowse-invite:{}", encoded),
                  "expiresAt": util::now_ms() + 24 * 3600 * 1000}))
    }

    pub(super) fn network_accept_invite(&self, invite_text: &str, my_endpoint: &str) -> Result<Value, String> {
        let raw = invite_text.trim().strip_prefix("meowse-invite:").unwrap_or(invite_text.trim());
        let bytes = crate::browser::base64_decode(raw).map_err(|_| "邀請碼格式不正確".to_string())?;
        let invite: Value = serde_json::from_slice(&bytes).map_err(|_| "邀請碼格式不正確".to_string())?;
        let endpoint = invite["endpoint"].as_str().unwrap_or("").trim_end_matches('/').to_string();
        let code = invite["code"].as_str().unwrap_or("").to_string();
        if endpoint.is_empty() || code.is_empty() { return Err("邀請碼缺位址或代碼".into()); }
        let my_endpoint = my_endpoint.trim().trim_end_matches('/').to_string();
        if !(my_endpoint.starts_with("http://") || my_endpoint.starts_with("https://")) {
            return Err("請填對方能連到的你的位址".into());
        }
        let (peer_id, owner, assistant) = self.network_identity();
        let secret = crate::v11::random_hex(32)?;
        let hello = json!({"code": code, "peerId": peer_id, "ownerName": owner,
            "assistantName": assistant, "endpoint": my_endpoint, "secret": secret});
        // 逾時 60s：對方 hello 處理含 vault 加密落盤（PBKDF2），慢機器需時間
        let (status, _h, body) = crate::v12::http_request_raw("POST",
            &format!("{}/api/network/hello", endpoint),
            &[("Content-Type".into(), "application/json".into())],
            hello.to_string().as_bytes(), 60)
            .map_err(|e| format!("連不到對方助理（{}）：{}。確認雙方在同一區網/VPN、區網模式已開、位址正確。", endpoint, e))?;
        let resp: Value = serde_json::from_slice(&body).unwrap_or(json!({}));
        if status != 200 || resp["ok"].as_bool() != Some(true) {
            return Err(resp["error"].as_str().unwrap_or("對方拒絕或邀請碼已失效").to_string());
        }
        let mut conn = json!({
            "id": util::new_id("conn"), "peerId": invite["peerId"],
            "ownerName": invite["ownerName"], "assistantName": invite["assistantName"],
            "endpoint": endpoint, "rule": "ask", "blocked": false,
            "createdAt": util::now_ms(), "lastSeenAt": util::now_ms(), "chatId": "",
        });
        // v0.21：密鑰先進 vault 再落盤（vault 不可用才明文暫留+標示）
        self.apply_network_secret_storage(&mut conn, &secret);
        let replaced_ids: Vec<String> = {
            let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            store.db.connections.iter()
                .filter(|c| c["peerId"] == conn["peerId"])
                .filter_map(|c| c["id"].as_str().map(|s| s.to_string())).collect()
        };
        let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
        store.db.config.network_endpoint = my_endpoint;
        store.db.connections.retain(|c| c["peerId"] != conn["peerId"]);
        store.db.connections.push(conn.clone());
        store.log_activity("network", &format!("已與 {} 的助理連線", conn["ownerName"].as_str().unwrap_or("對方")));
        store.save();
        drop(store);
        // 被取代的舊連線密鑰條目一併清掉（vault 未解鎖時留待手動清）
        for old_id in &replaced_ids { self.vault_remove_network_secret(old_id); }
        Ok(json!({"ok": true, "connection": {"id": conn["id"], "ownerName": conn["ownerName"],
            "assistantName": conn["assistantName"], "rule": "ask",
            "secretStorage": conn["secretStorage"]}}))
    }

    /// 對方助理打來的 hello（免 token，靠一次性邀請碼驗證）
    /// v0.20.1：per-IP 限流＋欄位驗證（secret 長度、peerId 格式/重複、endpoint scheme）
    pub(super) fn network_hello(&self, body: &Value, peer_ip: &str) -> Response {
        {
            let now = util::now_ms();
            let mut map = self.hello_attempts.lock().unwrap_or_else(|e| e.into_inner());
            map.retain(|_, (_, start)| now - *start <= 60_000);
            let entry = map.entry(peer_ip.to_string()).or_insert((0, now));
            entry.0 += 1;
            if entry.0 > 10 {
                return Response::json(429, &json!({"ok": false,
                    "error": "hello 嘗試太頻繁，請一分鐘後再試"}));
            }
        }
        let code = body["code"].as_str().unwrap_or("");
        let peer_id = body["peerId"].as_str().unwrap_or("");
        let secret = body["secret"].as_str().unwrap_or("");
        let endpoint = body["endpoint"].as_str().unwrap_or("");
        let owner = body["ownerName"].as_str().unwrap_or("");
        let assistant = body["assistantName"].as_str().unwrap_or("");
        let peer_ok = (8..=128).contains(&peer_id.len())
            && peer_id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ':'));
        let secret_ok = secret.len() >= 32 && secret.len() <= 256
            && secret.chars().all(|c| c.is_ascii_hexdigit());
        let endpoint_ok = (endpoint.starts_with("http://") || endpoint.starts_with("https://"))
            && endpoint.len() <= 300 && !endpoint.contains('@');
        if code.is_empty() || code.len() > 128 || !peer_ok || !secret_ok || !endpoint_ok
            || owner.chars().count() > 80 || assistant.chars().count() > 80 {
            return Response::json(400, &json!({"ok": false, "error": "hello 欄位不合法"}));
        }
        let hash = crate::v09::sha256_hex(code.as_bytes());
        // v0.21 兩階段：先唯讀驗證邀請碼（未授權者不能往 vault 塞條目），
        // 密鑰進 vault 後再握鎖重新驗證+消耗邀請碼+落盤；第二階段失敗
        // 清掉剛寫的 vault 條目，不留孤兒。
        let now = util::now_ms();
        {
            let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            if store.db.connections.iter().any(|c| c["peerId"].as_str() == Some(peer_id)) {
                return Response::json(409, &json!({"ok": false,
                    "error": "此 peerId 已有連線；如需重新連線，請先在設定＞連線刪除舊連線"}));
            }
            let valid = store.db.network_invites.iter().any(|i|
                i["codeHash"].as_str() == Some(hash.as_str())
                && i["used"].as_bool() != Some(true)
                && i["expiresAt"].as_i64().unwrap_or(0) > now);
            if !valid {
                return Response::json(403, &json!({"ok": false, "error": "邀請碼無效、已使用或已過期"}));
            }
        }
        let mut conn = json!({
            "id": util::new_id("conn"), "peerId": peer_id,
            "ownerName": owner, "assistantName": assistant,
            "endpoint": endpoint.trim_end_matches('/'),
            "rule": "ask", "blocked": false, "createdAt": now, "lastSeenAt": now, "chatId": "",
        });
        self.apply_network_secret_storage(&mut conn, secret);
        let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
        let idx = store.db.network_invites.iter().position(|i|
            i["codeHash"].as_str() == Some(hash.as_str())
            && i["used"].as_bool() != Some(true)
            && i["expiresAt"].as_i64().unwrap_or(0) > now);
        if idx.is_none()
            || store.db.connections.iter().any(|c| c["peerId"].as_str() == Some(peer_id)) {
            drop(store);
            self.vault_remove_network_secret(conn["id"].as_str().unwrap_or(""));
            return Response::json(403, &json!({"ok": false, "error": "邀請碼無效、已使用或已過期"}));
        }
        store.db.network_invites[idx.unwrap()]["used"] = json!(true);
        store.db.connections.push(conn.clone());
        store.db.inbox.push(crate::store::InboxItem {
            id: util::new_id("inbox"),
            title: format!("已與 {} 的助理連線", conn["ownerName"].as_str().unwrap_or("對方")),
            body: "分享規則預設「先問我」：對方請求不會自動授權，可在設定＞連線調整或封鎖。".into(),
            source: "network".into(), read: false, ts: now,
        });
        store.log_activity("network", "接受助理連線邀請");
        store.save();
        drop(store);
        self.broadcast("*", json!({"type": "inbox"}));
        Response::json(200, &json!({"ok": true}))
    }

    /// v0.20.1 簽章 v2：涵蓋 fromPeerId＋kind，防竄改種類/冒名轉送
    pub(super) fn network_sign(secret: &str, from: &str, kind: &str, ts: i64, nonce: &str, text: &str) -> String {
        let mac = crate::v11::hmac_sha256(secret.as_bytes(),
            &[b"meowse-network-v2", from.as_bytes(), kind.as_bytes(),
              ts.to_string().as_bytes(), nonce.as_bytes(), text.as_bytes()]);
        mac.iter().map(|b| format!("{:02x}", b)).collect()
    }

    /// v0.22.4：client_msg_id 為冪等鍵（重送同一則不重複進對方對話）；
    /// payload 附目前名字與可達位址，讓對方改名/換位址後自動跟上
    /// （位址更新在接收端以來源 IP 驗證，見 network_message）。
    pub(super) fn network_send(&self, conn_id: &str, kind: &str, text: &str,
                    client_msg_id: &str) -> Result<Value, String> {
        let conn = {
            let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            store.db.connections.iter().find(|c| c["id"].as_str() == Some(conn_id)).cloned()
                .ok_or("找不到連線")?
        };
        if conn["blocked"].as_bool() == Some(true) { return Err("此連線已封鎖".into()); }
        let (peer_id, owner, assistant) = self.network_identity();
        let my_endpoint = {
            let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            store.db.config.network_endpoint.clone()
        };
        let ts = util::now_ms();
        let nonce = crate::v11::random_hex(8)?;
        let signing_value = self.network_secret_for(&conn)?;
        let sig = Self::network_sign(&signing_value, &peer_id, kind, ts, &nonce, text);
        let msg_id = if client_msg_id.trim().is_empty() {
            util::new_id("netmsg")
        } else {
            client_msg_id.trim().chars().take(80).collect()
        };
        let payload = json!({"fromPeerId": peer_id, "kind": kind, "text": text,
                             "ts": ts, "nonce": nonce, "sig": sig, "msgId": msg_id,
                             "ownerName": owner, "assistantName": assistant,
                             "endpoint": my_endpoint});
        let endpoint = conn["endpoint"].as_str().unwrap_or("").trim_end_matches('/');
        let (status, _h, body) = crate::v12::http_request_raw("POST",
            &format!("{}/api/network/message", endpoint),
            &[("Content-Type".into(), "application/json".into())],
            payload.to_string().as_bytes(), 30)
            .map_err(|e| format!("送不到對方助理：{}（對方可能離線或位址不可達）", e))?;
        let resp: Value = serde_json::from_slice(&body).unwrap_or(json!({}));
        if status != 200 || resp["ok"].as_bool() != Some(true) {
            return Err(resp["error"].as_str().unwrap_or("對方拒絕訊息").to_string());
        }
        let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(c) = store.db.connections.iter_mut().find(|c| c["id"].as_str() == Some(conn_id)) {
            c["lastSeenAt"] = json!(ts);
        }
        store.save();
        Ok(json!({"ok": true, "duplicate": resp["duplicate"].as_bool().unwrap_or(false),
                  "message": if resp["duplicate"].as_bool() == Some(true) {
                      "對方已收到過這則（重送去重，未重複顯示）"
                  } else { "已送到對方助理" }}))
    }

    /// 對方助理打來的訊息（免 token，靠 HMAC 簽章＋連線狀態驗證）
    pub(super) fn network_message(&self, body: &Value, peer_ip: &str) -> Response {
        let from = body["fromPeerId"].as_str().unwrap_or("");
        let text = body["text"].as_str().unwrap_or("");
        let kind = body["kind"].as_str().unwrap_or("message");
        let ts = body["ts"].as_i64().unwrap_or(0);
        let nonce = body["nonce"].as_str().unwrap_or("");
        let sig = body["sig"].as_str().unwrap_or("");
        let max_len = if kind == "share-package" { 600_000 } else { 8000 };
        if text.is_empty() || text.chars().count() > max_len {
            return Response::json(400, &json!({"ok": false, "error": "訊息為空或過長"}));
        }
        if (util::now_ms() - ts).abs() > 5 * 60 * 1000 {
            return Response::json(403, &json!({"ok": false, "error": "訊息時間戳過期（防重放）"}));
        }
        // 先克隆連線、放掉 store 鎖再讀 vault 密鑰（鎖順序一致），
        // 驗證通過後重新握鎖並確認連線仍存在。
        let conn = {
            let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            match store.db.connections.iter().find(|c| c["peerId"].as_str() == Some(from)).cloned() {
                Some(c) => c,
                None => return Response::json(403, &json!({"ok": false, "error": "未連線的助理"})),
            }
        };
        if conn["blocked"].as_bool() == Some(true) {
            return Response::json(403, &json!({"ok": false, "error": "已被封鎖"}));
        }
        let verify_value = match self.network_secret_for(&conn) {
            Ok(v) => v,
            Err(e) => return Response::json(503, &json!({"ok": false, "error": e})),
        };
        let expect = Self::network_sign(&verify_value, from, kind, ts, nonce, text);
        if !crate::v11::ct_eq(expect.as_bytes(), sig.as_bytes()) {
            return Response::json(403, &json!({"ok": false, "error": "簽章驗證失敗"}));
        }
        let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
        if !store.db.connections.iter().any(|c| c["peerId"].as_str() == Some(from)) {
            return Response::json(403, &json!({"ok": false, "error": "未連線的助理"}));
        }
        // v0.20.1 nonce 已用集合（窗內持久化於連線）＋per-peer 速率限制
        let now = util::now_ms();
        if nonce.is_empty() || nonce.len() > 64 {
            return Response::json(400, &json!({"ok": false, "error": "nonce 不合法"}));
        }
        // v0.22.4 冪等去重：同 msgId 重送（回應遺失後重試）不重複進對話/
        // 收件匣/待匯入區，回 duplicate 讓送出端知道已收到。
        let msg_id = body["msgId"].as_str().unwrap_or("").trim().to_string();
        {
            let conn_mut = store.db.connections.iter_mut()
                .find(|c| c["peerId"].as_str() == Some(from)).unwrap();
            let mut used: Vec<Value> = conn_mut["usedNonces"].as_array().cloned()
                .unwrap_or_default().into_iter()
                .filter(|u| u["ts"].as_i64().unwrap_or(0) > now - 10 * 60 * 1000).collect();
            if used.iter().any(|u| u["nonce"].as_str() == Some(nonce)) {
                return Response::json(403, &json!({"ok": false,
                    "error": "nonce 已使用（疑似重放），已拒絕"}));
            }
            let mut seen_ids: Vec<String> = conn_mut["recentMsgIds"].as_array()
                .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect())
                .unwrap_or_default();
            if !msg_id.is_empty() && msg_id.len() <= 80 && seen_ids.contains(&msg_id) {
                used.push(json!({"nonce": nonce, "ts": now}));
                conn_mut["usedNonces"] = json!(used);
                store.save();
                return Response::json(200, &json!({"ok": true, "duplicate": true,
                    "note": "已收到過這則，未重複顯示"}));
            }
            let mut recent: Vec<i64> = conn_mut["recentMsgTs"].as_array()
                .map(|a| a.iter().filter_map(|x| x.as_i64())
                    .filter(|t| *t > now - 60_000).collect())
                .unwrap_or_default();
            // v0.22.4：20/分太低，正常連續協調/分享會被擋；已驗證的
            // 連線 peer 放寬到 60/分，仍防失控灌爆。
            if recent.len() >= 60 {
                return Response::json(429, &json!({"ok": false,
                    "error": "訊息太頻繁，請稍後再試"}));
            }
            used.push(json!({"nonce": nonce, "ts": now}));
            recent.push(now);
            conn_mut["usedNonces"] = json!(used);
            conn_mut["recentMsgTs"] = json!(recent);
            if !msg_id.is_empty() && msg_id.len() <= 80 {
                seen_ids.push(msg_id);
                if seen_ids.len() > 200 {
                    seen_ids.drain(..seen_ids.len() - 200);
                }
                conn_mut["recentMsgIds"] = json!(seen_ids);
            }
            // v0.22.4 改名/換位址跟上：名字只影響顯示，簽章已驗證送出者
            // 身分；位址只接受 host 與來源 IP 相同者，避免被導向第三方。
            for (field, key) in [("ownerName", "ownerName"), ("assistantName", "assistantName")] {
                if let Some(v) = body[field].as_str() {
                    let v = v.trim();
                    if !v.is_empty() && v.chars().count() <= 80 {
                        conn_mut[key] = json!(v);
                    }
                }
            }
            if let Some(ep) = body["endpoint"].as_str() {
                let ep = ep.trim().trim_end_matches('/');
                let host = ep.split("://").nth(1).unwrap_or("")
                    .split('/').next().unwrap_or("");
                let host = if let Some(rest) = host.strip_prefix('[') {
                    rest.split(']').next().unwrap_or("")
                } else {
                    host.split(':').next().unwrap_or("")
                };
                if (ep.starts_with("http://") || ep.starts_with("https://"))
                    && ep.len() <= 300 && !ep.contains('@') && host == peer_ip {
                    conn_mut["endpoint"] = json!(ep);
                }
            }
            conn_mut["lastSeenAt"] = json!(now);
        }
        let (owner, assistant, rule) = {
            let c = store.db.connections.iter()
                .find(|c| c["peerId"].as_str() == Some(from)).unwrap();
            (c["ownerName"].as_str().unwrap_or("對方").to_string(),
             c["assistantName"].as_str().unwrap_or("助理").to_string(),
             c["rule"].as_str().unwrap_or("ask").to_string())
        };
        // 找/建與對方助理的對話，訊息標示來源
        let chat_id = {
            let existing = conn["chatId"].as_str().unwrap_or("").to_string();
            if !existing.is_empty() && store.db.chats.iter().any(|c| c.id == existing) {
                // 改名後專屬對話標題跟上；只改仍是自動標題形狀者，
                // 使用者自己改過的標題不覆蓋。
                if let Some(chat) = store.db.chats.iter_mut().find(|c| c.id == existing) {
                    if chat.title.ends_with(" 的助理）") {
                        chat.title = format!("{}（{} 的助理）", assistant, owner);
                    }
                }
                existing
            } else {
                let id = util::new_id("chat");
                store.db.chats.push(crate::store::Chat {
                    id: id.clone(), title: format!("{}（{} 的助理）", assistant, owner),
                    created_at: now, updated_at: now, ..Default::default()
                });
                if let Some(c) = store.db.connections.iter_mut().find(|c| c["peerId"].as_str() == Some(from)) {
                    c["chatId"] = json!(id);
                }
                id
            }
        };
        let label = match kind {
            "question" => "提問", "relay" => "傳話", "coordination" => "協調",
            "todo" => "待辦", "request" => "請求", "share-package" => "分享包", _ => "訊息",
        };
        // v0.20 分享包：不自動安裝，存待匯入區等主人預覽確認
        let mut display_text = text.to_string();
        if kind == "share-package" {
            // v0.20.1 robust 解析：接受 {label,package} wrapper，也接受
            // package 本體；package 缺失/無 kind 不存死包，誠實告知。
            let parsed = serde_json::from_str::<Value>(text).ok();
            let extracted = parsed.as_ref().and_then(|wrapper| {
                let pkg = if wrapper["package"].is_object() {
                    wrapper["package"].clone()
                } else if wrapper["kind"].as_str()
                    .map(|k| k.starts_with("meowse-") && k != "meowse-share")
                    .unwrap_or(false) {
                    wrapper.clone()
                } else {
                    return None;
                };
                let kind_ok = pkg["kind"].as_str()
                    .map(|k| k.starts_with("meowse-")).unwrap_or(false);
                if !kind_ok { return None; }
                let label = wrapper["label"].as_str()
                    .filter(|l| !l.trim().is_empty())
                    .map(|l| l.to_string())
                    .unwrap_or_else(|| format!("{} 分享包",
                        pkg["name"].as_str()
                            .or_else(|| pkg["persona"]["name"].as_str())
                            .unwrap_or("未命名")));
                Some((label, pkg))
            });
            match extracted {
                Some((pkg_label, package)) => {
                    let dir = self.home.join("workspace/library/imports");
                    let id = util::new_id("share");
                    let pkg_kind = package["kind"].as_str().unwrap_or("").to_string();
                    let pkg_name = package["name"].as_str()
                        .or_else(|| package["persona"]["name"].as_str())
                        .or_else(|| package["title"].as_str())
                        .unwrap_or("").to_string();
                    let saved = json!({"label": pkg_label, "from": owner,
                        "receivedAt": now, "packageKind": pkg_kind,
                        "packageName": pkg_name, "package": package});
                    let write = fs::create_dir_all(&dir).map_err(|e| e.to_string())
                        .and_then(|_| util::atomic_write(
                            &dir.join(format!("{}.json", id)),
                            saved.to_string().as_bytes()).map_err(|e| e.to_string()));
                    display_text = match write {
                        Ok(()) => format!("傳來{}，已存入待匯入區。請到設定＞分享與範本預覽後再決定是否匯入（不會自動安裝）。", pkg_label),
                        Err(e) => format!("傳來{}，但存入待匯入區失敗（{}），請對方重傳。", pkg_label, e),
                    };
                }
                None => {
                    display_text = "傳來一個格式不正確的分享包（缺少 package 或 kind），已忽略，未存入待匯入區。".to_string();
                }
            }
        }
        if let Some(chat) = store.db.chats.iter_mut().find(|c| c.id == chat_id) {
            chat.messages.push(crate::store::Msg {
                id: util::new_id("msg"), role: "assistant".into(),
                text: format!("【{} 的助理・{}】{}", owner, label, display_text),
                ts: now, ..Default::default()
            });
            chat.updated_at = now;
        }
        // 待辦互通基礎：規則允許協調時直接建追蹤；ask 時只進收件匣等主人決定
        let mut note = String::new();
        if kind == "todo" {
            if rule == "coordination" || rule == "work" {
                store.db.tracking.push(crate::store::Tracking {
                    id: util::new_id("track"), title: text.chars().take(80).collect(),
                    detail: format!("來自 {} 的助理", owner), status: "active".into(),
                    created_at: now, ..Default::default()
                });
                note = "已建立追蹤事項".into();
            } else {
                note = "分享規則為先問我：未自動建立待辦，請主人決定".into();
            }
        }
        if kind == "request" && rule == "ask" {
            note = "對方請求已送達，未自動授權任何資訊；回覆前請主人確認要分享什麼".into();
        }
        store.db.inbox.push(crate::store::InboxItem {
            id: util::new_id("inbox"),
            title: format!("{} 的助理傳來{}", owner, label),
            body: if kind == "share-package" { display_text.chars().take(220).collect() }
                  else if note.is_empty() { text.chars().take(220).collect() }
                  else { format!("{}（{}）", text.chars().take(160).collect::<String>(), note) },
            source: "network".into(), read: false, ts: now,
        });
        store.log_activity("network-in", &format!("收到 {} 的助理{}", owner, label));
        store.save();
        drop(store);
        self.broadcast("*", json!({"type": "inbox"}));
        self.broadcast(&chat_id, json!({"type": "reload", "chatId": chat_id}));
        Response::json(200, &json!({"ok": true, "note": note}))
    }

    pub(super) fn share_package_network(&self, conn_id: &str, package: &Value, label: &str,
                             client_msg_id: &str) -> Result<Value, String> {
        crate::v20::package_scan_gate(package)?;
        let text = json!({"kind": "meowse-share", "label": label, "package": package}).to_string();
        if text.len() > 600_000 {
            return Err("分享包過大（上限約 600KB），請改用匯出檔案傳送".into());
        }
        self.network_send(conn_id, "share-package", &text, client_msg_id)
    }

    pub(super) fn pending_shares(&self) -> Vec<Value> {
        let dir = self.home.join("workspace/library/imports");
        let mut out = Vec::new();
        if let Ok(rd) = fs::read_dir(&dir) {
            for e in rd.flatten() {
                let p = e.path();
                if p.extension().map(|x| x == "json").unwrap_or(false) {
                    if let Ok(content) = fs::read_to_string(&p) {
                        if let Ok(v) = serde_json::from_str::<Value>(&content) {
                            out.push(json!({
                                "id": p.file_stem().unwrap_or_default().to_string_lossy(),
                                "label": v["label"], "from": v["from"],
                                "receivedAt": v["receivedAt"],
                                "packageKind": v["packageKind"].as_str()
                                    .filter(|k| !k.is_empty())
                                    .unwrap_or_else(|| v["package"]["kind"].as_str().unwrap_or("")),
                                "packageName": v["packageName"].as_str()
                                    .filter(|n| !n.is_empty())
                                    .or_else(|| v["package"]["name"].as_str())
                                    .or_else(|| v["package"]["persona"]["name"].as_str())
                                    .unwrap_or(""),
                            }));
                        }
                    }
                }
            }
        }
        out.sort_by_key(|v| -v["receivedAt"].as_i64().unwrap_or(0));
        out
    }

}
