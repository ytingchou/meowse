//! app::agent_tools — agent 工具 dispatch（agent_tool / v12 / v13 工具）。
//! 自 src/app.rs 機械式拆出（v0.23.1）：方法本體逐字搬移，
//! 私有方法改 pub(super) 供 app 子模組互呼，行為不變。

#[allow(unused_imports)]
use super::*;

impl App {
    /// v0.6 Agent 工具（schedule_*/memory_*）：權限閘門在 Meowse 端。
    /// token 由 handle() 統一驗證；chatId 歸屬驗證（不存在的 chat 拒絕）；
    /// 破壞性工具（schedule_delete/memory_forget）跳確認卡，背景執行直接拒絕。
    pub fn agent_tool(self: &Arc<Self>, body: &Value) -> Result<Value, String> {
        let tool = body["tool"].as_str().unwrap_or("");
        let args = body.get("arguments").cloned().unwrap_or(json!({}));
        let chat_id = body["chatId"].as_str().unwrap_or("").to_string();
        let background = body["background"].as_bool().unwrap_or(false);
        if !chat_id.is_empty() {
            let exists = self.store.lock().unwrap_or_else(|e| e.into_inner()).db.chats.iter().any(|c| c.id == chat_id);
            if !exists {
                return Err(format!("chatId「{}」不存在，拒絕執行工具（歸屬驗證失敗）", chat_id));
            }
        }
        let sched_json = |s: &Schedule| json!({
            "id": s.id, "name": s.name, "prompt": s.prompt, "kind": s.kind, "expr": s.expr,
            "enabled": s.enabled, "target": s.target, "mode": s.mode,
            "nextRun": s.next_run, "lastRun": s.last_run, "missed": s.missed,
            "category": schedule_category(s), "chatId": s.chat_id, "goalId": s.goal_id,
            "runHistory": s.run_history.iter().take(5).cloned().collect::<Vec<_>>(),
            "blocked": schedule_blocked(s).is_some(),
            "blockedReason": schedule_blocked(s).map(|(_, r)| r),
        });
        let push_card = |store: &mut Store, chat_id: &str, text: &str, card: Value| {
            if chat_id.is_empty() { return; }
            if let Some(chat) = store.db.chats.iter_mut().find(|c| c.id == chat_id) {
                chat.messages.push(Msg {
                    id: util::new_id("msg"), role: "system".into(),
                    text: text.to_string(), ts: util::now_ms(),
                    card: Some(card), ..Default::default()
                });
                chat.updated_at = util::now_ms();
            }
        };
        match tool {
            "schedule_create" => {
                let name = args["name"].as_str().unwrap_or("").trim().to_string();
                let prompt = args["prompt"].as_str().unwrap_or("").trim().to_string();
                if name.is_empty() || prompt.is_empty() {
                    return Err("schedule_create 需要 name 與 prompt（要做的事）".into());
                }
                let kind = args["kind"].as_str().unwrap_or("cron").to_string();
                let expr = args["expr"].as_str().unwrap_or("").to_string();
                let target = args["target"].as_str().unwrap_or(
                    if chat_id.is_empty() { "inbox" } else { "chat" }).to_string();
                if !["chat", "inbox", "feed", "ideas"].contains(&target.as_str()) {
                    return Err("target 只能是 chat / inbox / feed / ideas".into());
                }
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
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
            }
            "schedule_list" => {
                let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                Ok(json!({"ok":true,"schedules":store.db.schedules.iter().map(sched_json).collect::<Vec<_>>()}))
            }
            "schedule_update" => {
                let id = args["id"].as_str().unwrap_or("");
                if id.is_empty() { return Err("schedule_update 需要 id（先用 schedule_list 查）".into()); }
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                let config_zone = store.db.config.timezone_name.clone();
                let Some(s) = store.db.schedules.iter_mut().find(|x| x.id == id) else {
                    return Err(format!("找不到排程 id「{}」，先用 schedule_list 確認", id));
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
            }
            "schedule_delete" => {
                let id = args["id"].as_str().unwrap_or("");
                if id.is_empty() { return Err("schedule_delete 需要 id（先用 schedule_list 查）".into()); }
                let name = {
                    let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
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
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                store.db.schedules.retain(|x| x.id != id);
                store.log_activity("schedule", &format!("agent 刪除排程「{}」（使用者已確認）", name));
                store.save();
                Ok(json!({"ok":true,"message":format!("排程「{}」已刪除", name)}))
            }
            "schedule_run_now" => {
                let id = args["id"].as_str().unwrap_or("");
                // v0.7 Permissions 逐排程：deny 擋、ask 跳卡（背景擋）
                self.gate_permission("schedules", id, &chat_id, background,
                    &format!("立即執行排程 {}", id))?;
                let sched = {
                    let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                    store.db.schedules.iter().find(|x| x.id == id).cloned()
                        .ok_or_else(|| format!("找不到排程 id「{}」，先用 schedule_list 確認", id))?
                };
                // B2：只做友善錯誤檢查，登記由 execute 入口 RAII 收斂
                if self.sched_running.lock().unwrap_or_else(|e| e.into_inner()).contains(&sched.id) {
                    return Err("此排程正在執行中，請等它完成".into());
                }
                let app = self.clone();
                let name = sched.name.clone();
                std::thread::spawn(move || app.execute_schedule_opts(&sched, false, true));
                Ok(json!({"ok":true,"message":format!("排程「{}」已在背景執行，結果進 Feed/Inbox/原對話", name)}))
            }
            // ---------- v0.7 工具第二波：goal / tracking / subagent / feed / ideas ----------
            "goal_create" => {
                let title = args["title"].as_str().unwrap_or("").trim().to_string();
                if title.is_empty() { return Err("goal_create 需要 title".into()); }
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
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
            }
            "goal_list" => {
                let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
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
            }
            "goal_update" => {
                let id = args["id"].as_str().unwrap_or("");
                if id.is_empty() { return Err("goal_update 需要 id（先 goal_list）".into()); }
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                if !store.db.goals.iter().any(|g| g.id == id) {
                    return Err(format!("找不到目標 id「{}」，先用 goal_list 確認", id));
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
            }
            "goal_log" => {
                let id = args["id"].as_str().unwrap_or("");
                let text = args["text"].as_str().unwrap_or("").trim();
                if id.is_empty() || text.is_empty() {
                    return Err("goal_log 需要 id 與 text（先 goal_list）".into());
                }
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                let Some(g) = store.db.goals.iter_mut().find(|g| g.id == id) else {
                    return Err(format!("找不到目標 id「{}」，先用 goal_list 確認", id));
                };
                g.logs.push(json!({"ts":util::now_ms(),"text":text}));
                let title = g.title.clone();
                let count = g.logs.len();
                store.save();
                Ok(json!({"ok":true,"message":format!("已記錄到目標「{}」（共 {} 筆日誌）", title, count)}))
            }
            "goal_complete" => {
                let id = args["id"].as_str().unwrap_or("");
                if id.is_empty() { return Err("goal_complete 需要 id（先 goal_list）".into()); }
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                let Some(g) = store.db.goals.iter_mut().find(|g| g.id == id) else {
                    return Err(format!("找不到目標 id「{}」，先用 goal_list 確認", id));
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
            }
            "tracking_create" => {
                let title = args["title"].as_str().unwrap_or("").trim().to_string();
                if title.is_empty() { return Err("tracking_create 需要 title".into()); }
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                let goal_id = args["goalId"].as_str().unwrap_or("").to_string();
                if !goal_id.is_empty() && !store.db.goals.iter().any(|g| g.id == goal_id) {
                    return Err("goalId 指向的目標不存在（先 goal_list）".into());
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
            }
            "tracking_list" => {
                let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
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
            }
            "tracking_update" => {
                let id = args["id"].as_str().unwrap_or("");
                if id.is_empty() { return Err("tracking_update 需要 id（先 tracking_list）".into()); }
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                let offset = store.db.config.timezone_offset_minutes;
                let due = if args.get("dueAt").is_some() {
                    Some(parse_due_at(&args["dueAt"], offset)?)
                } else { None };
                let Some(t) = store.db.tracking.iter_mut().find(|t| t.id == id) else {
                    return Err(format!("找不到追蹤 id「{}」，先用 tracking_list 確認", id));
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
            }
            "tracking_complete" => {
                let id = args["id"].as_str().unwrap_or("");
                if id.is_empty() { return Err("tracking_complete 需要 id（先 tracking_list）".into()); }
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                let Some(t) = store.db.tracking.iter_mut().find(|t| t.id == id) else {
                    return Err(format!("找不到追蹤 id「{}」，先用 tracking_list 確認", id));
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
            }
            "subagent_spawn" => {
                if background {
                    return Err("背景任務不能再派子代理（防遞迴），請直接完成子任務".into());
                }
                let task = args["task"].as_str().unwrap_or("").trim().to_string();
                if task.is_empty() { return Err("subagent_spawn 需要 task".into()); }
                let context = args["context"].as_str().unwrap_or("").to_string();
                let sid = self.spawn_subagent_ctx(task.clone(), chat_id.clone(), context)?;
                let card = json!({"type":"subagent","id":sid,"task":task,"status":"running"});
                if !chat_id.is_empty() {
                    let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                    push_card(&mut store, &chat_id,
                        &format!("已派子代理：{}", task.chars().take(60).collect::<String>()),
                        card.clone());
                    store.save();
                    drop(store);
                    self.broadcast(&chat_id, json!({"type":"reload","chatId":chat_id}));
                }
                Ok(json!({"ok":true,"subagentId":sid,"card":card,
                          "message":"子代理已在背景執行，結果會 handoff 回主對話/Inbox；不要假裝已完成，使用者可在 Activity 真 Stop"}))
            }
            "feed_prompt_get" => {
                let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                Ok(json!({"ok":true,"feedPrompt":store.db.config.feed_prompt,
                          "proactiveTopics":store.db.config.proactive_topics,
                          "taste":store.db.taste.iter().take(10).cloned().collect::<Vec<_>>(),
                          "tasteProfile":store.taste_profile_summary(),
                          "tasteProfilePath":"memory/TASTE.md",
                          "message":"這是目前 Feed brief 與品味摘要（Love/討論/刪除累積，見 memory/TASTE.md）；改口味用 feed_prompt_set 保留其他部分只改相關段落"}))
            }
            "feed_prompt_set" => {
                let prompt = args["prompt"].as_str()
                    .or_else(|| args["feedPrompt"].as_str())
                    .or_else(|| args["brief"].as_str())
                    .unwrap_or("").trim().to_string();
                if prompt.is_empty() { return Err("feed_prompt_set 需要 prompt（新 brief 全文）".into()); }
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                let old = store.db.config.feed_prompt.clone();
                store.db.config.feed_prompt = prompt.clone();
                store.log_activity("feed", "agent 更新 Feed brief");
                store.save();
                Ok(json!({"ok":true,"feedPrompt":prompt,"previous":old,
                          "message":"Feed brief 已更新，之後產生帖子依新 brief（少寫/多寫主題已生效）"}))
            }
            "feed_unit_create" => {
                let title = args["title"].as_str().unwrap_or("").trim().to_string();
                let body_text = args["body"].as_str().unwrap_or("").trim().to_string();
                if title.is_empty() || body_text.is_empty() {
                    return Err("feed_unit_create 需要 title 與 body".into());
                }
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                let why = args["why"].as_str().map(|x| x.to_string()).unwrap_or_else(||
                    feed_why(&store.db.config.feed_prompt.clone(),
                        &store.db.config.proactive_topics.clone(),
                        &store.db.taste.clone(), "agent 指定寫帖"));
                let item = FeedItem {
                    id: util::new_id("feed"), title: title.clone(), body: body_text,
                    source: "agent-tool".into(), ts: util::now_ms(),
                    category: args["category"].as_str().unwrap_or("Feed").into(),
                    kicker: args["kicker"].as_str().unwrap_or("").into(),
                    why, ..Default::default()
                };
                store.db.feed.insert(0, item.clone());
                store.log_activity("feed", &format!("agent 寫 Feed 帖「{}」", title));
                store.save();
                drop(store);
                self.broadcast("*", json!({"type":"inbox"}));
                Ok(json!({"ok":true,"feed":serde_json::to_value(&item).unwrap(),
                          "message":format!("Feed 帖「{}」已發布", title)}))
            }
            "ideas_list" => {
                let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                let filter = args["status"].as_str().unwrap_or("");
                let ideas: Vec<Value> = store.db.ideas.iter()
                    .filter(|i| filter.is_empty() || i.status == filter)
                    .map(|i| serde_json::to_value(i).unwrap()).collect();
                Ok(json!({"ok":true,"ideas":ideas,
                          "message":format!("共 {} 張 Ideas 卡", ideas.len())}))
            }
            "ideas_act" => {
                let id = args["id"].as_str().unwrap_or("");
                let action = args["action"].as_str().unwrap_or("");
                if id.is_empty() || !["run", "skip", "done", "open"].contains(&action) {
                    return Err("ideas_act 需要 id 與 action（run/skip/done/open，先 ideas_list）".into());
                }
                if action == "run" && background {
                    return Err("背景任務不能執行 idea 派子代理，請在主對話處理".into());
                }
                let (title, body_text) = {
                    let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                    let Some(i) = store.db.ideas.iter_mut().find(|i| i.id == id) else {
                        return Err(format!("找不到 idea id「{}」，先用 ideas_list 確認", id));
                    };
                    match action {
                        "skip" => i.status = "skipped".into(),
                        "done" | "run" => i.status = "done".into(),
                        _ => i.status = "open".into(),
                    }
                    let out = (i.title.clone(), i.body.clone());
                    if action == "skip" { store.record_taste("idea-skip", &out.0); }
                    store.save();
                    out
                };
                if action == "run" {
                    let sid = self.spawn_subagent_ctx(
                        format!("執行這個想法：{}\n\n{}", title, body_text),
                        chat_id.clone(), String::new())?;
                    // v0.12 idea 執行進度連結（Activity 可看子代理即時進度）
                    {
                        let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                        if let Some(i) = store.db.ideas.iter_mut().find(|i| i.id == id) {
                            i.run_subagent_id = sid.clone();
                        }
                        store.save();
                    }
                    return Ok(json!({"ok":true,"subagentId":sid,
                        "card":{"type":"subagent","id":sid,"task":title,"status":"running"},
                        "message":"已派子代理執行此 idea，結果 handoff 回主對話/Inbox"}));
                }
                Ok(json!({"ok":true,"message":format!("idea「{}」已{}", title,
                    match action { "skip" => "略過（已記口味訊號）",
                                   "done" => "標記完成", _ => "重新開啟" })}))
            }
            "memory_search" => {
                let q = args["query"].as_str().unwrap_or("").trim();
                if q.is_empty() { return Err("memory_search 需要 query".into()); }
                let limit = args["limit"].as_u64().unwrap_or(20).min(100) as usize;
                let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                let (hits, truncated, total) = store.memory_search_limit(q, limit);
                drop(store);
                // v0.12 語意重排（本地 hashing embedding + TF-IDF 混合，誠實標示）
                let docs: Vec<(String, f64)> = hits.iter().map(|h| (
                    h["snippet"].as_str().unwrap_or("").to_string(),
                    h["score"].as_f64().unwrap_or(0.0),
                )).collect();
                let ranked = crate::v12::semantic_rerank(q, &docs);
                let hits: Vec<Value> = ranked.iter().map(|(i, hybrid, sim)| {
                    let mut h = hits[*i].clone();
                    h["hybridScore"] = json!(hybrid);
                    h["semanticSimilarity"] = json!(sim);
                    h
                }).collect();
                Ok(json!({"ok":true,"query":q,"hits":hits,"truncated":truncated,"totalMatches":total,
                          "engine":"TF-IDF + 本地語意向量（hashing n-gram embedding，離線；品質不如 transformer）",
                          "message": if total == 0 { "記憶中查不到，不要捏造".to_string() }
                                     else { format!("找到 {} 處（顯示 {}）", total, hits.len()) }}))
            }
            "memory_save" => {
                let text = args["text"].as_str().unwrap_or("").trim();
                if text.is_empty() { return Err("memory_save 需要 text".into()); }
                let target = args["target"].as_str().unwrap_or("memory");
                if !["memory", "daily"].contains(&target) {
                    return Err("target 只能是 memory（長期）或 daily（當日筆記）".into());
                }
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                let source = if chat_id.is_empty() { "對話".to_string() } else { format!("對話 {}", chat_id) };
                let r = store.memory_save_claim(text, target, &source, &chat_id);
                store.log_activity("memory", "agent 存入記憶（memory_save）");
                store.save();
                Ok(r)
            }
            "memory_forget" => {
                let q = args["query"].as_str().unwrap_or("").trim().to_string();
                if q.is_empty() { return Err("memory_forget 需要 query（要忘記的關鍵字）".into()); }
                if background {
                    return Err("背景任務不能執行 forget（需要使用者確認），已拒絕".into());
                }
                let matches = self.store.lock().unwrap_or_else(|e| e.into_inner()).forget_scan(&q);
                if matches.is_empty() {
                    return Ok(json!({"ok":true,"removed":0,"remaining":0,
                                     "message":format!("掃描範圍內找不到「{}」的副本", q)}));
                }
                let scope: Vec<String> = matches.iter().take(20)
                    .map(|m| format!("- {}：{}（{}）", m["where"].as_str().unwrap_or(""),
                        m["snippet"].as_str().unwrap_or(""), m["action"].as_str().unwrap_or("")))
                    .collect();
                let answer = self.ask_help(&chat_id, "確認忘記？",
                    &format!("agent 想忘記「{}」，將刪除以下 {} 處副本：\n{}\n\n範圍含記憶檔/對話/Feed/Goals/Ideas/Inbox/排程/workspace 文字檔；已匯出備份與 Pi session 檔無法保證全清。",
                        q, matches.len(), scope.join("\n")), None);
                if answer != "allow" {
                    return Err("使用者未確認 forget，未刪除。不要重試，先向使用者說明。".into());
                }
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                let report = store.forget_delete_report(&q);
                store.log_activity("memory", "agent 執行 forget（使用者已確認）");
                store.save();
                Ok(json!({"ok":true,"removed":report["removed"],"remaining":report["remaining"],
                          "residual":report["residual"],"note":report["note"],
                          "message":format!("已刪除 {} 處，擴大範圍重掃剩餘 {} 處",
                              report["removed"], report["remaining"])}))
            }
            "card_widget" | "card_letter" | "card_map" => {
                // v0.11 結構化卡片第二批：互動 HTML widget（sandbox）/Letter/地圖
                if chat_id.is_empty() {
                    return Err(format!("{} 需要在對話中使用（chatId 空）", tool));
                }
                let kind = tool.trim_start_matches("card_");
                let mut card = crate::v11::validate_card_v11(kind, &args)?;
                let card_id = util::new_id("card");
                card["id"] = json!(card_id);
                let title = card["title"].as_str().unwrap_or("卡片").to_string();
                let text = match kind {
                    "widget" => format!("🧩 {}", title),
                    "letter" => format!("✉️ {}", title),
                    _ => format!("🗺 {}", title),
                };
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                push_card(&mut store, &chat_id, &text, card.clone());
                store.log_activity("card", &format!("agent 出{}卡「{}」", kind, title));
                store.save();
                drop(store);
                self.broadcast(&chat_id, json!({"type":"reload","chatId":chat_id}));
                Ok(json!({"ok":true,"card":card,
                          "message": format!("{}卡已顯示在對話{}", kind,
                              if kind == "widget" {
                                  "（sandbox iframe；狀態經 bridge 持久化，window.meowseWidget.getState/setState）"
                              } else { "" })}))
            }
            "card_list" | "card_agenda" | "card_options" => {
                // v0.9 結構化卡片第一批：真結構化 payload 驗證後存訊息 card，
                // UI 以 Muse 卡片樣式渲染（不解析文字）
                if chat_id.is_empty() {
                    return Err(format!("{} 需要在對話中使用（chatId 空）", tool));
                }
                let kind = tool.trim_start_matches("card_");
                let mut card = crate::v09::validate_card(kind, &args)?;
                let card_id = util::new_id("card");
                card["id"] = json!(card_id);
                let title = card["title"].as_str().unwrap_or("卡片").to_string();
                let text = match kind {
                    "list" => format!("📋 {}", title),
                    "agenda" => format!("🗓 {}", title),
                    _ => format!("❓ {}", title),
                };
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                push_card(&mut store, &chat_id, &text, card.clone());
                store.log_activity("card", &format!("agent 出{}卡「{}」", kind, title));
                store.save();
                drop(store);
                self.broadcast(&chat_id, json!({"type":"reload","chatId":chat_id}));
                Ok(json!({"ok":true,"card":card,
                          "message": if kind == "options" {
                              "選項卡已顯示；使用者一鍵選擇後回覆會以新訊息送回你，不要假裝已選".into()
                          } else { format!("{}卡已顯示在對話", kind) }}))
            }
            "document_create" => self.document_create_tool(&args, &chat_id),
            "memory_explain" => {
                let q = args["query"].as_str().unwrap_or("").trim();
                let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                let claims = store.claim_explain(q);
                Ok(json!({"ok":true,"claims":claims,
                          "message": if claims.is_empty() {
                              "查不到 claim 出處（舊記憶可能未建 claim）；不要捏造來源".into()
                          } else { format!("找到 {} 筆 claim（含來源對話/日期/取代鏈）", claims.len()) }}))
            }
            "memory_correct" => {
                let claim_id = args["claimId"].as_str().unwrap_or("").trim().to_string();
                let text = args["text"].as_str().unwrap_or("").trim().to_string();
                if claim_id.is_empty() || text.is_empty() {
                    return Err("memory_correct 需要 claimId 與 text（先 memory_explain 查 id）".into());
                }
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                let source = if chat_id.is_empty() { "對話".to_string() }
                    else { format!("對話 {}", chat_id) };
                let r = store.claim_correct(&claim_id, &text, &source, &chat_id)?;
                store.log_activity("memory", "agent 糾正記憶 claim");
                store.save();
                Ok(r)
            }
            // v0.16.3：註冊名 meowse_web_*（裸 web_search/web_fetch 撞 Anthropic
            // server tool 保留名、每請求 400）；舊名只留內部分派別名相容舊 skill/呼叫，
            // 不可再註冊給 provider。
            // v0.18 對話式 avatar：預覽卡確認後套用（apply=true 直接套用）
            "meowse_avatar_get" => {
                let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                Ok(json!({"ok": true, "avatar": store.db.config.avatar,
                    "message": "目前 avatar 設定如上；可改 color/bg/accessory/expression，或 reset 還原預設"}))
            }
            "meowse_avatar_set" => {
                let reset = args["reset"].as_bool() == Some(true);
                let mut spec = json!({});
                for k in ["color", "bg", "accessory", "expression"] {
                    if let Some(v) = args.get(k) { spec[k] = v.clone(); }
                }
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                let merged = if reset { json!({}) } else {
                    let mut cur = store.db.config.avatar.clone();
                    if !cur.is_object() { cur = json!({}); }
                    for (k, v) in spec.as_object().unwrap() { cur[k] = v.clone(); }
                    crate::store::Store::sanitize_avatar(&cur)?
                };
                if args["apply"].as_bool() == Some(true) {
                    store.apply_avatar(&merged, false)?;
                    store.log_activity("avatar", "對話修改 avatar（直接套用）");
                    store.save();
                    drop(store);
                    self.broadcast("*", json!({"type": "avatar", "avatar": merged}));
                    Ok(json!({"ok": true, "avatar": merged, "message": "新頭像已套用"}))
                } else {
                    push_card(&mut store, &chat_id, "新頭像預覽",
                        json!({"type": "avatarPreview", "avatar": merged}));
                    store.save();
                    drop(store);
                    if !chat_id.is_empty() {
                        self.broadcast(&chat_id, json!({"type":"reload","chatId":chat_id}));
                    }
                    Ok(json!({"ok": true, "avatar": merged,
                        "message": "預覽卡已顯示，等使用者按「套用新頭像」；不要假裝已套用"}))
                }
            }

            // v0.20 技能熱重載 + Space 範本/自訂/分享
            "meowse_skill_reload" => Ok(self.reload_skills()),
            "meowse_space_template_list" => Ok(json!({"ok": true,
                "templates": Self::space_template_meta()})),
            "meowse_space_template_create" => {
                let key = args["template"].as_str().unwrap_or("");
                let v = self.create_space_template(key, args["name"].as_str().unwrap_or(""))?;
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                push_card(&mut store, &chat_id,
                    &format!("已建立 Space「{}」", v["name"].as_str().unwrap_or(key)),
                    json!({"type": "space", "path": v["path"], "title": v["name"]}));
                store.save();
                drop(store);
                if !chat_id.is_empty() {
                    self.broadcast(&chat_id, json!({"type":"reload","chatId":chat_id}));
                }
                Ok(v)
            }
            "meowse_space_customize" => {
                let path = args["path"].as_str().unwrap_or("");
                if path.is_empty() { return Err("meowse_space_customize 需要 path".into()); }
                self.customize_space(path, args["title"].as_str(),
                    args["subtitle"].as_str(), args["accent"].as_str())
            }
            "meowse_space_share" => {
                let path = args["path"].as_str().unwrap_or("");
                let conn_id = args["connectionId"].as_str().unwrap_or("");
                if path.is_empty() || conn_id.is_empty() {
                    return Err("meowse_space_share 需要 path 與 connectionId（先 meowse_network_list 查）".into());
                }
                let exported = self.space_package_export(path,
                    args["includeRecords"].as_bool().unwrap_or(false))?;
                let package = exported["package"].clone();
                let (rule, owner) = {
                    let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                    let c = store.db.connections.iter()
                        .find(|c| c["id"].as_str() == Some(conn_id))
                        .ok_or("找不到連線（先 meowse_network_list 查）")?;
                    (c["rule"].as_str().unwrap_or("ask").to_string(),
                     c["ownerName"].as_str().unwrap_or("對方").to_string())
                };
                let label = format!("Space「{}」分享包",
                    package["name"].as_str().unwrap_or(path));
                if rule == "ask" {
                    let text = json!({"kind": "meowse-share", "label": label,
                        "package": package}).to_string();
                    let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                    push_card(&mut store, &chat_id, "分享 Space 給對方助理前先確認",
                        json!({"type": "networkSend", "connectionId": conn_id,
                               "kind": "share-package", "text": text,
                               "clientMsgId": util::new_id("netmsg"),
                               "ownerName": owner, "label": label}));
                    store.save();
                    drop(store);
                    if !chat_id.is_empty() {
                        self.broadcast(&chat_id, json!({"type":"reload","chatId":chat_id}));
                    }
                    Ok(json!({"ok": true, "pendingApproval": true,
                        "message": "分享規則為先問我：確認卡已顯示，等主人按「確認傳送」；不要假裝已送出"}))
                } else {
                    self.share_package_network(conn_id, &package, &label, "")
                }
            }
            // v0.19 Meowse Network agent 工具：分享規則 ask 時出確認卡先問主人
            "meowse_network_list" => {
                let net = self.network_public();
                Ok(json!({"ok": true, "connections": net["connections"],
                    "message": "已連線的助理如上（rule=ask 表示分享前先問主人）"}))
            }
            "meowse_network_send" => {
                let conn_id = args["connectionId"].as_str().unwrap_or("").to_string();
                let kind = args["kind"].as_str().unwrap_or("message").to_string();
                let text = args["text"].as_str().unwrap_or("").trim().to_string();
                if conn_id.is_empty() || text.is_empty() {
                    return Err("meowse_network_send 需要 connectionId 與 text（先 meowse_network_list 查）".into());
                }
                let (rule, owner) = {
                    let store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                    let c = store.db.connections.iter().find(|c| c["id"].as_str() == Some(conn_id.as_str()))
                        .ok_or("找不到連線（先 meowse_network_list 查）")?;
                    (c["rule"].as_str().unwrap_or("ask").to_string(),
                     c["ownerName"].as_str().unwrap_or("對方").to_string())
                };
                if rule == "ask" {
                    let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                    push_card(&mut store, &chat_id, "分享給對方助理前先確認",
                        json!({"type": "networkSend", "connectionId": conn_id, "kind": kind,
                               "text": text, "clientMsgId": util::new_id("netmsg"),
                               "ownerName": owner}));
                    store.save();
                    drop(store);
                    if !chat_id.is_empty() {
                        self.broadcast(&chat_id, json!({"type":"reload","chatId":chat_id}));
                    }
                    Ok(json!({"ok": true, "pendingApproval": true,
                        "message": "分享規則為先問我：確認卡已顯示，等主人按「確認傳送」；不要假裝已送出"}))
                } else {
                    self.network_send(&conn_id, &kind, &text, "")
                }
            }
            "meowse_web_search" | "web_search" => self.web_search_tool(&args, &chat_id, background),
            "meowse_web_fetch" | "web_fetch" => self.web_fetch_tool(&args, &chat_id, background),
            other => self.v12_agent_tool(other, &args, &chat_id, background),
        }
    }

    /// v0.10 文件產出工具：產檔進 Library + 自檢 + 對話文件卡。
    pub(super) fn document_create_tool(&self, args: &Value, chat_id: &str) -> Result<Value, String> {
        let doc = crate::v10::parse_doc_input(args)?;
        let (bytes, ext, mime, check) = crate::v10::render_document(&doc)?;
        let safe_title: String = doc.title.chars()
            .map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '-' })
            .collect::<String>()
            .trim_matches('-').chars().take(60).collect();
        let safe_title = if safe_title.is_empty() { "document".to_string() } else { safe_title };
        let rel = format!("workspace/library/documents/{}-{}.{}",
            safe_title, util::new_id("doc"), ext);
        let path = self.home.join(&rel);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        util::atomic_write(&path, &bytes).map_err(|e| e.to_string())?;
        // 落盤後再驗一次（檔案存在/大小與產出一致）
        let on_disk = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        if on_disk != bytes.len() as u64 {
            return Err(format!("文件落盤自檢失敗：預期 {} bytes，實際 {}", bytes.len(), on_disk));
        }
        let digest = crate::v09::sha256_hex(&bytes);
        let card = json!({"type": "document", "id": util::new_id("card"),
            "title": doc.title, "format": doc.format, "path": rel,
            "size": bytes.len(), "mimeType": mime, "sha256": digest, "check": check});
        if !chat_id.is_empty() {
            let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(chat) = store.db.chats.iter_mut().find(|c| c.id == chat_id) {
                chat.messages.push(Msg {
                    id: util::new_id("msg"), role: "system".into(),
                    text: format!("已產出文件「{}」（{}）", doc.title, doc.format.to_uppercase()),
                    ts: util::now_ms(), card: Some(card.clone()),
                    ..Default::default()
                });
                chat.updated_at = util::now_ms();
            }
            store.log_activity("document", &format!(
                "產出文件「{}」{}（{} bytes，自檢通過）", doc.title, ext, bytes.len()));
            store.save();
            drop(store);
            self.broadcast(chat_id, json!({"type": "reload", "chatId": chat_id}));
        }
        Ok(json!({"ok": true, "card": card, "path": rel, "size": bytes.len(),
            "check": check,
            "message": format!("文件「{}」已產出並自檢通過：{}（{} bytes），在 Library 與對話卡片可下載",
                doc.title, rel, bytes.len())}))
    }

    // ---------- v0.13 agent 工具 ----------
    pub(super) fn v13_agent_tool(
        self: &Arc<Self>,
        tool: &str,
        args: &Value,
        chat_id: &str,
        background: bool,
    ) -> Result<Value, String> {
        match tool {
            "db_create" => {
                let name = args["name"].as_str().unwrap_or("");
                let mut ddl: Vec<String> = args["ddl"]
                    .as_array()
                    .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect())
                    .unwrap_or_default();
                if let Some(sql) = args["sql"].as_str().filter(|s| !s.trim().is_empty()) {
                    ddl.push(sql.to_string());
                }
                let v = crate::v13::create_database(&self.home, name, &ddl)?;
                let tables = v["schema"]["tables"].as_array().map(|a| a.len()).unwrap_or(0);
                self.push_system_card(chat_id,
                    &format!("🗄 已建立資料庫「{}」（{} 張表）", name, tables),
                    json!({"type": "database", "name": name,
                           "path": v["path"], "tables": tables}));
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                store.log_activity("database", &format!("agent 建立資料庫 {}", name));
                store.save();
                Ok(json!({"ok": true, "database": v,
                    "message": format!("資料庫「{}」已建立於 workspace/databases/{}.db，用 db_query/db_execute 操作", name, name)}))
            }
            "db_list" => Ok(json!({"ok": true,
                "databases": crate::v13::list_databases(&self.home)?,
                "sqlite": crate::v13::doctor_json(&self.home)})),
            "db_schema" => {
                let name = args["name"].as_str().unwrap_or("");
                let path = crate::v13::db_path(&self.home, name)?;
                let mut v = crate::v13::schema_of(&path)?;
                v["ok"] = json!(true);
                v["name"] = json!(name);
                Ok(v)
            }
            "db_query" => {
                let name = args["name"].as_str().unwrap_or("");
                let sql = args["sql"].as_str().unwrap_or("");
                let params = args.get("params").cloned().unwrap_or(json!([]));
                let limit = args["limit"].as_u64().unwrap_or(200) as usize;
                let mut v = crate::v13::db_query(&self.home, name, sql, &params, limit)?;
                v["ok"] = json!(true);
                Ok(v)
            }
            "db_execute" => {
                let name = args["name"].as_str().unwrap_or("");
                let sql = args["sql"].as_str().unwrap_or("");
                let params = args.get("params").cloned().unwrap_or(json!([]));
                if crate::v13::is_readonly_sql(sql) {
                    // 唯讀 SQL 不算寫入，直接跑並提示改用 db_query
                    let mut v = crate::v13::db_query(&self.home, name, sql, &params, 200)?;
                    v["ok"] = json!(true);
                    v["message"] = json!("這是唯讀查詢，已直接執行；下次請用 db_query");
                    return Ok(v);
                }
                if background {
                    return Err("背景任務不能寫入資料庫（需使用者核准卡），已阻擋。請改在前景對話執行。".into());
                }
                let warning = crate::v13::danger_warning(sql);
                let scope = format!("db:execute:{}", name);
                let title = if warning.is_some() {
                    format!("⚠️ 核准危險資料庫操作（{}）？", name)
                } else {
                    format!("核准寫入資料庫「{}」？", name)
                };
                let message = format!(
                    "{}agent 想在資料庫「{}」執行寫入 SQL：\n{}\n參數：{}",
                    warning.map(|w| format!("{}\n", w)).unwrap_or_default(),
                    name,
                    sql.chars().take(500).collect::<String>(),
                    params.to_string().chars().take(300).collect::<String>()
                );
                let answer = self.ask_help_scoped(
                    chat_id, &title, &message, None,
                    Some((&scope, &format!("寫入資料庫 {}", name))), "database");
                if answer != "allow" {
                    return Err("使用者未核准資料庫寫入，未執行。不要重試，先向使用者說明。".into());
                }
                let mut v = crate::v13::db_execute(&self.home, name, sql, &params)?;
                v["ok"] = json!(true);
                Ok(v)
            }
            "space_create" => {
                let name = args["name"].as_str().unwrap_or("");
                if !crate::v13::valid_db_name(name) {
                    return Err("space_create 需要 name（英數、-、_，作為檔名 workspace/spaces/<name>.html）".into());
                }
                let rel = format!("workspace/spaces/{}.html", name);
                let path = self.home.join(&rel);
                if path.exists() {
                    return Err(format!("space「{}」已存在，不覆寫（改用別的名字或 space_data_define 加資料層）", rel));
                }
                let template = args["template"].as_str().unwrap_or("");
                let (html, manifest) = if template == "expense" {
                    (crate::v13::example_space_html().to_string(),
                     Some(crate::v13::example_manifest()))
                } else {
                    let title = args["title"].as_str().unwrap_or(name);
                    let html = args["html"].as_str().map(|s| s.to_string()).unwrap_or_else(|| {
                        format!("<!DOCTYPE html><html lang=\"zh-Hant\"><head><meta charset=\"utf-8\"><title>{}</title></head><body style=\"font-family:system-ui;padding:20px\"><h1>{}</h1><p>Space 已建立。資料層 actions 經 postMessage bridge 呼叫：parent.postMessage({{meowse:\"space-action\",id,action,params}},\"*\")</p></body></html>",
                            title, title)
                    });
                    (html, args.get("manifest").cloned())
                };
                if let Some(parent) = path.parent() {
                    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
                }
                util::atomic_write(&path, html.as_bytes()).map_err(|e| e.to_string())?;
                let mut data_info = Value::Null;
                if let Some(manifest) = manifest {
                    data_info = crate::v13::apply_space_data(&self.home, &rel, &manifest)?;
                }
                self.push_system_card(chat_id,
                    &format!("🌐 已建立 Space「{}」", name),
                    json!({"type": "space", "name": name, "path": rel,
                           "hasData": !data_info.is_null()}));
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                store.log_activity("space", &format!("agent 建立 space {}", rel));
                store.save();
                Ok(json!({"ok": true, "path": rel, "data": data_info,
                    "message": format!("Space 已建立於 {}，在 Library > Spaces 開啟", rel)}))
            }
            "space_data_define" => {
                let rel = args["path"].as_str().unwrap_or("");
                self.agent_space_gate(rel, true, background)?;
                let manifest = args.get("manifest").cloned().unwrap_or(json!({}));
                let mut v = crate::v13::apply_space_data(&self.home, rel, &manifest)?;
                v["ok"] = json!(true);
                v["message"] = json!("資料層已套用（建表完成，頁面可用 space-action bridge 呼叫 actions）");
                Ok(v)
            }
            "space_records_list" => {
                let rel = args["path"].as_str().unwrap_or("");
                self.agent_space_gate(rel, false, background)?;
                let mut v = crate::v13::space_data_info(&self.home, rel)?;
                v["ok"] = json!(true);
                Ok(v)
            }
            "space_records_query" => {
                let rel = args["path"].as_str().unwrap_or("");
                self.agent_space_gate(rel, false, background)?;
                let mut v = crate::v13::records_query(
                    &self.home, rel,
                    args["table"].as_str().unwrap_or(""),
                    args.get("where").unwrap_or(&json!({})),
                    args["orderBy"].as_str().unwrap_or(""),
                    args["limit"].as_u64().unwrap_or(200) as usize,
                    args["offset"].as_u64().unwrap_or(0) as usize,
                )?;
                v["ok"] = json!(true);
                Ok(v)
            }
            "space_records_create" => {
                let rel = args["path"].as_str().unwrap_or("");
                self.agent_space_gate(rel, true, background)?;
                crate::v13::records_create(
                    &self.home, rel,
                    args["table"].as_str().unwrap_or(""),
                    args.get("record").unwrap_or(&json!({})),
                )
            }
            "space_records_update" => {
                let rel = args["path"].as_str().unwrap_or("");
                self.agent_space_gate(rel, true, background)?;
                let id = args["id"].as_i64().ok_or("space_records_update 需要 id（整數）")?;
                crate::v13::records_update(
                    &self.home, rel,
                    args["table"].as_str().unwrap_or(""),
                    id,
                    args.get("record").unwrap_or(&json!({})),
                )
            }
            "space_records_delete" => {
                let rel = args["path"].as_str().unwrap_or("");
                self.agent_space_gate(rel, true, background)?;
                let id = args["id"].as_i64().ok_or("space_records_delete 需要 id（整數）")?;
                crate::v13::records_delete(
                    &self.home, rel,
                    args["table"].as_str().unwrap_or(""),
                    id,
                )
            }
            "space_actions_list" => {
                let rel = args["path"].as_str().unwrap_or("");
                self.agent_space_gate(rel, false, background)?;
                let manifest = crate::v13::load_manifest(&self.home, rel)?
                    .ok_or_else(|| format!("space「{}」尚無資料層", rel))?;
                Ok(json!({"ok": true, "path": rel, "actions": manifest["actions"]}))
            }
            "space_actions_invoke" => {
                let rel = args["path"].as_str().unwrap_or("");
                let action = args["action"].as_str().unwrap_or("");
                let manifest = crate::v13::load_manifest(&self.home, rel)?
                    .ok_or_else(|| format!("space「{}」尚無資料層", rel))?;
                let write = crate::v13::action_is_write(&manifest, action)?;
                self.agent_space_gate(rel, write, background)?;
                let params = args.get("params").cloned().unwrap_or(json!({}));
                let mut v = crate::v13::invoke_action(&self.home, rel, action, &params)?;
                v["ok"] = json!(true);
                Ok(v)
            }
            other => Err(format!(
                "未知工具「{}」：可用 schedule_*/memory_*/goal_*/tracking_*/subagent_spawn/feed_*/ideas_*/web_*/card_*/document_create/workflow_*/image_generate/podcast_create/desktop_screenshot/clipboard_get/clipboard_set/window_list/booking_track/goal_log_edit/db_create/db_list/db_schema/db_query/db_execute/space_create/space_data_define/space_records_list/space_records_query/space_records_create/space_records_update/space_records_delete/space_actions_list/space_actions_invoke",
                other
            )),
        }
    }

    // ---------- v12 agent 工具 ----------
    pub(super) fn v12_agent_tool(
        self: &Arc<Self>,
        tool: &str,
        args: &Value,
        chat_id: &str,
        background: bool,
    ) -> Result<Value, String> {
        match tool {
            "workflow_create" => {
                let mut body = args.clone();
                if body["steps"].is_array() {
                    // 補 step id（agent 可省略，依序 s1..sn）
                    let steps = body["steps"].as_array_mut().unwrap();
                    for (i, step) in steps.iter_mut().enumerate() {
                        if step["id"].as_str().unwrap_or("").is_empty() {
                            step["id"] = json!(format!("s{}", i + 1));
                        }
                        if step["name"].as_str().unwrap_or("").is_empty() {
                            step["name"] = step["id"].clone();
                        }
                        if step["kind"].as_str().unwrap_or("").is_empty() {
                            step["kind"] = json!("prompt");
                        }
                    }
                }
                let v = self.workflow_save(&body)?;
                Ok(json!({"ok": true, "workflow": v["workflow"],
                    "message": "workflow 已建立，用 workflow_run 執行"}))
            }
            "workflow_list" => {
                let store = crate::v12::load_workflows(&self.home);
                Ok(json!({"ok": true,
                    "workflows": store.defs.iter().map(|d| json!({
                        "id": d.id, "name": d.name, "description": d.description,
                        "steps": d.steps.len(),
                    })).collect::<Vec<_>>(),
                    "recentRuns": store.runs.iter().take(10).map(|r| json!({
                        "id": r.id, "name": r.name, "status": r.status,
                        "startedAt": r.started_at,
                    })).collect::<Vec<_>>(),
                }))
            }
            "workflow_run" => {
                let id = args["id"].as_str().unwrap_or("");
                if id.is_empty() {
                    return Err("workflow_run 需要 id（先 workflow_list 查）".into());
                }
                let run_id = self.workflow_run_start(id, chat_id)?;
                Ok(json!({"ok": true, "runId": run_id,
                    "message": "workflow 已在背景執行，完成會 handoff 回對話；不要假裝已完成"}))
            }
            "workflow_status" => {
                let run_id = args["runId"].as_str().unwrap_or("");
                let store = crate::v12::load_workflows(&self.home);
                let run = if run_id.is_empty() {
                    store.runs.first()
                } else {
                    store.runs.iter().find(|r| r.id == run_id)
                };
                match run {
                    Some(r) => Ok(json!({"ok": true, "run": r})),
                    None => Err("找不到 workflow 執行紀錄".into()),
                }
            }
            "image_generate" => {
                self.media_image_generate(
                    args["prompt"].as_str().unwrap_or(""),
                    args["size"].as_str().unwrap_or(""),
                    chat_id,
                )
            }
            "podcast_create" => {
                self.podcast_create(
                    args["title"].as_str().unwrap_or("Podcast"),
                    args["script"].as_str().unwrap_or(""),
                )
            }
            "desktop_screenshot" => {
                if background {
                    return Err("背景任務不能截桌面（隱私），已阻擋".into());
                }
                let answer = self.ask_help(chat_id, "核准桌面截圖？",
                    "agent 想截取你的桌面畫面存進 Library 並查看。畫面可能含敏感資訊。", None);
                if answer != "allow" {
                    return Err("使用者未核准桌面截圖".into());
                }
                let mut v = self.desktop_screenshot()?;
                if let Some(rel) = v["path"].as_str().map(|x| x.to_string()) {
                    if let Ok(bytes) = fs::read(self.home.join(&rel)) {
                        if bytes.len() <= 4 * 1024 * 1024 {
                            v["image"] = json!({"type":"image",
                                "data": browser::base64_encode(&bytes),
                                "mimeType":"image/png"});
                        }
                    }
                }
                Ok(v)
            }
            "clipboard_get" => {
                if background {
                    return Err("背景任務不能讀剪貼簿（可能含憑證），已阻擋".into());
                }
                let answer = self.ask_help(chat_id, "核准讀取剪貼簿？",
                    "agent 想讀取你目前的剪貼簿內容。", None);
                if answer != "allow" {
                    return Err("使用者未核准讀剪貼簿".into());
                }
                let (cmd, cmd_args) = crate::v12::clipboard_get_command()
                    .ok_or("找不到剪貼簿工具（Linux 需 xclip/xsel/wl-paste）")?;
                let text = crate::v12::run_capture(&cmd, &cmd_args, None)?;
                Ok(json!({"ok": true, "text": text.chars().take(10000).collect::<String>()}))
            }
            "clipboard_set" => {
                let text = args["text"].as_str().unwrap_or("");
                if text.is_empty() {
                    return Err("clipboard_set 需要 text".into());
                }
                if background {
                    return Err("背景任務不能寫剪貼簿，已阻擋".into());
                }
                let answer = self.ask_help(chat_id, "核准寫入剪貼簿？",
                    &format!("agent 想把以下內容寫進剪貼簿：\n{}", text.chars().take(300).collect::<String>()), None);
                if answer != "allow" {
                    return Err("使用者未核准寫剪貼簿".into());
                }
                let (cmd, cmd_args) = crate::v12::clipboard_set_command()
                    .ok_or("找不到剪貼簿工具（Linux 需 xclip/xsel/wl-copy）")?;
                crate::v12::run_capture(&cmd, &cmd_args, Some(text))?;
                Ok(json!({"ok": true, "message": "已寫入剪貼簿"}))
            }
            "window_list" => {
                let (cmd, cmd_args) = crate::v12::window_list_command()
                    .ok_or("找不到視窗列舉工具（Linux 需 wmctrl/xdotool）")?;
                let out = crate::v12::run_capture(&cmd, &cmd_args, None)?;
                Ok(json!({"ok": true, "windows": out.lines()
                    .map(|l| l.trim().to_string()).filter(|l| !l.is_empty())
                    .collect::<Vec<_>>()}))
            }
            "booking_track" => {
                let title = args["title"].as_str().unwrap_or("").trim().to_string();
                if title.is_empty() {
                    return Err("booking_track 需要 title（訂單名稱）".into());
                }
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                let item = Tracking {
                    id: util::new_id("track"),
                    title: title.clone(),
                    detail: format!(
                        "訂單追蹤：{}{}{}",
                        args["merchant"].as_str().map(|m| format!("商家 {}；", m)).unwrap_or_default(),
                        args["detail"].as_str().unwrap_or(""),
                        args["confirmation"].as_str()
                            .map(|c| format!("；確認資訊 {}", c)).unwrap_or_default(),
                    ),
                    status: "active".into(),
                    due_at: args["dueAt"].as_i64(),
                    created_at: util::now_ms(),
                    chat_id: chat_id.to_string(),
                    logs: vec![json!({"ts": util::now_ms(), "text": "訂單建立追蹤"})],
                    ..Default::default()
                };
                store.db.tracking.insert(0, item.clone());
                store.log_activity("tracking", &format!("訂單追蹤「{}」", title));
                store.save();
                Ok(json!({"ok": true, "tracking": item.to_json(util::now_ms()),
                    "message": format!("已建立訂單追蹤「{}」，到期會提醒", title)}))
            }
            "goal_log_edit" => {
                let goal_id = args["goalId"].as_str().unwrap_or("");
                let index = args["index"].as_u64().ok_or("goal_log_edit 需要 index")? as usize;
                let mut store = self.store.lock().unwrap_or_else(|e| e.into_inner());
                let goal = store.db.goals.iter_mut().find(|g| g.id == goal_id)
                    .ok_or("找不到目標（先 goal_list 查）")?;
                if index >= goal.logs.len() {
                    return Err("日誌索引超出範圍".into());
                }
                if args["delete"].as_bool() == Some(true) {
                    goal.logs.remove(index);
                } else if let Some(text) = args["text"].as_str() {
                    goal.logs[index]["text"] = json!(text);
                    goal.logs[index]["editedAt"] = json!(util::now_ms());
                } else {
                    return Err("goal_log_edit 需要 text 或 delete=true".into());
                }
                store.save();
                Ok(json!({"ok": true, "message": "目標日誌已更新"}))
            }
            other => self.v13_agent_tool(other, args, chat_id, background),
        }
    }

}
