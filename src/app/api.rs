//! app::api — HTTP 路由分派（handle / handle_api）。
//! 自 src/app.rs 機械式拆出（v0.23.1）：方法本體逐字搬移，
//! 私有方法改 pub(super) 供 app 子模組互呼，行為不變。

#[allow(unused_imports)]
use super::*;
use super::backup::mask_value;
use super::schedule::set_history;
use super::settings::schedule_template;

impl App {
    pub fn handle(self: &Arc<Self>, req: Request) -> Response {
        if req.path == "/api/health" {
            // v0.14 健康檢查（免 token，僅存活資訊不含資料）：
            // supervisor/監控腳本可據此判斷服務是否活著與版本
            let supervisor = crate::v14::load_supervisor_state(&self.home);
            return Response::json(200, &json!({
                "ok": true,
                "version": VERSION,
                "startedAt": self.started_at,
                "uptimeMs": (util::now_ms() - self.started_at).max(0),
                "supervised": crate::v14::is_supervised(),
                "supervisorState": supervisor.as_ref().map(|s| s.state.clone())
                    .unwrap_or_else(|| "unknown".into()),
                "restartCount": supervisor.as_ref().map(|s| s.restart_count).unwrap_or(0),
                "pendingApprovals": self.pending_helps.lock().unwrap_or_else(|e| e.into_inner()).len(),
            }));
        }
        // v0.19 Meowse Network 對端端點（免 token：hello 靠一次性邀請碼、
        // message 靠 HMAC 簽章＋連線狀態，見 network_hello/network_message）
        if req.method == "POST" && req.path == "/api/network/hello" {
            let body: Value = serde_json::from_slice(&req.body).unwrap_or(json!({}));
            return self.network_hello(&body, &req.peer);
        }
        if req.method == "POST" && req.path == "/api/network/message" {
            let body: Value = serde_json::from_slice(&req.body).unwrap_or(json!({}));
            return self.network_message(&body, &req.peer);
        }
        // v0.11 PWA 殼公開（無資料；所有 API 仍需 token）：
        // service worker 快取殼、manifest/icon 供加到主畫面。
        match (req.method.as_str(), req.path.as_str()) {
            ("GET", "/") => {
                return Response::html(include_str!("../../assets/index.html"));
            }
            ("GET", "/manifest.webmanifest") => {
                let name = self.store.lock().unwrap_or_else(|e| e.into_inner()).db.config.assistant_name.clone();
                return Response::Bytes {
                    status: 200,
                    content_type: "application/manifest+json; charset=utf-8".into(),
                    body: crate::v11::pwa_manifest_json(&name).into_bytes(),
                    extra_headers: vec![],
                };
            }
            ("GET", "/sw.js") => {
                return Response::Bytes {
                    status: 200,
                    content_type: "application/javascript; charset=utf-8".into(),
                    body: crate::v11::service_worker_js(VERSION).into_bytes(),
                    extra_headers: vec![("Service-Worker-Allowed".into(), "/".into())],
                };
            }
            ("GET", "/icon-192.png") | ("GET", "/icon-512.png") => {
                let size = if req.path.contains("512") { 512 } else { 192 };
                return Response::Bytes {
                    status: 200,
                    content_type: "image/png".into(),
                    body: crate::v11::icon_png(size),
                    extra_headers: vec![(
                        "Cache-Control".into(),
                        "public, max-age=86400".into(),
                    )],
                };
            }
            _ => {}
        }
        if self.auth_rate_limited(&req.peer) {
            return Response::text(429, "Meowse：授權失敗次數過多，請一分鐘後再試。");
        }
        if !self.authorized(&req) {
            self.record_auth_failure(&req.peer);
            return Response::text(
                401,
                "Meowse：需要 token。請用啟動時印出的完整 URL 開啟（?token=...）。",
            );
        }
        // v0.12 閒置鎖定：鎖定時只放行解鎖 API（vault 主密碼）
        {
            // H4：無 vault 時閒置鎖不適用，不必每請求讀 v12 設定檔
            let now = util::now_ms();
            let idle_minutes = if crate::v12::vault_exists(&self.home) {
                crate::v12::load_v12_settings(&self.home).security.idle_lock_minutes
            } else { 0 };
            if idle_minutes > 0 {
                let idle_ms = now - *self.last_activity_at.lock().unwrap_or_else(|e| e.into_inner());
                if idle_ms > idle_minutes as i64 * 60_000 {
                    *self.idle_locked.lock().unwrap_or_else(|e| e.into_inner()) = true;
                }
            }
            if *self.idle_locked.lock().unwrap_or_else(|e| e.into_inner())
                && req.path != "/api/v12/security/unlock"
                && req.path != "/api/v12/security/status"
            {
                return Response::json(423, &json!({"ok": false, "locked": true,
                    "error": "Meowse 已閒置鎖定，請輸入憑證庫主密碼解鎖"}));
            }
            *self.last_activity_at.lock().unwrap_or_else(|e| e.into_inner()) = now;
        }
        let seg: Vec<&str> = req.path.trim_matches('/').split('/').filter(|s| !s.is_empty()).collect();
        match (req.method.as_str(), seg.as_slice()) {
            ("GET", []) => Response::html(include_str!("../../assets/index.html")),
            ("GET", ["api", "status"]) => Response::json(200, &self.status_json()),
            ("GET", ["api", "events"]) => {
                let (tx, rx, alive) = crate::http::sse_channel();
                let chat = req.query.get("chat").cloned().unwrap_or_else(|| "*".into());
                let local = matches!(req.peer.as_str(), "127.0.0.1" | "::1" | "localhost");
                // v0.14 連上先推一次目前狀態給這個訂閱者（狀態列不必等變化）
                let _ = tx.try_send(json!({"type": "status",
                    "service": self.service_status_json()}).to_string());
                {
                    let mut subs = self.subs.lock().unwrap_or_else(|e| e.into_inner());
                    subs.retain(|(_, _, _, a)| a.load(std::sync::atomic::Ordering::SeqCst));
                    // 安全上限：本機 UI 正常 <20 條；異常重連風暴不無界累積
                    if subs.len() >= 512 { let n = subs.len() - 511; subs.drain(..n); }
                    subs.push((chat, tx, local, alive));
                }
                Response::Sse(rx)
            }
            _ => {
                let resp = self.handle_api(&req, &seg);
                // v0.14 變更類請求後校準狀態列（核准/排程/子代理/更新/權限）
                if req.method != "GET" {
                    self.publish_status();
                }
                resp
            }
        }
    }

    pub(super) fn handle_api(self: &Arc<Self>, req: &Request, seg: &[&str]) -> Response {
        let body = req.json();
        let m = req.method.as_str();
        let err = |msg: &str| Response::json(400, &json!({"ok":false,"error":msg}));
        let ok = |v: Value| Response::json(200, &v);
        // H5 列表分頁：?limit=&offset= 回 {items,total,offset,limit} 先切再序列化；
        // 無 limit 維持全量陣列（API 相容）
        let page_of = |req: &Request, total: usize| -> Option<(usize, usize, usize)> {
            let limit = req.query.get("limit").and_then(|v| v.parse::<usize>().ok())?;
            let offset = req.query.get("offset")
                .and_then(|v| v.parse::<usize>().ok()).unwrap_or(0);
            let start = offset.min(total);
            Some((start, (start + limit).min(total), limit))
        };

        match (m, seg) {
            // ---------- 對話 ----------
            ("GET", ["api", "chats"]) => {
                let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                let streams = self.streams.lock().unwrap_or_else(|e| e.into_inner());
                // H5：先以參照排序+切頁，再建 Value（未讀掃描只付本頁）；
                // 無 limit 維持全量陣列相容。stable sort 同舊行為。
                let mut refs: Vec<&Chat> = store.db.chats.iter().collect();
                refs.sort_by(|a, b| {
                    (b.is_main, b.pinned, b.updated_at)
                        .cmp(&(a.is_main, a.pinned, a.updated_at))
                });
                let total = refs.len();
                let limit = req.query.get("limit").and_then(|v| v.parse::<usize>().ok());
                let offset = req.query.get("offset")
                    .and_then(|v| v.parse::<usize>().ok()).unwrap_or(0);
                let page: &[&Chat] = match limit {
                    Some(l) => {
                        let start = offset.min(total);
                        &refs[start..(start + l).min(total)]
                    }
                    None => &refs[..],
                };
                let list: Vec<Value> = page.iter().map(|c| {
                    json!({"id":c.id,"title":c.title,"archived":c.archived,
                           "updatedAt":c.updated_at,"messageCount":c.messages.len(),
                           "pinned":c.pinned,"isMain":c.is_main,"hasDraft":!c.draft.is_empty(),
                           "preview":c.messages.last().map(|m| m.text.chars().take(60).collect::<String>()).unwrap_or_default(),
                           "unread": if c.last_read_at > 0 {
                               c.messages.iter().filter(|m| m.role != "user" && m.ts > c.last_read_at).count()
                           } else { 0 },
                           "turnState": c.turn_state,
                           "queuePending": streams.get(&c.id).map(|b| b.queue_pending).unwrap_or(0),
                           "running": streams.get(&c.id).map(|b| b.running).unwrap_or(false)})
                }).collect();
                // v0.16 分頁：?limit=&offset= 回 {items,total}；無參數維持陣列相容
                if let Some(limit) = limit {
                    ok(json!({"items": list, "total": total, "offset": offset, "limit": limit}))
                } else {
                    ok(json!(list))
                }
            }
            ("POST", ["api", "chats"]) => {
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                let chat = Chat {
                    id: util::new_id("chat"),
                    title: body["title"].as_str().unwrap_or("新對話").to_string(),
                    archived: false,
                    created_at: util::now_ms(),
                    updated_at: util::now_ms(),
                    messages: vec![],
                    context_percent: 0.0,
                    draft: String::new(),
                    pinned: body["pinned"].as_bool().unwrap_or(false),
                    is_main: store.db.chats.is_empty() || body["isMain"].as_bool().unwrap_or(false),
                    last_read_at: util::now_ms(),
                    turn_state: String::new(),
                    turn_started_at: 0,
                };
                if chat.is_main {
                    for c in store.db.chats.iter_mut() { c.is_main = false; }
                }
                store.db.chats.push(chat.clone());
                store.save();
                ok(serde_json::to_value(chat).unwrap())
            }
            ("GET", ["api", "chats", id]) => {
                // v0.14：開啟對話即標已讀（未讀徽章清零）；只在有未讀時寫入
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                // v0.22 未讀分隔線：先記下開啟前的 last_read_at 再標已讀
                let prev_read = store.db.chats.iter().find(|c| &c.id == id)
                    .map(|c| c.last_read_at).unwrap_or(0);
                if let Some(c) = store.db.chats.iter_mut().find(|c| &c.id == id) {
                    // v0.16 只在真有未讀時寫入（大資料下每次開對話全量 diff 很貴）
                    let last_ts = c.messages.last().map(|m| m.ts).unwrap_or(0);
                    if c.last_read_at < last_ts {
                        c.last_read_at = util::now_ms();
                        store.save();
                    }
                }
                match store.db.chats.iter().find(|c| &c.id == id) {
                    Some(c) => {
                        // v0.23.1 H2：先切頁再序列化——只序列化切片訊息+
                        // meta 欄位，不再全段 to_value 後換切片（長對話
                        // msgLimit=60 曾付全量序列化）。回應欄位逐一不變。
                        let page = req.query.get("msgLimit")
                            .and_then(|x| x.parse::<usize>().ok())
                            .map(|limit| {
                                let total = c.messages.len();
                                let end = req.query.get("msgBefore")
                                    .and_then(|x| x.parse::<usize>().ok())
                                    .unwrap_or(total).min(total);
                                (end.saturating_sub(limit), end, total)
                            });
                        let (mstart, mend) = page.map(|(a, b, _)| (a, b))
                            .unwrap_or((0, c.messages.len()));
                        let mut v = json!({
                            "id": c.id, "title": c.title, "archived": c.archived,
                            "createdAt": c.created_at, "updatedAt": c.updated_at,
                            "messages": c.messages[mstart..mend],
                            "contextPercent": c.context_percent, "draft": c.draft,
                            "pinned": c.pinned, "isMain": c.is_main,
                            "lastReadAt": c.last_read_at, "turnState": c.turn_state,
                            "turnStartedAt": c.turn_started_at,
                        });
                        if let Some((start, _end, total)) = page {
                            v["msgTotal"] = json!(total);
                            v["msgStart"] = json!(start);
                            v["msgHasMore"] = json!(start > 0);
                        }
                        {
                            let streams = self.streams.lock().unwrap_or_else(|e| e.into_inner());
                            let buf = streams.get(*id);
                            v["running"] = json!(buf.map(|b| b.running).unwrap_or(false));
                            // v0.22 切換/重整/重連後串流進度與佇列狀態補齊
                            v["streamText"] = json!(buf.map(|b| b.text.clone()).unwrap_or_default());
                            v["queue"] = json!({
                                "steering": buf.map(|b| b.queue_steering.clone()).unwrap_or_default(),
                                "followUp": buf.map(|b| b.queue_follow_up.clone()).unwrap_or_default(),
                                "pending": buf.map(|b| b.queue_pending).unwrap_or(0),
                            });
                        }
                        v["firstUnreadId"] = json!(if prev_read > 0 {
                            c.messages.iter().find(|m| m.role != "user" && m.ts > prev_read)
                                .map(|m| m.id.clone()).unwrap_or_default()
                        } else { String::new() });
                        ok(v)
                    }
                    None => err("找不到對話"),
                }
            }
            ("POST", ["api", "chats", id, "read"]) => {
                // v0.16.1 明確標已讀：正在看的對話回覆完成時前端呼叫，
                // 避免 last_read_at 停在開啟當下、切走後 badge 復活顯示 1
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(c) = store.db.chats.iter_mut().find(|c| &c.id == id) {
                    let last_ts = c.messages.last().map(|m| m.ts).unwrap_or(0);
                    let target = util::now_ms().max(last_ts);
                    if c.last_read_at < target {
                        c.last_read_at = target;
                        store.save();
                    }
                    ok(json!({"ok":true,"unread":0}))
                } else {
                    err("找不到對話")
                }
            }
            ("PATCH", ["api", "chats", id]) => {
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(c) = store.db.chats.iter_mut().find(|c| &c.id == id) {
                    if let Some(t) = body["title"].as_str() {
                        c.title = t.to_string();
                    }
                    if let Some(a) = body["archived"].as_bool() {
                        c.archived = a;
                    }
                    if let Some(v) = body["pinned"].as_bool() {
                        c.pinned = v;
                    }
                    if let Some(v) = body["draft"].as_str() {
                        c.draft = v.chars().take(20_000).collect();
                    }
                    if body["isMain"].as_bool() == Some(true) {
                        for other in store.db.chats.iter_mut() { other.is_main = false; }
                        if let Some(c) = store.db.chats.iter_mut().find(|c| &c.id == id) {
                            c.is_main = true;
                            c.archived = false;
                        }
                    }
                    let draft_only = body.get("draft").is_some()
                        && ["title", "archived", "pinned", "isMain"].iter()
                            .all(|k| body.get(k).is_none());
                    if draft_only {
                        let _ = store.save_drafts_sidecar();
                    } else {
                        store.save();
                        let _ = store.save_drafts_sidecar();
                    }
                    ok(json!({"ok":true}))
                } else {
                    err("找不到對話")
                }
            }
            ("DELETE", ["api", "chats", id]) => {
                if let Some(s) = self.sessions.lock().unwrap_or_else(|e| e.into_inner()).remove(*id) {
                    s.kill();
                }
                self.session_sigs.lock().unwrap_or_else(|e| e.into_inner()).remove(*id);
                // v0.21.2 soak：刪對話一併清 stream buffer/citations，增刪循環不累積
                self.streams.lock().unwrap_or_else(|e| e.into_inner()).remove(*id);
                self.pending_citations.lock().unwrap_or_else(|e| e.into_inner()).remove(*id);
                // B4：刪對話一併清該對話待核准卡——waiter 立即收到 deny
                // （不等 10 分鐘逾時）、badge 歸零、其他分頁廣播移除
                let help_ids: Vec<String> = {
                    let mut helps = self.pending_helps.lock().unwrap_or_else(|e| e.into_inner());
                    let ids: Vec<String> = helps.iter()
                        .filter(|(_, h)| h["chatId"].as_str() == Some(*id))
                        .map(|(k, _)| k.clone()).collect();
                    for hid in &ids { helps.remove(hid); }
                    ids
                };
                if !help_ids.is_empty() {
                    for hid in &help_ids {
                        if let Some(tx) = self.gated_waiters.lock().unwrap_or_else(|e| e.into_inner()).remove(hid) {
                            let _ = tx.send("deny".to_string());
                        }
                        if let Some(tx) = self.help_waiters.lock().unwrap_or_else(|e| e.into_inner()).remove(hid) {
                            let _ = tx.send(json!({"type":"extension_ui_response","id":hid,"cancelled":true}));
                        }
                        self.broadcast("*", json!({"type":"help-resolved","helpId":hid,"chatId":id}));
                    }
                    self.persist_pending_helps();
                    self.sync_desktop_pending();
                }
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                store.db.chats.retain(|c| &c.id != id);
                store.save();
                ok(json!({"ok":true}))
            }
            ("POST", ["api", "chats", id, "messages"]) => self.post_message(id, &body),
            ("POST", ["api", "chats", id, "abort"]) => {
                if let Some(s) = self.sessions.lock().unwrap_or_else(|e| e.into_inner()).get(*id) {
                    let _ = s.abort();
                }
                // v0.16.4：手動停止必清狀態——Pi abort 若沒發
                // agent_end/agent_settled，寬限後兜底 finalize（保留
                // 已串流的部分文字），藍點/loading 不殘留
                let gen = self.streams.lock().unwrap_or_else(|e| e.into_inner())
                    .get(*id).map(|b| b.gen).unwrap_or(0);
                let app = self.clone();
                let cid = id.to_string();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(1200));
                    let should = {
                        let streams = app.streams.lock().unwrap_or_else(|e| e.into_inner());
                        streams.get(&cid).map(|b| b.running && b.gen == gen).unwrap_or(false)
                    };
                    if should {
                        app.finalize(&cid);
                    }
                });
                ok(json!({"ok":true}))
            }
            ("POST", ["api", "chats", id, "regenerate"]) => {
                let last_user = {
                    let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                    store
                        .db
                        .chats
                        .iter()
                        .find(|c| &c.id == id)
                        .and_then(|c| c.messages.iter().rev().find(|m| m.role == "user"))
                        .map(|m| m.text.clone())
                };
                match last_user {
                    Some(text) => self.post_message(
                        id,
                        &json!({"text":text,"mode":body["mode"].as_str().unwrap_or("auto"),"regenerate":true}),
                    ),
                    None => err("沒有可重新產生的使用者訊息"),
                }
            }
            ("POST", ["api", "chats", id, "compact"]) => {
                let session = self.sessions.lock().unwrap_or_else(|e| e.into_inner()).get(*id);
                match session {
                    Some(s) => match s.compact() {
                        Ok(resp) => {
                            // 順便更新 context 用量
                            if let Ok(stats) = s.get_session_stats() {
                                if let Some(pct) = stats
                                    .get("data")
                                    .and_then(|d| d.get("contextUsage"))
                                    .and_then(|c| c.get("percent"))
                                    .and_then(|p| p.as_f64())
                                {
                                    let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                                    if let Some(c) = store.db.chats.iter_mut().find(|c| &c.id == id) {
                                        c.context_percent = pct;
                                    }
                                    store.save();
                                }
                            }
                            ok(json!({"ok":true,"result":resp.get("data").cloned().unwrap_or(json!(null))}))
                        }
                        Err(e) => err(&e),
                    },
                    None => err("此對話尚無 agent session（先送一則訊息）"),
                }
            }
            ("POST", ["api", "chats", id, "track"]) => {
                let text = body["text"].as_str().unwrap_or("").trim().to_string();
                if text.is_empty() {
                    return err("追蹤內容不可為空");
                }
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                let item = Tracking {
                    id: util::new_id("track"),
                    title: text.chars().take(60).collect(),
                    detail: format!("來自對話 {} 的追蹤事項", id),
                    status: "active".into(),
                    due_at: body["dueAt"].as_i64(),
                    logs: vec![json!({"ts":util::now_ms(),"text":"建立追蹤"})],
                    created_at: util::now_ms(), chat_id: id.to_string(),
                    ..Default::default()
                };
                store.db.tracking.insert(0, item.clone());
                store.save();
                ok(item.to_json(util::now_ms()))
            }
            ("POST", ["api", "help"]) => {
                let chat_id = body["chatId"].as_str().unwrap_or("");
                let help_id = body["helpId"].as_str().unwrap_or("");
                let mut resp = json!({"type":"extension_ui_response","id":help_id});
                if body["cancelled"].as_bool() == Some(true) {
                    resp["cancelled"] = json!(true);
                } else if let Some(c) = body["confirmed"].as_bool() {
                    resp["confirmed"] = json!(c);
                } else if let Some(v) = body["value"].as_str() {
                    resp["value"] = json!(v);
                }
                let pending_help = self.pending_helps.lock().unwrap_or_else(|e| e.into_inner()).remove(help_id);
                if pending_help.is_some() {
                    self.broadcast("*", json!({"type":"help-resolved","helpId":help_id,"chatId":chat_id}));
                }
                self.persist_pending_helps();
                self.sync_desktop_pending();
                // v0.9 Always allow：卡上有明確 scope 且使用者勾選時建立授權
                let scope = pending_help.as_ref()
                    .and_then(|h| h["scope"].as_str()).unwrap_or("").to_string();
                if body["alwaysAllow"].as_bool() == Some(true)
                    && body["confirmed"].as_bool() == Some(true)
                    && !scope.is_empty()
                {
                    {
                        let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                        store.grant_always_allow(&scope, "approval-card");
                        store.log_activity("approval",
                            &format!("建立 Always allow：{}", crate::v09::scope_description(&scope)));
                        store.save();
                    }
                    self.permission_event_notify("建立 Always allow",
                        &crate::v09::scope_description(&scope));
                }
                let is_gated = self.gated_waiters.lock().unwrap_or_else(|e| e.into_inner()).contains_key(help_id);
                if !is_gated {
                    // Pi extension / DEMO 核准卡：歷史在此記錄（gated 卡由
                    // ask_help_scoped 記錄，避免重複）
                    if let Some(h) = &pending_help {
                        let decision = if body["cancelled"].as_bool() == Some(true) {
                            "deny".to_string()
                        } else if let Some(v) = body["value"].as_str() {
                            v.to_string()
                        } else if body["confirmed"].as_bool().unwrap_or(false) {
                            "allow".to_string()
                        } else { "deny".to_string() };
                        self.record_approval(
                            h["title"].as_str().unwrap_or("需要你幫忙"),
                            h["message"].as_str().unwrap_or(""),
                            &decision,
                            h["source"].as_str().unwrap_or("pi-extension"),
                            &scope, chat_id);
                    }
                }
                // v0.3 MCP 核准 waiter 優先
                if let Some(tx) = self.gated_waiters.lock().unwrap_or_else(|e| e.into_inner()).remove(help_id) {
                    let answer = if body["cancelled"].as_bool() == Some(true) {
                        "deny".to_string()
                    } else if let Some(v) = body["value"].as_str() {
                        v.to_string()
                    } else if body["confirmed"].as_bool().unwrap_or(false) {
                        "allow".to_string()
                    } else {
                        "deny".to_string()
                    };
                    let _ = tx.send(answer);
                    return ok(json!({"ok":true}));
                }
                // DEMO waiter 優先
                if let Some(tx) = self.help_waiters.lock().unwrap_or_else(|e| e.into_inner()).remove(help_id) {
                    let _ = tx.send(resp);
                    return ok(json!({"ok":true}));
                }
                if let Some(s) = self.sessions.lock().unwrap_or_else(|e| e.into_inner()).get(chat_id) {
                    match s.help_response(resp) {
                        Ok(()) => ok(json!({"ok":true})),
                        Err(e) => err(&e),
                    }
                } else {
                    err("找不到對應 session（核准卡可能已逾時）")
                }
            }

            // ---------- v0.2 首頁概覽 / 搜尋 / 身分 / 反應 / 草稿 / Doctor ----------
            ("GET", ["api", "overview"]) => {
                let pending = self.pending_helps.lock().unwrap_or_else(|e| e.into_inner()).len();
                ok(self.store.lock().unwrap_or_else(|e| e.into_inner()).overview_json(pending))
            }
            ("GET", ["api", "search"]) => {
                let q = req.query.get("q").cloned().unwrap_or_default();
                let limit = req.query.get("limit").and_then(|v| v.parse::<usize>().ok())
                    .unwrap_or(30).min(100);
                ok(json!({"query": q, "indexing": self.search_warming.load(std::sync::atomic::Ordering::SeqCst), "results": self.store.lock().unwrap_or_else(|e| e.into_inner()).search_chats(&q, limit)}))
            }
            ("GET", ["api", "identity"]) => ok(self.store.lock().unwrap_or_else(|e| e.into_inner()).identity_json()),
            ("PUT", ["api", "identity"]) | ("POST", ["api", "identity"]) => {
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                let r = store.apply_identity(
                    body["assistantName"].as_str(),
                    body["assistantEmoji"].as_str(),
                    body["personality"].as_str(),
                    body["theme"].as_str(),
                ).and_then(|()| {
                    if body.get("avatar").is_some() {
                        store.apply_avatar(&body["avatar"], true).map(|_| ())
                    } else { Ok(()) }
                });
                match r {
                    Ok(()) => { store.save(); ok(store.identity_json()) }
                    Err(e) => err(&e),
                }
            }
            // v0.18 avatar 預覽卡套用/還原預設
            ("POST", ["api", "avatar", "apply"]) => {
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                let spec = if body["reset"].as_bool() == Some(true) { json!({}) } else { body["avatar"].clone() };
                match store.apply_avatar(&spec, false) {
                    Ok(avatar) => {
                        store.log_activity("avatar", "avatar 已更新");
                        store.save();
                        drop(store);
                        self.broadcast("*", json!({"type": "avatar", "avatar": avatar}));
                        ok(json!({"ok": true, "avatar": avatar}))
                    }
                    Err(e) => err(&e),
                }
            }
            // v0.19 Meowse Network（需 token 的管理端點）
            ("GET", ["api", "network"]) => ok(self.network_public()),
            ("POST", ["api", "network", "invite"]) => {
                match self.network_create_invite(body["endpoint"].as_str().unwrap_or("")) {
                    Ok(v) => ok(v), Err(e) => err(&e),
                }
            }
            ("POST", ["api", "network", "accept"]) => {
                match self.network_accept_invite(body["invite"].as_str().unwrap_or(""),
                                                 body["endpoint"].as_str().unwrap_or("")) {
                    Ok(v) => ok(v), Err(e) => err(&e),
                }
            }
            ("POST", ["api", "network", "send"]) => {
                let conn_id = body["connectionId"].as_str().unwrap_or("");
                // 分享規則攔截：ask 時需主人明確核准（approved=true 由 UI 卡片送出）
                let rule = {
                    let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                    store.db.connections.iter().find(|c| c["id"].as_str() == Some(conn_id))
                        .map(|c| c["rule"].as_str().unwrap_or("ask").to_string())
                };
                if rule.as_deref() == Some("ask") && body["approved"].as_bool() != Some(true) {
                    err("分享規則為先問我：請主人確認要分享的內容後再送出")
                } else {
                    match self.network_send(conn_id, body["kind"].as_str().unwrap_or("message"),
                                            body["text"].as_str().unwrap_or(""),
                                            body["clientMsgId"].as_str().unwrap_or("")) {
                        Ok(v) => ok(v), Err(e) => err(&e),
                    }
                }
            }
            ("POST", ["api", "network", "rule"]) => {
                let conn_id = body["connectionId"].as_str().unwrap_or("");
                let rule = body["rule"].as_str().unwrap_or("ask");
                if !["ask", "coordination", "work"].contains(&rule) {
                    err("rule 只能是 ask / coordination / work")
                } else {
                    let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(c) = store.db.connections.iter_mut().find(|c| c["id"].as_str() == Some(conn_id)) {
                        c["rule"] = json!(rule);
                        store.save();
                        ok(json!({"ok": true, "rule": rule}))
                    } else { err("找不到連線") }
                }
            }
            ("POST", ["api", "network", "block"]) => {
                let conn_id = body["connectionId"].as_str().unwrap_or("");
                let blocked = body["blocked"].as_bool().unwrap_or(true);
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(c) = store.db.connections.iter_mut().find(|c| c["id"].as_str() == Some(conn_id)) {
                    c["blocked"] = json!(blocked);
                    store.save();
                    ok(json!({"ok": true, "blocked": blocked}))
                } else { err("找不到連線") }
            }
            ("POST", ["api", "network", "disconnect"]) => {
                let conn_id = body["connectionId"].as_str().unwrap_or("").to_string();
                let removed = {
                    let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                    let before = store.db.connections.len();
                    store.db.connections.retain(|c| c["id"].as_str() != Some(conn_id.as_str()));
                    store.save();
                    store.db.connections.len() < before
                };
                if removed {
                    // v0.21：同步清 vault 密鑰條目；vault 未解鎖時誠實標示未清
                    let vault_removed = self.vault_remove_network_secret(&conn_id);
                    ok(json!({"ok": true, "vaultEntryRemoved": vault_removed,
                        "message": if vault_removed { "連線已刪除，憑證庫密鑰條目已清除" }
                            else { "連線已刪除；憑證庫未解鎖，密鑰條目尚未清除，解鎖後請在憑證庫手動刪除 network- 開頭條目" }}))
                } else { err("找不到連線") }
            }
            ("POST", ["api", "network", "identity"]) => {
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(v) = body["ownerName"].as_str() {
                    store.db.config.network_owner_name = v.trim().chars().take(40).collect();
                }
                if let Some(v) = body["endpoint"].as_str() {
                    store.db.config.network_endpoint = v.trim().trim_end_matches('/').to_string();
                }
                store.save();
                drop(store);
                ok(self.network_public())
            }
            ("POST", ["api", "chats", id, "messages", msg_id, "reaction"]) => {
                let emoji = body["emoji"].as_str().unwrap_or("");
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                match store.toggle_reaction(id, msg_id, emoji) {
                    Ok(reactions) => {
                        store.save();
                        ok(json!({"ok": true, "reactions": reactions}))
                    }
                    Err(e) => err(&e),
                }
            }
            ("PUT", ["api", "chats", id, "draft"]) | ("POST", ["api", "chats", id, "draft"]) => {
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(c) = store.db.chats.iter_mut().find(|c| &c.id == id) {
                    c.draft = body["draft"].as_str().unwrap_or("").chars().take(20_000).collect();
                    let draft_text = c.draft.clone();
                    // v0.22 多分頁草稿同步（前端以 tabId 排除自己，避免打字被自己覆寫）
                    self.broadcast(id, json!({"type":"draft","chatId":id,
                        "draft":draft_text,"tabId":body["tabId"].as_str().unwrap_or("")}));
                    // v0.20.1 只寫 drafts.json sidecar，不觸發全量 save/快照
                    match store.save_drafts_sidecar() {
                        Ok(bytes) => ok(json!({"ok": true, "sidecarBytes": bytes})),
                        Err(e) => err(&e),
                    }
                } else { err("找不到對話") }
            }
            ("POST", ["api", "inbox", "read-all"]) => {
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                let unread = store.mark_inbox_read(None);
                store.save();
                self.broadcast("*", json!({"type":"inbox"}));
                ok(json!({"ok": true, "unread": unread}))
            }
            ("GET", ["api", "doctor"]) => {
                // 先取出 store 資料並釋放鎖，避免 routing() 再次 lock 死結
                let (identity, unread, bind_addr, bind_port) = {
                    let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                    (store.identity_json(),
                     store.db.inbox.iter().filter(|i| !i.read).count(),
                     store.db.config.bind_addr.clone(),
                     store.db.config.port)
                };
                // v0.23：型別化判讀，非法位址在 BindAddr 層就不存在
                let bind_typed = crate::http::BindAddr::parse(&bind_addr);
                let bind_norm = bind_typed.map(|a| a.as_str().to_string());
                let ext = util::user_home().join(".pi/agent/extensions/meowse-approval.ts");
                ok(json!({
                    "version": VERSION,
                    "demo": self.demo,
                    "home": self.home.display().to_string(),
                    "homeExists": self.home.exists(),
                    "pi": self.pi_info.lock().unwrap_or_else(|e| e.into_inner()).to_json(),
                    "modelsCount": self.models.lock().unwrap_or_else(|e| e.into_inner()).len(),
                    "modelsError": self.models_error.lock().unwrap_or_else(|e| e.into_inner()).clone(),
                    "routing": self.routing(),
                    "identity": identity,
                    "approvalExtensionInstalled": ext.exists(),
                    "approvalExtensionPath": ext.display().to_string(),
                    "unreadInbox": unread,
            "sseSubscribers": self.subs.lock().unwrap_or_else(|e| e.into_inner()).iter()
                .filter(|(_, _, _, a)| a.load(std::sync::atomic::Ordering::SeqCst)).count(),
            "streamBuffers": self.streams.lock().unwrap_or_else(|e| e.into_inner()).len(),
                    "pendingApprovals": self.pending_helps.lock().unwrap_or_else(|e| e.into_inner()).len(),
                    "pendingHelps": self.pending_helps.lock().unwrap_or_else(|e| e.into_inner()).values().cloned().collect::<Vec<_>>(),
                    "mcp": self.mcp.doctor_json(false),
                    "mcpExtensionInstalled": util::user_home()
                        .join(".pi/agent/extensions/meowse-mcp.ts").exists(),
                    "browser": self.browser.doctor_json(),
                    "browserExtensionInstalled": util::user_home()
                        .join(".pi/agent/extensions/meowse-browser.ts").exists(),
                    "agentToolsExtensionInstalled": util::user_home()
                        .join(".pi/agent/extensions/meowse-agent-tools.ts").exists(),
                    // v0.16.2：四個 extension 安裝/版本/大小/parse+schema 風險/工具總數
                    "extensions": crate::v162::extension_doctor_lines(
                        &crate::v162::extension_dir()),
                    "sqlite": crate::v13::doctor_json(&self.home),
                    "bind": {
                        "addr": bind_norm.clone().unwrap_or_else(|| bind_addr.clone()),
                        "port": bind_port,
                        "lanReachable": bind_typed.map(|a| a.is_lan_reachable()).unwrap_or(false),
                        "valid": bind_norm.is_some(),
                        "warning": if bind_typed.map(|a| a.is_lan_reachable()).unwrap_or(false) {
                            "主 server 綁 0.0.0.0，區網可達，靠隨機 token 保護（HTTP 明文）；勿分享帶 token 的網址、勿轉發到外網。改回只限本機：設定 bindAddr=127.0.0.1 後重啟。"
                        } else if bind_norm.is_some() {
                            "主 server 只綁 127.0.0.1，區網連不到。"
                        } else {
                            "bindAddr 不合法，下次啟動會拒絕；請改為 0.0.0.0 或 127.0.0.1。"
                        },
                    },
                }))
            }
            ("POST", ["api", "feed", "generate"]) => {
                // 背景產生一則 Feed（真跑 agent；DEMO 模式為 echo 並在標題標示）
                let (brief, taste, topics, taste_raw) = { let store=self.store.lock().unwrap_or_else(|e| e.into_inner());
                    (store.db.config.feed_prompt.clone(),
                     store.db.taste.iter().take(10).map(|t| format!("{}:{}", t["kind"].as_str().unwrap_or(""), t["title"].as_str().unwrap_or(""))).collect::<Vec<_>>().join("；"),
                     store.db.config.proactive_topics.clone(),
                     store.db.taste.clone()) };
                let prompt = body["prompt"].as_str().map(|x|x.to_string()).unwrap_or_else(||
                    format!("[MEOWSE_FEED] 產生一則今日 Feed。Brief：{}。口味回饋（love/discuss 多寫類似、skip/delete 少寫）：{}。品味摘要（memory/TASTE.md）：{}。主動主題：{}。強制流程：先用 meowse_web_search 搜尋 brief 相關主題（至少一次）、必要時 meowse_web_fetch 讀全文，再寫帖；內文每個外部事實都要附來源連結且連結必須來自搜尋結果，不可憑記憶寫 URL。讀 MEMORY.md、目標與最近筆記，整理值得注意的重點。沒有資料就誠實說沒有，不要捏造。",
                        if brief.is_empty(){"依我的記憶與目標挑值得注意的事"}else{&brief}, taste,
                        crate::v09::taste_profile_summary(&taste_raw),
                        if topics.is_empty(){"（未設定）"}else{&topics}));
                let app = self.clone();
                std::thread::spawn(move || {
                    let (title, body_text) = match app.run_oneshot(&prompt, "fast") {
                        Ok((text, _)) => (format!("今日 Feed{}", if app.demo { "（DEMO）" } else { "" }), text),
                        Err(e) => ("Feed 產生失敗".to_string(), format!("產生失敗：{}", e)),
                    };
                    let failed = title.contains("失敗");
                    {
                        // v0.12 引用校驗：內文 URL 必須在搜尋 citations 中
                        let citation_urls: Vec<String> = app.take_citations("")
                            .iter().filter_map(|c| c["url"].as_str().map(|u| u.to_string())).collect();
                        let validation = crate::v12::validate_feed_citations(&body_text, &citation_urls);
                        let citation_note = validation["note"].as_str().unwrap_or("").to_string();
                        let mut store = app.store.lock().unwrap_or_else(|e| e.into_inner());
                        let why = feed_why(&brief, &topics, &taste_raw, "手動 Generate");
                        store.db.feed.insert(0, FeedItem {
                            id: util::new_id("feed"), title, body: body_text,
                            source: "manual-generate".into(), ts: util::now_ms(),
                            category:"Feed".into(), kicker:"今日".into(), why,
                            citation_note, ..Default::default()
                        });
                        // v0.12 Feed 內 idea 帖：有 open idea 時混入一則可一鍵執行
                        if let Some(idea) = store.db.ideas.iter()
                            .find(|i| i.status == "open").cloned() {
                            let already = store.db.feed.iter().any(|f| f.idea_id == idea.id);
                            if !already {
                                store.db.feed.insert(0, FeedItem {
                                    id: util::new_id("feed"),
                                    title: format!("💡 {}", idea.title),
                                    body: idea.body.clone(),
                                    source: "idea-post".into(), ts: util::now_ms(),
                                    category: "Idea".into(), kicker: "想法".into(),
                                    why: if idea.rationale.is_empty() {
                                        "依你的記憶與目標策展，可一鍵執行".into()
                                    } else { idea.rationale.clone() },
                                    idea_id: idea.id.clone(), ..Default::default()
                                });
                            }
                        }
                        store.save();
                    }
                    app.broadcast("*", json!({"type":"inbox"}));
                    app.broadcast("*", json!({"type":"notify",
                        "message": if failed { "Feed 產生失敗（見 Feed 帖說明）" } else { "Feed 已產生新的一則" },
                        "level": if failed { "error" } else { "info" }}));
                });
                ok(json!({"ok": true, "message": "已在背景產生 Feed，完成後會通知"}))
            }
            // ---------- 目標 ----------
            ("GET", ["api", "goals"]) => {
                let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                match page_of(req, store.db.goals.len()) {
                    Some((a, b, limit)) => ok(json!({"items": store.db.goals[a..b],
                        "total": store.db.goals.len(), "offset": a, "limit": limit})),
                    None => ok(serde_json::to_value(&store.db.goals).unwrap()),
                }
            }
            ("POST", ["api", "goals"]) => {
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                let new_id = util::new_id("goal");
                if let Err(e) = validate_goal_parent(&store.db.goals, &new_id,
                    body["parentId"].as_str().unwrap_or("")) {
                    return err(&e);
                }
                let goal = Goal {
                    id: new_id,
                    title: body["title"].as_str().unwrap_or("未命名目標").into(),
                    detail: body["detail"].as_str().unwrap_or("").into(),
                    status: "active".into(),
                    logs: vec![],
                    created_at: util::now_ms(),
                    parent_id: body["parentId"].as_str().unwrap_or("").into(),
                    sort_order: body["sortOrder"].as_i64().unwrap_or(0),
                    muted: false,
                };
                store.db.goals.insert(0, goal.clone());
                store.save();
                ok(serde_json::to_value(goal).unwrap())
            }
            ("PATCH", ["api", "goals", id]) => {
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                if !store.db.goals.iter().any(|g| &g.id == id) {
                    return err("找不到目標");
                }
                if let Some(parent) = body["parentId"].as_str() {
                    if let Err(e) = validate_goal_parent(&store.db.goals, id, parent) {
                        return err(&e);
                    }
                }
                if let Some(st) = body["status"].as_str() {
                    if !["active", "done"].contains(&st) {
                        return err("目標 status 只能是 active / done");
                    }
                }
                if let Some(g) = store.db.goals.iter_mut().find(|g| &g.id == id) {
                    if let Some(t) = body["title"].as_str() { g.title = t.into(); }
                    if let Some(d) = body["detail"].as_str() { g.detail = d.into(); }
                    if let Some(s) = body["status"].as_str() { g.status = s.into(); }
                    if let Some(v) = body["parentId"].as_str() { g.parent_id = v.into(); }
                    if let Some(v) = body["sortOrder"].as_i64() { g.sort_order = v; }
                    if let Some(v) = body["muted"].as_bool() { g.muted = v; }
                    store.save();
                    ok(json!({"ok":true}))
                } else { err("找不到目標") }
            }
            ("DELETE", ["api", "goals", id]) => {
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                store.db.goals.retain(|g| &g.id != id && g.parent_id != *id);
                store.db.schedules.retain(|x| x.goal_id != *id);
                store.save();
                ok(json!({"ok":true}))
            }
            ("POST", ["api", "goals", id, "log"]) => {
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(g) = store.db.goals.iter_mut().find(|g| &g.id == id) {
                    g.logs.push(json!({"ts":util::now_ms(),"text":body["text"].as_str().unwrap_or("")}));
                    store.save();
                    ok(json!({"ok":true}))
                } else { err("找不到目標") }
            }
            // ---------- v0.7 Tracking（期限追蹤，獨立於目標） ----------
            ("GET", ["api", "tracking"]) => {
                let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                let now = util::now_ms();
                ok(json!(store.db.tracking.iter().map(|t| t.to_json(now)).collect::<Vec<_>>()))
            }
            ("POST", ["api", "tracking"]) => {
                let title = body["title"].as_str().unwrap_or("").trim().to_string();
                if title.is_empty() { return err("追蹤標題不可為空"); }
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                let goal_id = body["goalId"].as_str().unwrap_or("").to_string();
                if !goal_id.is_empty() && !store.db.goals.iter().any(|g| g.id == goal_id) {
                    return err("goalId 指向的目標不存在");
                }
                let due = match parse_due_at(&body["dueAt"], store.db.config.timezone_offset_minutes) {
                    Ok(d) => d, Err(e) => return err(&e),
                };
                let item = Tracking {
                    id: util::new_id("track"), title,
                    detail: body["detail"].as_str().unwrap_or("").into(),
                    status: "active".into(), due_at: due,
                    created_at: util::now_ms(),
                    chat_id: body["chatId"].as_str().unwrap_or("").into(),
                    goal_id,
                    auto_check: body["autoCheck"].as_str().unwrap_or("").into(),
                    ..Default::default()
                };
                store.db.tracking.insert(0, item.clone());
                store.save();
                ok(item.to_json(util::now_ms()))
            }
            ("PATCH", ["api", "tracking", id]) => {
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                let offset = store.db.config.timezone_offset_minutes;
                let due = if body.get("dueAt").is_some() {
                    match parse_due_at(&body["dueAt"], offset) {
                        Ok(d) => Some(d), Err(e) => return err(&e),
                    }
                } else { None };
                if let Some(t) = store.db.tracking.iter_mut().find(|t| &t.id == id) {
                    if let Some(v) = body["title"].as_str() { t.title = v.into(); }
                    if let Some(v) = body["detail"].as_str() { t.detail = v.into(); }
                    if let Some(v) = body["autoCheck"].as_str() { t.auto_check = v.into(); }
                    if let Some(d) = due { t.due_at = d; }
                    if let Some(st) = body["status"].as_str() {
                        if !["active", "done"].contains(&st) {
                            return err("tracking status 只能是 active / done");
                        }
                        t.status = st.into();
                        t.completed_at = if st == "done" { Some(util::now_ms()) } else { None };
                    }
                    let out = t.to_json(util::now_ms());
                    store.save();
                    ok(out)
                } else { err("找不到追蹤事項") }
            }
            ("POST", ["api", "tracking", id, "complete"]) => {
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(t) = store.db.tracking.iter_mut().find(|t| &t.id == id) {
                    t.status = "done".into();
                    t.completed_at = Some(util::now_ms());
                    t.logs.push(json!({"ts":util::now_ms(),"text":"完成"}));
                    let out = t.to_json(util::now_ms());
                    store.save();
                    ok(out)
                } else { err("找不到追蹤事項") }
            }
            ("DELETE", ["api", "tracking", id]) => {
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                let before = store.db.tracking.len();
                store.db.tracking.retain(|t| &t.id != id);
                store.save();
                if store.db.tracking.len() < before { ok(json!({"ok":true})) }
                else { err("找不到追蹤事項") }
            }
            // ---------- 排程 ----------
            ("GET", ["api", "schedules"]) => {
                // H5：預設摘要（runHistory 只帶最近一筆）；?full=1 舊全量；
                // ?limit=&offset= 分頁 wrapper，無參數維持陣列形狀
                let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                let full = req.query.get("full").map(|v| v == "1" || v == "true").unwrap_or(false);
                let total = store.db.schedules.len();
                let limit = req.query.get("limit").and_then(|v| v.parse::<usize>().ok());
                let offset = req.query.get("offset")
                    .and_then(|v| v.parse::<usize>().ok()).unwrap_or(0);
                let start = offset.min(total);
                let end = limit.map(|l| (start + l).min(total)).unwrap_or(total);
                let items: Vec<Value> = store.db.schedules[start..end].iter()
                    .map(|s| if full { schedule_value(s) } else { schedule_value_summary(s) })
                    .collect();
                if let Some(limit) = limit {
                    ok(json!({"items": items, "total": total, "offset": offset, "limit": limit}))
                } else {
                    ok(json!(items))
                }
            }
            ("GET", ["api", "schedules", id]) => {
                let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                match store.db.schedules.iter().find(|s| &s.id == id) {
                    Some(s) => ok(schedule_value(s)),
                    None => err("找不到排程"),
                }
            }
            ("POST", ["api", "schedules", id, "unblock"]) => {
                // v0.8 解除 blocked：記 unblocked 歷史；runNow=true 立即手動執行
                let run_now = body["runNow"].as_bool().unwrap_or(false);
                let sched = {
                    let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                    let found = store.db.schedules.iter().find(|x| &x.id == id).cloned();
                    if found.is_some() {
                        set_history(&mut store, id, json!({"ts":util::now_ms(),
                            "status":"unblocked","summary":"使用者已解除阻擋","attempt":0}));
                        store.log_activity("schedule", "使用者解除排程阻擋");
                        store.save();
                    }
                    found
                };
                match sched {
                    Some(s) => {
                        if run_now {
                            let app = self.clone();
                            std::thread::spawn(move || app.execute_schedule_opts(&s, false, true));
                        }
                        ok(json!({"ok":true,"unblocked":true,"runNow":run_now,
                            "message": if run_now { "已解除並立即執行" } else { "已解除阻擋，下次排程時間照常執行" }}))
                    }
                    None => err("找不到排程"),
                }
            }
            ("POST", ["api", "schedules", "template"]) => {
                let name = body["name"].as_str().unwrap_or("");
                match schedule_template(name) {
                    Some((title, prompt, kind, expr, target, mode, cat)) => {
                        let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                        if store.db.schedules.iter().any(|s| s.name == title) {
                            return err("此範本排程已存在");
                        }
                        let zone = store.db.config.timezone_name.clone();
                        let sched = Schedule {
                            id: util::new_id("sched"),
                            name: title.into(),
                            prompt: prompt.into(),
                            kind: kind.into(),
                            expr: expr.into(),
                            enabled: true,
                            target: target.into(),
                            mode: mode.into(),
                            next_run: crate::v11::schedule_next_zone(kind, expr, util::now_ms(), &zone),
                            last_run: None,
                            missed: 0,
                            created_at: util::now_ms(), category: cat.into(), ..Default::default()
                        };
                        store.db.schedules.push(sched.clone());
                        store.save();
                        ok(serde_json::to_value(sched).unwrap())
                    }
                    None => err("未知範本"),
                }
            }
            ("POST", ["api", "schedules"]) => {
                let kind = body["kind"].as_str().unwrap_or("cron").to_string();
                let expr = body["expr"].as_str().unwrap_or("").to_string();
                if body["name"].as_str().unwrap_or("").trim().is_empty()
                    && body["prompt"].as_str().unwrap_or("").trim().is_empty() {
                    return err("排程需要名稱與要做的事（prompt）");
                }
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                let tz = body["timezone"].as_str().unwrap_or("").trim().to_string();
                let zone = if tz.is_empty() {
                    store.db.config.timezone_name.clone()
                } else {
                    tz.clone()
                };
                let next = match validate_schedule_zone(&kind, &expr, &zone) {
                    Ok(n) => n,
                    Err(e) => return err(&e),
                };
                let sched = Schedule {
                    id: util::new_id("sched"),
                    timezone: tz,
                    name: body["name"].as_str().unwrap_or("未命名排程").into(),
                    prompt: body["prompt"].as_str().unwrap_or("").into(),
                    kind,
                    expr,
                    enabled: body["enabled"].as_bool().unwrap_or(true),
                    target: body["target"].as_str().unwrap_or("feed").into(),
                    mode: body["mode"].as_str().unwrap_or("auto").into(),
                    next_run: next,
                    last_run: None,
                    missed: 0,
                    created_at: util::now_ms(),
                    chat_id: body["chatId"].as_str().unwrap_or("").into(),
                    goal_id: body["goalId"].as_str().unwrap_or("").into(),
                    run_history: vec![], hook_state: String::new(),
                    category: body["category"].as_str().map(|x| x.to_string())
                        .unwrap_or_else(|| if body["goalId"].as_str().map(|g| !g.is_empty()).unwrap_or(false) {
                            "goal-checkin".into()
                        } else { "user".into() }),
                };
                store.db.schedules.push(sched.clone());
                store.save();
                ok(serde_json::to_value(sched).unwrap())
            }
            ("PATCH", ["api", "schedules", id]) => {
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                let config_zone = store.db.config.timezone_name.clone();
                if let Some(s) = store.db.schedules.iter_mut().find(|s| &s.id == id) {
                    if let Some(v) = body["name"].as_str() { s.name = v.into(); }
                    if let Some(v) = body["prompt"].as_str() { s.prompt = v.into(); }
                    if let Some(v) = body["kind"].as_str() { s.kind = v.into(); }
                    if let Some(v) = body["expr"].as_str() { s.expr = v.into(); }
                    if let Some(v) = body["enabled"].as_bool() { s.enabled = v; }
                    if let Some(v) = body["target"].as_str() { s.target = v.into(); }
                    if let Some(v) = body["mode"].as_str() { s.mode = v.into(); }
                    if let Some(v) = body["chatId"].as_str() { s.chat_id = v.into(); }
                    if let Some(v) = body["goalId"].as_str() { s.goal_id = v.into(); }
                    if let Some(v) = body["timezone"].as_str() { s.timezone = v.trim().into(); }
                    let zone = effective_zone(s, &config_zone);
                    match validate_schedule_zone(&s.kind.clone(), &s.expr.clone(), &zone) {
                        Ok(n) => s.next_run = n,
                        Err(e) => return err(&e),
                    }
                    store.save();
                    ok(json!({"ok":true}))
                } else { err("找不到排程") }
            }
            ("DELETE", ["api", "schedules", id]) => {
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                store.db.schedules.retain(|s| &s.id != id);
                store.save();
                ok(json!({"ok":true}))
            }
            ("POST", ["api", "schedules", id, "run"]) => {
                let sched = self
                    .store
                    .lock()
                    .unwrap()
                    .db
                    .schedules
                    .iter()
                    .find(|s| &s.id == id)
                    .cloned();
                match sched {
                    Some(s) => {
                        if self.permission_of("schedules", &s.id) == "deny" {
                            return err("此排程在 Permissions 設定為 Deny，未執行（到 Settings > Permissions 調整）");
                        }
                        // B2：只做友善錯誤檢查，登記由 execute 入口 RAII 收斂
                        if self.sched_running.lock().unwrap_or_else(|e| e.into_inner()).contains(&s.id) {
                            return err("此排程正在執行中，請等它完成");
                        }
                        let app = self.clone();
                        std::thread::spawn(move || app.execute_schedule_opts(&s, false, true));
                        ok(json!({"ok":true,"message":"已在背景執行，完成後進 Feed/Inbox"}))
                    }
                    None => err("找不到排程"),
                }
            }
            // ---------- Feed / Ideas / Inbox ----------
            ("GET", ["api", "feed"]) => {
                let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                match page_of(req, store.db.feed.len()) {
                    Some((a, b, limit)) => ok(json!({"items": store.db.feed[a..b],
                        "total": store.db.feed.len(), "offset": a, "limit": limit})),
                    None => ok(serde_json::to_value(&store.db.feed).unwrap()),
                }
            }
            ("POST", ["api", "feed"]) => {
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                let item = FeedItem {
                    id: util::new_id("feed"),
                    title: body["title"].as_str().unwrap_or("").into(),
                    body: body["body"].as_str().unwrap_or("").into(),
                    source: body["source"].as_str().unwrap_or("manual").into(),
                    ts: util::now_ms(), category: body["category"].as_str().unwrap_or("手動").into(),
                    kicker: body["kicker"].as_str().unwrap_or("").into(),
                    why: body["why"].as_str().map(|x| x.to_string()).unwrap_or_else(||
                        feed_why(&store.db.config.feed_prompt.clone(),
                            &store.db.config.proactive_topics.clone(),
                            &store.db.taste.clone(), "手動新增")),
                    ..Default::default()
                };
                store.db.feed.insert(0, item.clone());
                store.save();
                ok(serde_json::to_value(item).unwrap())
            }
            ("DELETE", ["api", "feed", id]) => {
                // v0.7 刪除記 taste（delete 少寫類似）
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                let title = store.db.feed.iter().find(|f| &f.id == id).map(|f| f.title.clone());
                match title {
                    Some(t) => {
                        store.record_taste("delete", &t);
                        store.db.feed.retain(|f| &f.id != id);
                        store.save();
                        ok(json!({"ok":true,"tasteRecorded":"delete"}))
                    }
                    None => err("找不到 Feed 帖"),
                }
            }
            ("POST", ["api", "feed", id, "discuss"]) => {
                // v0.7 Discuss 記 taste（discuss 多寫類似）；UI 開討論對話前呼叫
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                match store.db.feed.iter().find(|f| &f.id == id).map(|f| f.title.clone()) {
                    Some(t) => { store.record_taste("discuss", &t); store.save();
                        ok(json!({"ok":true,"tasteRecorded":"discuss"})) }
                    None => err("找不到 Feed 帖"),
                }
            }
            ("GET", ["api", "ideas"]) => {
                let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                match page_of(req, store.db.ideas.len()) {
                    Some((a, b, limit)) => ok(json!({"items": store.db.ideas[a..b],
                        "total": store.db.ideas.len(), "offset": a, "limit": limit})),
                    None => ok(serde_json::to_value(&store.db.ideas).unwrap()),
                }
            }
            ("POST", ["api", "ideas"]) => {
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                let item = Idea {
                    id: util::new_id("idea"),
                    title: body["title"].as_str().unwrap_or("").into(),
                    body: body["body"].as_str().unwrap_or("").into(),
                    status: "open".into(),
                    ts: util::now_ms(), expires_at: util::now_ms()+14*86_400_000,
                    rationale: body["rationale"].as_str().unwrap_or("").into(),
                    sources: body["sources"].as_array().cloned().unwrap_or_default(),
                    ..Default::default()
                };
                store.db.ideas.insert(0, item.clone());
                store.save();
                ok(serde_json::to_value(item).unwrap())
            }
            ("PATCH", ["api", "ideas", id]) => {
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(i) = store.db.ideas.iter_mut().find(|i| &i.id == id) {
                    if let Some(s) = body["status"].as_str() { i.status = s.into();
                        if s=="skipped" { let t=i.title.clone(); store.db.taste.insert(0,json!({"ts":util::now_ms(),"kind":"idea-skip","title":t})); } }
                    store.save();
                    ok(json!({"ok":true}))
                } else { err("找不到 idea") }
            }
            ("DELETE", ["api", "ideas", id]) => {
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                store.db.ideas.retain(|i| &i.id != id);
                store.save();
                ok(json!({"ok":true}))
            }
            ("POST", ["api", "ideas", id, "run"]) => {
                let idea = {
                    let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                    let found = store.db.ideas.iter_mut().find(|i| &i.id == id).map(|i| {
                        i.status = "done".into();
                        (i.title.clone(), i.body.clone())
                    });
                    store.save();
                    found
                };
                match idea {
                    Some((title, body_text)) => {
                        let task = format!("執行這個想法：{}\n\n{}", title, body_text);
                        match self.spawn_subagent(task, String::new()) {
                            Ok(sid) => ok(json!({"ok":true,"subagentId":sid,
                                "card":{"type":"subagent","id":sid,"status":"running"}})),
                            Err(e) => err(&e),
                        }
                    }
                    None => err("找不到 idea"),
                }
            }
            ("GET", ["api", "inbox"]) => {
                let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                match page_of(req, store.db.inbox.len()) {
                    Some((a, b, limit)) => ok(json!({"items": store.db.inbox[a..b],
                        "total": store.db.inbox.len(), "offset": a, "limit": limit})),
                    None => ok(serde_json::to_value(&store.db.inbox).unwrap()),
                }
            }
            ("PATCH", ["api", "inbox", id]) => {
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(i) = store.db.inbox.iter_mut().find(|i| &i.id == id) {
                    if let Some(r) = body["read"].as_bool() { i.read = r; }
                    store.save();
                    ok(json!({"ok":true}))
                } else { err("找不到 inbox 項目") }
            }
            ("DELETE", ["api", "inbox", id]) => {
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                store.db.inbox.retain(|i| &i.id != id);
                store.save();
                ok(json!({"ok":true}))
            }
            // ---------- 子代理 ----------
            ("GET", ["api", "subagents"]) => {
                ok(serde_json::to_value(&self.store.lock().unwrap_or_else(|e| e.into_inner()).db.subagents).unwrap())
            }
            ("POST", ["api", "subagents"]) => {
                let task = body["task"].as_str().unwrap_or("").trim().to_string();
                if task.is_empty() {
                    return err("任務不可為空");
                }
                match self.spawn_subagent_ctx(task.clone(),
                    body["chatId"].as_str().unwrap_or("").into(),
                    body["context"].as_str().unwrap_or("").into()) {
                    Ok(sid) => ok(json!({"ok":true,"id":sid,"subagentId":sid,
                        "card":{"type":"subagent","id":sid,"task":task,"status":"running"}})),
                    Err(e) => err(&e),
                }
            }
            ("POST", ["api", "subagents", id, "stop"]) => {
                let v = self.stop_subagent(id);
                if v["ok"].as_bool() == Some(true) { ok(v) } else { err("找不到子代理") }
            }
            // ---------- 成果庫 ----------
            ("GET", ["api", "spaces"]) => ok(json!(self.list_spaces())),
            ("POST", ["api", "spaces", "open-link"]) => {
                // v0.20.1 受限開啟連結：5 分鐘、只准該檔，避免主 token 進
                // HTML/SVG 的 location 被腳本讀走
                let rel = body["path"].as_str().unwrap_or("").to_string();
                let valid = {
                    let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                    store.safe_path_in(&rel, &["workspace/"])
                        .map(|p| p.is_file()).unwrap_or(false)
                };
                if !valid {
                    err("檔案不存在或路徑不合法")
                } else {
                    match crate::v11::random_hex(24) {
                        Ok(ft) => {
                            let exp = util::now_ms() + 5 * 60 * 1000;
                            let mut map = self.file_tokens.lock().unwrap_or_else(|e| e.into_inner());
                            map.retain(|_, (_, e)| *e > util::now_ms());
                            map.insert(ft.clone(), (rel.clone(), exp));
                            ok(json!({"ok": true, "expiresAt": exp,
                                "url": format!("/api/spaces/file?path={}&ftoken={}",
                                    crate::http::url_encode(&rel), ft)}))
                        }
                        Err(e) => err(&e),
                    }
                }
            }
            ("GET", ["api", "spaces", "file"]) => {
                let rel = req.query.get("path").cloned().unwrap_or_default();
                if let Err(e) = self.space_gate(&rel, false) { return err(&e); }
                let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                match store.safe_path(&rel) {
                    Some(p) if p.is_file() => {
                        let data = fs::read(&p).unwrap_or_default();
                        let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
                        let ct = match ext.as_str() {
                            "html" | "htm" => "text/html; charset=utf-8",
                            "md" | "txt" | "json" | "csv" | "log" => "text/plain; charset=utf-8",
                            "png" => "image/png",
                            "jpg" | "jpeg" => "image/jpeg",
                            "gif" => "image/gif",
                            "svg" => "image/svg+xml",
                            "webp" => "image/webp",
                            "pdf" => "application/pdf",
                            // v0.17.1：影片正確 MIME；webm 語音訊息（library/voice）
                            // 仍是 audio，其餘 webm 視為影片（原全標 audio 無法播）
                            "mp4" => "video/mp4",
                            "mov" => "video/quicktime",
                            "webm" if rel.contains("/voice/") => "audio/webm",
                            "webm" => "video/webm",
                            "mp3" => "audio/mpeg",
                            "m4a" => "audio/mp4",
                            "ogg" => "audio/ogg",
                            "wav" => "audio/wav",
                            "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
                            "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
                            "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
                            "zip" => "application/zip",
                            _ => "application/octet-stream",
                        };
                        let mut headers = vec![];
                        if req.query.get("download").map(|d| d == "1").unwrap_or(false) {
                            headers.push((
                                "Content-Disposition".into(),
                                format!("attachment; filename=\"{}\"", p.file_name().unwrap_or_default().to_string_lossy()),
                            ));
                        }
                        // v0.17.1：Range 串流（影片拖曳/邊播邊載）；不合法 range 回完整內容
                        headers.push(("Accept-Ranges".into(), "bytes".into()));
                        headers.push(("X-Content-Type-Options".into(), "nosniff".into()));
                        // v0.20.1 HTML/SVG 是不可信內容：CSP sandbox 隔離同源，
                        // 腳本拿不到主頁面 DOM/storage；開啟連結另走受限 ftoken
                        if matches!(ext.as_str(), "html" | "htm" | "svg") {
                            headers.push(("Content-Security-Policy".into(),
                                "sandbox allow-scripts".into()));
                        }
                        if let Some(range) = req.header("range") {
                            if let Some((start, end)) =
                                crate::http::parse_range(range, data.len() as u64)
                            {
                                headers.push((
                                    "Content-Range".into(),
                                    format!("bytes {}-{}/{}", start, end, data.len()),
                                ));
                                return Response::Bytes {
                                    status: 206,
                                    content_type: ct.into(),
                                    body: data[start as usize..=end as usize].to_vec(),
                                    extra_headers: headers,
                                };
                            }
                        }
                        Response::Bytes {
                            status: 200,
                            content_type: ct.into(),
                            body: data,
                            extra_headers: headers,
                        }
                    }
                    _ => err("檔案不存在或路徑不合法"),
                }
            }
            // ---------- 記憶 ----------
            ("GET", ["api", "memory", "files"]) => {
                ok(json!(self.store.lock().unwrap_or_else(|e| e.into_inner()).memory_files()))
            }
            ("GET", ["api", "memory", "file"]) => {
                let rel = req.query.get("path").cloned().unwrap_or_default();
                let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                match store.safe_path_in(&rel, &["MEMORY.md", "SOUL.md", "IDENTITY.md",
                        "USER.md", "AGENTS.md", "memory/"])
                    .filter(|_| rel.ends_with(".md")) {
                    Some(p) => match fs::read_to_string(&p) {
                        Ok(c) => ok(json!({"path":rel,"content":c})),
                        Err(_) => err("讀不到檔案"),
                    },
                    None => err("路徑不合法"),
                }
            }
            ("PUT", ["api", "memory", "file"]) => {
                let rel = body["path"].as_str().unwrap_or("").to_string();
                let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                match store.safe_path_in(&rel, &["MEMORY.md", "SOUL.md", "IDENTITY.md",
                        "USER.md", "AGENTS.md", "memory/"])
                    .filter(|_| rel.ends_with(".md")) {
                    Some(p) => {
                        match util::atomic_write(&p, body["content"].as_str().unwrap_or("").as_bytes()) {
                            Ok(()) => ok(json!({"ok":true})),
                            Err(e) => err(&e.to_string()),
                        }
                    }
                    None => err("路徑不合法"),
                }
            }
            ("GET", ["api", "memory", "search"]) => {
                let q = req.query.get("q").cloned().unwrap_or_default();
                if q.trim().is_empty() {
                    return ok(json!([]));
                }
                ok(json!({"indexing": self.search_warming.load(std::sync::atomic::Ordering::SeqCst),
                    "results": self.store.lock().unwrap_or_else(|e| e.into_inner()).memory_search(&q)}))
            }

            // ---------- v0.3 公司內 MCP ----------
            ("GET", ["api", "mcp"]) => ok(self.mcp.list_json()),
            ("PUT", ["api", "mcp"]) | ("POST", ["api", "mcp"]) => {
                let Some(list) = body["servers"].as_array() else {
                    return err("格式錯誤：需要 {servers:[...]}");
                };
                let (old, _) = self.mcp.servers().unwrap_or_default();
                let servers = mcp::servers_from_ui(list, &old);
                // 名稱重複檢查
                let mut names: Vec<&str> = servers.iter().map(|x| x.name.as_str()).collect();
                names.sort();
                if names.windows(2).any(|w| w[0] == w[1]) {
                    return err("MCP server 名稱不可重複");
                }
                match mcp::save_config(&self.home, &servers) {
                    Ok(()) => {
                        self.mcp.invalidate();
                        ok(self.mcp.list_json())
                    }
                    Err(e) => err(&e),
                }
            }
            ("POST", ["api", "mcp", "test"]) => {
                let name = body["name"].as_str().unwrap_or("");
                if name.is_empty() {
                    err("需要 server 名稱")
                } else {
                    ok(self.mcp.test(name))
                }
            }
            // B6：GET 只回快取（不 spawn stdio/不連 HTTP）；POST 才連線列工具
            ("GET", ["api", "mcp", "tools"]) => {
                match req.query.get("server") {
                    Some(name) if !name.is_empty() => match self.mcp.cached_tools(name) {
                        Ok(tools) => ok(json!({"servers": [{
                            "server": name, "tools": tools, "cachedOnly": true,
                        }], "cachedOnly": true})),
                        Err(e) => Response::json(400, &e.to_json()),
                    },
                    _ => ok(self.mcp.cached_all_tools()),
                }
            }
            ("POST", ["api", "mcp", "tools"]) => {
                let name = body["server"].as_str().unwrap_or("");
                if !name.is_empty() {
                    match self.mcp.tools(name, false) {
                        Ok(tools) => ok(json!({"servers": [{
                            "server": name, "tools": tools,
                        }]})),
                        Err(e) => Response::json(400, &e.to_json()),
                    }
                } else {
                    ok(self.mcp.all_tools())
                }
            }
            ("POST", ["api", "mcp", "call"]) => {
                let server = body["server"].as_str().unwrap_or("").to_string();
                let tool = body["tool"].as_str().unwrap_or("").to_string();
                let arguments = body.get("arguments").cloned().unwrap_or(json!({}));
                let chat_id = body["chatId"].as_str().unwrap_or("").to_string();
                let background = body["background"].as_bool().unwrap_or(false);
                if server.is_empty() || tool.is_empty() {
                    err("需要 server 與 tool")
                } else {
                    match self.mcp_call_gated(&server, &tool, arguments, &chat_id, background) {
                        Ok(v) => ok(v),
                        Err(e) => {
                            let status = if e.kind == "denied" || e.kind == "background_denied" {
                                403
                            } else {
                                400
                            };
                            Response::json(status, &e.to_json())
                        }
                    }
                }
            }

            ("POST", ["api", "mcp", "resources"]) => {
                let server=body["server"].as_str().unwrap_or("").to_string();
                let chat_id=body["chatId"].as_str().unwrap_or("").to_string();
                let background=body["background"].as_bool().unwrap_or(false);
                match self.mcp_capability_gated(&server,"resources/list",&chat_id,background).and_then(|_|self.mcp.resources(&server)) {
                    Ok(v)=>ok(v), Err(e)=>Response::json(if e.kind=="denied"||e.kind=="background_denied"{403}else{400},&e.to_json())
                }
            }
            ("POST", ["api", "mcp", "resource-read"]) => {
                let server=body["server"].as_str().unwrap_or("").to_string();
                let uri=body["uri"].as_str().unwrap_or("").to_string();
                let chat_id=body["chatId"].as_str().unwrap_or("").to_string();
                let background=body["background"].as_bool().unwrap_or(false);
                match self.mcp_capability_gated(&server,"resources/read",&chat_id,background).and_then(|cfg|self.mcp.resource_read_raw(&cfg,&uri)) {
                    Ok(v)=>ok(v), Err(e)=>Response::json(if e.kind=="denied"||e.kind=="background_denied"{403}else{400},&e.to_json())
                }
            }
            ("POST", ["api", "mcp", "prompts"]) => {
                let server=body["server"].as_str().unwrap_or("").to_string();
                let chat_id=body["chatId"].as_str().unwrap_or("").to_string();
                let background=body["background"].as_bool().unwrap_or(false);
                match self.mcp_capability_gated(&server,"prompts/list",&chat_id,background).and_then(|_|self.mcp.prompts(&server)) {
                    Ok(v)=>ok(v), Err(e)=>Response::json(if e.kind=="denied"||e.kind=="background_denied"{403}else{400},&e.to_json())
                }
            }
            ("POST", ["api", "mcp", "prompt-get"]) => {
                let server=body["server"].as_str().unwrap_or("").to_string();
                let prompt=body["prompt"].as_str().unwrap_or("").to_string();
                let arguments=body.get("arguments").cloned().unwrap_or(json!({}));
                let chat_id=body["chatId"].as_str().unwrap_or("").to_string();
                let background=body["background"].as_bool().unwrap_or(false);
                match self.mcp_capability_gated(&server,"prompts/get",&chat_id,background).and_then(|cfg|self.mcp.prompt_get_raw(&cfg,&prompt,arguments)) {
                    Ok(v)=>ok(v), Err(e)=>Response::json(if e.kind=="denied"||e.kind=="background_denied"{403}else{400},&e.to_json())
                }
            }
            ("DELETE", ["api", "mcp", "servers", name]) => {
                let (old, _) = self.mcp.servers().unwrap_or_default();
                let servers: Vec<_> = old.into_iter().filter(|x| &x.name != name).collect();
                match mcp::save_config(&self.home, &servers) {
                    Ok(()) => {
                        self.mcp.invalidate();
                        ok(self.mcp.list_json())
                    }
                    Err(e) => err(&e),
                }
            }
            // ---------- v0.4 本機瀏覽器 ----------
            ("GET", ["api", "browser"]) => {
                let mut v = self.browser.status_json();
                let perms = self.browser_permissions_json();
                v["permissions"] = perms.clone();
                v["visit"] = perms["visit"].clone();
                v["download"] = perms["download"].clone();
                v["upload"] = perms["upload"].clone();
                v["credentialFill"] = perms["credentialFill"].clone();
                ok(v)
            }
            ("POST", ["api", "browser", "start"]) => {
                match self.browser.start(body["headless"].as_bool(), "user") {
                    Ok(v) => ok(v),
                    Err(e) => Response::json(400, &e.to_json()),
                }
            }
            ("POST", ["api", "browser", "stop"]) => {
                match self.browser.stop("user") {
                    Ok(v) => ok(v),
                    Err(e) => Response::json(400, &e.to_json()),
                }
            }
            ("POST", ["api", "browser", "action"]) => {
                let action = body["action"].as_str().unwrap_or("").to_string();
                if action.is_empty() {
                    err("需要 action")
                } else {
                    let params = body.get("params").cloned().unwrap_or(json!({}));
                    let chat_id = body["chatId"].as_str().unwrap_or("").to_string();
                    let background = body["background"].as_bool().unwrap_or(false);
                    let manual = body["manual"].as_bool().unwrap_or(false);
                    match self.browser_action_gated(&action, params, &chat_id, background, manual) {
                        Ok(v) => ok(v),
                        Err(e) => {
                            let status = if e.kind == "denied" || e.kind == "takeover" {
                                403
                            } else {
                                400
                            };
                            Response::json(status, &e.to_json())
                        }
                    }
                }
            }
            ("PUT", ["api", "browser", "permissions"])
            | ("POST", ["api", "browser", "permissions"]) => {
                let host = body["host"].as_str().unwrap_or("");
                let permission = body["permission"].as_str();
                match self.browser.set_permission(host, permission) {
                    Ok(v) => ok(v),
                    Err(e) => Response::json(400, &e.to_json()),
                }
            }
            ("PUT", ["api", "browser", "config"])
            | ("POST", ["api", "browser", "config"]) => {
                if let Err(e) = self.save_browser_permissions(&body) {
                    return err(&e);
                }
                match self.browser.update_config(&body) {
                    Ok(mut v) => {
                        v["permissions"] = self.browser_permissions_json();
                        ok(v)
                    }
                    Err(e) => Response::json(400, &e.to_json()),
                }
            }
            // ---------- Skills / Connectors / 設定 ----------
            ("GET", ["api", "skills"]) => ok(json!(self.list_skills())),
            ("POST", ["api", "skills", "toggle"]) => {
                let name = body["name"].as_str().unwrap_or("").trim().to_string();
                let enabled = body["enabled"].as_bool().unwrap_or(true);
                match self.toggle_skill(&name, enabled) {
                    Ok(v) => ok(v),
                    Err(e) => err(&e),
                }
            }
            ("GET", ["api", "skills", "preview"]) => {
                let name = req.query.get("name").cloned().unwrap_or_default();
                match self.skill_preview(&name) {
                    Ok(v) => ok(v),
                    Err(e) => err(&e),
                }
            }
            ("GET", ["api", "skills", "export"]) => {
                let name = req.query.get("name").cloned().unwrap_or_default();
                match self.skill_export(&name) {
                    Ok(v) => ok(v),
                    Err(e) => err(&e),
                }
            }
            ("POST", ["api", "skills", "import"]) => {
                let name = body["name"].as_str().unwrap_or("").trim().to_string();
                let content = body["content"].as_str().unwrap_or("").to_string();
                let overwrite = body["overwrite"].as_bool().unwrap_or(false);
                match self.skill_import(&name, &content, overwrite) {
                    Ok(v) => ok(v),
                    Err(e) => err(&e),
                }
            }
            // ---------- v0.10 更新機制 ----------
            ("GET", ["api", "update"]) => ok(self.update_status_json()),
            ("PUT", ["api", "update"]) => {
                let mut settings = crate::v10::load_update_settings(&self.home);
                if let Some(b) = body["enabled"].as_bool() { settings.enabled = b; }
                if let Some(r) = body["repo"].as_str() {
                    let r = r.trim();
                    if !r.is_empty() { settings.repo = r.into(); }
                }
                if let Some(a) = body["apiBase"].as_str() {
                    let a = a.trim().trim_end_matches('/');
                    if !a.is_empty() { settings.api_base = a.into(); }
                }
                if let Some(m) = body["mode"].as_str() {
                    if !crate::v10::valid_update_mode(m) {
                        return err("更新模式只能是 notify（只通知）/ download（自動下載）/ auto（自動套用重啟）");
                    }
                    settings.mode = m.into();
                }
                match crate::v10::save_update_settings(&self.home, &settings) {
                    Ok(()) => {
                        self.publish_status();
                        ok(self.update_status_json())
                    }
                    Err(e) => err(&e),
                }
            }
            ("POST", ["api", "update", "check"]) => {
                let app = self.clone();
                // 網路檢查可能慢：同步跑但有 timeout（http_get_bytes 10s 連線）
                match app.run_update_check() {
                    Ok(v) => ok(v),
                    Err(e) => err(&e),
                }
            }
            ("POST", ["api", "update", "download"]) => {
                match self.run_update_download() {
                    Ok(v) => ok(v),
                    Err(e) => err(&e),
                }
            }
            ("POST", ["api", "update", "apply"]) => {
                let restart = body["restart"].as_bool().unwrap_or(true);
                match self.run_update_apply_opts(restart) {
                    Ok(v) => ok(v),
                    Err(e) => err(&e),
                }
            }
            // ---------- v0.14 服務控制 ----------
            ("POST", ["api", "service", "restart"]) => {
                if crate::v14::is_supervised() {
                    let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                    store.log_activity("service", "使用者從 UI 請求重啟服務（supervisor 帶起）");
                    store.save();
                    drop(store);
                    std::thread::spawn(|| {
                        std::thread::sleep(Duration::from_millis(400));
                        std::process::exit(crate::v14::RESTART_EXIT_CODE);
                    });
                    ok(json!({"ok": true, "restartScheduled": true,
                        "message": "服務重啟中，稍後重新整理頁面"}))
                } else {
                    err("目前以 --no-supervisor 執行，無法自動重啟；請手動關閉後重新啟動 Meowse")
                }
            }
            ("POST", ["api", "service", "stop"]) => {
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                store.log_activity("service", "使用者從 UI 停止服務（supervisor 不重啟）");
                store.save();
                drop(store);
                std::thread::spawn(|| {
                    std::thread::sleep(Duration::from_millis(400));
                    std::process::exit(0);
                });
                ok(json!({"ok": true, "message": "服務停止中（正常退出，supervisor 不會重啟）"}))
            }
            ("GET", ["api", "connectors"]) => {
                let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                ok(json!(store.db.connectors.iter().map(mask_value).collect::<Vec<_>>()))
            }
            ("PUT", ["api", "connectors"]) => {
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(list) = body["connectors"].as_array() {
                    store.db.connectors = list.clone();
                    store.save();
                    ok(json!({"ok":true}))
                } else {
                    err("格式錯誤")
                }
            }
            ("GET", ["api", "config"]) => {
                let cfg = self.store.lock().unwrap_or_else(|e| e.into_inner()).db.config.clone();
                ok(json!({
                    "deepPattern": cfg.deep_pattern, "fastPattern": cfg.fast_pattern,
                    "thinking": cfg.thinking, "timezoneOffsetMinutes": cfg.timezone_offset_minutes,
                    "timezoneName": cfg.timezone_name,
                    "knownZones": crate::v11::known_zones(),
                    "timezoneNow": crate::v11::zone_time_json(util::now_ms(), &[cfg.timezone_name.as_str()]),
                    "piPath": cfg.pi_path, "onboarded": cfg.onboarded, "port": cfg.port,
                    "bindAddr": cfg.bind_addr,
                    "assistantName": cfg.assistant_name, "assistantEmoji": cfg.assistant_emoji, "avatar": cfg.avatar,
                    "personality": cfg.personality, "theme": cfg.theme,
                    "feedPrompt": cfg.feed_prompt, "accent": cfg.accent, "language": cfg.language,
                    "proactiveEnabled": cfg.proactive_enabled, "proactiveFrequency": cfg.proactive_frequency,
                    "proactiveTopics": cfg.proactive_topics, "quietHours": cfg.quiet_hours,
                    "notifications": cfg.notifications, "tabOrder": cfg.tab_order,
                    "permissionNotifications": cfg.permission_notifications, "localApproval": cfg.local_approval,
                    "notifyCategories": cfg.notify_categories, "advancedFeatures": cfg.advanced_features,
                    "browserPermissions": {"visit": cfg.browser_visit,
                        "download": cfg.browser_download, "upload": cfg.browser_upload,
                        "credentialFill": cfg.browser_credential_fill},
                }))
            }
            ("PUT", ["api", "config"]) | ("POST", ["api", "onboarding"]) => {
                // 主 server 綁定位址：只允許 0.0.0.0（區網可達，預設）或
                // 127.0.0.1（只限本機）；不合法整筆拒絕，不靜默忽略，
                // 免得使用者以為已收回本機、實際仍區網可達。重啟生效。
                if let Some(v) = body.get("bindAddr") {
                    match v.as_str().and_then(crate::http::normalize_bind_addr) {
                        Some(_) => {}
                        None => return err("綁定位址只允許 0.0.0.0（區網可達）或 127.0.0.1（只限本機）"),
                    }
                }
                if let Err(e) = self.save_browser_permissions(&body) {
                    return err(&e);
                }
                {
                    let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                    {
                        let cfg = &mut store.db.config;
                        if let Some(v) = body["deepPattern"].as_str() { cfg.deep_pattern = v.into(); }
                        if let Some(v) = body["fastPattern"].as_str() { cfg.fast_pattern = v.into(); }
                        if let Some(v) = body["thinking"].as_str() { cfg.thinking = v.into(); }
                        if let Some(v) = body["timezoneOffsetMinutes"].as_i64() { cfg.timezone_offset_minutes = v; }
                        if let Some(v) = body["timezoneName"].as_str() {
                            if crate::v11::valid_zone(v) {
                                cfg.timezone_name = v.into();
                                cfg.timezone_offset_minutes =
                                    crate::v11::offset_at(v, util::now_ms()).0;
                            }
                        }
                        if let Some(v) = body["piPath"].as_str() { cfg.pi_path = v.into(); }
                        if let Some(v) = body["bindAddr"].as_str()
                            .and_then(crate::http::normalize_bind_addr) { cfg.bind_addr = v; }
                        if let Some(v) = body["feedPrompt"].as_str() { cfg.feed_prompt = v.into(); }
                        if let Some(v) = body["accent"].as_str() { cfg.accent = v.into(); }
                        if let Some(v) = body["language"].as_str() {
                            if ["zh-TW", "en"].contains(&v) { cfg.language = v.into(); }
                        }
                        if let Some(v) = body["proactiveEnabled"].as_bool() { cfg.proactive_enabled = v; }
                        if let Some(v) = body["proactiveFrequency"].as_str() { cfg.proactive_frequency = v.into(); }
                        if let Some(v) = body["proactiveTopics"].as_str() { cfg.proactive_topics = v.into(); }
                        if let Some(v) = body["quietHours"].as_str() { cfg.quiet_hours = v.into(); }
                        if let Some(v) = body["notifications"].as_bool() { cfg.notifications = v; }
                        if let Some(v) = body["permissionNotifications"].as_bool() { cfg.permission_notifications = v; }
                        if let Some(v) = body["localApproval"].as_bool() { cfg.local_approval = v; }
                        if let Some(obj) = body["notifyCategories"].as_object() {
                            for (k, v) in obj {
                                if ["approval","schedule","patrol","feed","ideas","update","system"]
                                    .contains(&k.as_str()) {
                                    if let Some(b) = v.as_bool() {
                                        cfg.notify_categories.insert(k.clone(), b);
                                    }
                                }
                            }
                        }
                        if let Some(v) = body["tabOrder"].as_array() { cfg.tab_order = v.iter().filter_map(|x|x.as_str().map(|t|t.to_string())).collect(); }
                        if let Some(obj) = body["advancedFeatures"].as_object() {
                            for (k, v) in obj {
                                if ["feedIdeas","workflowEditor","notifyChannels","manualModelMode","databases"]
                                    .contains(&k.as_str()) {
                                    if let Some(b) = v.as_bool() {
                                        cfg.advanced_features.insert(k.clone(), b);
                                    }
                                }
                            }
                        }
                        if seg == ["api", "onboarding"] {
                            cfg.onboarded = true;
                        }
                    }
                    // 身分欄位走同一套驗證（錯誤時忽略該欄位，細節由 /api/identity 回報）
                    let _ = store.apply_identity(
                        body["assistantName"].as_str(), body["assistantEmoji"].as_str(),
                        body["personality"].as_str(), body["theme"].as_str(),
                    );
                    store.save();
                }
                // piPath 可能變了，重新偵測
                let pi_path = self.store.lock().unwrap_or_else(|e| e.into_inner()).db.config.pi_path.clone();
                *self.pi_info.lock().unwrap_or_else(|e| e.into_inner()) = pi::find_pi(&pi_path);
                ok(self.status_json())
            }
            ("GET", ["api", "usage"]) => {
                let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                let total_tokens: i64 = store.db.usage_days.iter().map(|d| d["tokens"].as_i64().unwrap_or(0)).sum();
                let total_cost: f64 = store.db.usage_days.iter().map(|d| d["cost"].as_f64().unwrap_or(0.0)).sum();
                let cost_known = store.db.usage_days.iter().any(|d| d["costKnown"].as_bool() == Some(true));
                ok(json!({
                    "days": store.db.usage_days, "routes": store.db.routes,
                    "totalTokens": total_tokens, "totalCost": total_cost, "costKnown": cost_known,
                }))
            }
            // ---------- 匯出 / 匯入 ----------
            ("POST", ["api", "export"]) => {
                // v0.11：body.passphrase 非空 = 加密匯出（密碼不落盤/不入日誌）
                let pass = body["passphrase"].as_str().unwrap_or("");
                let offset = self.store.lock().unwrap_or_else(|e| e.into_inner()).db.config.timezone_offset_minutes;
                if pass.is_empty() {
                    match self.export_json() {
                        Ok(content) => ok(json!({
                            "filename": format!("meowse-backup-{}.json", util::date_key(util::now_ms(), offset)),
                            "content": content,
                            "encrypted": false,
                        })),
                        Err(e) => err(&e),
                    }
                } else {
                    match self.export_json().and_then(|plain| {
                        crate::v11::encrypt_backup(&plain, pass)
                    }) {
                        Ok(content) => ok(json!({
                            "filename": format!("meowse-backup-encrypted-{}.json", util::date_key(util::now_ms(), offset)),
                            "content": content,
                            "encrypted": true,
                        })),
                        Err(e) => err(&e),
                    }
                }
            }
            ("POST", ["api", "import"]) => {
                let content = body["content"].as_str().unwrap_or("");
                let pass = body["passphrase"].as_str().unwrap_or("");
                match self.import_any(content, pass) {
                    Ok(v) => ok(v),
                    Err(e) => err(&e),
                }
            }
            // v0.21 備份還原引導：狀態總覽 / 預覽 / 演練（後兩者不修改資料）
            ("GET", ["api", "backup", "status"]) => ok(self.backup_status()),
            ("POST", ["api", "backup", "preview"]) => {
                match self.backup_preview(body["content"].as_str().unwrap_or(""),
                                          body["passphrase"].as_str().unwrap_or("")) {
                    Ok(v) => ok(v),
                    Err(e) => err(&e),
                }
            }
            ("POST", ["api", "backup", "dry-run"]) => {
                match self.backup_dry_run(body["content"].as_str().unwrap_or(""),
                                          body["passphrase"].as_str().unwrap_or("")) {
                    Ok(v) => ok(v),
                    Err(e) => err(&e),
                }
            }
            // ---------- v0.5 Muse 1:1 補齊 ----------
            ("DELETE", ["api", "chats", id, "messages", msg_id]) => {
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                match store.delete_own_message(id, msg_id) {
                    Ok(()) => { store.save(); ok(json!({"ok":true})) }
                    Err(e) => err(&e),
                }
            }
            ("PATCH", ["api", "feed", id]) => {
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                let title = store.db.feed.iter().find(|f| &f.id == id).map(|f| f.title.clone());
                match title {
                    Some(t) => {
                        if let Some(v) = body["loved"].as_bool() {
                            if let Some(f) = store.db.feed.iter_mut().find(|f| &f.id == id) {
                                f.loved = v;
                            }
                            store.record_taste(if v{"love"}else{"unlove"}, &t);
                        }
                        if body["discuss"].as_bool() == Some(true) {
                            store.record_taste("discuss", &t);
                        }
                        store.save(); ok(json!({"ok":true}))
                    }
                    None => err("找不到 Feed 帖"),
                }
            }
            ("POST", ["api", "ideas", "generate"]) => {
                let app = self.clone();
                std::thread::spawn(move || {
                    let prompt = {
                        let store = app.store.lock().unwrap_or_else(|e| e.into_inner());
                        let fake = Schedule { category: "ideas".into(), ..Default::default() };
                        store.augment_proactive_prompt(&fake,
                            "[MEOWSE_IDEAS] 依 MEMORY.md、目標與近期對話，提出 3 個值得做的想法，每行一個，格式：標題｜一句說明。不要重複已略過主題，沒有依據就誠實說沒有。")
                    };
                    let result = app.run_oneshot(&prompt, "fast");
                    let mut added = 0usize;
                    let mut fail_msg = String::new();
                    match result {
                        Ok((text, _)) => {
                            let mut store = app.store.lock().unwrap_or_else(|e| e.into_inner());
                            let existing: Vec<String> = store.db.ideas.iter()
                                .map(|i| i.title.trim().to_lowercase()).collect();
                            for (title, body_text) in parse_idea_lines(&text) {
                                if existing.contains(&title.trim().to_lowercase()) { continue; }
                                store.db.ideas.insert(0, Idea{ id:util::new_id("idea"), title, body:body_text,
                                    status:"open".into(), ts:util::now_ms(), expires_at:util::now_ms()+14*86_400_000, ..Default::default() });
                                added += 1;
                            }
                            if added == 0 { fail_msg = "未產出可解析的新卡片（或全部重複）".into(); }
                            store.log_activity("ideas", &format!("背景產生 Ideas：新增 {} 張{}", added,
                                if fail_msg.is_empty() { String::new() } else { format!("（{}）", fail_msg) }));
                            store.save();
                        }
                        Err(e) => fail_msg = e,
                    }
                    app.broadcast("*", json!({"type":"inbox"}));
                    if added > 0 {
                        app.broadcast("*", json!({"type":"notify","message":"Ideas 已更新","level":"info"}));
                    } else {
                        app.broadcast("*", json!({"type":"notify",
                            "message":format!("Ideas 產生失敗：{}", fail_msg),"level":"error"}));
                    }
                });
                ok(json!({"ok":true,"message":"已在背景產生 Ideas"}))
            }
            ("POST", ["api", "goals", id, "briefing"]) => {
                let goal = { let store=self.store.lock().unwrap_or_else(|e| e.into_inner());
                    store.db.goals.iter().find(|g|&g.id==id).map(|g|(g.title.clone(),g.detail.clone(),
                        g.logs.iter().map(|l|l["text"].as_str().unwrap_or("").to_string()).collect::<Vec<_>>().join("；"))) };
                match goal { Some((title,detail,logs)) => {
                    let app=self.clone(); let gid=id.to_string();
                    std::thread::spawn(move || {
                        let prompt=format!("為目標「{}」寫一份簡報（letter 形式）：目前進度、風險、下一步。詳情：{}。日誌：{}。沒有資料就誠實說。",title,detail,logs);
                        let text=match app.run_oneshot(&prompt,"fast"){Ok((t,_))=>t,Err(e)=>format!("簡報產生失敗：{}",e)};
                        let mut store=app.store.lock().unwrap_or_else(|e| e.into_inner());
                        if let Some(g)=store.db.goals.iter_mut().find(|g|g.id==gid){
                            g.logs.push(json!({"ts":util::now_ms(),"text":format!("簡報：{}",text)}));
                        }
                        // v0.11 簡報以 Letter 卡進主對話（不只藏在目標日誌）
                        let offset=store.db.config.timezone_offset_minutes;
                        let card=json!({"type":"letter","id":util::new_id("card"),
                            "title":format!("目標簡報：{}",title),
                            "subtitle":"Goal briefing",
                            "date":util::date_key(util::now_ms(),offset),
                            "body":text,"sections":[]});
                        if let Some(chat)=store.db.chats.iter_mut().find(|c|c.is_main){
                            chat.messages.push(Msg{
                                id:util::new_id("msg"),role:"assistant".into(),
                                text:format!("✉️ 目標簡報：{}",title),
                                ts:util::now_ms(),card:Some(card),
                                ..Default::default()});
                            chat.updated_at=util::now_ms();
                        }
                        store.log_activity("goal","產生目標簡報"); store.save();
                        app.broadcast("*", json!({"type":"notify","message":"目標簡報已產生","level":"info"}));
                    });
                    ok(json!({"ok":true,"message":"已在背景產生簡報"}))
                } None => err("找不到目標") }
            }
            // ---------- v0.7 桌面常駐設定 / 語音訊息 ----------
            ("GET", ["api", "desktop"]) => ok(self.desktop_json()),
            ("PUT", ["api", "desktop"]) | ("POST", ["api", "desktop"]) => {
                match self.save_desktop(&body) {
                    Ok(v) => ok(v),
                    Err(e) => err(&e),
                }
            }
            ("POST", ["api", "voice"]) => match self.save_voice_message(&body) {
                Ok(v) => ok(v),
                Err(e) => err(&e),
            },
            ("GET", ["api", "approvals"]) => {
                let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                ok(json!({
                    "pending": self.pending_helps.lock().unwrap_or_else(|e| e.into_inner()).values().cloned().collect::<Vec<_>>(),
                    "history": store.db.approval_history.iter().take(100).cloned().collect::<Vec<_>>(),
                    "historyCount": store.db.approval_history.len(),
                    "alwaysAllow": store.db.always_allow,
                }))
            }
            ("POST", ["api", "approvals", "history", "clear"]) => {
                // 清除核准歷史需明確確認，清除後留一筆紀錄（不可默默清）
                if body["confirm"].as_str() != Some("CLEAR") {
                    return err("清除核准歷史需要輸入 CLEAR 確認（清除後會留一筆清除紀錄）");
                }
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                let n = store.clear_approval_history("settings");
                store.log_activity("approval", &format!("清除核准歷史 {} 筆（留清除紀錄）", n));
                store.save();
                ok(json!({"ok":true,"cleared":n,
                          "history":store.db.approval_history}))
            }
            ("POST", ["api", "approvals", "always-allow", "revoke"]) => {
                let key = body["id"].as_str().or_else(|| body["scope"].as_str())
                    .unwrap_or("").to_string();
                if key.is_empty() { return err("需要 id 或 scope"); }
                let (revoked, always_allow) = {
                    let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                    let revoked = store.revoke_always_allow(&key);
                    if revoked {
                        store.record_approval("撤銷 Always allow", &key,
                            "revoked", "settings", &key, "");
                        store.log_activity("approval", &format!("撤銷 Always allow：{}", key));
                    }
                    store.save();
                    (revoked, store.db.always_allow.clone())
                };
                if revoked {
                    self.permission_event_notify("撤銷 Always allow", &key);
                }
                ok(json!({"ok":true,"revoked":revoked,
                          "alwaysAllow":always_allow}))
            }
            ("GET", ["api", "memory", "claims"]) => {
                let q = req.query.get("q").cloned().unwrap_or_default();
                let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                ok(json!({"ok":true,"claims":store.claim_explain(&q)}))
            }
            ("POST", ["api", "memory", "claims", "correct"]) => {
                let claim_id = body["claimId"].as_str().unwrap_or("").to_string();
                let text = body["text"].as_str().unwrap_or("").to_string();
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                match store.claim_correct(&claim_id, &text, "使用者糾正", "") {
                    Ok(v) => { store.save(); ok(v) }
                    Err(e) => err(&e),
                }
            }
            ("POST", ["api", "cards", "options", "answer"]) => {
                // 選項卡一鍵回覆：標 answered 持久化 + 真送回 agent（wake）
                let chat_id = body["chatId"].as_str().unwrap_or("").to_string();
                let card_id = body["cardId"].as_str().unwrap_or("").to_string();
                let value = body["value"].as_str().unwrap_or("").trim().to_string();
                if chat_id.is_empty() || card_id.is_empty() || value.is_empty() {
                    return err("需要 chatId、cardId、value");
                }
                let mut found = false;
                let mut already = false;
                {
                    let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(chat) = store.db.chats.iter_mut().find(|c| c.id == chat_id) {
                        for m in chat.messages.iter_mut() {
                            if let Some(card) = m.card.as_mut() {
                                if card["id"].as_str() == Some(&card_id)
                                    && card["type"].as_str() == Some("options")
                                {
                                    found = true;
                                    if !card["answered"].is_null() { already = true; }
                                    card["answered"] = json!(value);
                                    card["answeredAt"] = json!(util::now_ms());
                                }
                            }
                        }
                        if found && !already {
                            chat.messages.push(Msg {
                                id: util::new_id("msg"), role: "user".into(),
                                text: value.clone(), ts: util::now_ms(),
                                ..Default::default()
                            });
                            chat.updated_at = util::now_ms();
                        }
                    }
                    store.save();
                }
                if !found { return err("找不到選項卡（可能已被刪除）"); }
                if already { return err("這張選項卡已回答過"); }
                self.broadcast(&chat_id, json!({"type":"reload","chatId":chat_id}));
                match self.wake_chat(&chat_id, &format!(
                    "[選項卡回覆] 使用者選擇：{}\n請依此選擇繼續，不要再問同一題。", value)) {
                    Ok(how) => ok(json!({"ok":true,"value":value,"routed":how})),
                    Err(e) => err(&format!("已記錄選擇但喚醒 agent 失敗：{}", e)),
                }
            }
            ("GET", ["api", "activity"]) => {
                let store=self.store.lock().unwrap_or_else(|e| e.into_inner());
                ok(json!({"activity":store.db.activity,"subagents":store.db.subagents,
                          "approvalHistory":store.db.approval_history.iter().take(50).cloned().collect::<Vec<_>>(),
                          "alwaysAllow":store.db.always_allow,
                          "schedules":store.db.schedules.iter().map(schedule_value_summary).collect::<Vec<_>>(),"inbox":store.db.inbox.iter().take(20).cloned().collect::<Vec<_>>(),
                          "notifications": self.recent_notifications.lock().unwrap_or_else(|e| e.into_inner()).clone(),
                          "tracking": store.db.tracking.iter().map(|t| t.to_json(util::now_ms())).collect::<Vec<_>>()}))
            }
            ("POST", ["api", "activity", "stop"]) => {
                let chat_id=body["chatId"].as_str().unwrap_or("");
                let sub_id=body["subagentId"].as_str().unwrap_or("");
                if !chat_id.is_empty() {
                    if let Some(s)=self.sessions.lock().unwrap_or_else(|e| e.into_inner()).get(chat_id){ let _=s.abort(); }
                }
                if !sub_id.is_empty() {
                    return ok(self.stop_subagent(sub_id));
                }
                ok(json!({"ok":true}))
            }
            ("GET", ["api", "permissions"]) => {
                // 先算需 store 鎖的 browser 權限，避免持鎖重入死結
                let browser_permissions = self.browser_permissions_json();
                let browser_sites = self.browser.status_json()["sites"].clone();
                let store=self.store.lock().unwrap_or_else(|e| e.into_inner());
                ok(json!({"permissions":store.db.permissions,
                          "browserSites": browser_sites,
                          "browserPermissions": browser_permissions,
                          "alwaysAllow": store.db.always_allow,
                          "approvalHistoryCount": store.db.approval_history.len()}))
            }
            ("PUT", ["api", "permissions"]) | ("POST", ["api", "permissions"]) => {
                let (permissions, note) = {
                    let mut store=self.store.lock().unwrap_or_else(|e| e.into_inner());
                    let note = if body["reset"].as_bool()==Some(true){
                        store.db.permissions=json!({"connectors":{},"websites":{},"spaces":{},"schedules":{}});
                        let n = store.db.always_allow.len();
                        store.db.always_allow.clear();
                        store.record_approval("Reset approvals to defaults",
                            &format!("逐項權限回預設並撤銷 {} 筆 Always allow", n),
                            "reset", "settings", "", "");
                        format!("權限已重設為預設並撤銷 {} 筆 Always allow", n)
                    } else if let Some(p)=body.get("permissions") {
                        for group in ["connectors","websites","spaces","schedules"] {
                            if let Some(obj) = p[group].as_object() {
                                for (k, v) in obj {
                                    if !["allow","ask","deny"].contains(&v.as_str().unwrap_or("")) {
                                        return err(&format!("權限 {}/{} 只能是 allow/ask/deny", group, k));
                                    }
                                }
                            }
                        }
                        store.db.permissions=p.clone();
                        "逐項權限設定已更新".to_string()
                    } else {
                        "權限設定已更新".to_string()
                    };
                    store.log_activity("permissions",&note); store.save();
                    (store.db.permissions.clone(), note)
                };
                self.permission_event_notify("權限變更", &note);
                ok(json!({"ok":true,"permissions":permissions}))
            }
            ("POST", ["api", "memory", "import"]) => {
                // v0.8 匯入萃取：原文封存 + 真萃取進 MEMORY.md/people/PROFILE/Goals，
                // 下一則訊息 session 刷新即注入（MEMORY/people INDEX/PROFILE）
                let content=body["content"].as_str().unwrap_or("").trim().to_string();
                if content.is_empty(){ return err("匯入內容不可為空"); }
                let source=body["source"].as_str().unwrap_or("其他 AI").to_string();
                match self.import_memory_extract(&content, &source) {
                    Ok(v) => ok(v),
                    Err(e) => err(&e),
                }
            }
            ("GET", ["api", "self-improve"]) => ok(self.self_improve_json()),
            ("POST", ["api", "self-improve", "run"]) => {
                let report = self.run_self_improve(true);
                ok(report)
            }
            ("PUT", ["api", "self-improve", "settings"])
            | ("POST", ["api", "self-improve", "settings"]) => {
                match self.save_v08_settings(&body) {
                    Ok(v) => ok(v),
                    Err(e) => err(&e),
                }
            }
            ("GET", ["api", "self-improve", "notes"]) => {
                let content = fs::read_to_string(self.home.join("memory/NOTES.md"))
                    .unwrap_or_default();
                ok(json!({"ok":true,"path":"memory/NOTES.md","content":content}))
            }
            ("POST", ["api", "citations"]) => {
                // v0.8 citations 存取：把來源附到指定訊息（或對話最後一則助理訊息）
                match self.attach_citations_api(&body) {
                    Ok(v) => ok(v),
                    Err(e) => err(&e),
                }
            }
            ("GET", ["api", "chats", id, "citations"]) => {
                let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                match store.db.chats.iter().find(|c| &c.id == id) {
                    Some(chat) => {
                        let mut out: Vec<Value> = Vec::new();
                        for m in &chat.messages {
                            if let Some(srcs) = m.card.as_ref()
                                .and_then(|c| c["sources"].as_array()) {
                                for s in srcs {
                                    let mut s = s.clone();
                                    s["messageId"] = json!(m.id);
                                    out.push(s);
                                }
                            }
                        }
                        ok(json!({"ok":true,"chatId":id,"citations":out}))
                    }
                    None => err("找不到對話"),
                }
            }
            ("POST", ["api", "memory", "forget"]) => {
                let q=body["query"].as_str().unwrap_or("").trim().to_string();
                if q.is_empty(){ return err("忘記關鍵字不可為空"); }
                if body["confirm"].as_bool()==Some(true){
                    let mut store=self.store.lock().unwrap_or_else(|e| e.into_inner());
                    let report=store.forget_delete_report(&q);
                    store.log_activity("memory","執行 forget"); store.save();
                    let mut v=json!({"ok":true});
                    v["removed"]=report["removed"].clone();
                    v["remaining"]=report["remaining"].clone();
                    v["residual"]=report["residual"].clone();
                    v["note"]=report["note"].clone();
                    ok(v)
                } else {
                    let store=self.store.lock().unwrap_or_else(|e| e.into_inner());
                    ok(json!({"ok":true,"matches":store.forget_scan(&q)}))
                }
            }
            ("POST", ["api", "proactive", "disable-all"]) => {
                // 一鍵全關：主動開關關閉 + 主動類排程全部停用
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                store.db.config.proactive_enabled = false;
                let mut n = 0usize;
                for s in store.db.schedules.iter_mut() {
                    if is_proactive_category(&schedule_category(s)) && s.enabled {
                        s.enabled = false; n += 1;
                    }
                }
                store.log_activity("proactive", &format!("一鍵全關主動功能（停用 {} 個排程）", n));
                store.save();
                ok(json!({"ok":true,"disabled":n}))
            }
            ("POST", ["api", "agent", "tools"]) => {
                // v0.6 Agent 工具閉環（extension 經此 API；token 已在 handle() 驗證）
                match self.agent_tool(&body) {
                    Ok(v) => ok(v),
                    Err(e) => err(&e),
                }
            }
            ("POST", ["api", "reset"]) => {
                if body["confirm"].as_str()!=Some("RESET"){ return err("需要輸入 RESET 確認"); }
                let mut store=self.store.lock().unwrap_or_else(|e| e.into_inner());
                store.reset_data(); store.seed_intro(); store.save();
                ok(json!({"ok":true}))
            }
            ("POST", ["api", "spaces", "pin"]) => {
                let path=body["path"].as_str().unwrap_or("").to_string();
                let pinned=body["pinned"].as_bool().unwrap_or(true);
                let mut store=self.store.lock().unwrap_or_else(|e| e.into_inner());
                store.db.pinned_files.retain(|x|x!=&path);
                if pinned{ store.db.pinned_files.push(path); }
                store.save(); ok(json!({"ok":true}))
            }
            ("DELETE", ["api", "spaces", "file"]) => {
                // 移入回收桶（30 天概念；還原/永久刪除見 trash 路由）
                let rel=req.query.get("path").cloned().unwrap_or_default();
                if let Err(e) = self.space_gate(&rel, true) { return err(&e); }
                let store=self.store.lock().unwrap_or_else(|e| e.into_inner());
                // 正規化後驗前綴（.. 穿越離開 Library 一律拒）
                match store.safe_path_in(&rel,&["workspace/spaces/","workspace/library/","workspace/uploads/"]){ Some(p) if p.is_file()=>{
                    let trash_rel=format!("workspace/.trash/{}-{}",util::now_ms(),p.file_name().unwrap_or_default().to_string_lossy());
                    let dest=self.home.join(&trash_rel);
                    if let Some(parent)=dest.parent(){ let _=fs::create_dir_all(parent); }
                    match fs::rename(&p,&dest){ Ok(())=>{
                        drop(store);
                        let mut store=self.store.lock().unwrap_or_else(|e| e.into_inner());
                        store.db.trash.insert(0,json!({"path":rel,"trashPath":trash_rel,"deletedAt":util::now_ms(),
                            "name":p.file_name().unwrap_or_default().to_string_lossy()}));
                        store.db.pinned_files.retain(|x|x!=&rel);
                        store.save(); ok(json!({"ok":true,"trashed":true}))
                    } Err(e)=>err(&e.to_string()) }
                } _=>err("檔案不存在或路徑不合法") }
            }
            ("GET", ["api", "trash"]) => ok(json!(self.store.lock().unwrap_or_else(|e| e.into_inner()).db.trash)),
            ("POST", ["api", "trash", "restore"]) => {
                let trash_path=body["trashPath"].as_str().unwrap_or("").to_string();
                let overwrite=body["overwrite"].as_bool().unwrap_or(false);
                let mut store=self.store.lock().unwrap_or_else(|e| e.into_inner());
                let item=store.db.trash.iter().find(|t|t["trashPath"].as_str()==Some(&trash_path)).cloned();
                match item{ Some(it)=>{
                    let dest_rel=it["path"].as_str().unwrap_or("").to_string();
                    let src=store.safe_path_in(&trash_path,&["workspace/.trash/"]);
                    let dest=store.safe_path_in(&dest_rel,&["workspace/"]);
                    match (src,dest){ (Some(src),Some(dest))=>{
                        if dest.exists() && !overwrite {
                            // v0.20.1 不靜默覆寫：回 needConfirm，UI 確認後帶 overwrite 重送
                            Response::json(409,&json!({"ok":false,"needConfirm":true,
                                "error":format!("原位置已有同名檔案「{}」，還原會覆寫它。確認要覆寫嗎？",dest_rel)}))
                        } else {
                            if let Some(parent)=dest.parent(){ let _=fs::create_dir_all(parent); }
                            if dest.exists(){ let _=fs::remove_file(&dest); }
                            match fs::rename(&src,&dest){ Ok(())=>{
                                store.db.trash.retain(|t|t["trashPath"].as_str()!=Some(&trash_path));
                                store.save(); ok(json!({"ok":true}))
                            } Err(e)=>err(&e.to_string()) }
                        }
                    } _=>err("路徑不合法") }
                } None=>err("回收桶找不到此項目") }
            }
            ("POST", ["api", "trash", "purge"]) => {
                let trash_path=body["trashPath"].as_str().unwrap_or("").to_string();
                let mut store=self.store.lock().unwrap_or_else(|e| e.into_inner());
                // v0.20.1 只刪回收桶清單內、且 canonicalize 後仍在 .trash 的檔案
                let listed=store.db.trash.iter().any(|t|t["trashPath"].as_str()==Some(&trash_path));
                if !listed { return err("回收桶找不到此項目"); }
                match store.safe_path_in(&trash_path,&["workspace/.trash/"]) {
                    Some(p) if p.is_file() => {
                        match fs::remove_file(&p) {
                            Ok(()) => {
                                store.db.trash.retain(|t|t["trashPath"].as_str()!=Some(&trash_path));
                                store.save(); ok(json!({"ok":true}))
                            }
                            Err(e)=>err(&e.to_string()),
                        }
                    }
                    _=>err("路徑不合法"),
                }
            }
            ("GET", ["api", "spaces", "state"]) => {
                let rel=req.query.get("path").cloned().unwrap_or_default();
                if let Err(e) = validate_space_state_path(&rel) { return err(&e); }
                if let Err(e) = self.space_gate(&rel, false) { return err(&e); }
                let key=rel.replace(['/', '\\'], "_");
                let p=self.home.join(format!("workspace/spaces/.state/{}.json",key));
                let content=fs::read_to_string(&p).unwrap_or_else(|_|"{}".into());
                ok(json!({"path":rel,"state":serde_json::from_str::<Value>(&content).unwrap_or(json!({}))}))
            }
            ("PUT", ["api", "spaces", "state"]) | ("POST", ["api", "spaces", "state"]) => {
                let rel=body["path"].as_str().unwrap_or("").to_string();
                if rel.is_empty(){ return err("需要 space path"); }
                if let Err(e) = validate_space_state_path(&rel) { return err(&e); }
                if let Err(e) = self.space_gate(&rel, true) { return err(&e); }
                let key=rel.replace(['/', '\\'], "_");
                let p=self.home.join(format!("workspace/spaces/.state/{}.json",key));
                let state=body.get("state").cloned().unwrap_or(json!({}));
                match util::atomic_write(&p,state.to_string().as_bytes()){
                    Ok(())=>ok(json!({"ok":true})), Err(e)=>err(&e.to_string()) }
            }
            ("POST", ["api", "spaces", "file"]) => {
                // 寫入 Library 檔案並留版本快照
                let rel=body["path"].as_str().unwrap_or("").to_string();
                if let Err(e) = self.space_gate(&rel, true) { return err(&e); }
                let store=self.store.lock().unwrap_or_else(|e| e.into_inner());
                // 正規化後驗前綴：workspace/library/../../evil.md 拒絕
                match store.safe_path_in(&rel,&["workspace/spaces/","workspace/library/"]){ Some(p)=>{
                    if p.is_file(){
                        // v0.13 版本快照含 space 資料層（manifest + data.db checkpoint 後複製）
                        drop(store);
                        if self.snapshot_space(&rel).is_err() {
                            // 非 space 檔案（Library 文件）：原版單檔快照
                            let vdir=self.home.join("workspace/.versions").join(rel.replace(['/', '\\'],"_"));
                            let _=fs::create_dir_all(&vdir);
                            let _=fs::copy(&p,vdir.join(format!("{}",util::now_ms())));
                            Self::prune_versions(&vdir);
                        }
                        let store=self.store.lock().unwrap_or_else(|e| e.into_inner());
                        let p=match store.safe_path_in(&rel,&["workspace/spaces/","workspace/library/"]){ Some(p)=>p, None=>return err("路徑不合法") };
                        match util::atomic_write(&p,body["content"].as_str().unwrap_or("").as_bytes()){
                            Ok(())=>ok(json!({"ok":true})), Err(e)=>err(&e.to_string()) }
                    } else {
                    match util::atomic_write(&p,body["content"].as_str().unwrap_or("").as_bytes()){
                        Ok(())=>ok(json!({"ok":true})), Err(e)=>err(&e.to_string()) }
                    }
                } None=>err("路徑不合法") }
            }
            ("GET", ["api", "spaces", "versions"]) => {
                let rel=req.query.get("path").cloned().unwrap_or_default();
                let vdir=self.home.join("workspace/.versions").join(rel.replace(['/', '\\'],"_"));
                let mut out=Vec::new();
                if let Ok(rd)=fs::read_dir(&vdir){ for e in rd.flatten(){
                    let vname=e.file_name().to_string_lossy().to_string();
                    if !vname.chars().all(|c|c.is_ascii_digit()){ continue; }
                    out.push(json!({"version":vname,"size":e.metadata().map(|m|m.len()).unwrap_or(0),
                        "hasDb":vdir.join(format!("{}.data.db",vname)).exists(),
                        "hasManifest":vdir.join(format!("{}.space.json",vname)).exists()}));
                }}
                out.sort_by(|a,b|b["version"].as_str().cmp(&a["version"].as_str()));
                ok(json!(out))
            }
            ("POST", ["api", "spaces", "restore"]) => {
                let rel=body["path"].as_str().unwrap_or("").to_string();
                let version=body["version"].as_str().unwrap_or("").to_string();
                if version.contains(['/', '\\'])||version.contains(".."){ return err("版本不合法"); }
                let vdir=self.home.join("workspace/.versions").join(rel.replace(['/', '\\'],"_"));
                let store=self.store.lock().unwrap_or_else(|e| e.into_inner());
                match store.safe_path_in(&rel,&["workspace/spaces/","workspace/library/"]){ Some(p)=>{
                    drop(store);
                    match self.restore_space_version(&rel,&vdir,&version,&p){
                        Ok(v)=>ok(v), Err(e)=>err(&e) }
                } None=>err("路徑不合法") }
            }
            // ---------- v0.11：ntfy / 區網 / 備份 / 語音 / 時區 ----------
            ("GET", ["api", "v11", "settings"]) => {
                let settings = crate::v11::load_v11_settings(&self.home);
                ok(json!({
                    "ok": true,
                    "settings": serde_json::to_value(&settings).unwrap_or(json!({})),
                    "lan": self.lan_status_json(),
                    "voice": crate::v11::voice_status_json(&self.home, &settings.voice),
                    "backupPassphraseSet": self.backup_passphrase.lock().unwrap_or_else(|e| e.into_inner()).is_some(),
                }))
            }
            ("PUT", ["api", "v11", "settings"]) | ("POST", ["api", "v11", "settings"]) => {
                let mut settings = crate::v11::load_v11_settings(&self.home);
                if let Some(n) = body.get("ntfy") {
                    if let Some(v) = n["enabled"].as_bool() { settings.ntfy.enabled = v; }
                    if let Some(v) = n["server"].as_str() { settings.ntfy.server = v.trim().into(); }
                    if let Some(v) = n["topic"].as_str() {
                        let topic = v.trim().to_string();
                        if !topic.is_empty() && !crate::v11::valid_ntfy_topic(&topic) {
                            return err("ntfy topic 格式不合法（英數/-/_，1-64 字；topic 等同密碼，建議用產生按鈕）");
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
                        if v == 0 || v > 65535 { return err("區網埠需為 1-65535"); }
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
                    return err(&e);
                }
                let mut lan_note = String::new();
                if lan_changed {
                    self.stop_lan_server();
                    if settings.lan.enabled {
                        match self.start_lan_server() {
                            Ok(_) => lan_note = "區網存取已開啟".into(),
                            Err(e) => return err(&format!("設定已存，但區網啟動失敗：{}", e)),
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
            }
            ("POST", ["api", "v11", "ntfy", "topic"]) => {
                match crate::v11::generate_ntfy_topic() {
                    Ok(topic) => ok(json!({"ok": true, "topic": topic})),
                    Err(e) => err(&e),
                }
            }
            ("POST", ["api", "v11", "ntfy", "test"]) => {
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
            }
            ("POST", ["api", "v11", "lan", "tokens"]) => {
                let name = body["name"].as_str().unwrap_or("");
                match crate::v11::create_lan_token(&self.home, name) {
                    Ok((id, plain)) => {
                        let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                        store.log_activity("lan", &format!("建立區網裝置 token「{}」", name));
                        store.save();
                        ok(json!({"ok": true, "id": id, "token": plain,
                            "note": "明文只顯示這一次，請貼到手機瀏覽器網址 ?token=<redacted> 之後加到主畫面；遺失就撤銷重建。"}))
                    }
                    Err(e) => err(&e),
                }
            }
            ("POST", ["api", "v11", "lan", "tokens", "revoke"]) => {
                let id = body["id"].as_str().unwrap_or("");
                match crate::v11::revoke_lan_token(&self.home, id) {
                    Ok(true) => ok(json!({"ok": true, "revoked": true,
                        "tokens": crate::v11::lan_tokens_public(&self.home)})),
                    Ok(false) => err("找不到此 token 或已撤銷"),
                    Err(e) => err(&e),
                }
            }
            ("POST", ["api", "v11", "cert", "generate"]) => {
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
                        let was_running = self.lan_stop.lock().unwrap_or_else(|e| e.into_inner()).is_some();
                        if was_running {
                            self.stop_lan_server();
                            let _ = self.start_lan_server();
                        }
                        ok(json!({"ok": true, "cert": crate::v11::cert_info_json(&info),
                            "message": "自簽憑證已產生（home/tls/）。瀏覽器會警告，核對 SHA-256 指紋後再信任。"}))
                    }
                    Err(e) => err(&e),
                }
            }
            ("POST", ["api", "v11", "cert", "import"]) => {
                let cert_pem = body["certPem"].as_str().unwrap_or("");
                let key_pem = body["keyPem"].as_str().unwrap_or("");
                if cert_pem.is_empty() || key_pem.is_empty() {
                    return err("需要 certPem 與 keyPem（EC P-256）");
                }
                match crate::v11::import_cert(&self.home, cert_pem, key_pem) {
                    Ok(info) => {
                        let was_running = self.lan_stop.lock().unwrap_or_else(|e| e.into_inner()).is_some();
                        if was_running {
                            self.stop_lan_server();
                            let _ = self.start_lan_server();
                        }
                        ok(json!({"ok": true, "cert": crate::v11::cert_info_json(&info),
                            "message": "憑證已匯入並驗證配對"}))
                    }
                    Err(e) => err(&e),
                }
            }
            ("POST", ["api", "v11", "backup", "passphrase"]) => {
                let pass = body["passphrase"].as_str().unwrap_or("");
                if pass.is_empty() {
                    *self.backup_passphrase.lock().unwrap_or_else(|e| e.into_inner()) = None;
                    ok(json!({"ok": true, "passphraseSet": false,
                        "message": "自動備份密碼已清除（記憶體）"}))
                } else if pass.chars().count() < 8 {
                    err("備份密碼至少 8 個字元")
                } else {
                    *self.backup_passphrase.lock().unwrap_or_else(|e| e.into_inner()) = Some(pass.to_string());
                    ok(json!({"ok": true, "passphraseSet": true,
                        "message": "自動備份密碼已設定（只存記憶體，重啟後需重新輸入）"}))
                }
            }
            ("POST", ["api", "v11", "backup", "run"]) => {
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
            }
            ("GET", ["api", "voice", "status"]) => {
                let settings = crate::v11::load_v11_settings(&self.home);
                ok(crate::v11::voice_status_json(&self.home, &settings.voice))
            }
            ("POST", ["api", "voice", "transcribe"]) => {
                let rel = body["path"].as_str().unwrap_or("").to_string();
                if !rel.starts_with("workspace/library/") || rel.contains("..") {
                    return err("只能轉錄 Library 內的音檔");
                }
                let settings = crate::v11::load_v11_settings(&self.home);
                match crate::v11::transcribe_file(&self.home, &settings.voice, &self.home.join(&rel)) {
                    Ok(text) => ok(json!({"ok": true, "transcript": text,
                        "transcriptStatus": "whisper 離線轉錄完成"})),
                    Err(e) => err(&e),
                }
            }
            ("POST", ["api", "cards", "widget", "state"]) => {
                let chat_id = body["chatId"].as_str().unwrap_or("").to_string();
                let card_id = body["cardId"].as_str().unwrap_or("").to_string();
                let state = body.get("state").cloned().unwrap_or(json!({}));
                if chat_id.is_empty() || card_id.is_empty() || !state.is_object() {
                    return err("需要 chatId、cardId、state（物件）");
                }
                if state.to_string().len() > 65_536 {
                    return err("widget state 上限 64KB");
                }
                let mut found = false;
                {
                    let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(chat) = store.db.chats.iter_mut().find(|c| c.id == chat_id) {
                        for m in chat.messages.iter_mut() {
                            if let Some(card) = m.card.as_mut() {
                                if card["id"].as_str() == Some(&card_id)
                                    && card["type"].as_str() == Some("widget")
                                {
                                    card["state"] = state.clone();
                                    found = true;
                                }
                            }
                        }
                    }
                    if found {
                        store.save();
                    }
                }
                if found {
                    ok(json!({"ok": true}))
                } else {
                    err("找不到 widget 卡片")
                }
            }
            ("POST", ["api", "memory", "claims", "backfill"]) => {
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                let n = store.backfill_claims();
                let total = store.db.claims.len();
                store.save();
                ok(json!({"ok": true, "added": n, "totalClaims": total,
                    "message": format!("claim 出處回填完成：新增 {} 筆，總計 {} 筆（舊事實原始出處未知已誠實標記）", n, total)}))
            }
            ("GET", ["api", "timezone"]) => {
                let zone = req.query.get("zone").cloned()
                    .unwrap_or_else(|| self.store.lock().unwrap_or_else(|e| e.into_inner()).db.config.timezone_name.clone());
                if !crate::v11::valid_zone(&zone) {
                    return err(&format!("時區「{}」不支援。支援：{}", zone,
                        crate::v11::known_zones().join("、")));
                }
                let ms = req.query.get("ms").and_then(|v| v.parse::<i64>().ok())
                    .unwrap_or_else(util::now_ms);
                ok(json!({
                    "ok": true, "zone": zone, "ms": ms,
                    "display": crate::v11::fmt_in_zone(&zone, ms),
                    "zones": crate::v11::zone_time_json(ms, &[zone.as_str(), "Asia/Taipei", "UTC"]),
                    "knownZones": crate::v11::known_zones(),
                }))
            }
            _ => self.handle_v20_api(req, seg)
                .or_else(|| self.handle_v13_api(req, seg))
                .or_else(|| self.handle_v12_api(req, seg))
                .unwrap_or_else(|| Response::json(404, &json!({"ok":false,"error":"找不到此 API"}))),
        }
    }

}
