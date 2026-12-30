//! v0.24.12 雙助理自主協作：授權範圍內自己談完並執行，重要決策
//! 才跳選項給主人。結構化提案協定（kind=collab-turn，JSON payload）：
//! 發起方給主題/目標/選項，對方依本機資料（追蹤衝突、進度）接受、
//! 反提案或升級主人；輪次/成本/每日上限、重複內容偵測、逾時、
//! 任一主人可喊停。結果與過程都留紀錄（結果優先、過程摺疊呈現）。
//! 誠實邊界：決策引擎是規則＋本機資料，不是自由 LLM 對話；
//! 承諾/費用/敏感/不可逆/超範圍一律升級主人，不因等級放行。
use super::auto::{auto_level, sensitive_category};
#[allow(unused_imports)]
use crate::app::*;

fn collab_cost(text: &str) -> i64 {
    1 + (text.chars().count() as i64) / 200
}

fn sessions_of(conn: &Value) -> Vec<Value> {
    conn["collabSessions"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

impl App {
    fn collab_save_session(&self, conn_id: &str, session: Value) {
        let mut store = self.store.lock_recover();
        if let Some(c) = store
            .db
            .connections
            .iter_mut()
            .find(|c| c["id"].as_str() == Some(conn_id))
        {
            let mut list = sessions_of(c);
            if let Some(s) = list.iter_mut().find(|s| s["id"] == session["id"]) {
                *s = session;
            } else {
                list.push(session);
            }
            if list.len() > 20 {
                list.drain(..list.len() - 20);
            }
            c["collabSessions"] = json!(list);
        }
        store.save();
    }

    pub(crate) fn collab_session(&self, conn_id: &str, session_id: &str) -> Option<Value> {
        let store = self.store.lock_recover();
        store
            .db
            .connections
            .iter()
            .find(|c| c["id"].as_str() == Some(conn_id))
            .and_then(|c| {
                sessions_of(c)
                    .into_iter()
                    .find(|s| s["id"].as_str() == Some(session_id))
            })
    }

    fn collab_log(session: &mut Value, from: &str, text: &str) {
        let mut log = session["log"].as_array().cloned().unwrap_or_default();
        log.push(json!({"ts": util::now_ms(), "from": from, "text": text}));
        session["log"] = json!(log);
        session["updatedAt"] = json!(util::now_ms());
    }

    fn collab_finish(&self, conn_id: &str, session: &mut Value, state: &str, decision: &str) {
        session["state"] = json!(state);
        session["decision"] = json!(decision);
        Self::collab_log(session, "system", decision);
        self.collab_save_session(conn_id, session.clone());
        let title = format!(
            "助理協作{}：{}",
            if state == "done" { "完成" } else { "結束" },
            session["topic"].as_str().unwrap_or("")
        );
        let mut store = self.store.lock_recover();
        store.db.inbox.push(crate::store::InboxItem {
            id: util::new_id("inbox"),
            title,
            body: decision.to_string(),
            source: "network".into(),
            read: false,
            ts: util::now_ms(),
        });
        store.log_activity("network-collab", decision);
        store.save();
        drop(store);
        self.auto_log(
            conn_id,
            json!({"id": util::new_id("autolog"),
            "ts": util::now_ms(), "direction": "collab", "kind": "collab",
            "action": format!("collab-{}", state), "detail": decision}),
        );
        self.broadcast(
            "*",
            json!({"type": "network",
            "summary": self.network_summary()}),
        );
    }

    /// 發起協作：主人交代主題/目標（可附選項），助理自己跟對方談。
    pub(crate) fn collab_start(
        &self,
        conn_id: &str,
        topic: &str,
        goal: &str,
        options: Vec<String>,
        max_rounds: u64,
        cost_limit: i64,
    ) -> Result<Value, String> {
        let conn = {
            let store = self.store.lock_recover();
            store
                .db
                .connections
                .iter()
                .find(|c| c["id"].as_str() == Some(conn_id))
                .cloned()
                .ok_or("找不到連線")?
        };
        if conn["blocked"].as_bool() == Some(true) {
            return Err("此連線已封鎖，不能發起協作".into());
        }
        if topic.trim().is_empty() || goal.trim().is_empty() {
            return Err(
                "請填協作主題與目標（例如主題：週報會議時間；目標：約一個雙方都可以的時間）".into(),
            );
        }
        // 每日成本上限（autoScope.dailyCollabLimit，預設 200 單位）
        let daily_limit = conn["autoScope"]["dailyCollabLimit"]
            .as_i64()
            .unwrap_or(200);
        let day_ago = util::now_ms() - 24 * 3_600_000;
        let used_today: i64 = sessions_of(&conn)
            .iter()
            .filter(|s| s["startedAt"].as_i64().unwrap_or(0) > day_ago)
            .map(|s| s["costUsed"].as_i64().unwrap_or(0))
            .sum();
        if used_today >= daily_limit {
            return Err(format!(
                "今日協作成本已達上限（{}/{} 單位），明天再試或到設定＞連線調高每日上限",
                used_today, daily_limit
            ));
        }
        let mut session = json!({
            "id": util::new_id("collab"), "topic": topic.trim(),
            "goal": goal.trim(), "options": options, "state": "running",
            "round": 0, "maxRounds": max_rounds.clamp(1, 12),
            "costUsed": 0, "costLimit": if cost_limit > 0 { cost_limit } else { 50 },
            "startedAt": util::now_ms(), "updatedAt": util::now_ms(),
            "deadlineAt": util::now_ms() + 30 * 60_000,
            "decision": "", "log": [], "seenHashes": [],
            "initiator": true,
        });
        Self::collab_log(
            &mut session,
            "me",
            &format!("發起協作：{}（目標：{}）", topic.trim(), goal.trim()),
        );
        self.collab_save_session(conn_id, session.clone());
        self.collab_send_turn(conn_id, &mut session, "propose", "")?;
        Ok(json!({"ok": true, "session": self.collab_session(conn_id,
            session["id"].as_str().unwrap_or("")).unwrap_or(session)}))
    }

    fn collab_send_turn(
        &self,
        conn_id: &str,
        session: &mut Value,
        action: &str,
        note: &str,
    ) -> Result<(), String> {
        let payload = json!({
            "sessionId": session["id"], "topic": session["topic"],
            "goal": session["goal"], "options": session["options"],
            "round": session["round"], "maxRounds": session["maxRounds"],
            "action": action, "note": note,
        })
        .to_string();
        session["costUsed"] =
            json!(session["costUsed"].as_i64().unwrap_or(0) + collab_cost(&payload));
        self.collab_save_session(conn_id, session.clone());
        if session["costUsed"].as_i64().unwrap_or(0) >= session["costLimit"].as_i64().unwrap_or(50)
        {
            let mut s = session.clone();
            self.collab_finish(
                conn_id,
                &mut s,
                "stopped",
                "協作成本達單次上限，已自動停止並回報主人（可調高上限後重新發起）",
            );
            return Ok(());
        }
        self.network_send(conn_id, "collab-turn", &payload, "")
            .map(|_| ())
            .map_err(|e| format!("協作訊息送不到對方：{}", e))
    }

    /// 收到對方協作回合：依等級/範圍/本機資料決定接受、反提案或升級。
    pub(crate) fn collab_handle_turn(&self, conn: &Value, text: &str) -> String {
        let conn_id = conn["id"].as_str().unwrap_or("").to_string();
        let Ok(p) = serde_json::from_str::<Value>(text) else {
            return "協作訊息格式不正確，已忽略".into();
        };
        let session_id = p["sessionId"].as_str().unwrap_or("").to_string();
        let action = p["action"].as_str().unwrap_or("");
        let mut session = self
            .collab_session(&conn_id, &session_id)
            .unwrap_or_else(|| {
                json!({
                    "id": session_id, "topic": p["topic"], "goal": p["goal"],
                    "options": p["options"], "state": "running", "round": 0,
                    "maxRounds": p["maxRounds"].as_u64().unwrap_or(6).clamp(1, 12),
                    "costUsed": 0, "costLimit": 50,
                    "startedAt": util::now_ms(), "updatedAt": util::now_ms(),
                    "deadlineAt": util::now_ms() + 30 * 60_000,
                    "decision": "", "log": [], "seenHashes": [], "initiator": false,
                })
            });
        if matches!(session["state"].as_str(), Some("done" | "stopped")) {
            return "協作已結束，忽略後續回合".into();
        }
        // 重複內容偵測（無進展迴圈截斷）
        let hash = crate::v09::sha256_hex(text.as_bytes());
        let mut seen: Vec<String> = session["seenHashes"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(|s| s.to_string()))
                    .collect()
            })
            .unwrap_or_default();
        if seen.contains(&hash) {
            self.collab_finish(
                &conn_id,
                &mut session,
                "stopped",
                "偵測到重複內容、協作無進展，已自動截斷並回報主人",
            );
            return "重複內容，協作已截斷".into();
        }
        seen.push(hash);
        session["seenHashes"] = json!(seen);
        session["round"] = json!(session["round"].as_u64().unwrap_or(0) + 1);
        session["costUsed"] = json!(session["costUsed"].as_i64().unwrap_or(0) + collab_cost(text));
        let round_now = session["round"].clone();
        Self::collab_log(
            &mut session,
            "peer",
            &format!(
                "第 {} 輪：{} {}",
                round_now,
                action,
                p["note"].as_str().unwrap_or("")
            ),
        );
        self.collab_save_session(&conn_id, session.clone());

        if action == "stop" {
            self.collab_finish(
                &conn_id,
                &mut session,
                "stopped",
                "對方主人喊停，協作已停止",
            );
            return "對方喊停".into();
        }
        if action == "agree" {
            let decision = format!(
                "雙方助理已達成決定：{}",
                p["note"].as_str().unwrap_or("依提案執行")
            );
            self.collab_finish(&conn_id, &mut session, "done", &decision);
            return decision;
        }
        if action == "escalate" {
            session["state"] = json!("waiting-peer-owner");
            Self::collab_log(
                &mut session,
                "system",
                "重要決策已升級對方主人確認，等待中（不阻塞其他事）",
            );
            self.collab_save_session(&conn_id, session);
            return "等待對方主人確認".into();
        }
        self.collab_decide_turn(conn, &conn_id, &mut session, &p)
    }

    /// propose/counter 的安全閘門與決定（自 collab_handle_turn 抽出）。
    fn collab_decide_turn(&self, conn: &Value, conn_id: &str,
                          mut session: &mut Value, p: &Value) -> String {
        // propose / counter：先過安全與授權閘門
        let goal_text = format!(
            "{} {} {}",
            p["topic"].as_str().unwrap_or(""),
            p["goal"].as_str().unwrap_or(""),
            p["note"].as_str().unwrap_or("")
        );
        let level = auto_level(conn["rule"].as_str().unwrap_or("ask"));
        let escalate_reason = if let Some(cat) = sensitive_category(&goal_text) {
            Some(format!("涉及{}，重要決策要主人確認", cat))
        } else if level == "ask" {
            Some("目前等級是「每次都問我」，協作開始前要主人確認".into())
        } else if level == "auto" && !super::auto::in_scope_pub(conn, &goal_text) {
            Some("超出已授權主題範圍，要主人確認".into())
        } else {
            None
        };
        if let Some(reason) = escalate_reason {
            session["state"] = json!("waiting-owner");
            session["pendingChoice"] = json!({
                "question": format!("對方助理發起協作「{}」：{}。{}，要怎麼處理？",
                    p["topic"].as_str().unwrap_or(""), p["goal"].as_str().unwrap_or(""), reason),
                "recommendation": "建議先看證據再決定；不確定就選「我自己處理」",
                "options": ["同意協作", "拒絕協作", "我自己處理"],
            });
            Self::collab_log(session, "system", &reason);
            self.collab_save_session(conn_id, session.clone());
            self.collab_notify_owner(session, &reason);
            let _ = self.collab_send_turn(conn_id, session, "escalate", &reason);
            return reason;
        }
        // 輪次上限
        if session["round"].as_u64().unwrap_or(0) > session["maxRounds"].as_u64().unwrap_or(6) {
            session["state"] = json!("waiting-owner");
            session["pendingChoice"] = json!({
                "question": format!("協作「{}」談了 {} 輪還沒共識，要怎麼處理？",
                    p["topic"].as_str().unwrap_or(""), session["round"]),
                "recommendation": "建議主人直接決定或喊停，避免無限對話",
                "options": ["同意對方提案", "拒絕協作", "我自己處理"],
            });
            self.collab_save_session(conn_id, session.clone());
            self.collab_notify_owner(session, "雙方談不攏，已升級主人");
            let _ = self.collab_send_turn(
                &conn_id,
                &mut session,
                "escalate",
                "輪次達上限，升級主人確認",
            );
            return "輪次達上限，升級主人".into();
        }
        // 依本機資料決定：選項逐一查衝突（追蹤/排程標題含該選項文字）
        let options: Vec<String> = p["options"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(|s| s.to_string()))
                    .collect()
            })
            .unwrap_or_default();
        let (chosen, conflicts) = self.collab_pick_option(&options);
        match chosen {
            Some(opt) => {
                let decision = format!(
                    "雙方助理已達成決定：{}（{}）",
                    opt,
                    if conflicts.is_empty() {
                        "本機無衝突".to_string()
                    } else {
                        format!("避開衝突：{}", conflicts.join("、"))
                    }
                );
                let _ = self.collab_send_turn(conn_id, session, "agree", &opt);
                self.collab_finish(conn_id, session, "done", &decision);
                decision
            }
            None if !options.is_empty() => {
                // 全部衝突：反提案（請對方換選項），下一輪再談
                let note = format!(
                    "這些選項我這邊都有衝突（{}），請換其他選項",
                    conflicts.join("、")
                );
                Self::collab_log(session, "me", &note);
                self.collab_save_session(conn_id, session.clone());
                let _ = self.collab_send_turn(conn_id, session, "counter", &note);
                note
            }
            None => {
                // 無選項的進度同步類：回報本機相關進度即完成
                let progress = self.collab_progress(&goal_text);
                let decision = format!("已同步進度：{}", progress);
                let _ = self.collab_send_turn(conn_id, session, "agree", &progress);
                self.collab_finish(conn_id, session, "done", &decision);
                decision
            }
        }
    }

    fn collab_pick_option(&self, options: &[String]) -> (Option<String>, Vec<String>) {
        let store = self.store.lock_recover();
        let mut conflicts = Vec::new();
        for opt in options {
            let conflict = store
                .db
                .tracking
                .iter()
                .any(|t| t.status == "active" && t.title.contains(opt.as_str()))
                || store
                    .db
                    .schedules
                    .iter()
                    .any(|s| s.name.contains(opt.as_str()));
            if conflict {
                conflicts.push(opt.clone());
            } else {
                return (Some(opt.clone()), conflicts);
            }
        }
        (None, conflicts)
    }

    fn collab_progress(&self, text: &str) -> String {
        let store = self.store.lock_recover();
        let hits: Vec<String> = store
            .db
            .tracking
            .iter()
            .filter(|t| t.title.chars().count() >= 2 && text.contains(&t.title))
            .map(|t| format!("追蹤「{}」{}", t.title, t.status))
            .collect();
        if hits.is_empty() {
            "目前沒有相關追蹤事項的進度可回報".into()
        } else {
            hits.join("；")
        }
    }

    fn collab_notify_owner(&self, session: &Value, reason: &str) {
        let mut store = self.store.lock_recover();
        store.db.inbox.push(crate::store::InboxItem {
            id: util::new_id("inbox"),
            title: format!(
                "需要你確認：助理協作「{}」",
                session["topic"].as_str().unwrap_or("")
            ),
            body: format!(
                "{}。到設定＞連線的協作卡點選項即可，等待期間不阻塞其他事。",
                reason
            ),
            source: "network".into(),
            read: false,
            ts: util::now_ms(),
        });
        store.save();
        drop(store);
        self.broadcast("*", json!({"type": "inbox"}));
    }

    /// 主人點選項後繼續/結束協作。
    pub(crate) fn collab_choose(
        &self,
        conn_id: &str,
        session_id: &str,
        choice: &str,
    ) -> Result<Value, String> {
        let mut session = self
            .collab_session(conn_id, session_id)
            .ok_or("找不到協作")?;
        if session["state"].as_str() != Some("waiting-owner") {
            return Err("這件協作目前不在等待你確認的狀態".into());
        }
        session["pendingChoice"] = json!(null);
        Self::collab_log(&mut session, "owner", &format!("主人選擇：{}", choice));
        if choice.contains("拒絕") || choice.contains("自己處理") {
            let _ = self.collab_send_turn(conn_id, &mut session, "stop", "主人決定不繼續協作");
            self.collab_finish(
                conn_id,
                &mut session,
                "stopped",
                &format!("主人選擇「{}」，協作已停止", choice),
            );
        } else {
            // 同意：以第一個選項或目標為決定，通知對方並完成
            let opt = session["options"]
                .as_array()
                .and_then(|a| a.first())
                .and_then(|v| v.as_str())
                .unwrap_or(session["goal"].as_str().unwrap_or("依提案執行"))
                .to_string();
            session["state"] = json!("running");
            self.collab_save_session(conn_id, session.clone());
            let _ = self.collab_send_turn(conn_id, &mut session, "agree", &opt);
            self.collab_finish(
                conn_id,
                &mut session,
                "done",
                &format!("主人確認後達成決定：{}", opt),
            );
        }
        Ok(json!({"ok": true, "session": self.collab_session(conn_id, session_id)}))
    }

    /// 任一主人隨時喊停/接手。
    pub(crate) fn collab_stop(&self, conn_id: &str, session_id: &str) -> Result<Value, String> {
        let mut session = self
            .collab_session(conn_id, session_id)
            .ok_or("找不到協作")?;
        if matches!(session["state"].as_str(), Some("done" | "stopped")) {
            return Ok(json!({"ok": true, "session": session}));
        }
        let _ = self.collab_send_turn(conn_id, &mut session, "stop", "主人喊停");
        self.collab_finish(
            conn_id,
            &mut session,
            "stopped",
            "主人喊停/接手，協作已停止",
        );
        Ok(json!({"ok": true, "session": self.collab_session(conn_id, session_id)}))
    }

    /// 逾時掃描（presence 迴圈呼叫）：過 deadline 的協作自動結束回報。
    pub(crate) fn collab_sweep_timeouts(&self) {
        let now = util::now_ms();
        let conns: Vec<(String, Vec<Value>)> = {
            let store = self.store.lock_recover();
            store
                .db
                .connections
                .iter()
                .map(|c| (c["id"].as_str().unwrap_or("").to_string(), sessions_of(c)))
                .collect()
        };
        for (conn_id, sessions) in conns {
            for mut s in sessions {
                if matches!(s["state"].as_str(), Some("running" | "waiting-peer-owner"))
                    && s["deadlineAt"].as_i64().unwrap_or(i64::MAX) < now
                {
                    self.collab_finish(
                        &conn_id,
                        &mut s,
                        "stopped",
                        "協作逾時（30 分鐘未完成），已自動停止並回報主人",
                    );
                }
            }
        }
    }
}
