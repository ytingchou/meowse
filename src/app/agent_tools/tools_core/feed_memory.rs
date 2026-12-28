//! Phase5：自 tools_core.rs 逐字搬移（行為不變）。
#[allow(unused_imports)]
use crate::app::*;
use super::{push_card_msg, tool_result, ToolCtx};

impl App {
    /// meowse_feed_* / meowse_ideas_* 工具（Phase2 自 agent_tool 抽出，arm 本體逐字搬移）
    pub(super) fn tool_feed_ideas(self: &Arc<Self>, ctx: &ToolCtx) -> Result<Option<Value>, String> {
        if let Some(v) = self.tool_feed_ideas_a(ctx)? { return Ok(Some(v)); }
        if let Some(v) = self.tool_feed_ideas_b(ctx)? { return Ok(Some(v)); }
        Ok(None)
    }

    /// Phase5：tool_feed_ideas 分組 1/2（arm 逐字搬移，順序不變）
    fn tool_feed_ideas_a(self: &Arc<Self>, ctx: &ToolCtx) -> Result<Option<Value>, String> {
        let args = &ctx.args;
        match ctx.tool {
            "feed_prompt_get" => tool_result({
                let store = self.store.lock_recover();
                Ok(json!({"ok":true,"feedPrompt":store.db.config.feed_prompt,
                          "proactiveTopics":store.db.config.proactive_topics,
                          "taste":store.db.taste.iter().take(10).cloned().collect::<Vec<_>>(),
                          "tasteProfile":store.taste_profile_summary(),
                          "tasteProfilePath":"memory/TASTE.md",
                          "message":"這是目前 Feed brief 與品味摘要（Love/討論/刪除累積，見 memory/TASTE.md）；改口味用 meowse_feed_prompt_set 保留其他部分只改相關段落"}))
            }),
            "feed_prompt_set" => tool_result({
                let prompt = args["prompt"].as_str()
                    .or_else(|| args["feedPrompt"].as_str())
                    .or_else(|| args["brief"].as_str())
                    .unwrap_or("").trim().to_string();
                if prompt.is_empty() { return Err("meowse_feed_prompt_set 需要 prompt（新 brief 全文）".into()); }
                let mut store = self.store.lock_recover();
                let old = store.db.config.feed_prompt.clone();
                store.db.config.feed_prompt = prompt.clone();
                store.log_activity("feed", "agent 更新 Feed brief");
                store.save();
                Ok(json!({"ok":true,"feedPrompt":prompt,"previous":old,
                          "message":"Feed brief 已更新，之後產生帖子依新 brief（少寫/多寫主題已生效）"}))
            }),
            "feed_unit_create" => tool_result({
                let title = args["title"].as_str().unwrap_or("").trim().to_string();
                let body_text = args["body"].as_str().unwrap_or("").trim().to_string();
                if title.is_empty() || body_text.is_empty() {
                    return Err("meowse_feed_unit_create 需要 title 與 body".into());
                }
                let mut store = self.store.lock_recover();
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
            }),
            _ => Ok(None),
        }
    }

    /// Phase5：tool_feed_ideas 分組 2/2（arm 逐字搬移，順序不變）
    fn tool_feed_ideas_b(self: &Arc<Self>, ctx: &ToolCtx) -> Result<Option<Value>, String> {
        let args = &ctx.args;
        match ctx.tool {
            "ideas_list" => tool_result({
                let store = self.store.lock_recover();
                let filter = args["status"].as_str().unwrap_or("");
                let ideas: Vec<Value> = store.db.ideas.iter()
                    .filter(|i| filter.is_empty() || i.status == filter)
                    .map(|i| serde_json::to_value(i).unwrap()).collect();
                Ok(json!({"ok":true,"ideas":ideas,
                          "message":format!("共 {} 張 Ideas 卡", ideas.len())}))
            }),
            "ideas_act" => self.tool_feed_ideas_b_arm1(ctx),
            _ => Ok(None),
        }
    }

    /// Phase5：tool_feed_ideas_b arm 抽出（本體逐字搬移）
    fn tool_feed_ideas_b_arm1(self: &Arc<Self>, ctx: &ToolCtx) -> Result<Option<Value>, String> {
        let args = &ctx.args;
        let chat_id = ctx.chat_id.clone();
        let background = ctx.background;
        tool_result({
                let id = args["id"].as_str().unwrap_or("");
                let action = args["action"].as_str().unwrap_or("");
                if id.is_empty() || !["run", "skip", "done", "open"].contains(&action) {
                    return Err("meowse_ideas_act 需要 id 與 action（run/skip/done/open，先 meowse_ideas_list）".into());
                }
                if action == "run" && background {
                    return Err("背景任務不能執行 idea 派子代理，請在主對話處理".into());
                }
                let (title, body_text) = {
                    let mut store = self.store.lock_recover();
                    let Some(i) = store.db.ideas.iter_mut().find(|i| i.id == id) else {
                        return Err(format!("找不到 idea id「{}」，先用 meowse_ideas_list 確認", id));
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
                        let mut store = self.store.lock_recover();
                        if let Some(i) = store.db.ideas.iter_mut().find(|i| i.id == id) {
                            i.run_subagent_id = sid.clone();
                        }
                        store.save();
                    }
                    return Ok(Some(json!({"ok":true,"subagentId":sid,
                        "card":{"type":"subagent","id":sid,"task":title,"status":"running"},
                        "message":"已派子代理執行此 idea，結果 handoff 回主對話/Inbox"})));
                }
                Ok(json!({"ok":true,"message":format!("idea「{}」已{}", title,
                    match action { "skip" => "略過（已記口味訊號）",
                                   "done" => "標記完成", _ => "重新開啟" })}))
            })
    }


    /// meowse_memory_* / meowse_card_* / meowse_document_create 工具（Phase2 自 agent_tool 抽出，arm 本體逐字搬移）
    pub(super) fn tool_memory_cards(self: &Arc<Self>, ctx: &ToolCtx) -> Result<Option<Value>, String> {
        if let Some(v) = self.tool_memory_cards_a(ctx)? { return Ok(Some(v)); }
        if let Some(v) = self.tool_memory_cards_b(ctx)? { return Ok(Some(v)); }
        if let Some(v) = self.tool_memory_cards_c(ctx)? { return Ok(Some(v)); }
        if let Some(v) = self.tool_memory_cards_d(ctx)? { return Ok(Some(v)); }
        Ok(None)
    }

    /// Phase5：tool_memory_cards 分組 1/4（arm 逐字搬移，順序不變）
    fn tool_memory_cards_a(self: &Arc<Self>, ctx: &ToolCtx) -> Result<Option<Value>, String> {
        let args = &ctx.args;
        let chat_id = ctx.chat_id.clone();
        match ctx.tool {
            "memory_search" => tool_result({
                let q = args["query"].as_str().unwrap_or("").trim();
                if q.is_empty() { return Err("meowse_memory_search 需要 query".into()); }
                let limit = args["limit"].as_u64().unwrap_or(20).min(100) as usize;
                let store = self.store.lock_recover();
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
            }),
            "memory_save" => tool_result({
                let text = args["text"].as_str().unwrap_or("").trim();
                if text.is_empty() { return Err("meowse_memory_save 需要 text".into()); }
                let target = args["target"].as_str().unwrap_or("memory");
                if !["memory", "daily"].contains(&target) {
                    return Err("target 只能是 memory（長期）或 daily（當日筆記）".into());
                }
                let mut store = self.store.lock_recover();
                let source = if chat_id.is_empty() { "對話".to_string() } else { format!("對話 {}", chat_id) };
                let r = store.memory_save_claim(text, target, &source, &chat_id);
                store.log_activity("memory", "agent 存入記憶（meowse_memory_save）");
                store.save();
                Ok(r)
            }),
            _ => Ok(None),
        }
    }

    /// Phase5：tool_memory_cards 分組 2/4（arm 逐字搬移，順序不變）
    fn tool_memory_cards_b(self: &Arc<Self>, ctx: &ToolCtx) -> Result<Option<Value>, String> {
        let args = &ctx.args;
        let chat_id = ctx.chat_id.clone();
        let background = ctx.background;
        match ctx.tool {
            "memory_forget" => tool_result({
                let q = args["query"].as_str().unwrap_or("").trim().to_string();
                if q.is_empty() { return Err("meowse_memory_forget 需要 query（要忘記的關鍵字）".into()); }
                if background {
                    return Err("背景任務不能執行 forget（需要使用者確認），已拒絕".into());
                }
                let matches = self.store.lock_recover().forget_scan(&q);
                if matches.is_empty() {
                    return Ok(Some(json!({"ok":true,"removed":0,"remaining":0,
                                     "message":format!("掃描範圍內找不到「{}」的副本", q)})));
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
                let mut store = self.store.lock_recover();
                let report = store.forget_delete_report(&q);
                store.log_activity("memory", "agent 執行 forget（使用者已確認）");
                store.save();
                Ok(json!({"ok":true,"removed":report["removed"],"remaining":report["remaining"],
                          "residual":report["residual"],"note":report["note"],
                          "message":format!("已刪除 {} 處，擴大範圍重掃剩餘 {} 處",
                              report["removed"], report["remaining"])}))
            }),
            _ => Ok(None),
        }
    }

    /// Phase5：tool_memory_cards 分組 3/4（arm 逐字搬移，順序不變）
    fn tool_memory_cards_c(self: &Arc<Self>, ctx: &ToolCtx) -> Result<Option<Value>, String> {
        let args = &ctx.args;
        let chat_id = ctx.chat_id.clone();
        let tool = ctx.tool;
        let push_card = push_card_msg;
        match ctx.tool {
            "card_widget" | "card_letter" | "card_map" => tool_result({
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
                let mut store = self.store.lock_recover();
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
            }),
            _ => Ok(None),
        }
    }

    /// Phase5：tool_memory_cards 分組 4/4（arm 逐字搬移，順序不變）
    fn tool_memory_cards_d(self: &Arc<Self>, ctx: &ToolCtx) -> Result<Option<Value>, String> {
        let args = &ctx.args;
        let chat_id = ctx.chat_id.clone();
        let tool = ctx.tool;
        let push_card = push_card_msg;
        match ctx.tool {
            "card_list" | "card_agenda" | "card_options" => tool_result({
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
                let mut store = self.store.lock_recover();
                push_card(&mut store, &chat_id, &text, card.clone());
                store.log_activity("card", &format!("agent 出{}卡「{}」", kind, title));
                store.save();
                drop(store);
                self.broadcast(&chat_id, json!({"type":"reload","chatId":chat_id}));
                Ok(json!({"ok":true,"card":card,
                          "message": if kind == "options" {
                              "選項卡已顯示；使用者一鍵選擇後回覆會以新訊息送回你，不要假裝已選".into()
                          } else { format!("{}卡已顯示在對話", kind) }}))
            }),
            "document_create" => tool_result(self.document_create_tool(&args, &chat_id)),
            "memory_explain" => tool_result({
                let q = args["query"].as_str().unwrap_or("").trim();
                let store = self.store.lock_recover();
                let claims = store.claim_explain(q);
                Ok(json!({"ok":true,"claims":claims,
                          "message": if claims.is_empty() {
                              "查不到 claim 出處（舊記憶可能未建 claim）；不要捏造來源".into()
                          } else { format!("找到 {} 筆 claim（含來源對話/日期/取代鏈）", claims.len()) }}))
            }),
            "memory_correct" => tool_result({
                let claim_id = args["claimId"].as_str().unwrap_or("").trim().to_string();
                let text = args["text"].as_str().unwrap_or("").trim().to_string();
                if claim_id.is_empty() || text.is_empty() {
                    return Err("meowse_memory_correct 需要 claimId 與 text（先 meowse_memory_explain 查 id）".into());
                }
                let mut store = self.store.lock_recover();
                let source = if chat_id.is_empty() { "對話".to_string() }
                    else { format!("對話 {}", chat_id) };
                let r = store.claim_correct(&claim_id, &text, &source, &chat_id)?;
                store.log_activity("memory", "agent 糾正記憶 claim");
                store.save();
                Ok(r)
            }),
            _ => Ok(None),
        }
    }

}
