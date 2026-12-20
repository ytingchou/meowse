# Meowse v0.5.0 盤點：Performance／主動提醒／記憶 vs Muse bot

盤點日期：2026-12-20。方法：真量測（Linux VM、dist binary、DEMO/fake-pi、壓力資料注入）＋程式碼審查（附檔案/行號）＋對照 Muse 官方文件（`~/docs/`）。
量測環境限制：無真 Pi（模型推論 TTFT 未量）、無 Windows 實機、無真 Chrome CDP/MCP server 量測；數字證明的是本機框架成本，不是端到端體驗。
不可比之處：Muse 是雲端 VM 常駐＋原生 app＋push，電腦關機照跑；Meowse 是本地單一 exe，關機即停。這是架構差異，不是實作偷懶，下文逐項區分「本地可補」與「架構天花板」。

## 總表

| 面向 | 評級（vs Muse） | 一句話 |
|---|---|---|
| Performance | **接近（本機框架甚至更輕），但資料長大後有硬傷** | 2.7MB binary、4ms 冷啟動、4MB RSS；瓶頸是 JSON 全檔重寫＋全域鎖、無索引搜尋、Pi 程序管理 |
| 主動提醒 | **明顯較弱** | 排程引擎接近，但主動層是空殼：proactive/免打擾/mute 設定只存不用、巡邏與 Feed/Ideas 預設不跑、對話不能建排程、無 push |
| 記憶 | **明顯較弱** | 檔案骨架對齊形狀，但無自動萃取、無背景整理、召回硬截斷切尾、搜尋名為 TF-IDF 實為子字串、forget 不完整 |

建議 v0.6 優先順序見文末。

---

## 一、Performance

### 結論
接近 Muse 的使用感受下限（本機框架極輕），但資料量長大後三個硬傷會先爆：JSON 全檔寫放大、全域鎖序列化、無索引搜尋。真 Pi＋模型首字延遲未量，是端到端最大未知數。

### 證據（真量測，median）

| 項目 | 數字 |
|---|---|
| Binary | Linux 2,821,072 B（2.69 MiB）；Windows 3,175,424 B（3.03 MiB） |
| index.html | 138,518 B；gzip 後 40,306 B（但 server 不送 gzip） |
| 冷啟動（spawn→health 200） | DEMO 4.2ms；fake-pi 57.7ms（同步 `pi --version` spawn，`src/pi.rs:131`，真 Pi 只會更慢）；壓力資料 128.9ms |
| RSS | 空資料 4.0MB；壓力資料啟動 21.8MB，搜尋/寫入後 HWM 71.8MB |
| 閒置 CPU | 16 秒跨一個 scheduler tick 約 0.06% 單核，近乎零 |
| API 延遲（空資料） | 全部 sub-ms（overview/chats/messages/search/status） |
| 串流首事件 | 框架 ~1.4ms（DEMO 首 delta 150ms 是人工 sleep，非框架成本）；fake-pi 新 session 首則 47ms（spawn），後續 ~1.5ms |
| System prompt 注入 | 預設約 1,334 字元；記憶截斷上限 12,000 字元＋MCP/瀏覽器段，最大約 12.6k 字元（粗估 8–12k tokens，未用 tokenizer） |

壓力情境：200 對話×50 訊息（10,000 則）、1000 個記憶檔案（3.06MB）、100 排程、50 目標，`data.json` 8.45MB（pretty，compact 7.03MB，膨脹 1.20×）。

| API（壓力） | median | 備註 |
|---|---|---|
| overview | 0.45ms | 有界 take，佳 |
| chats 列表 | 1.65ms | 200 筆全回 64.5KB |
| chat messages（50 則） | 0.52ms | 無分頁全回 |
| search 命中常見詞 | 0.71ms | limit 早退 |
| **search miss／稀有詞** | **76–78ms** | 全掃 10,000 則，每則配置 chars＋to_lowercase（`src/store.rs:540`），全程持 store 鎖 |
| **memory search 命中** | **46.5ms，回 261KB** | cap bug：`out.len()>=100` 只 break 內層迴圈（`store.rs:437`），回約 1,095 筆 |
| **memory search miss** | **69.4ms** | 每查讀全部 1000 檔 |
| 小寫入（改目標標題一字／存草稿／toggle reaction） | **各約 20.5ms** | 每次全檔 `to_string_pretty`＋atomic write＋fsync 重寫 8.45MB（`store.rs:240`），多數呼叫點持有全域 Mutex（`src/app.rs:30`，全檔 53 處 `store.save()`） |
| 送一則訊息 | 3 次全檔重寫（約 25MB），首字前先付約 46ms | user 訊息（`app.rs:2345`）、routes（`app.rs:2394`）、finalize（`app.rs:752`） |
| 併發 search miss 20 執行緒×5 | median **1,540ms**、13 req/s | 全序列化在 store 鎖後 |
| 草稿自動存 | 前端 600ms debounce（`index.html:691`） | 打字停頓就觸發一次 8.45MB 重寫 |

Pi 路徑：
- 每對話一個常駐 Pi 程序（`ensure_session` 快取，`app.rs:488`），不是每則 spawn；但**無閒置回收/LRU**，開過的對話越多常駐程序越多（fake-pi RSS 各約 11.8MB，真 Pi 為 Node 預期更大）。
- 一次性任務（排程/子代理/Feed/Ideas/CLI ask）每次 spawn（`app.rs:763,854`）；`Session::kill` 只 kill 不 wait，**實測留下 zombie `<defunct>`**，長期跑排程會累積。
- 每則訊息多一次 `set_model` RPC 等回應，同模型不跳過；CLI ask 固定 sleep 300ms（`main.rs` ask 段），fake-pi 全程 403ms。
- 記憶注入只在 session spawn 時，之後更新不刷新既有 session。

背景：scheduler 單執行緒每 15 秒 tick（`app.rs:1004-1006`），同迴圈處理排程與 file hooks（contains 型每 tick 全檔讀）；到期排程各自 spawn 執行緒跑 oneshot，**無併發上限**。Feed/Ideas 無週期背景生成，只有手動或使用者安裝的排程範本；`proactive_*` 設定 src 內無消費者。

架構風險（程式碼證據）：
- thread-per-connection 無上限（`http.rs:164`）；全域單一 Mutex 保護所有讀寫/搜尋/save，搜尋與 fsync 都在鎖內。
- HTTP `Connection: close`＋`no-store`＋無 gzip（`http.rs:186`），每次載入重下 138.5KB；body 上限 64MB 直接截斷、超限 JSON 靜默變空物件（`http.rs:130`）。
- SSE unbounded channel、無 Last-Event-ID/重播，斷線事件遺失。
- 長對話全量渲染：`renderMessages` 全量 innerHTML＋每則跑 md()、`bindMsgActions` O(n²)、串流每 delta 全文重跑 md（`index.html:556,563,625`）；未用真瀏覽器量 render 時間，此為程式碼推論。
- 附件 base64 塞 JSON（+33%）、無壓縮/縮圖/去重、server 無逐檔上限。
- CDP Chrome 啟動後常駐、browser action 無序列化鎖、每次 action 固定 sleep 400ms 查下載；MCP stdio server 首次使用後常駐＋2 執行緒/台、無閒置回收（`mcp.rs:946`）。本次未實跑 Chrome/真 MCP。

### 缺口（依影響排序）與補強

| # | 缺口 | 補強 | 工作量 |
|---|---|---|---|
| 1 | 全檔 JSON 重寫＋全域鎖（小寫入 20ms/8.45MB、併發搜尋 1.54s） | 換 SQLite/WAL 或 append journal；至少 compact JSON、save 移出鎖外、草稿/routes 不同步 save、寫入合併 debounce | M–L（SQLite）／S（緩解） |
| 2 | 搜尋全掃持鎖＋memory cap bug（miss 77ms、回 261KB） | 修 cap、建倒排索引或快取、搜尋改 snapshot/RwLock | S–M |
| 3 | Pi 程序生命週期（常駐無回收、zombie、啟動同步 `--version`） | kill 後 wait、session 閒置回收/LRU、模型清單快取落盤、`set_model` 同模型跳過 | S–M |
| 4 | 前端全量渲染 O(n²) | 訊息分頁/虛擬化、串流增量 append＋paint 節流、done 不 refetch 全量 | M |
| 5 | HTTP 無 keep-alive/gzip/cache | index 送 gzip＋ETag、API keep-alive、連線池上限 | S |
| 6 | 附件 base64 JSON | multipart/串流上傳、圖片縮圖、server 逐檔上限與明確錯誤 | M |
| 7 | SSE/排程無界 | bounded channel＋慢消費者斷開、排程併發上限與 jitter、hook contains 先篩 mtime/size | S |
| 8 | CDP/MCP 常駐成本 | 閒置自動關閉、browser action 序列化佇列、拿掉固定 400ms sleep | S–M |

---

## 二、主動提醒

### 結論
明顯較弱。排程引擎接近 Muse（cron/interval/once/hook、run history、回原對話都有），但主動層大半是空殼：proactive 開關/頻率/主題/免打擾/目標 mute 只存不用，巡邏/Feed/Ideas 預設都不跑，且本地架構下電腦關機或 exe 沒開就什麼都不發生、沒有 push。Muse 基準見 `~/docs/scheduling-and-watching.md`、`~/docs/calls-texts-notifications.md`、`~/docs/feed.md`、`~/docs/ideas.md`、`~/docs/goals.md`。

### 證據

排程：
- 種類 once/interval/cron/hook 四種（`store.rs:124`），cron 5 欄含 `,`/`-`/`/`、dom+dow OR 語意正確（`util.rs:180-249`）。✅ 對齊甚至多 hook。
- scheduler 每 15 秒 tick、先推進 next_run 防重複、同 id 不重入（`app.rs:1004-1066`）。✅ Muse 也是 polling。
- **錯過不補跑**：啟動時 `check_missed_schedules`（`app.rs:967-1002`）只把 missed+1、once 直接停用、週期跳下一次，Inbox 留一則通知；missed 不計錯過幾期。例外：程序活著但電腦睡眠，醒來 due 會補跑一次。❌ Muse 雲端常駐照跑。
- 重開機：排程存 data.json 自動續排；但執行中被殺的 run 無紀錄、無 resume，run_history 只在完成後寫（`app.rs:1080-1083`）。⚠️
- 時區固定 offset、預設 +480（`store.rs:14,42`），API 可改但 UI 無欄位，無 IANA/DST。⚠️ 台灣夠用，出國就錯。
- **無重試/退避/blocked 暫停**：失敗寫 history＋「（失敗）」、下次照常；背景遇核准直接失敗；失敗也 broadcast「排程已完成」誤導（`app.rs:1071-1105`）。❌
- 結果送達 target 三選 chat/inbox/feed；但 chat 已刪時結果靜默消失只剩 history 摘要。✅ 大致對齊。
- **Edit in chat 是斷頭草稿**：只把文字填進 composer（`index.html:1374-1378`），agent 沒有排程工具，送出後改不了排程；對話裡也不能建排程。❌ Muse 核心體驗是「說一聲就排好」。
- Run history 每排程 30 筆 {ts,status,summary 160 字}，無耗時/錯誤細節；手動 run 不查執行中狀態可重複併發（`app.rs:1630-1646`）。⚠️

Hooks：條件只有 `file:<路徑>` mtime 與 `file:<路徑>:contains:<文字>`（`app.rs:2617-2634`），只能看 Meowse home 內；15 秒輪詢 UI 有誠實標示。首次觀察只建 baseline 不觸發；contains 文字還在時內容再變不重觸發；檔案刪除永不觸發；無目錄/glob/regex/信箱/行事曆條件。

Proactive／Feed／Ideas／目標：
- 早中晚巡邏只有範本（09:00/12:30/21:30，`app.rs:2642-2656`），**預設不啟用**，UI 範本清單還漏了 patrol-noon；prompt 只看目標/待辦/未讀，無變化偵測。
- **對話安靜後回顧、主動開話題完全沒有**；無 quiet-moment 判斷與節奏控制。Muse 會等安靜時刻、權衡已發送量、緊急才提前。
- 信箱/行事曆無連接器，變化偵測不到；檔案只有 hook。
- Feed 手動 Generate 與 brief 存檔觸發做對（含 brief+taste 注入）；每日自動靠 opt-in 範本 feed-daily，且範本 prompt 沒注入 brief/taste 實際值，品質低於手動版。Muse 系統排程自動生成、無 off switch。
- Ideas 手動 generate 產 3 張卡、14 天過期；但 ideas-daily 範本 target 是 inbox 不是 ideas，每日策展只進 Inbox 純文字、不產卡、無去重/口味。
- 目標 check-in 逐目標手動建 cron；briefing 可手動產生（這點超過 Muse）；**mute 是假的**：只存 flag＋顯示 pill（`store.rs:115`），scheduler 從不檢查，靜音後 check-in 照發。

通知：
- 瀏覽器通知：分頁 hidden＋已授權才跳；核准會 broadcast notify，設定頁誠實標「分頁開著才收得到；無原生 push」。
- Inbox 持久化＋未讀計數，但**未讀徽章沒接**：CSS 有 `.badge`（`index.html:23`）全檔無處渲染，未讀數只在首頁概覽 pill。SSE 斷線無 replay。
- 架構限制：exe 沒開/電腦關機/睡眠未醒→排程不跑、通知不存在；分頁關閉只剩落盤等下次開。無 autostart/tray（`main.rs:190-193` Ctrl+C 即結束）。

偏好控制：
- **假設定**：proactiveEnabled/Frequency/Topics/quietHours 全 codebase 只出現在 store 定義、config API、設定 UI，scheduler/execute 從不讀。關掉主動訊息或設免打擾，巡邏照跑、半夜照通知。Muse 本身也無 quiet-hours，但不會給假開關。
- 真設定：notifications 開關、逐排程啟用/暫停有效；逐目標 mute 無效。
- Taste 只記 love/unlove 與 idea-skip，只注入手動 Feed generate 最近 10 筆；刪除/Discuss/排程結果不學習。

### 缺口（依影響）與補強

前三大：1) 主動層空殼且設定造假（信任問題）；2) 對話不能建/改排程；3) 無常駐/push、once 錯過作廢、未讀徽章未接結果易埋沒。

| # | 補強（本地可補） | 做法 | 工作量 | 優先 |
|---|---|---|---|---|
| 1 | proactive 設定真的生效 | 巡邏類排程執行前查 enabled/frequency；quiet_hours 內延後通知；topics 注入 prompt；goal muted 跳過 check-in；patrol-noon 加回 UI | S | P0 |
| 2 | 預設啟用主動範本 | 首次啟動 seed 巡邏早/晚＋feed-daily＋ideas-daily（受 proactive_enabled 控制、可一鍵全關）；ideas-daily 改產卡；feed-daily 注入 brief+taste | S–M | P0 |
| 3 | Agent 排程工具 | 新增 extension `meowse-schedule.ts`（create/list/update/pause/run/history）打既有 API，system prompt 教 agent 用 | M | P0 |
| 4 | 錯過補跑策略 | once 錯過補跑一次標示遲到或 per-schedule 設定；missed 計實際期數；被殺 run 記 interrupted | S | P1 |
| 5 | 失敗重試與誠實通知 | 指數退避重試 2 次；blocked 標記暫停；失敗 broadcast 改「執行失敗」；target chat 不存在 fallback Inbox | S | P1 |
| 6 | 未讀/核准徽章 | renderNav 用 status 數字渲染既有 .badge；SSE 重連後 refresh | S | P1 |
| 7 | 安靜後回顧 | 距最後對話 >N 小時＋活躍時段＋今日未發→跑一次巡邏，有事才進 Inbox；每日上限依 frequency | M | P1 |
| 8 | 常駐化 | Windows 開機自啟＋系統匣＋關分頁不結束；doctor 檢查自啟 | M | P1 |
| 9 | Hook 強化 | contains 存內容 hash、刪除觸發、目錄/glob/regex、home 外白名單 | M | P2 |
| 10 | Taste 擴充 | Feed 刪除/Discuss 記 taste；巡邏/Feed/Ideas 共用注入 | S | P2 |

架構天花板（誠實標示）：手機 push（無雲端中繼就沒有 APNs/FCM；可選自架 ntfy/Telegram，M，引入外部依賴）；電腦關機仍執行（只能 autostart＋睡眠喚醒縮小窗口）；信箱/行事曆變化偵測（需連接器，公司內 MCP 可部分替代）；跨裝置送達。

---

## 三、記憶

### 結論
明顯較弱。檔案骨架（SOUL/USER/MEMORY/AGENTS＋daily＋people/groups）對齊 Muse 形狀，但 Muse 核心是背景自動萃取＋每日七個自我改進工作＋claim 出處/取代鏈＋語意召回＋完整 forget 規劃（`~/docs/memory.md`、`~/docs/self_improvement.md`、forget skill），Meowse 這層幾乎全靠 agent 自覺與使用者手動啟用範本，且兩處宣稱過頭（TF-IDF、forget 掃描範圍）。

### 證據

寫入：唯一機制是 system prompt 一句規則「學到重要事實…更新 MEMORY.md 或當日筆記」（`store.rs:315-317`）＋AGENTS 範本同句。無每輪後處理、無萃取管線、無 watermark、無去重；漏寫與重複都無從偵測。手動編輯路徑齊全（Identity 面板），但 PUT 只用 `safe_path` 擋 `..`（`store.rs:457-464`），可寫 home 內任意相對路徑，範圍未限縮。Muse 是背景 job 每日從對話/信件/通知萃取並標來源，加 session 內即時記錄。

召回注入：`system_prompt()`（`store.rs:292-323`）全量注入 SOUL→USER→MEMORY→AGENTS＋最近 3 天 daily，總長 >12,000 字元從頭截斷——最先被切的是排最後的 daily 與「記憶規則」本身，其次 MEMORY.md 尾段，**越新的事實越容易消失**；無相關性挑選、無每檔配額、無摘要層。Muse 是 MEMORY.md 全量＋40,000 字元門檻觸發重建、細節移 topic 檔；Meowse 12k 約三分之一且無重建。IDENTITY.md 建了範本卻不在注入清單；people/groups 完全不注入、無 INDEX，agent 只被告知寫、沒被告知讀——關係頁寫了等於不存在。注入只在 session spawn 時（`app.rs:488-500`），同一對話中途更新的記憶該 session 永遠看不到。

搜尋：`memory_search`（`store.rs:437-454`）整串 query 子字串比對、score＝該行出現次數，**無 IDF、無分詞、無權重**，method 卻標 `"tfidf-keyword"`、UI 寫「TF-IDF 加權」——宣稱不實。中文精確片語可命中，同義詞/換句話說/錯字全漏；多關鍵字被當一整串片語幾乎必然零命中。且搜尋只有 UI 入口，**agent 沒有 memory_search 工具**。過去對話搜尋是另一條子字串（`store.rs:540-`），不與記憶合併、無相關性排序；Muse memory_search 同時回記憶片段與過去對話命中並附出處。

結構：people/groups 僅建目錄（`store.rs:249-251`），無 INDEX、無親近度、無自動維護；範本不要求日期/來源格式，無 claim 模型、無取代鏈、無 memory_explain 等價物。memory-tidy skill 寫得不錯（保留來源日期、被取代標記、先備份），但手動觸發＋需確認，不是常態維護。

背景整理：只有 memory-tidy 排程範本（週日 22:00），需手動啟用、預設不跑，prompt 還寫「修改前先列出計畫」，與背景自動整理矛盾。關係/目標/購物/旅遊/對齊/skill 改進六類全無。自我改進迴圈不存在。

Forget／匯入／隱私：
- Forget 掃描記憶檔逐行、對話訊息、Feed、Goals（`store.rs:372-390`）；刪除刪記憶整行、整則訊息、整則 Feed、停用含關鍵字排程。**Goals 只掃不刪**；ideas、inbox、subagents、trash、workspace/spaces/library/uploads、skills、chat 標題/steps/reply_quote、goal logs、排程 prompt 本身全不在範圍。UI 文案宣稱掃「會讓它復活的排程」但掃描結果不含排程。驗證用同一套掃描重數，盲區自然回報 0——假驗證。關鍵字精確比對漏同義表述，整行/整則刪除有過度刪除風險。API note 誠實承認匯出備份與 Pi session 殘留，這點好。
- 匯入原文 append 到 `memory/imported-日期.md`（`app.rs:2133-2147`），無萃取/去重/確認回報；檔名不符合 daily 格式、不被注入，只能靠搜尋命中；ChatGPT/Claude/Gemini ZIP 未解析。Muse 由 agent 萃取 lasting facts 並確認存了什麼。
- 隱私：activity log 不記記憶內容，好；但 export 含全部記憶＋完整 db（僅 connectors 遮罩）；import 前備份明文留 home 永不清理；記憶注入每個 oneshot（排程/Feed/Ideas/子代理）等於送往模型 provider——「本地」不等於不出機器，文案應明說。Reset 不刪記憶檔，UI 有明說，一致。

### 缺口（依影響）與補強

前三大：1) 無自動萃取與背景維護，記憶品質取決於當輪 agent 有沒有想起寫檔；2) 召回不可靠（12k 切尾、session 不刷新、people/groups 不注入、假 TF-IDF 且 agent 無工具）；3) Forget/匯入不完整且宣稱過頭。

| 優先 | 補強 | 工作量 | 類型 |
|---|---|---|---|
| P0 | 修正宣稱：搜尋改名或補真 IDF；forget 文案與掃描對齊；Goals 補刪除 | S | 本地可補 |
| P0 | 注入分段配額（SOUL/USER/AGENTS 小額、MEMORY 大額、daily 保底、規則放最前、截斷保留尾段新事實）；people/groups INDEX 自動生成並注入 | S–M | 本地可補 |
| P0 | session 記憶刷新：偵測記憶檔 mtime 變更時重啟 session 或 follow-up 注入 diff | M | 本地可補 |
| P1 | 每日背景萃取排程預設啟用（可關）：讀當日對話→萃取寫 daily＋提升 MEMORY，附日期/來源對話 id，紀錄進 Activity | M | 本地可補（來源限本機） |
| P1 | 真 TF-IDF＋中文 bigram＋多詞 OR/AND，給 agent memory_search 工具，合併對話命中 | M | 本地可補 |
| P1 | Forget 擴掃 ideas/inbox/subagents/trash/workspace/skills/排程 prompt/標題/steps，擴大範圍重掃驗證並列殘留 | M | 本地可補 |
| P2 | 匯入萃取流程：貼上/ZIP→agent 萃取→預覽確認→寫入；先支援通用 JSON/Markdown | M | 本地可補 |
| P2 | claim metadata 約定（日期/來源/取代標記）進範本與 tidy skill，搜尋顯示出處 | S–M | 本地可補 |
| — | 語意向量搜尋、跨裝置同一記憶、信件/通知來源萃取、雲端 claim 圖譜 | L | 雲端差異；本地替代 Pi 模型 rerank 或本機 embedding，誠實標示 |

---

## 建議 v0.6 優先順序

先修信任與地基，再補主動與記憶的「自動層」，最後才是體驗打磨：

1. **P0 假設定/假宣稱清零**（S）：proactive/quiet/mute 生效或拿掉、TF-IDF 改名或補實、forget 文案對齊＋Goals 補刪、memory cap bug、失敗 broadcast 誠實化。
2. **P0 主動層通電**（S–M）：預設啟用巡邏/Feed/Ideas（受設定控制）、ideas-daily 產卡、feed-daily 注入 brief+taste、未讀徽章。
3. **P0 Agent 排程工具＋記憶搜尋工具**（M）：對話建/改排程、agent 能查記憶——這兩個是 Muse 核心體驗的閉環。
4. **P0 記憶召回修復**（S–M）：注入分段配額保尾段、people/groups INDEX 注入、session 記憶刷新。
5. **P1 資料層地基**（M–L）：JSON 全檔重寫改 SQLite/WAL 或 journal＋save 移出鎖；搜尋索引化。此項越晚做、資料越大越痛。
6. **P1 每日背景萃取＋整理預設啟用**（M）：記憶自動層，從「靠自覺」變「有迴圈」。
7. **P1 Pi 程序生命週期**（S–M）：zombie 回收、session LRU、模型快取。
8. **P1 常駐化**（M）：Windows 開機自啟＋系統匣（v0.5.1 已排），縮小「關機即停」窗口。
9. **P2**：安靜後回顧、hook 強化、匯入萃取、claim metadata、前端虛擬化、HTTP gzip/keep-alive。

一句話總結：Meowse 的殼與引擎已接近 Muse，差的是「自動層」——主動提醒與記憶在 Muse 是背景常駐的系統，在 Meowse 目前是範本與自覺；v0.6 把這層通電、把假設定清零、把資料層換掉，三面向可從「一接近二明顯較弱」升到「三接近（本地版）」，剩下 push/雲端常駐是架構天花板，誠實標示即可。

---

## v0.6 已修（2026-12-20，逐項對照 P0 四組）

### 1. 假設定/假宣稱清零 ✅
- proactive 開關/頻率（low=1/medium=2/high=3 每日巡邏上限，相容舊值遷移）/主題/免打擾/目標 mute：`Store::proactive_gate` 巡邏類執行前檢查、`should_notify` 免打擾只落 Inbox、topics 注入巡邏/Feed/Ideas、muted 跳過 check-in。測試：`v06_proactive_gate_quiet_mute_off_cap_and_seed`＋整合 mute/proactive-off。
- 真 TF-IDF/BM25 式：中文 bigram＋英數詞、多詞、IDF 排序、cap 正確（100）＋截斷標示。測試：`v06_tfidf_ranking_chinese_multiterm_and_cap`。
- forget：Goals 真刪（標題/描述刪整目標、logs 刪該筆）、擴掃 ideas/inbox/排程 prompt/chat 標題/草稿/steps/子代理/Activity/workspace+skills 文字檔、擴大重掃驗證＋殘留清單、UI 文案對齊。測試：`v06_forget_deletes_goals_and_expanded_scope`。
- 排程失敗：broadcast/Inbox 寫「執行失敗」＋原因、退避重試一次（history attempt=2）、target chat 不存在 fallback Inbox。測試：整合失敗排程。
- once 錯過補跑一次標示遲到；未讀徽章 rail＋手機分頁真渲染、SSE 更新。測試：`v06_once_missed_late_rerun_and_badge_rendering`。

### 2. 主動層通電 ✅
- seed 預設啟用巡邏早/午/晚＋feed-daily＋ideas-daily＋每日記憶萃取（`seeded_proactive` flag 防復活、既有使用者升級 seed、Settings 一鍵全關、Inbox 告知）。
- 巡邏快照變化偵測（目標/排程結果/未讀/記憶）：無變化不通知只記 Activity；feed-daily 注入 brief+taste 真值；ideas-daily 產卡進 Ideas＋去重、失敗誠實記錄。測試：整合巡邏/ideas/feed。
- 對話安靜 >4 小時回顧：非免打擾、每日上限依 frequency、結果只進 Inbox、DEMO 誠實跳過。測試：`v06_quiet_review_due_and_patrol_diff`＋整合 fake 回顧。

### 3. Agent 工具閉環 ✅
- `extensions/meowse-agent-tools.ts`：schedule_create/list/update/delete/run_now（參數驗證白話錯誤）＋memory_search/save/forget，經 `/api/agent/tools`＋token、chatId 歸屬、破壞性確認卡（背景拒絕）；排程卡進對話；Edit in chat 帶 id 真改；install-extension 一併安裝；system prompt 更新。測試：`v06_agent_tools_crud_and_memory_e2e`（含 fake-pi 工具呼叫路徑）。

### 4. 記憶召回修復 ✅
- 注入分段配額：規則段最前不截斷、IDENTITY/SOUL/USER/AGENTS/MEMORY/daily/people+groups INDEX 各配額、超額保尾段＋標示、INDEX 自動生成。測試：`v06_injection_quota_tail_index_rules_first`。
- session 刷新：記憶 mtime 變更下一則訊息重啟 session＋明示通知/Activity。測試：整合 session 刷新。
- 每日萃取預設啟用：讀當日對話、寫每日筆記＋提升 MEMORY、附來源對話 id 與日期、去重、DEMO 跳過。測試：`v06_extract_dedupe_and_memory_save_exists`＋整合萃取。

### P1 未修（明列）
- 資料層：JSON 全檔重寫＋全域鎖未換 SQLite/journal；搜尋未建倒排索引（TF-IDF 仍全掃行，cap 已修）。
- Pi 程序生命週期：zombie wait、session LRU/閒置回收、模型快取、`set_model` 同模型跳過未做。
- 常駐化：Windows 開機自啟＋系統匣＋Quick chat 全域快捷鍵未做（原 v0.5.1 排程）。
- Hook 強化（hash/刪除觸發/glob/regex）、Taste 擴充（Feed 刪除/Discuss 學習）、匯入萃取流程、claim metadata。
- 前端虛擬化/串流增量渲染、HTTP gzip/keep-alive、附件串流上傳、SSE replay、排程併發上限。
- 架構天花板不變：無原生 push、電腦關機不跑、無信箱/行事曆連接器、非語意向量搜尋。
- 未驗證：真 Pi 工具呼叫、Windows 實機、長巡邏（多日）。
