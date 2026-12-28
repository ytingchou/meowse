# 長對話捲動跟隨（v0.24.7）

使用者回報：長對話往上捲後沒有方式快速跳到最新；送出後 AI 持續回覆時，
也沒有方式跳到最新或跟著自動捲。本版對齊 Muse 的處理方式補齊。

## 行為規格

| 情境 | 行為 |
|---|---|
| 上捲離開底部 | 距底超過 240px 時，訊息區下方置中出現「↓ 回到最新」浮動按鈕（在捲動區外 absolute 定位，不擋 composer、不擋訊息操作，手機可用）；小幅上捲不閃爍出現。回到底部後消失 |
| 點按鈕 | 近距離（≤1.5 個畫面高）平滑捲到底，遠距離直接跳（長對話不長距離平滑捲）；系統設定減少動態（prefers-reduced-motion）時直接跳。跳完恢復跟隨、清新訊息提示；桌機點完焦點回輸入框，手機不開鍵盤 |
| 送出訊息 | 自動捲到最新並恢復跟隨（原本上捲看舊訊息也一樣） |
| AI 串流回覆 | 跟隨中跟著捲到最新回應（串流繪製已 rAF 節流，跟隨同步捲到底避免抖動）；完成訊息、核准卡、錯誤卡、其他分頁訊息同樣分流 |
| 串流中上捲 | 滾輪上捲、觸控下拉、PageUp／Home／↑、拖捲軸都立即暫停跟隨：串流繼續、畫面停住、不搶捲動。平滑跳底進行中接管會停在原地 |
| 未跟隨時新內容 | 按鈕提示「↓ 新回覆」（串流中）或「↓ N 則新訊息」（完成訊息計數），點了跳最新並恢復跟隨；停止串流清「新回覆」提示 |
| 自己捲回底部 | 距底 80px 內且方向向下（或靜止）自動恢復跟隨、清提示；向上捲動途中不誤判已回底部 |
| 程式化捲動 | 跟隨捲動、切換對話還原、載入更早訊息的位置調整都有守衛，不誤判為使用者上捲 |
| 自動跟隨開關 | 設定＞一般＞外觀「自動跟隨最新訊息」，預設開、持久化於 `config.autoScrollFollow`（舊資料缺欄位補開；設定同步包 appearance 段一併帶）。關閉後送出／串流不自動捲，但按鈕與新訊息提示仍在、手動跳仍可用 |
| 切換對話／重新整理 | 維持 conversation-continuity 設計：上次不在底部就還原舊位置並暫停跟隨（按鈕提示回最新），貼底或無紀錄回最新並跟隨；捲動位置新增落 localStorage，重新整理也還原（原本只在記憶體）。未讀分隔線行為不變 |
| 版面變化 | 視窗／輸入框高度變化（ResizeObserver）、圖片載入增高時，跟隨中保持貼底；未跟隨只重算按鈕，版面變化後已在底部附近則恢復跟隨 |

## 實作位置

- 純邏輯狀態機 `makeScrollFollow`：`assets/js/04-chat.js` 的
  `/*scroll-follow-start*/`…`/*scroll-follow-end*/` 區段（無 DOM 依賴，
  環境以 `dist/viewport/auto/toBottom/paint` 注入）。
- DOM 接線：同檔區段外（wheel/touch/鍵盤/捲軸偵測、按鈕 paint 簽名
  去重、程式化捲動守衛 `progScrollUntil`）；捲動副作用走
  `assets/js/01-effects.js` fx 閘門（`fxScrollToBottom`/`fxScrollTop`/
  `fxObserveResize`）。
- 按鈕定位：`assets/shell/body.html` 的 `#messagesWrap`（relative）+
  `#jumpBottom`（absolute），樣式在 `assets/app-base.css`。
- 送出路徑：`assets/js/05-composer.js` `sendText` 先 `scrollFollowSend()`；
  串流：`04-chat.js` `paintStreamNow` 後 `scrollFollowContent("stream")`；
  完成／新訊息：`scrollFollowContent("message")`。
- 設定：`src/store/model.rs` `Config.auto_scroll_follow`（預設 true）、
  `src/app/api_settings.rs` GET/PUT `autoScrollFollow`、設定同步包
  appearance 段（`src/v20/connector_apply_diag.rs` 匯出、
  `src/app/settings/diagnostic_v20.rs` 匯入）、設定頁
  `assets/js/11-settings-general.js`。

## 效能

- 串流繪製維持既有 rAF 節流；跟隨捲動在同一 frame 同步完成，不加
  額外 layout 讀取（`scrollHeight` 讀取與既有實作相同）。
- 捲動事件只做方向/距離計算與按鈕 paint 簽名比對，無變化不寫 DOM；
  長對話分頁渲染（預設 60 則、往上捲載入更早）不變，數千則不退化。

## 驗證（誠實標示）

- `tests/v247_scroll_follow.rs`（fast 閘門）：狀態機抽出用 node 真跑
  9 情境（上捲出現按鈕／送出跟隨／串流跟隨／上捲暫停／回底部恢復／
  新訊息計數／開關關閉／切換還原／停止清提示；無 node 時跳過並明示）、
  DOM 接線原始碼守衛、設定開關真 App API 預設與重開持久化。
- 未實機目視驗證：真瀏覽器捲動手感、手機觸控下拉、Windows 真機、
  平滑捲動與捲軸拖曳的實際體感。邏輯與接線有自動檢查，手感待驗。
