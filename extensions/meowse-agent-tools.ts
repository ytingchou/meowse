/**
 * meowse-agent-tools.ts -- Pi extension: schedule + memory tools via Meowse.
 *
 * Tools: schedule_create/list/update/delete/run_now, memory_search/save/forget,
 *        goal_create/list/update/log/complete,
 *        tracking_create/list/update/complete, subagent_spawn,
 *        feed_prompt_get/set, feed_unit_create, ideas_list/act.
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
  // ---- v0.7 工具第二波 ----
  const reg = (name: string, label: string, description: string, schema: any) =>
    pi.registerTool({
      name, label, description,
      parameters: params(schema),
      async execute(_id: string, p: any) {
        return textResult(await callTool(name, p));
      },
    });
  reg("goal_create", "建立目標",
    "建立長期目標（使用者說想達成/長期目標就用這個，不要口頭答應）。parentId 選填（子目標，必須是既有目標 id，先 goal_list 查；不可循環）。建立後對話出現目標卡。",
    { title: "string", detail: "string?", parentId: "string?" });
  reg("goal_list", "列出目標",
    "列出目標（id/標題/狀態/parent/日誌數）。更新/完成/記錄前先呼叫找 id，不要捏造。status 選填 active/done。",
    { status: "string?" });
  reg("goal_update", "更新目標",
    "更新目標（需 id）。可改 title/detail/status(active/done)/parentId（空字串=移出 parent，會驗證存在與循環）/muted。",
    { id: "string", title: "string?", detail: "string?", status: "string?", parentId: "string?", muted: "boolean?" });
  reg("goal_log", "記錄目標進度",
    "把進度寫進目標日誌（需 id + text）。有實質進展就記，不要只在對話口頭說。",
    { id: "string", text: "string" });
  reg("goal_complete", "完成目標",
    "標記目標完成（需 id）。完成後對話出現目標卡；可再用 goal_update 改回 active。",
    { id: "string" });
  reg("tracking_create", "建立追蹤",
    "建立有期限的追蹤事項（使用者說盯著/到期/期限前要處理就用這個；與長期目標不同）。dueAt 選填：毫秒或 YYYY-MM-DD HH:MM；逾期未完成會標 overdue。goalId 選填關聯目標。建立後對話出現追蹤卡。",
    { title: "string", detail: "string?", dueAt: "string?", goalId: "string?" });
  reg("tracking_list", "列出追蹤",
    "列出追蹤事項（含 effectiveStatus active/overdue/done）。更新/完成前先查 id。status 選填過濾。",
    { status: "string?" });
  reg("tracking_update", "更新追蹤",
    "更新追蹤（需 id）。可改 title/detail/dueAt/status(active/done)。",
    { id: "string", title: "string?", detail: "string?", dueAt: "string?", status: "string?" });
  reg("tracking_complete", "完成追蹤",
    "標記追蹤事項完成（需 id）。",
    { id: "string" });
  reg("subagent_spawn", "派子代理",
    "派背景子代理做可獨立平行的子任務（查證/整理/草稿）。附 context 摘要（主對話背景/限制/期望輸出格式）。背景執行、結果 handoff 回主對話/Inbox，使用者可真 Stop；不要等它、不要假裝已完成。對話出現子代理狀態卡。",
    { task: "string", context: "string?" });
  reg("feed_prompt_get", "讀 Feed brief",
    "讀目前 Feed brief 與口味回饋。使用者說少寫/多寫某主題前先讀，再用 feed_prompt_set 更新。",
    {});
  reg("feed_prompt_set", "更新 Feed brief",
    "更新 Feed brief 全文（prompt）。使用者說少寫 crypto/多寫半導體就是改這裡：保留原 brief 其他部分、只調整相關段落，不要只口頭答應。",
    { prompt: "string" });
  reg("feed_unit_create", "寫 Feed 帖",
    "直接發布一則 Feed 帖（title/body 必填，why 選填說明為何寫給使用者看；不填 Meowse 依 brief/taste 自動組）。引用必須來自實際來源，不要捏造。",
    { title: "string", body: "string", why: "string?", category: "string?", kicker: "string?" });
  reg("ideas_list", "列出 Ideas",
    "列出 Ideas 卡（id/標題/狀態）。執行/略過前先查 id。status 選填 open/done/skipped。",
    { status: "string?" });
  reg("ideas_act", "處理 Idea",
    "處理 idea（需 id + action）：run=派子代理執行、skip=略過（記口味訊號）、done=標記完成、open=重新開啟。",
    { id: "string", action: "string" });
}
