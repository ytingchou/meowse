# Library HTML / Markdown 預覽（v0.24.8）

公司內部 wiki 匯出的 HTML、以及含 Mermaid 圖表的 Markdown，現在都能在
Library 裡直接預覽，不必先下載或開外部程式。

## HTML 預覽

- **Library 內預覽**：非 Space 的 `.html`/`.htm` 改用沙箱 iframe 渲染
  （不再顯示一堆 HTML 原始碼）。iframe 為 `sandbox=""`——不執行
  script、opaque origin，頁面拿不到 Meowse API、token 與
  localStorage。需要互動（inline script 圖表等）請用「開啟」在新分頁看。
- **新分頁開啟**：走目錄範圍受限連結
  `/api/spaces/preview/<受限連結>/<檔案路徑>`（5 分鐘有效、主 token
  不進 URL）。頁面 URL 本身帶目錄路徑，所以相對路徑
  `<img src="images/x.png">`、相對 CSS/JS/字型/影音都能正確載入。
  回應帶 CSP `sandbox allow-scripts`（opaque origin）加資源收緊：
  script/style 只准同目錄與 inline、`connect-src 'none'`（不能 fetch
  Meowse API 或外網）、`object-src/frame-src/base-uri/form-action 'none'`。
- **相對資源範圍**：受限連結只能讀入口檔所在目錄子樹內的靜態資源
  （圖片/CSS/JS/JSON/字型/影音/PDF 副檔名白名單）；同目錄其他
  HTML/Markdown/文字檔、父目錄、路徑穿越（`../`、編碼、反斜線）
  一律拒絕。Space 的 HTML 維持既有 `sandbox allow-scripts` 與
  bridge 行為，相對資源同樣改走 preview 路徑可載入。
- **外部圖片 click-to-load**：HTML 裡 `http(s)` 絕對 URL 的
  `src`/`poster` 會被改標為點擊才載入（不預設連外網洩漏 IP/追蹤），
  外部 `srcset` 停用、`meta refresh` 移除。沙箱預覽不執行 script，
  外部圖片在預覽中只顯示替代文字；新分頁開啟後點擊圖片才載入。
- **原始碼/編輯**：預覽下方「原始碼」可切回原始碼檢視，「編輯」先切
  原始碼再開既有編輯器，儲存路徑與版本快照行為不變。

## Markdown 預覽（含 Mermaid）

- `.md`/`.markdown` 在 Library 渲染預覽：標題、清單（含勾選框）、
  表格、程式碼區塊、引言、分隔線、連結、圖片、粗體/斜體/刪除線。
  原始碼/編輯切換同上。
- **相對圖片**與 HTML 同一套目錄範圍機制解析；**外部圖片**
  click-to-load；`javascript:` 等危險連結擋下；raw HTML 一律
  escape 不渲染（防 XSS）。
- **Mermaid**：` ```mermaid ` 區塊離線渲染成 SVG。官方 mermaid
  函式庫完整版約 2.5MB（gzip 約 800KB）且專案硬規則不新增外部
  依賴、公司內網連不到 CDN，因此改自製精簡子集渲染器
  （`assets/js/15-library-preview.js`，約 13.8KB、gzip 約 5.4KB），
  以 `/assets/library-preview.js` 懶載入——只在預覽 Markdown 時載入，
  不進主頁面首載（主頁面 gzip 本版約 +0.9KB）。支援圖型：
  - `flowchart`/`graph`（TD/TB/LR/RL/BT、節點形狀
    `[] () {} (()) [[]] >]`、邊標籤 `-->|標籤|` 與 `-- 標籤 -->`、
    鏈式連接、subgraph 標題、回邊）
  - `sequenceDiagram`（participant/actor 別名、`->>`/`-->>` 等訊息、
    Note）
  - `stateDiagram` 基本形（以 flowchart 方式呈現）
  - 其他圖型（gantt、classDiagram、erDiagram、pie 等）誠實降級：
    顯示「尚未支援離線渲染」加原始碼，不假裝渲染。
  安全比照 mermaid `securityLevel: strict` 方向：標籤文字一律
  escape、`click`/連結指令忽略、圖表內不產生可執行連結。
- **新分頁開啟 Markdown**：同樣走 preview 連結，回渲染殼頁面
  （CSP sandbox + 懶載入本機 renderer + 相對圖片），
  `?raw=1` 可看原始 Markdown。

## 檢查

`tests/v248_library_preview.rs` 納入 fast 閘門：真 App API 驗證相對
圖片/CSS/JS 載入、穿越與越界拒絕、CSP 沙箱斷言、外部圖片改寫、
Markdown 殼與懶載入 asset、主頁面不內嵌 renderer；renderer 純邏輯
以 node 真跑（Markdown 渲染、Mermaid flowchart/sequence、XSS
escape、外部圖片 click-to-load、不支援圖型降級）；前端接線守衛
（sandbox 空值、原始碼/編輯保留、Space bridge 不退化）。
真瀏覽器目視（wiki 匯出 HTML 實際版面、Windows 真機）待實機驗證。
