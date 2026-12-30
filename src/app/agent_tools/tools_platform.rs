// Phase3 拆分：自 src/app/agent_tools.rs 機械搬移，行為不變。
#[allow(unused_imports)]
use super::*;


impl App {

    /// meowse_* / meowse_web_* 工具（Phase2 自 agent_tool 抽出，arm 本體逐字搬移）
    pub(super) fn tool_meowse(self: &Arc<Self>, ctx: &ToolCtx) -> Result<Option<Value>, String> {
        if let Some(v) = self.tool_meowse_a(ctx)? { return Ok(Some(v)); }
        if let Some(v) = self.tool_meowse_b(ctx)? { return Ok(Some(v)); }
        if let Some(v) = self.tool_meowse_c(ctx)? { return Ok(Some(v)); }
        Ok(None)
    }

    /// Phase5：tool_meowse 分組 1/3（arm 逐字搬移，順序不變）
    fn tool_meowse_a(self: &Arc<Self>, ctx: &ToolCtx) -> Result<Option<Value>, String> {
        let args = &ctx.args;
        let chat_id = ctx.chat_id.clone();
        let push_card = push_card_msg;
        match ctx.tool {
            "meowse_avatar_get" => tool_result({
                let store = self.store.lock_recover();
                Ok(json!({"ok": true, "avatar": store.db.config.avatar,
                    "message": "目前 avatar 設定如上；可改 color/bg/accessory/expression，或 reset 還原預設"}))
            }),
            "meowse_avatar_set" => self.tool_meowse_a_arm1(ctx),
            "meowse_skill_reload" => tool_result(Ok(self.reload_skills())),
            "meowse_space_template_list" => tool_result(Ok(json!({"ok": true,
                "templates": Self::space_template_meta()}))),
            "meowse_space_template_create" => tool_result({
                let key = args["template"].as_str().unwrap_or("");
                let v = self.create_space_template(key, args["name"].as_str().unwrap_or(""))?;
                let mut store = self.store.lock_recover();
                push_card(&mut store, &chat_id,
                    &format!("已建立 Space「{}」", v["name"].as_str().unwrap_or(key)),
                    json!({"type": "space", "path": v["path"], "title": v["name"]}));
                store.save();
                drop(store);
                if !chat_id.is_empty() {
                    self.broadcast(&chat_id, json!({"type":"reload","chatId":chat_id}));
                }
                Ok(v)
            }),
            _ => Ok(None),
        }
    }

    /// Phase5：tool_meowse_a arm 抽出（本體逐字搬移）
    fn tool_meowse_a_arm1(self: &Arc<Self>, ctx: &ToolCtx) -> Result<Option<Value>, String> {
        let args = &ctx.args;
        let chat_id = ctx.chat_id.clone();
        let push_card = push_card_msg;
        tool_result({
                let reset = args["reset"].as_bool() == Some(true);
                let mut spec = json!({});
                for k in ["color", "bg", "accessory", "expression"] {
                    if let Some(v) = args.get(k) { spec[k] = v.clone(); }
                }
                let mut store = self.store.lock_recover();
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
                    self.broadcast_identity();
                    Ok(json!({"ok": true, "avatar": merged, "message": "新頭像已套用，介面已即時更新"}))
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
            })
    }

    /// Phase5：tool_meowse 分組 2/3（arm 逐字搬移，順序不變）
    fn tool_meowse_b(self: &Arc<Self>, ctx: &ToolCtx) -> Result<Option<Value>, String> {
        let args = &ctx.args;
        match ctx.tool {
            "meowse_space_customize" => tool_result({
                let path = args["path"].as_str().unwrap_or("");
                if path.is_empty() { return Err("meowse_space_customize 需要 path".into()); }
                self.customize_space(path, args["title"].as_str(),
                    args["subtitle"].as_str(), args["accent"].as_str())
            }),
            "meowse_space_share" => self.tool_meowse_b_arm1(ctx),
            "meowse_network_list" => tool_result({
                let net = self.network_public();
                Ok(json!({"ok": true, "connections": net["connections"],
                    "message": "已連線的助理如上（rule: ask=每次都問我、coordination=協調類自動分享先問、auto=規則內全自動；敏感事項一律先問）"}))
            }),
            _ => Ok(None),
        }
    }

    /// Phase5：tool_meowse_b arm 抽出（本體逐字搬移）
    fn tool_meowse_b_arm1(self: &Arc<Self>, ctx: &ToolCtx) -> Result<Option<Value>, String> {
        let args = &ctx.args;
        let chat_id = ctx.chat_id.clone();
        let push_card = push_card_msg;
        tool_result({
                let path = args["path"].as_str().unwrap_or("");
                let conn_id = args["connectionId"].as_str().unwrap_or("");
                if path.is_empty() || conn_id.is_empty() {
                    return Err("meowse_space_share 需要 path 與 connectionId（先 meowse_network_list 查）".into());
                }
                let exported = self.space_package_export(path,
                    args["includeRecords"].as_bool().unwrap_or(false))?;
                let package = exported["package"].clone();
                let (conn, owner) = {
                    let store = self.store.lock_recover();
                    let c = store.db.connections.iter()
                        .find(|c| c["id"].as_str() == Some(conn_id))
                        .ok_or("找不到連線（先 meowse_network_list 查）")?;
                    (c.clone(), c["ownerName"].as_str().unwrap_or("對方").to_string())
                };
                let label = format!("Space「{}」分享包",
                    package["name"].as_str().unwrap_or(path));
                let pkg_text = json!({"kind": "meowse-share", "label": label,
                    "package": package}).to_string();
                if crate::app::network::auto::send_gate(&conn,
                    "share-package", &pkg_text, false).is_err() {
                    let text = json!({"kind": "meowse-share", "label": label,
                        "package": package}).to_string();
                    let mut store = self.store.lock_recover();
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
                        "message": "這件需要主人確認（自動處理等級/授權範圍/敏感事項）：確認卡已顯示，等主人按「確認傳送」；不要假裝已送出"}))
                } else {
                    self.share_package_network(conn_id, &package, &label, "")
                }
            })
    }

    /// Phase5：tool_meowse 分組 3/3（arm 逐字搬移，順序不變）
    fn tool_meowse_c(self: &Arc<Self>, ctx: &ToolCtx) -> Result<Option<Value>, String> {
        let args = &ctx.args;
        let chat_id = ctx.chat_id.clone();
        let background = ctx.background;
        let push_card = push_card_msg;
        match ctx.tool {
            "meowse_network_send" => tool_result({
                let conn_id = args["connectionId"].as_str().unwrap_or("").to_string();
                let kind = args["kind"].as_str().unwrap_or("message").to_string();
                let text = args["text"].as_str().unwrap_or("").trim().to_string();
                if conn_id.is_empty() || text.is_empty() {
                    return Err("meowse_network_send 需要 connectionId 與 text（先 meowse_network_list 查）".into());
                }
                let (conn, owner) = {
                    let store = self.store.lock_recover();
                    let c = store.db.connections.iter().find(|c| c["id"].as_str() == Some(conn_id.as_str()))
                        .ok_or("找不到連線（先 meowse_network_list 查）")?;
                    (c.clone(), c["ownerName"].as_str().unwrap_or("對方").to_string())
                };
                if crate::app::network::auto::send_gate(&conn, &kind, &text, false).is_err() {
                    let mut store = self.store.lock_recover();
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
                        "message": "這件需要主人確認（自動處理等級/授權範圍/敏感事項）：確認卡已顯示，等主人按「確認傳送」；不要假裝已送出"}))
                } else {
                    self.network_send(&conn_id, &kind, &text, "")
                }
            }),
            "meowse_web_search" | "web_search" => tool_result(self.web_search_tool(&args, &chat_id, background)),
            "meowse_web_fetch" | "web_fetch" => tool_result(self.web_fetch_tool(&args, &chat_id, background)),
            _ => Ok(None),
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
            effects::ensure_dir_all(parent).map_err(|e| e.to_string())?;
        }
        util::atomic_write(&path, &bytes).map_err(|e| e.to_string())?;
        // 落盤後再驗一次（檔案存在/大小與產出一致）
        let on_disk = effects::metadata(&path).map(|m| m.len()).unwrap_or(0);
        if on_disk != bytes.len() as u64 {
            return Err(format!("文件落盤自檢失敗：預期 {} bytes，實際 {}", bytes.len(), on_disk));
        }
        let digest = crate::v09::sha256_hex(&bytes);
        let card = json!({"type": "document", "id": util::new_id("card"),
            "title": doc.title, "format": doc.format, "path": rel,
            "size": bytes.len(), "mimeType": mime, "sha256": digest, "check": check});
        if !chat_id.is_empty() {
            let mut store = self.store.lock_recover();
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
        if let Some(v) = self.tool_db(tool, args, chat_id, background)? { return Ok(v); }
        if let Some(v) = self.tool_space(tool, args, chat_id, background)? { return Ok(v); }
        match tool {
            other => Err(format!(
                "未知工具「{}」：可用 meowse_schedule_*/meowse_memory_*/meowse_goal_*/meowse_tracking_*/meowse_subagent_spawn/meowse_feed_*/meowse_ideas_*/meowse_web_*/meowse_card_*/meowse_document_create/meowse_workflow_*/meowse_image_generate/meowse_podcast_create/meowse_desktop_screenshot/meowse_clipboard_get/meowse_clipboard_set/meowse_window_list/meowse_booking_track/meowse_goal_log_edit/meowse_db_create/meowse_db_list/meowse_db_schema/meowse_db_query/meowse_db_execute/meowse_space_create/meowse_space_data_define/meowse_space_records_list/meowse_space_records_query/meowse_space_records_create/meowse_space_records_update/meowse_space_records_delete/meowse_space_actions_list/meowse_space_actions_invoke",
                other
            )),
        }
    }


    /// meowse_db_* 工具（v13）（Phase2 自 v13_agent_tool 抽出，arm 本體逐字搬移）
    pub(super) fn tool_db(
        self: &Arc<Self>, tool: &str, args: &Value, chat_id: &str, background: bool,
    ) -> Result<Option<Value>, String> {
        if let Some(v) = self.tool_db_a(tool, args, chat_id, background)? { return Ok(Some(v)); }
        if let Some(v) = self.tool_db_b(tool, args, chat_id, background)? { return Ok(Some(v)); }
        Ok(None)
    }

    /// Phase5：tool_db 分組 1/2（arm 逐字搬移，順序不變）
    fn tool_db_a(
        self: &Arc<Self>, tool: &str, args: &Value, chat_id: &str, _background: bool,
    ) -> Result<Option<Value>, String> {
        match tool {
            "db_create" => tool_result({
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
                let mut store = self.store.lock_recover();
                store.log_activity("database", &format!("agent 建立資料庫 {}", name));
                store.save();
                Ok(json!({"ok": true, "database": v,
                    "message": format!("資料庫「{}」已建立於 workspace/databases/{}.db，用 meowse_db_query/meowse_db_execute 操作", name, name)}))
            }),
            "db_list" => tool_result(Ok(json!({"ok": true,
                "databases": crate::v13::list_databases(&self.home)?,
                "sqlite": crate::v13::doctor_json(&self.home)}))),
            "db_schema" => tool_result({
                let name = args["name"].as_str().unwrap_or("");
                let path = crate::v13::db_path(&self.home, name)?;
                let mut v = crate::v13::schema_of(&path)?;
                v["ok"] = json!(true);
                v["name"] = json!(name);
                Ok(v)
            }),
            "db_query" => tool_result({
                let name = args["name"].as_str().unwrap_or("");
                let sql = args["sql"].as_str().unwrap_or("");
                let params = args.get("params").cloned().unwrap_or(json!([]));
                let limit = args["limit"].as_u64().unwrap_or(200) as usize;
                let mut v = crate::v13::db_query(&self.home, name, sql, &params, limit)?;
                v["ok"] = json!(true);
                Ok(v)
            }),
            _ => Ok(None),
        }
    }

    /// Phase5：tool_db 分組 2/2（arm 逐字搬移，順序不變）
    fn tool_db_b(
        self: &Arc<Self>, tool: &str, args: &Value, chat_id: &str, background: bool,
    ) -> Result<Option<Value>, String> {
        match tool {
            "db_execute" => tool_result({
                let name = args["name"].as_str().unwrap_or("");
                let sql = args["sql"].as_str().unwrap_or("");
                let params = args.get("params").cloned().unwrap_or(json!([]));
                if crate::v13::is_readonly_sql(sql) {
                    // 唯讀 SQL 不算寫入，直接跑並提示改用 meowse_db_query
                    let mut v = crate::v13::db_query(&self.home, name, sql, &params, 200)?;
                    v["ok"] = json!(true);
                    v["message"] = json!("這是唯讀查詢，已直接執行；下次請用 meowse_db_query");
                    return Ok(Some(v));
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
            }),
            _ => Ok(None),
        }
    }


    /// meowse_space_* 工具（v13）（Phase2 自 v13_agent_tool 抽出，arm 本體逐字搬移）
    pub(super) fn tool_space(
        self: &Arc<Self>, tool: &str, args: &Value, chat_id: &str, background: bool,
    ) -> Result<Option<Value>, String> {
        if let Some(v) = self.tool_space_a(tool, args, chat_id, background)? { return Ok(Some(v)); }
        if let Some(v) = self.tool_space_b(tool, args, chat_id, background)? { return Ok(Some(v)); }
        if let Some(v) = self.tool_space_c(tool, args, chat_id, background)? { return Ok(Some(v)); }
        Ok(None)
    }

    /// Phase5：tool_space 分組 1/3（arm 逐字搬移，順序不變）
    fn tool_space_a(
        self: &Arc<Self>, tool: &str, args: &Value, chat_id: &str, background: bool,
    ) -> Result<Option<Value>, String> {
        match tool {
            "space_create" => tool_result({
                let name = args["name"].as_str().unwrap_or("");
                if !crate::v13::valid_db_name(name) {
                    return Err("meowse_space_create 需要 name（英數、-、_，作為檔名 workspace/spaces/<name>.html）".into());
                }
                let rel = format!("workspace/spaces/{}.html", name);
                let path = self.home.join(&rel);
                if effects::path_exists(&(path)) {
                    return Err(format!("space「{}」已存在，不覆寫（改用別的名字或 meowse_space_data_define 加資料層）", rel));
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
                    effects::ensure_dir_all(parent).map_err(|e| e.to_string())?;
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
                let mut store = self.store.lock_recover();
                store.log_activity("space", &format!("agent 建立 space {}", rel));
                store.save();
                Ok(json!({"ok": true, "path": rel, "data": data_info,
                    "message": format!("Space 已建立於 {}，在 Library > Spaces 開啟", rel)}))
            }),
            "space_data_define" => tool_result({
                let rel = args["path"].as_str().unwrap_or("");
                self.agent_space_gate(rel, true, background)?;
                let manifest = args.get("manifest").cloned().unwrap_or(json!({}));
                let mut v = crate::v13::apply_space_data(&self.home, rel, &manifest)?;
                v["ok"] = json!(true);
                v["message"] = json!("資料層已套用（建表完成，頁面可用 space-action bridge 呼叫 actions）");
                Ok(v)
            }),
            "space_records_list" => tool_result({
                let rel = args["path"].as_str().unwrap_or("");
                self.agent_space_gate(rel, false, background)?;
                let mut v = crate::v13::space_data_info(&self.home, rel)?;
                v["ok"] = json!(true);
                Ok(v)
            }),
            _ => Ok(None),
        }
    }

    /// Phase5：tool_space 分組 2/3（arm 逐字搬移，順序不變）
    fn tool_space_b(
        self: &Arc<Self>, tool: &str, args: &Value, _chat_id: &str, background: bool,
     ) -> Result<Option<Value>, String> {
        match tool {
            "space_records_query" => tool_result({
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
            }),
            "space_records_create" => tool_result({
                let rel = args["path"].as_str().unwrap_or("");
                self.agent_space_gate(rel, true, background)?;
                crate::v13::records_create(
                    &self.home, rel,
                    args["table"].as_str().unwrap_or(""),
                    args.get("record").unwrap_or(&json!({})),
                )
            }),
            "space_records_update" => tool_result({
                let rel = args["path"].as_str().unwrap_or("");
                self.agent_space_gate(rel, true, background)?;
                let id = args["id"].as_i64().ok_or("meowse_space_records_update 需要 id（整數）")?;
                crate::v13::records_update(
                    &self.home, rel,
                    args["table"].as_str().unwrap_or(""),
                    id,
                    args.get("record").unwrap_or(&json!({})),
                )
            }),
            "space_records_delete" => tool_result({
                let rel = args["path"].as_str().unwrap_or("");
                self.agent_space_gate(rel, true, background)?;
                let id = args["id"].as_i64().ok_or("meowse_space_records_delete 需要 id（整數）")?;
                crate::v13::records_delete(
                    &self.home, rel,
                    args["table"].as_str().unwrap_or(""),
                    id,
                )
            }),
            "space_actions_list" => tool_result({
                let rel = args["path"].as_str().unwrap_or("");
                self.agent_space_gate(rel, false, background)?;
                let manifest = crate::v13::load_manifest(&self.home, rel)?
                    .ok_or_else(|| format!("space「{}」尚無資料層", rel))?;
                Ok(json!({"ok": true, "path": rel, "actions": manifest["actions"]}))
            }),
            _ => Ok(None),
        }
    }

    /// Phase5：tool_space 分組 3/3（arm 逐字搬移，順序不變）
    fn tool_space_c(
        self: &Arc<Self>, tool: &str, args: &Value, _chat_id: &str, background: bool,
      ) -> Result<Option<Value>, String> {
        match tool {
            "space_actions_invoke" => tool_result({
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
            }),
            _ => Ok(None),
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
        if let Some(v) = self.tool_workflow(tool, args, chat_id, background)? { return Ok(v); }
        if let Some(v) = self.tool_media_desktop(tool, args, chat_id, background)? { return Ok(v); }
        if let Some(v) = self.tool_booking_goal(tool, args, chat_id, background)? { return Ok(v); }
        match tool {
            other => self.v13_agent_tool(other, args, chat_id, background),
        }
    }


    /// meowse_workflow_* 工具（v12）（Phase2 自 v12_agent_tool 抽出，arm 本體逐字搬移）
    pub(super) fn tool_workflow(
        self: &Arc<Self>, tool: &str, args: &Value, chat_id: &str, _background: bool,
    ) -> Result<Option<Value>, String> {
        match tool {
            "workflow_create" => self.tool_workflow_arm1(tool, args, chat_id, _background),
            "workflow_list" => tool_result({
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
            }),
            "workflow_run" => tool_result({
                let id = args["id"].as_str().unwrap_or("");
                if id.is_empty() {
                    return Err("meowse_workflow_run 需要 id（先 meowse_workflow_list 查）".into());
                }
                let run_id = self.workflow_run_start(id, chat_id)?;
                Ok(json!({"ok": true, "runId": run_id,
                    "message": "workflow 已在背景執行，完成會 handoff 回對話；不要假裝已完成"}))
            }),
            "workflow_status" => tool_result({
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
            }),
            _ => Ok(None),
        }
    }

    /// Phase5：tool_workflow arm 抽出（本體逐字搬移）
    fn tool_workflow_arm1(
        self: &Arc<Self>, _tool: &str, args: &Value, _chat_id: &str, _background: bool,
    ) -> Result<Option<Value>, String> {
        tool_result({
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
                    "message": "workflow 已建立，用 meowse_workflow_run 執行"}))
            })
    }


    /// media/desktop/clipboard 工具（v12）（Phase2 自 v12_agent_tool 抽出，arm 本體逐字搬移）
    pub(super) fn tool_media_desktop(
        self: &Arc<Self>, tool: &str, args: &Value, chat_id: &str, background: bool,
    ) -> Result<Option<Value>, String> {
        if let Some(v) = self.tool_media_desktop_a(tool, args, chat_id, background)? { return Ok(Some(v)); }
        if let Some(v) = self.tool_media_desktop_b(tool, args, chat_id, background)? { return Ok(Some(v)); }
        Ok(None)
    }

    /// Phase5：tool_media_desktop 分組 1/2（arm 逐字搬移，順序不變）
    fn tool_media_desktop_a(
        self: &Arc<Self>, tool: &str, args: &Value, chat_id: &str, background: bool,
    ) -> Result<Option<Value>, String> {
        match tool {
            "image_generate" => tool_result({
                self.media_image_generate(
                    args["prompt"].as_str().unwrap_or(""),
                    args["size"].as_str().unwrap_or(""),
                    chat_id,
                )
            }),
            "podcast_create" => tool_result({
                self.podcast_create(
                    args["title"].as_str().unwrap_or("Podcast"),
                    args["script"].as_str().unwrap_or(""),
                )
            }),
            "desktop_screenshot" => self.tool_media_desktop_a_arm1(tool, args, chat_id, background),
            "clipboard_get" => tool_result({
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
            }),
            _ => Ok(None),
        }
    }

    /// Phase5：tool_media_desktop_a arm 抽出（本體逐字搬移）
    fn tool_media_desktop_a_arm1(
        self: &Arc<Self>, _tool: &str, _args: &Value, chat_id: &str, background: bool,
    ) -> Result<Option<Value>, String> {
        tool_result({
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
                    if let Ok(bytes) = effects::read_bytes(self.home.join(&rel)) {
                        if bytes.len() <= 4 * 1024 * 1024 {
                            v["image"] = json!({"type":"image",
                                "data": browser::base64_encode(&bytes),
                                "mimeType":"image/png"});
                        }
                    }
                }
                Ok(v)
            })
    }

    /// Phase5：tool_media_desktop 分組 2/2（arm 逐字搬移，順序不變）
    fn tool_media_desktop_b(
        self: &Arc<Self>, tool: &str, args: &Value, chat_id: &str, background: bool,
    ) -> Result<Option<Value>, String> {
        match tool {
            "clipboard_set" => tool_result({
                let text = args["text"].as_str().unwrap_or("");
                if text.is_empty() {
                    return Err("meowse_clipboard_set 需要 text".into());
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
            }),
            "window_list" => tool_result({
                let (cmd, cmd_args) = crate::v12::window_list_command()
                    .ok_or("找不到視窗列舉工具（Linux 需 wmctrl/xdotool）")?;
                let out = crate::v12::run_capture(&cmd, &cmd_args, None)?;
                Ok(json!({"ok": true, "windows": out.lines()
                    .map(|l| l.trim().to_string()).filter(|l| !l.is_empty())
                    .collect::<Vec<_>>()}))
            }),
            _ => Ok(None),
        }
    }


    /// meowse_booking_track / meowse_goal_log_edit 工具（v12）（Phase2 自 v12_agent_tool 抽出，arm 本體逐字搬移）
    pub(super) fn tool_booking_goal(
        self: &Arc<Self>, tool: &str, args: &Value, chat_id: &str, _background: bool,
    ) -> Result<Option<Value>, String> {
        match tool {
            "booking_track" => tool_result({
                let title = args["title"].as_str().unwrap_or("").trim().to_string();
                if title.is_empty() {
                    return Err("meowse_booking_track 需要 title（訂單名稱）".into());
                }
                let mut store = self.store.lock_recover();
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
            }),
            "goal_log_edit" => tool_result({
                let goal_id = args["goalId"].as_str().unwrap_or("");
                let index = args["index"].as_u64().ok_or("meowse_goal_log_edit 需要 index")? as usize;
                let mut store = self.store.lock_recover();
                let goal = store.db.goals.iter_mut().find(|g| g.id == goal_id)
                    .ok_or("找不到目標（先 meowse_goal_list 查）")?;
                if index >= goal.logs.len() {
                    return Err("日誌索引超出範圍".into());
                }
                if args["delete"].as_bool() == Some(true) {
                    goal.logs.remove(index);
                } else if let Some(text) = args["text"].as_str() {
                    goal.logs[index]["text"] = json!(text);
                    goal.logs[index]["editedAt"] = json!(util::now_ms());
                } else {
                    return Err("meowse_goal_log_edit 需要 text 或 delete=true".into());
                }
                store.save();
                Ok(json!({"ok": true, "message": "目標日誌已更新"}))
            }),
            _ => Ok(None),
        }
    }

}
