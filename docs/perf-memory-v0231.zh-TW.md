# Meowse v0.23.1 效能/記憶體最佳化（子任務 D 草稿）

日期：2026-12-24。基準 HEAD `8da60ae`（v0.23.0）；量測 binary 為
`target/release/meowse`（8,763,656 bytes，opt-level=2、strip）。
方法：`tools/perf_bench.py` 黑箱驅動真 binary（DEMO、隔離 home、
loopback、keep-alive，median）＋程式碼分析＋strace＋Python 演算法
對照模擬（標 SIM，非 Rust 實測）。預算守門：`tests/v231_perf_budget.rs`
（7 項，寬鬆門檻防數量級退化）。

誠實限制：量測時機器 loadavg 約 4.5–6.0（4 核，並行子任務在跑），
p95 有噪音、median 可信；Linux/glibc 數字，Windows allocator/檔案
系統未驗；DEMO 非真 Pi（模型延遲不在範圍）；前端渲染未用真瀏覽器
量測，屬程式碼推論＋SIM。行號為量測當下（A 子任務拆 src 中，
行號可能位移，以函式名為準）。

## 結論先行：「100 倍」哪裡成立、哪裡不成立

- **可達 10–100 倍以上的熱點（大資料下）**：長對話分頁先切再序列化
  （SIM 51–262 倍）、save 改 dirty-tracking（diff 掃描 SIM 約
  3,000 倍、實務整體 save 估 5–20 倍）、長對話 journal 改訊息級
  append（寫入量 100–1,000 倍）、串流增量繪製（掃描量 200 倍）、
  SSE/執行緒 arena 保留（實測 delta 54MB→0.3MB，約 170 倍）、
  status 快取（估 10–40 倍）、常見詞搜尋 top-k（估 10–50 倍）。
- **達不到 100 倍、也沒必要**：空資料啟動 14ms、overview 0.27ms、
  搜尋 miss 0.14ms、閒置 CPU 0.44% 單核——已在地板附近，
  最多再擠 1.5–3 倍；binary 8.4MB 用 LTO/opt 估省 15–40%。
- 整體使用者感受的倍數取決於資料量：小資料現在就很快（多數 API
  sub-ms～2ms）；痛點全在「資料長大後」的 O(全庫) 路徑。修完
  P0+P1，大資料（large 規模）關鍵路徑估改善 10–100 倍，
  RSS 估降 40–70%。

## 基線表

合成資料：medium = 200 對話×50 則＋超長對話 5,000 則、100 排程
（各 30 筆 history）、500 Space 檔、200 記憶檔、快照 8.4MB；
large = 1,000×100＋超長 20,000 則、500 排程、3,000 Space 檔、
1,000 記憶檔、快照 56.7MB。

| 項目 | empty | medium | large |
|---|---|---|---|
| 冷啟動 spawn→health | 14ms | 132ms | 1,134ms |
| RSS 啟動後 / 索引預熱後 | 9.5MB | 39 / 68MB | 202 / 413MB |
| RSS API bench 後 / SSE×20 後 | — | 84 / 190MB | 427 / 830MB |
| 閒置 CPU（16s 跨 scheduler tick） | — | 0.44% 單核 | — |
| GET / index.html（423KB / gzip 140KB） | — | 1.3 / 2.1ms | 1.1 / 2.0ms |
| GET /api/status | — | 2.3ms | 11.0ms |
| GET /api/overview | — | 0.27ms | 0.31ms |
| GET /api/chats?limit=50 | — | 1.1ms | 4.2ms |
| 長對話 msgLimit=60（回 26KB） | — | 14.8ms | 96–131ms |
| 小對話 msgLimit=60 | — | 0.53ms | 0.76ms |
| 搜尋 common / rare / miss | — | 7.5 / 0.17 / 0.14ms | 115 / 0.37 / 0.17ms |
| 記憶搜尋 common / miss | — | 31 / 1.8ms | 214 / 7.6ms |
| GET /api/schedules（回應） | — | 10ms（689KB） | 101ms（3.4MB） |
| GET /api/spaces（列表） | — | 4.3ms（73KB） | 30ms（441KB） |
| GET /api/feed / inbox（全量） | — | 2.0 / 2.9ms | 1.4 / 3.0ms |
| PATCH 草稿（sidecar） | — | 3.0ms | 18.5ms |
| PATCH 小對話標題（journal delta） | — | 10.9ms（+21.7KB） | 77ms（+43KB） |
| PATCH 長對話標題 | — | 139ms（觸發 compaction） | 571ms（journal +8.7MB/次） |
| POST 新對話 | — | 9.4ms | 67ms |
| 併發 chats list 20×5 | — | 426 req/s、median 22ms | 121 req/s、median 168ms |
| 重啟（journal 重播）health | — | 160ms | 2,055ms |

strace 佐證（空資料，20×status＋20×overview）：supervisor.json
開 43 次、v12.json 41 次、v11-settings.json 22 次、
update-pending.json 22 次、update.json 21 次——每請求重讀設定檔。

## Top 熱點（依影響排序）

### H1. save() 全庫 diff ＋ 整段對話 upsert ＋ compaction 連鎖（P0/P1）

- 現況：改小對話標題 medium 10.9ms、large 77ms，journal 每筆
  寫整段對話（21.7KB/43KB）；改長對話標題 139/571ms——單筆
  upsert（2.2MB/8.7MB）超過 journal 門檻，幾乎每次 save 都
  連鎖全量 snapshot compaction（8.4MB/56.7MB 重寫＋fsync）。
  真實場景同理：長對話每回合 finalize append 一則訊息，就付
  整段對話序列化＋可能全庫快照。POST 新對話也要 9.4/67ms。
- 根因：`store.rs:587 compute_diff` 每次 save 對全部對話跑
  `chat_fingerprint`（451，hash 全部訊息文字）、對其餘 entity
  與 20 個 field 全部 `entity_hash` 序列化（502、diff_field）、
  重建全部 order Vec 與 baseline HashMap；`diff_coll`（507）
  變更即整段 entity 序列化成 op；`try_save_locked`（1082）
  compaction 門檻 `max(512KB, snapshot/4)`（1152）被單一長
  對話輕易跨過。呼叫端約 200 處 `store.save()`，多數握全域
  store Mutex（`app.rs` App.store），save 慢＝全 API 排隊
  （併發 chats list large median 168ms 主因之一）。
- 方案：(a) dirty-tracking：Store 記錄被改的 entity id 集合
  （或 chat 層級 version counter），compute_diff 只處理 dirty；
  呼叫端不改簽名，靠 `&mut` 存取點標記或顯式 `mark_dirty`。
  (b) 訊息級 journal op：`msg-append`/`msg-update`/`chat-meta`
  取代整段 chat upsert（apply_op 同步支援，舊 op 相容讀）。
  (c) compaction 門檻改「journal 增量相對 snapshot」且單筆
  大 op 不觸發立即 compaction（延後合併、背景執行緒做）。
  (d) baseline/order 改增量維護，不每 save 重建 HashMap。
- 預估：save 整體 5–20 倍；長對話寫入量 100–1,000 倍
  （8.7MB→一則訊息約 0.5KB）；SIM hash-all vs hash-1 為
  19.2ms vs 0.006ms（medium，Python）。
- 風險：中高。dirty 漏標＝資料不落盤（最嚴重類）。緩解：
  debug build 保留全量 diff 交叉驗證、property test 隨機
  mutation 比對 ops；journal 新 op 需 replay 相容測試
  （formal/合約同步）。建議分兩步：先 (c)+(d) 低風險，
  再 (a)，最後 (b)。

### H2. 長對話分頁先全量序列化再切頁（P0，低風險）

- 現況：msgLimit=60 回 26KB，medium 14.8ms、large 96–131ms；
  小對話同請求 0.53/0.76ms（28–170 倍差）。全量 GET medium
  60ms/2.17MB。
- 根因：`app/api.rs:221` 先 `serde_json::to_value(c)` 全段
  對話建 Value 樹，再把 messages 換成切片；全程握 store 鎖。
  之後 Response::json 再 to_string、into_bytes、ETag hash、
  gzip hash 各掃一遍（http.rs etag_of/gzip_cached）。
- 方案：先算 start/end，只序列化切片訊息＋對話 meta 欄位
  （手組 json! 或 Serialize 結構借用切片）；firstUnreadId
  改二分/預存；序列化移出 store 鎖（clone 切片或 Arc）。
- 預估：SIM full-then-slice vs slice-60-first：medium
  24.7→0.48ms（51 倍）、large 52→0.2ms（262 倍）；Rust 實務
  估回到接近小對話的 0.5–1ms，約 15–100 倍。
- 風險：低。回應形狀必須逐欄不變（msgTotal/msgStart/
  msgHasMore/firstUnreadId/streamText/queue），加 contract
  測試比對新舊輸出。

### H3. 搜尋索引三份文字 ＋ 常見詞全候選排序（P1）

- 現況：索引預熱 RSS medium +28MB、large +210MB；common 詞
  搜尋 7.5/115ms，rare/miss 0.14–0.37ms（索引本身有效）；
  記憶搜尋 common 31/214ms。
- 根因：`store.rs:2423 ChatDoc` 同時存 text＋text_lower，
  加 Db 原文＝每則訊息三份；postings unigram+bigram 每 doc
  去重後仍約 90 個 u32；`search_chats`（2140）每查先
  `idx.sync`＋建 live HashMap、候選全收集全排序才 truncate；
  `memory_search_limit`（1808）每查 `sync_home` 全走記憶目錄
  stat 每檔、對全部命中建 Value＋to_lowercase 後才排序截斷；
  兩者都握 write lock（搜尋彼此序列化）且在 store 鎖內。
  預熱 `index_handles`（1264）clone 全部對話（啟動瞬間
  記憶體再加一份 Db 文字量）。
- 方案：doc 不存 text（snippet 回 Db 取，或存 offset）；
  text_lower 改只存 bigram postings＋驗證時即時 lower
  候選（rare 路徑不變、common 仍需 top-k）；候選用
  BinaryHeap top-k 不全排序；live map 改 chat_id→index
  常駐維護；記憶 sync 改目錄 mtime 快取、Value 延後到
  truncate 後建；搜尋改 read lock＋sync 雙重檢查；
  預熱改分批借用或 Arc<[Chat]> 共享，不 clone。
- 預估：索引記憶體降 50–75%（large 省約 100–150MB）；
  common 搜尋 10–50 倍；記憶搜尋 5–20 倍。
- 風險：中。排序語意（updatedAt 降冪、標題先、訊息新到舊）
  與 TF-IDF 公式必須不變，differential test 對舊實作。

### H4. status/publish_status 每請求重讀檔＋clone 全部排程（P0）

- 現況：/api/status 2.3/11ms（overview 只要 0.27/0.31ms）；
  PATCH 草稿（只寫 sidecar）也要 3.0/18.5ms；SSE 每連一條
  先推一次 service status，large 下 20 條連線 RSS +275MB
  （每執行緒 arena 各留一份 clone 殘渣，見 H6）。
- 根因：`app/status.rs:175 service_status_json` clone 全部
  schedules（含每筆 30 筆 run_history，181）、讀
  supervisor.json 兩次（load＋supervisor_json）、v11 設定、
  update 設定＋pending＋staged 檢查、vault stat、mcp 狀態；
  `publish_status`（295）在每個非 GET 請求後都跑
  （api.rs:129）＋scheduler 每 15s 跑；每授權請求還
  `load_v12_settings` 讀檔解析（api.rs:88）。
- 方案：設定檔 (mtime,size) 快取或載入一次＋寫入時更新；
  service_status 只需要 schedules 的 id/category 計數，
  不 clone 本體；publish_status 先比對便宜的 dirty 旗標/
  headline 輸入簽章，未變直接跳過；v12 idle-lock 檢查
  快取設定。
- 預估：status 10–40 倍（回到 sub-ms）；所有寫入請求
  省 2–18ms；SSE 連線成本大降。
- 風險：低中。快取失效要涵蓋外部改檔（mtime 檢查保留）；
  headline 變化偵測不可漏推（簽章涵蓋全部輸入）。

### H5. 列表 API 全量回傳、無分頁/摘要（P0/P1）

- 現況：schedules 回 689KB/3.4MB、10/101ms（含全部
  run_history 與 prompt）；spaces 列表全走三棵目錄樹 stat
  每檔、4.3/30ms；feed/inbox/goals 全量 to_value；
  chats?limit=50 仍先建全部 Value＋全訊息未讀掃描＋全排序
  才切（1.1/4.2ms，併發下放大）。
- 根因：api.rs schedules/feed/ideas/inbox/goals handler 直接
  `to_value(&db.xxx)`；`schedule_value`（schedule.rs:975）
  整段 to_value；`list_spaces`（space.rs:9）無快取全走
  ＋pinned.contains O(n·m)；chats 列表 unread 每對話掃全部
  訊息、sort key 從 Value 取值。
- 方案：schedules 列表不帶 run_history（只帶最近一筆摘要，
  詳情另取）；feed/inbox 加 limit/offset（前端已分段顯示）；
  spaces 目錄 (mtime) 快取＋pinned 改 HashSet；chats 列表
  先以 (isMain,pinned,updatedAt) 對參照排序切頁再建 Value，
  unread 改維護計數或只掃 last_read_at 之後（二分）。
- 預估：schedules 回應與延遲 10–30 倍；spaces 快取命中
  10–50 倍；chats 列表 3–10 倍、併發吞吐同步改善。
- 風險：低中。前端欄位依賴需逐一核對（run_history 顯示處
  改抓詳情）；分頁預設值維持相容（無參數＝舊行為或前端
  同步改）。

### H6. thread-per-connection ＋ glibc arena 保留（P0 驗證/P1 修）

- 現況：20 條 SSE 連線 RSS medium +54MB、large +275MB，
  關閉後不還（190/830MB 平台）；執行緒數 5→25。
- 根因：http.rs 每連線一執行緒（上限 128）；每執行緒在
  自己的 glibc arena 做大配置（status clone、Value 樹），
  釋放後 arena 不還 OS。驗證：`MALLOC_ARENA_MAX=2` 重跑
  medium，SSE delta 54MB→0.3MB、閒置 RSS 203→113MB。
- 方案：(a) 減少每執行緒大配置（H4 先做，治本一半）；
  (b) 連線執行緒池（固定 8–16 條，SSE 專用少量長駐）；
  (c) Linux supervisor re-exec 時設 MALLOC_ARENA_MAX=2
  （或 mallopt FFI，無新依賴但需 unsafe 審查）；
  (d) 大回應避免多份拷貝（Value→String→bytes→gzip 各一份，
  改 serde_json::to_writer 直寫 buffer、ETag 只在有
  If-None-Match 時算、gzip 快取 key 改 (len,頭尾 hash)）。
- 預估：閒置/峰值 RSS 降 40–70%；SSE 連線成本近乎歸零。
- 風險：中。執行緒池要處理 SSE 長連線不餓死短請求；
  arena 設定是 Linux 專屬，Windows 需另驗（未驗）。

### H7. 啟動與 load_db_readonly 全量解析重複（P1）

- 現況：steady 啟動 medium 132ms、large 1,134ms；journal
  重播後重啟 large 2,055ms；空資料 14ms。
- 根因：main.rs:434 為了 bind_addr 先 `load_db_readonly`
  全量解析快照＋重播 journal，App::new 再 Store::open
  解析一次＋compute_diff baseline 全 hash；desktop 通知
  （desktop.rs:422）與未讀輪詢（main.rs:565，mtime 變就
  全量重載只為數未讀）同路徑；`parse_journal`（750）
  clone 全部 ops Value、`apply_op`（659）clone v 再
  from_value、upsert 線性 find（重播 O(n²)）。
- 方案：bind_addr 存 sidecar 小檔或只串流解析 config 段；
  未讀數由 App 寫入 shared atomic（已有 desktop_shared
  機制），刪輪詢全載；通知 config 快取；journal 解析改
  借用 RawValue/逐筆 apply 不 clone、apply 用 id→index map。
- 預估：啟動 1.5–2.5 倍（large 省約 0.5–1s）；通知/未讀
  路徑 100 倍以上（全載→讀 atomic）。
- 風險：低中。bind 來源優先序與外部改 data.json 語意
  不可變；journal 相容性同 H1。

### H8. 前端串流全量重繪與列表重建（P1，assets 側）

- 現況（程式碼推論）：paintStreamNow（index.html:2054）
  每 rAF 對整個 streamText 重跑 md()＋innerHTML 替換，
  長輸出 O(n²)；renderMessages（1753）全量重建已顯示
  訊息（msgShown 只增不減，捲上去後 DOM 無上限）＋
  bindMsgActions（1839）全文件 querySelectorAll 重綁。
- 方案：串流只渲染新增段落（以段落邊界切分、尾段才重繪）；
  renderMessages 改增量 patch 或視窗化（保留上下各 N 則
  DOM，content-visibility 已有）；事件委派取代逐一綁定。
- 預估：SIM 串流掃描量 4,010,000→20,000 字元（200 倍）；
  長對話捲動/切換體感數倍至數十倍（需真瀏覽器驗證）。
- 風險：中。串流 markdown 未閉合語法（code fence）切分
  邊界要小心；屬 C 子任務 assets 範圍，協調後做。

### H9. scheduler 15s tick 與背景輪詢（P2）

- 現況：閒置 CPU 0.44% 單核（medium），不差；但每 tick
  publish_status（H4）＋load desktop 設定＋quiet review
  檢查＋時區＋auto backup＋v12 periodic＋hooks clone
  全部排程逐一 stat/讀檔（contains 型全檔讀）。
- 方案：tick 內各檢查改便宜簽章/到期時間佇列（next wake
  = min(下個排程, hook 檢查間隔)），設定快取同 H4；
  heartbeat 2s 寫檔改 5–10s 或只在狀態變時寫。
- 預估：閒置 CPU 再降 2–5 倍、磁碟喚醒減少；絕對值小。
- 風險：低。排程準時性（15s 粒度語意）不可退化。

### H10. binary 與編譯 profile（P2）

- 現況：8.4MB，opt-level=2、strip，無 LTO、codegen-units
  預設；assets 內嵌約 616KB（index.html 423KB）。
- 方案：`lto="fat"`、`codegen-units=1`、`opt-level=3`
  （或 "s" 比大小）；index.html 預壓 gzip 內嵌（執行期
  解壓或直接送 gzip bytes，省 283KB 且首載免壓縮）。
  ⚠️ 不可用 panic=abort：http handler catch_unwind 隔離
  依賴 unwind。
- 預估：binary 省 15–40%、熱路徑快 5–20%（需實測 A/B）。
- 風險：低。編譯時間變長；Windows 交叉編譯需驗。

## 建議整合順序（coordinator）

1. **P0 低風險快贏**：H2 分頁先切、H4 設定快取＋status
   不 clone、H5 schedules 去 history＋chats 先切頁、
   H1(c) compaction 門檻修正。預估大資料關鍵路徑先改善
   5–30 倍，行為不變、測試好守。
2. **P1 結構**：H1(a)(b) dirty-tracking＋訊息級 journal
   （配 differential/property 測試）、H3 索引瘦身＋top-k、
   H6 執行緒池、H7 啟動去重、H8 前端增量繪製。
3. **P2**：H9 tick 簽章、H10 profile A/B 後決定。

每步修完重跑 `python3 tools/perf_bench.py --scale medium`
（與 large）對照本表，並把新門檻收進
`tests/v231_perf_budget.rs`（目前門檻刻意寬鬆，修復後
應逐項收緊，例如長對話標題 journal delta 上限）。

## 整合實測（v0.23.1 P0 修復後，medium，2026-12-24）

修復：H2 先切頁再序列化、H4 status 不 clone 排程＋設定檔文字快取
（mtime+size 失效）＋staged 更新只讀檔頭＋無 vault 不讀 v12 設定、
H5 schedules 列表摘要（runHistory 最近一筆+runHistoryTotal，詳情
GET /api/schedules/{id}、?full=1 相容）＋chats 先排序切頁＋
feed/inbox/ideas/goals 可選 ?limit/offset（預設全量相容）、
H1 compaction 門檻改 max(4MB, 快照大小)（舊 max(512KB, 快照/4)
被長對話 upsert 每回合跨過）。

同機前後對照（tools/perf_bench.py --scale medium，median；
修復前 loadavg 1.9、修復後低負載重跑 loadavg 0.7）：

| 項目 | 修復前 | 修復後 | 倍數 |
|---|---|---|---|
| 長對話 msgLimit=60 | 14.6ms | 0.50ms | ~29x |
| GET /api/status | 2.29ms | 0.18ms | ~12x |
| GET /api/schedules | 9.7ms / 689KB | 4.5ms / 99KB | 2.2x / bytes 6.9x |
| GET /api/chats?limit=50 | 1.01ms | 0.60ms | 1.7x |
| PATCH 草稿 | 3.05ms | 0.72ms | 4.2x |
| SSE×20 RSS delta | +54MB | +1.0MB | ~54x（H4 治本，未改 arena） |
| 長對話改標題 journal | 每回合 compaction | 累積 2.17MB/次、第 4 次才 compaction | 全量快照頻率 1/4（medium）；median 延遲未改善（128→170ms，整段 upsert+fsync+reindex 主導，待 H1(a)(b)） |

H6 MALLOC_ARENA：僅文件建議不硬改——Linux 可用
`MALLOC_ARENA_MAX=2` 啟動降低 arena 保留（D 路實測 SSE delta
54MB→0.3MB）；H4 修復後 SSE delta 已降至約 1MB，arena 設定
屬可選微調，Windows allocator 未驗，不寫死進 supervisor。
殘項（P1）：H1 dirty-tracking/訊息級 journal、H3 索引瘦身、
H6 執行緒池、H7 啟動去重、H8 前端增量繪製。
