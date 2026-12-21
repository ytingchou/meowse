# Meowse（喵斯）v0.16.0

Rust + [Pi Coding Agent](https://pi.docs-zh.com/en/docs/latest/rpc) 打造的本地個人助理：單一執行檔、Linux + Windows、免安裝、local-first、資料只存本機。名字 = Muse + meow。

底層 agent 是 Pi 正式 RPC 模式（`pi --mode rpc`，JSONL over stdin/stdout）。Meowse 負責 UI、記憶、目標、排程、子代理、成果庫、核准卡與模型路由；模型推理與工具執行由 Pi 負責。

> 與 Muse 的體驗對齊程度、差異與誠實取捨，見 [docs/ui-parity.zh-TW.md](docs/ui-parity.zh-TW.md) 與 [docs/parity.zh-TW.md](docs/parity.zh-TW.md)。公司內 MCP 設定與權限模型見 [docs/mcp.zh-TW.md](docs/mcp.zh-TW.md)；本機瀏覽器自動化見 [docs/browser.zh-TW.md](docs/browser.zh-TW.md)。

## v0.16.0 規模牆＋對話精修（語音除外）

- **規模牆（500 對話/20.8MB 實測）**：對話列表分頁 API（?limit/offset，UI 載入更多）、訊息分頁（?msgLimit/msgBefore，往上捲載入更早）、搜尋索引啟動背景預熱＋indexing 進度提示、開對話只在真有未讀時寫入。量測：列表 171KB/11.9ms→34KB/2.4ms、開對話 68ms→0.7ms、搜尋首次 1.6s→預熱後 8.8ms、soak 2400 請求 0 錯誤 3.3s、冷啟動 935ms。
- **訊息多泡泡分段**：assistant 回覆依段落拆多泡泡（code fence 不拆、串流中同步分段、反應/引用/操作在最後泡泡、歷史相容）。
- **對話內搜尋多筆跳轉**：Cmd+Shift+K 搜尋列、命中數、上一筆/下一筆（Enter/Shift+Enter）、高亮跳轉、未渲染區自動展開。
- **滑動回覆視覺回饋**：右滑位移＋↩ 圖示淡入＋震動回饋，放開回彈。
- 誠實未驗證：Windows 實機手勢、真 Pi 長回覆分段節奏、長週期 soak。

## v0.15.0 品質版：防殭屍＋修延遲地板

依 docs/gap-audit-fine.zh-TW.md 第十章九項全修：

- **accept 延遲地板消除**：blocking accept＋喚醒連線取代 100ms 輪詢；新連線 p50 100.2ms→個位數 ms（tests/v15.rs 實測）；header 行長上限、SSE ping 25s→5s 斷線即回收。
- **防殭屍**：handler catch_unwind 隔離（500 不拖死服務）、連線計數 RAII 回收、毒鎖 into_inner 復原、supervisor heartbeat（2s 心跳、15s 停滯判定殭屍整樹重啟＋Activity/通知）。
- **程序樹管理**：Linux process group / Windows Job Object（FFI），Pi/MCP/Chrome/supervisor 子程序整樹回收不變孤兒；啟動清理殘留孤兒（pid+啟動時間驗證，pid 重用不誤殺）。
- **寫入誠實化**：journal/檔案寫入失敗記錄 last_save_error、try_save 回 Result、狀態列紅字警示；workflow 並行寫加鎖＋atomic、壞檔備份不靜默重置；last_read_at 指紋漏欄位修復＋欄位覆蓋自動檢查。
- **真單例鎖**：檔案鎖仲裁（flock/LockFileEx），第二實例提示既有 pid/埠；supervised 撞鎖以退出碼 76 告知 supervisor 停下，不靜默無 watchdog。
- **中斷回復**：workflow/子代理 running→interrupted、未決核准卡過期進歷史＋Inbox 通知，不卡 running 不消失。
- **更新確認延後到健康**：存活滿 60s 健康期才清除 pending，健康期內崩潰仍可回退；降版不回退資料明說。
- **設定去假＋分層**：頻率下拉對齊 high/medium/low、General 拆常用/進階、降級狀態（DEMO/vault/備份/MCP）進狀態列。
- 誠實未驗證：Windows Job Object/LockFileEx 實機（僅交叉編譯）、真 Pi、長週期 soak。

## v0.14.0 Supervisor watchdog＋自動更新重啟＋即時狀態列＋對話精修

缺口補齊：主程序崩潰無 watchdog、更新後不自動重啟、頭像名字下無即時狀態列。本版：

- **Supervisor watchdog**：預設啟動即 spawn 子程序跑服務本體（環境變數標記防遞迴，token 跨重啟不變、URL 不變）；崩潰退避重啟（1s/2s/5s/15s/60s）、連續崩潰熔斷（5 次/10 分鐘停止並記錄＋桌面通知）；正常退出（匣退出/CLI stop/退出碼 0）不重啟，退出碼 75 為請求重啟；`--no-supervisor` 可關。狀態持久化 `supervisor.json`，`meowse doctor` 顯示狀態/重啟次數/上次崩潰原因；重啟事件經 `service-events.jsonl` 進 Activity/Inbox＋桌面/ntfy（免打擾/總開關生效），狀態回復沿用排程 missed/中斷 run/草稿機制。`/api/health` 健康檢查（免 token）。
- **自動更新＋更新後自動重啟**：設定三檔（只通知預設/自動下載/自動套用重啟，Settings > General 可選）；下載先暫存 `updates/`（checksum＋魔術字校驗），套用備份舊版後由 supervisor 帶新 binary 重啟、版本確認進 Inbox，**新版啟動快速崩潰自動回退舊版並通知**（`update-pending.json`）；更新狀態進狀態列與 Activity；離線誠實顯示 lastError，不假裝檢查過。CLI `meowse update` 套用後若服務執行中自動請求重啟。
- **頭像下即時狀態列**：名字下方即時顯示最重要狀態，優先序 等待核准(N)＞服務重啟中/已停止＞更新待重啟/已下載/有新版本＞子代理執行中(N)＞對話處理中(N)＞排程執行中＞背景巡邏中＞閒置（有測試）；點擊開狀態面板對應分頁；SSE 即時推送、匣 tooltip 同步；重要變化桌面+ntfy（免打擾/總開關生效，核准不重複通知）。`/api/status` 聚合（服務/版本/核准/子代理/對話/排程/更新/健康/supervisor）＋CLI `meowse status [--json]` / `stop` / `restart`；Activity 面板頂部「服務狀態」卡（含重啟服務鈕）。
- **權限事件整合**：核准等待進狀態列計數；Always allow 建立/撤銷、逐項權限變更與 reset 進 Activity＋通知（Settings > Permissions「權限變更通知」可關，Activity 照記）。
- **精巧通知設計**（盤整表見 gap-audit-fine 通知專章）：三級路由——即時打斷（核准/崩潰重啟/安全，免打擾仍送）、一般（排程/子代理/更新）、安靜累積（巡邏無變化不通知、Feed/Ideas 只進 Inbox 徽章）；同事件合併去重（一般 60s/失敗 5 分鐘防洗版，歷史計數 ×N）；正在看該對話不跳 toast（已讀即消）；核准 2 分/5 分提醒節奏（最多兩次）；toast 可點直達對話/Approvals/分頁；未讀計數 rail/匣/狀態列/Inbox 同源同步；Settings 逐類開關（核准/排程/巡邏/Feed/Ideas/更新/系統，關閉只停打擾照累積）＋Activity 通知歷史。桌面/ntfy 無 Allow/Deny 按鈕誠實降級（Telegram 有核准按鈕），滑掉不等於拒絕。
- **處理中仍可對話**：串流/工具/子代理/排程背景處理期間 UI 不阻塞——可切換 side chats 平行送訊息、同對話 Enter 插話（steer）/Alt+Enter 排隊（follow-up）、composer 永遠可輸入（有輸入時送出鈕是插話、沒輸入才是停止）、狀態列顯示處理中但不擋操作。實測（fake-pi）：長任務中切換對話 11–18ms、其他對話送訊息約 183ms 且約 200ms 完成（長任務仍在跑）、steer/followUp POST 約 100ms、背景排程中前景 POST 84ms、核准等待中其他對話 POST 101ms（tests/v14.rs 附數字）。
- **對話體驗精修**（盤整表見 [docs/gap-audit-fine.zh-TW.md](docs/gap-audit-fine.zh-TW.md) 對話專章）：串流不搶捲動（「回到最新」pill）、長訊息摺疊、日期分隔、markdown 補 blockquote/hr/有序與巢狀清單/表格表頭橫捲/程式碼語言標籤＋複製鈕、反應樂觀即時更新＋雙擊 ❤️、圖片 lightbox、選項 chips 點過停用、對話列表未讀徽章＋處理中標示、inline 錯誤卡＋重試上一則、長輸入展開、IME 229 guard、長按選單 View sources。待補明列 v0.15：多泡泡分段、對話內搜尋多筆跳轉、滑動回覆視覺回饋。
- 截圖：`docs/screenshots/v0.14-status.png`（頭像狀態列＋Activity 服務狀態卡）。誠實未驗證：Windows supervisor/更新回退/匣 tooltip 實機、真 Pi steer 即時性、真桌面通知與 ntfy 手機端、真手機手勢。

## v0.13.0 Spaces 資料層＋本地資料庫

使用者追問後確認的兩個缺口補齊：Spaces 原本只有 key-value 狀態保存、無結構化 records/actions；也沒有使用者可用的本地資料庫。本版：

- **本地資料庫引擎**：OS 內建 SQLite 手寫 dlopen/FFI（Linux `libsqlite3.so.0`、Windows `winsqlite3.dll`，零新依賴、不硬連結）；WAL、交易、參數綁定防注入、唯讀/讀寫連線分級；缺庫誠實報錯給修法（可設 `MEOWSE_SQLITE_LIB`），不降級成假 DB。`meowse doctor` 與 `/api/doctor` 含 SQLite 段（庫名/版本/可用性）。
- **使用者資料庫**：檔案在 `workspace/databases/*.db`（可見可備份）；agent 工具 `db_create/list/schema/query/execute`（query 唯讀預設、execute 跳核准卡、DROP/無 WHERE 的 DELETE 強警告、背景拒絕）；Library > Databases 管理（清單/表格/欄位/筆數/SQL 查詢框/結果表格/CSV 匯出）；對話建 DB 出現資料庫卡。
- **Spaces 結構化資料層**：每 space 可宣告 schema 與 actions（manifest 存 sidecar `<stem>.space/space.json`，資料存同目錄 `data.db`）；頁面經 postMessage bridge `{meowse:"space-action",id,action,params}` 呼叫（parent 驗證來源、權限沿用 space allow/ask/deny：讀放行、寫 ask 跳卡、deny 擋）；agent 工具 `space_create`（一併建表/actions）、`space_data_define`（既有 space 加資料層）、`space_records_list/query/create/update/delete`、`space_actions_list/invoke`。
- **一致性**：版本快照含 manifest+data.db（checkpoint 後複製、還原一致）；備份 export/import 含 `workspace/databases` 與 space db（checksum 沿用）。
- **範例**：記帳 space 種子（Library > Spaces 的 expense-tracker.html）：頁面新增 → agent `space_records_query` 統計 → 頁面讀到更新，E2E 測試證明。截圖：`docs/screenshots/v0.13-database.png`。
- 誠實差異：分享/公開連結仍是雲端天花板（本地以匯出檔案替代）；manifest 為 Meowse 自訂形狀（對齊 records/actions 語意）；Windows winsqlite3、真 Pi 工具、公司機器 libsqlite3 未實機驗證。

## v0.12.0 100% 收尾版（⬜/🟡 全清零）

依 [docs/completion-100.zh-TW.md](docs/completion-100.zh-TW.md) 把剩餘 ⬜16＋🟡14 全部做完，本地名目 83.8% → **100%**（143/143；風險調整 88.8%，未實機 🔬 32 項；全功能 90.6%，☁️ 33 項雲端替代結案、無新增簽核）：

- **MCP 補齊**：OAuth 2.1 授權碼＋PKCE（discovery/動態註冊/本機回呼/token 存加密庫/自動 refresh）、mTLS client 憑證（Linux PEM、Windows PFX）＋系統吊銷檢查、sampling/roots/elicitation 反向請求真處理。自訂 CRL 檔/OCSP stapling 強制仍明確 `tls_unsupported`。
- **加密憑證庫**：主密碼 XChaCha20-Poly1305 加密庫＋OS keychain 自動解鎖（Linux secret-tool、Windows DPAPI）；MCP/ntfy/Telegram/媒體/OAuth 密鑰以 `vault:名稱` 引用、ask/allow 權限、UI 遮罩管理；token 輪替＋閒置鎖定。
- **Telegram 通道**：自備 bot（憑證存加密庫、白名單 chat），訊息進主對話、回覆送回、核准卡按鈕回覆；無憑證誠實停用。
- **媒體**：圖片生成能力偵測＋OpenAI 相容 endpoint（Pi 無標準圖片 API 誠實報錯）、本地 TTS（espeak-ng/System.Speech）＋聲音/速度、Podcast 本地產生、ffmpeg 影片抽幀。
- **編排與進度**：workflow 多步驟引擎（依賴/條件/重試/核准點，UI＋agent 工具）、子代理即時進度 SSE、排程併發上限、blocked 冷卻自動解除、connector hook 事件、tracking 自動完成偵測。
- **資料與 Library**：聊天匯出 ZIP 匯入（ChatGPT/Claude/Gemini）、zip 解包、CSV/PDF 內嵌預覽、改名/用量統計、回收桶 30 天自動清、目標日誌單筆編輯/刪除、語意向量重排（hashing n-gram 誠實標示）、預算警戒＋依模型拆分、Feed 強制搜尋＋引用校驗＋idea 帖一鍵執行、品味從討論學習、桌面截圖/剪貼簿/視窗工具、結帳結構化卡、瀏覽器 per-task 租約、單例鎖、i18n 深層、WCAG 對比量測全達 AA、內建 skills 擴至 9 個。
- 截圖：`docs/screenshots/v0.12-vault-workflow.png`（Settings Telegram/媒體生成區塊）。誠實未驗證：真 OAuth 授權伺服器/mTLS server、真 Telegram bot、OS keychain/DPAPI、桌面工具與本地 TTS 真機、圖片生成真 endpoint、Windows 全組（見 completion-100 未實機清單）。

## v0.11.0 PWA/ntfy/區網 TLS＋備份加密＋語音轉錄＋widget/Letter/地圖卡＋時區 DST

依 [docs/completion-100.zh-TW.md](docs/completion-100.zh-TW.md) 優先序補本地缺口（本地名目 78.5% → 83.8%）：

- **PWA＋手機存取**：manifest/service worker（只快取 UI 殼、`/api/` 永不快取）、加到主畫面提示與圖示；**區網模式**（Settings > General，預設關、開啟強警告）：綁 LAN＋可撤銷裝置 token（只存 SHA-256 hash、明文只顯示一次、授權失敗限流）＋**手寫 TLS 1.3**（ChaCha20-Poly1305＋secp256r1＋ECDSA P-256 自簽憑證自動產生/匯入驗證配對，openssl 實測；只送 x25519 的 client 會被拒、RSA/Ed25519 憑證不可服務、P-256 非 constant-time，皆明說）。
- **ntfy 手機推送**：核准/排程/巡邏事件開關、topic 自訂/隨機產生、免打擾生效（核准可 bypass）、驗證 token 走環境變數不落盤。Web Push 需外部 push 服務＋公開 HTTPS，本地版以可自架的 ntfy 取代並明說；手機需裝 ntfy app 訂閱同一 topic。
- **備份加密自動化**：匯出可加密（XChaCha20-Poly1305＋PBKDF2-HMAC-SHA256 600k，手寫零依賴、RFC 向量驗證；錯密碼/竄改整包拒絕）；排程自動加密備份（間隔/保留份數、失敗進 Inbox＋通知）；密碼只存記憶體、絕不落盤（重啟需重輸，沒輸自動備份誠實失敗）。CLI `meowse export --encrypt` 密碼走 `MEOWSE_BACKUP_PASSPHRASE` 環境變數。
- **語音轉錄**：偵測 whisper.cpp/python whisper 外部程序＋ggml 模型＋ffmpeg，離線轉錄優先；否則錄音同步瀏覽器聽寫附上；都無誠實標未轉錄＋安裝指引。Pi provider 無標準 STT，明說未接入。
- **結構化卡片第二批**：agent 工具 `card_widget`（sandbox iframe、CSP 預設不連外、`window.meowseWidget.getState/setState` 狀態 bridge 持久化）、`card_letter`（長文簡報卡，目標簡報同步推入主對話）、`card_map`（本地 SVG 示意圖＋座標＋OSM/Google 連結，離線可看、明說非街道 tile）。
- **IANA 時區/DST**：手寫規則引擎（22 個常用區＋UTC±HH:MM；美/歐/澳/紐 DST，gap 後移、overlap 取第一次、cron overlap 只觸發一次）；全域時區設定＋個別排程專屬時區＋跨時區顯示。
- **品味深度＋claim 全覆蓋＋i18n**：Feed/Ideas 主題分數（CJK bigram、時間衰減）＋語意品味摘要（證據標題逐字驗證才寫入）；舊記憶 claim 出處回填（原始出處未知誠實標記、冪等）；i18n 補 Feed/Ideas/Goals/Library/Settings 主要頁面（zh/en key 一致性測試）。
- 截圖：`docs/screenshots/v0.11-cards-settings.png`。誠實未驗證：真手機 PWA/ntfy app、真 whisper 模型轉錄、Windows 實跑、區網 TLS 真瀏覽器信任流程、自動備份長週期 soak。

## v0.10.0 語意整理＋文件產出＋Skills 管理＋更新機制＋無障礙/i18n

目標是把 Muse bot 功能做到本地 100%：新增 [docs/completion-100.zh-TW.md](docs/completion-100.zh-TW.md) 檢查清單（對照 Muse 官方文件 176 項，逐項標完成/待做/雲端替代/未實機＋證據欄），作為後續版本依據。本版完成：

- **自我改進語意化**：每日背景整理在規則式打底後，加跑 Pi fast 模型（Sonnet 5.5 pattern）語意整理——記憶語意合併（逐字引用驗證才套用、套用前封存原文）、矛盾偵測（只提醒不自動改）、新偏好萃取、relationships 補充、alignment 一句話合成；變更全記 `memory/NOTES.md`。無 Pi/DEMO/模型輸出不合格時降級規則式並在 NOTES 明示，不假裝語意整理過。
- **文件產出管線**：agent 工具 `document_create` 本地產出 PDF（手寫物件/xref、A4 自動分頁、CJK 用內建 STSong-Light CIDFont 不嵌字型）/DOCX/XLSX/PPTX（zip+XML 全手寫，零新依賴）/CSV（UTF-8 BOM）/HTML 簡報（單檔翻頁）；產出後自檢（檔案存在/大小/zip 中央目錄與必要檔案/PDF 頁數與 xref/列數），進 Library `workspace/library/documents/` 並在對話出文件卡（下載＋自檢徽章）。誠實限制：PDF 繁中以宋體呈現、BMP 外字元以 � 代替；OOXML 為基本版式（無主題美化/圖表），真 Office 開啟未實機驗證。
- **Skills 管理 UI**：Settings > Connectors 下 Skills 區——列表（版本/來源 meowse|pi/啟停狀態）、啟停（真影響 system prompt 注入，下一則訊息生效）、內容預覽、匯出單檔 SKILL.md、匯入（名稱/大小/疑似密鑰檢查，Pi 目錄只預覽+啟停不修改）。
- **更新機制**：版本檢查查 GitHub 最新 release（每日自動檢查可關、新版進 Inbox；公司離線/防火牆擋外網誠實報錯並提示手動 sync）、自我更新下載替換（備份舊版、SHA256SUMS checksum 校驗、執行檔魔術字檢查、失敗回退、替換後重啟生效；Windows 執行中 exe 走改名替換，未實機）。Settings > General 軟體更新區＋CLI `meowse update [--check]`。repo/apiBase 可改（`update.json` 或 `MEOWSE_UPDATE_REPO`/`MEOWSE_UPDATE_API`，內網鏡像用）。
- **無障礙＋國際化第一批**：skip link、aria-live（訊息 log/toast）、對話框 focus trap、aria-current、焦點可見強化；UI 語言 zh-TW/en 切換（主要介面字串即時切換、設定持久化，未翻譯字串 fallback 繁中不假裝全翻譯；舊「English（介面翻譯未完成）」假選項已移除）。
- 截圖：`docs/screenshots/v0.10-skills-update.png`。誠實未驗證：真 Pi 語意整理品質與多日 soak、真 Office 開啟產出文件、Windows 自我更新替換、GitHub 實網檢查、螢幕閱讀器實測。

## v0.9.0 信任修復＋附件語音＋handoff 喚醒＋結構化卡片

依 [docs/gap-audit-v0.8.zh-TW.md](docs/gap-audit-v0.8.zh-TW.md) 逐項修：

- **文件與資料即時性**：README/parity/ui-parity 矛盾對齊（HTTPS MCP 已支援、resources/prompts 已支援、長對話是分頁渲染（非真虛擬化））；journal 快照落後修復——desktop 通知、未讀徽章輪詢、doctor 一律以快照＋journal 重播精確讀取，寫入後立即讀到，不再直讀落後快照。
- **下載 Ask 事後放行**：下載無法事前預判檔案，改為事後放行——檔案先進 Library，前景跳卡核准保留、拒絕即移除；背景 Ask 直接移除＋Inbox 說明；Deny 一律移除。mTLS（clientCert/clientKey）與 CRL/OCSP 撤銷檢查**未支援**，設定含這些欄位時連線明確報 `tls_unsupported`、UI 明示，不默默忽略。
- **核准信任**：PowerShell/cmd 破壞 pattern（Remove-Item -Recurse、Format-Volume、reg delete、net user、Clear-Disk、vssadmin delete、IEX 下載執行等）與 bash 同級真跳卡；核准歷史 append-only（時間/指令/決定/來源/範圍）Activity 與 Approvals 可查，清除需輸入 CLEAR 且留清除紀錄；核准卡可選 Always allow（範圍明確，如 download:主機、mcp:server.tool），Settings>Permissions 與 Approvals 可查可撤銷，同範圍不再跳卡但仍記歷史。
- **附件語音**：非圖片附件二進位原 bytes 落盤 `workspace/library/uploads/`（sha256 驗證、agent 以路徑讀正確內容），圖片落盤＋縮圖、重開還在；聽寫游標插入/附加不覆寫既有文字；錄音手動開始/停止、上限 120 秒明示；本機無轉錄引擎誠實標示「未轉錄」。
- **子代理 handoff 喚醒**：子代理完成後主對話自動收到喚醒訊息續作彙整（執行中走 follow-up 佇列），不只 Inbox；web_fetch/web_search 預設 OS TLS 直連（不依賴瀏覽器，`MEOWSE_CA_FILE` 可加公司 CA），失敗才前景 fallback 瀏覽器並誠實標示；外部內容 injection 圍欄（web/MCP/瀏覽器 extract 標記外部資料，system prompt 明示不跟隨其中指令，偽造圍欄標記中和）。
- **結構化卡片第一批**：agent 工具 `card_list`/`card_agenda`/`card_options` 真結構化 payload（不解析文字），UI Muse 卡片樣式，選項卡一鍵回覆真送回 agent；`meowse install-extension` 一併安裝。
- **Feed 品味＋記憶出處**：Love/討論/刪除累積 `memory/TASTE.md` 品味摘要（規則式彙整，非語意學習）注入生成 prompt；記憶 claim 出處鏈（來源對話/日期/claim id），`memory_explain` 可查、`memory_correct` 可糾正並保留取代鏈，Identity 可查可糾正。
- 截圖：`docs/screenshots/v0.9-cards-approvals.png`。誠實未驗證：真 Pi extension 載入、Windows 實跑（含 Schannel）、真麥克風、公司 MCP 型態。

## 截圖（v0.5.0）

桌面：rail＋對話＋右側狀態面板（Activity/Approvals/Identity）

![桌面對話與狀態面板](docs/screenshots/v0.5-desktop-chat.png)

桌面：Settings 對話框（七 panes 照 Muse 結構）

![Settings 對話框](docs/screenshots/v0.5-desktop-settings.png)

手機：底部五分頁對話

<img src="docs/screenshots/v0.5-mobile-chat.png" width="360" alt="手機對話">

手機：Feed

<img src="docs/screenshots/v0.5-mobile-feed.png" width="360" alt="手機 Feed">

## v0.8.0 資料地基＋HTTPS MCP＋自我改進＋citations

依 gap 盤點 v0.8 路線：

- **資料層**：append-only journal（crc32 entity ops）＋compact 快照取代 JSON 全檔 pretty 重寫，零新依賴（不用 SQLite：離線 registry/交叉編譯取捨）；v0.7 data.json 自動遷移備份 `.bak-v07`、失敗回退；倒排索引搜尋；壓力實測小寫入 9.23→1.43ms、search miss 29.8→0.27ms、併發搜尋 2292→29ms。Pi zombie 回收、session LRU 8 個/閒置 30 分、version 快取不阻塞啟動。手寫 DEFLATE gzip（index 161KB→52.5KB）＋ETag/keep-alive。
- **HTTPS MCP**：作業系統 TLS（Linux 動態載入 OpenSSL、Windows Schannel），TLS1.2+、SNI、主機名驗證、系統 CA＋自訂 `caFile`（公司 CA）、憑證錯誤白話分類；resources/prompts 支援（工具 mcp_resources/mcp_resource_read/mcp_prompts/mcp_prompt_get，權限閘門沿用）。
- **自我改進**：每日 03:30 背景整理（記憶去重/拆 topic/claim 出處、relationships、goals 停滯、alignment PROFILE、skill 建議），每項記 `memory/NOTES.md`；匯入其他 AI 記憶真萃取。
- **搜尋/citations**：web_search/web_fetch 工具（per-site 權限）、來源引用存訊息、UI inline [n]＋View sources；browser_screenshot 圖片回傳 Pi。
- **排程強化**：blocked 狀態與解除、中斷補跑、hook 程序結束/網路可達/時間窗/去抖動。前端長對話分頁渲染（最近 200 則＋「顯示更早訊息」分頁，非真虛擬化）。
- 截圖：`docs/screenshots/v0.8-citations.png`。誠實未驗證：Windows Schannel 實機、真公司 HTTPS MCP/自簽 CA、真 Pi 多模態截圖、多日自我改進。

## v0.7.0 信任修復＋工具二波＋桌面常駐

依 [docs/gap-audit-v0.6.zh-TW.md](docs/gap-audit-v0.6.zh-TW.md) 修 v0.7 批次：把「以為有其實沒有」清掉、補 agent 工具閉環第二波、讓主動層真的常駐。

- **Agent 工具第二波**：`goal_create/list/update/log/complete`、`tracking_create/list/update/complete`（獨立期限追蹤，逾期標示）、`subagent_spawn`（附 context 派工、真 Stop kill Pi 子程序、結果 handoff 回主對話卡；v0.9 起 handoff 喚醒主 agent 自動彙整）、`feed_prompt_get/set`＋`feed_unit_create`、`ideas_list/act`。對話內渲染目標/追蹤/子代理/排程/語音卡（子代理卡 Stop 鈕、追蹤卡完成鈕）。
- **假設定清零續**：Permissions Spaces/Schedules/connector Ask 真生效（Spaces Ask 讀放行、寫跳卡；Schedules Ask 進 Inbox 等手動核准、手動即核准；connector Ask 最嚴格者勝）；Settings>Browser 四權限（造訪/下載/上傳/填憑證）接真 API（下載 Ask 改事後放行：檔案先進 Library，前景跳卡核准保留/拒絕移除，背景移除＋Inbox；填憑證永不自動填）；Feed Why 填值＋刪除/Discuss 記 taste；Identity 記憶搜尋未定義變數 bug 修復；晚間巡邏 cap 矛盾修復。
- **桌面常駐雙平台**：系統匣＋開機啟動＋Quick chat 全域快捷鍵＋原生通知（核准卡建立/排程結果/巡邏變化觸發；被抑制或不可用落 Inbox）；匣「暫停主動」真 gate 巡邏/Feed/Ideas/萃取；Settings>General 桌面開關（autostart/tray/nativeNotifications/hotkey/proactivePaused）＋降級狀態明示。CLI：`meowse autostart on|off|status`、`meowse quick-chat [--start]`、`meowse notify`。差異表見下。
- **語音訊息真存音檔**：錄音上傳存 `workspace/library/voice/`、對話內 audio 播放；本機無轉錄引擎，誠實標示「未轉錄」，不假裝聽懂。
- **Space 狀態 bridge**：sandbox iframe 內以 `parent.postMessage({meowse:"space-state",id,op:"get"|"set",state},"*")` 讀寫自己的狀態；parent 驗證來源 iframe 後以該 space 路徑轉發 `/api/spaces/state`，space 不能自報路徑讀寫別的 space。
- **備份含 workspace**：export 打包 spaces/library（含語音）/uploads/.trash/.versions/skills/memory 全檔＋設定，逐檔 size+checksum 與整體 checksum；import 先完整性驗證（不合格整包拒絕），衝突策略為同路徑覆蓋（覆蓋前現況另存 `backup-before-import-*.json`）、本機多餘檔案保留；MCP/connectors 密鑰遮罩維持、`$VAR` 不還原明文；desktop 設定寫回但不自動同步 OS 開機啟動。
- **密鑰掃描檢查**：`cargo test --test secret_scan` 掃 repo 文字檔（前綴型 token、私鑰區塊、Bearer 長字串、關鍵字賦值、假 auth 字面量），命中 fail；掃描器本身模式以字元組裝、不含範例字面量。測試/fixtures/文件一律不得含看起來像 credentials 的字串（連假的也不行），替代用 `$VAR` 引用、中文佔位、執行期組裝。

截圖：`docs/screenshots/v0.7-cards.png`（對話含目標/追蹤/子代理卡與 Stop 鈕，DEMO 種子資料）。

### 桌面常駐雙平台差異（誠實）

| 能力 | Windows | Linux |
|---|---|---|
| 系統匣 | Win32 Shell_NotifyIcon（手寫 FFI） | StatusNotifierItem + dbusmenu（KDE/XFCE/Cinnamon 原生；GNOME 需 AppIndicator 擴充，無 watcher 誠實降級並寫 desktop-status.json） |
| 原生通知 | 氣泡通知（Win10/11 渲染為 toast；未封裝 exe 無 WinRT 身分） | org.freedesktop.Notifications，失敗退 notify-send，再失敗落 Inbox |
| 開機啟動 | HKCU Run 登錄 | XDG autostart .desktop |
| 全域快捷鍵 | RegisterHotKey | X11 XGrabKey（dlopen libX11）；**Wayland 無標準全域快捷鍵**，請用桌面環境自訂快捷鍵綁 `meowse quick-chat` |
| 驗證狀態 | **未實機驗證**（交叉編譯＋程式碼路徑） | 本機 headless 降級路徑已驗；真桌面環境匣/通知未驗 |

## v0.6.0 主動層通電（假設定/假宣稱清零）

依 [docs/audit-performance-proactive-memory.zh-TW.md](docs/audit-performance-proactive-memory.zh-TW.md) 盤點修 P0 四組，每個假設定都有消費者程式碼＋測試：

- **假設定清零**：proactive 開關/頻率（低 1／中 2／高 3 次巡邏上限）/主題/免打擾/目標 mute 真正生效（巡邏類執行前 gate、免打擾只進 Inbox 亮徽章不跳瀏覽器通知、topics 注入巡邏/Feed/Ideas prompt、muted 目標跳過 check-in）；真 TF-IDF（中文 bigram＋英數詞、多詞、IDF 排序、cap 正確＋截斷標示）；forget 對齊（Goals 真刪、擴掃 ideas/inbox/排程 prompt/chat 標題/workspace 文字檔、擴大重掃驗證＋殘留清單）；排程失敗誠實通知「執行失敗」＋退避重試一次（history 記 attempt）、target chat 不存在 fallback Inbox；once 錯過補跑一次標示遲到；未讀徽章真渲染（rail＋手機分頁，SSE 更新）。
- **主動層通電**：首次/升級 seed 預設啟用巡邏早/午/晚＋feed-daily＋ideas-daily＋每日記憶萃取（flag 防復活、Settings 一鍵全關、Inbox 告知）；巡邏快照變化偵測（無變化不通知只記 Activity）；feed-daily 注入 brief+taste 真值；ideas-daily 真產卡＋去重；對話安靜 >4 小時背景回顧（非免打擾、每日上限依頻率、結果只進 Inbox、DEMO 誠實跳過）。
- **Agent 工具閉環**：新 extension `meowse-agent-tools.ts`（`meowse install-extension` 一併安裝）提供 `schedule_create/list/update/delete/run_now`＋`memory_search/save/forget`，經 Meowse API＋token、chatId 歸屬驗證、破壞性工具跳確認卡（背景拒絕）；建立排程對話出現排程卡（名稱/下次執行/按鈕開 Activity）；Edit in chat 草稿帶 id，agent 用 schedule_update 真改。
- **記憶召回修復**：注入分段配額（規則段最前不截斷；IDENTITY/SOUL/USER/AGENTS/MEMORY/daily/people+groups INDEX 各配額、超額保尾段標示截斷；INDEX 自動生成）；記憶 mtime 變更下一則訊息重啟 session 重新注入（明示通知）；每日背景萃取預設啟用（事實寫當日筆記＋提升 MEMORY、附來源對話 id 與日期、去重、DEMO 跳過記 Activity）。

截圖：`docs/screenshots/v0.6-proactive.png`（Activity 巡邏/排程＋Inbox 未讀徽章）。

## v0.5.0 Muse 1:1 複製（UI + 功能）

定調：先 1:1 複製 Muse bot 的 UI 美感、UX flow 與功能，之後再思考客製化（本版不加客製化）。
無設計稿、依 Muse 公開文件對齊、非像素級；保留 Meowse 名字與貓咪頭像。

- **殼層**：左側窄 icon rail（Chat/Search 固定最上、Feed/Ideas/Goals/Library、分隔線後 Spaces、底部 menu 開 Settings 對話框）；窄視窗底部 icon bar（前五+More，More sheet 有 Tabs/Spaces 兩區可排序）；手機底部五分頁。
- **Chat**：頂部中央頭像+名字、點開右側狀態面板（Activity/Approvals/Identity，排程在 Activity 頂部 Upcoming）；使用者右泡泡/助理左帶頭像；反應 tray、引用、複製、刪除自己訊息（確認對話框）、**無編輯/無重新產生**；dotted 選項 chips；核准卡 Allow/Deny；步驟摺疊一行；串流逐字；composer 圓角 pill（附件/聽寫/送出，模型低調收內）；Esc 停止、Shift+Esc 聚焦。
- **快捷鍵**：Cmd/Ctrl+K palette（對話全文/成果/檔案/目標+導覽+直接送出訊息）、Cmd+J、Cmd+Shift+K、Cmd+,、Cmd+P、Cmd+/。
- **功能補齊**：Feed brief Edit/Generate+intro posts+Love/討論/Why+口味回饋；Ideas 背景策展/starter/滑動/執行變對話或目標；Goals 子目標/拖曳排序/簡報/check-in/mute；排程 run history/event hooks（檔案條件）/結果回原對話/Edit in chat；Library Files/Media/System files+排序/grid-list/Select/Pin/Share 匯出/Download/Delete 進回收桶+版本還原+space 狀態 API；記憶匯入/forget 流程/TF-IDF 搜尋（誠實標示非語意）；Permissions 逐項 Allow/Ask/Deny（connector Deny 實際攔截）；Approvals 面板、Activity Stop；Settings 七 panes 照 Muse 結構（General/Browser/Connectors/Permissions/Data Controls/Help/Legal），MCP/Skills/瀏覽器/排程/記憶/子代理/Inbox 全歸位、舊平鋪導覽移除。
- **分版**：Windows 系統匣/開機啟動/Quick chat 全域快捷鍵排 v0.5.1（本版 server 常駐、關分頁不退出，但無匣圖示）。
- 截圖：`docs/screenshots/v0.5-*.png`（桌面 chat+狀態面板、Settings、手機五分頁、手機 Feed）。

## v0.2.0 UI/UX 對齊改版


打開 Meowse 就像打開一個 chat-first 個人助理：左側邊欄（助理頭像＋名字、主對話、side chats 搜尋／新增／改名／封存／釘選、Goals／Feed／Ideas／Library／排程／記憶／Inbox／子代理／Skills／設定導覽）＋主對話區；手機收合抽屜＋底部導覽；淺／深主題切換並記住（localStorage＋後端身分設定）。

- **對話**：使用者右泡泡、助理左側含頭像、串流逐字＋打字指示、長訊息摺疊、輕量 markdown（標題／列表／粗斜體／程式碼區塊＋複製鈕／行內碼／連結／表格／task list，先轉義防 XSS）、時間戳、emoji 反應（後端持久化 toggle）、複製／重新產生／引用回覆／追蹤、朗讀。
- **結果優先**：工具步驟摺疊成一行進度可展開；子代理狀態卡（running／done／摘要）進對話；排程與主動結果以 Inbox 通知卡進主對話，未讀徽章＋標已讀／全部標已讀。
- **需要你幫忙卡**：核准（允許／拒絕＋說明，破壞性操作加警示）／選擇（dotted 邊框 chips 一鍵回覆）／輸入三型；待核准數顯示於側邊欄與頂欄。
- **Composer**：多行自動增高、Enter 送出／Shift+Enter 換行、中文 IME composition 安全、圖片／檔案附件（拖放／貼上／縮圖預覽）、語音輸入、模型切換 Auto／Opus 5.5／Sonnet 5.5＋thinking 選擇、串流中插話 steer／排隊 follow-up／停止、草稿自動保存（localStorage＋後端）、context 用量指示。
- **首頁空狀態**：問候語、建議 chips（晨報／整理檔案／研究主題／建立目標一鍵開始）、今日概覽（目標／排程／Feed 最新／待處理，後端 `/api/overview` 聚合真實資料）。
- **分頁**：Goals（篩選／日誌／完成／重開）、Feed（背景產生／手動新增）、Ideas（執行／略過）、Library（篩選／預覽／下載）、排程（範本／啟停／下次執行／missed）、記憶（搜尋／編輯）、設定（助理名字＋頭像 emoji＋個性、主題、模型 pattern、Pi 路徑、Doctor 狀態、用量路由、匯出匯入）。
- **Onboarding**：首次選助理名字／頭像／個性／主題、偵測 Pi 與模型 pattern；找不到 Pi 明確橫幅＋修法＋標示 DEMO。
- **細節**：Cmd/Ctrl+K 跨對話搜尋（後端 `/api/search`，點結果跳到訊息）、Cmd/Ctrl+N 新對話、Esc 關閉、toast、loading skeleton、繁中空狀態、aria-label／focus、prefers-reduced-motion。
- **新 API**：`GET /api/overview`、`GET /api/search`、`GET/PUT /api/identity`、`POST /api/chats/:id/messages/:msgId/reaction`、`PUT /api/chats/:id/draft`、`POST /api/inbox/read-all`、`GET /api/doctor`、`POST /api/feed/generate`；舊 data.json 自動補新欄位（身分／反應／草稿／主對話標記）。

## v0.3.0 公司內 MCP


MCP 只連**公司內網／本機** server（內網 GitLab、Jira Data Center、檔案系統、資料庫唯讀等），不做外部雲端 connectors／OAuth 目錄。支援 stdio 本機程序與 streamable HTTP 內網 endpoint，`protocolVersion 2025-03-26` 握手，tools 為主；resources/prompts 已於 v0.8 支援。

- **UI**：「Skills/MCP」頁管理 server 卡片（狀態、啟用、背景排程可用、測試連線、刪除）、編輯表單、範本（只填形狀、預設停用，placeholder 須改成公司實際位址）、工具清單（唯讀／可寫徽章、權限 select、inputSchema、試呼叫）。
- **設定檔**：`~/.meowse/mcp.json`（Windows `%APPDATA%\Meowse\mcp.json`），`mcpServers` 格式；密鑰用 `$VAR` 引用環境變數，不寫明文、不進匯出備份。
- **權限**：唯讀工具預設 `allow`、可寫預設 `ask`（跳「需要你幫忙」卡）、可設 `deny`；背景排程預設不可用（`allowBackground` 逐台開），`ask` 在背景直接擋下。
- **Agent／CLI**：`meowse install-extension` 後 Pi 多了 `mcp_list`／`mcp_call` 工具；CLI 有 `meowse mcp list|test|tools|call`，`meowse doctor` 含 MCP 狀態段。
- HTTPS 已於 v0.8 支援（作業系統 TLS：Linux OpenSSL、Windows Schannel，SNI/主機名驗證/系統 CA＋`caFile` 公司 CA）；v0.12 起 **mTLS（clientCert/clientKey，Windows 用 PFX）＋`revocationCheck` 系統吊銷檢查＋OAuth 2.1 PKCE＋sampling/roots/elicitation** 已支援；自訂 `crlFile`/`ocspStapling` 仍明確報 `tls_unsupported`。詳見 [docs/mcp.zh-TW.md](docs/mcp.zh-TW.md)。

## v0.4.0 本機瀏覽器自動化


CDP 直連你自己的 Chrome/Edge（不用 Playwright/Puppeteer，公司離線可用），
WebSocket client 手寫、無新依賴。登入狀態存獨立 profile
（`~/.meowse/browser-profile`，Windows `%APPDATA%\Meowse\browser-profile`），不碰日常 profile。

- **UI**：「瀏覽器」分頁看狀態（未啟動/執行中/錯誤+修法）、啟動/停止、headed/headless 切換、分頁列表（切換/關閉）、網址列、截圖預覽、per-site 權限（allow/ask/deny 可撤銷）、最近動作紀錄。
- **Agent**：`meowse install-extension` 後 Pi 多了 `browser_open/navigate/extract/screenshot/click/type/select/scroll/key/tabs/close/upload/evaluate` 工具；權限閘門在 Meowse 端，首次新網站跳卡問你。
- **安全邊界**：agent 絕不輸入密碼/驗證碼/信用卡——password 欄位或結帳頁停下跳「需要你幫忙」卡請你接管可見視窗；evaluate 預設 ask 且擋 cookie/localStorage/sessionStorage；上傳必核准；下載進 Library 並告知；CDP 只連 localhost（attach 非 localhost 拒絕）。
- **CLI**：`meowse browser status|open <url> [--headless]|extract|screenshot|close`，`meowse doctor` 含瀏覽器段（路徑/版本/CDP 狀態）。
- 誠實限制：無 CAPTCHA 代解、無雲端同步、網站可能擋自動化、agent 看不到截圖內容。詳見 [docs/browser.zh-TW.md](docs/browser.zh-TW.md)。

## 快速開始

前置需求：先裝好 Pi 並設定好 provider（例如公司 LiteLLM），確認 `pi --version` 可執行、Pi 裡能選到你的模型。

```bash
# Linux
./meowse-linux-x86_64            # 啟動 server 並開瀏覽器
./meowse-linux-x86_64 doctor     # 先檢查 Pi / 模型 / 資料目錄

# Windows（免安裝，雙擊或在終端執行）
meowse-windows-x86_64.exe
meowse-windows-x86_64.exe doctor
```

啟動後會印出帶隨機 token 的 localhost URL（`http://127.0.0.1:7788/?token=...`）並自動開瀏覽器。只綁 localhost，不對外網開放。

找不到 Pi 時不會靜默降級：UI 會紅色橫幅顯示原因與修法，並進入明確標示的 DEMO 模式（echo agent，非真 agent）讓你先體驗 UI。

### CLI

| 指令 | 說明 |
|---|---|
| `meowse [--port N] [--no-open] [--demo] [--no-supervisor]` | 啟動 server + 開瀏覽器（預設 supervisor watchdog 崩潰自動重啟，`--no-supervisor` 關閉） |
| `meowse status [--json]` | 服務狀態聚合（狀態列 headline/核准/子代理/對話/排程/更新/supervisor；連不上誠實顯示離線） |
| `meowse stop` / `meowse restart` | 請求服務停止（不重啟）/重啟（supervisor 帶起，更新後自動回退保護） |
| `meowse doctor` | 檢查 Pi 路徑/版本/可用模型/路由結果/資料目錄/埠/extension/supervisor/更新狀態 |
| `meowse ask "問題" [--deep\|--fast]` | 一次性 prompt，輸出到終端 |
| `meowse export [路徑]` / `meowse import <路徑>` | 備份匯出/還原（含記憶、目標、排程、對話） |
| `meowse install-extension` | 安裝核准閘門（bash/PowerShell/cmd）＋MCP＋瀏覽器＋排程/記憶/目標/追蹤/子代理/Feed/Ideas＋結構化卡片（`card_list`/`card_agenda`/`card_options`）＋文件產出（`document_create`）extension 到 `~/.pi/agent/extensions/` |
| `meowse update [--check]` | 檢查 GitHub 最新版；無 `--check` 時下載+校驗 checksum+備份替換，服務執行中自動請求重啟（新版崩潰自動回退） |
| `meowse browser status` / `open <url> [--headless]` / `extract` / `screenshot` / `close` | 本機瀏覽器自動化（CDP 直連 Chrome/Edge，獨立 profile） |
| `meowse mcp list` / `test <name>` / `tools <name>` / `call <name> <tool> '<json>'` | 公司內 MCP 管理與呼叫（遵守 allow/ask/deny 權限） |
| `meowse --version` | 版本 |

環境變數：`MEOWSE_HOME`（資料目錄）、`MEOWSE_PI`（pi 完整路徑）、`MEOWSE_PORT`、`MEOWSE_TOKEN`、`MEOWSE_DEMO=1`、`MEOWSE_BROWSER`（Chrome/Edge 執行檔路徑）。

## 模型設定（Opus 5.5 / Sonnet 5.5）

Meowse 不發明 provider model ID。啟動時用 Pi RPC `get_available_models` 讀你 Pi 現有設定（LiteLLM / 既有 provider）的模型清單，再依 pattern 模糊匹配：

- **deep**（複雜/長任務）：pattern 預設 `opus 5.5`
- **fast/standard**（一般任務）：pattern 預設 `sonnet 5.5`

匹配規則：id/name 正規化後比對家族名與版本號（`5.5`/`5-5` 都算命中）；只有舊版時選同家族最新可得並在 UI 標示「部分命中」；完全沒命中時 fallback 清單第一個並誠實標示。pattern 可在設定頁改。

路由：`auto` 依複雜度自動選（長輸入、架構/重構/分析等關鍵字、多步驟 → deep；其餘 fast），也可手動覆寫 deep/fast；thinking level 可調（off/minimal/low/medium/high/xhigh/max，依模型支援）。每次路由都記錄理由，在設定頁「用量與路由」可查。

## 資料目錄

- Linux：`~/.meowse`；Windows：`%APPDATA%\Meowse`（`MEOWSE_HOME` 可覆寫）
- `data.json`＋`data.journal.jsonl`：對話/目標/排程/Feed/Ideas/Inbox/子代理/用量/核准歷史/Always allow/claims；寫入 append journal、定期 compact 快照（快照可能落後 journal，讀取一律快照＋journal 重播精確讀取）
- `SOUL.md` / `USER.md` / `MEMORY.md` / `AGENTS.md` + `memory/`（每日筆記、people/、groups/）：啟動 session 時以 `--append-system-prompt` 注入；UI 可看/編輯/搜尋
- `workspace/spaces/`、`workspace/library/`：agent 交付物（HTML/Markdown/檔案），UI 內預覽/下載；space 資料層在 `workspace/spaces/<stem>.space/`（space.json manifest＋data.db）
- `workspace/databases/`：使用者本地 SQLite 資料庫（*.db，Library > Databases 管理，含在備份內）
- `skills/`：內建 5 個 skill 範本（晨報、週報、檔案整理、網頁研究、記憶整理），可自行修改/新增；`skills-state.json` 存啟停狀態（停用不注入 system prompt）
- `update.json`：更新設定（啟用/模式三檔/repo/apiBase/上次檢查/已下載/上次套用）；`updates/`：已下載暫存更新包；`update-pending.json`：已套用待版本確認（崩潰回退依據）；`workspace/library/documents/`：document_create 產出文件
- `supervisor.json`：supervisor 狀態（重啟/崩潰次數、上次崩潰原因）；`service-events.jsonl`：supervisor→服務事件佇列（消費後進 Activity/Inbox）；`stop-request.json`/`restart-request.json`：CLI stop/restart 請求檔
- `mcp.json`：公司內 MCP server 設定（密鑰以 `$VAR` 引用，不進匯出備份；見 [docs/mcp.zh-TW.md](docs/mcp.zh-TW.md)）
- `browser.json`：per-site 權限/evaluate/headless/attach 設定；`browser-profile/`：瀏覽器獨立 profile（登入狀態只存這裡，不進匯出備份）；`browser-activity.jsonl`：瀏覽器動作紀錄
- `pi-sessions/`：Pi session 檔

## 功能對照表

| Muse killer feature | Meowse 對應 | 狀態 |
|---|---|---|
| Chat-first 串流對話 | SSE 串流渲染、steer 插話、follow-up 佇列、abort 停止、重新產生、長輸入摺疊、對話持久化、多 side chats（新增/改名/封存/搜尋）、圖片貼上/拖放（Pi prompt images）、檔案附件 | ✅ 已實作，fake-pi + DEMO 驗證 |
| 結果優先 Steps | 工具步驟摺疊成「已完成 N 個步驟」、展開看細節；extension UI dialog 與 agent 選項 chips 跳「🙋 需要你幫忙」卡 | ✅ 已實作，confirm 往返驗證 |
| 記憶 | SOUL/USER/MEMORY/AGENTS + memory/ 每日筆記 + people/groups，注入 system prompt；UI 編輯/搜尋（標來源檔與行號）；agent 依規則自行更新 | ✅ 已實作 |
| 目標與追蹤 | Goals CRUD + 進度日誌 + 完成/重開；對話一鍵建追蹤 | ✅ 已實作 |
| 排程與主動 | 內建 scheduler（once/interval/簡易 cron 5 欄）、背景跑 prompt、結果進 Feed/Inbox + UI 通知；範本：每日晨報、早/午/晚巡視、每週回顧、記憶整理（一鍵啟用）；持久化、錯過標示 missed | ✅ 已實作（cron/interval 計算有單元測試；長時間運行未驗證） |
| 子代理 | 背景 spawn 獨立 Pi session、平行執行、狀態板、結果回主對話 + Inbox | ✅ 已實作，fake-pi 驗證路徑 |
| Spaces/成果庫 | workspace/spaces + library，UI 列表/iframe sandbox 預覽/下載 | ✅ 已實作 |
| Feed 與 Ideas | Feed 單位手動/排程產生；Ideas 執行（變子代理任務）/略過 | ✅ 已實作 |
| Skills／公司內 MCP | 掃描 Pi skills 目錄 + `~/.meowse/skills` 列表、9 個內建範本；MCP 真連公司內網／本機 server（stdio＋streamable HTTP、tools/list+call、allow/ask/deny 權限、背景開關、UI 管理＋範本＋試呼叫、CLI＋doctor） | ✅ v0.3 公司內 MCP 真連；外部雲端 connectors／OAuth 目錄刻意不做；HTTPS（OS TLS）與 resources/prompts 已支援；mTLS/OAuth/sampling 已於 v0.12 支援，見 docs/mcp.zh-TW.md |
| 本機瀏覽器 | CDP 直連 Chrome/Edge（手寫 WebSocket、獨立 profile、headed 接管、per-site allow/ask/deny、password/結帳停下跳卡、evaluate 擋 cookie/storage、上傳核准、下載進 Library、UI 分頁＋CLI＋doctor） | ✅ v0.4 headless Chrome 真測 E2E；無 CAPTCHA 代解/雲端同步，見 docs/browser.zh-TW.md |
| 核准與安全 | Pi extension 攔截危險 bash/PowerShell/cmd/敏感寫檔；核准歷史 append-only 可查、Always allow 範圍授權可撤銷 → extension UI confirm 核准卡；localhost + 隨機 token；密鑰欄位遮罩、不進記憶/日誌 | ⚠️ extension 已附、核准卡流程 fake-pi 驗證；真 Pi 上 extension 攔截未實機驗證 |
| 成本與 token | Pi usage 累計每對話/每日 token 與成本（無 cost 欄位標示未知）、context 用量條、compact 按鈕、路由紀錄；步驟摺疊 masking | ✅ 已實作 |
| 語音 | Web Speech API STT 輸入 + TTS 朗讀，不支援時隱藏/標示 | ⚠️ 已實作，依瀏覽器支援，未實機驗證 |
| Onboarding/Doctor | 首次精靈（偵測 Pi、模型、選 pattern）；`meowse doctor`；找不到 Pi 明確橫幅 + 修法 + 標示清楚的 DEMO | ✅ 已實作並實測 |
| CLI / 匯出備份 | serve/doctor/ask/export/import/install-extension；備份含記憶/目標/排程/對話，import 前自動備份現況 | ✅ 已實作並實測 |
| 雲端專屬能力（Meta 帳號 connectors、手機 app、雲端 VM、Feed 演算法、裝置配對） | 本地 clone 做不到：替代方案是本機瀏覽器 UI + Pi 工具 + 自接 MCP/extension；Feed 為排程/手動產生，無演算法推薦 | ❌ 誠實標示，不假裝一模一樣 |

## 架構

```
瀏覽器 UI（內嵌單檔 HTML/CSS/JS，無 CDN）
   │  HTTP + SSE（127.0.0.1 + token）
Meowse（Rust 單一執行檔，僅 serde/serde_json 依賴，手寫 HTTP server）
   ├─ 對話 session 管理、模型路由、記憶注入、排程器、子代理
   ├─ data.json 快照＋data.journal.jsonl（append-only）+ 記憶 Markdown 檔 + workspace/ + OS SQLite（dlopen，databases/ 與 space data.db）
   │  JSONL over stdin/stdout（LF 分隔，U+2028 不誤切）
Pi Coding Agent（pi --mode rpc）
   └─ 模型（你的 LiteLLM/provider：Opus 5.5 deep / Sonnet 5.5 fast）、工具、skills、extensions
```

依賴策略：只用 `serde` + `serde_json`，其餘 std（手寫 HTTP/SSE、thread-per-connection、journal 資料層）；SQLite 用 OS 內建函式庫 dlopen（不新增 crate、不硬連結），利於 Windows 交叉編譯與公司離線環境。時區以固定偏移計算（預設 UTC+8，設定頁可改），不依賴系統 tz 資料庫。

## 從原始碼建置

```bash
cargo build --release            # Linux
cargo test                       # 單元 + 整合測試（含 fake-pi）
rustup target add x86_64-pc-windows-gnu
cargo build --release --target x86_64-pc-windows-gnu   # 需 mingw-w64 linker
```

附 GitHub Actions workflow（`.github/workflows/build.yml`）：push tag `v*` 時在 CI 產出 Linux binary + Windows exe。

沒有 Pi 也能測：`tools/fake-pi.py` 是 Pi RPC 模擬器（串流/tool 事件/confirm 核准/U+2028 framing），`MEOWSE_PI=/path/to/fake-pi-wrapper meowse` 即可跑完整流程。

## 誠實未驗證清單（v0.7.0）

v0.7.0 已驗證（本機）：`cargo test` 全過 62 項（單元 43＋browser_e2e 1＋integration 4＋v06 3＋v07 工具二波/信任修復 3＋v07c UI 整合/桌面鉤子/語音/bridge/備份 6＋secret_scan 2，掃 38 個文字檔零命中）；UI JS 語法 node --check；headless Chrome 截圖目視（目標/追蹤/子代理卡）。未驗證：真 Pi 工具二波呼叫、Windows 實機（匣/通知/快捷鍵/autostart）、Linux 真桌面環境匣與通知、真麥克風錄音、長巡邏多日運行。

## 誠實未驗證清單（v0.6.0）

v0.6.0 已驗證（本機）：`cargo test` 全過（新增 TF-IDF 排序/cap、forget 刪 Goals＋擴掃驗證、proactive gate/免打擾/mute/頻率上限、seed 不復活、注入配額保尾段＋INDEX、萃取去重、安靜回顧到期、巡邏 diff 單元測試；agent 工具 CRUD＋記憶工具 E2E、fake-pi 工具呼叫路徑、巡邏無變化不通知/有變化通知、ideas 產卡＋去重失敗誠實、失敗重試 attempt=2、once 遲到補跑、session 記憶刷新、徽章渲染整合測試）；headless Chrome 截圖目視。未驗證：真 Pi 工具呼叫（extension 在真 Pi 載入）、Windows 實機、長巡邏（多日運行）。

## 誠實未驗證清單（v0.5.0）

v0.4.0 已驗證（本機 headless Chrome for Testing 真測）：CDP 啟動→開本機測試頁→extract（元素/敏感欄位/console）→click→type→select/scroll/key→screenshot PNG 存 Library→password 觸發接管卡→per-site ask/deny 擋下與允許這次→evaluate 擋 cookie/off→結帳頁 click 停下→下載進 Library→分頁開/關→停止；WebSocket frame 編解碼（masking/fragmentation/ping-pong）、權限判定、password 偵測單元測試；`cargo test` 全過。未驗證：Windows Edge 實機、真 Pi extension、公司內網網站、真實登入接管流程（headed 視窗互動）。

v0.1.0 已完成並驗證（本機）：Linux release build、Windows 交叉編譯出 exe（PE32+）、`cargo test` 全過（framing U+2028、模型匹配、cron、記憶搜尋、HTTP API、fake-pi 串流+tool+confirm 往返）、DEMO 模式與 fake-pi 模式 HTTP/SSE E2E、doctor/ask/export CLI。

v0.2.0 已驗證（本機）：`cargo test` 全過（新增反應 toggle、跨對話搜尋、身分驗證、首頁概覽、草稿、Feed 背景產生、Inbox 全部標已讀、Doctor 的單元＋整合測試）、UI JS 語法與 markdown 渲染器（XSS 轉義／表格／程式碼複製鈕）node 實測、DEMO 模式 curl 實測主要新 API。未驗證：瀏覽器實機視覺（桌面／手機版面、主題、抽屜、語音）需在真實瀏覽器目視確認；真 Pi 整合與 Windows 實機同 v0.1 清單。

已實作未實機驗證：
- 真 Pi 整合（開發環境沒有 Pi；RPC 協定依官方文件實作，fake-pi 驗證了協定路徑，但真 Pi 的事件細節、provider 模型清單、`--append-system-prompt` 行為需在你的環境跑 `meowse doctor` 確認）
- Windows 實機執行（exe 已交叉編譯產出，未在 Windows 上跑過；pi.cmd 路徑搜尋、%APPDATA% 資料目錄為程式碼邏輯）
- 核准閘門 extension 在真 Pi 上的攔截（`meowse install-extension` 後請先用 `rm -rf /tmp/test` 類指令驗證會跳卡）
- 語音 STT/TTS（依瀏覽器）、排程長時間運行、圖片附件送真模型

未做（含原因）：
- 外部雲端 connectors／OAuth 目錄：刻意不做，MCP 只連公司內網／本機（v0.3 已真連，見上）
- MCP 自訂 CRL 檔（crlFile）/OCSP stapling 強制：未支援明確報錯；mTLS/系統吊銷檢查/OAuth/sampling/roots/elicitation 已於 v0.12 支援
- 手機 app / 雲端同步 / Meta 帳號整合：本地架構做不到，見對照表
- Linux binary 為 glibc 動態連結（需相對新的 glibc）；musl 靜態版可由 CI 或 `cargo build --target x86_64-unknown-linux-musl` 產出

## 安全須知

- 只綁 `127.0.0.1` + 隨機 token；不要把 port 轉發到外網。
- agent 能操作本機檔案與指令，核准閘門 extension 強烈建議安裝（`meowse install-extension`）。
- 密鑰不要寫進記憶檔；設定頁的密鑰欄位會遮罩顯示。
