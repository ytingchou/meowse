# Windows 命令列太長（cmd 8191 上限）修復（v0.24.6）

## 症狀（使用者回報，2026-12-28）

Windows 上內容太長時，Pi 一啟動就被 cmd 擋掉，錯誤是
`The command line is too long.`，Pi 因此結束，Meowse 寫 stdin 時
遇到 `The pipe is being closed. (os error 232)`。

## 根因

- Meowse 啟動 Pi RPC 時，把整段 system prompt（規則段＋
  IDENTITY/SOUL/USER/AGENTS/MEMORY 配額＋每日筆記＋people/groups
  索引＋PROFILE＋skills＋工具/瀏覽器說明，配額上限合計逾
  20,000 字元）直接塞進命令列參數：
  `pi --mode rpc --append-system-prompt <全文> --session-dir <路徑>`
  （`src/pi/session.rs`）。
- Windows 上 Pi 常是 npm 全域安裝的 `pi.cmd` shim，Meowse 以
  `cmd.exe /D /S /C "<pi.cmd>" "<args...>"` 包裝啟動。cmd.exe 的
  命令列上限是 **8191 字元**，超過就在啟動瞬間被擋下；CreateProcess
  本身上限約 32767，但經 cmd 先被 8191 卡住。記憶累積到一定量
  （prompt 超過約 8k 字元）就必爆，與內容本身無關。
- Pi 啟動即結束後，Meowse 下一次寫 stdin 拿到 pipe closed
  （Windows os error 232 `ERROR_NO_DATA`），舊版只回原始 os error，
  使用者看不出原因；stderr 也沒有撈出來。

其他子程序路徑盤查結論：MCP stdio 的 command/args 來自使用者設定
（本版加守門，見下）；PowerShell 腳本是固定短腳本、內容走 stdin；
Chrome/ffmpeg/whisper/tasklist/taskkill 都是短參數。唯一無界長度
塞命令列的只有 Pi system prompt。

## 修法

1. **命令列守門**：啟動前估算完整命令列長度（含 cmd `/D /S /C`
   包裝與引號，保守高估，`effects::estimated_cmd_line_len`）。
   自設保守上限 **7000 字元**（`effects::CMD_LINE_SAFE_LIMIT`，
   低於 cmd 的 8191）。
2. **長 prompt 改走檔案**：估算在上限內維持 inline 傳遞（舊行為）；
   超限把 prompt 寫入資料目錄 `pi-sessions/meowse-system-prompt-*.md`
   （meowse 命名空間；Unix 權限 0600，Windows 靠資料目錄 ACL），
   命令列只傳檔案路徑。Pi 的 `--append-system-prompt` 接受「文字或
   既有檔案路徑，傳路徑讀檔案內容」（Pi CLI 文件/args 說明
   "Append text or file contents to the system prompt"）。內容完整
   傳遞、不截斷；暫存檔在 session 結束/kill 時刪除，崩潰殘留由
   下次啟動掃除超過 24 小時的舊檔。連檔案路徑版都超限（路徑異常
   長）時明確報錯、不 spawn。
3. **啟動即結束偵測＋降級重試一次**：spawn 後短暫輪詢（約 150ms）；
   Pi 立刻結束就撈 stderr 尾巴白話報錯（可能原因＋錯誤輸出＋
   下一步）。inline 傳遞失敗時自動改走檔案傳遞重試一次（有上限，
   不無限迴圈）；已是檔案傳遞仍失敗直接報錯。spawn 本身因命令列
   太長失敗（os error 206 等）同樣降級重試一次。
4. **pipe closed 優雅處理**：寫 stdin 遇到 BrokenPipe / Windows
   232 / 109 時，標記 session 死亡、確認子程序狀態、撈 stderr
   尾巴，回白話繁中錯誤（可能原因＋下一步），不 panic、不假死
   等回應。MCP stdio 同樣處理，並在啟動前對使用者設定的
   command/args 做同一套 7000 字元守門，超限引導改放設定檔/env。

## 檢查（deterministic）

`tests/v246_cmd_line_limit.rs`（已納入 fast 閘門）：

- 守門上限 7000 < 8191；batch 包裝估算大於直接 spawn。
- 短 prompt inline；9,000 與 40,000 字元 prompt（pi.cmd / pi.exe）
  都改走檔案、命令列長度回到上限內、參數不含長內容。
- 真 spawn fake pi 驗證 >32,767 字元 prompt 經檔案逐字完整傳遞、
  argv 無長參數、kill 後暫存檔刪除。
- 啟動即結束：inline＋檔案降級共嘗試 2 次，白話錯誤附 stderr 尾巴。
- 子程序中途結束後寫 stdin：pipe closed 白話錯誤附下一步。
- BrokenPipe 判定涵蓋 Windows 232/109。

## 誠實殘項（未實機驗證）

- Windows 真機（pi.cmd 經 cmd.exe、os error 232 實景）未驗證；
  本機以 Linux fake pi + 純函式模擬 Windows 路徑驗證。
- 公司 Pi 版本是否支援 `--append-system-prompt` 傳檔案路徑讀內容，
  需在公司環境實測（文件證據為目前 Pi CLI 說明）。若舊版 Pi 把
  路徑當字面文字，長 prompt 會退化成只剩路徑字串（不崩潰），
  升級 Pi 或回報後再調整。短 prompt 不受影響（仍 inline）。
- 升級注意：重跑 `meowse install-extension` 並重開 Pi session
  （extension 版本同步為 0.24.6；本版 extension 行為不變）。
