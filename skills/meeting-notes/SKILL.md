---
name: meeting-notes
description: 會議記錄。當使用者貼會議逐字稿/筆記要整理時使用；產出決策、行動項（負責人/期限）、未決問題，並可建 tracking 追蹤。
version: 1.0.0
---

# 會議記錄

## 步驟

1. 從逐字稿/筆記萃取：決策（已拍板）、行動項（誰做什麼、何時前）、未決問題、風險。
2. 行動項有期限就用 tracking_create 建追蹤；長期方向用 goal_log 記進目標。
3. 產出結構化記錄（meowse_card_list 或 meowse_document_create），不要只貼流水帳。

## 鐵則

- 沒講明的負責人/期限標「未定」，不要自己指派。
- 原話與推論分開；決策要能回溯到發言。
