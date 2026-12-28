# 本機瀏覽器自動化（v0.4）

Meowse 用 **Chrome DevTools Protocol（CDP）直連你自己的 Chrome/Edge**，不用
Playwright/Puppeteer（公司離線環境不能下載，免安裝單檔也不該包瀏覽器）。
WebSocket client 手寫在 `src/browser.rs`（handshake、frame masking、
fragmentation、ping/pong、close），Rust 依賴仍只有 serde/serde_json。

這是 Muse 雲端瀏覽器的**本地替代**：登入狀態存在本機獨立 profile，
用的是你的瀏覽器與你的網路（公司內網網站也連得到），Meowse 不存任何網站密碼。

## 架構

```
Pi agent ──meowse_browser_* 工具──> extensions/meowse-browser.ts
                              │ HTTP（MEOWSE_API/MEOWSE_TOKEN 回呼）
Meowse（權限閘門：per-site / evaluate / 上傳 / 接管卡）
                              │ CDP：HTTP /json/* 管分頁 + WebSocket 操作頁面
Chrome/Edge（--remote-debugging-port 隨機埠，只綁 127.0.0.1）
  └─ --user-data-dir=<資料目錄>/browser-profile（獨立 profile）
```

- **偵測**：`MEOWSE_BROWSER` 環境變數 > 瀏覽器分頁填的路徑 > PATH >
  常見安裝路徑（Windows `Program Files\Google\Chrome`、
  `Program Files (x86)\Microsoft\Edge`、`%LOCALAPPDATA%`；Linux
  `/usr/bin/google-chrome`、`chromium`、`microsoft-edge` 等）。
  找不到就誠實報錯給修法，不默默降級。`meowse doctor` 有瀏覽器段。
- **啟動**：預設 headed（可見視窗，你隨時可接管），可切 headless。
  隨機埠、獨立 profile。瀏覽器死亡會偵測並在下次動作自動重啟一次。
  server/CLI 重啟後會接手還活著的瀏覽器實例（`browser-runtime.json` 記 port）。
- **Attach**：設定填 `127.0.0.1:9222` 可連你自己用
  `--remote-debugging-port` 啟動的瀏覽器；**只接受 localhost**，
  非 localhost 直接拒絕。停止時只解除連接，不關你的瀏覽器。
- **能力**：navigate（等載入）、extract（標題/URL/innerText/連結/元素清單
  含 selector 與敏感標記）、screenshot（PNG 存 Library）、click
  （selector 或文字）、type、select、scroll、key、tabs（列/開/關/切換）、
  upload、evaluate。console 訊息會收集回報。逾時與錯誤都白話分類給修法。

## 權限模型

> **v0.18 本地權限簡化（重要）**：前景本地動作預設放行——下表 `ask` 在前景**預設不跳核准卡**（自動放行並記核准歷史，source=local-auto），這是公司離線前提下的刻意設計。想要逐次核准，到設定＞權限開啟「本地危險指令核准」開關，`ask` 即恢復跳卡。**背景 ask/deny 不變**：背景遇到 `ask` 直接擋、`deny` 一律擋。憑證接管、workflow 人工核准點、選項卡與 Network 分享不受簡化影響，永遠先問。

設定存 `<資料目錄>/browser.json`（匯出備份只含權限設定，profile/登入狀態不匯出）。

| 情境 | 行為 |
|---|---|
| 首次造訪新網站 | **ask**：跳「需要你幫忙」卡（允許這次／永遠允許此網站／拒絕） |
| localhost / data: / about: | 預設 allow（明確設 deny 照擋） |
| per-site deny | 直接擋，agent 不可繞 |
| 背景排程/子代理遇到 ask | 直接擋（不能跳卡），誠實回報 |
| `meowse_browser_evaluate` | 預設 ask（每次跳卡看 expression）；可設 off 停用或 allow。含 `cookie`/`localStorage`/`sessionStorage`/`indexedDB` 的 expression 一律擋，結果不回傳這些內容 |
| 上傳檔案 | 預設 Ask 每次核准；設 Allow 才不跳卡，Deny 一律擋 |
| 下載 | 進 `workspace/library/downloads/`；下載權限 Ask 為**事後放行**（無法事前預判檔案）：前景跳卡核准保留、拒絕即移除；背景 Ask 直接移除＋Inbox 說明；Deny 一律移除；Allow/已核准保留並告知。核准卡可選 Always allow（範圍 download:主機） |

權限可在「瀏覽器」分頁看清單、切換 allow/ask/deny、撤銷（回到預設 ask）。
所有瀏覽器動作進 activity 紀錄（`browser-activity.jsonl`，UI 最近動作可看；
輸入內容不記錄，只記長度；URL 去 query 避免 token 進紀錄），
對話中的工具步驟也會顯示，截圖路徑會渲染成圖片卡。

## 登入接管流程（安全邊界）

**agent 絕不輸入密碼、驗證碼、信用卡。**

1. agent 開到登入頁：navigate/extract 正常（唯讀），回傳附 `takeoverHint`。
2. agent 試圖 type 到 password / `cc-*` / 驗證碼欄位，或在結帳頁
   click/type/select/key/upload：**停下**，跳「🙋 需要你幫忙：請接管瀏覽器」卡。
3. 你切換到可見的瀏覽器視窗，自己完成登入/驗證/付款（headless 時先到
   瀏覽器分頁切 headed）。
4. 回 Meowse 按「允許」：agent 收到「使用者已接管完成」，
   先重新 extract 確認頁面狀態再繼續（不假設已成功）。按「拒絕」就停在這裡。

登入狀態之後保留在獨立 profile，下次啟動還在；日常 Chrome profile 完全不碰。
要清除登入狀態：停止瀏覽器後刪 `<資料目錄>/browser-profile`。

## 公司內網使用

- 用你電腦已裝的 Edge/Chrome 與公司網路，內網 GitLab/Jira/系統照常連
  （需 VPN/權限的站先確認網路；導航失敗會白話報錯）。
- 不需要下載任何東西；CDP 只連 localhost，不對外開埠。
- 首次造訪每個內網 host 會跳一次權限卡，選「永遠允許此網站」之後不再問。
- CLI 也能用：`meowse browser status|open <url> [--headless]|extract|screenshot|close`。

## 誠實限制

- **無 CAPTCHA 代解**：遇到驗證碼/機器人檢查，停下請你接管（同登入流程）。
- **無雲端同步**：profile 只在本機；換電腦要重新登入（備份不含登入狀態）。
- **網站可能擋自動化**：部分網站偵測 CDP/自動化會擋或要求額外驗證，
  Meowse 不做反偵測偽裝，遇到就誠實回報請你接管。
- **agent 看不到截圖內容**：截圖是給你看的證據；agent 理解頁面靠 extract
  的實際文字，system prompt 已要求不捏造頁面內容。
- **evaluate 守門是字串檢查**：`document['coo'+'kie']` 這類拼接可能繞過字串
  檢查，所以 evaluate 預設 ask 跳卡讓你看 expression，雙層防護；不放心就設 off。
- **click 跳轉到其他網站**：權限閘門在動作前以目前頁面判定；click 後跳到
  新網站，下一個動作才會被 ask/deny 擋。activity 會記錄實際 URL。
- **Windows Edge 實機、真 Pi extension、公司內網網站、真實登入接管流程
  尚未實機驗證**（開發機以 headless Chrome 真測 CDP 全流程，見 README）。
