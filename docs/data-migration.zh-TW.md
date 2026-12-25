# 資料自動 migration（v0.24.2）

舊版 Meowse 的資料目錄，用新版啟動時會**自動**升級，不需要手動搬檔、
匯出再匯入。遷移前自動備份、遷移後自動驗證；失敗自動回滾並進入
唯讀保護，不會毀資料。

## 支援路徑表

資料版本記錄在 `data.meta.json` 的 `dataVersion`（舊版沒有這個欄位，
程式靠檔案形狀偵測）：

| 資料版本 | 對應程式版本 | 形狀 | 遷移方式 |
|---|---|---|---|
| 1 | ≤ v0.7 | 只有 `data.json` 快照，無 journal/meta | 備份 → 正規化 → 寫新快照 + 空 journal + 版本標記 |
| 2 | v0.8 – v0.24.0 | 快照 + journal entity op（upsert/delete/order/field） | 備份 → 快照+journal 重播 → 正規化 → 寫新快照、清空 journal |
| 3 | v0.24.1 | journal 含訊息級 op（chat-meta/msg-upsert） | 同上（訊息級變更併入快照） |
| 4 | v0.24.2 起 | meta 帶 `dataVersion` 標記 + 遷移狀態檔 | 目前版本，啟動直接使用（冪等，不重跑、不建備份） |

歷版欄位差異（缺欄位由預設值補齊、遷移時實體化進快照）：
v0.16 無 avatar/本地核准/Network 連線/進階開關/bindAddr；
v0.19 起有 avatar、本地核准、Network 連線（`connections`）；
v0.22 起有進階功能開關、對話回合狀態、送出冪等鍵；
v0.22.3 起有 bindAddr（預設 `0.0.0.0`）；
v0.20.1 起草稿走 `drafts.json` sidecar（遷移時與快照草稿合併，
sidecar 優先）。排程、目標、記憶 claim、連線都在 `data.json` 內
一併遷移；記憶 Markdown、Space 檔案（`workspace/spaces/`，含
`space.json`/`data.db`）格式歷版未變，遷移不改寫、原樣保留。

## 備份 / 驗證 / 回滾機制

1. **偵測**：讀 meta 標記或檔案形狀判斷資料版本；已是目前版本直接跳過。
2. **備份**：遷移前把核心檔（`data.json`、`data.journal.jsonl`、
   `data.meta.json`、`drafts.json`）與 sidecar 設定
   （`v08/v11-settings.json`、`v12.json`、`desktop.json`、`mcp.json`、
   `workflows.json`、`skills-state.json`、`browser.json`、
   `vault.enc.json` 原樣複製加密檔、不解密）複製到
   `backups/migration-<時間戳>-v<舊>-to-v4/`，附 `manifest.json`
   （逐檔大小/校驗、遷移前筆數），複本逐檔校驗一致才繼續。
   遷移備份保留最近 3 份，舊的自動清除。
3. **狀態檔**：`data.migration.json` 記錄階段（backed-up → migrated）。
   遷移中途被 kill/斷電，下次啟動依狀態檔判斷：已完成只差收尾就
   確認筆數後收尾；未完成就先回滾還原備份、再重新遷移。
4. **遷移**：快照+journal 重播（含「快照被外部改寫時以快照為準」
   的既有語意）→ 正規化（舊頻率值、草稿合併、缺欄位補預設）→
   原子寫新快照、清空 journal、寫版本標記與 `DATA-VERSION.txt`。
5. **驗證**：重讀遷移後資料，比對遷移前後筆數（對話/訊息/目標/
   追蹤/排程/Feed/Ideas/Inbox/子代理/連線/claim）、版本標記、
   可解析性。不一致就回滾。
6. **回滾**：依 manifest 逐字還原備份檔（遷移途中新建的檔刪除），
   進入唯讀保護並以白話顯示失敗原因與備份位置；下次啟動會重試。
   `data.json` 本身損壞時不遷移、不覆寫，交由既有損壞唯讀保護
   （原檔備份為 `data.json.corrupt-<時間戳>`）。

查看狀態：`meowse doctor` 顯示資料版本、最近遷移備份位置與
未完成遷移警告；設定/狀態 API 的 persist 統計含 `dataVersion`、
`migrationBackup`、`migrationNote`。

## 降版保護（新資料被舊版開啟）

- **v0.24.2 以後的版本互相降版**：若資料版本比程式支援的新
  （`dataVersion` 較大），或 journal 含程式不認識的紀錄種類，
  程式進入唯讀保護：可以檢視，但拒絕覆寫、拒絕截斷 journal，
  並白話提示改用新版開啟或還原 migration 備份。未知欄位不會被
  舊版默默丟掉。
- **降回 v0.24.1 以前（已出貨、無法回頭加保護）**：舊版能讀
  遷移後的快照（journal 已清空、未知欄位自動忽略），但之後新版
  寫入的訊息級 journal 紀錄舊版無法重播，降版後可能遺失最近的
  對話變更。資料目錄內的 `DATA-VERSION.txt` 有此警告。要降版請
  先在新版做備份/匯出，或還原 `backups/` 內的 migration 備份
  （把備份目錄內的檔案複製回資料目錄、刪除 `data.migration.json`
  與 `DATA-VERSION.txt`）再用舊版開啟。

## 誠實殘項

- 遷移備份只含核心資料檔與 sidecar 設定，不含 workspace 交付物、
  記憶 Markdown、瀏覽器 profile、Pi session（遷移不改寫它們；
  全量備份請用既有匯出備份功能）。
- Windows 真機未實機驗證遷移（本機以 Linux 測試 + Windows
  cross-build 驗證）；公司實機升級前建議先手動複製一份資料目錄。
