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
- Pi extension 工具名永遠加 `meowse_` 前綴（避開 provider 保留名）。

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
| `src/store.rs` + `store/` | 本地資料模型、journal、index、持久化（`store/diff.rs` 增量 diff/訊息級 journal op、`store/memindex.rs` 記憶 TF-IDF 索引，v0.24.1；`store/migrate.rs` 資料版本偵測/自動 migration/備份回滾/降版唯讀保護，v0.24.2，見 docs/data-migration.zh-TW.md） |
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
01 之前插入（fx 閘門必須先定義）。

### Pi extensions（extensions/*.ts）

`meowse-agent-tools.ts`（工具註冊，執行全走 Meowse API 權限閘門）、
`meowse-approval.ts`（危險指令確認）、`meowse-browser.ts`、
`meowse-mcp.ts`。版本標頭 `Meowse extension version: X.Y.Z` 必須與
Cargo.toml 版本一致（測試斷言）；`process.env` 只准讀 `MEOWSE_*`
白名單（check_boundaries R3）。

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
