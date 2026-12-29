# Library / Space 沙箱 same-origin 依賴全面盤點

起因：專案看板出現「本機儲存失敗：Failed to read the
'localStorage' property from 'Window': the document is sandboxed
and lacks the 'allow-same-origin' flag」。使用者追問：是不是所有
Library 檔案都要修 allow-same-origin 問題？

**結論：不是把 allow-same-origin 加回去，而是把沙箱內所有
same-origin 依賴逐項接上 bridge、伺服器端內嵌，或誠實降級。**
本文是完整盤點：每項依賴、出現位置、處置、殘留限制。

## 為什麼不放寬 allow-same-origin

Library 裡有公司 wiki 匯出 HTML、第三方頁面、agent 產生的
Space。這些內容一旦拿到 same-origin，就能讀 Meowse 主頁面的
localStorage（含 token）、直接打 Meowse API（讀對話、改設定、
刪檔案）、存取其他 Space 的資料。沙箱 opaque origin 是刻意的
安全邊界：頁面可以跑自己的 script、載入同目錄相對資源，但
拿不到 Meowse 本體。正確修法是讓需要持久化的功能走受限
bridge，而不是拆掉邊界。

## 開啟路徑總覽（先分清在哪個沙箱）

| 路徑 | 沙箱 | bridge | 持久化 |
|---|---|---|---|
| Library 內開啟 Space（iframe） | `sandbox="allow-scripts"` | 有（parent 驗證來源視窗、以開啟中 Space 路徑轉發） | ✅ 存 Meowse data.db／state |
| 「開啟」新分頁看 Space | CSP `sandbox allow-scripts` | 無（沒有 parent） | ❌ 記憶體模式＋白話提示，請回 Library 開 |
| Library 內預覽非 Space HTML | `sandbox=""`（不執行 script） | 無 | 不適用（唯讀預覽） |
| 新分頁看非 Space HTML（wiki） | CSP `sandbox allow-scripts`＋資源收緊 | 無 | 頁面自己的儲存不可用（見下） |
| Library 內預覽 Markdown | 主頁面渲染（renderer 懶載入） | 不需要 | 不適用 |
| 新分頁看 Markdown | CSP `sandbox allow-scripts` 自包含殼 | 無 | 零 fetch 內嵌渲染（v0.24.9） |
| 對話 widget 卡 | `sandbox="allow-scripts"`＋CSP default-src 'none' | 有（meowseWidget） | ✅ 狀態存回對話卡 |
| 獨立檔案開啟範本 HTML（file:// 或一般主機） | 無沙箱 | 無 | ✅ localStorage（本機模式） |

## 逐項盤點

### 1. localStorage — 已修（本次主因）

- 出現位置：6 個 Space 範本（專案看板／會議紀錄／每日簡報／
  待辦追蹤／習慣花園／閱讀書架）的 fallback 儲存。
- 根因：範本先試 bridge，失敗（典型：新分頁開啟、沒有 parent）
  就退回 localStorage；沙箱 opaque origin 下讀 localStorage
  直接 throw，舊碼把英文原始錯誤組進「本機儲存失敗：…」丟給
  使用者，且設定儲存還假裝「已存在本機」。
- 處置：抽出 `meowse-storage-core` 安全包裝（6 範本共用同一
  份）：先探測 localStorage 是否可用、所有存取 try/catch；
  bridge 可用時資料存 Meowse（原行為）；獨立檔案開啟時
  localStorage 本機模式（原行為）；沙箱且無 bridge 時進
  **記憶體模式**——操作照常、資料只留在分頁，頁面頂部橫幅與
  頁尾同時白話提示「變更只留在這個分頁，重新整理就會消失。
  請回 Meowse 的 Library 裡開啟這個 Space，資料才會存進
  Meowse」，設定儲存 toast 也改為誠實文案。英文原始錯誤
  （含 server 回傳的同類訊息）一律轉白話，不透傳。
- 殘留：新分頁開啟的 Space 仍不能持久化（設計如此，見
  postMessage 項）；記憶體模式下示範資料每次重新整理會重種。

### 2. sessionStorage — 無使用，檢查擋新增

內建範本、記帳範例、MD renderer 均未使用；opaque origin 下
同樣 throw。deterministic 檢查禁止裸用（見文末）。

### 3. IndexedDB — 無使用，檢查擋新增

同上。需要結構化持久化請用 Space 資料層（SQLite data.db，
經 bridge actions），不要在頁面內開 IndexedDB。

### 4. fetch / XHR — 已分流處置

- 範本／記帳範例／widget／MD renderer：不 fetch，全部走
  bridge 或伺服器端內嵌（MD 殼 v0.24.9 零 fetch）。
- Library HTML（wiki）新分頁：CSP `connect-src` 只放行自己
  受限連結目錄的 path 前綴，相對靜態資源 `fetch('data.json')`
  可用（preview 回應帶 ACAO）；fetch Meowse API 或外網被 CSP
  擋、API 需主 token 且不給 CORS 標頭。帶自訂 header 的
  fetch 需 CORS preflight，目前不支援（誠實限制）。
- Space 新分頁：CSP 只有 `sandbox allow-scripts`，相對靜態
  資源可載入；fetch API 同樣拿不到 token／CORS，範本不依賴。

### 5. cookie（document.cookie）— 無使用

內建程式碼未使用；opaque origin 下不可用，也不需要——
Meowse 認證走主頁面 token，不進沙箱頁面。

### 6. window.parent / window.top 存取 — 已收斂

- 範本與記帳範例只用 `window.parent.postMessage`（bridge）與
  `window.parent===window` 判斷是否新分頁開啟；不讀 parent
  DOM/location（沙箱下本來就被擋）。
- `window.top` 無使用，檢查禁止新增（防 frame-busting 假設）。

### 7. location / origin 相依邏輯 — 已確認

- 範本以 `location.pathname` 當本機模式儲存 key：獨立檔案
  開啟時穩定；沙箱預覽 URL 含受限連結路徑，但該情境
  localStorage 不可用、走記憶體模式，不受影響。
- `location.origin` 在 opaque origin 下是 `"null"` 字串，
  內建程式碼未使用，檢查禁止新增。

### 8. BroadcastChannel — 無使用

opaque origin 下不可用；跨分頁同步需求請走 bridge＋
Meowse 端資料，不要在沙箱頁面開 BroadcastChannel。

### 9. Cache Storage（caches.*）— 無使用

同上，檢查禁止裸用。

### 10. service worker — 無使用

沙箱頁面不能註冊 service worker；主頁面自己的 service
worker 不在沙箱內、不受影響。

### 11. WebSocket — 無使用（沙箱內）

範本／預覽殼不開 WebSocket；即時更新走主頁面 SSE＋bridge。
檢查禁止範本裸用 `new WebSocket`。

### 12. postMessage bridge 假設 — 已補降級

- Space bridge（`space-action`／`space-state`）：parent 只在
  Library 內開啟時存在，且驗證 `event.source` 是目前開啟的
  Space iframe、路徑以 parent 記錄為準（Space 不能自報路徑
  冒名讀寫其他 Space；伺服器端再過 space 權限閘門，deny 擋
  讀寫、ask 寫入跳核准卡）。
- 新分頁開啟沒有 parent：範本 400ms 逾時後進記憶體模式＋
  白話提示（本次修復）；記帳範例改為白話提示「目前是新分頁
  開啟，沒有 Meowse bridge…請回 Library 裡開啟」，不再只丟
  「bridge 逾時／讀取失敗」。
- widget bridge（`meowseWidget.getState/setState`）：parent
  驗證來源 iframe、狀態存回對話卡；widget 工具說明已補明
  沙箱禁用清單。
- agent 產生 Space 的指引：`meowse_space_create` 工具說明
  明講沙箱 opaque origin、禁用 localStorage 等 API、持久化
  只能走 bridge、bridge 不可用要白話降級。預設空白 Space
  頁面本身無儲存依賴。

### 13. 使用者自帶 wiki / 第三方 HTML — 無法改寫，確認降級

第三方內容的 script 若用 localStorage／IndexedDB／cookie，
在沙箱下會失敗——這是安全邊界的預期行為，不逐檔改寫、
也不為它放寬沙箱。現況降級路徑：Library 內 `sandbox=""`
唯讀預覽（不執行 script、相對圖片可看、外部圖片不自動
載入）；「開啟」新分頁可跑 script 與相對資源，但頁面自己
的儲存不保存。預覽下方文案已補明此限制。需要完整互動與
儲存的頁面，請下載後用瀏覽器直接開檔案，或請 Meowse 把它
改造成 Space（走 bridge 持久化）。

## 檢查（糾正先變檢查）

`tests/v2411_space_sandbox_storage.rs`：

- 靜態掃描 6 範本（安全包裝標記區段外）、記帳範例、MD
  renderer：禁止裸用 localStorage／sessionStorage／
  IndexedDB／`document.cookie`／BroadcastChannel／`caches.`／
  serviceWorker／`new WebSocket`／XMLHttpRequest／`fetch(`／
  `window.top`／`document.domain`／`location.origin`／
  `allow-same-origin`；主 UI 沙箱接線不退化；extension 工具
  說明含沙箱指引；本文件涵蓋全部盤點項。
- node 真跑儲存核心：localStorage getter throw（模擬沙箱）
  時偵測不可用、記憶體 fallback 可讀寫且不 throw；可用時
  真持久化、跨實例讀回、不同 key 隔離；bridge 成功回傳、
  無 parent 逾時白話拒絕、server 英文錯誤轉白話。
- 伺服器端跨 Space 隔離：經 `/api/spaces/action` 寫入 A，
  B 的 list 讀不到 A 的資料。

待併版補登記：本檢查納入 `tools/verify_fast.*`／
`tools/run_all_tests.*` fast 閘門、AGENTS.md 測試入口表新增
一列——撰寫當下這些檔案正被平行任務（identity 即時生效）
修改，避免衝突先不搶改，併版時補上。CONTRIBUTING 已先補
「Space/Library 沙箱」硬規則一節。

## 誠實殘項

- 新分頁開啟 Space 不能持久化是刻意取捨（受限連結 5 分鐘
  過期、把寫入 API 暴露給沙箱頁面 script 會擴大攻擊面）；
  要保存請回 Library 內開啟。
- 真瀏覽器沙箱行為（Chrome／Edge、Windows 真機）未實機
  驗證；node 模擬的是 localStorage throw 與 bridge 協定，
  不是真瀏覽器。
- 使用者既有 Space 檔案（已用舊範本建立的）不會自動更新；
  新建的範本 Space 才含修復。舊 Space 在 Library 內開啟走
  bridge 本來就正常，只有新分頁開啟會看到舊錯誤訊息——
  需要的話請 Meowse 幫忙把該 Space 頁面更新為新版範本碼。
