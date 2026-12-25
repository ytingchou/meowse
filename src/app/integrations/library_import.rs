// Phase3 拆分：自 src/app/integrations.rs 機械搬移，行為不變。
#[allow(unused_imports)]
use super::*;


// ============================ v0.12 收尾版 ============================

impl App {

    pub(super) fn library_usage(&self) -> Value {
        fn dir_size(path: &std::path::Path) -> (u64, u64) {
            let mut total = 0u64;
            let mut count = 0u64;
            if let Ok(entries) = effects::read_dir(path) {
                for entry in entries.flatten() {
                    let p = entry.path();
                    if p.is_dir() {
                        let (s, c) = dir_size(&p);
                        total += s;
                        count += c;
                    } else if let Ok(meta) = entry.metadata() {
                        total += meta.len();
                        count += 1;
                    }
                }
            }
            (total, count)
        }
        let mut sections = Vec::new();
        let mut grand = 0u64;
        for (name, rel) in [
            ("Library", "workspace/library"),
            ("Spaces", "workspace/spaces"),
            ("Uploads", "workspace/uploads"),
            ("回收桶", "workspace/.trash"),
            ("記憶", "memory"),
        ] {
            let (size, count) = dir_size(&self.home.join(rel));
            grand += size;
            sections.push(json!({"name": name, "path": rel, "bytes": size, "files": count}));
        }
        json!({"ok": true, "sections": sections, "totalBytes": grand})
    }


    pub(super) fn library_preview(&self, rel: &str) -> Result<Value, String> {
        // v0.17.1：spaces/uploads 內的 CSV/PDF 也可預覽（原只限 library）
        if !(rel.starts_with("workspace/library/")
            || rel.starts_with("workspace/spaces/")
            || rel.starts_with("workspace/uploads/"))
            || rel.contains("..")
        {
            return Err("只能預覽 Library 內檔案".into());
        }
        let path = self.home.join(rel);
        let lower = rel.to_lowercase();
        if lower.ends_with(".csv") {
            let text = effects::read_string(&path).map_err(|e| e.to_string())?;
            let rows = crate::v12::parse_csv_preview(&text, 100);
            return Ok(json!({"ok": true, "kind": "csv", "rows": rows,
                "message": format!("CSV 預覽前 {} 列", rows.len())}));
        }
        if lower.ends_with(".pdf") {
            let bytes = effects::read_bytes(&path).map_err(|e| e.to_string())?;
            if !bytes.starts_with(b"%PDF") {
                return Err("檔案不是合法 PDF".into());
            }
            // 內嵌預覽：base64 data 供前端 iframe/object 顯示
            if bytes.len() > 8 * 1024 * 1024 {
                return Ok(json!({"ok": true, "kind": "pdf", "tooLarge": true,
                    "bytes": bytes.len(), "message": "PDF 超過 8MB，請下載開啟"}));
            }
            return Ok(json!({"ok": true, "kind": "pdf", "bytes": bytes.len(),
                "dataUrl": format!("data:application/pdf;base64,{}",
                    browser::base64_encode(&bytes))}));
        }
        if lower.ends_with(".md") || lower.ends_with(".txt") || lower.ends_with(".json") {
            let text = effects::read_string(&path).map_err(|e| e.to_string())?;
            return Ok(json!({"ok": true, "kind": "text",
                "text": text.chars().take(20000).collect::<String>()}));
        }
        Err("此格式不支援內嵌預覽（支援 csv/pdf/md/txt/json），請下載開啟".into())
    }


    pub(super) fn library_unzip(&self, rel: &str) -> Result<Value, String> {
        if !rel.starts_with("workspace/library/") || rel.contains("..") {
            return Err("只能解包 Library 內 ZIP".into());
        }
        let data = effects::read_bytes(self.home.join(rel)).map_err(|e| e.to_string())?;
        let stem = std::path::Path::new(rel).file_stem().map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "unzipped".into());
        let dest_rel = format!("workspace/library/unzipped/{}-{}", util::now_ms(), slugify(&stem));
        let written = crate::v12::zip_extract(&data, &self.home.join(&dest_rel))?;
        Ok(json!({"ok": true, "dest": dest_rel, "files": written,
            "message": format!("已解包 {} 個檔案到 {}", written.len(), dest_rel)}))
    }


    pub(super) fn import_chat_zip(&self, body: &Value) -> Result<Value, String> {
        let data_b64 = body["data"].as_str().unwrap_or("");
        if data_b64.is_empty() {
            return Err("需要 ZIP 檔案內容（base64 data）".into());
        }
        let data = browser::base64_decode(data_b64).map_err(|e| format!("base64 解碼失敗：{}", e))?;
        if data.len() > 64 * 1024 * 1024 {
            return Err("ZIP 超過 64MB 上限".into());
        }
        let chats = crate::v12::parse_chat_export_zip(&data)?;
        let extract_memory = body["extractMemory"].as_bool() != Some(false);
        let mut imported = 0usize;
        let mut total_msgs = 0usize;
        let mut memory_text = String::new();
        {
            let mut store = self.store.lock_recover();
            for chat in &chats {
                let messages: Vec<Msg> = chat.messages.iter().map(|(role, text, ts)| Msg {
                    id: util::new_id("msg"), role: role.clone(), text: text.clone(),
                    ts: if *ts > 0 { *ts } else { util::now_ms() },
                    ..Default::default()
                }).collect();
                total_msgs += messages.len();
                if extract_memory {
                    for (role, text, _) in &chat.messages {
                        if role == "user" && memory_text.len() < 20000 {
                            memory_text.push_str(text);
                            memory_text.push('\n');
                        }
                    }
                }
                store.db.chats.push(Chat {
                    id: util::new_id("chat"),
                    title: format!("[{}] {}", chat.source, chat.title),
                    archived: true,
                    created_at: util::now_ms(),
                    updated_at: util::now_ms(),
                    messages,
                    ..Default::default()
                });
                imported += 1;
            }
            store.log_activity("import", &format!("匯入聊天匯出 {} 個對話、{} 則訊息", imported, total_msgs));
            store.save();
        }
        // 記憶萃取走既有 import_memory_extract 路徑（背景）
        let mut memory_note = String::new();
        if extract_memory && !memory_text.trim().is_empty() {
            match self.import_memory_extract(&memory_text, "chat-export-zip") {
                Ok(v) => memory_note = v["message"].as_str().unwrap_or("").to_string(),
                Err(e) => memory_note = format!("記憶萃取未完成：{}", e),
            }
        }
        Ok(json!({"ok": true, "chats": imported, "messages": total_msgs,
            "message": format!("已匯入 {} 個對話（封存狀態）、{} 則訊息。{}", imported, total_msgs, memory_note)}))
    }

}
