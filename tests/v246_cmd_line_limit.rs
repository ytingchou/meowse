//! v0.24.6：Windows cmd 命令列 8191 字元上限修復的 deterministic 檢查。
//! 根因：system prompt 全文塞進 --append-system-prompt 命令列參數，
//! pi.cmd 經 cmd.exe 啟動時超限被擋、Pi 啟動即結束、寫 stdin 變
//! pipe closed（os error 232）。修法：命令列估算超守門上限改走檔案
//! 傳遞（只傳路徑）、啟動即結束白話報錯並降級重試一次、pipe closed
//! 優雅處理附 stderr 尾巴。
//! 硬規則：本檔不含任何看起來像 credentials 的字面量。

// unix-only 整合測試在 Windows target 下未使用部分 helper
#![allow(dead_code, unused_imports)]

use meowse::effects;
use meowse::pi::{plan_pi_spawn, Session};
use meowse::util;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("meowse-v246-{}-{}", tag, util::new_id("t")));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn guard_limit_is_below_cmd_8191() {
    assert!(effects::CMD_LINE_SAFE_LIMIT < 8191);
    assert_eq!(effects::CMD_LINE_SAFE_LIMIT, 7000);
    // batch 包裝（cmd /C）估算比直接 spawn 長，守門要算進去
    let args = ["--mode", "rpc"];
    let direct = effects::estimated_cmd_line_len("pi.exe", &args, false);
    let batch = effects::estimated_cmd_line_len("pi.cmd", &args, true);
    assert!(batch > direct, "batch={} direct={}", batch, direct);
}

#[test]
fn short_prompt_stays_inline_long_prompt_goes_to_file() {
    let session_dir = Path::new(r"C:\Users\u\meowse-data\pi-sessions");
    let candidate = session_dir.join("meowse-system-prompt-test.md");
    let pi_cmd = r"C:\Users\u\AppData\Roaming\npm\pi.cmd";

    // 短 prompt：維持舊行為 inline，命令列在守門上限內
    let plan = plan_pi_spawn(pi_cmd, session_dir, "短提示", &candidate, false);
    assert!(plan.prompt_file.is_none());
    assert!(plan.args.iter().any(|a| a == "短提示"));
    assert!(plan.cmd_line_len <= effects::CMD_LINE_SAFE_LIMIT);

    // >8191（cmd 上限）與 >32767（CreateProcess 上限）都改走檔案：
    // 命令列只剩路徑、內容不進任何參數、長度回到守門上限內
    for n in [9_000usize, 40_000usize] {
        let prompt = "記".repeat(n);
        let plan = plan_pi_spawn(pi_cmd, session_dir, &prompt, &candidate, false);
        assert_eq!(plan.prompt_file.as_deref(), Some(candidate.as_path()), "n={}", n);
        assert!(
            plan.cmd_line_len <= effects::CMD_LINE_SAFE_LIMIT,
            "n={} cmd_line_len={}",
            n,
            plan.cmd_line_len
        );
        assert!(
            plan.args.iter().all(|a| a.chars().count() < 500),
            "命令列參數不得含長內容 n={}",
            n
        );
        assert!(plan.args.iter().any(|a| a.contains("meowse-system-prompt-test.md")));
    }

    // 非 batch（pi.exe）同樣守門：超限不靠 CreateProcess 的 32767 硬撐
    let prompt = "x".repeat(9_000);
    let plan = plan_pi_spawn(r"C:\pi\pi.exe", session_dir, &prompt, &candidate, false);
    assert!(plan.prompt_file.is_some());
    assert!(plan.cmd_line_len <= effects::CMD_LINE_SAFE_LIMIT);

    // force_file（降級重試）：短 prompt 也改走檔案
    let plan = plan_pi_spawn(pi_cmd, session_dir, "短提示", &candidate, true);
    assert!(plan.prompt_file.is_some());
    assert!(plan.args.iter().all(|a| a != "短提示"));
}

#[test]
fn broken_pipe_detection_covers_windows_232() {
    // Windows ERROR_NO_DATA (232) / ERROR_BROKEN_PIPE (109) / Unix BrokenPipe
    assert!(effects::is_broken_pipe(&std::io::Error::from_raw_os_error(232)));
    assert!(effects::is_broken_pipe(&std::io::Error::from_raw_os_error(109)));
    assert!(effects::is_broken_pipe(&std::io::Error::new(
        std::io::ErrorKind::BrokenPipe,
        "closed"
    )));
    assert!(!effects::is_broken_pipe(&std::io::Error::new(
        std::io::ErrorKind::NotFound,
        "missing"
    )));
}

#[cfg(unix)]
fn write_fake_pi(dir: &Path, body: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let script = dir.join("fake-pi.sh");
    std::fs::write(&script, format!("#!/bin/sh\n{}\n", body)).unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    script
}


/// fake pi 腳本剛寫完就 exec 偶發 ETXTBSY 等 spawn 層錯誤（真 Pi
/// 執行檔不會剛被寫入）：只對「啟動 Pi 失敗」重試，行為斷言不放寬。
#[cfg(unix)]
fn spawn_fake_pi(
    script: &Path,
    dir: &Path,
    prompt: &str,
) -> Result<Session, String> {
    let mut last = String::new();
    for _ in 0..3 {
        let cb: meowse::pi::EventCb = Arc::new(|_| {});
        match Session::spawn_pi(script.to_str().unwrap(), dir, prompt, cb) {
            Ok(s) => return Ok(s),
            Err(e) if e.contains("啟動 Pi 失敗") => {
                last = e;
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(e) => return Err(e),
        }
    }
    Err(last)
}

/// 長 prompt（>32767）真 spawn：fake pi 收到的是檔案路徑、檔案內容
/// 與原 prompt 逐字相同（完整傳遞不截斷）；kill 後暫存檔被刪。
#[cfg(unix)]
#[test]
fn long_prompt_delivered_via_file_intact_and_cleaned_up() {
    let dir = temp_dir("long");
    let argv_record = dir.join("argv.txt");
    let prompt_record = dir.join("prompt-received.txt");
    // fake pi：記錄 argv；--append-system-prompt 的值若是既有檔案就
    // 複製檔案內容（模擬 Pi 讀 file contents），否則記錄字面值。
    let body = format!(
        r#"printf '%s\n' "$@" > "{argv}"
prev=""
for a in "$@"; do
  if [ "$prev" = "--append-system-prompt" ]; then
    if [ -f "$a" ]; then cat "$a" > "{prompt}"; else printf '%s' "$a" > "{prompt}"; fi
  fi
  prev="$a"
done
while IFS= read -r line; do :; done"#,
        argv = argv_record.display(),
        prompt = prompt_record.display()
    );
    let script = write_fake_pi(&dir, &body);
    let prompt = format!("開頭標記\n{}\n結尾標記", "記憶內容。".repeat(8_000));
    assert!(prompt.chars().count() > 32_767);
    let session = spawn_fake_pi(&script, &dir, &prompt).unwrap();
    // 等 fake pi 寫完紀錄
    let mut received = String::new();
    for _ in 0..100 {
        received = std::fs::read_to_string(&prompt_record).unwrap_or_default();
        if received == prompt {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(received, prompt, "檔案傳遞內容必須完整不截斷");
    let argv = std::fs::read_to_string(&argv_record).unwrap();
    assert!(
        argv.lines().all(|l| l.chars().count() < 500),
        "argv 不得含長內容：{}",
        argv.lines().map(|l| l.chars().count()).max().unwrap_or(0)
    );
    assert!(argv.contains("meowse-system-prompt-"), "argv 應傳暫存檔路徑：{}", argv);
    // 暫存檔存在於 pi-sessions、kill 後刪除（不留含記憶的殘檔）
    let session_dir = dir.join("pi-sessions");
    let leftovers = |d: &Path| {
        std::fs::read_dir(d)
            .map(|rd| {
                rd.flatten()
                    .filter(|e| e.file_name().to_string_lossy().starts_with("meowse-system-prompt-"))
                    .count()
            })
            .unwrap_or(0)
    };
    assert_eq!(leftovers(&session_dir), 1);
    session.kill();
    assert_eq!(leftovers(&session_dir), 0, "kill 後暫存檔應刪除");
    let _ = std::fs::remove_dir_all(&dir);
}

/// 啟動即結束（模擬 cmd 擋下）：inline 失敗自動降級檔案重試一次，
/// 總共只嘗試 2 次（有上限不無限迴圈），最後白話錯誤附 stderr 尾巴。
#[cfg(unix)]
#[test]
fn early_exit_retries_once_with_file_then_plain_error() {
    let dir = temp_dir("early");
    let count_record = dir.join("attempts.txt");
    let body = format!(
        r#"echo attempt >> "{count}"
echo "The command line is too long." >&2
exit 1"#,
        count = count_record.display()
    );
    let script = write_fake_pi(&dir, &body);
    let err = match spawn_fake_pi(&script, &dir, "短提示") {
        Ok(_) => panic!("啟動即結束應回 Err"),
        Err(e) => e,
    };
    let attempts = std::fs::read_to_string(&count_record)
        .unwrap_or_else(|e| panic!("attempts 紀錄不存在（{}）；spawn 錯誤：{}", e, err));
    assert_eq!(attempts.lines().count(), 2, "inline 一次 + 檔案降級一次，有上限");
    assert!(err.contains("啟動後立刻結束"), "{}", err);
    assert!(err.contains("The command line is too long."), "應附 stderr 尾巴：{}", err);
    assert!(err.contains("下一步"), "應給下一步：{}", err);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 子程序中途結束後寫 stdin：pipe closed 被優雅處理，白話錯誤附
/// stderr 尾巴與下一步，不 panic、不假死。
#[cfg(unix)]
#[test]
fn pipe_closed_after_child_exit_is_plain_error() {
    let dir = temp_dir("pipe");
    let body = r#"echo "fake pi boom" >&2
sleep 1
exit 3"#;
    let script = write_fake_pi(&dir, body);
    let session = spawn_fake_pi(&script, &dir, "短提示").unwrap();
    std::thread::sleep(Duration::from_millis(1_400));
    let err = session
        .request(
            serde_json::json!({"type": "get_session_stats"}),
            Duration::from_secs(5),
        )
        .expect_err("子程序已結束，request 應回 Err");
    assert!(
        err.contains("送不出去") || err.contains("已結束"),
        "應白話說明 Pi 已結束：{}",
        err
    );
    assert!(err.contains("下一步"), "應給下一步：{}", err);
    assert!(!session.is_alive());
    let _ = std::fs::remove_dir_all(&dir);
}
