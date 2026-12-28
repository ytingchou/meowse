// Phase3 拆分：自 src/app/agent_tools.rs 機械搬移，行為不變。
#[allow(unused_imports)]
use super::*;

mod goal_tracking;
mod feed_memory;


/// Phase2：原 agent_tool 內 sched_json closure 提升為自由函式，行為不變。
fn sched_json_value(s: &Schedule) -> Value {
    json!({
        "id": s.id, "name": s.name, "prompt": s.prompt, "kind": s.kind, "expr": s.expr,
        "enabled": s.enabled, "target": s.target, "mode": s.mode,
        "nextRun": s.next_run, "lastRun": s.last_run, "missed": s.missed,
        "category": schedule_category(s), "chatId": s.chat_id, "goalId": s.goal_id,
        "runHistory": s.run_history.iter().take(5).cloned().collect::<Vec<_>>(),
        "blocked": schedule_blocked(s).is_some(),
        "blockedReason": schedule_blocked(s).map(|(_, r)| r),
    })
}


/// Phase2：原 agent_tool 內 push_card closure 提升為自由函式，行為不變。
pub(super) fn push_card_msg(store: &mut Store, chat_id: &str, text: &str, card: Value) {
    if chat_id.is_empty() { return; }
    if let Some(chat) = store.db.chats.iter_mut().find(|c| c.id == chat_id) {
        chat.messages.push(Msg {
            id: util::new_id("msg"), role: "system".into(),
            text: text.to_string(), ts: util::now_ms(),
            card: Some(card), ..Default::default()
        });
        chat.updated_at = util::now_ms();
    }
}


/// Phase2：arm 的 Result<Value> 包成 Result<Option<Value>>（型別標註用）。
pub(super) fn tool_result(r: Result<Value, String>) -> Result<Option<Value>, String> {
    Ok(Some(r?))
}


/// Phase2 共用工具上下文（介面窄化 pub(super)）。
pub(super) struct ToolCtx<'a> {
    pub(super) tool: &'a str,
    pub(super) body: &'a Value,
    pub(super) args: Value,
    pub(super) chat_id: String,
    pub(super) background: bool,
}


/// Pi-facing 工具名一律 `meowse_*`（v0.24.4，避免與 pi-hermes-memory
/// 的裸名 `memory_search` 等全域工具撞名/覆蓋）。後端 dispatch 仍以
/// 舊裸名為 canonical，入口把新名前綴剝掉；原本就帶前綴的 canonical
/// 工具（avatar/network/web 等）保留全名。舊 workflow/skill 直接呼叫
/// `/api/agent/tools` 的裸名也繼續相容，但不再註冊給 Pi。
fn canonical_agent_tool(tool: &str) -> &str {
    match tool {
        "meowse_avatar_get"
        | "meowse_avatar_set"
        | "meowse_skill_reload"
        | "meowse_space_template_list"
        | "meowse_space_template_create"
        | "meowse_space_customize"
        | "meowse_space_share"
        | "meowse_network_list"
        | "meowse_network_send"
        | "meowse_web_search"
        | "meowse_web_fetch" => tool,
        _ => tool.strip_prefix("meowse_").unwrap_or(tool),
    }
}

impl App {
    /// v0.6 Agent 工具（meowse_schedule_*/meowse_memory_*）：權限閘門在 Meowse 端。
    /// token 由 handle() 統一驗證；chatId 歸屬驗證（不存在的 chat 拒絕）；
    /// 破壞性工具（meowse_schedule_delete/meowse_memory_forget）跳確認卡，背景執行直接拒絕。
    /// Phase2：只做驗證與分派，領域實作在 tool_* 方法。
    pub fn agent_tool(self: &Arc<Self>, body: &Value) -> Result<Value, String> {
        let tool = canonical_agent_tool(body["tool"].as_str().unwrap_or(""));
        let args = body.get("arguments").cloned().unwrap_or(json!({}));
        let chat_id = body["chatId"].as_str().unwrap_or("").to_string();
        let background = body["background"].as_bool().unwrap_or(false);
        if !chat_id.is_empty() {
            let exists = self.store.lock_recover().db.chats.iter().any(|c| c.id == chat_id);
            if !exists {
                return Err(format!("chatId「{}」不存在，拒絕執行工具（歸屬驗證失敗）", chat_id));
            }
        }
        let ctx = ToolCtx { tool, body, args, chat_id, background };
        if let Some(v) = self.tool_schedule(&ctx)? { return Ok(v); }
        if let Some(v) = self.tool_goal(&ctx)? { return Ok(v); }
        if let Some(v) = self.tool_tracking(&ctx)? { return Ok(v); }
        if let Some(v) = self.tool_feed_ideas(&ctx)? { return Ok(v); }
        if let Some(v) = self.tool_memory_cards(&ctx)? { return Ok(v); }
        if let Some(v) = self.tool_meowse(&ctx)? { return Ok(v); }
        self.v12_agent_tool(ctx.tool, &ctx.args, &ctx.chat_id, ctx.background)
    }


    /// meowse_schedule_* 工具（Phase2 自 agent_tool 抽出，arm 本體逐字搬移）
    pub(super) fn tool_schedule(self: &Arc<Self>, ctx: &ToolCtx) -> Result<Option<Value>, String> {
        if let Some(v) = self.tool_schedule_a(ctx)? { return Ok(Some(v)); }
        if let Some(v) = self.tool_schedule_b(ctx)? { return Ok(Some(v)); }
        if let Some(v) = self.tool_schedule_c(ctx)? { return Ok(Some(v)); }
        Ok(None)
    }

    /// Phase5：tool_schedule 分組 1/3（arm 逐字搬移，順序不變）
    fn tool_schedule_a(self: &Arc<Self>, ctx: &ToolCtx) -> Result<Option<Value>, String> {
        match ctx.tool {
            "schedule_create" => self.tool_schedule_a_arm1(ctx),
            _ => Ok(None),
        }
    }

    /// Phase5：tool_schedule_a arm 抽出（本體逐字搬移）
    fn tool_schedule_a_arm1(self: &Arc<Self>, ctx: &ToolCtx) -> Result<Option<Value>, String> {
        let args = &ctx.args;
        let chat_id = ctx.chat_id.clone();
        let sched_json = sched_json_value;
        tool_result({
                let name = args["name"].as_str().unwrap_or("").trim().to_string();
                let prompt = args["prompt"].as_str().unwrap_or("").trim().to_string();
                if name.is_empty() || prompt.is_empty() {
                    return Err("meowse_schedule_create 需要 name 與 prompt（要做的事）".into());
                }
                let kind = args["kind"].as_str().unwrap_or("cron").to_string();
                let expr = args["expr"].as_str().unwrap_or("").to_string();
                let target = args["target"].as_str().unwrap_or(
                    if chat_id.is_empty() { "inbox" } else { "chat" }).to_string();
                if !["chat", "inbox", "feed", "ideas"].contains(&target.as_str()) {
                    return Err("target 只能是 chat / inbox / feed / ideas".into());
                }
                let mut store = self.store.lock_recover();
                let tz = args["timezone"].as_str().unwrap_or("").trim().to_string();
                let zone = if tz.is_empty() {
                    store.db.config.timezone_name.clone()
                } else {
                    tz.clone()
                };
                let next = validate_schedule_zone(&kind, &expr, &zone)?;
                let sched = Schedule {
                    id: util::new_id("sched"), name: name.clone(), prompt,
                    timezone: tz,
                    kind: kind.clone(), expr: expr.clone(),
                    enabled: args["enabled"].as_bool().unwrap_or(true),
                    target, mode: args["mode"].as_str().unwrap_or("auto").into(),
                    next_run: next, created_at: util::now_ms(),
                    chat_id: chat_id.clone(),
                    goal_id: args["goalId"].as_str().unwrap_or("").into(),
                    category: if args["goalId"].as_str().map(|g| !g.is_empty()).unwrap_or(false) {
                        "goal-checkin".into()
                    } else { "user".into() },
                    ..Default::default()
                };
                store.db.schedules.push(sched.clone());
                // 對話出現排程卡
                if !chat_id.is_empty() {
                    if let Some(chat) = store.db.chats.iter_mut().find(|c| c.id == chat_id) {
                        chat.messages.push(Msg {
                            id: util::new_id("msg"), role: "system".into(),
                            text: format!("已建立排程「{}」", sched.name),
                            ts: util::now_ms(),
                            card: Some(json!({"type":"schedule","id":sched.id,"name":sched.name,
                                "nextRun":sched.next_run,"kind":sched.kind,"expr":sched.expr,
                                "target":sched.target,"timezone":zone,
                                "nextRunDisplay":sched.next_run.map(|n| crate::v11::fmt_in_zone(&zone, n))})),
                            ..Default::default()
                        });
                        chat.updated_at = util::now_ms();
                    }
                }
                store.log_activity("schedule", &format!("agent 建立排程「{}」", sched.name));
                store.save();
                drop(store);
                if !chat_id.is_empty() {
                    self.broadcast(&chat_id, json!({"type":"reload","chatId":chat_id}));
                }
                Ok(json!({"ok":true,"schedule":sched_json(&sched),
                          "message":format!("排程「{}」已建立，下次執行 {}", sched.name,
                              sched.next_run.map(|t| crate::v11::fmt_in_zone(&zone, t)).unwrap_or_else(|| "（hook 觸發）".into()))}))
            })
    }

    /// Phase5：tool_schedule 分組 2/3（arm 逐字搬移，順序不變）
    fn tool_schedule_b(self: &Arc<Self>, ctx: &ToolCtx) -> Result<Option<Value>, String> {
        let args = &ctx.args;
        let sched_json = sched_json_value;
        match ctx.tool {
            "schedule_list" => tool_result({
                let store = self.store.lock_recover();
                Ok(json!({"ok":true,"schedules":store.db.schedules.iter().map(sched_json).collect::<Vec<_>>()}))
            }),
            "schedule_update" => tool_result({
                let id = args["id"].as_str().unwrap_or("");
                if id.is_empty() { return Err("meowse_schedule_update 需要 id（先用 meowse_schedule_list 查）".into()); }
                let mut store = self.store.lock_recover();
                let config_zone = store.db.config.timezone_name.clone();
                let Some(s) = store.db.schedules.iter_mut().find(|x| x.id == id) else {
                    return Err(format!("找不到排程 id「{}」，先用 meowse_schedule_list 確認", id));
                };
                if let Some(v) = args["name"].as_str() { s.name = v.into(); }
                if let Some(v) = args["prompt"].as_str() { s.prompt = v.into(); }
                if let Some(v) = args["kind"].as_str() { s.kind = v.into(); }
                if let Some(v) = args["expr"].as_str() { s.expr = v.into(); }
                if let Some(v) = args["enabled"].as_bool() { s.enabled = v; }
                if let Some(v) = args["target"].as_str() {
                    if !["chat","inbox","feed","ideas"].contains(&v) {
                        return Err("target 只能是 chat / inbox / feed / ideas".into());
                    }
                    s.target = v.into();
                }
                if let Some(v) = args["mode"].as_str() { s.mode = v.into(); }
                if let Some(v) = args["timezone"].as_str() { s.timezone = v.trim().into(); }
                let zone = effective_zone(s, &config_zone);
                s.next_run = validate_schedule_zone(&s.kind.clone(), &s.expr.clone(), &zone)?;
                let updated = s.clone();
                store.log_activity("schedule", &format!("agent 更新排程「{}」", updated.name));
                store.save();
                Ok(json!({"ok":true,"schedule":sched_json(&updated),
                          "message":format!("排程「{}」已更新，下次執行 {}", updated.name,
                              updated.next_run.map(|t| crate::v11::fmt_in_zone(&zone, t)).unwrap_or_else(|| "（hook 觸發）".into()))}))
            }),
            _ => Ok(None),
        }
    }

    /// Phase5：tool_schedule 分組 3/3（arm 逐字搬移，順序不變）
    fn tool_schedule_c(self: &Arc<Self>, ctx: &ToolCtx) -> Result<Option<Value>, String> {
        let args = &ctx.args;
        let chat_id = ctx.chat_id.clone();
        let background = ctx.background;
        match ctx.tool {
            "schedule_delete" => tool_result({
                let id = args["id"].as_str().unwrap_or("");
                if id.is_empty() { return Err("meowse_schedule_delete 需要 id（先用 meowse_schedule_list 查）".into()); }
                let name = {
                    let store = self.store.lock_recover();
                    store.db.schedules.iter().find(|x| x.id == id).map(|x| x.name.clone())
                        .ok_or_else(|| format!("找不到排程 id「{}」", id))?
                };
                if background {
                    return Err("背景任務不能刪排程（需要使用者確認），已拒絕".into());
                }
                let answer = self.ask_help(&chat_id, "確認刪除排程？",
                    &format!("agent 想刪除排程「{}」（{}）。刪除後不會再執行。", name, id), None);
                if answer != "allow" {
                    return Err("使用者未確認刪除排程，未執行。不要重試，先向使用者說明。".into());
                }
                let mut store = self.store.lock_recover();
                store.db.schedules.retain(|x| x.id != id);
                store.log_activity("schedule", &format!("agent 刪除排程「{}」（使用者已確認）", name));
                store.save();
                Ok(json!({"ok":true,"message":format!("排程「{}」已刪除", name)}))
            }),
            "schedule_run_now" => tool_result({
                let id = args["id"].as_str().unwrap_or("");
                // v0.7 Permissions 逐排程：deny 擋、ask 跳卡（背景擋）
                self.gate_permission("schedules", id, &chat_id, background,
                    &format!("立即執行排程 {}", id))?;
                let sched = {
                    let store = self.store.lock_recover();
                    store.db.schedules.iter().find(|x| x.id == id).cloned()
                        .ok_or_else(|| format!("找不到排程 id「{}」，先用 meowse_schedule_list 確認", id))?
                };
                // B2：只做友善錯誤檢查，登記由 execute 入口 RAII 收斂
                if self.sched_running.lock_recover().contains(&sched.id) {
                    return Err("此排程正在執行中，請等它完成".into());
                }
                let app = self.clone();
                let name = sched.name.clone();
                effects::spawn_thread(move || app.execute_schedule_opts(&sched, false, true));
                Ok(json!({"ok":true,"message":format!("排程「{}」已在背景執行，結果進 Feed/Inbox/原對話", name)}))
            }),
            _ => Ok(None),
        }
    }


}
