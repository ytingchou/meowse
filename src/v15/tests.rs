// Phase3 拆分：自 src/v15.rs 機械搬移（原 mod tests），行為不變。
use super::*;

fn record() -> TreeRecord {
    TreeRecord {
        pid: 4242,
        pgid: 4242,
        start_ticks: 987_654,
        started_ms: 1_700_000_000_000,
    }
}

fn observed(start_ticks: u64, pgid: u32, state: char) -> ObservedProcess {
    ObservedProcess {
        pid: 4242,
        pgid,
        start_ticks,
        state,
    }
}

#[test]
fn orphan_decision_matrix() {
    let rec = record();
    // 同一個程序、仍是 leader → 回收
    assert_eq!(
        orphan_decision(&rec, Some(&observed(987_654, 4242, 'S')), true),
        OrphanDecision::KillTree
    );
    // leader 已死、group 還有人 → 回收孤兒
    assert_eq!(
        orphan_decision(&rec, None, true),
        OrphanDecision::KillTree
    );
    // 都沒了 → 清 pidfile
    assert_eq!(
        orphan_decision(&rec, None, false),
        OrphanDecision::AlreadyGone
    );
    // pid 被重用（啟動識別不同）→ 絕對不殺
    assert_eq!(
        orphan_decision(&rec, Some(&observed(111, 4242, 'S')), true),
        OrphanDecision::PidReused
    );
    // 同程序但已不在原 group → 不冒險
    assert_eq!(
        orphan_decision(&rec, Some(&observed(987_654, 1000, 'S')), true),
        OrphanDecision::NotGroupLeader
    );
    // 拿不到啟動識別 → 保守不殺
    assert_eq!(
        orphan_decision(&rec, Some(&observed(0, 4242, 'S')), true),
        OrphanDecision::Unverifiable
    );
    // leader zombie、group 還有人 → 回收孤兒
    assert_eq!(
        orphan_decision(&rec, Some(&observed(987_654, 4242, 'Z')), true),
        OrphanDecision::KillTree
    );
    assert_eq!(
        orphan_decision(&rec, Some(&observed(987_654, 4242, 'Z')), false),
        OrphanDecision::AlreadyGone
    );
    // 紀錄不合理 → 不殺
    let mut bad = record();
    bad.pgid = 1;
    assert_eq!(
        orphan_decision(&bad, None, true),
        OrphanDecision::InvalidRecord
    );
    let mut bad = record();
    bad.start_ticks = 0;
    assert_eq!(
        orphan_decision(&bad, None, true),
        OrphanDecision::InvalidRecord
    );
    let mut bad = record();
    bad.pgid = 4243;
    assert_eq!(
        orphan_decision(&bad, Some(&observed(987_654, 4243, 'S')), true),
        OrphanDecision::InvalidRecord
    );
}

#[test]
fn heartbeat_stale_boundaries() {
    let hb = Heartbeat {
        pid: 100,
        ts_ms: 10_000,
        seq: 7,
    };
    // 剛好等於門檻還算 fresh，超過才 stale
    assert_eq!(
        heartbeat_verdict(Some(&hb), Some(100), 15_000, 5_000),
        HeartbeatVerdict::Fresh { age_ms: 5_000 }
    );
    assert_eq!(
        heartbeat_verdict(Some(&hb), Some(100), 15_001, 5_000),
        HeartbeatVerdict::Stale { age_ms: 5_001 }
    );
    // 時鐘回撥（ts 在未來）不誤殺
    assert!(heartbeat_verdict(Some(&hb), None, 9_000, 5_000).is_fresh());
    // 缺檔 / pid 不符
    assert_eq!(
        heartbeat_verdict(None, Some(100), 15_000, 5_000),
        HeartbeatVerdict::Missing
    );
    assert_eq!(
        heartbeat_verdict(Some(&hb), Some(200), 10_100, 5_000),
        HeartbeatVerdict::WrongPid { found: 100 }
    );
    assert!(heartbeat_is_stale(None, 0, 5_000));
    assert!(!heartbeat_is_stale(Some(&hb), 12_000, 5_000));
    assert!(heartbeat_is_stale(Some(&hb), 99_000, 5_000));
}

#[test]
fn record_formats_roundtrip() {
    let rec = record();
    assert_eq!(TreeRecord::parse(&rec.to_record_string()), Some(rec));
    assert_eq!(TreeRecord::parse("garbage\n"), None);
    let info = SingletonInfo {
        pid: 123,
        port: 8080,
        started_ms: 42,
        start_ticks: 7,
    };
    assert_eq!(SingletonInfo::parse(&info.to_record_string()), Some(info));
    let hb = Heartbeat {
        pid: 9,
        ts_ms: 123_456,
        seq: 3,
    };
    assert_eq!(Heartbeat::parse(&hb.to_record_string()), Some(hb));
    assert_eq!(SINGLETON_HEADER.len() as u64, SINGLETON_INFO_OFFSET);
}

#[test]
fn parse_proc_stat_with_spaces_and_parens_in_comm() {
    // comm 含空白與括號：欄位切分必須從最後一個 ')' 之後開始
    let content = "4242 (my (weird) proc) S 1000 4242 4242 0 -1 4194304 \
                   100 0 0 0 10 5 0 0 20 0 3 0 987654 1000000 100";
    let obs = parse_proc_stat(4242, content).expect("parse");
    assert_eq!(obs.state, 'S');
    assert_eq!(obs.pgid, 4242);
    assert_eq!(obs.start_ticks, 987_654);
    assert_eq!(parse_proc_stat(1, "too short"), None);
}
