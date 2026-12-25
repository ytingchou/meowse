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
                            let mut map = self.file_tokens.lock_recover();
                            map.retain(|_, (_, e)| *e > util::now_ms());
                            map.insert(ft.clone(), (rel.clone(), exp));
                            ok(json!({"ok": true, "expiresAt": exp,
                                "url": format!("/api/spaces/file?path={}&ftoken={}",
                                    crate::http::url_encode(&rel), ft)}))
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
            ("POST", ["api", "proactive", "disable-all"]) => Some({
                // 一鍵全關：主動開關關閉 + 主動類排程全部停用
                let mut store = self.store.lock_recover();
                store.db.config.proactive_enabled = false;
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