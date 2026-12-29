# 貢獻指南（CONTRIBUTING）

歡迎加入 Meowse 開發。這份文件讓你第一次就能找到放程式的地方、
跑對測試、不踩副作用與密鑰地雷。更細的 AI／開發者地圖見
[`AGENTS.md`](AGENTS.md)，架構與資料流見
[`docs/architecture.zh-TW.md`](docs/architecture.zh-TW.md)。

## 先懂三件事

1. **本地優先、單一免安裝執行檔**：Linux + Windows，資料預設只存
   本機；不新增外部依賴（目前只有 `serde` / `serde_json`），
   公司離線環境也要能 build 與執行。
2. **糾正先變檢查**：抓到 bug 或「下次還會犯」時，先寫一條會 fail
   的自動檢查，再修本體。只寫進文件不算修好。
3. **誠實標示**：未在實機驗證的功能標「待驗」，不假裝完成；
   做不到雲端等價的，給本地替代並明說差異。

## 開發環境

- Rust stable（[rustup](https://rustup.rs) 安裝）。
- Pi Coding Agent（跑真對話需要；只改 UI／文件可用 DEMO 模式，
  測試用 fake-pi，不需真 Pi）。
- Python 3（跑 `tools/` 檢查腳本）。

```bash
git clone https://github.com/ytingchou/meowse.git
cd meowse
cargo build --release
./target/release/meowse doctor   # 檢查 Pi / 模型路由 / 資料目錄 / 埠
./target/release/meowse          # 啟動並開瀏覽器
cargo test                       # 全測試（fake-pi 模擬 RPC）
```

Windows：`.\target\release\meowse.exe doctor`，其餘相同。
公司離線環境：先在有網的機器 `cargo vendor` 帶進去；
Windows 腳本一律 ASCII-only。

## 架構地圖（放哪裡）

| 路徑 | 職責 |
|---|---|
| `src/main.rs` + `src/main/` | CLI 入口、serve 啟動、doctor；只組裝與分派 |
| `src/app.rs` | App facade 與公開 re-export；領域實作不在這 |
| `src/app/api*.rs` | HTTP 路由分派與各領域 route |
| `src/app/chat/`、`agent_tools/`、`approvals/` | 對話回合、agent 工具、核准閘門 |
| `src/app/network/`、`schedule/`、`settings/` | 助理連線、排程、設定 |
| `src/app/space.rs`、`status.rs`、`memory.rs`、`backup.rs` | Space 資料、狀態、記憶、備份 |
| `src/effects.rs` | **副作用閘門**（見下） |
| `src/store/` | 本地資料模型、journal、索引、migration |
| `src/pi/`、`src/mcp/`、`src/browser/`、`src/desktop/` | Pi RPC、MCP client、CDP 瀏覽器、桌面整合 |
| `assets/js/01`…`14` | 前端（編譯期 concat 成單一 HTML，無 build step；`01` 是 fx 閘門） |
| `extensions/*.ts` | Pi extensions（工具註冊；執行走 Meowse API 權限閘門） |
| `formal/` | TLA+ 規格與鏡像檢查器 |
| `tools/` | 檢查與量測腳本（邊界、複雜度、hermetic、canary…） |
| `tests/` | 整合／黑箱 E2E／不變量／密鑰掃描 |

完整模組職責表與前端組裝順序在 `AGENTS.md`。新功能優先放
`src/app/` 領域模組，不要再開新的 `vNN` 世代模組。

## 加功能路徑

- **新 API route**：依領域加進對應 `src/app/api_*.rs` handler
  （回 `Option<Response>`，未命中回 `None`）；新領域才開新檔，
  並在 `api.rs` 分派鏈與 `tools/check_boundaries.py` 登記。
  前端呼叫走 `assets/js/08-data.js` 的 api 包裝。
- **新 agent 工具**：實作放 `src/app/agent_tools/`，工具名加
  `meowse_` 前綴（見下「extension 衝突預防」）；在
  `extensions/meowse-agent-tools.ts` 註冊；破壞性工具走核准卡。
- **新設定頁**：殼在 `assets/js/10-settings.js`，內容依性質放
  `11/12/13`；後端 route 放 `api_settings.rs`、實作放 `settings/`。
- **新狀態機**：同步改 `formal/*.tla` 與鏡像檢查器，缺一不可。
- **版本 bump**：`Cargo.toml` + `Cargo.lock` + extensions 四檔
  版本標頭 + 版本斷言測試 + `CHANGELOG.md` + README 版本字串，
  一次同步。

## 副作用閘門慣例（硬規則）

所有副作用只准走閘門，業務碼不得直接呼叫原始 API：

| 層 | 閘門 | 管什麼 |
|---|---|---|
| Rust | `src/effects.rs` | 檔案讀寫刪、spawn、thread、sleep、TCP/UDP、env、exit、log |
| JS | `assets/js/01-effects.js` fx 區段 | DOM 寫入、事件、計時器、剪貼簿、導覽 |
| TS | extensions 檔頭 env 包裝 | `process.env.MEOWSE_*` 讀取 |

新副作用：先在閘門加薄包裝（不改錯誤型別／訊息／時序），
高風險動作加 audit 一行（`MEOWSE_EFFECTS_AUDIT=1` 可審計）。
GET 路徑不得新增 spawn。批次 codemod 時排除閘門本體，
否則閘門會呼叫自己。

其他慣例：函式 <150 行、檔案 <800 code 行（超了拆子模組）；
介面窄化（預設 private，跨模組才 `pub(super)`/`pub(crate)`）；
跨模組引用先在 `tools/check_boundaries.py` 登記。

## Pi extension 衝突預防（硬規則，v0.24.5）

Pi 的工具/事件/command 是全域共用表，Meowse 不是唯一 extension
（使用者可能同時裝 pi-hermes-memory 等）。精簡版規則，全文與
規則↔檢查對照見 [`AGENTS.md`](AGENTS.md)「Pi extension 衝突預防
規則」專節：

- 工具名永遠 `meowse_` 前綴；不撞 provider 保留名（清單單一來源
  `src/v162.rs::RESERVED_TOOL_NAMES`）與常見 extension 裸名
  （Hermes 六名等，裸名保留給別人）；新工具先查清單再命名。
- extension 檔名 `meowse-*.ts` 並登記 `EXTENSIONS`；不覆蓋、
  不 monkey-patch 其他 extension；env/全域狀態/暫存檔一律
  meowse 命名空間。
- `pi.on` handler 只攔自己的範圍、不吞其他 extension 的事件；
  新增事件先登記 `ALLOWED_PI_EVENTS`。全域註冊
  （command/flag/provider/status/widget/entry）名稱一律含
  `meowse` 字面量；快捷鍵描述標明 meowse。
- system prompt 注入段落加 meowse 標記開頭/結尾；兩套記憶
  （Meowse vs Hermes）明示不要混用。
- 改工具名/extension 後，升級重跑 `meowse install-extension`
  並重開 Pi session。
- 自動檢查：`cargo test --test v245_extension_conflict_rules`
  （fast 閘門已含，doctor 共用同一掃描）。

## 密鑰硬規則

**測試、fixture、範例、文件不得含任何 credentials，連假的也不行**
（公司 SAST 會報 critical）。替代方式：`$VAR` 引用、執行期組裝、
中文佔位說明。認證只存引用名稱（環境變數或憑證庫條目），
值不進設定檔、log 或回傳。送出前跑：

```bash
cargo test --test secret_scan   # 必須零命中
```

## Space/Library 沙箱（硬規則）

Space、widget、Library HTML/Markdown 預覽都在沙箱 opaque origin
執行（iframe `sandbox="allow-scripts"` 或 CSP `sandbox
allow-scripts`），**永遠不加 `allow-same-origin`**——加了，wiki／
第三方 HTML 就能讀 Meowse token、打 API、讀主頁面儲存。

- 範本與內建 Space 程式碼不得裸用 localStorage、sessionStorage、
  IndexedDB、`document.cookie`、BroadcastChannel、Cache Storage、
  service worker、WebSocket、XHR/fetch Meowse API、`window.top`；
  唯一例外是範本內 `meowse-storage-core` 標記區段的安全包裝
  （探測＋try/catch＋記憶體 fallback）。
- 持久化走 postMessage bridge：Space 用 `space-action`（資料層
  actions）或 `space-state`（key-value），widget 用
  `window.meowseWidget`。bridge 不可用（新分頁開啟等）時白話提示
  資料不會保存＋下一步，不丟英文原始錯誤、不假裝已儲存。
- 完整盤點與逐項處置見
  [`docs/sandbox-same-origin-audit.zh-TW.md`](docs/sandbox-same-origin-audit.zh-TW.md)；
  檢查是 `tests/v2411_space_sandbox_storage.rs`。

## 測試入口（改哪裡、跑哪條）

| 改動 | 先跑 |
|---|---|
| 任何改動 | `tools/verify_fast.sh`（Windows：`tools\verify_fast.ps1`） |
| 重構／行為不變 | `sh tools/run_all_tests.sh full`（exit 0 才算過） |
| 快速迴圈 | `sh tools/run_all_tests.sh fast` |
| 黑箱行為 | `sh tools/run_all_tests.sh e2e` |
| 模組引用／新依賴 | `python3 tools/check_boundaries.py` |
| 連線／分享／turn 狀態機 | `python3 formal/check_models.py` |
| store 資料形狀 | `cargo test --test v23_invariants` |
| 結構複雜度 | `python3 tools/complexity.py`（目標 ≤ 23.42） |
| 任何文字檔 | `cargo test --test secret_scan` |
| extensions／工具名／全域註冊 | `cargo test --test v245_extension_conflict_rules` |
| Space 範本／Library 沙箱／bridge | `cargo test --test v2411_space_sandbox_storage` |

CI gate 在 `.github/workflows/verify.yml`（fmt/clippy/test/密鑰/
邊界＋python 檢查）；workflow 檔需 repo 擁有者手動貼上才生效。

## PR 流程

1. 從 `main` 開分支，改動聚焦一件事；先寫會 fail 的檢查再修。
2. 跑 `tools/verify_fast.sh`，重構類改動加跑
   `sh tools/run_all_tests.sh full`。
3. PR 說明寫：改了什麼、為什麼、跑了哪些檢查、哪些未實機驗證
   （誠實標「待驗」）。截圖用示範資料，不含個人資訊。
4. 不在 PR 裡夾帶發版動作（tag／release 由 maintainer 處理）。

## 截圖與文件

README 截圖是原生向量 SVG（`docs/screenshots/v024-*.svg`，
由 `tools/gen_readme_svgs.py` 產生）：GitHub 會剝除
SVG 內嵌的 base64 點陣圖，所以不要把 PNG/GIF 包進 SVG。
UI 改版後重跑該 script 更新示意圖，並逐張確認引用路徑存在。

## 授權

MIT（見 `Cargo.toml`）。送出 PR 即同意以 MIT 授權你的貢獻。
