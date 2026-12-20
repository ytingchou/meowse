/**
 * meowse-mcp.ts -- Pi extension: company-internal MCP tools via Meowse.
 *
 * Registers two tools for the agent:
 *   - mcp_list: list enabled MCP servers and their tools (with permissions)
 *   - mcp_call: call one MCP tool through Meowse's local API
 *
 * All execution goes through Meowse (http://127.0.0.1:<port>/api/mcp/...),
 * so Meowse's permission gate applies: read tools default allow, write
 * tools default ask (the user sees a 需要你幫忙 approval card in Meowse),
 * deny blocks. Background runs only reach servers with allowBackground on.
 *
 * Meowse injects these env vars when it spawns Pi:
 *   MEOWSE_API        e.g. http://127.0.0.1:7788
 *   MEOWSE_TOKEN      local API token
 *   MEOWSE_CHAT_ID    current chat id (approval card routing)
 *   MEOWSE_BACKGROUND "1" for scheduled/subagent runs
 *
 * Install: `meowse install-extension` copies this next to meowse-approval.ts
 * into ~/.pi/agent/extensions/ (Windows: %USERPROFILE%\.pi\agent\extensions\).
 *
 * No build step. `typebox` is provided by Pi's extension loader; if it is
 * unavailable we fall back to plain JSON-schema-shaped parameter objects.
 */

let Type: any = null;
try {
  // eslint-disable-next-line @typescript-eslint/no-require-imports
  Type = require("typebox").Type;
} catch {
  try {
    Type = require("@sinclair/typebox").Type;
  } catch {
    Type = null;
  }
}

function params(schema: Record<string, any>): any {
  if (Type) {
    const props: Record<string, any> = {};
    for (const [k, v] of Object.entries(schema)) {
      if (v === "string") props[k] = Type.String();
      else if (v === "string?") props[k] = Type.Optional(Type.String());
      else if (v === "object?") props[k] = Type.Optional(Type.Any());
      else props[k] = Type.Any();
    }
    return Type.Object(props);
  }
  const properties: Record<string, any> = {};
  const required: string[] = [];
  for (const [k, v] of Object.entries(schema)) {
    properties[k] =
      v === "object?" ? { type: "object" } : { type: "string" };
    if (!String(v).endsWith("?")) required.push(k);
  }
  return { type: "object", properties, required };
}

function apiBase(): string {
  return (process.env.MEOWSE_API || "").replace(/\/$/, "");
}

async function callMeowse(path: string, body?: any): Promise<any> {
  const base = apiBase();
  if (!base) {
    throw new Error(
      "MEOWSE_API 未設定：MCP 工具只能在 Meowse 啟動的 Pi session 內使用。請從 Meowse 對話裡操作，或先在 Meowse 設定頁確認 MCP server 已啟用。",
    );
  }
  const res = await fetch(base + path, {
    method: body === undefined ? "GET" : "POST",
    headers: {
      "Content-Type": "application/json",
      "x-meowse-token": process.env.MEOWSE_TOKEN || "",
    },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  const text = await res.text();
  let data: any = null;
  try {
    data = JSON.parse(text);
  } catch {
    /* keep raw */
  }
  if (!res.ok || (data && data.ok === false)) {
    const msg =
      (data && (data.error || data.hint)) || text || `HTTP ${res.status}`;
    const hint = data && data.hint ? `\n修法：${data.hint}` : "";
    throw new Error(`MCP 呼叫失敗：${msg}${hint}`);
  }
  return data;
}

function textResult(text: string, details: any = {}): any {
  return { content: [{ type: "text", text }], details };
}

export default function (pi: any): void {
  pi.registerTool({
    name: "mcp_list",
    label: "列出公司內 MCP 工具",
    description:
      "列出 Meowse 已啟用的公司內 MCP server 與其工具（含每個工具的權限 allow/ask/deny 與 inputSchema）。要用公司內系統（GitLab/Jira/資料庫等）前先呼叫這個確認有哪些工具，不要捏造工具名。",
    parameters: params({ server: "string?" }),
    async execute(_id: string, p: any) {
      const data = await callMeowse(
        "/api/mcp/tools" +
          (p?.server ? `?server=${encodeURIComponent(p.server)}` : ""),
      );
      return textResult(JSON.stringify(data, null, 2), data);
    },
  });

  pi.registerTool({
    name: "mcp_call",
    label: "呼叫公司內 MCP 工具",
    description:
      "透過 Meowse 呼叫一個公司內 MCP 工具。寫入類工具預設需要使用者在 Meowse 核准（會跳需要你幫忙卡），被拒絕或 deny 時不要重試同一呼叫，先向使用者說明。arguments 依 mcp_list 的 inputSchema 填。",
    parameters: params({
      server: "string",
      tool: "string",
      arguments: "object?",
      argumentsJson: "string?",
    }),
    async execute(_id: string, p: any) {
      let args: any = p?.arguments ?? {};
      if (typeof args === "string") {
        try {
          args = JSON.parse(args);
        } catch {
          throw new Error("arguments 不是合法 JSON 物件");
        }
      }
      if (p?.argumentsJson) {
        try {
          args = JSON.parse(p.argumentsJson);
        } catch {
          throw new Error("argumentsJson 不是合法 JSON");
        }
      }
      const data = await callMeowse("/api/mcp/call", {
        server: p.server,
        tool: p.tool,
        arguments: args,
        chatId: process.env.MEOWSE_CHAT_ID || "",
        background: process.env.MEOWSE_BACKGROUND === "1",
      });
      const result = data?.result ?? data;
      const blocks = Array.isArray(result?.content) ? result.content : null;
      if (blocks && blocks.length > 0) {
        return {
          content: blocks.map((b: any) =>
            b?.type === "text"
              ? { type: "text", text: String(b.text ?? "") }
              : { type: "text", text: JSON.stringify(b) },
          ),
          details: data,
        };
      }
      return textResult(JSON.stringify(result, null, 2), data);
    },
  });
}
