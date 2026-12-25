//! v0.24.2 資料自動 migration：歷版形狀 fixtures（合成資料、無密鑰）
//! -> 啟動自動備份/遷移/驗證，資料完整；冪等、中斷恢復、回滾、
//! 損壞不覆寫、未來版本/未知 op 唯讀保護（降版不毀資料）。
use meowse::store::{run_startup_migration, MigrationStatus, Store, CURRENT_DATA_VERSION};
use serde_json::{json, Value};
use std::path::PathBuf;

fn temp_home(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "meowse-v242-{}-{}-{}",
        tag,
        std::process::id(),
        meowse::util::now_ms()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn journal_line(seq: u64, ops: Value) -> String {
    let payload = json!({"seq": seq, "ops": ops}).to_string();
    format!("{:08x} {}\n", meowse::util::crc32(payload.as_bytes()), payload)
}

fn write_snapshot(home: &PathBuf, db: Value, seq: u64, with_meta: bool) {
    let mut db = db;
    db["_seq"] = json!(seq);
    let bytes = db.to_string();
    std::fs::write(home.join("data.json"), &bytes).unwrap();
    if with_meta {
        // 舊版 meta 形狀：只有 v/seq/snapshotHash，無 dataVersion
        let meta = json!({"v": 8, "seq": seq,
            "snapshotHash": format!("{:016x}", meowse::util::fnv1a64(bytes.as_bytes()))});
        std::fs::write(home.join("data.meta.json"), meta.to_string()).unwrap();
    }
}

fn base_config(extra: Value) -> Value {
    let mut cfg = json!({"assistantName": "喵斯", "seededIntro": true,
        "seededProactive": true, "onboarded": true});
    for (k, v) in extra.as_object().unwrap() {
        cfg[k] = v.clone();
    }
    cfg
}

fn assert_migrated(home: &PathBuf, expect_chats: usize, expect_msgs: usize) {
    let meta: Value =
        serde_json::from_str(&std::fs::read_to_string(home.join("data.meta.json")).unwrap())
            .unwrap();
    assert_eq!(meta["dataVersion"], json!(CURRENT_DATA_VERSION), "版本標記須升級");
    assert!(home.join("DATA-VERSION.txt").exists(), "降版警告標記須存在");
    let report = meowse::store::data_version_report(home);
    assert_eq!(report["dataVersion"], json!(CURRENT_DATA_VERSION));
    let backup = report["latestMigrationBackup"].as_str().unwrap();
    assert!(PathBuf::from(backup).join("manifest.json").exists(), "遷移備份須存在");
    let db = meowse::store::load_db_readonly(home).unwrap();
    assert_eq!(db.chats.len(), expect_chats);
    assert_eq!(
        db.chats.iter().map(|c| c.messages.len()).sum::<usize>(),
        expect_msgs
    );
}

#[test]
fn v016_shape_migrates_with_data_intact() {
    // v0.16：journal entity op；config 無 avatar/localApproval/network/
    // advancedFeatures/bindAddr；Db 無 connections；chat 無 turnState
    let home = temp_home("v016");
    write_snapshot(&home, json!({"config": base_config(json!({})),
        "chats": [{"id": "c1", "title": "公司對話", "messages": [
            {"id": "m1", "role": "user", "text": "第一則"}]}],
        "goals": [{"id": "g1", "title": "目標一"}],
        "schedules": [{"id": "s1", "name": "晨報", "kind": "cron", "expr": "30 8 * * *"}],
        "claims": [{"id": "cl1", "text": "記住的事", "status": "active"}]}), 1, true);
    std::fs::write(home.join("data.journal.jsonl"), journal_line(2, json!([
        {"op": "upsert", "coll": "inbox", "v": {"id": "i1", "title": "通知", "body": "內容"}}
    ]))).unwrap();
    let out = run_startup_migration(&home);
    assert_eq!(out.status, MigrationStatus::Migrated);
    assert_eq!(out.from_version, 2);
    assert_migrated(&home, 1, 1);
    let store = Store::open(home.clone());
    assert_eq!(store.db.inbox.len(), 1, "journal 重播資料須保留");
    assert_eq!(store.db.goals[0].title, "目標一");
    assert_eq!(store.db.schedules[0].name, "晨報");
    assert_eq!(store.db.claims.len(), 1);
    assert_eq!(store.db.config.bind_addr, "0.0.0.0", "新欄位預設補齊");
    assert_eq!(store.persist_stats()["dataVersion"], json!(CURRENT_DATA_VERSION));
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn v019_shape_with_connections_migrates() {
    // v0.19：有 avatar/localApproval/network/connections，無 advanced/bindAddr
    let home = temp_home("v019");
    write_snapshot(&home, json!({"config": base_config(json!({
            "avatar": {"color": "blue"}, "localApproval": false,
            "networkPeerId": "peer-a", "networkOwnerName": "同事甲"})),
        "chats": [{"id": "c1", "title": "對話", "messages": []}],
        "connections": [{"id": "n1", "peerId": "peer-b", "ownerName": "同事乙",
            "endpoint": "http://192.168.1.20:7788", "rule": "ask", "secretRef": ""}],
        "networkInvites": []}), 0, true);
    std::fs::write(home.join("data.journal.jsonl"), "").unwrap();
    let out = run_startup_migration(&home);
    assert_eq!(out.status, MigrationStatus::Migrated);
    assert_migrated(&home, 1, 0);
    let store = Store::open(home.clone());
    assert_eq!(store.db.connections.len(), 1, "連線資料須保留");
    assert_eq!(store.db.connections[0]["ownerName"], json!("同事乙"));
    assert_eq!(store.db.config.network_peer_id, "peer-a");
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn v022_shape_with_turn_state_and_drafts_migrates() {
    // v0.22：advancedFeatures/turnState/clientId；drafts sidecar 已存在
    let home = temp_home("v022");
    write_snapshot(&home, json!({"config": base_config(json!({
            "advancedFeatures": {"feedIdeas": true}})),
        "chats": [{"id": "c1", "title": "延續對話", "turnState": "interrupted",
            "draft": "快照草稿", "messages": [
            {"id": "m1", "role": "assistant", "text": "回覆", "clientId": "ck1"}]}]}), 3, true);
    std::fs::write(home.join("data.journal.jsonl"), journal_line(4, json!([
        {"op": "field", "name": "pinnedFiles", "v": ["workspace/library/a.md"]}
    ]))).unwrap();
    std::fs::write(home.join("drafts.json"), json!({"c1": "sidecar 草稿"}).to_string()).unwrap();
    let out = run_startup_migration(&home);
    assert_eq!(out.status, MigrationStatus::Migrated);
    assert_migrated(&home, 1, 1);
    let store = Store::open(home.clone());
    assert_eq!(store.db.pinned_files, vec!["workspace/library/a.md".to_string()]);
    assert!(store.db.config.advanced_enabled("feedIdeas"));
    assert_eq!(store.db.chats[0].draft, "sidecar 草稿", "sidecar 草稿優先、不被覆蓋");
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn v0240_and_v0241_journal_shapes_migrate() {
    // v0.24.0 entity op 與 v0.24.1 訊息級 op 都要完整遷移
    for (tag, ops, from) in [
        ("v0240", json!([{"op": "upsert", "coll": "chats", "v": {
            "id": "c1", "title": "整段", "messages": [
                {"id": "m1", "role": "user", "text": "整段訊息"}]}}]), 2u64),
        ("v0241", json!([
            {"op": "chat-meta", "v": {"id": "c1", "title": "改名後", "messages": []}},
            {"op": "msg-upsert", "chatId": "c1", "v":
                {"id": "m2", "role": "assistant", "text": "訊息級新增"}}]), 3u64),
    ] {
        let home = temp_home(tag);
        write_snapshot(&home, json!({"config": base_config(json!({})),
            "chats": [{"id": "c1", "title": "原標題", "messages": [
                {"id": "m1", "role": "user", "text": "原始訊息"}]}]}), 1, true);
        std::fs::write(home.join("data.journal.jsonl"), journal_line(2, ops)).unwrap();
        let out = run_startup_migration(&home);
        assert_eq!(out.status, MigrationStatus::Migrated, "{}", tag);
        assert_eq!(out.from_version, from, "{}", tag);
        let db = meowse::store::load_db_readonly(&home).unwrap();
        if tag == "v0241" {
            assert_eq!(db.chats[0].title, "改名後");
            assert_eq!(db.chats[0].messages.len(), 2, "訊息級 op 資料須進快照");
            assert_eq!(db.chats[0].messages[1].text, "訊息級新增");
        } else {
            assert_eq!(db.chats[0].messages[0].text, "整段訊息");
        }
        // 遷移後 journal 已清空：舊版至少能讀快照（降版不遺失已遷移資料）
        assert_eq!(std::fs::read(home.join("data.journal.jsonl")).unwrap().len(), 0);
        let _ = std::fs::remove_dir_all(&home);
    }
}

#[test]
fn legacy_snapshot_only_and_sidecars_backed_up() {
    // <=v0.7 純快照 + sidecar 設定/vault（原樣備份、不改寫）
    let home = temp_home("legacy");
    write_snapshot(&home, json!({"config": base_config(json!({
            "proactiveFrequency": "weekly"})),
        "chats": [{"id": "c1", "title": "舊", "draft": "舊草稿", "messages": []}]}), 0, false);
    std::fs::write(home.join("v11-settings.json"), json!({"ntfy": {"enabled": false}}).to_string()).unwrap();
    std::fs::write(home.join("vault.enc.json"), json!({"format": "synthetic-envelope"}).to_string()).unwrap();
    std::fs::create_dir_all(home.join("workspace/spaces")).unwrap();
    std::fs::write(home.join("workspace/spaces/demo.html"), "<html>space</html>").unwrap();
    std::fs::write(home.join("MEMORY.md"), "# 記憶\n").unwrap();
    let out = run_startup_migration(&home);
    assert_eq!(out.status, MigrationStatus::Migrated);
    assert_eq!(out.from_version, 1);
    let backup = out.backup_dir.unwrap();
    assert!(backup.join("v11-settings.json").exists(), "sidecar 須備份");
    assert!(backup.join("vault.enc.json").exists(), "vault 須原樣備份");
    assert_eq!(
        std::fs::read_to_string(home.join("workspace/spaces/demo.html")).unwrap(),
        "<html>space</html>", "Space 資料不動");
    assert_eq!(std::fs::read_to_string(home.join("MEMORY.md")).unwrap(), "# 記憶\n");
    let store = Store::open(home.clone());
    assert_eq!(store.db.config.proactive_frequency, "low", "舊頻率值正規化");
    assert_eq!(store.db.chats[0].draft, "舊草稿", "快照草稿併入 sidecar 後仍在");
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn future_version_and_unknown_op_are_read_only_protected() {
    // 降版保護：新格式資料被本版（相對舊版）開啟時不毀資料
    let home = temp_home("future");
    write_snapshot(&home, json!({"config": base_config(json!({})),
        "chats": [{"id": "c1", "title": "未來", "messages": []}],
        "futureField": {"x": 1}}), 5, false);
    let meta = json!({"v": 9, "dataVersion": CURRENT_DATA_VERSION + 1, "seq": 5,
        "snapshotHash": "0000000000000000"});
    std::fs::write(home.join("data.meta.json"), meta.to_string()).unwrap();
    std::fs::write(home.join("data.journal.jsonl"), "").unwrap();
    let before = std::fs::read(home.join("data.json")).unwrap();
    let store = Store::open(home.clone());
    assert!(store.is_read_only_corrupt(), "未來版本須唯讀保護");
    assert!(store.try_save().is_err(), "唯讀保護拒絕覆寫");
    assert_eq!(std::fs::read(home.join("data.json")).unwrap(), before, "原檔不動");
    assert!(store.last_save_error().unwrap().contains("更新版"));
    let _ = std::fs::remove_dir_all(&home);

    let home = temp_home("unknown-op");
    write_snapshot(&home, json!({"config": base_config(json!({})),
        "chats": [{"id": "c1", "title": "對話", "messages": []}]}), 1, true);
    let journal = journal_line(2, json!([{"op": "future-op", "v": {"x": 1}}]));
    std::fs::write(home.join("data.journal.jsonl"), &journal).unwrap();
    let store = Store::open(home.clone());
    assert!(store.is_read_only_corrupt(), "未知 op 須唯讀保護");
    assert_eq!(
        std::fs::read_to_string(home.join("data.journal.jsonl")).unwrap(),
        journal, "journal 不得被截斷");
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn corrupt_snapshot_not_overwritten_and_fresh_install_stamped() {
    let home = temp_home("corrupt");
    std::fs::write(home.join("data.json"), b"{not json").unwrap();
    let store = Store::open(home.clone());
    assert!(store.is_read_only_corrupt());
    assert_eq!(std::fs::read(home.join("data.json")).unwrap(), b"{not json",
        "損壞原檔不得覆寫");
    let _ = std::fs::remove_dir_all(&home);

    let home = temp_home("fresh");
    let store = Store::open(home.clone());
    assert!(!store.is_read_only_corrupt());
    let report = meowse::store::data_version_report(&home);
    assert_eq!(report["dataVersion"], json!(CURRENT_DATA_VERSION));
    assert_eq!(report["migrationBackupCount"], json!(0), "全新安裝不建遷移備份");
    // 重複啟動冪等：不重跑、不建備份
    drop(store);
    let _store2 = Store::open(home.clone());
    let report2 = meowse::store::data_version_report(&home);
    assert_eq!(report2["migrationBackupCount"], json!(0));
    let _ = std::fs::remove_dir_all(&home);
}
