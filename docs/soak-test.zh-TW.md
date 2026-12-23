# Meowse 本機 soak 長跑測試（v0.21.2）

日期：2026-12-24。版本：v0.21.1 基準量測 → v0.21.2 修復後複測。

## 方法

黑箱驅動真 binary（DEMO 模式、雙實例），加速模擬多日運行。
每「輪」≈ 一天的工作量：建對話＋送訊息、記憶寫入＋搜尋、
Space 資料 add/list/delete、SSE 連上即斷 ×3、列表查詢；
每 10 輪排程手動執行一次、Network 傳訊一次（限流 20/min 內）。
共 300 輪、3,223 個請求，量測 RSS / threads / FD / 殭屍子程序 /
home 檔案大小 / 延遲。另做單項隔離量測（SSE、chat 增刪、
Space、列表、排程各 300 次）與 watchdog kill -9 重啟驗證。

誠實限制：加速模擬不等於真多日。沒有 fake clock，每日上限、
閒置回收、邀請過期等時間機制只能逼近；DEMO 非真 Pi；
Windows/桌面通知/公司 MCP 未在此驗證。RSS 含 allocator
arena 保留（glibc），不完全等於存活物件量。

## 基準數據（v0.21.1，300 輪）

| 輪次 | RSS | threads | FD | journal | data.json |
|---|---|---|---|---|---|
| 0 | 10.8 MB | 6 | 5 | 14 KB | 1 KB |
| 100 | 22.2 MB | 8 | 5 | 100 KB | 120 KB |
| 200 | 26.5 MB | 8 | 5 | 365 KB | 218 KB |
| 300 | 41.4 MB | 8 | 5 | 322 KB | 309 KB |

延遲 p50 1.7ms / p95 4.5ms / p99 6.5ms / max 34ms。
FD 全程 5、殭屍 0、journal 呈鋸齒（compaction 門檻
≥1024 筆或 ≥max(512KB, snapshot/4) 正常觸發）。
RSS 成長主要來自保留資料（151 對話、300 條記憶 claim）
與索引；churn-only（建了就刪）300 輪 RSS 10.5→32.3 MB，
隔離量測定位到 chat 增刪路徑。

## 抓到並修復（P1）

1. **SSE 訂閱只在 broadcast 時清理**：斷線 entry 累積到下次
   對應事件。修：接收端 drop 標記 alive=false，訂閱/broadcast
   即時清，另設 512 安全上限；狀態 API 新增 sseSubscribers。
2. **刪對話不清除 stream buffer/citations**：增刪循環累積。
   修：DELETE 一併清除；狀態 API 新增 streamBuffers。
3. **搜尋索引 tombstone 保留內文**：chat/memory 索引刪除只標
   dead、文字不釋放。修：tombstone 立即清空內文，重建門檻
   dead>512 降至 >128。
4. **只增不清的 HashMap**：notify_seen、auth_failures、
   hello_attempts 從不刪 key。修：存取時清過期視窗。
5. **磁碟無界成長**：Space 版本快照無上限、Inbox/Feed 只增。
   修：版本保留最近 20 組；週期維護 enforce_retention
   （Inbox 未讀全留、總量 1000；Feed 300；run_history 30，
   含 unblocked 路徑漏 truncate）。
6. Workflow 依賴 failed 的下游永遠 pending 卡死執行緒 → 標 skipped。
7. Pi stderr 只讀 64KB 後 pipe 塞滿假死 → 持續 drain；MCP 行讀取無上限/CJK 切字 panic → 16MB 上限＋char boundary。
8. HTTP body 依 Content-Length 預配置、SSE 慢讀者永久佔執行緒 → 增量配置＋write timeout 30s。
9. restart/exit-75 反覆重啟無退避、service-events 無上限、Network imports 無配額 → 比照崩潰退避/熔斷、事件只消費最近 50、imports 保留最近 50 檔。
10. 排程併發執行被拒、Network 超限被拒：皆為預期保護，
   錯誤訊息白話，非 bug。

## 複測（v0.21.2）

- 300 輪全負載：p50 1.6ms / p95 4.1ms / p99 5.8ms，
  FD 5、殭屍 0、journal 鋸齒正常、run_history 封頂 30。
- chat 增刪隔離 1000 次：RSS 斜率遞減（300→1000 次
  +3.4 MB，趨向平台），非線性洩漏；殘餘成長為 allocator
  arena 與有界快取（activity 300、routes 100）填滿。
- SSE 連斷 300 次、Space churn 300 次、列表 300 次：
  RSS 暖機後持平。
- watchdog：kill -9 子程序，0.61 秒恢復、restartCount=1。
- 回歸測試 tests/v212.rs 四項（SSE 清理/刪對話清理、
  保留上限、版本上限、workflow failed 下游）。

## 殘項（誠實列）

- RSS 在保留資料成長時仍隨資料量上升（索引與快照在記憶體），
  大資料庫（10 萬訊息級）未測。
- Inbox 未讀不封頂（刻意：不丟未讀通知）；長期不讀會成長。
- approval_history/claims 為稽核與記憶，刻意不封頂。
- 真多日 soak（24h+ 真時、真 Pi、Windows）仍未做。
