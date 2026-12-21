//! v0.15 品質版（store/util/workflow 寫入）測試：
//! S-12 save 誠實化（try_save / last_save_error、磁碟滿模擬）、
//! S-9 atomic_write 並行同路徑不互撞、
//! S-13 chat_fingerprint 欄位覆蓋自動檢查 + last_read_at 落盤、
//! S-8 workflow 並行 set_state 不互覆、S-10 sidecar 壞檔備份。
//! 硬規則：不含任何敏感字面量，值一律執行期產生。

use std::path::PathBuf;

use meowse::store::{
    chat_fingerprint, load_db_readonly, Chat, Msg, Step, Store,
    CHAT_FINGERPRINT_FIELDS, JOURNAL_FILE, MSG_FINGERPRINT_FIELDS, STEP_FINGERPRINT_FIELDS,
};
use meowse::util;
use meowse::v12::{
    load_v12_settings, load_workflows, save_workflows, update_workflows,
    workflow_set_step_state, WorkflowRun, WorkflowStore,
};
use serde_json::{json, Value};

fn tmp_home(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("meowse-v15-{}-{}", tag, util::new_id("t")));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn bak_files(dir: &PathBuf, prefix: &str) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.file_name()
                .map(|n| n.to_string_lossy().starts_with(prefix))
                .unwrap_or(false)
        })
        .collect();
    out.sort();
    out
}

// ---------- S-9：atomic_write 並行寫同一路徑 ----------

#[test]
fn atomic_write_concurrent_same_path_no_corruption() {
    let home = tmp_home("atomic");
    let path = home.join("settings.json");
    let payloads: Vec<String> = (0..8)
        .map(|i| format!("{{\"writer\":{},\"pad\":\"{}\"}}", i, "x".repeat(4096)))
        .collect();
    let mut handles = Vec::new();
    for payload in &payloads {
        let path = path.clone();
        let payload = payload.clone();
        handles.push(std::thread::spawn(move || {
            for _ in 0..50 {
                util::atomic_write(&path, payload.as_bytes()).unwrap();
            }
        }));
    }
    for h in handles {
        h.join().unwrap();
    }
    let final_text = std::fs::read_to_string(&path).unwrap();
    assert!(
        payloads.contains(&final_text),
        "最終內容必須是某個寫者的完整 payload，不得互撞拼接"
    );
    // 不留暫存檔
    let leftovers: Vec<_> = std::fs::read_dir(&home)
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().contains(".tmp"))
        .collect();
    assert!(leftovers.is_empty(), "暫存檔殘留：{:?}", leftovers);
}

// ---------- S-10：sidecar 壞檔備份 helper ----------

#[test]
fn sidecar_corrupt_file_backed_up_not_silently_reset() {
    let home = tmp_home("sidecar");
    let path = home.join("side.json");
    // 不存在：預設值、不備份
    let v: Value = util::load_json_sidecar_or_default(&path);
    assert_eq!(v, Value::Null);
    assert!(bak_files(&home, "side.json.bak-").is_empty());
    // 損壞：備份壞檔（內容保留）、原位移除、回預設
    std::fs::write(&path, "{not json!!").unwrap();
    let v: Value = util::load_json_sidecar_or_default(&path);
    assert_eq!(v, Value::Null);
    let baks = bak_files(&home, "side.json.bak-");
    assert_eq!(baks.len(), 1, "壞檔應備份一份：{:?}", baks);
    assert_eq!(std::fs::read_to_string(&baks[0]).unwrap(), "{not json!!");
    assert!(!path.exists(), "壞檔應離開原位，下次 load 不重複備份");
    // 再次 load 不產生第二份備份
    let _: Value = util::load_json_sidecar_or_default(&path);
    assert_eq!(bak_files(&home, "side.json.bak-").len(), 1);
    // 正常檔照常讀
    std::fs::write(&path, "{\"a\":1}").unwrap();
    let v: Value = util::load_json_sidecar_or_default(&path);
    assert_eq!(v["a"], 1);
}

#[test]
fn v12_settings_corrupt_backed_up() {
    let home = tmp_home("v12settings");
    std::fs::write(home.join("v12.json"), "[[[broken").unwrap();
    let s = load_v12_settings(&home);
    assert_eq!(s.schedule_concurrency, 3, "損壞時回預設值");
    assert_eq!(bak_files(&home, "v12.json.bak-").len(), 1);
}

// ---------- S-13：指紋欄位覆蓋自動檢查 ----------

fn serialized_keys<T: serde::Serialize>(v: &T) -> Vec<String> {
    let value = serde_json::to_value(v).unwrap();
    let mut keys: Vec<String> = value.as_object().unwrap().keys().cloned().collect();
    keys.sort();
    keys
}

#[test]
fn fingerprint_field_lists_cover_serialized_fields() {
    // 新增欄位卻沒同步指紋清單（與 chat_fingerprint）時這裡 fail，
    // 提醒同步 store.rs 的指紋函式，否則該欄位變更不落盤。
    let mut chat_fields: Vec<String> =
        CHAT_FINGERPRINT_FIELDS.iter().map(|s| s.to_string()).collect();
    chat_fields.sort();
    assert_eq!(serialized_keys(&Chat::default()), chat_fields, "Chat 欄位與指紋清單不一致");
    let mut msg_fields: Vec<String> =
        MSG_FINGERPRINT_FIELDS.iter().map(|s| s.to_string()).collect();
    msg_fields.sort();
    assert_eq!(serialized_keys(&Msg::default()), msg_fields, "Msg 欄位與指紋清單不一致");
    let mut step_fields: Vec<String> =
        STEP_FINGERPRINT_FIELDS.iter().map(|s| s.to_string()).collect();
    step_fields.sort();
    assert_eq!(serialized_keys(&Step::default()), step_fields, "Step 欄位與指紋清單不一致");
}

#[test]
fn fingerprint_changes_on_last_read_at_only() {
    let mut chat = Chat { id: "c1".into(), title: "t".into(), ..Default::default() };
    let before = chat_fingerprint(&chat);
    chat.last_read_at = 1_700_000_000_000;
    assert_ne!(before, chat_fingerprint(&chat), "只改 last_read_at 指紋必須變");
}

#[test]
fn last_read_at_only_change_persists() {
    let home = tmp_home("lastread");
    let mut store = Store::open(home.clone());
    store.db.chats.push(Chat {
        id: "c1".into(),
        title: "對話".into(),
        messages: vec![Msg { id: "m1".into(), role: "user".into(), text: "hi".into(), ..Default::default() }],
        ..Default::default()
    });
    store.try_save().unwrap();
    store.compact();
    // 只改已讀時間（S-13 原 bug：產生空 ops 不落 journal）
    store.db.chats[0].last_read_at = 1_700_000_123_000;
    store.try_save().unwrap();
    let reloaded = load_db_readonly(&home).unwrap();
    assert_eq!(reloaded.chats[0].last_read_at, 1_700_000_123_000);
    // 重開 Store 也讀得到（未讀徽章不復活）
    let reopened = Store::open(home.clone());
    assert_eq!(reopened.db.chats[0].last_read_at, 1_700_000_123_000);
}

// ---------- S-12：save 誠實化 + 磁碟滿模擬 ----------

#[test]
fn try_save_reports_disk_full_and_retries() {
    let home = tmp_home("diskfull");
    let mut store = Store::open(home.clone());
    store.db.chats.push(Chat { id: "c1".into(), title: "before".into(), ..Default::default() });
    store.try_save().unwrap();
    store.compact();
    assert!(store.last_save_error().is_none());

    // 把 journal 換成 /dev/full symlink 模擬磁碟滿（無 /dev/full 的
    // 平台退回「journal 是目錄」造成 append 失敗）
    let journal = home.join(JOURNAL_FILE);
    std::fs::remove_file(&journal).unwrap();
    #[cfg(unix)]
    let linked = std::os::unix::fs::symlink("/dev/full", &journal).is_ok()
        && std::path::Path::new("/dev/full").exists();
    #[cfg(not(unix))]
    let linked = false;
    if !linked {
        let _ = std::fs::remove_file(&journal);
        std::fs::create_dir_all(&journal).unwrap();
    }

    store.db.chats[0].title = "after".into();
    let err = store.try_save().expect_err("磁碟滿時 try_save 必須回 Err，不得假成功");
    assert!(err.contains("journal"), "錯誤訊息應指出 journal：{}", err);
    assert!(store.last_save_error().is_some(), "失敗必須記錄 last_save_error");
    assert_eq!(store.persist_stats()["lastSaveError"], json!(store.last_save_error()));

    // save() 舊簽名同樣記錄錯誤（168 處呼叫端可事後查詢）
    assert!(store.take_last_save_error().is_some());
    store.save();
    assert!(store.last_save_error().is_some(), "save() 失敗也要記錄");

    // 排除故障後重試：baseline 未更新，同一批變更重新落盤
    if journal.is_dir() {
        std::fs::remove_dir_all(&journal).unwrap();
    } else {
        std::fs::remove_file(&journal).unwrap();
    }
    store.try_save().unwrap();
    assert!(store.last_save_error().is_none(), "成功後清除錯誤");
    let reloaded = load_db_readonly(&home).unwrap();
    assert_eq!(reloaded.chats[0].title, "after", "重試後變更必須真的落盤");
}

// ---------- S-8：workflow 並行寫 ----------

#[test]
fn workflow_concurrent_set_state_no_lost_updates() {
    let home = tmp_home("wfconc");
    let mut store = WorkflowStore::default();
    store.runs.push(WorkflowRun {
        id: "run1".into(),
        workflow_id: "wf1".into(),
        status: "running".into(),
        ..Default::default()
    });
    save_workflows(&home, &store).unwrap();

    // 16 個平行步驟各寫自己的 step state（舊版 load-modify-write 互覆）
    let mut handles = Vec::new();
    for i in 0..16 {
        let home = home.clone();
        handles.push(std::thread::spawn(move || {
            for round in 0..20 {
                let ok = workflow_set_step_state(
                    &home,
                    "run1",
                    &format!("step{}", i),
                    json!({"status": "done", "round": round}),
                )
                .unwrap();
                assert!(ok);
            }
        }));
    }
    for h in handles {
        h.join().unwrap();
    }
    let loaded = load_workflows(&home);
    let states = &loaded.runs[0].step_states;
    assert_eq!(states.len(), 16, "16 個步驟狀態不得互相覆寫：{:?}", states.keys().collect::<Vec<_>>());
    for i in 0..16 {
        assert_eq!(states[&format!("step{}", i)]["round"], 19);
    }
    // run 不存在回 false、不寫壞檔
    assert!(!workflow_set_step_state(&home, "nope", "s", json!({})).unwrap());
}

#[test]
fn workflow_concurrent_update_and_corrupt_backup() {
    let home = tmp_home("wfupd");
    // 並行 update_workflows 各加一個 run，不互覆
    let mut handles = Vec::new();
    for i in 0..8 {
        let home = home.clone();
        handles.push(std::thread::spawn(move || {
            update_workflows(&home, |store| {
                store.runs.push(WorkflowRun { id: format!("run{}", i), ..Default::default() });
                Ok(())
            })
            .unwrap();
        }));
    }
    for h in handles {
        h.join().unwrap();
    }
    assert_eq!(load_workflows(&home).runs.len(), 8);

    // 損壞 workflows.json：備份壞檔 + 回預設，不靜默重置
    std::fs::write(home.join("workflows.json"), "{broken!!!").unwrap();
    let loaded = load_workflows(&home);
    assert!(loaded.defs.is_empty() && loaded.runs.is_empty());
    let baks = bak_files(&home, "workflows.json.bak-");
    assert_eq!(baks.len(), 1, "壞檔應備份：{:?}", baks);
    assert_eq!(std::fs::read_to_string(&baks[0]).unwrap(), "{broken!!!");
    // 之後 save 寫全新檔可正常讀回
    save_workflows(&home, &WorkflowStore::default()).unwrap();
    assert!(load_workflows(&home).runs.is_empty());
}
