---
name: document-create
description: 文件產出。當使用者要報告、簡報、試算表、Word/PDF 文件時使用；用 meowse_document_create 工具產出真檔案進 Library 並自檢，不貼文字假裝交付。
version: 1.0.0
---

# 文件產出

## 步驟

1. 先確認格式與受眾：pdf（正式報告）、docx（可編輯文件）、xlsx/csv（資料表）、pptx/html（簡報）。
2. 內容先整理成 sections（heading/paragraphs/bullets）或 tables（headers/rows）或 slides（title/bullets/notes），數字必須來自查證或使用者提供，不捏造。
3. 呼叫 meowse_document_create 產出；檢查回傳的自檢結果（存在/大小/可解析），自檢失敗就修正重產，不要假裝成功。
4. 回覆給結論摘要 + Library 路徑；長內容不要整份貼回對話。

## 鐵則

- 表格數字對齊欄位型別；金額/日期格式一致。
- 簡報一頁一個重點，bullets 不超過 6 條。
