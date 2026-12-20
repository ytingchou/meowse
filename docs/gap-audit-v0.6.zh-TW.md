# Meowse v0.6.0 缺口盤點：對照 Muse 還缺什麼

> 盤點日期 2026-12-20。方法：讀 parity/ui-parity/audit-performance-proactive-memory/README，對照 Muse 官方文件（~/docs/），逐面向抽查 src/、assets/index.html、extensions/ 是否真有消費者程式碼。v0.6 已修項目（假設定主體生效、真 TF-IDF、forget 擴刪、失敗重試、once 補跑、未讀徽章、巡邏/Feed/Ideas/萃取預設啟用、變化偵測、agent schedule/memory 工具、注入配額/INDEX/session 刷新）不重列，只列殘餘落差。
> 分類：①本地可補（S≤1 天／M 數天／L 週級＋價值高/中/低）②雲端天花板（原因＋本地替代）③已實作未實機驗證。

## 結論

**整體完成度：本地可達範圍內約 55–60%，對 Muse 全功能約 45%。**
算法：核心體驗面向（對話/記憶/目標/排程/子代理/Feed/Ideas/自我改進）逐項粗估平均 ~55%；平台整合面向扣除雲端天花板後對本地上限 ~60%（對全功能 ~40%）。兩者加權取 ~57%，以區間呈現避免假精確。殼層、UI、排程引擎、瀏覽器、公司內 MCP 已接近；差的是「agent 工具閉環第二波＋背景維護層＋Windows 常駐＋資料地基」。

**最大三個缺口**
1. **Agent 工具閉環只做一半**：只有 schedule_*/memory_* 8 工具，無 goal/tracking/subagent/feed/ideas 工具——聊天說「建立目標／追蹤這件事／派子代理查／少寫 crypto」agent 無真工具，只能口頭答應。① M/高，單一最大槓桿。
2. **Windows 桌面整合整組缺席**：系統匣/開機啟動/Quick chat 全域快捷鍵/浮動按鈕/全域聽寫全無（原 v0.5.1 未做）。v0.6 主動層建立在「使用者記得開著 exe」之上。① 合計 L/高。
3. **信任型假/過頭宣稱殘留**：v0.6 主體真通電，但仍有 3 處假設定（Permissions Spaces/Schedules/connector-Ask 只存不用、Settings>Browser 四個權限 select 只跳 toast、語音訊息音檔被丟棄）＋數處部分實作寫成 ✅（space 狀態 API 從 space 內呼叫不了、export 備份不含 workspace、子代理 Stop 假停止、晚間巡邏被預設 cap 永遠跳過、session 刷新丟 Pi 上下文未寫）。① 多為 S–M/高。

## 缺口總表

### 核心體驗

| 面向 | 缺口 | 分類 | 工作量/價值 |
|---|---|---|---|
| 對話 | 結構化卡片只有排程卡；無清單/地圖/agenda/HTML widget/Letter，選項靠解析文字 | ① | M/高 |
| 對話 | 無 citations/View sources 來源欄位 | ① | M/高 |
| 對話 | 附件語意薄：非圖片 readAsText 損壞二進位、圖片不落盤重開消失、影片無抽幀 | ① | M/高 |
| 對話 | 語音訊息假附件（音檔丟棄）；聽寫覆寫既有文字；follow-up 無 UI 入口；compact/contextPercent 無 UI | ① | S–M/中 |
| 對話 | 搜尋子字串非 whole-word+prefix；長對話全量渲染無虛擬化；Markdown 渲染粗糙（無程式碼複製鈕等） | ① | S–M/中 |
| 記憶 | Identity 記憶搜尋 UI bug（未定義變數 r，有命中就 ReferenceError） | ① | S/高 |
| 記憶 | 無 claim/出處/memory_explain/取代鏈；memory_search 不含過去對話命中 | ① | M/高 |
| 記憶 | 匯入不萃取（原文 append、不注入、不支援 ZIP） | ① | M/高 |
| 記憶 | people/groups 只生成 INDEX 不維護內容；注入配額小（MEMORY 4,000 字元）無 topic/摘要層 | ① | M/高 |
| 記憶 | 身份雙軌不同步（config vs IDENTITY.md）、頭像僅 emoji；memory_save 目標受限、去重粗 | ① | S–M/中 |
| 目標 | Agent 無 goal/tracking 工具；無 tracking 獨立概念（期限/到期/完成偵測） | ① | M/高 |
| 目標 | 無狀態線/背景維護；日誌只能新增；簡報塞 logs 非 letter 卡；parentId 無驗證可循環且 UI 消失 | ① | S–M/中 |
| 排程/主動 | 無 blocked 狀態（需重連/用量耗盡自我暫停+解除補跑） | ① | M/高 |
| 排程/主動 | 執行中被殺無 history 無補跑（once 結果靜默消失） | ① | M/高 |
| 排程/主動 | 預設 medium cap=2 卻 seed 早/午/晚 3 次巡邏，晚間永遠被跳過；頻率上限不管 feed/ideas/extract | ① | S/高 |
| 排程/主動 | Hook 弱：contains 不重觸發、刪除不觸發、無目錄/glob/regex、15 秒輪詢 | ① | M/中 |
| 排程/主動 | 時區固定 offset 無 IANA/DST；併發無上限；系統排程誤刪不復活無恢復入口；無預核准 standing allow | ① | S–M/中 |
| 子代理 | Stop 假停止（只改 DB 狀態、不殺程序、完成後覆寫並通知） | ① | M/高 |
| 子代理 | Agent 不能自己派子代理；結果非 handoff（主 agent 不被喚醒彙整）；無 context 繼承/即時進度/併發上限 | ① | M/高 |
| Feed | Why 空殼（產生帖不填 why）；刪除/Discuss 不記 taste（文案宣稱是口味訊號）；taste 只是標題字串 | ① | S/高 |
| Feed | Agent 無 feed 工具（不能改 brief/指定寫帖）；來源薄弱引用無驗證；無排序/分日 | ① | M/高 |
| Ideas | 無 rationale/sources；執行即標 done 語意粗；去重過嚴永久；agent 無 ideas 工具 | ① | S–M/中 |
| 自我改進 | 七工作只剩約 1.5 個（relationships/goals 維護/shopping/travel/alignment/skill 改進全無） | ① | L/高（分批 M） |
| 自我改進 | 無 NOTES 變更紀錄；無長文件拆 topic；memory-tidy 預設不跑；偏好無 PROFILE 落點 | ① | S–M/高 |

### 平台與整合

| 面向 | 缺口 | 分類 | 工作量/價值 |
|---|---|---|---|
| Spaces/Library | 互動 app 資料層接不通（state API 存在但 sandbox iframe 無 token 呼叫不了） | ① | M/高 |
| Spaces/Library | 無 space 概念模型（逐檔列卡）；PDF/Office 預覽亂碼、無 CSV/簡報編輯；無改名；版本只在 UI 編輯留版 | ① | S–M/中 |
| 語音/媒體 | 語音訊息丟音檔、無本機轉錄（whisper）整合；TTS 單聲音無音檔產出 | ① | M/高 |
| 語音/媒體 | 圖片/影片生成、即時語音對話 | ② Muse 媒體模型；替代：provider 圖片接入（M/中）、聽寫+TTS 半雙工 | — |
| 瀏覽器 | 無內建搜尋/抓頁工具與引用呈現；agent 看不到截圖（視覺迴路未接）；結帳無結構化確認卡 | ① | M/高 |
| 瀏覽器 | 單程序單 profile 平行互搶；prompt injection 無圍欄；evaluate 守門可拼接繞過（預設 ask 緩解）；click 跳新站下個動作才擋 | ① | S–M/中 |
| MCP/Skills | HTTPS（TLS）transport 未支援，內網強制 https 時整組不可用 | ① | M/高 |
| MCP/Skills | resources/prompts 未支援；OAuth 流無；Skills 只有列表無啟用/編輯/分享 | ① | M/中 |
| 通道 | WhatsApp/IG 通道 | ② Meta 官方通道；替代未做：ntfy/webhook 通知（M/高）、PWA | — |
| 裝置 | 手機配對（健康/簡訊/位置）、Home Link、眼鏡等 | ② 原生 app/硬體；替代：響應式 web、MCP 接 Home Assistant | — |
| 裝置 | 本機能力未工具化（桌面截圖/剪貼簿/視窗操作）；Keep computer awake 無 | ① | S–M/中 |
| 支付 | Wallet 代付/虛擬卡/購物目錄 | ② 支付服務商；替代：結帳停下接管（已有）＋確認卡（S/中） | — |
| 隱私/核准 | Permissions Spaces/Scheduled/connector-Ask 假設定；Browser 設定四 select 假開關 | ① | S/高 |
| 隱私/核准 | 無核准歷史、Activity 300 筆截斷可清；無 Always allow/預核准；核准 pattern 未覆蓋 PowerShell；token 在 URL、Windows 弱隨機；無安全標頭；無 OS keychain | ① | S–M/中 |
| 模型/用量 | 無預算警戒/依模型拆分；429 專門呈現缺；模型清單無快取；set_model 不跳過 | ① | S/中 |
| 平台/同步 | 無 PWA（manifest/SW/share target）；手機只綁 127.0.0.1 真機連不上；無 Mac 產出；glibc 動態連結；exe 未簽章；無單例鎖 | ① | S–M/中 |
| Performance | SQLite/journal 資料層未換：JSON 全檔 pretty 重寫＋全域單 Mutex＋71 處 save | ① | L/高（S 緩解先行） |
| Performance | Pi 程序生命週期：kill 不 wait 留 zombie、session 無 LRU/閒置回收 | ① | S–M/高 |
| Performance | 前端虛擬化、HTTP gzip/keep-alive、搜尋倒排索引、SSE 重播全缺 | ① | S–M/中 |
| Windows 桌面 | 系統匣/開機啟動/Quick chat/浮動按鈕/全域聽寫/原生 toast 全缺 | ① | 合計 L/高 |
| 更新 | 無版本檢查/自動更新/簽章驗證/changelog 呈現 | ① | S–M/中 |
| 備份 | export 不含 workspace（spaces/library/uploads/trash/versions/skills），還原掉交付物且未明說 | ① | M/高 |
| 備份 | 明文無加密、無 checksum、無定期自動備份；匯入萃取未做；claim metadata 未做 | ① | S–M/中 |
| 無障礙 | 無 aria-live、143 button 僅 28 aria-label、對話框無 focus trap、對比未量測 | ① | S–M/中 |
| 文件 | README v0.2 段與 parity 主體過時、與 v0.5/v0.6 矛盾 | ① | S/中 |

## 建議路線

### v0.7：信任修復＋工具閉環第二波＋常駐地基（最高價值一批）
理由：先把「以為有其實沒有」清掉（信任），再補單一最大槓桿（agent 工具），同時讓主動層真的常駐。
- S 級信任修復：Identity 搜尋 bug、子代理真 Stop（保存 handle 殺程序）、Feed Why 填值＋刪除/Discuss 記 taste、goal parent 驗證、Permissions/Browser 假設定接上消費者或改文案、晚間巡邏 cap 矛盾、失敗通知 error 也跳通知、語音訊息真存音檔（或移除入口）、README/parity 文件對齊現況。
- Agent 工具第二波（M）：goal_create/list/log/complete、tracking_create/close、subagent_spawn（附 context 摘要＋handoff 喚醒主 agent）、feed_prompt_get/update＋unit_create、ideas_list。
- Windows 常駐第一批（M）：系統匣＋開機啟動＋關窗語意＋原生 toast；Quick chat 快捷鍵視工時納入或排 v0.8。
- 備份含 workspace（M）：export 打包 spaces/library/uploads/skills＋還原寫回＋範圍明說。

### v0.8：資料地基＋背景維護＋接通斷點
理由：地基越晚換越痛，但要等工具閉環穩定後一次換；自我改進分批補。
- 資料層：SQLite/WAL 或 journal 取代全檔重寫＋搜尋索引化；Pi 程序生命週期（wait/LRU/模型快取）；前端虛擬化＋HTTP gzip。
- 自我改進分批：relationships＋goals 維護、NOTES 變更紀錄、長文件拆 topic、偏好 PROFILE；memory claim metadata＋memory_search 合併對話命中＋匯入萃取。
- Spaces 資料層接通（postMessage bridge/scoped token helper＋教 agent 約定）；HTTPS MCP（需決策 TLS 依賴路線）；內建搜尋/抓頁工具＋citations 呈現；瀏覽器視覺迴路（截圖回傳模型）。
- 排程韌性：blocked 狀態、執行中斷紀錄＋once 補跑、hook 強化。

### 之後
- Quick chat/浮動按鈕/全域聽寫、PWA＋ntfy 通知、provider 圖片生成接入、本機轉錄、版本檢查/自動更新、無障礙補強（aria-live/focus trap）、結構化卡片（清單/agenda/HTML widget）、MCP resources/prompts、Skills 管理、預算警戒、核准歷史 append-only。

## 雲端天花板清單（誠實，不假裝）
- Meta 帳號 OAuth connector 目錄（Gmail/Calendar/社群一鍵連）、Muse Mail：刻意不做，替代公司內 MCP 自接。
- WhatsApp/IG 通道、原生 push（APNs/FCM）、手機配對（健康/簡訊/位置/預設助理）、Home Link/眼鏡/Quest 等硬體。
- 雲端常駐與跨裝置同步（關機照跑）：替代 export/import（補完 workspace 後）、once 補跑、Inbox 徽章。
- Wallet 代付/虛擬卡/購物目錄/購物保障：本地自動付款風險高，誠實拒絕；替代結帳停下接管。
- Muse 圖片/影片/即時語音模型、Feed 演算法與興趣圖譜、語意向量記憶：替代 provider 模型接入、brief+taste、TF-IDF（誠實標示）。
- 公開分享連結/臨時下載連結/Space widget：替代匯出單檔、PWA 捷徑（未做）。
- Secure Vault 代存代填密碼/驗證碼管線：本地刻意不存密碼、接管登入。
- CAPTCHA 代解：本地停下接管。

## 未驗證清單＋實機驗證步驟（公司機器最短清單）
共 21 項（真 Pi 8、Windows 5、手機 1、MCP 3、瀏覽器接管 2、語音 1、長跑 1）。生死線先過前四組：

1. **真 Pi 全鏈路**：`meowse.exe doctor`（Pi 路徑/版本、deep=Opus 5.5／fast=Sonnet 5.5 命中、extension 狀態）→ 送長問題看串流/steer/Esc 停止 → `meowse.exe install-extension` 後要求執行危險指令與寫 .env，確認跳核准卡且拒絕真擋（另測 PowerShell `Remove-Item -Recurse -Force`，預期不跳卡＝已知缺口）→ 說「每天 8:30 提醒我」確認 schedule_create＋排程卡、改時間、記住/忘記偏好走確認卡。失敗看：piPath/LiteLLM provider、RPC 事件形狀、extension 是否載入、MEOWSE_API/TOKEN env 注入。
2. **Windows exe＋pi.cmd＋Edge**：雙擊 exe（token URL、自動開瀏覽器、資料落 %APPDATA%\Meowse）→ npm 安裝的 pi.cmd 能否被發現並 spawn（Rust 直接 spawn .cmd 疑慮）→ `browser status/open/extract/screenshot/close` 驗 Edge CDP。失敗看：SmartScreen/防毒、埠占用、公司政策擋 remote debugging。
3. **公司 MCP 傳輸型態**：stdio 與 http 各接一台真 server（測試連線→工具清單→唯讀試呼叫→寫入 ask 卡）；https endpoint 預期被擋提示 stdio 包裝——若內網只有 HTTPS，MCP 整條路需先有包裝方案。
4. **瀏覽器登入接管**：agent 開需登入內網系統→password 觸發接管卡→自己登入→agent extract 確認→重啟後登入保留；下載進 Library、上傳必核准、結帳頁停下。
5. **其餘**：圖片附件送真模型、session 記憶刷新是否丟上下文（現況預期會）、usage/cost 數字、中文路徑/IME、Windows token 隨機性、手機連線（預設 127.0.0.1 連不上，需 tunnel 自負風險）與手勢、聽寫/TTS/錄音（語音訊息預期只有文字佔位）、多日運行（巡邏早/午跑、晚被 cap 跳過為現況；睡眠喚醒、once 遲到補跑、data.json 成長與 UI 速度）。

完整 21 項逐步清單（操作→預期→失敗看什麼）見盤點子報告，重點已併入上列五組。

## v0.7 已修標註（2026-12-21，依上表逐項）

已修（有消費者程式碼＋測試）：Identity 搜尋 bug、子代理真 Stop、Feed Why＋刪除/Discuss taste、goal parent 驗證、Permissions Spaces/Schedules/connector Ask 真生效、Browser 四權限接真 API、晚間巡邏 cap、失敗 error 通知、語音真存音檔（未轉錄標示）、agent 工具二波（goal/tracking/subagent/feed/ideas）＋三型卡、桌面常駐雙平台（匣/autostart/quick-chat/原生通知/暫停主動）、備份含 workspace＋checksum、space postMessage bridge、密鑰掃描進 cargo test。

誠實限制（未修/部分）：下載 Ask 不可預判檔案（背景擋、前景跳卡）；Spaces Ask 讀取放行（只擋寫入）；Schedules Ask 不跳即時卡、進 Inbox 等手動核准；subagent handoff 回卡但不喚醒主 agent 自動彙整；Wayland 無全域快捷鍵（`meowse quick-chat` 替代）；Windows 桌面未實機；資料層 JSON 全檔重寫、Pi 程序 LRU、HTTPS MCP、前端虛擬化、自我改進背景工作仍待 v0.8+。


> v0.8.0 已修：資料層 journal+索引、Pi 生命週期、gzip、HTTPS MCP+resources/prompts、自我改進每日工作+NOTES、匯入萃取、web_search/web_fetch+citations、截圖回傳、排程 blocked/中斷補跑/hook 強化、前端虛擬化。未驗證：Windows Schannel 實機、真公司 HTTPS MCP、真 Pi 多模態。
