# Meowse v0.24.0 重構報告（Phase 1–6.5）

目標：結構複雜度至少降五成、Muse native（AI 好找問題、加功能
無副作用）、行為不變。基線 commit `6e72b8e`（v0.23.1），量測工具
`tools/complexity.py`，基線細節見 `docs/refactor-baseline.md`。

## 結論

**複雜度 46.84 → 23.16（-50.6%），達標 ≤23.42。** Phase5
結束時量到 23.39，但那是 JS fx 閘門被 codemod 自我改寫成
遞迴、12 處原始 DOM/事件/導覽副作用被藏起來的人工低分；
Phase6 修好閘門後誠實值 23.45，距目標差 0.03。Phase6.5
真拆當時最大四函式（階段抽取、本體逐字搬移、行為不變）：
windows_tls `connect` 133→61 行、linux_tls `connect`
129→58 行、`mcp_cli` 124→43 行、`kill_tree_with_grace`
121→16 行，抽出的階段函式皆 ≤78 行；終值 23.16，距目標
≤23.42 留 0.26 餘裕。
函式 max 2603→116 行、檔案 max 4882→791 code 行、副作用呼叫點
1488→193。功能、畫面、資料格式不變；全套測試與黑箱 E2E 全過
（證據見下）。

## 複雜度分量表（基線 vs 終點）

| 分項 | 權重 | 基線 | 終點 | 變化 |
|---|---|---|---|---|
| function_size | 30 | 14.59 | 5.85 | -8.74 |
| file_size | 20 | 11.46 | 2.50 | -8.96 |
| nesting | 10 | 4.64 | 4.14 | -0.50 |
| coupling | 15 | 6.90 | 5.48 | -1.42 |
| duplication | 10 | 1.49 | 1.52 | +0.03 |
| side_effects | 10 | 5.15 | 1.14 | -4.01 |
| public_surface | 5 | 2.61 | 2.53 | -0.08 |
| **總分** | 100 | **46.84** | **23.16** | **-23.68（-50.6%）** |

原始輸入終點：`{"fn_p95_length": 68, "fn_max_length": 116,
"lines_in_gt100_fn_share_of_code": 0.0209, "max_file_code_lines": 791,
"big_file_gt1500_code_share": 0.0, "max_brace_depth": 8,
"fn_max_rel_depth_p95": 6, "avg_cross_module_edges_per_file": 1.91,
"cross_module_refs_per_kloc": 19.2, "duplicated_line_ratio": 0.0448,
"side_effects_per_kloc": 3.85, "public_surface_per_kloc": 41.11}`

量測範圍終點：`src/**/*.rs`、`assets/js/*.js`、`assets/*.css`、
`extensions/*.ts`（基線為 `assets/index.html <script>`，Phase4
拆分後改掃 js/css；CSS 稀釋見卡點）。

## 數字對照

| 指標 | 基線 | 終點 |
|---|---|---|
| 檔案 / scoped 行 / code 行 | 37 / 52650 / 46768 | 137 / 58178 / 50110 |
| 函式（非測試，含 body） | 1647 | 2104 |
| >50 / >100 / >300 行函式 | 192 / 73 / 6 | 250 / 10 / 0 |
| 函式長 max / p95 / p50 | 2603 / 91 / 13 | 116 / 68 / 14 |
| 最大 brace 深度 / 函式深度 p95 | 12 / 6 | 8 / 6 |
| 跨模組引用 / 平均邊 per 檔 | 921 / 4.41 | 962 / 1.91 |
| 副作用呼叫點（per kloc） | 1488（31.82） | 193（3.85） |
| 公開介面（per kloc） | 2037（43.56） | 2060（41.11） |
| 重複行占比（6 行窗口） | 4.36% | 4.48% |
| 最大檔案 code 行 | 4882（assets/index.html） | 791（src/v14.rs） |

副作用終點分類：network 52、env_process 37、dom 17、
process_spawn 13、timer_sleep 12、stdio_log 12、fs_write 9、
fs_read 8、browser_api 8、navigation 6、fs_mutate 5、timer 4、
tool_registration 4、browser_storage 3、event 2、thread_spawn 1。
殘留多為閘門本體、網路協定本體與 env 白名單讀取，非業務碼散落。

公開介面終點分類重點：pub fn 511（基線 831）、pub(super) fn 383
（181）、pub(crate) fn 191（4）、pub field 366（557）——真正的
公開面縮小，增量是拆分後的受限可見性（pub(super)/pub(crate)）。

## 每 Phase 做了什麼

- **Phase 1 量測基線**：`tools/complexity.py` 公式與權重凍結，
  基線 46.84 落盤（docs/refactor-baseline.md/.json），最大函式/
  檔案/副作用/介面盤點，目標 ≤23.42（降五成）。
- **Phase 2 巨型函式拆解**：`handle_api`（2603 行）按領域拆到
  api_chats/api_plan/api_spaces/api_tools/api_settings/api_v11，
  `api.rs` 只留分派 + `ApiCtx`；agent_tool、browser_action_gated、
  TlsStream::accept、run_supervisor、main、serve、doctor 等
  >150 行函式逐一階段抽出，本體逐字搬移、arm pattern 不變。
- **Phase 3 副作用閘門 + 大檔拆分**：新增 `src/effects.rs`
  （檔案/spawn/thread/網路/env/exit/log 單一入口，
  `MEOWSE_EFFECTS_AUDIT=1` 審計）；v11/store/chat/agent_tools/
  integrations/settings/schedule 等大檔拆子模組；狀態字串
  enum 化（錯誤來源）；介面窄化（pub→pub(super)/pub(crate)）；
  深度攤平一批深巢狀。
- **Phase 4 前端模組化**：`assets/index.html`（4882 code 行）
  拆為 shell/head·body·tail + 3 份 CSS + js/01–14，編譯期
  concat 組裝順序登記在 `api.rs` INDEX_HTML，全域作用域/載入
  順序/事件綁定與拆分前相同，CSP/ETag/gzip/SW 行為不變。
- **Phase 5 閘門收斂 + 續拆**：JS fx 閘門（01-effects.js
  fx-gate 區段，DOM/事件/計時器/瀏覽器 API）、TS extensions
  env 包裝、工具註冊閘門；api_plan/approvals/network/agent_tools
  續拆子模組；check_boundaries 邊界白名單逐模組登記。
- **Phase 6.5 最大函式真拆（本版）**：Phase6 誠實值 23.45
  距目標差 0.03，續拆當時最大四函式至終值 23.16（明細見
  結論）。windows `connect` 抽 `load_schannel_stores` /
  `acquire_schannel_credentials` / `close_cert_store`；
  linux `connect` 抽 `configure_ctx_verify` /
  `configure_ctx_client_cert` / `configure_ssl_host`；
  `mcp_cli` 抽 list/call 兩分支；`kill_tree_with_grace`
  抽 `kill_tree_unix` / `kill_tree_windows`。皆 private、
  同檔、本體逐字搬移。唯一行為差異：linux ca_file 路徑含
  不合法字元時，原 `?` 直接返回會漏掉 ctx cleanup，現由
  呼叫端統一 cleanup（錯誤型別/訊息不變，修漏放）。
- **Phase 6 收尾（本版）**：版本 bump 0.24.0（Cargo/extensions/
  測試斷言/CHANGELOG/README 同步）；AGENTS.md 重寫為 AI 地圖；
  新增 docs/architecture.zh-TW.md 與本報告；全驗證 + dist
  雙平台重建。收尾抓修兩處 Phase 遺留：JS fx 閘門本體被
  codemod 自我改寫成遞迴（setHtml 等 11 函式呼叫自己，真
  瀏覽器會爆、字串測試抓不到）——先加 `tests/v240_fx_gate.rs`
  回歸檢查再修閘門；canary_check 仍只掃舊 `src/store.rs`
  （store 已拆子模組）——改掃 store.rs + store/*.rs。

## 誠實卡點

- **nesting p95 = 6 未降**（max depth 12→8 有降）：p95 卡在
  TLS/解析器/平台碼的固有巢狀，硬攤平要改控制流、收益低風險
  高，本輪不做。nesting 分項只降 0.50，是最弱一項。
- **duplication 微升** 4.36%→4.48%（分項 +0.03）：拆檔樣板
  （handler Option 包裝、閘門薄包裝、子模組 use 宣告）增加；
  未跨領域抽共用，避免假抽象。屬可接受代價，但不是改善。
- **public surface 持平**（2037→2060，分項只降 0.07）：pub fn
  與 pub field 明顯縮小，但拆分新增 pub(super)/pub(crate)
  抵銷總數；per-kloc 43.56→41.16。窄化方向正確、總量未降。
- **CSS 稀釋約 -0.11**：終點量測納入 3 份 CSS（439 code 行、
  零函式/零副作用），拉低 per-kloc 類分項。扣掉稀釋約
  23.27，仍達標 ≤23.42——這 0.11 不是結構改善，讀分數時
  要記得。
  （基線 index.html 的 CSS 本來就不在 script 量測內，口徑
  變化已在此明示。）
- **JS 未 IIFE**：14 檔共用全域作用域、靠 concat 順序保證
  定義先後；沒有模組隔離，改名/搬移前必須 grep 全 assets/js。
  做 IIFE/ES module 會改載入語意，本輪以行為不變優先擱置。
- 函式總數 1647→2104、>50 行函式 192→250：拆巨型函式必然
  增加中型函式數；>100 行 73→10、>300 行 6→0 才是關鍵改善。
- code 行 46768→50110 增加：閘門包裝、子模組宣告、文件註解
  與測試輔助；行數增加換取邊界清晰，不宣稱變小。

## 行為不變證據

- `sh tools/run_all_tests.sh full` 全過（exit 0）：boundaries
  R1–R5、formal BFS 鏡像、sim record/replay、hermetic、
  canary、secret_scan（密鑰零命中）、v23_invariants、黑箱 E2E
  （v231_e2e_binary/api/network/ui，只驅動真 binary）、
  全 cargo test。誠實註記：本機 rustfmt/clippy 未安裝，腳本
  WARN 跳過 fmt --check 與 clippy（CI 強制），本輪未在本機
  驗證這兩項。
  （實際輸出摘要見本報告尾「驗證紀錄」。）
- E2E 是黑箱行為斷言（CLI/HTTP/雙實例/UI 資產），不 import
  lib，拆模組不碎；重構前後同一套安全網。
- 公開路徑不變：`meowse::app::*` re-export、API route 形狀、
  資料格式、extension 工具名與 env 合約皆有 contract 測試
  （v23_contract）斷言。
- 機械搬移原則：函式本體逐字搬移、arm pattern 不變、閘門
  逐字轉呼叫不改錯誤型別/訊息/時序；每 Phase 以 fast 迴圈
  把關，Phase 6 以 full 定版。

## 未實機驗證清單

以下未在真實環境驗證，不假裝完成（沿用既有待驗項 + 本輪相關）：

- Windows 11 真機：Chrome/Edge 接管、真 Pi 對話、匣/通知/
  autostart、防火牆與 LAN 綁定、windows exe 實際啟動
  （本機只有 x86_64-pc-windows-gnu cross check + build）。
- 公司環境：private GitLab/Azure、公司 MCP、LiteLLM 路由、
  OSS scanner 重掃（密鑰零命中已由 secret_scan 把關）。
- 雙實例 Meowse Network 真機互連（本機 E2E 雙 binary 已過，
  真兩台機器未驗）。
- 手機觸控與 PWA 安裝（UI 資產 E2E 已過，真機未驗）。
- fx 閘門修復後真瀏覽器目視（回歸測試斷言閘門本體含原始
  DOM 呼叫且不自我遞迴；真瀏覽器渲染待實機確認）。
- CI gate workflow 需 repo 擁有者手動貼上才生效，未觸發 CI。

## 驗證紀錄（Phase 6.5 定版）

- complexity 終值：23.16 / 100（目標 ≤23.42，達標留 0.26 餘裕；
  Phase6 時為 23.45，見結論）
- Phase6 run_all_tests full：`run_all_tests [full]: ALL OK`，
  exit 0（63 個 test result 全 ok、0 failed；E2E 36 測全過；
  fmt/clippy 本機未安裝跳過，見上）
- Phase6.5 驗證：`cargo test --offline --locked` exit 0
  （57 個 test result 全 ok、396 passed / 0 failed，含
  secret_scan 密鑰零命中）；`cargo check --offline --locked`
  與 `--target x86_64-pc-windows-gnu`（含 --all-targets）
  exit 0、lib/bin 零 warning；`python3
  tools/check_boundaries.py` PASS（R1–R5）。未重跑
  run_all_tests full。
- dist 雙平台重建（release，linux + x86_64-pc-windows-gnu）：
  `meowse-linux-x86_64` sha256
  `4b4688a570bc58dc919ebf3b5014ff2dabc5bb1a3662ab3aa810dba89e912014`；
  `meowse-windows-x86_64.exe` sha256
  `efb3aef802e46f5b5ffe6830f7509f2f855643039d731aa64180a0eac741596d`；
  `sha256sum -c dist/SHA256SUMS.txt` 雙 OK；
  `./dist/meowse-linux-x86_64 --version` → `meowse 0.24.0`
