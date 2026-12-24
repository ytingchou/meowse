# 副作用與狀態殘留盤點（v0.23.1 子任務 C）

> 起因（使用者原文）：「像前面點設定會新開瀏覽器跟對話明明處理完了
> 卻還有處理中的狀態 這兩種類似的問題請你想辦法提前找出所有類似的問題」
> 追加：「所有副作用的問題也都幫我抓出來」
>
> 基準：HEAD `8da60ae`（v0.23.0）。下文 `src/...:行號` 皆指該版；
> `assets/index.html` 行號指本輪前端修復前。方法：全 repo grep 盤點 +
> 逐呼叫點判讀觸發路徑 + 黑箱測試實跑（假執行檔 spawn 計數、唯讀 GET
> 檔案快照）。前端（assets）問題已直接修；後端問題列清單給 coordinator，
> 並以 `tests/v231_side_effect_state.rs` 紅燈檢查釘住（修好轉綠）。

## 結論先行

- 盤點規模：路由 GET 68 / POST 147 / PUT 15 / PATCH 8 / DELETE 13；
  生產程式碼 `Command::new` 29 處（含 1 處測試）、thread spawn 52、
  檔案寫入點約 104、刪除約 70、搬移/複製 32、TCP connect 13、
  HTTP 外連函式呼叫約 30、桌面通知呼叫 22、`window.open` 3、
  `target="_blank"` 4、剪貼簿寫入 15、環境變數讀 67 / 寫 2。
- 抓到問題 16 項：前端已修 9 項（F1–F9）、後端待 coordinator 修 7 項
  （B1–B7，其中 4 項已有紅燈測試）。最高優先：**F1 外部圖片自動載入**
  （模型輸出一渲染就連外網，已修）與 **B1 設定頁每次渲染 spawn whisper**
  （與「點設定開 Chrome」同類，實測連打 5 次 spawn 5 次，待修）。
- 唯讀 GET 檔案副作用實測乾淨：13 條設定/狀態類 GET 連打兩輪，
  home 快照不變（`readonly_gets_do_not_write_files` 綠）。
- 已知且經使用者拍板的設計（本地核准預設關、0.0.0.0 綁定、agent 本地
  工具不跳卡）不在問題清單，見文末「已接受的設計決策」。

## 問題清單

| # | 嚴重度 | 問題 | 證據 | 狀態 |
|---|---|---|---|---|
| F1 | 中高 | Markdown 外部圖片渲染即自動載入：模型/對方訊息含 `![x](https://…)`，一打開對話就連外網（追蹤像素、可探內網服務），無需點擊 | assets `md()` 原直接產 `<img src>` | **已修**：改「載入外部圖片」按鈕，點擊才載入 |
| F2 | 中 | 核准卡串話+死按鈕：`renderMessages` 把所有對話的待核准卡插進目前對話，且未綁定事件（按了沒反應）；在別對話回覆後本分頁卡片殘留 | assets `renderMessages`/`showHelp`/`answerHelp` | **已修**：只插本對話卡、重繪後 `bindHelpCards()`、回覆失敗移除失效卡、同 id 不重複插卡 |
| F3 | 中 | 快速切換對話競態：慢的舊 `openChat`/`loadChats` 回應晚到，覆蓋目前對話/清單（藍點、未讀、處理中狀態串到別對話） | assets `openChat`/`loadChats`/`reconcileRunning` 無序號 | **已修**：`chatSeq`/`chatsSeq` 守衛；非 running 補清 stream 泡泡 |
| F4 | 中 | 插話/排隊送出失敗誤清狀態：回合還在跑，送 steer/followUp 失敗卻清泡泡+`setRunning(false)`，UI 顯示閒置但後端還在跑；HTTP 已拒絕仍留 pending-send 卡與輸入框還原互相矛盾 | assets `sendText` catch | **已修**：`wasRunning` 區分；HTTP 錯誤清 pending、斷線才留 |
| F5 | 低中 | busy 按鈕殘留：`lastTrigger` 永不清除，背景 api（SSE/計時器）會停用使用者上次點的按鈕；原本 disabled 的按鈕被 api 完成誤啟用 | assets `api`/`busyStart`/`busyEnd` | **已修**：消費後清空、還原進 busy 前的 disabled |
| F6 | 低中 | MCP OAuth 開窗被彈出封鎖：先 `await post` 再 `window.open`，瀏覽器靜默擋下，使用者只看到 toast、後端 pending 殘留 | assets OAuth 啟動 | **已修**：點擊當下先開 about:blank，成功導向、失敗關閉 |
| F7 | 低 | 佇列列殘留：done/error/停止後 queueBar 不清 | assets SSE 事件處理 | **已修**：三處補 `renderQueue(null)` |
| F8 | 低 | 巢狀對話框覆寫 `modalPending`，前一個 Promise 永遠懸掛（呼叫端 await 不回來）；取消對話框把 trigger 還原給背景 api | assets `confirmDialog`/`promptDialog`/`settleModal` | **已修**：`beginModal` 先 settle 前一個；取消不還原 trigger |
| F9 | 低 | 語音訊息存錯對話：用上傳當下的 `state.chatId`，錄音中切換對話就存到別的對話；取消選分享包檔案 Promise 懸掛 | assets 錄音上傳/`pickPackageFile` | **已修**：綁錄音開始的 chatId；`input.oncancel` resolve |
| B1 | 中 | **設定頁每次渲染 spawn whisper**：`voice_status()` 每次都跑 `whisper --help` 偵測類型（5 秒 timeout、無快取）。觸發：GET `/api/v11/settings`、GET `/api/voice/status`、PUT 設定回應；前端設定＞一般與資料頁每次渲染都打 | `src/v11.rs:3162,3225`、`src/app.rs:6708,6913`；實測 5 次 GET spawn 5 次 | **待修**（紅燈測試 `settings_get_does_not_respawn_whisper_probe`）。建議：比照 browser `detected()` 快取（路徑+mtime+size 失效），或只在按測試/轉錄時偵測 |
| B2 | 中 | 排程 running 登記不一致：`sched_running` 只在定時派發/手動執行/agent 執行三條路徑登記；hook 觸發、解除阻擋 runNow、錯過補跑、中斷補跑、公開 `execute_schedule` 未登記 → 執行中守衛看不到、可與手動執行重疊跑同一排程、併發上限可繞過（列表顯示靠 run_history，所以看得到 running 卻擋不住重疊） | `src/app.rs:2994,3112,3128,3163,5294,5421,7160,9856` | **待修**（紅燈 `every_schedule_spawn_registers_running`，實測 4 個未登記觸發點）。建議：登記收斂到 `execute_schedule_opts` 入口 RAII guard |
| B3 | 低中 | OAuth pending 永不清除：`oauth_pending` 只 insert 不 remove，完成/失敗/逾時後 GET status 永遠顯示舊 pending/結果 | `src/app.rs:11994,12236,12257` | **待修**（紅燈 `oauth_pending_is_cleared_after_finish`）。建議：完成後 remove 或加時間戳+TTL |
| B4 | 低中 | 刪對話不清待核准卡：DELETE chats 清 session/stream/citations，但該對話 `pending_helps`/`gated_waiters` 殘留 → badge 計數不歸零、其他分頁卡片殘留、waiter 等到 10 分鐘逾時 | `src/app.rs:4667` | **待修**（紅燈 `delete_chat_clears_pending_helps`）。建議：刪對話一併清 helps 並廣播 resolved |
| B5 | 低中 | 每日更新檢查預設開啟、對外連 GitHub：`enabled=true` 預設，排程迴圈每 15 秒 tick，首次啟動約 15 秒就外連；mode=download/auto 時還會自動下載/套用+重啟（需使用者改過設定，預設 notify）。公司離線環境屬非預期外連 | `src/v10.rs:1100`、`src/app.rs:8533` | **待決策**：建議預設關或首次啟動徵詢；至少在 doctor/設定明示。未寫紅燈（產品決策） |
| B6 | 低 | 唯讀 GET 有 spawn/連線副作用兩處：GET `/api/v12/desktop/windows` 每次 spawn powershell/wmctrl（前端無呼叫點）；GET `/api/mcp/tools` 未連線時會 spawn stdio MCP server 或連 HTTP，無參數時對所有啟用 server 逐一連（前端是點「工具」才打，意圖明確；agent `mcp_list` 也走這條） | `src/app.rs:5746,12165`、`src/mcp.rs:2800` | **待修（低）**：windows 改 POST 或快取；mcp/tools GET 只回快取、連線改 POST，或文件標明。對照正面例：`/api/mcp` 與 doctor 明示不主動連線（`src/mcp.rs:3073`） |
| B7 | 低（待驗） | Windows 非互動子程序未設 `CREATE_NO_WINDOW`：全 repo 只有 quick-chat 拉 server 設了（`src/desktop.rs:502`）；powershell（DPAPI/TTS/剪貼簿/視窗列舉）、tasklist/taskkill、whisper/ffmpeg、pi 的 cmd.exe 包裝、MCP stdio server、supervisor 子程序皆無。meowse.exe 是主控台子系統，有主控台時共用不開新窗；autostart/匣常駐等無主控台情境**可能**閃黑窗——未實機證實 | `src/v12.rs:384,1552,1575,2555`、`src/v15.rs:1013`、`src/pi.rs:168`、`src/mcp.rs:639` | **待實機驗證後修**：非互動 spawn 統一加 `CREATE_NO_WINDOW`（與 `CREATE_NEW_PROCESS_GROUP` OR 合併，見 `src/v15.rs:538` 註解的覆寫語意），驗證 pi/MCP 不受影響 |

另有小項未修（記錄備查）：催進度對話框開著時回合完成，按「請助理回報
進度」會以 steer 送出新回合；error 事件文案「訊息已還原、沒有送出」
與後端回合錯誤時訊息其實已送出不一致；`api()` 無 timeout，server 卡住
時 busy 按鈕與 sendText 會一直等（長請求如轉錄/匯入需分級 timeout，
建議 coordinator 一併設計）；分享 pending 包「丟棄」無確認（低風險）。

## A 類：外部程式 spawn 盤點（29 處）

觸發時機分類：**點擊**=使用者明確操作；**渲染/GET**=只是看畫面就觸發
（問題類）；**背景**=排程/啟動/常駐迴圈；**agent**=助理工具呼叫。

| 位置 | 程式 | 觸發 | 預期? | 備註 |
|---|---|---|---|---|
| browser.rs:753 | Chrome/Edge `--version` | 渲染/GET（doctor/status） | 已守衛 | v0.22.3 快取+Windows 零 spawn，測試釘住 |
| browser.rs:1362 | Chrome/Edge 啟動 | 點擊/agent 瀏覽 | 是 | 使用者專屬 profile |
| v11.rs:3162 | whisper `--help` | **渲染/GET** | **否（B1）** | 無快取、5 秒 timeout |
| v11.rs:3316,3333,3356 | ffmpeg/whisper 轉錄 | 點擊（語音訊息） | 是 | 產出落 Library |
| desktop.rs:494 | meowse 自己（quick-chat） | 快捷鍵 | 是 | 唯一設 CREATE_NO_WINDOW |
| desktop.rs:1151,2222 + ShellExecuteW:1909 | xdg-open/open/預設瀏覽器 | 點擊/agent open_url | 是 | open_url 呼叫點 9 處皆點擊或 agent 工具 |
| desktop.rs:1244 | notify-send | 背景（通知） | 設定內 | 另有 D-Bus/Windows balloon 路徑 |
| desktop.rs:1742 | notify-send `--version` | doctor 渲染 | 低 | Linux doctor 探測，無快取但極快；可比照快取 |
| mcp.rs:639 | MCP stdio server | 點擊連線/agent/B6 GET | 大致是 | B6 為 GET 語意問題 |
| pi.rs:168,173 | pi（cmd.exe 包裝 .cmd/.bat） | 送訊息/agent | 是 | pi --version 探測有快取（pi.rs:334） |
| v12.rs:321,339,352 | secret-tool 存/讀/清 | 點擊啟用 keychain/啟動自動解鎖 | 大致是 | Linux 啟動時只要 vault 存在就 lookup，可能跳 GNOME keyring 解鎖框；Windows 只在 DPAPI 檔存在（已 opt-in）才跑 powershell |
| v12.rs:384 | powershell DPAPI | 同上 | 是 | |
| v12.rs:1552,1575 | espeak/powershell TTS | 點擊朗讀 | 是 | |
| v12.rs:1719,1728 | ffmpeg 探長度/抽幀 | agent 媒體工具 | 是 | |
| v12.rs:2555 | run_capture 通用（剪貼簿/視窗/截圖） | agent 工具/B6 GET | 大致是 | 剪貼簿 set 走 stdin |
| v12.rs:2615 / app.rs:10632,10661 | tasklist | 背景（hook/tracking proc 探測，每 15 秒） | 設定內 | 使用者建了 proc 探測才跑；頻率需知情 |
| v15.rs:1013 | taskkill | 停止子程序樹 | 是 | |
| v14.rs:398 | supervisor 拉子程序 | 啟動 | 是 | 崩潰自動重啟+更新回退 |
| mcp.rs:3206 | python3 | 測試 | — | 非生產 |

前端開窗：`window.open` 3 處（Library 開啟、OAuth 已修 F6、分享 Space）
皆點擊觸發；`target="_blank"` 4 處（markdown 連結、map 卡、sources）
皆點擊+`rel=noopener`；下載 `a.click()` 約 20 處皆點擊（匯出/診斷/
分享包）；`location.reload` 僅匯入還原/清除資料確認後；
`Notification.requestPermission` 僅設定按鈕；`new Notification` 僅已
授權+分頁隱藏+設定開啟；麥克風/語音辨識僅錄音點擊；無 geolocation。

## 全部副作用類別清單

每類標示：觸發時機 / 是否使用者預期 / 可逆性 / 失敗殘留。

| 類別 | 觸發時機 | 預期? | 可逆? | 失敗殘留與守衛 |
|---|---|---|---|---|
| 檔案寫入（約 104 點） | 每次操作存 data.json+journal、草稿 sidecar、Space 檔案+版本快照、heartbeat 每 2 秒、runtime/desktop-status、範例 Space 種子、排程種子 | 是（本機資料） | 版本快照/備份可還原 | atomic_write；匯入前 backup-before-import；更新套用備份舊執行檔+checksum+supervisor 回退 |
| 檔案刪除（約 70 點） | 刪對話/檔案、trash purge、retention 上限（inbox/feed/run_history）、imports 配額 >50 刪最舊、回收桶 30 天自動永久刪除 | 大致是；自動刪除類有設定 | 回收桶可還原；purge/retention 不可逆 | purge/清除資料有確認（RESET 輸入）；自動 purge 有 log_activity；trash 還原 overwrite 需確認不靜默覆寫 |
| 搬移/複製（32 點） | trash 搬移/還原、備份、更新替換執行檔、Library 匯入 | 是 | 多數可逆 | 還原衝突 needConfirm |
| 網路請求（外連約 30 點+TCP 13） | 模型/Pi、MCP HTTP、Telegram 長輪詢（啟用時）、ntfy、更新檢查（B5 預設開）、OAuth discovery/refresh、Network 對等連線、CDP 本機探測（status 每次 TCP+list_tabs）、hook net 探測 | 除 B5 外皆設定/點擊/agent | 不適用 | Telegram 錯誤 10 秒重試、每輪寫 settings 時間戳（約 25 秒一次寫檔，狀態文案非人話，小項）；connector hook 有 allowBackground+readOnly 雙守衛 |
| 外部程式（29 點） | 見上表 | 除 B1/B6 外是 | 不適用 | B7 主控台閃窗待驗 |
| 通知（桌面 22 點+前端 1） | 回合完成/核准/排程/預算警戒/headline 變化 | 設定內 | 不適用 | toast 去重合併（30 秒/失敗 5 分鐘窗、保留上限）；headline 變化才通知 |
| 剪貼簿（寫 15 點） | 前端 8 處點擊複製；agent clipboard_get/set（set 需核准，system prompt 明示） | 是 | 覆蓋原剪貼簿不可逆 | 點擊觸發；agent set 有閘門 |
| 登錄/自啟 | autostart 開關點擊寫 HKCU Run / XDG .desktop；全域快捷鍵註冊（啟動） | 是（toggle 即意圖） | 可關閉還原 | desktop_json 唯讀回報狀態 |
| 環境變數 | 讀 67 處；寫 2 處：測試 1、截圖 `MEOWSE_SHOT_PATH` set_var（app.rs:12414） | 截圖寫入非預期 | 程序內殘留 | **小項待修**：污染本程序環境、被之後 spawn 的 pi/MCP 繼承、平行截圖競態；建議改 Command env 傳遞 |
| 資料庫 | Spaces data.db（v13 SQLite dlopen 系統庫）、`/api/databases/execute` 使用者 SQL、agent db_* 工具 | 是 | 依 SQL；前端危險操作有 confirm | doctor 回報 SQLite 可用性 |
| 排程觸發 | 每 15 秒迴圈：due 派發、hook file/proc/net/mcp 探測、tracking auto_check、quiet review、auto backup、retention、預算警戒、token 輪替（設定時）、blocked 自動解除、更新檢查 | 使用者建排程/設定為前提；頻率需知情 | 執行本身依任務 | B2 running 登記不一致；錯過/中斷補跑會真的執行 |
| 分享送出 | Network send（ask 規則跳確認卡、network: scope 保留跳卡）、分享包匯出下載、經 Network 傳送（對方 pending 預覽才匯入、不自動安裝） | 是 | 送出不可撤回 | 匯出掃描攔截密鑰；匯入預覽+confirm、設定逐段勾選 |
| 憑證存取 | vault 解鎖/CRUD、keychain 存讀清、vault: 引用解析（MCP/Telegram/ntfy/媒體）、OAuth token 存 vault+到期 refresh、啟動自動解鎖 | 大致是 | 可清除/輪替 | agent 只拿受限短期 token（12 小時）不給主 token；診斷包去敏 |
| 前端本機狀態 | localStorage 寫/刪 19 處（草稿/composer/pending-send/偏好）、serviceWorker 註冊（載入時） | 是 | 可清除 | F4 pending-send 矛盾已修 |
| 啟動即發生 | supervisor 子程序、Pi 模型探測、pi --version（快取）、keychain 自動解鎖、Telegram 輪詢、LAN listener（啟用時）、tray+快捷鍵、開瀏覽器（--no-open/--autostart 除外）、中斷工作恢復/補跑排程+通知、舊密鑰遷移、索引預熱 | 大致是 | — | 皆有設定或啟動意圖；B5 更新檢查為例外 |

不可逆操作確認盤點（皆有 confirmDialog 或等效守衛）：刪對話/訊息/
帖子/追蹤/目標/排程/檔案/憑證條目/MCP server、trash purge、還原
版本/備份還原（dry-run+confirm+備份）、清除資料（輸入 RESET）、套用
更新、重啟服務、開區網存取、重產憑證、撤銷裝置 token、分享傳送、
解除連線、各類分享包匯入（預覽+confirm+overwrite 守衛）、DB 危險
SQL、一鍵全關主動、套用 Bot 範本。無確認但點擊即意圖：排程立即
執行、停止子任務/workflow/瀏覽器、Feed 產生、ntfy 測試、MCP 測試
連線、autostart 開關、LAN token 建立（明文只顯示一次）。

## B 類：狀態殘留盤點

已守衛（正面例）：finalize 清 queue/running、abort 1.2 秒兜底
finalize、刪對話清 stream/citations、pending_helps persist+重啟恢復
+10 分鐘逾時自動 deny（2/5 分鐘提醒）、toast 去重、browser/pi 偵測
快取、MCP doctor 不連線、分享 pending 不自動匯入、Space iframe
sandbox+受限連結（主 token 不進 Space）、widget iframe sandbox+CSP、
avatar 限 data URL、PDF/HTML/SVG CSP sandbox。

待修（後端）：B2 排程 running 登記、B3 OAuth pending、B4 刪對話
helps；另 panic 殘留類（皆「若 thread panic」假設，建議 RAII 或
catch_unwind，標待驗）：`workflow_running`（app.rs:11686 結尾 retain，
panic 則殘留且 run 停在 running）、`telegram_running`（11243，panic
殘留 true 永不重啟）、`search_warming`（app.rs:221，panic 停 true，
搜尋永遠標 indexing）、`sched_running` 同理。help 無 resolved 廣播：
A 分頁回覆後 B 分頁卡片殘留到點擊（前端已修點擊失敗移除；後端建議
broadcast help-resolved）。

前端已修：F2–F4、F7、F8（見問題清單）。

## 測試結果

新增 `tests/v231_side_effect_state.rs`（7 項）：

- 綠（3）：`doctor_and_status_gets_share_cached_browser_detection`
  （doctor/status/browser GET 連打 spawn ≤1）、
  `readonly_gets_do_not_write_files`（13 條 GET 兩輪 home 快照不變）、
  `frontend_state_residue_guards_present`（F1–F9 守衛字串）。
- 紅（4，待 coordinator 修後轉綠）：
  `settings_get_does_not_respawn_whisper_probe`（實測 spawn 5/5）、
  `every_schedule_spawn_registers_running`（4 個未登記觸發點）、
  `oauth_pending_is_cleared_after_finish`、
  `delete_chat_clears_pending_helps`。
- 既有檢查：`secret_scan` 綠、`settings_window_stream_residue` 綠、
  assets JS `node --check` 通過。
- 未跑：完整 verify_fast/CI（依任務不 CI；且並行子任務 A 拆 app.rs 中）；
  Windows 實機（B7 閃窗、CREATE_NO_WINDOW 影響）未驗證。

## 已接受的設計決策（非問題，勿誤修）

- 本地核准預設關（store.rs:111）：本地 confirm 預設自動放行，只保留
  憑證接管/workflow 核准點/select/Network 分享跳卡——使用者
  2026-12-23 明確選本地大幅簡化。agent 本地工具不跳卡同理
  （app.rs:962 system prompt 明示）；Pi bash/write 危險模式由
  extensions/meowse-approval.ts 攔截（fail closed）。
- 主 server 預設綁 0.0.0.0+隨機 token（v0.22.3 使用者明確要求，
  doctor 有警告文案）。
- doctor CLI 寫 `.doctor-probe` 探測檔後刪（CLI 明確執行，crash 時
  可能留檔，低風險）。

## 整合修復結果（v0.23.1）

- B1 已修：whisper 探測快取（路徑+mtime+size 失效）。
- B2 已修：sched_running 登記收斂 execute_schedule_opts 入口
  RAII guard（claim 失敗第二份不重疊、Drop 必清）；定時派發
  本地計入併發上限。
- B3 已修：OAuth 完成/失敗/逾時 remove pending（結果進
  Inbox/Activity/通知）。
- B4 已修：刪對話清 pending_helps、waiter 立即 deny、廣播
  help-resolved（回覆核准卡亦廣播，其他分頁同步移除）。
- B5 已修：每日更新檢查預設關（公司離線不非預期外連），
  設定＞一般可開啟；既有 update.json 明確值保留。
- B6 已修：GET /api/mcp/tools 只回快取、POST 才連線（前端
  「工具」改 POST）；GET desktop/windows 5 秒快取。
- B7 已修（未實機）：非互動子程序 CREATE_NO_WINDOW
  （util::command_no_window；pi/MCP 與程序樹旗標 OR 合併；
  supervisor 子程序與瀏覽器 GUI 不套）。Windows 實機待驗。
- tests/v231_side_effect_state.rs 7 項全綠。
