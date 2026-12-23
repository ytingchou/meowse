# 六場景真實使用模擬與修復狀態（v0.20.1）

2026-12-23 五路掃描（安全/場景/UI/文件/效能）後，以六個真實使用場景逐步模擬，
記錄卡點與 v0.20.1 修復狀態。狀態分三級：✅ 已修並有測試、🟡 已修未實機驗證、🔴 殘項（見文末）。

## 場景一：同事分享 connector 給我（Network 待匯入）

步驟：對方邀請連線 → 我接受 → 對方分享 connector 包 → 設定＞分享與範本出現待匯入 →
預覽 → 填自己的認證 → 匯入 → 到連接器分頁啟用。

卡點（修前）：待匯入列表 kind/名稱空白、按預覽匯入無反應（package:null 死按鈕）；
匯入後待匯入不刪除；connector 匯入先覆寫 vault 才查同名、權限硬寫 allow、預設啟用。

修復：✅ 接收端 robust 解析（wrapper/package 本體）、落盤含 kind/名稱、寫入失敗誠實回報；
列表顯示 kind/名稱；預覽失敗 toast；匯入成功自動刪待匯入；connector 先全驗證再寫 vault、
權限預設 ask、包內 allow 降 ask、預設停用（UI 提示確認後啟用）。
雙實例 E2E（tests/v201.rs network_share_pending_e2e_and_replay）驗證全程，
含重放 nonce 拒絕、竄改 kind 簽章失敗、hello 欄位驗證。
另發現並修復：connections 未進 journal、重啟會遺失連線（已補 diff/apply）。

## 場景二：新同事第一次打開 Meowse（onboarding → 範本）

步驟：歡迎精靈設名字/個性 → 想找現成範本開始 → 首頁找入口 → 建立 Space/Bot/排程範本。

卡點（修前）：onboarding 無範本步；首頁無範本入口；排程範本重複套用直接報錯；
排程時間只能手寫 cron；壞 skill 看不出來。

修復：🟡 onboarding 加可略過範本步（略過/看藝廊）；首頁加「從範本開始」卡；
排程範本同名自動後綴（✅ 測試）；排程簡易時間編輯（每天/平日/每週＋時間，進階 cron 保留，
新增表單與排程選單都有）；壞 skill 標停用＋錯誤徽章（後端 error 欄位＋UI pill）。

## 場景三：日常對話（串流、草稿、搜尋、手機）

步驟：開對話打字（草稿 autosave）→ 串流回覆中切換對話 → 全域搜尋找舊檔案 →
記憶搜尋 → 手機 Library 找檔案。

卡點（修前）：SSE 全域事件只送 chat=\* 訂閱者，對話畫面收不到；draft autosave 觸發
整段對話 upsert/快照（大對話寫入放大）；全域搜尋不含 Library 路徑；記憶搜尋索引
建立中無提示；手機 Library 工具列橫捲、對話列表不能 Enter 開啟。

修復：✅ SSE 路由改 chat_id=="\*"||cid=="\*"||cid==chat_id，有界佇列 try_send 斷慢訂閱，
token 輪替只送本機；draft 改 drafts.json sidecar（實測：2.1MB 對話 autosave 只寫 21B，
journal/快照零寫入；一般 save 對照重寫 2.1MB 快照）；compaction 門檻相對化；
🟡 全域搜尋納入 Library 路徑、記憶搜尋 indexing 提示、手機工具列兩列、
對話列表 Enter/Space 開啟、modal focus trap、更多 sheet 關閉鈕。

## 場景四：匯入 Bot 範本與設定同步（分享包安全）

步驟：收到 Bot 包 → 預覽 → 決定是否套用人設 → 匯入；收到設定同步包 → 逐段勾選匯入。

卡點（修前）：Bot 匯入按取消仍匯入技能/排程；排程匯入預設啟用會自己跑；
avatar 未驗證；設定段名不一致（models/locale/permissions vs browser/model）匯入靜默失效；
Space 匯出超過 1000 筆靜默截斷。

修復：✅ Bot 三選一（取消真取消/只匯入/匯入並套人設）、排程預設停用、avatar 先驗證
整包拒絕；設定段名統一 canonical＋舊名相容、往返測試；Space 匯出截斷/失敗/無 manifest
明確警告（package 與 response 都帶 warnings）。

## 場景五：開啟 Space 與檔案管理（安全邊界）

步驟：Library 開啟 Space HTML → 預覽 iframe → 刪檔進回收桶 → 還原（同名已存在）→
永久刪除；agent/腳本嘗試讀 data.json、路徑穿越。

卡點（修前）：window.open 同源 HTML 帶主 token、無 CSP，Space 腳本可竊 token；
safe_path 不擋 C:/、UNC、symlink；memory/file 未限目錄；trash purge ../ 可刪任意檔；
restore 靜默覆寫。

修復：✅ HTML/SVG 回 CSP sandbox＋nosniff；開啟/預覽走 5 分鐘受限連結（只准該檔）；
safe_path canonicalize＋拒磁碟前綴/UNC/symlink 逃逸；memory/file 限記憶目錄；
purge 只刪清單內 .trash 檔；restore 覆寫回 409、UI 跳確認才覆寫（✅ 測試）。

## 場景六：公司離線環境長期運行（穩定性與權限）

步驟：Windows 公司機免安裝啟動 → agent 跑工具 → 資料檔損壞/斷電 → 重啟恢復 →
查文件確認權限行為。

卡點（修前）：Windows token 退回時間 XOR pid 可預測；agent env 含主 token 可繞閘門；
data.json 損壞被空資料覆寫；文件宣稱 ask 跳卡但預設本地放行（假宣稱）；
Network 簽章不涵蓋 kind/from、可重放；hello 無限流/欄位驗證。

修復：✅ token 走 BCryptGenRandom（v11::random_hex）、失敗拒絕啟動不退弱亂數；
agent 改範圍受限短期 token（12 小時、只准工具閘門端點，誠實限制：agent 仍可呼叫
閘門端點本身，但不能讀對話/設定/憑證庫、不能 reset）；data.json 損壞備份原檔＋唯讀
保護、絕不覆寫；文件同步 v0.18 本地權限模型（前景預設放行、開關可開回、
背景 ask/deny 不變）；Network 簽章 v2 涵蓋 kind/from/ts/nonce/text、nonce 已用集合、
per-peer 速率、hello 限流＋欄位驗證（舊版 peer 簽章不相容，需雙方更新）。

## 殘項（P2，未假裝完成）

- Network 共享密鑰仍明文存 data.json（未移加密憑證庫：vault 未解鎖時 network 需可用）；
  文件與 UI 已誠實標示，保護資料目錄權限。
- agent 短期 token 仍可呼叫工具閘門端點（本職所需）；主 token 輪替不撤銷已發 agent token，
  12 小時到期。
- Windows 實機（BCryptGenRandom、匣/通知/autostart）、真 Pi、公司 MCP、手機觸控未實機驗證。
- 簽章 v2 與舊版 peer 不相容：雙方都要更新到 v0.20.1 才能互通。
- 設定匯入 UI 尚不能逐區段勾選（後端已支援 sections）；Network 分享包上限約 600KB。
