/**
 * Meowse extension version: 0.24.13
 * Namespace: every Pi-facing tool is meowse_* (v0.24.4), avoiding
 * collisions with other Pi extensions in the shared global tool table.
 * meowse-mcp.ts -- Pi extension: company-internal MCP tools via Meowse.
 *
 * Registers tools for the agent:
 *   - meowse_mcp_list: list enabled MCP servers and their tools (with permissions)
 *   - meowse_mcp_call: call one MCP tool through Meowse's local API
 *   - meowse_mcp_resources / meowse_mcp_resource_read: MCP resources (list/read)
 *   - meowse_mcp_prompts / meowse_mcp_prompt_get: MCP prompts (list/get)
 *
 * Resources/prompts are read-only by default (allow); the user can set
 * ask/deny per operation via toolPermissions keys "resources/list",
 * "resources/read", "prompts/list", "prompts/get" in mcp.json. Servers
 * that do not offer these capabilities return an honest "unsupported"
 * error. HTTPS servers are handled by Meowse (system CA + ca_file).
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

// Phase5 副作用閘門：env 只在這裡直接讀（白名單見 check_boundaries R3）
const envApi = () => process.env.MEOWSE_API;
const envToken = () => process.env.MEOWSE_TOKEN;
const envChatId = () => process.env.MEOWSE_CHAT_ID;
const envBackground = () => process.env.MEOWSE_BACKGROUND;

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

// v0.16.2 schema 硬化（嚴格 provider 相容，typebox 與 plain fallback 兩路同形狀）：
// - 不用空 schema 型別（產出 {}）與 Record 型別（產出 patternProperties），
//   嚴格 provider（如部分 LiteLLM 後端）會直接拒絕整組工具、每句出錯
// - array items 用 anyOf 明確型別聯集，不用空物件
// - object 明示 additionalProperties:true；頂層 additionalProperties:false
// - required 為空時省略，不送空陣列；每個欄位都有明確 type
function anyValuePlain(depth: number): any {
  const prim: any[] = [
    { type: "string" },
    { type: "number" },
    { type: "boolean" },
    { type: "null" },
  ];
  if (depth <= 0) return { anyOf: prim };
  return {
    anyOf: [
      ...prim,
      { type: "object", additionalProperties: true },
      { type: "array", items: anyValuePlain(depth - 1) },
    ],
  };
}

function anyValueType(depth: number): any {
  const prim: any[] = [Type.String(), Type.Number(), Type.Boolean(), Type.Null()];
  if (depth <= 0) return Type.Union(prim);
  return Type.Union([
    ...prim,
    Type.Object({}, { additionalProperties: true }),
    Type.Array(anyValueType(depth - 1)),
  ]);
}

function fieldPlain(kind: string): any {
  switch (kind) {
    case "number":
      return { type: "number" };
    case "boolean":
      return { type: "boolean" };
    case "array":
      return { type: "array", items: anyValuePlain(1) };
    case "object":
      return { type: "object", additionalProperties: true };
    default:
      return { type: "string" };
  }
}

function fieldType(kind: string): any {
  switch (kind) {
    case "number":
      return Type.Number();
    case "boolean":
      return Type.Boolean();
    case "array":
      return Type.Array(anyValueType(1));
    case "object":
      return Type.Object({}, { additionalProperties: true });
    default:
      return Type.String();
  }
}

// 正規化：刪空 required / 空 properties，讓 typebox 與 plain 產出一致
function normalizeSchema(node: any): any {
  if (Array.isArray(node)) {
    for (const item of node) normalizeSchema(item);
    return node;
  }
  if (node && typeof node === "object") {
    if (Array.isArray(node.required) && node.required.length === 0) {
      delete node.required;
    }
    if (
      node.properties &&
      typeof node.properties === "object" &&
      Object.keys(node.properties).length === 0 &&
      node.additionalProperties === true
    ) {
      delete node.properties;
    }
    for (const value of Object.values(node)) normalizeSchema(value);
  }
  return node;
}

function params(schema: Record<string, any>): any {
  const entries = Object.entries(schema).map(([k, v]) => {
    const raw = String(v);
    const optional = raw.endsWith("?");
    return { k, kind: optional ? raw.slice(0, -1) : raw, optional };
  });
  if (Type) {
    const props: Record<string, any> = {};
    for (const e of entries) {
      props[e.k] = e.optional ? Type.Optional(fieldType(e.kind)) : fieldType(e.kind);
    }
    return normalizeSchema(Type.Object(props, { additionalProperties: false }));
  }
  const properties: Record<string, any> = {};
  const required: string[] = [];
  for (const e of entries) {
    properties[e.k] = fieldPlain(e.kind);
    if (!e.optional) required.push(e.k);
  }
  const out: any = { type: "object", properties, additionalProperties: false };
  if (required.length > 0) out.required = required;
  return normalizeSchema(out);
}

function apiBase(): string {
  return (envApi() || "").replace(/\/$/, "");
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
      "x-meowse-token": envToken() || "",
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

// Phase5：自 default export 分組抽出，註冊順序不變
function register_mcp_1(reg: any): void {
  reg({
    name: "meowse_mcp_list",
    label: "列出公司內 MCP 工具",
    description:
      "列出已啟用的公司內 MCP server 與工具（含權限 allow/ask/deny、inputSchema、resources/prompts 支援）。用公司內系統前先呼叫確認，不要捏造工具名。",
    parameters: params({ server: "string?" }),
    async execute(_id: string, p: any) {
      const data = await callMeowse(
        "/api/mcp/tools" +
          (p?.server ? `?server=${encodeURIComponent(p.server)}` : ""),
      );
      return textResult(JSON.stringify(data, null, 2), data);
    },
  });}
// Phase5：自 default export 分組抽出，註冊順序不變
function register_mcp_2(reg: any): void {

  reg({
    name: "meowse_mcp_call",
    label: "呼叫公司內 MCP 工具",
    description:
      "透過 Meowse 呼叫一個公司內 MCP 工具。寫入類工具預設需要使用者在 Meowse 核准（會跳需要你幫忙卡），被拒絕或 deny 時不要重試同一呼叫，先向使用者說明。arguments 依 meowse_mcp_list 的 inputSchema 填。",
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
        chatId: envChatId() || "",
        background: envBackground() === "1",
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
  });}
// Phase5：自 default export 分組抽出，註冊順序不變
function register_mcp_3(reg: any): void {

  reg({
    name: "meowse_mcp_resources",
    label: "列出公司內 MCP resources",
    description:
      "列出指定 MCP server 的 resources（uri/名稱/說明）與 resourceTemplates。server 不支援 resources 時會誠實回 unsupported，不要捏造 uri；先用 meowse_mcp_list 看 resourcesSupported。",
    parameters: params({ server: "string" }),
    async execute(_id: string, p: any) {
      const data = await callMeowse("/api/mcp/resources", {
        server: p.server,
        chatId: envChatId() || "",
        background: envBackground() === "1",
      });
      return textResult(JSON.stringify(data, null, 2), data);
    },
  });

  reg({
    name: "meowse_mcp_resource_read",
    label: "讀取公司內 MCP resource",
    description:
      "讀取指定 MCP server 的一個 resource（uri 來自 meowse_mcp_resources 清單）。唯讀預設 allow；使用者若設 ask 會跳核准卡、deny 直接擋，被拒絕不要重試。",
    parameters: params({ server: "string", uri: "string" }),
    async execute(_id: string, p: any) {
      const data = await callMeowse("/api/mcp/resource-read", {
        server: p.server,
        uri: p.uri,
        chatId: envChatId() || "",
        background: envBackground() === "1",
      });
      const result = data?.result ?? data;
      return textResult(JSON.stringify(result, null, 2), data);
    },
  });

  reg({
    name: "meowse_mcp_prompts",
    label: "列出公司內 MCP prompts",
    description:
      "列出指定 MCP server 的 prompt 範本（名稱/說明/參數）。server 不支援 prompts 時會誠實回 unsupported；先用 meowse_mcp_list 看 promptsSupported。",
    parameters: params({ server: "string" }),
    async execute(_id: string, p: any) {
      const data = await callMeowse("/api/mcp/prompts", {
        server: p.server,
        chatId: envChatId() || "",
        background: envBackground() === "1",
      });
      return textResult(JSON.stringify(data, null, 2), data);
    },
  });}
// Phase5：自 default export 分組抽出，註冊順序不變
function register_mcp_4(reg: any): void {

  reg({
    name: "meowse_mcp_prompt_get",
    label: "取得公司內 MCP prompt",
    description:
      "取得指定 MCP server 的 prompt 範本內容（name 來自 meowse_mcp_prompts，arguments 依其參數定義填）。唯讀預設 allow；ask 跳核准卡、deny 直接擋。",
    parameters: params({
      server: "string",
      prompt: "string",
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
      const data = await callMeowse("/api/mcp/prompt-get", {
        server: p.server,
        prompt: p.prompt,
        arguments: args,
        chatId: envChatId() || "",
        background: envBackground() === "1",
      });
      const result = data?.result ?? data;
      return textResult(JSON.stringify(result, null, 2), data);
    },
  });}

export default function (pi: any): void {
  const reg = (def: any) => pi.registerTool(def);
  register_mcp_1(reg);
  register_mcp_2(reg);
  register_mcp_3(reg);
  register_mcp_4(reg);
}

