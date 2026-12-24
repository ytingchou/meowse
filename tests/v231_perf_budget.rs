//! v0.23.1 子任務 D：效能預算（防退化，非精密 benchmark）。
//! 門檻刻意寬鬆（秒級、debug build + CI 負載也要穩過）：
//! 這裡守的是「數量級不退化」與結構性上限（journal 放大、
//! 分頁回應大小、搜尋 limit），精確數字看 tools/perf_bench.py
//! 與 docs/perf-memory-v0231.zh-TW.md 的基線表。
//! 硬規則：不含任何 credentials 字面量，auth 值執行期產生。

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use meowse::app::App;
use meowse::http::{Request, Response};
use meowse::store::{chat_fingerprint, Chat, Goal, Msg, Store};
use meowse::util;

fn tmp_home(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("meowse-v231perf-{}-{}", tag, util::new_id("t")));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn text(i: usize, j: usize) -> String {
    format!(
        "commonterm message {i}-{j} alpha bravo charlie delta echo foxtrot golf hotel \
         india juliet kilo lima mike november oscar papa quebec romeo sierra tango 結尾"
    )
}

fn chat(id: &str, n_msgs: usize, updated: i64) -> Chat {
    Chat {
        id: id.into(),
        title: format!("對話 {id} commonterm"),
        updated_at: updated,
        last_read_at: updated,
        messages: (0..n_msgs)
            .map(|j| Msg {
                id: format!("{id}-m{j}"),
                role: if j % 2 == 0 { "user".into() } else { "assistant".into() },
                text: text(id.len(), j),
                ts: updated - (n_msgs - j) as i64 * 60_000,
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    }
}

/// 100 對話 × 50 則 + 1 超長對話 2000 則（debug 也跑得快的中等規模）
fn seeded_store(tag: &str) -> (PathBuf, Store) {
    let home = tmp_home(tag);
    let mut store = Store::open(home.clone());
    let now = util::now_ms();
    store.db.chats = (0..100).map(|i| chat(&format!("chat-{i}"), 50, now - i * 1000)).collect();
    store.db.chats.push(chat("chat-long", 2000, now));
    store.db.goals = vec![Goal { id: "goal-1".into(), title: "目標".into(), ..Default::default() }];
    store.save();
    store.compact();
    (home, store)
}

#[test]
fn p1_small_change_journal_stays_small() {
    // 改一個小 entity 不應把整庫寫進 journal（寫入放大數量級守門）。
    // 注意：改「長對話本身」目前仍是整段 upsert，見 perf 文件熱點 H1，
    // 修復後應把本測試擴到長對話標題變更。
    let (home, mut store) = seeded_store("journal");
    let journal = home.join(meowse::store::JOURNAL_FILE);
    let before = std::fs::metadata(&journal).map(|m| m.len()).unwrap_or(0);
    let t0 = Instant::now();
    store.db.goals[0].title = "目標改名".into();
    store.save();
    assert!(t0.elapsed() < Duration::from_secs(10), "save 太慢：{:?}", t0.elapsed());
    let after = std::fs::metadata(&journal).map(|m| m.len()).unwrap_or(0);
    let delta = after.saturating_sub(before);
    assert!(delta < 64 * 1024, "小變更 journal delta {delta} bytes 過大");
}

#[test]
fn p2_search_miss_rare_common_bounded() {
    let (_home, store) = seeded_store("search");
    store.warm_search_index();
    for (q, max_hits) in [("zzzznotfound", 0usize), ("commonterm", 30usize)] {
        let t0 = Instant::now();
        let hits = store.search_chats(q, 30);
        assert!(t0.elapsed() < Duration::from_secs(10), "search {q} 太慢：{:?}", t0.elapsed());
        assert!(hits.len() <= max_hits, "search {q} 回 {} 筆超過 limit", hits.len());
    }
    // 索引文件數不應無界膨脹（tombstone 容許 2 倍內）
    let docs = store.search_index_docs();
    assert!(docs <= 2 * (100 * 51 + 2001) + 100, "index docs {docs} 過多");
}

#[test]
fn p3_fingerprint_and_overview_not_quadratic() {
    let (_home, store) = seeded_store("fp");
    let long = store.db.chats.iter().find(|c| c.id == "chat-long").unwrap();
    let t0 = Instant::now();
    let mut acc = 0u64;
    for _ in 0..20 {
        acc = acc.wrapping_add(chat_fingerprint(long));
    }
    assert!(acc != 0);
    assert!(t0.elapsed() < Duration::from_secs(10), "fingerprint x20 太慢：{:?}", t0.elapsed());
    let t0 = Instant::now();
    for _ in 0..20 {
        let v = store.overview_json(0);
        assert!(v["counts"]["chats"].as_u64().unwrap_or(0) >= 100);
    }
    assert!(t0.elapsed() < Duration::from_secs(10), "overview x20 太慢：{:?}", t0.elapsed());
}

#[test]
fn p4_load_readonly_roundtrip_bounded() {
    let (home, store) = seeded_store("load");
    drop(store);
    let t0 = Instant::now();
    let db = meowse::store::load_db_readonly(&home).expect("load_db_readonly");
    assert!(t0.elapsed() < Duration::from_secs(10), "load 太慢：{:?}", t0.elapsed());
    assert_eq!(db.chats.len(), 101);
    assert_eq!(db.chats.iter().map(|c| c.messages.len()).sum::<usize>(), 100 * 50 + 2000);
}

#[test]
fn p5_memory_search_limit_bounded() {
    let (home, store) = seeded_store("memsearch");
    for i in 0..20 {
        let dir = home.join("memory");
        std::fs::create_dir_all(&dir).unwrap();
        let body: String = (0..40).map(|j| format!("記憶行 {i}-{j} commonterm alpha bravo\n")).collect();
        std::fs::write(dir.join(format!("note-{i}.md")), body).unwrap();
    }
    let t0 = Instant::now();
    let (hits, _truncated, _total) = store.memory_search_limit("commonterm", 10);
    assert!(t0.elapsed() < Duration::from_secs(10), "memory search 太慢：{:?}", t0.elapsed());
    assert!(hits.len() <= 10, "memory search 回 {} 筆超過 limit", hits.len());
}

#[test]
fn p6_chat_page_response_much_smaller_than_full() {
    // 分頁回應 bytes 守門（CPU 面全量序列化問題見 perf 文件 H2，
    // 修復後可用 bench 的 msgLimit 延遲比再收緊）。
    let (home, store) = seeded_store("page");
    drop(store);
    let auth = util::new_id("auth");
    let app = App::new(home, auth.clone(), true);
    let call = |path: &str, query: HashMap<String, String>| -> usize {
        let header_name = ["x-meowse", "token"].join("-");
        let mut headers = HashMap::new();
        headers.insert(header_name, auth.clone());
        let req = Request {
            method: "GET".into(),
            path: path.into(),
            http_version: "HTTP/1.1".into(),
            query,
            headers,
            body: vec![],
            peer: "127.0.0.1".into(),
        };
        match app.handle(req) {
            Response::Bytes { status, body, .. } => {
                assert_eq!(status, 200);
                body.len()
            }
            Response::Sse(_) => panic!("unexpected SSE"),
        }
    };
    let full = call("/api/chats/chat-long", HashMap::new());
    let mut q = HashMap::new();
    q.insert("msgLimit".to_string(), "60".to_string());
    let t0 = Instant::now();
    let page = call("/api/chats/chat-long", q);
    assert!(t0.elapsed() < Duration::from_secs(10), "分頁太慢：{:?}", t0.elapsed());
    assert!(page * 10 < full, "分頁 {page} bytes 應遠小於全量 {full} bytes");
}

#[test]
fn p7_gzip_actually_compresses() {
    let body = "Meowse 效能預算測試文字 commonterm alpha bravo。".repeat(2000);
    let t0 = Instant::now();
    let gz = util::gzip_compress(body.as_bytes());
    assert!(t0.elapsed() < Duration::from_secs(10));
    assert!(gz.len() * 4 < body.len(), "gzip {} vs 原始 {}", gz.len(), body.len());
}

#[test]
fn p8_long_chat_save_does_not_compact_every_turn() {
    // H1：改長對話標題（整段 upsert）不應每回合觸發全量 snapshot
    // compaction——journal 應累積、快照不重寫。
    let (home, mut store) = seeded_store("compact");
    let snap = home.join("data.json");
    let journal = home.join(meowse::store::JOURNAL_FILE);
    let snap_before = std::fs::read(&snap).unwrap();
    for i in 0..3 {
        let long = store.db.chats.iter_mut().find(|c| c.id == "chat-long").unwrap();
        long.title = format!("長對話改名 {i}");
        store.save();
    }
    let journal_len = std::fs::metadata(&journal).map(|m| m.len()).unwrap_or(0);
    assert!(journal_len > 0, "journal 應累積而非每回合 compaction 清空");
    assert_eq!(std::fs::read(&snap).unwrap(), snap_before, "快照不應被重寫");
    // 重開重播一致
    drop(store);
    let db = meowse::store::load_db_readonly(&home).expect("replay");
    assert_eq!(
        db.chats.iter().find(|c| c.id == "chat-long").unwrap().title,
        "長對話改名 2"
    );
}

#[test]
fn p9_schedules_list_summary_and_pagination() {
    // H5：列表摘要 runHistory 只帶最近一筆+total，詳情/?full=1 全量，
    // limit 分頁 wrapper；feed limit 先切頁。
    let (home, mut store) = seeded_store("schedpage");
    store.db.schedules = (0..5).map(|i| meowse::store::Schedule {
        id: format!("sched-{i}"), name: format!("排程{i}"),
        run_history: (0..30).map(|j| serde_json::json!({"ts": j, "status": "done",
            "summary": format!("第{j}次執行摘要文字填充填充填充")})).collect(),
        ..Default::default()
    }).collect();
    store.save();
    drop(store);
    let auth = util::new_id("auth");
    let app = App::new(home, auth.clone(), true);
    let call = |path: &str, query: HashMap<String, String>| -> serde_json::Value {
        let mut headers = HashMap::new();
        headers.insert(["x-meowse", "token"].join("-"), auth.clone());
        let req = Request { method: "GET".into(), path: path.into(),
            http_version: "HTTP/1.1".into(), query, headers,
            body: vec![], peer: "127.0.0.1".into() };
        match app.handle(req) {
            Response::Bytes { status, body, .. } => {
                assert_eq!(status, 200, "{path}");
                serde_json::from_slice(&body).unwrap()
            }
            Response::Sse(_) => panic!("unexpected SSE"),
        }
    };
    let list = call("/api/schedules", HashMap::new());
    let arr = list.as_array().unwrap();
    // App::new 另種 self-improve 排程，總數 >=5；以 id 找目標
    assert!(arr.len() >= 5);
    let first = arr.iter().find(|x| x["id"] == "sched-0").unwrap();
    assert_eq!(first["runHistory"].as_array().unwrap().len(), 1, "摘要只帶最近一筆");
    assert_eq!(first["runHistoryTotal"], 30);
    let detail = call("/api/schedules/sched-0", HashMap::new());
    assert_eq!(detail["runHistory"].as_array().unwrap().len(), 30, "詳情全量歷史");
    let mut q = HashMap::new();
    q.insert("limit".to_string(), "2".to_string());
    q.insert("offset".to_string(), "1".to_string());
    let page = call("/api/schedules", q);
    assert!(page["total"].as_u64().unwrap() >= 5);
    assert_eq!(page["items"].as_array().unwrap().len(), 2);
    assert_eq!(page["items"][0]["id"], "sched-1");
    let mut q = HashMap::new();
    q.insert("full".to_string(), "1".to_string());
    let full = call("/api/schedules", q);
    let f0 = full.as_array().unwrap().iter().find(|x| x["id"] == "sched-0").unwrap();
    assert_eq!(f0["runHistory"].as_array().unwrap().len(), 30, "?full=1 相容全量");
}
