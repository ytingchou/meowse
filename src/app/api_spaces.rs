//! app::api_spaces — spaces / trash / memory 路由（Phase2 自 handle_api 按領域抽出）。
//! arm pattern 與本體逐字搬移，僅以 Some(...) 包裝回傳、
//! `return X` 改 `return Some(X)`；未命中回 None 由 handle_api 續派。

#[allow(unused_imports)]
use super::*;
use super::api::{api_err, api_ok, ApiCtx};

impl App {
    /// spaces（第 1 組）（Phase2 自 handle_api 抽出，arm 本體逐字搬移）
    pub(super) fn api_spaces_1(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        if let Some(r) = self.api_spaces_1_a(ctx) { return Some(r); }
        if let Some(r) = self.api_spaces_1_b(ctx) { return Some(r); }
        if let Some(r) = self.api_spaces_1_c(ctx) { return Some(r); }
        None
    }

    /// Phase5：api_spaces_1 分組 1/3（arm 逐字搬移，順序不變）
    fn api_spaces_1_a(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let body = &ctx.body;
        let err = api_err;
        let ok = api_ok;
        match (ctx.req.method.as_str(), ctx.seg) {
            ("GET", ["api", "spaces"]) => Some(ok(json!(self.list_spaces()))),
            ("POST", ["api", "spaces", "open-link"]) => Some({
                // v0.20.1 受限開啟連結：5 分鐘、只准該檔，避免主 token 進
                // HTML/SVG 的 location 被腳本讀走
                let rel = body["path"].as_str().unwrap_or("").to_string();
                let valid = {
                    let store = self.store.lock_recover();
                    store.safe_path_in(&rel, &["workspace/"])
                        .map(|p| p.is_file()).unwrap_or(false)
                };
                if !valid {
                    err("檔案不存在或路徑不合法")
                } else {
                    match crate::v11::random_hex(24) {
                        Ok(ft) => {
                            let exp = util::now_ms() + 5 * 60 * 1000;
                            // v0.24.8 HTML/MD：目錄範圍連結，頁面 URL 本身帶
                            // 目錄路徑，相對圖片/CSS/JS 自然解析到同目錄資源；
                            // 其餘檔案維持單檔連結（範圍空字串）
                            let ext = rel.rsplit('.').next().unwrap_or("").to_lowercase();
                            let dir_scoped = matches!(ext.as_str(), "html" | "htm" | "md" | "markdown");
                            let scope = if dir_scoped {
                                rel.rsplit_once('/').map(|(d, _)| d.to_string()).unwrap_or_default()
                            } else { String::new() };
                            let mut map = self.file_tokens.lock_recover();
                            map.retain(|_, (_, _, e)| *e > util::now_ms());
                            map.insert(ft.clone(), (scope, rel.clone(), exp));
                            let url = if dir_scoped {
                                format!("/api/spaces/preview/{}/{}", ft,
                                    crate::http::url_encode(&rel))
                            } else {
                                format!("/api/spaces/file?path={}&ftoken={}",
                                    crate::http::url_encode(&rel), ft)
                            };
                            ok(json!({"ok": true, "expiresAt": exp, "url": url}))
                        }
                        Err(e) => err(&e),
                    }
                }
            }),
            _ => None,
        }
    }

    /// Phase5：api_spaces_1 分組 2/3（arm 逐字搬移，順序不變）
    fn api_spaces_1_b(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        if ctx.req.method == "GET" && ctx.seg.len() >= 5
            && ctx.seg[..3] == ["api", "spaces", "preview"] {
            return Some(self.api_spaces_preview(ctx));
        }
        match (ctx.req.method.as_str(), ctx.seg) {
            ("GET", ["api", "spaces", "file"]) => self.api_spaces_1_b_arm1(ctx),
            _ => None,
        }
    }

    /// Phase5：api_spaces_1_b arm 抽出（本體逐字搬移）
    fn api_spaces_1_b_arm1(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let req = ctx.req;
        let err = api_err;
        Some({
                let rel = req.query.get("path").cloned().unwrap_or_default();
                if let Err(e) = self.space_gate(&rel, false) { return Some( err(&e)); }
                let store = self.store.lock_recover();
                match store.safe_path(&rel) {
                    Some(p) if p.is_file() => {
                        let data = effects::read_bytes(&p).unwrap_or_default();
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
                            "css" => "text/css; charset=utf-8",
                            "js" | "mjs" => "text/javascript; charset=utf-8",
                            "avif" => "image/avif",
                            "ico" => "image/x-icon",
                            "bmp" => "image/bmp",
                            "woff" => "font/woff",
                            "woff2" => "font/woff2",
                            "ttf" => "font/ttf",
                            "otf" => "font/otf",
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
                        if let Some((start, end)) = req.header("range")
                            .and_then(|range| crate::http::parse_range(range, data.len() as u64))
                        {
                                headers.push((
                                    "Content-Range".into(),
                                    format!("bytes {}-{}/{}", start, end, data.len()),
                                ));
                                return Some( Response::Bytes {
                                    status: 206,
                                    content_type: ct.into(),
                                    body: data[start as usize..=end as usize].to_vec(),
                                    extra_headers: headers,
                                });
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
            })
    }

    /// Phase5：api_spaces_1 分組 3/3（arm 逐字搬移，順序不變）
    fn api_spaces_1_c(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let req = ctx.req;
        let body = &ctx.body;
        let err = api_err;
        let ok = api_ok;
        match (ctx.req.method.as_str(), ctx.seg) {
            ("POST", ["api", "spaces", "pin"]) => Some({
                let path=body["path"].as_str().unwrap_or("").to_string();
                let pinned=body["pinned"].as_bool().unwrap_or(true);
                let mut store=self.store.lock_recover();
                store.db.pinned_files.retain(|x|x!=&path);
                if pinned{ store.db.pinned_files.push(path); }
                store.save(); ok(json!({"ok":true}))
            }),
            ("DELETE", ["api", "spaces", "file"]) => Some({
                // 移入回收桶（30 天概念；還原/永久刪除見 trash 路由）
                let rel=req.query.get("path").cloned().unwrap_or_default();
                if let Err(e) = self.space_gate(&rel, true) { return Some( err(&e)); }
                let store=self.store.lock_recover();
                // 正規化後驗前綴（.. 穿越離開 Library 一律拒）
                let Some(p) = store.safe_path_in(&rel,&["workspace/spaces/","workspace/library/","workspace/uploads/"])
                    .filter(|p| p.is_file()) else { return Some(err("檔案不存在或路徑不合法")); };
                let trash_rel=format!("workspace/.trash/{}-{}",util::now_ms(),p.file_name().unwrap_or_default().to_string_lossy());
                let dest=self.home.join(&trash_rel);
                if let Some(parent)=dest.parent(){ let _=effects::ensure_dir_all(parent); }
                match effects::move_path(&p,&dest){ Ok(())=>{
                    drop(store);
                    let mut store=self.store.lock_recover();
                    let entry=json!({"path":rel,"trashPath":trash_rel,"deletedAt":util::now_ms(),
                        "name":p.file_name().unwrap_or_default().to_string_lossy()});
                    store.db.trash.insert(0,entry);
                    store.db.pinned_files.retain(|x|x!=&rel);
                    store.save(); ok(json!({"ok":true,"trashed":true}))
                } Err(e)=>err(&e.to_string()) }
            }),
            _ => None,
        }
    }

    /// spaces（第 2 組） + trash（Phase2 自 handle_api 抽出，arm 本體逐字搬移）
    pub(super) fn api_spaces_2(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        if let Some(r) = self.api_spaces_2_a(ctx) { return Some(r); }
        if let Some(r) = self.api_spaces_2_b(ctx) { return Some(r); }
        None
    }

    /// Phase5：api_spaces_2 分組 1/2（arm 逐字搬移，順序不變）
    fn api_spaces_2_a(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let req = ctx.req;
        let body = &ctx.body;
        let err = api_err;
        let ok = api_ok;
        match (ctx.req.method.as_str(), ctx.seg) {
            ("GET", ["api", "spaces", "state"]) => Some({
                let rel=req.query.get("path").cloned().unwrap_or_default();
                if let Err(e) = validate_space_state_path(&rel) { return Some( err(&e)); }
                if let Err(e) = self.space_gate(&rel, false) { return Some( err(&e)); }
                let key=rel.replace(['/', '\\'], "_");
                let p=self.home.join(format!("workspace/spaces/.state/{}.json",key));
                let content=effects::read_string(&p).unwrap_or_else(|_|"{}".into());
                ok(json!({"path":rel,"state":serde_json::from_str::<Value>(&content).unwrap_or(json!({}))}))
            }),
            ("PUT", ["api", "spaces", "state"]) | ("POST", ["api", "spaces", "state"]) => Some({
                let rel=body["path"].as_str().unwrap_or("").to_string();
                if rel.is_empty(){ return Some( err("需要 space path")); }
                if let Err(e) = validate_space_state_path(&rel) { return Some( err(&e)); }
                if let Err(e) = self.space_gate(&rel, true) { return Some( err(&e)); }
                let key=rel.replace(['/', '\\'], "_");
                let p=self.home.join(format!("workspace/spaces/.state/{}.json",key));
                let state=body.get("state").cloned().unwrap_or(json!({}));
                match util::atomic_write(&p,state.to_string().as_bytes()){
                    Ok(())=>ok(json!({"ok":true})), Err(e)=>err(&e.to_string()) }
            }),
            ("POST", ["api", "spaces", "file"]) => Some(self.api_space_file_write(ctx)),
            ("GET", ["api", "spaces", "versions"]) => Some({
                let rel=req.query.get("path").cloned().unwrap_or_default();
                let vdir=self.home.join("workspace/.versions").join(rel.replace(['/', '\\'],"_"));
                let mut out=Vec::new();
                if let Ok(rd)=effects::read_dir(&vdir){ for e in rd.flatten(){
                    let vname=e.file_name().to_string_lossy().to_string();
                    if !vname.chars().all(|c|c.is_ascii_digit()){ continue; }
                    out.push(json!({"version":vname,"size":e.metadata().map(|m|m.len()).unwrap_or(0),
                        "hasDb":effects::path_exists(&(vdir.join(format!("{}.data.db",vname)))),
                        "hasManifest":effects::path_exists(&(vdir.join(format!("{}.space.json",vname))))}));
                }}
                out.sort_by(|a,b|b["version"].as_str().cmp(&a["version"].as_str()));
                ok(json!(out))
            }),
            ("POST", ["api", "spaces", "restore"]) => Some({
                let rel=body["path"].as_str().unwrap_or("").to_string();
                let version=body["version"].as_str().unwrap_or("").to_string();
                if version.contains(['/', '\\'])||version.contains(".."){ return Some( err("版本不合法")); }
                let vdir=self.home.join("workspace/.versions").join(rel.replace(['/', '\\'],"_"));
                let store=self.store.lock_recover();
                match store.safe_path_in(&rel,&["workspace/spaces/","workspace/library/"]){ Some(p)=>{
                    drop(store);
                    match self.restore_space_version(&rel,&vdir,&version,&p){
                        Ok(v)=>ok(v), Err(e)=>err(&e) }
                } None=>err("路徑不合法") }
            }),
            ("GET", ["api", "trash"]) => Some(ok(json!(self.store.lock_recover().db.trash))),
            ("POST", ["api", "trash", "restore"]) => Some(self.api_trash_restore(ctx)),
            _ => None,
        }
    }

    /// Phase5：api_spaces_2 分組 2/2（arm 逐字搬移，順序不變）
    fn api_spaces_2_b(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let body = &ctx.body;
        let err = api_err;
        let ok = api_ok;
        match (ctx.req.method.as_str(), ctx.seg) {
            ("POST", ["api", "trash", "purge"]) => Some({
                let trash_path=body["trashPath"].as_str().unwrap_or("").to_string();
                let mut store=self.store.lock_recover();
                // v0.20.1 只刪回收桶清單內、且 canonicalize 後仍在 .trash 的檔案
                let listed=store.db.trash.iter().any(|t|t["trashPath"].as_str()==Some(&trash_path));
                if !listed { return Some( err("回收桶找不到此項目")); }
                let Some(p) = store.safe_path_in(&trash_path,&["workspace/.trash/"])
                    .filter(|p| p.is_file()) else { return Some(err("路徑不合法")); };
                match effects::delete_file(&p) {
                    Ok(()) => {
                        store.db.trash.retain(|t|t["trashPath"].as_str()!=Some(&trash_path));
                        store.save(); ok(json!({"ok":true}))
                    }
                    Err(e)=>err(&e.to_string()),
                }
            }),
            _ => None,
        }
    }

    /// memory / citations / proactive（Phase2 自 handle_api 抽出，arm 本體逐字搬移）
    pub(super) fn api_memory(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        if let Some(r) = self.api_memory_a(ctx) { return Some(r); }
        if let Some(r) = self.api_memory_b(ctx) { return Some(r); }
        if let Some(r) = self.api_memory_c(ctx) { return Some(r); }
        None
    }

    /// Phase5：api_memory 分組 1/3（arm 逐字搬移，順序不變）
    fn api_memory_a(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let req = ctx.req;
        let body = &ctx.body;
        let err = api_err;
        let ok = api_ok;
        match (ctx.req.method.as_str(), ctx.seg) {
            ("GET", ["api", "memory", "files"]) => Some({
                ok(json!(self.store.lock_recover().memory_files()))
            }),
            ("GET", ["api", "memory", "file"]) => Some({
                let rel = req.query.get("path").cloned().unwrap_or_default();
                let store = self.store.lock_recover();
                match store.safe_path_in(&rel, &["MEMORY.md", "SOUL.md", "IDENTITY.md",
                        "USER.md", "AGENTS.md", "memory/"])
                    .filter(|_| rel.ends_with(".md")) {
                    Some(p) => match effects::read_string(&p) {
                        Ok(c) => ok(json!({"path":rel,"content":c})),
                        Err(_) => err("讀不到檔案"),
                    },
                    None => err("路徑不合法"),
                }
            }),
            ("PUT", ["api", "memory", "file"]) => Some({
                let rel = body["path"].as_str().unwrap_or("").to_string();
                let store = self.store.lock_recover();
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
            }),
            ("GET", ["api", "memory", "search"]) => Some({
                let q = req.query.get("q").cloned().unwrap_or_default();
                if q.trim().is_empty() {
                    return Some( ok(json!([])));
                }
                ok(json!({"indexing": self.search_warming.load(std::sync::atomic::Ordering::SeqCst),
                    "results": self.store.lock_recover().memory_search(&q)}))
            }),
            ("GET", ["api", "memory", "claims"]) => Some({
                let q = req.query.get("q").cloned().unwrap_or_default();
                let store = self.store.lock_recover();
                ok(json!({"ok":true,"claims":store.claim_explain(&q)}))
            }),
            ("POST", ["api", "memory", "claims", "correct"]) => Some({
                let claim_id = body["claimId"].as_str().unwrap_or("").to_string();
                let text = body["text"].as_str().unwrap_or("").to_string();
                let mut store = self.store.lock_recover();
                match store.claim_correct(&claim_id, &text, "使用者糾正", "") {
                    Ok(v) => { store.save(); ok(v) }
                    Err(e) => err(&e),
                }
            }),
            _ => None,
        }
    }

    /// Phase5：api_memory 分組 2/3（arm 逐字搬移，順序不變）
    fn api_memory_b(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let body = &ctx.body;
        let err = api_err;
        let ok = api_ok;
        match (ctx.req.method.as_str(), ctx.seg) {
            ("POST", ["api", "memory", "import"]) => Some({
                // v0.8 匯入萃取：原文封存 + 真萃取進 MEMORY.md/people/PROFILE/Goals，
                // 下一則訊息 session 刷新即注入（MEMORY/people INDEX/PROFILE）
                let content=body["content"].as_str().unwrap_or("").trim().to_string();
                if content.is_empty(){ return Some( err("匯入內容不可為空")); }
                let source=body["source"].as_str().unwrap_or("其他 AI").to_string();
                match self.import_memory_extract(&content, &source) {
                    Ok(v) => ok(v),
                    Err(e) => err(&e),
                }
            }),
            ("POST", ["api", "citations"]) => Some({
                // v0.8 citations 存取：把來源附到指定訊息（或對話最後一則助理訊息）
                match self.attach_citations_api(&body) {
                    Ok(v) => ok(v),
                    Err(e) => err(&e),
                }
            }),
            ("POST", ["api", "memory", "forget"]) => Some({
                let q=body["query"].as_str().unwrap_or("").trim().to_string();
                if q.is_empty(){ return Some( err("忘記關鍵字不可為空")); }
                if body["confirm"].as_bool()==Some(true){
                    let mut store=self.store.lock_recover();
                    let report=store.forget_delete_report(&q);
                    store.log_activity("memory","執行 forget"); store.save();
                    let mut v=json!({"ok":true});
                    v["removed"]=report["removed"].clone();
                    v["remaining"]=report["remaining"].clone();
                    v["residual"]=report["residual"].clone();
                    v["note"]=report["note"].clone();
                    ok(v)
                } else {
                    let store=self.store.lock_recover();
                    ok(json!({"ok":true,"matches":store.forget_scan(&q)}))
                }
            }),
            ("GET", ["api", "reminders"]) => Some({
                // v0.24.14 主動提醒狀態（設定頁顯示/查核用，只讀）
                ok(self.store.lock_recover().reminders_json())
            }),
            ("POST", ["api", "reminders", "run"]) => Some({
                // v0.24.14 使用者按「現在檢查」：跳過免打擾/掃描節流，
                // 開關/每日上限/冷卻/逐類開關照樣生效；提醒進主對話附選項卡
                let (run, chat_ids) = {
                    let mut store = self.store.lock_recover();
                    let run = store.generate_reminders(util::now_ms(), true);
                    let chat_ids: Vec<String> = run.sent.iter().map(|r| r.chat_id.clone()).collect();
                    store.save();
                    (run, chat_ids)
                };
                for chat_id in &chat_ids {
                    self.broadcast(chat_id, json!({"type":"reload","chatId":chat_id}));
                }
                ok(json!({"ok":true,
                    "sent": run.sent.iter()
                        .map(|r| serde_json::to_value(r).unwrap_or(json!({})))
                        .collect::<Vec<_>>(),
                    "reason": run.reason}))
            }),
            ("POST", ["api", "proactive", "disable-all"]) => Some({
                // 一鍵全關：主動開關關閉 + 主動類排程全部停用 + 主動提醒關閉
                let mut store = self.store.lock_recover();
                store.db.config.proactive_enabled = false;
                store.db.config.reminder_enabled = false;
                let mut n = 0usize;
                for s in store.db.schedules.iter_mut() {
                    if is_proactive_category(&schedule_category(s)) && s.enabled {
                        s.enabled = false; n += 1;
                    }
                }
                store.log_activity("proactive", &format!("一鍵全關主動功能（停用 {} 個排程）", n));
                store.save();
                ok(json!({"ok":true,"disabled":n}))
            }),
            _ => None,
        }
    }

    /// Phase5：api_memory 分組 3/3（arm 逐字搬移，順序不變）
    fn api_memory_c(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let ok = api_ok;
        match (ctx.req.method.as_str(), ctx.seg) {
            ("POST", ["api", "memory", "claims", "backfill"]) => Some({
                let mut store = self.store.lock_recover();
                let n = store.backfill_claims();
                let total = store.db.claims.len();
                store.save();
                ok(json!({"ok": true, "added": n, "totalClaims": total,
                    "message": format!("claim 出處回填完成：新增 {} 筆，總計 {} 筆（舊事實原始出處未知已誠實標記）", n, total)}))
            }),
            _ => None,
        }
    }
}


impl App {
    /// Phase3 深度攤平：trash restore arm 本體抽出。
    fn api_trash_restore(&self, ctx: &ApiCtx) -> Response {
        let body = &ctx.body;
        let err = api_err;
        let ok = api_ok;
        let trash_path=body["trashPath"].as_str().unwrap_or("").to_string();
        let overwrite=body["overwrite"].as_bool().unwrap_or(false);
        let mut store=self.store.lock_recover();
        let item=store.db.trash.iter().find(|t|t["trashPath"].as_str()==Some(&trash_path)).cloned();
        let Some(it) = item else { return err("回收桶找不到此項目"); };
        let dest_rel=it["path"].as_str().unwrap_or("").to_string();
        let src=store.safe_path_in(&trash_path,&["workspace/.trash/"]);
        let dest=store.safe_path_in(&dest_rel,&["workspace/"]);
        let (Some(src),Some(dest)) = (src,dest) else { return err("路徑不合法"); };
        if effects::path_exists(&(dest)) && !overwrite {
            // v0.20.1 不靜默覆寫：回 needConfirm，UI 確認後帶 overwrite 重送
            return Response::json(409,&json!({"ok":false,"needConfirm":true,
                "error":format!("原位置已有同名檔案「{}」，還原會覆寫它。確認要覆寫嗎？",dest_rel)}));
        }
        if let Some(parent)=dest.parent(){ let _=effects::ensure_dir_all(parent); }
        if effects::path_exists(&(dest)){ let _=effects::delete_file(&dest); }
        match effects::move_path(&src,&dest){ Ok(())=>{
            store.db.trash.retain(|t|t["trashPath"].as_str()!=Some(&trash_path));
            store.save(); ok(json!({"ok":true}))
        } Err(e)=>err(&e.to_string()) }
    }
}

impl App {
    /// Phase3 深度攤平：spaces file 寫入 arm 本體抽出。
    fn api_space_file_write(&self, ctx: &ApiCtx) -> Response {
        let body = &ctx.body;
        let err = api_err;
        let ok = api_ok;
        // 寫入 Library 檔案並留版本快照
        let rel=body["path"].as_str().unwrap_or("").to_string();
        if let Err(e) = self.space_gate(&rel, true) { return err(&e); }
        let store=self.store.lock_recover();
        // 正規化後驗前綴：workspace/library/../../evil.md 拒絕
        let Some(p) = store.safe_path_in(&rel,&["workspace/spaces/","workspace/library/"])
            else { return err("路徑不合法"); };
        if p.is_file(){
            // v0.13 版本快照含 space 資料層（manifest + data.db checkpoint 後複製）
            drop(store);
            if self.snapshot_space(&rel).is_err() {
                // 非 space 檔案（Library 文件）：原版單檔快照
                let vdir=self.home.join("workspace/.versions").join(rel.replace(['/', '\\'],"_"));
                let _=effects::ensure_dir_all(&vdir);
                let _=effects::copy(&p,vdir.join(format!("{}",util::now_ms())));
                Self::prune_versions(&vdir);
            }
            let store=self.store.lock_recover();
            let Some(p)=store.safe_path_in(&rel,&["workspace/spaces/","workspace/library/"])
                else { return err("路徑不合法"); };
            match util::atomic_write(&p,body["content"].as_str().unwrap_or("").as_bytes()){
                Ok(())=>ok(json!({"ok":true})), Err(e)=>err(&e.to_string()) }
        } else {
            match util::atomic_write(&p,body["content"].as_str().unwrap_or("").as_bytes()){
                Ok(())=>ok(json!({"ok":true})), Err(e)=>err(&e.to_string()) }
        }
    }
}
/// v0.24.8 preview 資源副檔名白名單：目錄範圍連結只放行入口檔與
/// 靜態資源，同目錄其他 HTML/MD/文字檔不因相對資源需求而外洩。
const PREVIEW_RESOURCE_EXTS: &[&str] = &[
    "png", "jpg", "jpeg", "gif", "svg", "webp", "avif", "ico", "bmp", "css", "js", "mjs", "json",
    "woff", "woff2", "ttf", "otf", "mp4", "webm", "mov", "mp3", "m4a", "ogg", "wav", "pdf",
];
/// Library（非 Space）HTML 的 CSP：sandbox 取得 opaque origin（腳本
/// 拿不到 Meowse API/token/localStorage），資源只准同目錄相對路徑
/// 與 data/blob；外部圖片經改寫 click-to-load 後才以 https 載入。
/// v0.24.9 connect-src 只放行自己這條受限連結目錄的 path 前綴
/// （wiki 內 fetch 相對 data.json 可用），不是整個同源：fetch
/// Meowse API/外網仍被 CSP 擋，preview 回應的 ACAO 也只給範圍內
/// 靜態資源。Host 不合法/缺席時 fail closed 回 connect-src 'none'。
fn lib_html_csp(host: Option<&str>, ft: &str, norm: &str) -> String {
    let host_ok = host
        .map(|h| {
            !h.is_empty()
                && h.len() <= 255
                && h.chars()
                    .all(|c| c.is_ascii_alphanumeric() || ".-_:[]".contains(c))
        })
        .unwrap_or(false);
    let connect = if host_ok {
        let dir = norm.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
        let path = crate::http::url_encode(&format!("/api/spaces/preview/{ft}/{dir}/"));
        let host = host.unwrap_or("");
        format!("http://{host}{path} https://{host}{path}")
    } else {
        "'none'".to_string()
    };
    format!(
        "sandbox allow-scripts; default-src 'none'; \
         script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'; \
         img-src 'self' data: blob: https: http:; media-src 'self' data: blob:; \
         font-src 'self' data:; connect-src {connect}; frame-src 'none'; \
         object-src 'none'; base-uri 'none'; form-action 'none'"
    )
}
/// v0.24.9 MD 殼自包含（原文+renderer 內嵌、零 fetch），connect 全擋、
/// script 只准 inline；相對圖片仍走 img-src 'self' 的受限連結目錄。
const LIB_MD_CSP: &str = "sandbox allow-scripts; default-src 'none'; \
    script-src 'unsafe-inline'; style-src 'unsafe-inline'; \
    img-src 'self' data: blob: https: http:; connect-src 'none'; \
    frame-src 'none'; object-src 'none'; base-uri 'none'; form-action 'none'";

fn preview_normalize(rel: &str) -> Option<String> {
    let rel = rel.replace('\\', "/");
    if rel.is_empty() || rel.contains('\0') || rel.starts_with('/') {
        return None;
    }
    let bytes = rel.as_bytes();
    if bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic() {
        return None;
    }
    let mut parts: Vec<&str> = Vec::new();
    for part in rel.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            _ => parts.push(part),
        }
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join("/"))
    }
}

fn preview_mime(ext: &str, rel: &str) -> &'static str {
    match ext {
        "html" | "htm" => "text/html; charset=utf-8",
        "md" | "markdown" | "txt" | "csv" | "log" => "text/plain; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "json" => "application/json; charset=utf-8",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "svg" => "image/svg+xml",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "ico" => "image/x-icon",
        "bmp" => "image/bmp",
        "pdf" => "application/pdf",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "mp4" => "video/mp4",
        "mov" => "video/quicktime",
        "webm" if rel.contains("/voice/") => "audio/webm",
        "webm" => "video/webm",
        "mp3" => "audio/mpeg",
        "m4a" => "audio/mp4",
        "ogg" => "audio/ogg",
        "wav" => "audio/wav",
        _ => "application/octet-stream",
    }
}

/// 外部資源改寫：src/poster 的 http(s) 絕對 URL 改標 data-meowse-ext
/// （不自動載入、點擊才載），srcset 外部候選整組停用，meta refresh 移除。
fn lib_html_external_guard(html: &str) -> String {
    let mut out = html.to_string();
    for attr in ["src", "poster"] {
        for q in ['"', '\''] {
            for scheme in ["https://", "http://", "//"] {
                out = out.replace(
                    &format!("{attr}={q}{scheme}"),
                    &format!("data-meowse-ext={q}{scheme}"),
                );
            }
        }
    }
    out = out
        .replace("srcset=\"http", "data-meowse-srcset=\"http")
        .replace("srcset='http", "data-meowse-srcset='http");
    // meta refresh 可把新分頁導去外部站，移除整段標籤
    let mut scan = 0usize;
    loop {
        let lower = out.to_lowercase();
        let Some(rel_start) = lower[scan..].find("<meta") else {
            break;
        };
        let start = scan + rel_start;
        let Some(end_rel) = lower[start..].find('>') else {
            break;
        };
        if lower[start..start + end_rel].contains("refresh") {
            out.replace_range(start..start + end_rel + 1, "");
        } else {
            scan = start + end_rel + 1;
        }
    }
    if out.contains("data-meowse-ext") {
        let script = "<script>document.querySelectorAll('[data-meowse-ext]')"
            .to_string()
            + ".forEach(function(el){el.title='點擊載入外部資源';"
            + "el.style.cursor='pointer';el.style.outline='1px dashed #999';"
            + "el.addEventListener('click',function(){el.src=el.dataset.meowseExt;"
            + "el.removeAttribute('data-meowse-ext');el.style.outline='';},{once:true})});</script>";
        if let Some(pos) = out.to_lowercase().rfind("</body>") {
            out.insert_str(pos, &script);
        } else {
            out.push_str(&script);
        }
    }
    out
}

/// v0.24.9 自包含 MD 殼：sandbox opaque origin 下 fetch 原文必被
/// CORS 擋（TypeError: Failed to fetch），外部 script 也不可靠；
/// 改伺服器端內嵌 renderer 與原文（JSON 字串跳脫 </ 與 <!--，
/// 原文不可突破 script 區塊），殼零 fetch、零外部載入。
fn lib_md_shell(title: &str, source: &str) -> String {
    let title = title
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    let embedded = serde_json::to_string(source)
        .unwrap_or_else(|_| "\"\"".to_string())
        .replace("<!--", "<\\!--")
        .replace("</", "<\\/")
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029");
    let renderer = include_str!("../../assets/js/15-library-preview.js");
    format!(
        "<!DOCTYPE html><html lang=\"zh-Hant\"><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
         <title>{title}</title><style>body{{font-family:system-ui,sans-serif;\
         max-width:860px;margin:24px auto;padding:0 20px;line-height:1.65}}\
         img{{max-width:100%}}pre{{overflow:auto;background:#8882;padding:12px;border-radius:8px}}\
         table{{border-collapse:collapse}}th,td{{border:1px solid #8886;padding:6px 10px}}\
         .lib-mermaid{{max-width:100%;height:auto}}</style></head><body>\
         <div id=\"doc\">載入中…</div>\
         <script>{renderer}</script>\
         <script>function loadExternalImage(b){{var i=document.createElement('img');\
         i.alt=b.textContent;i.src=b.dataset.extimg;i.style.maxWidth='100%';b.replaceWith(i)}}\
         try{{var base=location.pathname.slice(0,location.pathname.lastIndexOf('/')+1);\
         document.getElementById('doc').innerHTML=libMdHtml({embedded},base)}}\
         catch(e){{document.getElementById('doc').textContent=\
         'Markdown 預覽失敗。請回 Library 用「原始碼」檢視，或在網址後加 ?raw=1 看原文。'\
         +'（'+(e&&e.message?e.message:e)+'）'}}</script>\
         </body></html>"
    )
}

impl App {
    /// 受限連結入口檔（單檔連結驗證用）；過期即清。
    pub(super) fn file_token_entry(&self, ft: &str) -> Option<String> {
        let now = util::now_ms();
        let mut map = self.file_tokens.lock_recover();
        map.retain(|_, (_, _, exp)| *exp > now);
        map.get(ft).map(|(_, entry, _)| entry.clone())
    }

    /// v0.24.8 preview 目錄範圍驗證：正規化後須在入口檔所在目錄子樹內，
    /// 且為入口檔本身或資源副檔名；穿越（../、編碼、反斜線）一律擋。
    pub(super) fn preview_scope_ok(&self, ft: &str, rel: &str) -> bool {
        let Some(norm) = preview_normalize(rel) else {
            return false;
        };
        let now = util::now_ms();
        let mut map = self.file_tokens.lock_recover();
        map.retain(|_, (_, _, exp)| *exp > now);
        let Some((scope, entry, _)) = map.get(ft) else {
            return false;
        };
        if scope.is_empty() {
            return false;
        }
        if norm != *entry && !norm.starts_with(&format!("{scope}/")) {
            return false;
        }
        if norm == *entry {
            return true;
        }
        let ext = norm.rsplit('.').next().unwrap_or("").to_lowercase();
        PREVIEW_RESOURCE_EXTS.contains(&ext.as_str())
    }

    /// GET /api/spaces/preview/<ftoken>/<rel...>：相對資源與入口同目錄供應。
    fn api_spaces_preview(self: &Arc<Self>, ctx: &ApiCtx) -> Response {
        let ft = ctx.seg[3];
        let rel = ctx.seg[4..].join("/");
        if !self.preview_scope_ok(ft, &rel) {
            return api_err("檔案不存在或路徑不合法");
        }
        let Some(norm) = preview_normalize(&rel) else {
            return api_err("檔案不存在或路徑不合法");
        };
        if let Err(e) = self.space_gate(&norm, false) {
            return api_err(&e);
        }
        let store = self.store.lock_recover();
        let Some(p) = store
            .safe_path_in(&norm, &["workspace/"])
            .filter(|p| p.is_file())
        else {
            return api_err("檔案不存在或路徑不合法");
        };
        let ext = p
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_lowercase();
        let raw = ctx.req.query.get("raw").map(|v| v == "1").unwrap_or(false);
        // v0.24.9 ACAO 只給已通過 preview 範圍檢查的回應：opaque
        // origin 頁面 fetch 同目錄靜態資源才讀得到；Meowse API 回應
        // 不給 ACAO、且需主 token，預覽內容打不到也讀不到 API。
        let mut headers = vec![
            ("Accept-Ranges".to_string(), "bytes".to_string()),
            ("X-Content-Type-Options".to_string(), "nosniff".to_string()),
            ("Referrer-Policy".to_string(), "no-referrer".to_string()),
            ("Access-Control-Allow-Origin".to_string(), "*".to_string()),
        ];
        // Markdown 入口：新分頁自包含渲染殼（raw=1 直接導覽看原文）
        if matches!(ext.as_str(), "md" | "markdown") && !raw {
            headers.push(("Content-Security-Policy".into(), LIB_MD_CSP.into()));
            let title = p
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string();
            let source =
                String::from_utf8_lossy(&effects::read_bytes(&p).unwrap_or_default()).to_string();
            return Response::Bytes {
                status: 200,
                content_type: "text/html; charset=utf-8".into(),
                body: lib_md_shell(&title, &source).into_bytes(),
                extra_headers: headers,
            };
        }
        let mut data = effects::read_bytes(&p).unwrap_or_default();
        if matches!(ext.as_str(), "html" | "htm") {
            if norm.starts_with("workspace/spaces/") {
                // Space 是使用者自建 app：維持既有 sandbox allow-scripts，
                // 相對資源改走 preview 路徑後自然可載入
                headers.push((
                    "Content-Security-Policy".into(),
                    "sandbox allow-scripts".into(),
                ));
            } else {
                headers.push((
                    "Content-Security-Policy".into(),
                    lib_html_csp(ctx.req.header("host"), ft, &norm),
                ));
                let text = String::from_utf8_lossy(&data).to_string();
                data = lib_html_external_guard(&text).into_bytes();
            }
        } else if matches!(ext.as_str(), "svg" | "md" | "markdown") {
            headers.push(("Content-Security-Policy".into(), "sandbox".into()));
        }
        if let Some((start, end)) = ctx
            .req
            .header("range")
            .and_then(|range| crate::http::parse_range(range, data.len() as u64))
        {
            headers.push((
                "Content-Range".into(),
                format!("bytes {}-{}/{}", start, end, data.len()),
            ));
            return Response::Bytes {
                status: 206,
                content_type: preview_mime(&ext, &norm).into(),
                body: data[start as usize..=end as usize].to_vec(),
                extra_headers: headers,
            };
        }
        Response::Bytes {
            status: 200,
            content_type: preview_mime(&ext, &norm).into(),
            body: data,
            extra_headers: headers,
        }
    }
}
