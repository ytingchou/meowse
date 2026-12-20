# Meowse v0.8.0 缺口再盤點：對照 Muse 還缺什麼

> 盤點日期 2026-12-21。方法：讀 gap-audit-v0.6、audit-performance-proactive-memory、parity/ui-parity/README，對照 Muse 官方文件（~/docs/ 全部 22 份），三路抽查 src/、assets/index.html、extensions/、tests/ 是否真有消費者程式碼（宣稱真偽／剩餘缺口／未驗證與完成度）。
> 分類：①本地可補（S≤1 天／M 數天／L 週級＋價值高/中/低）②雲端天花板（原因＋本地替代）③已實作未實機驗證。

## 結論

**整體完成度（名目值，程式碼存在＋本機測試通過）：本地可達範圍約 70–76%，對 Muse 全功能約 53–60%。**
**風險調整值（未實機部分打折）：本地約 65–72%，全功能約 52–58%。**
v0.6 盤點為本地 55–60%、全功能約 45%。進步來源：v0.7 工具二波＋桌面常駐雙平台＋假設定清零＋備份含 workspace；v0.8 journal 資料層＋索引、HTTPS MCP＋resources/prompts、自我改進每日工作、web_search/fetch＋citations、排程 blocked/中斷補跑/hooks。

性質轉變：缺口不再是「骨架缺席」，而是 **①未實機驗證密度最高的一段（Windows 桌面、Schannel、真 Pi、公司 MCP）②深度與品質（自我改進規則式非語意、Feed 品味是標題字串、附件二進位損壞、語音不轉錄、文件產出無管線）③一直沒做的周邊（PWA、版本檢查、無障礙、國際化、備份加密、核准歷史）**。

宣稱真偽總評：v0.7/v0.8 主體**大多真修**，未發現「只寫文案無消費者」的假功能。問題三類：部分實作名詞過頭（前端「虛擬化」實為分頁渲染、blocked 無自動解除、web_search 依賴瀏覽器、README「claim 出處」實為 unmarked 標記）；文件殘留矛盾（README 下半部/parity/ui-parity 仍寫 HTTPS 未支援、data.json 全檔）；未標示新發現三處（見下）。

## 完成度對照表（同 v0.6 算法）

算法：核心面向粗估平均＋平台面向扣除雲端天花板後加權，區間呈現。±5% 內無意義；「實作存在」≠「實機可用」，v0.7/v0.8 新增面向恰是未驗證密度最高處，名目值系統性偏樂觀；全功能 % 受雲端天花板分母定義影響。

| 面向 | v0.6 | v0.8 名目 | 進步來源 | 殘餘落差（壓分主因） |
|---|---|---|---|---|
| 對話 | 70% | 80% | citations＋View sources、搜尋/抓頁、截圖回傳、目標/追蹤/子代理/語音卡、長對話分頁渲染 | 無清單/agenda/地圖/HTML widget/Letter 卡；附件二進位損壞、圖片不落盤 |
| 排程/主動 | 65% | 82% | blocked＋解除、中斷補跑、hook 強化、巡邏 cap 修復、常駐＋原生通知 | 時區固定 offset 無 IANA/DST；無 standing allow；併發無上限；blocked 無自動解除 |
| 記憶/Feed/Ideas | 55% | 72% | Feed Why＋taste 記錄、feed/ideas 工具、匯入萃取、拆 topic、relationships、NOTES | 無語意向量（TF-IDF 誠實標示）；無 claim 出處鏈/memory_explain；品味只是標題字串 |
| 目標 | 45% | 70% | goal/tracking 全套工具、獨立 tracking、parent 驗證、停滯維護 | 日誌只能新增；簡報非 letter 卡；無自動完成偵測 |
| 子代理 | 40% | 65% | subagent_spawn 附 context、真 Stop、handoff 回卡 | **handoff 不喚醒主 agent 彙整**；無即時進度/workflow 編排 |
| 自我改進 | 25% | 60% | 每日 03:30 五項工作＋NOTES＋匯入萃取 | **全規則式非語意**；shopping/travel 無；skill 只建議；多日效果未驗 |
| 瀏覽器 | 80% | 88% | 搜尋/抓頁、視覺迴路、Browser 四權限真 API | prompt injection 無圍欄；單 profile 互搶；結帳無結構化確認卡；web_fetch https 靠 CDP |
| 模型/用量 | 75% | 80% | zombie 回收、session LRU、version 快取 | 無預算警戒/依模型拆分；429 無專門呈現 |
| MCP | 70% | 88% | HTTPS（OS TLS＋caFile＋錯誤分類）、resources/prompts | 無 OAuth；sampling/roots/elicitation 不支援；無 mTLS/CRL/OCSP；Skills 無管理 |
| Windows 桌面 | 15% | 70%（名目） | 匣/autostart/Quick chat/toast/關窗語意全實作 | **全組未實機**；未封裝 exe 無 WinRT 身分 |
| 通道 | 15% | 25% | 原生通知＋Inbox 徽章 | 無 WhatsApp/IG（天花板）、無 ntfy/PWA 替代、手機連不上 |

面向外加分：journal＋倒排索引（小寫入 9.23→1.43ms、併發搜尋 2292→29ms）、gzip/ETag、備份含 workspace＋checksum、space bridge、secret_scan 進測試。

## 最大缺口前五

1. **未實機驗證是唯一真正的阻擋項** ③：P0 六項（pi.cmd spawn、真 Pi 串流/路由、extension＋核准攔截、公司 MCP 型態、Edge CDP、內網登入接管）一項都沒在公司機器驗過；不過則對應面向整段歸零。驗證本身 S–M/高。
2. **附件與語音半成品** ① M/高：非圖片附件 readAsText 二進位即損壞（PDF/zip/xlsx）、圖片不落盤重開消失；語音訊息固定錄 5 秒且不轉錄；聽寫覆寫既有文字。日常最高頻的「以為能其實不能」。
3. **核准信任地基缺口** ① M/高：無核准歷史（只回 pending、Activity 300 筆可清）、PowerShell 破壞指令不跳卡（Windows 公司機真實安全洞）、核准卡無 Always allow 建立路徑。
4. **子代理 handoff 不喚醒＋結構化卡片缺** ① M/高：派工結果只躺卡片要使用者自己讀；無清單/agenda/HTML widget/Letter 卡，選項 chips 靠解析文字。
5. **深度品質層** ① M–L/高：自我改進規則式（relationships 不寫關係性質、alignment 非合成、claim 無出處鏈）、Feed 品味標題字串不從討論/主對話學習、文件/簡報/試算表產出無管線與品質自檢、MCP 無 OAuth＋Skills 無管理。

## 缺口總表（①本地可補）

### 信任與文件（先修，便宜）
| 缺口 | 工作量/價值 |
|---|---|
| README 下半部/parity/ui-parity 與 v0.8 矛盾（HTTPS 未支援、data.json、resources 未支援、虛擬化名詞） | S/高 |
| journal 快照落後讀取：desktop/main 直讀 data.json 快照，未讀徽章/免打擾可能用舊值（load_db_readonly 已實作無消費者） | S/中 |
| 下載 Ask 不可預判時事後放行、文件未寫到這一級；mTLS/CRL/OCSP 未支援未明列 | S/中 |
| 語言設定 English 是假設定（存了不用）；聽寫/TTS 語言寫死 | S/中（移除假選項）或 M/低（真 i18n） |
| 子代理 session 池無 reap 巡邏；遷移驗證只比筆數 | S/低 |

### 核心體驗
| 缺口 | 工作量/價值 |
|---|---|
| 附件落盤 workspace/user/＋二進位正確處理＋大小上限＋影片抽幀提示 | M/高 |
| 語音轉錄（本機 whisper 或 provider STT）＋錄音手動停止不限 5 秒；聽寫改插入游標（S 先行） | M/高 |
| 結構化卡片：清單/agenda/HTML widget/Letter（fenced-block 約定＋渲染，文字解析 fallback） | M/高 |
| 子代理 handoff 喚醒主 agent 彙整（可關）；即時進度 SSE；workflow 批次派工範本 | M/高、M/中、L/中 |
| claim 出處鏈＋memory_explain 等價＋取代保留；memory_search 合併過去對話命中；匯入 ZIP（各家格式） | M/高、S/中、M/中 |
| Feed 品味摘要檔（每日產出主題偏好/反感＋證據，注入摘要）；產生管線先搜尋後寫作＋連結校驗；Ideas rationale/sources＋執行中狀態 | M/高、M/中、S–M/中 |
| 目標日誌單筆 edit/delete；簡報 letter 卡；tracking 到期提醒＋自動完成偵測綁巡邏 | S–M/中 |
| 時區 IANA/DST；排程併發上限＋run 逾時；blocked 自動解除＋429 分類；hook glob/regex/目錄 | M/中、S/中、M/中、M/中 |
| 手機手勢（滑動回覆/長按 tray/媒體檢視器）；訊息系統分享 | M/中、S/低 |

### 平台與整合
| 缺口 | 工作量/價值 |
|---|---|
| 核准歷史 append-only＋PowerShell/cmd 破壞 pattern＋Always allow scoped grant | M/高（pattern S/高先行） |
| web_fetch/web_search https 接 TLS 直連（擺脫瀏覽器依賴）；prompt injection 來源圍欄；結帳結構化確認卡；瀏覽器 per-task 租約 | M/高、S/高、S/中、M/中 |
| MCP OAuth 2.1＋PKCE loopback＋token 存 OS keychain；sampling/roots/elicitation；mTLS；CLI/UI resources/prompts 與 caFile 欄位 | M/高、M/中、M/中、S–M/中 |
| Skills 管理（啟停/檢視/編輯/新增/分享匯出）＋範本擴充（文件/研究/會議/試算表） | M/高 |
| 文件產出管線（docx/pptx/xlsx 約定＋渲染自檢＋doctor 工具鏈檢查）；PDF embed＋CSV 預覽（S 先行）；space 概念模型＋agent 改檔留版；Library 改名/用量 | M/高、M/中、S/中 |
| 自我改進語意化（規則打底＋Pi fast 語意回合，relationships＋alignment 先行，NOTES 可回溯）；NOTES 分工作目錄 | M–L/高、S/中 |
| PWA 殼＋區網/Tailscale 安全存取模式；ntfy/webhook 出站通知 | M/高 |
| 備份口令加密＋定期自動備份＋保留份數；skill/space 打包分享 | M/高、S–M/中 |
| 版本檢查（只提示）＋單例鎖；浮動按鈕/Keep awake/全域聽寫；桌面能力工具化（截圖/剪貼簿/視窗） | S–M/中、M/中、S–M/中 |
| 預算警戒/依模型拆分/429 呈現；token 改 cookie/header＋安全標頭＋OS keychain | S/中、S–M/中 |
| 全域單 Mutex 讀寫分離；SSE 重播；Feed/Library 真虛擬化＋API 分頁；journal 成長上限文件化 | M/中、S–M/低 |
| 無障礙 aria-live/focus trap/對比量測；圖片生成 provider 能力偵測（無則隱藏 chip 明說） | S–M/中、M/中 |
| cmd /C 參數展開修法（檔案/env 傳 prompt）；Schedules Ask 即時卡；Spaces Ask 讀取也問（可選） | M/中、S–M/中、S/低 |

## 雲端天花板（②誠實清單）

Meta 帳號 connector 目錄與 Muse Mail（刻意不做，公司內 MCP 替代）、WhatsApp/IG 通道、原生 app/push/widget/share extension、裝置配對（手機健康/簡訊/位置、Home Link/眼鏡/Quest）、雲端常駐與跨裝置同步（export/import＋autostart＋補跑替代）、雲端瀏覽器與 CAPTCHA 代解（本機 CDP 接管替代）、Wallet 代付/購物目錄/保障（結帳停下替代）、電話/簡訊、Muse 模型與 Image/Video/即時語音（provider 接入替代）、Feed 演算法與興趣圖譜（brief＋品味摘要替代）、語意向量記憶（TF-IDF 誠實標示）、Secure Vault 代存代填（刻意不存密碼）、公開分享/臨時下載連結（匯出替代）、訂閱額度/邀請碼、exe 簽章（憑證成本）、位置提醒（需配對手機）。

替代未做而值得做的：ntfy 通知、PWA（已列總表）。

## 未驗證清單（③公司機器最短清單）

P0＝不過核心鏈路斷掉；P1＝影響日常；P2＝後補。

| # | 項目 | 風險 | 最短步驟 | 優先 |
|---|---|---|---|---|
| 1 | pi.cmd 真 spawn | 失敗＝只剩 DEMO | doctor 看 Pi 路徑/版本 → 送訊息看串流 | P0 |
| 2 | 真 Pi 串流/steer/模型路由 | RPC 形狀不同→卡住/路由錯 | 長問題串流→插話→Esc→用量路由確認 Opus/Sonnet 5.5 | P0 |
| 3 | extension 工具＋核准攔截 | 未載入＝工具全滅；攔截失效＝危險指令直跑 | install-extension → 建排程看卡 → 危險刪除與寫敏感檔確認跳卡且拒絕真擋（PowerShell 刪除預期不跳卡，一併確認） | P0 |
| 4 | 公司 MCP 傳輸型態 | 只有 HTTPS/OAuth 則整條不可用 | stdio/http 各接一台：測試連線→工具清單→唯讀試呼叫→寫入 ask 卡 | P0 |
| 5 | Edge CDP＋內網登入接管 | 政策擋 debugging 或接管斷環＝公司場景無用 | browser status/open/extract/screenshot/close；agent 開內網系統→接管登入→extract→重啟登入保留；下載/上傳核准 | P0 |
| 6 | Windows Schannel＋caFile | 不過＝Windows HTTPS MCP 全滅 | 系統 CA 連一台→自簽設 caFile→故意設錯看錯誤分類（公司只有 HTTPS 時升 P0） | P1 |
| 7 | Windows 匣/toast/快捷鍵/autostart | 不過＝主動層回到記得開 exe | 匣圖示/選單暫停/退出→autostart 重開機→Quick chat→排程 toast，逐項記錄 | P1 |
| 8 | 真 Pi 多模態截圖＋圖片附件 | 看不到圖可能假裝看過 | 開圖表頁 screenshot 問數字；貼圖問內容；答不出但誠實＝可接受 | P1 |
| 9 | 語音/麥克風 | Edge 可能無語音服務 | 聽寫一句→朗讀→錄音存檔播放標未轉錄 | P1 |
| 10 | 多日巡邏/自我改進 soak | 整理品質差污染記憶；短測測不出 | 連跑 3–5 天含睡眠/關機：Activity、NOTES、記憶有無改壞、once 補跑。**P0 過後立刻啟動累積天數** | P1 |
| 11 | Linux 真桌面匣、手機真機、DDG 實網 | 降級/連不上/被擋 | 真桌面看匣與通知；tunnel 後真機手勢；web_search 查一詞不過則確認誠實報錯 | P2 |

順手確認：中文路徑/IME、SmartScreen/防毒、token URL 開瀏覽器、備份 export→import 真資料演練一次。

## 建議下一步

### v0.9：信任與日常品質（最高價值一批）
理由：骨架已齊，現在傷人的是日常高頻半成品與信任地基；實機驗證同步進行不佔開發。
- 文件對齊＋快照落後讀取＋下載 Ask/mTLS 明列（S/高）
- PowerShell 核准 pattern＋核准歷史 append-only＋Always allow（M/高）
- 附件落盤二進位正確＋圖片落盤；聽寫不覆寫＋錄音手動停止（轉錄視引擎可行性）（M/高）
- 子代理 handoff 喚醒彙整；web_fetch/search TLS 直連＋injection 圍欄（M/高）
- 結構化卡片第一批（清單/agenda/HTML widget）（M/高）
- Feed 品味摘要檔；claim 出處鏈第一批（寫入帶來源）（M/高）

### 之後
- v0.10：自我改進語意化、文件產出管線、MCP OAuth＋Skills 管理、PWA＋ntfy、備份加密自動化、PDF/CSV 預覽。
- 更後：workflow 編排、時區 DST、無障礙、國際化、版本檢查、桌面能力工具化、真虛擬化。

## 客製化轉換判準

建議門檻（四項全過才宣告「本地範圍 1:1 完成」轉客製化）：
1. **完成度**：本地名目 ≥75% 且風險調整 ≥70%（P0 驗證全過、折扣基本消除）。全功能 % 不設門檻，雲端天花板本來做不到。
2. **假宣稱清零**：設定逐一有消費者、文件與現況一致、已知限制全明示。v0.7/v0.8 大致達成，剩文件對齊與三處未標示（快照落後、下載 Ask 事後放行、mTLS 未明列）。
3. **實機驗證**：P0 六項全過；P1 匣＋autostart＋toast 過、Schannel 視公司 MCP 型態；多日 soak ≥3 天無記憶污染；備份還原演練一次。
4. **雲端天花板簽核**：通道替代（ntfy/PWA）、結構化卡片等逐項決定「客製化前補」或「放棄結案」，避免宣告後回頭補 1:1。

**目前還差**：名目 70–76% 在門檻邊緣，風險調整 65–72% 未達，差距全在未實機——P0 一項未驗、多日 soak 未啟動、備份演練未做、天花板未簽核。**宣告時點取決於公司實機驗證而非再寫功能**：P0 一次驗完（約半天）→ 同日啟動 soak＋備份演練 → 過後宣告。宣告用語用「本地範圍 1:1 完成」，不宣稱全功能完成（約 55–60%，天花板誠實保留）。

## v0.9.0 修復狀態（2026-12-20，本機實作＋自動化測試）

以下為本報告缺口在 v0.9.0 的處理結果；「已修」指程式碼＋自動化測試通過，不等於真 Pi/Windows 實機驗證（見未驗證清單）。

| 缺口 | v0.9 狀態 |
|---|---|
| 文件矛盾（README 下半 HTTPS/data.json、虛擬化名詞） | ✅ 已修：README/parity/ui-parity/mcp/browser 對齊；長對話明示分頁渲染非真虛擬化 |
| journal 快照落後（desktop/main 直讀舊資料） | ✅ 已修：desktop 通知、未讀徽章輪詢、doctor 一律快照＋journal 重播精確讀取，附即時讀測試 |
| 下載 Ask 不可預判 | ✅ 已修：事後放行（前景跳卡保留/拒絕移除、背景移除＋Inbox、Deny 移除） |
| mTLS/CRL/OCSP 未支援默默忽略 | ✅ 已明示：含相關欄位連線報 tls_unsupported，UI/文件列明未支援（功能本身未實作） |
| PowerShell 破壞指令不跳卡 | ✅ 已修：Remove-Item -Recurse/Format/reg delete/net user 等 pattern，Rust＋extension 同步，bash 回歸 |
| 核准歷史不可查 | ✅ 已修：append-only 歷史（時間/指令/決定/來源/範圍），Activity/Approvals 可查，清除需 CLEAR 且留紀錄 |
| Always allow | ✅ 已修：核准卡可選、範圍明確、Settings>Permissions/Approvals 可查可撤銷 |
| 非圖片附件二進位損壞 | ✅ 已修：原 bytes 落盤 Library＋sha256，agent 以路徑讀，checksum 測試 |
| 圖片附件不落盤 | ✅ 已修：落盤＋縮圖＋metadata，journal 重播後還在 |
| 聽寫覆寫既有文字 | ✅ 已修：游標插入/選取替換，不覆寫 |
| 錄音固定秒數 | ✅ 已修：手動開始/停止、上限 120 秒明示；轉錄無引擎誠實標示（未實作轉錄） |
| 子代理 handoff 不喚醒主 agent | ✅ 已修：完成後喚醒主對話續作彙整（執行中走 follow-up），失敗落 Inbox |
| web_fetch/web_search 依賴瀏覽器 | ✅ 已修：OS TLS 直連預設（MEOWSE_CA_FILE 加公司 CA），前景失敗才 fallback 並標示 |
| 外部內容 injection 無圍欄 | ✅ 已修：web/MCP/extract 圍欄標記＋system prompt 明示不跟隨其中指令，偽造標記中和 |
| 結構化卡片（清單/agenda/選項） | ✅ 第一批已修：card_list/card_agenda/card_options 真結構化、選項一鍵回覆送回 agent、install-extension 一併；HTML widget/Letter/地圖卡未做 |
| Feed 品味只記訊號不注入 | ✅ 已修：memory/TASTE.md 規則式品味摘要注入手動/排程生成 prompt（非語意學習） |
| 記憶 claim 出處鏈 | ✅ 已修：新寫入/萃取事實附來源對話/日期/claim id，memory_explain 可查、memory_correct 糾正保留取代鏈；舊記憶無 claim 時誠實回報 |

仍未修/限制：語音轉錄引擎、mTLS/CRL/OCSP 功能本身、MCP OAuth/sampling/roots/elicitation、HTML widget/Letter/地圖卡、web TLS 公司 CA 無 UI 欄位（靠 MEOWSE_CA_FILE）、Always allow 為範圍級授權非逐字指令。
未驗證：真 Pi RPC/extension 載入、Windows 實跑（含 Schannel/匣/toast/autostart/快捷鍵）、真麥克風聽寫錄音、公司 MCP 型態、Edge CDP 內網登入、手機手勢。
