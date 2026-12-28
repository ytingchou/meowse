//! v0.8-A：資料層 journal／倒排索引／Pi 生命週期／HTTP gzip。
//! 硬規則：本檔不含任何看起來像 credentials 的字面量。
use meowse::store::{Chat, Msg, Store};
use meowse::util;
use std::time::{Duration, Instant};

fn temp_dir(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("meowse-v08a-{}-{}", tag, util::new_id("t")));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn median(mut v: Vec<Duration>) -> Duration {
    v.sort();
    v[v.len() / 2]
}

/// 壓力資料：200 對話 × 50 訊息＋100 記憶檔 × 50 行。
/// 手動跑：cargo test --release --test v08a bench_pressure -- --ignored --nocapture
/// Phase4：前端拆 assets/shell + assets/*.css + assets/js/*.js，
/// 遞迴讀主 UI 資產（排除 space-templates 獨立示範空間）串接後
/// 做原始碼守衛，守衛意圖與拆分前讀 index.html 相同。
fn assets_text() -> String {
    fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        if let Ok(rd) = std::fs::read_dir(dir) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() {
                    if p.file_name().map(|n| n != "space-templates").unwrap_or(true) {
                        walk(&p, out);
                    }
                } else if p.file_name().map(|n| n != "15-library-preview.js").unwrap_or(true)
                    && matches!(
                    p.extension().and_then(|e| e.to_str()),
                    Some("html" | "css" | "js")
                ) {
                    // v0.24.8 15-library-preview.js 為懶載入 asset，不進主 UI 首載，不計入
                    out.push(p);
                }
            }
        }
    }
    let mut files = Vec::new();
    walk(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets"),
        &mut files,
    );
    files.sort();
    files
        .iter()
        .map(|p| std::fs::read_to_string(p).unwrap())
        .collect()
}

#[test]
#[ignore]
fn bench_pressure() {
    let dir = temp_dir("bench");
    let mut store = Store::open(dir.clone());
    let words = ["烏龍茶", "排程", "目標", "半導體", "晨報", "rust", "journal", "搜尋", "記憶", "巡邏"];
    for c in 0..200 {
        let mut chat = Chat {
            id: format!("chat-{}", c),
            title: format!("對話 {} {}", c, words[c % words.len()]),
            created_at: c as i64,
            updated_at: 1_700_000_000_000 + c as i64 * 1000,
            ..Default::default()
        };
        for m in 0..50 {
            let w = words[(c + m) % words.len()];
            chat.messages.push(Msg {
                id: format!("m-{}-{}", c, m),
                role: if m % 2 == 0 { "user".into() } else { "assistant".into() },
                text: format!(
                    "第 {} 則訊息談{}，這是填充文字用來模擬真實對話長度，包含一些說明與細節描述，編號 {}-{}，繼續補充背景資訊讓每則訊息約一百二十字左右，方便量測搜尋與寫入成本。",
                    m, w, c, m
                ),
                ts: 1_700_000_000_000 + (c * 50 + m) as i64,
                ..Default::default()
            });
        }
        store.db.chats.push(chat);
    }
    // 稀有詞只出現一次
    store.db.chats[7].messages[3].text.push_str(" 稀有標記zxqw");
    let t = Instant::now();
    store.save();
    println!("seed save: {:?}", t.elapsed());
    for f in 0..100 {
        let mut s = String::new();
        for l in 0..50 {
            s.push_str(&format!("記憶檔 {} 第 {} 行談{}與日常事項紀錄\n", f, l, words[(f + l) % words.len()]));
        }
        std::fs::write(dir.join(format!("memory/note-{:03}.md", f)), s).unwrap();
    }
    let data_len = std::fs::metadata(dir.join("data.json")).map(|m| m.len()).unwrap_or(0);
    let journal_len = std::fs::metadata(dir.join("data.journal.jsonl")).map(|m| m.len()).unwrap_or(0);
    println!("data.json={} journal={}", data_len, journal_len);

    // 小寫入：改草稿一字 + save（草稿自動存情境）
    let mut times = Vec::new();
    for i in 0..30 {
        store.db.chats[0].draft = format!("草稿 {}", i);
        let t = Instant::now();
        store.save();
        times.push(t.elapsed());
    }
    println!("small write median: {:?}", median(times));

    // 搜尋 miss / 稀有詞 / 常見詞（先暖索引）
    let _ = store.search_chats("烏龍茶", 20);
    for (label, q) in [("miss", "不存在的詞彙qqzz"), ("rare", "稀有標記zxqw"), ("common", "烏龍茶")] {
        let mut times = Vec::new();
        let mut n = 0;
        for _ in 0..30 {
            let t = Instant::now();
            n = store.search_chats(q, 20).len();
            times.push(t.elapsed());
        }
        println!("search {} median: {:?} hits={}", label, median(times), n);
    }
    // 記憶搜尋 miss / hit（先暖）
    let _ = store.memory_search("烏龍茶");
    for (label, q) in [("miss", "不存在的詞彙qqzz"), ("hit", "烏龍茶")] {
        let mut times = Vec::new();
        let mut n = 0;
        for _ in 0..20 {
            let t = Instant::now();
            n = store.memory_search(q).len();
            times.push(t.elapsed());
        }
        println!("memory search {} median: {:?} hits={}", label, median(times), n);
    }
    // 併發搜尋 miss：20 執行緒 × 5（store 層 &self；app 層另有全域鎖，見回報）
    let store_ref = &store;
    let t = Instant::now();
    std::thread::scope(|s| {
        for _ in 0..20 {
            s.spawn(|| {
                for _ in 0..5 {
                    let _ = store_ref.search_chats("不存在的詞彙qqzz", 20);
                }
            });
        }
    });
    println!("concurrent search miss 20x5 total: {:?}", t.elapsed());

    // 重開（載入 snapshot+journal 重播）
    drop(store);
    let t = Instant::now();
    let store2 = Store::open(dir.clone());
    println!("reopen: {:?} chats={} msgs={}", t.elapsed(),
        store2.db.chats.len(),
        store2.db.chats.iter().map(|c| c.messages.len()).sum::<usize>());
    let _ = std::fs::remove_dir_all(&dir);
}

// ---------- journal / 遷移 / 崩潰恢復 ----------

fn chat(id: &str, title: &str, texts: &[&str]) -> Chat {
    Chat {
        id: id.into(),
        title: title.into(),
        updated_at: 1000,
        messages: texts
            .iter()
            .enumerate()
            .map(|(i, t)| Msg {
                id: format!("{}-m{}", id, i),
                role: "user".into(),
                text: t.to_string(),
                ts: 1000 + i as i64,
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    }
}

#[test]
fn journal_roundtrip_and_small_write_only_appends() {
    let dir = temp_dir("journal");
    let mut store = Store::open(dir.clone());
    store.db.chats.push(chat("c1", "烏龍茶", &["第一則", "第二則"]));
    store.db.goals.push(meowse::store::Goal {
        id: "g1".into(), title: "目標".into(), ..Default::default()
    });
    store.save();
    let snap_before = std::fs::read(dir.join("data.json")).unwrap();
    // 小寫入：只 append journal，快照不動
    store.db.chats[0].draft = "草稿".into();
    store.save();
    assert_eq!(std::fs::read(dir.join("data.json")).unwrap(), snap_before,
        "小寫入不應重寫快照");
    let journal = std::fs::read_to_string(dir.join("data.journal.jsonl")).unwrap();
    assert!(journal.lines().count() >= 1);
    // v0.20.1 draft 走 drafts.json sidecar，不進 journal（寫入放大修復）
    assert!(!journal.contains("草稿"));
    assert!(std::fs::read_to_string(dir.join("drafts.json")).unwrap().contains("草稿"));
    // 同長度改文也要落盤（fingerprint 含內文）
    store.db.chats[0].messages[0].text = "第壹則".into();
    store.save();
    drop(store);
    let store2 = Store::open(dir.clone());
    assert_eq!(store2.db.chats.len(), 1);
    assert_eq!(store2.db.chats[0].draft, "草稿");
    assert_eq!(store2.db.chats[0].messages[0].text, "第壹則");
    assert_eq!(store2.db.goals[0].title, "目標");
    // 唯讀載入一致
    let ro = meowse::store::load_db_readonly(&dir).unwrap();
    assert_eq!(ro.chats[0].messages[0].text, "第壹則");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn journal_torn_write_and_corrupt_tail_recovery() {
    let dir = temp_dir("torn");
    let mut store = Store::open(dir.clone());
    store.db.chats.push(chat("c1", "甲", &["訊息一"]));
    store.save();
    store.db.chats[0].draft = "已落盤草稿".into();
    store.save();
    drop(store);
    // 模擬 torn write：尾端半筆紀錄（無換行）
    let jpath = dir.join("data.journal.jsonl");
    let good = std::fs::read(&jpath).unwrap();
    let mut torn = good.clone();
    torn.extend_from_slice(b"deadbeef {\"seq\":99,\"ops\":[{\"op\":\"fie");
    std::fs::write(&jpath, &torn).unwrap();
    let store2 = Store::open(dir.clone());
    assert_eq!(store2.db.chats[0].draft, "已落盤草稿", "完整紀錄要保留");
    assert_eq!(std::fs::read(&jpath).unwrap(), good, "torn tail 要被截斷");
    drop(store2);
    // crc 損壞的完整行也要截斷且不套用
    let mut bad = good.clone();
    bad.extend_from_slice(b"00000000 {\"seq\":100,\"ops\":[]}\n");
    std::fs::write(&jpath, &bad).unwrap();
    let mut store3 = Store::open(dir.clone());
    assert_eq!(std::fs::read(&jpath).unwrap(), good);
    // 截斷後仍可正常寫入
    store3.db.chats[0].draft = "恢復後草稿".into();
    store3.save();
    drop(store3);
    let store4 = Store::open(dir.clone());
    assert_eq!(store4.db.chats[0].draft, "恢復後草稿");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn journal_compaction_and_order_delete_replay() {
    let dir = temp_dir("compact");
    let mut store = Store::open(dir.clone());
    for i in 0..5 {
        store.db.chats.push(chat(&format!("c{}", i), &format!("對話{}", i), &["內容"]));
    }
    store.save();
    // 重排 + 刪除 + 新增，journal 重播要還原順序
    store.db.chats.reverse();
    store.db.chats.retain(|c| c.id != "c2");
    store.db.chats.insert(0, chat("cnew", "新對話", &["嗨"]));
    store.save();
    let ids_before: Vec<String> = store.db.chats.iter().map(|c| c.id.clone()).collect();
    drop(store);
    let store2 = Store::open(dir.clone());
    let ids_after: Vec<String> = store2.db.chats.iter().map(|c| c.id.clone()).collect();
    assert_eq!(ids_before, ids_after);
    // 強制 compaction 後 journal 清空、快照含全部、重開一致
    store2.compact();
    assert_eq!(std::fs::metadata(dir.join("data.journal.jsonl")).unwrap().len(), 0);
    let stats = store2.persist_stats();
    assert_eq!(stats["journalEntries"], 0);
    drop(store2);
    let store3 = Store::open(dir.clone());
    assert_eq!(store3.db.chats.len(), 5);
    assert_eq!(store3.db.chats[0].id, "cnew");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn migration_from_v07_data_json() {
    let dir = temp_dir("migrate");
    // 造 v0.7 格式：pretty data.json、無 journal/meta/_seq
    let mut db = meowse::store::Db::default();
    db.chats.push(chat("old1", "舊對話", &["舊訊息一", "舊訊息二"]));
    db.goals.push(meowse::store::Goal {
        id: "gold".into(), title: "舊目標".into(), ..Default::default()
    });
    db.config.assistant_name = "舊名字".into();
    let pretty = serde_json::to_string_pretty(&db).unwrap();
    std::fs::write(dir.join("data.json"), &pretty).unwrap();
    let mut store = Store::open(dir.clone());
    assert_eq!(store.db.chats.len(), 1);
    assert_eq!(store.db.chats[0].messages.len(), 2);
    assert_eq!(store.db.config.assistant_name, "舊名字");
    // 原檔備份存在且內容為遷移前 pretty
    let bak = std::fs::read_to_string(dir.join("data.json.bak-v07")).unwrap();
    assert_eq!(bak, pretty);
    // 快照已 compact（單行）、journal/meta 建立
    let snap = std::fs::read_to_string(dir.join("data.json")).unwrap();
    assert!(!snap.contains('\n'), "快照應為 compact 單行");
    assert!(dir.join("data.journal.jsonl").exists());
    assert!(dir.join("data.meta.json").exists());
    // 遷移後寫入 + 重開
    store.db.chats[0].draft = "遷移後".into();
    store.save();
    drop(store);
    let store2 = Store::open(dir.clone());
    assert_eq!(store2.db.chats[0].draft, "遷移後");
    assert_eq!(store2.db.goals[0].title, "舊目標");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn external_snapshot_edit_wins_over_journal() {
    let dir = temp_dir("external");
    let mut store = Store::open(dir.clone());
    store.db.chats.push(chat("c1", "原標題", &["內容"]));
    store.save();
    store.compact(); // 標題進快照
    store.db.chats[0].draft = "journal 草稿".into();
    store.save();
    drop(store);
    // 模擬降版/手改 data.json：直接改快照標題
    let snap = std::fs::read_to_string(dir.join("data.json")).unwrap();
    std::fs::write(dir.join("data.json"), snap.replace("原標題", "外部標題")).unwrap();
    let store2 = Store::open(dir.clone());
    assert_eq!(store2.db.chats[0].title, "外部標題", "外部改寫應以 data.json 為準");
    // 舊 journal 被備份而非重播覆蓋
    let has_bak = std::fs::read_dir(&dir).unwrap().flatten()
        .any(|e| e.file_name().to_string_lossy().starts_with("data.journal.jsonl.bak-"));
    assert!(has_bak);
    let _ = std::fs::remove_dir_all(&dir);
}

// ---------- 倒排索引正確性 ----------

#[test]
fn chat_index_matches_substring_semantics() {
    let dir = temp_dir("index");
    let mut store = Store::open(dir.clone());
    store.db.chats.push(chat("c1", "晨報討論", &["幫我整理烏龍茶訂單", "好的，烏龍茶共三箱", "Rust journal 設計"]));
    store.db.chats.push(chat("c2", "其他", &["今天喝綠茶", "烏龍茶也不錯"]));
    store.db.chats[1].updated_at = 2000;
    store.save();
    let hits = store.search_chats("烏龍茶", 10);
    assert_eq!(hits.len(), 3);
    // updatedAt 較新的 c2 先
    assert_eq!(hits[0]["chatId"], "c2");
    assert!(hits.iter().all(|h| h["snippet"].as_str().unwrap().contains("烏龍茶")));
    // 標題命中
    let title = store.search_chats("晨報", 10);
    assert_eq!(title.len(), 1);
    assert_eq!(title[0]["role"], "title");
    // 單字元查詢（unigram）
    assert!(!store.search_chats("茶", 10).is_empty());
    // 英數子字串（部分詞）
    assert_eq!(store.search_chats("jour", 10).len(), 1);
    assert_eq!(store.search_chats("RUST", 10).len(), 1, "大小寫不敏感");
    // miss
    assert!(store.search_chats("不存在的詞", 10).is_empty());
    // limit
    assert_eq!(store.search_chats("烏龍茶", 2).len(), 2);
    // 增量：改訊息後索引跟上（經 save）
    store.db.chats[0].messages[0].text = "改談咖啡豆".into();
    store.save();
    assert_eq!(store.search_chats("咖啡豆", 10).len(), 1);
    assert_eq!(store.search_chats("烏龍茶訂單", 10).len(), 0);
    // 未 save 直接改 db 也要跟上（sync fingerprint）
    store.db.chats.push(chat("c3", "未存對話", &["獨特詞彙xyz"]));
    assert_eq!(store.search_chats("獨特詞彙", 10).len(), 1);
    // 刪除對話後不再命中
    store.db.chats.retain(|c| c.id != "c3");
    store.save();
    assert!(store.search_chats("獨特詞彙", 10).is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn memory_index_incremental_and_tfidf() {
    let dir = temp_dir("memindex");
    let store = Store::open(dir.clone());
    std::fs::write(dir.join("MEMORY.md"),
        "# 記憶\n使用者喜歡烏龍茶\n烏龍茶訂單已確認，烏龍茶訂單共三箱\n今天天氣很好\n").unwrap();
    let hits = store.memory_search("烏龍茶 訂單");
    assert!(!hits.is_empty());
    assert!(hits[0]["snippet"].as_str().unwrap().contains("訂單已確認"));
    assert_eq!(hits[0]["method"], "tfidf-bigram");
    // 外部改檔後索引增量跟上
    std::fs::write(dir.join("memory/note.md"), "全新事實：喜歡手沖咖啡\n").unwrap();
    let hits2 = store.memory_search("手沖咖啡");
    assert_eq!(hits2.len(), 1);
    assert_eq!(hits2[0]["path"], "memory/note.md");
    // 刪檔後不再命中
    std::fs::remove_file(dir.join("memory/note.md")).unwrap();
    assert!(store.memory_search("手沖咖啡").is_empty());
    // miss
    assert!(store.memory_search("不存在的詞彙qqzz").is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

// ---------- gzip ----------

#[test]
fn gzip_roundtrip_via_python_and_ratio() {
    // 組裝前主 UI 資產真實壓縮率（Phase4 拆檔後遞迴串接）
    let html = assets_text().into_bytes();
    let gz = util::gzip_compress(&html);
    println!("assets {} -> gzip {} ({:.1}%)", html.len(), gz.len(),
        gz.len() as f64 * 100.0 / html.len() as f64);
    assert!(gz.len() < html.len() / 3, "壓縮率應優於 3x：{} -> {}", html.len(), gz.len());
    assert_eq!(&gz[0..2], &[0x1f, 0x8b]);
    // 各種輸入：空、小、重複、隨機（stored fallback）、中文
    let cases: Vec<Vec<u8>> = vec![
        vec![],
        b"a".to_vec(),
        b"hello world ".repeat(1000),
        (0..5000u32).map(|i| (i.wrapping_mul(2654435761) >> 24) as u8).collect(),
        "烏龍茶訂單與半導體晨報。".repeat(500).into_bytes(),
        html.clone(),
    ];
    // 用 python gzip 解驗（無 python3 時跳過解驗、只驗 header/crc 欄位）
    let dir = temp_dir("gzip");
    for (i, data) in cases.iter().enumerate() {
        let gz = util::gzip_compress(data);
        // trailer: crc32 + isize
        let crc = u32::from_le_bytes(gz[gz.len() - 8..gz.len() - 4].try_into().unwrap());
        let isize = u32::from_le_bytes(gz[gz.len() - 4..].try_into().unwrap());
        assert_eq!(crc, util::crc32(data), "case {} crc", i);
        assert_eq!(isize as usize, data.len(), "case {} isize", i);
        let gz_path = dir.join(format!("case{}.gz", i));
        std::fs::write(&gz_path, &gz).unwrap();
        let out = std::process::Command::new("python3")
            .args(["-c",
                "import gzip,sys; sys.stdout.buffer.write(gzip.decompress(open(sys.argv[1],'rb').read()))",
                gz_path.to_str().unwrap()])
            .output();
        if let Ok(out) = out {
            assert!(out.status.success(), "case {} python gzip 解壓失敗：{}",
                i, String::from_utf8_lossy(&out.stderr));
            assert_eq!(out.stdout, *data, "case {} 解壓內容不符", i);
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

// ---------- HTTP gzip / ETag / keep-alive ----------

#[test]
fn http_gzip_etag_keepalive() {
    use std::io::{Read, Write};
    let port = {
        let l = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        l.local_addr().unwrap().port()
    };
    let handler: meowse::http::Handler = std::sync::Arc::new(|req| {
        if req.path == "/big" {
            meowse::http::Response::html(&"<html>烏龍茶晨報內容填充</html>".repeat(200))
        } else {
            meowse::http::Response::text(200, "ok")
        }
    });
    std::thread::spawn(move || {
        let _ = meowse::http::serve(port, handler);
    });
    std::thread::sleep(Duration::from_millis(200));
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let read_response = |stream: &mut std::net::TcpStream| -> (String, Vec<u8>) {
        let mut buf = Vec::new();
        let mut chunk = [0u8; 8192];
        // 先讀 header
        let header_end = loop {
            let n = stream.read(&mut chunk).unwrap();
            assert!(n > 0, "連線提前關閉");
            buf.extend_from_slice(&chunk[..n]);
            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                break pos + 4;
            }
        };
        let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
        let len: usize = head.lines()
            .find_map(|l| l.to_lowercase().strip_prefix("content-length:")
                .map(|v| v.trim().parse().unwrap_or(0)))
            .unwrap_or(0);
        while buf.len() - header_end < len {
            let n = stream.read(&mut chunk).unwrap();
            assert!(n > 0);
            buf.extend_from_slice(&chunk[..n]);
        }
        (head, buf[header_end..header_end + len].to_vec())
    };
    // 1) gzip 協商 + ETag
    stream.write_all(b"GET /big HTTP/1.1\r\nHost: x\r\nAccept-Encoding: gzip\r\n\r\n").unwrap();
    let (head, body) = read_response(&mut stream);
    assert!(head.contains("200"), "{}", head);
    assert!(head.to_lowercase().contains("content-encoding: gzip"), "{}", head);
    assert_eq!(&body[0..2], &[0x1f, 0x8b], "body 應為 gzip");
    let etag = head.lines()
        .find_map(|l| l.strip_prefix("ETag: ").map(|v| v.trim().to_string()))
        .expect("應有 ETag");
    // 2) keep-alive 同連線第二請求 + If-None-Match -> 304
    stream.write_all(format!(
        "GET /big HTTP/1.1\r\nHost: x\r\nAccept-Encoding: gzip\r\nIf-None-Match: {}\r\n\r\n",
        etag).as_bytes()).unwrap();
    let (head2, body2) = read_response(&mut stream);
    assert!(head2.contains("304"), "{}", head2);
    assert!(body2.is_empty());
    // 3) 同連線第三請求（keep-alive 真的可用）
    stream.write_all(b"GET / HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n").unwrap();
    let (head3, body3) = read_response(&mut stream);
    assert!(head3.contains("200"), "{}", head3);
    assert_eq!(body3, b"ok");
}

// ---------- Pi 生命週期 ----------

#[test]
fn session_pool_lru_and_idle_reap() {
    use meowse::pi::{Session, SessionPool};
    use std::sync::{Arc, Mutex};
    let cb: meowse::pi::EventCb = Arc::new(|_| {});
    let waiters = Arc::new(Mutex::new(std::collections::HashMap::new()));
    let mut pool = SessionPool::new(2, 1000);
    let mk = || Arc::new(Session::spawn_demo(cb.clone(), waiters.clone()));
    pool.insert("a".into(), mk());
    std::thread::sleep(Duration::from_millis(5));
    pool.insert("b".into(), mk());
    assert_eq!(pool.len(), 2);
    // get a 更新 LRU，insert c 應淘汰 b
    assert!(pool.get("a").is_some());
    std::thread::sleep(Duration::from_millis(5));
    let evicted = pool.insert("c".into(), mk());
    assert_eq!(evicted, vec!["b".to_string()]);
    assert!(pool.contains("a") && pool.contains("c") && !pool.contains("b"));
    // 閒置回收：now 推到未來
    let reaped = pool.reap_idle(util::now_ms() + 60_000);
    assert_eq!(reaped.len(), 2);
    assert!(pool.is_empty());
}

#[test]
fn set_model_same_model_skips_rpc() {
    use meowse::pi::Session;
    use std::sync::{Arc, Mutex};
    let cb: meowse::pi::EventCb = Arc::new(|_| {});
    let waiters = Arc::new(Mutex::new(std::collections::HashMap::new()));
    let s = Session::spawn_demo(cb, waiters);
    let r1 = s.set_model("litellm", "model-a").unwrap();
    assert_eq!(r1["success"], true);
    assert!(r1.get("skipped").is_none());
    let r2 = s.set_model("litellm", "model-a").unwrap();
    assert_eq!(r2["skipped"], true, "同模型應跳過 RPC");
    assert_eq!(s.model_skips(), 1);
    let r3 = s.set_model("litellm", "model-b").unwrap();
    assert!(r3.get("skipped").is_none(), "換模型要真送");
    assert_eq!(s.model_skips(), 1);
}

#[cfg(unix)]
#[test]
fn pi_kill_reaps_zombie_and_drop_reaps() {
    use meowse::pi::Session;
    use std::os::unix::fs::PermissionsExt;
    use std::sync::Arc;
    let dir = temp_dir("zombie");
    // fake pi：讀 stdin 直到 EOF（模擬常駐 RPC 程序）
    let script = dir.join("fake-pi.sh");
    std::fs::write(&script, "#!/bin/sh\nwhile IFS= read -r line; do :; done\n").unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    let cb: meowse::pi::EventCb = Arc::new(|_| {});
    let session = Session::spawn_pi(script.to_str().unwrap(), &dir, "", cb.clone()).unwrap();
    let pid = session.child_pid().expect("應有 child pid");
    assert!(std::path::Path::new(&format!("/proc/{}", pid)).exists());
    session.kill();
    // kill 已 wait 回收：/proc 不應存在（zombie 會殘留 /proc 條目）
    let mut gone = false;
    for _ in 0..50 {
        if !std::path::Path::new(&format!("/proc/{}", pid)).exists() {
            gone = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(gone, "kill 後 child 未被 wait 回收（zombie）pid={}", pid);
    assert!(!session.is_alive());
    session.kill(); // 冪等
    drop(session);
    // Drop 也回收
    let session2 = Session::spawn_pi(script.to_str().unwrap(), &dir, "", cb).unwrap();
    let pid2 = session2.child_pid().unwrap();
    drop(session2);
    let mut gone2 = false;
    for _ in 0..50 {
        if !std::path::Path::new(&format!("/proc/{}", pid2)).exists() {
            gone2 = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(gone2, "Drop 未回收 child pid={}", pid2);
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn pi_version_cached_and_timeout() {
    use std::os::unix::fs::PermissionsExt;
    let dir = temp_dir("version");
    let script = dir.join("fake-pi.sh");
    std::fs::write(&script, "#!/bin/sh\necho 9.9.9-test\n").unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(meowse::pi::cached_pi_version(&script).is_none());
    assert_eq!(meowse::pi::pi_version(&script), "9.9.9-test");
    assert_eq!(meowse::pi::cached_pi_version(&script).as_deref(), Some("9.9.9-test"));
    // 卡住的 --version 逾時回收，不拖死呼叫端
    let hang = dir.join("hang-pi.sh");
    std::fs::write(&hang, "#!/bin/sh\nsleep 30\n").unwrap();
    std::fs::set_permissions(&hang, std::fs::Permissions::from_mode(0o755)).unwrap();
    let t = Instant::now();
    let v = meowse::pi::pi_version(&hang);
    assert!(t.elapsed() < Duration::from_secs(6), "逾時應在約 3 秒內返回，實際 {:?}", t.elapsed());
    assert!(v.contains("逾時"), "{}", v);
    let _ = std::fs::remove_dir_all(&dir);
}
