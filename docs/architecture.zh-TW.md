# Meowse 架構（v0.24.0 重構後）

給人與 AI 的架構圖。模組職責與加功能路徑以 `AGENTS.md` 為準；
本檔講形狀與資料流。

## 總形狀

單一執行檔（Rust，依賴只有 serde/serde_json）、local-first、
免安裝。前端 HTML/CSS/JS 編譯期 `include_str!`/`concat!` 內嵌，
無 build step、無外部請求。模型走本機 Pi Coding Agent（RPC），
工具執行一律回 Meowse server 過權限閘門。

```
┌──────────────────────────────────────────────────────────────┐
│ 瀏覽器 UI（內嵌 HTML，assets/shell + *.css + js/01..14）      │
│   fx 閘門 01-effects.js：DOM/事件/計時器/瀏覽器 API 單一入口  │
└──────────────┬───────────────────────────────▲───────────────┘
        HTTP /api/*（token）              SSE /api/events
┌──────────────▼───────────────────────────────┴───────────────┐
│ meowse binary                                                │
│  main（CLI/serve/doctor）→ http（自製 server）                │
│    → app::api handle_api 分派（只分派，<100 行）              │
│      → api_chats / api_plan / api_spaces / api_tools /       │
│        api_settings / api_v11 → v20 / v13 / v12（世代模組）  │
│  app 領域：chat / agent_tools / approvals / network /        │
│            schedule / settings / integrations / space /      │
│            status / memory / backup / web                    │
│  基礎：store（本地資料） pi（Pi RPC） mcp（MCP client）       │
│        browser（CDP） desktop（匣/通知） util（葉子）        │
│  ┌────────────────────────────────────────────────────────┐  │
│  │ effects 閘門：檔案/spawn/thread/網路/env/exit/log     │  │
│  │ MEOWSE_EFFECTS_AUDIT=1 時高風險動作印 [effects] 一行   │  │
│  └────────────────────────────────────────────────────────┘  │
└──┬──────────────┬──────────────┬──────────────┬──────────────┘
   ▼              ▼              ▼              ▼
 本地檔案      Pi 程序        MCP server     本機瀏覽器
 (store/journal) (extensions/*.ts 工具註冊，執行回 /api/agent/tools)
```

## 資料流

### 對話回合

```
UI 送訊息 → POST /api/chats/:id/messages（api_chats）
  → app::chat 建 session、spawn/重用 Pi（pi::session RPC）
  → Pi 串流事件 → chat::session on_agent_event 狀態機
  → SSE broadcast（/api/events）→ UI 04-chat.js 渲染（fx 閘門寫 DOM）
  → finalize（chat::finalize_oneshot）：存訊息、citations、通知
```

處理中切換/重整的狀態延續靠 server 端 StreamBuf + SSE 補齊，
不在前端猜（見 docs/conversation-continuity.zh-TW.md）。

### Agent 工具

```
Pi 呼叫工具 → extensions/meowse-agent-tools.ts（meowse_ 前綴）
  → POST /api/agent/tools（token + chatId 擁有權驗證）
  → app::agent_tools 分派（tools_core / tools_platform）
  → 破壞性工具先過 approvals 核准卡；背景執行直接拒絕
  → 結果回 Pi，citations 記在訊息上
```

### 副作用

所有高風險動作（寫/刪檔、spawn、網路連線、開瀏覽器、exit、env、
log）只經三層閘門：Rust `src/effects.rs`、JS
`assets/js/01-effects.js` fx 區段、TS extensions env 包裝。
閘門是逐字轉呼叫，不改錯誤型別/訊息/時序；審計方式見 AGENTS.md。

### Network（助理連線）

```
邀請碼（network::invite）→ 對方接受 → 雙向 HTTP（LAN/VPN 直連，
無雲端 relay）→ 傳訊/分享（network::deliver）→ 分享先問閘門
（pending_shares，確認才匯入）→ 密鑰存加密憑證庫（network::secrets）
```

### 排程

```
schedule 定義/驗證 → scheduler 執行（running 登記 RAII 防重疊）
  → 背景回合（chat）→ 結果進 Inbox/通知（desktop）
```

### 更新檢查（v0.24.3）

```
設定＞一般（11-settings-general）→ PUT /api/update（api_settings 驗證）
  → update.json（v10::update_source 設定/遷移；舊設定遷移為未設定+關閉）
手動檢查/每日自動（預設關）→ app::settings::desktop_update
  → v10::check_update（未設定零請求）
  → 私人 GitLab releases/tags | 私人 Azure tags | manifest JSON
  → v10::update_http（effects 閘門 + OS TLS；跨主機 redirect 剝認證）
下載/套用 → v10::update（SHA256 校驗/備份/替換）→ v14 pending 回退
認證：env 變數或 vault 條目（只存引用名稱；vault 值由 app 層解鎖後傳入）
```

## 邊界規則

- 模組引用白名單：`tools/check_boundaries.py` R1，新增邊先登記。
- 外部依賴白名單：同檔 R2（std/serde/serde_json/crate）。
- extensions env 白名單：R3（只准 `MEOWSE_*`）。
- assets 禁 alert/裸 prompt/eval/confirm（主 UI）：R4。
- src 禁 dbg!/todo!/unimplemented!：R5 + clippy deny。
- 函式 <150 行、檔案 <800 code 行；量測 `tools/complexity.py`。

## 前端組裝順序（行為的一部分）

`src/app/api.rs` 的 `INDEX_HTML` concat 順序：
shell/head → base/components/responsive CSS → shell/body →
js/01-effects（fx 閘門，先定義）→ 02-ui → 03-nav-chat →
04-chat → 05-composer → 06-views → 07-library → 08-data →
09-status → 10-settings → 11/12/13 設定分頁 →
14-palette-init（啟動）→ shell/tail。
JS 未 IIFE、共用全域作用域，順序不可任意調換。
