//! v0.24.12 Network 自動處理等級：不是什麼都要本人確認。
//!
//! 每條連線一個等級（rule，預設 ask）：
//! - `ask` 每次都問我：送出/分享先跳確認卡；對方訊息只進對話與收件匣。
//! - `coordination` 協調類自動、分享先問：協調/提問/待辦自動回覆與
//!   建立追蹤；分享包與請求類仍先問。
//! - `auto` 規則內全自動（舊值 `work` 視同此級）：已授權範圍
//!   （autoScope.topics 主題、autoScope.shareKinds 分享種類）內自動
//!   回覆/放行；超出範圍先問。
//! 敏感事項（憑證、財務、個資、對外承諾、刪除/不可逆）不論等級一律
//! 先問本人；自動處理的每件事寫進連線 autoLog 可查，待辦可撤銷。
#[allow(unused_imports)]
use crate::app::*;

/// 正規化等級：舊值 work = 規則內全自動。
pub(crate) fn auto_level(rule: &str) -> &'static str {
    match rule {
        "coordination" => "coordination",
        "auto" | "work" => "auto",
        _ => "ask",
    }
}

/// 敏感分類：命中回 Some(白話類別)。保守攔截、寧可多問一次。
pub(crate) fn sensitive_category(text: &str) -> Option<&'static str> {
    let t = text.to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| t.contains(w));
    if has(&[
        "密碼",
        "驗證碼",
        "password",
        "api key",
        "apikey",
        "token",
        "私鑰",
        "private key",
        "帳號密碼",
        "otp",
        "憑證內容",
    ]) {
        Some("帳號密碼/憑證")
    } else if has(&[
        "匯款",
        "轉帳",
        "付款",
        "銀行帳戶",
        "信用卡",
        "薪資",
        "薪水",
        "貸款",
        "投資下單",
        "買股票",
        "賣股票",
    ]) {
        Some("財務")
    } else if has(&[
        "身分證",
        "護照號",
        "病歷",
        "健康檢查",
        "住家地址",
        "家庭住址",
        "出生年月日",
    ]) {
        Some("個人敏感資訊")
    } else if has(&[
        "刪除全部",
        "清空",
        "格式化",
        "永久刪除",
        "不可逆",
        "刪掉所有",
        "drop table",
    ]) {
        Some("刪除/不可逆操作")
    } else if has(&[
        "保證",
        "承諾",
        "簽約",
        "簽名",
        "答應對方",
        "對外公布",
        "公開發布",
    ]) {
        Some("對外承諾")
    } else {
        None
    }
}

fn scope_topics(conn: &Value) -> Vec<String> {
    conn["autoScope"]["topics"]
        .as_str()
        .unwrap_or("")
        .split([',', '，', '、', '\n'])
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

fn scope_share_kinds(conn: &Value) -> Vec<String> {
    match conn["autoScope"]["shareKinds"].as_array() {
        Some(a) => a
            .iter()
            .filter_map(|v| v.as_str().map(|s| s.to_string()))
            .collect(),
        // 未設定時預設授權低風險範本類；connector（含認證引用）永遠要明示授權
        None => vec![
            "space".into(),
            "bot-template".into(),
            "schedule-template".into(),
        ],
    }
}

pub(crate) fn in_scope_pub(conn: &Value, text: &str) -> bool {
    in_scope(conn, text)
}

fn in_scope(conn: &Value, text: &str) -> bool {
    let topics = scope_topics(conn);
    topics.is_empty() || topics.iter().any(|t| text.contains(t.as_str()))
}

/// 送出閘門：Ok(()) 可直接送；Err(原因) 需本人確認（approved=true 已確認）。
/// kind=share-package 時 text 為分享包 JSON，依 package kind 判授權。
pub(crate) fn send_gate(
    conn: &Value,
    kind: &str,
    text: &str,
    approved: bool,
) -> Result<(), String> {
    if approved {
        return Ok(());
    }
    if let Some(cat) = sensitive_category(text) {
        return Err(format!(
            "這件涉及{}，不論自動等級都要先問本人確認後才能送出",
            cat
        ));
    }
    match auto_level(conn["rule"].as_str().unwrap_or("ask")) {
        "ask" => Err("分享規則為先問我：請主人確認要分享的內容後再送出".into()),
        "coordination" => {
            if matches!(
                kind,
                "coordination" | "question" | "todo" | "message" | "auto-reply"
            ) {
                Ok(())
            } else {
                Err("目前等級是「協調類自動、分享先問」：分享包/請求類要先問本人確認".into())
            }
        }
        _ => {
            if kind == "share-package" {
                let pkg_kind = serde_json::from_str::<Value>(text)
                    .ok()
                    .and_then(|v| {
                        let pkg = if v["package"].is_object() {
                            v["package"].clone()
                        } else {
                            v
                        };
                        pkg["kind"].as_str().map(|s| s.to_string())
                    })
                    .unwrap_or_default();
                let short = pkg_kind.trim_start_matches("meowse-").to_string();
                if scope_share_kinds(conn)
                    .iter()
                    .any(|k| k == &short || k == &pkg_kind)
                {
                    Ok(())
                } else {
                    Err(format!(
                        "分享種類「{}」不在已授權範圍內，要先問本人確認（可在設定＞連線調整授權種類）",
                        if short.is_empty() { "未知" } else { &short }))
                }
            } else if in_scope(conn, text) {
                Ok(())
            } else {
                Err("這件超出已授權的主題範圍，要先問本人確認".into())
            }
        }
    }
}

impl App {
    pub(crate) fn auto_log(&self, conn_id: &str, entry: Value) {
        let mut store = self.store.lock_recover();
        if let Some(c) = store
            .db
            .connections
            .iter_mut()
            .find(|c| c["id"].as_str() == Some(conn_id))
        {
            let mut log = c["autoLog"].as_array().cloned().unwrap_or_default();
            log.push(entry);
            if log.len() > 100 {
                log.drain(..log.len() - 100);
            }
            c["autoLog"] = json!(log);
        }
        store.save();
    }

    /// 對方訊息落地後的自動處理：依等級決定自動回覆/建立待辦/先問本人。
    /// 回傳給對方的 note（誠實標示是否自動處理）。auto-reply 本身不觸發，
    /// 避免兩邊 bot 互相自動回覆無限循環；每小時自動回覆上限 20 則。
    pub(crate) fn network_auto_handle(&self, conn: &Value, kind: &str, text: &str) -> String {
        let conn_id = conn["id"].as_str().unwrap_or("").to_string();
        let level = auto_level(conn["rule"].as_str().unwrap_or("ask"));
        if kind == "collab-turn" {
            return self.collab_handle_turn(conn, text);
        }
        if kind == "pr-review-request" {
            return self.pr_request_received(conn, text);
        }
        if kind == "pr-review-status" {
            return self.pr_status_received(text);
        }
        if kind == "pr-review-remind" {
            return self.pr_remind_received(conn, text);
        }
        if kind == "pr-evidence" {
            return self.pr_evidence_opinion(conn, text);
        }
        if kind == "auto-reply" {
            self.pr_opinion_received(text);
            return String::new();
        }
        if kind == "share-package" {
            return String::new();
        }
        if level == "ask" {
            return "分享規則為先問我：已送達，等主人確認後回覆".into();
        }
        let owner = conn["ownerName"].as_str().unwrap_or("對方");
        // 敏感事項：不自動處理、不洩漏資訊，只回「需要主人確認」並留紀錄
        if let Some(cat) = sensitive_category(text) {
            self.auto_log(
                &conn_id,
                json!({"id": util::new_id("autolog"),
                "ts": util::now_ms(), "direction": "in", "kind": kind,
                "action": "blocked-sensitive",
                "detail": format!("涉及{}，已攔下等本人確認（未自動回覆內容）", cat)}),
            );
            let _ = self.network_send(
                &conn_id,
                "auto-reply",
                "已收到。這件涉及需要主人親自確認的事項，我已轉交主人，確認後再回覆你。",
                "",
            );
            return format!("涉及{}，已攔下等本人確認", cat);
        }
        if level == "auto" && !in_scope(conn, text) {
            self.auto_log(
                &conn_id,
                json!({"id": util::new_id("autolog"),
                "ts": util::now_ms(), "direction": "in", "kind": kind,
                "action": "blocked-out-of-scope",
                "detail": "超出已授權主題範圍，已轉交本人確認"}),
            );
            let _ = self.network_send(
                &conn_id,
                "auto-reply",
                "已收到。這件超出我目前被授權自動處理的範圍，已轉交主人確認後回覆。",
                "",
            );
            return "超出已授權範圍，已轉交本人確認".into();
        }
        // 每小時自動回覆上限（防迴圈/灌爆）
        let hour_ago = util::now_ms() - 3_600_000;
        let recent_auto = conn["autoLog"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter(|e| {
                        e["action"].as_str() == Some("auto-replied")
                            && e["ts"].as_i64().unwrap_or(0) > hour_ago
                    })
                    .count()
            })
            .unwrap_or(0);
        if recent_auto >= 20 {
            return "自動回覆已達每小時上限，已轉交主人".into();
        }
        // 提醒轉達：自動等級下建立追蹤提醒主人，不只口頭答應
        if kind == "relay" {
            let tracking_id = util::new_id("track");
            {
                let mut store = self.store.lock_recover();
                store.db.tracking.push(crate::store::Tracking {
                    id: tracking_id.clone(),
                    title: format!("提醒：{}", text.chars().take(60).collect::<String>()),
                    detail: format!("來自 {} 的助理轉達", owner),
                    status: "active".into(),
                    created_at: util::now_ms(),
                    ..Default::default()
                });
                store.save();
            }
            self.auto_log(
                &conn_id,
                json!({"id": util::new_id("autolog"),
                "ts": util::now_ms(), "direction": "in", "kind": kind,
                "action": "auto-created-tracking", "trackingId": tracking_id,
                "detail": "已自動建立提醒追蹤（可撤銷）"}),
            );
        }
        let reply = self.compose_auto_reply(conn, kind, text);
        match self.network_send(&conn_id, "auto-reply", &reply, "") {
            Ok(_) => {
                self.auto_log(
                    &conn_id,
                    json!({"id": util::new_id("autolog"),
                    "ts": util::now_ms(), "direction": "in", "kind": kind,
                    "action": "auto-replied",
                    "detail": format!("已自動回覆{}的助理：{}", owner,
                        reply.chars().take(120).collect::<String>())}),
                );
                "已依自動處理規則回覆".into()
            }
            Err(e) => format!("自動回覆送出失敗（{}），已留紀錄等主人處理", e),
        }
    }

    /// 組自動回覆：只用已授權的本機資料（追蹤/排程/目標標題與狀態），
    /// 查不到就誠實說已記錄轉交，不捏造、不洩漏未授權資訊。
    fn compose_auto_reply(&self, _conn: &Value, kind: &str, text: &str) -> String {
        let assistant = {
            let store = self.store.lock_recover();
            store.db.config.assistant_name.clone()
        };
        let name = if assistant.trim().is_empty() {
            "喵斯"
        } else {
            assistant.trim()
        };
        if kind == "todo" {
            return format!("（{}自動回覆）已收到並建立追蹤事項：「{}」。主人可在設定＞連線的自動處理紀錄查看或撤銷。",
                name, text.chars().take(60).collect::<String>());
        }
        // 關鍵字比對追蹤/目標（標題含對方訊息中的詞）
        let store = self.store.lock_recover();
        let mut hits: Vec<String> = Vec::new();
        for t in &store.db.tracking {
            if t.title.chars().count() >= 2
                && (text.contains(&t.title)
                    || t.title
                        .split_whitespace()
                        .any(|w| w.chars().count() >= 2 && text.contains(w)))
            {
                hits.push(format!("追蹤「{}」目前狀態：{}", t.title, t.status));
            }
        }
        for g in &store.db.goals {
            if g.title.chars().count() >= 2 && text.contains(&g.title) {
                hits.push(format!("目標「{}」進行中", g.title));
            }
        }
        drop(store);
        if hits.is_empty() {
            format!("（{}自動回覆）已收到你的{}並記錄下來。這件在主人授權我自動處理的範圍內；目前我這邊沒有可直接提供的進度資訊，主人看到後會再補充。",
                name, match kind { "question" => "提問", "coordination" => "協調事項",
                    "request" => "請求", _ => "訊息" })
        } else {
            format!(
                "（{}自動回覆）已收到。依主人授權範圍回報進度：{}。",
                name,
                hits.join("；")
            )
        }
    }

    /// 撤銷一筆自動處理（目前支援撤銷自動建立的待辦追蹤）。
    pub(crate) fn network_auto_undo(&self, conn_id: &str, log_id: &str) -> Result<Value, String> {
        let mut store = self.store.lock_recover();
        let conn = store
            .db
            .connections
            .iter_mut()
            .find(|c| c["id"].as_str() == Some(conn_id))
            .ok_or("找不到連線")?;
        let mut log = conn["autoLog"].as_array().cloned().unwrap_or_default();
        let entry = log
            .iter_mut()
            .find(|e| e["id"].as_str() == Some(log_id))
            .ok_or("找不到這筆自動處理紀錄")?;
        if entry["undone"].as_bool() == Some(true) {
            return Err("這筆已經撤銷過了".into());
        }
        let tracking_id = entry["trackingId"].as_str().unwrap_or("").to_string();
        if tracking_id.is_empty() {
            return Err("這筆是已送出的回覆，無法收回；可調整自動處理等級避免下次自動送出".into());
        }
        entry["undone"] = json!(true);
        conn["autoLog"] = json!(log);
        let before = store.db.tracking.len();
        store.db.tracking.retain(|t| t.id != tracking_id);
        store.save();
        Ok(
            json!({"ok": true, "removed": before > store.db.tracking.len(),
                  "message": "已撤銷自動建立的追蹤事項"}),
        )
    }
}
