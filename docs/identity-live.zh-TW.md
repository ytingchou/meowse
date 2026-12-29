# 改名／個性／頭像即時生效（免重新整理、免重啟）

使用者回報：「現在更換名字還需要自己手動重新整理頁面以及要重啟，太難用了。」

## 根因（逐項）

1. **前端只在載入時抓一次身分**：`loadStatus()` 初始化時把名字寫進標題列，
   之後沒有任何更新路徑。設定頁甚至沒有改名欄位，狀態面板「改名字」只是
   把「把你的名字改成 」預填進對話輸入框，而 agent 根本沒有改名工具。
2. **後端改身分不推播**：`PUT /api/identity`、`PUT /api/config`（含
   onboarding）、範本套用、設定同步匯入改了名字/個性/頭像都不發 SSE 事件
   （只有 avatar 套用推 `avatar` 事件，且前端只更新 header 一顆頭像）。
   設定同步匯入推的 `{type:"config"}` 事件前端根本沒接。
3. **Pi session 簽名不含身分**：`session_signature()` 只看記憶檔 mtime 與
   技能，名字/emoji/個性不在內。改名後進行中對話的舊 session 一直用舊
   system prompt，只能重啟程式（或等記憶檔被改）才換新名字。
4. **IDENTITY.md 與 config 不一致**：system prompt 同時注入 config 名字與
   IDENTITY.md，改名只改 config，IDENTITY.md 還寫舊名字，助理可能自稱舊名。
5. **範本人設被排程擋住**：Bot 包沒有 `schedules` 陣列時，`applyPersona`
   整段不執行，名字默默沒改。

## 修法

- **後端推播**：`App::broadcast_identity()` 單一入口，所有改身分路徑
  （/api/identity、/api/config 身分欄位、avatar 套用、agent
  `meowse_avatar_set` 直接套用、Bot 範本/匯入套用人設、設定同步匯入）
  改完都推 `{type:"identity", identity:{...}}` SSE 事件。
- **前端即時套用**：`applyIdentity()`（`assets/js/02-ui.js`）一次更新
  標題列名字、分頁標題、輸入框提示、歡迎語、狀態面板、設定頁、對話裡
  所有名字（`[data-identity-name]`）與頭像（`[data-avatar-live]`）、
  個性顯示、設定欄位（不搶正在打字的欄位）與主題。SSE 接 `identity`
  與 `config`（整包匯入後靜默重抓身分+設定）事件，其他分頁/裝置同步。
- **直接改名入口**：設定＞一般新增名字/emoji/個性（vibe）欄位，離開欄位
  即儲存並即時生效；狀態面板「改名字」直接跳輸入框改，不再丟回對話。
- **進行中對話免重啟**：`session_signature()` 納入名字/emoji/個性，
  以及同類的本地核准 env（`MEOWSE_LOCAL_APPROVAL`，spawn 時注入）與時區。
  任一變更，下一則訊息自動以新 system prompt 重啟 session 並重放上下文
  （既有記憶刷新機制）；正在跑的那一輪不中斷，下一輪起用新名字/個性。
  新對話本來就讀最新 config。
- **IDENTITY.md 同步**：改名/emoji/個性時只換 IDENTITY.md 的
  `- 名字：`/`- 頭像：`/`- 個性：` 三行，其餘使用者內容不動。
- **範本人設**：無排程的 Bot 包也套用人設並推播。

## 同類設定盤點

已即時化：名字、emoji、個性、頭像（顏色/配件/表情/上傳圖/還原）、主題、
本地核准（下一則訊息）、時區（下一則訊息）、設定同步匯入整包。

仍需重啟（介面已誠實標示、非本次範圍）：區網綁定位址（bindAddr）、
系統匣開關、Quick chat 全域快捷鍵；還原備份/匯入資料後重新整理頁面
（整包資料替換，刻意如此）。MCP server 啟停進 system prompt 的清單
目前不在 session 簽名內，進行中對話要等記憶/技能/身分任一變更或新對話
才更新清單（工具本身經 `meowse_mcp_list` 即時查，不受影響）。

## 驗證

`cargo test --test v2410_identity_live`（fast 閘門已含）：真 App API +
真 SSE 訂閱收 identity 事件（改名/config/avatar/範本四路徑）、
IDENTITY.md 同步、session 簽名守衛、前端 `applyIdentity` node 真跑、
接線守衛。真瀏覽器目視與 Windows 真機待實機驗證。
