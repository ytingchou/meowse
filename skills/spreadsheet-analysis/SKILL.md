---
name: spreadsheet-analysis
description: 試算表分析。當使用者給 CSV/表格資料要分析時使用；先看欄位與資料品質，計算彙總/趨勢，用 meowse_document_create 產出 xlsx 與結論。
version: 1.0.0
---

# 試算表分析

## 步驟

1. 先確認欄位、列數、缺值與異常值；資料品質問題先報告再分析。
2. 彙總（合計/平均/分組）、趨勢、異常點；計算過程可重現，公式寫明。
3. 用 meowse_document_create 產出 xlsx（含原始整理表 + 彙總表）進 Library；對話給結論與關鍵數字。

## 鐵則

- 不默默刪資料；排除的列要說明理由與數量。
- 數字四捨五入規則一致，百分比註明分母。
