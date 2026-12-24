# Canary / 分階段啟用（v0.23 驗證層 6）

## 誠實前提

Meowse 是 local-first 單一執行檔、無雲端 relay，**沒有 server 端
canary / 百分比流量切換**，也不假裝有。現有的分階段手段只有：

- **功能旗標**：`config.advancedFeatures`（`feedIdeas` / `workflowEditor` /
  `notifyChannels` / `manualModelMode` / `databases`，缺鍵 = 隱藏，
  只影響介面入口、不刪資料）、`config.localApproval`（預設關）。
- **環境變數**：`MEOWSE_DEMO=1`（demo 模式）、`MEOWSE_BIND=127.0.0.1`
  （只限本機）、`MEOWSE_HOME` / `MEOWSE_PORT` / `MEOWSE_PI` 等。
- **發版產物**：`dist/` 雙平台 binary + `SHA256SUMS.txt` 校驗。

`MEOWSE_CANARY_STAGE`（0–3）是本文件與 `tools/canary_check.py` 的
**清單慣例，app 本身不讀它**；要讓 app 讀需另行實作並測試，不要誤會。

## 分階段清單（新 binary 啟用順序）

| 階段 | 對象 | 進下一階段的門檻 |
|---|---|---|
| 0 self | 自己這台 | `tools/verify_fast.sh` 全過；新 binary 啟動、doctor、一次真對話正常 |
| 1 trusted | 一台信任的機器（建議含 Windows 實機） | 同上 + sync 後實機確認本次變更的體感（未實機 = 待驗，不進下一階段） |
| 2 small group | 少數同事 | 附 `SHA256SUMS.txt` 傳 binary；收集 doctor 輸出與問題回報，無 P1 |
| 3 everyone | 全體 | 前三階段通過才發 release；發版走既有 tag 流程，不由本清單觸發 |

新功能先以 `advancedFeatures` 預設隱藏出貨、階段 0–1 手動開回驗證，
穩定後才改預設——這是目前最接近 feature-flag canary 的做法。

## 檢查工具

```sh
python3 tools/canary_check.py           # dist 校驗 + 版本對齊 + 旗標面存在
python3 tools/canary_check.py --strict  # 缺 dist 產物也 fail（發版前用）
MEOWSE_CANARY_STAGE=1 python3 tools/canary_check.py
```

fresh clone 沒有 `dist/` 時預設只警告；`--strict` 才當失敗。
dist 產物版本與 `Cargo.toml` 不一致會警告（舊產物別拿去 canary）。
