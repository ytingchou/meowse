/**
 * meowse-agent-tools.ts -- Pi extension: schedule + memory tools via Meowse.
 *
 * Tools: schedule_create/list/update/delete/run_now,
 *        memory_search/save/forget.
 * All execution goes through Meowse (POST /api/agent/tools) so Meowse's
 * permission gate applies: token + chatId ownership verified server-side;
 * destructive tools (schedule_delete, memory_forget) pop a confirmation
 * card in Meowse and are refused in background runs.
 *
 * Env (injected by Meowse when spawning Pi):
 *   MEOWSE_API, MEOWSE_TOKEN, MEOWSE_CHAT_ID, MEOWSE_BACKGROUND
 * Install: `meowse install-extension`.
 */

let Type: any = null;
try {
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
      else if (v === "boolean?") props[k] = Type.Optional(Type.Boolean());
      else if (v === "number?") props[k] = Type.Optional(Type.Number());
      else props[k] = Type.Any();
    }
    return Type.Object(props);
  }
  const properties: Record<string, any> = {};
  const required: string[] = [];
  for (const [k, v] of Object.entries(schema)) {
    properties[k] =
      v === "boolean?" ? { type: "boolean" }
      : v === "number?" ? { type: "number" }
      : { type: "string" };
    if (!String(v).endsWith("?")) required.push(k);
  }
  return { type: "object", properties, required };
}

async function callTool(tool: string, args: any): Promise<any> {
  const base = (process.env.MEOWSE_API || "").replace(/\/$/, "");
  if (!base) {
    throw new Error(
      "MEOWSE_API 未設定：排程/記憶工具只能在 Meowse 啟動的 Pi session 內使用。",
    );
  }
  const res = await fetch(base + "/api/agent/tools", {
    method: "POST",
    headers: {
      "Content-Type": "application/json",
      "x-meowse-token": process.env.MEOWSE_TOKEN || "",
    },
    body: JSON.stringify({
      tool,
      arguments: args || {},
      chatId: process.env.MEOWSE_CHAT_ID || "",
      background: process.env.MEOWSE_BACKGROUND === "1",
    }),
  });
  const text = await res.text();
  let data: any = null;
  try {
    data = JSON.parse(text);
  } catch {
    /* keep raw */
  }
  if (!res.ok || (data && data.ok === false)) {
    throw new Error((data && data.error) || text || `HTTP ${res.status}`);
  }
  return data;
}

function textResult(data: any): any {
  const msg = data?.message ? data.message + "\n" : "";
  return {
    content: [{ type: "text", text: msg + JSON.stringify(data, null, 2) }],
    details: data,
  };
}

const SCHEDULE_FIELDS = {
  name: "string?",
  prompt: "string?",
  kind: "string?",
  expr: "string?",
  target: "string?",
  mode: "string?",
  enabled: "boolean?",
  goalId: "string?",
};

export default function (pi: any): void {
  pi.registerTool({
    name: "schedule_create",
    label: "建立排程",
    description:
      "建立真排程（使用者說提醒我/每天/每週/定時就用這個，不要口頭答應）。kind: once（expr 如 2026-12-21 09:00）/ interval（30m、2h、1d）/ cron（5 欄，如 30 8 * * *）/ hook（file:路徑 或 file:路徑:contains:文字）。target: chat（回原對話，預設）/ inbox / feed / ideas。建立後對話會出現排程卡。",
    parameters: params({ ...SCHEDULE_FIELDS, name: "string", prompt: "string", kind: "string", expr: "string" }),
    async execute(_id: string, p: any) {
      return textResult(await callTool("schedule_create", p));
    },
  });
  pi.registerTool({
    name: "schedule_list",
    label: "列出排程",
    description: "列出所有排程（id/名稱/下次執行/最近執行）。改或刪排程前先呼叫這個找 id，不要捏造 id。",
    parameters: params({}),
    async execute() {
      return textResult(await callTool("schedule_list", {}));
    },
  });
  pi.registerTool({
    name: "schedule_update",
    label: "更新排程",
    description: "更新排程（需 id，先 schedule_list）。可改 name/prompt/kind/expr/target/mode/enabled。Edit in chat 草稿送出時就用這個真改。",
    parameters: params({ id: "string", ...SCHEDULE_FIELDS }),
    async execute(_id: string, p: any) {
      return textResult(await callTool("schedule_update", p));
    },
  });
  pi.registerTool({
    name: "schedule_delete",
    label: "刪除排程",
    description: "刪除排程（需 id）。會跳確認卡，使用者確認才刪；被拒絕不要重試。",
    parameters: params({ id: "string" }),
    async execute(_id: string, p: any) {
      return textResult(await callTool("schedule_delete", p));
    },
  });
  pi.registerTool({
    name: "schedule_run_now",
    label: "立即執行排程",
    description: "立即在背景執行一個排程（需 id），結果進 Feed/Inbox/原對話。",
    parameters: params({ id: "string" }),
    async execute(_id: string, p: any) {
      return textResult(await callTool("schedule_run_now", p));
    },
  });
  pi.registerTool({
    name: "memory_search",
    label: "搜尋記憶",
    description:
      "真 TF-IDF 搜尋記憶（中文 bigram + 英數詞、多詞查詢），回片段+來源檔+行號。回答過去事實前先查，查不到誠實說不知道。",
    parameters: params({ query: "string", limit: "number?" }),
    async execute(_id: string, p: any) {
      return textResult(await callTool("memory_search", p));
    },
  });
  pi.registerTool({
    name: "memory_save",
    label: "存入記憶",
    description:
      "把重要事實/偏好/決策存入記憶（去重，已存在會回報）。target: memory（長期，預設）/ daily（當日筆記）。密鑰絕不存。",
    parameters: params({ text: "string", target: "string?" }),
    async execute(_id: string, p: any) {
      return textResult(await callTool("memory_save", p));
    },
  });
  pi.registerTool({
    name: "memory_forget",
    label: "忘記某事",
    description:
      "忘記含關鍵字的所有副本（記憶檔/對話/Feed/Goals/Ideas/Inbox/排程/workspace 文字檔）。會跳確認卡列明範圍，使用者確認才刪；被拒絕不要重試。",
    parameters: params({ query: "string" }),
    async execute(_id: string, p: any) {
      return textResult(await callTool("memory_forget", p));
    },
  });
}
