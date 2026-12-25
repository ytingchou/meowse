//! app::api_plan — goals / tracking / schedules / feed / ideas 路由（Phase2 自 handle_api 按領域抽出）。
//! arm pattern 與本體逐字搬移，僅以 Some(...) 包裝回傳、
//! `return X` 改 `return Some(X)`；未命中回 None 由 handle_api 續派。

#[allow(unused_imports)]
use super::*;

mod schedules;
mod feed_ideas;
use super::api::{api_err, api_ok, api_page_of, ApiCtx};

impl App {
    /// goals（Phase2 自 handle_api 抽出，arm 本體逐字搬移）
    pub(super) fn api_goals(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        if let Some(r) = self.api_goals_a(ctx) { return Some(r); }
        if let Some(r) = self.api_goals_b(ctx) { return Some(r); }
        if let Some(r) = self.api_goals_c(ctx) { return Some(r); }
        None
    }

    /// Phase5：api_goals 分組 1/3（arm 逐字搬移，順序不變）
    fn api_goals_a(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let req = ctx.req;
        let body = &ctx.body;
        let err = api_err;
        let ok = api_ok;
        let page_of = api_page_of;
        match (ctx.req.method.as_str(), ctx.seg) {
            ("GET", ["api", "goals"]) => Some({
                let store = self.store.lock_recover();
                match page_of(req, store.db.goals.len()) {
                    Some((a, b, limit)) => ok(json!({"items": store.db.goals[a..b],
                        "total": store.db.goals.len(), "offset": a, "limit": limit})),
                    None => ok(serde_json::to_value(&store.db.goals).unwrap()),
                }
            }),
            ("POST", ["api", "goals"]) => Some({
                let mut store = self.store.lock_recover();
                let new_id = util::new_id("goal");
                if let Err(e) = validate_goal_parent(&store.db.goals, &new_id,
                    body["parentId"].as_str().unwrap_or("")) {
                    return Some( err(&e));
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
            }),
            _ => None,
        }
    }

    /// Phase5：api_goals 分組 2/3（arm 逐字搬移，順序不變）
    fn api_goals_b(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let body = &ctx.body;
        let err = api_err;
        let ok = api_ok;
        match (ctx.req.method.as_str(), ctx.seg) {
            ("PATCH", ["api", "goals", id]) => Some({
                let mut store = self.store.lock_recover();
                if !store.db.goals.iter().any(|g| &g.id == id) {
                    return Some( err("找不到目標"));
                }
                if let Some(parent) = body["parentId"].as_str() {
                    if let Err(e) = validate_goal_parent(&store.db.goals, id, parent) {
                        return Some( err(&e));
                    }
                }
                if let Some(st) = body["status"].as_str() {
                    if !["active", "done"].contains(&st) {
                        return Some( err("目標 status 只能是 active / done"));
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
            }),
            ("DELETE", ["api", "goals", id]) => Some({
                let mut store = self.store.lock_recover();
                store.db.goals.retain(|g| &g.id != id && g.parent_id != *id);
                store.db.schedules.retain(|x| x.goal_id != *id);
                store.save();
                ok(json!({"ok":true}))
            }),
            ("POST", ["api", "goals", id, "log"]) => Some({
                let mut store = self.store.lock_recover();
                if let Some(g) = store.db.goals.iter_mut().find(|g| &g.id == id) {
                    g.logs.push(json!({"ts":util::now_ms(),"text":body["text"].as_str().unwrap_or("")}));
                    store.save();
                    ok(json!({"ok":true}))
                } else { err("找不到目標") }
            }),
            _ => None,
        }
    }

    /// Phase5：api_goals 分組 3/3（arm 逐字搬移，順序不變）
    fn api_goals_c(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let err = api_err;
        let ok = api_ok;
        match (ctx.req.method.as_str(), ctx.seg) {
            ("POST", ["api", "goals", id, "briefing"]) => Some({
                let goal = { let store=self.store.lock_recover();
                    store.db.goals.iter().find(|g|&g.id==id).map(|g|(g.title.clone(),g.detail.clone(),
                        g.logs.iter().map(|l|l["text"].as_str().unwrap_or("").to_string()).collect::<Vec<_>>().join("；"))) };
                let Some((title,detail,logs)) = goal else { return Some(err("找不到目標")); };
                {
                    let app=self.clone(); let gid=id.to_string();
                    effects::spawn_thread(move || {
                        let prompt=format!("為目標「{}」寫一份簡報（letter 形式）：目前進度、風險、下一步。詳情：{}。日誌：{}。沒有資料就誠實說。",title,detail,logs);
                        let text=match app.run_oneshot(&prompt,"fast"){Ok((t,_))=>t,Err(e)=>format!("簡報產生失敗：{}",e)};
                        let mut store=app.store.lock_recover();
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
                }
            }),
            _ => None,
        }
    }

    /// tracking（Phase2 自 handle_api 抽出，arm 本體逐字搬移）
    pub(super) fn api_tracking(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        if let Some(r) = self.api_tracking_a(ctx) { return Some(r); }
        if let Some(r) = self.api_tracking_b(ctx) { return Some(r); }
        None
    }

    /// Phase5：api_tracking 分組 1/2（arm 逐字搬移，順序不變）
    fn api_tracking_a(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let ok = api_ok;
        match (ctx.req.method.as_str(), ctx.seg) {
            ("GET", ["api", "tracking"]) => Some({
                let store = self.store.lock_recover();
                let now = util::now_ms();
                ok(json!(store.db.tracking.iter().map(|t| t.to_json(now)).collect::<Vec<_>>()))
            }),
            ("POST", ["api", "tracking"]) => self.api_tracking_a_arm1(ctx),
            ("PATCH", ["api", "tracking", id]) => self.api_tracking_a_arm2(ctx, id),
            _ => None,
        }
    }

    /// Phase5：api_tracking_a arm 抽出（本體逐字搬移）
    fn api_tracking_a_arm1(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let body = &ctx.body;
        let err = api_err;
        let ok = api_ok;
        Some({
                let title = body["title"].as_str().unwrap_or("").trim().to_string();
                if title.is_empty() { return Some( err("追蹤標題不可為空")); }
                let mut store = self.store.lock_recover();
                let goal_id = body["goalId"].as_str().unwrap_or("").to_string();
                if !goal_id.is_empty() && !store.db.goals.iter().any(|g| g.id == goal_id) {
                    return Some( err("goalId 指向的目標不存在"));
                }
                let due = match parse_due_at(&body["dueAt"], store.db.config.timezone_offset_minutes) {
                    Ok(d) => d, Err(e) => return Some( err(&e)),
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
            })
    }

    /// Phase5：api_tracking_a arm 抽出（本體逐字搬移）
    fn api_tracking_a_arm2(self: &Arc<Self>, ctx: &ApiCtx, id: &&str) -> Option<Response> {
        let body = &ctx.body;
        let err = api_err;
        let ok = api_ok;
        Some({
                let mut store = self.store.lock_recover();
                let offset = store.db.config.timezone_offset_minutes;
                let due = if body.get("dueAt").is_some() {
                    match parse_due_at(&body["dueAt"], offset) {
                        Ok(d) => Some(d), Err(e) => return Some( err(&e)),
                    }
                } else { None };
                if let Some(t) = store.db.tracking.iter_mut().find(|t| &t.id == id) {
                    if let Some(v) = body["title"].as_str() { t.title = v.into(); }
                    if let Some(v) = body["detail"].as_str() { t.detail = v.into(); }
                    if let Some(v) = body["autoCheck"].as_str() { t.auto_check = v.into(); }
                    if let Some(d) = due { t.due_at = d; }
                    if let Some(st) = body["status"].as_str() {
                        if !["active", "done"].contains(&st) {
                            return Some( err("tracking status 只能是 active / done"));
                        }
                        t.status = st.into();
                        t.completed_at = if st == "done" { Some(util::now_ms()) } else { None };
                    }
                    let out = t.to_json(util::now_ms());
                    store.save();
                    ok(out)
                } else { err("找不到追蹤事項") }
            })
    }

    /// Phase5：api_tracking 分組 2/2（arm 逐字搬移，順序不變）
    fn api_tracking_b(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let err = api_err;
        let ok = api_ok;
        match (ctx.req.method.as_str(), ctx.seg) {
            ("POST", ["api", "tracking", id, "complete"]) => Some({
                let mut store = self.store.lock_recover();
                if let Some(t) = store.db.tracking.iter_mut().find(|t| &t.id == id) {
                    t.status = "done".into();
                    t.completed_at = Some(util::now_ms());
                    t.logs.push(json!({"ts":util::now_ms(),"text":"完成"}));
                    let out = t.to_json(util::now_ms());
                    store.save();
                    ok(out)
                } else { err("找不到追蹤事項") }
            }),
            ("DELETE", ["api", "tracking", id]) => Some({
                let mut store = self.store.lock_recover();
                let before = store.db.tracking.len();
                store.db.tracking.retain(|t| &t.id != id);
                store.save();
                if store.db.tracking.len() < before { ok(json!({"ok":true})) }
                else { err("找不到追蹤事項") }
            }),
            _ => None,
        }
    }

}
