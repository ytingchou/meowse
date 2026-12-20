# Meowse（喵斯）v0.2.0

Rust + [Pi Coding Agent](https://pi.docs-zh.com/en/docs/latest/rpc) 打造的本地個人助理：單一執行檔、Linux + Windows、免安裝、local-first、資料只存本機。名字 = Muse + meow。

底層 agent 是 Pi 正式 RPC 模式（`pi --mode rpc`，JSONL over stdin/stdout）。Meowse 負責 UI、記憶、目標、排程、子代理、成果庫、核准卡與模型路由；模型推理與工具執行由 Pi 負責。

> 與 Muse 的體驗對齊程度、差異與誠實取捨，見 [docs/parity.zh-TW.md](docs/parity.zh-TW.md)。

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
| `meowse [--port N] [--no-open] [--demo]` | 啟動 server + 開瀏覽器 |
| `meowse doctor` | 檢查 Pi 路徑/版本/可用模型/路由結果/資料目錄/埠/extension |
| `meowse ask "問題" [--deep\|--fast]` | 一次性 prompt，輸出到終端 |
| `meowse export [路徑]` / `meowse import <路徑>` | 備份匯出/還原（含記憶、目標、排程、對話） |
| `meowse install-extension` | 安裝核准閘門 extension 到 `~/.pi/agent/extensions/` |
| `meowse --version` | 版本 |

環境變數：`MEOWSE_HOME`（資料目錄）、`MEOWSE_PI`（pi 完整路徑）、`MEOWSE_PORT`、`MEOWSE_TOKEN`、`MEOWSE_DEMO=1`。

## 模型設定（Opus 5.5 / Sonnet 5.5）

Meowse 不發明 provider model ID。啟動時用 Pi RPC `get_available_models` 讀你 Pi 現有設定（LiteLLM / 既有 provider）的模型清單，再依 pattern 模糊匹配：

- **deep**（複雜/長任務）：pattern 預設 `opus 5.5`
- **fast/standard**（一般任務）：pattern 預設 `sonnet 5.5`

匹配規則：id/name 正規化後比對家族名與版本號（`5.5`/`5-5` 都算命中）；只有舊版時選同家族最新可得並在 UI 標示「部分命中」；完全沒命中時 fallback 清單第一個並誠實標示。pattern 可在設定頁改。

路由：`auto` 依複雜度自動選（長輸入、架構/重構/分析等關鍵字、多步驟 → deep；其餘 fast），也可手動覆寫 deep/fast；thinking level 可調（off/minimal/low/medium/high/xhigh/max，依模型支援）。每次路由都記錄理由，在設定頁「用量與路由」可查。

## 資料目錄

- Linux：`~/.meowse`；Windows：`%APPDATA%\Meowse`（`MEOWSE_HOME` 可覆寫）
- `data.json`：對話/目標/排程/Feed/Ideas/Inbox/子代理/用量（原子寫入）
- `SOUL.md` / `USER.md` / `MEMORY.md` / `AGENTS.md` + `memory/`（每日筆記、people/、groups/）：啟動 session 時以 `--append-system-prompt` 注入；UI 可看/編輯/搜尋
- `workspace/spaces/`、`workspace/library/`：agent 交付物（HTML/Markdown/檔案），UI 內預覽/下載
- `skills/`：內建 5 個 skill 範本（晨報、週報、檔案整理、網頁研究、記憶整理），可自行修改/新增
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
| Skills/Connectors | 掃描 Pi skills 目錄 + `~/.meowse/skills` 列表；5 個內建範本；connector 設定框架（MCP 範本，誠實標示未連接） | ⚠️ Skills 列表 ✅；Connectors 僅設定框架，尚未真的接 MCP |
| 核准與安全 | Pi extension 攔截危險 bash/敏感寫檔 → extension UI confirm 核准卡；localhost + 隨機 token；密鑰欄位遮罩、不進記憶/日誌 | ⚠️ extension 已附、核准卡流程 fake-pi 驗證；真 Pi 上 extension 攔截未實機驗證 |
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
   ├─ data.json（原子寫入）+ 記憶 Markdown 檔 + workspace/
   │  JSONL over stdin/stdout（LF 分隔，U+2028 不誤切）
Pi Coding Agent（pi --mode rpc）
   └─ 模型（你的 LiteLLM/provider：Opus 5.5 deep / Sonnet 5.5 fast）、工具、skills、extensions
```

依賴策略：只用 `serde` + `serde_json`，其餘 std（手寫 HTTP/SSE、thread-per-connection、JSON 檔儲存不用 SQLite），利於 Windows 交叉編譯與公司離線環境。時區以固定偏移計算（預設 UTC+8，設定頁可改），不依賴系統 tz 資料庫。

## 從原始碼建置

```bash
cargo build --release            # Linux
cargo test                       # 單元 + 整合測試（含 fake-pi）
rustup target add x86_64-pc-windows-gnu
cargo build --release --target x86_64-pc-windows-gnu   # 需 mingw-w64 linker
```

附 GitHub Actions workflow（`.github/workflows/build.yml`）：push tag `v*` 時在 CI 產出 Linux binary + Windows exe。

沒有 Pi 也能測：`tools/fake-pi.py` 是 Pi RPC 模擬器（串流/tool 事件/confirm 核准/U+2028 framing），`MEOWSE_PI=/path/to/fake-pi-wrapper meowse` 即可跑完整流程。

## 誠實未驗證清單（v0.2.0）

v0.1.0 已完成並驗證（本機）：Linux release build、Windows 交叉編譯出 exe（PE32+）、`cargo test` 全過（framing U+2028、模型匹配、cron、記憶搜尋、HTTP API、fake-pi 串流+tool+confirm 往返）、DEMO 模式與 fake-pi 模式 HTTP/SSE E2E、doctor/ask/export CLI。

v0.2.0 已驗證（本機）：`cargo test` 全過（新增反應 toggle、跨對話搜尋、身分驗證、首頁概覽、草稿、Feed 背景產生、Inbox 全部標已讀、Doctor 的單元＋整合測試）、UI JS 語法與 markdown 渲染器（XSS 轉義／表格／程式碼複製鈕）node 實測、DEMO 模式 curl 實測主要新 API。未驗證：瀏覽器實機視覺（桌面／手機版面、主題、抽屜、語音）需在真實瀏覽器目視確認；真 Pi 整合與 Windows 實機同 v0.1 清單。

已實作未實機驗證：
- 真 Pi 整合（開發環境沒有 Pi；RPC 協定依官方文件實作，fake-pi 驗證了協定路徑，但真 Pi 的事件細節、provider 模型清單、`--append-system-prompt` 行為需在你的環境跑 `meowse doctor` 確認）
- Windows 實機執行（exe 已交叉編譯產出，未在 Windows 上跑過；pi.cmd 路徑搜尋、%APPDATA% 資料目錄為程式碼邏輯）
- 核准閘門 extension 在真 Pi 上的攔截（`meowse install-extension` 後請先用 `rm -rf /tmp/test` 類指令驗證會跳卡）
- 語音 STT/TTS（依瀏覽器）、排程長時間運行、圖片附件送真模型

未做（含原因）：
- Connectors 真連接（MCP client）：v0.1 先給設定框架，避免假裝已連；後續版本接
- 手機 app / 雲端同步 / Meta 帳號整合：本地架構做不到，見對照表
- Linux binary 為 glibc 動態連結（需相對新的 glibc）；musl 靜態版可由 CI 或 `cargo build --target x86_64-unknown-linux-musl` 產出

## 安全須知

- 只綁 `127.0.0.1` + 隨機 token；不要把 port 轉發到外網。
- agent 能操作本機檔案與指令，核准閘門 extension 強烈建議安裝（`meowse install-extension`）。
- 密鑰不要寫進記憶檔；設定頁的密鑰欄位會遮罩顯示。
