//! Phase5：自 network.rs 逐字搬移（行為不變）。
#[allow(unused_imports)]
use crate::app::*;

impl App {
    /// v0.20.1 簽章 v2：涵蓋 fromPeerId＋kind，防竄改種類/冒名轉送
    pub(crate) fn network_sign(secret: &str, from: &str, kind: &str, ts: i64, nonce: &str, text: &str) -> String {
        let mac = crate::v11::hmac_sha256(secret.as_bytes(),
            &[b"meowse-network-v2", from.as_bytes(), kind.as_bytes(),
              ts.to_string().as_bytes(), nonce.as_bytes(), text.as_bytes()]);
        mac.iter().map(|b| format!("{:02x}", b)).collect()
    }

    /// v0.24.12 確實送達：ack（對方回 ok）才算送達；傳輸失敗進離線
    /// 佇列（outbox，上限 100 則/連線、24 小時過期誠實回報），背景
    /// 退避＋抖動重送同一冪等鍵（對方去重），FIFO 保證順序。
    /// 對方明確拒絕（封鎖/簽章/邀請失效）不排隊，直接白話報錯。
    pub(crate) fn network_send(&self, conn_id: &str, kind: &str, text: &str,
                    client_msg_id: &str) -> Result<Value, String> {
        let msg_id = if client_msg_id.trim().is_empty() {
            util::new_id("netmsg")
        } else {
            client_msg_id.trim().chars().take(80).collect::<String>()
        };
        // 佇列非空時新訊息排後面，保證順序（不插隊）
        let queued_ahead = {
            let store = self.store.lock_recover();
            store.db.connections.iter()
                .find(|c| c["id"].as_str() == Some(conn_id))
                .map(|c| c["outbox"].as_array().map(|a| a.len()).unwrap_or(0))
                .unwrap_or(0)
        };
        if queued_ahead == 0 {
            match self.network_attempt(conn_id, kind, text, &msg_id) {
                Ok(v) => return Ok(v),
                Err((queueable, msg)) if !queueable => return Err(msg),
                Err((_, msg)) => {
                    let pos = self.outbox_enqueue(conn_id, kind, text, &msg_id)?;
                    return Ok(json!({"ok": true, "queued": true, "position": pos,
                        "message": format!("對方目前連不到，訊息已排隊（第 {} 則），對方上線自動補送，不會遺失。原因：{}",
                            pos, msg)}));
                }
            }
        }
        let pos = self.outbox_enqueue(conn_id, kind, text, &msg_id)?;
        Ok(json!({"ok": true, "queued": true, "position": pos,
            "message": format!("前面還有訊息在排隊補送，這則排第 {} 則，依序送達", pos)}))
    }

    fn outbox_enqueue(&self, conn_id: &str, kind: &str, text: &str,
                      msg_id: &str) -> Result<usize, String> {
        let mut store = self.store.lock_recover();
        let conn = store.db.connections.iter_mut()
            .find(|c| c["id"].as_str() == Some(conn_id))
            .ok_or("找不到連線")?;
        let mut outbox = conn["outbox"].as_array().cloned().unwrap_or_default();
        if outbox.iter().any(|e| e["msgId"].as_str() == Some(msg_id)) {
            return Ok(outbox.len());
        }
        if outbox.len() >= 100 {
            return Err("離線佇列已滿（100 則）：對方太久沒上線，請先確認對方狀態再傳".into());
        }
        let now = util::now_ms();
        outbox.push(json!({"msgId": msg_id, "kind": kind, "text": text,
            "ts": now, "attempts": 0, "nextRetryAt": now + 5_000,
            "expiresAt": now + 24 * 3_600_000}));
        let pos = outbox.len();
        conn["outbox"] = json!(outbox);
        store.save();
        Ok(pos)
    }

    /// 背景補送佇列（presence 迴圈呼叫）：FIFO 逐則 ack 後才移除；
    /// 失敗退避＋抖動；過期移除並收件匣誠實回報。
    pub(crate) fn network_flush_outbox(&self, conn_id: &str) {
        self.network_flush_outbox_inner(conn_id, false)
    }

    fn network_flush_outbox_inner(&self, conn_id: &str, force: bool) {
        loop {
            let head = {
                let store = self.store.lock_recover();
                store.db.connections.iter()
                    .find(|c| c["id"].as_str() == Some(conn_id))
                    .and_then(|c| c["outbox"].as_array()
                        .and_then(|a| a.first()).cloned())
            };
            let Some(entry) = head else { return };
            let now = util::now_ms();
            if entry["expiresAt"].as_i64().unwrap_or(0) < now {
                self.outbox_drop_head(conn_id, true);
                continue;
            }
            if !force && entry["nextRetryAt"].as_i64().unwrap_or(0) > now { return; }
            let msg_id = entry["msgId"].as_str().unwrap_or("").to_string();
            match self.network_attempt(conn_id,
                    entry["kind"].as_str().unwrap_or("message"),
                    entry["text"].as_str().unwrap_or(""), &msg_id) {
                Ok(_) => self.outbox_drop_head(conn_id, false),
                Err((false, _)) => self.outbox_drop_head(conn_id, true),
                Err((true, _)) => {
                    let attempts = entry["attempts"].as_u64().unwrap_or(0) as u32 + 1;
                    let backoff = super::presence::network_backoff_ms(attempts);
                    let jitter = (crate::v09::sha256_hex(
                        format!("{}{}", msg_id, attempts).as_bytes())
                        .bytes().take(2).fold(0i64, |a, b| a * 256 + b as i64))
                        % (backoff / 4 + 1);
                    let mut store = self.store.lock_recover();
                    if let Some(c) = store.db.connections.iter_mut()
                        .find(|c| c["id"].as_str() == Some(conn_id)) {
                        if let Some(first) = c["outbox"].as_array_mut()
                            .and_then(|a| a.first_mut()) {
                            first["attempts"] = json!(attempts);
                            first["nextRetryAt"] = json!(now + backoff + jitter);
                        }
                    }
                    store.save();
                    return;
                }
            }
        }
    }

    fn outbox_drop_head(&self, conn_id: &str, expired_or_rejected: bool) {
        let mut store = self.store.lock_recover();
        let mut dropped: Option<Value> = None;
        if let Some(c) = store.db.connections.iter_mut()
            .find(|c| c["id"].as_str() == Some(conn_id)) {
            if let Some(a) = c["outbox"].as_array_mut() {
                if !a.is_empty() { dropped = Some(a.remove(0)); }
            }
        }
        if expired_or_rejected {
            if let Some(e) = dropped {
                store.db.inbox.push(crate::store::InboxItem {
                    id: util::new_id("inbox"),
                    title: "排隊訊息未送達".into(),
                    body: format!("一則排隊訊息（{}）因過期或被對方拒絕已移除，未送達：{}",
                        e["kind"].as_str().unwrap_or("message"),
                        e["text"].as_str().unwrap_or("").chars().take(80).collect::<String>()),
                    source: "network".into(), read: false, ts: util::now_ms(),
                });
            }
        }
        store.save();
    }

    /// 單次送出嘗試：Ok=對方 ack；Err((可排隊, 白話訊息))。
    fn network_attempt(&self, conn_id: &str, kind: &str, text: &str,
                       msg_id: &str) -> Result<Value, (bool, String)> {
        let conn = {
            let store = self.store.lock_recover();
            store.db.connections.iter().find(|c| c["id"].as_str() == Some(conn_id)).cloned()
                .ok_or((false, "找不到連線".to_string()))?
        };
        if conn["blocked"].as_bool() == Some(true) {
            return Err((false, "此連線已封鎖".into()));
        }
        let (peer_id, owner, assistant) = self.network_identity();
        let my_endpoint = {
            let store = self.store.lock_recover();
            store.db.config.network_endpoint.clone()
        };
        let ts = util::now_ms();
        let nonce = crate::v11::random_hex(8).map_err(|e| (false, e))?;
        let signing_value = self.network_secret_for(&conn)
            .map_err(|e| (false, e))?;
        let sig = Self::network_sign(&signing_value, &peer_id, kind, ts, &nonce, text);
        let payload = json!({"fromPeerId": peer_id, "kind": kind, "text": text,
                             "ts": ts, "nonce": nonce, "sig": sig, "msgId": msg_id,
                             "ownerName": owner, "assistantName": assistant,
                             "endpoint": my_endpoint});
        let endpoint = conn["endpoint"].as_str().unwrap_or("").trim_end_matches('/');
        // 逾時 10 秒（舊 30 秒）：內網往返應在毫秒級，久等只拖慢重試
        let (status, _h, body) = crate::v12::http_request_raw("POST",
            &format!("{}/api/network/message", endpoint),
            &[("Content-Type".into(), "application/json".into())],
            payload.to_string().as_bytes(), 10)
            .map_err(|e| {
                let d = super::presence::classify_transport_error(endpoint, &e);
                (true, format!("{}。下一步：{}",
                    d["title"].as_str().unwrap_or(""),
                    d["nextStep"].as_str().unwrap_or("")))
            })?;
        let resp: Value = serde_json::from_slice(&body).unwrap_or(json!({}));
        if status != 200 || resp["ok"].as_bool() != Some(true) {
            let d = super::presence::classify_peer_error(status,
                resp["error"].as_str().unwrap_or("對方拒絕訊息"));
            return Err((false, format!("{}。下一步：{}",
                d["title"].as_str().unwrap_or(""),
                d["nextStep"].as_str().unwrap_or(""))));
        }
        // lastSeenAt 節流落盤（60 秒內不重複寫，降大量訊息的 IO）
        {
            let mut store = self.store.lock_recover();
            if let Some(c) = store.db.connections.iter_mut()
                .find(|c| c["id"].as_str() == Some(conn_id)) {
                if ts - c["lastSeenAt"].as_i64().unwrap_or(0) > 60_000 {
                    c["lastSeenAt"] = json!(ts);
                    store.save();
                }
            }
        }
        Ok(json!({"ok": true, "queued": false,
                  "duplicate": resp["duplicate"].as_bool().unwrap_or(false),
                  "message": if resp["duplicate"].as_bool() == Some(true) {
                      "對方已收到過這則（重送去重，未重複顯示）"
                  } else { "已送到對方助理" }}))
    }

    /// 對方助理打來的訊息（免 token，靠 HMAC 簽章＋連線狀態驗證）
    pub(crate) fn network_message(&self, body: &Value, peer_ip: &str) -> Response {
        let from = body["fromPeerId"].as_str().unwrap_or("");
        let text = body["text"].as_str().unwrap_or("");
        let kind = body["kind"].as_str().unwrap_or("message");
        let nonce = body["nonce"].as_str().unwrap_or("");
        let conn = match self.network_verify(body) {
            Ok(c) => c,
            Err(resp) => return resp,
        };
        let mut store = self.store.lock_recover();
        let now = match self.network_replay_gate(&mut store, body, from, nonce, peer_ip) {
            Ok(n) => n,
            Err(resp) => return resp,
        };
        let (chat_id, mut note) = self.network_deliver(&mut store, &conn, from, kind, text, now);
        drop(store);
        // v0.24.12 自動處理等級：協調類自動回覆、敏感攔截、紀錄可查
        let auto_note = self.network_auto_handle(&conn, kind, text);
        if !auto_note.is_empty() { note = auto_note; }
        // 對方主動傳訊=已回來（可能換了位址）：立即補送排隊訊息
        if let Some(cid) = conn["id"].as_str() {
            self.network_flush_outbox_inner(cid, true);
        }
        self.broadcast("*", json!({"type": "inbox"}));
        self.broadcast(&chat_id, json!({"type": "reload", "chatId": chat_id}));
        Response::json(200, &json!({"ok": true, "note": note}))
    }

    /// 訊息基本驗證 + 連線/封鎖/簽章驗證，回連線快照（Phase2 自 network_message 抽出，本體逐字搬移）
    pub(crate) fn network_verify(&self, body: &Value) -> Result<Value, Response> {

        let from = body["fromPeerId"].as_str().unwrap_or("");
        let text = body["text"].as_str().unwrap_or("");
        let kind = body["kind"].as_str().unwrap_or("message");
        let ts = body["ts"].as_i64().unwrap_or(0);
        let nonce = body["nonce"].as_str().unwrap_or("");
        let sig = body["sig"].as_str().unwrap_or("");
        let max_len = if kind == "share-package" { 600_000 } else { 8000 };
        if text.is_empty() || text.chars().count() > max_len {
            return Err( Response::json(400, &json!({"ok": false, "error": "訊息為空或過長"})));
        }
        if (util::now_ms() - ts).abs() > 5 * 60 * 1000 {
            return Err( Response::json(403, &json!({"ok": false, "error": "訊息時間戳過期（防重放）"})));
        }
        // 先克隆連線、放掉 store 鎖再讀 vault 密鑰（鎖順序一致），
        // 驗證通過後重新握鎖並確認連線仍存在。
        let conn = {
            let store = self.store.lock_recover();
            match store.db.connections.iter().find(|c| c["peerId"].as_str() == Some(from)).cloned() {
                Some(c) => c,
                None => return Err( Response::json(403, &json!({"ok": false, "error": "未連線的助理"}))),
            }
        };
        if conn["blocked"].as_bool() == Some(true) {
            return Err( Response::json(403, &json!({"ok": false, "error": "已被封鎖"})));
        }
        let verify_value = match self.network_secret_for(&conn) {
            Ok(v) => v,
            Err(e) => return Err( Response::json(503, &json!({"ok": false, "error": e}))),
        };
        let expect = Self::network_sign(&verify_value, from, kind, ts, nonce, text);
        if !crate::v11::ct_eq(expect.as_bytes(), sig.as_bytes()) {
            return Err( Response::json(403, &json!({"ok": false, "error": "簽章驗證失敗"})));
        }
        Ok(conn)
    }

    /// nonce 防重放 + msgId 去重 + 速率限制 + 改名/換位址跟上（持 store 鎖）（Phase2 自 network_message 抽出，本體逐字搬移）
    pub(crate) fn network_replay_gate(&self, store: &mut Store, body: &Value, from: &str, nonce: &str, peer_ip: &str) -> Result<i64, Response> {
        if !store.db.connections.iter().any(|c| c["peerId"].as_str() == Some(from)) {
            return Err( Response::json(403, &json!({"ok": false, "error": "未連線的助理"})));
        }
        // v0.20.1 nonce 已用集合（窗內持久化於連線）＋per-peer 速率限制
        let now = util::now_ms();
        if nonce.is_empty() || nonce.len() > 64 {
            return Err( Response::json(400, &json!({"ok": false, "error": "nonce 不合法"})));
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
                return Err( Response::json(403, &json!({"ok": false,
                    "error": "nonce 已使用（疑似重放），已拒絕"})));
            }
            let mut seen_ids: Vec<String> = conn_mut["recentMsgIds"].as_array()
                .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect())
                .unwrap_or_default();
            if !msg_id.is_empty() && msg_id.len() <= 80 && seen_ids.contains(&msg_id) {
                used.push(json!({"nonce": nonce, "ts": now}));
                conn_mut["usedNonces"] = json!(used);
                store.save();
                return Err( Response::json(200, &json!({"ok": true, "duplicate": true,
                    "note": "已收到過這則，未重複顯示"})));
            }
            let mut recent: Vec<i64> = conn_mut["recentMsgTs"].as_array()
                .map(|a| a.iter().filter_map(|x| x.as_i64())
                    .filter(|t| *t > now - 60_000).collect())
                .unwrap_or_default();
            // v0.22.4：20/分太低，正常連續協調/分享會被擋；已驗證的
            // 連線 peer 放寬到 60/分，仍防失控灌爆。
            if recent.len() >= 60 {
                return Err( Response::json(429, &json!({"ok": false,
                    "error": "訊息太頻繁，請稍後再試"})));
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
        Ok(now)
    }



/// Phase5：階段抽出（本體逐字搬移，行為不變）
fn network_share_display(&self, kind: &str, text: &str, owner: &str, now: i64) -> String {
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
                    let write = effects::ensure_dir_all(&dir).map_err(|e| e.to_string())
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
        display_text
}

/// Phase5：階段抽出（本體逐字搬移，行為不變）
fn network_deliver_finish(&self, store: &mut Store, kind: &str, rule: &str, text: &str, owner: &str, label: &str, display_text: &str, chat_id: String, now: i64, from: &str) -> (String, String) {
        // 待辦互通基礎：規則允許協調時直接建追蹤；ask 時只進收件匣等主人決定
        let mut note = String::new();
        if kind == "todo" {
            if super::auto::auto_level(rule) != "ask"
                && super::auto::sensitive_category(text).is_none() {
                let tracking_id = util::new_id("track");
                store.db.tracking.push(crate::store::Tracking {
                    id: tracking_id.clone(), title: text.chars().take(80).collect(),
                    detail: format!("來自 {} 的助理", owner), status: "active".into(),
                    created_at: now, ..Default::default()
                });
                // 自動處理紀錄（含 trackingId，供事後撤銷）
                if let Some(c) = store.db.connections.iter_mut()
                    .find(|c| c["peerId"].as_str() == Some(from)) {
                    let mut log = c["autoLog"].as_array().cloned().unwrap_or_default();
                    log.push(json!({"id": util::new_id("autolog"), "ts": now,
                        "direction": "in", "kind": "todo",
                        "action": "auto-created-tracking", "trackingId": tracking_id,
                        "detail": format!("已自動建立追蹤事項：「{}」",
                            text.chars().take(60).collect::<String>())}));
                    if log.len() > 100 { log.drain(..log.len() - 100); }
                    c["autoLog"] = json!(log);
                }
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
        (chat_id, note)
}

    /// 找/建專屬對話 + 分享包存待匯入 + 訊息/待辦/收件匣落地（持 store 鎖）（Phase2 自 network_message 抽出，本體逐字搬移）
    pub(crate) fn network_deliver(&self, store: &mut Store, conn: &Value, from: &str, kind: &str, text: &str, now: i64) -> (String, String) {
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
            "todo" => "待辦", "request" => "請求", "share-package" => "分享包",
            "auto-reply" => "自動回覆", _ => "訊息",
        };
        // v0.20 分享包：不自動安裝，存待匯入區等主人預覽確認
        let display_text = self.network_share_display(kind, text, &owner, now);
        if let Some(chat) = store.db.chats.iter_mut().find(|c| c.id == chat_id) {
            chat.messages.push(crate::store::Msg {
                id: util::new_id("msg"), role: "assistant".into(),
                text: format!("【{} 的助理・{}】{}", owner, label, display_text),
                ts: now, ..Default::default()
            });
            chat.updated_at = now;
        }
        self.network_deliver_finish(store, kind, &rule, text, &owner, label, &display_text, chat_id, now, from)
    }


}
