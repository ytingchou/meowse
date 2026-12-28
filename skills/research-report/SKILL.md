---
name: research-report
description: 研究報告。當使用者要深入研究一個主題並產出報告時使用；先 meowse_web_search/meowse_web_fetch 查證附引用，再用 meowse_document_create 產出。
version: 1.0.0
---

# 研究報告

## 步驟

1. 拆研究問題與範圍；用 meowse_web_search 找一手來源、meowse_web_fetch 讀全文，關鍵事實至少兩來源交叉。
2. 結論先行，事實與判斷分開，矛盾並列說明採信理由；每項事實附來源連結與日期。
3. 用 meowse_document_create 產出 PDF/Markdown 報告進 Library；對話只給結論與路徑。

## 鐵則

- 不捏造引用、URL、數字；查不到明說查過哪些來源。
