# 更新來源設定（v0.24.3 起）

Meowse **不再預設連 GitHub 或任何外部網站找更新版**，尋找更新版
**預設關閉**。要檢查新版，先在「設定＞一般＞軟體更新」設定你自己的
更新來源（公司內網私人 repo 即可），再按「檢查更新」手動查；
每日自動檢查要另外開啟開關，未設定來源時不能開啟、也不會連線。

舊版（v0.24.2 以前）的更新設定升級後會自動遷移為「未設定來源 +
自動檢查關閉」，舊的 repo/apiBase 不沿用；請照下面重新設定一次。

## 三種來源

### 私人 GitLab

- 來源位址：GitLab 服務基底，例如 `https://gitlab.example.internal`
- 專案路徑：群組/專案，例如 `team/meowse`
- 查法：先查專案 releases（挑符合 tag 規則的最高版本），執行檔取
  release 附件裡的本平台檔名（`meowse-windows-x86_64.exe` /
  `meowse-linux-x86_64`）與 `SHA256SUMS.txt`；沒有 release 時退回
  查 tags，執行檔取 repo 內「Repo 內執行檔路徑」（預設 `dist/{asset}`，
  同目錄放 `SHA256SUMS.txt` 一起校驗）。
- 認證：需要時用環境變數或憑證庫條目放 GitLab access token，
  Meowse 以 `PRIVATE-TOKEN` header 帶上（值不顯示、不寫 log）。

### 私人 Azure DevOps

- 來源位址：組織/collection 基底，例如
  `https://azure.example.internal/DefaultCollection`
  （Azure DevOps Services 則是 `https://dev.azure.com/<組織>`）
- 專案名稱 + Repo 名稱：例如 `MyProject` / `meowse`
- 查法：查 repo 的 tags（挑符合 tag 規則的最高版本），執行檔取該
  tag 下 repo 內的「Repo 內執行檔路徑」（預設 `dist/{asset}`，
  同目錄放 `SHA256SUMS.txt` 一起校驗）。也就是把新版執行檔與
  `SHA256SUMS.txt` commit 進 repo 的 `dist/` 並打版本 tag。
- 認證：需要時用環境變數或憑證庫條目放 PAT，Meowse 以 HTTP Basic
  帶上（值不顯示、不寫 log）。

### 自訂 manifest URL

- 來源位址：內網靜態 JSON 完整位址，例如
  `https://files.example.internal/meowse/manifest.json`
- manifest 格式（URL 可相對 manifest 位址）：

```json
{
  "version": "0.24.3",
  "assets": [
    {"name": "meowse-windows-x86_64.exe", "url": "meowse-windows-x86_64.exe", "sha256": "<該檔的 sha256>"},
    {"name": "meowse-linux-x86_64", "url": "meowse-linux-x86_64", "sha256": "<該檔的 sha256>"}
  ],
  "notes": "這一版的重點"
}
```

  也可用簡化形：`{"version": "...", "assetUrl": "...", "sha256": "..."}`，
  或給 `checksumsUrl` 指向 `SHA256SUMS.txt`。有提供 sha256 就會校驗，
  不符中止更新、不替換。
- 認證：需要時用環境變數或憑證庫條目，Meowse 以 Bearer header 帶上。

## 共通欄位

- **Tag 規則**：預設 `v*`，`*` 是萬用字元；符合規則的 tag 裡挑最高版本。
- **Repo 內執行檔路徑**：預設 `dist/{asset}`，`{asset}` 代入本平台檔名，
  也可用 `{tag}` / `{version}`。
- **認證方式**：不需認證 / 環境變數 / 加密憑證庫條目。欄位只填
  「名稱」（例如環境變數 `MEOWSE_UPDATE_CREDENTIAL` 或憑證庫條目
  `meowse-update`），不要填值；值只存在環境或憑證庫裡。
  位址不可內嵌帳號密碼。
- 公司內網自簽憑證：設定 `MEOWSE_CA_FILE` 指向公司 CA 檔。

## 行為保證

- 未設定來源或自動檢查關閉：不自動連線、不啟動背景檢查。
- 手動「檢查更新」顯示目前版本、來源、結果（已最新 / 有新版 /
  連不上 + 下一步）。
- 下載與套用都要先確認；校驗 SHA256（來源有提供時）；套用備份舊版，
  supervisor 重啟後新版啟動失敗自動回退舊版（同既有機制）。
- redirect 到不同主機時自動剝除認證 header，避免認證外洩。
- CLI `meowse update [--check]` 用同一份來源設定；認證用憑證庫時
  CLI 讀不到已解鎖的庫，會誠實報錯——請改用 UI 檢查，或改環境變數認證。
- 部署覆寫（不寫回設定檔）：`MEOWSE_UPDATE_SOURCE_KIND` /
  `MEOWSE_UPDATE_SOURCE_URL` / `MEOWSE_UPDATE_PROJECT` /
  `MEOWSE_UPDATE_REPO`。覆寫不會開啟自動檢查。

## 誠實未驗證

真私人 GitLab / Azure DevOps 公司環境尚未實機驗證（本機以假 server
驗證 API 形狀、認證 header 與錯誤路徑）。第一次在公司設定時，
先用「檢查更新」確認查得到版本，再下載/套用。
