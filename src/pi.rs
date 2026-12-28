//! Pi Coding Agent 整合：discover（發現/解析）+ session（RPC）。
mod discover;
mod session;

pub use self::discover::{cached_pi_version, find_pi, pi_version, spawn_preview, PiInfo};
pub(crate) use self::discover::find_pi_fast;
pub use self::session::{plan_pi_spawn, probe_models, split_records, EventCb, PiSpawnPlan, Session, SessionPool};
pub(crate) use self::session::HelpWaiters;

#[cfg(test)]
mod tests {
use super::discover::*;
use super::session::split_records;
use serde_json::Value;
use std::path::{Path, PathBuf};

#[test]
fn framing_u2028_not_split() {
// U+2028 在 JSON 字串內合法，不可被當換行切開
let buf = "{\"type\":\"message_update\",\"delta\":\"a\u{2028}b\"}\n{\"type\":\"agent_end\"}\n{\"partial\"";
let (records, rest) = split_records(buf);
assert_eq!(records.len(), 2);
assert!(records[0].contains('\u{2028}'));
let v: Value = serde_json::from_str(&records[0]).unwrap();
assert_eq!(v["delta"], "a\u{2028}b");
assert_eq!(rest, "{\"partial\"");
// CRLF 容忍
let (records, _) = split_records("{\"a\":1}\r\n");
assert_eq!(records[0], "{\"a\":1}");
}

#[test]
fn pathext_parse_and_candidates() {
assert_eq!(parse_pathext(Some(".COM;.EXE;.BAT;.CMD;.VBS")), vec![".com", ".exe", ".bat", ".cmd"]);
assert_eq!(parse_pathext(None), vec![".com", ".exe", ".bat", ".cmd"]);
assert_eq!(parse_pathext(Some("")), vec![".com", ".exe", ".bat", ".cmd"]);
// PATHEXT 順序決定優先序：.CMD 在 .EXE 前就先找 pi.cmd
let exts = parse_pathext(Some(".CMD;.EXE"));
assert_eq!(candidate_names(true, &exts), vec!["pi.cmd", "pi.exe", "pi"]);
assert_eq!(candidate_names(false, &exts), vec!["pi"]);
}

#[test]
fn explicit_expand_and_resolve() {
let exts = parse_pathext(Some(".EXE;.CMD;.BAT"));
let v = expand_explicit(r"C:\Users\u\AppData\Roaming\npm\pi", true, &exts);
assert_eq!(v[1].display().to_string(), r"C:\Users\u\AppData\Roaming\npm\pi.cmd");
assert_eq!(expand_explicit("/home/u/.local/bin/pi", false, &exts).len(), 1);
assert_eq!(expand_explicit(r"C:\npm\pi.cmd", true, &exts).len(), 1);
// dir 優先於副檔名：第一個 dir 的 pi.bat 勝過第二個 dir 的 pi.exe
let dirs = vec![PathBuf::from("/a"), PathBuf::from("/b")];
let names = candidate_names(true, &exts);
let found = resolve_in_dirs(&dirs, &names, |p| {
p == Path::new("/a/pi.bat") || p == Path::new("/b/pi.exe")
});
assert_eq!(found.unwrap(), PathBuf::from("/a/pi.bat"));
assert!(resolve_in_dirs(&dirs, &names, |_| false).is_none());
}

#[test]
fn cmd_quoting() {
assert_eq!(quote_cmd_arg("plain"), "\"plain\"");
assert_eq!(quote_cmd_arg(r"C:\Program Files\pi.cmd"), "\"C:\\Program Files\\pi.cmd\"");
assert_eq!(quote_cmd_arg("a & b | c"), "\"a & b | c\"");
assert_eq!(quote_cmd_arg("say \"hi\""), "\"say \\\"hi\\\"\"");
assert_eq!(quote_cmd_arg(""), "\"\"");
assert_eq!(
build_cmd_c_line(r"C:\npm\pi.cmd", &["--mode", "rpc"]),
"/D /S /C \"\"C:\\npm\\pi.cmd\" \"--mode\" \"rpc\"\""
);
assert_eq!(pi_kind(Path::new("pi.CMD")), "cmd");
assert!(is_batch(Path::new("pi.bat")));
assert!(!is_batch(Path::new("pi.exe")));
assert!(spawn_preview(Path::new(r"C:\npm\pi.cmd")).starts_with("cmd.exe /D /S /C"));
}
}
