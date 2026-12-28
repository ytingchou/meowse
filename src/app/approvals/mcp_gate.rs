//! Phase5：自 approvals.rs 逐字搬移（行為不變）。
#[allow(unused_imports)]
use crate::app::*;

impl App {

/// Phase5：階段抽出（本體逐字搬移，行為不變）
fn mcp_permission_gate(&self, permission: &str, server: &str, tool: &str, background: bool, chat_id: &str, connector_perm: &str, tool_def: &Value, arguments: &Value) -> Result<(), McpError> {
        match permission {
            "deny" => {
                return Err(McpError {
                    kind: "denied".into(),
                    message: format!("工具 {}.{} 權限為 deny，已阻擋", server, tool),
                    hint: "到 MCP 管理頁調整該工具權限。".into(),
                })
            }
            "ask" => {
                if background {
                    return Err(McpError {
                        kind: "background_denied".into(),
                        message: format!(
                            "工具 {}.{} 需要核准，背景任務不能跳核准卡，已阻擋",
                            server, tool
                        ),
                        hint: "在主對話手動執行，或把該工具權限改為 allow（請評估風險）。".into(),
                    });
                }
                let scope = format!("mcp:{}.{}", server, tool);
                let args_preview: String =
                    arguments.to_string().chars().take(500).collect();
                let answer = self.ask_help_scoped(chat_id,
                    &format!("核准 MCP 工具 {}.{}？{}", server, tool,
                        if connector_perm == "ask" { "（Connector 設定為 Ask）" } else { "" }),
                    &format!("{}（{}）\n\n參數：{}",
                        tool_def["description"].as_str().unwrap_or(""),
                        if tool_def["readOnly"].as_bool().unwrap_or(false) { "唯讀" } else { "寫入類" },
                        args_preview),
                    None, Some((&scope, "")), "mcp");
                if answer != "allow" {
                    return Err(McpError {
                        kind: "denied".into(),
                        message: format!("使用者未核准 {}.{}，未執行", server, tool),
                        hint: "不要重試同一呼叫；先向使用者說明再決定下一步。".into(),
                    });
                }
            }
            _ => {}
        }
        Ok(())
}

    /// MCP 呼叫（含權限閘門）：deny 擋、ask 跳需要你幫忙卡等待、背景 ask 直接擋
    pub(in crate::app) fn mcp_call_gated(
        self: &Arc<Self>,
        server: &str,
        tool: &str,
        arguments: Value,
        chat_id: &str,
        background: bool,
    ) -> Result<Value, McpError> {
        // v0.5 Settings>Permissions 逐 connector deny 實際攔截
        {
            let store = self.store.lock_recover();
            if store.db.permissions["connectors"][server].as_str() == Some("deny") {
                return Err(McpError { kind: "denied".into(),
                    message: format!("Connector「{}」在 Permissions 設定為 Deny，已阻擋", server),
                    hint: "到 Settings > Permissions 調整。".into() });
            }
        }
        let cfg = self.mcp.find(server)?;
        if cfg.oauth {
            if let Err(e) = self.mcp_oauth_refresh_if_needed(server) {
                return Err(McpError { kind: "oauth".into(),
                    message: format!("MCP OAuth token 更新失敗：{}", e),
                    hint: "到 Settings > Connectors 重新 OAuth 登入。".into() });
            }
        }
        if !cfg.enabled {
            return Err(McpError {
                kind: "disabled".into(),
                message: format!("MCP server「{}」未啟用", server),
                hint: "到 Skills/MCP 分頁啟用後再試。".into(),
            });
        }
        if background && !cfg.allow_background {
            return Err(McpError {
                kind: "background_denied".into(),
                message: format!("MCP server「{}」未開放背景排程使用", server),
                hint: "在 MCP 管理頁開啟「背景排程可用」才允許排程/子代理呼叫。".into(),
            });
        }
        let tools = self.mcp.tools(server, false)?;
        let tool_def = tools
            .iter()
            .find(|t| t["name"].as_str() == Some(tool))
            .cloned()
            .ok_or_else(|| McpError {
                kind: "not_found".into(),
                message: format!("server「{}」沒有工具「{}」", server, tool),
                hint: "先用 meowse_mcp_list 確認工具名，不要捏造。".into(),
            })?;
        let tool_permission = tool_def["permission"].as_str().unwrap_or("ask").to_string();
        // v0.7 Permissions connector=Ask 真跳卡（即使工具本身 allow；最嚴格者勝）
        let connector_perm = self.permission_of("connectors", server);
        let permission = if tool_permission == "deny" { "deny".to_string() }
            else if tool_permission == "ask" || connector_perm == "ask" { "ask".to_string() }
            else { tool_permission };
        self.mcp_permission_gate(&permission, server, tool, background, chat_id, &connector_perm, &tool_def, &arguments)?;
        // v0.9 injection 圍欄：MCP 回傳文字是外部資料
        let mut result = self.mcp.call_raw(&cfg, tool, arguments)?;
        if let Some(content) = result.get_mut("result")
            .and_then(|r| r.get_mut("content")).and_then(|c| c.as_array_mut()) {
            for block in content.iter_mut() {
                if block["type"].as_str() == Some("text") {
                    if let Some(t) = block["text"].as_str().map(|x| x.to_string()) {
                        block["text"] = json!(crate::v09::fence_external(
                            &format!("mcp:{}.{}", server, tool), "", &t));
                    }
                }
            }
        }
        Ok(result)
    }

    /// v0.8 MCP resources/prompts 閘門（v0.9 改 scoped 核准卡+歷史）：
    /// connector deny/ask + capability 權限
    pub(in crate::app) fn mcp_capability_gated(self: &Arc<Self>, server:&str, op:&str, chat_id:&str, background:bool) -> Result<crate::mcp::ServerCfg, McpError> {
        {
            let store=self.store.lock_recover();
            if store.db.permissions["connectors"][server].as_str()==Some("deny") {
                return Err(McpError{kind:"denied".into(),message:format!("Connector「{}」在 Permissions 設定為 Deny，已阻擋",server),hint:"到 Settings > Permissions 調整。".into()});
            }
        }
        let cfg=self.mcp.find(server)?;
        if !cfg.enabled { return Err(McpError{kind:"disabled".into(),message:format!("MCP server「{}」未啟用",server),hint:"到 MCP 管理頁啟用後再試。".into()}); }
        let perm=self.mcp.check_capability(&cfg,op,background)?;
        let connector_perm=self.permission_of("connectors",server);
        if perm=="ask" || connector_perm=="ask" {
            if background { return Err(McpError{kind:"background_denied".into(),message:format!("{}.{} 需要核准，背景任務已阻擋",server,op),hint:"在主對話手動執行。".into()}); }
            let scope=format!("mcp:{}.{}",server,op);
            let answer=self.ask_help_scoped(chat_id,&format!("核准 MCP {}.{}？",server,op),
                "唯讀操作，但權限設定為 Ask。",None,Some((&scope,"")),"mcp");
            if answer!="allow" { return Err(McpError{kind:"denied".into(),message:format!("使用者未核准 {}.{}，未執行",server,op),hint:"不要重試同一呼叫。".into()}); }
        }
        Ok(cfg)
    }

}
