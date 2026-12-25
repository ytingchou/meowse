// Phase3 拆分：自 src/store.rs 機械搬移（原 mod tests），行為不變。
use super::*;

#[test]
fn memory_search_and_safe_path() {
    let dir = effects::temp_dir().join(format!("meowse-test-{}", util::new_id("t")));
    let mut store = Store::open(dir.clone());
    effects::write_bytes(dir.join("MEMORY.md"), "# 記憶\n使用者喜歡烏龍茶\n其他\n").unwrap();
    let hits = store.memory_search("烏龍茶");
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0]["path"], "MEMORY.md");
    assert_eq!(hits[0]["line"], 2);
    assert!(store.safe_path("../etc/passwd").is_none());
    assert!(store.safe_path("memory/2026-12-20.md").is_some());
    store.add_usage(&json!({"input":10,"output":5,"cost":{"total":0.01}}));
    assert_eq!(store.db.usage_days[0]["tokens"], 15);
    let _ = effects::delete_dir_all(&dir);
}
fn chat_with_msg() -> (Store, PathBuf) {
    let dir = effects::temp_dir().join(format!("meowse-test-{}", util::new_id("t")));
    let mut store = Store::open(dir.clone());
    store.db.chats.push(Chat {
        id: "chat1".into(),
        title: "晨報討論".into(),
        updated_at: 2000,
        messages: vec![
            Msg { id: "m1".into(), role: "user".into(), text: "幫我整理烏龍茶訂單".into(), ts: 1000, ..Default::default() },
            Msg { id: "m2".into(), role: "assistant".into(), text: "好的，烏龍茶共三箱".into(), ts: 1100, ..Default::default() },
        ],
        ..Default::default()
    });
    (store, dir)
}

#[test]
fn reaction_toggle_and_validation() {
    let (mut store, dir) = chat_with_msg();
    assert_eq!(store.toggle_reaction("chat1", "m2", "👍").unwrap(), vec!["👍"]);
    assert_eq!(store.toggle_reaction("chat1", "m2", "🐱").unwrap().len(), 2);
    assert!(store.toggle_reaction("chat1", "m2", "👍").unwrap().iter().all(|r| r != "👍"));
    assert!(store.toggle_reaction("chat1", "m2", "💩").is_err());
    assert!(store.toggle_reaction("nope", "m2", "👍").is_err());
    assert!(store.toggle_reaction("chat1", "nope", "👍").is_err());
    let _ = effects::delete_dir_all(&dir);
}

#[test]
fn search_chats_title_and_messages() {
    let (store, dir) = chat_with_msg();
    let hits = store.search_chats("烏龍茶", 10);
    assert_eq!(hits.len(), 2);
    assert!(hits.iter().all(|h| h["chatId"] == "chat1"));
    assert!(hits[0]["snippet"].as_str().unwrap().contains("烏龍茶"));
    let title_hits = store.search_chats("晨報", 10);
    assert_eq!(title_hits.len(), 1);
    assert_eq!(title_hits[0]["role"], "title");
    assert!(store.search_chats("  ", 10).is_empty());
    assert!(store.search_chats("不存在的詞", 10).is_empty());
    assert_eq!(store.search_chats("烏龍茶", 1).len(), 1);
    let _ = effects::delete_dir_all(&dir);
}

#[test]
fn identity_validation_and_overview() {
    let (mut store, dir) = chat_with_msg();
    assert!(store.apply_identity(Some("  "), None, None, None).is_err());
    assert!(store.apply_identity(None, None, None, Some("neon")).is_err());
    store
        .apply_identity(Some("小喵"), Some("😺"), Some("溫暖簡潔"), Some("dark"))
        .unwrap();
    let id = store.identity_json();
    assert_eq!(id["assistantName"], "小喵");
    assert_eq!(id["theme"], "dark");

    store.db.goals.push(Goal { id: "g1".into(), title: "目標一".into(), status: "active".into(), ..Default::default() });
    store.db.goals.push(Goal { id: "g2".into(), title: "目標二".into(), status: "done".into(), ..Default::default() });
    store.db.inbox.clear(); store.db.inbox.push(InboxItem { id: "i1".into(), title: "通知".into(), read: false, ..Default::default() });
    store.db.feed.clear(); store.db.feed.push(FeedItem { id: "f1".into(), title: "Feed 一".into(), body: "內容".into(), ..Default::default() });
    store.db.schedules.clear(); store.db.schedules.push(Schedule {
        id: "s1".into(), name: "晨報".into(), enabled: true,
        next_run: Some(util::now_ms() + 3_600_000), ..Default::default()
    });
    let ov = store.overview_json(2);
    assert_eq!(ov["counts"]["activeGoals"], 1);
    assert_eq!(ov["counts"]["doneGoals"], 1);
    assert_eq!(ov["counts"]["unreadInbox"], 1);
    assert_eq!(ov["counts"]["pendingApprovals"], 2);
    assert_eq!(ov["latestFeed"][0]["title"], "Feed 一");
    assert_eq!(ov["upcomingSchedules"][0]["name"], "晨報");
    assert!(!ov["greeting"].as_str().unwrap().is_empty());
    // 全部標已讀
    assert_eq!(store.mark_inbox_read(None), 0);
    assert_eq!(store.overview_json(0)["counts"]["unreadInbox"], 0);
    let _ = effects::delete_dir_all(&dir);
}

#[test]
fn v05_seed_delete_reset_forget() {
    let (mut store, dir) = chat_with_msg();
    store.db.config.seeded_intro=false; store.db.feed.clear(); store.db.ideas.clear();
    store.seed_intro();
    assert_eq!(store.db.feed.len(),3);
    assert!(store.db.feed.iter().all(|f|f.category=="入門"));
    assert_eq!(store.db.ideas.len(),3);
    store.seed_intro(); assert_eq!(store.db.feed.len(),3); // 不重種
    // 刪自己訊息：chat_with_msg 有 user m1? 依 fixture 找 user 訊息
    let uid=store.db.chats[0].messages.iter().find(|m|m.role=="user").map(|m|m.id.clone());
    if let Some(uid)=uid{ assert!(store.delete_own_message("chat1",&uid).is_ok()); }
    let aid=store.db.chats[0].messages.iter().find(|m|m.role!="user").map(|m|m.id.clone());
    if let Some(aid)=aid{ assert!(store.delete_own_message("chat1",&aid).is_err()); }
    // forget
    effects::write_bytes(dir.join("MEMORY.md"),"喜歡烏龍茶\n其他事\n").unwrap();
    assert!(!store.forget_scan("烏龍茶").is_empty());
    assert!(store.forget_delete("烏龍茶")>=1);
    assert!(store.forget_scan("烏龍茶").iter().all(|v|v["where"]!="MEMORY.md"));
    store.reset_data();
    assert!(store.db.chats.is_empty() && store.db.feed.is_empty());
    let _ = effects::delete_dir_all(&dir);
}
fn temp_store(tag: &str) -> (Store, PathBuf) {
    let dir = effects::temp_dir().join(format!("meowse-v06-{}-{}", tag, util::new_id("t")));
    let store = Store::open(dir.clone());
    (store, dir)
}

#[test]
fn v06_tfidf_ranking_chinese_multiterm_and_cap() {
    let (store, dir) = temp_store("tfidf");
    // 相關文件：同時含烏龍茶+訂單且重複；不相關：只含常見詞
    let mut mem = String::from("# 記憶\n使用者喜歡喝茶\n今天天氣很好適合喝茶\n烏龍茶訂單已確認，烏龍茶訂單共三箱\n");
    for i in 0..150 { mem.push_str(&format!("烏龍茶紀錄第 {} 筆\n", i)); }
    effects::write_bytes(dir.join("MEMORY.md"), &mem).unwrap();
    let hits = store.memory_search("烏龍茶 訂單");
    assert!(!hits.is_empty());
    assert!(hits[0]["snippet"].as_str().unwrap().contains("訂單已確認"),
        "多詞相關文件應排第一，實際 {:?}", hits[0]);
    assert_eq!(hits[0]["method"], "tfidf-bigram");
    // cap：上限正確 + 截斷標示
    let (capped, truncated, total) = store.memory_search_limit("烏龍茶", 10);
    assert_eq!(capped.len(), 10);
    assert!(truncated && total > 100, "total={}", total);
    assert_eq!(capped[0]["truncated"], true);
    assert_eq!(capped[0]["totalMatches"], total);
    let hits100 = store.memory_search("烏龍茶");
    assert_eq!(hits100.len(), 100, "預設 cap 100 不可溢出（舊 bug 回 1095 筆）");
    // 英數詞 + 中文 bigram 分詞
    assert!(tokenize("Rust 排程工具").contains(&"rust".to_string()));
    assert!(tokenize("排程工具").contains(&"排程".to_string()));
    let _ = effects::delete_dir_all(&dir);
}

#[test]
fn v06_forget_deletes_goals_and_expanded_scope() {
    let (mut store, dir) = temp_store("forget");
    let kw = "秘密專案X";
    effects::write_bytes(dir.join("MEMORY.md"), format!("喜歡烏龍茶\n{} 的細節\n", kw)).unwrap();
    effects::ensure_dir_all(dir.join("workspace/spaces")).unwrap();
    effects::write_bytes(dir.join("workspace/spaces/note.md"), format!("{} 草稿\n保留行\n", kw)).unwrap();
    store.db.chats.push(Chat { id: "c1".into(), title: format!("{} 討論", kw),
        messages: vec![Msg { id: "m1".into(), role: "user".into(),
            text: format!("聊聊{}", kw), ..Default::default() }],
        draft: format!("{} 草稿", kw), ..Default::default() });
    store.db.goals.push(Goal { id: "g1".into(), title: format!("完成{}", kw),
        detail: "細節".into(), status: "active".into(), ..Default::default() });
    store.db.goals.push(Goal { id: "g2".into(), title: "保留目標".into(),
        logs: vec![json!({"ts":1,"text":format!("提到{}",kw)}), json!({"ts":2,"text":"正常日誌"})],
        status: "active".into(), ..Default::default() });
    store.db.ideas.push(Idea { id: "i1".into(), title: kw.into(), ..Default::default() });
    store.db.inbox.push(InboxItem { id: "n1".into(), title: kw.into(), ..Default::default() });
    store.db.schedules.push(Schedule { id: "s1".into(), name: "提醒".into(),
        prompt: format!("提醒{}", kw), enabled: true, ..Default::default() });
    let scan = store.forget_scan(kw);
    assert!(scan.iter().any(|m| m["where"] == "Goals" && m["action"] == "刪除整個目標"), "scan: {:?}", scan);
    assert!(scan.iter().any(|m| m["where"].as_str().unwrap_or("").starts_with("排程")));
    assert!(scan.iter().any(|m| m["where"].as_str().unwrap_or("").contains("workspace/spaces")));
    let report = store.forget_delete_report(kw);
    assert!(report["removed"].as_u64().unwrap() >= 8, "report: {}", report);
    assert_eq!(report["remaining"], 0, "擴大範圍重掃應為 0，殘留 {:?}", report["residual"]);
    assert!(store.db.goals.iter().all(|g| g.id != "g1"), "Goals 副本真刪");
    assert_eq!(store.db.goals[0].logs.len(), 1, "只刪命中 log");
    let sc = store.db.schedules.iter().find(|x| x.id == "s1").unwrap();
    assert!(!sc.enabled && !sc.prompt.contains(kw));
    assert_eq!(store.db.chats[0].title, "（已忘記）");
    assert!(store.db.ideas.iter().all(|i| !i.title.contains(kw)) && store.db.inbox.iter().all(|i| !i.title.contains(kw)));
    let _ = effects::delete_dir_all(&dir);
}

#[test]
fn v06_proactive_gate_quiet_mute_off_cap_and_seed() {
    let (mut store, dir) = temp_store("gate");
    // seed：巡邏早/午/晚 + feed + ideas + extract 預設啟用，flag 防復活
    let cats: Vec<String> = store.db.schedules.iter().map(schedule_category).collect();
    for c in ["patrol", "feed", "ideas", "memory-extract"] {
        assert!(cats.iter().any(|x| x == c), "缺 seed 分類 {}", c);
    }
    assert_eq!(cats.iter().filter(|c| *c == "patrol").count(), 3);
    assert!(store.db.schedules.iter().filter(|s| is_proactive_category(&schedule_category(s))).all(|s| s.enabled));
    assert!(store.db.inbox.iter().any(|i| i.source == "proactive-seed"), "首次 seed 要 Inbox 告知");
    store.db.schedules.retain(|s| schedule_category(s) != "patrol");
    assert!(store.seed_proactive().is_empty(), "刪掉不復活");
    // 免打擾：22:00-08:00，本地 23:30 不通知、10:00 通知
    store.db.config.quiet_hours = "22:00-08:00".into();
    store.db.config.notifications = true;
    let offset = store.db.config.timezone_offset_minutes;
    let night = util::ms_from_civil(2026, 12, 20, 23, 30, offset);
    let day = util::ms_from_civil(2026, 12, 20, 10, 0, offset);
    assert!(in_quiet_hours("22:00-08:00", night, offset));
    assert!(!in_quiet_hours("22:00-08:00", day, offset));
    assert!(!store.should_notify(night), "免打擾不發瀏覽器通知");
    assert!(store.should_notify(day));
    // mute 目標跳過 check-in
    store.db.goals.push(Goal { id: "gm".into(), title: "靜音目標".into(),
        status: "active".into(), muted: true, ..Default::default() });
    let checkin = Schedule { id: "sc".into(), name: "目標 check-in：靜音目標".into(),
        goal_id: "gm".into(), category: "goal-checkin".into(), ..Default::default() };
    assert!(store.proactive_gate(&checkin, day, false).unwrap_err().contains("靜音"));
    // proactive 關閉巡邏不跑
    let patrol = Schedule { id: "sp".into(), name: "主動巡視（早）".into(),
        category: "patrol".into(), ..Default::default() };
    store.db.config.proactive_enabled = false;
    assert!(store.proactive_gate(&patrol, day, false).is_err());
    // frequency cap：low 每日 1 次
    store.db.config.proactive_enabled = true;
    store.db.config.proactive_frequency = "low".into();
    store.db.patrol_day = String::new(); store.db.patrol_count = 0; store.db.proactive_day = String::new(); store.db.proactive_counts.clear();
    assert!(store.proactive_gate(&patrol, day, false).is_ok());
    assert!(store.proactive_gate(&patrol, day, false).unwrap_err().contains("上限"));
    assert_eq!(patrol_daily_cap("low"), 1);
    assert_eq!(patrol_daily_cap("medium"), 3, "medium 對齊早午晚三巡邏");
    assert_eq!(patrol_daily_cap("high"), 6);
    // topics 注入
    store.db.config.proactive_topics = "目標逾期".into();
    let augmented = store.augment_proactive_prompt(&patrol, "巡視");
    assert!(augmented.contains("目標逾期"));
    // feed brief+taste 真值注入 / ideas 去重清單注入
    store.db.config.feed_prompt = "AI 半導體".into();
    store.db.taste.push(json!({"ts":1,"kind":"love","title":"晶片新聞"}));
    let feed_sched = Schedule { category: "feed".into(), ..Default::default() };
    let fp = store.augment_proactive_prompt(&feed_sched, "產生 Feed");
    assert!(fp.contains("AI 半導體") && fp.contains("晶片新聞") && fp.contains("目標逾期"), "{}", fp);
    store.db.ideas.push(Idea { id: "ix".into(), title: "既有想法".into(), ..Default::default() });
    let ideas_sched = Schedule { category: "ideas".into(), ..Default::default() };
    let ip = store.augment_proactive_prompt(&ideas_sched, "策展");
    assert!(ip.contains("既有想法"));
    let _ = effects::delete_dir_all(&dir);
}

#[test]
fn v06_injection_quota_tail_index_rules_first() {
    let (store, dir) = temp_store("inject");
    let mut mem = String::from("# MEMORY\n");
    for i in 0..300 { mem.push_str(&format!("舊事實第 {} 條，填充填充填充\n", i)); }
    mem.push_str("最新事實：使用者改喝綠茶\n");
    effects::write_bytes(dir.join("MEMORY.md"), &mem).unwrap();
    effects::write_bytes(dir.join("memory/people/mom.md"), "# 媽媽\n喜歡園藝\n").unwrap();
    effects::write_bytes(dir.join("memory/groups/team.md"), "# 團隊\n每週站會\n").unwrap();
    let prompt = store.system_prompt();
    assert!(prompt.find("記憶與工具規則").unwrap() < prompt.find("MEMORY.md").unwrap(),
        "規則段最前");
    assert!(prompt.contains("最新事實：使用者改喝綠茶"), "超額保尾段新事實");
    assert!(prompt.contains("過長已截斷"), "截斷要標示");
    assert!(prompt.contains("memory/people/mom.md"), "people INDEX 注入");
    assert!(prompt.contains("memory/groups/team.md"), "groups INDEX 注入");
    assert!(effects::path_exists(&(dir.join("memory/people/INDEX.md"))), "INDEX 自動生成寫檔");
    assert!(prompt.contains("IDENTITY.md"), "IDENTITY 納入注入");
    let _ = effects::delete_dir_all(&dir);
}

#[test]
fn v06_extract_dedupe_and_memory_save_exists() {
    let (mut store, dir) = temp_store("extract");
    let facts = vec!["使用者喜歡烏龍茶".to_string(), "每週五做回顧".to_string()];
    let (added, skipped) = store.append_extracted_facts(&facts, "chat-123");
    assert_eq!((added, skipped), (2, 0));
    let (added2, skipped2) = store.append_extracted_facts(&facts, "chat-123");
    assert_eq!((added2, skipped2), (0, 2), "萃取去重");
    let daily = effects::read_string(dir.join(format!("memory/{}.md",
        util::date_key(util::now_ms(), store.db.config.timezone_offset_minutes)))).unwrap();
    assert!(daily.contains("chat-123"), "附來源對話 id");
    let r = store.memory_save("使用者喜歡烏龍茶", "memory", "對話");
    assert_eq!(r["exists"], true);
    let _ = effects::delete_dir_all(&dir);
}

#[test]
fn v06_quiet_review_due_and_patrol_diff() {
    let (mut store, dir) = temp_store("quiet");
    let now = util::now_ms();
    store.db.config.quiet_hours = "00:00-00:00".into();
    store.db.chats.push(Chat { id: "c1".into(), title: "聊".into(),
        updated_at: now - 5 * 3_600_000, ..Default::default() });
    assert!(store.quiet_review_due(now).is_ok(), "閒置 >4h 應到期");
    store.mark_quiet_review(now);
    assert!(store.quiet_review_due(now).is_err(), "同閒置期只跑一次");
    // 免打擾擋
    store.db.last_quiet_review_at = 0;
    store.db.config.quiet_hours = "00:00-23:59".into();
    assert!(store.quiet_review_due(now).is_err());
    // patrol diff
    let snap1 = store.patrol_snapshot();
    assert!(Store::patrol_diff_summary(&snap1, &snap1).is_empty(), "無變化 diff 空");
    store.db.goals.push(Goal { id: "g9".into(), title: "新目標".into(),
        status: "active".into(), ..Default::default() });
    let snap2 = store.patrol_snapshot();
    assert!(!Store::patrol_diff_summary(&snap1, &snap2).is_empty(), "有變化 diff 非空");
    let _ = effects::delete_dir_all(&dir);
}

#[test]
fn v07_cap_parent_why_tracking() {
    let (mut store, dir) = temp_store("v07");
    // cap：medium 巡邏 3 次全過（早午晚）、第 4 次擋；feed/ideas/extract 也計入
    store.db.config.proactive_enabled = true;
    store.db.config.proactive_frequency = "medium".into();
    let day = util::ms_from_civil(2026, 12, 20, 10, 0,
        store.db.config.timezone_offset_minutes);
    let patrol = Schedule { category: "patrol".into(), ..Default::default() };
    for _ in 0..3 {
        assert!(store.proactive_gate(&patrol, day, false).is_ok(),
            "medium 早午晚三巡邏不應被 cap 跳過");
    }
    assert!(store.proactive_gate(&patrol, day, false).unwrap_err().contains("上限"));
    assert!(store.proactive_gate(&patrol, day, true).is_ok(), "manual 不受 cap");
    for cat in ["feed", "ideas", "memory-extract"] {
        let sched = Schedule { category: cat.into(), ..Default::default() };
        assert!(store.proactive_gate(&sched, day, false).is_ok());
        assert!(store.proactive_gate(&sched, day, false).is_ok());
        assert!(store.proactive_gate(&sched, day, false).is_err(),
            "{} 應計入頻率上限", cat);
    }
    assert_eq!(proactive_daily_cap("medium", "feed"), 2);
    assert_eq!(patrol_daily_cap("medium"), 3);
    // parent 驗證
    store.db.goals.push(Goal { id: "ga".into(), title: "A".into(), ..Default::default() });
    store.db.goals.push(Goal { id: "gb".into(), title: "B".into(),
        parent_id: "ga".into(), ..Default::default() });
    assert!(validate_goal_parent(&store.db.goals, "gc", "ga").is_ok());
    assert!(validate_goal_parent(&store.db.goals, "gc", "").is_ok());
    assert!(validate_goal_parent(&store.db.goals, "gc", "nope").is_err());
    assert!(validate_goal_parent(&store.db.goals, "ga", "gb").is_err(), "循環");
    assert!(validate_goal_parent(&store.db.goals, "ga", "ga").is_err(), "自己");
    // why 真內容
    let why = feed_why("少寫 crypto", "半導體",
        &[json!({"kind":"delete","title":"幣圈新聞"})], "排程");
    assert!(why.contains("少寫 crypto") && why.contains("delete:幣圈新聞")
        && why.contains("半導體") && why.contains("排程"), "{}", why);
    // tracking 逾期計算
    let t = Tracking { id: "t1".into(), title: "x".into(), status: "active".into(),
        due_at: Some(1000), ..Default::default() };
    assert_eq!(t.effective_status(2000), "overdue");
    assert_eq!(t.to_json(2000)["overdue"], true);
    let done = Tracking { status: "done".into(), due_at: Some(1000), ..Default::default() };
    assert_eq!(done.effective_status(2000), "done");
    let _ = effects::delete_dir_all(&dir);
}
