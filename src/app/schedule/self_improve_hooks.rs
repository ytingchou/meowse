// Phase3 拆分：自 src/app/schedule.rs 機械搬移，行為不變。
#[allow(unused_imports)]
use super::*;


impl App {

    pub(super) fn execute_self_improve(self: &Arc<Self>, sched: &Schedule, late: bool, manual: bool) {
        let now = util::now_ms();
        let settings = load_v08_settings(&self.home);
        let (proactive_on, freq_off) = {
            let store = self.store.lock_recover();
            (store.db.config.proactive_enabled,
             store.db.config.proactive_frequency == "off")
        };
        if !manual && (settings["selfImproveEnabled"].as_bool() != Some(true)
            || !proactive_on || freq_off)
        {
            let mut store = self.store.lock_recover();
            set_blocked_history(&mut store, &sched.id, "condition",
                "自我改進已關閉或主動訊息關閉，未執行（解除：在 Activity 開啟自我改進後按解除）");
            store.save();
            return;
        }
        self.mark_schedule_running(sched);
        let report = self.run_self_improve(manual);
        let changes = report["changes"].as_array().map(|a| a.len()).unwrap_or(0);
        let reminders = report["reminders"].as_array().cloned().unwrap_or_default();
        let mut store = self.store.lock_recover();
        set_history(&mut store, &sched.id, json!({"ts": util::now_ms(),
            "status": "done",
            "summary": format!("自我改進完成：{} 項變更、{} 個提醒（明細 memory/NOTES.md）{}",
                changes, reminders.len(), if late { "（遲到補跑）" } else { "" }),
            "attempt": 1, "late": late}));
        if changes > 0 || !reminders.is_empty() {
            store.db.inbox.insert(0, InboxItem {
                id: util::new_id("inbox"),
                title: "自我改進每日整理".into(),
                body: format!("{} 項變更、{} 個提醒。明細見 memory/NOTES.md（Identity 記憶檔案可看）。{}",
                    changes, reminders.len(),
                    if reminders.is_empty() { String::new() }
                    else { format!("\n提醒：{}", reminders.iter()
                        .filter_map(|r| r.as_str()).collect::<Vec<_>>().join("；")) }),
                source: "self-improve".into(), read: false, ts: now,
            });
        }
        store.log_activity("self-improve",
            &format!("自我改進完成：{} 項變更", changes));
        store.save();
        drop(store);
        self.broadcast("*", json!({"type": "inbox"}));
    }


    pub(in crate::app) fn self_improve_json(&self) -> Value {
        let settings = load_v08_settings(&self.home);
        let store = self.store.lock_recover();
        let sched = store.db.schedules.iter()
            .find(|s| schedule_category(s) == "self-improve")
            .map(schedule_value);
        let notes = effects::read_string(self.home.join("memory/NOTES.md"))
            .unwrap_or_default();
        let tail: String = notes.chars()
            .skip(notes.chars().count().saturating_sub(3000)).collect();
        json!({"ok": true, "settings": settings, "schedule": sched,
            "notesPath": "memory/NOTES.md", "notesTail": tail,
            "profilePath": "memory/PROFILE.md",
            "note": "規則式整理打底（去重/拆檔/出處標記/關係與目標維護/對齊摘要/skill 建議）＋ Pi fast 語意整理（合併/矛盾/偏好/relationships/alignment，逐字引用驗證才套用）；無 Pi 時降級規則式並在 NOTES 明示；每項變更記 NOTES。"})
    }


    pub(in crate::app) fn save_v08_settings(&self, body: &Value) -> Result<Value, String> {
        let mut settings = load_v08_settings(&self.home);
        if let Some(v) = body["selfImproveEnabled"].as_bool() {
            settings["selfImproveEnabled"] = json!(v);
        }
        if let Some(v) = body["rerunInterrupted"].as_bool() {
            settings["rerunInterrupted"] = json!(v);
        }
        save_v08_settings_file(&self.home, &settings)?;
        // 同步自我改進排程啟用狀態
        let enabled = settings["selfImproveEnabled"].as_bool().unwrap_or(true);
        let mut store = self.store.lock_recover();
        for s in store.db.schedules.iter_mut() {
            if schedule_category(s) == "self-improve" { s.enabled = enabled; }
        }
        store.log_activity("self-improve",
            &format!("更新 v08 設定（自我改進 {}、中斷補跑 {}）",
                if enabled { "開" } else { "關" },
                if settings["rerunInterrupted"].as_bool().unwrap_or(true) { "開" } else { "關" }));
        store.save();
        drop(store);
        Ok(json!({"ok": true, "settings": settings}))
    }


    /// 自我改進主體（規則式）：回 report {changes, reminders, skipped, notesPath}
    pub fn run_self_improve(self: &Arc<Self>, manual: bool) -> Value {
        let now = util::now_ms();
        let offset = self.store.lock_recover().db.config.timezone_offset_minutes;
        let date = util::date_key(now, offset);
        let mut changes: Vec<String> = Vec::new();
        let mut reminders: Vec<String> = Vec::new();
        let mut skipped: Vec<String> = Vec::new();
        // v0.10 語意整理在規則式之後跑（見下方 semantic_tidy）；
        // 無 Pi/DEMO 時降級規則式並明示，不假裝語意整理過。
        let semantic_mode = if self.demo { "rules-only" } else { "semantic+rules" };
        // 快照：近期對話、目標、設定
        let (recent_msgs, goals, cfg_personality, cfg_topics, cfg_feed) = {
            let store = self.store.lock_recover();
            let mut msgs: Vec<(String, String, String, i64)> = Vec::new(); // chatId, role, text, ts
            for c in &store.db.chats {
                for m in &c.messages {
                    if now - m.ts < 14 * 86_400_000 {
                        msgs.push((c.id.clone(), m.role.clone(), m.text.clone(), m.ts));
                    }
                }
            }
            msgs.sort_by_key(|x| x.3);
            (msgs, store.db.goals.clone(), store.db.config.personality.clone(),
             store.db.config.proactive_topics.clone(), store.db.config.feed_prompt.clone())
        };
        // 1) 記憶整理：去重 + claim 出處標記 + 長文件拆 topic
        self.tidy_memory_files(&date, &mut changes);
        // 2) relationships：people/groups 從對話更新
        self.maintain_relationships(&recent_msgs, &date, offset, &mut changes);
        // 3) goals：進度彙整 + 停滯提醒
        self.maintain_goals(&goals, now, &date, &mut changes, &mut reminders);
        // 4) alignment PROFILE
        self.maintain_profile(&recent_msgs, &cfg_personality, &cfg_topics, &cfg_feed,
            &date, &mut changes);
        // 5) skill 改進建議（只建議）
        self.skill_suggestions(&recent_msgs, &date, &mut changes);
        // 6) v0.10 語意整理（Pi fast 模型 Sonnet 5.5 pattern）：記憶合併/
        // 矛盾偵測/偏好/relationships/alignment；無 Pi 或輸出不合格降級
        // 規則式並寫入 skipped 明示。變更一樣記 NOTES（下方 changes）。
        self.semantic_tidy(&recent_msgs, &date, &mut changes, &mut reminders, &mut skipped);
        // 7) v0.11 claim 出處全覆蓋：舊記憶條列回填 claim（出處未知誠實標記）
        {
            let mut store = self.store.lock_recover();
            let n = store.backfill_claims();
            if n > 0 {
                changes.push(format!(
                    "claim 出處回填：舊記憶補建 {} 筆 claim（原始出處未知標記，可用 meowse_memory_explain 查）",
                    n
                ));
                store.save();
            }
        }
        // 8) v0.11 語意品味摘要（fast 模型 + 證據逐字驗證；無 Pi 明示跳過）
        self.semantic_taste(&mut changes, &mut skipped);
        // NOTES 紀錄（每項變更可查；無變更也記檢查範圍）
        let notes_rel = "memory/NOTES.md";
        let prev = effects::read_string(self.home.join(notes_rel)).unwrap_or_default();
        let mut section = format!("\n## {} 自我改進（{}）\n",
            date, if manual { "手動" } else { "每日排程" });
        if changes.is_empty() {
            section.push_str("- 無變更（已檢查：記憶去重/拆 topic/claim 出處、people/groups、目標、PROFILE、skill 建議）\n");
        } else {
            for c in &changes { section.push_str(&format!("- {}\n", c)); }
        }
        for r in &reminders { section.push_str(&format!("- 提醒：{}\n", r)); }
        for s in &skipped { section.push_str(&format!("- 跳過：{}\n", s)); }
        let header = if prev.trim().is_empty() {
            "# NOTES — 自我改進變更紀錄\n\n（每日背景整理每項變更記在這裡，可查可還原線索；原文封存路徑一併註明）\n"
        } else { "" };
        let _ = util::atomic_write(&self.home.join(notes_rel),
            format!("{}{}{}", header, prev, section).as_bytes());
        {
            let mut store = self.store.lock_recover();
            // 停滯提醒進 Inbox（7 天內同標題去重）
            for r in &reminders {
                let title = format!("目標停滯提醒：{}", r);
                let dup = store.db.inbox.iter().any(|i| i.title == title
                    && now - i.ts < 7 * 86_400_000);
                if !dup {
                    store.db.inbox.insert(0, InboxItem {
                        id: util::new_id("inbox"), title,
                        body: "自我改進檢查發現此目標久未更新。進 Goals 補一筆進度、調整或完成它；不想被提醒可在目標上靜音。".into(),
                        source: "self-improve".into(), read: false, ts: now,
                    });
                }
            }
            store.log_activity("self-improve",
                &format!("自我改進{}：{} 項變更、{} 個提醒（NOTES 已記）",
                    if manual { "（手動）" } else { "" }, changes.len(), reminders.len()));
            store.save();
        }
        json!({"ok": true, "date": date, "manual": manual, "mode": semantic_mode,
            "changes": changes, "reminders": reminders, "skipped": skipped,
            "notesPath": notes_rel,
            "message": format!("自我改進完成：{} 項變更、{} 個提醒，明細在 memory/NOTES.md",
                changes.len(), reminders.len())})
    }

}


/// 失敗退避重試一次（history 記錄 attempt）；回傳 (結果, 嘗試次數)
pub fn run_with_retry<T, F: FnMut() -> Result<T, String>>(mut f: F, delay_ms: u64) -> (Result<T, String>, usize) {
    match f() {
        Ok(v) => (Ok(v), 1),
        Err(_) => {
            if delay_ms > 0 { effects::pause(Duration::from_millis(delay_ms)); }
            (f(), 2)
        }
    }
}


/// dueAt 解析：毫秒數字或 "YYYY-MM-DD HH:MM" 本地時間；null/缺省 = 無期限
pub fn parse_due_at(v: &Value, offset_min: i64) -> Result<Option<i64>, String> {
    match v {
        Value::Null => Ok(None),
        Value::Number(n) => Ok(n.as_i64()),
        Value::String(s) if s.trim().is_empty() => Ok(None),
        Value::String(s) => util::parse_local(s.trim(), offset_min)
            .map(Some)
            .ok_or_else(|| format!("dueAt「{}」無法解析：用毫秒或「YYYY-MM-DD HH:MM」", s)),
        _ => Err("dueAt 需為毫秒數字或「YYYY-MM-DD HH:MM」".into()),
    }
}


/// 排程參數驗證（白話錯誤）；回傳 next_run
pub fn validate_schedule(kind: &str, expr: &str, offset_min: i64) -> Result<Option<i64>, String> {
    if expr.trim().is_empty() {
        return Err("排程表達式不可為空：cron 如「30 8 * * *」、interval 如「30m/2h」、once 如「2026-12-21 09:00」、hook 如「file:memory/notes.md」".into());
    }
    match kind {
        "cron" => {
            if !util::cron_valid(expr) {
                return Err(format!("cron 表達式「{}」不合法：需要 5 欄（分 時 日 月 週），如「30 8 * * *」", expr));
            }
            Ok(util::schedule_next(kind, expr, util::now_ms(), offset_min))
        }
        "interval" => match util::interval_ms(expr) {
            Some(_) => Ok(util::schedule_next(kind, expr, util::now_ms(), offset_min)),
            None => Err(format!("interval 表達式「{}」不合法：如「30m」「2h」「1d」", expr)),
        },
        "once" => match util::schedule_next(kind, expr, util::now_ms(), offset_min) {
            Some(ts) if ts > util::now_ms() - 60_000 => Ok(Some(ts)),
            Some(_) => Err("once 時間已過去，請給未來時間（如「2026-12-21 09:00」）".into()),
            None => Err(format!("once 時間「{}」無法解析：格式「YYYY-MM-DD HH:MM」", expr)),
        },
        "hook" => validate_hook_expr(expr).map(|_| None),
        other => Err(format!("排程類型「{}」不支援：只能是 once / interval / cron / hook", other)),
    }
}


/// v0.11 排程驗證（時區版）：zone 空 = config 時區；未知 IANA 名稱誠實拒絕
pub fn validate_schedule_zone(
    kind: &str,
    expr: &str,
    zone: &str,
) -> Result<Option<i64>, String> {
    if !crate::v11::valid_zone(zone) {
        return Err(format!(
            "時區「{}」不支援。支援：{}，或 UTC+HH:MM 固定偏移",
            zone,
            crate::v11::known_zones().join("、")
        ));
    }
    if expr.trim().is_empty() {
        return Err("排程表達式不可為空：cron 如「30 8 * * *」、interval 如「30m/2h」、once 如「2026-12-21 09:00」、hook 如「file:memory/notes.md」".into());
    }
    match kind {
        "cron" => {
            if !util::cron_valid(expr) {
                return Err(format!("cron 表達式「{}」不合法：需要 5 欄（分 時 日 月 週），如「30 8 * * *」", expr));
            }
            Ok(crate::v11::schedule_next_zone(kind, expr, util::now_ms(), zone))
        }
        "interval" => match util::interval_ms(expr) {
            Some(_) => Ok(crate::v11::schedule_next_zone(kind, expr, util::now_ms(), zone)),
            None => Err(format!("interval 表達式「{}」不合法：如「30m」「2h」「1d」", expr)),
        },
        "once" => match crate::v11::schedule_next_zone(kind, expr, util::now_ms(), zone) {
            Some(ts) if ts > util::now_ms() - 60_000 => Ok(Some(ts)),
            Some(_) => Err("once 時間已過去，請給未來時間（如「2026-12-21 09:00」）".into()),
            None => Err(format!("once 時間「{}」無法解析：格式「YYYY-MM-DD HH:MM」", expr)),
        },
        "hook" => validate_hook_expr(expr).map(|_| None),
        other => Err(format!("排程類型「{}」不支援：只能是 once / interval / cron / hook", other)),
    }
}


/// 排程有效時區（排程專屬優先，否則 config）
pub fn effective_zone(sched: &Schedule, config_zone: &str) -> String {
    if sched.timezone.trim().is_empty() {
        config_zone.to_string()
    } else {
        sched.timezone.clone()
    }
}


// =====================================================================
// v0.8（子代理 C）：自我改進 + 搜尋/citations + 排程強化
// 邊界：不改 store.rs/mcp.rs/pi.rs/http.rs；citations 存 Msg.card.sources、
// blocked/running/interrupted 存 Schedule.run_history、v08 設定存 sidecar
// v08-settings.json。需 store 配合清單見回報（PROFILE 注入、Msg.citations
// 專用欄位、Schedule.blocked 欄位、category self-improve 進 proactive gate）。
// =====================================================================

/// v08 sidecar 設定（store Config 無此欄位，先存 home/v08-settings.json）
pub fn load_v08_settings(home: &std::path::Path) -> Value {
    let mut v = effects::read_string(home.join("v08-settings.json"))
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .unwrap_or_else(|| json!({}));
    if v.get("selfImproveEnabled").is_none() { v["selfImproveEnabled"] = json!(true); }
    if v.get("rerunInterrupted").is_none() { v["rerunInterrupted"] = json!(true); }
    if v.get("selfImproveSeeded").is_none() { v["selfImproveSeeded"] = json!(false); }
    v
}


pub(super) fn save_v08_settings_file(home: &std::path::Path, v: &Value) -> Result<(), String> {
    util::atomic_write(&home.join("v08-settings.json"),
        serde_json::to_string_pretty(v).unwrap_or_default().as_bytes())
        .map_err(|e| e.to_string())
}


/// blocked 狀態推導：最新 run_history 為 blocked 即阻擋中（回 kind+reason）
pub fn schedule_blocked(s: &Schedule) -> Option<(String, String)> {
    let h = s.run_history.first()?;
    // status=blocked（核准/deny）或 skipped+blockedKind（條件類，相容舊 history 語意）
    if h["status"].as_str() == Some("blocked")
        || (h["status"].as_str() == Some("skipped") && h.get("blockedKind").is_some()) {
        Some((
            h["blockedKind"].as_str().unwrap_or("condition").to_string(),
            h["summary"].as_str().unwrap_or("已阻擋").to_string(),
        ))
    } else {
        None
    }
}


/// 排程對外 JSON：補 blocked/blockedReason/running/interrupted 衍生欄位
pub fn schedule_value(s: &Schedule) -> Value {
    let mut v = serde_json::to_value(s).unwrap_or(json!({}));
    let blocked = schedule_blocked(s);
    v["blocked"] = json!(blocked.is_some());
    v["blockedKind"] = json!(blocked.as_ref().map(|(k, _)| k.clone()));
    v["blockedReason"] = json!(blocked.map(|(_, r)| r));
    let latest = s.run_history.first().map(|h| h["status"].as_str().unwrap_or("").to_string())
        .unwrap_or_default();
    v["running"] = json!(latest == "running");
    v["interrupted"] = json!(latest == "interrupted");
    // v0.11 跨時區顯示：下次執行在排程時區與台北時間的牆鐘
    if let Some(next) = s.next_run {
        let zone = if s.timezone.trim().is_empty() { "Asia/Taipei" } else { s.timezone.as_str() };
        v["nextRunDisplay"] = json!(crate::v11::fmt_in_zone(zone, next));
        v["nextRunZones"] = crate::v11::zone_time_json(next, &[zone, "Asia/Taipei", "UTC"]);
    }
    v
}


/// H5 列表摘要版：runHistory 只帶最近一筆（列表顯示用）+
/// runHistoryTotal；完整歷史走 GET /api/schedules/{id} 或 ?full=1。
/// 其餘欄位與 schedule_value 逐一相同。
pub fn schedule_value_summary(s: &Schedule) -> Value {
    let total = s.run_history.len();
    let mut slim = s.clone();
    slim.run_history.truncate(1);
    let mut v = schedule_value(&slim);
    v["runHistoryTotal"] = json!(total);
    v
}


/// 寫 run_history：若最新是 running 標記則取代它（完成/阻擋/跳過都收尾）
pub(in crate::app) fn set_history(store: &mut Store, sched_id: &str, entry: Value) {
    if let Some(s) = store.db.schedules.iter_mut().find(|x| x.id == sched_id) {
        if s.run_history.first().map(|h| h["status"].as_str()) == Some(Some("running")) {
            s.run_history[0] = entry;
        } else {
            s.run_history.insert(0, entry);
        }
        s.run_history.truncate(30);
    }
}


pub(super) fn set_blocked_history(store: &mut Store, sched_id: &str, kind: &str, reason: &str) {
    // 條件類（暫停/頻率/mute/等 Pi）status 維持 skipped + blockedKind，
    // 核准/deny 類 status=blocked；兩者 UI 都顯示 blocked+解除
    let status = if kind == "condition" { "skipped" } else { "blocked" };
    set_history(store, sched_id, json!({"ts": util::now_ms(), "status": status,
        "blockedKind": kind, "summary": reason, "attempt": 0}));
}


// ---------- hook 強化 ----------
pub struct ParsedHook {
    pub window: Option<(u16, u16)>, // 分鐘（本地）
    pub debounce_secs: u64,
    pub inner: String,
}


/// expr 可帶前綴（; 分隔）：window:HH:MM-HH:MM;debounce:<秒>;file:.../proc:.../net:...
pub fn parse_hook_expr(expr: &str) -> ParsedHook {
    let mut window = None;
    let mut debounce_secs = 0u64;
    let mut rest = expr.trim().to_string();
    loop {
        if let Some(r) = rest.strip_prefix("window:") {
            if let Some((w, tail)) = r.split_once(';') {
                if let Some((a, b)) = w.split_once('-') {
                    window = parse_hhmm(a).zip(parse_hhmm(b));
                }
                rest = tail.trim().to_string();
                continue;
            }
        }
        if let Some(r) = rest.strip_prefix("debounce:") {
            if let Some((d, tail)) = r.split_once(';') {
                debounce_secs = d.trim().parse().unwrap_or(0);
                rest = tail.trim().to_string();
                continue;
            }
        }
        break;
    }
    ParsedHook { window, debounce_secs, inner: rest }
}


pub(super) fn parse_hhmm(s: &str) -> Option<u16> {
    let (h, m) = s.trim().split_once(':')?;
    let h: u16 = h.parse().ok()?;
    let m: u16 = m.parse().ok()?;
    if h < 24 && m < 60 { Some(h * 60 + m) } else { None }
}


pub fn in_time_window(now_ms: i64, offset_min: i64, start: u16, end: u16) -> bool {
    let c = util::civil_from_ms(now_ms, offset_min);
    let cur = (c.hour as u16) * 60 + c.min as u16;
    if start <= end { cur >= start && cur < end }
    else { cur >= start || cur < end } // 跨夜窗
}


/// 去抖動判定：狀態穩定滿 debounce 且距上次觸發至少 debounce（防連發）
pub fn hook_debounce_ready(pending_since: i64, now: i64, debounce_ms: i64,
                           last_fired: i64) -> bool {
    now - pending_since >= debounce_ms
        && (last_fired == 0 || now - last_fired >= debounce_ms)
}


/// 目標轉換判定：proc 只在結束、net 只在變可達、file 任意變化（含刪除/建立）
pub fn hook_should_fire(inner: &str, prev: &str, new: &str) -> bool {
    if prev == new { return false; }
    if inner.starts_with("proc:") {
        prev == "running" && new == "absent"
    } else if inner.starts_with("net:") {
        prev == "unreachable" && new == "reachable"
    } else {
        true
    }
}


pub fn validate_hook_expr(expr: &str) -> Result<(), String> {
    let parsed = parse_hook_expr(expr);
    let inner = parsed.inner.as_str();
    let ok = if let Some(rest) = inner.strip_prefix("file:") {
        !rest.is_empty() && !rest.contains("..")
    } else if let Some(rest) = inner.strip_prefix("proc:") {
        rest.strip_prefix("pid:").map(|p| p.parse::<u32>().is_ok()).unwrap_or(false)
            || rest.strip_prefix("name:").map(|n| !n.trim().is_empty()).unwrap_or(false)
    } else if let Some(rest) = inner.strip_prefix("mcp:") {
        // v0.12 connector hook：mcp:<server>:<唯讀工具>[:<json參數>]
        let mut parts = rest.splitn(3, ':');
        matches!((parts.next(), parts.next()), (Some(a), Some(b)) if !a.is_empty() && !b.is_empty())
    } else if let Some(rest) = inner.strip_prefix("net:") {
        rest.rsplit_once(':')
            .map(|(h, p)| !h.is_empty() && p.parse::<u16>().is_ok()).unwrap_or(false)
    } else {
        false
    };
    if ok {
        Ok(())
    } else {
        Err("hook 表達式需為 mcp:<server>:<唯讀工具>、file:<相對路徑>[:contains:<文字>]、proc:pid:<pid>、proc:name:<程序名>、net:<host:port>，可加前綴 window:HH:MM-HH:MM; 與 debounce:<秒>;（file 只能看 Meowse 資料目錄內）".into())
    }
}


/// hook 狀態字串：file 含刪除（absent）與 contains 內容雜湊（內容變再觸發）；
/// proc running/absent；net reachable/unreachable
pub fn hook_state2(home: &std::path::Path, inner: &str) -> String {
    if let Some(rest) = inner.strip_prefix("proc:") {
        return if process_running(rest) { "running".into() } else { "absent".into() };
    }
    if let Some(rest) = inner.strip_prefix("net:") {
        return if net_reachable(rest) { "reachable".into() } else { "unreachable".into() };
    }
    let Some(rest) = inner.strip_prefix("file:") else { return String::new() };
    let (rel, needle) = match rest.split_once(":contains:") {
        Some((a, b)) => (a, Some(b.to_string())),
        None => (rest, None),
    };
    if rel.contains("..") { return String::new(); }
    let path = home.join(rel);
    match needle {
        Some(n) => match effects::read_string(&path) {
            Ok(c) => {
                if c.contains(&n) {
                    format!("contains:{}:{}", n, sha1_hex(c.as_bytes()))
                } else {
                    "absent".into()
                }
            }
            Err(_) => "absent".into(),
        },
        None => match effects::metadata(&path) {
            Ok(m) => m.modified().ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| format!("mtime:{}", d.as_millis()))
                .unwrap_or_else(|| "exists".into()),
            Err(_) => "absent".into(),
        },
    }
}


pub(super) fn process_running(spec: &str) -> bool {
    if let Some(pid) = spec.strip_prefix("pid:") {
        let Ok(pid) = pid.trim().parse::<u32>() else { return false };
        #[cfg(target_os = "linux")]
        {
            return effects::path_exists(&(std::path::Path::new(&format!("/proc/{}", pid))));
        }
        #[cfg(target_os = "windows")]
        {
            return effects::command_output(util::command_no_window("tasklist")
                .args(["/FI", &format!("PID eq {}", pid), "/NH"]))
                .map(|o| String::from_utf8_lossy(&o.stdout).contains(&pid.to_string()))
                .unwrap_or(false);
        }
        #[cfg(not(any(target_os = "linux", target_os = "windows")))]
        {
            let _ = pid;
            return false;
        }
    }
    if let Some(name) = spec.strip_prefix("name:") {
        let name = name.trim();
        #[cfg(target_os = "linux")]
        {
            if let Ok(rd) = effects::read_dir("/proc") {
                for e in rd.flatten() {
                    if e.file_name().to_string_lossy().chars().all(|c| c.is_ascii_digit()) {
                        if let Ok(comm) = effects::read_string(e.path().join("comm")) {
                            if comm.trim() == name { return true; }
                        }
                    }
                }
            }
            return false;
        }
        #[cfg(target_os = "windows")]
        {
            return effects::command_output(util::command_no_window("tasklist")
                .args(["/FI", &format!("IMAGENAME eq {}", name), "/NH"]))
                .map(|o| String::from_utf8_lossy(&o.stdout)
                    .to_lowercase().contains(&name.to_lowercase()))
                .unwrap_or(false);
        }
        #[cfg(not(any(target_os = "linux", target_os = "windows")))]
        {
            let _ = name;
            return false;
        }
    }
    false
}


pub(super) fn net_reachable(spec: &str) -> bool {
    use std::net::ToSocketAddrs;
    let Ok(mut addrs) = spec.trim().to_socket_addrs() else { return false };
    match addrs.next() {
        Some(addr) => effects::tcp_connect_timeout(
            &addr, Duration::from_millis(700)).is_ok(),
        None => false,
    }
}
