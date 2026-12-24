//! v0.23 驗證層 5a：design by contract + invariant（store/app 不變量）。
//! 每條測試 = 一條合約：前置條件成立時，後置條件/不變量必須成立。
//! 糾正先變檢查：之後抓到同類 bug，先在這裡加一條會 fail 的合約再修。
//! 合約清單（與 formal/ 狀態機互補：那邊守狀態轉移，這邊守資料層）：
//!  I1 Config 預設值安全（憑證填寫 deny、進階功能預設隱藏、本地核准預設關）
//!  I2 Store save/reopen roundtrip：chat id 唯一、turn_state 值域、seq 不倒退
//!  I3 chat_fingerprint：turn_state/client_id 變更必改指紋；draft 不進指紋
//!  I4 safe_path：任何穿越/絕對路徑/磁碟前綴都拒絕，合法相對路徑落在 home 內
//!  I5 goal parent：自指/缺失/循環一律拒絕，合法鏈接受
//!  I6 Always allow：同 scope 去重、撤銷回報真實、清歷史留一筆清除紀錄
//!  I7 retention 上限：feed/inbox/run_history 不無界成長，未讀 inbox 不被清掉
use std::collections::HashSet;
use std::path::PathBuf;

use meowse::store::{
    chat_fingerprint, validate_goal_parent, Chat, Config, FeedItem, Goal, InboxItem, Msg,
    Schedule, Store,
};
use meowse::util;

fn tmp_home(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("meowse-v23inv-{}-{}", tag, util::new_id("t")));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn i1_config_defaults_are_safe() {
    let c = Config::default();
    // 憑證填寫永不自動：預設 deny（allow/ask 都算違約）
    assert_eq!(c.browser_credential_fill, "deny");
    // 本地核准預設關（公司離線前提）；權限控管只管 Network 分享
    assert!(!c.local_approval);
    // 進階功能缺鍵 = 隱藏（v0.22 收斂），未知鍵也隱藏
    for k in ["feedIdeas", "workflowEditor", "notifyChannels", "manualModelMode", "databases"] {
        assert!(!c.advanced_enabled(k), "{k} 預設應隱藏");
    }
    assert!(!c.advanced_enabled("no-such-key"));
    // 綁定位址只允許兩個合法值之一
    assert!(["0.0.0.0", "127.0.0.1"].contains(&c.bind_addr.as_str()));
}

#[test]
fn i2_store_roundtrip_preserves_invariants() {
    let home = tmp_home("roundtrip");
    let seq_before;
    {
        let mut store = Store::open(home.clone());
        for (id, turn) in [("chat-a", ""), ("chat-b", "running"), ("chat-c", "interrupted")] {
            store.db.chats.push(Chat {
                id: id.into(),
                title: id.into(),
                turn_state: turn.into(),
                messages: vec![Msg {
                    id: format!("{id}-m1"),
                    role: "user".into(),
                    text: "hi".into(),
                    client_id: format!("{id}-client"),
                    ..Default::default()
                }],
                ..Default::default()
            });
        }
        store.try_save().expect("save 應成功");
        seq_before = store.db.seq;
    }
    let store = Store::open(home.clone());
    let ids: HashSet<&str> = store.db.chats.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(ids.len(), store.db.chats.len(), "chat id 必須唯一");
    for c in &store.db.chats {
        assert!(
            ["", "running", "interrupted"].contains(&c.turn_state.as_str()),
            "turn_state 值域違約: {:?}",
            c.turn_state
        );
        // 冪等鍵：同一 chat 內 client_id（非空）唯一，否則重送判定會誤判
        let cids: HashSet<&str> = c
            .messages
            .iter()
            .map(|m| m.client_id.as_str())
            .filter(|s| !s.is_empty())
            .collect();
        assert_eq!(
            cids.len(),
            c.messages.iter().filter(|m| !m.client_id.is_empty()).count(),
            "client_id 在 chat 內必須唯一"
        );
    }
    assert!(store.db.seq >= seq_before, "journal seq 不可倒退");
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn i3_chat_fingerprint_tracks_persisted_fields() {
    let base = Chat {
        id: "c1".into(),
        messages: vec![Msg { id: "m1".into(), client_id: "k1".into(), ..Default::default() }],
        ..Default::default()
    };
    let fp = chat_fingerprint(&base);
    // turn_state 變更必須改指紋（否則 interrupted 標記不會落盤，S-13 同類）
    let mut changed = base.clone();
    changed.turn_state = "interrupted".into();
    assert_ne!(chat_fingerprint(&changed), fp, "turn_state 必須進指紋");
    // client_id 變更必須改指紋（冪等鍵落盤前提）
    let mut changed = base.clone();
    changed.messages[0].client_id = "k2".into();
    assert_ne!(chat_fingerprint(&changed), fp, "client_id 必須進指紋");
    // draft 走 sidecar、刻意不進指紋（autosave 不觸發整段 upsert）
    let mut changed = base.clone();
    changed.draft = "草稿".into();
    assert_eq!(chat_fingerprint(&changed), fp, "draft 不應進指紋（sidecar 設計）");
}

#[test]
fn i4_safe_path_rejects_escape() {
    let home = tmp_home("safepath");
    let store = Store::open(home.clone());
    for bad in ["../outside.txt", "a/../../outside.txt", "/etc/passwd", "", "C:/windows/x"] {
        assert!(store.safe_path(bad).is_none(), "應拒絕: {bad:?}");
    }
    let ok = store.safe_path("workspace/notes/a.md").expect("合法相對路徑應接受");
    let home_canon = std::fs::canonicalize(&home).unwrap();
    assert!(ok.starts_with(&home_canon), "結果必須落在 home 內: {ok:?}");
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn i5_goal_parent_contract() {
    let goals = vec![
        Goal { id: "g1".into(), ..Default::default() },
        Goal { id: "g2".into(), parent_id: "g1".into(), ..Default::default() },
    ];
    assert!(validate_goal_parent(&goals, "g3", "").is_ok(), "無 parent 合法");
    assert!(validate_goal_parent(&goals, "g3", "g2").is_ok(), "合法鏈接受");
    assert!(validate_goal_parent(&goals, "g1", "g1").is_err(), "自指拒絕");
    assert!(validate_goal_parent(&goals, "g3", "missing").is_err(), "缺失 parent 拒絕");
    assert!(validate_goal_parent(&goals, "g1", "g2").is_err(), "循環拒絕");
}

#[test]
fn i6_always_allow_and_history_contract() {
    let home = tmp_home("allow");
    let mut store = Store::open(home.clone());
    let scope = "shell:ls";
    assert!(!store.has_always_allow(scope));
    assert!(!store.has_always_allow(""), "空 scope 永遠不授權");
    let g1 = store.grant_always_allow(scope, "test");
    let g2 = store.grant_always_allow(scope, "test");
    assert_eq!(g1["id"], g2["id"], "同 scope 去重，回傳同一 grant");
    assert!(store.has_always_allow(scope));
    assert!(store.revoke_always_allow(scope), "撤銷存在者回 true");
    assert!(!store.revoke_always_allow(scope), "重複撤銷回 false，不假裝成功");
    assert!(!store.has_always_allow(scope));

    store.record_approval("t", "cmd", "approved", "test", "", "");
    let cleared = store.clear_approval_history("test");
    assert!(cleared >= 1);
    assert_eq!(store.db.approval_history.len(), 1, "清完留一筆清除紀錄");
    assert_eq!(store.db.approval_history[0]["decision"], "cleared");
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn i7_retention_caps_growth_keeps_unread() {
    let home = tmp_home("retention");
    let mut store = Store::open(home.clone());
    store.db.feed = (0..400)
        .map(|i| FeedItem { id: format!("f{i}"), ..Default::default() })
        .collect();
    // 1500 已讀 + 10 未讀：上限 1000，未讀全留
    store.db.inbox = (0..1500)
        .map(|i| InboxItem { id: format!("in{i}"), read: true, ..Default::default() })
        .chain((0..10).map(|i| InboxItem { id: format!("un{i}"), read: false, ..Default::default() }))
        .collect();
    store.db.schedules.push(Schedule {
        id: "s1".into(),
        run_history: (0..50).map(|i| serde_json::json!({"ts": i})).collect(),
        ..Default::default()
    });
    store.enforce_retention();
    assert!(store.db.feed.len() <= 300, "feed 上限 300");
    assert!(store.db.inbox.len() <= 1000, "inbox 上限 1000");
    assert_eq!(store.db.inbox.iter().filter(|i| !i.read).count(), 10, "未讀不可被清");
    assert!(store.db.schedules[0].run_history.len() <= 30, "run_history 上限 30");
    let _ = std::fs::remove_dir_all(&home);
}
