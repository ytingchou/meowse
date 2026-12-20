# Meowse v0.10.0 — Muse 1:1 對齊對照（v0.5 定調，逐版更新）

> 定調（2026-12-20 使用者原話）：「我們先 1:1 的複製整個 Muse bot 的功能之後再來思考客製化」
> 「讓整個 ui 的設計美感跟 ux flow 都跟 muse bot 一模一樣 不要自己設計」
>
> 誠實前提：**無 Muse 設計稿、無像素級量測**。本文件依 `~/docs/client-surfaces.md`（Muse iOS/web UI 規格）與
> `docs/parity.zh-TW.md` 盤點逐項對齊版面、資訊架構與流程；視覺為「依文件描述的乾淨中性風」，
> 不是從 Muse 截圖描摹。保留 Meowse 名字與貓咪頭像。客製化功能本版不加。

圖例：✅ 已複製（本地真功能）／🔁 本地替代（形狀相同、機制不同並明說）／☁️ 雲端做不到（附原因）

> **v0.10 更新**：對話文件卡（document_create 產出 PDF/DOCX/XLSX/CSV/PPTX/HTML，自檢徽章＋下載＋Library 入口）；Settings>Connectors Skills 管理（啟停 switch/版本/來源 pill/預覽 modal/匯出下載/匯入表單，形狀沿用既有 list-row/card）；Settings>General 軟體更新區（檢查/下載更新/每日檢查開關/離線錯誤明示）；無障礙（skip link、aria-live、focus trap、aria-current、焦點可見）；i18n 主要字串 zh-TW/en 即時切換。完整逐項狀態見 completion-100.zh-TW.md。

## UI / UX 殼層

| Muse 規格 | Meowse v0.5 實作 | 差異與原因 |
|---|---|---|
| Web 左側窄 icon rail：Chat、Search 固定最上，其下 Feed/Ideas/Goals/Library，分隔線後 Spaces，底部 menu（Settings/Keyboard shortcuts/Report an issue） | ✅ 同序 rail；Spaces 區放瀏覽器＋釘選檔案；menu 三項齊 | Spaces 內容為本地檔案/瀏覽器，非雲端託管 app |
| 窄視窗 rail 隱藏，底部 icon bar（前五項+More，More sheet 有 Tabs 與 Spaces 兩區、可 Move up/down） | ✅ ≤820px 底部 bar；More sheet 兩區＋排序（Chat 固定第一，順序存 config） | 手機同時是 iOS 五分頁形狀，底部多一顆 More |
| Chat 欄置中：頂部中央頭像圓圈＋名字在下方，點頭像開右側狀態面板；左上角 Search box | ✅ 頭像置中、名字在下；搜尋框在左側對話欄頂部 | — |
| 狀態面板 Activity/Approvals/Identity；排程在 Activity 頂部 Upcoming；Identity 編輯 MEMORY/SOUL/IDENTITY | ✅ 三分頁（手機加 Upcoming 分頁）；Upcoming 含新增/範本/See all/立即執行/Edit in chat 草稿/執行歷史/Permissions 入口；Identity 含 Edit name/Change avatar（草稿進 composer）/Share avatar＋記憶檔編輯與搜尋 | Mail 分頁無（☁️ Muse Mail 專屬信箱） |
| 訊息：使用者右泡泡、助理左帶頭像；反應 tray、引用、複製、刪除自己訊息（web 確認對話框）；**無編輯、無重新產生** | ✅ 全部照做；重新產生按鈕已移除（後端 API 保留未接 UI）；hover 動作列＋右鍵/長按選單（Reply/Copy/Select/Share/Delete＋反應 tray） | Share 為本地匯出/Web Share，無公開連結 ☁️ |
| 選項 chips dotted 邊框；核准卡 Allow/Deny；附件/圖片卡；步驟摺疊一行；串流逐字 | ✅ chips dotted；confirm 卡 Allow/Deny、select 卡 chips、input 卡；步驟「已完成 N 個步驟」摺疊；SSE 逐字＋thinking＋queue 顯示 | — |
| Composer 底部置中圓角 pill：附件、聽寫麥克風、送出；Esc 停止、Shift+Esc 聚焦 | ✅ pill composer；＋選單（附件/語音訊息/產生圖片/派子代理）；模型 Auto/Deep/Fast 低調收在 composer 內 | 模型切換是 Meowse 專屬，依指示低調呈現 |
| 快捷鍵 Cmd+K palette（對話/成果/檔案/目標＋導覽指令＋可直接送出為訊息）、Cmd+J、Cmd+Shift+K、Cmd+,、Cmd+P、Cmd+/ | ✅ 全實作；palette 含全文搜尋跳訊息、目標、檔案、導覽、送出訊息 | — |
| Side chats：主對話＋side chats，pin/rename/archive/delete 從列表 menu；標題搜尋與 Cmd+K 全文分開 | ✅ 主對話置頂不可刪；menu 含釘選/改名/設主對話/封存/刪除；標題搜尋獨立 | — |
| 手機：底部五分頁、Chat header 搜尋/設定、側面板 TABS/SPACES＋聊天列表、長按反應 tray、滑動回覆、Ideas 滑動 | ✅ 底部 bar＋More；header 漢堡（抽屜）/搜尋/齒輪；長按選單＋反應；右滑訊息引用；Ideas 右滑執行/左滑略過 | 真機手勢未驗證（headless 截圖＋程式路徑） |
| 視覺：中性底、留白、柔和圓角、細邊框低對比、無重陰影、系統字、細線 SVG icon、單一 accent、淺色預設深色/系統可切、reduced-motion | ✅ 全照做；移除 v0.2 橘棕色塊與 emoji 導覽（頭像貓咪保留） | 非像素級；無設計稿 |

## 功能 1:1（parity 缺口補齊）

| 領域 | v0.5 狀態 |
|---|---|
| Feed | ✅ brief 編輯（Edit/Generate，儲存即產生）、背景排程範本（feed-daily）、intro posts（Getting started 三帖，刪了不復活）、Love/討論（開 side chat）/Why/刪除、口味回饋記錄（love/skip/delete 進 taste 並注入產生 prompt）、搜尋過去帖。☁️ 雲端演算法/口味模型無，品質依 brief＋記憶＋模型 |
| Ideas | ✅ 執行（開對話開始做）/變成目標/略過、手機滑動、背景產生（Generate＋ideas-daily 範本）、starter ideas、14 天過期下架、略過記口味。手動新增保留但與策展卡同頁分區標示 |
| Goals | ✅ subgoals（巢狀一層）、拖曳排序（web）、完成/重開、進度日誌、goal 簡報（背景產生附日誌）、check-in 排程（goalId 連動、刪目標連帶刪）、mute 主動提醒 |
| 排程/主動 | ✅ v0.6：proactive 開關/頻率（低1/中2/高3）/主題/免打擾/mute 真生效；巡邏早午晚+feed/ideas/萃取預設啟用（seed flag、一鍵全關）；巡邏變化偵測無變化不通知；agent schedule_* 工具+排程卡+Edit in chat 真改；失敗重試+誠實通知；once 遲到補跑；未讀徽章 rail/手機+SSE。☁️ 原生 push、雲端常駐（電腦關機不跑） |
| Spaces/Library | ✅ 左側欄 Files（Spaces/Documents）＋Media（Images/Videos）＋System files＋回收桶；header 排序/grid-list/Select 多選刪除；卡片 menu Pin/Share（匯出）/Download/Delete（進回收桶可還原/永久刪）；Markdown 編輯儲存留版本快照＋版本歷史還原；v0.7 space 狀態 postMessage bridge（sandbox iframe 內可呼叫，parent 驗證來源 iframe、路徑以開啟的 space 為準不自報）＋備份含 workspace。☁️ 公開分享連結、30 天自動過期（本地不自動清，明說） |
| 記憶 | ✅ v0.6：真 TF-IDF（中文 bigram+多詞+IDF、cap+截斷標示）+agent memory_search/save/forget 工具（確認卡）；注入配額保尾段+people/groups INDEX 自動生成+session mtime 刷新；每日萃取預設啟用（去重+來源）；forget 擴掃真刪（含 Goals/ideas/inbox/排程/標題/workspace）+重掃驗證殘留清單；匯入/Identity 編輯。非語意向量，誠實標示 |
| 對話 | ✅ 刪除自己訊息、反應、引用、分享（本地匯出）、附件（圖片/檔案/拖放/貼上）、聽寫游標插入/附加不覆寫（Web Speech，不支援明說）、語音訊息手動開始/停止錄音（上限 120 秒）真存音檔進 Library＋對話內播放（🔁 無本機轉錄引擎，標示未轉錄不假裝）、附件二進位落盤 Library＋圖片縮圖重開還在、結構化卡片 card_list/card_agenda/card_options（選項一鍵回覆送回 agent）、目標/追蹤/子代理/排程/語音結構化卡（子代理 Stop、追蹤完成）、圖片生成入口（🔁 草稿進 composer，取決於 Pi provider） |
| 核准/權限 | ✅ Approvals 面板、Activity 執行中 Stop（對話 abort＋子代理真 kill）、Settings>Permissions 總覽＋Manage（Connectors/Websites/Spaces/Scheduled tasks 逐項 Allow/Ask/Deny 全真生效：Spaces Ask 讀放行寫跳卡、Schedules Ask 進 Inbox 等手動核准、connector Ask 最嚴格者勝、網站 Revoke、Reset approvals）；Browser 四權限接真 API（下載 Ask 事後放行：前景跳卡保留/拒絕移除、背景移除＋Inbox）；核准歷史 append-only（Approvals/Activity 可查、清除需 CLEAR 留紀錄）、Always allow 範圍授權可撤銷（Settings>Permissions/Approvals）；PowerShell/cmd 破壞指令同 bash 跳卡 |
| Settings panes | ✅ 對話框左側 panes：General（Appearance 淺/深/系統＋主題色、Usage、Language zh-TW/en 真切換、主動/通知、桌面常駐、Meowse 專屬 Pi 路徑/模型/doctor、軟體更新區）、Browser（造訪/下載/上傳/填憑證 Allow/Ask/Deny＋狀態/啟動/逐站權限）、Connectors（搜尋＋Available/Connected、公司內 MCP 管理、Skills 管理在其下方：啟停/版本/來源/預覽/匯入匯出）、Permissions、Data Controls（匯入/forget/匯出/Reset）、Help & Support、Legal info。無自創分頁；Messaging Channels/Devices/Wallet/Secure store 為 ☁️ 不放假入口，原因寫在 Legal 與本文件 |
| MCP/瀏覽器/子代理/Inbox/Skills 歸位 | ✅ MCP→Settings>Connectors；瀏覽器權限→Settings>Browser、操作入口在 rail Spaces 區；排程→Activity>Upcoming；記憶→Identity；子代理/Inbox→Activity；Skills→Settings>Connectors 下方。舊平鋪導覽全移除 |

## 雲端專屬（做不到，逐項原因）

- Meta 帳號 connectors 一鍵 OAuth（FB/IG/Messenger/Threads/WhatsApp）：需 Meta 平台授權；本地只連公司內 MCP。
- WhatsApp/IG 通道、Muse Mail、Invite/推薦碼、訂閱額度：帳號體系 ☁️。
- 原生 app、push 通知、主畫面 widgets、share extension、裝置配對（健康/簡訊/位置）：需原生 app 與配對協定；替代為響應式 web＋瀏覽器通知。
- 雲端 VM 常駐與跨裝置同步：本地程序關閉即停；替代為 export/import。
- 雲端瀏覽器與 CAPTCHA 代解：替代為本機 Chrome/Edge＋接管。
- Wallet 代付/購物保障/預核准自動買：支付整合 ☁️；結帳停下使用者接管。
- 電話外撥、簡訊、即時語音對話、Muse Image/Video 模型：☁️ 服務；替代為聽寫+TTS、provider 模型。
- Secure Vault 代存代填密碼、驗證碼保護管線：本地不存網站密碼，使用者接管登入。
- 公開分享連結（artifact/檔案/podcast）：需雲端託管；替代為匯出檔案。

## 分版（明說，不默默縮水）

- **v0.7 已做（原 v0.5.1 排程）**：雙平台系統匣常駐、開機自動啟動、Quick chat 全域快捷鍵、原生通知（落 Inbox 降級）、暫停主動。誠實限制：Wayland 無標準全域快捷鍵（桌面環境自訂綁 `meowse quick-chat` 替代）；GNOME 匣需 AppIndicator 擴充；Windows 未實機驗證。
- 語意向量搜尋：本地無 embedding 引擎，用 TF-IDF 加權並標示；真 Pi provider 若提供 embedding 再接。
- HTTPS MCP transport、MCP resources/prompts：v0.8 已支援（OS TLS）；mTLS/CRL/OCSP 未支援，設定含相關欄位明確報 tls_unsupported、UI 明示。
- 長對話分頁渲染（最近 200 則＋顯示更早），非真虛擬化。

## 未驗證（誠實）

真 Pi（DEMO echo 驗 UI 與 API）、Windows 實機（匣/通知/快捷鍵）、Linux 真桌面匣/通知、手機真機手勢、extension 真攔截、語音聽寫/錄音品質。
