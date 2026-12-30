# AGENTS.md — Meowse AI 地圖（Muse native，v0.24.0 重構後）

給 AI agent 的工作地圖：先讀這份，再動手。架構圖與資料流見
`docs/architecture.zh-TW.md`；重構數字與誠實卡點見
`docs/refactor-v024.zh-TW.md`；基線見 `docs/refactor-baseline.md`。

## 唯一原則：糾正先變檢查

被糾正、抓到 bug、或發現「下次還會犯」時，先把它變成一條會 fail 的
自動檢查，再修本體。檢查放對層（下表），不要只寫進文件或記憶。
修完跑 `tools/verify_fast.sh`（Windows：`tools\verify_fast.ps1`）。
例：v0.24.0 發現 JS fx 閘門被 codemod 自我改寫成遞迴，先加
`tests/v240_fx_gate.rs` 再修閘門本體。

## 慣例（硬上限，complexity.py 量測）

- 函式 <150 行（現 max 116）、檔案 <800 code 行（現 max 791；
  總行數可略超，code 行為準）。超了就按領域拆子模組，不要硬塞。
- 介面窄化：新函式預設 private，跨子模組才 `pub(super)`，
  跨 crate 模組才 `pub(crate)`，公開 API 才 `pub` 並在 `src/app.rs`
  或父模組 re-export。不要為了方便把欄位/函式全開 pub。
- 新副作用必須走 effects 閘門（見下），不得在業務碼直接呼叫
  `std::fs` / `Command::new` / `TcpStream::connect` / `eprintln!` 等。
- 不新增外部依賴（現只有 serde/serde_json）；公司離線、單一免安裝執行檔。
- 測試與文件不含任何 credentials，連假的也不行；用 `$VAR` 或執行期組裝。
- Windows 腳本 ASCII-only；未在實機驗證的功能一律標「待驗」，不假裝完成。
- 改狀態機實作 = 同步改 `formal/` 規格與鏡像檢查器，缺一不可。
- Pi extension 與其他既有 Pi extension 共存：工具名永遠 `meowse_`
  前綴、全域註冊一律 meowse 命名空間，詳見下「Pi extension
  衝突預防規則」專節（v0.24.5）。

## 模組職責表

### Rust 後端（src/）

| 路徑 | 職責 |
|---|---|
| `src/main.rs` + `src/main/` | CLI 入口、serve 啟動、doctor；只做組裝與分派 |
| `src/app.rs` | App 本體 facade：App/StreamBuf 定義、VERSION、App::new、公開 re-export；領域實作不在這 |
| `src/app/api.rs` | HTTP 路由分派 `handle_api`（只分派）+ `ApiCtx` + `INDEX_HTML` 組裝順序登記 |
| `src/app/api_chats.rs` | 對話/訊息相關 route |
| `src/app/api_plan.rs` + `api_plan/` | 目標/待辦/排程/Feed/Ideas route |
| `src/app/api_spaces.rs` | Spaces route |
| `src/app/api_tools.rs` | 工具/記憶/MCP/瀏覽器/技能 route |
| `src/app/api_settings.rs` | 設定/權限/更新/備份 route |
| `src/app/api_v11.rs` | v11 世代功能 route（語音/卡片/通知等） |
| `src/app/chat.rs` + `chat/` | 對話回合：session、agent 事件、finalize、子代理、送訊息 |
| `src/app/agent_tools.rs` + `agent_tools/` | agent 工具執行（`/api/agent/tools` 背後實作，含權限閘門） |
| `src/app/approvals.rs` + `approvals/` | 核准卡、browser/mcp 危險動作閘門 |
| `src/app/network.rs` + `network/` | Meowse Network：邀請、傳訊、分享先問、密鑰 |
| `src/app/schedule.rs` + `schedule/` | 排程定義/驗證、scheduler 執行、自改進 hooks |
| `src/app/settings.rs` + `settings/` | 設定、桌面更新、診斷 |
| `src/app/integrations.rs` + `integrations/` | 媒體/workflow/Telegram/Library 匯入 |
| `src/app/space.rs` / `status.rs` / `memory.rs` / `backup.rs` / `web.rs` | Space 資料層 / 狀態彙總 / 記憶 / 備份還原 / web_search·fetch 與 citations |
| `src/effects.rs` | **副作用閘門**（見下） |
| `src/store.rs` + `store/` | 本地資料模型、journal、index、持久化（`store/diff.rs` 增量 diff/訊息級 journal op、`store/memindex.rs` 記憶 TF-IDF 索引，v0.24.1；`store/migrate.rs` 資料版本偵測/自動 migration/備份回滾/降版唯讀保護，v0.24.2，見 docs/data-migration.zh-TW.md；`store/reminders.rs` 主動提醒對話三類來源/上限冷卻/選項狀態，v0.24.14，見 docs/proactive-reminders.zh-TW.md） |
| `src/pi.rs` + `pi/` | Pi Coding Agent 程序發現與 session RPC |
| `src/mcp.rs` + `mcp/` | MCP client（stdio/HTTP/TLS） |
| `src/browser.rs` + `browser/` | 本機瀏覽器 CDP 自動化 |
| `src/desktop.rs` + `desktop/` | 匣/通知/autostart/平台整合 |
| `src/http.rs` + `http/pool.rs` | 自製 HTTP server/client 基礎；pool = 動態執行緒池 + SSE multiplexer（v0.24.1） |
| `src/util.rs` | 葉子工具（已知例外：引用 v11 的 random_hex） |
| `src/v09.rs`…`src/v20.rs`（+同名子目錄） | 世代功能模組：v09 基礎、v10 文件/更新（update_source 私人 GitLab/Azure/manifest 來源、預設關閉，v0.24.3；update_http 傳輸）、v11 語音/備份/TLS、v12 OAuth/workflow、v13 資料庫/Space、v14 桌面、v15 程序守護、v162 擴充安裝、v20 connector 匯出入。新功能優先放 app 領域模組，不要再開新 vNN，除非是獨立世代功能 |

模組邊界白名單在 `tools/check_boundaries.py`（R1）：新增子模組或
跨模組引用必須先在該檔登記，否則檢查擋下。app 子模組共用
`_APP_EDGES` + `app` 本身。

### 前端（assets/，編譯期 concat 成單一 HTML，無 build step）

組裝順序登記在 `src/app/api.rs` 的 `INDEX_HTML`，順序即載入順序，
全域作用域共享（**未 IIFE**，改順序 = 改行為）：

`shell/head.html` → `app-base.css` → `app-components.css` →
`app-responsive.css` → `shell/body.html` → `js/01`…`js/14` →
`shell/tail.html`

| 檔案 | 職責 |
|---|---|
| `assets/js/01-effects.js` | **fx 閘門**（DOM 寫入/事件/計時器/瀏覽器 API 單一入口）+ 全域基礎（$、esc、busy 防重送） |
| `02-ui.js` | UI 基礎元件/modal/toast |
| `03-nav-chat.js` | 導覽與對話列表 |
| `04-chat.js` | 對話串流渲染 |
| `05-composer.js` | 輸入框/附件/送出 |
| `06-views.js` | Feed/Goals/Ideas 等檢視 |
| `07-library.js` | Library/Spaces/資料庫檢視 |
| `08-data.js` | 資料載入與 api 包裝 |
| `09-status.js` | 狀態/核准/收件匣/排程檢視 |
| `10-settings.js` | 設定殼與分頁 |
| `11-settings-general.js` | 設定＞一般 |
| `12-settings-integrations.js` | 設定＞整合（connector/MCP/瀏覽器/連線） |
| `13-settings-data.js` | 設定＞資料（備份/匯入匯出） |
| `14-palette-init.js` | 命令面板與啟動初始化（最後載入） |

新增 JS/CSS 檔：編號接續、並在 `INDEX_HTML` 登記順序；不要在
01 之前插入（fx 閘門必須先定義）。例外：`15-library-preview.js`
（Library MD/Mermaid 渲染器）為懶載入 asset，不進 INDEX_HTML 首載，
由 `GET /assets/library-preview.js` 供應、前端走 fx `loadScript`；
新增懶載入 asset 須比照登記並有「主頁面不內嵌」檢查。

### Pi extensions（extensions/*.ts）

`meowse-agent-tools.ts`（工具註冊，執行全走 Meowse API 權限閘門）、
`meowse-approval.ts`（危險指令確認）、`meowse-browser.ts`、
`meowse-mcp.ts`。版本標頭 `Meowse extension version: X.Y.Z` 必須與
Cargo.toml 版本一致（測試斷言）；`process.env` 只准讀 `MEOWSE_*`
白名單（check_boundaries R3）。

## Pi extension 衝突預防規則（v0.24.5）

前提：Pi 的工具、事件、command 等都是**全域共用表**，Meowse 不是
唯一 extension。使用者機器上可能同時裝 pi-hermes-memory 或其他
extension；Meowse 只能佔自己的命名空間，不覆蓋、不假設別人不存在。
兩次實機教訓：裸名 `web_search`/`web_fetch` 撞 Anthropic server
tool（每請求 400，v0.16.3）；裸名 `memory_search` 撞
pi-hermes-memory（全域工具表覆蓋、模型分不清兩套記憶，v0.24.4）。
規則與檢查一一對照（糾正先變檢查）；標「文件規則」者無自動檢查，
靠 review 自律，不要假裝有擋。

### 1. 工具名

- Pi-facing 工具名永遠 `meowse_` 前綴，只註冊新名。
- 不得等於 provider 保留/server tool 名；清單單一來源是
  `src/v162.rs` 的 `RESERVED_TOOL_NAMES`，文件不複製全清單以免漂移。
- 不得等於常見 extension 裸名（`COMMON_BARE_TOOL_NAMES`，含
  pi-hermes-memory 六名 `memory_search`/`memory_add`/
  `memory_replace`/`memory_remove`/`session_search`/`skill_manage`）；
  裸名保留給別人。
- 剝除 `meowse_` 後撞保留名/裸名者原則上改名；已審查的刻意共存
  （`meowse_memory_search`、`meowse_web_search`、`meowse_web_fetch`）
  登記在 `STRIPPED_COLLISION_ALLOWLIST`，新增同類先審查再登記，
  不得默默沿用。
- 新工具命名前先查上述三份清單再命名。
- 後端舊裸名相容只准在 API 入口正規化（`/api/agent/tools` 入口把
  新名正規化為內部 dispatch、舊裸名仍可打 API）；Pi 註冊只准新名，
  不得為了相容在 Pi 端補註冊裸名。

### 2. extension 檔案與全域狀態隔離

- 檔名一律 `meowse-*.ts`，且必須登記在 `src/v162.rs` `EXTENSIONS`
  （install/uninstall/doctor 單一來源）。
- 只註冊自己的工具；不覆蓋、不 monkey-patch 其他 extension 或 Pi
  共用介面（禁止覆寫 `pi.*`、改 prototype、`Object.assign(pi, …)`、
  指派非 meowse 名的 `globalThis.*`）。
- 全域狀態/env/暫存檔一律 meowse 命名空間：env 只讀 `MEOWSE_*`
  白名單、暫存檔名含 `meowse`、全域變數名含 `meowse`。

### 3. 事件 handler 與全域註冊

- `pi.on` handler 只觀察/只攔自己的範圍：`tool_call` 只擋明確危險
  指令（核准閘門現況）或 meowse 工具；不得吞掉/改寫其他 extension
  的事件或工具結果，不得 return 阻斷非自己範圍的呼叫；不處理就
  return `undefined` 放行。
- 新增 `pi.on` 事件前先想覆蓋風險，並登記 `ALLOWED_PI_EVENTS`
  白名單（現況只准 `tool_call`）才准上。
- 新增 `registerCommand`/`registerShortcut`/`registerFlag`/
  `registerProvider`/`setStatus`/`setWidget`/`appendEntry` 等全域
  註冊前先想撞名：command/flag/provider/status key/widget key/
  entry type 一律含 `meowse`（如 `meowse-memory`）；名稱用含
  meowse 的字面量登記，不用變數組裝（靜態檢查無法確認就擋）。
  快捷鍵本身無法加前綴，描述必須標明 meowse 歸屬，且選鍵前先想
  會不會搶別人的鍵。

### 4. system prompt 段落

- 注入的 prompt 段落加明確 meowse 標記開頭/結尾
  （`PROMPT_MARKER_BEGIN`/`PROMPT_MARKER_END`），不覆寫他人段落。
- 兩套記憶明示不要混用：Meowse 記憶只用 `meowse_memory_*`，裸名
  `memory_search` 等屬於其他 extension（如 pi-hermes-memory）。

### 5. 升級必要步驟

- 改工具名/extension 後，升級必須重跑 `meowse install-extension`
  並重開 Pi session；只更新執行檔、沿用舊 extension 仍會撞名。
  `meowse doctor` 會掃描已安裝 extension 的撞名/衝突風險。

### 規則 ↔ 檢查對照

| 規則 | 自動檢查 |
|---|---|
| 工具名全 `meowse_`、不重複、不撞保留名/裸名、剝前綴白名單 | `tests/v245_extension_conflict_rules.rs` + `src/v162.rs::reserved_name_scan`（doctor 共用）；共存模擬見 `tests/v244_tool_namespace.rs` |
| 檔名 `meowse-*.ts` 且與 `EXTENSIONS` 登記一致 | `tests/v245_extension_conflict_rules.rs` |
| 全域註冊名稱含 meowse、monkey-patch 禁止 | `src/v162.rs::extension_conflict_scan`（doctor 共用）+ v245 負向案例 |
| `pi.on` 事件白名單 | `ALLOWED_PI_EVENTS` + v245（現況只准 `tool_call`） |
| system prompt 標記、兩套記憶不要混用 | v245（查 `session.rs`/`journal.rs` 注入來源） |
| env 只准 `MEOWSE_*` | `tools/check_boundaries.py` R3 白名單（權威）+ v245 前綴檢查 |
| handler 不吞事件/不阻斷非自己範圍 | 文件規則、無自動檢查（靠 review；現況 `meowse-approval.ts` 只攔危險指令、其餘放行） |
| 暫存檔名含 meowse、不假設自己是唯一 extension | 文件規則、無自動檢查 |
| 升級重跑 install-extension + 重開 session | 文件規則、無自動檢查（doctor 掃描舊 extension 撞名是事後提醒） |
| 後端舊名相容只在 API 入口、Pi 只註冊新名 | `tests/v244_tool_namespace.rs`（後端新舊名路由 + Pi 只註冊新名） |

## 副作用閘門（effects / fx gate）

三層閘門，呼叫點只依賴閘門簽名，原始 API 只准出現在閘門內：

| 層 | 閘門 | 管什麼 |
|---|---|---|
| Rust | `src/effects.rs`（`crate::effects::*`，log 巨集 `effects::log!` 等） | 檔案讀寫刪、spawn 程序、thread、sleep、TCP/UDP、env、process exit、stdio log |
| JS | `assets/js/01-effects.js` 的 `fx-gate-start…fx-gate-end` 區段 | DOM 寫入（setHtml/addHtml/insertHtml/appendTo/replaceKids）、事件（fxOn/fxOff）、計時器（later/every/raf）、剪貼簿/分享/震動、導覽（navigate/reloadPage/history） |
| TS | extensions 檔頭 env 包裝（envApi/envToken 等） | `process.env.MEOWSE_*` 讀取 |

審計方式：

- Rust：設 `MEOWSE_EFFECTS_AUDIT=1` 啟動，高風險動作（寫/刪檔、
  spawn、網路、exit）各印一行 `[effects] kind detail` 到 stderr；
  預設關閉、行為與直接呼叫 std 相同。
- 靜態盤點：`python3 tools/complexity.py` 的「副作用呼叫點」分類表
  （閘門外殘留應趨近零；v0.24.0 共 193 處，含閘門本體與
  network/env 等不可消除項，見 refactor 報告）。
- 邊界檢查：`python3 tools/check_boundaries.py`（R1–R5）。
- 注意 codemod 陷阱：批次改寫呼叫點時**排除閘門本體**，否則閘門
  函式會被改成呼叫自己（v0.24.0 已犯、已加回歸測試）。

GET 路徑不得經閘門新增 spawn——閘門只搬移既有呼叫點，不新增動作。

## 加功能路徑

- **新 API route**：依領域加進對應 `src/app/api_*.rs` 的 handler
  （回 `Option<Response>`，未命中回 None）；新領域才開新
  `api_<領域>.rs`，並在 `api.rs` 的 `handle_api` 分派鏈登記、
  在 `check_boundaries.py` 登記模組邊。前端呼叫走 `08-data.js`
  的 api 包裝，不要裸 fetch 新寫法。
- **新 agent 工具**：實作放 `src/app/agent_tools/`（core/platform
  依性質），工具名加 `meowse_` 前綴；在
  `extensions/meowse-agent-tools.ts` 註冊（執行仍走
  `POST /api/agent/tools`，權限閘門在 server 端）；破壞性工具
  必須走核准卡、背景執行拒絕。
- **新設定頁/分頁**：前端放 `10-settings.js`（殼）+
  `11/12/13` 依性質（一般/整合/資料），新分頁才開新編號檔並登記
  `INDEX_HTML`；後端設定 route 放 `api_settings.rs`、設定實作放
  `settings/`；DOM 寫入走 fx 閘門。
- **新副作用**：先在對應閘門加薄包裝（逐字轉呼叫、不改錯誤型別/
  訊息/時序），再讓呼叫點用閘門；高風險動作加 audit 一行。
  不得繞過閘門直接呼叫原始 API。
- **新狀態機**：同步 `formal/*.tla` + `formal/check_models.py` 鏡像。
- **版本 bump**：Cargo.toml + Cargo.lock（`cargo update -p meowse
  --offline`）+ extensions 四檔版本標頭 + 版本斷言測試
  （tests/v21.rs、v22.rs）+ CHANGELOG + README 版本字串，一次同步。

## 測試入口（改哪裡、跑哪條）

| 改動 | 先跑 |
|---|---|
| 任何改動 | `tools/verify_fast.sh`；`--full` 加 clippy + 全測試 |
| 重構前後行為不變 | `sh tools/run_all_tests.sh full`（gates+clippy+全測試，exit 0 才算過） |
| 快速迴圈 | `sh tools/run_all_tests.sh fast`（邊界/formal/sim/hermetic/canary/fmt/密鑰/invariants） |
| 只驗黑箱行為 | `sh tools/run_all_tests.sh e2e`（真 binary CLI+HTTP+雙實例+UI 資產） |
| 結構複雜度 | `python3 tools/complexity.py`（目標 ≤23.42，v0.24.0 終值 23.16，Phase6.5 拆最大四函式後達標，見報告） |
| 模組引用 / 新依賴 / extensions / assets | `python3 tools/check_boundaries.py` |
| 連線邀請、分享先問、turn 狀態機 | `python3 formal/check_models.py`，並同步 `formal/*.tla` |
| store 資料形狀 / 預設值 / 保留上限 | `cargo test --test v23_invariants`，新合約加進該檔 |
| 事件序列類 bug（重送、重啟、佇列） | `python3 tools/sim_replay.py`，用 seed 重現後再修 |
| 依賴 / Cargo.lock | `python3 tools/check_hermetic.py`（新依賴要審查 + 更新 allowlist） |
| 發版前 | `python3 tools/canary_check.py --strict` + `docs/canary.zh-TW.md` 分階段清單 |
| 任何文字檔 | `cargo test --test secret_scan`（密鑰零命中，連假值都不行） |
| fx 閘門 / assets/js | `cargo test --test v240_fx_gate` |
| Pi spawn / 命令列長度 / pipe closed | `cargo test --test v246_cmd_line_limit`（cmd 8191 守門 7000、長 prompt 走檔案、啟動即結束重試一次、pipe closed 白話；fast 閘門已含）。硬規則：長內容（system prompt 等）不得塞命令列參數，超限改 stdin/檔案，命令列只放短參數與路徑 |
| 長對話捲動跟隨 / 回到底部按鈕 | `cargo test --test v247_scroll_follow`（狀態機 `makeScrollFollow` 抽出 node 真跑 9 情境、DOM 接線守衛、autoScrollFollow 設定持久化；fast 閘門已含）。硬規則：使用者上捲立即暫停跟隨不搶捲動、程式化捲動走 progScrollUntil 守衛不誤判、捲動副作用走 fx 閘門，詳見 docs/scroll-follow.zh-TW.md |
| Library HTML/MD 預覽 / 相對資源 / Mermaid | `cargo test --test v248_library_preview --test v249_library_preview_fetch`（目錄範圍受限連結、穿越拒絕、CSP 沙箱、外部圖片 click-to-load、renderer node 真跑、懶載入不進首載、MD 殼自包含零 fetch、HTML connect-src 限受限目錄 path；fast 閘門已含）。硬規則：不可信 HTML 預覽必沙箱隔離（iframe `sandbox=""`、新分頁 CSP sandbox 且絕不 allow-same-origin+allow-scripts 同開）、相對資源只放行入口目錄子樹靜態資源、外部資源不自動載入；opaque origin 下 fetch 必被 CORS 擋——殼/預覽內容需要的資料伺服器端內嵌或走受限連結靜態資源+ACAO，不可為修 fetch 加 allow-same-origin，詳見 docs/library-html-preview.zh-TW.md |
| 改名/個性/頭像即時生效 | `cargo test --test v2410_identity_live`（改身分必推 SSE identity 事件、前端 applyIdentity 全介面重繪、session 簽名含身分+本地核准+時區使進行中對話下一則訊息自動刷新 prompt；fast 閘門已含）。硬規則：新增改身分路徑必須呼叫 `broadcast_identity()`，進 system prompt/spawn env 的設定必須進 `session_signature()`，詳見 docs/identity-live.zh-TW.md |
| 主對話 ⋯ menu | `cargo test --test main_chat_menu`（主對話只留重新命名、不顯示釘選/封存/刪除，清單不顯示主對話釘選圖示，side chat 完整項目；fast 閘門已含）。硬規則：不適用項目直接不顯示，不要顯示了再 toast 擋 |
| 送出未確認（pending-send） | `cargo test --test v249_pending_send_resume`（樂觀訊息必帶 clientId、clearPendingSend 只清自己那筆、斷線保留、切對話不誤清；fast 閘門已含）。硬規則：pending 判定必須認得樂觀訊息，Library 討論送出不得殘留未確認卡 |
| Space 範本儲存 / sandbox | `cargo test --test v2411_space_sandbox_storage`（範本不得裸用 localStorage 等 same-origin API、共用 meowse-storage-core probe+try/catch、sandbox 無 bridge 記憶體降級+白話提示、bridge 跨 Space 隔離；fast 閘門已含）。硬規則：絕不為修儲存錯誤加 allow-same-origin，詳見 docs/sandbox-same-origin-audit.zh-TW.md |
| Network 連線/自動處理/自主協作/Azure PR 委派 | `cargo test --test v2412_network`（同 port HTTP 自動位址、一鍵邀請整段貼上、診斷分類、presence 退避重連、自動等級與敏感攔截、協作輪次/成本/喊停、假 Azure 雙分支委派、跨助理場景；fast 閘門已含）。硬規則：助理連線走主 port http、不用 https/另開 port；approve 與敏感事項永遠先問本人；PAT 只存引用。詳見 docs/cross-assistant-scenarios.zh-TW.md |
| vault 自動解鎖 / 記住這台裝置 | `cargo test --test vault_autounlock`（首次解鎖詢問、狀態檔不含主密碼、改主密碼刷新條目、啟動失敗白話、設定頁狀態/啟用/停用；fast 閘門已含）。硬規則：狀態檔不得含主密碼、主密碼只交 OS keychain/DPAPI 保管、分享先問與 token 保護不變，詳見 docs/vault-autounlock.zh-TW.md |
| 主動提醒對話 / 一鍵選項 | `cargo test --test v2414_proactive_reminders`（三類來源 deterministic 產生、選項點選狀態變化、每日/每類上限、冷卻不重複、沉默不自動執行、關閉/免打擾不提醒、重開持久化、敏感開頭中性；fast 閘門已含）。硬規則：只用本機聊天/記憶/追蹤/排程、規則萃取不假裝 LLM 理解、提醒不自動執行敏感動作（只有「好，現在處理」喚醒 agent 且先問邊界不變）、沉默不當同意不升級催促，詳見 docs/proactive-reminders.zh-TW.md |
| extensions / 工具名 / pi.on 事件 / 全域註冊 | `cargo test --test v245_extension_conflict_rules`（衝突預防；fast 閘門已含）+ `cargo test --test v244_tool_namespace` |

CI gate：`.github/workflows/verify.yml`（fmt/clippy/test/secret/boundaries
+ 上表 python 檢查，只讀、不發版）。**workflow 檔需 repo 擁有者手動貼上
才生效**（Muse GitHub App 無 workflows 權限）；貼上前 CI 不會跑。

## 已知卡點（誠實清單，細節見 refactor 報告）

- nesting p95 仍為 6（max depth 12→8，但 p95 未降）：深巢狀多在
  TLS/解析器/平台碼，硬攤平收益低、風險高。
- duplication 微升 4.36%→4.48%：拆檔後樣板（handler 包裝、閘門
  薄包裝）增加；未做跨領域抽共用，避免假抽象。
- public surface 持平（2037→2060，per-kloc 43.56→41.11）：
  窄化被拆分新增的 pub(super)/pub(crate) 抵銷。
- CSS 納入量測稀釋分數約 -0.11（439 code 行、零函式/副作用）；
  扣掉稀釋約 23.27 仍達標，但要知道這 0.11 不是結構改善。
- JS 未 IIFE：14 檔共用全域作用域、靠 concat 順序；改名/搬移
  函式前先 grep 全 assets/js 確認引用。
- 未實機驗證：Windows 真機（Chrome/Pi/防火牆/匣通知）、公司
  MCP/LiteLLM、雙實例真機互連、手機觸控。見報告清單。
