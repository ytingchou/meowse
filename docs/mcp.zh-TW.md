# Meowse 公司內 MCP（v0.3）

Meowse v0.3 的 MCP 只連**公司內網／本機**的 MCP server（例如內網 GitLab、Jira Data Center、檔案系統、資料庫唯讀查詢）。不做外部雲端 connectors、不做 OAuth 帳號目錄、不連 Meta／Google 等雲端帳號——公司環境離線、內網優先，這是刻意的取捨，不是還沒做完的假按鈕。

目前支援 MCP **tools**（`tools/list`、`tools/call`）。**resources 與 prompts 未支援**，server 有提供也不會被列出或呼叫。

## 設定檔

| 平台 | 路徑 |
|---|---|
| Linux | `~/.meowse/mcp.json` |
| Windows | `%APPDATA%\Meowse\mcp.json` |

（`MEOWSE_HOME` 有設定時，`mcp.json` 跟著資料目錄走。）

格式是常見的 `mcpServers` 形狀，可在 UI「Skills/MCP」頁編輯，也可直接改檔案：

```json
{
  "mcpServers": {
    "gitlab": {
      "transport": "http",
      "url": "http://gitlab-mcp.公司內網/mcp",
      "headers": { "Authorization": "Bearer $GITLAB_TOKEN" },
      "enabled": true,
      "allowBackground": false,
      "timeoutSecs": 30,
      "toolPermissions": { "search_issues": "allow", "create_issue": "ask" }
    },
    "filesystem": {
      "transport": "stdio",
      "command": "C:\\tools\\filesystem-mcp.exe",
      "args": ["D:\\projects\\shared"],
      "env": { "SOME_TOKEN": "$SOME_TOKEN" },
      "enabled": false,
      "allowBackground": false,
      "timeoutSecs": 30,
      "toolPermissions": {}
    }
  }
}
```

欄位說明：

| 欄位 | 說明 |
|---|---|
| `transport` | `"stdio"`（本機程序）或 `"http"`（內網 streamable HTTP）。 |
| `command` / `args` | stdio 用：執行檔路徑與參數陣列。每個 arg 是一個完整參數，含空白的路徑不用加引號。 |
| `env` | stdio 子程序的環境變數。值寫 `$VAR` 會引用 Meowse 程序的環境變數（見下）。 |
| `url` / `headers` | http 用：內網 endpoint 與額外 header；header 值同樣可用 `$VAR`。 |
| `enabled` | 是否啟用。停用的 server 不會被連線、不會出現在工具清單。範本預設停用。 |
| `allowBackground` | 背景排程／子代理等無人值守工作是否可用此 server。**預設 `false`**，要逐台明確開啟。 |
| `timeoutSecs` | 單次連線／呼叫逾時秒數，預設 30。 |
| `toolPermissions` | 逐工具權限覆寫：`"allow"`／`"ask"`／`"deny"`。沒寫的工具用預設值（唯讀 allow、可寫 ask）。 |

### 密鑰：用 `$VAR` 引用，不要寫明文

`env` 與 `headers` 的值若寫成 `$GITLAB_TOKEN`，Meowse 啟動／連線時會從自己的環境變數取值代入。請把 token 放在作業系統環境變數（或公司核准的密鑰管理方式），**不要把明文 token 寫進 `mcp.json`**，也不要寫進記憶檔。

- UI 顯示時，疑似密鑰的值會遮罩；遮罩值原樣儲存時，後端會保留原值，不會把遮罩字串寫回去。
- **密鑰不進匯出備份**：`meowse export` 的備份不包含 MCP 密鑰值（`$VAR` 背後的實際 token 不會被寫進備份）；換電腦時請重新設定環境變數，並確認 `mcp.json` 是否需另行搬移。
- 環境變數沒設定時，連線會直接報錯並指出缺哪個變數，不會拿空字串去試。

## 兩種 transport

### stdio（本機程序）

Meowse 以子程序啟動 `command`，用 stdin/stdout 傳 JSON-RPC（每行一則）。適合：公司提供的 MCP 執行檔、需要包一層本機工具的情境、以及 HTTPS 內網服務的包裝（見下方 TLS 限制）。

- 子程序的 stderr 會保留尾段，測試失敗時可在 UI 卡片展開看，方便除錯。
- 程序啟動後死亡、輸出非 JSON、或逾時，都會回報為錯誤並附原因，不會假裝連上。

### HTTP（streamable HTTP，內網）

Meowse 對 `url` 發 HTTP POST，送 JSON-RPC 請求，接受 `application/json` 或 SSE（`text/event-stream`）回應。適合公司內網已部署的 MCP endpoint（GitLab／Jira 等）。

> ⚠️ **HTTPS 限制（誠實標示）**：v0.3 的 HTTP client 是手寫的，**不支援 TLS**，只能連 `http://`。若公司內網 endpoint 只有 `https://`，請改用 stdio 包裝（例如公司提供的本機 MCP 執行檔、或能轉發到該 endpoint 的本機程序），或等後續版本支援 TLS。UI 儲存時會擋下已啟用的 `https://` 設定並說明原因。

### 握手與協定版本

連線時 Meowse 送 `initialize`，宣告 `protocolVersion: "2025-03-26"`，接著送 `notifications/initialized`，再呼叫 `tools/list`。UI 與 `meowse mcp test` 會顯示 server 回報的 `serverInfo` 與實際 `protocolVersion`；版本談不攏或回應格式不符時，錯誤會標示為協定錯誤並附原始訊息摘要。

## 權限模型

每個工具都有一個權限，決定 agent 能不能用、要不要先問你：

| 權限 | 行為 |
|---|---|
| `allow` | 直接執行。**唯讀工具（`readOnlyHint`）預設 allow。** |
| `ask` | 執行前跳既有的「🙋 需要你幫忙」核准卡，你核准才執行。**可寫工具預設 ask**；server 沒標示唯讀與否的工具也當可寫處理。 |
| `deny` | 一律拒絕，agent 呼叫會收到明確的拒絕錯誤。 |

規則細節：

- 權限可在 UI 工具清單逐項改（allow／ask／deny），或直接改 `toolPermissions`。改完按「儲存全部」生效；「測試連線」與「試呼叫」會先儲存再執行。
- **背景預設關**：`allowBackground: false`（預設）時，排程、Feed 產生、子代理等背景工作完全不能用該 server。
- 即使 `allowBackground: true`，**`ask` 工具在背景會直接擋下**（背景沒人能核准，不會卡住等你，也不會偷偷放行）。背景要用到的工具請逐項確認後設為 `allow`，或接受它在背景失敗。
- `deny` 在前景與背景都擋。
- 試呼叫（UI 手動）同樣遵守權限：`ask` 會跳核准卡等你確認，`deny` 直接拒絕。

## Agent 怎麼用：Pi extension

安裝核准閘門 extension 後（同時包含 MCP 工具）：

```bash
meowse install-extension
```

extension 會在 Pi session 註冊兩個工具，agent 需要時自行呼叫：

| 工具 | 說明 |
|---|---|
| `mcp_list` | 列出已啟用 server 與其工具（名稱、說明、唯讀／可寫、目前權限）。背景 session 只列 `allowBackground: true` 的 server。 |
| `mcp_call` | 呼叫指定 server 的工具（`server`、`tool`、`arguments`）。遵守上述權限模型：`ask` 跳核准卡、`deny` 與背景 `ask` 直接擋。 |

`install-extension` 會把 extension 安裝到 `~/.pi/agent/extensions/`；裝好後重啟 Meowse（或開新對話）讓 Pi 載入。`meowse doctor` 會回報 extension 是否已安裝。

## CLI

```bash
meowse mcp list                 # 列出設定的 server、啟用狀態與工具數
meowse mcp test <name>          # 連線測試：握手 + tools/list，印 serverInfo／protocolVersion／工具數
meowse mcp tools <name>         # 列出該 server 的工具、唯讀／可寫與權限
meowse mcp call <name> <tool> '<json>'   # 直接呼叫工具，arguments 為 JSON 物件字串
meowse doctor                   # 整體檢查，含 MCP 段：設定檔路徑與各 server 狀態
```

範例：

```bash
meowse mcp test gitlab
meowse mcp tools gitlab
meowse mcp call gitlab search_issues '{"query":"login bug"}'
```

CLI 呼叫同樣遵守權限：`deny` 直接拒絕；`ask` 需要核准，沒有核准管道時擋下。結果過長會截斷顯示並標示。

## UI 操作（Skills/MCP 頁）

- **範本**：內網 GitLab MCP、Jira Data Center、檔案系統、資料庫唯讀——只填形狀（url 是 `http://gitlab-mcp.公司內網/mcp` 這類 placeholder、command 留空），**預設停用**。改成公司實際位址／執行檔、確認權限後再啟用。
- 每張 server 卡：transport 徽章、狀態（未啟用／未測試／已連 N 工具／錯誤＋原因）、啟用開關、背景排程可用開關、編輯表單（args 每行一個；env `KEY=value` 每行一個；headers `KEY: value` 每行一個）、測試連線、刪除。
- 測試連線成功後顯示工具清單：工具名、說明、唯讀／可寫徽章、權限 select、可展開 `inputSchema`，並可填 arguments JSON 試呼叫、看截斷後的結果。
- 「儲存全部」整批寫入 `mcp.json`；設定檔解析錯誤會在頁首明示，不會默默用空設定覆蓋。

## 內網部署注意

- **離線可用**：stdio 與內網 HTTP 都不需要外網；Meowse 本身只綁 `127.0.0.1`＋隨機 token，MCP 連線由本機程序發起，不經雲端。
- **HTTP 可用、HTTPS 不行**（v0.3 無 TLS，見上）。內網若強制 HTTPS，用 stdio 包裝。
- 資料庫類 server 請用**唯讀帳號**，並把寫入工具設 `ask` 或 `deny`；檔案系統 server 的 args 只給需要的資料夾範圍。
- token 放環境變數（`$VAR` 引用），不要進 `mcp.json`、記憶檔或備份；離職／換機時記得撤銷。
- 公司防火牆／Proxy 若擋內網特定 port，症狀會是連線逾時或 connection refused，先用 `meowse mcp test <name>` 區分是網路問題還是 server 問題。

## 疑難排解

| 症狀 | 可能原因 | 處理 |
|---|---|---|
| 連不上／connection refused | url／port 錯、server 沒啟動、防火牆擋 | 確認 placeholder 已改成公司實際位址；在本機先 `curl http://…` 或 ping 主機；問 IT 該 endpoint 是否開放 |
| 401 Unauthorized | token 缺失／過期／環境變數沒設定 | 確認 `$VAR` 對應的環境變數存在且有效；header 格式 `Authorization: Bearer $VAR` |
| 403 Forbidden | 帳號權限不足、token scope 不夠 | 換有權限的帳號或申請 scope；不要用管理員 token 繞過 |
| 404 Not Found | 路徑錯（常見 `/mcp` vs `/sse` vs 根路徑） | 對照公司 MCP 部署文件確認 endpoint 路徑；v0.3 走 streamable HTTP POST |
| 逾時（timeout） | server 慢、網路不通、工具執行久 | 調大 `timeoutSecs`；先 `meowse mcp test` 看握手是否正常，再查工具本身 |
| 協定錯誤 | server 不是 MCP、版本不相容、回應非 JSON-RPC | 看錯誤訊息中的 `protocolVersion` 與原始摘要；確認對方支援 `2025-03-26` 握手與 streamable HTTP／stdio JSONL |
| stdio 程序死亡 | command 路徑錯、缺 DLL／runtime、啟動即 crash | 在終端手動跑一次該 command 看錯誤；展開 UI 卡片的 stderr 尾段 |
| 工具呼叫被擋 | 權限 `deny`、背景 `ask`、或 `allowBackground` 未開 | 到 UI 工具清單調整權限；背景要用先開 `allowBackground` 並把該工具設 `allow` |
| https:// 存不了／連不了 | v0.3 不支援 TLS | 改 stdio 包裝，或請 IT 提供 http 內網 endpoint；等後續版本 |

## 未支援（誠實清單）

- 外部雲端 connectors／OAuth 目錄（Gmail、Calendar、社群帳號等）：**不做**，定位是公司內網。
- MCP resources、prompts、sampling、roots：未支援，只做 tools。
- HTTPS（TLS）HTTP transport：v0.3 未支援，見上。
