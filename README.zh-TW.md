# Meowse（喵斯）v0.24.14

> 本檔是詳細文件（逐版紀錄／功能對照／架構）。GitHub 首頁與快速上手見 [README.md](README.md)，使用者版更新重點見 [CHANGELOG.md](CHANGELOG.md)。

**企業內網 AI 助理：跑在你自己電腦上的個人助理，資料不出公司、模型可換、好用的範本可以分享給同事。**

Meowse 是 Rust + [Pi Coding Agent](https://pi.docs-zh.com/en/docs/latest/rpc) 打造的單一執行檔（Linux + Windows、免安裝、local-first）。底層 agent 是 Pi 正式 RPC 模式（`pi --mode rpc`，JSONL over stdin/stdout）：Meowse 負責 UI、記憶、目標、排程、子代理、成果庫、核准卡與模型路由；模型推理與工具執行由 Pi 負責。名字 = Muse + meow。

- **本地優先、資料不出公司**：對話、記憶、檔案與資料庫預設只存本機資料目錄；對外連線只有你設定開啟的項目（Pi 模型 provider、公司內 MCP、你開啟的瀏覽器頁面、更新檢查、ntfy／Telegram、助理連線對方等）。公司內網、離線環境也能用。
- **模型可換**：讀你 Pi 既有設定（例如公司 LiteLLM）的模型清單做 deep/fast 路由，不發明 provider model ID；換 provider 或模型，記憶、目標與排程都在。
- **範本分享**：Space／Bot／排程／公司內連接器可打包分享，包內不含認證與個人資料，匯出前掃描攔截密鑰，對方匯入先預覽、填自己的認證熱載入生效。
- **結果優先**：處理中只顯示簡潔狀態，完成直接給結果；只有需要你決策／核准時才跳「🙋 需要你幫忙」卡。

> **誠實限制**：無雲端 relay，助理連線為本地直連（同區網／VPN 或可達位址），對方離線或不可達時送不到；電腦關機排程不跑，開機後依規則補跑並提示；無平台推播與多裝置雲端同步（區網 PWA／ntfy／Telegram 為本地替代）。未實機驗證清單見文末。

## 同事試用包

- [docs/pilot-quickstart.zh-TW.md](docs/pilot-quickstart.zh-TW.md) — 一頁安裝說明 v0.24.14（取得、第一次啟動、連線互加、資料自動 migration、卡點排解）
- [docs/pilot-tasks.zh-TW.md](docs/pilot-tasks.zh-TW.md) — 15 分鐘任務卡（含催進度與連線互加）
- [docs/pilot-feedback.zh-TW.md](docs/pilot-feedback.zh-TW.md) — 試用回饋表（含 A/B 對照量測）
- [docs/pilot-host-guide.zh-TW.md](docs/pilot-host-guide.zh-TW.md) — 主持人手冊（發放前檢查、招募、兩週 A/B 陪跑、彙整）

> 與 Muse 的體驗對齊程度、差異與誠實取捨，見 [docs/ui-parity.zh-TW.md](docs/ui-parity.zh-TW.md) 與 [docs/parity.zh-TW.md](docs/parity.zh-TW.md)。公司內 MCP 設定與權限模型見 [docs/mcp.zh-TW.md](docs/mcp.zh-TW.md)；本機瀏覽器自動化見 [docs/browser.zh-TW.md](docs/browser.zh-TW.md)；分享與範本見 [docs/sharing-templates.zh-TW.md](docs/sharing-templates.zh-TW.md)。

## v0.24.14 主動提醒對話＋一鍵選項

- **三類來源 deterministic 產生**（`src/store/reminders.rs`，不外傳、不假裝 LLM 理解）：到期（追蹤逾期/24h 內到期、一次性排程 24h 內執行）、未結案（目標 7 天無進度、無期限追蹤放 7 天）、承諾/追蹤（聊天與 `MEMORY.md`/`memory/` 規則萃取「提醒我/不要忘記/- [ ] 待辦/我會提醒」句式，聊天需沉澱 4h、60 天內）。提醒進主對話附既有 options 選項卡＋Inbox，說明為什麼提醒與來源；敏感內容（健康/財務關鍵字）開頭中性、Inbox 標題不洩漏細節。
- **選項真的改狀態**：現在處理才喚醒 agent（prompt 明示分享/對外/不可逆先問）；稍後再提醒延後 1 天；結案關提醒且到期追蹤同步標完成（目標不擅自標完成）；不要再提醒這類關閉該類開關。沉默不當同意：逾時不自動執行、不升級催促，冷卻後最多同措辭再提醒一次（舊卡停用）。
- **防打擾與設定**：每日上限預設 3、每類上限可設定（預設自動為其半）、冷卻預設 24h、免打擾時段不自動送、scheduler 每小時最多掃一次、匣暫停主動/主動總開關/一鍵全關都擋。設定＞一般新增主動提醒卡（開關/上限/冷卻/逐類/現在檢查一次，`GET /api/reminders`、`POST /api/reminders/run`）。狀態持久化（`Db.reminders` journal field）、舊資料補預設。詳見 docs/proactive-reminders.zh-TW.md。
- 檢查：`tests/v2414_proactive_reminders.rs`（9 測）納入 fast 閘門。升級注意：重跑 `meowse install-extension` 並重開 Pi session（extension 版本同步為 0.24.14）。Windows 真機、真 Pi 喚醒續作、手機觸控待驗。

## v0.24.13 vault 自動解鎖詢問修復（合併 v0.24.12 Network 強化）

- **合併版**：包含下方 v0.24.12 全部 Network 連線強化與 vault 修復，升級只需裝這一版。
- **vault 自動解鎖**：根因是自動解鎖預設關、首次解鎖後從不詢問、設定頁看不到狀態。現在首次建立/解鎖成功後主動詢問「記住這台裝置」，同意後由 Windows DPAPI（綁目前使用者）或 Linux OS keychain 保管、更新重開免重輸主密碼；選取消不再主動問。新增 `vault-autounlock.json` 狀態檔（不含主密碼）；設定＞資料顯示狀態（已啟用/未啟用/上次失敗原因/後端不可用原因與下一步）與啟用/停用鈕；改主密碼同步刷新保存條目；啟動失敗白話原因不再安靜吞掉。詳見 docs/vault-autounlock.zh-TW.md。
- 檢查：`tests/vault_autounlock.rs`（7 測）與 `tests/v2412_network.rs` 均納入 fast 閘門。升級注意：重跑 `meowse install-extension` 並重開 Pi session（extension 版本同步為 0.24.13）。Windows DPAPI／Linux keychain 真機待驗。

## v0.24.12 Network 連線強化＋自動處理＋自主協作＋Azure PR 委派

- **根因與修法**：hello/message 本來就走主 server port，但引導範例誤寫區網裝置 TLS port 7789（預設關、自簽）、位址全手填無檢查。改為內網 http 同一個 port、自動偵測區網 IP＋實際主 port、誤填 7789/https 自動修正告知；一鍵邀請整段文字貼上即配對（舊邀請 7789 自動試主 port）；配對前健康檢查不消耗邀請碼；失敗白話診斷分類（dns/refused/timeout/unreachable/tls/邀請失效/封鎖/簽章/版本）＋自我檢測與可複製資訊。
- **presence**：背景探測（線上 60 秒複查、離線退避 15 秒→300 秒上限）、備援位址自動切換、狀態 SSE 推送與狀態列常駐；離線送訊誠實失敗。備援位址過濾（http＋私有 IP＋同 port）防自動探測被導向第三方。
- **自動處理等級**：ask/coordination/auto（舊 work 視同 auto）＋ autoScope（主題、分享種類、每日協作上限）；敏感分類閘門在 UI/agent/分享三路徑一致；自動回覆只用授權本機資料、auto-reply kind 防迴圈、每小時上限、autoLog 紀錄與待辦撤銷。
- **自主協作**：collab-turn 結構化提案協定，輪次/成本/每日上限、重複 hash 截斷、逾時掃描、喊停、重要決策 pendingChoice 選項卡；決策引擎為規則＋本機資料（非自由 LLM 對話，誠實標示）。
- **Azure PR 委派**：跨助理請求→對方自動 review（自己的 PAT 引用）→證據卡→主人 decide 才 vote/comment→狀態回傳；提醒頻率上限、任一方取消。Azure REST 沿用 api-version=7.1 與 Basic :PAT 慣例，真公司環境待驗。
- 檢查：`tests/v2412_network.rs`（9 組雙實例＋假 Azure）納入 fast 閘門；場景文件 docs/cross-assistant-scenarios.zh-TW.md。升級注意：重跑 install-extension 並重開 Pi session（extension 版本同步為 0.24.12）。

## v0.24.11 主對話選單簡化＋送出未確認卡修復＋Space sandbox 儲存降級（合併版）

- **合併版**：一次包含 v0.24.9（Markdown fetch）、v0.24.10（改名即時生效）與本版三項，升級只需裝這一版。
- **主對話 menu**：`chatMenuItems()` 純函式，主對話只回「重新命名」，不顯示釘選/設為主對話/封存/刪除，清單釘選圖示也不顯示在主對話；side chat 完整項目不變。檢查：`tests/main_chat_menu.rs`（node 真跑）納入 fast 閘門。
- **pending-send 修復**：根因是樂觀訊息沒帶 `clientId`，`pendingSendState()` 當下判定認不出已在對話而誤跳「上次送出未確認」殘卡（Library 討論送出最容易中）。修法：樂觀訊息帶 `clientId:tmpId`；`clearPendingSend(clientMsgId)` 只清自己那筆（成功/HTTP 明確拒絕才清、斷線保留、切對話不誤清他人 pending）。檢查：`tests/v249_pending_send_resume.rs` 納入 fast 閘門。
- **Space sandbox storage**：六範本共用 `meowse-storage-core`（probe＋try/catch）：bridge 持久化與獨立 localStorage 模式不變，sandbox 無 bridge 時記憶體模式＋白話提示，不再丟 SecurityError；allow-same-origin 維持關閉，全域稽核見 docs/sandbox-same-origin-audit.zh-TW.md。檢查：`tests/v2411_space_sandbox_storage.rs` 納入 fast 閘門。
- **升級注意**：重跑 `meowse install-extension` 並重開 Pi session（extension 版本同步為 0.24.11，行為不變）。真瀏覽器目視與 Windows 真機待驗。

## v0.24.10 改名/個性/頭像即時生效（免重新整理、免重啟）

- **根因**：前端只在載入時抓一次身分、設定頁沒有改名欄位（狀態面板「改名字」只預填對話、agent 又沒有改名工具）；後端改身分不推 SSE（設定同步匯入推的 config 事件前端沒接）；Pi session 簽名不含名字/emoji/個性，進行中對話一直用舊 system prompt，只能重啟；IDENTITY.md 與 config 名字不一致；Bot 包沒排程時人設默默不套用。
- **修法**：`broadcast_identity()` 單一推播入口（/api/identity、/api/config 身分欄位、avatar、agent avatar 直接套用、範本/同步匯入全走它）；前端 `applyIdentity()` 一次更新標題列/分頁標題/輸入框提示/歡迎語/狀態/設定/對話所有名字與頭像，SSE 接 identity+config 事件跨分頁同步；設定＞一般新增名字/emoji/個性欄位、狀態面板直接跳輸入框改名；`session_signature()` 納入身分+本地核准 env+時區，進行中對話下一則訊息自動以新 prompt 重啟 session 並重放上下文（正在跑的那輪不中斷）；IDENTITY.md 三行同步；無排程範本也套用人設。仍需重啟：bindAddr/系統匣/全域快捷鍵（介面已標示）；MCP 清單不在簽名內（工具經 meowse_mcp_list 即時查）。
- **檢查**：`tests/v2410_identity_live.rs` 納入 fast 閘門（真 API+真 SSE 四路徑推播、IDENTITY.md 同步、簽名守衛、applyIdentity node 真跑、接線守衛）。真瀏覽器目視與 Windows 真機待驗，詳見 docs/identity-live.zh-TW.md。
- **升級注意**：重跑 `meowse install-extension` 並重開 Pi session（extension 版本同步為 0.24.10，行為不變）。

## v0.24.9 Markdown 預覽 fetch 修復（sandbox opaque origin）

- **根因**：v0.24.8 新分頁 MD 殼在 CSP `sandbox allow-scripts`（opaque origin、無 allow-same-origin）下 `fetch(location.pathname+'?raw=1')` 抓原文、並外部載入 renderer；opaque origin fetch 為跨源請求且回應無 CORS 標頭，被擋成 `TypeError: Failed to fetch`。
- **修法（不加 allow-same-origin）**：殼改自包含——伺服器端內嵌 renderer（同一份 `15-library-preview.js`）與 MD 原文（JSON 字串跳脫 `</`、`<!--`、U+2028/29，原文不可突破 script 區塊），零 fetch、零外部 script；CSP 收緊 `script-src 'unsafe-inline'`、`connect-src 'none'`。Library 內預覽維持懶載入 renderer（主頁面同源、無此問題），主頁面首載不變。渲染失敗白話訊息＋下一步（原始碼檢視／`?raw=1`）。
- **HTML/Space 同類掃描**：Library 新分頁 HTML 的 CSP `connect-src` 改為只放行該受限連結目錄 path 前綴（http/https 同 Host、Host 不合法 fail closed 回 `'none'`），preview 範圍內靜態資源回應加 `Access-Control-Allow-Origin: *`，故 wiki 內 `fetch('data.json')` 可讀；fetch API/外網仍被 CSP 擋，API 不給 ACAO 且需主 token，同目錄 HTML/MD/txt 與穿越仍拒絕。Space 相對靜態 fetch 因 ACAO 同樣可讀（CSP 維持 sandbox allow-scripts）。自訂 header fetch 需 preflight、未支援（誠實降級）。
- **檢查**：`tests/v249_library_preview_fetch.rs` 納入 fast 閘門（殼零 fetch/內嵌跳脫/CSP、node 真跑殼 boot 且 fetch 被呼叫即爆、HTML connect-src path 限定＋ACAO 範圍、Space 相對 fetch）。真瀏覽器目視與 Windows 真機待驗。
- **升級注意**：重跑 `meowse install-extension` 並重開 Pi session（extension 版本同步為 0.24.9，行為不變）。

## v0.24.8 Library HTML/Markdown 預覽（沙箱渲染＋相對資源＋Mermaid）

- **根因**：Library 只把 `workspace/spaces/` 的 HTML 當 Space 渲染，其餘 HTML（含 wiki 匯出檔）落入純文字預覽顯示原始碼；「開啟」連結為單檔 `/api/spaces/file?path=...&ftoken=...`，相對圖片解析成不存在的 `/api/spaces/images/...` 且無授權，故圖片全破。
- **HTML 沙箱預覽**：非 Space HTML 改 `sandbox=""` iframe（不執行 script、opaque origin 拿不到 API/token/localStorage）；新分頁走目錄範圍受限連結 `/api/spaces/preview/<ftoken>/<rel>`（5 分鐘、主 token 不進 URL），相對圖片/CSS/JS/字型/影音以頁面目錄解析；CSP `sandbox allow-scripts`＋資源收緊（`connect-src 'none'`、object/frame/base/form 全擋）。受限連結只放行入口目錄子樹內的靜態資源副檔名，同目錄其他 HTML/MD/文字檔與穿越一律拒絕；Space HTML 維持既有 allow-scripts＋bridge。
- **外部圖片 click-to-load**：HTML 的 http(s) `src`/`poster` 改標點擊才載入、外部 srcset 停用、meta refresh 移除；Markdown 外部圖片同規則、相對圖片同目錄機制、raw HTML escape、`javascript:` 連結擋下。原始碼切換與編輯儲存路徑不變。
- **Markdown＋Mermaid**：`.md`/`.markdown` 渲染預覽（標題/清單/表格/程式碼/連結/圖片）；mermaid 官方函式庫約 2.5MB 且硬規則不新增外部依賴、內網無 CDN，改自製精簡子集渲染器（flowchart/graph、sequenceDiagram、stateDiagram 基本形；其他圖型誠實降級原始碼），`assets/js/15-library-preview.js` 約 13.8KB 以 `/assets/library-preview.js` 懶載入、不進主頁面首載（INDEX gzip 約 +0.9KB）。標籤 escape、click 指令忽略（strict 方向）。新分頁開啟 MD 回渲染殼、`?raw=1` 看原文。詳見 [docs/library-html-preview.zh-TW.md](docs/library-html-preview.zh-TW.md)。
- **檢查**：`tests/v248_library_preview.rs` 納入 fast 閘門（真 App 相對資源/穿越/CSP/外部改寫、node 真跑 renderer、前端接線守衛）。真瀏覽器目視與 Windows 真機待驗。
- **升級注意**：重跑 `meowse install-extension` 並重開 Pi session（extension 版本同步為 0.24.8，行為不變）。

## v0.24.7 長對話捲動最佳化（回到底部＋串流跟隨）

- **回到底部浮動按鈕**：上捲離開底部超過門檻（240px）時，訊息區下方置中出現「↓ 回到最新」（absolute 浮動在捲動區外、不擋 composer、手機可用）；近距離（≤1.5 個畫面高）平滑捲、遠距離直接跳，`prefers-reduced-motion` 時直接跳；回到底部後消失。
- **送出／串流自動跟隨**：送出即恢復跟隨並捲到最新，串流輸出跟著捲（串流繪製已 rAF 節流，跟隨同步捲到底不抖動）；新訊息／核准卡／錯誤卡同樣分流。
- **上捲暫停、不搶捲動**：滾輪上捲、觸控下拉、PageUp／Home／↑、拖捲軸都立即暫停跟隨，串流繼續但畫面停住；按鈕提示「↓ 新回覆」或「↓ N 則新訊息」，點了跳最新並恢復跟隨；自己捲回底部附近（80px 內、向下）自動恢復。程式化捲動（跟隨／還原／載入更早）有守衛不誤判為使用者上捲，平滑跳底途中接管會停在原地。
- **開關**：設定＞一般＞外觀「自動跟隨最新訊息」（`config.autoScrollFollow`，預設開、舊資料缺欄位補開、設定同步包 appearance 段一併帶）；關閉後送出／串流不自動捲，按鈕與新訊息提示仍在、手動跳仍可用。
- **連續性不退化**：切換對話還原上次位置或貼底（捲動位置新增落 localStorage，重新整理也還原），未讀分隔線不變；視窗／輸入框高度變化與圖片載入增高時跟隨中保持貼底。
- **檢查**：`tests/v247_scroll_follow.rs` 納入 fast 閘門——純邏輯狀態機 `makeScrollFollow` 自 `assets/js/04-chat.js` 抽出用 node 真跑 9 情境（上捲出現按鈕／送出跟隨／串流跟隨／上捲暫停／回底部恢復／新訊息計數／開關關閉／切換還原／停止清提示），DOM 接線原始碼守衛，設定開關真 App API 驗證預設與持久化。真瀏覽器手感（手機觸控／Windows）待實機目視驗證。詳見 [docs/scroll-follow.zh-TW.md](docs/scroll-follow.zh-TW.md)。
- **升級注意**：重跑 `meowse install-extension` 並重開 Pi session（extension 版本同步為 0.24.7，行為不變）。

## v0.24.6 Windows 命令列太長修復（cmd 8191 上限）

- **根因**：舊版把整段 system prompt（記憶配額上限合計逾 20,000 字元）塞進 `--append-system-prompt <全文>` 命令列參數；Windows 上 pi.cmd 經 cmd.exe 啟動，cmd 命令列上限 8191 字元，超限 Pi 啟動即被擋下結束，寫 stdin 變 pipe closed（os error 232）。
- **修復**：啟動前估算完整命令列長度（含 cmd 包裝），自設保守上限 7000 字元；超限改把 prompt 寫入 `pi-sessions/meowse-system-prompt-*.md` 暫存檔、命令列只傳路徑（Pi 的 --append-system-prompt 支援傳檔案路徑讀內容），內容完整不截斷、session 結束刪檔。啟動即結束會撈 stderr 尾巴白話報錯，inline 失敗自動降級檔案傳遞重試一次；pipe closed（232/BrokenPipe）優雅處理附可能原因與下一步。MCP stdio 啟動命令列同樣守門。詳見 [docs/cmd-line-limit.zh-TW.md](docs/cmd-line-limit.zh-TW.md)。
- **檢查**：`tests/v246_cmd_line_limit.rs` 納入 fast 閘門（9k/40k 字元 prompt 改走檔案、真 spawn 逐字完整傳遞、早期退出重試上限、pipe closed 白話）。Windows 真機與公司 Pi 版本的檔案路徑支援待實機驗證。
- **升級注意**：重跑 `meowse install-extension` 並重開 Pi session（extension 版本同步為 0.24.6，行為不變）。

## v0.24.5 Pi extension 衝突預防規則

- **規則**：提前避免 Meowse extension 與其他既有 Pi extension 衝突——工具名永遠 `meowse_`、不撞 provider 保留名/常見裸名（清單單一來源 `src/v162.rs`）、檔名與全域註冊（command/flag/provider/status/widget/entry）一律 meowse 命名空間、`pi.on` 事件白名單、禁止 monkey-patch、system prompt 段落加 meowse 標記、兩套記憶不要混用。全文見 AGENTS.md 專節，精簡版見 CONTRIBUTING.md。
- **檢查**：`tests/v245_extension_conflict_rules.rs`（含負向案例）納入 fast 閘門；`meowse doctor` 共用同一掃描，會提醒已安裝 extension 的撞名/衝突風險。無自動檢查的規則（handler 不吞事件、升級重跑 install-extension 等）在 AGENTS.md 誠實標明。
- **升級注意**：重跑 `meowse install-extension` 並重開 Pi session；工具名與資料格式不變。公司 Pi + pi-hermes-memory 實際共存待實機驗證。

## v0.24.4 Pi 工具命名空間：與 pi-hermes-memory 共存

- **根因**：Pi extension 共用全域工具表，舊版 Meowse 與 pi-hermes-memory 都註冊裸名 `memory_search`，會撞名/覆蓋且模型分不清兩套記憶。
- **修復**：88 個 Meowse Pi-facing 工具全部改為 `meowse_*`（例如 `meowse_memory_search`、`meowse_schedule_create`、`meowse_browser_open`、`meowse_mcp_list`）；裸名 `memory_search`/`memory_add`/`memory_replace`/`memory_remove`/`session_search` 保留給 Hermes。後端 API 同時接受新名與舊裸名，既有 workflow/skill 直接呼叫 Meowse API 不斷裂；資料格式不變。
- **升級注意**：必須重跑 `meowse install-extension` 並重開 Pi session，否則舊 extension 仍註冊裸名。`meowse doctor` 會掃描未加 `meowse_` 的舊工具並提示更新。詳見 [docs/tool-namespace.zh-TW.md](docs/tool-namespace.zh-TW.md)。

## v0.24.3 更新來源改造：私人 GitLab/Azure、自訂 manifest、預設關閉

- **不再預設連 GitHub 找更新版，尋找更新版預設關閉**。更新來源改由使用者在「設定＞一般＞軟體更新」自己設定：私人 GitLab（releases/tags）、私人 Azure DevOps（tags + repo 內執行檔）、或自訂 manifest URL（內網靜態 JSON）；位址、專案路徑、repo、tag 規則、repo 內執行檔路徑、認證方式（不需認證/環境變數/加密憑證庫條目，只填名稱不填值）都可設定。未設定來源時手動檢查只引導先設定、零連線；每日自動檢查預設關、要另外開啟。
- 舊版更新設定升級自動遷移為「未設定來源 + 自動檢查關閉」，舊 repo/apiBase 不沿用。下載/套用維持確認、SHA256 校驗（來源有提供時）、備份與 supervisor 回退；redirect 跨主機剝除認證。設定說明見 [docs/update-source.zh-TW.md](docs/update-source.zh-TW.md)。誠實未驗證：真私人 GitLab/Azure 公司環境（本機假 server 已驗 API 形狀與認證 header）。
- 升級注意：更新後重跑 `meowse install-extension`（extension 版本同步為 0.24.3）。

## v0.22.4 連線新手引導＋連線場景修復

- **設定＞連線新手引導**：連線是什麼、三步驟互加（同區網/VPN→產生邀請碼→對方貼上接受，步驟鈕直達對應卡片）、連上後互動（對話交代範例句一鍵帶入輸入框不自動送出、直接傳訊、分享先問確認卡）、對方傳來示意（專屬對話標示＋收件匣通知）、連不上檢查清單（同網段/對方開機/0.0.0.0 綁定/防火牆/位址/邀請碼效期/重新連線先刪舊）。空狀態與已連狀態都顯示；範例句在已連時帶對方名字。
- **雙實例場景測試**（tests/v224_network.rs，6 組）：邀請過期/錯碼/格式錯/重複使用/同時競搶、傳訊問答與專屬對話標示、規則先問拒絕與核准、待辦依規則自動建立與否、分享 Space/connector 待匯入預覽匯入、對方離線報錯與換位址重連、重送冪等去重、封鎖/解除、改名傳播、同時互傳、大量訊息完整性、解除後重新互加。報告見 [docs/network-scenarios.zh-TW.md](docs/network-scenarios.zh-TW.md)。
- **抓修**：分享包路由（/api/v20/share/network）補「先問我」閘門，未核准拒絕（UI 確認框後帶 approved）；network 訊息加冪等鍵 msgId，確認卡/直接傳訊重按或回應遺失重試不重複進對方對話、收件匣與待匯入區；payload 附目前名字與可達位址，接收端驗證簽章後更新連線名稱/專屬對話標題，位址僅接受 host 與來源 IP 相同者（防導向第三方）；per-peer 速率上限 20→60/分。舊版 peer 仍可互傳（新欄位忽略），但無去重與跟上效果，建議雙方更新。

## v0.20.1 安全與場景修復

五路掃描（安全/場景/UI/文件/效能）修復批次，六場景模擬見 [docs/scenario-review.zh-TW.md](docs/scenario-review.zh-TW.md)。

- **Network 分享待匯入**：死按鈕修復（kind/名稱顯示、預覽匯入、失敗 toast、匯入後刪除）；簽章 v2 涵蓋 kind/from/ts/nonce（舊版 peer 不相容，雙方需更新）、nonce 重放拒絕、per-peer 速率、hello 限流與欄位驗證；連線資料補進 journal（重啟不遺失）。共享密鑰仍明文存本機 data.json（誠實標示，保護資料目錄）。
- **SSE 路由**：全域事件送所有訂閱者；有界佇列斷慢訂閱；token 輪替只送本機。
- **Token 安全**：Windows 走 BCryptGenRandom，失敗拒絕啟動；agent 改範圍受限短期 token（只准工具閘門端點）。
- **Space/路徑**：HTML/SVG 加 CSP sandbox＋nosniff，開啟走受限連結；路徑穿越（C:/、UNC、symlink）全擋；trash 還原覆寫需確認、purge 限回收桶清單。
- **資料保護**：data.json 損壞備份原檔＋唯讀，絕不空資料覆寫；draft autosave 改 sidecar 小檔（2.1MB 對話只寫 21B），compaction 門檻相對化。
- **匯入安全**：connector 先驗證再寫 vault、權限預設 ask、預設停用；Bot 取消真取消、排程預設停用、avatar 驗證；設定段名統一；Space 匯出截斷明確警告。
- **場景/UI**：onboarding 範本步（可略過）、首頁範本入口、排程簡易時間編輯、排程範本同名後綴、全域搜尋納入 Library、壞 skill 錯誤徽章、手機 Library 工具列兩列、modal focus trap、說明/法務繁中。
- **文件**：權限模型同步 v0.18（本地預設放行、開關可開回、背景 ask/deny 不變），修正舊文件假宣稱。

## v0.20.0 分享與範本

- **連接器分享/匯入**：自己建立的 MCP 連接器可匯出分享包或傳給對方助理；包內不含任何認證（匯出前掃描攔截），對方匯入先預覽權限/連線位址，確認後在 UI 填自己的認證存加密憑證庫（遮罩），熱載入生效不用重啟。
- **Space 範本藝廊**：專案看板（拖曳/篩選/進度）、會議紀錄（決策/待辦萃取）、每日簡報、待辦追蹤、習慣花園、閱讀書架 6 個完整可用範本，含示範資料可一鍵清空；頁面內自訂或對話請 Meowse 改標題/副標/主色；Space 可分享給連線對象（先問規則、對方預覽確認才匯入）或匯出/匯入包。
- **技能熱重載**：改完 SKILL.md 按重新載入（或直接編輯檔案自動偵測），進行中對話下一回合即生效，不用重啟、不用開新對話；載入錯誤直接顯示。
- **Bot 範本**：晨報主編/會議祕書/專案推進者/研究助理預置範本一鍵套用；人設＋技能＋排程打包匯出/匯入，不含密鑰與個人資料，匯入預覽確認、同名不默默覆寫。
- **排程範本**：晨報/週報/會議前提醒/每日收尾/逾期巡視等一鍵套用，可先改時間；會議提醒誠實依追蹤與記憶判斷（無行事曆整合不捏造）。
- **去敏診斷包＋設定同步包**：一鍵診斷包（版本/doctor/最近錯誤，不含密鑰與對話原文）；設定同步包匯出/匯入全部設定不含憑證，逐段預覽勾選。
- 詳見 [docs/sharing-templates.zh-TW.md](docs/sharing-templates.zh-TW.md)。

## v0.19.2 體感改善批次

- **composer 去擁擠**：兩列佈局（輸入框獨佔第一列、附件/模式/聽寫/送出第二列），送出與停止分離（執行中另有停止鈕，送出鈕永遠是送出），空輸入停用送出，模式選單繁中（自動/深入/快速），手機隱藏提示列。
- **樂觀訊息失敗回滾**：送出失敗移除暫時泡泡，還原輸入文字/附件/引用到輸入框，錯誤卡可直接重試。
- **Library**：手機工具列單列橫向捲動不換行、卡片 Tab 聚焦＋Enter/空白開啟、載入骨架與失敗錯誤卡＋重試、詳情操作列手機橫向捲動不溢出。
- **指令面板**：結果分組（導覽/對話/目標/檔案/動作），三路搜尋各自結算，失敗顯示可重試錯誤列不再吞錯。
- **收件匣與徽章**：Chat 徽章改為對話未讀總和；收件匣有獨立入口（左欄/手機更多/頭像徽章），點入直達且區塊置頂，截斷有提示。
- **設定繁中化**：瀏覽器/連接器/資料分頁標題、按鈕、權限選項（允許/先問我/拒絕/關閉）、狀態值全繁中，通知分類與卡片標題去 emoji。
- **首頁收斂**：今日概覽改摺疊摘要列，不佔首屏。
- **主動/記憶提示**：錯過排程在活動面板白話提示（補跑規則＋本地限制）；記憶搜尋顯示命中數/耗時/命中詞，無命中與失敗都有提示與重試。

## v0.19.1 介面殘項修復

- **加密憑證庫有入口了**：「設定＞資料＞加密憑證庫」直接建立/解鎖/管理條目；Telegram 與閒置鎖定文案同步指向此入口（原本是無入口的死碼）。
- **載入失敗不再卡 skeleton**：Feed/Ideas/Goals/設定/狀態面板/瀏覽器失敗時顯示 inline 錯誤卡＋重試。
- **對話框不懸掛**：confirm 與表單對話框按 Esc／點遮罩一律 resolve 為取消；原生 `prompt()` 全數換成 Muse 風格表單對話框（目標進度/Check-in/workflow JSON 等）。
- **切分頁不被慢回應蓋掉**：設定與狀態面板加請求序號守衛；async 按鈕統一防重複送出（進行中停用、第二次點擊擋下）。
- **Goals 手機可用**：次要操作收進「更多」選單，新增上移／下移排序（觸控可用，拖曳保留）。
- **排程表單依類型提示**：cron/interval/once/hook 切換時同步範例與說明；空狀態全站統一規格。
- **設定一般分組＋即時儲存**：進階設定拆成可摺疊分組（桌面/引擎/更新/時區/PWA/ntfy/區網/語音/Telegram/媒體/預算/安全），頂部有分組導覽；開關/選單/欄位變更即時儲存並提示（區網、憑證、更新等動作仍按按鈕套用）。
- **Doctor 結構化**：結果優先白話狀態列（引擎/模型/路由/extension/連接器/瀏覽器/資料庫），原始資料摺疊在「技術細節」；ntfy 說明文案重寫。

## v0.19.0 助理連線＋v0.18 全介面 Muse 對齊

- **結果優先**：移除步驟卡/thinking 呈現，處理中只顯示簡潔活動指示（頭像狀態列＋對話內「處理中…」＋藍點），完成直接給結果；只有「🙋 需要你幫忙」卡才打斷。全介面文案繁中對齊、卡片不再洩漏內部細節。詳見 docs/ui-review-alignment.zh-TW.md。
- **對話式 avatar**：在對話說「把你的頭像戴上墨鏡」即可預覽/套用（本地 SVG 貓，離線可用，也可上傳圖片）；設定＞一般有同等入口。頭像動畫：閒置呼吸眨眼、處理中彈跳、待核准晃動、完成彈一下，尊重 reduced-motion。
- **權限簡化**：本地預設放行不再頻繁跳核准卡（公司離線前提）；設定＞權限只剩「本地危險指令核准」開關（預設關）。瀏覽器憑證頁仍停下交使用者接管。權限控管集中到助理連線分享規則。
- **助理連線（Meowse Network）**：設定＞連線建立一次性邀請碼/接受、分享規則（預設先問我）、封鎖/解除；agent 可傳訊息/提問/傳話/協調/待辦給對方助理，來源標示、請求不自動授權。本地優先直連（同區網/VPN 或可達位址），無雲端 relay，雙方不可達時送不到（誠實限制）。

## v0.17.2 漢堡選單修復

- 左側欄漢堡選單（與附件鈕）點了沒反應：開啟選單的那次 click 冒泡到 document，被「點外面關選單」handler 立刻關掉。showMenu 現在擋下同一次事件派發，漢堡/附件再點一次可關閉（toggle）。
- 手機 drawer 漢堡改可開可關、同步 `aria-expanded`，Esc 可關閉。

## v0.17.1 Library 詳情/預覽版面重新設計

- 選取 item 後整頁切換詳情（不再貼在列表下方）：標題列（返回分類／名稱截斷／類型徽章／位置與上一個下一個／關閉）、主要操作一排可見（開啟／在對話中討論／編輯／釘選／重新命名／解包／影片抽幀／下載／刪除，依類型顯示、刪除需確認進回收桶）。
- 主預覽最大化依類型分流：Space iframe 自適應高度、PDF 直接串流、圖片高度上限＋尺寸＋實際大小切換、影片/音檔原生播放器（Range 串流可拖曳）、CSV 表格、Markdown/文字渲染與編輯；DOCX/ZIP 等二進位格式誠實顯示無法內嵌預覽＋下載/討論，不再當文字硬讀成亂碼。預覽失敗顯示原因＋下載＋重試。
- 右側資訊欄：類型／大小／修改時間／釘選／路徑（可複製）／版本歷史（可還原、還原前確認）；Space 專屬資料概覽（tables/records 筆數、actions、bridge 狀態）；資料庫改列表卡片→詳情頁（schema＋唯讀查詢/Execute/匯出 CSV＋資訊欄）。
- 手機上下堆疊、操作列橫向捲動；Esc 返回列表、左右鍵/按鈕切換同分類上一個下一個（邊界停用、輸入中不攔截）；返回還原列表捲動位置。既有功能全保留實測（釘選/改名/刪除/回收桶/版本還原/討論/下載/Space bridge/DB 查詢）。

## v0.17.0 Library 版面重新設計

- 單一分類導覽：桌面側欄（全部／已釘選／Spaces／文件／資料庫／圖片／影片／系統檔案／回收桶，附計數），手機改橫向 tabs；移除重複的標題與 chips 列。
- 一致卡片：類型徽章、名稱兩行截斷、類型·大小（KB/MB）·修改時間、路徑縮短顯示、⋯ 選單固定右上、釘選標記。
- 工具列：搜尋（名稱＋路徑）、排序（最近／名稱／大小）、格狀／列表切換（記住偏好）、選取批次刪除；各分類與搜尋無結果有空狀態引導。
- 預覽可關閉；既有功能全保留（釘選／回收桶／版本歷史／Space 狀態／資料庫管理）。

## v0.16.4 處理中狀態殘留修復

- **根因（公司實機）**：對話完了 side chat 藍點、對話框處理中、底部 loading「...」仍殘留。finalize 只靠 `agent_settled` 或 1.5 秒兜底，真 Pi 不發 settled 或 `queue_pending` 卡住時 running 永遠不清；前端 done 重複訊息分支不刷新清單、遲到 delta 可復活串流泡泡、SSE 斷線錯過 done 無校正。
- agent_end 且不重試、佇列空立即 finalize；willRetry/佇列未排空等下一輪，逾時兜底；queue 排空即 finalize；手動停止（abort）寬限後必清。
- 前端：running 事件即時同步清單藍點、done/error 必刷新清單、遲到串流事件守衛、SSE 重連與回到分頁以伺服器狀態校正。藍點=處理中、數字 badge=未讀，語意分開；已讀且完成不顯示。

## v0.16.3 工具保留名撞名修復

- **根因（公司實機診斷）**：extension 註冊的 `web_search`/`web_fetch` 撞 Anthropic server tool 保留名，LLM 誤轉為不支援的 `web_search_20250305`，每一個請求都回 400、每句無輸出。
- 改名 `meowse_web_search`/`meowse_web_fetch`（extension 註冊、system prompt、Feed 流程、skill 全同步）；舊名只保留內部分派別名相容，不再註冊給 provider。
- 全部 79 個工具掃描 provider 保留/server tool 名稱（web_search、web_fetch、computer、bash、text_editor、code_execution、memory、file_search、code_interpreter、image_generation、shell、apply_patch 等），僅此兩名撞名；doctor 新增保留名檢查，400 錯誤訊息提示可能撞名；回歸測試保證註冊名不得等於保留清單。
- 升級後需重跑 `meowse install-extension` 覆蓋舊 extension，否則舊檔仍註冊撞名工具。

## v0.16.2 agent 錯誤浮現＋extension schema 硬化

- **錯誤不再被吞**：install-extension 後若 Pi/provider 出錯（最可能是工具 schema 被嚴格 provider 拒絕或 extension 載入期錯誤），舊版忽略 message_end 的 stopReason/errorMessage、assistantMessageEvent error 與 agent_end messages，UI 只剩「（agent 沒有輸出文字）」。現在三路錯誤都捕捉：無文字顯示「⚠️ agent 出錯：<原因>」＋下一步（先 `meowse uninstall-extension` 驗證、跑 `meowse doctor`、貼回報），有文字附註；無輸出/錯誤回合必記 Activity 診斷（事件計數/stopReason/錯誤摘要去敏），錯誤另進 Inbox。排程/子代理/ask 的 oneshot 路徑同步。
- **工具 schema 硬化**：79 個工具（agent-tools 60＋browser 13＋mcp 6）參數 schema 移除空 schema（Type.Any）、patternProperties（Type.Record）、空 items；array items 改 anyOf 明確型別聯集、object 明示 additionalProperties:true、頂層 additionalProperties:false、required 空時省略；typebox 與 plain fallback 兩路正規化後同形狀。過長工具描述精簡（總長約 6.9k 字）。
- **`meowse uninstall-extension`**：移除四個 meowse-*.ts 並誠實列出，讓使用者立即回復一般對話驗證問題來源（核准閘門一併移除，裝回跑 install-extension）。
- **`meowse doctor`**：四個 extension 是否安裝、版本（檔頭標記）/檔案大小、與內建是否相同、parse 風險（block comment 提前結束）與 schema 風險掃描、工具總數；`/api/doctor` 同步 extensions 段。
- 誠實未驗證：真 Pi＋公司 provider 是否接受新 schema（需實機 install-extension 後對話驗證；若仍出錯，錯誤訊息現在會直接顯示原因）。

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
- **自動更新＋更新後自動重啟**：設定三檔（只通知預設/自動下載/自動套用重啟，設定＞一般 可選）；下載先暫存 `updates/`（checksum＋魔術字校驗），套用備份舊版後由 supervisor 帶新 binary 重啟、版本確認進 Inbox，**新版啟動快速崩潰自動回退舊版並通知**（`update-pending.json`）；更新狀態進狀態列與 Activity；離線誠實顯示 lastError，不假裝檢查過。CLI `meowse update` 套用後若服務執行中自動請求重啟。
- **頭像下即時狀態列**：名字下方即時顯示最重要狀態，優先序 等待核准(N)＞服務重啟中/已停止＞更新待重啟/已下載/有新版本＞子代理執行中(N)＞對話處理中(N)＞排程執行中＞背景巡邏中＞閒置（有測試）；點擊開狀態面板對應分頁；SSE 即時推送、匣 tooltip 同步；重要變化桌面+ntfy（免打擾/總開關生效，核准不重複通知）。`/api/status` 聚合（服務/版本/核准/子代理/對話/排程/更新/健康/supervisor）＋CLI `meowse status [--json]` / `stop` / `restart`；Activity 面板頂部「服務狀態」卡（含重啟服務鈕）。
- **權限事件整合**：核准等待進狀態列計數；Always allow 建立/撤銷、逐項權限變更與 reset 進 Activity＋通知（設定＞權限「權限變更通知」可關，Activity 照記）。
- **精巧通知設計**（盤整表見 gap-audit-fine 通知專章）：三級路由——即時打斷（核准/崩潰重啟/安全，免打擾仍送）、一般（排程/子代理/更新）、安靜累積（巡邏無變化不通知、Feed/Ideas 只進 Inbox 徽章）；同事件合併去重（一般 60s/失敗 5 分鐘防洗版，歷史計數 ×N）；正在看該對話不跳 toast（已讀即消）；核准 2 分/5 分提醒節奏（最多兩次）；toast 可點直達對話/Approvals/分頁；未讀計數 rail/匣/狀態列/Inbox 同源同步；Settings 逐類開關（核准/排程/巡邏/Feed/Ideas/更新/系統，關閉只停打擾照累積）＋Activity 通知歷史。桌面/ntfy 無 Allow/Deny 按鈕誠實降級（Telegram 有核准按鈕），滑掉不等於拒絕。
- **處理中仍可對話**：串流/工具/子代理/排程背景處理期間 UI 不阻塞——可切換 side chats 平行送訊息、同對話 Enter 插話（steer）/Alt+Enter 排隊（follow-up）、composer 永遠可輸入（有輸入時送出鈕是插話、沒輸入才是停止）、狀態列顯示處理中但不擋操作。實測（fake-pi）：長任務中切換對話 11–18ms、其他對話送訊息約 183ms 且約 200ms 完成（長任務仍在跑）、steer/followUp POST 約 100ms、背景排程中前景 POST 84ms、核准等待中其他對話 POST 101ms（tests/v14.rs 附數字）。
- **對話體驗精修**（盤整表見 [docs/gap-audit-fine.zh-TW.md](docs/gap-audit-fine.zh-TW.md) 對話專章）：串流不搶捲動（「回到最新」pill）、長訊息摺疊、日期分隔、markdown 補 blockquote/hr/有序與巢狀清單/表格表頭橫捲/程式碼語言標籤＋複製鈕、反應樂觀即時更新＋雙擊 ❤️、圖片 lightbox、選項 chips 點過停用、對話列表未讀徽章＋處理中標示、inline 錯誤卡＋重試上一則、長輸入展開、IME 229 guard、長按選單 View sources。待補明列 v0.15：多泡泡分段、對話內搜尋多筆跳轉、滑動回覆視覺回饋。
- 截圖：`docs/screenshots/v0.14-status.png`（頭像狀態列＋Activity 服務狀態卡）。誠實未驗證：Windows supervisor/更新回退/匣 tooltip 實機、真 Pi steer 即時性、真桌面通知與 ntfy 手機端、真手機手勢。

## v0.13.0 Spaces 資料層＋本地資料庫

使用者追問後確認的兩個缺口補齊：Spaces 原本只有 key-value 狀態保存、無結構化 records/actions；也沒有使用者可用的本地資料庫。本版：

- **本地資料庫引擎**：OS 內建 SQLite 手寫 dlopen/FFI（Linux `libsqlite3.so.0`、Windows `winsqlite3.dll`，零新依賴、不硬連結）；WAL、交易、參數綁定防注入、唯讀/讀寫連線分級；缺庫誠實報錯給修法（可設 `MEOWSE_SQLITE_LIB`），不降級成假 DB。`meowse doctor` 與 `/api/doctor` 含 SQLite 段（庫名/版本/可用性）。
- **使用者資料庫**：檔案在 `workspace/databases/*.db`（可見可備份）；agent 工具 `meowse_db_create/list/schema/query/execute`（query 唯讀預設、execute 跳核准卡、DROP/無 WHERE 的 DELETE 強警告、背景拒絕）；Library > Databases 管理（清單/表格/欄位/筆數/SQL 查詢框/結果表格/CSV 匯出）；對話建 DB 出現資料庫卡。
- **Spaces 結構化資料層**：每 space 可宣告 schema 與 actions（manifest 存 sidecar `<stem>.space/space.json`，資料存同目錄 `data.db`）；頁面經 postMessage bridge `{meowse:"space-action",id,action,params}` 呼叫（parent 驗證來源、權限沿用 space allow/ask/deny：讀放行、寫 ask 跳卡、deny 擋）；agent 工具 `meowse_space_create`（一併建表/actions）、`meowse_space_data_define`（既有 space 加資料層）、`meowse_space_records_list/query/create/update/delete`、`meowse_space_actions_list/invoke`。
- **一致性**：版本快照含 manifest+data.db（checkpoint 後複製、還原一致）；備份 export/import 含 `workspace/databases` 與 space db（checksum 沿用）。
- **範例**：記帳 space 種子（Library > Spaces 的 expense-tracker.html）：頁面新增 → agent `meowse_space_records_query` 統計 → 頁面讀到更新，E2E 測試證明。截圖：`docs/screenshots/v0.13-database.png`。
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

- **PWA＋手機存取**：manifest/service worker（只快取 UI 殼、`/api/` 永不快取）、加到主畫面提示與圖示；**區網模式**（設定＞一般，預設關、開啟強警告）：綁 LAN＋可撤銷裝置 token（只存 SHA-256 hash、明文只顯示一次、授權失敗限流）＋**手寫 TLS 1.3**（ChaCha20-Poly1305＋secp256r1＋ECDSA P-256 自簽憑證自動產生/匯入驗證配對，openssl 實測；只送 x25519 的 client 會被拒、RSA/Ed25519 憑證不可服務、P-256 非 constant-time，皆明說）。
- **ntfy 手機推送**：核准/排程/巡邏事件開關、topic 自訂/隨機產生、免打擾生效（核准可 bypass）、驗證 token 走環境變數不落盤。Web Push 需外部 push 服務＋公開 HTTPS，本地版以可自架的 ntfy 取代並明說；手機需裝 ntfy app 訂閱同一 topic。
- **備份加密自動化**：匯出可加密（XChaCha20-Poly1305＋PBKDF2-HMAC-SHA256 600k，手寫零依賴、RFC 向量驗證；錯密碼/竄改整包拒絕）；排程自動加密備份（間隔/保留份數、失敗進 Inbox＋通知）；密碼只存記憶體、絕不落盤（重啟需重輸，沒輸自動備份誠實失敗）。CLI `meowse export --encrypt` 密碼走 `MEOWSE_BACKUP_PASSPHRASE` 環境變數。
- **語音轉錄**：偵測 whisper.cpp/python whisper 外部程序＋ggml 模型＋ffmpeg，離線轉錄優先；否則錄音同步瀏覽器聽寫附上；都無誠實標未轉錄＋安裝指引。Pi provider 無標準 STT，明說未接入。
- **結構化卡片第二批**：agent 工具 `meowse_card_widget`（sandbox iframe、CSP 預設不連外、`window.meowseWidget.getState/setState` 狀態 bridge 持久化）、`meowse_card_letter`（長文簡報卡，目標簡報同步推入主對話）、`meowse_card_map`（本地 SVG 示意圖＋座標＋OSM/Google 連結，離線可看、明說非街道 tile）。
- **IANA 時區/DST**：手寫規則引擎（22 個常用區＋UTC±HH:MM；美/歐/澳/紐 DST，gap 後移、overlap 取第一次、cron overlap 只觸發一次）；全域時區設定＋個別排程專屬時區＋跨時區顯示。
- **品味深度＋claim 全覆蓋＋i18n**：Feed/Ideas 主題分數（CJK bigram、時間衰減）＋語意品味摘要（證據標題逐字驗證才寫入）；舊記憶 claim 出處回填（原始出處未知誠實標記、冪等）；i18n 補 Feed/Ideas/Goals/Library/Settings 主要頁面（zh/en key 一致性測試）。
- 截圖：`docs/screenshots/v0.11-cards-settings.png`。誠實未驗證：真手機 PWA/ntfy app、真 whisper 模型轉錄、Windows 實跑、區網 TLS 真瀏覽器信任流程、自動備份長週期 soak。

## v0.10.0 語意整理＋文件產出＋Skills 管理＋更新機制＋無障礙/i18n

目標是把 Muse bot 功能做到本地 100%：新增 [docs/completion-100.zh-TW.md](docs/completion-100.zh-TW.md) 檢查清單（對照 Muse 官方文件 176 項，逐項標完成/待做/雲端替代/未實機＋證據欄），作為後續版本依據。本版完成：

- **自我改進語意化**：每日背景整理在規則式打底後，加跑 Pi fast 模型（Sonnet 5.5 pattern）語意整理——記憶語意合併（逐字引用驗證才套用、套用前封存原文）、矛盾偵測（只提醒不自動改）、新偏好萃取、relationships 補充、alignment 一句話合成；變更全記 `memory/NOTES.md`。無 Pi/DEMO/模型輸出不合格時降級規則式並在 NOTES 明示，不假裝語意整理過。
- **文件產出管線**：agent 工具 `meowse_document_create` 本地產出 PDF（手寫物件/xref、A4 自動分頁、CJK 用內建 STSong-Light CIDFont 不嵌字型）/DOCX/XLSX/PPTX（zip+XML 全手寫，零新依賴）/CSV（UTF-8 BOM）/HTML 簡報（單檔翻頁）；產出後自檢（檔案存在/大小/zip 中央目錄與必要檔案/PDF 頁數與 xref/列數），進 Library `workspace/library/documents/` 並在對話出文件卡（下載＋自檢徽章）。誠實限制：PDF 繁中以宋體呈現、BMP 外字元以 � 代替；OOXML 為基本版式（無主題美化/圖表），真 Office 開啟未實機驗證。
- **Skills 管理 UI**：設定＞連接器 下 Skills 區——列表（版本/來源 meowse|pi/啟停狀態）、啟停（真影響 system prompt 注入，下一則訊息生效）、內容預覽、匯出單檔 SKILL.md、匯入（名稱/大小/疑似密鑰檢查，Pi 目錄只預覽+啟停不修改）。
- **更新機制**：版本檢查查 GitHub 最新 release（每日自動檢查可關、新版進 Inbox；公司離線/防火牆擋外網誠實報錯並提示手動 sync）、自我更新下載替換（備份舊版、SHA256SUMS checksum 校驗、執行檔魔術字檢查、失敗回退、替換後重啟生效；Windows 執行中 exe 走改名替換，未實機）。設定＞一般 軟體更新區＋CLI `meowse update [--check]`。repo/apiBase 可改（`update.json` 或 `MEOWSE_UPDATE_REPO`/`MEOWSE_UPDATE_API`，內網鏡像用）。
- **無障礙＋國際化第一批**：skip link、aria-live（訊息 log/toast）、對話框 focus trap、aria-current、焦點可見強化；UI 語言 zh-TW/en 切換（主要介面字串即時切換、設定持久化，未翻譯字串 fallback 繁中不假裝全翻譯；舊「English（介面翻譯未完成）」假選項已移除）。
- 截圖：`docs/screenshots/v0.10-skills-update.png`。誠實未驗證：真 Pi 語意整理品質與多日 soak、真 Office 開啟產出文件、Windows 自我更新替換、GitHub 實網檢查、螢幕閱讀器實測。

## v0.9.0 信任修復＋附件語音＋handoff 喚醒＋結構化卡片

依 [docs/gap-audit-v0.8.zh-TW.md](docs/gap-audit-v0.8.zh-TW.md) 逐項修：

- **文件與資料即時性**：README/parity/ui-parity 矛盾對齊（HTTPS MCP 已支援、resources/prompts 已支援、長對話是分頁渲染（非真虛擬化））；journal 快照落後修復——desktop 通知、未讀徽章輪詢、doctor 一律以快照＋journal 重播精確讀取，寫入後立即讀到，不再直讀落後快照。
- **下載 Ask 事後放行**：下載無法事前預判檔案，改為事後放行——檔案先進 Library，前景跳卡核准保留、拒絕即移除；背景 Ask 直接移除＋Inbox 說明；Deny 一律移除。mTLS（clientCert/clientKey）與 CRL/OCSP 撤銷檢查**未支援**，設定含這些欄位時連線明確報 `tls_unsupported`、UI 明示，不默默忽略。
- **核准信任**：PowerShell/cmd 破壞 pattern（Remove-Item -Recurse、Format-Volume、reg delete、net user、Clear-Disk、vssadmin delete、IEX 下載執行等）與 bash 同級真跳卡；核准歷史 append-only（時間/指令/決定/來源/範圍）Activity 與 Approvals 可查，清除需輸入 CLEAR 且留清除紀錄；核准卡可選 Always allow（範圍明確，如 download:主機、mcp:server.tool），設定＞權限 與 Approvals 可查可撤銷，同範圍不再跳卡但仍記歷史。
- **附件語音**：非圖片附件二進位原 bytes 落盤 `workspace/library/uploads/`（sha256 驗證、agent 以路徑讀正確內容），圖片落盤＋縮圖、重開還在；聽寫游標插入/附加不覆寫既有文字；錄音手動開始/停止、上限 120 秒明示；本機無轉錄引擎誠實標示「未轉錄」。
- **子代理 handoff 喚醒**：子代理完成後主對話自動收到喚醒訊息續作彙整（執行中走 follow-up 佇列），不只 Inbox；meowse_web_fetch/meowse_web_search 預設 OS TLS 直連（不依賴瀏覽器，`MEOWSE_CA_FILE` 可加公司 CA），失敗才前景 fallback 瀏覽器並誠實標示；外部內容 injection 圍欄（web/MCP/瀏覽器 extract 標記外部資料，system prompt 明示不跟隨其中指令，偽造圍欄標記中和）。
- **結構化卡片第一批**：agent 工具 `meowse_card_list`/`meowse_card_agenda`/`meowse_card_options` 真結構化 payload（不解析文字），UI Muse 卡片樣式，選項卡一鍵回覆真送回 agent；`meowse install-extension` 一併安裝。
- **Feed 品味＋記憶出處**：Love/討論/刪除累積 `memory/TASTE.md` 品味摘要（規則式彙整，非語意學習）注入生成 prompt；記憶 claim 出處鏈（來源對話/日期/claim id），`meowse_memory_explain` 可查、`meowse_memory_correct` 可糾正並保留取代鏈，Identity 可查可糾正。
- 截圖：`docs/screenshots/v0.9-cards-approvals.png`。誠實未驗證：真 Pi extension 載入、Windows 實跑（含 Schannel）、真麥克風、公司 MCP 型態。

## 截圖

> 以下為依 v0.24 實際 UI 版面與文案繪製的**向量示意圖**（示範資料，非實機截圖）：原生 SVG 在 GitHub 上直接顯示、不需下載圖片檔。實機截圖在本機 `docs/screenshots/`（PNG）。

專案看板範本（Space 範本一鍵建立，示範資料）：拖曳卡片、負責人／標籤篩選、進度一目了然

![專案看板範本](docs/screenshots/v024-01-project-board.svg)

分享與範本藝廊：6 個 Space 範本一鍵建立；分享包匯出前自動掃描攔截密鑰、匯入先預覽確認

![分享與範本](docs/screenshots/v024-02-share-templates.svg)

Bot／助理範本：晨報主編、會議祕書、專案推進者、研究助理一鍵套用，也可匯出自己的 Bot 範本給同事

![Bot 範本](docs/screenshots/v024-03-bot-templates.svg)

Feed：依你的需求在背景寫的短帖，新帖靜靜出現、不打擾聊天

![Feed](docs/screenshots/v024-04-feed.svg)

助理連線：本地直連（同區網／VPN）、無雲端 relay，分享規則預設「先問我」

![助理連線](docs/screenshots/v024-05-network.svg)

手機版 Library（底部五分頁）：Space 記帳範例，資料存在該 Space 專屬的本地資料庫

<img src="docs/screenshots/v024-06-library-mobile.svg" width="360" alt="手機版 Library">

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

啟動後會印出帶隨機 token 的本機 URL（`http://127.0.0.1:7788/` 後帶 token 參數）。主 server 預設綁 `0.0.0.0:7788`，同一區網連得到主埠（無 token 拒絕、HTTP 明文，終端機會印區網位址與警告）；只限本機請 `--bind 127.0.0.1` 或設定 bindAddr／`MEOWSE_BIND`（重啟生效，`meowse doctor` 看目前綁定）。帶 token 的網址不要分享、不要轉發埠到外網。

找不到 Pi 時不會靜默降級：UI 會紅色橫幅顯示原因與修法，並進入明確標示的 DEMO 模式（echo agent，非真 agent）讓你先體驗 UI。

### CLI

| 指令 | 說明 |
|---|---|
| `meowse [--port N] [--bind 位址] [--no-open] [--demo] [--no-supervisor]` | 啟動 server + 開瀏覽器（主 server 預設綁 `0.0.0.0` 區網可達、隨機 token 保護，`--bind 127.0.0.1` 只限本機；預設 supervisor watchdog 崩潰自動重啟，`--no-supervisor` 關閉） |
| `meowse status [--json]` | 服務狀態聚合（狀態列 headline/核准/子代理/對話/排程/更新/supervisor；連不上誠實顯示離線） |
| `meowse stop` / `meowse restart` | 請求服務停止（不重啟）/重啟（supervisor 帶起，更新後自動回退保護） |
| `meowse doctor` | 檢查 Pi 路徑/版本/可用模型/路由結果/資料目錄/埠/extension/supervisor/更新狀態 |
| `meowse ask "問題" [--deep\|--fast]` | 一次性 prompt，輸出到終端 |
| `meowse export [路徑]` / `meowse import <路徑>` | 備份匯出/還原（含記憶、目標、排程、對話） |
| `meowse install-extension` | 安裝核准閘門（bash/PowerShell/cmd）＋MCP＋瀏覽器＋排程/記憶/目標/追蹤/子代理/Feed/Ideas＋結構化卡片（`meowse_card_list`/`meowse_card_agenda`/`meowse_card_options`）＋文件產出（`meowse_document_create`）extension 到 `~/.pi/agent/extensions/` |
| `meowse uninstall-extension` | 移除四個 meowse-*.ts extension（agent 每句出錯/無輸出時先移除驗證是否 extension 引起；核准閘門一併移除） |
| `meowse update [--check]` | 依設定＞一般的私人 GitLab/Azure/manifest 來源檢查新版（未設定不連線、預設關閉自動檢查）；無 `--check` 時下載+校驗+備份替換，服務執行中自動請求重啟（新版崩潰自動回退） |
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
- `update.json`：更新設定（啟用/模式三檔/repo/apiBase/上次檢查/已下載/上次套用）；`updates/`：已下載暫存更新包；`update-pending.json`：已套用待版本確認（崩潰回退依據）；`workspace/library/documents/`：meowse_document_create 產出文件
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
   │  HTTP + SSE（預設 0.0.0.0 區網可達 + 隨機 token；可改綁 127.0.0.1 只限本機）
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

- 主 server 預設綁 `0.0.0.0` + 隨機 token（區網可達、HTTP 明文，token 是唯一門檻）；不要分享帶 token 的網址、不要把 port 轉發到外網，只限本機改綁 `127.0.0.1`。區網模式獨立 TLS listener 預設關，與主 server 綁定分開。
- agent 能操作本機檔案與指令，核准閘門 extension 強烈建議安裝（`meowse install-extension`）。
- 密鑰不要寫進記憶檔；設定頁的密鑰欄位會遮罩顯示。
