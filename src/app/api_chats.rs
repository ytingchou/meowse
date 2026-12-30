//! app::api_chats — 對話 / help / identity / network 路由（Phase2 自 handle_api 按領域抽出）。
//! arm pattern 與本體逐字搬移，僅以 Some(...) 包裝回傳、
//! `return X` 改 `return Some(X)`；未命中回 None 由 handle_api 續派。

#[allow(unused_imports)]
use super::*;
use super::api::{api_err, api_ok, ApiCtx};

impl App {
    /// 對話路由（第 1 組）（Phase2 自 handle_api 抽出，arm 本體逐字搬移）
    pub(super) fn api_chats_1(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        if let Some(r) = self.api_chats_1_a(ctx) { return Some(r); }
        if let Some(r) = self.api_chats_1_b(ctx) { return Some(r); }
        if let Some(r) = self.api_chats_1_c(ctx) { return Some(r); }
        None
    }

    /// Phase5：api_chats_1 分組 1/3（arm 逐字搬移，順序不變）
    fn api_chats_1_a(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        match (ctx.req.method.as_str(), ctx.seg) {
            ("GET", ["api", "chats"]) => self.api_chats_1_a_arm1(ctx),
            _ => None,
        }
    }

    /// Phase5：api_chats_1_a arm 抽出（本體逐字搬移）
    fn api_chats_1_a_arm1(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let req = ctx.req;
        let ok = api_ok;
        Some({
                let store = self.store.lock_recover();
                let streams = self.streams.lock_recover();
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
            })
    }

    /// Phase5：api_chats_1 分組 2/3（arm 逐字搬移，順序不變）
    fn api_chats_1_b(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let body = &ctx.body;
        let ok = api_ok;
        match (ctx.req.method.as_str(), ctx.seg) {
            ("POST", ["api", "chats"]) => Some({
                let mut store = self.store.lock_recover();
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
            }),
            _ => None,
        }
    }

    /// Phase5：api_chats_1 分組 3/3（arm 逐字搬移，順序不變）
    fn api_chats_1_c(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        match (ctx.req.method.as_str(), ctx.seg) {
            ("GET", ["api", "chats", id]) => self.api_chats_1_c_arm1(ctx, id),
            _ => None,
        }
    }

    /// Phase5：api_chats_1_c arm 抽出（本體逐字搬移）
    fn api_chats_1_c_arm1(self: &Arc<Self>, ctx: &ApiCtx, id: &&str) -> Option<Response> {
        let req = ctx.req;
        let err = api_err;
        let ok = api_ok;
        Some({
                // v0.14：開啟對話即標已讀（未讀徽章清零）；只在有未讀時寫入
                let mut store = self.store.lock_recover();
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
                            let streams = self.streams.lock_recover();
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
            })
    }

    /// 對話路由（第 2 組）（Phase2 自 handle_api 抽出，arm 本體逐字搬移）
    pub(super) fn api_chats_2(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        if let Some(r) = self.api_chats_2_a(ctx) { return Some(r); }
        if let Some(r) = self.api_chats_2_b(ctx) { return Some(r); }
        if let Some(r) = self.api_chats_2_c(ctx) { return Some(r); }
        None
    }

    /// Phase5：api_chats_2 分組 1/3（arm 逐字搬移，順序不變）
    fn api_chats_2_a(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let err = api_err;
        let ok = api_ok;
        match (ctx.req.method.as_str(), ctx.seg) {
            ("POST", ["api", "chats", id, "read"]) => Some({
                // v0.16.1 明確標已讀：正在看的對話回覆完成時前端呼叫，
                // 避免 last_read_at 停在開啟當下、切走後 badge 復活顯示 1
                let mut store = self.store.lock_recover();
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
            }),
            ("PATCH", ["api", "chats", id]) => self.api_chats_2_a_arm1(ctx, id),
            _ => None,
        }
    }

    /// Phase5：api_chats_2_a arm 抽出（本體逐字搬移）
    fn api_chats_2_a_arm1(self: &Arc<Self>, ctx: &ApiCtx, id: &&str) -> Option<Response> {
        let body = &ctx.body;
        let err = api_err;
        let ok = api_ok;
        Some({
                let mut store = self.store.lock_recover();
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
            })
    }

    /// Phase5：api_chats_2 分組 2/3（arm 逐字搬移，順序不變）
    fn api_chats_2_b(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let body = &ctx.body;
        let ok = api_ok;
        match (ctx.req.method.as_str(), ctx.seg) {
            ("DELETE", ["api", "chats", id]) => Some({
                if let Some(s) = self.sessions.lock_recover().remove(*id) {
                    s.kill();
                }
                self.session_sigs.lock_recover().remove(*id);
                // v0.21.2 soak：刪對話一併清 stream buffer/citations，增刪循環不累積
                self.streams.lock_recover().remove(*id);
                self.pending_citations.lock_recover().remove(*id);
                // B4：刪對話一併清該對話待核准卡——waiter 立即收到 deny
                // （不等 10 分鐘逾時）、badge 歸零、其他分頁廣播移除
                let help_ids: Vec<String> = {
                    let mut helps = self.pending_helps.lock_recover();
                    let ids: Vec<String> = helps.iter()
                        .filter(|(_, h)| h["chatId"].as_str() == Some(*id))
                        .map(|(k, _)| k.clone()).collect();
                    for hid in &ids { helps.remove(hid); }
                    ids
                };
                if !help_ids.is_empty() {
                    for hid in &help_ids {
                        if let Some(tx) = self.gated_waiters.lock_recover().remove(hid) {
                            let _ = tx.send("deny".to_string());
                        }
                        if let Some(tx) = self.help_waiters.lock_recover().remove(hid) {
                            let _ = tx.send(json!({"type":"extension_ui_response","id":hid,"cancelled":true}));
                        }
                        self.broadcast("*", json!({"type":"help-resolved","helpId":hid,"chatId":id}));
                    }
                    self.persist_pending_helps();
                    self.sync_desktop_pending();
                }
                let mut store = self.store.lock_recover();
                store.db.chats.retain(|c| &c.id != id);
                store.save();
                ok(json!({"ok":true}))
            }),
            ("POST", ["api", "chats", id, "messages"]) => Some(self.post_message(id, &body)),
            _ => None,
        }
    }

    /// Phase5：api_chats_2 分組 3/3（arm 逐字搬移，順序不變）
    fn api_chats_2_c(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let body = &ctx.body;
        let err = api_err;
        let ok = api_ok;
        match (ctx.req.method.as_str(), ctx.seg) {
            ("POST", ["api", "chats", id, "abort"]) => Some({
                if let Some(s) = self.sessions.lock_recover().get(id) {
                    let _ = s.abort();
                }
                // v0.16.4：手動停止必清狀態——Pi abort 若沒發
                // agent_end/agent_settled，寬限後兜底 finalize（保留
                // 已串流的部分文字），藍點/loading 不殘留
                let gen = self.streams.lock_recover()
                    .get(*id).map(|b| b.gen).unwrap_or(0);
                let app = self.clone();
                let cid = id.to_string();
                effects::spawn_thread(move || {
                    effects::pause(Duration::from_millis(1200));
                    let should = {
                        let streams = app.streams.lock_recover();
                        streams.get(&cid).map(|b| b.running && b.gen == gen).unwrap_or(false)
                    };
                    if should {
                        app.finalize(&cid);
                    }
                });
                ok(json!({"ok":true}))
            }),
            ("POST", ["api", "chats", id, "regenerate"]) => Some({
                let last_user = {
                    let store = self.store.lock_recover();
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
            }),
            _ => None,
        }
    }

    /// 對話路由（第 3 組）（Phase2 自 handle_api 抽出，arm 本體逐字搬移）
    pub(super) fn api_chats_3(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        if let Some(r) = self.api_chats_3_a(ctx) { return Some(r); }
        if let Some(r) = self.api_chats_3_b(ctx) { return Some(r); }
        None
    }

    /// Phase5：api_chats_3 分組 1/2（arm 逐字搬移，順序不變）
    fn api_chats_3_a(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let body = &ctx.body;
        let err = api_err;
        let ok = api_ok;
        match (ctx.req.method.as_str(), ctx.seg) {
            ("POST", ["api", "chats", id, "compact"]) => Some(self.api_chat_compact(id)),
            ("POST", ["api", "chats", id, "track"]) => self.api_chats_3_a_arm1(ctx, id),
            ("POST", ["api", "chats", id, "messages", msg_id, "reaction"]) => Some({
                let emoji = body["emoji"].as_str().unwrap_or("");
                let mut store = self.store.lock_recover();
                match store.toggle_reaction(id, msg_id, emoji) {
                    Ok(reactions) => {
                        store.save();
                        ok(json!({"ok": true, "reactions": reactions}))
                    }
                    Err(e) => err(&e),
                }
            }),
            ("PUT", ["api", "chats", id, "draft"]) | ("POST", ["api", "chats", id, "draft"]) => Some({
                let mut store = self.store.lock_recover();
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
            }),
            ("DELETE", ["api", "chats", id, "messages", msg_id]) => Some({
                let mut store = self.store.lock_recover();
                match store.delete_own_message(id, msg_id) {
                    Ok(()) => { store.save(); ok(json!({"ok":true})) }
                    Err(e) => err(&e),
                }
            }),
            _ => None,
        }
    }

    /// Phase5：api_chats_3_a arm 抽出（本體逐字搬移）
    fn api_chats_3_a_arm1(self: &Arc<Self>, ctx: &ApiCtx, id: &&str) -> Option<Response> {
        let body = &ctx.body;
        let err = api_err;
        let ok = api_ok;
        Some({
                let text = body["text"].as_str().unwrap_or("").trim().to_string();
                if text.is_empty() {
                    return Some( err("追蹤內容不可為空"));
                }
                let mut store = self.store.lock_recover();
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
            })
    }

    /// Phase5：api_chats_3 分組 2/2（arm 逐字搬移，順序不變）
    fn api_chats_3_b(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let err = api_err;
        let ok = api_ok;
        match (ctx.req.method.as_str(), ctx.seg) {
            ("GET", ["api", "chats", id, "citations"]) => Some({
                let store = self.store.lock_recover();
                match store.db.chats.iter().find(|c| &c.id == id) {
                    Some(chat) => {
                        let mut out: Vec<Value> = Vec::new();
                        for m in &chat.messages {
                            let srcs = m.card.as_ref()
                                .and_then(|c| c["sources"].as_array());
                            for s in srcs.into_iter().flatten() {
                                let mut s = s.clone();
                                s["messageId"] = json!(m.id);
                                out.push(s);
                            }
                        }
                        ok(json!({"ok":true,"chatId":id,"citations":out}))
                    }
                    None => err("找不到對話"),
                }
            }),
            _ => None,
        }
    }

    /// help / overview / search（Phase2 自 handle_api 抽出，arm 本體逐字搬移）
    pub(super) fn api_help(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        if let Some(r) = self.api_help_a(ctx) { return Some(r); }
        if let Some(r) = self.api_help_b(ctx) { return Some(r); }
        None
    }

    /// Phase5：api_help 分組 1/2（arm 逐字搬移，順序不變）
    fn api_help_a(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        match (ctx.req.method.as_str(), ctx.seg) {
            ("POST", ["api", "help"]) => self.api_help_a_arm1(ctx),
            _ => None,
        }
    }

    /// Phase5：api_help_a arm 抽出（本體逐字搬移）
    fn api_help_a_arm1(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let body = &ctx.body;
        let err = api_err;
        let ok = api_ok;
        Some({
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
                let pending_help = self.pending_helps.lock_recover().remove(help_id);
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
                        let mut store = self.store.lock_recover();
                        store.grant_always_allow(&scope, "approval-card");
                        store.log_activity("approval",
                            &format!("建立 Always allow：{}", crate::v09::scope_description(&scope)));
                        store.save();
                    }
                    self.permission_event_notify("建立 Always allow",
                        &crate::v09::scope_description(&scope));
                }
                let is_gated = self.gated_waiters.lock_recover().contains_key(help_id);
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
                if let Some(tx) = self.gated_waiters.lock_recover().remove(help_id) {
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
                    return Some( ok(json!({"ok":true})));
                }
                // DEMO waiter 優先
                if let Some(tx) = self.help_waiters.lock_recover().remove(help_id) {
                    let _ = tx.send(resp);
                    return Some( ok(json!({"ok":true})));
                }
                if let Some(s) = self.sessions.lock_recover().get(chat_id) {
                    match s.help_response(resp) {
                        Ok(()) => ok(json!({"ok":true})),
                        Err(e) => err(&e),
                    }
                } else {
                    err("找不到對應 session（核准卡可能已逾時）")
                }
            })
    }

    /// Phase5：api_help 分組 2/2（arm 逐字搬移，順序不變）
    fn api_help_b(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let req = ctx.req;
        let ok = api_ok;
        match (ctx.req.method.as_str(), ctx.seg) {
            ("GET", ["api", "overview"]) => Some({
                let pending = self.pending_helps.lock_recover().len();
                ok(self.store.lock_recover().overview_json(pending))
            }),
            ("GET", ["api", "search"]) => Some({
                let q = req.query.get("q").cloned().unwrap_or_default();
                let limit = req.query.get("limit").and_then(|v| v.parse::<usize>().ok())
                    .unwrap_or(30).min(100);
                ok(json!({"query": q, "indexing": self.search_warming.load(std::sync::atomic::Ordering::SeqCst), "results": self.store.lock_recover().search_chats(&q, limit)}))
            }),
            _ => None,
        }
    }

    /// doctor / identity / avatar（Phase2 自 handle_api 抽出，arm 本體逐字搬移）
    pub(super) fn api_doctor_identity(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        if let Some(r) = self.api_doctor_identity_a(ctx) { return Some(r); }
        if let Some(r) = self.api_doctor_identity_b(ctx) { return Some(r); }
        None
    }

    /// Phase5：api_doctor_identity 分組 1/2（arm 逐字搬移，順序不變）
    fn api_doctor_identity_a(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let body = &ctx.body;
        let err = api_err;
        let ok = api_ok;
        match (ctx.req.method.as_str(), ctx.seg) {
            ("GET", ["api", "identity"]) => Some(ok(self.store.lock_recover().identity_json())),
            ("PUT", ["api", "identity"]) | ("POST", ["api", "identity"]) => Some({
                let mut store = self.store.lock_recover();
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
                    Ok(()) => {
                        store.save();
                        let identity = store.identity_json();
                        drop(store);
                        self.broadcast_identity();
                        ok(identity)
                    }
                    Err(e) => err(&e),
                }
            }),
            ("POST", ["api", "avatar", "apply"]) => Some({
                let mut store = self.store.lock_recover();
                let spec = if body["reset"].as_bool() == Some(true) { json!({}) } else { body["avatar"].clone() };
                match store.apply_avatar(&spec, false) {
                    Ok(avatar) => {
                        store.log_activity("avatar", "avatar 已更新");
                        store.save();
                        drop(store);
                        self.broadcast("*", json!({"type": "avatar", "avatar": avatar}));
                        self.broadcast_identity();
                        ok(json!({"ok": true, "avatar": avatar}))
                    }
                    Err(e) => err(&e),
                }
            }),
            _ => None,
        }
    }

    /// Phase5：api_doctor_identity 分組 2/2（arm 逐字搬移，順序不變）
    fn api_doctor_identity_b(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        match (ctx.req.method.as_str(), ctx.seg) {
            ("GET", ["api", "doctor"]) => self.api_doctor_identity_b_arm1(ctx),
            _ => None,
        }
    }

    /// Phase5：api_doctor_identity_b arm 抽出（本體逐字搬移）
    fn api_doctor_identity_b_arm1(self: &Arc<Self>, _ctx: &ApiCtx) -> Option<Response> {
        let ok = api_ok;
        Some({
                // 先取出 store 資料並釋放鎖，避免 routing() 再次 lock 死結
                let (identity, unread, bind_addr, bind_port) = {
                    let store = self.store.lock_recover();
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
                    "homeExists": effects::path_exists(&(self.home)),
                    "pi": self.pi_info.lock_recover().to_json(),
                    "modelsCount": self.models.lock_recover().len(),
                    "modelsError": self.models_error.lock_recover().clone(),
                    "routing": self.routing(),
                    "identity": identity,
                    "approvalExtensionInstalled": effects::path_exists(&(ext)),
                    "approvalExtensionPath": ext.display().to_string(),
                    "unreadInbox": unread,
            "sseSubscribers": self.subs.lock_recover().iter()
                .filter(|(_, _, _, a)| a.load(std::sync::atomic::Ordering::SeqCst)).count(),
            "streamBuffers": self.streams.lock_recover().len(),
                    "pendingApprovals": self.pending_helps.lock_recover().len(),
                    "pendingHelps": self.pending_helps.lock_recover().values().cloned().collect::<Vec<_>>(),
                    "mcp": self.mcp.doctor_json(false),
                    "mcpExtensionInstalled": effects::path_exists(&(util::user_home()
                        .join(".pi/agent/extensions/meowse-mcp.ts"))),
                    "browser": self.browser.doctor_json(),
                    "browserExtensionInstalled": effects::path_exists(&(util::user_home()
                        .join(".pi/agent/extensions/meowse-browser.ts"))),
                    "agentToolsExtensionInstalled": effects::path_exists(&(util::user_home()
                        .join(".pi/agent/extensions/meowse-agent-tools.ts"))),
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
            })
    }

    /// network（Phase2 自 handle_api 抽出，arm 本體逐字搬移）
    pub(super) fn api_network(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        if let Some(r) = self.api_network_a(ctx) { return Some(r); }
        if let Some(r) = self.api_network_b(ctx) { return Some(r); }
        if let Some(r) = self.api_network_ext(ctx) { return Some(r); }
        None
    }

    /// Phase5：api_network 分組 1/2（arm 逐字搬移，順序不變）
    fn api_network_a(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let body = &ctx.body;
        let err = api_err;
        let ok = api_ok;
        match (ctx.req.method.as_str(), ctx.seg) {
            ("GET", ["api", "network"]) => Some({
                self.ensure_presence_loop();
                ok(self.network_public())
            }),
            ("POST", ["api", "network", "invite"]) => Some({
                match self.network_create_invite(body["endpoint"].as_str().unwrap_or("")) {
                    Ok(v) => ok(v), Err(e) => err(&e),
                }
            }),
            ("POST", ["api", "network", "accept"]) => Some({
                match self.network_accept_invite(body["invite"].as_str().unwrap_or(""),
                                                 body["endpoint"].as_str().unwrap_or("")) {
                    Ok(v) => ok(v), Err(e) => err(&e),
                }
            }),
            ("POST", ["api", "network", "send"]) => Some({
                let conn_id = body["connectionId"].as_str().unwrap_or("");
                // v0.24.12 自動處理閘門：等級+授權範圍+敏感攔截；
                // approved=true（UI 確認卡）才放行需先問者。
                let conn = {
                    let store = self.store.lock_recover();
                    store.db.connections.iter().find(|c| c["id"].as_str() == Some(conn_id)).cloned()
                };
                let gate = match &conn {
                    Some(c) => crate::app::network::auto::send_gate(c,
                        body["kind"].as_str().unwrap_or("message"),
                        body["text"].as_str().unwrap_or(""),
                        body["approved"].as_bool() == Some(true)),
                    None => Err("找不到連線".into()),
                };
                if let Err(e) = gate {
                    err(&e)
                } else {
                    match self.network_send(conn_id, body["kind"].as_str().unwrap_or("message"),
                                            body["text"].as_str().unwrap_or(""),
                                            body["clientMsgId"].as_str().unwrap_or("")) {
                        Ok(v) => ok(v), Err(e) => err(&e),
                    }
                }
            }),
            ("POST", ["api", "network", "rule"]) => Some({
                let conn_id = body["connectionId"].as_str().unwrap_or("");
                let rule = body["rule"].as_str().unwrap_or("ask");
                if !["ask", "coordination", "auto", "work"].contains(&rule) {
                    err("自動處理等級只能是 ask（每次都問我）/ coordination（協調類自動、分享先問）/ auto（規則內全自動）")
                } else {
                    let mut store = self.store.lock_recover();
                    if let Some(c) = store.db.connections.iter_mut().find(|c| c["id"].as_str() == Some(conn_id)) {
                        c["rule"] = json!(rule);
                        if body["autoScope"].is_object() {
                            c["autoScope"] = body["autoScope"].clone();
                        }
                        store.save();
                        ok(json!({"ok": true, "rule": rule}))
                    } else { err("找不到連線") }
                }
            }),
            ("POST", ["api", "network", "block"]) => Some({
                let conn_id = body["connectionId"].as_str().unwrap_or("");
                let blocked = body["blocked"].as_bool().unwrap_or(true);
                let mut store = self.store.lock_recover();
                if let Some(c) = store.db.connections.iter_mut().find(|c| c["id"].as_str() == Some(conn_id)) {
                    c["blocked"] = json!(blocked);
                    store.save();
                    ok(json!({"ok": true, "blocked": blocked}))
                } else { err("找不到連線") }
            }),
            _ => None,
        }
    }

    /// Phase5：api_network 分組 2/2（arm 逐字搬移，順序不變）
    fn api_network_b(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let body = &ctx.body;
        let err = api_err;
        let ok = api_ok;
        match (ctx.req.method.as_str(), ctx.seg) {
            ("POST", ["api", "network", "disconnect"]) => Some({
                let conn_id = body["connectionId"].as_str().unwrap_or("").to_string();
                let removed = {
                    let mut store = self.store.lock_recover();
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
            }),
            ("POST", ["api", "network", "probe"]) => Some({
                self.ensure_presence_loop();
                match self.network_probe_conn(body["connectionId"].as_str().unwrap_or("")) {
                    Ok(p) => ok(json!({"ok": true, "presence": p,
                        "summary": self.network_summary()})),
                    Err(e) => err(&e),
                }
            }),
            ("POST", ["api", "network", "diagnose"]) => Some(
                ok(self.network_diagnose(body["endpoint"].as_str().unwrap_or("")))),
            ("POST", ["api", "network", "selftest"]) => Some(
                ok(self.network_selftest())),
            ("POST", ["api", "network", "rename"]) => Some({
                let conn_id = body["connectionId"].as_str().unwrap_or("");
                let alias: String = body["alias"].as_str().unwrap_or("")
                    .trim().chars().take(40).collect();
                let mut store = self.store.lock_recover();
                if let Some(c) = store.db.connections.iter_mut()
                    .find(|c| c["id"].as_str() == Some(conn_id)) {
                    c["alias"] = json!(alias);
                    store.save();
                    ok(json!({"ok": true, "alias": alias}))
                } else { err("找不到連線") }
            }),
            ("POST", ["api", "network", "auto-undo"]) => Some({
                match self.network_auto_undo(
                    body["connectionId"].as_str().unwrap_or(""),
                    body["logId"].as_str().unwrap_or("")) {
                    Ok(v) => ok(v), Err(e) => err(&e),
                }
            }),
            ("POST", ["api", "network", "identity"]) => Some({
                let mut store = self.store.lock_recover();
                if let Some(v) = body["ownerName"].as_str() {
                    store.db.config.network_owner_name = v.trim().chars().take(40).collect();
                }
                if let Some(v) = body["endpoint"].as_str() {
                    store.db.config.network_endpoint = v.trim().trim_end_matches('/').to_string();
                }
                store.save();
                drop(store);
                ok(self.network_public())
            }),
            _ => None,
        }
    }
}


impl App {
    /// Phase3 深度攤平：chat compact arm 本體抽出。
    fn api_chat_compact(&self, id: &str) -> Response {
        let err = api_err;
        let ok = api_ok;
        let session = self.sessions.lock_recover().get(id);
        let Some(s) = session else {
            return err("此對話尚無 agent session（先送一則訊息）");
        };
        {
            match s.compact() {
                Ok(resp) => {
                    // 順便更新 context 用量
                    let pct = s.get_session_stats().ok().and_then(|stats| {
                        stats.get("data")
                            .and_then(|d| d.get("contextUsage"))
                            .and_then(|c| c.get("percent"))
                            .and_then(|p| p.as_f64())
                    });
                    if let Some(pct) = pct {
                        let mut store = self.store.lock_recover();
                        if let Some(c) = store.db.chats.iter_mut().find(|c| &c.id == id) {
                            c.context_percent = pct;
                        }
                        store.save();
                    }
                    ok(json!({"ok":true,"result":resp.get("data").cloned().unwrap_or(json!(null))}))
                }
                Err(e) => err(&e),
            }
        }
    }
}