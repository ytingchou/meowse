# Meowse（喵斯）

**企業內網 AI 助理：跑在你自己電腦上的個人助理，對話與檔案預設只存你的電腦、模型可換、好用的範本可以分享給同事。**

Meowse 是單一執行檔（Linux + Windows、免安裝），把串流對話、記憶、目標、排程、子代理、成果庫與核准卡搬到你自己的電腦上跑。模型用你 Pi 裡已有的設定。名字 = Muse + meow。目前版本：**v0.24.14**，更新重點見 [CHANGELOG.md](CHANGELOG.md)，詳細文件見 [README.zh-TW.md](README.zh-TW.md)。

- **本地優先、對話與檔案預設只存你的電腦**：對話、記憶、檔案與資料庫預設只存本機資料目錄；主 server 預設綁 `0.0.0.0`（同一區網連得到，靠隨機 token 保護、HTTP 明文），不想區網可達可在設定＞一般＞區網存取改綁 `127.0.0.1`（或 `--bind 127.0.0.1`／`MEOWSE_BIND=127.0.0.1`）只限本機。其他對外連線只有你自己設定開啟的項目（Pi 模型 provider、公司內 MCP、你開啟的瀏覽器頁面等，完整清單見下方常見問題）。公司內網、離線環境也能用。
- **模型可換**：Meowse 不綁模型供應商，讀你 Pi 既有設定（例如公司 LiteLLM）的模型清單做 deep/fast 路由；換 provider 或模型不用換助理，記憶與排程都在。
- **範本分享**：Space、Bot、排程與公司內連接器都能打包分享給同事——分享包不含認證與個人資料，匯出前自動掃描攔截密鑰，對方匯入先預覽、填自己的認證即可用。
- **結果優先**：工具步驟摺疊成一行進度，完成直接給結果；只有真正需要你決策／核准時才跳「🙋 需要你幫忙」卡。

> **誠實限制**：沒有雲端 relay，助理連線是本地直連（同區網／VPN 或彼此可達的位址），對方離線或不可達時訊息送不到；電腦關機時排程不會跑，開機後依規則補跑並提示。沒有平台推播與多裝置雲端同步（可用區網 PWA、ntfy、Telegram 等本地替代，見下方誠實標示）。

## 同事試用包（第一次用從這裡開始）

| 文件 | 給誰 | 內容 |
|---|---|---|
| [docs/pilot-quickstart.zh-TW.md](docs/pilot-quickstart.zh-TW.md) | 試用同事 | 一頁安裝說明（v0.24.14）：取得、第一次啟動、連線互加、舊版資料自動 migration、常見卡點白話排解 |
| [docs/pilot-tasks.zh-TW.md](docs/pilot-tasks.zh-TW.md) | 試用同事 | 15 分鐘任務卡：對話＋催進度、範本、排程、分享與連線互加傳話 |
| [docs/pilot-feedback.zh-TW.md](docs/pilot-feedback.zh-TW.md) | 試用同事 | 試用回饋表：可用性評分、任務卡結果與 A/B 對照量測 |
| [docs/pilot-host-guide.zh-TW.md](docs/pilot-host-guide.zh-TW.md) | 主持人 | 發放前檢查、招募話術、兩週 A/B 陪跑流程與回饋彙整 |

## 30 秒 Demo

30 秒看懂 Meowse 在做什麼（流程示意圖，示範資料）：開始聊天 → 結果優先對話 → 換 Avatar → 一鍵建專案看板 → 助理連線邀請碼 → 每日晨報排程範本。

![Meowse 30 秒 Demo 流程示意圖](docs/screenshots/v024-00-demo-flow.svg)

> 誠實標示：上圖是向量流程示意圖，不是錄影。實跑錄製的 `docs/demo.gif`／`docs/demo.mp4` 在本機（未隨文字通道上傳 GitHub）；舊版把 GIF 塞進 SVG 的 `docs/demo.svg` 在 GitHub 上會被剝除內嵌圖而空白，已不再引用。

## 截圖

> 以下為依 v0.24 實際 UI 版面與文案繪製的**向量示意圖**（示範資料，非實機截圖）：原生 SVG 在 GitHub 上直接顯示、不需下載圖片檔。實機截圖在本機 `docs/screenshots/`（PNG）。

專案看板範本（Space 範本一鍵建立，示範資料）：拖曳卡片、負責人／標籤篩選、進度一目了然

![專案看板範本](docs/screenshots/v024-01-project-board.svg)

分享與範本藝廊：6 個 Space 範本一鍵建立；分享包匯出前自動掃描攔截密鑰、匯入先預覽確認

![分享與範本](docs/screenshots/v024-02-share-templates.svg)

Bot／助理範本：晨報主編、會議祕書、專案推進者、研究助理一鍵套用，也可匯出自己的 Bot 範本給同事

![Bot 範本](docs/screenshots/v024-03-bot-templates.svg)

Feed：依你的需求在背景寫的短帖，新帖靜靜出現、不打擾聊天

![Feed](docs/screenshots/v024-04-feed.svg)

助理連線：本地直連（同區網／VPN）、無雲端 relay，分享規則預設「先問我」

![助理連線](docs/screenshots/v024-05-network.svg)

手機版 Library（底部五分頁）：Space 記帳範例，資料存在該 Space 專屬的本地資料庫

<img src="docs/screenshots/v024-06-library-mobile.svg" width="360" alt="手機版 Library">

## 功能亮點

- **對話**：SSE 串流、多泡泡分段、處理中仍可切換對話/插話（steer）/排隊（follow-up）、side chats、全文搜尋、附件與圖片、反應與引用回覆。
- **結果優先**：工具步驟摺疊成「已完成 N 個步驟」；只有真正需要你決策/核准時才跳「🙋 需要你幫忙」卡（本地權限預設放行不頻繁跳卡，設定＞權限可開回「本地危險指令核准」；背景 ask/deny 仍直接擋；分享給別人的助理一律先問）。
- **記憶與目標**：SOUL/USER/MEMORY/AGENTS + 每日筆記 + people/groups，注入 system prompt；Goals、追蹤、每日自我整理。
- **排程與主動**：晨報/巡視/週報範本、cron 與一次性排程、錯過補跑、Feed/Ideas、精巧通知（分級、合併去重、免打擾、逐類開關）。主動提醒對話（v0.24.14）：依本機聊天/記憶/追蹤/排程提醒到期、未結案與承諾事項，附一鍵選項（現在處理/稍後再提醒/結案/不要再提醒這類），每日上限與冷卻防打擾、沉默不當同意，見 [docs/proactive-reminders.zh-TW.md](docs/proactive-reminders.zh-TW.md)。
- **子代理與編排**：背景子代理平行執行、workflow 多步驟引擎、完成喚醒主對話彙整。
- **成果庫與資料**：Spaces（結構化 records/actions）、本地 SQLite 資料庫、文件產出（PDF/DOCX/XLSX/PPTX/CSV/HTML）、版本與回收桶。
- **公司內 MCP**：stdio + streamable HTTP(S)、OAuth/mTLS、allow/ask/deny 權限；刻意不做外部雲端 connectors。
- **本機瀏覽器自動化**：CDP 直連你自己的 Chrome/Edge（獨立 profile、headed 接管、密碼/結帳停下跳卡）。
- **穩定性**：supervisor watchdog 崩潰自動重啟、防殭屍、程序樹回收、寫入失敗誠實報錯、自動更新＋新版崩潰自動回退。
- **桌面常駐**：系統匣、原生通知、開機啟動、Quick chat 快捷鍵（Windows + Linux）；PWA + 區網 TLS + ntfy 手機推送。
- **助理連線（v0.19）**：Meowse Network 本地直連（同區網/VPN、邀請碼、HMAC 簽章、分享規則預設「先問我」），無雲端 relay；對話式 avatar 與動畫、全介面對齊。
- **分享與範本（v0.20）**：connector 分享包（不含認證、對方 UI 填自己的進加密憑證庫、熱載入）、6 個 Space 範本藝廊、Bot/排程範本、技能熱重載（9 個內建技能）、去敏診斷包、設定同步包；分享包匯出前掃描攔截密鑰，匯入先預覽確認、不自動安裝。

## 前置需求（兩種上手方式都要）

Meowse 本身免安裝，但它需要 **Pi Coding Agent** 當 agent 後端：

1. 安裝 Pi，確認終端機跑 `pi --version` 有輸出。
2. 在 Pi 裡設定好你的模型 provider（例如公司 LiteLLM），確認能選到模型。
3. Meowse 預設用 pattern 模糊匹配你 Pi 現有模型清單：deep = `opus 5.5`、fast/standard = `sonnet 5.5`（不發明 provider model ID；pattern 可在 Settings 改，匹配結果跑 `meowse doctor` 看）。

找不到 Pi 時不會假裝能用：UI 會紅色橫幅說明原因與修法，並進入明確標示的 DEMO 模式（echo agent）讓你先看 UI。

## 快速上手 A：clone 後從原始碼開始

需要 Rust stable（[rustup](https://rustup.rs/) 安裝）。依賴只有 `serde` + `serde_json`，其餘是 std 與 OS 內建函式庫。

```bash
git clone https://github.com/ytingchou/meowse.git
cd meowse
cargo build --release
./target/release/meowse doctor     # 先檢查 Pi / 模型路由 / 資料目錄 / 埠
./target/release/meowse            # 啟動並自動開瀏覽器
```

Windows（PowerShell / cmd）：

```powershell
git clone https://github.com/ytingchou/meowse.git
cd meowse
cargo build --release
.\target\release\meowse.exe doctor
.\target\release\meowse.exe
```

啟動後終端機會印出帶隨機 token 的本機 URL（`http://127.0.0.1:7788/` 後帶 token 參數）。主 server 預設綁 `0.0.0.0:7788`，同一區網的裝置也連得到主埠（無 token 一律拒絕），終端機會同時印出區網位址與警告；帶 token 的完整網址等同鑰匙，不要分享、不要把埠轉發到外網。只想本機用：`meowse --bind 127.0.0.1`（或設定 bindAddr／`MEOWSE_BIND`，重啟生效，`meowse doctor` 可看目前綁定）。第一次啟動會跑歡迎精靈（助理名字、個性、外觀）。

建議接著安裝 agent 工具 extension（agent 排程/記憶/MCP/瀏覽器工具都靠它；危險指令核准閘門預設關閉、本地放行，可在設定＞權限開回）：

```bash
./target/release/meowse install-extension
```

跑測試（含 fake-pi 模擬 Pi RPC，不需真 Pi）：

```bash
cargo test
```

公司離線環境注意：

- `cargo build` 需要能抓 crates.io 的 `serde`/`serde_json`，或先在有網的機器 `cargo vendor` 後帶進去；Meowse 本身執行時不連外網（尋找更新版預設關閉、也不預設連任何外部網站；要查新版先在 Settings 設定自己的私人 GitLab/Azure/manifest 來源）。
- 公司電腦只能用免安裝程式時，建議走下面的 binary 方式，不用裝 Rust。
- 模型走 Pi 的 provider 設定（例如公司 LiteLLM），Meowse 不直接連模型 API。

## 快速上手 B：下載 release binary 直接使用

不用 Rust、不用 build。maintainer 發版後，GitHub repo 的 **Releases** 頁會有三個檔案：

| 檔案 | 平台 |
|---|---|
| `meowse-windows-x86_64.exe` | Windows x86_64 |
| `meowse-linux-x86_64` | Linux x86_64 |
| `SHA256SUMS.txt` | 校驗碼 |

### Windows

1. 下載 `meowse-windows-x86_64.exe`，放到你喜歡的資料夾（免安裝，不用管理員權限）。
2. 雙擊執行。會跳出主控台視窗印出 localhost URL，並自動開瀏覽器進 UI。
3. 第一次跑歡迎精靈；若看到 DEMO 橫幅，表示還沒裝 Pi 或 Pi 不在 PATH，先照「前置需求」裝好 Pi。
4. 建議在終端機跑一次 `meowse-windows-x86_64.exe install-extension` 裝核准閘門。
5. 關閉：系統匣圖示右鍵退出，或終端機 `meowse-windows-x86_64.exe stop`。直接關主控台視窗也會結束（supervisor 會跟著停）。

SmartScreen 若跳「Windows 已保護您的電腦」（未簽章 exe 常見），點「其他資訊」→「仍要執行」。

### Linux

```bash
chmod +x meowse-linux-x86_64
./meowse-linux-x86_64 doctor   # 檢查 Pi / 模型 / 資料目錄
./meowse-linux-x86_64          # 啟動並開瀏覽器
./meowse-linux-x86_64 install-extension
```

Linux binary 是 glibc 動態連結，需要相對新的 glibc；太舊的發行版請改走快速上手 A 自行 build。

### 資料在哪、怎麼更新、怎麼移除

- 資料目錄：Linux `~/.meowse`、Windows `%APPDATA%\Meowse`（`MEOWSE_HOME` 環境變數可改）。對話、記憶、目標、排程、成果庫、資料庫都在這裡；binary 本身不存資料，換 binary 不影響資料。
- 更新：尋找更新版預設關閉，也不再預設連 GitHub。先在設定＞一般＞軟體更新設定你自己的更新來源（私人 GitLab／私人 Azure DevOps／自訂 manifest URL，認證只填環境變數或憑證庫條目名稱），再手動檢查；每日自動檢查要另外開啟。更新模式可選三檔（只通知／自動下載／自動套用重啟），或 CLI `meowse update`（下載＋SHA256 校驗＋備份替換，新版崩潰自動回退舊版）。也可以手動下載新版 binary 蓋掉舊的。設定說明見 [docs/update-source.zh-TW.md](docs/update-source.zh-TW.md)。
- 備份：`meowse export` 匯出（含記憶/目標/排程/對話/資料庫，可加密），`meowse import <路徑>` 還原。
- 移除：刪掉 binary；要連資料一起清，再刪資料目錄。開機啟動若開過，先跑 `meowse autostart off`。

## 常用 CLI

| 指令 | 說明 |
|---|---|
| `meowse [--port N] [--no-open] [--demo] [--no-supervisor]` | 啟動（預設 supervisor watchdog 崩潰自動重啟） |
| `meowse doctor` | 檢查 Pi/模型路由/資料目錄/埠/extension/supervisor |
| `meowse status [--json]` / `stop` / `restart` | 服務狀態與控制 |
| `meowse ask "問題" [--deep\|--fast]` | 一次性 prompt 到終端 |
| `meowse install-extension` | 安裝核准閘門＋agent 工具 extension 到 Pi |
| `meowse uninstall-extension` | 移除四個 meowse-*.ts（agent 每句出錯/無輸出時先移除驗證是否 extension 引起） |
| `meowse export [路徑] [--encrypt]` / `import <路徑>` | 備份匯出/還原 |
| `meowse update [--check]` | 依自己設定的私人 GitLab/Azure/manifest 來源檢查/套用新版（未設定不連線；失敗自動回退） |
| `meowse mcp list\|test\|tools\|call` | 公司內 MCP 管理 |
| `meowse browser status\|open\|extract\|screenshot\|close` | 本機瀏覽器自動化 |
| `meowse autostart on\|off\|status` | 開機自動啟動 |
| `meowse --version` | 版本 |

環境變數：`MEOWSE_HOME`（資料目錄）、`MEOWSE_PI`（pi 完整路徑）、`MEOWSE_PORT`、`MEOWSE_TOKEN`、`MEOWSE_DEMO=1`、`MEOWSE_BROWSER`（Chrome/Edge 路徑）。

## 常見問題

**啟動後是 DEMO 模式？**
找不到 Pi。確認 `pi --version` 可跑；Pi 不在 PATH 時設 `MEOWSE_PI` 指向 pi 完整路徑（Windows 常見是 `pi.cmd`），再跑 `meowse doctor` 看診斷。

**模型選不到 Opus/Sonnet？**
Meowse 讀的是 Pi 的模型清單。先在 Pi 裡確認 provider 設定與模型可用，再跑 `meowse doctor` 看 deep/fast 路由結果；pattern 可在 Settings 改成你 provider 的模型名片段。

**埠 7788 被占用 / 第二個實例開不起來？**
Meowse 有單例鎖，同資料目錄只跑一個；第二個實例會提示既有 pid/埠。要換埠用 `--port N`，要第二份資料用不同的 `MEOWSE_HOME`。

**公司電腦不能連外網，更新檢查一直失敗？**
尋找更新版預設關閉、也不預設連任何外部網站，所以不會自己一直失敗。要查新版，在設定＞一般＞軟體更新把來源指到公司內網的私人 GitLab、私人 Azure DevOps 或 manifest 位址（見 docs/update-source.zh-TW.md）；或手動下載 binary 覆蓋。

**資料會不會上傳？**
不會上傳到雲端，資料存本機資料目錄。但要分清楚：主 server 預設綁 `0.0.0.0`，同一區網連得到主埠，靠隨機 token 把關（無 token 拒絕＋失敗限流，主埠為 HTTP 明文）；拿到帶 token 網址的人就有完整存取權，不要分享、不要把 port 轉發到外網。不想區網可達，改綁 `127.0.0.1`（設定＞一般＞區網存取，或 `--bind 127.0.0.1`）。對外連線清單（其餘需你設定/開啟）：Pi provider（模型）、公司內 MCP server、本機瀏覽器開啟的頁面、更新檢查（預設關、來源自己設定）、ntfy 推送（自備 topic）、Telegram bot（自備憑證）、Meowse Network 對方助理（邀請連線後直連）、區網模式獨立 TLS listener（預設關、裝置 token，與主 server 綁定分開）。

**agent 會不會亂刪檔案？**
本地權限模型（v0.18 起）：前景本地動作預設放行、不跳核准卡（公司離線前提），核准歷史仍記錄；想要危險 bash/PowerShell/cmd 與敏感寫檔逐次核准，到設定＞權限開啟「本地危險指令核准」。背景任務的 ask/deny 不受影響（直接擋），憑證接管、workflow 人工核准點與 Network 分享永遠先問。

## Maintainer：怎麼發版（release）

發版走 GitHub Actions（`.github/workflows/build.yml`）：跑測試 → 打 tag → 建 Linux/Windows binary → 建 GitHub Release 附 binary + `SHA256SUMS.txt`，user 就照「快速上手 B」下載使用。

1. **第一次**：workflow 檔需要 repo owner 手動貼一次（GitHub App 權限限制，自動化推不了 `.github/workflows/`）：在 GitHub 網頁建 `.github/workflows/build.yml`，內容複製本機同路徑檔案。貼完之後不用再手動。
2. 之後每次發版：把版本號寫進 `.github/release-version`（例如 `v0.17.0`）並 push 到 main，workflow 會自動測試、打 tag、build、發 Release。也可以在 Actions 頁手動 Run workflow 輸入版本號，或直接 push `v*` tag。
3. 發版前確認 `Cargo.toml` 的 `version` 與 release-version 一致。

目前狀態誠實標示：workflow 已備好但尚未實際觸發過（先不 build 階段），第一次發版請盯 Actions 結果確認 Release 產物齊全。

## 文件索引

- [CONTRIBUTING.md](CONTRIBUTING.md) — 貢獻指南：開發環境、架構地圖、加功能路徑、副作用閘門、測試入口、PR 流程
- [CHANGELOG.md](CHANGELOG.md) — 使用者版更新紀錄（v0.16 → v0.24.14 重點與升級注意）
- [README.zh-TW.md](README.zh-TW.md) — 詳細文件：逐版功能紀錄、功能對照表、架構、資料目錄、誠實未驗證清單
- [docs/pilot-quickstart.zh-TW.md](docs/pilot-quickstart.zh-TW.md) — 同事試用一頁安裝說明（另有[任務卡](docs/pilot-tasks.zh-TW.md)、[回饋表](docs/pilot-feedback.zh-TW.md)、[主持人手冊](docs/pilot-host-guide.zh-TW.md)）
- [docs/parity.zh-TW.md](docs/parity.zh-TW.md) — 與 Muse 功能對照盤點
- [docs/ui-parity.zh-TW.md](docs/ui-parity.zh-TW.md) — UI/UX 對齊盤點
- [docs/mcp.zh-TW.md](docs/mcp.zh-TW.md) — 公司內 MCP 設定與權限模型
- [docs/browser.zh-TW.md](docs/browser.zh-TW.md) — 本機瀏覽器自動化
- [docs/completion-100.zh-TW.md](docs/completion-100.zh-TW.md) — 176 項完成度檢查清單
- [docs/gap-audit-fine.zh-TW.md](docs/gap-audit-fine.zh-TW.md) — 穩定性/可用性/UX 細落差盤整
- [docs/audit-performance-proactive-memory.zh-TW.md](docs/audit-performance-proactive-memory.zh-TW.md) — 效能/主動/記憶盤點
- [docs/sharing-templates.zh-TW.md](docs/sharing-templates.zh-TW.md) — 分享包與範本（connector/Space/Bot/設定同步）
- [docs/ui-review-alignment.zh-TW.md](docs/ui-review-alignment.zh-TW.md) — 全介面 review 對齊紀錄
- [docs/scenario-review.zh-TW.md](docs/scenario-review.zh-TW.md) — 六場景真實使用模擬與修復狀態

## 誠實標示

- **未實機驗證**：真 Pi 整合（開發環境以 fake-pi 驗證 RPC 協定路徑）、Windows 實機全組（匣/通知/autostart/DPAPI/winsqlite3/自我更新替換）、公司內 MCP 真連、Edge 內網登入接管、手機手勢。第一次在你的環境跑，請先 `meowse doctor` 並小步驗證。
- **雲端天花板**（本地架構必然，都有替代並明說）：電腦關機排程不跑（補跑）、無平台推播（ntfy/Telegram/PWA）、無多裝置同步（區網 PWA）、公開分享連結（匯出檔案）、Meta 帳號 connectors（刻意不做，MCP 只連公司內）。

## 安全須知

- 主 server 預設綁 `0.0.0.0` + 隨機 token：區網可達、HTTP 明文，token 是唯一門檻；不要分享帶 token 的網址、不要把 port 轉發到外網。只限本機請改綁 `127.0.0.1`（設定 bindAddr／`--bind`／`MEOWSE_BIND`，重啟生效）。區網模式（獨立 TLS listener）預設關，開啟有強警告與裝置 token；它與主 server 綁定分開，關著不代表主埠區網連不到。
- agent 能操作本機檔案與指令；本地預設放行，需要逐次核准請開設定＞權限的「本地危險指令核准」。agent 程序只拿到範圍受限短期 token（只准 agent 工具端點），拿不到主 token。
- 助理連線的共享密鑰存在加密憑證庫；舊版資料會自動遷移。
- 密鑰不要寫進記憶檔；MCP 密鑰用 `$VAR` 引用或加密憑證庫，UI 遮罩顯示。

## 授權

MIT（見 `Cargo.toml`）。
