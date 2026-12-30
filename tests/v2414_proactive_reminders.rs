//! v0.24.14 主動提醒對話＋一鍵選項回歸。
//! 硬規則：依本機聊天/記憶/追蹤/排程 deterministic 產生，不外傳、
//! 不自動執行敏感動作；沉默不當同意；頻率上限/冷卻/逐類開關真的生效；
//! 選項點選有實際狀態變化；狀態重開延續、舊資料相容。
use std::collections::HashMap;
use std::path::PathBuf;

use meowse::app::App;
use meowse::http::{Request, Response};
use meowse::store::{Chat, Config, Db, Goal, Msg, Store, Tracking};
use meowse::util;
use serde_json::{json, Value};

const HOUR: i64 = 3_600_000;
const DAY: i64 = 24 * HOUR;

fn tmp_home(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("meowse-v2414-{}-{}", tag, util::new_id("t")));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// 固定中午（本地 12:00，免打擾 22:00-08:00 之外）讓測試 deterministic。
fn noon() -> i64 {
    util::parse_local("2026-12-30 12:00", 480).unwrap()
}

fn open_store(tag: &str) -> (PathBuf, Store) {
    let home = tmp_home(tag);
    let store = Store::open(home.clone());
    (home, store)
}

fn due_tracking(id: &str, title: &str, due_at: i64) -> Tracking {
    Tracking {
        id: id.into(),
        title: title.into(),
        status: "active".into(),
        due_at: Some(due_at),
        created_at: due_at - 7 * DAY,
        ..Default::default()
    }
}

fn stale_goal(id: &str, title: &str, now: i64) -> Goal {
    Goal {
        id: id.into(),
        title: title.into(),
        status: "active".into(),
        created_at: now - 30 * DAY,
        logs: vec![json!({"ts": now - 10 * DAY, "text": "起步"})],
        ..Default::default()
    }
}

fn chat_with(id: &str, title: &str, msgs: Vec<Msg>, now: i64) -> Chat {
    Chat {
        id: id.into(),
        title: title.into(),
        is_main: true,
        created_at: now - 30 * DAY,
        updated_at: now - DAY,
        messages: msgs,
        ..Default::default()
    }
}

fn user_msg(id: &str, text: &str, ts: i64) -> Msg {
    Msg {
        id: id.into(),
        role: "user".into(),
        text: text.into(),
        ts,
        ..Default::default()
    }
}

#[test]
fn three_sources_generate_reminder_chat_with_options() {
    let now = noon();
    let (home, mut store) = open_store("three");
    store.db.tracking.push(due_tracking("track-1", "繳交季度報告", now - HOUR));
    store.db.goals.push(stale_goal("goal-1", "學會游泳", now));
    store.db.chats.push(chat_with(
        "chat-1",
        "日常",
        vec![user_msg("msg-1", "提醒我週五要打電話給房東確認租約", now - DAY)],
        now,
    ));
    std::fs::write(
        home.join("MEMORY.md"),
        "# MEMORY.md\n- [ ] 待辦：寄出合約文件給會計\n",
    )
    .unwrap();

    let candidates = store.reminder_candidates(now);
    let cats: Vec<&str> = candidates.iter().map(|c| c.category.as_str()).collect();
    assert!(cats.contains(&"due"), "到期來源要有候選：{:?}", cats);
    assert!(cats.contains(&"open"), "未結案來源要有候選：{:?}", cats);
    assert!(cats.contains(&"commitment"), "承諾來源要有候選：{:?}", cats);
    assert!(
        candidates.iter().any(|c| c.source_label.contains("記憶")),
        "記憶承諾要標來源檔"
    );

    // 每日上限 3、每類上限 2：送出 3 則，逾期最優先
    let run = store.generate_reminders(now, false);
    assert_eq!(run.sent.len(), 3, "reason={}", run.reason);
    assert_eq!(run.sent[0].category, "due", "逾期事項最優先");
    let sent_cats: Vec<&str> = run.sent.iter().map(|r| r.category.as_str()).collect();
    for cat in ["due", "open", "commitment"] {
        assert!(sent_cats.contains(&cat), "三類都要送到：{:?}", sent_cats);
    }
    // 主對話裡有提醒訊息 + 一鍵選項卡（4 個有意義選項）
    let main = store.db.chats.iter().find(|c| c.is_main).unwrap();
    let cards: Vec<&Value> = main
        .messages
        .iter()
        .filter_map(|m| m.card.as_ref())
        .filter(|c| c["type"] == "options" && !c["reminderId"].is_null())
        .collect();
    assert_eq!(cards.len(), 3);
    let labels: Vec<&str> = cards[0]["options"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["label"].as_str().unwrap())
        .collect();
    assert_eq!(
        labels,
        vec!["好，現在處理", "稍後再提醒", "已經完成了，結案", "不要再提醒這類"]
    );
    // 白話說明為什麼提醒 + 來源；Inbox 同步一筆
    let body = &main.messages.last().unwrap().text;
    assert!(body.contains("為什麼提醒"), "{}", body);
    assert!(body.contains("來源"), "{}", body);
    assert_eq!(
        store.db.inbox.iter().filter(|i| i.source == "reminder").count(),
        3
    );
    std::fs::remove_dir_all(&home).ok();
}

#[test]
fn option_choices_change_real_state() {
    let now = noon();
    let (home, mut store) = open_store("choice");
    store.db.tracking.push(due_tracking("track-1", "繳交季度報告", now - HOUR));
    store.db.tracking.push(due_tracking("track-2", "預約牙醫回診", now - 2 * HOUR));
    store.db.goals.push(stale_goal("goal-1", "學會游泳", now));
    let run = store.generate_reminders(now, false);
    assert_eq!(run.sent.len(), 3);
    let by_key = |k: &str| run.sent.iter().find(|r| r.key == k).unwrap().id.clone();

    // 稍後再提醒：延後一天、期間不重複追問、不喚醒 agent
    let c = store
        .apply_reminder_choice(&by_key("tracking:track-1"), "稍後再提醒", now)
        .unwrap();
    assert_eq!(c.action, "defer");
    assert!(c.wake_prompt.is_none(), "延後不得喚醒 agent 自動執行");
    assert_eq!(c.reminder.status, "deferred");
    assert_eq!(c.reminder.defer_until, now + DAY);
    assert!(store.generate_reminders(now + 2 * HOUR, true).sent.is_empty());

    // 已經完成了，結案：追蹤事項同步標完成
    let c = store
        .apply_reminder_choice(&by_key("tracking:track-2"), "已經完成了，結案", now)
        .unwrap();
    assert_eq!(c.reminder.status, "closed");
    let t = store.db.tracking.iter().find(|t| t.id == "track-2").unwrap();
    assert_eq!(t.status, "done");
    assert_eq!(t.completed_at, Some(now));

    // 不要再提醒這類：關閉該類開關，之後不再產生該類候選
    let c = store
        .apply_reminder_choice(&by_key("goal:goal-1"), "不要再提醒這類", now)
        .unwrap();
    assert_eq!(c.reminder.status, "muted");
    assert_eq!(
        store.db.config.reminder_categories.get("open").copied(),
        Some(false)
    );
    assert!(
        store.reminder_candidates(now + 30 * DAY).iter().all(|x| x.category != "open"),
        "關閉的類不得再產生候選"
    );
    // 目標本身不被擅自標完成
    assert_eq!(store.db.goals[0].status, "active");

    // 好，現在處理：才帶回對話（wake prompt 含來源與先問規則）
    store.db.config.reminder_categories.insert("open".into(), true);
    store.db.reminders.clear();
    store.db.proactive_counts.clear();
    let run = store.generate_reminders(now + 30 * DAY, true);
    let goal_rem = run.sent.iter().find(|r| r.key == "goal:goal-1").unwrap();
    let c = store
        .apply_reminder_choice(&goal_rem.id, "好，現在處理", now + 30 * DAY)
        .unwrap();
    assert_eq!(c.reminder.status, "handling");
    let prompt = c.wake_prompt.expect("現在處理要帶回對話");
    assert!(prompt.contains("學會游泳"), "{}", prompt);
    assert!(prompt.contains("先問使用者"), "敏感動作邊界不放寬：{}", prompt);

    // 不認識的選項誠實報錯
    assert!(store.apply_reminder_choice(&goal_rem.id, "隨便", now).is_err());
    std::fs::remove_dir_all(&home).ok();
}

#[test]
fn daily_and_per_category_caps_hold() {
    let now = noon();
    let (home, mut store) = open_store("caps");
    for i in 0..5 {
        store.db.tracking.push(due_tracking(
            &format!("track-{}", i),
            &format!("到期事項 {}", i),
            now - HOUR,
        ));
    }
    // 每日上限 3、每類上限 2：同類最多 2 則
    let run = store.generate_reminders(now, false);
    assert_eq!(run.sent.len(), 2, "每類上限要擋住洗版");
    // 同日再檢查：上限/冷卻擋下，不新增
    assert!(store.generate_reminders(now + HOUR, true).sent.is_empty());
    // 每類上限可直接設定（覆蓋自動一半）：設 1 時隔天同類只送 1 則
    store.db.config.reminder_category_cap = 1;
    let run = store.generate_reminders(now + 25 * HOUR, true);
    assert_eq!(run.sent.len(), 1, "每類上限設定要生效");
    store.db.config.reminder_category_cap = 0;
    // 再隔天：新事項優先於冷卻後重送
    let run = store.generate_reminders(now + 49 * HOUR, true);
    assert_eq!(run.sent.len(), 2);
    assert!(
        run.sent.iter().all(|r| r.send_count == 1),
        "隔天應先送從未提醒過的事項：{:?}",
        run.sent.iter().map(|r| &r.key).collect::<Vec<_>>()
    );
    std::fs::remove_dir_all(&home).ok();
}

#[test]
fn cooldown_no_repeat_and_silence_never_auto_executes() {
    let now = noon();
    let (home, mut store) = open_store("cooldown");
    store.db.tracking.push(due_tracking("track-1", "繳交季度報告", now - HOUR));
    let run = store.generate_reminders(now, false);
    assert_eq!(run.sent.len(), 1);
    let first_id = run.sent[0].id.clone();

    // 冷卻期內（預設 24h）不重複追問，沉默不當同意：狀態不變、事項不被結案
    for later in [now + HOUR, now + 12 * HOUR, now + 23 * HOUR] {
        assert!(store.generate_reminders(later, true).sent.is_empty());
    }
    assert_eq!(store.db.reminders[0].status, "sent");
    assert_eq!(store.db.tracking[0].status, "active", "沉默不得自動結案");

    // 冷卻期後最多以相同措辭再提醒一次（同 id、send_count+1、舊卡停用）
    let run = store.generate_reminders(now + 25 * HOUR, true);
    assert_eq!(run.sent.len(), 1);
    assert_eq!(run.sent[0].id, first_id);
    assert_eq!(run.sent[0].send_count, 2);
    let main = store.db.chats.iter().find(|c| c.is_main).unwrap();
    let answered: Vec<&Value> = main
        .messages
        .iter()
        .filter_map(|m| m.card.as_ref())
        .filter(|c| !c["reminderId"].is_null() && !c["answered"].is_null())
        .collect();
    assert_eq!(answered.len(), 1, "舊選項卡要停用，避免兩張都能點");
    std::fs::remove_dir_all(&home).ok();
}

#[test]
fn global_off_category_off_and_quiet_hours_block() {
    let now = noon();
    let (home, mut store) = open_store("off");
    store.db.tracking.push(due_tracking("track-1", "繳交季度報告", now - HOUR));

    store.db.config.reminder_enabled = false;
    let run = store.generate_reminders(now, true);
    assert!(run.sent.is_empty() && run.reason.contains("已關閉"), "{}", run.reason);

    store.db.config.reminder_enabled = true;
    store.db.config.proactive_enabled = false;
    assert!(store.generate_reminders(now, true).sent.is_empty());

    store.db.config.proactive_enabled = true;
    store.db.config.reminder_daily_cap = 0;
    assert!(store.generate_reminders(now, true).sent.is_empty());

    store.db.config.reminder_daily_cap = 3;
    store.db.config.reminder_categories.insert("due".into(), false);
    assert!(store.generate_reminders(now, true).sent.is_empty(), "逐類關閉要生效");

    // 免打擾時段（23:00 本地）自動掃描不送；使用者手動檢查可送
    store.db.config.reminder_categories.insert("due".into(), true);
    let night = util::parse_local("2026-12-30 23:00", 480).unwrap();
    let run = store.generate_reminders(night, false);
    assert!(run.sent.is_empty() && run.reason.contains("免打擾"), "{}", run.reason);
    assert_eq!(store.generate_reminders(night, true).sent.len(), 1);
    std::fs::remove_dir_all(&home).ok();
}

#[test]
fn state_persists_across_restart_and_old_data_compat() {
    let now = noon();
    let (home, mut store) = open_store("persist");
    store.db.tracking.push(due_tracking("track-1", "繳交季度報告", now - HOUR));
    store.db.config.reminder_daily_cap = 5;
    let run = store.generate_reminders(now, false);
    store
        .apply_reminder_choice(&run.sent[0].id, "稍後再提醒", now)
        .unwrap();
    store.save();
    drop(store);

    let mut reopened = Store::open(home.clone());
    assert_eq!(reopened.db.reminders.len(), 1);
    assert_eq!(reopened.db.reminders[0].status, "deferred");
    assert_eq!(reopened.db.reminders[0].defer_until, now + DAY);
    assert_eq!(reopened.db.config.reminder_daily_cap, 5);
    // 重開後延後狀態照樣擋下重複提醒
    assert!(reopened.generate_reminders(now + 2 * HOUR, true).sent.is_empty());

    // 舊資料（無 reminders/新 config 欄位）不壞、補預設
    let old_db: Db = serde_json::from_str("{}").unwrap();
    assert!(old_db.reminders.is_empty());
    assert!(old_db.config.reminder_enabled);
    assert_eq!(old_db.config.reminder_daily_cap, 3);
    assert_eq!(old_db.config.reminder_cooldown_hours, 24);
    let old_cfg: Config = serde_json::from_str(r#"{"proactiveEnabled":false}"#).unwrap();
    assert!(old_cfg.reminder_enabled && !old_cfg.proactive_enabled);
    std::fs::remove_dir_all(&home).ok();
}

#[test]
fn sensitive_reminder_opens_neutrally() {
    let now = noon();
    let (home, mut store) = open_store("sensitive");
    store
        .db
        .tracking
        .push(due_tracking("track-1", "信用卡帳單繳費期限", now - HOUR));
    let run = store.generate_reminders(now, false);
    assert_eq!(run.sent.len(), 1);
    assert!(run.sent[0].sensitive);
    let first_line = run.sent[0].body.lines().next().unwrap();
    assert!(
        !first_line.contains("信用卡") && !first_line.contains("帳單"),
        "鎖屏預覽開頭不得洩漏敏感細節：{}",
        first_line
    );
    let inbox = store.db.inbox.iter().find(|i| i.source == "reminder").unwrap();
    assert_eq!(inbox.title, "有一件待確認事項");
    std::fs::remove_dir_all(&home).ok();
}

fn auth() -> &'static str {
    static AUTH: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    AUTH.get_or_init(|| util::new_id("auth"))
}

fn req(method: &str, path: &str, body: Option<Value>) -> Request {
    let mut headers = HashMap::new();
    headers.insert("x-meowse-token".to_string(), auth().to_string());
    Request {
        method: method.into(),
        path: path.into(),
        http_version: "HTTP/1.1".into(),
        query: HashMap::new(),
        headers,
        body: body.map(|b| b.to_string().into_bytes()).unwrap_or_default(),
        peer: "127.0.0.1".into(),
    }
}

fn resp_json(resp: Response) -> (u16, Value) {
    match resp {
        Response::Bytes { status, body, .. } => {
            (status, serde_json::from_slice(&body).unwrap_or(json!({})))
        }
        Response::Sse(_) => (0, json!({})),
    }
}

#[test]
fn api_run_answer_and_settings_roundtrip() {
    let home = tmp_home("api");
    let app = App::new(home.clone(), auth().into(), true);

    // 設定 roundtrip：開關/上限/冷卻/逐類
    let (status, _) = resp_json(app.handle(req(
        "PUT",
        "/api/config",
        Some(json!({"reminderEnabled": true, "reminderDailyCap": 4, "reminderCategoryCap": 2,
                    "reminderCooldownHours": 12,
                    "reminderCategories": {"open": false}})),
    )));
    assert_eq!(status, 200);
    let (_, cfg) = resp_json(app.handle(req("GET", "/api/config", None)));
    assert_eq!(cfg["reminderEnabled"], true);
    assert_eq!(cfg["reminderDailyCap"], 4);
    assert_eq!(cfg["reminderCategoryCap"], 2);
    assert_eq!(cfg["reminderCooldownHours"], 12);
    assert_eq!(cfg["reminderCategories"]["open"], false);

    // 建逾期追蹤 -> 現在檢查 -> 主對話出現選項卡
    let (status, _) = resp_json(app.handle(req(
        "POST",
        "/api/tracking",
        Some(json!({"title": "繳交季度報告", "dueAt": util::now_ms() - HOUR})),
    )));
    assert_eq!(status, 200);
    let (status, run) = resp_json(app.handle(req("POST", "/api/reminders/run", Some(json!({})))));
    assert_eq!(status, 200, "{}", run);
    assert_eq!(run["sent"].as_array().unwrap().len(), 1, "{}", run);
    let reminder = &run["sent"][0];
    let chat_id = reminder["chatId"].as_str().unwrap().to_string();
    let card_id = reminder["cardId"].as_str().unwrap().to_string();

    let (_, state) = resp_json(app.handle(req("GET", "/api/reminders", None)));
    assert_eq!(state["reminders"][0]["status"], "sent");
    assert_eq!(state["sentToday"], 1);

    // 點「稍後再提醒」：走既有選項卡 API，狀態真的變 deferred、不喚醒 agent
    let (status, ans) = resp_json(app.handle(req(
        "POST",
        "/api/cards/options/answer",
        Some(json!({"chatId": chat_id, "cardId": card_id, "value": "稍後再提醒"})),
    )));
    assert_eq!(status, 200, "{}", ans);
    assert_eq!(ans["action"], "defer");
    assert_eq!(ans["routed"], "reminder-state");
    let (_, state) = resp_json(app.handle(req("GET", "/api/reminders", None)));
    assert_eq!(state["reminders"][0]["status"], "deferred");

    // 同一張卡不能重複回答
    let (status, _) = resp_json(app.handle(req(
        "POST",
        "/api/cards/options/answer",
        Some(json!({"chatId": chat_id, "cardId": card_id, "value": "不用了，結案"})),
    )));
    assert_eq!(status, 400);

    // 關閉後現在檢查也不提醒
    let _ = resp_json(app.handle(req(
        "PUT",
        "/api/config",
        Some(json!({"reminderEnabled": false})),
    )));
    let (_, run) = resp_json(app.handle(req("POST", "/api/reminders/run", Some(json!({})))));
    assert_eq!(run["sent"].as_array().unwrap().len(), 0);
    assert!(run["reason"].as_str().unwrap().contains("已關閉"));
    std::fs::remove_dir_all(&home).ok();
}

#[test]
fn settings_ui_and_docs_are_wired() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let js = std::fs::read_to_string(root.join("assets/js/11-settings-general.js")).unwrap();
    for needle in [
        "主動提醒對話",
        "cfgReminder",
        "cfgReminderCap",
        "cfgReminderCatCap",
        "cfgReminderCooldown",
        "data-remindercat",
        "/api/reminders/run",
    ] {
        assert!(js.contains(needle), "設定頁缺 {}", needle);
    }
    let doc = std::fs::read_to_string(root.join("docs/proactive-reminders.zh-TW.md")).unwrap();
    for needle in ["到期", "未結案", "承諾", "冷卻", "沉默不當同意", "規則萃取"] {
        assert!(doc.contains(needle), "文件缺 {}", needle);
    }
}
