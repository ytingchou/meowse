//! Phase5：自 api_plan.rs 逐字搬移（行為不變）。
#[allow(unused_imports)]
use crate::app::*;
use crate::app::api::{api_err, api_ok, ApiCtx};
use crate::app::schedule::set_history;
use crate::app::settings::schedule_template;

impl App {
    /// schedules（第 1 組）（Phase2 自 handle_api 抽出，arm 本體逐字搬移）
    pub(crate) fn api_schedules_1(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        if let Some(r) = self.api_schedules_1_a(ctx) { return Some(r); }
        if let Some(r) = self.api_schedules_1_b(ctx) { return Some(r); }
        if let Some(r) = self.api_schedules_1_c(ctx) { return Some(r); }
        None
    }

    /// Phase5：api_schedules_1 分組 1/3（arm 逐字搬移，順序不變）
    fn api_schedules_1_a(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let err = api_err;
        let ok = api_ok;
        match (ctx.req.method.as_str(), ctx.seg) {
            ("GET", ["api", "schedules"]) => self.api_schedules_1_a_arm1(ctx),
            ("GET", ["api", "schedules", id]) => Some({
                let store = self.store.lock_recover();
                match store.db.schedules.iter().find(|s| &s.id == id) {
                    Some(s) => ok(schedule_value(s)),
                    None => err("找不到排程"),
                }
            }),
            ("POST", ["api", "schedules", id, "unblock"]) => self.api_schedules_1_a_arm2(ctx, id),
            _ => None,
        }
    }

    /// Phase5：api_schedules_1_a arm 抽出（本體逐字搬移）
    fn api_schedules_1_a_arm1(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let req = ctx.req;
        let ok = api_ok;
        Some({
                // H5：預設摘要（runHistory 只帶最近一筆）；?full=1 舊全量；
                // ?limit=&offset= 分頁 wrapper，無參數維持陣列形狀
                let store = self.store.lock_recover();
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
            })
    }

    /// Phase5：api_schedules_1_a arm 抽出（本體逐字搬移）
    fn api_schedules_1_a_arm2(self: &Arc<Self>, ctx: &ApiCtx, id: &&str) -> Option<Response> {
        let body = &ctx.body;
        let err = api_err;
        let ok = api_ok;
        Some({
                // v0.8 解除 blocked：記 unblocked 歷史；runNow=true 立即手動執行
                let run_now = body["runNow"].as_bool().unwrap_or(false);
                let sched = {
                    let mut store = self.store.lock_recover();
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
                            effects::spawn_thread(move || app.execute_schedule_opts(&s, false, true));
                        }
                        ok(json!({"ok":true,"unblocked":true,"runNow":run_now,
                            "message": if run_now { "已解除並立即執行" } else { "已解除阻擋，下次排程時間照常執行" }}))
                    }
                    None => err("找不到排程"),
                }
            })
    }

    /// Phase5：api_schedules_1 分組 2/3（arm 逐字搬移，順序不變）
    fn api_schedules_1_b(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let body = &ctx.body;
        let err = api_err;
        let ok = api_ok;
        match (ctx.req.method.as_str(), ctx.seg) {
            ("POST", ["api", "schedules", "template"]) => Some({
                let name = body["name"].as_str().unwrap_or("");
                match schedule_template(name) {
                    Some((title, prompt, kind, expr, target, mode, cat)) => {
                        let mut store = self.store.lock_recover();
                        if store.db.schedules.iter().any(|s| s.name == title) {
                            return Some( err("此範本排程已存在"));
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
            }),
            _ => None,
        }
    }

    /// Phase5：api_schedules_1 分組 3/3（arm 逐字搬移，順序不變）
    fn api_schedules_1_c(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let body = &ctx.body;
        let err = api_err;
        let ok = api_ok;
        match (ctx.req.method.as_str(), ctx.seg) {
            ("POST", ["api", "schedules"]) => Some({
                let kind = body["kind"].as_str().unwrap_or("cron").to_string();
                let expr = body["expr"].as_str().unwrap_or("").to_string();
                if body["name"].as_str().unwrap_or("").trim().is_empty()
                    && body["prompt"].as_str().unwrap_or("").trim().is_empty() {
                    return Some( err("排程需要名稱與要做的事（prompt）"));
                }
                let mut store = self.store.lock_recover();
                let tz = body["timezone"].as_str().unwrap_or("").trim().to_string();
                let zone = if tz.is_empty() {
                    store.db.config.timezone_name.clone()
                } else {
                    tz.clone()
                };
                let next = match validate_schedule_zone(&kind, &expr, &zone) {
                    Ok(n) => n,
                    Err(e) => return Some( err(&e)),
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
            }),
            _ => None,
        }
    }

    /// schedules（第 2 組）（Phase2 自 handle_api 抽出，arm 本體逐字搬移）
    pub(crate) fn api_schedules_2(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let ok = api_ok;
        match (ctx.req.method.as_str(), ctx.seg) {
            ("PATCH", ["api", "schedules", id]) => self.api_schedules_2_arm1(ctx, id),
            ("DELETE", ["api", "schedules", id]) => Some({
                let mut store = self.store.lock_recover();
                store.db.schedules.retain(|s| &s.id != id);
                store.save();
                ok(json!({"ok":true}))
            }),
            ("POST", ["api", "schedules", id, "run"]) => self.api_schedules_2_arm2(ctx, id),
            _ => None,
        }
    }

    /// Phase5：api_schedules_2 arm 抽出（本體逐字搬移）
    fn api_schedules_2_arm1(self: &Arc<Self>, ctx: &ApiCtx, id: &&str) -> Option<Response> {
        let body = &ctx.body;
        let err = api_err;
        let ok = api_ok;
        Some({
                let mut store = self.store.lock_recover();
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
                        Err(e) => return Some( err(&e)),
                    }
                    store.save();
                    ok(json!({"ok":true}))
                } else { err("找不到排程") }
            })
    }

    /// Phase5：api_schedules_2 arm 抽出（本體逐字搬移）
    fn api_schedules_2_arm2(self: &Arc<Self>, _ctx: &ApiCtx, id: &&str) -> Option<Response> {
        let err = api_err;
        let ok = api_ok;
        Some({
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
                            return Some( err("此排程在 Permissions 設定為 Deny，未執行（到 Settings > Permissions 調整）"));
                        }
                        // B2：只做友善錯誤檢查，登記由 execute 入口 RAII 收斂
                        if self.sched_running.lock_recover().contains(&s.id) {
                            return Some( err("此排程正在執行中，請等它完成"));
                        }
                        let app = self.clone();
                        effects::spawn_thread(move || app.execute_schedule_opts(&s, false, true));
                        ok(json!({"ok":true,"message":"已在背景執行，完成後進 Feed/Inbox"}))
                    }
                    None => err("找不到排程"),
                }
            })
    }

}
