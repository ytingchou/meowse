//! app::api_tools — mcp / browser / skills / connectors 路由（Phase2 自 handle_api 按領域抽出）。
//! arm pattern 與本體逐字搬移，僅以 Some(...) 包裝回傳、
//! `return X` 改 `return Some(X)`；未命中回 None 由 handle_api 續派。

#[allow(unused_imports)]
use super::*;
use super::api::{api_err, api_ok, ApiCtx};
use super::backup::mask_value;

impl App {
    /// mcp（Phase2 自 handle_api 抽出，arm 本體逐字搬移）
    pub(super) fn api_mcp(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        if let Some(r) = self.api_mcp_a(ctx) { return Some(r); }
        if let Some(r) = self.api_mcp_b(ctx) { return Some(r); }
        if let Some(r) = self.api_mcp_c(ctx) { return Some(r); }
        None
    }

    /// Phase5：api_mcp 分組 1/3（arm 逐字搬移，順序不變）
    fn api_mcp_a(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let req = ctx.req;
        let body = &ctx.body;
        let err = api_err;
        let ok = api_ok;
        match (ctx.req.method.as_str(), ctx.seg) {
            ("GET", ["api", "mcp"]) => Some(ok(self.mcp.list_json())),
            ("PUT", ["api", "mcp"]) | ("POST", ["api", "mcp"]) => self.api_mcp_a_arm1(ctx),
            ("POST", ["api", "mcp", "test"]) => Some({
                let name = body["name"].as_str().unwrap_or("");
                if name.is_empty() {
                    err("需要 server 名稱")
                } else {
                    ok(self.mcp.test(name))
                }
            }),
            ("GET", ["api", "mcp", "tools"]) => Some({
                match req.query.get("server") {
                    Some(name) if !name.is_empty() => match self.mcp.cached_tools(name) {
                        Ok(tools) => ok(json!({"servers": [{
                            "server": name, "tools": tools, "cachedOnly": true,
                        }], "cachedOnly": true})),
                        Err(e) => Response::json(400, &e.to_json()),
                    },
                    _ => ok(self.mcp.cached_all_tools()),
                }
            }),
            ("POST", ["api", "mcp", "tools"]) => Some({
                let name = body["server"].as_str().unwrap_or("");
                if !name.is_empty() {
                    match self.mcp.tools(name, false) {
                        Ok(tools) => ok(json!({"servers": [{
                            "server": name, "tools": tools,
                        }]})),
                        Err(e) => Response::json(400, &e.to_json()),
                    }
                } else {
                    ok(self.mcp.all_tools())
                }
            }),
            _ => None,
        }
    }

    /// Phase5：api_mcp_a arm 抽出（本體逐字搬移）
    fn api_mcp_a_arm1(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let body = &ctx.body;
        let err = api_err;
        let ok = api_ok;
        Some({
                let Some(list) = body["servers"].as_array() else {
                    return Some( err("格式錯誤：需要 {servers:[...]}"));
                };
                let (old, _) = self.mcp.servers().unwrap_or_default();
                let servers = mcp::servers_from_ui(list, &old);
                // 名稱重複檢查
                let mut names: Vec<&str> = servers.iter().map(|x| x.name.as_str()).collect();
                names.sort();
                if names.windows(2).any(|w| w[0] == w[1]) {
                    return Some( err("MCP server 名稱不可重複"));
                }
                match mcp::save_config(&self.home, &servers) {
                    Ok(()) => {
                        self.mcp.invalidate();
                        ok(self.mcp.list_json())
                    }
                    Err(e) => err(&e),
                }
            })
    }

    /// Phase5：api_mcp 分組 2/3（arm 逐字搬移，順序不變）
    fn api_mcp_b(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let body = &ctx.body;
        let ok = api_ok;
        match (ctx.req.method.as_str(), ctx.seg) {
            ("POST", ["api", "mcp", "call"]) => self.api_mcp_b_arm1(ctx),
            ("POST", ["api", "mcp", "resources"]) => Some({
                let server=body["server"].as_str().unwrap_or("").to_string();
                let chat_id=body["chatId"].as_str().unwrap_or("").to_string();
                let background=body["background"].as_bool().unwrap_or(false);
                match self.mcp_capability_gated(&server,"resources/list",&chat_id,background).and_then(|_|self.mcp.resources(&server)) {
                    Ok(v)=>ok(v), Err(e)=>Response::json(if e.kind=="denied"||e.kind=="background_denied"{403}else{400},&e.to_json())
                }
            }),
            ("POST", ["api", "mcp", "resource-read"]) => Some({
                let server=body["server"].as_str().unwrap_or("").to_string();
                let uri=body["uri"].as_str().unwrap_or("").to_string();
                let chat_id=body["chatId"].as_str().unwrap_or("").to_string();
                let background=body["background"].as_bool().unwrap_or(false);
                match self.mcp_capability_gated(&server,"resources/read",&chat_id,background).and_then(|cfg|self.mcp.resource_read_raw(&cfg,&uri)) {
                    Ok(v)=>ok(v), Err(e)=>Response::json(if e.kind=="denied"||e.kind=="background_denied"{403}else{400},&e.to_json())
                }
            }),
            ("POST", ["api", "mcp", "prompts"]) => Some({
                let server=body["server"].as_str().unwrap_or("").to_string();
                let chat_id=body["chatId"].as_str().unwrap_or("").to_string();
                let background=body["background"].as_bool().unwrap_or(false);
                match self.mcp_capability_gated(&server,"prompts/list",&chat_id,background).and_then(|_|self.mcp.prompts(&server)) {
                    Ok(v)=>ok(v), Err(e)=>Response::json(if e.kind=="denied"||e.kind=="background_denied"{403}else{400},&e.to_json())
                }
            }),
            _ => None,
        }
    }

    /// Phase5：api_mcp_b arm 抽出（本體逐字搬移）
    fn api_mcp_b_arm1(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let body = &ctx.body;
        let err = api_err;
        let ok = api_ok;
        Some({
                let server = body["server"].as_str().unwrap_or("").to_string();
                let tool = body["tool"].as_str().unwrap_or("").to_string();
                let arguments = body.get("arguments").cloned().unwrap_or(json!({}));
                let chat_id = body["chatId"].as_str().unwrap_or("").to_string();
                let background = body["background"].as_bool().unwrap_or(false);
                if server.is_empty() || tool.is_empty() {
                    err("需要 server 與 tool")
                } else {
                    match self.mcp_call_gated(&server, &tool, arguments, &chat_id, background) {
                        Ok(v) => ok(v),
                        Err(e) => {
                            let status = if e.kind == "denied" || e.kind == "background_denied" {
                                403
                            } else {
                                400
                            };
                            Response::json(status, &e.to_json())
                        }
                    }
                }
            })
    }

    /// Phase5：api_mcp 分組 3/3（arm 逐字搬移，順序不變）
    fn api_mcp_c(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let body = &ctx.body;
        let err = api_err;
        let ok = api_ok;
        match (ctx.req.method.as_str(), ctx.seg) {
            ("POST", ["api", "mcp", "prompt-get"]) => Some({
                let server=body["server"].as_str().unwrap_or("").to_string();
                let prompt=body["prompt"].as_str().unwrap_or("").to_string();
                let arguments=body.get("arguments").cloned().unwrap_or(json!({}));
                let chat_id=body["chatId"].as_str().unwrap_or("").to_string();
                let background=body["background"].as_bool().unwrap_or(false);
                match self.mcp_capability_gated(&server,"prompts/get",&chat_id,background).and_then(|cfg|self.mcp.prompt_get_raw(&cfg,&prompt,arguments)) {
                    Ok(v)=>ok(v), Err(e)=>Response::json(if e.kind=="denied"||e.kind=="background_denied"{403}else{400},&e.to_json())
                }
            }),
            ("DELETE", ["api", "mcp", "servers", name]) => Some({
                let (old, _) = self.mcp.servers().unwrap_or_default();
                let servers: Vec<_> = old.into_iter().filter(|x| &x.name != name).collect();
                match mcp::save_config(&self.home, &servers) {
                    Ok(()) => {
                        self.mcp.invalidate();
                        ok(self.mcp.list_json())
                    }
                    Err(e) => err(&e),
                }
            }),
            _ => None,
        }
    }

    /// browser / skills / connectors（Phase2 自 handle_api 抽出，arm 本體逐字搬移）
    pub(super) fn api_browser_skills(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        if let Some(r) = self.api_browser_skills_a(ctx) { return Some(r); }
        if let Some(r) = self.api_browser_skills_b(ctx) { return Some(r); }
        if let Some(r) = self.api_browser_skills_c(ctx) { return Some(r); }
        None
    }

    /// Phase5：api_browser_skills 分組 1/3（arm 逐字搬移，順序不變）
    fn api_browser_skills_a(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let body = &ctx.body;
        let ok = api_ok;
        match (ctx.req.method.as_str(), ctx.seg) {
            ("GET", ["api", "browser"]) => Some({
                let mut v = self.browser.status_json();
                let perms = self.browser_permissions_json();
                v["permissions"] = perms.clone();
                v["visit"] = perms["visit"].clone();
                v["download"] = perms["download"].clone();
                v["upload"] = perms["upload"].clone();
                v["credentialFill"] = perms["credentialFill"].clone();
                ok(v)
            }),
            ("POST", ["api", "browser", "start"]) => Some({
                match self.browser.start(body["headless"].as_bool(), "user") {
                    Ok(v) => ok(v),
                    Err(e) => Response::json(400, &e.to_json()),
                }
            }),
            ("POST", ["api", "browser", "stop"]) => Some({
                match self.browser.stop("user") {
                    Ok(v) => ok(v),
                    Err(e) => Response::json(400, &e.to_json()),
                }
            }),
            ("POST", ["api", "browser", "action"]) => self.api_browser_skills_a_arm1(ctx),
            ("PUT", ["api", "browser", "permissions"])
            | ("POST", ["api", "browser", "permissions"]) => Some({
                let host = body["host"].as_str().unwrap_or("");
                let permission = body["permission"].as_str();
                match self.browser.set_permission(host, permission) {
                    Ok(v) => ok(v),
                    Err(e) => Response::json(400, &e.to_json()),
                }
            }),
            _ => None,
        }
    }

    /// Phase5：api_browser_skills_a arm 抽出（本體逐字搬移）
    fn api_browser_skills_a_arm1(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let body = &ctx.body;
        let err = api_err;
        let ok = api_ok;
        Some({
                let action = body["action"].as_str().unwrap_or("").to_string();
                if action.is_empty() {
                    err("需要 action")
                } else {
                    let params = body.get("params").cloned().unwrap_or(json!({}));
                    let chat_id = body["chatId"].as_str().unwrap_or("").to_string();
                    let background = body["background"].as_bool().unwrap_or(false);
                    let manual = body["manual"].as_bool().unwrap_or(false);
                    match self.browser_action_gated(&action, params, &chat_id, background, manual) {
                        Ok(v) => ok(v),
                        Err(e) => {
                            let status = if e.kind == "denied" || e.kind == "takeover" {
                                403
                            } else {
                                400
                            };
                            Response::json(status, &e.to_json())
                        }
                    }
                }
            })
    }

    /// Phase5：api_browser_skills 分組 2/3（arm 逐字搬移，順序不變）
    fn api_browser_skills_b(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let req = ctx.req;
        let body = &ctx.body;
        let err = api_err;
        let ok = api_ok;
        match (ctx.req.method.as_str(), ctx.seg) {
            ("PUT", ["api", "browser", "config"])
            | ("POST", ["api", "browser", "config"]) => Some({
                if let Err(e) = self.save_browser_permissions(&body) {
                    return Some( err(&e));
                }
                match self.browser.update_config(&body) {
                    Ok(mut v) => {
                        v["permissions"] = self.browser_permissions_json();
                        ok(v)
                    }
                    Err(e) => Response::json(400, &e.to_json()),
                }
            }),
            ("GET", ["api", "skills"]) => Some(ok(json!(self.list_skills()))),
            ("POST", ["api", "skills", "toggle"]) => Some({
                let name = body["name"].as_str().unwrap_or("").trim().to_string();
                let enabled = body["enabled"].as_bool().unwrap_or(true);
                match self.toggle_skill(&name, enabled) {
                    Ok(v) => ok(v),
                    Err(e) => err(&e),
                }
            }),
            ("GET", ["api", "skills", "preview"]) => Some({
                let name = req.query.get("name").cloned().unwrap_or_default();
                match self.skill_preview(&name) {
                    Ok(v) => ok(v),
                    Err(e) => err(&e),
                }
            }),
            ("GET", ["api", "skills", "export"]) => Some({
                let name = req.query.get("name").cloned().unwrap_or_default();
                match self.skill_export(&name) {
                    Ok(v) => ok(v),
                    Err(e) => err(&e),
                }
            }),
            ("POST", ["api", "skills", "import"]) => Some({
                let name = body["name"].as_str().unwrap_or("").trim().to_string();
                let content = body["content"].as_str().unwrap_or("").to_string();
                let overwrite = body["overwrite"].as_bool().unwrap_or(false);
                match self.skill_import(&name, &content, overwrite) {
                    Ok(v) => ok(v),
                    Err(e) => err(&e),
                }
            }),
            ("GET", ["api", "connectors"]) => Some({
                let store = self.store.lock_recover();
                ok(json!(store.db.connectors.iter().map(mask_value).collect::<Vec<_>>()))
            }),
            _ => None,
        }
    }

    /// Phase5：api_browser_skills 分組 3/3（arm 逐字搬移，順序不變）
    fn api_browser_skills_c(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let body = &ctx.body;
        let err = api_err;
        let ok = api_ok;
        match (ctx.req.method.as_str(), ctx.seg) {
            ("PUT", ["api", "connectors"]) => Some({
                let mut store = self.store.lock_recover();
                if let Some(list) = body["connectors"].as_array() {
                    store.db.connectors = list.clone();
                    store.save();
                    ok(json!({"ok":true}))
                } else {
                    err("格式錯誤")
                }
            }),
            _ => None,
        }
    }
}
