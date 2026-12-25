# Meowse v0.24.1 效能 P1：增量持久化 / 索引瘦身 / 執行緒池

日期：2026-12-25。基準 v0.24.0（本機 commit `b7e380d`）→ v0.24.1。
方法：`tools/perf_bench.py` 黑箱驅動真 binary（DEMO、隔離 home、
loopback、keep-alive、median），medium / large 兩規模前後同尺對照
（bench 本版新增：單字 CJK 搜尋、40 條閒置 keep-alive 持有量測；
基線即以擴充後 bench 量 v0.24.0 binary）。量測時 loadavg
medium 0.15→0.39、large 0.13→0.33，median 可信、p95 有噪音。
預算守門：`tests/v241_perf_p1.rs`（8 項：journal delta 上限、
隨機 mutation 重播 differential、搜尋 brute-force differential、
索引 bytes 上限、執行緒池/SSE mux 行為）。

合成資料同 v0.23.1 報告：medium = 200 對話×50 則＋超長 5,000 則、
100 排程、200 記憶檔、快照 8.4MB；large = 1,000×100＋超長
20,000 則、500 排程、1,000 記憶檔、快照 56.7MB。

## 結論先行

三項 P1（v0.23.1 報告 H1/H3/H6 殘項）全部落地，行為不變
（全套測試 + E2E 安全網 + 差分測試）。100 倍只在寫入量成立：
長對話改標題 journal 2.17MB→320B（medium，約 6,800 倍）、
8.72MB→320B（large，約 27,000 倍）；延遲受指紋掃描地板限制，
約 17 倍 / 15 倍。其餘項目 1.3–9 倍，誠實數字如下，不灌水。

## A. 增量持久化（dirty-tracking 的安全版）

作法（`src/store/diff.rs`，自 model.rs 拆出改寫）：

1. **訊息級 journal op**：對話 meta 變更寫 `chat-meta`、訊息
   append/原地編輯寫 `msg-upsert`；刪訊息/中段插入/重排等複雜
   形狀退回整段 `upsert`（正確優先）。舊 op 相容讀；新 op 冪等，
   compaction 崩潰重播安全。baseline 逐對話存 meta 指紋 +
   逐訊息 (id 雜湊, 指紋)。
2. **baseline 增量維護**：舊版每 save 重建全部 HashMap/order Vec
   （每 entity 一次 id 字串 clone）；新版只算 ops +
   `PendingBaseline` delta，**journal append 成功才套用 delta**，
   append 失敗 baseline 不動、下次 save 補寫同一批（測試 a4 守門，
   失敗語意與舊版相同）。
3. **order op 抑制**：新 entity 依序 append、刪除 retain 後重播
   順序與目標一致時不寫全量 order op（新增對話舊版附帶全部 id）。
4. 序列化重用 scratch 緩衝；order 未變不配置；Msg 的
   usage/card/attachments 改遞迴 Value 雜湊，不再 stringify。

誠實邊界：呼叫端 168+ 處直接改 `db` 後 `save()`，沒有攔截點能做
真 dirty-marking 而不冒「漏標 = 資料遺失」。指紋掃描（每 save
hash 全部訊息文字 + 序列化其餘 entity/field 比對）保留為安全網，
這是延遲地板：large 改小對話標題仍 23ms，主要就是掃描
120k 則訊息 + 500 排程序列化。要再快需要改呼叫端契約
（顯式 mark_dirty + debug 全量交叉驗證），列未做項。

| 項目 | medium 前 → 後 | large 前 → 後 |
|---|---|---|
| 長對話改標題 journal/次 | 2,173,611B → 320B（~6,800x） | 8,720,135B → 320B（~27,000x） |
| 長對話改標題延遲 | 90.5 → 5.3ms（17x） | 355.2 → 24.4ms（15x） |
| 小對話改標題 journal/次 | 21,753B → 318B（68x） | 43,219B → 318B（136x） |
| 小對話改標題延遲 | 8.0 → 4.8ms | 31.1 → 23.4ms |
| 新增對話 journal/次 | ~2,550B → 355B（7x） | ~11,400B → 355B（32x） |
| 新增對話延遲 | 6.9 → 4.8ms | 27.4 → 22.9ms |
| compaction 連鎖 | 長對話第 4 次觸發全量快照 | 本輪量測 0 次 |
| 重啟（journal 重播）health | 248 → 122ms（2.0x） | 3,872 → 719ms（5.4x） |
| 無變更 save | 不寫 journal（不變） | 不寫 journal（不變） |

降版注意：訊息級 op 舊版無法重播；降版前先備份/等 compaction
（CHANGELOG 已註明）。

## B. 索引瘦身

作法（`src/store/index.rs` + 拆出 `memindex.rs`）：

1. **ChatDoc 不存內文**：舊版每則訊息三份文字（Db 原文 + doc
   `text` + `text_lower`）；新版 doc 只存
   `(chat_idx, pos, ts, text_hash, alive, has_cased)` 32B，
   驗證/snippet 回 Db 以 pos 取原文。chat_id interning 成 u32，
   `chat_docs`/fingerprints 以 idx 對齊。
2. **取消 unigram postings**：單字查詢改掃 bigram key 聯集
   （單字元文件例外保留 unigram key，否則查不到）。
3. **增量 reindex**：逐位置 text_hash 比對，只重建變更/新增文件；
   改標題不再 tombstone+重建整段對話（舊版長對話每回合重建
   5,000 文件）。tombstone 壓縮改 postings 過濾+重編號
   （不存內文無法重算 ngram）。
4. **top-k**：對話搜尋/記憶搜尋以 select_nth 取代全排序；
   記憶搜尋 Value/snippet 只建給回傳筆數（舊版全部命中都建
   Value + to_lowercase）；片語/子字串驗證零配置快速路徑
   （ASCII 位元組視窗、cased 非 ASCII 才配置 lowercase，
   語意與舊 `to_lowercase().contains` 相同，差分測試守門）。
5. **記憶索引**：path interning（每行不再複製路徑）、借用分詞
   （CJK bigram 為原文切片，tf 排序 run-length，不再每 token
   配置 String + HashMap；與舊 tokenize_tf 逐 token 差分測試）。
6. **預熱分批**：不再 clone 全部對話（啟動瞬間多一份 Db 文字 +
   arena 保留），每批短暫鎖 store clone 32 個；預熱後哨兵簽章
   強制首次搜尋 fingerprint 校正（修預熱期間同長度編輯 stale）。

| 項目 | medium 前 → 後 | large 前 → 後 |
|---|---|---|
| RSS 索引預熱後 | 64.6 → 53.1MB（-18%） | 398.5 → 274.5MB（-31%） |
| RSS API bench 後 | 73.5 → 55.4MB（-25%） | 399.9 → 277.1MB（-31%） |
| 搜尋 common（limit 30） | 5.93 → 4.18ms（1.4x） | 64.2 → 47.1ms（1.4x） |
| 搜尋單字 CJK（limit 30） | 1.88 → 1.53ms | 19.9 → 13.9ms（1.4x） |
| 記憶搜尋 common | 24.3 → 3.4ms（7.1x） | 154.1 → 17.2ms（9.0x） |
| 記憶搜尋 miss | 1.50 → 1.49ms（持平） | 7.16 → 7.28ms（持平） |
| 索引估算 bytes/doc | ~650B（推估） | 實測 259B（預算門檻 320B） |

誠實瓶頸：common 詞搜尋只快 1.4 倍——候選驗證要碰全部命中
文件（large 約 12 萬）逐一子字串檢查，top-k 只省排序。
要再快需候選預排序（依 updatedAt 維護 postings 順序）或
文件級預存命中位置，屬下一輪。記憶搜尋 miss 持平：成本在
每次 sync 走記憶目錄 stat（1,000 檔），未做目錄 mtime 快取。

## C. 執行緒池 + SSE multiplexer

作法（`src/http/pool.rs`）：

1. **動態連線池**：有需求才 spawn、上限 64 worker、閒置 30s
   回收至保留 2 條、佇列上限 64（滿了關閉新連線，背壓語意與
   舊版超 128 關閉相同；總連線上限 128 不變）。worker panic
   隔離不減員。舊版 thread-per-connection 上限 128 條常駐增長。
2. **SSE mux**：明文 SSE 交單一 multiplexer 執行緒（非阻塞
   寫入、5s ping、慢消費者緩衝 >256KB 斷開重連）；worker
   處理完請求即釋放。TLS SSE（v11 區網 listener）維持連線
   執行緒寫入（TlsStream 無法進 mux，量少）。
3. **關閉語意**：stop 後 mux 斷開全部 SSE 退出；pool worker
   佇列清空後閒置回收，不殭屍。背景任務經 effects 閘門
   spawn 者新增存活計數（`live_spawned_threads`）供診斷；
   背景任務本身各自有功能上限，未改池化（長任務池化有
   餓死/死鎖風險，收益低）。

| 項目 | medium 前 → 後 | large 前 → 後 |
|---|---|---|
| 20 SSE 持有時總執行緒 | 25 → 7 | 25 → 8 |
| 20 SSE RSS delta | +1,000KB → +68KB | +1,000KB → +68KB |
| SSE 首事件 median | 0.45 → 0.21ms | 0.40 → 0.20ms |
| 40 閒置 keep-alive 總執行緒 | 65 → 46 | 65 → 46 |
| 閒置持有時新請求 status | 1.31 → 1.23ms | 1.17 → 0.99ms |
| 併發 chats list 20×5 | 1,482 → 1,634 req/s | 1,174 → 1,742 req/s |

註：40 條閒置 keep-alive 仍佔 40 個 worker（keep-alive 連線
在讀取逾時 30s 內由 worker 持有，與舊版相同；差別是上限
64 有界、閒置回收、且 SSE 不再佔 worker）。真要連閒置
keep-alive 都不佔執行緒需事件驅動 I/O（epoll/IOCP），
手寫 server 架構變更，列未做項。

## 其他量測（同輪）

| 項目 | medium 前 → 後 | large 前 → 後 |
|---|---|---|
| 穩態冷啟動 health | 159 → 126ms | 732 → 733ms（持平） |
| GET /api/status | 0.45 → 0.18ms | 0.17 → 0.27ms（噪音） |
| GET /api/schedules | 4.43 → 4.16ms | 20.8 → 21.4ms（持平） |

large 啟動持平：成本在 56.7MB 快照解析 + baseline 指紋建立
（H7 啟動去重未做，見下）。

## 未做項（誠實清單）

- **真 dirty-marking**：改呼叫端契約顯式標記 + debug 全量
  交叉驗證，才能拿掉每 save 指紋掃描地板（large 寫入 ~23ms）。
- **H7 啟動去重**：bind_addr 唯讀全量載入 + App 再載一次；
  large 啟動 733ms 未改善。
- **H8 前端增量繪製**：串流全量重繪未動（assets 側）。
- **common 詞搜尋候選預排序**：驗證全候選仍是瓶頸（1.4x）。
- **記憶目錄 mtime 快取**：記憶搜尋 miss 每查 stat 全部檔案。
- **事件驅動 I/O**：閒置 keep-alive 不佔 worker 的架構變更。
- **Windows 實機**：allocator/執行緒成本未驗（Linux 數字）。
- 背景任務池化：只加計數可觀測，未池化（理由見 C3）。
