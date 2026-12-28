//! Phase5：自 tools_core.rs 逐字搬移（行為不變）。
#[allow(unused_imports)]
use crate::app::*;
use super::{push_card_msg, tool_result, ToolCtx};

impl App {
    /// meowse_goal_* 工具（Phase2 自 agent_tool 抽出，arm 本體逐字搬移）
    pub(super) fn tool_goal(self: &Arc<Self>, ctx: &ToolCtx) -> Result<Option<Value>, String> {
        if let Some(v) = self.tool_goal_a(ctx)? { return Ok(Some(v)); }
        if let Some(v) = self.tool_goal_b(ctx)? { return Ok(Some(v)); }
        if let Some(v) = self.tool_goal_c(ctx)? { return Ok(Some(v)); }
        Ok(None)
    }

    /// Phase5：tool_goal 分組 1/3（arm 逐字搬移，順序不變）
    fn tool_goal_a(self: &Arc<Self>, ctx: &ToolCtx) -> Result<Option<Value>, String> {
        let args = &ctx.args;
        let chat_id = ctx.chat_id.clone();
        let push_card = push_card_msg;
        match ctx.tool {
            "goal_create" => tool_result({
                let title = args["title"].as_str().unwrap_or("").trim().to_string();
                if title.is_empty() { return Err("meowse_goal_create 需要 title".into()); }
                let mut store = self.store.lock_recover();
                let new_id = util::new_id("goal");
                validate_goal_parent(&store.db.goals, &new_id,
                    args["parentId"].as_str().unwrap_or(""))?;
                let goal = Goal {
                    id: new_id, title: title.clone(),
                    detail: args["detail"].as_str().unwrap_or("").into(),
                    status: "active".into(), logs: vec![],
                    created_at: util::now_ms(),
                    parent_id: args["parentId"].as_str().unwrap_or("").into(),
                    sort_order: 0, muted: false,
                };
                store.db.goals.insert(0, goal.clone());
                let card = json!({"type":"goal","id":goal.id,"title":goal.title,
                    "detail":goal.detail,"status":goal.status,"parentId":goal.parent_id});
                push_card(&mut store, &chat_id, &format!("已建立目標「{}」", title), card.clone());
                store.log_activity("goal", &format!("agent 建立目標「{}」", title));
                store.save();
                drop(store);
                if !chat_id.is_empty() { self.broadcast(&chat_id, json!({"type":"reload","chatId":chat_id})); }
                Ok(json!({"ok":true,"goal":serde_json::to_value(&goal).unwrap(),"card":card,
                          "message":format!("目標「{}」已建立（id {}）", title, goal.id)}))
            }),
            "goal_list" => tool_result({
                let store = self.store.lock_recover();
                let filter = args["status"].as_str().unwrap_or("");
                let goals: Vec<Value> = store.db.goals.iter()
                    .filter(|g| filter.is_empty() || g.status == filter)
                    .map(|g| json!({"id":g.id,"title":g.title,"detail":g.detail,
                        "status":g.status,"parentId":g.parent_id,"muted":g.muted,
                        "logCount":g.logs.len(),
                        "lastLog":g.logs.last().cloned().unwrap_or(json!(null))}))
                    .collect();
                Ok(json!({"ok":true,"goals":goals,
                          "message":format!("共 {} 個目標", goals.len())}))
            }),
            _ => Ok(None),
        }
    }

    /// Phase5：tool_goal 分組 2/3（arm 逐字搬移，順序不變）
    fn tool_goal_b(self: &Arc<Self>, ctx: &ToolCtx) -> Result<Option<Value>, String> {
        let args = &ctx.args;
        match ctx.tool {
            "goal_update" => tool_result({
                let id = args["id"].as_str().unwrap_or("");
                if id.is_empty() { return Err("meowse_goal_update 需要 id（先 meowse_goal_list）".into()); }
                let mut store = self.store.lock_recover();
                if !store.db.goals.iter().any(|g| g.id == id) {
                    return Err(format!("找不到目標 id「{}」，先用 meowse_goal_list 確認", id));
                }
                if let Some(parent) = args["parentId"].as_str() {
                    validate_goal_parent(&store.db.goals, id, parent)?;
                }
                if let Some(st) = args["status"].as_str() {
                    if !["active", "done"].contains(&st) {
                        return Err("目標 status 只能是 active / done".into());
                    }
                }
                let g = store.db.goals.iter_mut().find(|g| g.id == id).unwrap();
                if let Some(v) = args["title"].as_str() { g.title = v.into(); }
                if let Some(v) = args["detail"].as_str() { g.detail = v.into(); }
                if let Some(v) = args["status"].as_str() { g.status = v.into(); }
                if let Some(v) = args["parentId"].as_str() { g.parent_id = v.into(); }
                if let Some(v) = args["muted"].as_bool() { g.muted = v; }
                let out = serde_json::to_value(&*g).unwrap();
                store.log_activity("goal", "agent 更新目標");
                store.save();
                Ok(json!({"ok":true,"goal":out,"message":"目標已更新"}))
            }),
            "goal_log" => tool_result({
                let id = args["id"].as_str().unwrap_or("");
                let text = args["text"].as_str().unwrap_or("").trim();
                if id.is_empty() || text.is_empty() {
                    return Err("meowse_goal_log 需要 id 與 text（先 meowse_goal_list）".into());
                }
                let mut store = self.store.lock_recover();
                let Some(g) = store.db.goals.iter_mut().find(|g| g.id == id) else {
                    return Err(format!("找不到目標 id「{}」，先用 meowse_goal_list 確認", id));
                };
                g.logs.push(json!({"ts":util::now_ms(),"text":text}));
                let title = g.title.clone();
                let count = g.logs.len();
                store.save();
                Ok(json!({"ok":true,"message":format!("已記錄到目標「{}」（共 {} 筆日誌）", title, count)}))
            }),
            _ => Ok(None),
        }
    }

    /// Phase5：tool_goal 分組 3/3（arm 逐字搬移，順序不變）
    fn tool_goal_c(self: &Arc<Self>, ctx: &ToolCtx) -> Result<Option<Value>, String> {
        let args = &ctx.args;
        let chat_id = ctx.chat_id.clone();
        let push_card = push_card_msg;
        match ctx.tool {
            "goal_complete" => tool_result({
                let id = args["id"].as_str().unwrap_or("");
                if id.is_empty() { return Err("meowse_goal_complete 需要 id（先 meowse_goal_list）".into()); }
                let mut store = self.store.lock_recover();
                let Some(g) = store.db.goals.iter_mut().find(|g| g.id == id) else {
                    return Err(format!("找不到目標 id「{}」，先用 meowse_goal_list 確認", id));
                };
                g.status = "done".into();
                g.logs.push(json!({"ts":util::now_ms(),"text":"完成（agent 標記）"}));
                let title = g.title.clone();
                let card = json!({"type":"goal","id":id,"title":title,"status":"done"});
                push_card(&mut store, &chat_id, &format!("目標「{}」已完成", title), card.clone());
                store.log_activity("goal", &format!("目標完成「{}」", title));
                store.save();
                drop(store);
                if !chat_id.is_empty() { self.broadcast(&chat_id, json!({"type":"reload","chatId":chat_id})); }
                Ok(json!({"ok":true,"card":card,"message":format!("目標「{}」已標記完成", title)}))
            }),
            _ => Ok(None),
        }
    }


    /// meowse_tracking_* / meowse_subagent_spawn 工具（Phase2 自 agent_tool 抽出，arm 本體逐字搬移）
    pub(super) fn tool_tracking(self: &Arc<Self>, ctx: &ToolCtx) -> Result<Option<Value>, String> {
        if let Some(v) = self.tool_tracking_a(ctx)? { return Ok(Some(v)); }
        if let Some(v) = self.tool_tracking_b(ctx)? { return Ok(Some(v)); }
        if let Some(v) = self.tool_tracking_c(ctx)? { return Ok(Some(v)); }
        Ok(None)
    }

    /// Phase5：tool_tracking 分組 1/3（arm 逐字搬移，順序不變）
    fn tool_tracking_a(self: &Arc<Self>, ctx: &ToolCtx) -> Result<Option<Value>, String> {
        let args = &ctx.args;
        let chat_id = ctx.chat_id.clone();
        let body = ctx.body;
        let push_card = push_card_msg;
        match ctx.tool {
            "tracking_create" => tool_result({
                let title = args["title"].as_str().unwrap_or("").trim().to_string();
                if title.is_empty() { return Err("meowse_tracking_create 需要 title".into()); }
                let mut store = self.store.lock_recover();
                let goal_id = args["goalId"].as_str().unwrap_or("").to_string();
                if !goal_id.is_empty() && !store.db.goals.iter().any(|g| g.id == goal_id) {
                    return Err("goalId 指向的目標不存在（先 meowse_goal_list）".into());
                }
                let due = parse_due_at(&args["dueAt"], store.db.config.timezone_offset_minutes)?;
                let item = Tracking {
                    id: util::new_id("track"), title: title.clone(),
                    detail: args["detail"].as_str().unwrap_or("").into(),
                    status: "active".into(), due_at: due,
                    created_at: util::now_ms(), chat_id: chat_id.clone(),
                    goal_id,
                    auto_check: body["autoCheck"].as_str().unwrap_or("").into(),
                    ..Default::default()
                };
                store.db.tracking.insert(0, item.clone());
                let card = json!({"type":"tracking","id":item.id,"title":item.title,
                    "dueAt":item.due_at,"status":"active","goalId":item.goal_id});
                push_card(&mut store, &chat_id, &format!("已追蹤「{}」", title), card.clone());
                store.log_activity("tracking", &format!("agent 建立追蹤「{}」", title));
                store.save();
                drop(store);
                if !chat_id.is_empty() { self.broadcast(&chat_id, json!({"type":"reload","chatId":chat_id})); }
                Ok(json!({"ok":true,"tracking":item.to_json(util::now_ms()),"card":card,
                          "message":format!("追蹤「{}」已建立{}", title,
                              due.map(|d| format!("，期限 {}", util::fmt_local(d, 480)))
                                 .unwrap_or_default())}))
            }),
            "tracking_list" => tool_result({
                let store = self.store.lock_recover();
                let now = util::now_ms();
                let filter = args["status"].as_str().unwrap_or("");
                let items: Vec<Value> = store.db.tracking.iter()
                    .map(|t| t.to_json(now))
                    .filter(|t| filter.is_empty()
                        || t["effectiveStatus"].as_str() == Some(filter))
                    .collect();
                let overdue = items.iter().filter(|t| t["overdue"].as_bool() == Some(true)).count();
                Ok(json!({"ok":true,"tracking":items,
                          "message":format!("共 {} 項追蹤（逾期 {}）", items.len(), overdue)}))
            }),
            _ => Ok(None),
        }
    }

    /// Phase5：tool_tracking 分組 2/3（arm 逐字搬移，順序不變）
    fn tool_tracking_b(self: &Arc<Self>, ctx: &ToolCtx) -> Result<Option<Value>, String> {
        let args = &ctx.args;
        let chat_id = ctx.chat_id.clone();
        let push_card = push_card_msg;
        match ctx.tool {
            "tracking_update" => tool_result({
                let id = args["id"].as_str().unwrap_or("");
                if id.is_empty() { return Err("meowse_tracking_update 需要 id（先 meowse_tracking_list）".into()); }
                let mut store = self.store.lock_recover();
                let offset = store.db.config.timezone_offset_minutes;
                let due = if args.get("dueAt").is_some() {
                    Some(parse_due_at(&args["dueAt"], offset)?)
                } else { None };
                let Some(t) = store.db.tracking.iter_mut().find(|t| t.id == id) else {
                    return Err(format!("找不到追蹤 id「{}」，先用 meowse_tracking_list 確認", id));
                };
                if let Some(v) = args["title"].as_str() { t.title = v.into(); }
                if let Some(v) = args["detail"].as_str() { t.detail = v.into(); }
                if let Some(d) = due { t.due_at = d; }
                if let Some(st) = args["status"].as_str() {
                    if !["active", "done"].contains(&st) {
                        return Err("tracking status 只能是 active / done".into());
                    }
                    t.status = st.into();
                    t.completed_at = if st == "done" { Some(util::now_ms()) } else { None };
                }
                let out = t.to_json(util::now_ms());
                store.save();
                Ok(json!({"ok":true,"tracking":out,"message":"追蹤已更新"}))
            }),
            "tracking_complete" => tool_result({
                let id = args["id"].as_str().unwrap_or("");
                if id.is_empty() { return Err("meowse_tracking_complete 需要 id（先 meowse_tracking_list）".into()); }
                let mut store = self.store.lock_recover();
                let Some(t) = store.db.tracking.iter_mut().find(|t| t.id == id) else {
                    return Err(format!("找不到追蹤 id「{}」，先用 meowse_tracking_list 確認", id));
                };
                t.status = "done".into();
                t.completed_at = Some(util::now_ms());
                t.logs.push(json!({"ts":util::now_ms(),"text":"完成（agent 標記）"}));
                let title = t.title.clone();
                let card = json!({"type":"tracking","id":id,"title":title,"status":"done"});
                push_card(&mut store, &chat_id, &format!("追蹤「{}」已完成", title), card.clone());
                store.save();
                drop(store);
                if !chat_id.is_empty() { self.broadcast(&chat_id, json!({"type":"reload","chatId":chat_id})); }
                Ok(json!({"ok":true,"card":card,"message":format!("追蹤「{}」已完成", title)}))
            }),
            _ => Ok(None),
        }
    }

    /// Phase5：tool_tracking 分組 3/3（arm 逐字搬移，順序不變）
    fn tool_tracking_c(self: &Arc<Self>, ctx: &ToolCtx) -> Result<Option<Value>, String> {
        let args = &ctx.args;
        let chat_id = ctx.chat_id.clone();
        let background = ctx.background;
        let push_card = push_card_msg;
        match ctx.tool {
            "subagent_spawn" => tool_result({
                if background {
                    return Err("背景任務不能再派子代理（防遞迴），請直接完成子任務".into());
                }
                let task = args["task"].as_str().unwrap_or("").trim().to_string();
                if task.is_empty() { return Err("meowse_subagent_spawn 需要 task".into()); }
                let context = args["context"].as_str().unwrap_or("").to_string();
                let sid = self.spawn_subagent_ctx(task.clone(), chat_id.clone(), context)?;
                let card = json!({"type":"subagent","id":sid,"task":task,"status":"running"});
                if !chat_id.is_empty() {
                    let mut store = self.store.lock_recover();
                    push_card(&mut store, &chat_id,
                        &format!("已派子代理：{}", task.chars().take(60).collect::<String>()),
                        card.clone());
                    store.save();
                    drop(store);
                    self.broadcast(&chat_id, json!({"type":"reload","chatId":chat_id}));
                }
                Ok(json!({"ok":true,"subagentId":sid,"card":card,
                          "message":"子代理已在背景執行，結果會 handoff 回主對話/Inbox；不要假裝已完成，使用者可在 Activity 真 Stop"}))
            }),
            _ => Ok(None),
        }
    }


}
