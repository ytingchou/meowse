//! v0.15 程序樹 / 單例鎖 / heartbeat 整合測試（S-4/S-5/A-2/A-3）。
//! 硬規則：不含任何 credentials 字面量，值一律執行期組裝。

use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

use meowse::v15::*;

fn tmp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "meowse-v15-{}-{}-{}",
        tag,
        std::process::id(),
        now_ms()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn wait_until<F: FnMut() -> bool>(timeout: Duration, mut cond: F) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        if cond() {
            return true;
        }
        if Instant::now() >= deadline {
            return cond();
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// spawn 一個 sh，它再生一個 sleep 孫程序並把孫程序 pid 寫進檔案。
#[cfg(unix)]
fn spawn_sh_with_grandchild(pidfile: &PathBuf) -> std::process::Child {
    let mut cmd = Command::new("sh");
    cmd.args([
        "-c",
        "sleep 30 & echo $! > \"$1\"; wait",
        "sh",
        pidfile.to_str().unwrap(),
    ]);
    configure_child_tree(&mut cmd);
    cmd.spawn().unwrap()
}

#[cfg(unix)]
fn read_grandchild_pid(pidfile: &PathBuf) -> u32 {
    let ok = wait_until(Duration::from_secs(5), || {
        std::fs::read_to_string(pidfile)
            .map(|s| s.trim().parse::<u32>().is_ok())
            .unwrap_or(false)
    });
    assert!(ok, "grandchild pidfile never appeared");
    std::fs::read_to_string(pidfile)
        .unwrap()
        .trim()
        .parse()
        .unwrap()
}

#[cfg(unix)]
#[test]
fn kill_tree_kills_grandchild() {
    let dir = tmp_dir("kill-tree");
    let pidfile = dir.join("grandchild.pid");
    let mut child = spawn_sh_with_grandchild(&pidfile);
    let grandchild = read_grandchild_pid(&pidfile);
    assert!(process_alive(child.id()));
    assert!(process_alive(grandchild), "grandchild should be alive");
    assert!(process_group_alive(child.id()));

    let outcome = kill_tree_with_grace(&mut child, Duration::from_secs(2)).unwrap();
    assert!(outcome.group_gone, "outcome: {:?}", outcome);
    assert!(
        wait_until(Duration::from_secs(2), || !process_alive(grandchild)),
        "grandchild {} survived kill_tree",
        grandchild
    );
    assert!(matches!(child.try_wait(), Ok(Some(_))));
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn spawn_in_tree_and_attach_validation() {
    // 有 configure 的子程序：attach 驗證通過，TreeChild 整樹回收
    let mut cmd = Command::new("sh");
    cmd.args(["-c", "sleep 30"]);
    let mut tree = spawn_in_tree(&mut cmd).unwrap();
    let guard = attach_child_tree(tree.child()).unwrap();
    assert_eq!(guard.pid(), tree.id());
    let outcome = tree.kill_tree_with_grace(Duration::from_secs(2)).unwrap();
    assert!(outcome.group_gone, "outcome: {:?}", outcome);
    drop(guard);
    drop(tree);

    // 沒 configure 的子程序不是 group leader：attach 當場報錯，不假裝管得到
    let mut bare = Command::new("sh")
        .args(["-c", "sleep 30"])
        .spawn()
        .unwrap();
    assert!(attach_child_tree(&bare).is_err());
    let _ = bare.kill();
    let _ = bare.wait();
}

#[cfg(windows)]
#[test]
fn spawn_in_tree_windows_job_kills_tree() {
    let mut cmd = Command::new("cmd");
    cmd.args(["/C", "ping -n 30 127.0.0.1 > nul"]);
    let mut tree = spawn_in_tree(&mut cmd).unwrap();
    assert!(process_alive(tree.id()));
    let outcome = tree
        .kill_tree_with_grace(Duration::from_millis(500))
        .unwrap();
    assert!(outcome.group_gone, "outcome: {:?}", outcome);
    assert!(matches!(tree.try_wait(), Ok(Some(_))));
}

#[test]
fn singleton_second_acquire_rejected_with_holder_info() {
    let dir = tmp_dir("singleton");
    let lock_path = dir.join("meowse.lock");

    let mut guard = acquire_singleton(&lock_path, 18080).unwrap();
    assert_eq!(guard.info().pid, std::process::id());
    assert_eq!(guard.info().port, 18080);

    // 第二個 acquire 被拒，且拿到正確的持有者資訊
    match acquire_singleton(&lock_path, 18081) {
        Err(AcquireError::AlreadyRunning { info }) => {
            assert_eq!(info.pid, std::process::id());
            assert_eq!(info.port, 18080);
            assert_eq!(info.started_ms, guard.info().started_ms);
        }
        other => panic!("expected AlreadyRunning, got {:?}", other.map(|_| ())),
    }

    // 綁埠後補寫，第二實例看到的是新埠
    guard.update_port(18082).unwrap();
    match acquire_singleton(&lock_path, 18081) {
        Err(AcquireError::AlreadyRunning { info }) => {
            assert_eq!(info.port, 18082);
        }
        other => panic!("expected AlreadyRunning, got {:?}", other.map(|_| ())),
    }
    let read_back = read_singleton_info(&lock_path).unwrap().unwrap();
    assert_eq!(read_back.port, 18082);
    assert_eq!(read_back.pid, std::process::id());

    // 釋放後可以再取得（鎖本身仲裁，不是 pid 檔殘留判斷）
    drop(guard);
    let guard2 = acquire_singleton(&lock_path, 18083).unwrap();
    assert_eq!(guard2.info().port, 18083);
    drop(guard2);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn heartbeat_write_read_and_stale_verdict() {
    let dir = tmp_dir("heartbeat");
    let path = dir.join("heartbeat.txt");

    // 缺檔 = Missing / stale
    assert_eq!(
        check_heartbeat(&path, None, 5_000),
        HeartbeatVerdict::Missing
    );
    assert!(heartbeat_is_stale(None, now_ms(), 5_000));

    let hb = write_heartbeat(&path, 1).unwrap();
    assert_eq!(hb.pid, std::process::id());
    let read_back = read_heartbeat(&path).unwrap().unwrap();
    assert_eq!(read_back, hb);

    // 門檻內 fresh、超過門檻 stale、pid 不符不可信
    assert!(heartbeat_verdict(Some(&hb), Some(hb.pid), hb.ts_ms + 4_999, 5_000).is_fresh());
    assert_eq!(
        heartbeat_verdict(Some(&hb), Some(hb.pid), hb.ts_ms + 5_001, 5_000),
        HeartbeatVerdict::Stale { age_ms: 5_001 }
    );
    assert_eq!(
        heartbeat_verdict(Some(&hb), Some(hb.pid + 1), hb.ts_ms, 5_000),
        HeartbeatVerdict::WrongPid { found: hb.pid }
    );
    assert!(check_heartbeat(&path, Some(hb.pid), 60_000).is_fresh());

    // 背景心跳：序號持續增加，stop 後停寫
    let mut handle = spawn_heartbeat(path.clone(), Duration::from_millis(50));
    let advanced = wait_until(Duration::from_secs(2), || {
        read_heartbeat(&path)
            .ok()
            .flatten()
            .map(|h| h.seq >= 3)
            .unwrap_or(false)
    });
    assert!(advanced, "background heartbeat seq did not advance");
    assert_eq!(handle.last_error(), None);
    handle.stop();
    let seq_at_stop = read_heartbeat(&path).unwrap().unwrap().seq;
    std::thread::sleep(Duration::from_millis(180));
    assert_eq!(
        read_heartbeat(&path).unwrap().unwrap().seq,
        seq_at_stop,
        "heartbeat kept writing after stop"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(target_os = "linux")]
#[test]
fn cleanup_orphans_kills_orphaned_grandchild() {
    let dir = tmp_dir("cleanup");
    let pidfile = dir.join("grandchild.pid");
    let record_path = dir.join("tree.pid");
    let mut child = spawn_sh_with_grandchild(&pidfile);
    let grandchild = read_grandchild_pid(&pidfile);

    let record = record_tree(&child);
    assert_eq!(record.pid, child.id());
    assert_eq!(record.pgid, child.id(), "configured child must lead its group");
    assert_ne!(record.start_ticks, 0, "linux must provide start identity");
    write_tree_record(&record_path, &record).unwrap();

    // 只殺 leader，模擬 supervisor 被殺後孫程序變孤兒（S-4）
    let status = Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status()
        .unwrap();
    assert!(status.success());
    let _ = child.wait();
    assert!(
        wait_until(Duration::from_secs(2), || process_alive(grandchild)),
        "grandchild should survive as orphan before cleanup"
    );

    let outcome =
        cleanup_orphans_with_grace(&record_path, Duration::from_secs(2)).unwrap();
    assert_eq!(outcome.decision, OrphanDecision::KillTree);
    assert!(outcome.killed, "outcome: {:?}", outcome);
    assert!(outcome.record_removed, "outcome: {:?}", outcome);
    assert!(
        wait_until(Duration::from_secs(2), || !process_alive(grandchild)),
        "orphaned grandchild {} survived cleanup",
        grandchild
    );
    assert!(!record_path.exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(target_os = "linux")]
#[test]
fn cleanup_orphans_refuses_pid_reuse_and_bad_records() {
    let dir = tmp_dir("cleanup-refuse");
    let record_path = dir.join("tree.pid");

    // pid 是活著的本程序，但啟動識別不符 = pid 已被重用的形狀：不殺
    let own = observe_process(std::process::id()).unwrap();
    let reused = TreeRecord {
        pid: std::process::id(),
        pgid: std::process::id(),
        start_ticks: own.start_ticks + 999_999,
        started_ms: now_ms(),
    };
    write_tree_record(&record_path, &reused).unwrap();
    let outcome =
        cleanup_orphans_with_grace(&record_path, Duration::from_millis(100)).unwrap();
    assert_eq!(outcome.decision, OrphanDecision::PidReused);
    assert!(!outcome.killed);
    assert!(!outcome.record_removed, "conservative decision keeps pidfile");
    assert!(record_path.exists());

    // 不合理的紀錄（pgid 1）不殺
    let bad = TreeRecord {
        pid: 1,
        pgid: 1,
        start_ticks: 12345,
        started_ms: now_ms(),
    };
    write_tree_record(&record_path, &bad).unwrap();
    let outcome =
        cleanup_orphans_with_grace(&record_path, Duration::from_millis(100)).unwrap();
    assert_eq!(outcome.decision, OrphanDecision::InvalidRecord);
    assert!(!outcome.killed);

    // 沒有 pidfile
    std::fs::remove_file(&record_path).unwrap();
    let outcome = cleanup_orphans(&record_path).unwrap();
    assert_eq!(outcome.decision, OrphanDecision::NoRecord);
    assert!(!outcome.killed);
    let _ = std::fs::remove_dir_all(&dir);
}
