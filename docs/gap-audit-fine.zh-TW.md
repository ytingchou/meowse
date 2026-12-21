# 細部落差盤整（gap-audit-fine）

> 本檔由多個盤整代理分章續寫。第一章「對話體驗」由 v0.14.0 實作時
> 盤整（來源：Muse `client-surfaces.md` 對話/手勢/狀態畫面/搜尋段落
> ＋已知 Muse 行為），逐項核對 Meowse 現況，缺項能做的已在 v0.14
> 補上，做不完的明列排 v0.15 第一優先。第二章「通知設計」同為
> v0.14.0 盤整。第三章起為 v0.14.0（commit 5cf7928）完成後的細
> 落差盤整：主軸是系統穩定性、可用性、UX 三軸，功能落差只在影響
> 三軸時深入；對照 Muse 官方文件（`~/docs/`）逐項拆子功能與品質
> 深度，每項標嚴重度（高/中/低）＋工作量（S/M/L）＋是否雲端
> 天花板（☁️＝本地架構必然、非實作深度問題）。

## 第一章：對話體驗（v0.14.0，2026-12-21）

圖例：✅ 已有且可用｜🆕 v0.14 本版補上｜🟡 部分/誠實降級｜⬜ 待補（v0.15 第一優先）

### 1. 串流呈現

| Muse 設計 | Meowse 現況 | 落差 | 處置 |
|---|---|---|---|
| 逐字串流、打字指示（三點） | SSE delta + rAF 繪製、typing 三點、thinking 尾段顯示 | 無 | ✅ |
| 步驟摺疊一行、結果優先 | steps `<details>` 摺疊「已完成 N 個步驟」、執行中顯示已完成數 | 無 | ✅ |
| 串流不搶捲動（往上看不被拉回） | 原本每次 paint 強制 scrollBottom | 使用者回看歷史會被串流拉走 | 🆕 近底部才自動捲；往上看時顯示「↓ 回到最新」pill |
| 長訊息摺疊 | 原本全展開 | 長貼文/長回覆佔滿畫面 | 🆕 >1500 字預設收合＋展開全文/收合（狀態記住） |
| Markdown：表格 | 有表格但全 `<td>`、寬表溢出 | 無表頭樣式、手機溢出 | 🆕 首列 `<th>`、`.table-wrap` 橫向捲動 |
| Markdown：程式碼 | 有 code block | 無語言標籤/複製鈕 | 🆕 語言標籤＋「複製」鈕 |
| Markdown：引用/分隔線/巢狀清單/有序清單 | 原本不支援 blockquote/hr，ol 當 ul | 引用與編號遺失語意 | 🆕 blockquote、hr、ol、巢狀 li 縮排、task checkbox 沿用 |
| 訊息分段多泡泡 | 一則 assistant 訊息一個泡泡（段落分 `<p>`） | Muse 會拆多則訊息；Meowse 以 Pi 一輪一則為單位 | 🟡 誠實差異：拆泡泡需 agent 端分段訊號，排 v0.15 評估（見待補） |
| 反應（reaction tray、即時） | 長按/hover 反應 tray、reactions pill | 原本全量 re-render 會跳捲 | 🆕 樂觀即時更新 DOM、失敗回滾；雙擊 assistant 訊息切換 ❤️ |
| 引用回覆呈現 | quote 區塊＋reply bar | 無 | ✅ |
| 附件/圖片卡 | 圖片縮圖＋Library 路徑、檔案 chip | 圖片不能放大 | 🆕 點圖 lightbox（放大＋下載） |
| 選項 chips | 文字「選項：A/B」解析 chips＋options 結構卡 | chips 可重複點 | 🆕 點過同組停用＋✓；結構卡原本就有 answered 狀態 |
| 核准卡 | 🙋 需要你幫忙卡（Allow/Always allow/Deny、select、input） | 無 | ✅ |
| 狀態卡 | schedule/goal/tracking/subagent/list/agenda/options/document/widget/letter/map/voice 卡 | 無 | ✅ |
| 日期分隔 | 原本只有每則時間 | 跨日難定位 | 🆕 今天/昨天/日期分隔線 |

### 2. 輸入（composer）

| Muse 設計 | Meowse 現況 | 落差 | 處置 |
|---|---|---|---|
| 自動增高 | autoGrow 至 180px | 長輸入只能小窗捲 | 🆕 >300 字出現展開鈕（50dvh） |
| IME 組字不誤送 | isComposing 判斷 | 舊瀏覽器 keyCode 229 未擋 | 🆕 補 229 guard |
| 草稿（每對話） | localStorage＋後端 draft、切換保存/還原、列表「· 草稿」 | 無 | ✅ |
| 拖放/貼上附件 | drop/paste/檔案選單、12MB 上限、圖片預覽 chip | 無 | ✅ |
| 聽寫 | Web Speech 插入游標處不覆寫、語音訊息錄音＋轉錄 | 依瀏覽器支援 | ✅（誠實標示） |
| steer 插話 | 執行中 Enter = steer、↪ 標記、queue bar | 送出鈕執行中變停止、打字後點按會誤停 | 🆕 有輸入時送出鈕＝插話送出，沒輸入才是停止 |
| follow-up 排隊 | 後端支援、queue bar 顯示 ⏭ | UI 無入口 | 🆕 Alt+Enter 排隊、hint 與快捷鍵表明示 |
| 停止 | Esc/停止鈕 abort | 無 | ✅ |
| 處理中 placeholder/hint | 原本固定文案 | 不知道可插話 | 🆕 執行中 placeholder「插話或排隊下一件事…」＋hint 說明三種動作 |
| 快捷鍵 | Cmd+K/J/Shift+K/,/P//、Shift+Esc、Esc、Enter | 缺 Alt+Enter/雙擊說明 | 🆕 補進快捷鍵表 |

### 3. 組織

| Muse 設計 | Meowse 現況 | 落差 | 處置 |
|---|---|---|---|
| 主對話/side chats、釘選/封存/改名/刪除 | 列表分區＋選單全有、主對話不可刪 | 無 | ✅ |
| 搜尋（全文＋標題） | Cmd+K palette（對話/成果/檔案/目標）、標題搜尋、對話內搜尋 Cmd+Shift+K | 對話內搜尋只跳第一筆 | 🟡 多筆跳轉排 v0.15 |
| 未讀指示 | 原本只有 Inbox 總徽章 | 每對話未讀不可見 | 🆕 `lastReadAt`＋列表未讀數徽章（開啟清零、舊資料不爆量） |
| 處理中指示 | 列表 dot | 不明顯 | 🆕 脈動 dot＋「· 處理中」文字；頭像狀態列「對話處理中（N）」 |
| 結果送達原對話 | 子代理/排程結果回原對話＋Inbox | 無 | ✅ |
| View sources | 引用編號＋View sources 面板 | 長按選單沒有 | 🆕 長按/右鍵選單加 View sources（有來源才出現） |

### 4. 情緒節奏

| Muse 設計 | Meowse 現況 | 落差 | 處置 |
|---|---|---|---|
| 空狀態建議 | 問候＋建議 chips＋今日概覽 | 建議固定 | 🆕 有待核准時加「🙋 有 N 件待核准，查看」chip；其餘維持 |
| 錯誤文案 | toast 錯誤 | toast 消失就沒了、不能重試 | 🆕 inline 錯誤卡（⚠️ 這一輪沒有完成＋原因＋重試上一則/知道了） |
| 等待進度誠實 | typing/thinking/steps 執行中計數、狀態列 | 無假進度百分比 | ✅ |
| 完成通知不過度 | 桌面/ntfy 依免打擾/總開關、Inbox 落地 | 無 | ✅（v0.14 服務/更新/權限事件同閘門） |
| 反應即時 | 見 1 | 跳捲 | 🆕 樂觀更新 |

### 5. 手機手勢

| Muse 設計 | Meowse 現況 | 落差 | 處置 |
|---|---|---|---|
| 長按選單（reaction tray＋Reply/Copy/Select/Share/Delete） | 長按 550ms＋右鍵同選單 | 缺 View sources | 🆕 補上（見 3） |
| 滑動回覆 | 右滑 >56px 引用回覆 | 無滑動視覺回饋 | 🟡 視覺回饋排 v0.15 |
| 反應 tray | 長按選單頂部 tray | 無 | ✅ |
| 底部導覽 | bottomBar（前 5 分頁＋More）＋drawer | 無 | ✅ |
| 雙擊 ❤️（Android） | 原本無 | — | 🆕 web 版 dblclick |

### 6. 處理中仍可對話（v0.14 追加需求實測）

架構本來就是 thread-per-connection＋每對話獨立 Pi session，實測
（tests/v14.rs `chat_stays_responsive_while_processing`，fake-pi）：

- A 長任務（30s slow）中：GET /api/chats 11–18ms、B 送訊息 POST
  約 183ms、B 完成約 200ms 且 A 仍在跑（平行 session 不互卡）。
- 同對話 steer POST 約 100ms、followUp POST 約 100ms（fire 立即回）。
- 背景排程 run POST 約 99ms 立即回；排程跑時前景 B POST 84ms、
  完成 183ms。
- 核准卡等待中：狀態列「等待核准（1）」、其他對話 C POST 101ms、
  完成 200ms。
- 本版修掉的前端阻塞：執行中送出鈕誤停（見 2）、串流搶捲動（見 1）。
- 誠實註記：fake-pi 單執行緒，steer 在 fake 端排隊；真 Pi 的 steer
  即時生效未實機驗證。POST 約 100–190ms 含 session 確認與模型路由，
  非阻塞等待串流完成。

### 7. 待補（v0.15 第一優先）

1. ⬜ assistant 多泡泡分段：需 Pi/agent 端分段訊號或約定分隔符，
   前端拆泡泡＋逐段出現節奏（目前一輪一泡泡、段落分明）。
2. ⬜ 對話內搜尋多筆跳轉（上一筆/下一筆＋高亮計數）。
3. ⬜ 滑動回覆視覺回饋（跟手位移＋圖示），與長按震動回饋
   （navigator.vibrate，支援才用）。
4. ⬜ 空狀態建議個人化（依目標/排程/未讀動態產生，而非固定四句）。
5. 🔬 真 Pi steer/follow-up 即時性、真手機手勢（長按/滑動/底部
   導覽）、聽寫真機——未實機驗證清單同 completion-100。

## 第二章：通知設計（v0.14.0，2026-12-21）

圖例同第一章。Muse 通知設計要點：核准請求可推播且附 Allow/Deny
（iOS 通知列按鈕、Android Review 開 app）、滑掉不等於拒絕；狀態畫面
Approvals/Activity/Upcoming；完成不過度打擾。Meowse 本地對應：
桌面原生通知＋ntfy（手機）＋toast＋Inbox/徽章/狀態列/匣 tooltip。

### 1. 分級與管道

| 等級 | 事件 | 狀態列 | toast | 桌面 | ntfy | Inbox/徽章 | 免打擾 |
|---|---|---|---|---|---|---|---|
| 即時打斷 interrupt | 核准等待、崩潰重啟/熔斷/更新回退、安全阻擋 | ✅ 最高優先 | ✅ 可點直達 Approvals | ✅ | ✅ 高優先 | ✅ | 仍打斷（尊重總開關/逐類關閉） |
| 一般 normal | 排程結果、子代理完成、更新可用/完成、權限變更、預算警戒 | ✅ | ✅ 可點直達對話/Activity | ✅ | ✅ | ✅ | 只進 Inbox 徽章 |
| 安靜累積 quiet | 巡邏（無變化不通知）、Feed 新帖、Ideas 新建議、安靜回顧 | 巡邏中顯示 | ❌ | ❌ | ❌（巡邏變化才一般通知） | ✅ 只亮徽章 | 同左 |

實作：`v14::notify_category/notify_level/notify_channels` 純函式路由表
（有測試）；既有閘門（desktop::notify 免打擾、ntfy 事件開關、主動暫停、
proactive gate 頻率/mute）沿用。🆕 本版補：分級路由表成文＋測試、
逐類開關（見 4）。

### 2. 時機合併

| Muse 設計 | Meowse 現況 | 處置 |
|---|---|---|
| 短時間多事件合併 | 原本逐則跳 toast/桌面 | 🆕 同來源同標題合併窗（一般 60s、interrupt 30s、失敗 5 分鐘防洗版）：窗內只打擾一次，歷史計數合併（×N）；前端 toast 同訊息合併計數 |
| 同一事件不重複 | 狀態列 headline 變化才推、更新 Inbox 同版只一次、巡邏無變化不通知 | ✅＋🆕 合併去重 |
| 正在看該對話不跳 toast | 原本照跳 | 🆕 核准 toast 在正在看該對話且分頁可見時不跳（卡片本身可見，已讀即消）；notify 事件同理 |
| 核准逾時提醒節奏 | 原本無提醒（ask_help 10 分鐘逾時 deny） | 🆕 2 分鐘、5 分鐘各提醒一次（最多兩次），ask_help 與 extension 卡都適用 |
| 失敗不洗版 | 排程失敗跳 error 通知 | 🆕 失敗類合併窗拉長 5 分鐘 |

### 3. 呈現

| Muse 設計 | Meowse 現況 | 處置 |
|---|---|---|
| 標題內文白話 | 「🙋 核准還在等你（已等約 N 分鐘）」「排程「X」已完成/執行失敗：原因」 | ✅ |
| 點擊直達 | 原本 toast 不可點 | 🆕 toast 可點：核准→Approvals、帶 chatId→該對話、Feed/Ideas→分頁、其餘→Activity；狀態列點擊開對應分頁（v0.14） |
| 核准通知附 Allow/Deny | 桌面原生通知無按鈕（OS 限制）、ntfy 無 action 回呼到本機 | 🟡 誠實降級：Telegram 通道有核准按鈕（v0.12）；桌面/ntfy 點擊開 UI 處理，滑掉不等於拒絕（卡片仍在 Approvals/狀態列） |
| 未讀計數四處同步 | rail 徽章、匣 tooltip/pending、頭像狀態列、Inbox | ✅ 同源 `/api/status`＋SSE status/inbox 事件＋sync_desktop_pending；已讀後 refreshBadges 同步清零（有未讀測試） |

### 4. 控制

| Muse 設計 | Meowse 現況 | 處置 |
|---|---|---|
| 逐類開關 | 原本只有總開關＋權限變更開關＋ntfy 事件開關 | 🆕 Settings > General 通知逐類開關：核准/排程與子代理/巡邏/Feed/Ideas/更新/系統（關閉只停打擾，Inbox/徽章/狀態列照累積） |
| 免打擾 | quietHours（核准繞過、尊重總開關） | ✅ |
| 暫停主動 | 匣/桌面 proactivePaused＋主動開關/頻率/mute＋一鍵全關 | ✅ |
| 通知歷史可查 | recent_notifications 只有 message/level | 🆕 歷史帶類別/等級/chatId/合併計數，Activity「通知歷史」區顯示（本次啟動以來 50 筆）；Inbox/Activity 為持久紀錄 |

### 5. 待補（v0.15）

1. ⬜ 桌面原生通知 Allow/Deny 按鈕（需各 OS 通知 action 回呼，
   Windows toast action/Linux DBus action，實機驗證後再做）。
2. ⬜ ntfy action 按鈕回呼（需手機端能連回本機/區網，安全模型先行）。
3. 🔬 真桌面通知/ntfy 手機端收到 interrupt 與提醒節奏未實機驗證。

## 第三章：盤整方法與量測證據（v0.14.0 後）

### 1. 方法與限制（誠實註記）

- 對照來源：Muse 官方文件 `~/docs/`（client-surfaces、scheduling-
  and-watching、memory、goals、spaces、artifacts、files-and-library、
  browser、connectors、calls-texts-notifications、privacy-and-
  credentials、data-handling、feed、ideas、media、voice 等）＋
  Meowse `docs/completion-100.zh-TW.md` 宣稱逐項抽查程式碼。
- 程式碼盤點：`src/*.rs` 共約 37,600 行（app.rs 11,182 行最大）、
  `assets/index.html` 3,824 行/259KB、`tests/*.rs` 共 164 個
  `#[test]`（含 src 內單元測試）。本機無 cargo，測試未能重跑；
  實測改用 `dist/meowse-linux-x86_64`（v0.14.0）隔離資料目錄跑。
- 加速 soak（量測腳本放 /tmp，不進 repo）：DEMO 模式、supervisor
  開啟、退避加速。建立 120 個對話、送 60 則訊息、16 執行緒 × 150
  次混合請求（列表/狀態/搜尋/讀對話/草稿寫入）共 2,400 次、40 次
  SSE 連上即斷、20 條慢速半開連線、1 條 2MB 未結束 header、
  kill -9 子程序兩次（一次閒置、一次寫入爆發中）、之後閒置
  3 分鐘取樣。全程約 4 分鐘（加速負載，非 30–60 分鐘真時 soak；
  長時間洩漏仍未證，見落差 S-14）。
- 規模量測：合成 500 對話 × 100 訊息（data.json 35.5MB）冷啟動與
  高頻路徑延遲。
- 未實機：真 Pi、Windows、真公司 MCP、真手機、真桌面通知——沿用
  completion-100 的 🔬 清單，本章不重複宣稱已驗。

### 2. 量測數字（本章所有延遲結論的依據）

| 項目 | 數字 | 判讀 |
|---|---|---|
| 冷啟動到 health OK（空資料、含 supervisor） | 110ms | 優秀 |
| 冷啟動到 health OK（35.5MB 資料） | 754ms | 可接受；隨資料線性成長 |
| 每條新連線延遲地板（index/列表/狀態/搜尋/送訊息 p50） | 一律約 100ms | **accept 輪詢 100ms 造成**（http.rs serve_bind 非阻塞 accept + sleep 100ms）；處理本身遠小於此 |
| 2,400 次混合請求（16 併發） | 0 錯誤、約 30 秒跑完（約 80 req/s）、p95 約 106–110ms、max 133ms | 無錯誤，但吞吐被 accept 輪詢與全域鎖壓住 |
| RSS：啟動 / 負載後 / 閒置 | 8.3MB / 22.9MB / 8.7MB（重啟後） | 輕量；負載後不回落到啟動值（allocator 保留），閒置 3 分鐘零成長 |
| RSS（35.5MB 資料） | 202MB（約資料檔 5.7 倍） | 全量 Db 常駐記憶體＋索引；資料長大線性吃 RAM |
| 閒置 CPU | 20 秒約 0.01–0.03 秒（約 0.1%） | 優秀；但多個輪詢迴圈（accept 100ms、supervisor 200ms、排程 15s、匣 5s）疊加 |
| 閒置檔案成長 | 3 分鐘零成長（home 222,686 bytes 不變） | 無 log/journal 閒置膨脹 |
| journal/compaction | 負載中 journal 在 5KB–73KB 間震盪、快照 164KB | compaction 門檻（256 筆/128KB）有在回收 |
| SSE 斷線滯留 | 40 次連上即斷後 threads 3→43、fd 4→44，2 秒後未回收 | **斷線靠 25 秒 ping 寫入失敗才發現**；subs 清單靠 broadcast 才清 |
| 慢速連線 | 20 條半開 header 時 health 10ms | thread-per-connection 擋得住（上限 128） |
| 2MB 未結束 header | RSS +2.4MB、health 96ms | header 行無長度上限，read_line 全收進記憶體 |
| kill -9 子程序（閒置） | supervisor 489ms 內恢復、120 對話完整 | watchdog 有效（退避已加速；正式退避首跳 1 秒） |
| kill -9 子程序（寫入爆發中） | 445ms 恢復、120 對話完整、journal 重播無損 | journal+fsync 設計成立 |
| 搜尋（500 對話首次） | 723ms（索引建立），之後約 100ms（accept 地板） | 首次搜尋有感等待、無進度提示 |
| 對話列表回應（500 對話） | 179KB JSON | 無分頁；手機區網下每次刷新全量 |
| 單對話回應（100 訊息） | 81KB JSON | API 全量回傳，UI 只顯示最近 60 則 |

關鍵結論：**目前高頻路徑延遲幾乎全是 accept 輪詢的 100ms 地板**，
不是處理慢。v0.14「處理中可對話」實測的 POST 約 100–190ms、
GET 11–18ms（keep-alive 連線）與此一致：新連線必付約 100ms，
已建立連線才快。瀏覽器 keep-alive 能遮住一部分，但 SSE 重連、
手機切換網路、CLI、extension 回呼每次都是新連線。

## 第四章：系統穩定性

圖例：嚴重度 高/中/低｜工作量 S（<1 天）/M（數天）/L（週級）｜
☁️ 雲端天花板（本地必然）｜🔬 未實機。

### 1. Panic / unwrap 盤點

`src/` 共 695 處 `.unwrap()`、0 處 `.expect()`、3 處 `unreachable!()`、
0 處 `panic!()`/`todo!()`。其中約 540 處是鎖取得
（`lock().unwrap()` 等），app.rs 佔 475 處（447 處鎖）。其餘多為
測試碼與確定不失敗的轉換。真正的風險不在數量，在形狀：

| # | Muse 做法 | Meowse 做法 | 落差 | 嚴重度/工作量/☁️ |
|---|---|---|---|---|
| S-1 | 雲端 runtime 程序隔離；單一請求崩潰不拖垮服務，背景工作重啟後 resume 或標 stopped | 無 `catch_unwind`、無 panic hook。HTTP handler panic → 連線執行緒死，且 `active` 計數器 fetch_sub 在 handle_conn 之後、panic 時跳過 → **計數只增不減，累積 128 次後所有新連線被直接關閉且永不恢復**（只能重啟） | 單點小 bug 可演變成永久拒服；supervisor 看不到（程序還活著） | 高 / S / — |
| S-2 | 同上 | 任一執行緒持鎖時 panic → Mutex poisoned → 之後所有 `lock().unwrap()` 連鎖 panic。store 是全域單鎖（269 處 `store.lock().unwrap()`），毒化後幾乎每個 API 都死，但程序不退出、supervisor 不重啟 | 「活著但全壞」是最難自癒的狀態；目前無毒鎖復原（`unwrap_or_else(into_inner)` 只在測試 SERIAL 用） | 高 / M / — |
| S-3 | 平台有 crash 記錄與診斷 | panic 只印 stderr；autostart/匣常駐時 stderr 無處去（無 log 檔、無 crash dump）。doctor 只看 supervisor.json | 使用者回報「壞了」時無證據可查；熔斷後也只剩最後退出碼 | 中 / S / — |

### 2. 子程序管理

28 處 `Command::new`、47 處 `thread::spawn`。Pi/MCP/browser 各有
kill+wait 回收（pi.rs reader EOF wait、mcp.rs kill、browser.rs
Browser.close→kill→wait），zombie 處理是認真的。缺口在樹與孤兒：

| # | Muse 做法 | Meowse 做法 | 落差 | 嚴重度/工作量/☁️ |
|---|---|---|---|---|
| S-4 | runtime 統一管理 worker 生命週期 | supervisor stop/restart 用 `child.kill()`（SIGKILL/TerminateProcess）只殺子程序；子程序底下的 Pi session（最多 8+子代理 4）、MCP stdio server、Chrome 是孫程序，**無 process group / Job Object，全部變孤兒繼續跑**，佔 profile 鎖、埠與模型配額；新子程序再開一份 | 每次 restart/更新都可能留一窩孤兒；Chrome profile 被孤兒鎖住時新瀏覽器起不來 | 高 / M / — |
| S-5 | 同上 | browser ensure_running 發現無回應時 `inner.child = None` 直接丟棄 Child handle（不 kill 不 wait）：瀏覽器若只是卡住而非死亡，變孤兒且同 profile 重啟衝突 | 「自動重啟」在卡死情境下製造第二個問題 | 中 / S / — |
| S-6 | 工具輸出有界 | Pi stderr `read_to_string` 無上限全收；Pi stdout 逐行 read_until 無行長上限；MCP 結果有截斷但 stdio 行同樣無界 | Pi/MCP 異常狂噴輸出 → 記憶體無界成長；soak 未觸發（DEMO），程式碼面確定存在 | 中 / S / — |
| S-7 | 背景工作逾時有界 | Pi request 有 timeout，但 prompt 是 fire-and-forget：Pi 卡住不回 agent_end 時，該對話 running 狀態無看門狗（oneshot 有 900 秒上限，互動對話沒有）；MCP timeout 後連線不殺、alive() 只看程序存活，卡死的 MCP server 每呼叫都等滿 timeout（預設 30 秒） | 「處理中」可以無限期假裝進行；使用者只能手動停止/重啟 | 中 / M / — |

### 3. 鎖與死鎖面

125 處 Mutex、5 處 RwLock、19 處 OnceLock。App 有約 30 把鎖，
store 全域單鎖是主瓶頸：所有 API、排程、子代理、核准歷史共用
一把 `Mutex<Store>`，且 save() 在鎖內做全量 diff（掃所有對話
指紋）＋ journal append＋fsync。鎖序未成文：GET chat 是
store→streams，post_message 先讀 streams 再取 store（分段取放、
目前未巢狀持有，但無規則保證未來不巢狀）。

| # | Muse 做法 | Meowse 做法 | 落差 | 嚴重度/工作量/☁️ |
|---|---|---|---|---|
| S-8 | 資料層有交易與並發控制 | workflow 平行步驟（上限 4）各自 load-modify-write `workflows.json`，**無鎖＋非原子寫（plain fs::write）**：並行 set_state 互相覆寫、寫一半崩潰整檔壞掉後 load 回預設值（定義與 runs 全失） | workflow 是目前資料安全最弱的一塊，與 journal 的認真程度不一致 | 高 / S / — |
| S-9 | 同上 | `atomic_write` 暫存檔名只含 pid：同程序多執行緒同時寫同一路徑（v11 設定、desktop 設定、update 設定都有多寫者）共用同一暫存檔，內容互撞後 rename 出去 | 偶發設定檔損壞、難重現；修法是暫存名加隨機/執行緒 id | 中 / S / — |
| S-10 | 同上 | sidecar 設定檔（v08/v11/v12/workflows）load 失敗一律 `unwrap_or_default` 靜默重置，不備份壞檔、不通知 | 損壞被「修好」成預設值，使用者不知道設定何時消失 | 中 / S / — |
| S-11 | 查詢不擋寫入 | 全域 store 鎖＋save 全量 diff：資料越大，每次草稿存檔（打字停頓 600ms 觸發）掃全部對話指紋並 fsync；35MB 資料下 RSS 202MB、冷啟動 754ms | 長期使用後高頻路徑逐漸變鈍；目前被 100ms accept 地板遮住，修好 accept 後會現形 | 中 / L / — |

### 4. 資料安全（journal/備份/斷電）

這是 Meowse 最強的一塊：append-only journal＋CRC＋sync_data、
torn write 截斷、compaction 原子替換、外部改寫偵測、遷移驗證
失敗回退舊模式、備份逐檔 checksum＋匯入前備份現況＋加密備份。
kill -9 寫入中實測無損（第三章）。落差在邊界：

| # | Muse 做法 | Meowse 做法 | 落差 | 嚴重度/工作量/☁️ |
|---|---|---|---|---|
| S-12 | 寫入失敗會浮現給使用者 | `save()` 回傳 `()`：journal append 失敗（磁碟滿/權限）只 eprintln，API 照回成功。168 處 `store.save()` 呼叫端無從得知未落盤 | 磁碟滿時使用者以為存了、重啟全失；且無磁碟空間預警（Muse 有 storage notice） | 高 / M / — |
| S-13 | 已讀/狀態跨裝置一致 | v0.14 新增 `last_read_at` **未納入 chat_fingerprint**（store.rs 指紋函式漏了新欄位，註解明說新增欄位必須同步）：只改已讀時間的 save 產生空 ops、不落 journal；若之後無其他變更觸發 compaction，重啟後未讀徽章復活 | 第一章「未讀徽章」宣稱部分不成立；且同類漏欄位未來會再發生（無自動檢查） | 中 / S / — |
| S-14 | 平台持續運行驗證 | 無 30–60 分鐘真時 soak、無長時間（數天）運行證據；本次加速 soak 4 分鐘 + 閒置 3 分鐘零成長只是初步 | 慢洩漏（subs 清單、notify_seen、auth_failures 等 HashMap 只增不清的面）未被時間驗證；notify_seen/auth_failures/hook_pending 無上限清理 | 中 / M / — |
| S-15 | 備份在雲端、還原有版本 | 備份含 workspace/db/記憶且 checksum 完整，但：還原覆蓋同路徑檔案非交易（中途崩潰半新半舊，靠 backup-before-import 人工救）；自動備份密碼只存記憶體，**每次重啟後自動備份靜默失效直到使用者重新輸入**（只在失敗時進 Inbox）；備份與本體同碟同目錄樹，碟壞全失 | 備份「有」但可用性打折；異地備份是本地必然（☁️），其餘可補 | 中 / M / 部分☁️ |

### 5. 錯誤恢復（實測 kill）

| 情境 | 結果 | 落差 | 嚴重度/工作量/☁️ |
|---|---|---|---|
| 服務子程序 kill -9 | supervisor 489ms 恢復、資料完整、事件進 Inbox | 正式退避首跳 1 秒起；連續崩潰 5 次/10 分鐘熔斷後需人工重啟（設計如此，有通知） | 低 / — / — |
| 寫入中 kill -9 | 445ms 恢復、無損 | — | 低 / — / — |
| Pi session 死亡 | reader EOF 排空 pending、錯誤浮現、下一則訊息重啟 session（程式碼+fake-pi 測試） | 真 Pi 未實機 🔬；互動對話卡死（不死不回）無看門狗（S-7） | 中 / M / — |
| MCP 斷線 | process_died 移除連線、下次呼叫重連；當次呼叫失敗不自動重試 | agent 要自己決定重試；卡死（不死）情境每呼叫等滿 timeout（S-7） | 中 / S / — |
| 瀏覽器死亡 | ensure_running 自動重啟一次、profile 保留 | 卡死情境孤兒問題（S-5）；重啟後分頁/頁面狀態不還原（Muse browser task 可 resume） | 中 / M / 部分☁️ |
| 網路中斷 | 更新檢查離線記 lastError 不吵人；web 抓取有 timeout；排程失敗重試一次＋blocked 冷卻 | Pi provider 斷線時互動對話只拿到錯誤文案、無「網路恢復後自動續跑」；ntfy/Telegram 斷線無佇列補送（通知遺失只剩 Inbox） | 中 / M / 部分☁️ |
| 程序重啟中斷的工作 | 排程 run 標 interrupted＋可補跑；草稿/未讀/狀態回復 | **workflow run、子代理、核准卡無中斷回復**：workflow 卡在 running 永遠不動、子代理狀態停在 running、核准卡消失且歷史無 timeout 紀錄。Muse 是 resume 或標 stopped | 高 / M / — |

### 6. 升級遷移安全

更新三檔（下載暫存/校驗/備份替換/pending/崩潰回退）設計完整，
但確認時機有洞：新版在 `App::new` 一啟動就因版本吻合清除
pending（consume_service_events），**在 HTTP 真正綁埠、health
通過之前**。新版若在 App::new 之後、60 秒健康期之內崩潰，
pending 已清、supervisor 不再回退，只剩退避重啟新版直到熔斷。
另外資料格式只有向前遷移（v0.7→v0.8 有備份與驗證，是範本），
但新版寫過的資料降版回舊版時靠「外部改寫偵測」重置 journal，
新欄位會被舊版 serde default 吞掉——回退 binary 不等於回退資料。
嚴重度 中 / 工作量 M / 非☁️。

## 第五章：可用性

| # | Muse 做法 | Meowse 做法 | 落差 | 嚴重度/工作量/☁️ |
|---|---|---|---|---|
| A-1 | 雲端常駐：app 關閉、手機關機，排程照跑、結果推播（scheduling-and-watching 明說） | 本地程序：電腦關機/睡眠全停，靠 autostart＋匣常駐＋錯過補跑 | 本地架構必然；補跑語意已誠實（once 補跑標遲到、週期跳下一次標 missed） | — / — / ☁️ |
| A-2 | runtime 健康監控、卡死會被回收 | supervisor 只看程序退出，**無 heartbeat/health 探測**：子程序死鎖、毒鎖（S-2）、accept 卡住時程序活著、狀態列還顯示「閒置/正常」，永遠不重啟 | v0.14 watchdog 只防「死」，不防「殭屍」；這是可用性最大洞 | 高 / M / — |
| A-3 | 單一帳號單一 runtime，無雙開問題 | 單例鎖是 check-then-write 的 pid 檔（TOCTOU 競態、pid 重用誤判、無 flock）：autostart 與手動同時啟動可雙開搶同一資料目錄/journal；反之手動先開時 supervisor 子程序看到「已在執行」以 0 退出，supervisor 以為正常退出收工，**服務變成無 watchdog 且無提示** | 雙寫 journal 是資料損壞路徑；無 watchdog 靜默降級 | 高 / M / — |
| A-4 | 更新由平台推送、失敗自動回退 | 自動更新三檔＋回退（但確認時機洞見第四章第 6 節）；公司離線只能手動 sync binary，更新檢查失敗只記 lastError | 離線降級誠實；Windows 執行中替換/回退未實機 🔬 | 中 / M / 部分☁️ |
| A-5 | 排程時間寬鬆但可靠、run history 是真相、blocked 自動暫停待修復 | 15 秒輪詢（最晚晚 15 秒＋執行緒排隊）；next_run 先推進防重複；併發上限超額留在 due；blocked 冷卻自動解除。缺口：手動立即執行不經 sched_running 守衛，可與排程觸發同跑兩份；once 錯過無期限，關機一週回來仍補跑（副作用型任務可能不該跑）；中斷補跑無 idempotency，副作用可能重複；missed 只 +1 不計錯過次數 | 重複執行風險在副作用任務上是真風險；Muse 亦不保證 exactly-once，但有 run history 對帳，Meowse run_history 只留 30 筆 | 中 / M / — |
| A-6 | IANA 時區、DST 由平台處理 | 手寫規則引擎 22 個常用區＋UTC 偏移、gap 後移、overlap 取第一次、排程專屬時區（有 DST 邊界測試） | 22 區以外（如太平洋島嶼、南半球非常用區）與規則變更（各國改 DST 法規）需改版；台灣使用者無感 | 低 / M / — |
| A-7 | 推播到手機（app 未開也到）、核准通知附 Allow/Deny | 桌面原生＋ntfy＋Telegram 按鈕＋Inbox（第二章）。ntfy 需自架/公開 server 且手機要連得到；桌面通知無 action 按鈕；通知送達無回執、斷線不補送 | 手機送達率是本地替代的固有折扣；已誠實標示 | 中 / L / 部分☁️ |
| A-8 | 離線時 app 仍可看歷史、雲端恢復後同步 | 本地全功能離線可用（記憶/搜尋/Spaces/文件不需網路）；無 Pi/provider 時 DEMO echo 明確標示、不假裝；更新/MCP/媒體離線誠實報錯 | 這是 Meowse 對 Muse 的反向優勢（公司內網場景）；缺的是 provider 斷線時對話自動續跑（第四章第 5 節） | 低 / M / — |
| A-9 | 資料在雲端、多裝置一致 | 單機單資料目錄是單點：碟壞、誤刪、勒索軟體全失；備份同碟（S-15）；區網/PWA 是同一台的延伸、不是副本 | 異地/多裝置同步本地必然缺席；但「備份到第二位置」提醒與自動備份密碼失效（S-15）可補 | 中 / M / 部分☁️ |
| A-10 | 權限/連接器狀態可查、失效會提示重連 | doctor/status/狀態列聚合已做；MCP/OAuth/vault 狀態有 UI | 狀態列在殭屍情境說謊（A-2）；vault 鎖定、備份密碼失效、MCP 卡死等「降級中」狀態未進頭像狀態列優先序 | 中 / S / — |

單點故障盤點（任一失效的影響）：資料目錄（全失，☁️/備份可緩）、
store 全域鎖毒化（全 API 死，S-2）、accept 計數器洩漏（拒服，
S-1）、supervisor 本身被殺（子程序變孤兒繼續跑但無 watchdog，
且 stop 請求無人處理）、Pi binary/provider（對話全停、其餘功能
可用，降級誠實）、Chrome profile 鎖（瀏覽器功能停，S-4/S-5）、
系統時鐘大幅跳變（排程 next_run 以 epoch 比較，跳變可造成
大量 missed 或重複觸發，無 monotonic 校準）。

## 第六章：UX

### 1. 高頻路徑摩擦（實測）

| 路徑 | Muse 體感 | Meowse 實測/現況 | 落差 | 嚴重度/工作量/☁️ |
|---|---|---|---|---|
| 開啟到可用 | 開 app 即在對話 | 冷啟動 health 110ms（空）/754ms（35MB）；index.html 259KB（gzip 78KB）單檔、ETag/304 有做 | 啟動本身優秀；但每次新連線 +100ms（accept 地板），手機區網首開要付 index＋數支 API 各 100ms 串行感 | 高 / S / — |
| 送訊息首字 | 串流即時 | POST 本身約 100ms（新連線）/keep-alive 下更快；首字取決於 Pi/provider（未實機 🔬） | 本地段摩擦就是 accept 地板；修掉後 POST 應進 10ms 級 | 高 / S / — |
| 搜尋 | 全文搜尋即時 | 首次 723ms 建索引無進度提示；之後約 100ms 地板；對話內搜尋只跳第一筆（第一章待補） | 首次搜尋像當機 | 中 / S / — |
| 附件 | 拖放/貼上、圖片自動壓縮、HEIC 轉換、影片 100MB | 拖放/貼上/12MB 上限、base64 進 JSON（體積 +33%、整包進記憶體）、無圖片壓縮/HEIC 轉換 | 大圖/影片摩擦明顯；12MB 上限比 Muse web 低 | 中 / M / — |
| 核准步數 | 通知列一鍵 Allow/Deny | 卡片一鍵（Allow/Always/Deny）已對齊；但桌面通知無按鈕，要點開 UI 再按（多 2 步）；Telegram 有按鈕 | 第二章待補同項 | 中 / M / — |
| 切換對話 | 即時 | GET chat 全量回傳（100 訊息 81KB）＋全量 re-render（msgShown 60 則上限有緩解） | 長對話切換與手機流量；API 分頁可補 | 中 / M / — |

### 2. 狀態可見性、等待體驗、空狀態

- 頭像狀態列（v0.14）：優先序設計與 Muse 對齊（核准>重啟>更新>
  子代理>對話>排程>巡邏），SSE 即時推、點擊直達。缺口：殭屍
  情境顯示正常（A-2）、降級狀態（vault 鎖/備份失效/MCP 卡死/
  DEMO）未進優先序、狀態列文字 12px 且 max-width 320px 截斷，
  手機上 detail 看不到。
- Activity/Approvals/Upcoming：齊全；通知歷史只留本次啟動 50 筆
  （重啟後查不到昨天的通知，Inbox 是持久替代但無類別篩選）。
- 等待體驗：typing/thinking/steps 計數誠實、無假進度；串流不搶
  捲動、錯誤 inline 卡可重試（第一章）。缺口：首次搜尋建索引、
  備份匯出（全量 base64 打包）、文件產出等同步長操作無進度/
  取消，HTTP 請求掛著等；取消只對對話串流有效。
- 空狀態/錯誤引導：各分頁空狀態＋修法指引普遍有做（doctor 文案
  品質高）；但錯誤文案有兩套水準——精心設計的（MCP/瀏覽器錯誤
  帶 hint）與裸 `err(e.to_string())` 的 API 錯誤並存，後者把
  Rust 錯誤字串直接給使用者。
- 空狀態建議仍是固定四句（第一章待補第 4 項）。

### 3. 手機/桌面一致性、無障礙、學習成本

| # | Muse 做法 | Meowse 做法 | 落差 | 嚴重度/工作量/☁️ |
|---|---|---|---|---|
| U-1 | 原生 app、推播、home screen widget、手勢 | PWA＋區網 TLS＋ntfy；底部導覽/長按/滑動有做（真機未驗 🔬） | 無原生推播/widget 是本地必然；PWA 離線只快取殼、API 不快取，斷線即白屏無「上次內容」 | 中 / M / 部分☁️ |
| U-2 | 無障礙由平台元件保證 | aria 標籤 76 處、focus-visible、focus trap、reduced-motion、對比 AA 量測有做。缺口：訊息區 `role=log aria-live=polite` 串流逐字更新會讓螢幕閱讀器被洗版；icon-btn 36px、cite 17px 小於 44px 觸控建議；dialog 無 aria-modal；螢幕閱讀器真機未測 🔬 | 骨架好、串流朗讀是真問題 | 中 / M / — |
| U-3 | 設定分層、預設值即最佳實踐 | 7 個設定分頁、128 個表單控件；General 一頁塞外觀/用量/主動/通知逐類/桌面/引擎/更新/區網/備份/語音。預設值多半合理（免打擾 22–08、主動 medium、瀏覽器 ask） | 學習成本高：新使用者面對的是「控制台」不是「助理」；且有假設定殘留——主動頻率下拉選項是舊值（daily/weekly）與後端遷移後的值（high/medium/low）對不上，開啟設定頁顯示的選項不是實際生效值 | 中 / M / — |
| U-4 | i18n 完整 | zh-TW/en key 對齊有測試；長篇說明仍繁中為主（明示） | 設定頁大量硬編碼繁中標籤未走 t()，en 模式半英半中 | 低 / M / — |

### 4. 專節：處理中可繼續對話（複核 v0.14 實測）

第一章第 6 節數字（A 長任務中 GET 11–18ms、B 完成約 200ms、
steer/followUp POST 約 100ms、核准等待中 C 完成 200ms）與本次
量測一致且可解釋：架構是 thread-per-connection＋每對話獨立 Pi
session（上限 8、LRU+閒置 30 分鐘回收），平行對話不互卡是真的；
POST 約 100ms 主要是 accept 輪詢地板而非阻塞等待，修掉 accept
後這組數字應全面進到數十 ms 內。仍未證的：真 Pi steer 即時
生效（fake-pi 單執行緒排隊）🔬、8 個 session 全忙時第 9 個
對話的 LRU 淘汰會 kill 正在跑的 session 嗎（insert 淘汰不看
running 狀態——程式碼面：reap 只看閒置時間與存活，LRU 淘汰
不檢查該對話是否串流中；長任務對話被切走後可能被淘汰殺掉，
使用者回來看到中斷）、子代理/排程與前景共用 store 鎖時的
尾延遲（本次 16 併發 p95 僅 110ms，小資料下無礙；大資料
save diff 會放大，S-11）。

結論：此項名目完成、體感方向正確；v0.15 修 accept＋LRU 保護
running session 後才算品質完成。嚴重度 中 / 工作量 S+M / 非☁️。

## 第七章：面向覆蓋（只在影響三軸時深入）

| 面向 | Muse 品質深度 | Meowse 現況 | 主要落差（軸） | 嚴重度/工作量/☁️ |
|---|---|---|---|---|
| 對話 | 多泡泡分段、跨裝置同步、搜尋跳訊息 | 第一章已盤；平行/steer 成立 | 多泡泡、搜尋多筆跳轉、已讀不落盤（S-13）、accept 地板（UX） | 中 / M / 部分☁️ |
| 記憶 | claim 出處、forget 全副本、背景整理 | 檔案記憶＋claim 鏈＋語意搜尋（hashing embedding 誠實標示不如 transformer） | 記憶檔 plain write 非原子（編輯中崩潰可能截斷）；forget 掃描範圍靠列舉、備份/Pi session 殘留已明說 | 中 / S / — |
| 主動 | 巡邏/Feed/Ideas 由雲端排程、推播送達 | gate/頻率/mute/免打擾齊全；頻率設定假顯示（U-3） | 電腦關機不跑（☁️）；送達率（A-7） | 中 / M / 部分☁️ |
| 目標/追蹤 | goal 簡報、子目標、背景 check-in | CRUD/日誌編輯/autoCheck 齊全 | goal 刪除連帶排程有做；簡報品質取決於 Pi（🔬）；tracking autoCheck 失敗無退避、每巡邏重打 MCP | 低 / S / — |
| 子代理/workflow | 深度限制 runtime 強制、handoff、run 可查 | 子代理真 Stop/即時進度；workflow DAG/條件/重試/核准點 | workflow 並行寫入競態＋非原子＋中斷不回復（S-8）；子代理深度只靠 prompt 約束、無 runtime 強制；子代理 running 中斷不標記 | 高 / M / — |
| Spaces/資料庫 | 互動 app 資料持久、版本還原、發布審核 | SQLite WAL/busy_timeout/參數綁定、db 核准卡、manifest 權限、備份 checkpoint | OS SQLite dlopen 依賴系統庫（缺庫降級誠實但功能全失）；space 版本還原與 db 一致性未做崩潰測試；發布公開連結 ☁️ | 中 / M / 部分☁️ |
| 文件產出 | 文件/簡報可線上編輯、預覽即時更新 | document_create 五格式＋自檢＋文件卡 | 產出同步阻塞無進度/取消；產出後修改要重跑 agent、無 inline 編輯；大文件全量進記憶體 | 中 / M / — |
| 瀏覽器 | 雲端瀏覽器 task 可 resume、接管、購物核准流程 | 本機 CDP、獨立 profile、per-site 權限、接管卡 | 卡死孤兒（S-5）；重啟不還原分頁狀態；單一瀏覽器實例、平行任務靠租約排隊（Muse 多 window 平行） | 中 / M / 部分☁️ |
| MCP | 連接器平台代管 OAuth/重連/權限 | stdio+HTTP+OAuth+PKCE+mTLS+sampling/roots/elicitation 全手寫 | 卡死不重連（S-7）；真公司 MCP 未實機 🔬 是最大未知；手寫 TLS/OAuth 的長期維護與漏洞面 | 中 / M / — |
| 語音/媒體 | 即時語音對話、聽寫、生成媒體平台級 | Web Speech 聽寫、whisper 離線轉錄、本地 TTS、圖片生成接 endpoint | 無即時語音對話（☁️/provider）；聽寫依瀏覽器、離線失效已誠實標示；媒體品質取決於外部引擎 🔬 | 低 / L / 部分☁️ |
| 權限 | Allow/Ask/Deny 矩陣、Always allow 範圍、稽核 | 核准卡/Always allow/歷史 append-only/逐項權限齊全 | 核准卡中斷消失無紀錄（第四章第 5 節）；權限矩陣設定複雜度（U-3）；extension 攔截真 Pi 未實機 🔬 | 中 / M / — |
| 桌面 | 原生 app、匣、Quick chat、浮動按鈕、keep awake | 匣/快捷鍵/autostart/原生通知雙平台手寫 | Windows 全組未實機 🔬；無 keep-awake（睡眠即停排程，使用者無提示）；Wayland 降級誠實 | 中 / M / — |
| 更新韌性 | 商店/平台更新、回退 | 三檔自動更新＋回退 | 確認時機洞（第四章第 6 節）；資料降版不回退；離線手動 sync | 中 / M / 部分☁️ |
| 效能數字 | 雲端擴展、使用者無感 | 冷啟動 110ms、RSS 8.7MB 閒置、index gzip 78KB | accept 100ms 地板（UX 高）；資料 35MB→RSS 202MB、全量 API 回應（S-11） | 高 / S–L / — |
| UI 細節 | 原生元件一致性 | 第一章精修後接近；狀態列/通知第二章 | 串流 aria-live 洗版、觸控目標偏小、en 半英半中（U-2/U-4） | 中 / M / — |

## 第八章：宣稱抽查（completion-100 對照程式碼/實測）

| 宣稱 | 抽查結果 |
|---|---|
| 1.24 處理中仍可對話（附數字） | ✅ 數字與本次量測一致；但 POST 約 100ms 主因是 accept 地板，宣稱未提；LRU 淘汰不保護 running session 未提 |
| 1.26 未讀徽章 | 🟡 部分不成立：`last_read_at` 未納入指紋（S-13），只改已讀不落盤、重啟可能復活；無持久化測試覆蓋 |
| 2.12 備份加密＋自動備份 | 🟡 功能在，但自動備份密碼重啟失效（S-15）使「自動」在常駐場景打折；長週期未 soak 自承 🔬 |
| 4.12 blocked＋中斷補跑 | ✅ 排程面成立（程式碼）；但 workflow/子代理/核准卡中斷回復不在宣稱範圍、實際缺失 |
| 4.13 時區 DST | ✅ 規則引擎＋邊界測試在；22 區上限未在宣稱中量化 |
| 5.6 workflow 編排 | 🟡 狀態機與測試在，但並行寫入競態＋非原子寫（S-8）使「執行狀態存 workflows.json」的可靠性低於宣稱印象 |
| 5.7 深度限制 | 🟡 prompt 約束＋明示，屬誠實降級；但與 Muse runtime 強制有實質差距（agent 可違反） |
| 18.11/18.12 supervisor＋更新回退 | 🟡 崩潰重啟實測成立（489ms）；但無 heartbeat（A-2）、更新確認時機洞（第四章第 6 節）未在宣稱中 |
| 本地名目 100%／風險調整 87.9% | 名目算法自洽；但本章新發現（S-1/S-2/A-2/A-3/S-8/S-12）屬「已完成項目的品質深度」而非缺項，風險調整應再下修——建議 v0.15 後以三軸品質重新計分，而非只數功能 |

## 第九章：落差總表

| # | 落差 | 軸 | 嚴重度 | 工作量 | ☁️ |
|---|---|---|---|---|---|
| S-1 | handler panic 洩漏 active 計數→累積拒服 | 穩定 | 高 | S | — |
| S-2 | 毒鎖連鎖 panic、「活著但全壞」不自癒 | 穩定 | 高 | M | — |
| S-4 | restart 留 Pi/MCP/Chrome 孤兒（無程序樹管理） | 穩定 | 高 | M | — |
| S-8 | workflow 並行寫入競態＋非原子寫 | 穩定 | 高 | S | — |
| S-12 | save 失敗靜默、磁碟滿假成功 | 穩定 | 高 | M | — |
| — | workflow/子代理/核准卡中斷不回復 | 穩定 | 高 | M | — |
| A-2 | supervisor 無 heartbeat、殭屍不重啟 | 可用 | 高 | M | — |
| A-3 | 單例鎖競態：雙開搶資料／靜默無 watchdog | 可用 | 高 | M | — |
| — | accept 輪詢 100ms 延遲地板 | UX | 高 | S | — |
| S-3 | 無 log 檔/crash 記錄 | 穩定 | 中 | S | — |
| S-5 | 瀏覽器卡死重啟留孤兒 | 穩定 | 中 | S | — |
| S-6 | Pi/MCP 輸出行無界、stderr 全收 | 穩定 | 中 | S | — |
| S-7 | Pi/MCP 卡死無看門狗 | 穩定 | 中 | M | — |
| S-9 | atomic_write 暫存名碰撞 | 穩定 | 中 | S | — |
| S-10 | sidecar 損壞靜默重置 | 穩定 | 中 | S | — |
| S-11 | 全域鎖＋全量 diff＋全量常駐的規模牆 | 穩定/UX | 中 | L | — |
| S-13 | last_read_at 未納入指紋 | 穩定/UX | 中 | S | — |
| S-14 | 無長時 soak、HashMap 只增不清 | 穩定 | 中 | M | — |
| S-15 | 備份密碼重啟失效、還原非交易、同碟 | 可用 | 中 | M | 部分 |
| A-4 | 更新確認時機洞、資料不降版 | 可用 | 中 | M | 部分 |
| A-5 | 排程重複/補跑副作用、run_history 30 筆 | 可用 | 中 | M | — |
| A-7 | 手機送達率、通知無回執不補送 | 可用 | 中 | L | 部分 |
| A-9 | 單機單點、無異地副本 | 可用 | 中 | M | 部分 |
| A-10 | 降級狀態未進狀態列 | 可用/UX | 中 | S | — |
| U-1 | PWA 斷線白屏、無原生推播/widget | UX | 中 | M | 部分 |
| U-2 | 串流 aria-live 洗版、觸控目標小 | UX | 中 | M | — |
| U-3 | 設定控制台化＋頻率假顯示 | UX | 中 | M | — |
| — | 同步長操作無進度/取消、錯誤文案兩套水準 | UX | 中 | M | — |
| A-1 | 電腦關機排程不跑 | 可用 | — | — | ☁️ |
| A-6 | 時區引擎 22 區上限 | 可用 | 低 | M | — |
| A-8 | provider 斷線不自動續跑 | 可用 | 低 | M | — |
| U-4 | en 模式半英半中 | UX | 低 | M | — |

## 第十章：v0.15 建議（每軸前三優先）

### 穩定性前三

1. **防殭屍套餐**（S-1+S-2+A-2，M）：handler `catch_unwind`＋
   active 計數 RAII 歸還；鎖取得改毒鎖復原 helper（全域替換
   `lock().unwrap()`）；supervisor 加 health 探測（子程序定期
   寫 heartbeat 檔或 supervisor 打 /api/health，連續失敗視同
   崩潰重啟）。這一包同時解三個高嚴重度。
2. **程序樹管理**（S-4+S-5，M）：Unix process group / Windows
   Job Object，supervisor 與 browser/MCP/Pi kill 時整樹回收；
   browser ensure_running 先 kill+wait 再重啟。
3. **寫入誠實化**（S-12+S-8+S-9+S-13，M）：save 回傳 Result 並
   在 API 浮現「未落盤」＋磁碟空間檢查；workflow 加鎖＋
   atomic_write；atomic_write 暫存名加隨機；指紋漏欄位加
   自動檢查（序列化欄位 vs 指紋欄位清單測試）。

### 可用性前三

1. **單例鎖改真鎖**（A-3，M）：flock/檔案鎖＋持有者資訊，
   第二實例明確提示並開啟既有 UI；supervisor 子程序撞鎖時
   不以 0 退出裝正常。
2. **中斷回復補齊**（第四章第 5 節，M）：啟動時 workflow
   running→interrupted（可續跑或標失敗）、子代理 running→
   interrupted、核准卡遺留寫歷史；與排程 interrupted 同語意。
3. **更新確認延後到健康**（A-4，S–M）：pending 在 health 通過
   且存活滿健康期後才清除；降版資料相容性明說並在回退時提示。

### UX 前三

1. **修 accept 地板**（S）：listener 改阻塞 accept＋stop 用
   自連線喚醒（或 poll timeout 降到 5ms 並量測 CPU）；目標
   新連線延遲 <5ms。這是全 UX 最高槓桿的一行級修改。
2. **SSE 斷線即回收＋LRU 保護 running**（S）：ping 間隔縮短
   或寫入探測、subs 定期清理；session 淘汰跳過串流中對話。
3. **設定去假＋分層**（U-3，M）：修頻率下拉值對齊；General
   拆「常用」與「進階」；降級狀態（vault/備份/MCP/DEMO）
   進狀態列優先序（A-10）。

v0.15 建議範圍：上列九項中，穩定性 1＋UX 1 是必做（解全部
高嚴重度的一半且工作量小）；其餘依序排，S-11 規模牆（L）
不在 v0.15，待 accept 修好後以大資料實測再決定是否拆鎖/
分頁 API。

## 第十一章：本地架構必然 vs 實作深度可補

**本地必然（☁️，不追）**：電腦關機/睡眠排程不跑、無平台推播
與 home widget、單機單點無多裝置同步、公開分享連結/發布
審核、即時語音對話與媒體生成品質取決於外部 provider、瀏覽器
平行 window 與雲端 resume。這些已多有誠實替代（補跑、ntfy、
Telegram、區網 PWA），維持明說即可。

**實作深度可補（本章多數落差）**：殭屍偵測、毒鎖復原、程序樹
回收、真單例鎖、寫入失敗浮現、workflow 並行安全、中斷回復
補齊、更新確認時機、accept 延遲、SSE 回收、設定假顯示。
這些與雲端無關，純粹是 v0.10–v0.14 功能擴張速度下品質深度
未跟上的部分；修完後 Meowse 在穩定性/可用性上可接近甚至
超過「雲端 runtime＋本地裝置」的 Muse 形態（離線全功能、
資料不出機是本地的結構優勢）。

**一句話結論**：功能名目已滿，現在的落差是「壞掉時怎麼辦」——
Meowse 對「死」防得很好（journal、watchdog、回退都實測成立），
對「殭屍、孤兒、靜默失敗」防得不夠。v0.15 應該是品質版，
不是功能版。

---

## v0.15 修復標註（2026-12-21）

第十章九項全數實作：accept 延遲地板（p50 100.2ms→個位數）、
handler panic 隔離＋計數 RAII、毒鎖復原、supervisor heartbeat
殭屍重啟、程序樹（process group/Job Object）＋孤兒清理、
寫入誠實化（last_save_error/try_save/狀態列警示）＋workflow
並行鎖＋S-13 指紋、真單例鎖（退出碼 76）、中斷回復
（workflow/子代理/核准卡）、更新確認延後健康期、SSE 斷線
回收＋session LRU 保護 busy、設定去假分層＋降級狀態列。
量測：500 對話/20.8MB 資料冷啟動 1682ms、health p50 3.0ms、
chats 列表 171KB/11.9ms、搜尋首次建索引 1.6s 後 10.5ms、
soak 2400 請求 0 錯誤 11.5s。規模牆與對話精修剩餘項排 v0.16。
未驗證：Windows 實機、真 Pi、長週期 soak。

## v0.16 修復標註（2026-12-21）

規模牆：分頁 API＋索引預熱＋開對話免寫入，500 對話量測
列表 11.9→2.4ms、開對話 68→0.7ms、搜尋首次 1.6s→8.8ms、
soak 2400/0 錯誤/3.3s。多泡泡分段、對話內搜尋多筆跳轉、
滑動回覆回饋、首次搜尋進度提示完成。語音依使用者指示排除。
