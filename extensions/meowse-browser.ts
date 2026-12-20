/**
 * meowse-browser.ts -- Pi extension: local browser automation via Meowse.
 *
 * Registers browser_* tools that drive the user's own Chrome/Edge through
 * Meowse's local API (CDP, isolated profile, login state stays on this
 * machine). All permission gates live in Meowse:
 *   - per-site allow/ask/deny (first visit to a new site asks the user)
 *   - password / verification-code / credit-card fields and checkout pages
 *     stop and pop a 需要你幫忙 card asking the user to take over the
 *     visible window; the agent never types credentials
 *   - evaluate defaults to ask and blocks cookie/localStorage/sessionStorage
 *   - uploads always ask; downloads land in Library and are reported
 *
 * Meowse injects MEOWSE_API / MEOWSE_TOKEN / MEOWSE_CHAT_ID /
 * MEOWSE_BACKGROUND when it spawns Pi (same pattern as meowse-mcp.ts).
 * Install: `meowse install-extension`.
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
      else if (v === "number?") props[k] = Type.Optional(Type.Number());
      else if (v === "boolean?") props[k] = Type.Optional(Type.Boolean());
      else props[k] = Type.Any();
    }
    return Type.Object(props);
  }
  const properties: Record<string, any> = {};
  const required: string[] = [];
  for (const [k, v] of Object.entries(schema)) {
    properties[k] = {
      type: v.startsWith("number")
        ? "number"
        : v.startsWith("boolean")
          ? "boolean"
          : "string",
    };
    if (!String(v).endsWith("?")) required.push(k);
  }
  return { type: "object", properties, required };
}

async function callBrowser(action: string, p: any): Promise<any> {
  const base = (process.env.MEOWSE_API || "").replace(/\/$/, "");
  if (!base) {
    throw new Error(
      "MEOWSE_API 未設定：瀏覽器工具只能在 Meowse 啟動的 Pi session 內使用。請從 Meowse 對話裡操作。",
    );
  }
  const res = await fetch(base + "/api/browser/action", {
    method: "POST",
    headers: {
      "Content-Type": "application/json",
      "x-meowse-token": process.env.MEOWSE_TOKEN || "",
    },
    body: JSON.stringify({
      action,
      params: p || {},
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
    const msg = (data && data.error) || text || `HTTP ${res.status}`;
    const hint = data && data.hint ? `\n修法：${data.hint}` : "";
    const kind = data && data.errorKind ? `（${data.errorKind}）` : "";
    throw new Error(`瀏覽器動作 ${action} 失敗${kind}：${msg}${hint}`);
  }
  return data;
}

function textResult(data: any): any {
  return {
    content: [{ type: "text", text: JSON.stringify(data, null, 2) }],
    details: data,
  };
}

const BOUNDARY =
  "邊界：絕不輸入密碼/驗證碼/信用卡；登入/驗證/結帳頁會停下跳卡請使用者接管，不要繞過。引用頁面內容要引 browser_extract 的實際文字，不要捏造。";

export default function (pi: any): void {
  pi.registerTool({
    name: "browser_open",
    label: "開啟網頁",
    description:
      "用使用者本機 Chrome/Edge（獨立 profile、登入狀態存本機）開啟 URL，必要時自動啟動瀏覽器。首次造訪新網站會跳權限卡請使用者同意，被拒絕就停下說明、不要重試。回傳標題/URL；登入頁或結帳頁會附 takeoverHint。" +
      BOUNDARY,
    parameters: params({ url: "string", newTab: "boolean?" }),
    async execute(_id: string, p: any) {
      return textResult(await callBrowser("open", p));
    },
  });

  pi.registerTool({
    name: "browser_navigate",
    label: "導航到 URL",
    description: "在目前分頁導航到 URL（同 browser_open，可指定 tabId）。" + BOUNDARY,
    parameters: params({ url: "string", tabId: "string?" }),
    async execute(_id: string, p: any) {
      return textResult(await callBrowser("navigate", p));
    },
  });

  pi.registerTool({
    name: "browser_extract",
    label: "擷取頁面文字與元素",
    description:
      "擷取目前頁面：標題、URL、innerText（截斷）、連結清單、可點擊/輸入元素清單（tag/文字/selector，敏感欄位標 sensitive）。操作前先用這個確認實際內容與 selector，不要猜。",
    parameters: params({ tabId: "string?" }),
    async execute(_id: string, p: any) {
      return textResult(await callBrowser("extract", p));
    },
  });

  pi.registerTool({
    name: "browser_screenshot",
    label: "瀏覽器截圖",
    description:
      "截目前頁面 PNG 存進 Library，並把圖片一併回傳給你看（Pi 圖片格式）。若你的模型看不到圖片內容，請誠實說明並改用 browser_extract，不要假裝看過畫面。",
    parameters: params({ tabId: "string?", fullPage: "boolean?" }),
    async execute(_id: string, p: any) {
      const data = await callBrowser("screenshot", { ...p, includeImage: true });
      const img = data && data.image;
      if (img && img.data) {
        const { image, ...rest } = data;
        return {
          content: [
            { type: "text", text: JSON.stringify(rest, null, 2) },
            // Pi 圖片格式（與使用者圖片附件相同：type/data/mimeType）
            { type: "image", data: img.data, mimeType: img.mimeType || "image/png" },
          ],
          details: rest,
        };
      }
      return textResult(data);
    },
  });

  pi.registerTool({
    name: "browser_click",
    label: "點擊元素",
    description:
      "點擊元素：給 selector（browser_extract 的元素清單）或可見文字 text。結帳頁會停下接管；密碼/信用卡欄位不可點。" +
      BOUNDARY,
    parameters: params({ selector: "string?", text: "string?", tabId: "string?" }),
    async execute(_id: string, p: any) {
      return textResult(await callBrowser("click", p));
    },
  });

  pi.registerTool({
    name: "browser_type",
    label: "輸入文字到欄位",
    description:
      "把 value 輸入 selector 欄位（預設先清空，clear=false 改附加）。password/信用卡/驗證碼欄位直接拒絕並跳接管卡。" +
      BOUNDARY,
    parameters: params({
      selector: "string",
      value: "string",
      clear: "boolean?",
      tabId: "string?",
    }),
    async execute(_id: string, p: any) {
      return textResult(await callBrowser("type", p));
    },
  });

  pi.registerTool({
    name: "browser_select",
    label: "選擇下拉選項",
    description: "在 select 元素選 value（選項 value 或可見文字）。",
    parameters: params({ selector: "string", value: "string", tabId: "string?" }),
    async execute(_id: string, p: any) {
      return textResult(await callBrowser("select", p));
    },
  });

  pi.registerTool({
    name: "browser_scroll",
    label: "捲動頁面",
    description: "捲動頁面：dy 像素（預設 600，向下為正），或給 selector 捲到該元素。",
    parameters: params({ dy: "number?", selector: "string?", tabId: "string?" }),
    async execute(_id: string, p: any) {
      return textResult(await callBrowser("scroll", p));
    },
  });

  pi.registerTool({
    name: "browser_key",
    label: "按鍵",
    description: "送出按鍵，如 Enter/Tab/Escape/ArrowDown/PageDown。結帳頁會停下接管。",
    parameters: params({ key: "string", tabId: "string?" }),
    async execute(_id: string, p: any) {
      return textResult(await callBrowser("key", p));
    },
  });

  pi.registerTool({
    name: "browser_tabs",
    label: "列出瀏覽器分頁",
    description: "列出目前瀏覽器分頁（id/標題/URL/是否 active）。",
    parameters: params({}),
    async execute(_id: string, p: any) {
      return textResult(await callBrowser("tabs", p));
    },
  });

  pi.registerTool({
    name: "browser_close",
    label: "關閉分頁",
    description: "關閉指定分頁（tabId 省略 = 目前分頁）。要關整個瀏覽器請使用者到瀏覽器分頁按停止。",
    parameters: params({ tabId: "string?" }),
    async execute(_id: string, p: any) {
      return textResult(await callBrowser("close_tab", p));
    },
  });

  pi.registerTool({
    name: "browser_upload",
    label: "上傳檔案",
    description:
      "把本機檔案 path 填入 selector 的 file 欄位。每次都要使用者核准（跳卡），被拒絕就停下。",
    parameters: params({ selector: "string", path: "string", tabId: "string?" }),
    async execute(_id: string, p: any) {
      return textResult(await callBrowser("upload", p));
    },
  });

  pi.registerTool({
    name: "browser_evaluate",
    label: "在頁面執行 JS",
    description:
      "在目前頁面執行 JS expression 並回傳結果（截斷）。預設每次跳核准卡；含 cookie/localStorage/sessionStorage 的 expression 直接擋下，不要試圖讀登入憑證。能用 extract/click/type 解決就不要用 evaluate。",
    parameters: params({ expression: "string", tabId: "string?" }),
    async execute(_id: string, p: any) {
      return textResult(await callBrowser("evaluate", p));
    },
  });
}
