# Meowse 完成度 100% 檢查清單（對照 Muse 官方文件）

> 建立：2026-12-21（v0.10.0）。依據：`~/docs/` Muse 官方文件全部（muse.md、client-surfaces.md、feed.md、ideas.md、goals.md、spaces.md、artifacts.md、files-and-library.md、memory.md、voice.md、media.md、browser.md、connectors.md、chat-connections.md＋whatsapp.md、scheduling-and-watching.md、calls-texts-notifications.md、payments-and-purchases.md、privacy-and-credentials.md、self_improvement.md、data-handling.md、referrals.md、chat/ 三份、devices/ 八份、regulations/ 四份），對照 Meowse v0.10.0 程式碼與測試。
> 用途：後續版本（v0.11+）的唯一依據。每完成一項就改狀態並填證據；不憑印象宣告完成。
> 目標定義：「本地 100%」＝本地架構做得到的功能全部完成且有證據；雲端專屬功能以「雲端替代完成」結案（本地替代形狀相同、機制不同並明說），不假裝同等。

## 狀態圖例

| 標記 | 意義 |
|---|---|
| ✅ 完成 | 程式碼＋自動化測試通過（證據欄註明測試檔） |
| 🟡 部分 | 有骨架/近似，深度或品質未達 Muse（缺口寫在證據欄） |
| ⬜ 待做 | 本地可做、尚未實作（排入後續版本） |
| ☁️ 雲端替代完成 | 雲端專屬做不到，本地替代已實作並明說差異（結案，不再追） |
| 🔬 未實機 | 程式碼完成但未在真實環境驗證（真 Pi/Windows/公司內網/真機），可與上列並存 |

## 完成度算法

- 分母：本清單全部項目。
- 本地完成度 ＝（✅ ＋ ☁️）／（全部 － ☁️ 專屬無替代項）……實務上以「本地可達項目」計：✅／（✅＋🟡＋⬜），🟡 計 0.5。
- 全功能完成度 ＝（✅ ＋ ☁️×0.5 ＋ 🟡×0.5）／全部。
- 🔬 不扣名目分，但風險調整時未實機項目計 0.5。
- 每版更新本節數字（文末「版本紀錄」）。

---

## 1. 對話體驗／UI 殼層（client-surfaces.md、muse.md）

| # | Muse 功能 | 狀態 | 證據（功能/測試） |
|---|---|---|---|
| 1.1 | 五分頁 Chat/Feed/Ideas/Goals/Library（rail＋手機底部列、可排序） | ✅ | assets/index.html rail/bottomBar/More sheet；tests/v07c、v10 i18n |
| 1.2 | 主對話（不可刪）＋side chats（釘選/改名/封存/刪除） | ✅ | app.rs chats API；tests/integration、v06 |
| 1.3 | 頭像狀態面板 Activity/Approvals/Upcoming/Identity | ✅ | index.html statusPanel；tests/v07c |
| 1.4 | 串流回覆、Esc 停止、插話 steer/follow-up | ✅ 🔬 | SSE＋pi.rs steer/abort；fake-pi 驗證（integration），真 Pi 未實機 |
| 1.5 | 結果優先 Steps 摺疊＋需要幫忙卡 | ✅ 🔬 | extension confirm/select/input 卡；fake-pi confirm 往返 |
| 1.6 | 全域搜尋 Cmd+K＋快捷鍵組（Cmd+J/Shift+K/,/P//） | ✅ | index.html palette；v07c |
| 1.7 | 對話全文搜尋（跨對話、跳訊息） | ✅ | store search_chats＋倒排索引；v08a |
| 1.8 | 訊息操作：引用/複製/刪除自己/反應/分享 | ✅ | v0.5 實作；分享為本地匯出/Web Share（公開連結 ☁️ 見 6.7） |
| 1.9 | 結構化卡片：選項 chips/清單/agenda | ✅ | card_list/agenda/options 工具；tests/v09 |
| 1.10 | 結構化卡片：地圖卡 | ✅ | v0.11 card_map：本地 SVG 示意圖（離線可看座標/markers）＋OSM/Google 外部連結，不依賴 CDN；明說非街道 tile。tests/v11 |
| 1.11 | 結構化卡片：HTML widget（sandbox 互動） | ✅ | v0.11 card_widget：sandbox iframe（allow-scripts、無 same-origin、CSP 預設不連外）＋window.meowseWidget getState/setState bridge 狀態持久化。tests/v11 |
| 1.12 | 結構化卡片：Letter 簡報卡 | ✅ | v0.11 card_letter 長文卡（標題/副標/日期/sections）；目標簡報同步推 Letter 卡進主對話。tests/v11 |
| 1.13 | Markdown 完整渲染（表格/圖片/code 複製） | ✅ | index.html md() escape-first；node 實測 |
| 1.14 | 附件上傳（檔案/圖片/拖放/貼上、二進位正確落盤） | ✅ | v0.9 落盤 Library＋sha256；tests/v09 |
| 1.15 | 影片附件（抽幀/轉錄提示） | ✅ 🔬 | v0.12 ffmpeg 抽幀（影片附件自動抽 6 幀附 prompt、Library 選單手動抽幀）；無 ffmpeg 誠實註記未抽幀不假裝看過。tests/v12；真 ffmpeg/模型看幀未實機 |
| 1.16 | Composer pill（附件/聽寫/送出、模型低調收內） | ✅ | index.html composer |
| 1.17 | 主題深/淺/系統＋主題色 | ✅ | Settings>General；config 持久化 |
| 1.18 | 介面語言 zh-TW/en 切換 | ✅ | v0.12 深層設定字串補齊（Vault/Telegram/Workflow/預算/媒體/安全等 zh/en key 對齊，tests/v12 i18n_keys_aligned_zh_en）；長篇說明文案仍繁中為主明示 |
| 1.19 | 無障礙：ARIA 標籤/鍵盤導覽/焦點可見 | ✅ 🔬 | v0.12 WCAG 對比量測：theme_contrast_audit 9 組主題色對全達 AA 4.5（tests/v12 contrast_audit_meets_wcag_aa）；螢幕閱讀器真機實測未做 |
| 1.20 | 頭像與名字（換頭像/改名/Identity 編輯） | ✅ | Identity 面板；AI 生成頭像 ☁️（provider 有圖片模型才接，見 9.5） |
| 1.21 | Onboarding 精靈＋Feed 入門帖 | ✅ | v0.5；DEMO 誠實橫幅 |
| 1.22 | 錯誤與空狀態誠實說明 | ✅ | 各分頁空狀態＋修法指引 |
| 1.23 | 手機手勢（滑動回覆/長按 tray/Ideas 滑動） | ✅ 🔬 | v0.5 程式路徑；真機手勢未驗證 |
| 1.24 | 處理中仍可對話（平行 side chats/steer/follow-up/composer 不阻塞） | ✅ 🔬 | v0.14 實測附數字（長任務中切換 11–18ms、平行完成約 200ms、steer/followUp 約 100ms、核准等待中其他對話可用）；tests/v14 chat_stays_responsive。真 Pi steer 即時性未實機 |
| 1.25 | 頭像下即時狀態列（優先序/SSE/點擊對應分頁/匣 tooltip） | ✅ | v0.14 headline 純函式優先序測試＋SSE status＋Activity 服務卡；tests/v14 |
| 1.26 | 對話精修（串流不搶捲動/長訊息摺疊/日期分隔/markdown 補齊/反應即時/未讀徽章/錯誤重試） | ✅ | v0.14，盤整表 docs/gap-audit-fine.zh-TW.md 對話專章；多泡泡分段等明列 v0.15 |

## 2. 記憶與身份（memory.md、data-handling.md）

| # | Muse 功能 | 狀態 | 證據 |
|---|---|---|---|
| 2.1 | 記憶檔案 MEMORY/USER/SOUL/IDENTITY/AGENTS＋每日筆記＋people/groups 注入 | ✅ | store system_prompt 配額注入；v06 |
| 2.2 | UI 查看/編輯記憶（Identity） | ✅ | Identity 記憶檔編輯＋搜尋 |
| 2.3 | 記憶搜尋（片段＋出處檔/行號） | ✅ | v0.12 本地語意向量：384 維 hashing n-gram embedding＋cosine 與 TF-IDF 混合重排（memory_search 標示引擎）；誠實明示品質不如 transformer embedding、零依賴離線。tests/v12 semantic_embedding_rerank |
| 2.4 | claim 出處鏈＋memory_explain＋糾正保留取代鏈 | ✅ | v0.9 claims；v0.11 舊記憶 claim 回填（原始出處未知誠實標記、冪等，自我改進自動跑＋Settings 手動）。tests/v09、v11 |
| 2.5 | 記住/更新（聊天中要求即生效） | ✅ | memory_save 工具；v06/v07 |
| 2.6 | 忘記（清所有副本＋重掃驗證殘留） | ✅ | forget 擴掃真刪；v06。已匯出備份/Pi session 殘留誠實說明 |
| 2.7 | 匯入記憶（貼上萃取） | ✅ | import_memory_extract；v08c |
| 2.8 | 匯入聊天匯出 ZIP（ChatGPT/Claude/Gemini 格式） | ✅ | v0.12 聊天匯出 ZIP 匯入：手寫 inflate＋ZIP 解析（zip-slip 防護），ChatGPT mapping/Claude chat_messages/Gemini Takeout 三格式，對話封存匯入＋記憶萃取。Settings>Data 上傳。tests/v12 |
| 2.9 | 背景記憶整理（每日） | ✅ | 自我改進每日 03:30；v08c。v0.10 語意化（見 16.1） |
| 2.10 | 關係頁自動維護（people/groups＋INDEX） | ✅ | maintain_relationships＋v0.10 語意補充；v08c/v10 |
| 2.11 | 資料匯出（含 workspace）/Reset | ✅ | export/import 含 workspace＋checksum；v07。Reset 二次確認 |
| 2.12 | 備份口令加密＋定期自動備份＋保留份數 | ✅ 🔬 | v0.11 XChaCha20-Poly1305＋PBKDF2-HMAC-SHA256 600k（手寫零依賴、RFC 向量驗證）；排程自動備份＋保留清理＋失敗通知；密碼只存記憶體不落盤。tests/v11；長週期自動跑未 soak |

## 3. 目標與追蹤（goals.md）

| # | Muse 功能 | 狀態 | 證據 |
|---|---|---|---|
| 3.1 | Goals CRUD/完成/重開/刪除連帶 | ✅ | goal_* 工具＋UI；v07 |
| 3.2 | 子目標（巢狀一層）＋拖曳排序 | ✅ | parentId 驗證；v05/v07 |
| 3.3 | 進度日誌新增 | ✅ | goal_log |
| 3.4 | 進度日誌單筆編輯/刪除 | ✅ | v0.12 目標日誌單筆編輯/刪除（PATCH/DELETE /api/goals/:id/log/:index＋UI 按鈕＋goal_log_edit 工具，編輯留 editedAt）。tests/v12 app 整合 |
| 3.5 | Goal 簡報（定期回顧附目標） | ✅ | v0.11 簡報除目標日誌外同步推 Letter 卡進主對話（1.12） |
| 3.6 | 追蹤事項 tracking（期限/逾期/完成） | ✅ | tracking_* 工具；v07 |
| 3.7 | tracking 到期提醒＋自動完成偵測 | ✅ | v0.12 tracking autoCheck：排程巡邏以唯讀工具/條件檢查，達成自動完成＋Inbox 通知；UI 可設定。tests/v12 |
| 3.8 | Goal 專屬排程 check-in（刪目標連帶） | ✅ | schedule goalId；v05 |
| 3.9 | 背景維護目標狀態＋停滯提醒 | ✅ | maintain_goals；v08c |
| 3.10 | 目標靜音主動提醒 | ✅ | muted gate；v06 |

## 4. 排程、Watching/Hooks、主動與通知（scheduling-and-watching.md、calls-texts-notifications.md）

| # | Muse 功能 | 狀態 | 證據 |
|---|---|---|---|
| 4.1 | 排程 CRUD/啟停/立即執行（once/interval/cron） | ✅ | schedule_* 工具；v06/v07 |
| 4.2 | 執行歷史 runs（成功/失敗留痕） | ✅ | run_history；v05/v08 |
| 4.3 | Watching 輪詢誠實語意（非即時明示） | ✅ | UI/範本文案明示檢查間隔 |
| 4.4 | Hooks 事件觸發（檔案/程序/網路/時間窗/去抖動） | ✅ 🔬 | v0.12 connector hook 事件：hook expr mcp:<server>:<tool> 背景唯讀呼叫（需 allowBackground）＋結果 hash 變化偵測觸發。真公司 MCP 未實機 |
| 4.5 | 結果回原對話＋Inbox＋送達狀態 | ✅ | target chat/inbox/feed/ideas；v06 |
| 4.6 | 主動訊息（巡邏/頻率/免打擾/mute/變化偵測） | ✅ | proactive gate；v06 |
| 4.7 | 時間提醒 | ✅ | once 排程＋tracking |
| 4.8 | 位置提醒 | ☁️ | 需配對手機；替代：時間提醒（明說） |
| 4.9 | 原生通知（桌面 toast/氣泡）＋Inbox 徽章 | ✅ 🔬 | desktop.rs 雙平台；Windows 未實機 |
| 4.10 | 手機 push（app 未開） | ☁️ | Web Push 需外部 push 服務+公開 HTTPS 不做（明說）；v0.11 ntfy 替代完成：核准/排程/巡邏推送、topic 自訂、免打擾生效、auth 走環境變數。tests/v11 fake server；真手機 ntfy app 未實機 🔬 |
| 4.11 | 雲端常駐（電腦關機照跑） | ☁️ | 本地程序關閉即停；替代：autostart＋匣常駐＋錯過補跑（明說） |
| 4.12 | blocked 狀態＋解除＋中斷補跑＋失敗重試 | ✅ | v0.12 blocked 自動解除：暫時性錯誤（429/網路）冷卻 30 分鐘自動解除重試；永久錯誤維持 blocked 待人工 |
| 4.13 | 時區 IANA/DST | ✅ | v0.11 手寫規則引擎（22 個常用 IANA 區＋UTC±HH:MM，美/歐/澳/紐 DST；gap 後移、overlap 取第一次、cron overlap 只觸發一次）；排程可指定專屬時區、跨時區顯示。tests/v11 DST 邊界 |
| 4.14 | 排程併發上限＋run 逾時 | ✅ | v0.12 排程併發上限（Settings 可調，預設 3，超額留在 due 不推進 next_run）＋oneshot 15 分鐘逾時 |
| 4.15 | PWA 殼＋區網/Tailscale 安全存取 | ✅ 🔬 | v0.11 PWA manifest/SW（只快取殼、API 不快取）＋加到主畫面；區網模式預設關、強警告、可撤銷裝置 token（只存 hash）、手寫 TLS 1.3（ChaCha20-Poly1305＋P-256 ECDSA 自簽/匯入，openssl s_client 實測）。tests/v11；真手機瀏覽器未實機 |

## 5. 子代理與背景工作（muse.md）

| # | Muse 功能 | 狀態 | 證據 |
|---|---|---|---|
| 5.1 | 背景子代理平行執行＋狀態卡 | ✅ 🔬 | subagent_spawn 獨立 session；fake-pi 驗證 |
| 5.2 | 子代理真 Stop | ✅ | kill Pi 子程序；v07 |
| 5.3 | handoff 喚醒主 agent 彙整 | ✅ | wake_chat；tests/v09 |
| 5.4 | Activity 統一日誌＋執行中 Stop | ✅ | statusPanel Activity；v07 |
| 5.5 | 子代理即時進度（SSE 串流輸出） | ✅ | v0.12 子代理即時進度：oneshot 串流節流寫 Subagent.progress＋SSE subagent-progress，Activity/Ideas 即時顯示 |
| 5.6 | workflow 多代理編排 | ✅ | v0.12 workflow 編排引擎：定義/依賴/條件（contains/notContains/equals）/重試/人工核准點/平行上限，Activity UI＋workflow_create/list/run/status 工具＋extension 註冊。tests/v12 workflow_validate_ready_condition_terminal |
| 5.7 | 深度限制（子代理不再派工） | ✅ | prompt 約束＋深度 1 明示 |

## 6. Spaces/Artifacts/Library/檔案（spaces.md、artifacts.md、files-and-library.md）

| # | Muse 功能 | 狀態 | 證據 |
|---|---|---|---|
| 6.1 | Library 分區（Spaces/文件/媒體/系統檔案）＋搜尋/排序/grid-list/多選 | ✅ | v05 Library；長清單分頁渲染（非真虛擬化，明示） |
| 6.2 | Spaces 靜態頁＋互動 app 狀態保存（bridge） | ✅ | space postMessage bridge（state get/set）；v07。v0.13 起另有結構化資料層（6.17–6.20），key-value state 保留相容 |
| 6.3 | Space 版本快照/還原＋釘選側欄 | ✅ | .versions；v05。v0.13 快照含 manifest+data.db（checkpoint 後複製）、還原一致、還原前自動快照現況；tests/v13 version_restore_with_db |
| 6.4 | 文件產出 PDF | ✅ | v0.10 手寫 PDF（A4/分頁/CJK CIDFont）＋自檢；tests/v10＋python zlib 驗證 |
| 6.5 | 文件產出試算表 xlsx/csv | ✅ | v0.10 zip+XML 手寫（inlineStr/數值型）＋CSV BOM；tests/v10＋python zip/XML 驗證 |
| 6.6 | 文件產出簡報 pptx/HTML 簡報 | ✅ | v0.10 pptx（master/layout/theme/slides）＋單檔 HTML 翻頁；tests/v10 |
| 6.7 | 文件產出 docx | ✅ | v0.10 zip+XML（標題/段落/表格）；tests/v10 |
| 6.8 | 文件產出自檢（存在/大小/可解析/頁數列數）＋Library＋對話卡 | ✅ | document_create 自檢報告＋文件卡；tests/v10 |
| 6.9 | Markdown 文件在 Library 內編輯 | ✅ | v05 編輯儲存留版本 |
| 6.10 | PDF 內嵌預覽＋CSV 表格預覽 | ✅ | v0.12 Library 內嵌預覽：CSV 表格（引號解析）、PDF iframe dataUrl（大小上限誠實提示下載）。tests/v12 csv preview |
| 6.11 | 回收桶（刪除可還原） | ✅ | v0.12 回收桶自動清理（預設 30 天，Settings 可調天數/0=不自動清，排程 tick 執行） |
| 6.12 | 發布分享公開連結/臨時下載連結 | ☁️ | 需雲端託管；替代：匯出單檔/打包自行傳送（UI 明說） |
| 6.13 | 上傳落點 workspace/user＋zip 解包檢視 | ✅ | v0.12 zip 一鍵解包（手寫 inflate、zip-slip 防護、條目/大小上限）進 Library。tests/v12 zip_list_read_extract_and_slip_protection |
| 6.14 | Library 改名/用量統計 | ✅ | v0.12 Library 改名（選單＋API，防路徑穿越）＋用量統計（分區 MB/檔數）。tests/v12 app 整合 |
| 6.15 | Space widget（手機主畫面） | ☁️ | 原生 app widget；替代：v0.11 PWA 加到主畫面（4.15） |
| 6.16 | 本地資料庫引擎（OS 內建 SQLite） | ✅ 🔬 | v0.13 src/v13.rs：Linux dlopen libsqlite3.so.0、Windows winsqlite3.dll（LoadLibraryA/GetProcAddress 手寫 FFI，零新依賴）；WAL/交易 rollback/參數綁定/型別正確（int/real/text/blob/null）/注入字串當參數不執行/缺庫誠實報錯給修法（MEOWSE_SQLITE_LIB）不降級假 DB；doctor 含 SQLite 段。tests/v13 ffi/wal/missing。Windows winsqlite3 實機與公司機器 libsqlite3 未驗 |
| 6.17 | 使用者資料庫管理（db 工具＋UI） | ✅ 🔬 | v0.13 workspace/databases/*.db（可見可備份）；agent 工具 db_create/list/schema/query（唯讀連線+唯讀 SQL 雙把關）/execute（核准卡、DROP/無 WHERE DELETE 強警告、背景拒絕、Always allow 範圍 db:execute:<name>）；Library > Databases 管理（清單/表格/欄位/筆數/SQL 框/結果表格/CSV 匯出/危險二次確認）；對話建 DB 出資料庫卡。tests/v13 http approval。真 Pi 工具呼叫未實機 |
| 6.18 | Spaces 結構化資料層（schema/actions manifest） | ✅ | v0.13 每 space 可宣告 tables+actions（insert/update/delete/query、參數型別/必填/min/max/maxLength 驗證、query sql 強制唯讀）；資料存 sidecar <stem>.space/data.db＋space.json；既有表補缺欄不刪資料；space_create 一併建表、space_data_define 為既有 space 加資料層。tests/v13 manifest validation |
| 6.19 | Space actions bridge＋權限 | ✅ | v0.13 頁面 postMessage {meowse:"space-action",id,action,params}，parent 驗證來源 iframe、以開啟中 space 路徑轉發（不接受自報 path）；權限沿用 space allow/ask/deny（讀放行、寫 ask 跳卡、deny 擋讀寫）。tests/v13 http space permissions |
| 6.20 | Agent 讀寫 space records/actions | ✅ 🔬 | v0.13 space_records_list/query/create/update/delete＋space_actions_list/invoke（只能碰 manifest 宣告表/欄位、where 參數綁定）；agent 改 records 後頁面 bridge 讀到更新。tests/v13 example e2e/http。真 Pi 未實機 |
| 6.21 | 範例 space＋備份含資料庫 | ✅ | v0.13 記帳範例 space 種子（expense-tracker.html，頁面新增→agent 統計→頁面讀更新 E2E）；備份 export/import 含 workspace/databases 與 space data.db/manifest（備份前 checkpoint、wal 不入包、checksum 沿用、還原清舊 wal/shm）。分享/公開連結仍 ☁️（6.12），本地以匯出檔案替代。tests/v13 backup/example |

## 7. Feed（feed.md）

| # | Muse 功能 | 狀態 | 證據 |
|---|---|---|---|
| 7.1 | Brief 編輯（儲存即產生） | ✅ | feed_prompt_get/set；v05/v07 |
| 7.2 | 背景定期產生 | ✅ | feed-daily 排程預設啟用；v06 |
| 7.3 | 來源引用真實性（搜尋後寫作＋連結校驗） | ✅ | v0.12 Feed 產生強制先 web_search 搜尋後寫作＋引用校驗（內文 URL 必須在 citations 來源清單，未驗證連結標示 citationNote）。tests/v12 feed_citations |
| 7.4 | 每帖 Love/Discuss/Why/刪除/搜尋 | ✅ | v05 |
| 7.5 | 口味學習注入產生 prompt | ✅ | v0.12 品味從討論學習：主對話偵測少寫/多寫訊號（taste_signals_from_text）即時進 taste（上限 100）＋既有主題分數/語意摘要。tests/v12 |
| 7.6 | 入門帖（Getting started） | ✅ | seed intro；刪了不復活 |
| 7.7 | 新帖靜默（不 push） | ✅ | 進 Feed 不打擾 |
| 7.8 | 雲端演算法/興趣圖譜 | ☁️ | 替代：brief＋記憶＋目標＋品味摘要餵模型（明說） |

## 8. Ideas（ideas.md）

| # | Muse 功能 | 狀態 | 證據 |
|---|---|---|---|
| 8.1 | 背景策展產生卡 | ✅ | ideas-daily；v06 |
| 8.2 | 一鍵執行（進對話/子代理）＋狀態 | ✅ | ideas_act；v07 |
| 8.3 | 略過記口味＋過期下架 | ✅ | 14 天過期；v05 |
| 8.4 | Starter ideas | ✅ | seed |
| 8.5 | rationale/sources＋執行中狀態細節 | ✅ | v0.12 Ideas rationale/sources 欄位＋卡片顯示來源鏈＋runSubagentId 執行進度即時顯示 |
| 8.6 | Feed 內 idea 帖一鍵執行 | ✅ | v0.12 Feed 產生混入 open idea 帖（idea_id、防重複）＋一鍵執行按鈕（標 done＋開對話執行） |

## 9. 語音與媒體（voice.md、media.md）

| # | Muse 功能 | 狀態 | 證據 |
|---|---|---|---|
| 9.1 | 聽寫（composer 麥克風、游標插入不覆寫） | ✅ 🔬 | Web Speech；v09 插入邏輯。真麥克風/Edge 語音服務未實機 |
| 9.2 | 語音訊息錄音存檔＋播放（手動開始/停止） | ✅ | v09 120 秒上限；Library 落盤 |
| 9.3 | 語音轉錄 | ✅ 🔬 | v0.11 whisper.cpp/python whisper 外部程序偵測＋ffmpeg 轉檔離線轉錄（優先）→瀏覽器同步聽寫→誠實標未轉錄＋安裝指引；Pi provider 無標準 STT 明說未接入。tests/v11 fake whisper；真 whisper/模型/麥克風未實機 |
| 9.4 | 即時語音對話 | ☁️ | 需即時語音模型；替代：聽寫＋TTS 半雙工（明說） |
| 9.5 | 圖片生成/編輯 | ✅ 🔬 | v0.12 圖片生成：模型清單圖片能力偵測（image_capable_models）＋OpenAI 相容 endpoint 設定（憑證存加密庫）才啟用，composer 直接生成存 Library；Pi 無標準圖片 API 誠實報錯不假裝。tests/v12；真 provider endpoint 未實機 |
| 9.6 | 短影片生成 | ☁️ | Muse Video 模型；provider 有才接（未接） |
| 9.7 | TTS 朗讀 | ✅ 🔬 | v0.12 TTS 聲音/速度設定（瀏覽器朗讀套用）＋本地 OS TTS 合成 wav（Linux espeak-ng、Windows System.Speech，引擎偵測誠實標示）。tests/v12；真 OS 語音未實機 |
| 9.8 | Podcast 產生/發布 | ✅ 🔬 | v0.12 Podcast 產生：腳本切段→本地 TTS 逐段合成→wav 串接進 Library＋腳本 md＋Feed 帖；公開 feed 屬雲端明說本地發布。podcast_create 工具。tests/v12 wav_concat/podcast_segments |
| 9.9 | 讀圖 multimodal（附件/截圖回傳） | ✅ 🔬 | prompt images＋screenshot 回傳；真模型看圖未實機 |
| 9.10 | 頭像生成 | ☁️ | 替代：上傳/內建圖示/emoji |

## 10. 瀏覽器與網路研究（browser.md）

| # | Muse 功能 | 狀態 | 證據 |
|---|---|---|---|
| 10.1 | 網路搜尋/抓頁＋citations 來源列 | ✅ | web_search/fetch TLS 直連；v08/v09。DDG 實網未驗 🔬 |
| 10.2 | 本機瀏覽器自動化（CDP、獨立 profile、接管） | ✅ 🔬 | browser.rs；headless E2E 過。Edge/內網登入接管未實機 |
| 10.3 | per-site Allow/Ask/Deny（造訪/下載/上傳/填憑證） | ✅ | v04/v07/v09 下載事後放行 |
| 10.4 | 登入接管（不存密碼、password 停下） | ✅ 🔬 | 接管卡；真內網系統未驗 |
| 10.5 | 結帳停下接管 | ✅ | 結帳偵測跳卡 |
| 10.6 | 結帳結構化確認卡（金額/商家/品項） | ✅ | v0.12 結帳結構化確認卡：接管時萃取商家 host/金額候選/品項行附卡（extract_checkout_info，明示可能不完整、付款前核對）。tests/v12 |
| 10.7 | prompt injection 來源圍欄 | ✅ | fence_external＋system prompt；v09 |
| 10.8 | 雲端瀏覽器/CAPTCHA 代解 | ☁️ | 替代：本機 Chrome/Edge＋接管（明說） |
| 10.9 | Chrome 擴充（側邊欄） | ☁️ | 需上架簽章；替代：本機自動化＋Meowse UI（明說不做） |
| 10.10 | 瀏覽器 per-task 租約（多任務不互搶） | ✅ | v0.12 瀏覽器 per-task 租約：owner=chat、TTL 5 分鐘，他任務操作被擋並明示持有者；手動接管繞過。tests/v12 lease |

## 11. Connectors/Skills/Muse Mail（connectors.md）

| # | Muse 功能 | 狀態 | 證據 |
|---|---|---|---|
| 11.1 | 公司內 MCP 真連（stdio＋streamable HTTP） | ✅ 🔬 | mcp.rs；公司 MCP 型態未實機 |
| 11.2 | HTTPS MCP（OS TLS＋caFile＋錯誤分類） | ✅ 🔬 | v08；Windows Schannel 未實機 |
| 11.3 | MCP tools/resources/prompts＋逐工具權限＋背景開關 | ✅ | v03/v08 |
| 11.4 | MCP OAuth 2.1＋PKCE | ✅ 🔬 | v0.12 MCP OAuth 2.1：授權碼＋PKCE S256、RFC9728/AS discovery、動態註冊、本機回呼（state 驗證）、token 存加密庫 oauth-<server>、到期自動 refresh、Authorization 自動注入。Settings>Connectors OAuth 登入按鈕。tests/v12 oauth_*；真授權伺服器未實機 |
| 11.5 | MCP sampling/roots/elicitation | ✅ 🔬 | v0.12 sampling/roots/elicitation：initialize 宣告 capabilities，stdio＋HTTP SSE 反向請求真處理（roots 回 workspace、sampling 路由 Pi fast、elicitation 跳輸入卡、未知 -32601）。tests/v12 reverse_requests；真 server 反向請求未實機 |
| 11.6 | MCP mTLS/CRL/OCSP | ✅ 🔬 | v0.12 mTLS client 憑證（Linux OpenSSL PEM、Windows Schannel PFX＋DPAPI 密碼引用）＋revocationCheck 系統吊銷檢查（X509_V_FLAG_CRL_CHECK/SCH_CRED_REVOCATION_CHECK_CHAIN）；自訂 crlFile/ocspStapling 仍明確 tls_unsupported。tests/v09 更新；真 mTLS server/Windows 未實機 |
| 11.7 | 外部雲端 connector 目錄（Gmail/社群 OAuth） | ☁️ | 刻意不做（公司離線定位）；替代：公司內 MCP |
| 11.8 | Skills 列表/啟停/版本/來源/預覽/匯入匯出 | ✅ | v0.10 Settings>Connectors Skills 區；tests/v10 |
| 11.9 | Skills 啟停真影響 system prompt 注入 | ✅ | skills_prompt_section；tests/v10 |
| 11.10 | Skills 範本擴充（文件/研究/會議/試算表） | ✅ | v0.12 內建 skills 5→9：新增 document-create/research-report/meeting-notes/spreadsheet-analysis 範本 |
| 11.11 | Muse Mail 專屬信箱 | ☁️ | 需 Meta 服務；替代：公司信箱 MCP 自接（明說不做假信箱） |
| 11.12 | 自訂 connector（任意 MCP server 表單） | ✅ | mcp.json＋UI 表單；密鑰 $VAR |

## 12. 聊天通道（chat-connections.md、whatsapp.md）

| # | Muse 功能 | 狀態 | 證據 |
|---|---|---|---|
| 12.1 | WhatsApp side chat | ☁️ | 需 Meta 官方通道；替代：v0.12 Telegram bot 自架通道（使用者自備 bot 憑證存加密庫、白名單 chat、訊息進主對話、回覆送回、核准卡按鈕回覆；無憑證誠實停用）＋手機 PWA/區網。tests/v12 telegram_parse_and_commands；真 Telegram 未實機 🔬 |
| 12.2 | Instagram 內 Muse | ☁️ | Meta 平台內嵌 |
| 12.3 | 結果回原通道/原對話 | ✅ | 排程/子代理回來源對話；v06/v09 |

## 13. 裝置（devices/）

| # | Muse 功能 | 狀態 | 證據 |
|---|---|---|---|
| 13.1 | 手機配對（健康/簡訊/通知/位置） | ☁️ | 原生 app＋配對協定；替代：響應式 web UI |
| 13.2 | Mac/Windows app 配對（遙控本機） | ☁️ | Meowse 本來跑本機（定位差異明說）；遙控另一台不做 |
| 13.3 | 桌面常駐（匣/autostart/Quick chat/原生通知）雙平台 | ✅ 🔬 | desktop.rs；Windows 全組未實機 |
| 13.4 | Home Link 智慧家庭 | ☁️ | 專用硬體；替代：MCP 接 Home Assistant 自備 |
| 13.5 | 眼鏡/Quest/Charm/Gadget | ☁️ | Meta 硬體 |
| 13.6 | Tailscale 存取私有服務 | ✅ 🔬 | v0.11 區網安全存取模式（綁 0.0.0.0＋裝置 token＋TLS 自簽，Tailscale 網路內同樣適用）；未做 Tailscale 專屬整合，真機未驗 |
| 13.7 | 桌面能力工具化（截圖/剪貼簿/視窗給 agent） | ✅ 🔬 | v0.12 桌面能力工具化：desktop_screenshot（核准、回傳 image）、clipboard_get/set（核准、stdin 傳遞）、window_list，雙平台命令建構（gnome-screenshot/scrot/grim、Windows CopyFromScreen）。tests/v12；真桌面未實機 |

## 14. 支付與購物（payments-and-purchases.md、chat/）

| # | Muse 功能 | 狀態 | 證據 |
|---|---|---|---|
| 14.1 | Wallet 代付（Link/Shop Pay/PayPal） | ☁️ | 支付整合；替代：結帳停下接管 |
| 14.2 | 購物搜尋目錄/商品卡 | ☁️ | Meta Catalog；替代：網路搜尋比價＋清單卡 |
| 14.3 | 訂票/訂房/訂餐交易流程 | ✅ | v0.12 booking_track 工具：訂票/訂房/訂餐完成後一鍵建 tracking（商家/訂單資訊/日期），瀏覽器任務＋接管付款不變 |
| 14.4 | Link 購物保障 | ☁️ | Stripe Link 方案 |
| 14.5 | 預核准自動購買 | ☁️ | 本地自動付款風險高，誠實拒絕（只備購物車＋通知） |

## 15. 隱私、憑證、權限與核准（privacy-and-credentials.md）

| # | Muse 功能 | 狀態 | 證據 |
|---|---|---|---|
| 15.1 | 核准卡（Allow once/Always allow/Deny、範圍明確） | ✅ 🔬 | v09；真 Pi extension 攔截未實機 |
| 15.2 | 核准歷史 append-only 可查 | ✅ | v09；清除需 CLEAR 留紀錄 |
| 15.3 | Standing permissions 管理/撤銷/重設 | ✅ | Settings>Permissions；v05/v07 |
| 15.4 | 危險指令 pattern（bash/PowerShell/cmd） | ✅ | v09 pattern＋extension 同步；tests/v09 |
| 15.5 | Secure Vault 代存代填密碼 | ✅ 🔬 | v0.12 本地加密憑證庫（Secure Vault 替代）：主密碼 XChaCha20-Poly1305 加密庫＋OS keychain 自動解鎖（Linux secret-tool/Windows DPAPI），MCP/ntfy/Telegram/媒體/OAuth 密鑰以 vault:名稱引用、ask/allow 權限（ask 跳核准卡）、UI 遮罩管理永不回明文。網站密碼代填仍不做（接管登入）。tests/v12 vault_*；真 keychain/DPAPI 未實機 |
| 15.6 | 一次性驗證碼保護管線 | ☁️ | 使用者自己輸入；agent 不索取（prompt 約束） |
| 15.7 | 資料控制（匯出/Reset/訓練 opt-out 說明） | ✅ | 本地資料不出本機（除模型 API）明說 |
| 15.8 | 本地安全邊界（127.0.0.1＋隨機 token） | ✅ | v0.12 token 輪替（手動＋自動間隔，SSE 通知前端更新）＋閒置鎖定（需憑證庫，主密碼解鎖畫面，423 擋 API）。tests/v12 |
| 15.9 | 密鑰不進記憶/日誌/備份（遮罩＋$VAR） | ✅ | secret_scan 進 cargo test；v07 |
| 15.10 | Confidential VM | ☁️ | 替代主張：資料只存本機 |

## 16. 自我改進（self_improvement.md）

| # | Muse 功能 | 狀態 | 證據 |
|---|---|---|---|
| 16.1 | 每日背景整理七項（記憶/關係/目標/偏好/對齊/skill） | ✅ 🔬 | v08 規則式＋v0.10 Pi fast 語意（合併/矛盾/偏好/relationships/alignment）；tests/v08c、v10 fake-pi。多日 soak 未驗 |
| 16.2 | 語意整理安全套用（逐字引用驗證/封存/矛盾只提醒） | ✅ | apply_semantic_merges；tests/v10 |
| 16.3 | 無 Pi 降級規則式並明示 | ✅ | DEMO/失敗 skipped 明示；tests/v10 |
| 16.4 | 變更紀錄 NOTES 可查 | ✅ | memory/NOTES.md 每項變更 |
| 16.5 | 購物/旅遊偏好專項整理 | ✅ | v0.12 購物/旅遊偏好專項整理：自我改進產出專項主題檔（shopping/travel 偏好分檔維護） |
| 16.6 | skill 改進（只建議不自動改） | ✅ | skill-suggestions.md；v08 |
| 16.7 | 長文件自動拆 topic | ✅ | split_long_memory；v08c |

## 17. 模型、訂閱、用量（muse.md、referrals.md）

| # | Muse 功能 | 狀態 | 證據 |
|---|---|---|---|
| 17.1 | deep/fast 模型分工自動路由（pattern 模糊匹配） | ✅ 🔬 | Opus 5.5/Sonnet 5.5 pattern；fake-pi 驗證，真 Pi 路由未實機 |
| 17.2 | 用量/成本累計＋路由紀錄 | ✅ | usage_days/routes；Settings>General |
| 17.3 | 預算警戒/依模型拆分/429 專門呈現 | ✅ | v0.12 預算警戒：每日/每月成本＋每日 token 上限、80%/100% 警戒進 Inbox＋通知、依模型拆分（byModel）Settings 呈現。tests/v12 budget_status_alerts_and_by_model |
| 17.4 | 訂閱方案/額度/top-up | ☁️ | 本地無訂閱；費用走 Pi provider（明說） |
| 17.5 | 邀請/推薦碼 | ☁️ | 帳號體系 |

## 18. 平台、安裝與同步（client-surfaces.md、devices/windows_app.md、mac_app.md）

| # | Muse 功能 | 狀態 | 證據 |
|---|---|---|---|
| 18.1 | Linux/Windows 單一免安裝執行檔 | ✅ 🔬 | dist 雙平台 binary；Windows 未實機執行 |
| 18.2 | 版本檢查（查 GitHub 最新版、可關、離線誠實報錯） | ✅ | v0.10 /api/update＋CLI update --check；tests/v10 fake server |
| 18.3 | 自我更新下載替換（備份/checksum/失敗回退） | ✅ 🔬 | v0.10 apply_update；tests/v10。Windows 執行中替換路徑未實機 |
| 18.4 | 每日自動檢查＋新版 Inbox 通知 | ✅ | scheduler tick 每日檢查；v0.10 |
| 18.5 | 跨裝置同步 | ☁️ | 雲端 VM；替代：export/import＋autostart＋補跑 |
| 18.6 | 原生 app（iOS/Android/Mac/Windows） | ☁️ | 替代：響應式 web＋桌面常駐 |
| 18.7 | 主畫面 widgets/share extension | ☁️ | 原生 app 能力 |
| 18.8 | 單例鎖（避免雙開搶埠/profile） | ✅ | v0.12 單例鎖：meowse.lock {pid,port}，雙開啟提示既有實例 pid/port（--allow-multiple 繞過），stale 鎖自動接管。tests/v12 instance lock |
| 18.9 | exe 簽章 | ☁️ | 憑證成本；SmartScreen 提示明說 |
| 18.10 | 電話外撥/簡訊 | ☁️ | 需電信整合（calls-texts-notifications.md） |
| 18.11 | Supervisor watchdog（崩潰退避重啟/熔斷/正常退出不重啟/doctor） | ✅ 🔬 | v0.14 fake child 整合測試（崩潰拉回/熔斷/75 重啟/stop 請求）；tests/v14。Windows 實機未驗 |
| 18.12 | 自動更新三檔＋更新後自動重啟＋版本確認＋崩潰回退 | ✅ 🔬 | v0.14 fake release 下載暫存/套用/pending/確認/回退測試；tests/v14。Windows 執行中替換+回退未實機 |
| 18.13 | /api/status 聚合＋/api/health＋CLI status/stop/restart | ✅ | v0.14；tests/v14 status_aggregation |
| 18.14 | 權限事件整合（狀態列計數/Activity/通知可關） | ✅ | v0.14 Always allow/撤銷/逐項變更事件；tests/v14 |
| 18.15 | 精巧通知（分級路由/合併去重/已讀消除/核准提醒/逐類開關/通知歷史） | ✅ 🔬 | v0.14 v14::notify_channels 路由表＋合併窗＋2/5 分提醒＋Settings 逐類開關；tests/v14 notify_*。真桌面/ntfy 未實機 |

## 19. 法規與地區（regulations/）

| # | Muse 功能 | 狀態 | 證據 |
|---|---|---|---|
| 19.1 | 地區可用性/法規揭露（US/EU/UK/KR/BR/IN/Gulf） | ☁️ | Muse 雲端服務條款範疇；Meowse 本地軟體不適用（README 安全須知明說本地邊界） |

---

## 未實機驗證清單（🔬 彙總，公司機器最短清單）

P0＝不過核心鏈路斷掉；P1＝影響日常；P2＝後補。詳見 gap-audit-v0.8 未驗證清單，v0.10 新增第 12 項。

| # | 項目 | 優先 |
|---|---|---|
| 1 | pi.cmd 真 spawn＋真 Pi 串流/steer/模型路由（Opus/Sonnet 5.5） | P0 |
| 2 | extension 工具載入＋核准攔截（bash/PowerShell 危險指令跳卡、拒絕真擋） | P0 |
| 3 | 公司 MCP 傳輸型態（stdio/http/https/OAuth 何者） | P0 |
| 4 | Edge CDP＋內網登入接管＋下載/上傳核准 | P0 |
| 5 | Windows Schannel＋caFile（公司只有 HTTPS MCP 時升 P0） | P1 |
| 6 | Windows 匣/toast/快捷鍵/autostart | P1 |
| 7 | 真 Pi 多模態截圖＋圖片附件 | P1 |
| 8 | 語音聽寫/錄音（Edge 麥克風） | P1 |
| 9 | 多日巡邏/自我改進 soak（3–5 天，含語意整理品質） | P1 |
| 10 | Linux 真桌面匣/通知、手機真機手勢、DDG 實網搜尋 | P2 |
| 11 | 備份 export→import 真資料演練 | P1 |
| 12 | v0.10：文件產出在真 Office 開啟（xlsx/pptx/docx）、PDF 繁中字形、自我更新在 Windows 執行中替換、GitHub 實網版本檢查 | P1 |
| 13 | v0.12：MCP OAuth 真授權伺服器全流程（discovery→登入→refresh）、mTLS 真 server（Linux PEM/Windows PFX）、sampling/elicitation 真 server 反向請求 | P0（公司 MCP 若用 OAuth/mTLS）/P1 |
| 14 | v0.12：Telegram 真 bot 收發＋核准按鈕、OS keychain（secret-tool）/Windows DPAPI 自動解鎖、閒置鎖定解鎖 | P1 |
| 15 | v0.12：桌面截圖/剪貼簿/視窗列舉（Linux/Windows）、本地 TTS（espeak-ng/System.Speech）、ffmpeg 影片抽幀、圖片生成真 endpoint | P1 |
| 16 | v0.12：workflow 核准點全流程、Feed idea 帖一鍵執行、螢幕閱讀器實測 | P2 |
| 17 | v0.13：Windows winsqlite3.dll 實機（建庫/查詢/核准卡）、公司機器 libsqlite3 存在與否、真 Pi db_*/space_* 工具呼叫 | P1 |
| 18 | v0.14：Windows supervisor 崩潰重啟/更新套用重啟與回退/匣 tooltip 狀態列、真 Pi steer 即時生效、真桌面通知＋ntfy 手機端收到服務/更新事件 | P1 |

## 後續版本建議（依價值排序）

- **v0.12 已清零**：⬜/🟡 全部完成（見版本紀錄），無新增雲端簽核；☁️ 33 項維持雲端替代結案。
- **v0.13 新增 6 項全 ✅**（6.16–6.21 本地資料庫＋Spaces 資料層，使用者追問後補齊原清單未涵蓋的 records/actions 與使用者可用 DB）；分享/公開連結維持 ☁️。
- **v0.14 新增 8 項全 ✅**（1.24–1.26 處理中可對話/即時狀態列/對話精修、18.11–18.15 supervisor/自動更新重啟回退/status 聚合/權限事件/精巧通知）；對話細部待補（多泡泡分段等）明列 gap-audit-fine v0.15 第一優先，不計入本清單分母。
- **持續**：🔬 未實機逐項在公司機器驗證後移除 🔬；每版更新本清單狀態與完成度。

## 版本紀錄

| 版本 | 日期 | 本版完成項 | 本地完成度估計 | 全功能估計 |
|---|---|---|---|---|
| v0.8.0 | 2026-12-21 | （盤點基準，gap-audit-v0.8） | 名目 70–76% | 53–60% |
| v0.9.0 | 2026-12-20 | 信任修復/附件語音/handoff/結構化卡片/品味出處鏈 | — | — |
| v0.10.0 | 2026-12-21 | 本清單建立；16.1–16.3 語意整理、6.4–6.8 文件產出、11.8–11.9 Skills 管理、18.2–18.4 更新機制、1.18/1.19 無障礙+i18n 第一批 | 本地名目 78.5%（風險調整 72.2%） | 73.0% |
| v0.11.0 | 2026-12-21 | PWA＋ntfy＋區網 TLS（4.15/4.10/13.6）、備份加密自動化（2.12）、語音轉錄（9.3）、widget/Letter/地圖卡（1.10–1.12/3.5）、IANA 時區 DST（4.13）、品味深度（7.5）、claim 回填（2.4）、i18n 主要頁面（1.18） | 本地名目 83.8%（風險調整 76.1%） | 77.3% |
| v0.14.0 | 2026-12-21 | Supervisor watchdog（18.11）、自動更新三檔＋自動重啟回退（18.12）、即時狀態列＋status 聚合/CLI（1.25/18.13）、權限事件整合（18.14）、處理中仍可對話實測（1.24）、對話精修（1.26，盤整表 gap-audit-fine）；新增 8 項全 ✅ | 本地名目 100%（風險調整 87.9%） | 91.3% |
| v0.13.0 | 2026-12-21 | Spaces 資料層＋本地資料庫：OS SQLite dlopen FFI（6.16）、db 工具/UI/核准卡（6.17）、manifest schema/actions（6.18）、bridge+權限（6.19）、agent records/actions（6.20）、範例記帳 space＋備份/版本含 db（6.21）；新增 6 項全 ✅ | 本地名目 100%（風險調整 88.6%） | 90.9% |
| v0.12.0 | 2026-12-21 | 100% 收尾：⬜16＋🟡14 全清零（MCP OAuth/mTLS/sampling-roots-elicitation、加密憑證庫＋OS keychain、Telegram 通道、媒體生成/本地 TTS/Podcast/影片抽幀、workflow 編排、子代理即時進度、聊天 ZIP 匯入、語意向量、預算警戒、桌面工具、結帳卡/租約、單例鎖、i18n 深層、對比量測等），15.5 由 ☁️ 轉 ✅；無新增雲端簽核 | 本地名目 100%（風險調整 88.8%） | 90.6% |

### v0.12.0 統計（依本清單逐項計）

統計方式：✅ 計 1、🟡 計 0.5、⬜ 計 0；本地完成度分母排除 ☁️ 項；全功能分母含全部、☁️ 計 0.5。

- 項目總數 **176**：✅ 143、🟡 0、⬜ 0、☁️ 33；其中 🔬 未實機 32 項。
- **本地完成度（名目）100%**（143／143）；**風險調整 88.8%**（未實機 ✅ 計 0.5：(143－16)／143）。
- **全功能完成度 90.6%**（(143＋16.5)／176）。
- v0.11.0 基準：✅ 112、🟡 14、⬜ 16、☁️ 34、🔬 22；本地名目 83.8%、風險調整 76.1%、全功能 77.3%。
- 注意：與 gap-audit-v0.8 的 70–76%／53–60% 分母不同——舊盤點以「面向加權」計，本清單以 176 個細項等權計，雲端項佔比與深度權重不同，兩者不可直接相減。後續版本一律以本清單計數為準。
- 「本地 100%」已達名目目標；剩餘差距全在 🔬 32 項實機驗證（風險調整 88.8%）與 ☁️ 33 項雲端專屬（本地替代已結案）。
- v0.12 誠實限制：語意向量為 hashing n-gram（品質不如 transformer embedding）；圖片生成需自備 OpenAI 相容 endpoint（Pi 無標準圖片 API）；自訂 CRL 檔/OCSP stapling 強制未支援（系統吊銷檢查已支援）；Telegram 需自備 bot 且需能連 Bot API（或自架 Bot API server）；長篇設定說明文案仍繁中為主；Podcast 只本地發布無公開 feed。

### v0.13.0 統計（依本清單逐項計）

- 項目總數 **182**：✅ 149、🟡 0、⬜ 0、☁️ 33；其中 🔬 未實機 34 項。
- **本地完成度（名目）100%**（149／149）；**風險調整 88.6%**（未實機 ✅ 計 0.5：(149－17)／149）。
- **全功能完成度 90.9%**（(149＋16.5)／182）。
- v0.13 誠實限制：Windows winsqlite3 與公司機器 libsqlite3 未實機（缺庫會誠實報錯給修法、不降級）；space 資料層 manifest 為 Meowse 自訂形狀（對齊 Muse records/actions 語意，非官方格式）；分享/公開連結仍雲端天花板（匯出檔案替代）；UI SQL 框不支援參數綁定（agent 工具支援）。

### v0.14.0 統計（依本清單逐項計）

- 項目總數 **190**：✅ 157、🟡 0、⬜ 0、☁️ 33；其中 🔬 未實機 38 項。
- **本地完成度（名目）100%**（157／157）；**風險調整 87.9%**（未實機 ✅ 計 0.5：(157－19)／157）。
- **全功能完成度 91.3%**（(157＋16.5)／190）。
- v0.14 誠實限制：supervisor/更新回退/匣 tooltip 已在 Linux fake child 與 fake release 驗證，Windows 實機未驗；steer/follow-up 以 fake-pi 驗證 POST 不阻塞，真 Pi 即時生效未實機；對話多泡泡分段、對話內搜尋多筆跳轉、滑動回覆視覺回饋明列 v0.15（docs/gap-audit-fine.zh-TW.md）。
