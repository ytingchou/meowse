//! v0.24.1 效能 P1 預算 + differential 守門：
//! A 增量持久化（訊息級 journal op、order op 抑制、append 失敗重試、
//!   隨機 mutation 重播與記憶體 Db 逐欄一致）
//! B 索引瘦身（搜尋結果與 brute-force 全掃逐筆一致、索引估算 bytes 上限）
//! C 執行緒池 + SSE mux（20 SSE 不佔 20 worker、40 閒置 keep-alive
//!   不擋新請求、worker 上限 64）
//! 門檻寬鬆防數量級退化；精確數字見 docs/perf-memory-v0241.zh-TW.md。
//! 硬規則：不含任何 credentials 字面量。

use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use meowse::http::{serve_bind, sse_channel, thread_pool_stats, Handler, Request, Response};
use meowse::store::{load_db_readonly, Chat, Msg, Store, JOURNAL_FILE};
use meowse::util;

fn tmp_home(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir()
        .join(format!("meowse-v241perf-{}-{}", tag, util::new_id("t")));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn msg(id: &str, text: &str, ts: i64) -> Msg {
    Msg {
        id: id.into(),
        role: "user".into(),
        text: text.into(),
        ts,
        ..Default::default()
    }
}

fn long_chat(n: usize) -> Chat {
    Chat {
        id: "chat-long".into(),
        title: "超長對話".into(),
        updated_at: 1_700_000_000_000,
        messages: (0..n)
            .map(|j| msg(
                &format!("lm-{j}"),
                &format!("commonterm message {j} alpha bravo charlie delta echo foxtrot 結尾"),
                1_700_000_000_000 + j as i64,
            ))
            .collect(),
        ..Default::default()
    }
}

fn journal_len(home: &PathBuf) -> u64 {
    std::fs::metadata(home.join(JOURNAL_FILE)).map(|m| m.len()).unwrap_or(0)
}

fn seeded(tag: &str, long_n: usize, small_chats: usize) -> (PathBuf, Store) {
    let home = tmp_home(tag);
    let mut store = Store::open(home.clone());
    store.db.chats = (0..small_chats)
        .map(|i| Chat {
            id: format!("chat-{i}"),
            title: format!("對話 {i}"),
            updated_at: 1_700_000_000_000 - i as i64,
            messages: vec![msg(&format!("m-{i}"), "hello commonterm", 1)],
            ..Default::default()
        })
        .collect();
    store.db.chats.push(long_chat(long_n));
    store.save();
    store.compact();
    (home, store)
}

#[test]
fn a1_long_chat_title_and_append_journal_stays_small() {
    // P1 核心：長對話改標題/append 一則訊息只寫 meta/msg op，
    // 不再整段 upsert（舊版 2000 則約 200KB+、20000 則 8.7MB）。
    let (home, mut store) = seeded("msgops", 2000, 20);
    let before = journal_len(&home);
    store.db.chats.iter_mut().find(|c| c.id == "chat-long").unwrap()
        .title = "超長對話改名".into();
    store.save();
    let delta = journal_len(&home) - before;
    assert!(delta < 4096, "改標題 journal delta {delta} bytes 應為 meta op 量級");

    let before = journal_len(&home);
    let long = store.db.chats.iter_mut().find(|c| c.id == "chat-long").unwrap();
    long.messages.push(msg("lm-new", "新的一則 commonterm", 1_700_000_100_000));
    long.updated_at += 1000;
    store.save();
    let delta = journal_len(&home) - before;
    assert!(delta < 4096, "append 訊息 journal delta {delta} bytes 應為 msg op 量級");

    // 編輯既有訊息（同長度）也走 msg-upsert 且重播正確
    store.db.chats.iter_mut().find(|c| c.id == "chat-long").unwrap()
        .messages[10].text = "commonterm message X alpha bravo charlie delta echo foxtrot 結尾".into();
    store.save();
    let db = load_db_readonly(&home).expect("replay");
    let long = db.chats.iter().find(|c| c.id == "chat-long").unwrap();
    assert_eq!(long.title, "超長對話改名");
    assert_eq!(long.messages.len(), 2001);
    assert_eq!(long.messages.last().unwrap().id, "lm-new");
    assert!(long.messages[10].text.contains("message X"));
}

#[test]
fn a2_delete_reorder_fallback_replays_correctly() {
    // 刪訊息/重排對話等複雜形狀退回整段 upsert/order op，重播仍正確。
    let (home, mut store) = seeded("fallback", 100, 5);
    store.db.chats.iter_mut().find(|c| c.id == "chat-long").unwrap()
        .messages.remove(50);
    store.save();
    store.db.chats.reverse();
    store.save();
    store.db.chats.retain(|c| c.id != "chat-2");
    store.save();
    let db = load_db_readonly(&home).expect("replay");
    assert_eq!(db.chats.len(), 5);
    assert_eq!(db.chats[0].id, "chat-long", "重排後順序重播一致");
    assert!(!db.chats.iter().any(|c| c.id == "chat-2"));
    let long = db.chats.iter().find(|c| c.id == "chat-long").unwrap();
    assert_eq!(long.messages.len(), 99);
    assert!(!long.messages.iter().any(|m| m.id == "lm-50"));
}

#[test]
fn a3_new_chat_no_full_order_op_and_nochange_save_writes_nothing() {
    let (home, mut store) = seeded("order", 10, 200);
    let before = journal_len(&home);
    store.db.chats.push(Chat {
        id: "chat-new".into(),
        title: "新對話".into(),
        ..Default::default()
    });
    store.save();
    let delta = journal_len(&home) - before;
    // 舊版附帶 200 個 id 的全量 order op（約 2.5KB 起跳隨對話數成長）
    assert!(delta < 1024, "新增對話 journal delta {delta} bytes 過大");
    let db = load_db_readonly(&home).expect("replay");
    assert_eq!(db.chats.last().unwrap().id, "chat-new", "append 順序重播一致");

    let before = journal_len(&home);
    store.save();
    assert_eq!(journal_len(&home), before, "無變更 save 不應寫 journal");
}

#[test]
fn a4_append_failure_keeps_pending_for_retry() {
    // journal append 失敗時 baseline delta 不套用：修好後同批變更
    // 必須補寫（漏標=資料遺失的防線）。
    let (home, mut store) = seeded("retry", 10, 3);
    let journal = home.join(JOURNAL_FILE);
    std::fs::remove_file(&journal).unwrap();
    std::fs::create_dir(&journal).unwrap();
    store.db.chats[0].title = "失敗期間的改名".into();
    assert!(store.try_save().is_err(), "journal 不可寫應回 Err");
    assert!(store.try_save().is_err(), "未修好前重試仍應 Err，不可假裝已落盤");
    std::fs::remove_dir(&journal).unwrap();
    store.save();
    let db = load_db_readonly(&home).expect("replay");
    assert_eq!(db.chats[0].title, "失敗期間的改名");
}

#[test]
fn a5_random_mutations_replay_differential() {
    // 隨機 mutation 序列（deterministic seed）：每步 save，
    // 最後重播 Db 與記憶體 Db 逐欄一致（draft 走 sidecar 除外）。
    let (home, mut store) = seeded("random", 60, 8);
    let mut rng: u64 = 0x2545_f491_4f6c_dd1d;
    let mut next = move || {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        rng
    };
    for step in 0..120u64 {
        let r = next();
        let n_chats = store.db.chats.len();
        match r % 7 {
            0 => {
                let i = (r >> 8) as usize % n_chats;
                store.db.chats[i].title = format!("標題 {step}");
                store.db.chats[i].updated_at += 1;
            }
            1 => {
                let i = (r >> 8) as usize % n_chats;
                let id = format!("rnd-{step}");
                store.db.chats[i].messages.push(msg(&id, &format!("隨機訊息 {step} commonterm"), step as i64));
            }
            2 => {
                let i = (r >> 8) as usize % n_chats;
                if !store.db.chats[i].messages.is_empty() {
                    let j = (r >> 16) as usize % store.db.chats[i].messages.len();
                    store.db.chats[i].messages[j].text = format!("編輯後 {step}");
                    store.db.chats[i].messages[j].reactions = vec!["👍".into()];
                }
            }
            3 => {
                store.db.chats.push(Chat {
                    id: format!("chat-rnd-{step}"),
                    title: format!("隨機對話 {step}"),
                    messages: vec![msg(&format!("rm-{step}"), "hi", step as i64)],
                    ..Default::default()
                });
            }
            4 => {
                if n_chats > 3 {
                    let i = (r >> 8) as usize % n_chats;
                    store.db.chats.remove(i);
                }
            }
            5 => {
                let i = (r >> 8) as usize % n_chats;
                if store.db.chats[i].messages.len() > 1 {
                    let j = (r >> 16) as usize % store.db.chats[i].messages.len();
                    store.db.chats[i].messages.remove(j);
                }
            }
            _ => {
                store.db.chats.rotate_left(1);
                store.db.config.assistant_name = format!("喵斯{step}");
            }
        }
        store.save();
        assert!(store.last_save_error().is_none(), "step {step} save 失敗");
    }
    let replayed = load_db_readonly(&home).expect("replay");
    let strip_draft = |db: &meowse::store::Db| {
        let mut v = serde_json::to_value(db).unwrap();
        for c in v["chats"].as_array_mut().unwrap() {
            c["draft"] = serde_json::json!("");
        }
        v.as_object_mut().unwrap().remove("_seq");
        v
    };
    assert_eq!(strip_draft(&replayed), strip_draft(&store.db),
        "重播 Db 必須與記憶體 Db 逐欄一致");
}

#[test]
fn b1_search_matches_brute_force() {
    // 索引瘦身後搜尋結果與 brute-force 全掃逐筆一致（含單字查詢、
    // 大小寫、CJK、標題命中、limit 截斷與排序）。
    let home = tmp_home("searchdiff");
    let mut store = Store::open(home);
    let texts = [
        "Hello CommonTerm world", "烏龍茶訂單確認", "a", "結",
        "COMMONTERM again 結尾", "nothing here", "茶茶茶", "x結y",
    ];
    store.db.chats = (0..30).map(|i| Chat {
        id: format!("c-{i}"),
        title: if i == 3 { "結".into() } else { format!("對話{i} {}", texts[i % texts.len()]) },
        updated_at: 1_700_000_000_000 - (i as i64 % 5) * 1000,
        messages: (0..6).map(|j| msg(
            &format!("c-{i}-m{j}"),
            texts[(i + j) % texts.len()],
            1_700_000_000_000 + j as i64,
        )).collect(),
        ..Default::default()
    }).collect();
    store.save();
    store.warm_search_index();

    let brute = |q: &str, limit: usize| -> Vec<(String, String)> {
        let ql = q.trim().to_lowercase();
        let mut hits: Vec<(i64, usize, usize, String, String)> = Vec::new();
        for (order, chat) in store.db.chats.iter().enumerate() {
            if chat.title.to_lowercase().contains(&ql) {
                hits.push((chat.updated_at, order, usize::MAX, chat.id.clone(), String::new()));
            }
            for (pos, m) in chat.messages.iter().enumerate() {
                if m.text.to_lowercase().contains(&ql) {
                    hits.push((chat.updated_at, order, pos, chat.id.clone(), m.id.clone()));
                }
            }
        }
        hits.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)).then(b.2.cmp(&a.2)));
        hits.truncate(limit);
        hits.into_iter().map(|(_, _, _, c, m)| (c, m)).collect()
    };
    for (q, limit) in [("commonterm", 30), ("COMMONTERM", 5), ("結", 30),
                       ("茶", 10), ("a", 30), ("烏龍茶", 30), ("不存在xyz", 30),
                       ("hello", 3)] {
        let got: Vec<(String, String)> = store.search_chats(q, limit).iter()
            .map(|h| (h["chatId"].as_str().unwrap().into(),
                      h["msgId"].as_str().unwrap().into()))
            .collect();
        assert_eq!(got, brute(q, limit), "搜尋 {q} limit {limit} 與全掃不一致");
    }
    // 改標題/append 後增量 reindex 仍正確（不重建整段也不可 stale）
    store.db.chats[0].title = "全新標題 zzzterm".into();
    store.db.chats[0].messages.push(msg("c-0-new", "zzzterm 新訊息", 9));
    store.save();
    let hits = store.search_chats("zzzterm", 30);
    assert_eq!(hits.len(), 2, "增量 reindex 後應命中標題+新訊息：{hits:?}");
}

#[test]
fn b2_index_est_bytes_bounded() {
    let (_home, store) = seeded("idxsize", 2000, 100);
    store.warm_search_index();
    let stats = store.search_index_stats();
    let docs = stats["docs"].as_u64().unwrap();
    let est = stats["estBytes"].as_u64().unwrap();
    // 舊版每 doc 存 text+text_lower + unigram/bigram postings
    // 約 650B/doc；瘦身後 doc 32B + bigram postings 為主，
    // 實測約 259B/doc，門檻 320B/doc 防數量級退化。
    assert!(est < docs * 320, "index est {est} bytes / {docs} docs 過大：{stats}");
}

#[test]
fn c1_thread_pool_and_sse_mux() {
    // 真 server：20 條 SSE 由 mux 管理（不佔 20 worker）、
    // 40 條閒置 keep-alive 不擋新請求、worker 上限 64。
    let senders: Arc<Mutex<Vec<std::sync::mpsc::SyncSender<String>>>> =
        Arc::new(Mutex::new(Vec::new()));
    let senders2 = senders.clone();
    let handler: Handler = Arc::new(move |req: Request| {
        if req.path == "/events" {
            let (tx, rx, _alive) = sse_channel();
            senders2.lock().unwrap().push(tx);
            Response::Sse(rx)
        } else {
            Response::text(200, "ok")
        }
    });
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let stop = Arc::new(AtomicBool::new(false));
    let stop2 = stop.clone();
    std::thread::spawn(move || {
        let _ = serve_bind("127.0.0.1", port, handler, stop2, None);
    });
    let get = |path: &str| -> std::net::TcpStream {
        let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        write!(s, "GET {path} HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
        s
    };
    // 等 server 起來
    for _ in 0..100 {
        if std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let read_until = |s: &mut std::net::TcpStream, needle: &str| -> String {
        let mut buf = String::new();
        let mut chunk = [0u8; 4096];
        let t0 = Instant::now();
        while !buf.contains(needle) && t0.elapsed() < Duration::from_secs(10) {
            match s.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => buf.push_str(&String::from_utf8_lossy(&chunk[..n])),
                Err(_) => break,
            }
        }
        buf
    };

    // 20 條 SSE
    let mut sse: Vec<std::net::TcpStream> = (0..20).map(|_| get("/events")).collect();
    for s in sse.iter_mut() {
        assert!(read_until(s, "text/event-stream").contains("200"),
            "SSE 應收到 200 head");
    }
    let t0 = Instant::now();
    while thread_pool_stats().2 < 20 && t0.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(thread_pool_stats().2, 20, "20 條 SSE 應在 mux 管理下");
    let workers_with_sse = thread_pool_stats().0;
    assert!(workers_with_sse <= 64, "worker {workers_with_sse} 超上限");
    // 事件經 mux 送達
    for tx in senders.lock().unwrap().iter() {
        let _ = tx.try_send("{\"type\":\"ping-test\"}".into());
    }
    assert!(read_until(&mut sse[0], "ping-test").contains("ping-test"),
        "SSE 事件應經 mux 送達");

    // 40 條閒置 keep-alive 持有期間新請求仍快速回應
    let mut ka: Vec<std::net::TcpStream> = Vec::new();
    for _ in 0..40 {
        let mut s = get("/");
        assert!(read_until(&mut s, "ok").contains("ok"));
        ka.push(s);
    }
    let t0 = Instant::now();
    let mut s = get("/");
    assert!(read_until(&mut s, "ok").contains("ok"));
    assert!(t0.elapsed() < Duration::from_secs(5),
        "閒置 keep-alive 持有期間新請求太慢：{:?}", t0.elapsed());
    assert!(thread_pool_stats().0 <= 64, "worker 超上限：{}", thread_pool_stats().0);

    drop(ka);
    drop(sse);
    stop.store(true, Ordering::SeqCst);
}
