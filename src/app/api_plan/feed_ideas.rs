//! Phase5：自 api_plan.rs 逐字搬移（行為不變）。
#[allow(unused_imports)]
use crate::app::*;
use crate::app::api::{api_err, api_ok, api_page_of, ApiCtx};

/// Phase3 深度攤平：Ideas 背景產生（原 closure 本體逐字搬移）。
fn ideas_generate_bg(app: Arc<App>) {
    let prompt = {
        let store = app.store.lock_recover();
        let fake = Schedule { category: "ideas".into(), ..Default::default() };
        store.augment_proactive_prompt(&fake,
            "[MEOWSE_IDEAS] 依 MEMORY.md、目標與近期對話，提出 3 個值得做的想法，每行一個，格式：標題｜一句說明。不要重複已略過主題，沒有依據就誠實說沒有。")
    };
    let result = app.run_oneshot(&prompt, "fast");
    let mut added = 0usize;
    let mut fail_msg = String::new();
    match result {
        Ok((text, _)) => {
            let mut store = app.store.lock_recover();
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
}
impl App {
    /// feed（Phase2 自 handle_api 抽出，arm 本體逐字搬移）
    pub(crate) fn api_feed(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        if let Some(r) = self.api_feed_a(ctx) { return Some(r); }
        if let Some(r) = self.api_feed_b(ctx) { return Some(r); }
        if let Some(r) = self.api_feed_c(ctx) { return Some(r); }
        None
    }

    /// Phase5：api_feed 分組 1/3（arm 逐字搬移，順序不變）
    fn api_feed_a(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        match (ctx.req.method.as_str(), ctx.seg) {
            ("POST", ["api", "feed", "generate"]) => self.api_feed_a_arm1(ctx),
            _ => None,
        }
    }

    /// Phase5：api_feed_a arm 抽出（本體逐字搬移）
    fn api_feed_a_arm1(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let body = &ctx.body;
        let ok = api_ok;
        Some({
                // 背景產生一則 Feed（真跑 agent；DEMO 模式為 echo 並在標題標示）
                let (brief, taste, topics, taste_raw) = { let store=self.store.lock_recover();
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
                effects::spawn_thread(move || {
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
                        let mut store = app.store.lock_recover();
                        let why = feed_why(&brief, &topics, &taste_raw, "手動 Generate");
                        store.db.feed.insert(0, FeedItem {
                            id: util::new_id("feed"), title, body: body_text,
                            source: "manual-generate".into(), ts: util::now_ms(),
                            category:"Feed".into(), kicker:"今日".into(), why,
                            citation_note, ..Default::default()
                        });
                        // v0.12 Feed 內 idea 帖：有 open idea 時混入一則可一鍵執行
                        if let Some(idea) = store.db.ideas.iter()
                            .find(|i| i.status == "open").cloned()
                            .filter(|idea| !store.db.feed.iter().any(|f| f.idea_id == idea.id)) {
                                let why = if idea.rationale.is_empty() {
                                    "依你的記憶與目標策展，可一鍵執行".into()
                                } else { idea.rationale.clone() };
                                store.db.feed.insert(0, FeedItem {
                                    id: util::new_id("feed"),
                                    title: format!("💡 {}", idea.title),
                                    body: idea.body.clone(),
                                    source: "idea-post".into(), ts: util::now_ms(),
                                    category: "Idea".into(), kicker: "想法".into(),
                                    why,
                                    idea_id: idea.id.clone(), ..Default::default()
                                });
                        }
                        store.save();
                    }
                    app.broadcast("*", json!({"type":"inbox"}));
                    app.broadcast("*", json!({"type":"notify",
                        "message": if failed { "Feed 產生失敗（見 Feed 帖說明）" } else { "Feed 已產生新的一則" },
                        "level": if failed { "error" } else { "info" }}));
                });
                ok(json!({"ok": true, "message": "已在背景產生 Feed，完成後會通知"}))
            })
    }

    /// Phase5：api_feed 分組 2/3（arm 逐字搬移，順序不變）
    fn api_feed_b(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let req = ctx.req;
        let body = &ctx.body;
        let err = api_err;
        let ok = api_ok;
        let page_of = api_page_of;
        match (ctx.req.method.as_str(), ctx.seg) {
            ("GET", ["api", "feed"]) => Some({
                let store = self.store.lock_recover();
                match page_of(req, store.db.feed.len()) {
                    Some((a, b, limit)) => ok(json!({"items": store.db.feed[a..b],
                        "total": store.db.feed.len(), "offset": a, "limit": limit})),
                    None => ok(serde_json::to_value(&store.db.feed).unwrap()),
                }
            }),
            ("POST", ["api", "feed"]) => Some({
                let mut store = self.store.lock_recover();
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
            }),
            ("DELETE", ["api", "feed", id]) => Some({
                // v0.7 刪除記 taste（delete 少寫類似）
                let mut store = self.store.lock_recover();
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
            }),
            ("POST", ["api", "feed", id, "discuss"]) => Some({
                // v0.7 Discuss 記 taste（discuss 多寫類似）；UI 開討論對話前呼叫
                let mut store = self.store.lock_recover();
                match store.db.feed.iter().find(|f| &f.id == id).map(|f| f.title.clone()) {
                    Some(t) => { store.record_taste("discuss", &t); store.save();
                        ok(json!({"ok":true,"tasteRecorded":"discuss"})) }
                    None => err("找不到 Feed 帖"),
                }
            }),
            _ => None,
        }
    }

    /// Phase5：api_feed 分組 3/3（arm 逐字搬移，順序不變）
    fn api_feed_c(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let body = &ctx.body;
        let err = api_err;
        let ok = api_ok;
        match (ctx.req.method.as_str(), ctx.seg) {
            ("PATCH", ["api", "feed", id]) => Some({
                let mut store = self.store.lock_recover();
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
            }),
            _ => None,
        }
    }

    /// ideas（Phase2 自 handle_api 抽出，arm 本體逐字搬移）
    pub(crate) fn api_ideas(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        if let Some(r) = self.api_ideas_a(ctx) { return Some(r); }
        if let Some(r) = self.api_ideas_b(ctx) { return Some(r); }
        None
    }

    /// Phase5：api_ideas 分組 1/2（arm 逐字搬移，順序不變）
    fn api_ideas_a(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let req = ctx.req;
        let body = &ctx.body;
        let err = api_err;
        let ok = api_ok;
        let page_of = api_page_of;
        match (ctx.req.method.as_str(), ctx.seg) {
            ("GET", ["api", "ideas"]) => Some({
                let store = self.store.lock_recover();
                match page_of(req, store.db.ideas.len()) {
                    Some((a, b, limit)) => ok(json!({"items": store.db.ideas[a..b],
                        "total": store.db.ideas.len(), "offset": a, "limit": limit})),
                    None => ok(serde_json::to_value(&store.db.ideas).unwrap()),
                }
            }),
            ("POST", ["api", "ideas"]) => Some({
                let mut store = self.store.lock_recover();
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
            }),
            ("PATCH", ["api", "ideas", id]) => Some({
                let mut store = self.store.lock_recover();
                if let Some(i) = store.db.ideas.iter_mut().find(|i| &i.id == id) {
                    if let Some(s) = body["status"].as_str() { i.status = s.into();
                        if s=="skipped" { let t=i.title.clone(); store.db.taste.insert(0,json!({"ts":util::now_ms(),"kind":"idea-skip","title":t})); } }
                    store.save();
                    ok(json!({"ok":true}))
                } else { err("找不到 idea") }
            }),
            ("DELETE", ["api", "ideas", id]) => Some({
                let mut store = self.store.lock_recover();
                store.db.ideas.retain(|i| &i.id != id);
                store.save();
                ok(json!({"ok":true}))
            }),
            _ => None,
        }
    }

    /// Phase5：api_ideas 分組 2/2（arm 逐字搬移，順序不變）
    fn api_ideas_b(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let err = api_err;
        let ok = api_ok;
        match (ctx.req.method.as_str(), ctx.seg) {
            ("POST", ["api", "ideas", id, "run"]) => Some({
                let idea = {
                    let mut store = self.store.lock_recover();
                    let found = store.db.ideas.iter_mut().find(|i| &i.id == id).map(|i| {
                        i.status = "done".into();
                        (i.title.clone(), i.body.clone())
                    });
                    store.save();
                    found
                };
                let Some((title, body_text)) = idea else { return Some(err("找不到 idea")); };
                let task = format!("執行這個想法：{}\n\n{}", title, body_text);
                match self.spawn_subagent(task, String::new()) {
                    Ok(sid) => {
                        let card = json!({"type":"subagent","id":sid,"status":"running"});
                        ok(json!({"ok":true,"subagentId":sid,"card":card}))
                    }
                    Err(e) => err(&e),
                }
            }),
            ("POST", ["api", "ideas", "generate"]) => Some({
                let app = self.clone();
                effects::spawn_thread(move || ideas_generate_bg(app));
                ok(json!({"ok":true,"message":"已在背景產生 Ideas"}))
            }),
            _ => None,
        }
    }

    /// inbox / subagents（Phase2 自 handle_api 抽出，arm 本體逐字搬移）
    pub(crate) fn api_inbox_subagents(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let req = ctx.req;
        let body = &ctx.body;
        let err = api_err;
        let ok = api_ok;
        let page_of = api_page_of;
        match (ctx.req.method.as_str(), ctx.seg) {
            ("POST", ["api", "inbox", "read-all"]) => Some({
                let mut store = self.store.lock_recover();
                let unread = store.mark_inbox_read(None);
                store.save();
                self.broadcast("*", json!({"type":"inbox"}));
                ok(json!({"ok": true, "unread": unread}))
            }),
            ("GET", ["api", "inbox"]) => Some({
                let store = self.store.lock_recover();
                match page_of(req, store.db.inbox.len()) {
                    Some((a, b, limit)) => ok(json!({"items": store.db.inbox[a..b],
                        "total": store.db.inbox.len(), "offset": a, "limit": limit})),
                    None => ok(serde_json::to_value(&store.db.inbox).unwrap()),
                }
            }),
            ("PATCH", ["api", "inbox", id]) => Some({
                let mut store = self.store.lock_recover();
                if let Some(i) = store.db.inbox.iter_mut().find(|i| &i.id == id) {
                    if let Some(r) = body["read"].as_bool() { i.read = r; }
                    store.save();
                    ok(json!({"ok":true}))
                } else { err("找不到 inbox 項目") }
            }),
            ("DELETE", ["api", "inbox", id]) => Some({
                let mut store = self.store.lock_recover();
                store.db.inbox.retain(|i| &i.id != id);
                store.save();
                ok(json!({"ok":true}))
            }),
            // ---------- 子代理 ----------
            ("GET", ["api", "subagents"]) => Some({
                ok(serde_json::to_value(&self.store.lock_recover().db.subagents).unwrap())
            }),
            ("POST", ["api", "subagents"]) => Some({
                let task = body["task"].as_str().unwrap_or("").trim().to_string();
                if task.is_empty() {
                    return Some( err("任務不可為空"));
                }
                match self.spawn_subagent_ctx(task.clone(),
                    body["chatId"].as_str().unwrap_or("").into(),
                    body["context"].as_str().unwrap_or("").into()) {
                    Ok(sid) => ok(json!({"ok":true,"id":sid,"subagentId":sid,
                        "card":{"type":"subagent","id":sid,"task":task,"status":"running"}})),
                    Err(e) => err(&e),
                }
            }),
            ("POST", ["api", "subagents", id, "stop"]) => Some({
                let v = self.stop_subagent(id);
                if v["ok"].as_bool() == Some(true) { ok(v) } else { err("找不到子代理") }
            }),
            _ => None,
        }
    }
}
