# Meowse 功能盤點：與 Muse bot 的對齊對照

"> **v0.13 更新（2026-12-21）**：Spaces 資料層＋本地資料庫——OS 內建 SQLite dlopen FFI（Linux libsqlite3.so.0／Windows winsqlite3.dll，零新依賴、缺庫誠實報錯不降級）；使用者資料庫 workspace/databases/*.db＋db_create/list/schema/query（唯讀）/execute（核准卡、DROP 強警告）工具＋Library > Databases 管理 UI＋對話資料庫卡；Spaces 結構化 records/actions（manifest schema/actions 宣告、sidecar data.db、postMessage space-action bridge、space allow/ask/deny 權限、agent space_records_*/space_actions_* 工具、space_create 一併建表）；版本快照與備份含 db；記帳範例 space 種子。completion-100 新增 6.16–6.21 全 ✅（總數 182、本地名目 100%、風險調整 88.6%、全功能 90.9%）。誠實差異：分享/公開連結仍 ☁️ 雲端天花板（匯出替代）；manifest 為自訂形狀對齊語意。未驗證：Windows winsqlite3 實機、真 Pi db/space 工具、公司機器 libsqlite3。

> **v0.12 更新（2026-12-21）**：100% 收尾版——completion-100 清單 ⬜16＋🟡14 全清零，本地名目 100%（143/143，風險調整 88.8%，🔬 未實機 32 項；全功能 90.6%，☁️ 33 項雲端替代結案、無新增簽核）。本版完成：MCP OAuth 2.1 PKCE/mTLS/系統吊銷檢查/sampling-roots-elicitation、加密憑證庫＋OS keychain、Telegram 自架通道、媒體生成偵測＋本地 TTS/Podcast/影片抽幀、workflow 編排、子代理即時進度、聊天 ZIP 匯入、語意向量、預算警戒、桌面工具、結帳卡/瀏覽器租約、單例鎖、i18n 深層、WCAG 對比量測。未驗證：真 OAuth/mTLS server、真 Telegram、keychain/DPAPI、Windows 全組。

> **v0.10 更新（2026-12-21）**：新增 docs/completion-100.zh-TW.md 檢查清單（176 項逐項狀態＋證據，後續版本依據；本地名目 78.5%、風險調整 72.2%、全功能 73.0%，分母與舊盤點不同不可直接相減）。本版完成：自我改進語意化（Pi fast 合併/矛盾/偏好/relationships/alignment，逐字驗證套用、無 Pi 降級明示）、文件產出管線 document_create（PDF/DOCX/XLSX/CSV/PPTX/HTML 本地手寫＋自檢＋Library＋文件卡）、Skills 管理 UI（啟停真影響注入/版本/來源/預覽/匯入匯出）、更新機制（GitHub 檢查可關/離線報錯/下載 checksum/備份替換回退）、無障礙+i18n 第一批（ARIA/focus trap/zh-TW-en 主要字串）。未修：MCP OAuth、語音轉錄、PWA/ntfy、備份加密、HTML widget/Letter/地圖卡。未驗證：真 Pi 語意品質、真 Office 開檔、Windows 更新替換。
>
> **v0.9 更新（2026-12-20）**：依 gap-audit-v0.8 逐項修——journal 快照落後（desktop/徽章/doctor 精確讀取）、下載 Ask 事後放行、mTLS/CRL/OCSP 未支援明確報錯、PowerShell/cmd 破壞 pattern 跳卡、核准歷史 append-only＋Always allow 範圍授權可撤銷、附件二進位落盤 Library（checksum）、圖片落盤、聽寫游標插入不覆寫、錄音手動開始/停止 120 秒上限（未轉錄誠實標示）、子代理 handoff 喚醒主 agent、web_fetch/web_search OS TLS 直連、外部內容 injection 圍欄、結構化卡片第一批（card_list/card_agenda/card_options，選項一鍵回覆送回 agent）、Feed 品味摘要 memory/TASTE.md 注入、記憶 claim 出處鏈可查可糾正。長對話為分頁渲染（非真虛擬化）。未修：HTML widget/Letter/地圖卡、語音轉錄引擎、mTLS/CRL/OCSP、MCP OAuth/sampling。未驗證：真 Pi、Windows 實跑、真麥克風、公司 MCP。

> **v0.7 更新（2026-12-21）**：信任修復＋工具二波＋常駐。已修：agent goal/tracking/subagent/feed/ideas 工具＋對話三型卡、子代理真 Stop、Feed Why/taste、Permissions Spaces Ask（讀放行/寫跳卡）/Schedules Ask（Inbox 等手動核准）/connector Ask、Browser 四權限接真 API（下載 Ask 不可預判：背景擋、前景跳卡）、Identity 搜尋 bug、語音真存音檔（未轉錄誠實標示）、space postMessage bridge（parent 驗證來源、路徑不自報）、備份含 workspace＋checksum 完整性驗證、桌面常駐雙平台（匣/autostart/quick-chat/原生通知落 Inbox、暫停主動 gate）、密鑰掃描進 cargo test。誠實限制：handoff 不喚醒主 agent、Wayland 無全域快捷鍵（綁 `meowse quick-chat` 替代）、Windows 未實機、資料層仍 JSON 全檔重寫、HTTPS MCP 未支援。

> **v0.6 更新（2026-12-20）**：主動層通電＋假設定/假宣稱清零（依 audit 盤點 P0 四組）：proactive/免打擾/mute 真生效、巡邏/Feed/Ideas/每日萃取預設啟用＋變化偵測、agent 排程/記憶工具閉環（extension＋排程卡）、真 TF-IDF、forget 擴掃真刪、注入配額保尾段＋people/groups INDEX＋session 刷新、失敗重試誠實通知、once 遲到補跑、未讀徽章。P1 未修：資料層 SQLite/journal、Pi 程序生命週期（zombie/LRU）、常駐化（開機自啟/系統匣）、hook 強化、前端虛擬化、HTTP gzip/keep-alive。真 Pi 工具呼叫/Windows/長巡邏未驗證。

> **v0.5 更新（2026-12-20）**：依使用者定調「先 1:1 複製整個 Muse bot 功能、之後再客製化」，UI 全面重寫為 Muse 形狀（rail＋置中 chat＋狀態面板＋Settings 對話框＋手機五分頁），並補齊 Feed brief/intro/Love、Ideas 背景策展、Goals 子目標/簡報/check-in、排程 run history/hooks/回原對話、Library pin/trash/版本/space 狀態、記憶匯入/forget、Permissions 逐項管理等缺口。逐項對照、本地替代與雲端做不到原因見 [ui-parity.zh-TW.md](ui-parity.zh-TW.md)；Windows 匣/全域快捷鍵排 v0.5.1。以下為 v0.2 盤點原文（v0.3/v0.4 更新註記保留）。

> **v0.4 更新（2026-12-20）**：本機瀏覽器自動化已實作——CDP 直連使用者自己的 Chrome/Edge（手寫 WebSocket、不用 Playwright、獨立 profile、headed 接管、per-site allow/ask/deny、password/結帳停下跳卡、evaluate 擋 cookie/storage、下載進 Library）。下方瀏覽器相關列已更新為 v0.4 狀態；細節見 [browser.zh-TW.md](browser.zh-TW.md)。
> **v0.3 更新（2026-12-20）**：Connectors 方向已定案並實作——只做公司內 MCP 真連（stdio＋streamable HTTP、tools、allow/ask/deny、背景開關），外部雲端 connectors／OAuth 目錄刻意不做。下方 Connectors/MCP 相關列已更新為 v0.3 狀態；細節見 [mcp.zh-TW.md](mcp.zh-TW.md)。其餘分類仍為 v0.2 盤點。
> 盤點日期：2026-12-20。目的：讓 Meowse 跑起來「像使用 Muse bot 一樣」——UI/UX 殼層、資訊架構與日常操作習慣對齊；雲端專屬能力誠實標示，不假裝。
>
> 依據：`~/docs/` 下 Muse 官方文件（`muse.md`、`client-surfaces.md`、`feed.md`、`ideas.md`、`goals.md`、`spaces.md`、`artifacts.md`、`files-and-library.md`、`memory.md`、`voice.md`、`media.md`、`browser.md`、`connectors.md`、`chat-connections.md`＋`chat-connections/whatsapp.md`、`scheduling-and-watching.md`、`calls-texts-notifications.md`、`payments-and-purchases.md`、`privacy-and-credentials.md`、`self_improvement.md`、`data-handling.md`，`devices/` 略讀：phone／Mac／Windows／Home Link／glasses／Quest／Charm／gadget／Tailscale）。
> Meowse 現況依據：`README.zh-TW.md`（v0.1.0）、`assets/index.html`（1,004 行單檔 UI）、`src/app.rs` API 路由（chats／goals／schedules／feed／ideas／inbox／subagents／spaces／memory／skills／connectors／config／usage／export／import／help／events SSE／status／health）。
> 本文件只做盤點與 v0.2 補齊建議，不代表已實作；「v0.2 補齊方式」欄是建議做法，實作時以該欄為規格起點。

**圖例**

- **有**：v0.1 已實作且路徑完整（可能未實機驗證，README 已另列）。
- **部分**：有骨架或近似功能，但與 Muse 的體驗／語意有落差。
- **沒有**：v0.1 無此功能。
- **☁️ 雲端專屬**：依賴 Meta 帳號、雲端 VM、原生 app、裝置配對或第三方平台授權，本地 clone 原則上做不到同等體驗，只能給替代方案。

---

## 摘要

### Muse 功能總覽（18 類）

Muse 不是單一聊天視窗，而是一個「個人 agent + 專屬雲端電腦 + 多端 app」的產品。文件歸納出的功能面如下：

| # | 分類 | Muse 的核心形狀 |
|---|---|---|
| 1 | 對話體驗／UI 殼層 | 五大分頁 Chat／Feed／Ideas／Goals／Library；主對話＋side chats；頭像狀態面板（Activity／Approvals／Upcoming／Identity）；全域搜尋 Cmd+K；核准卡；選項 chips／widgets／卡片；深淺色主題 |
| 2 | 記憶與身份 | MEMORY／USER／SOUL／IDENTITY 檔案＋每日筆記＋people/groups 頁；語意搜尋與出處；記住／更新／忘記；匯入其他 AI 記憶與聊天匯出 |
| 3 | 目標與追蹤 | Goals（可巢狀一層子目標）、進度日誌、goal 簡報（letter）、追蹤事項（承諾／預約／交付）、goal 專屬排程 |
| 4 | 排程、Watching／Hooks、主動與通知 | cron 排程（輪詢式 watching）、事件 hooks、執行歷史、主動訊息（proactive editions）、手機 push、核准 push |
| 5 | 子代理與背景工作 | 背景子代理平行執行、結果回主對話、Activity 活動日誌可停止、長任務不阻塞聊天 |
| 6 | Spaces／Artifacts／Library／檔案 | Spaces（靜態頁／互動 app 含自己的資料庫、版本還原、釘選、發布分享）、文件／試算表／簡報／PDF、Library 分類瀏覽、System Files、30 天回收桶、公開下載連結 |
| 7 | Feed | 依 brief（一段文字指令）由背景程序定期寫的個人報紙；口味學習；Love／Discuss／Why／刪除／排序；新用戶入門帖 |
| 8 | Ideas | 背景程序依興趣產生的建議卡；「Let's do it」一鍵執行；略過、過期退休、starter ideas |
| 9 | 語音與媒體 | 聽寫、語音訊息轉錄、即時語音對話（部分帳號）、圖片生成／編輯、短影片（含合成聲音）、TTS／podcast、頭像生成 |
| 10 | 瀏覽器與網路研究 | 雲端瀏覽器（多視窗／分頁、登入狀態保留、接管、CAPTCHA 處理、下載）、Chrome 擴充（用使用者自己的 Chrome）、搜尋／抓頁、網站權限 Allow/Ask/Deny |
| 11 | Connectors／Skills／Muse Mail | 連接器目錄（Gmail、Calendar、Drive、Facebook、Instagram、Messenger、Threads、Spotify、GitHub 等 OAuth 帳號）、per-action 權限、背景同步開關、Skills 技能包、Muse 專屬信箱 |
| 12 | 聊天通道 | WhatsApp side chat（與 Muse 本人聊）、Instagram 內 Muse；同一 agent／記憶／連接帳號跨通道 |
| 13 | 裝置 | 手機配對（健康、通知、簡訊、聯絡人／日曆、鬧鐘、位置提醒）、Mac／Windows app 配對（本機檔案、app 操作、截圖／相機、剪貼簿）、Home Link 智慧家庭橋、眼鏡／Quest／Charm／Gadget、Tailscale |
| 14 | 支付與購物 | Wallet（Link／Shop Pay／PayPal）、購物搜尋目錄、結帳核准／預核准、Link 購物保障、訂票／訂房／訂餐等交易技能 |
| 15 | 隱私、憑證、權限與核准 | Secure Vault 儲存登入、一次性驗證碼保護流程、per-site／per-connector／per-task 權限、核准歷史、資料匯出／Reset、AI 訓練 opt-out、confidential VM |
| 16 | 自我改進 | 七個背景整理工作：記憶、關係（people/groups）、目標、購物偏好、旅遊偏好、對齊合成、skill 改進；每日自動維護 |
| 17 | 模型、訂閱、用量 | Muse Spark／Wonder 模型分工、訂閱方案與用量額度、top-up、邀請／推薦碼 |
| 18 | 平台、安裝與同步 | iOS／Android／Web／Mac／Windows app、主畫面 widgets、share extension、跨裝置同步、Quick chat 全域快捷鍵、系統匣／選單列常駐、全域聽寫 |

一句話：Muse 的「像」不只來自聊天，而是**五分頁殼層＋頭像狀態面板＋核准卡＋背景工作（排程／Feed／Ideas／自我改進）＋成果進 Library** 這套日常節奏。Meowse v0.1 已有底層能力（串流、記憶、目標、排程、子代理、成果庫），主要落差在殼層資訊架構與「背景自動發生」的那一層。

### Meowse 原本主要缺口 Top 10（v0.1 現況）

| 排名 | 缺口 | 現況證據 | 影響 |
|---|---|---|---|
| 1 | **UI 殼層不像 Muse**：11 個分頁平鋪（對話／目標／排程／Feed／Ideas／Inbox／子代理／成果庫／記憶／Skills／設定），Muse 是 5 分頁（Chat／Feed／Ideas／Goals／Library）＋側欄 spaces＋頭像狀態面板 | `index.html` 的 `TABS` 陣列；無頭像、無 Activity／Approvals／Upcoming／Identity 面板 | 第一眼就不像；排程／子代理／Inbox 這些 Muse 藏在 Activity／Upcoming 的東西被攤在主導覽 |
| 2 | **沒有全域搜尋與鍵盤流**：無 Cmd+K quick-search（對話＋成果＋檔案＋目標）、無 Cmd+J／Cmd+,／Esc 停止等快捷鍵；對話搜尋只搜標題側欄 | 只有 `#chatSearch` 搜對話清單、記憶關鍵字搜尋 | 找舊對話／檔案的習慣與 Muse 完全不同 |
| 3 | **對話細節不足**：無主對話 vs side chat 區別、無釘選、無引用回覆、無反應（heart）、無刪除自己訊息、無訊息分享、Markdown 無表格／圖片、無程式碼複製鈕、無引用來源（citations）呈現、選項 chips 靠解析文字尾巴「選項：」 | `md()` 僅標題／清單／粗斜體／連結／code block；`parseOptions()` 文字解析 | 聊天手感粗糙；agent 給的結構化卡片（選項、清單、地圖、agenda）無呈現層 |
| 4 | **Connectors 方向**：v0.2 時只有設定框架；**v0.3 已真連公司內 MCP**（stdio＋streamable HTTP、tools/list+call、逐工具 allow/ask/deny、背景開關、UI 管理與試呼叫、CLI／doctor），外部雲端 OAuth 目錄刻意不做 | `docs/mcp.zh-TW.md`；UI「Skills/MCP」頁；`meowse mcp list/test/tools/call` | 公司內網服務（GitLab／Jira／檔案／資料庫唯讀）可真用；Gmail／社群等雲端帳號仍不連，是定位取捨非缺口 |
| 5 | **瀏覽器能力**：v0.2 時沒有；**v0.4 已做本機瀏覽器**（CDP 直連 Chrome/Edge、獨立 profile 登入狀態、接管卡、下載進 Library、per-site 權限） | `docs/browser.zh-TW.md`；UI「瀏覽器」分頁；`browser_*` 工具 | 查價/填表/內網系統可用；雲端瀏覽器與 CAPTCHA 代解仍不做（本地替代） |
| 6 | **Feed／Ideas 是手動 CRUD，不是背景產生**：無 brief、無口味學習、無 Love／Discuss／Why、無自動排程產生；Ideas 無背景策展、無過期／略過語意、無 starter 卡 | `/api/feed`、`/api/ideas` 皆為手動新增＋刪除；Feed 表單是「手動新增一則」 | Muse 的 Feed／Ideas 是「打開就有新東西」；Meowse 要使用者自己填，節奏相反 |
| 7 | **Goals 太薄**：無子目標、無追蹤事項（tracking）獨立概念、無 goal 簡報、無 goal 專屬排程、無拖曳排序、完成／重開之外無狀態線 | Goal 結構只有 title／detail／status／logs | 長期目標的「有人幫我盯著」感不存在 |
| 8 | **Spaces／Library 太薄**：只有檔案列表＋iframe 預覽；無互動 app 資料庫、無版本還原、無釘選／排序／搜尋／多選刪除、無文件編輯（Markdown／簡報）、無回收桶、無發布分享連結、無 System Files 概念分層 | `/api/spaces`＋`/api/spaces/file` 唯讀取檔 | agent 做的東西「交付感」弱；成果庫像檔案總管，不像 Library |
| 9 | **記憶只有檔案編輯＋關鍵字搜尋**：無語意搜尋、無 claim 出處／取代關係、無「忘記」清理流程、無匯入記憶／聊天匯出、people/groups 不會自動維護、無自我改進背景工作 | `/api/memory/files|file|search`；記憶靠 agent 依規則自行更新 | 用久了記憶會髒；「你怎麼知道的／忘掉這件事」答不出來 |
| 10 | **排程／主動／通知不完整**：無執行歷史（runs）、無 hooks 事件觸發、無主動訊息節奏、無 push（關掉瀏覽器就收不到）、排程結果只進 Feed／Inbox 不回原對話、無核准的 standing permission 管理 | Schedule 只有 next/last/missed；通知靠 UI toast＋Inbox badge | 「它在我不在時幫我做事並通知我」只做到一半 |

Top 10 之外但同樣明顯：語音只有瀏覽器 STT/TTS（無即時語音對話、無語音訊息轉錄管線）；無圖片／影片生成；無頭像與 Identity；無主題（深／淺色）設定；無 WhatsApp／IG 通道 ☁️；無裝置配對 ☁️；無 Wallet 支付 ☁️；無電話／簡訊 ☁️。這些在下方分類表逐項標示。

### v0.2 對齊原則（建議）

1. **先對齊殼層，再補能力**：五分頁（對話／Feed／Ideas／目標／成果庫）＋左側 icon rail／側欄（side chats＋spaces）＋頭像狀態面板（Activity／Approvals／Upcoming／Identity），排程／子代理／Inbox／記憶／Skills 收進面板與設定，不再平鋪主導覽。
2. **背景自動發生**：Feed 依 brief 排程產生、Ideas 背景策展、記憶整理與關係頁維護做成內建排程範本（預設啟用、可關），讓「打開就有新東西」成立。
3. **核准與權限成形**：核准卡統一呈現（做什麼、影響範圍、Allow once／Always allow／Deny）、standing permissions 清單可撤銷、核准歷史可查。
4. **本地做得到的做真**：MCP client 真連、瀏覽器自動化走本機（Pi 工具／使用者自己的 Chrome）、Library 補齊釘選／搜尋／版本／回收桶。
5. **雲端專屬誠實標示**：凡 ☁️ 項目在 UI 與 README 明說做不到與替代方案，不做假按鈕。

---

## 分類對照表

### 1. 對話體驗／UI 殼層

| Muse 功能 | Meowse 現況 | v0.2 補齊方式 | 做不到的原因與替代方案 |
|---|---|---|---|
| 五大分頁 Chat／Feed／Ideas／Goals／Library（手機底部列、Web 左側 rail，可拖曳排序、與 spaces 區互移，Chat 固定第一） | 部分：11 分頁平鋪側欄，不可排序 | 主導覽收斂為五分頁；排程→Upcoming、子代理／Inbox→Activity、記憶→Identity、Skills／Connectors→設定；分頁順序存 config 可拖曳；窄視窗改底部列（前五＋更多） | — |
| 主對話（不可刪除）＋side chats（依主題分開、釘選／改名／封存／刪除、無群聊） | 部分：多對話可新增／改名／封存／刪除／搜尋標題，無主對話概念、無釘選 | 指定一個「主對話」置頂不可刪；其餘為 side chats 加釘選；側欄分「主對話／Side chats／Spaces」三段 | — |
| 頭像狀態面板：Activity（近期動作、執行中可 Stop）、Approvals（待核准）、Upcoming（排程與執行歷史）、Identity（頭像／名字、編輯 MEMORY／SOUL／IDENTITY） | 沒有：狀態靠 topbar pills（Pi／路由／用量／context／SSE） | 新增頭像（貓咪圖示＋名字）點擊開右側面板，四分頁 Activity／Approvals／Upcoming／Identity；topbar pills 收進面板與設定 | — |
| 串流回覆、Esc 停止、插話調整方向 | 有：SSE 串流、steer 插話、follow-up 佇列、abort、重新產生（Muse 反而無重新產生鈕，Meowse 可保留為加分） | 補 Esc 停止、串流中輸入框保持可用（已可 steer 就明示） | — |
| 結果優先 Steps：工具步驟摺疊、需要幫忙才跳卡 | 有：「已完成 N 個步驟」摺疊＋🙋 需要你幫忙卡（extension confirm／選項 chips） | 步驟卡補耗時、失敗標紅與重試；核准卡與 help 卡合併成統一卡片樣式 | — |
| 全域搜尋 Cmd+K（對話全文、成果、檔案、目標、導覽指令、可直接送出為訊息）；Cmd+J 回聊天、Cmd+Shift+K 對話內搜尋、Cmd+, 設定、Cmd+P 檔案 quick-open、Shift+Esc 聚焦輸入、Cmd+/ 快捷鍵表 | 沒有：僅側欄標題搜尋 | 實作 Cmd+K 面板（本機索引 data.json＋workspace 檔案＋目標）；補上述快捷鍵與快捷鍵說明 dialog | — |
| 對話全文搜尋（跨主對話與 side chats、含封存、即打即出、附片段與出處對話） | 沒有 | 本機全文索引（訊息存 data.json，啟動建索引或線性掃描＋快取）；搜尋結果點擊跳到該訊息 | — |
| 訊息操作：引用回覆、複製、分享、刪除自己訊息、heart 反應、查看來源（citations） | 沒有（僅長輸入摺疊） | 訊息 hover／長按選單：複製、引用（帶入 composer）、刪除自己訊息、heart、分享（複製文字／匯出該則）；agent 附連結時呈現來源列 | 分享到 IG／Threads 等社群 ☁️（需 Meta 帳號）；替代：複製／下載／系統分享（Web Share API 若瀏覽器支援） |
| 結構化呈現：選項 chips（一鍵回覆）、清單卡、地圖卡、agenda 卡、HTML widget、Letter 簡報卡 | 部分：選項靠解析回覆尾巴「選項：A／B」；help 卡有 chips | 定義 agent 輸出約定（如 fenced block `meowse:options`／`meowse:list`／`meowse:html` sandbox iframe）由 UI 渲染成卡；保留文字解析作 fallback | 地圖卡需地圖服務金鑰；替代：連結到外部地圖或靜態座標卡 |
| Markdown 完整渲染（表格、圖片、程式碼複製鈕、連結） | 部分：標題／清單／粗斜體／連結／code block，無表格／圖片／複製鈕 | 補表格、圖片、刪除線、任務清單、code 複製鈕與語言標籤；維持 escape-first 防 XSS | — |
| 附件：檔案／圖片／影片上傳、拖放、貼上、相機拍照；大小上限與格式轉換 | 部分：圖片貼上／拖放（送 Pi prompt images）、檔案附件（存本機請 agent 讀） | 補附件預覽縮圖、影片附件（抽幀／轉錄提示）、大小上限提示、HEIC 等格式誠實報錯 | 手機相機／相簿 ☁️（原生 app）；替代：瀏覽器 file picker 在手機瀏覽器可叫相機 |
| Composer：聽寫麥克風、附件鈕、模型／模式切換不干擾輸入 | 部分：模式 select＋thinking pill＋圖片／檔案／語音／子代理鈕一字排開，偏工程風 | Composer 簡化為 Muse 形狀：輸入框＋＋附件＋麥克風＋送出；模型路由移入輸入框旁小選單或設定，保留 auto/deep/fast | — |
| 主題：深色／淺色／跟隨系統、主題色、語言偏好 | 沒有（固定樣式） | 設定加外觀：深／淺／系統、主題色、介面語言（繁中／英文）；存 config | — |
| 頭像與名字：可換頭像、改名、分享頭像；Identity 編輯記憶檔 | 沒有 | Identity 面板：名字（預設喵斯）、頭像（內建圖示／上傳圖片／emoji）、編輯 SOUL／USER／MEMORY／IDENTITY | AI 生成頭像需圖片生成服務（見第 9 類）；替代：上傳或內建圖示 |
| Onboarding：新用戶入門（Feed 入門帖、引導設定） | 部分：首次精靈偵測 Pi／模型／pattern；DEMO 橫幅 | 精靈後加「入門」Feed 帖組（介紹五分頁、記憶、排程）與範例 prompt chips；保留 doctor／DEMO 誠實標示 | — |
| 錯誤與空狀態：誠實說明、修法指引 | 有：找不到 Pi 紅色橫幅＋修法、DEMO 黃色橫幅 | 各分頁補空狀態文案與一鍵動作（如 Feed 空→寫 brief；Goals 空→範例目標） | — |

### 2. 記憶與身份

| Muse 功能 | Meowse 現況 | v0.2 補齊方式 | 做不到的原因與替代方案 |
|---|---|---|---|
| 記憶檔案：MEMORY／USER／SOUL／IDENTITY／AGENTS＋每日筆記＋people/groups 頁，注入 system prompt | 有：SOUL／USER／MEMORY／AGENTS＋`memory/` 每日筆記與 people/groups，`--append-system-prompt` 注入 | 補 IDENTITY.md（名字／頭像／性格）與 people/groups INDEX 自動生成 | — |
| UI 查看／編輯記憶（Identity 面板開檔編輯） | 有：記憶分頁檔案列表＋編輯器＋關鍵字搜尋（標來源檔與行號） | 記憶編輯移入 Identity 面板；保留獨立搜尋入口於 Cmd+K | — |
| 語意搜尋＋出處：memory_search 回傳片段、出處、過去對話命中；memory_explain 查 claim 來源與取代關係 | 部分：關鍵字搜尋標檔名行號，無語意、無 claim 模型 | 先做關鍵字＋同義擴展與「過去對話」命中段；claim／出處需記憶寫入時帶 metadata（日期／來源對話 id），v0.2 定格式、搜尋顯示出處 | 真語意向量搜尋需 embedding 模型；替代：Pi 可用模型做 rerank，或本機小模型（離線環境未必有）——誠實標示為關鍵字搜尋 |
| 記住／更新／忘記：聊天中要求即生效；忘記要清掉副本與會讓它復活的工作 | 部分：agent 依規則自行更新檔案，無專用流程 | 內建 skill／指令約定：記住→寫入並回報寫在哪；忘記→搜尋所有記憶檔與每日筆記逐處刪除並回報清單；刪除前確認 | 已匯出備份／Pi session 檔中的殘留無法保證全清，須誠實說明 |
| 匯入記憶：貼上其他 AI 的摘要、或上傳 ChatGPT／Claude／Gemini／Meta AI 聊天匯出 ZIP 摘要成記憶 | 沒有（有整包 export/import 備份還原） | 設定加「匯入記憶」：提供複製用 prompt、貼上回覆後由 agent 萃取並確認；ZIP 匯入先支援通用 JSON／Markdown 匯出解析 | 各家匯出格式需逐一適配；v0.2 先做貼上路徑，ZIP 標示實驗性 |
| 背景記憶整理：每日把對話／信件／通知中的 lasting facts 寫入並維護主題檔 | 部分：有「記憶整理」排程範本（一鍵啟用），非預設 | 預設啟用的每日記憶整理排程（可關）；整理結果進 Activity，不打擾聊天 | 無信件／通知來源（connectors 未連時）只能整理對話與本機檔案 |
| 關係頁自動維護：people/groups 每頁含事實、關係性質、親近排序 | 部分：目錄存在，靠 agent 手寫 | 每日整理排程一併維護 people/groups 與 INDEX 排序 | — |
| 資料匯出／Reset：匯出 transcript＋workspace；Reset 全清 | 部分：export/import 備份（含記憶／目標／排程／對話），import 前自動備份 | 設定加「匯出我的資料」（含 workspace 檔案打包）與「Reset」（二次確認、清除 data.json＋記憶＋workspace，可選保留設定） | — |

### 3. 目標與追蹤

| Muse 功能 | Meowse 現況 | v0.2 補齊方式 | 做不到的原因與替代方案 |
|---|---|---|---|
| Goals CRUD、完成／取消完成、改名、刪除（連帶子目標／歷史／排程） | 有：CRUD＋完成／重開＋進度日誌 | 刪除時列出連帶刪除範圍並確認 | — |
| 子目標（巢狀一層）、拖曳排序／巢狀 | 沒有 | Goal 加 parentId（限一層）；UI 拖曳排序與拖入／拖出子目標；「新增子目標」開聊天草稿由 agent 建立（對齊 Muse 形狀）或直接表單，二選一但要一致 | — |
| 進度日誌（dated entries，可修正／刪除） | 部分：可加日誌，無編輯／刪除單筆 | 日誌單筆編輯／刪除 | — |
| Goal 簡報（letter 形式定期回顧，附在目標上） | 沒有 | 以排程產生「目標簡報」帖附在目標詳情（Markdown letter 卡）；手動「產生簡報」鈕 | Muse 已停止新簡報；Meowse 做本地版反而可持續，誠實標示為本地產生 |
| 追蹤事項（tracking）：預約、交付、承諾、進行中專案，狀態變化時關閉 | 部分：對話一鍵建追蹤（建到 goals） | 獨立 tracking 清單（或 goal 的一種 type）：標題、狀態、期限、關聯對話；完成即關閉；Upcoming 面板一併顯示到期事項 | — |
| Goal 專屬排程（check-in／提醒屬於目標，刪目標連帶刪排程） | 沒有：排程與目標無關聯 | Schedule 加 goalId；目標詳情可加 check-in 排程；刪除連帶處理 | — |
| 背景維護目標狀態（每日整理、狀態一句話） | 沒有 | 每日整理排程更新目標狀態線與追蹤事項；異常（逾期）進 Inbox／Activity | — |
| 主動推送可靜音（目標休息不刪目標） | 沒有 | 目標加「靜音主動提醒」開關 | — |

### 4. 排程、Watching／Hooks、主動與通知

| Muse 功能 | Meowse 現況 | v0.2 補齊方式 | 做不到的原因與替代方案 |
|---|---|---|---|
| 排程建立／修改／暫停／刪除／立即執行；標題、穩定 id、改時間下次生效 | 有：once／interval／簡易 cron 5 欄、啟停、立即執行、範本一鍵啟用、missed 標示 | 補「暫停」語意與編輯不重建 id；Upcoming 面板統一管理 | — |
| 執行歷史（runs）：跑了沒、何時、找到什麼，失敗也留痕 | 沒有：只有 last_run／missed 計數 | 每排程保留最近 N 次 run 紀錄（時間、狀態、摘要、錯誤）；Upcoming 詳情可查 | — |
| Watching 誠實語意：輪詢檢查、非即時監控、變化在下次檢查才發現 | 部分：interval 排程即輪詢，但 UI 未明說 | 建立 watching 時 UI 明示檢查間隔與「非即時」；範本文案對齊 | — |
| Hooks：事件觸發（新信、新資料到達）而非時鐘 | 沒有 | 本機事件源先行：檔案變更（watch 資料夾）、排程完成、子代理完成觸發後續任務；connector 事件待 MCP 真連後補 | 雲端事件（Gmail 新信等）☁️ 需 connector 背景同步；替代：輪詢排程 |
| 結果交付：回原對話＋push；成功跑完≠已送達 | 部分：結果進 Feed／Inbox＋UI 通知，不回原對話 | 排程記錄來源 chatId，結果以訊息回該對話（或 Feed，依 target）；Activity 標示送達狀態 | 手機 push ☁️（無原生 app）；替代：瀏覽器 Notification API（分頁開著或 PWA 安裝時）、Inbox badge |
| 主動訊息（proactive editions）：系統自己判斷值得說的事、節奏克制、可要求多／少／停 | 部分：早／午／晚巡視範本（需手動啟用） | 預設啟用的巡視排程（可關、可調頻率）：彙整目標到期、排程結果、記憶整理發現；同一時段合併一則，不連發 | 無 connectors／裝置資料時主動內容有限，誠實標示資料來源 |
| 提醒：指定時間提醒、位置提醒（到／離某地） | 部分：once 排程可當提醒 | 提醒做成排程的一種呈現（Upcoming 顯示）；聊天中說「提醒我…」由 agent 建排程 | 位置提醒 ☁️（需配對手機）；替代：時間提醒 |
| 核准 push、排程訊息 push（app 未開時） | 沒有 | 瀏覽器通知（核准待處理、排程完成）＋分頁標題 badge | 原生 push ☁️；替代同上，關瀏覽器即收不到須明說 |
| 雲端常駐：app 關閉／手機關機排程照跑 | 沒有：Meowse 程序關閉即停 | 開機自動啟動選項（Windows 啟動資料夾／Linux systemd user 服務產生器）、系統匣常駐（見第 18 類）；錯過執行開機補跑或標 missed（已有 missed） | 雲端 VM 常駐 ☁️；替代：本機常駐＋補跑，電腦關機期間不跑須明說 |
| 用量耗盡時排程跳過並通知一次 | 部分：無額度概念 | Pi／provider 錯誤時排程標 blocked 並通知一次、自動退避重試 | — |

### 5. 子代理與背景工作

| Muse 功能 | Meowse 現況 | v0.2 補齊方式 | 做不到的原因與替代方案 |
|---|---|---|---|
| 背景子代理：平行執行、狀態板、結果回主對話 | 有：獨立 Pi session、狀態板、結果回主對話＋Inbox、composer 一鍵派工 | 子代理收進 Activity 面板（主導覽移除）；詳情可看步驟與即時輸出 | — |
| 子代理深度限制、不能再派子代理（或受控） | 部分：未明示 | 明定深度 1（子代理不再派工）並在 prompt 約束；UI 標示 | — |
| Activity 日誌：近期所有動作、執行中可 Stop、核准歷史 | 部分：子代理／Inbox 分散，無統一活動流 | Activity 面板彙整：對話回合、子代理、排程 run、核准決定、Feed 產生；執行中項目 Stop 鈕 | — |
| 長任務不阻塞：聊天可繼續、結果自動送回 | 有：子代理背景跑、SSE 通知 | 主對話長回合也支援「轉背景」：繼續聊天，結果回來以新訊息呈現 | — |
| 工作流程／多代理編排（workflow 腳本） | 沒有 | v0.2 不做完整 workflow；以「子代理批次派工＋彙整」範本 skill 代替 | 完整編排引擎超出 v0.2 範圍，誠實標示 |

### 6. Spaces／Artifacts／Library／檔案

| Muse 功能 | Meowse 現況 | v0.2 補齊方式 | 做不到的原因與替代方案 |
|---|---|---|---|
| 五分頁之 Library：spaces、文件、媒體、檔案分類瀏覽（Files／Media／System Files）、排序、格狀／清單、多選刪除 | 部分：「成果庫」單一檔案列表＋iframe 預覽 | Library 分頁：Spaces／文件／媒體／系統檔案四區；搜尋、排序、格狀／清單切換、多選刪除；系統檔案＝Meowse 資料目錄唯讀瀏覽（標示「這是喵斯自己的檔案」） | — |
| Spaces：靜態頁＋互動 app（自帶資料庫、跨重啟保存）、側欄釘選、版本還原、刪除不可復原警告 | 部分：`workspace/spaces/` HTML/Markdown 預覽下載，無 app 資料層、無版本 | Space 約定：資料夾＋`space.json`（標題、圖示）；互動 app 以 postMessage bridge 存資料（space-action 資料層／space-state key-value；沙箱 opaque origin 下 localStorage／IndexedDB 不可用，見 sandbox-same-origin-audit.zh-TW.md）；每次 agent 修改存版本快照可還原；釘選到側欄 spaces 區 | 雲端託管 ☁️；本地 space 只在 Meowse 開著時可開，須明說 |
| 文件產出：PDF／Word／試算表／簡報／Markdown，進 Library 可下載 | 部分：檔案可下載，格式靠 agent／Pi 工具產出 | Library 依格式圖示與預覽（Markdown 渲染、圖片、PDF 內嵌、CSV 表格）；agent 產出約定放 `workspace/library/` 自動入庫 | Office 格式產生依賴 Pi 環境工具；無工具時誠實報錯不假裝 |
| 文件編輯：Markdown 在檢視器直接編輯、簡報 inline 編輯 | 部分：記憶檔可編輯，Library 檔案唯讀 | Markdown 文件在 Library 內編輯儲存；其他格式唯讀＋「請喵斯修改」一鍵帶入對話 | 簡報 inline 編輯工程量大，v0.2 不做，替代如左 |
| 釘選／重新命名／分享／下載選單 | 部分：僅預覽／下載 | 每項目選單：釘選、改名、下載、刪除（進回收桶）、在對話中討論 | — |
| 回收桶：刪除檔案 30 天可復原 | 沒有 | `workspace/.trash/`＋刪除時間索引，Library 回收桶區可還原／永久刪除，30 天自動清 | — |
| 發布分享：靜態 artifact 公開連結、每次發布需核准、內容審查、可停止分享；檔案臨時公開下載連結（≤48 小時） | 沒有 | 本地替代：匯出單檔 HTML／打包 zip 供使用者自行傳送；若使用者自備主機，產生可部署資料夾 | 公開連結託管 ☁️（需雲端服務）；不做假分享鈕，UI 明說「本地版無公開連結，請匯出檔案傳送」 |
| 上傳檔案落點與持久化、zip 解包檢視 | 部分：附件存本機供 agent 讀 | 上傳進 `workspace/user/` 並在 Library 系統檔案可見；zip 一鍵解包到 workspace | — |
| Space widget（手機主畫面顯示 space） | 沒有 | — | ☁️ 原生 app widget；替代：瀏覽器書籤／PWA 捷徑（見第 18 類） |


### 7. Feed

| Muse 功能 | Meowse 現況 | v0.2 補齊方式 | 做不到的原因與替代方案 |
|---|---|---|---|
| Brief：一段文字指令決定 Feed 寫什麼，改 brief 立即產生新帖 | 沒有：手動新增表單 | Feed 頁首 brief 編輯器（存 config）；儲存有變更→立即背景產生一帖並置頂；無 brief 時顯示引導卡＋Generate 鈕 | — |
| 背景定期產生：系統排程、活躍讀者更多帖、無開關（只能改 brief／刪帖／忽略） | 部分：可由排程 target=feed 產生，非預設、無節奏 | 內建 Feed 產生排程（預設每日 1–2 次，可在設定調整／關閉——本地版給開關是加分，文案明說與 Muse 不同） | 雲端演算法與口味模型 ☁️；替代：brief＋記憶＋目標＋近期對話摘要餵給 Pi 產生，引用連結必須來自實際搜尋（skill 約束） |
| 來源：即時網路、社群、連接帳號（信件／日曆／財務／健康）、記憶與目標 | 部分：排程 prompt 可用 Pi 工具 | Feed 產生 prompt 模板明列可用來源與引用規則；connectors 真連後自動納入 | 社群／帳號來源 ☁️ 依 connector 而定；未連時只用網路＋本機 context 並在帖上標來源 |
| 每帖動作：Love、Discuss（帶帖進對話）、Why I created this、刪除、idea 帖一鍵執行 | 部分：僅刪除 | 補 Love（存口味訊號）、Discuss（開 side chat 帶入帖內容）、Why（產生時一併存理由）、刪除；排序：新到舊、拖曳排序後固定 | — |
| 口味學習：反應與討論影響之後選題 | 沒有 | Love／刪除／Discuss 紀錄彙整成 taste 摘要檔，產生時注入 prompt | — |
| 新用戶入門帖（Getting started 固定組） | 沒有 | 首次啟動種入門帖組（介紹分頁、brief、記憶、排程），刪了不復活 | — |
| 搜尋過去帖子 | 沒有 | Feed 搜尋框（標題／內文）＋Cmd+K 納入 | — |
| 新帖靜默出現、不 push 不聊天通知 | 有（進 Feed 不打擾） | 維持；僅 Inbox／Activity 留痕 | — |

### 8. Ideas

| Muse 功能 | Meowse 現況 | v0.2 補齊方式 | 做不到的原因與替代方案 |
|---|---|---|---|
| 背景策展：依興趣自動產生建議卡，使用者／agent 不能手動加卡或指定主題 | 部分：手動新增表單（與 Muse 相反） | 改為背景排程依記憶／目標／近期對話產生卡片；手動新增保留為「記下想法」但與策展卡分區標示 | 策展品質依模型與 context；無雲端興趣圖譜 ☁️，誠實標示來源 |
| 一鍵執行「Let's do it」：卡片進對話並開始做、顯示進度 | 部分：執行變子代理任務 | 執行→開 side chat 帶入卡片並立即開始（或子代理，依任務大小）；卡片標示執行中／已完成並連結成果 | — |
| 略過（Not interested）、過期退休（約兩週／已完成／不適用自動下架） | 部分：略過／刪除鈕，無過期 | 略過記錄為口味訊號；卡片帶 expiry，過期自動下架；已完成自動退休 | — |
| Starter ideas（新用戶起始卡） | 沒有 | 種入起始卡組（晨報、整理檔案、週回顧等對應內建 skill） | — |
| Feed 中的 idea 帖同樣可執行 | 沒有 | Feed 產生時可混入 idea 帖並帶執行鈕 | — |

### 9. 語音與媒體生成

| Muse 功能 | Meowse 現況 | v0.2 補齊方式 | 做不到的原因與替代方案 |
|---|---|---|---|
| 聽寫：composer 麥克風說話變文字 | 部分：Web Speech API STT，不支援時隱藏／標示，未實機驗證 | 保留並補錄音中狀態、標點與送出前編輯；不支援瀏覽器明示改用系統聽寫 | 辨識品質依瀏覽器／作業系統；離線環境可能不可用須明說 |
| 語音訊息：傳語音、自動轉錄成訊息 | 沒有 | composer 錄音附件→本機轉錄（Web Speech 或 Pi 工具／whisper 若環境有）→以文字訊息送出並保留音檔 | 無本機轉錄引擎時誠實標示不可用，不假裝 |
| 即時語音對話（打電話式交談） | 沒有 | v0.2 不做全雙工；以「聽寫＋TTS 朗讀」半雙工模式代替並明說 | ☁️ 需即時語音模型與串流基礎設施 |
| TTS 朗讀回覆、多聲音 podcast、發布 podcast feed | 部分：TTS 朗讀（瀏覽器） | 朗讀補聲音選擇／速度；podcast 以排程產生音檔進 Library | 多聲音合成與公開 feed 託管 ☁️；替代：單聲音音檔下載 |
| 圖片生成／編輯、把使用者放進圖片、圖示生成 | 沒有 | 若 Pi provider 有圖片模型，經 skill／MCP 接入並在對話呈現圖片卡；無則明說不可用 | Muse Image 模型 ☁️；本地取決於使用者 provider |
| 短影片生成（含合成聲音）、多段拼接 | 沒有 | 同上，provider 有才接；拼接可用本機 ffmpeg（若有） | Muse Video 模型 ☁️ |
| 讀圖（multimodal）：看使用者給的圖片 | 部分：圖片附件送 Pi prompt images，依模型支援 | 補圖片預覽與「模型不支援圖片」誠實錯誤 | 依 Pi 模型能力 |
| 頭像生成／編輯 | 沒有 | 上傳／內建圖示（見第 1 類） | 生成需圖片模型 ☁️ |
| 歌曲辨識、看影片／聽音訊播放 | 沒有（Muse 亦不能辨識歌曲、不能看播放） | 替代路徑對齊 Muse：抽幀看圖、轉錄音訊 | — |

### 10. 瀏覽器與網路研究

| Muse 功能 | Meowse 現況 | v0.2 補齊方式 | 做不到的原因與替代方案 |
|---|---|---|---|
| 網路搜尋／抓頁閱讀、引用連結 | 部分：靠 Pi 工具與 web-research skill | 內建搜尋／抓頁工具約定（Pi extension 或 MCP），回覆附來源列；抓不到誠實報錯 | 搜尋品質依可用服務；公司離線環境可能全不可用，doctor 檢查並明示 |
| 雲端瀏覽器：多視窗／分頁、登入狀態跨對話保留、agent 操作網站、使用者接管、CAPTCHA 處理、下載檔案回 Library | **v0.4 已實作本地替代**：CDP 直連 Chrome/Edge（不用 Playwright）、獨立 profile、headed 接管、截圖存 Library 並在 Steps 顯示圖片卡、下載進 Library | 已完成；CAPTCHA 停下接管不代解 | 雲端瀏覽器與 CAPTCHA 代解 ☁️；本地版用使用者自己的瀏覽器與網路，登入狀態只存本機——反而更符合公司環境，但須明說與 Muse 不同 |
| Chrome 擴充：在使用者 Chrome 側邊欄聊、瀏覽已登入網站 | 沒有 | v0.2 不做擴充；以「本機瀏覽器自動化＋Meowse UI」代替 | 擴充需上架 Chrome Web Store 與簽章流程；本地免安裝定位下不做 |
| 網站權限：造訪／下載／上傳／填憑證 Allow/Ask/Deny、per-site 預設 | **v0.4 已實作**：per-site allow/ask/deny（首次新網站 ask、localhost 預設 allow）、UI 可切換/撤銷、上傳必核准、evaluate 預設 ask 擋 cookie/storage | 已完成 | — |
| 登入流程：Secure Vault 填密碼、驗證碼保護傳遞 | **v0.4 已實作接管**：password/驗證碼/信用卡欄位停下跳「需要你幫忙」卡，使用者在可見視窗自己輸入，Meowse 不存密碼 | 已完成 | Secure Vault ☁️；替代：使用者自己在瀏覽器登入，Meowse 不存密碼 |
| 購物／訂房等網站任務的購物車確認與結帳核准 | **v0.4 部分**：結帳頁偵測停下跳接管卡、付款由使用者接管；金額/品項結構化確認卡未做 | 補結帳確認卡（金額、商家、品項） | Wallet 代付 ☁️（見第 14 類） |

### 11. Connectors／Skills／Muse Mail

| Muse 功能 | Meowse 現況 | v0.2 補齊方式 | 做不到的原因與替代方案 |
|---|---|---|---|
| Connector 目錄：分類瀏覽、搜尋、Connect／View、已連接狀態即時檢查 | **v0.3 改形狀**：不做雲端目錄；「Skills/MCP」頁是公司內 MCP 管理（server 卡片、狀態、範本、測試連線、工具清單與權限） | 維持公司內 MCP 管理形狀，不加外部雲端目錄 | Meta 帳號一鍵 OAuth（Facebook／IG／Messenger／Threads）☁️ 且刻意不做；本地只連公司內網／本機 MCP server |
| 真連接執行：Gmail／Calendar／Drive／Spotify／GitHub 等讀寫指令 | **v0.3 公司內真連**：MCP client 支援 stdio／streamable HTTP，`protocolVersion 2025-03-26` 握手，tools/list+call 經 Pi extension `mcp_list`／`mcp_call` 注入 agent；範本為內網 GitLab／Jira Data Center／檔案系統／資料庫唯讀（只填形狀、預設停用） | HTTPS（TLS）transport 與 resources/prompts 已於 v0.8 支援；mTLS/OAuth/sampling 已於 v0.12 支援（自訂 CRL 檔/OCSP stapling 仍明確報錯） | 外部雲端服務授權刻意不做；公司環境離線、內網優先，doctor 檢查 MCP 連通 |
| Per-action 權限：讀／寫分開 Allow/Ask/Deny、背景同步開關、recipient 許可管理 | **v0.3 已有**：逐工具 allow/ask/deny（唯讀預設 allow、可寫預設 ask 跳核准卡）、`allowBackground` 背景開關預設關、ask 在背景直接擋 | recipient 許可管理不適用（無寄送類雲端 connector）；維持逐工具權限 | — |
| 重新授權流程（reauthorization_required 明確指引） | **v0.3 部分**：無 OAuth 重新授權；連線錯誤分類呈現（連不上／401／403／404／逾時／協定錯誤／程序死亡）並附修法，見 mcp.zh-TW.md 疑難排解表 | 維持錯誤分類與修法指引 | token 由使用者以 `$VAR` 環境變數自備，過期自行更新 |
| Skills：技能包列表、啟用、依任務載入 | 部分：掃描 Pi skills＋`~/.meowse/skills` 列表，9 個內建範本（晨報、週報、檔案整理、網頁研究、記憶整理、文件建立、研究報告、會議紀錄、試算表分析） | Skills 移入設定（對齊 Muse 無 Skills 分頁）；補啟用／停用、檢視內容、新增 skill 表單；範本擴充（Feed 產生、Ideas 策展、目標簡報） | Muse 系統 skills 目錄 ☁️；本地 skill 由使用者與 agent 共寫 |
| 自訂 connector：任意 API／MCP 服務接入、憑證安全存放 | **v0.3 已有**：自訂 MCP server 表單（stdio command/args/env、HTTP url/headers、timeout）、`mcp.json` 設定檔、密鑰 `$VAR` 引用＋遮罩顯示、不進匯出備份 | 維持；HTTPS 內網目前需 stdio 包裝 | 託管式 connect link ☁️；本地直接填 |
| Muse Mail：agent 專屬信箱、收轉寄信、寄信需核准、可排程寄送 | 沒有（v0.3 亦不做） | 不做；公司內信箱若有 MCP server 可自行接入並走權限模型 | muse.ai 信箱 ☁️（需 Meta 服務）；不做假信箱 |
| 公司／商家 agent：經瀏覽器與商家 agent 交涉前先核准 brief | 沒有 | 瀏覽器任務 brief 核准卡（商家、目標、可分享資訊、可同意範圍） | 依第 10 類本地瀏覽器能力 |

### 12. 聊天通道

| Muse 功能 | Meowse 現況 | v0.2 補齊方式 | 做不到的原因與替代方案 |
|---|---|---|---|
| WhatsApp side chat：同一 agent／記憶／connectors、附件與語音訊息、核准卡在 WhatsApp 內回答、排程結果回 WhatsApp | 沒有 | 不做 | ☁️ 需 Meta WhatsApp 官方通道與帳號綁定；本地替代：手機瀏覽器開 Meowse（區網／Tailscale 自行暴露並自負風險，預設仍只綁 127.0.0.1）、或經 MCP 接使用者自己的訊息服務（誠實標示非官方通道） |
| Instagram 內 Muse（Thread details、設定頁內嵌） | 沒有 | 不做 | ☁️ Meta 平台內嵌 |
| 通道訊息歸屬：回覆回原通道、排程回建立它的對話 | 部分：排程結果進 Feed／Inbox | 排程／子代理結果回來源對話（見第 4、5 類） | — |

### 13. 裝置

| Muse 功能 | Meowse 現況 | v0.2 補齊方式 | 做不到的原因與替代方案 |
|---|---|---|---|
| 手機配對：健康資料、通知、簡訊讀寫、聯絡人／日曆、鬧鐘、位置提醒、預設助理 | 沒有 | 不做配對；手機瀏覽器版 UI 做響應式（底部五分頁） | ☁️ 原生 app＋裝置配對協定；健康／簡訊／通知資料本地拿不到，誠實標示 |
| Mac／Windows app 配對：操作本機 app／視窗、檔案、截圖／相機、剪貼簿、本機 Mail／Messages／Notes／Calendar | 部分：Meowse 本來就跑在使用者電腦上，Pi 可操作本機檔案與指令（核准閘門把關） | 明說定位差異：Meowse 是「本機 agent」而非「雲端 agent 遙控本機」；補截圖／剪貼簿工具約定（若 Pi 環境有）並走核准 | 遙控另一台電腦 ☁️；替代：該台電腦也跑 Meowse＋匯出匯入同步 |
| Home Link 智慧家庭橋（區網裝置探索與控制、Home Assistant 等） | 沒有 | 經 MCP 接 Home Assistant 等本機服務（使用者自備） | 專用硬體 ☁️；替代如左 |
| 眼鏡／Quest／Charm／Gadget 裝置、Space 在裝置上跑 | 沒有 | 不做 | ☁️ Meta 硬體與配對 |
| Tailscale：雲端 VM 加入使用者 tailnet 存取私有服務 | 沒有 | 文件說明：使用者自行以 Tailscale 暴露 Meowse 的風險與做法（預設不開） | 本地版無此需求；遠端存取自負風險 |

### 14. 支付與購物

| Muse 功能 | Meowse 現況 | v0.2 補齊方式 | 做不到的原因與替代方案 |
|---|---|---|---|
| Wallet：Link／Shop Pay／PayPal 連接、虛擬卡代付、每筆核准、限額 | 沒有 | 不做代付 | ☁️ 支付服務商整合與風控；本地替代：瀏覽器任務到結帳停下、使用者接管付款（見第 10 類） |
| 購物搜尋目錄（Meta Catalog）、商品卡、購物車 | 沒有 | 經網路搜尋／瀏覽器比價，結果以清單卡呈現並附連結 | 商品目錄 ☁️ |
| 訂票／訂房／訂餐等交易流程與核准 | 沒有 | 瀏覽器任務＋結帳核准卡；訂單資訊記入 tracking | 各平台 connector ☁️；本地走網站 |
| Link 購物保障（損壞／價格／退貨運費） | 沒有 | 不做 | ☁️ Stripe Link 方案 |
| 預核准購買（排程到價自動買、金額上限） | 沒有 | 不做自動付款；排程只做到「備好購物車＋通知核准」 | ☁️＋本地自動付款風險過高，誠實拒絕 |

### 15. 隱私、憑證、權限與核准

| Muse 功能 | Meowse 現況 | v0.2 補齊方式 | 做不到的原因與替代方案 |
|---|---|---|---|
| 核准卡：敏感／狀態改變動作先核准，Allow once／Always allow／Deny，push 到手機 | 部分：Pi extension 攔截危險 bash／敏感寫檔跳 confirm 卡（真 Pi 未實機驗證）；help 卡 | 核准卡統一形狀（動作、影響範圍、指令／路徑明細、Allow once／Always allow（限此類）／Deny）；Approvals 面板列待核准與歷史；瀏覽器通知提醒 | 手機 push ☁️；替代：瀏覽器通知＋Inbox badge |
| Standing permissions 管理：網站／connector／排程／space 各自權限可查可撤銷、重設預設 | 沒有 | 設定加 Permissions 頁：分類列出已授予許可（網站、connector 動作、排程寄送、危險指令類別），逐項撤銷、全部重設 | — |
| 預核准（排程任務的寄送／購買 standing allow） | 沒有 | 排程建立時可勾選「允許此排程寄送給 X」並在 Permissions 頁可撤銷；購買不給 standing allow | — |
| Secure Vault：儲存登入、agent 看不到密碼、填入需核准、旅客證件資料 | 沒有（設定密鑰欄位遮罩、不進記憶／日誌） | 明確不存網站密碼：登入由使用者接管瀏覽器；API key 類憑證存本機設定、遮罩、檔案權限收緊 | Secure Vault ☁️（雲端加密保管＋填入管線）；本地存密碼風險高，誠實不做 |
| 一次性驗證碼保護流程（信箱／簡訊代碼不經 agent 明文） | 沒有 | 使用者自己在瀏覽器輸入驗證碼；agent 不索取、不記錄代碼（prompt 約束） | ☁️ 保護管線；替代如左 |
| 資料控制：匯出、Reset、AI 訓練 opt-out、保留政策 | 部分：export/import 備份 | 匯出／Reset（見第 2 類）；訓練 opt-out 不適用（資料只存本機、模型走使用者 provider）並明說 provider 的資料政策由使用者自查 | Confidential VM ☁️；本地版的隱私主張是「資料不出本機（除模型 API）」 |
| Activity／核准歷史不可秘密刪除 | 部分：用量與路由紀錄可查 | Activity 日誌 append-only 呈現；清除需經 Reset 並留痕 | — |
| 本地安全邊界：只綁 127.0.0.1＋隨機 token | 有 | 維持；補 token 輪替、閒置鎖定（可選 PIN） | — |

### 16. 自我改進

| Muse 功能 | Meowse 現況 | v0.2 補齊方式 | 做不到的原因與替代方案 |
|---|---|---|---|
| 七個背景整理工作：記憶、關係、目標、購物偏好、旅遊偏好、對齊合成、skill 改進，每日自動維護並留 NOTES | 部分：記憶整理範本（手動啟用） | 內建「每日整理」排程組（預設啟用、可逐項關）：記憶、people/groups、目標／追蹤、偏好（購物／旅遊併入 USER／主題檔）、對齊筆記、skill 檢視；每項留整理紀錄進 Activity | 無信件／社群／裝置來源時整理範圍限對話與本機檔案，誠實標示 |
| 整理結果可解釋（為什麼這樣建議／改了什麼） | 沒有 | 每次整理寫變更摘要（改了哪檔、為什麼）；Ideas／Feed 卡附 Why | — |
| 文件過長自動重整、細節移入主題檔 | 沒有 | 整理排程含長度檢查與拆檔規則 | — |

### 17. 模型、訂閱、用量

| Muse 功能 | Meowse 現況 | v0.2 補齊方式 | 做不到的原因與替代方案 |
|---|---|---|---|
| 模型分工：主對話／背景／子代理用強模型、快速任務用快模型，使用者無需選 | 部分：deep（Opus 5.5 pattern）／fast（Sonnet 5.5 pattern）自動路由＋手動覆寫＋thinking 等級，路由理由可查 | 維持並對齊呈現：預設 auto 不打擾、設定頁顯示目前 deep／fast 實際模型與命中狀態（已有）；子代理／排程可指定模式（已有） | Muse Spark／Wonder 模型本身 ☁️；Meowse 用使用者 Pi provider 的模型，能力依 provider |
| 訂閱方案、用量額度、重置日、top-up | 部分：token／成本累計（每對話／每日）、context 用量條、compact 鈕；無額度 | 用量頁補：依模型拆分、預估月成本、provider 限流／錯誤呈現；額度概念改為使用者自設預算提醒（超支警告，不擋） | Muse 訂閱 ☁️；費用走使用者 provider 帳單 |
| 邀請／推薦碼、分享邀請 | 沒有 | 不做 | ☁️ 帳號體系 |

### 18. 平台、安裝與同步

| Muse 功能 | Meowse 現況 | v0.2 補齊方式 | 做不到的原因與替代方案 |
|---|---|---|---|
| 多端 app：iOS／Android／Web／Mac／Windows，跨裝置同步同一 agent | 部分：Linux／Windows 單一免安裝執行檔＋本機瀏覽器 UI | 響應式 UI（手機瀏覽器底部五分頁）；PWA manifest（可加到主畫面、離線殼層）；明說同步靠 export/import | 原生 app 與雲端同步 ☁️；本地資料在單機，跨機靠備份檔 |
| Quick chat 全域快捷鍵、浮動按鈕、系統匣／選單列常駐、開機啟動 | 沒有：啟動開瀏覽器 | 系統匣常駐（Windows／Linux）、開機啟動選項、關閉視窗不結束（背景排程續跑）；全域快捷鍵若平台許可 | 免安裝單檔做全域熱鍵／浮動鈕受平台限制；先做系統匣＋啟動，快捷鍵標示實驗性 |
| 全域聽寫（在任何 app 按鍵聽寫） | 沒有 | 不做（僅 Meowse 內聽寫） | 需原生 app 系統權限 ☁️；替代：作業系統內建聽寫 |
| 主畫面 widgets（Feed／Ideas／Goals／Space／Ask bar） | 沒有 | PWA 捷徑（新對話、Feed、目標） | 原生 widget ☁️ |
| Share extension（從其他 app 分享進 Muse） | 沒有 | PWA share target（Android Chrome 支援時）；桌面拖放檔案到視窗（已有附件拖放） | iOS share extension ☁️ |
| 自動更新 | 部分：GitHub Actions tag 發版、使用者自行 sync | 啟動時檢查新版並提示（可關）；不自動覆寫執行檔 | 商店更新 ☁️ |
| Doctor／診斷：檢查 Pi、模型、資料目錄、埠、extension | 有：`meowse doctor`＋UI 橫幅；**v0.3 doctor 含 MCP 段**（設定檔路徑、各 server 啟用／狀態／工具數） | doctor 補：瀏覽器自動化可用性、排程健康、資料目錄空間 | — |
| CLI：ask 一次性提問、export/import、install-extension | 有 | 補 `meowse status`（排程／子代理／待核准一覽）方便腳本整合 | — |

---

## v0.2 之後仍存在的誠實缺口

以下缺口即使 v0.2 依上表補齊，仍會存在。原因多為雲端專屬（☁️）或本地架構的根本限制；Meowse 的 UI 與 README 應明說，不做假按鈕、不假裝已連接。

| 缺口 | 原因 | 使用者實際感受 | 替代方案（v0.2 後） |
|---|---|---|---|
| Meta 帳號 connectors 一鍵連接（Facebook／Instagram／Messenger／Threads／WhatsApp 帳號資料） | ☁️ 需 Meta 平台授權與官方 connector；v0.3 刻意只做公司內 MCP | 不能直接讀／發社群帳號內容 | 公司內／本機 MCP server（自備）；外部雲端 connectors 不做 |
| WhatsApp／Instagram 通道聊天 | ☁️ 官方通道綁定 | 不能在 WhatsApp 裡跟喵斯聊、核准卡不在 WhatsApp | 手機瀏覽器／PWA 開 Meowse |
| 手機原生 app、push 通知、主畫面 widgets、share extension | ☁️ 原生 app 與推播服務 | 關掉瀏覽器收不到通知；無主畫面小工具 | PWA＋瀏覽器通知（分頁／PWA 開著時）；Inbox 回來再看 |
| 裝置配對（手機健康／簡訊／通知／位置、眼鏡／Quest／Charm／Home Link 硬體） | ☁️ 配對協定與硬體 | 拿不到健康、簡訊、到家提醒；不能控制智慧家庭硬體橋 | MCP 接 Home Assistant 等自備服務；時間提醒代替位置提醒 |
| 雲端 VM 常駐（電腦關機排程照跑、跨裝置同步） | ☁️ 雲端電腦 | 電腦關機／Meowse 沒開，排程與 Feed 不產生 | 開機啟動＋系統匣常駐＋錯過補跑／missed 標示；export/import 跨機搬移 |
| 雲端瀏覽器（登入狀態雲端保留、CAPTCHA 代解、接管串流） | ☁️ 雲端瀏覽器基礎設施 | 網站任務用本機瀏覽器；驗證／登入要自己接管 | 本機 Chrome／Edge 自動化＋核准卡＋接管 |
| Wallet 代付（Link／Shop Pay／PayPal、虛擬卡、購物保障、預核准自動買） | ☁️ 支付整合與風控 | 結帳最後一步要自己付款 | 備好購物車＋核准卡，使用者接管付款 |
| 電話外撥商家、簡訊收發、語音即時對話 | ☁️ 電信與即時語音服務 | 不能打電話訂位、不能傳簡訊、不能打電話式聊天 | 聽寫＋TTS 半雙工；訊息經 connector／瀏覽器 |
| Muse 模型與媒體生成（Spark／Wonder、Muse Image／Video） | ☁️ Meta 模型 | 能力與風格依使用者 Pi provider；無圖片／影片生成（除非 provider 提供） | provider 有的模型經 Pi／MCP 接入；沒有就明說 |
| Feed 演算法與口味模型、Ideas 雲端策展 | ☁️ 雲端個人化管線 | Feed／Ideas 品質依 brief、記憶與模型；可能重複或離題 | brief 調整、Love／略過回饋、taste 摘要檔 |
| Secure Vault 與驗證碼保護管線、旅客證件保管 | ☁️ 雲端加密保管 | 網站密碼不代存代填；登入自己來 | 使用者接管登入；API key 本機遮罩儲存 |
| Muse Mail 專屬信箱 | ☁️ muse.ai 信箱服務 | 不能轉寄信件給喵斯專屬地址 | 公司內信箱若提供 MCP 可自行接入（走 allow/ask/deny）；不做假信箱 |
| 公開分享連結（artifact 發布、檔案臨時連結、podcast feed） | ☁️ 雲端託管 | 成果不能一鍵產生公開網址 | 匯出單檔／zip 自行傳送或部署 |
| 訂閱／用量額度／邀請推薦 | ☁️ 帳號與計費體系 | 費用看 provider 帳單；無額度重置概念 | 本機用量統計＋自設預算提醒 |
| 真 Pi／Windows 實機／extension 攔截等驗證狀態 | 開發環境限制（非架構限制） | 部分功能「已實作未實機驗證」，可能有環境差異 | README 誠實清單持續維護；doctor 自檢；fake-pi 迴歸測試 |

**結論**：v0.2 把 Meowse 做成「殼層與日常節奏像 Muse、能力在本地做真」的版本；v0.3 補上公司內 MCP 真連（stdio＋streamable HTTP、tools、權限模型），外部雲端 connectors／OAuth 目錄刻意不做。做不到或不做的是雲端那一整層：Meta 帳號、原生 app 與 push、裝置配對、雲端常駐與同步、Wallet、電話簡訊、官方通道。這些缺口應在產品內明說，讓使用者清楚自己用的是「本地版 Muse 形狀＋公司內 MCP」，而不是被假裝的功能誤導。


> v0.8.0 已修：資料層 journal+索引、Pi 生命週期、gzip、HTTPS MCP+resources/prompts、自我改進每日工作+NOTES、匯入萃取、web_search/web_fetch+citations、截圖回傳、排程 blocked/中斷補跑/hook 強化、前端分頁渲染（非真虛擬化）。未驗證：Windows Schannel 實機、真公司 HTTPS MCP、真 Pi 多模態。
