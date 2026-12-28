// Phase3 拆分：自 src/mcp.rs 機械搬移，行為不變。
#[allow(unused_imports)]
use super::*;


// ---------------------------------------------------------------------------
// Manager：連線池 + 狀態 + 工具清單快取
// ---------------------------------------------------------------------------

#[derive(Clone, Default)]
struct ServerStatus {
    pub(crate) state: String, // unknown | connected | error
    pub(crate) detail: String,
    pub(crate) tools: Vec<Value>,
    pub(crate) server_info: Value,
    pub(crate) capabilities: Value,
    pub(crate) protocol_version: String,
    pub(crate) stderr_tail: String,
}


pub struct McpManager {
    pub home: PathBuf,
    conns: Mutex<HashMap<String, Arc<Conn>>>,
    status: Mutex<HashMap<String, ServerStatus>>,
}


impl McpManager {
    pub fn new(home: PathBuf) -> McpManager {
        McpManager { home, conns: Mutex::new(HashMap::new()), status: Mutex::new(HashMap::new()) }
    }

    pub fn servers(&self) -> Result<(Vec<ServerCfg>, bool), String> {
        load_config(&self.home)
    }

    pub fn find(&self, name: &str) -> Result<ServerCfg, McpError> {
        let (servers, _) = self.servers().map_err(McpError::config)?;
        servers
            .into_iter()
            .find(|s| s.name == name)
            .ok_or_else(|| McpError::config(format!("找不到 MCP server「{}」", name)))
    }

    /// 設定變更後清掉連線與狀態（stdio 程序 kill，下次使用重連）
    pub fn invalidate(&self) {
        let conns: Vec<Arc<Conn>> = self.conns.lock_recover().drain().map(|(_, c)| c).collect();
        for c in conns {
            c.kill();
        }
        self.status.lock_recover().clear();
    }

    fn connect(&self, cfg: &ServerCfg, force: bool) -> Result<Arc<Conn>, McpError> {
        if !cfg.unsupported_tls.is_empty() {
            return Err(McpError::new(
                "tls_unsupported",
                format!("MCP server「{}」設定含未支援的 TLS 欄位：{}",
                    cfg.name, cfg.unsupported_tls.join("、")),
                TLS_UNSUPPORTED_NOTE,
            ));
        }
        if !force {
            if let Some(c) = self.conns.lock_recover().get(&cfg.name).cloned() {
                if c.alive() {
                    return Ok(c);
                }
            }
        }
        if let Some(old) = self.conns.lock_recover().remove(&cfg.name) {
            old.kill();
        }
        let conn = if cfg.transport() == "http" {
            Conn::Http(HttpConn::new(cfg, &self.home)?)
        } else {
            Conn::Stdio(StdioConn::spawn(cfg)?)
        };
        let timeout = cfg.timeout();
        let init = conn.request("initialize", initialize_params(), timeout).map_err(|e| {
            conn.kill();
            e
        })?;
        let negotiated = init["protocolVersion"]
            .as_str()
            .unwrap_or(PROTOCOL_VERSION)
            .to_string();
        if let Conn::Http(h) = &conn {
            *h.protocol_version.lock_recover() = negotiated.clone();
        }
        conn.notify("notifications/initialized", timeout)?;
        {
            let mut st = self.status.lock_recover();
            let entry = st.entry(cfg.name.clone()).or_default();
            entry.server_info = init.get("serverInfo").cloned().unwrap_or(json!(null));
            entry.capabilities = init.get("capabilities").cloned().unwrap_or(json!({}));
            entry.protocol_version = negotiated;
        }
        let conn = Arc::new(conn);
        self.conns.lock_recover().insert(cfg.name.clone(), conn.clone());
        Ok(conn)
    }

    fn list_tools_conn(&self, cfg: &ServerCfg, conn: &Conn) -> Result<Vec<Value>, McpError> {
        let mut tools = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let params = match &cursor {
                Some(c) => json!({"cursor": c}),
                None => json!({}),
            };
            let result = conn.request("tools/list", params, cfg.timeout())?;
            if let Some(arr) = result["tools"].as_array() {
                tools.extend(arr.iter().cloned());
            }
            cursor = result["nextCursor"].as_str().map(|s| s.to_string());
            if cursor.is_none() || tools.len() > 1000 {
                break;
            }
        }
        Ok(tools)
    }

    fn decorate_tools(&self, cfg: &ServerCfg, tools: &[Value]) -> Vec<Value> {
        tools
            .iter()
            .map(|t| {
                json!({
                    "name": t["name"],
                    "description": t["description"].as_str().unwrap_or(""),
                    "inputSchema": t.get("inputSchema").cloned().unwrap_or(json!({"type":"object"})),
                    "annotations": t.get("annotations").cloned().unwrap_or(json!(null)),
                    "readOnly": tool_is_read_only(t),
                    "permission": effective_permission(cfg, t),
                    "server": cfg.name,
                })
            })
            .collect()
    }

    /// v0.15 降級狀態：目前 error 狀態的 server 名稱（狀態列用）
    pub(crate) fn degraded_servers(&self) -> Vec<String> {
        self.status.lock_recover().iter()
            .filter(|(_, st)| st.state == "error")
            .map(|(n, _)| n.clone()).collect()
    }

    fn record_error(&self, name: &str, e: &McpError, stderr_tail: String) {
        let mut st = self.status.lock_recover();
        let entry = st.entry(name.to_string()).or_default();
        entry.state = "error".into();
        entry.detail = format!("{}（{}）", e.message, e.hint);
        if !stderr_tail.is_empty() {
            entry.stderr_tail = stderr_tail;
        }
    }

    /// 測試連線：強制重連 + initialize + tools/list
    pub fn test(&self, name: &str) -> Value {
        let cfg = match self.find(name) {
            Ok(c) => c,
            Err(e) => return e.to_json(),
        };
        match self.connect(&cfg, true).and_then(|conn| {
            let tools = self.list_tools_conn(&cfg, &conn)?;
            Ok((conn, tools))
        }) {
            Ok((conn, tools)) => {
                let decorated = self.decorate_tools(&cfg, &tools);
                let (server_info, pv, capabilities) = {
                    let mut st = self.status.lock_recover();
                    let entry = st.entry(cfg.name.clone()).or_default();
                    entry.state = "connected".into();
                    entry.detail = format!("已連接，{} 個工具", tools.len());
                    if cfg.tls_insecure_skip_verify && cfg.url.trim().starts_with("https://") {
                        entry.detail.push_str("；⚠ TLS 憑證驗證已跳過（tlsInsecureSkipVerify），連線身分未驗證");
                    }
                    entry.tools = tools;
                    entry.stderr_tail = conn.stderr_tail();
                    (
                        entry.server_info.clone(),
                        entry.protocol_version.clone(),
                        entry.capabilities.clone(),
                    )
                };
                json!({"ok": true, "server": cfg.name, "serverInfo": server_info,
                       "protocolVersion": pv, "tools": decorated,
                       "capabilities": capabilities,
                       "resourcesSupported": capabilities.get("resources").is_some(),
                       "promptsSupported": capabilities.get("prompts").is_some(),
                       "tls": tls_status_json(&cfg)})
            }
            Err(e) => {
                let tail = self
                    .conns
                    .lock()
                    .unwrap()
                    .get(name)
                    .map(|c| c.stderr_tail())
                    .unwrap_or_default();
                self.record_error(name, &e, tail.clone());
                let mut v = e.to_json();
                v["server"] = json!(name);
                v["stderrTail"] = json!(tail);
                v
            }
        }
    }

    /// 取得某 server 工具清單（必要時連線；已連線用快取，force 重新列）
    pub fn tools(&self, name: &str, force: bool) -> Result<Vec<Value>, McpError> {
        let cfg = self.find(name)?;
        if !force {
            let st = self.status.lock_recover();
            if let Some(s) = st.get(name) {
                if s.state == "connected" && !s.tools.is_empty() {
                    return Ok(self.decorate_tools(&cfg, &s.tools));
                }
            }
        }
        let conn = self.connect(&cfg, false)?;
        let tools = self.list_tools_conn(&cfg, &conn).map_err(|e| {
            self.record_error(name, &e, conn.stderr_tail());
            e
        })?;
        {
            let mut st = self.status.lock_recover();
            let entry = st.entry(name.to_string()).or_default();
            entry.state = "connected".into();
            entry.detail = format!("已連接，{} 個工具", tools.len());
            entry.tools = tools.clone();
        }
        Ok(self.decorate_tools(&cfg, &tools))
    }

    /// v0.23.1 B6：只回已連線快取的工具清單，絕不 spawn/連線
    /// （GET 語意：只是看，不該有副作用）。未連線回空清單+標示。
    pub(crate) fn cached_tools(&self, name: &str) -> Result<Vec<Value>, McpError> {
        let cfg = self.find(name)?;
        let st = self.status.lock_recover();
        match st.get(name) {
            Some(s) if s.state == "connected" => Ok(self.decorate_tools(&cfg, &s.tools)),
            _ => Ok(Vec::new()),
        }
    }

    /// B6：全部啟用 server 的快取工具（GET 用，不連線）
    pub(crate) fn cached_all_tools(&self) -> Value {
        let (servers, _) = self.servers().unwrap_or_default();
        let out: Vec<Value> = servers.iter().filter(|s| s.enabled).map(|cfg| {
            let tools = self.cached_tools(&cfg.name).unwrap_or_default();
            json!({"server": cfg.name, "transport": cfg.transport(),
                   "allowBackground": cfg.allow_background, "tools": tools,
                   "cachedOnly": true})
        }).collect();
        json!({"servers": out, "cachedOnly": true,
               "note": "GET 只回已連線快取，不主動連線；要連線列工具請 POST /api/mcp/tools"})
    }

    /// 所有啟用 server 的工具（給 agent meowse_mcp_list）；連不上的誠實標示錯誤
    pub(crate) fn all_tools(&self) -> Value {
        let (servers, _) = self.servers().unwrap_or_default();
        let mut out = Vec::new();
        for cfg in servers.iter().filter(|s| s.enabled) {
            match self.tools(&cfg.name, false) {
                Ok(tools) => out.push(json!({
                    "server": cfg.name, "transport": cfg.transport(),
                    "allowBackground": cfg.allow_background, "tools": tools,
                })),
                Err(e) => out.push(json!({
                    "server": cfg.name, "transport": cfg.transport(),
                    "allowBackground": cfg.allow_background, "tools": [],
                    "error": e.message, "errorKind": e.kind, "hint": e.hint,
                })),
            }
        }
        json!({"servers": out})
    }

    /// 原始呼叫（權限判定由呼叫端做完）；結果截斷
    pub fn call_raw(
        &self,
        cfg: &ServerCfg,
        tool: &str,
        arguments: Value,
    ) -> Result<Value, McpError> {
        let conn = self.connect(cfg, false)?;
        let params = json!({"name": tool, "arguments": arguments});
        match conn.request("tools/call", params, cfg.timeout()) {
            Ok(result) => {
                let (result, truncated) = truncate_result(result, cfg.result_limit_chars);
                Ok(json!({"ok": true, "server": cfg.name, "tool": tool,
                          "result": result, "truncated": truncated}))
            }
            Err(e) => {
                if e.kind == "process_died" || e.kind == "connect" {
                    if let Some(old) = self.conns.lock_recover().remove(&cfg.name) {
                        old.kill();
                    }
                    self.record_error(&cfg.name, &e, conn.stderr_tail());
                }
                Err(e)
            }
        }
    }


    /// resources/prompts 操作權限：預設 allow（唯讀），可用 toolPermissions
    /// 以操作名覆寫（"resources/list"、"resources/read"、"prompts/list"、
    /// "prompts/get"，或群組鍵 "resources"/"prompts"）設 ask/deny。
    pub fn capability_permission(cfg: &ServerCfg, op: &str) -> String {
        let group = op.split('/').next().unwrap_or(op);
        for key in [op, group] {
            if let Some(p) = cfg.tool_permissions.get(key) {
                let p = p.to_lowercase();
                if ["allow", "ask", "deny"].contains(&p.as_str()) {
                    return p;
                }
            }
        }
        "allow".into()
    }

    /// 權限閘門前置檢查（app 層 ask 卡用）：deny 與背景 ask/未開放背景
    /// 直接 Err；回傳 "allow" 或 "ask"（ask 時 app 須跳核准卡後才呼叫 raw）。
    pub fn check_capability(
        &self,
        cfg: &ServerCfg,
        op: &str,
        background: bool,
    ) -> Result<String, McpError> {
        if background && !cfg.allow_background {
            return Err(McpError::new(
                "background_denied",
                format!("MCP server「{}」未開放背景排程使用", cfg.name),
                "在 MCP 管理頁開啟「背景排程可用」才允許排程/子代理呼叫。",
            ));
        }
        let perm = Self::capability_permission(cfg, op);
        match perm.as_str() {
            "deny" => Err(McpError::new(
                "denied",
                format!("{}.{} 權限為 deny，已阻擋", cfg.name, op),
                "到 MCP 管理頁調整 toolPermissions 後再試。",
            )),
            "ask" if background => Err(McpError::new(
                "background_denied",
                format!("{}.{} 需要核准，背景任務不能跳核准卡，已阻擋", cfg.name, op),
                "在主對話手動執行，或把該操作權限改為 allow（請評估風險）。",
            )),
            _ => Ok(perm),
        }
    }

    fn unsupported_rewrite(&self, cfg: &ServerCfg, op: &str, e: McpError) -> McpError {
        if e.kind == "unsupported" {
            McpError::new(
                "unsupported",
                format!("MCP server「{}」不支援 {}（未提供此能力）", cfg.name, op),
                "此 server 只提供部分能力（常見只有 tools）；改用它有提供的功能，或確認 server 版本/設定有開啟此能力。",
            )
        } else {
            e
        }
    }

    fn paged_list(
        &self,
        cfg: &ServerCfg,
        method: &str,
        key: &str,
    ) -> Result<Vec<Value>, McpError> {
        let conn = self.connect(cfg, false)?;
        let mut out = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let params = match &cursor {
                Some(c) => json!({"cursor": c}),
                None => json!({}),
            };
            let result = conn
                .request(method, params, cfg.timeout())
                .map_err(|e| self.unsupported_rewrite(cfg, method, e))?;
            if let Some(arr) = result[key].as_array() {
                out.extend(arr.iter().cloned());
            }
            cursor = result["nextCursor"].as_str().map(|s| s.to_string());
            if cursor.is_none() || out.len() > 1000 {
                break;
            }
        }
        Ok(out)
    }

    /// resources/list（+ templates 最佳努力附帶）。deny 權限直接擋。
    pub fn resources(&self, name: &str) -> Result<Value, McpError> {
        let cfg = self.find(name)?;
        self.check_capability(&cfg, "resources/list", false)?;
        let resources = self.paged_list(&cfg, "resources/list", "resources")?;
        // templates 不支援不算錯誤（誠實附空清單＋標示）
        let (templates, templates_supported) =
            match self.paged_list(&cfg, "resources/templates/list", "resourceTemplates") {
                Ok(t) => (t, true),
                Err(e) if e.kind == "unsupported" => (vec![], false),
                Err(e) => return Err(e),
            };
        Ok(json!({"ok": true, "server": cfg.name, "resources": resources,
                  "resourceTemplates": templates,
                  "resourceTemplatesSupported": templates_supported}))
    }

    /// resources/read 原始呼叫（deny 擋；ask/背景由 app 先 check_capability）。
    pub fn resource_read_raw(&self, cfg: &ServerCfg, uri: &str) -> Result<Value, McpError> {
        self.check_capability(cfg, "resources/read", false)?;
        if uri.trim().is_empty() {
            return Err(McpError::config("resources/read 需要 uri".into()));
        }
        let conn = self.connect(cfg, false)?;
        let result = conn
            .request("resources/read", json!({"uri": uri}), cfg.timeout())
            .map_err(|e| self.unsupported_rewrite(cfg, "resources/read", e))?;
        let (result, truncated) = truncate_deep(result, cfg.result_limit_chars);
        Ok(json!({"ok": true, "server": cfg.name, "uri": uri,
                  "result": result, "truncated": truncated}))
    }

    /// prompts/list。deny 權限直接擋。
    pub fn prompts(&self, name: &str) -> Result<Value, McpError> {
        let cfg = self.find(name)?;
        self.check_capability(&cfg, "prompts/list", false)?;
        let prompts = self.paged_list(&cfg, "prompts/list", "prompts")?;
        Ok(json!({"ok": true, "server": cfg.name, "prompts": prompts}))
    }

    /// prompts/get 原始呼叫（deny 擋；ask/背景由 app 先 check_capability）。
    pub fn prompt_get_raw(
        &self,
        cfg: &ServerCfg,
        prompt: &str,
        arguments: Value,
    ) -> Result<Value, McpError> {
        self.check_capability(cfg, "prompts/get", false)?;
        if prompt.trim().is_empty() {
            return Err(McpError::config("prompts/get 需要 prompt 名稱".into()));
        }
        let conn = self.connect(cfg, false)?;
        let result = conn
            .request(
                "prompts/get",
                json!({"name": prompt, "arguments": arguments}),
                cfg.timeout(),
            )
            .map_err(|e| self.unsupported_rewrite(cfg, "prompts/get", e))?;
        let (result, truncated) = truncate_deep(result, cfg.result_limit_chars);
        Ok(json!({"ok": true, "server": cfg.name, "prompt": prompt,
                  "result": result, "truncated": truncated}))
    }

    /// UI 列表 JSON（含狀態與快取工具）
    pub fn list_json(&self) -> Value {
        let path = config_path(&self.home);
        match self.servers() {
            Ok((servers, exists)) => {
                let st = self.status.lock_recover();
                let list: Vec<Value> = servers
                    .iter()
                    .map(|cfg| {
                        let mut v = cfg.masked_json();
                        let s = st.get(&cfg.name);
                        let (state, detail, tools) = if !cfg.enabled {
                            ("disabled", "未啟用".to_string(), vec![])
                        } else if let Some(s) = s {
                            (
                                if s.state.is_empty() { "unknown" } else { s.state.as_str() },
                                s.detail.clone(),
                                self.decorate_tools(cfg, &s.tools),
                            )
                        } else {
                            ("unknown", "尚未測試連線".to_string(), vec![])
                        };
                        v["status"] = json!(state);
                        v["statusDetail"] = json!(detail);
                        v["toolCount"] = json!(tools.len());
                        v["tools"] = json!(tools);
                        v["serverInfo"] =
                            s.map(|x| x.server_info.clone()).unwrap_or(json!(null));
                        let caps = s.map(|x| x.capabilities.clone()).unwrap_or(json!({}));
                        v["resourcesSupported"] = json!(caps.get("resources").is_some());
                        v["promptsSupported"] = json!(caps.get("prompts").is_some());
                        v["capabilities"] = caps;
                        v["tls"] = tls_status_json(cfg);
                        v["protocolVersion"] =
                            json!(s.map(|x| x.protocol_version.clone()).unwrap_or_default());
                        v["stderrTail"] =
                            json!(s.map(|x| x.stderr_tail.clone()).unwrap_or_default());
                        v
                    })
                    .collect();
                json!({"configPath": path.display().to_string(), "exists": exists,
                       "parseError": "", "servers": list})
            }
            Err(e) => json!({"configPath": path.display().to_string(), "exists": true,
                             "parseError": e, "servers": []}),
        }
    }

    /// doctor 用摘要（不主動連線，只報設定與已知狀態；test=true 時逐一測啟用者）
    pub fn doctor_json(&self, test: bool) -> Value {
        let (servers, exists) = self.servers().unwrap_or_default();
        let mut rows = Vec::new();
        for cfg in &servers {
            if test && cfg.enabled {
                let _ = self.test(&cfg.name);
            }
            let st = self.status.lock_recover();
            let s = st.get(&cfg.name);
            rows.push(json!({
                "name": cfg.name, "transport": cfg.transport(), "enabled": cfg.enabled,
                "allowBackground": cfg.allow_background,
                "status": if !cfg.enabled { "disabled" }
                          else { s.map(|x| x.state.as_str()).filter(|x| !x.is_empty()).unwrap_or("unknown") },
                "toolCount": s.map(|x| x.tools.len()).unwrap_or(0),
                "detail": s.map(|x| x.detail.clone()).unwrap_or_default(),
                "resourcesSupported": s.map(|x| x.capabilities.get("resources").is_some()).unwrap_or(false),
                "promptsSupported": s.map(|x| x.capabilities.get("prompts").is_some()).unwrap_or(false),
                "tls": tls_status_json(cfg),
            }));
        }
        json!({"configPath": config_path(&self.home).display().to_string(),
               "exists": exists, "tlsBackend": tls_backend_name(), "servers": rows})
    }
}
