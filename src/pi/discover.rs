//! Phase5：pi 發現/解析（自 pi.rs 逐字搬移，行為不變）。
use crate::effects;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::Duration;

use crate::util;
use crate::util::LockExt;


#[derive(Clone, Default)]
pub struct PiInfo {
pub found: bool,
pub path: String,
pub version: String,
pub error: String,
pub hint: String,
/// v0.7: exe | cmd | bat | script | unknown（doctor 顯示解析結果）
pub kind: String,
/// v0.7: 解析來源 MEOWSE_PI | piPath | PATH | common-dir
pub via: String,
/// v0.7: 實際 spawn 方式預覽（.cmd/.bat 會走 cmd.exe /D /S /C 包裝）
pub spawn_preview: String,
}

impl PiInfo {
pub(crate) fn to_json(&self) -> Value {
json!({"found": self.found, "path": self.path, "version": self.version,
"error": self.error, "hint": self.hint, "kind": self.kind, "via": self.via,
"spawnPreview": self.spawn_preview})
}
}

/// v0.7 pi 發現/spawn 修復（公司機器門檻）：
/// - Windows：依 PATHEXT 解析 pi.exe/pi.cmd/pi.bat（npm 全域安裝的 pi 是 pi.cmd shim，
///   Rust 直接 spawn .cmd 在舊版 std 會失敗、新版雖有包裝但引號規則不透明）；
///   spawn 統一走 `cmd.exe /D /S /C "<prog>" "<args...>"` 明確包裝（見 pi_command）。
/// - Linux/macOS：PATH 之外補 ~/.local/bin、npm global（~/.npm-global、~/node_modules/.bin
///   不算）、volta（~/.volta/bin）、fnm（~/.local/share/fnm/aliases/default/bin 與
///   $FNM_DIR/aliases/default/bin）、nvm 目前版（$NVM_BIN）、bun、pnpm。
/// 解析邏輯（PATHEXT/candidate 產生/引號）抽成純函式，Linux 上可單元測試 Windows 行為。

pub(super) fn pi_kind(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).as_deref() {
        Some("exe") | Some("com") => "exe",
        Some("cmd") => "cmd",
        Some("bat") => "bat",
        Some(_) => "script",
        None => "unknown",
    }
}

pub(super) fn is_batch(path: &Path) -> bool {
    matches!(pi_kind(path), "cmd" | "bat")
}

/// 解析 PATHEXT（".COM;.EXE;.BAT;.CMD"）→ 小寫副檔名清單（含點）。
/// 缺省/空值用 Windows 預設；只保留我們能 spawn 的 .exe/.cmd/.bat/.com 順序照 PATHEXT。
pub(super) fn parse_pathext(raw: Option<&str>) -> Vec<String> {
    let src = raw.map(|s| s.trim()).filter(|s| !s.is_empty())
        .unwrap_or(".COM;.EXE;.BAT;.CMD;.VBS;.JS;.WSF;.MSC");
    let mut out: Vec<String> = Vec::new();
    for part in src.split(';') {
        let mut ext = part.trim().to_ascii_lowercase();
        if ext.is_empty() { continue; }
        if !ext.starts_with('.') { ext = format!(".{}", ext); }
        if matches!(ext.as_str(), ".exe" | ".cmd" | ".bat" | ".com") && !out.contains(&ext) {
            out.push(ext);
        }
    }
    if out.is_empty() { out = vec![".exe".into(), ".cmd".into(), ".bat".into()]; }
    out
}

/// 某目錄下 pi 的候選檔名（依 PATHEXT 順序；Windows 另加無副檔名 shim 墊底）。
pub(super) fn candidate_names(windows: bool, pathext: &[String]) -> Vec<String> {
    if windows {
        let mut v: Vec<String> = pathext.iter().map(|e| format!("pi{}", e)).collect();
        v.push("pi".into());
        v
    } else {
        vec!["pi".into()]
    }
}

/// 明確路徑（MEOWSE_PI / piPath）的候選展開：Windows 且無副檔名時依 PATHEXT 補。
/// 純函式：exists 由呼叫端注入，方便測試。
pub(super) fn expand_explicit(raw: &str, windows: bool, pathext: &[String]) -> Vec<PathBuf> {
    let p = PathBuf::from(raw.trim().trim_matches('"'));
    let has_ext = p.extension().map(|e| !e.is_empty()).unwrap_or(false);
    if windows && !has_ext {
        let mut v: Vec<PathBuf> = pathext.iter()
            .map(|e| PathBuf::from(format!("{}{}", p.display(), e))).collect();
        v.push(p);
        v
    } else {
        vec![p]
    }
}

/// 在 dirs 依序找第一個存在的候選（dir 優先於副檔名，與 Windows PATH 語意一致）。
pub(super) fn resolve_in_dirs<F: Fn(&Path) -> bool>(
    dirs: &[PathBuf], names: &[String], exists: F,
) -> Option<PathBuf> {
    for dir in dirs {
        for name in names {
            let cand = dir.join(name);
            if exists(&cand) { return Some(cand); }
        }
    }
    None
}

/// cmd.exe 引號：永遠加雙引號；內部 " 以 \" 傳給下游 MSVC 解析（npm shim 用 %* 轉給 node），
/// 結尾反斜線加倍；& | < > ^ 在引號內對 cmd 是字面值。%VAR% 在 cmd 仍會展開——
/// 已知限制（system prompt 含 %字串% 時可能被展開），無法在 cmd /C 層完全避免，
/// 故 spawn_preview 明示包裝方式，doctor 可查。純函式，Linux 可測。
pub(super) fn quote_cmd_arg(arg: &str) -> String {
    let mut out = String::from("\"");
    let mut backslashes = 0usize;
    for ch in arg.chars() {
        match ch {
            '\\' => { backslashes += 1; out.push(ch); }
            '"' => {
                for _ in 0..backslashes { out.push('\\'); }
                backslashes = 0;
                out.push_str("\\\"");
            }
            _ => { backslashes = 0; out.push(ch); }
        }
    }
    for _ in 0..backslashes { out.push('\\'); }
    out.push('"');
    out
}

/// 組 cmd /C 的完整命令列：/D（不跑 AutoRun）/S（只剝最外層引號）/C ""prog" "args""。
pub(super) fn build_cmd_c_line(program: &str, args: &[&str]) -> String {
    let mut inner = quote_cmd_arg(program);
    for a in args {
        inner.push(' ');
        inner.push_str(&quote_cmd_arg(a));
    }
    format!("/D /S /C \"{}\"", inner)
}

pub fn spawn_preview(path: &Path) -> String {
    if is_batch(path) {
        format!("cmd.exe {}", build_cmd_c_line(&path.display().to_string(), &["--mode", "rpc", "..."]))
    } else {
        format!("{} --mode rpc ...", path.display())
    }
}

/// 建構 spawn pi 的 Command：.cmd/.bat 走 cmd.exe /D /S /C 包裝（raw_arg 避免
/// std 再加工引號）；其餘直接 spawn。args 以閉包加入，呼叫端照常 .arg() 串接前
/// 必須先把全部參數傳進來（raw_arg 需一次組完整行）。
pub(super) fn pi_command(path: &str, args: &[&str]) -> Command {
    #[cfg(windows)]
    let p = Path::new(path);
    #[cfg(windows)]
    {
        if is_batch(p) {
            use std::os::windows::process::CommandExt;
            let comspec = effects::env_var("ComSpec").unwrap_or_else(|_| "cmd.exe".into());
            let mut cmd = effects::command(comspec);
            cmd.raw_arg(build_cmd_c_line(path, args));
            return cmd;
        }
    }
    let mut cmd = effects::command(path);
    cmd.args(args);
    cmd
}

fn is_executable(p: &Path) -> bool {
if !p.is_file() {
return false;
}
#[cfg(unix)]
{
fs_mode(p) & 0o111 != 0
}
#[cfg(not(unix))]
{
true
}
}

#[cfg(unix)]
fn fs_mode(p: &Path) -> u32 {
use std::os::unix::fs::PermissionsExt;
effects::metadata(p).map(|m| m.permissions().mode()).unwrap_or(0)
}

fn common_dirs() -> Vec<PathBuf> {
    let home = util::user_home();
    let mut dirs = vec![
        home.join(".local/bin"),
        home.join(".npm-global/bin"),
        home.join(".volta/bin"),
        home.join(".local/share/fnm/aliases/default/bin"),
        home.join(".bun/bin"),
        home.join(".local/share/pnpm"),
        PathBuf::from("/usr/local/bin"),
        PathBuf::from("/opt/homebrew/bin"),
    ];
    if let Ok(fnm) = effects::env_var("FNM_DIR") {
        if !fnm.trim().is_empty() {
            dirs.push(PathBuf::from(fnm).join("aliases/default/bin"));
        }
    }
    if let Ok(nvm_bin) = effects::env_var("NVM_BIN") {
        if !nvm_bin.trim().is_empty() {
            dirs.push(PathBuf::from(nvm_bin));
        }
    }
    #[cfg(windows)]
    {
        if let Ok(appdata) = effects::env_var("APPDATA") {
            dirs.push(PathBuf::from(&appdata).join("npm"));
        }
        if let Ok(local) = effects::env_var("LOCALAPPDATA") {
            dirs.push(PathBuf::from(&local).join("Volta/bin"));
            dirs.push(PathBuf::from(&local).join("fnm_multishells"));
        }
        if let Ok(pf) = effects::env_var("ProgramFiles") {
            dirs.push(PathBuf::from(pf).join("nodejs"));
        }
        dirs.push(home.join("AppData/Roaming/npm"));
        dirs.push(home.join(".volta/bin"));
    }
    dirs
}

/// 找 Pi：MEOWSE_PI > 設定 piPath > PATH（Windows 依 PATHEXT）> 常見安裝路徑。
/// 明確路徑若是裸名稱（無路徑分隔）也走 PATH 解析；無副檔名自動補 PATHEXT。
pub fn find_pi(config_path: &str) -> PiInfo {
    find_pi_mode(config_path, true)
}

/// v0.8：不阻塞啟動版——version 只讀快取，miss 時背景查詢填快取，
/// version 欄位先回空字串（UI/doctor 下次讀取即有值）。
/// app 啟動路徑改用此函式（見回報清單）；doctor 仍用 find_pi 取真值。
pub(crate) fn find_pi_fast(config_path: &str) -> PiInfo {
    find_pi_mode(config_path, false)
}

fn find_pi_mode(config_path: &str, wait_version: bool) -> PiInfo {
    let windows = cfg!(windows);
    let pathext = parse_pathext(effects::env_var("PATHEXT").ok().as_deref());
    let names = candidate_names(windows, &pathext);
    let path_dirs: Vec<PathBuf> = effects::env_var("PATH")
        .map(|v| std::env::split_paths(&v).collect()).unwrap_or_default();
    let tried = std::cell::Cell::new(0usize);

    let check = |cand: &Path, via: &str| -> Option<PiInfo> {
        tried.set(tried.get() + 1);
        if is_executable(cand) {
            Some(PiInfo {
                found: true,
                path: cand.display().to_string(),
                version: if wait_version {
                    pi_version(cand)
                } else {
                    match cached_pi_version(cand) {
                        Some(v) => v,
                        None => {
                            refresh_pi_version_async(cand.to_path_buf());
                            String::new()
                        }
                    }
                },
                error: String::new(),
                hint: String::new(),
                kind: pi_kind(cand).into(),
                via: via.into(),
                spawn_preview: spawn_preview(cand),
            })
        } else { None }
    };

    // 1) 明確指定（MEOWSE_PI / piPath）
    let explicit: Vec<(String, &str)> = [
        (effects::env_var("MEOWSE_PI").unwrap_or_default(), "MEOWSE_PI"),
        (config_path.to_string(), "piPath"),
    ].into_iter().filter(|(v, _)| !v.trim().is_empty()).collect();
    for (raw, via) in &explicit {
        let raw = raw.trim();
        let has_sep = raw.contains('/') || raw.contains('\\');
        if has_sep {
            for cand in expand_explicit(raw, windows, &pathext) {
                if let Some(info) = check(&cand, via) { return info; }
            }
        } else {
            // 裸名稱：先以該名稱為基底在 PATH 找（補 PATHEXT），再找 pi 本名
            let base_names: Vec<String> = if windows && !raw.contains('.') {
                pathext.iter().map(|e| format!("{}{}", raw, e)).collect()
            } else { vec![raw.to_string()] };
            if let Some(found) = resolve_in_dirs(&path_dirs, &base_names, |p| is_executable(p)) {
                if let Some(info) = check(&found, via) { return info; }
            }
            tried.set(tried.get() + path_dirs.len() * base_names.len());
        }
    }
    // 2) PATH
    if let Some(found) = resolve_in_dirs(&path_dirs, &names, |p| is_executable(p)) {
        if let Some(info) = check(&found, "PATH") { return info; }
    }
    tried.set(tried.get() + path_dirs.len() * names.len());
    // 3) 常見路徑
    let common = common_dirs();
    if let Some(found) = resolve_in_dirs(&common, &names, |p| is_executable(p)) {
        if let Some(info) = check(&found, "common-dir") { return info; }
    }
    tried.set(tried.get() + common.len() * names.len());

    PiInfo {
        found: false,
        path: String::new(),
        version: String::new(),
        error: format!("找不到 Pi Coding Agent 執行檔（已查 PATH 與常見路徑共 {} 個位置，PATHEXT={}）",
            tried.get(), pathext.join(";")),
        hint: "修法：1) 安裝 Pi（npm install -g @earendil-works/pi-coding-agent）並確認 `pi --version` 可執行（Windows 會是 pi.cmd，Meowse 會自動以 cmd /C 包裝 spawn）；2) 或在設定頁填 piPath 完整路徑（可省略 .cmd 副檔名）；3) 或設定環境變數 MEOWSE_PI。公司環境若 Pi 在非 PATH 目錄，請用第 2 或 3 種。".into(),
        kind: String::new(),
        via: String::new(),
        spawn_preview: String::new(),
    }
}

/// v0.8 version 快取：key=路徑，值含 (mtime_ms, size) 驗證，
/// pi 升級後自動失效。避免每次啟動同步 spawn `pi --version`。
fn version_cache() -> &'static Mutex<HashMap<PathBuf, (i64, u64, String)>> {
    static CACHE: std::sync::OnceLock<Mutex<HashMap<PathBuf, (i64, u64, String)>>> =
        std::sync::OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn file_sig(path: &Path) -> (i64, u64) {
    let m = effects::metadata(path).ok();
    (
        m.as_ref()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0),
        m.map(|m| m.len()).unwrap_or(0),
    )
}

pub fn cached_pi_version(path: &Path) -> Option<String> {
    let sig = file_sig(path);
    let cache = version_cache().lock_recover();
    cache
        .get(path)
        .filter(|(mtime, size, _)| *mtime == sig.0 && *size == sig.1)
        .map(|(_, _, v)| v.clone())
}

fn refresh_pi_version_async(path: PathBuf) {
    effects::spawn_thread(move || {
        let _ = pi_version(&path);
    });
}

/// 執行 `pi --version`：3 秒逾時（逾時 kill+wait 回收，不留 zombie）、
/// 結果進快取。舊版 output() 無逾時，pi 卡住會拖死啟動。
pub fn pi_version(path: &Path) -> String {
    if let Some(v) = cached_pi_version(path) {
        return v;
    }
    let version = run_version(path);
    let sig = file_sig(path);
    version_cache()
        .lock()
        .unwrap()
        .insert(path.to_path_buf(), (sig.0, sig.1, version.clone()));
    version
}

fn run_version(path: &Path) -> String {
    let mut cmd = pi_command(&path.display().to_string(), &["--version"]);
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = match effects::spawn_child(&mut cmd) {
        Ok(c) => c,
        Err(e) => return format!("（--version 執行失敗：{}）", e),
    };
    let mut stdout = child.stdout.take();
    let mut stderr = child.stderr.take();
    let out_thread = effects::spawn_thread(move || {
        let mut buf = Vec::new();
        if let Some(mut so) = stdout.take() {
            let _ = so.read_to_end(&mut buf);
        }
        buf
    });
    let err_thread = effects::spawn_thread(move || {
        let mut buf = Vec::new();
        if let Some(mut se) = stderr.take() {
            let _ = se.read_to_end(&mut buf);
        }
        buf
    });
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break Some(st),
            Ok(None) => {
                if std::time::Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait(); // 回收，不留 zombie
                    break None;
                }
                effects::pause(Duration::from_millis(10));
            }
            Err(_) => break None,
        }
    };
    if status.is_none() {
        return "（--version 逾時 3 秒，已終止）".to_string();
    }
    let out = out_thread.join().unwrap_or_default();
    let err = err_thread.join().unwrap_or_default();
    let s = String::from_utf8_lossy(&out).trim().to_string();
    if s.is_empty() {
        String::from_utf8_lossy(&err).trim().lines().next().unwrap_or("").to_string()
    } else {
        s.lines().next().unwrap_or("").to_string()
    }
}

