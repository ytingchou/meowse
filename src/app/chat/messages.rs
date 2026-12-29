// Phase3 拆分：自 src/app/chat.rs 機械搬移，行為不變。
#[allow(unused_imports)]
use super::*;


impl App {

    /// 附件落盤（files/images base64 → Library uploads + prompt 附路徑）（Phase2 自 post_message 抽出，本體逐字搬移）
    pub(super) fn post_attachments(self: &Arc<Self>, body: &Value, text: &String) -> Result<(String, Vec<Value>, Vec<Value>), Response> {
        // v0.9 附件二進位正確落盤：files/images 一律 base64 解碼原 bytes
        // 存 workspace/library/uploads/（Library 可見、重開還在），訊息帶
        // attachments metadata（path/size/sha256），prompt 附絕對路徑讓
        // agent 用檔案工具讀正確內容。舊版 {name,text} 仍相容。
        const ATTACH_MAX: usize = 12 * 1024 * 1024;
        let mut prompt_text = if text.is_empty() {
            "（使用者傳了附件，請讀取後回應）".to_string()
        } else { text.clone() };
        let mut attachments_meta: Vec<Value> = Vec::new();
        let save_attachment = |name: &str, mime: &str, bytes: &[u8], kind: &str|
            -> Result<Value, String>
        {
            if bytes.is_empty() || bytes.len() > ATTACH_MAX {
                return Err(format!("附件「{}」大小不合法（需 1 byte – 12MB）", name));
            }
            let safe = crate::v09::sanitize_attachment_name(name);
            let rel = format!("workspace/library/uploads/{}-{}-{}",
                util::now_ms(), util::new_id("att"), safe);
            let path = self.home.join(&rel);
            util::atomic_write(&path, bytes)
                .map_err(|e| format!("附件落盤失敗：{}", e))?;
            Ok(json!({"name": name, "path": rel, "mimeType": mime,
                      "size": bytes.len(), "sha256": crate::v09::sha256_hex(bytes),
                      "kind": kind}))
        };
        if let Some(files) = body["files"].as_array() {
            for f in files {
                let name = f["name"].as_str().unwrap_or("attachment.bin").to_string();
                let mime = f["mimeType"].as_str().unwrap_or("application/octet-stream").to_string();
                let bytes = if let Some(data) = f["data"].as_str() {
                    match browser::base64_decode(data) {
                        Ok(b) => b,
                        Err(e) => return Err( Response::json(400, &json!({"ok":false,
                            "error": format!("附件「{}」base64 解碼失敗：{}", name, e)}))),
                    }
                } else {
                    f["text"].as_str().unwrap_or("").as_bytes().to_vec()
                };
                match save_attachment(&name, &mime, &bytes, "file") {
                    Ok(meta) => {
                        prompt_text.push_str(&format!(
                            "\n\n[附件檔案：{}（{} bytes，sha256 {}，已存 Library {}，請用檔案工具讀取正確內容）]",
                            self.home.join(meta["path"].as_str().unwrap_or("")).display(),
                            meta["size"], meta["sha256"].as_str().unwrap_or(""),
                            meta["path"].as_str().unwrap_or("")));
                        attachments_meta.push(meta);
                    }
                    Err(e) => return Err( Response::json(400, &json!({"ok":false,"error":e}))),
                }
            }
        }
        let mut images: Vec<Value> = Vec::new();
        if let Some(imgs) = body["images"].as_array() {
            for img in imgs {
                let mime = img["mimeType"].as_str().unwrap_or("image/png").to_string();
                let name = img["name"].as_str().map(|x| x.to_string()).unwrap_or_else(|| {
                    let ext = mime.split('/').nth(1).unwrap_or("png");
                    format!("image.{}", ext)
                });
                let data = img["data"].as_str().unwrap_or("");
                match browser::base64_decode(data) {
                    Ok(bytes) => match save_attachment(&name, &mime, &bytes, "image") {
                        Ok(meta) => {
                            prompt_text.push_str(&format!(
                                "\n\n[圖片附件：{}（已存 Library {}，圖片內容同時以 image block 附上；若你看不到圖片請誠實說明）]",
                                self.home.join(meta["path"].as_str().unwrap_or("")).display(),
                                meta["path"].as_str().unwrap_or("")));
                            attachments_meta.push(meta);
                        }
                        Err(e) => return Err( Response::json(400, &json!({"ok":false,"error":e}))),
                    },
                    Err(e) => return Err( Response::json(400, &json!({"ok":false,
                        "error": format!("圖片「{}」base64 解碼失敗：{}", name, e)}))),
                }
                images.push(json!({"type":"image","data":data,"mimeType":mime}));
            }
        }
        Ok((prompt_text, attachments_meta, images))
    }


    /// 記錄使用者訊息（品味訊號/回合狀態/標題/多分頁廣播）（Phase2 自 post_message 抽出，本體逐字搬移）
    pub(super) fn post_record_message(self: &Arc<Self>, chat_id: &str, body: &Value, text: &String, behavior: &String, client_msg_id: &String, attachments_meta: &Vec<Value>) -> Result<(), Response> {
        // 記錄使用者訊息（regenerate 不重複記）
        if body["regenerate"].as_bool() != Some(true) {
            let mut store = self.store.lock_recover();
            // v0.12 品味從討論學習：少寫/多寫訊號進 taste
            for (kind, topic) in crate::v12::taste_signals_from_text(&text) {
                store.db.taste.insert(0, json!({
                    "ts": util::now_ms(), "kind": kind, "title": topic, "source": "chat",
                }));
            }
            store.db.taste.truncate(100);
            if let Some(chat) = store.db.chats.iter_mut().find(|c| c.id == chat_id) {
                let prefix = match behavior.as_str() {
                    "steer" => "↪ 插話：",
                    "followUp" => "⏭ 排隊：",
                    _ => "",
                };
                chat.messages.push(Msg {
                    id: util::new_id("msg"),
                    role: "user".into(),
                    text: format!("{}{}", prefix, text),
                    steps: vec![],
                    ts: util::now_ms(),
                    model: String::new(),
                    usage: None,
                    reactions: vec![],
                    reply_to: body["replyTo"].as_str().unwrap_or("").to_string(),
                    reply_quote: body["replyQuote"].as_str().unwrap_or("")
                        .chars().take(300).collect(),
                    card: None,
                    attachments: attachments_meta.clone(),
                    client_id: client_msg_id.clone(),
                });
                chat.draft.clear();
                // v0.22 回合狀態落盤：重啟/重整都看得到這一輪還沒完成
                chat.turn_state = "running".into();
                if chat.turn_started_at == 0 { chat.turn_started_at = util::now_ms(); }
                if chat.title == "新對話" && chat.messages.len() <= 2 {
                    chat.title = text.chars().take(30).collect();
                }
                chat.updated_at = util::now_ms();
            } else {
                return Err( Response::json(404, &json!({"ok":false,"error":"找不到對話"})));
            }
            store.save();
            // v0.22 多分頁：其他分頁即時看到這則使用者訊息（tabId 排除送出者）
            if let Some(m) = store.db.chats.iter().find(|c| c.id == chat_id)
                .and_then(|c| c.messages.last()).cloned() {
                drop(store);
                self.broadcast(chat_id, json!({"type":"user-message","chatId":chat_id,
                    "message":m,"tabId":body["tabId"].as_str().unwrap_or("")}));
            }
        }
        Ok(())
    }



    pub(super) fn report_subagent_progress(&self, sid: &str, progress: &str) {
        {
            let mut store = self.store.lock_recover();
            if let Some(sa) = store.db.subagents.iter_mut().find(|x| x.id == sid) {
                if sa.status == "running" {
                    sa.progress = progress.to_string();
                }
            }
            store.save();
        }
        self.broadcast("*", json!({"type":"subagent-progress","subagentId":sid,"progress":progress}));
    }


    // ---------- v0.13 本地資料庫 + Spaces 資料層 ----------
    pub(in crate::app) fn push_system_card(&self, chat_id: &str, text: &str, card: Value) {
        if chat_id.is_empty() {
            return;
        }
        let mut store = self.store.lock_recover();
        if let Some(chat) = store.db.chats.iter_mut().find(|c| c.id == chat_id) {
            chat.messages.push(Msg {
                id: util::new_id("msg"),
                role: "system".into(),
                text: text.to_string(),
                ts: util::now_ms(),
                card: Some(card),
                ..Default::default()
            });
            chat.updated_at = util::now_ms();
        }
        store.save();
    }


    pub(super) fn session_signature(&self) -> String {
        // 簽名涵蓋所有進 system prompt / spawn env 的設定：記憶檔、技能、
        // 身分（名字/emoji/個性）、本地核准 env、時區。任一變更，進行中
        // 對話下一則訊息自動以新 prompt 重啟 session（上下文重放保留
        // 對話），不用重啟程式、不用開新對話。舊版簽名不含身分，改名
        // 後舊 session 一直用舊名字，只能重啟才生效。
        let (mem, identity) = {
            let store = self.store.lock_recover();
            let cfg = &store.db.config;
            (store.memory_signature(), format!(
                "{}|{}|{}|localApproval:{}|tz:{}:{}",
                cfg.assistant_name, cfg.assistant_emoji, cfg.personality,
                cfg.local_approval, cfg.timezone_name, cfg.timezone_offset_minutes))
        };
        format!("{}|skills:{}|identity:{}", mem, self.skills_signature(), identity)
    }

}
