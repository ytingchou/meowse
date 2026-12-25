//! app::space — Spaces、Skills 與範本/分享包（space 側）。
//! 自 src/app.rs 機械式拆出（v0.23.1）：方法本體逐字搬移，
//! 私有方法改 pub(super) 供 app 子模組互呼，行為不變。

#[allow(unused_imports)]
use super::*;

impl App {
    pub(super) fn list_spaces(&self) -> Vec<Value> {
        let mut out = Vec::new();
        fn walk(home: &PathBuf, dir: &PathBuf, out: &mut Vec<Value>, depth: u32) {
            if depth > 3 {
                return;
            }
            if let Ok(rd) = effects::read_dir(dir) {
                for e in rd.flatten() {
                    let p = e.path();
                    if p.is_dir() {
                        // v0.13 space 資料 sidecar（<stem>.space/data.db）與 .state 不列為檔案
                        let dname = e.file_name().to_string_lossy().to_string();
                        if dname.ends_with(".space") || dname == ".state" { continue; }
                        walk(home, &p, out, depth + 1);
                    } else if let (Ok(rel), Ok(m)) = (p.strip_prefix(home), effects::metadata(&p)) {
                        let ext = p.extension().and_then(|x| x.to_str()).unwrap_or("").to_lowercase();
                        out.push(json!({
                            "name": p.file_name().unwrap_or_default().to_string_lossy(),
                            "path": rel.to_string_lossy().replace('\\', "/"),
                            "size": m.len(),
                            "mtime": m.modified().ok()
                                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                                .map(|d| d.as_millis() as i64).unwrap_or(0),
                            "kind": ext,
                        }));
                    }
                }
            }
        }
        walk(&self.home, &self.home.join("workspace/spaces"), &mut out, 0);
        walk(&self.home, &self.home.join("workspace/library"), &mut out, 0);
        walk(&self.home, &self.home.join("workspace/uploads"), &mut out, 0);
        // System files：Meowse 自己的檔案（唯讀呈現）
        for name in ["MEMORY.md","SOUL.md","IDENTITY.md","USER.md","AGENTS.md","data.json"] {
            let p = self.home.join(name);
            if let Ok(m) = effects::metadata(&p) {
                out.push(json!({"name":name,"path":name,"size":m.len(),"mtime":0,"kind":"md","system":true}));
            }
        }
        let pinned = self.store.lock_recover().db.pinned_files.clone();
        for f in out.iter_mut() {
            let path = f["path"].as_str().unwrap_or("").to_string();
            f["pinned"] = json!(pinned.contains(&path));
            if f.get("system").is_none() { f["system"] = json!(false); }
        }
        out.sort_by_key(|f| -f["mtime"].as_i64().unwrap_or(0));
        out
    }

    /// v0.10 Skills 列表：名稱/描述/版本/來源/啟停/可否匯出。
    /// 來源 meowse（home/skills，可匯入匯出）與 pi（~/.pi/agent/skills，
    /// 只讀預覽+啟停，不改 Pi 目錄）。啟停存 skills-state.json，
    /// 真影響 prompt_with_mcp 的 system prompt 注入。
    pub(super) fn list_skills(&self) -> Vec<Value> {
        let disabled = crate::v10::load_disabled_skills(&self.home);
        let mut out = Vec::new();
        let dirs = [
            (self.home.join("skills"), "meowse"),
            (util::user_home().join(".pi/agent/skills"), "pi"),
        ];
        for (dir, source) in dirs {
            if let Ok(rd) = effects::read_dir(&dir) {
                let mut entries: Vec<_> = rd.flatten().collect();
                entries.sort_by_key(|e| e.file_name());
                for e in entries {
                    let p = e.path();
                    let skill_md = if p.is_dir() { p.join("SKILL.md") } else { p.clone() };
                    if skill_md.file_name().map(|n| n == "SKILL.md").unwrap_or(false) && skill_md.is_file() {
                        let content = effects::read_string(&skill_md).unwrap_or_default();
                        let (name, desc, version) = crate::v10::parse_skill_meta(&content);
                        let name = if name.is_empty() {
                            p.file_name().unwrap_or_default().to_string_lossy().to_string()
                        } else { name };
                        // v0.20.1 壞 skill 標停用＋錯誤（不注入、不假裝正常）
                        let error = crate::v10::validate_skill_content(&content)
                            .err().unwrap_or_default();
                        let enabled = error.is_empty() && !disabled.contains(&name);
                        out.push(json!({
                            "name": name,
                            "description": desc,
                            "version": version,
                            "path": skill_md.display().to_string(),
                            "source": source,
                            "enabled": enabled,
                            "error": error,
                            "managed": source == "meowse",
                        }));
                    }
                }
            }
        }
        out
    }

    pub(super) fn toggle_skill(&self, name: &str, enabled: bool) -> Result<Value, String> {
        if name.is_empty() {
            return Err("toggle 需要 skill name".into());
        }
        if !self.list_skills().iter().any(|s| s["name"].as_str() == Some(name)) {
            return Err(format!("找不到 skill「{}」", name));
        }
        let mut disabled = crate::v10::load_disabled_skills(&self.home);
        if enabled {
            disabled.retain(|n| n != name);
        } else if !disabled.contains(&name.to_string()) {
            disabled.push(name.to_string());
        }
        crate::v10::save_disabled_skills(&self.home, &disabled)?;
        {
            let mut store = self.store.lock_recover();
            store.log_activity("skills", &format!(
                "skill「{}」{}（下一則訊息起 system prompt {}注入）",
                name,
                if enabled { "啟用" } else { "停用" },
                if enabled { "" } else { "不" }));
            store.save();
        }
        Ok(json!({"ok": true, "name": name, "enabled": enabled,
            "message": format!("skill「{}」已{}，下一則訊息起生效", name,
                if enabled { "啟用" } else { "停用" })}))
    }

    pub(super) fn skill_preview(&self, name: &str) -> Result<Value, String> {
        let skill = self.list_skills().into_iter()
            .find(|s| s["name"].as_str() == Some(name))
            .ok_or_else(|| format!("找不到 skill「{}」", name))?;
        let path = skill["path"].as_str().unwrap_or("").to_string();
        let content = effects::read_string(&path)
            .map_err(|e| format!("讀取 skill 失敗：{}", e))?;
        let preview: String = content.chars().take(8000).collect();
        Ok(json!({"ok": true, "skill": skill, "content": preview,
            "truncated": content.chars().count() > 8000}))
    }

    pub(super) fn skill_export(&self, name: &str) -> Result<Value, String> {
        let skill = self.list_skills().into_iter()
            .find(|s| s["name"].as_str() == Some(name))
            .ok_or_else(|| format!("找不到 skill「{}」", name))?;
        let path = skill["path"].as_str().unwrap_or("").to_string();
        let content = effects::read_string(&path)
            .map_err(|e| format!("讀取 skill 失敗：{}", e))?;
        Ok(json!({"ok": true, "name": name, "fileName": format!("{}-SKILL.md", name),
            "content": content,
            "note": "匯出為單檔 SKILL.md；在另一台 Meowse 的設定＞連接器＞技能匯入"}))
    }

    pub(super) fn skill_import(&self, name: &str, content: &str, overwrite: bool)
        -> Result<Value, String>
    {
        let (fm_name, _desc, _ver) = crate::v10::validate_skill_content(content)?;
        let name = if !name.is_empty() {
            name.to_string()
        } else if !fm_name.is_empty() {
            fm_name
        } else {
            return Err("匯入需要 skill 名稱（或 SKILL.md frontmatter name）".into());
        };
        if !crate::v10::valid_skill_name(&name) {
            return Err(format!(
                "skill 名稱「{}」不合法：只能小寫英數與 -_（1-64 字）", name));
        }
        let dir = self.home.join("skills").join(&name);
        let dest = dir.join("SKILL.md");
        if effects::path_exists(&(dest)) && !overwrite {
            return Err(format!(
                "skill「{}」已存在；要覆蓋請勾選覆寫（overwrite）", name));
        }
        effects::ensure_dir_all(&dir).map_err(|e| e.to_string())?;
        util::atomic_write(&dest, content.as_bytes()).map_err(|e| e.to_string())?;
        {
            let mut store = self.store.lock_recover();
            store.log_activity("skills", &format!("匯入 skill「{}」", name));
            store.save();
        }
        Ok(json!({"ok": true, "name": name, "path": dest.display().to_string(),
            "message": format!("skill「{}」已匯入並啟用，下一則訊息起注入 system prompt", name)}))
    }

    /// v0.21.2 soak：版本快照保留最近 20 組（html+db+manifest），
    /// 高頻覆寫不再無界吃磁碟。
    pub(super) fn prune_versions(vdir: &std::path::Path) {
        let mut versions: Vec<String> = Vec::new();
        if let Ok(rd) = effects::read_dir(vdir) {
            for e in rd.flatten() {
                let n = e.file_name().to_string_lossy().to_string();
                if n.chars().all(|c| c.is_ascii_digit()) && !n.is_empty() {
                    versions.push(n);
                }
            }
        }
        versions.sort();
        if versions.len() > 20 {
            for old in &versions[..versions.len() - 20] {
                let _ = effects::delete_file(vdir.join(old));
                let _ = effects::delete_file(vdir.join(format!("{}.data.db", old)));
                let _ = effects::delete_file(vdir.join(format!("{}.space.json", old)));
            }
        }
    }

    /// 版本快照：space HTML + manifest + data.db（checkpoint 後複製）一致快照
    pub(super) fn snapshot_space(&self, rel: &str) -> Result<Value, String> {
        crate::v13::validate_space_path(rel)?;
        let vdir = self
            .home
            .join("workspace/.versions")
            .join(rel.replace(['/', '\\'], "_"));
        effects::ensure_dir_all(&vdir).map_err(|e| e.to_string())?;
        let version = format!("{}", util::now_ms());
        let html = self.home.join(rel);
        if html.is_file() {
            effects::copy(&html, vdir.join(&version)).map_err(|e| e.to_string())?;
        } else {
            effects::write_bytes(vdir.join(&version), b"").map_err(|e| e.to_string())?;
        }
        let mut has_db = false;
        let mut has_manifest = false;
        if let Ok(db) = crate::v13::space_db_path(&self.home, rel) {
            if effects::path_exists(&(db)) {
                crate::v13::checkpoint_file(&db);
                effects::copy(&db, vdir.join(format!("{}.data.db", version)))
                    .map_err(|e| e.to_string())?;
                has_db = true;
            }
        }
        if let Ok(manifest) = crate::v13::space_manifest_path(&self.home, rel) {
            if effects::path_exists(&(manifest)) {
                effects::copy(&manifest, vdir.join(format!("{}.space.json", version)))
                    .map_err(|e| e.to_string())?;
                has_manifest = true;
            }
        }
        Self::prune_versions(&vdir);
        Ok(json!({"ok": true, "version": version, "hasDb": has_db, "hasManifest": has_manifest}))
    }

    pub(super) fn restore_space_version(
        &self,
        rel: &str,
        vdir: &std::path::Path,
        version: &str,
        dest: &std::path::Path,
    ) -> Result<Value, String> {
        // 還原前先快照現況（HTML+db），還原錯了還能回去
        let _ = self.snapshot_space(rel);
        effects::copy(vdir.join(version), dest).map_err(|e| e.to_string())?;
        let mut restored_db = false;
        let db_src = vdir.join(format!("{}.data.db", version));
        if effects::path_exists(&(db_src)) {
            let db_dest = crate::v13::space_db_path(&self.home, rel)?;
            if let Some(parent) = db_dest.parent() {
                effects::ensure_dir_all(parent).map_err(|e| e.to_string())?;
            }
            effects::copy(&db_src, &db_dest).map_err(|e| e.to_string())?;
            let _ = effects::delete_file(db_dest.with_extension("db-wal"));
            let _ = effects::delete_file(db_dest.with_extension("db-shm"));
            restored_db = true;
        }
        let manifest_src = vdir.join(format!("{}.space.json", version));
        if effects::path_exists(&(manifest_src)) {
            let manifest_dest = crate::v13::space_manifest_path(&self.home, rel)?;
            if let Some(parent) = manifest_dest.parent() {
                effects::ensure_dir_all(parent).map_err(|e| e.to_string())?;
            }
            effects::copy(&manifest_src, &manifest_dest).map_err(|e| e.to_string())?;
        }
        Ok(json!({"ok": true, "restoredDb": restored_db,
                  "message": if restored_db { "已還原 space 頁面與資料庫到該版本" } else { "已還原 space 頁面（該版本無資料庫快照）" }}))
    }

    pub(super) fn handle_v13_api(self: &Arc<Self>, req: &Request, seg: &[&str]) -> Option<Response> {
        if let Some(r) = self.handle_v13_api_a(req, seg) { return Some(r); }
        if let Some(r) = self.handle_v13_api_b(req, seg) { return Some(r); }
        if let Some(r) = self.handle_v13_api_c(req, seg) { return Some(r); }
        if let Some(r) = self.handle_v13_api_d(req, seg) { return Some(r); }
        None
    }

    /// Phase5：handle_v13_api 分組 1/4（arm 逐字搬移，順序不變）
    fn handle_v13_api_a(self: &Arc<Self>, req: &Request, seg: &[&str]) -> Option<Response> {
        let body = req.json();
        let m = req.method.as_str();
        let err = |msg: &str| Response::json(400, &json!({"ok":false,"error":msg}));
        let ok = |v: Value| Response::json(200, &v);
        match (m, seg) {
            ("GET", ["api", "databases"]) => Some(match crate::v13::list_databases(&self.home) {
                Ok(list) => ok(json!({"ok": true, "databases": list,
                    "sqlite": crate::v13::doctor_json(&self.home)})),
                Err(e) => err(&e),
            }),
            ("POST", ["api", "databases"]) => Some({
                let name = body["name"].as_str().unwrap_or("");
                let ddl: Vec<String> = body["ddl"]
                    .as_array()
                    .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect())
                    .unwrap_or_default();
                match crate::v13::create_database(&self.home, name, &ddl) {
                    Ok(v) => ok(v),
                    Err(e) => err(&e),
                }
            }),
            ("GET", ["api", "databases", "schema"]) => Some({
                let name = req.query.get("name").cloned().unwrap_or_default();
                match crate::v13::db_path(&self.home, &name)
                    .and_then(|p| crate::v13::schema_of(&p))
                {
                    Ok(mut v) => {
                        v["ok"] = json!(true);
                        v["name"] = json!(name);
                        ok(v)
                    }
                    Err(e) => err(&e),
                }
            }),
            ("POST", ["api", "databases", "query"]) => Some({
                let name = body["name"].as_str().unwrap_or("");
                let sql = body["sql"].as_str().unwrap_or("");
                let params = body.get("params").cloned().unwrap_or(json!([]));
                let limit = body["limit"].as_u64().unwrap_or(200) as usize;
                match crate::v13::db_query(&self.home, name, sql, &params, limit) {
                    Ok(mut v) => {
                        v["ok"] = json!(true);
                        ok(v)
                    }
                    Err(e) => err(&e),
                }
            }),
            _ => None,
        }
    }

    /// Phase5：handle_v13_api 分組 2/4（arm 逐字搬移，順序不變）
    fn handle_v13_api_b(self: &Arc<Self>, req: &Request, seg: &[&str]) -> Option<Response> {
        let m = req.method.as_str();
        match (m, seg) {
            ("POST", ["api", "databases", "execute"]) => self.handle_v13_api_b_arm1(req, seg),
            ("POST", ["api", "databases", "export"]) => self.handle_v13_api_b_arm2(req, seg),
            _ => None,
        }
    }

    /// Phase5：handle_v13_api_b arm 抽出（本體逐字搬移）
    fn handle_v13_api_b_arm1(self: &Arc<Self>, req: &Request, _seg: &[&str]) -> Option<Response> {
        let body = req.json();
        let err = |msg: &str| Response::json(400, &json!({"ok":false,"error":msg}));
        let ok = |v: Value| Response::json(200, &v);
        Some({
                // UI 使用者親自操作：危險 SQL 需二次確認（confirmDanger），一般寫入直接執行
                let name = body["name"].as_str().unwrap_or("");
                let sql = body["sql"].as_str().unwrap_or("");
                let params = body.get("params").cloned().unwrap_or(json!([]));
                if let Some(warning) = crate::v13::danger_warning(sql) {
                    if body["confirmDanger"].as_bool() != Some(true) {
                        return Some(Response::json(409, &json!({
                            "ok": false, "danger": true, "warning": warning,
                            "error": format!("{} 確認要執行請再按一次執行。", warning)})));
                    }
                }
                match crate::v13::db_execute(&self.home, name, sql, &params) {
                    Ok(mut v) => {
                        v["ok"] = json!(true);
                        ok(v)
                    }
                    Err(e) => err(&e),
                }
            })
    }

    /// Phase5：handle_v13_api_b arm 抽出（本體逐字搬移）
    fn handle_v13_api_b_arm2(self: &Arc<Self>, req: &Request, _seg: &[&str]) -> Option<Response> {
        let body = req.json();
        let err = |msg: &str| Response::json(400, &json!({"ok":false,"error":msg}));
        Some({
                let name = body["name"].as_str().unwrap_or("").to_string();
                let table = body["table"].as_str().unwrap_or("").to_string();
                let sql = if !table.is_empty() {
                    if !crate::v13::valid_ident(&table) {
                        return Some(err("表格名稱不合法"));
                    }
                    format!("SELECT * FROM {}", crate::v13::quote_ident(&table))
                } else {
                    body["sql"].as_str().unwrap_or("").to_string()
                };
                let params = body.get("params").cloned().unwrap_or(json!([]));
                match crate::v13::export_csv(&self.home, &name, &sql, &params) {
                    Ok(csv) => Response::Bytes {
                        status: 200,
                        content_type: "text/csv; charset=utf-8".into(),
                        body: csv.into_bytes(),
                        extra_headers: vec![(
                            "Content-Disposition".into(),
                            format!("attachment; filename=\"{}-{}.csv\"", name,
                                if table.is_empty() { "query".to_string() } else { table }),
                        )],
                    },
                    Err(e) => err(&e),
                }
            })
    }

    /// Phase5：handle_v13_api 分組 3/4（arm 逐字搬移，順序不變）
    fn handle_v13_api_c(self: &Arc<Self>, req: &Request, seg: &[&str]) -> Option<Response> {
        let body = req.json();
        let m = req.method.as_str();
        let err = |msg: &str| Response::json(400, &json!({"ok":false,"error":msg}));
        let ok = |v: Value| Response::json(200, &v);
        match (m, seg) {
            ("GET", ["api", "spaces", "data"]) => Some({
                let rel = req.query.get("path").cloned().unwrap_or_default();
                if let Err(e) = self.space_gate(&rel, false) {
                    return Some(err(&e));
                }
                match crate::v13::space_data_info(&self.home, &rel) {
                    Ok(mut v) => {
                        v["ok"] = json!(true);
                        ok(v)
                    }
                    Err(e) => err(&e),
                }
            }),
            ("POST", ["api", "spaces", "data"]) => Some({
                let rel = body["path"].as_str().unwrap_or("");
                if let Err(e) = self.space_gate(rel, true) {
                    return Some(err(&e));
                }
                let manifest = body.get("manifest").cloned().unwrap_or(json!({}));
                match crate::v13::apply_space_data(&self.home, rel, &manifest) {
                    Ok(mut v) => {
                        v["ok"] = json!(true);
                        ok(v)
                    }
                    Err(e) => err(&e),
                }
            }),
            ("POST", ["api", "spaces", "action"]) => Some({
                // bridge 轉發：path 由 parent 以開啟中的 space 為準，action 參數在此驗證
                let rel = body["path"].as_str().unwrap_or("");
                let action = body["action"].as_str().unwrap_or("");
                let params = body.get("params").cloned().unwrap_or(json!({}));
                let manifest = match crate::v13::load_manifest(&self.home, rel) {
                    Ok(Some(manifest)) => manifest,
                    Ok(None) => return Some(err("此 space 尚無資料層（無 actions 可呼叫）")),
                    Err(e) => return Some(err(&e)),
                };
                let write = match crate::v13::action_is_write(&manifest, action) {
                    Ok(w) => w,
                    Err(e) => return Some(err(&e)),
                };
                if let Err(e) = self.space_gate(rel, write) {
                    return Some(err(&e));
                }
                match crate::v13::invoke_action(&self.home, rel, action, &params) {
                    Ok(v) => ok(json!({"ok": true, "result": v})),
                    Err(e) => err(&e),
                }
            }),
            _ => None,
        }
    }

    /// Phase5：handle_v13_api 分組 4/4（arm 逐字搬移，順序不變）
    fn handle_v13_api_d(self: &Arc<Self>, req: &Request, seg: &[&str]) -> Option<Response> {
        let body = req.json();
        let m = req.method.as_str();
        let err = |msg: &str| Response::json(400, &json!({"ok":false,"error":msg}));
        let ok = |v: Value| Response::json(200, &v);
        match (m, seg) {
            ("POST", ["api", "spaces", "snapshot"]) => Some({
                let rel = body["path"].as_str().unwrap_or("");
                if let Err(e) = self.space_gate(rel, true) {
                    return Some(err(&e));
                }
                match self.snapshot_space(rel) {
                    Ok(v) => ok(v),
                    Err(e) => err(&e),
                }
            }),
            _ => None,
        }
    }

    // ================= v0.20 分享與範本 =================
    // Connector/Space/Bot/設定分享包（匯出前掃描攔截、匯入預覽確認）、
    // Space 範本藝廊、排程範本、去敏診斷包、Skill 熱重載。
    // 純邏輯在 crate::v20；此處只接 App 狀態與路由。

    pub(super) fn skills_signature(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        for s in self.list_skills() {
            let path = s["path"].as_str().unwrap_or("");
            let content = effects::read_string(path).unwrap_or_default();
            parts.push(format!("{}|{}|{}|{}",
                s["name"].as_str().unwrap_or(""),
                s["source"].as_str().unwrap_or(""),
                s["enabled"].as_bool().unwrap_or(false),
                crate::v09::sha256_hex(content.as_bytes())));
        }
        parts.sort();
        crate::v09::sha256_hex(parts.join("\n").as_bytes())
    }

    /// Skill 熱重載：重新掃描並驗證全部技能，錯誤浮現不吞；
    /// 進行中對話下一回合即生效（session 簽名含技能內容 hash，
    /// 變更時自動以新 system prompt 重啟並重放上下文，不用重啟 Meowse、
    /// 不用開新對話）。檔案直接編輯也會被簽名偵測，不必按按鈕。
    pub(super) fn reload_skills(&self) -> Value {
        let skills = self.list_skills();
        let mut errors: Vec<Value> = Vec::new();
        let mut seen: Vec<String> = Vec::new();
        for s in &skills {
            let name = s["name"].as_str().unwrap_or("").to_string();
            let path = s["path"].as_str().unwrap_or("").to_string();
            if seen.contains(&name) {
                errors.push(json!({"name": name, "path": path,
                    "error": "技能名稱重複（Meowse 與 Pi 目錄各一份），請改名或停用其中一份"}));
            }
            seen.push(name.clone());
            match effects::read_string(&path) {
                Ok(content) => {
                    if let Err(e) = crate::v10::validate_skill_content(&content) {
                        errors.push(json!({"name": name, "path": path, "error": e}));
                    }
                }
                Err(e) => errors.push(json!({"name": name, "path": path,
                    "error": format!("讀取失敗：{}", e)})),
            }
        }
        let enabled = skills.iter().filter(|s| s["enabled"].as_bool().unwrap_or(false)).count();
        {
            let mut store = self.store.lock_recover();
            store.log_activity("skills", &format!(
                "技能熱重載：共 {} 個（啟用 {}）、{} 個錯誤", skills.len(), enabled, errors.len()));
            store.save();
        }
        self.broadcast("*", json!({"type": "skills-reloaded",
            "count": skills.len(), "errors": errors.len()}));
        json!({"ok": errors.is_empty(), "count": skills.len(), "enabled": enabled,
            "errors": errors, "skills": skills,
            "message": if errors.is_empty() {
                "技能已重新載入，進行中對話下一回合即生效（不用重啟、不用開新對話）".to_string()
            } else {
                format!("有 {} 個技能載入錯誤（見 errors），其餘已生效；修正後再按一次重新載入", errors.len())
            }})
    }

    pub(super) fn space_template_meta() -> Vec<Value> {
        vec![
            json!({"key":"project-board","name":"專案看板","icon":"board","accent":"#6d5cff",
                "tagline":"把事情推過終點線","features":["四欄拖曳","負責人/標籤篩選","進度條","到期提醒"]}),
            json!({"key":"meeting-notes","name":"會議紀錄","icon":"notes","accent":"#0f766e",
                "tagline":"議程、決策與待辦，一場會議一頁講清楚","features":["決策/待辦一鍵萃取","議程清單","待辦負責人與期限"]}),
            json!({"key":"daily-brief","name":"每日簡報","icon":"sun","accent":"#ea580c",
                "tagline":"先看今天最重要的一件事，再開始","features":["今日焦點","行程時間軸","待辦勾選","完成度環"]}),
            json!({"key":"todo-focus","name":"待辦追蹤","icon":"check","accent":"#7c3aed",
                "tagline":"先處理逾期的，再專心今天的","features":["逾期/今天/即將分組","優先級與標籤","快速新增"]}),
            json!({"key":"habit-garden","name":"習慣花園","icon":"leaf","accent":"#16a34a",
                "tagline":"每天澆一點水，習慣就會自己長大","features":["打卡與連續天數","植物成長視覺","近 7 週熱力圖"]}),
            json!({"key":"reading-shelf","name":"閱讀書架","icon":"book","accent":"#b45309",
                "tagline":"想讀的、正在讀的、讀完的，都在這面牆上","features":["閱讀進度","評分","狀態篩選"]}),
        ]
    }

    pub(super) fn space_template_html(key: &str) -> Option<&'static str> {
        match key {
            "project-board" => Some(include_str!("../../assets/space-templates/project-board.html")),
            "meeting-notes" => Some(include_str!("../../assets/space-templates/meeting-notes.html")),
            "daily-brief" => Some(include_str!("../../assets/space-templates/daily-brief.html")),
            "todo-focus" => Some(include_str!("../../assets/space-templates/todo-focus.html")),
            "habit-garden" => Some(include_str!("../../assets/space-templates/habit-garden.html")),
            "reading-shelf" => Some(include_str!("../../assets/space-templates/reading-shelf.html")),
            _ => None,
        }
    }

    pub(super) fn generic_space_manifest() -> Value {
        let field = |name: &str, ty: &str, req: bool| json!({
            "name": name, "type": ty, "required": req,
            "maxLength": if ty == "text" { 20000 } else { 0 }});
        let params = |with_id: bool| {
            let mut v = Vec::new();
            if with_id { v.push(json!({"name":"id","type":"integer","required":true})); }
            for (n, t) in [("kind","text"),("title","text"),("body","text"),
                           ("status","text"),("tag","text"),("due","text"),("data","text")] {
                v.push(field(n, t, false));
            }
            v.push(json!({"name":"sort","type":"integer","required":false}));
            v
        };
        json!({
            "version": 1,
            "tables": [{
                "name": "items",
                "columns": [
                    {"name":"id","type":"integer","primaryKey":true,"autoIncrement":true},
                    {"name":"kind","type":"text","required":false,"maxLength":40,"default":"item"},
                    {"name":"title","type":"text","required":false,"maxLength":500},
                    {"name":"body","type":"text","required":false,"maxLength":20000},
                    {"name":"status","type":"text","required":false,"maxLength":80},
                    {"name":"tag","type":"text","required":false,"maxLength":200},
                    {"name":"due","type":"text","required":false,"maxLength":40},
                    {"name":"sort","type":"integer","required":false,"default":0},
                    {"name":"data","type":"text","required":false,"maxLength":20000}
                ]
            }],
            "actions": [
                {"name":"list_items","kind":"query","table":"items","orderBy":"sort asc","limit":1000,"params":[]},
                {"name":"add_item","kind":"insert","table":"items","params":params(false)},
                {"name":"update_item","kind":"update","table":"items","params":params(true)},
                {"name":"delete_item","kind":"delete","table":"items",
                 "params":[{"name":"id","type":"integer","required":true}]}
            ]
        })
    }

    pub(super) fn unique_space_path(&self, base: &str) -> String {
        let clean: String = base.chars()
            .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' })
            .collect::<String>().trim_matches('-').to_string();
        let clean = if clean.is_empty() { "space".to_string() } else { clean };
        let mut rel = format!("workspace/spaces/{}.html", clean);
        let mut n = 2;
        while effects::path_exists(&(self.home.join(&rel))) {
            rel = format!("workspace/spaces/{}-{}.html", clean, n);
            n += 1;
        }
        rel
    }

    pub(super) fn create_space_from_html(&self, base_name: &str, html: &str, manifest: Option<&Value>,
                              records: Option<&Value>) -> Result<Value, String> {
        if html.len() > 2_000_000 {
            return Err("Space HTML 過大（上限 2MB）".into());
        }
        let rel = self.unique_space_path(base_name);
        let path = self.home.join(&rel);
        if let Some(parent) = path.parent() {
            effects::ensure_dir_all(parent).map_err(|e| e.to_string())?;
        }
        util::atomic_write(&path, html.as_bytes()).map_err(|e| e.to_string())?;
        let manifest = manifest.cloned().unwrap_or_else(Self::generic_space_manifest);
        crate::v13::apply_space_data(&self.home, &rel, &manifest)?;
        let mut imported = 0usize;
        if let Some(recs) = records.and_then(|r| r.as_object()) {
            for (table, rows) in recs {
                if let Some(rows) = rows.as_array() {
                    for row in rows {
                        let mut rec = row.clone();
                        if let Some(o) = rec.as_object_mut() { o.remove("id"); }
                        if crate::v13::records_create(&self.home, &rel, table, &rec).is_ok() {
                            imported += 1;
                        }
                    }
                }
            }
        }
        Ok(json!({"ok": true, "path": rel, "importedRecords": imported}))
    }

    pub(super) fn create_space_template(&self, key: &str, name: &str) -> Result<Value, String> {
        let html = Self::space_template_html(key)
            .ok_or_else(|| format!("未知範本「{}」（可用：project-board/meeting-notes/daily-brief/todo-focus/habit-garden/reading-shelf）", key))?;
        let meta = Self::space_template_meta().into_iter()
            .find(|m| m["key"].as_str() == Some(key)).unwrap_or(json!({}));
        let base = if name.trim().is_empty() { key } else { name.trim() };
        let mut v = self.create_space_from_html(base, html, None, None)?;
        v["template"] = json!(key);
        v["name"] = meta["name"].clone();
        v["message"] = json!(format!("已建立「{}」Space（含示範資料，可一鍵清空換自己的）",
            meta["name"].as_str().unwrap_or(key)));
        Ok(v)
    }

    pub(super) fn space_package_export(&self, rel: &str, include_records: bool) -> Result<Value, String> {
        self.space_gate(rel, false)?;
        let store = self.store.lock_recover();
        let path = store.safe_path(rel).ok_or("路徑不合法")?;
        drop(store);
        let html = effects::read_string(&path).map_err(|e| format!("讀不到 Space：{}", e))?;
        let manifest = crate::v13::load_manifest(&self.home, rel).ok().flatten();
        let mut records = json!({});
        let mut record_count = 0usize;
        // v0.20.1 匯出截斷/失敗明確警告，不靜默丟資料
        let mut warnings: Vec<String> = Vec::new();
        if include_records {
            if let Some(tables) = manifest.as_ref().and_then(|m| m["tables"].as_array()) {
                for t in tables {
                            let tname = t["name"].as_str().unwrap_or("");
                            if tname.is_empty() { continue; }
                            match crate::v13::records_query(
                                &self.home, rel, tname, &json!({}), "id asc", 1001, 0) {
                                Ok(q) => {
                                    let rows = q["rows"].as_array().cloned().unwrap_or_default();
                                    // records_query 上限 1000，另查 offset 1000 偵測截斷
                                    let more = rows.len() >= 1000 && crate::v13::records_query(
                                        &self.home, rel, tname, &json!({}), "id asc", 1, 1000)
                                        .map(|q2| !q2["rows"].as_array().map(|a| a.is_empty()).unwrap_or(true))
                                        .unwrap_or(false);
                                    if more {
                                        warnings.push(format!(
                                            "資料表「{}」超過 1000 筆，分享包只含前 1000 筆（已截斷）", tname));
                                    }
                                    record_count += rows.len();
                                    records[tname] = json!(rows);
                                }
                                Err(e) => warnings.push(format!(
                                    "資料表「{}」讀取失敗，未進分享包：{}", tname, e)),
                            }
                }
            } else if manifest.is_none() {
                warnings.push("此 Space 無資料層 manifest，分享包不含資料".into());
            }
        }
        let name = rel.rsplit('/').next().unwrap_or(rel)
            .trim_end_matches(".html").to_string();
        let package = json!({
            "kind": "meowse-space", "version": 1, "name": name,
            "html": html, "manifest": manifest,
            "records": if include_records { records } else { Value::Null },
            "recordCount": record_count, "includesRecords": include_records,
            "warnings": warnings,
        });
        crate::v20::package_scan_gate(&package)?;
        let warn_text = if warnings.is_empty() { String::new() }
            else { format!(" ⚠️ {}", warnings.join("；")) };
        Ok(json!({"ok": true, "package": package, "warnings": warnings,
            "message": if include_records {
                format!("分享包已產生（含 {} 筆資料，匯出前已掃描無密鑰）{}", record_count, warn_text)
            } else {
                format!("分享包已產生（只含版面與設定，不含你的資料；匯出前已掃描無密鑰）{}", warn_text)
            }}))
    }

    pub(super) fn space_package_preview(package: &Value) -> Result<Value, String> {
        if package["kind"].as_str() != Some("meowse-space") {
            return Err("不是 Meowse Space 分享包（kind 應為 meowse-space）".into());
        }
        let html = package["html"].as_str().unwrap_or("");
        if html.is_empty() { return Err("分享包缺少 HTML 內容".into()); }
        if html.len() > 2_000_000 { return Err("分享包 HTML 過大（上限 2MB）".into()); }
        let hits = crate::v20::secret_scan(package);
        Ok(json!({
            "name": package["name"], "htmlBytes": html.len(),
            "hasManifest": !package["manifest"].is_null(),
            "includesRecords": package["includesRecords"].as_bool().unwrap_or(false),
            "recordCount": package["recordCount"].as_u64().unwrap_or(0),
            "warnings": if hits.is_empty() { json!([]) } else {
                json!([format!("內容疑似含有密鑰（{} 處），匯入會被攔截", hits.len())])
            },
        }))
    }

    pub(super) fn space_package_import(&self, package: &Value, name: &str) -> Result<Value, String> {
        Self::space_package_preview(package)?;
        crate::v20::package_scan_gate(package)?;
        let base = if name.trim().is_empty() {
            package["name"].as_str().unwrap_or("shared-space")
        } else { name.trim() };
        let manifest = if package["manifest"].is_null() { None } else { Some(&package["manifest"]) };
        let records = if package["records"].is_null() { None } else { Some(&package["records"]) };
        let mut v = self.create_space_from_html(
            base, package["html"].as_str().unwrap_or(""), manifest, records)?;
        v["message"] = json!("Space 已匯入（新檔案，不覆寫既有 Space）");
        Ok(v)
    }

    /// 對話/UI 修改 Space 設定：寫入 items 表 kind=config（範本頁面讀取），
    /// 無資料層時自動建立通用資料層。版面大改由 agent 用 space 工具改 HTML。
    pub(super) fn customize_space(&self, rel: &str, title: Option<&str>, subtitle: Option<&str>,
                       accent: Option<&str>) -> Result<Value, String> {
        self.space_gate(rel, true)?;
        if crate::v13::load_manifest(&self.home, rel).ok().flatten().is_none() {
            crate::v13::apply_space_data(&self.home, rel, &Self::generic_space_manifest())?;
        }
        let rows = crate::v13::records_query(&self.home, rel, "items",
            &json!({"kind": "config"}), "id asc", 10, 0)
            .map(|q| q["rows"].as_array().cloned().unwrap_or_default())
            .unwrap_or_default();
        let existing = rows.first().cloned();
        let mut cfg: Value = existing.as_ref()
            .and_then(|r| r["data"].as_str())
            .and_then(|d| serde_json::from_str(d).ok())
            .unwrap_or_else(|| json!({}));
        if let Some(t) = title { cfg["title"] = json!(t); }
        if let Some(s) = subtitle { cfg["subtitle"] = json!(s); }
        if let Some(a) = accent {
            if !(a.starts_with('#') && a.len() == 7
                && a[1..].chars().all(|c| c.is_ascii_hexdigit())) {
                return Err("主色格式應為 #rrggbb".into());
            }
            cfg["accent"] = json!(a);
        }
        let record = json!({
            "kind": "config",
            "title": cfg["title"].as_str().unwrap_or(""),
            "body": cfg["subtitle"].as_str().unwrap_or(""),
            "status": "", "tag": "", "due": "", "sort": 0,
            "data": cfg.to_string(),
        });
        match existing.and_then(|r| r["id"].as_i64()) {
            Some(id) => { crate::v13::records_update(&self.home, rel, "items", id, &record)?; }
            None => { crate::v13::records_create(&self.home, rel, "items", &record)?; }
        }
        self.broadcast("*", json!({"type": "space-customized", "path": rel}));
        Ok(json!({"ok": true, "path": rel, "config": cfg,
            "message": "Space 設定已更新，重新開啟該 Space 即可看到新標題/副標/主色"}))
    }

}

/// v0.7 Space 狀態路徑驗證：只允許 workspace/spaces/ 下的 HTML space，
/// 防 bridge/呼叫端把 state 寫到任意檔案。bridge 內 space 不傳 path，
/// 由 parent 以自己開啟的 space 路徑為準（見 docs/parity 與 UI bridge）。
pub fn validate_space_state_path(rel: &str) -> Result<(), String> {
    let lower = rel.to_lowercase();
    if rel.contains("..") || rel.contains('\\') || rel.starts_with('/')
        || !rel.starts_with("workspace/spaces/")
        || !(lower.ends_with(".html") || lower.ends_with(".htm"))
    {
        return Err(format!(
            "space state 路徑不合法「{}」：只允許 workspace/spaces/ 下的 .html space", rel));
    }
    Ok(())
}

/// v0.7 Space postMessage bridge 協定解析（UI parent 端同形狀）：
/// space 送 {meowse:"space-state", id, op:"get"|"set", state?}；
/// 不接受 space 自報 path（parent 用自己開啟的路徑，防冒名讀寫別的 space）。
/// 回傳 (request id, op)。
pub fn space_bridge_op(msg: &Value) -> Result<(String, String), String> {
    if msg["meowse"].as_str() != Some("space-state") {
        return Err("不是 space-state bridge 訊息".into());
    }
    let id = msg["id"].as_str().unwrap_or("");
    if id.is_empty() || id.len() > 128 {
        return Err("bridge 訊息缺 request id".into());
    }
    let op = msg["op"].as_str().unwrap_or("");
    if !["get", "set"].contains(&op) {
        return Err(format!("bridge op「{}」不支援：只能 get / set", op));
    }
    Ok((id.to_string(), op.to_string()))
}

pub fn slugify(name: &str) -> String {
    name.trim().to_lowercase().chars()
        .map(|c| if c.is_alphanumeric() || ('\u{4e00}'..='\u{9fff}').contains(&c) { c } else { '-' })
        .collect::<String>().trim_matches('-').to_string()
}
