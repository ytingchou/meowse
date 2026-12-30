//! Phase5：自 network.rs 逐字搬移（行為不變）。
#[allow(unused_imports)]
use crate::app::*;

impl App {
    pub(crate) fn network_identity(&self) -> (String, String, String) {
        let mut store = self.store.lock_recover();
        if store.db.config.network_peer_id.is_empty() {
            store.db.config.network_peer_id = format!("peer-{}", util::new_id(""));
            store.save();
        }
        (store.db.config.network_peer_id.clone(),
         store.db.config.network_owner_name.clone(),
         store.db.config.assistant_name.clone())
    }

    pub(crate) fn network_public(&self) -> Value {
        let (peer_id, owner, assistant) = self.network_identity();
        // 先取 vault 狀態再握 store 鎖，避免與遷移路徑鎖順序相反
        let vault_unlocked = self.vault.lock_recover().is_some();
        let my_address = self.my_address_json();
        let summary = self.network_summary();
        let store = self.store.lock_recover();
        let conns: Vec<Value> = store.db.connections.iter().map(|c| json!({
            "id": c["id"], "peerId": c["peerId"], "ownerName": c["ownerName"],
            "assistantName": c["assistantName"], "endpoint": c["endpoint"],
            "endpoints": c["endpoints"], "alias": c["alias"],
            "rule": c["rule"], "blocked": c["blocked"], "createdAt": c["createdAt"],
            "lastSeenAt": c["lastSeenAt"], "chatId": c["chatId"],
            "peerVersion": c["peerVersion"],
            "outboxCount": c["outbox"].as_array().map(|a| a.len()).unwrap_or(0),
            "presence": self.presence_of(c["id"].as_str().unwrap_or("")),
            "autoScope": c["autoScope"],
            "collabSessions": c["collabSessions"].as_array().map(|a| {
                let start = a.len().saturating_sub(5);
                Value::Array(a[start..].to_vec())
            }).unwrap_or(json!([])),
            "autoLog": c["autoLog"].as_array().map(|a| {
                let start = a.len().saturating_sub(20);
                Value::Array(a[start..].to_vec())
            }).unwrap_or(json!([])),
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
               "myAddress": my_address, "summary": summary,
               "vaultExists": crate::v12::vault_exists(&self.home),
               "vaultUnlocked": vault_unlocked,
               "note": format!("內網直連（同區網/VPN）、http 同一個 port，不用 https、不用另外開 port，也不用開區網裝置存取。無雲端 relay；對方離線時訊息送不到、不假裝送達，狀態列會顯示離線並自動重試。{}", secret_note)})
    }

    pub(crate) fn network_create_invite(&self, endpoint: &str) -> Result<Value, String> {
        // v0.24.12：一鍵產生——位址空值自動偵測（區網 IP＋主 port、http）；
        // 誤填舊區網 TLS port / 內網 https 自動修正並告知。
        let (endpoint, note) = self.normalize_my_endpoint(endpoint)?;
        let (peer_id, owner, assistant) = self.network_identity();
        let code = crate::v11::random_hex(16)?;
        let alternates = super::presence::sanitize_alternates(
            &self.my_address_json()["candidates"].as_array()
                .map(|a| a.iter().filter_map(|c| c.as_str().map(|s| s.to_string())).collect::<Vec<String>>())
                .unwrap_or_default(), &endpoint);
        let mut store = self.store.lock_recover();
        store.db.config.network_endpoint = endpoint.clone();
        store.db.network_invites.retain(|i| i["expiresAt"].as_i64().unwrap_or(0) > util::now_ms() && i["used"].as_bool() != Some(true));
        store.db.network_invites.push(json!({
            "codeHash": crate::v09::sha256_hex(code.as_bytes()),
            "expiresAt": util::now_ms() + 24 * 3600 * 1000, "used": false,
        }));
        store.save();
        drop(store);
        let invite = json!({"v": 2, "endpoint": endpoint, "endpoints": alternates,
            "code": code, "peerId": peer_id, "ownerName": owner,
            "assistantName": assistant, "version": VERSION});
        let encoded = crate::browser::base64_encode(invite.to_string().as_bytes());
        let invite_text = format!("meowse-invite:{}", encoded);
        let who = if owner.trim().is_empty() { "我".to_string() } else { owner.clone() };
        let share_text = format!(
            "{}邀請你連他的 Meowse 助理：打開 Meowse 設定＞連線，把下面整段貼上按「接受並連線」就好（24 小時內有效、只能用一次；兩台要在同一個區網/VPN，http 同一個 port，不用 https）：\n{}",
            who, invite_text);
        Ok(json!({"ok": true, "invite": invite_text, "shareText": share_text,
                  "endpoint": endpoint, "note": note,
                  "expiresAt": util::now_ms() + 24 * 3600 * 1000}))
    }

    pub(crate) fn network_accept_invite(&self, invite_text: &str, my_endpoint: &str) -> Result<Value, String> {
        // v0.24.12：整段邀請文字直接貼上即可，自動摘出 meowse-invite: 代碼
        let raw = match invite_text.find("meowse-invite:") {
            Some(i) => invite_text[i + "meowse-invite:".len()..]
                .split_whitespace().next().unwrap_or(""),
            None => invite_text.trim(),
        };
        let bytes = crate::browser::base64_decode(raw)
            .map_err(|_| "邀請文字格式不正確：請把對方給的整段文字完整貼上，不要截斷".to_string())?;
        let invite: Value = serde_json::from_slice(&bytes)
            .map_err(|_| "邀請文字格式不正確：請把對方給的整段文字完整貼上，不要截斷".to_string())?;
        let mut endpoint = invite["endpoint"].as_str().unwrap_or("")
            .trim_end_matches('/').to_string();
        let code = invite["code"].as_str().unwrap_or("").to_string();
        if endpoint.is_empty() || code.is_empty() {
            return Err("邀請文字缺位址或代碼：請對方重新產生一組邀請".into());
        }
        // 我的位址空值自動偵測（區網 IP＋主 port）；誤填自動修正
        let (my_endpoint, my_note) = self.normalize_my_endpoint(my_endpoint)?;
        // 配對前先健康檢查：連不上就白話診斷，不消耗邀請碼
        let mut corrected_note: Option<String> = None;
        if let Err(d) = self.probe_health(&endpoint, 5) {
            // 舊版邀請誤填區網 TLS port（7789）時，自動試主 port 7788
            let mut fixed = None;
            if d["code"].as_str() == Some("refused") {
                if let Ok((_, host, port, _)) =
                    super::presence::parse_endpoint(&endpoint, 7788) {
                    if port == 7789 {
                        let cand = format!("http://{}:7788", host);
                        if self.probe_health(&cand, 5).is_ok() { fixed = Some(cand); }
                    }
                }
            }
            match fixed {
                Some(cand) => {
                    corrected_note = Some(format!(
                        "邀請裡的位址是舊的 7789 port，已自動改用主 port 連上 {}。", cand));
                    endpoint = cand;
                }
                None => return Err(format!("{}。下一步：{}",
                    d["title"].as_str().unwrap_or("連不到對方"),
                    d["nextStep"].as_str().unwrap_or(""))),
            }
        }
        let (peer_id, owner, assistant) = self.network_identity();
        let secret = crate::v11::random_hex(32)?;
        let my_alternates = super::presence::sanitize_alternates(
            &self.my_address_json()["candidates"].as_array()
                .map(|a| a.iter().filter_map(|c| c.as_str().map(|s| s.to_string())).collect::<Vec<String>>())
                .unwrap_or_default(), &my_endpoint);
        let hello = json!({"code": code, "peerId": peer_id, "ownerName": owner,
            "assistantName": assistant, "endpoint": my_endpoint,
            "endpoints": my_alternates, "version": VERSION, "secret": secret});
        // 逾時 60s：對方 hello 處理含 vault 加密落盤（PBKDF2），慢機器需時間
        let (status, _h, body) = crate::v12::http_request_raw("POST",
            &format!("{}/api/network/hello", endpoint),
            &[("Content-Type".into(), "application/json".into())],
            hello.to_string().as_bytes(), 60)
            .map_err(|e| {
                let d = super::presence::classify_transport_error(&endpoint, &e);
                format!("{}。下一步：{}", d["title"].as_str().unwrap_or(""),
                    d["nextStep"].as_str().unwrap_or(""))
            })?;
        let resp: Value = serde_json::from_slice(&body).unwrap_or(json!({}));
        if status != 200 || resp["ok"].as_bool() != Some(true) {
            let d = super::presence::classify_peer_error(status,
                resp["error"].as_str().unwrap_or("對方拒絕或邀請碼已失效"));
            return Err(format!("{}。下一步：{}", d["title"].as_str().unwrap_or(""),
                d["nextStep"].as_str().unwrap_or("")));
        }
        let peer_alternates: Vec<String> = resp["endpoints"].as_array()
            .map(|a| a.iter().filter_map(|c| c.as_str().map(|s| s.to_string())).collect::<Vec<String>>())
            .unwrap_or_else(|| invite["endpoints"].as_array()
                .map(|a| a.iter().filter_map(|c| c.as_str().map(|s| s.to_string())).collect::<Vec<String>>())
                .unwrap_or_default());
        let mut conn = json!({
            "id": util::new_id("conn"), "peerId": invite["peerId"],
            "ownerName": invite["ownerName"], "assistantName": invite["assistantName"],
            "endpoint": endpoint,
            "endpoints": super::presence::sanitize_alternates(&peer_alternates, &endpoint),
            "peerVersion": resp["version"], "alias": "",
            "rule": "ask", "blocked": false,
            "createdAt": util::now_ms(), "lastSeenAt": util::now_ms(), "chatId": "",
        });
        // v0.21：密鑰先進 vault 再落盤（vault 不可用才明文暫留+標示）
        self.apply_network_secret_storage(&mut conn, &secret);
        let replaced_ids: Vec<String> = {
            let store = self.store.lock_recover();
            store.db.connections.iter()
                .filter(|c| c["peerId"] == conn["peerId"])
                .filter_map(|c| c["id"].as_str().map(|s| s.to_string())).collect()
        };
        let conn_id = conn["id"].as_str().unwrap_or("").to_string();
        let mut store = self.store.lock_recover();
        store.db.config.network_endpoint = my_endpoint;
        store.db.connections.retain(|c| c["peerId"] != conn["peerId"]);
        store.db.connections.push(conn.clone());
        store.log_activity("network", &format!("已與 {} 的助理連線", conn["ownerName"].as_str().unwrap_or("對方")));
        store.save();
        drop(store);
        // 被取代的舊連線密鑰條目一併清掉（vault 未解鎖時留待手動清）
        for old_id in &replaced_ids { self.vault_remove_network_secret(old_id); }
        let _ = self.network_probe_conn(&conn_id);
        self.broadcast("*", json!({"type": "network", "summary": self.network_summary()}));
        Ok(json!({"ok": true, "note": corrected_note.or(my_note),
            "connection": {"id": conn["id"], "ownerName": conn["ownerName"],
            "assistantName": conn["assistantName"], "rule": "ask",
            "secretStorage": conn["secretStorage"]}}))
    }

    /// 對方助理打來的 hello（免 token，靠一次性邀請碼驗證）
    /// v0.20.1：per-IP 限流＋欄位驗證（secret 長度、peerId 格式/重複、endpoint scheme）
    pub(crate) fn network_hello(&self, body: &Value, peer_ip: &str) -> Response {
        {
            let now = util::now_ms();
            let mut map = self.hello_attempts.lock_recover();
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
            let store = self.store.lock_recover();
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
        let sender_alternates: Vec<String> = body["endpoints"].as_array()
            .map(|a| a.iter().filter_map(|c| c.as_str().map(|s| s.to_string())).collect::<Vec<String>>())
            .unwrap_or_default();
        let mut conn = json!({
            "id": util::new_id("conn"), "peerId": peer_id,
            "ownerName": owner, "assistantName": assistant,
            "endpoint": endpoint.trim_end_matches('/'),
            "endpoints": super::presence::sanitize_alternates(
                &sender_alternates, endpoint.trim_end_matches('/')),
            "peerVersion": body["version"], "alias": "",
            "rule": "ask", "blocked": false, "createdAt": now, "lastSeenAt": now, "chatId": "",
        });
        self.apply_network_secret_storage(&mut conn, secret);
        let mut store = self.store.lock_recover();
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
        self.broadcast("*", json!({"type": "network", "summary": self.network_summary()}));
        let mine = self.my_address_json();
        Response::json(200, &json!({"ok": true, "version": VERSION,
            "endpoints": mine["candidates"]}))
    }

}
