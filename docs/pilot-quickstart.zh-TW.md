# Meowse 同事試用：一頁安裝說明

給第一次用的同事：不用安裝、不用管理員權限、資料只存在你自己的電腦。

## 你需要先有的

- 公司電腦 Windows 11（免安裝版即可）
- Pi Coding Agent 已設定好（公司 LiteLLM 模型能用）。不確定就先往下走，doctor 會告訴你缺什麼。

## 取得方式（二選一）

1. **sync tag**：從公司 repo sync 最新 tag，拿到 `meowse-windows-x86_64.exe`。
2. **clone**：`git clone` 專案後用 `dist/meowse-windows-x86_64.exe`（不用自己 build）。

把 exe 放到你喜歡的資料夾（例如桌面 `Meowse` 資料夾）。

## 第一次啟動（約 3 分鐘）

1. 雙擊 exe。會跳出黑色主控台視窗，並自動開瀏覽器進 Meowse。
   - 若跳 SmartScreen「Windows 已保護您的電腦」：點「其他資訊」→「仍要執行」（未簽章程式常見）。
2. 跑歡迎精靈：幫助理取名字、選個性與外觀。
3. 看到紅色 DEMO 橫幅 = 還沒接上 Pi，先看下面排解；沒看到就可以直接聊天。

## 裝 agent 工具（建議，一次就好）

在 exe 所在資料夾開 PowerShell，跑：

```powershell
.\meowse-windows-x86_64.exe install-extension
.\meowse-windows-x86_64.exe doctor
```

doctor 全綠（Pi 找到、模型配對、extension 已安裝）就是就緒。更新 Meowse 後重跑一次 `install-extension`。

## 常見卡點（白話排解）

| 症狀 | 怎麼辦 |
|---|---|
| DEMO 橫幅、回覆像鸚鵡學舌 | Pi 沒接上。跑 doctor 看原因；通常是 Pi 不在 PATH，到設定頁填 Pi 完整路徑 |
| 每句都出錯／沒有輸出 | 先跑 `uninstall-extension` 再聊天驗證；好了就重跑 `install-extension` 並回報主持人 |
| 瀏覽器沒自動開 | 看主控台印出的 localhost 網址，整串複製貼到瀏覽器 |
| 埠被占用 | 關掉舊的 Meowse（系統匣右鍵退出），或 `meowse stop` 後重開 |
| 助理不能建排程／查記憶 | extension 沒裝，跑 `install-extension` |
| 公司連不到外網 | 正常。Meowse 本地運行、模型走公司 LiteLLM，不需要外網 |
| 想關閉 | 系統匣圖示右鍵退出，或主控台視窗關掉 |

## 安全感說明

- 資料（對話、記憶、檔案）只存本機，不上雲。
- 本地操作預設放行不跳核准卡；分享給別人的助理前一定先問你。
- 瀏覽器遇到密碼/驗證碼/結帳頁會停下來交給你，不代填。

卡住超過 5 分鐘就把 doctor 畫面截圖給主持人，不要自己 debug。
