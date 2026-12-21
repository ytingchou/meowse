//! v0.7 桌面常駐雙平台（Windows + Linux 同等實作，零新依賴）。
//!
//! 選擇說明：
//! - Windows：手寫 Win32 FFI（Shell_NotifyIcon 系統匣 + 氣泡通知（Win10/11 渲染為
//!   toast）、RegisterHotKey、HKCU Run 登錄 FFI）。不用 WinRT toast：未封裝 exe
//!   無 AppUserModelID 身分，WinRT toast 需開始選單捷徑註冊，氣泡通知免安裝可用。
//!   Windows 相關字串一律 ASCII（PowerShell 5.1 亂碼教訓；中文走 web UI）。
//! - Linux：手寫 D-Bus wire protocol（不引 zbus/libdbus 依賴，維持單一 exe 與
//!   公司離線交叉編譯）。系統匣走 StatusNotifierItem + com.canonical.dbusmenu
//!   （KDE/XFCE/Cinnamon 原生支援；GNOME 需 AppIndicator 擴充，無 watcher 時
//!   誠實降級並寫入 desktop-status.json + log，不假裝有匣）。通知走
//!   org.freedesktop.Notifications，失敗退 notify-send，再失敗回 Unavailable
//!   由呼叫端落 Inbox。全域快捷鍵 X11 用 dlopen libX11 XGrabKey（不硬連結，
//!   headless 機器 binary 照常跑）；Wayland 無標準全域快捷鍵，誠實標示並提供
//!   `meowse quick-chat` 供桌面環境自訂快捷鍵呼叫。
//!
//! 與 app 層的鉤子（coordinator 接）：
//! - `notify(home, title, body, kind)`：核准/排程結果/巡邏變化觸發點呼叫；
//!   回 Unavailable/Suppressed 時呼叫端應落 Inbox（本模組不碰 store）。
//! - `DesktopShared.unread/pending`：v0.9 main 以 load_db_readonly
//!   （快照+journal 重播）輪詢未讀數，寫入後立即正確；pending 由 app 寫入。
//! - 暫停主動：匣選單切換 desktop.json proactivePaused + on_pause callback；
//!   scheduler gate 需讀此旗標（或由 coordinator 接 app 設定）。
//! - 設定開關：desktop.json（autostart/trayEnabled/nativeNotifications/hotkey/
//!   proactivePaused）供 UI 設定頁讀寫；autostart 變更需呼叫 autostart_set()
//!   同步 OS（CLI `meowse autostart on|off|status` 已接）。

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use crate::util;

// ---------------------------------------------------------------- 設定

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase", default)]
pub struct DesktopSettings {
    pub autostart: bool,
    pub tray_enabled: bool,
    pub native_notifications: bool,
    pub hotkey: String,
    pub proactive_paused: bool,
}

impl Default for DesktopSettings {
    fn default() -> Self {
        DesktopSettings {
            autostart: false,
            tray_enabled: true,
            native_notifications: true,
            hotkey: "ctrl+alt+space".into(),
            proactive_paused: false,
        }
    }
}

pub fn settings_path(home: &Path) -> PathBuf {
    home.join("desktop.json")
}

pub fn load_settings(home: &Path) -> DesktopSettings {
    std::fs::read_to_string(settings_path(home))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save_settings(home: &Path, s: &DesktopSettings) -> Result<(), String> {
    let _ = std::fs::create_dir_all(home);
    let body = serde_json::to_string_pretty(s).map_err(|e| e.to_string())?;
    util::atomic_write(&settings_path(home), body.as_bytes()).map_err(|e| e.to_string())
}

// ---------------------------------------------------------------- 共享狀態與鉤子

pub struct DesktopShared {
    pub home: PathBuf,
    pub url: String,
    pub unread: AtomicUsize,
    pub pending: AtomicUsize,
    pub paused: AtomicBool,
    pub tray_status: Mutex<String>,
    pub hotkey_status: Mutex<String>,
    /// v0.14 頭像下即時狀態列文字（app 依優先序計算後寫入，匣 tooltip 同步）
    pub status_line: Mutex<String>,
}

impl DesktopShared {
    pub fn new(home: PathBuf, url: String, paused: bool) -> Arc<Self> {
        Arc::new(DesktopShared {
            home,
            url,
            unread: AtomicUsize::new(0),
            pending: AtomicUsize::new(0),
            paused: AtomicBool::new(paused),
            tray_status: Mutex::new("starting".into()),
            hotkey_status: Mutex::new("starting".into()),
            status_line: Mutex::new(String::new()),
        })
    }
    pub fn set_tray_status(&self, s: impl Into<String>) {
        *self.tray_status.lock().unwrap_or_else(|e| e.into_inner()) = s.into();
        self.write_status_file();
    }
    pub fn set_hotkey_status(&self, s: impl Into<String>) {
        *self.hotkey_status.lock().unwrap_or_else(|e| e.into_inner()) = s.into();
        self.write_status_file();
    }
    /// v0.14 狀態列文字更新（匣 tooltip 與 desktop-status.json 同步）
    pub fn set_status_line(&self, s: impl Into<String>) {
        let s = s.into();
        let mut cur = self.status_line.lock().unwrap_or_else(|e| e.into_inner());
        if *cur == s {
            return;
        }
        *cur = s;
        drop(cur);
        self.write_status_file();
    }
    pub fn status_line(&self) -> String {
        self.status_line.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
    /// desktop-status.json：UI/doctor 讀取降級狀態（無匣/無 watcher/Wayland 等誠實標示）
    pub fn write_status_file(&self) {
        let doc = serde_json::json!({
            "tray": self.tray_status.lock().unwrap_or_else(|e| e.into_inner()).clone(),
            "hotkey": self.hotkey_status.lock().unwrap_or_else(|e| e.into_inner()).clone(),
            "unread": self.unread.load(Ordering::SeqCst),
            "pendingApprovals": self.pending.load(Ordering::SeqCst),
            "statusLine": self.status_line.lock().unwrap_or_else(|e| e.into_inner()).clone(),
            "proactivePaused": self.paused.load(Ordering::SeqCst),
            "platform": std::env::consts::OS,
            "sessionType": session_type(),
            "updatedAt": util::now_ms(),
        });
        let _ = std::fs::create_dir_all(&self.home);
        let _ = util::atomic_write(
            &self.home.join("desktop-status.json"),
            doc.to_string().as_bytes(),
        );
    }
    pub fn tooltip(&self) -> String {
        let line = self.status_line.lock().unwrap_or_else(|e| e.into_inner()).clone();
        format!(
            "Meowse{} - unread {}, approvals {}{}",
            if line.is_empty() { String::new() } else { format!(" - {}", line) },
            self.unread.load(Ordering::SeqCst),
            self.pending.load(Ordering::SeqCst),
            if self.paused.load(Ordering::SeqCst) { " (proactive paused)" } else { "" }
        )
    }
}

pub struct TrayHooks {
    pub shared: Arc<DesktopShared>,
    pub on_pause: Arc<dyn Fn(bool) + Send + Sync>,
    pub on_quit: Arc<dyn Fn() + Send + Sync>,
}

impl TrayHooks {
    pub fn open_ui(&self, quick: bool) {
        let url = if quick {
            format!("{}#quick-chat", self.shared.url)
        } else {
            self.shared.url.clone()
        };
        let _ = open_url(&url);
    }
    pub fn toggle_pause(&self) {
        let next = !self.shared.paused.load(Ordering::SeqCst);
        self.shared.paused.store(next, Ordering::SeqCst);
        let mut s = load_settings(&self.shared.home);
        s.proactive_paused = next;
        let _ = save_settings(&self.shared.home, &s);
        self.shared.write_status_file();
        (self.on_pause)(next);
    }
    pub fn quit(&self) {
        let _ = std::fs::remove_file(self.shared.home.join("runtime.json"));
        (self.on_quit)();
    }
}

/// 匣選單（雙平台共用，ASCII 標籤）：(id, label, is_separator)
pub fn menu_items(paused: bool, unread: usize, pending: usize) -> Vec<(i32, String, bool)> {
    vec![
        (1, format!("Open Meowse (unread {}, approvals {})", unread, pending), false),
        (2, "Quick chat".into(), false),
        (3, if paused { "Resume proactive".into() } else { "Pause proactive".into() }, false),
        (4, String::new(), true),
        (5, "Quit Meowse".into(), false),
    ]
}

pub fn menu_action(hooks: &TrayHooks, id: i32) {
    match id {
        1 => hooks.open_ui(false),
        2 => hooks.open_ui(true),
        3 => hooks.toggle_pause(),
        5 => hooks.quit(),
        _ => {}
    }
}

/// 啟動桌面常駐（匣 + 全域快捷鍵）。失敗只降級記錄狀態，絕不擋 server。
pub fn start_desktop(hooks: Arc<TrayHooks>) {
    let settings = load_settings(&hooks.shared.home);
    if !settings.tray_enabled {
        hooks.shared.set_tray_status("disabled in desktop.json (trayEnabled=false)");
    } else {
        platform::start_tray(hooks.clone());
    }
    platform::start_hotkey(hooks, &settings.hotkey);
}

// ---------------------------------------------------------------- 快捷鍵解析

#[derive(Clone, Debug, PartialEq)]
pub struct Hotkey {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    /// Windows 鍵 / Super
    pub meta: bool,
    pub key: String,
    /// Windows virtual-key code
    pub vk: u32,
    /// X11 keysym
    pub keysym: u32,
}

pub fn parse_hotkey(raw: &str) -> Result<Hotkey, String> {
    let mut hk = Hotkey { ctrl: false, alt: false, shift: false, meta: false, key: String::new(), vk: 0, keysym: 0 };
    for part in raw.split('+') {
        let p = part.trim().to_ascii_lowercase();
        match p.as_str() {
            "ctrl" | "control" => hk.ctrl = true,
            "alt" => hk.alt = true,
            "shift" => hk.shift = true,
            "win" | "super" | "meta" | "cmd" | "command" => hk.meta = true,
            "" => return Err(format!("快捷鍵格式錯誤：「{}」", raw)),
            key => {
                if !hk.key.is_empty() {
                    return Err(format!("快捷鍵只能有一個主鍵：「{}」", raw));
                }
                hk.key = key.to_string();
            }
        }
    }
    if hk.key.is_empty() {
        return Err(format!("快捷鍵缺主鍵：「{}」（例 ctrl+alt+space）", raw));
    }
    let (vk, keysym) = key_codes(&hk.key)
        .ok_or_else(|| format!("不支援的快捷鍵主鍵：「{}」（支援 space/a-z/0-9/f1-f12/enter/esc/tab）", hk.key))?;
    hk.vk = vk;
    hk.keysym = keysym;
    let is_fkey = hk.key.starts_with('f') && hk.key[1..].parse::<u32>().map(|n| (1..=12).contains(&n)).unwrap_or(false);
    if !hk.ctrl && !hk.alt && !hk.shift && !hk.meta && !is_fkey {
        return Err("全域快捷鍵至少需要一個修飾鍵（ctrl/alt/shift/super），避免攔截一般打字".into());
    }
    Ok(hk)
}

fn key_codes(key: &str) -> Option<(u32, u32)> {
    match key {
        "space" => Some((0x20, 0x20)),
        "enter" | "return" => Some((0x0D, 0xFF0D)),
        "esc" | "escape" => Some((0x1B, 0xFF1B)),
        "tab" => Some((0x09, 0xFF09)),
        _ if key.len() == 1 => {
            let c = key.chars().next().unwrap();
            if c.is_ascii_alphabetic() {
                Some((c.to_ascii_uppercase() as u32, c.to_ascii_lowercase() as u32))
            } else if c.is_ascii_digit() {
                Some((c as u32, c as u32))
            } else {
                None
            }
        }
        _ if key.starts_with('f') => {
            let n: u32 = key[1..].parse().ok()?;
            if (1..=12).contains(&n) {
                Some((0x70 + n - 1, 0xFFBE + n - 1))
            } else {
                None
            }
        }
        _ => None,
    }
}

// ---------------------------------------------------------------- 開機啟動

pub fn exe_path() -> PathBuf {
    std::env::current_exe().unwrap_or_else(|_| PathBuf::from("meowse"))
}

/// Windows HKCU Run 值 / 通用命令列（引號包路徑，--autostart 隱含 --no-open）
pub fn autostart_command(exe: &Path) -> String {
    format!("\"{}\" --autostart", exe.display())
}

/// Linux XDG autostart .desktop 內容（ASCII；Exec 依 Desktop Entry 規格跳脫）
pub fn desktop_entry_content(exe: &Path) -> String {
    let mut esc = String::new();
    for ch in exe.display().to_string().chars() {
        if matches!(ch, '"' | '`' | '$' | '\\') {
            esc.push('\\');
        }
        esc.push(ch);
    }
    format!(
        "[Desktop Entry]\nType=Application\nName=Meowse\nComment=Meowse local assistant (tray + proactive)\nExec=\"{}\" --autostart\nTerminal=false\nX-GNOME-Autostart-enabled=true\n",
        esc
    )
}

pub fn linux_autostart_path() -> PathBuf {
    let base = std::env::var("XDG_CONFIG_HOME")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| util::user_home().join(".config"));
    base.join("autostart").join("meowse.desktop")
}

/// 解析 .desktop 是否啟用（Hidden=true 或 X-GNOME-Autostart-enabled=false 視為停用）
pub fn desktop_entry_enabled(content: &str) -> bool {
    let mut has_exec = false;
    for line in content.lines() {
        let line = line.trim();
        if let Some((k, v)) = line.split_once('=') {
            match (k.trim(), v.trim().to_ascii_lowercase().as_str()) {
                ("Hidden", "true") => return false,
                ("X-GNOME-Autostart-enabled", "false") => return false,
                ("Exec", _) => has_exec = true,
                _ => {}
            }
        }
    }
    has_exec
}

/// (enabled, detail) — 以 OS 實際狀態為準，不看 desktop.json
pub fn autostart_status() -> (bool, String) {
    platform::autostart_status()
}

pub fn autostart_set(home: &Path, on: bool) -> Result<String, String> {
    let detail = platform::autostart_set(on)?;
    let mut s = load_settings(home);
    s.autostart = on;
    save_settings(home, &s)?;
    Ok(detail)
}

// ---------------------------------------------------------------- 原生通知（免打擾閘門）

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum NotifyKind {
    Approval,
    Schedule,
    Patrol,
    Info,
}

#[derive(Debug, PartialEq)]
pub enum NotifyOutcome {
    Delivered(String),
    /// 被設定/免打擾擋下（呼叫端落 Inbox 即可，不需跳通知）
    Suppressed(String),
    /// 無通知服務（呼叫端必須落 Inbox 並在 UI 明示降級）
    Unavailable(String),
}

impl NotifyOutcome {
    pub fn describe(&self) -> String {
        match self {
            NotifyOutcome::Delivered(d) => format!("已送出原生通知（{}）", d),
            NotifyOutcome::Suppressed(d) => format!("未跳通知：{}（落 Inbox）", d),
            NotifyOutcome::Unavailable(d) => format!("原生通知不可用：{}（落 Inbox）", d),
        }
    }
}

/// 純函式閘門：回 Some(抑制原因) 或 None(可送)。
/// 核准類繞過免打擾與主動暫停（需要人出手），但仍尊重 notifications 總開關。
pub fn notify_suppression(
    native_enabled: bool,
    cfg_notifications: bool,
    quiet_hours: &str,
    tz_offset_min: i64,
    now_ms: i64,
    kind: NotifyKind,
    proactive_paused: bool,
    proactive_enabled: bool,
) -> Option<String> {
    if !native_enabled {
        return Some("desktop.json nativeNotifications=false".into());
    }
    if !cfg_notifications {
        return Some("設定 notifications=false".into());
    }
    if kind == NotifyKind::Patrol && (proactive_paused || !proactive_enabled) {
        return Some("主動巡邏已暫停/關閉".into());
    }
    if kind != NotifyKind::Approval
        && crate::store::in_quiet_hours(quiet_hours, now_ms, tz_offset_min)
    {
        return Some(format!("免打擾時段 {}", quiet_hours));
    }
    None
}

/// 送原生通知。v0.9 經 load_db_readonly（快照+journal 重播）讀 config
/// （notifications/quietHours/時區/proactive），不讀落後快照；
/// + desktop.json；不碰 store 本體，app 層在核准/排程/巡邏觸發點呼叫。
pub fn notify(home: &Path, title: &str, body: &str, kind: NotifyKind) -> NotifyOutcome {
    let settings = load_settings(home);
    let cfg = crate::store::load_db_readonly(home)
        .and_then(|db| serde_json::to_value(&db.config).ok())
        .unwrap_or(serde_json::Value::Null);
    let get_bool = |k: &str, d: bool| cfg.get(k).and_then(|v| v.as_bool()).unwrap_or(d);
    if let Some(reason) = notify_suppression(
        settings.native_notifications,
        get_bool("notifications", true),
        cfg.get("quietHours").and_then(|v| v.as_str()).unwrap_or("22:00-08:00"),
        cfg.get("timezoneOffsetMinutes").and_then(|v| v.as_i64()).unwrap_or(480),
        util::now_ms(),
        kind,
        settings.proactive_paused,
        get_bool("proactiveEnabled", true),
    ) {
        return NotifyOutcome::Suppressed(reason);
    }
    match platform::notify_native(title, body, kind == NotifyKind::Approval) {
        Ok(how) => NotifyOutcome::Delivered(how),
        Err(e) => NotifyOutcome::Unavailable(e),
    }
}

// ---------------------------------------------------------------- runtime / quick-chat / 開瀏覽器

pub fn write_runtime(home: &Path, url: &str, port: u16) {
    let _ = std::fs::create_dir_all(home);
    let doc = serde_json::json!({
        "url": url, "port": port, "pid": std::process::id(), "startedAt": util::now_ms(),
    });
    let path = home.join("runtime.json");
    let _ = util::atomic_write(&path, doc.to_string().as_bytes());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    }
}

pub fn read_runtime(home: &Path) -> Option<serde_json::Value> {
    std::fs::read_to_string(home.join("runtime.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
}

pub fn server_alive(port: u16) -> bool {
    use std::net::{TcpStream, ToSocketAddrs};
    let addr = ("127.0.0.1", port).to_socket_addrs().ok().and_then(|mut a| a.next());
    match addr {
        Some(a) => TcpStream::connect_timeout(&a, std::time::Duration::from_millis(600)).is_ok(),
        None => false,
    }
}

/// `meowse quick-chat [--start]`：聚焦/開啟已常駐 server 的 UI（#quick-chat）。
/// Wayland 下把此指令綁到桌面環境自訂快捷鍵即為替代方案；--start 會先拉起 server。
pub fn quick_chat(home: &Path, start: bool) -> Result<String, String> {
    if let Some(rt) = read_runtime(home) {
        let port = rt["port"].as_u64().unwrap_or(0) as u16;
        let url = rt["url"].as_str().unwrap_or("").to_string();
        if port > 0 && !url.is_empty() && server_alive(port) {
            open_url(&format!("{}#quick-chat", url))?;
            return Ok(format!("已開啟 Quick chat：{}#quick-chat", url));
        }
    }
    if !start {
        return Err(
            "Meowse server 未常駐（runtime.json 不存在或埠無回應）。先啟動 `meowse`，\
             或把桌面快捷鍵綁到 `meowse quick-chat --start` 自動拉起。"
                .into(),
        );
    }
    let exe = exe_path();
    let mut cmd = std::process::Command::new(&exe);
    cmd.arg("--no-open")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    cmd.spawn().map_err(|e| format!("拉起 server 失敗：{}", e))?;
    for _ in 0..50 {
        std::thread::sleep(std::time::Duration::from_millis(200));
        if let Some(rt) = read_runtime(home) {
            let port = rt["port"].as_u64().unwrap_or(0) as u16;
            let url = rt["url"].as_str().unwrap_or("").to_string();
            if port > 0 && server_alive(port) {
                open_url(&format!("{}#quick-chat", url))?;
                return Ok(format!("已拉起 server 並開啟 Quick chat：{}#quick-chat", url));
            }
        }
    }
    Err("server 拉起後 10 秒內未就緒，跑 `meowse doctor` 檢查".into())
}

pub fn open_url(url: &str) -> Result<(), String> {
    platform::open_url(url)
}

pub fn session_type() -> String {
    if cfg!(windows) {
        return "windows".into();
    }
    if let Ok(t) = std::env::var("XDG_SESSION_TYPE") {
        if !t.trim().is_empty() {
            return t;
        }
    }
    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        "wayland".into()
    } else if std::env::var_os("DISPLAY").is_some() {
        "x11".into()
    } else {
        "headless".into()
    }
}

/// doctor 桌面段（雙平台差異與降級狀態明示）
pub fn doctor_lines(home: &Path) -> Vec<String> {
    let settings = load_settings(home);
    let (auto_on, auto_detail) = autostart_status();
    let mut lines = vec![
        format!("桌面平台：{}（session={}）", std::env::consts::OS, session_type()),
        format!(
            "開機啟動：{}（{}；desktop.json autostart={}）",
            if auto_on { "開" } else { "關" },
            auto_detail,
            settings.autostart
        ),
        format!(
            "桌面設定：tray={} nativeNotifications={} hotkey={} proactivePaused={}（{}）",
            settings.tray_enabled,
            settings.native_notifications,
            settings.hotkey,
            settings.proactive_paused,
            settings_path(home).display()
        ),
    ];
    match parse_hotkey(&settings.hotkey) {
        Ok(hk) => lines.push(format!("Quick chat 快捷鍵解析：OK（{:?} vk=0x{:02X} keysym=0x{:X}）", hk.key, hk.vk, hk.keysym)),
        Err(e) => lines.push(format!("Quick chat 快捷鍵解析：失敗 ⚠️ {}", e)),
    }
    lines.extend(platform::doctor_lines());
    if let Some(st) = std::fs::read_to_string(home.join("desktop-status.json"))
        .ok()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
    {
        lines.push(format!(
            "常駐狀態（desktop-status.json）：tray={} hotkey={}",
            st["tray"].as_str().unwrap_or("?"),
            st["hotkey"].as_str().unwrap_or("?")
        ));
    }
    lines
}

// ================================================================ Linux 平台
// 手寫 D-Bus wire protocol：只實作本專案需要的型別子集（s/o/g/y/b/i/u/x/t/d/
// a{sv}/as/av/a(iiay)/(struct)/v），marshal/unmarshal 依 D-Bus 規格對齊規則。
#[cfg(target_os = "linux")]
mod dbus {
    use std::collections::VecDeque;
    use std::io::{Read, Write};
    use std::os::unix::net::UnixStream;
    use std::time::Duration;

    #[derive(Clone, Debug, PartialEq)]
    pub enum Value {
        Byte(u8),
        Bool(bool),
        I32(i32),
        U32(u32),
        I64(i64),
        U64(u64),
        Double(f64),
        Str(String),
        ObjPath(String),
        Sig(String),
        Array(Vec<Value>),
        Struct(Vec<Value>),
        Variant(Box<Value>, String),
    }

    #[derive(Clone, Debug, PartialEq)]
    pub enum Type {
        Byte, Bool, I16, U16, I32, U32, I64, U64, Double,
        Str, ObjPath, Sig, Variant,
        Array(Box<Type>),
        Struct(Vec<Type>),
        DictEntry(Box<Type>, Box<Type>),
    }

    pub fn parse_sig(sig: &str) -> Result<Vec<Type>, String> {
        let bytes: Vec<char> = sig.chars().collect();
        let mut pos = 0;
        let mut out = Vec::new();
        while pos < bytes.len() {
            out.push(parse_type(&bytes, &mut pos)?);
        }
        Ok(out)
    }

    fn parse_type(b: &[char], pos: &mut usize) -> Result<Type, String> {
        let c = *b.get(*pos).ok_or("signature truncated")?;
        *pos += 1;
        Ok(match c {
            'y' => Type::Byte,
            'b' => Type::Bool,
            'n' => Type::I16,
            'q' => Type::U16,
            'i' => Type::I32,
            'u' => Type::U32,
            'x' => Type::I64,
            't' => Type::U64,
            'd' => Type::Double,
            's' => Type::Str,
            'o' => Type::ObjPath,
            'g' => Type::Sig,
            'v' => Type::Variant,
            'a' => {
                if b.get(*pos) == Some(&'{') {
                    *pos += 1;
                    let k = parse_type(b, pos)?;
                    let v = parse_type(b, pos)?;
                    if b.get(*pos) != Some(&'}') { return Err("dict entry missing }".into()); }
                    *pos += 1;
                    Type::Array(Box::new(Type::DictEntry(Box::new(k), Box::new(v))))
                } else {
                    Type::Array(Box::new(parse_type(b, pos)?))
                }
            }
            '(' => {
                let mut fields = Vec::new();
                while b.get(*pos) != Some(&')') {
                    fields.push(parse_type(b, pos)?);
                }
                *pos += 1;
                Type::Struct(fields)
            }
            '{' => {
                let k = parse_type(b, pos)?;
                let v = parse_type(b, pos)?;
                if b.get(*pos) != Some(&'}') { return Err("dict entry missing }".into()); }
                *pos += 1;
                Type::DictEntry(Box::new(k), Box::new(v))
            }
            other => return Err(format!("unsupported signature char {}", other)),
        })
    }

    fn alignment(t: &Type) -> usize {
        match t {
            Type::Byte | Type::Sig => 1,
            Type::I16 | Type::U16 => 2,
            Type::Bool | Type::I32 | Type::U32 | Type::Str | Type::ObjPath | Type::Array(_) => 4,
            Type::I64 | Type::U64 | Type::Double | Type::Struct(_) | Type::DictEntry(..) => 8,
            Type::Variant => 1,
        }
    }

    fn pad(buf: &mut Vec<u8>, align: usize) {
        while buf.len() % align != 0 {
            buf.push(0);
        }
    }

    pub fn marshal(values: &[Value], sig: &str) -> Result<Vec<u8>, String> {
        let types = parse_sig(sig)?;
        if types.len() != values.len() {
            return Err(format!("marshal arity {} vs sig {}", values.len(), sig));
        }
        let mut buf = Vec::new();
        for (v, t) in values.iter().zip(types.iter()) {
            marshal_one(v, t, &mut buf)?;
        }
        Ok(buf)
    }

    fn marshal_one(v: &Value, t: &Type, buf: &mut Vec<u8>) -> Result<(), String> {
        match (v, t) {
            (Value::Byte(n), Type::Byte) => buf.push(*n),
            (Value::Bool(b), Type::Bool) => {
                pad(buf, 4);
                buf.extend_from_slice(&(*b as u32).to_le_bytes());
            }
            (Value::I32(n), Type::I32) => { pad(buf, 4); buf.extend_from_slice(&n.to_le_bytes()); }
            (Value::I32(n), Type::I16) => { pad(buf, 2); buf.extend_from_slice(&(*n as i16).to_le_bytes()); }
            (Value::U32(n), Type::U32) => { pad(buf, 4); buf.extend_from_slice(&n.to_le_bytes()); }
            (Value::U32(n), Type::U16) => { pad(buf, 2); buf.extend_from_slice(&(*n as u16).to_le_bytes()); }
            (Value::I64(n), Type::I64) => { pad(buf, 8); buf.extend_from_slice(&n.to_le_bytes()); }
            (Value::U64(n), Type::U64) => { pad(buf, 8); buf.extend_from_slice(&n.to_le_bytes()); }
            (Value::Double(n), Type::Double) => { pad(buf, 8); buf.extend_from_slice(&n.to_le_bytes()); }
            (Value::Str(s), Type::Str) | (Value::ObjPath(s), Type::ObjPath) => {
                pad(buf, 4);
                buf.extend_from_slice(&(s.len() as u32).to_le_bytes());
                buf.extend_from_slice(s.as_bytes());
                buf.push(0);
            }
            (Value::Sig(s), Type::Sig) => {
                buf.push(s.len() as u8);
                buf.extend_from_slice(s.as_bytes());
                buf.push(0);
            }
            (Value::Array(items), Type::Array(elem)) => {
                pad(buf, 4);
                let len_pos = buf.len();
                buf.extend_from_slice(&[0, 0, 0, 0]);
                pad(buf, alignment(elem));
                let start = buf.len();
                for item in items {
                    marshal_one(item, elem, buf)?;
                }
                let len = (buf.len() - start) as u32;
                buf[len_pos..len_pos + 4].copy_from_slice(&len.to_le_bytes());
            }
            (Value::Struct(fields), Type::Struct(_)) | (Value::Struct(fields), Type::DictEntry(..)) => {
                pad(buf, 8);
                let types: Vec<Type> = match t {
                    Type::Struct(ts) => ts.clone(),
                    Type::DictEntry(k, v) => vec![(**k).clone(), (**v).clone()],
                    _ => unreachable!(),
                };
                if fields.len() != types.len() {
                    return Err("struct arity mismatch".into());
                }
                for (f, ft) in fields.iter().zip(types.iter()) {
                    marshal_one(f, ft, buf)?;
                }
            }
            (Value::Variant(inner, inner_sig), Type::Variant) => {
                marshal_one(&Value::Sig(inner_sig.clone()), &Type::Sig, buf)?;
                let inner_types = parse_sig(inner_sig)?;
                if inner_types.len() != 1 {
                    return Err("variant must hold exactly one type".into());
                }
                marshal_one(inner, &inner_types[0], buf)?;
            }
            _ => return Err(format!("marshal type mismatch {:?} vs {:?}", v, t)),
        }
        Ok(())
    }

    pub fn unmarshal(buf: &[u8], sig: &str) -> Result<Vec<Value>, String> {
        let types = parse_sig(sig)?;
        let mut pos = 0usize;
        let mut out = Vec::new();
        for t in &types {
            out.push(unmarshal_one(buf, &mut pos, t)?);
        }
        Ok(out)
    }

    fn skip_pad(buf: &[u8], pos: &mut usize, align: usize) -> Result<(), String> {
        while *pos % align != 0 {
            *pos += 1;
            if *pos > buf.len() { return Err("unmarshal overrun (pad)".into()); }
        }
        Ok(())
    }

    fn take<'a>(buf: &'a [u8], pos: &mut usize, n: usize) -> Result<&'a [u8], String> {
        if *pos + n > buf.len() { return Err("unmarshal overrun".into()); }
        let s = &buf[*pos..*pos + n];
        *pos += n;
        Ok(s)
    }

    fn unmarshal_one(buf: &[u8], pos: &mut usize, t: &Type) -> Result<Value, String> {
        Ok(match t {
            Type::Byte => Value::Byte(take(buf, pos, 1)?[0]),
            Type::Bool => {
                skip_pad(buf, pos, 4)?;
                Value::Bool(u32::from_le_bytes(take(buf, pos, 4)?.try_into().unwrap()) != 0)
            }
            Type::I16 => { skip_pad(buf, pos, 2)?; Value::I32(i16::from_le_bytes(take(buf, pos, 2)?.try_into().unwrap()) as i32) }
            Type::U16 => { skip_pad(buf, pos, 2)?; Value::U32(u16::from_le_bytes(take(buf, pos, 2)?.try_into().unwrap()) as u32) }
            Type::I32 => { skip_pad(buf, pos, 4)?; Value::I32(i32::from_le_bytes(take(buf, pos, 4)?.try_into().unwrap())) }
            Type::U32 => { skip_pad(buf, pos, 4)?; Value::U32(u32::from_le_bytes(take(buf, pos, 4)?.try_into().unwrap())) }
            Type::I64 => { skip_pad(buf, pos, 8)?; Value::I64(i64::from_le_bytes(take(buf, pos, 8)?.try_into().unwrap())) }
            Type::U64 => { skip_pad(buf, pos, 8)?; Value::U64(u64::from_le_bytes(take(buf, pos, 8)?.try_into().unwrap())) }
            Type::Double => { skip_pad(buf, pos, 8)?; Value::Double(f64::from_le_bytes(take(buf, pos, 8)?.try_into().unwrap())) }
            Type::Str | Type::ObjPath => {
                skip_pad(buf, pos, 4)?;
                let len = u32::from_le_bytes(take(buf, pos, 4)?.try_into().unwrap()) as usize;
                let bytes = take(buf, pos, len)?.to_vec();
                take(buf, pos, 1)?; // NUL
                let s = String::from_utf8_lossy(&bytes).to_string();
                if matches!(t, Type::ObjPath) { Value::ObjPath(s) } else { Value::Str(s) }
            }
            Type::Sig => {
                let len = take(buf, pos, 1)?[0] as usize;
                let bytes = take(buf, pos, len)?.to_vec();
                take(buf, pos, 1)?;
                Value::Sig(String::from_utf8_lossy(&bytes).to_string())
            }
            Type::Array(elem) => {
                skip_pad(buf, pos, 4)?;
                let len = u32::from_le_bytes(take(buf, pos, 4)?.try_into().unwrap()) as usize;
                skip_pad(buf, pos, alignment(elem))?;
                let end = *pos + len;
                if end > buf.len() { return Err("array overrun".into()); }
                let mut items = Vec::new();
                while *pos < end {
                    items.push(unmarshal_one(buf, pos, elem)?);
                }
                Value::Array(items)
            }
            Type::Struct(types) => {
                skip_pad(buf, pos, 8)?;
                let mut fields = Vec::new();
                for ft in types {
                    fields.push(unmarshal_one(buf, pos, ft)?);
                }
                Value::Struct(fields)
            }
            Type::DictEntry(k, v) => {
                skip_pad(buf, pos, 8)?;
                let key = unmarshal_one(buf, pos, k)?;
                let val = unmarshal_one(buf, pos, v)?;
                Value::Struct(vec![key, val])
            }
            Type::Variant => {
                let sig = match unmarshal_one(buf, pos, &Type::Sig)? {
                    Value::Sig(s) => s,
                    _ => unreachable!(),
                };
                let types = parse_sig(&sig)?;
                if types.len() != 1 { return Err("variant sig arity".into()); }
                let inner = unmarshal_one(buf, pos, &types[0])?;
                Value::Variant(Box::new(inner), sig)
            }
        })
    }

    #[derive(Debug, Clone, Default)]
    pub struct Message {
        pub msg_type: u8, // 1 call, 2 return, 3 error, 4 signal
        pub serial: u32,
        pub path: String,
        pub interface: String,
        pub member: String,
        pub error_name: String,
        pub reply_serial: u32,
        pub destination: String,
        pub sender: String,
        pub signature: String,
        pub body: Vec<u8>,
    }

    impl Message {
        pub fn args(&self) -> Result<Vec<Value>, String> {
            if self.signature.is_empty() {
                Ok(vec![])
            } else {
                unmarshal(&self.body, &self.signature)
            }
        }
    }

    pub struct Conn {
        stream: UnixStream,
        serial: u32,
        pub unique_name: String,
        pub pending: VecDeque<Message>,
    }

    fn bus_address() -> Result<String, String> {
        if let Ok(a) = std::env::var("DBUS_SESSION_BUS_ADDRESS") {
            if !a.trim().is_empty() {
                return Ok(a);
            }
        }
        // systemd user bus 預設位置
        if let Ok(rt) = std::env::var("XDG_RUNTIME_DIR") {
            let p = format!("{}/bus", rt);
            if std::path::Path::new(&p).exists() {
                return Ok(format!("unix:path={}", p));
            }
        }
        Err("no session bus (DBUS_SESSION_BUS_ADDRESS unset, no $XDG_RUNTIME_DIR/bus)".into())
    }

    fn connect_stream(addr: &str) -> Result<UnixStream, String> {
        for part in addr.split(';') {
            let part = part.trim();
            if let Some(rest) = part.strip_prefix("unix:") {
                for kv in rest.split(',') {
                    if let Some(path) = kv.strip_prefix("path=") {
                        return UnixStream::connect(path)
                            .map_err(|e| format!("connect {}: {}", path, e));
                    }
                    if let Some(abs) = kv.strip_prefix("abstract=") {
                        return connect_abstract(abs);
                    }
                }
            }
        }
        Err(format!("unsupported bus address: {}", addr))
    }

    fn connect_abstract(name: &str) -> Result<UnixStream, String> {
        use std::os::unix::io::FromRawFd;
        #[repr(C)]
        struct SockaddrUn {
            sun_family: u16,
            sun_path: [u8; 108],
        }
        extern "C" {
            fn socket(domain: i32, ty: i32, protocol: i32) -> i32;
            fn connect(fd: i32, addr: *const SockaddrUn, len: u32) -> i32;
            fn close(fd: i32) -> i32;
        }
        unsafe {
            let fd = socket(1, 1, 0); // AF_UNIX, SOCK_STREAM
            if fd < 0 { return Err("socket() failed".into()); }
            let mut addr = SockaddrUn { sun_family: 1, sun_path: [0; 108] };
            let bytes = name.as_bytes();
            if bytes.len() > 106 {
                close(fd);
                return Err("abstract socket name too long".into());
            }
            addr.sun_path[1..1 + bytes.len()].copy_from_slice(bytes);
            let len = (2 + 1 + bytes.len()) as u32;
            if connect(fd, &addr, len) != 0 {
                let e = std::io::Error::last_os_error();
                close(fd);
                return Err(format!("abstract connect {}: {}", name, e));
            }
            Ok(UnixStream::from_raw_fd(fd))
        }
    }

    impl Conn {
        pub fn connect() -> Result<Conn, String> {
            let addr = bus_address()?;
            let mut stream = connect_stream(&addr)?;
            stream.set_read_timeout(Some(Duration::from_secs(5))).ok();
            stream.set_write_timeout(Some(Duration::from_secs(5))).ok();
            // AUTH EXTERNAL <hex uid>
            extern "C" { fn getuid() -> u32; }
            let uid = unsafe { getuid() };
            let hex: String = uid.to_string().bytes().map(|b| format!("{:02x}", b)).collect();
            stream.write_all(format!("\0AUTH EXTERNAL {}\r\n", hex).as_bytes())
                .map_err(|e| e.to_string())?;
            let mut line = Vec::new();
            let mut byte = [0u8; 1];
            loop {
                let n = stream.read(&mut byte).map_err(|e| e.to_string())?;
                if n == 0 { return Err("bus closed during auth".into()); }
                line.push(byte[0]);
                if line.ends_with(b"\r\n") || line.len() > 512 { break; }
            }
            let line = String::from_utf8_lossy(&line).to_string();
            if !line.starts_with("OK ") {
                return Err(format!("bus auth rejected: {}", line.trim()));
            }
            stream.write_all(b"BEGIN\r\n").map_err(|e| e.to_string())?;
            let mut conn = Conn { stream, serial: 0, unique_name: String::new(), pending: VecDeque::new() };
            let reply = conn.call("org.freedesktop.DBus", "/org/freedesktop/DBus",
                "org.freedesktop.DBus", "Hello", "", &[])?;
            if let Some(Value::Str(name)) = reply.first() {
                conn.unique_name = name.clone();
            }
            Ok(conn)
        }

        fn send(&mut self, msg_type: u8, fields: &[(u8, Value, &str)], sig: &str, args: &[Value]) -> Result<u32, String> {
            self.serial += 1;
            let serial = self.serial;
            let body = if sig.is_empty() { Vec::new() } else { marshal(args, sig)? };
            // header fields a(yv)
            let mut field_values: Vec<Value> = fields.iter()
                .map(|(code, v, s)| Value::Struct(vec![
                    Value::Byte(*code),
                    Value::Variant(Box::new(v.clone()), s.to_string()),
                ])).collect();
            if !sig.is_empty() {
                field_values.push(Value::Struct(vec![
                    Value::Byte(8),
                    Value::Variant(Box::new(Value::Sig(sig.to_string())), "g".into()),
                ]));
            }
            let mut out = Vec::new();
            out.push(b'l');
            out.push(msg_type);
            out.push(0); // flags
            out.push(1); // protocol
            out.extend_from_slice(&(body.len() as u32).to_le_bytes());
            out.extend_from_slice(&serial.to_le_bytes());
            // header fields 直接 marshal 進訊息 buffer，對齊以訊息起點計算
            let field_types = parse_sig("a(yv)")?;
            marshal_one(&Value::Array(field_values), &field_types[0], &mut out)?;
            while out.len() % 8 != 0 { out.push(0); }
            out.extend_from_slice(&body);
            self.stream.write_all(&out).map_err(|e| e.to_string())?;
            Ok(serial)
        }

        pub fn recv(&mut self) -> Result<Message, String> {
            let mut head = [0u8; 16];
            self.stream.read_exact(&mut head).map_err(|e| e.to_string())?;
            if head[0] != b'l' {
                return Err("big-endian bus message unsupported".into());
            }
            let body_len = u32::from_le_bytes(head[4..8].try_into().unwrap()) as usize;
            let serial = u32::from_le_bytes(head[8..12].try_into().unwrap());
            let fields_len = u32::from_le_bytes(head[12..16].try_into().unwrap()) as usize;
            // header fields array content starts at offset 16 (already 8-aligned)
            let mut fields_buf = vec![0u8; fields_len];
            self.stream.read_exact(&mut fields_buf).map_err(|e| e.to_string())?;
            let mut total = 16 + fields_len;
            let pad = (8 - total % 8) % 8;
            if pad > 0 {
                let mut p = vec![0u8; pad];
                self.stream.read_exact(&mut p).map_err(|e| e.to_string())?;
                total += pad;
            }
            let _ = total;
            let mut body = vec![0u8; body_len];
            if body_len > 0 {
                self.stream.read_exact(&mut body).map_err(|e| e.to_string())?;
            }
            // 解析 header fields：重組 a(yv)（補長度前綴）
            let mut arr = Vec::new();
            arr.extend_from_slice(&(fields_len as u32).to_le_bytes());
            while arr.len() % 8 != 0 { arr.push(0); }
            // 注意：marshal 時 array 元素對齊以訊息起點計；此處 arr 起點即長度欄，
            // 元素 struct 對齊 8 → 需讓元素落在 8 對齊：len(4)+pad(4) 後正好。
            arr.extend_from_slice(&fields_buf);
            let mut msg = Message { msg_type: head[1], serial, body, ..Default::default() };
            if let Ok(vals) = unmarshal(&arr, "a(yv)") {
                if let Some(Value::Array(items)) = vals.first() {
                    for item in items {
                        if let Value::Struct(f) = item {
                            if let (Some(Value::Byte(code)), Some(Value::Variant(v, _))) =
                                (f.first(), f.get(1))
                            {
                                match (code, &**v) {
                                    (1, Value::ObjPath(s)) => msg.path = s.clone(),
                                    (2, Value::Str(s)) => msg.interface = s.clone(),
                                    (3, Value::Str(s)) => msg.member = s.clone(),
                                    (4, Value::Str(s)) => msg.error_name = s.clone(),
                                    (5, Value::U32(n)) => msg.reply_serial = *n,
                                    (6, Value::Str(s)) => msg.destination = s.clone(),
                                    (7, Value::Str(s)) => msg.sender = s.clone(),
                                    (8, Value::Sig(s)) => msg.signature = s.clone(),
                                    _ => {}
                                }
                            }
                        }
                    }
                }
            }
            Ok(msg)
        }

        pub fn call(&mut self, dest: &str, path: &str, iface: &str, member: &str,
                    sig: &str, args: &[Value]) -> Result<Vec<Value>, String> {
            let serial = self.send(1, &[
                (1, Value::ObjPath(path.into()), "o"),
                (2, Value::Str(iface.into()), "s"),
                (3, Value::Str(member.into()), "s"),
                (6, Value::Str(dest.into()), "s"),
            ], sig, args)?;
            loop {
                let msg = self.recv()?;
                if (msg.msg_type == 2 || msg.msg_type == 3) && msg.reply_serial == serial {
                    if msg.msg_type == 3 {
                        let detail = msg.args().ok()
                            .and_then(|a| a.first().cloned())
                            .map(|v| format!("{:?}", v)).unwrap_or_default();
                        return Err(format!("{}: {}", msg.error_name, detail));
                    }
                    return msg.args();
                }
                self.pending.push_back(msg);
            }
        }

        pub fn reply(&mut self, req: &Message, sig: &str, args: &[Value]) -> Result<(), String> {
            self.send(2, &[
                (5, Value::U32(req.serial), "u"),
                (6, Value::Str(req.sender.clone()), "s"),
            ], sig, args)?;
            Ok(())
        }

        pub fn error_reply(&mut self, req: &Message, name: &str, text: &str) -> Result<(), String> {
            self.send(3, &[
                (4, Value::Str(name.into()), "s"),
                (5, Value::U32(req.serial), "u"),
                (6, Value::Str(req.sender.clone()), "s"),
            ], "s", &[Value::Str(text.into())])?;
            Ok(())
        }

        pub fn signal(&mut self, path: &str, iface: &str, member: &str,
                      sig: &str, args: &[Value]) -> Result<(), String> {
            self.send(4, &[
                (1, Value::ObjPath(path.into()), "o"),
                (2, Value::Str(iface.into()), "s"),
                (3, Value::Str(member.into()), "s"),
            ], sig, args)?;
            Ok(())
        }

        pub fn set_read_timeout(&self, d: Option<Duration>) {
            self.stream.set_read_timeout(d).ok();
        }

        pub fn name_has_owner(&mut self, name: &str) -> bool {
            matches!(
                self.call("org.freedesktop.DBus", "/org/freedesktop/DBus",
                    "org.freedesktop.DBus", "NameHasOwner", "s", &[Value::Str(name.into())]),
                Ok(v) if v.first() == Some(&Value::Bool(true))
            )
        }
    }
}

#[cfg(target_os = "linux")]
mod platform {
    use super::dbus::{Conn, Message, Value};
    use super::*;
    use std::time::Duration;

    pub fn open_url(url: &str) -> Result<(), String> {
        std::process::Command::new("xdg-open")
            .arg(url)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("xdg-open 失敗：{}", e))
    }

    pub fn autostart_status() -> (bool, String) {
        let path = linux_autostart_path();
        match std::fs::read_to_string(&path) {
            Ok(content) => (
                desktop_entry_enabled(&content),
                format!("XDG autostart {}", path.display()),
            ),
            Err(_) => (false, format!("XDG autostart 不存在（{}）", path.display())),
        }
    }

    pub fn autostart_set(on: bool) -> Result<String, String> {
        let path = linux_autostart_path();
        if on {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            util::atomic_write(&path, desktop_entry_content(&exe_path()).as_bytes())
                .map_err(|e| e.to_string())?;
            Ok(format!("已寫入 {}", path.display()))
        } else {
            match std::fs::remove_file(&path) {
                Ok(()) => Ok(format!("已移除 {}", path.display())),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    Ok("autostart 本來就不存在".into())
                }
                Err(e) => Err(e.to_string()),
            }
        }
    }

    pub fn notify_native(title: &str, body: &str, urgent: bool) -> Result<String, String> {
        // 1) D-Bus org.freedesktop.Notifications
        match Conn::connect() {
            Ok(mut conn) => {
                let hints = Value::Array(vec![
                    Value::Struct(vec![
                        Value::Str("urgency".into()),
                        Value::Variant(Box::new(Value::Byte(if urgent { 2 } else { 1 })), "y".into()),
                    ]),
                    Value::Struct(vec![
                        Value::Str("category".into()),
                        Value::Variant(Box::new(Value::Str("im.received".into())), "s".into()),
                    ]),
                ]);
                let r = conn.call(
                    "org.freedesktop.Notifications",
                    "/org/freedesktop/Notifications",
                    "org.freedesktop.Notifications",
                    "Notify",
                    "susssasa{sv}i",
                    &[
                        Value::Str("Meowse".into()),
                        Value::U32(0),
                        Value::Str(String::new()),
                        Value::Str(title.into()),
                        Value::Str(body.into()),
                        Value::Array(vec![]),
                        hints,
                        Value::I32(8000),
                    ],
                );
                match r {
                    Ok(_) => return Ok("D-Bus org.freedesktop.Notifications".into()),
                    Err(e) => {
                        // 落到 notify-send fallback 前先記原因
                        if let Ok(how) = notify_send(title, body, urgent) {
                            return Ok(how);
                        }
                        return Err(format!("Notifications D-Bus 失敗（{}），notify-send 亦不可用", e));
                    }
                }
            }
            Err(e) => {
                if let Ok(how) = notify_send(title, body, urgent) {
                    return Ok(how);
                }
                return Err(format!("無 session bus（{}），notify-send 亦不可用", e));
            }
        }
    }

    fn notify_send(title: &str, body: &str, urgent: bool) -> Result<String, String> {
        let status = std::process::Command::new("notify-send")
            .args(["-a", "Meowse", "-u", if urgent { "critical" } else { "normal" }, title, body])
            .status()
            .map_err(|e| e.to_string())?;
        if status.success() {
            Ok("notify-send".into())
        } else {
            Err(format!("notify-send exit {:?}", status.code()))
        }
    }

    // ------------------------------------------------------------ SNI 系統匣

    /// 22x22 ARGB 圖示（SNI IconPixmap: a(iiay)，每像素 A,R,G,B 網路序）
    pub fn icon_pixmap(size: i32) -> Vec<u8> {
        let mut px = Vec::with_capacity((size * size * 4) as usize);
        for y in 0..size {
            for x in 0..size {
                // 橘色圓角方塊 + 兩隻耳朵三角 + 深色眼睛，純幾何
                let ear = y < size / 4 && (x < size / 4 || x >= size * 3 / 4);
                let body = y >= size / 6 && x >= 1 && x < size - 1 && y < size - 1;
                let eye = (y == size / 2) && (x == size / 3 || x == size * 2 / 3);
                let (a, r, g, b) = if eye {
                    (255u8, 40u8, 30u8, 20u8)
                } else if ear || body {
                    (255, 245, 158, 11)
                } else {
                    (0, 0, 0, 0)
                };
                px.extend_from_slice(&[a, r, g, b]);
            }
        }
        px
    }

    fn pixmaps_value() -> Value {
        Value::Array(vec![Value::Struct(vec![
            Value::I32(22),
            Value::I32(22),
            Value::Array(icon_pixmap(22).into_iter().map(Value::Byte).collect()),
        ])])
    }

    fn variant(v: Value, sig: &str) -> Value {
        Value::Variant(Box::new(v), sig.into())
    }

    fn dict(entries: Vec<(String, Value, &str)>) -> Value {
        Value::Array(entries.into_iter()
            .map(|(k, v, sig)| Value::Struct(vec![Value::Str(k), variant(v, sig)]))
            .collect())
    }

    fn sni_properties(shared: &DesktopShared) -> Vec<(String, Value, &'static str)> {
        let pending = shared.pending.load(Ordering::SeqCst);
        vec![
            ("Category".into(), Value::Str("ApplicationStatus".into()), "s"),
            ("Id".into(), Value::Str("meowse".into()), "s"),
            ("Title".into(), Value::Str("Meowse".into()), "s"),
            ("Status".into(), Value::Str(if pending > 0 { "NeedsAttention".into() } else { "Active".into() }), "s"),
            ("WindowId".into(), Value::I32(0), "i"),
            ("IconName".into(), Value::Str(String::new()), "s"),
            ("IconPixmap".into(), pixmaps_value(), "a(iiay)"),
            ("OverlayIconName".into(), Value::Str(String::new()), "s"),
            ("OverlayIconPixmap".into(), Value::Array(vec![]), "a(iiay)"),
            ("AttentionIconName".into(), Value::Str(String::new()), "s"),
            ("AttentionIconPixmap".into(), pixmaps_value(), "a(iiay)"),
            ("AttentionMovieName".into(), Value::Str(String::new()), "s"),
            ("ToolTip".into(), Value::Struct(vec![
                Value::Str(String::new()),
                Value::Array(vec![]),
                Value::Str("Meowse".into()),
                Value::Str(shared.tooltip()),
            ]), "(sa(iiay)ss)"),
            ("ItemIsMenu".into(), Value::Bool(false), "b"),
            ("Menu".into(), Value::ObjPath("/MenuBar".into()), "o"),
        ]
    }

    fn menu_item_props(id: i32, shared: &DesktopShared) -> Vec<(String, Value, &'static str)> {
        let items = menu_items(
            shared.paused.load(Ordering::SeqCst),
            shared.unread.load(Ordering::SeqCst),
            shared.pending.load(Ordering::SeqCst),
        );
        for (iid, label, sep) in items {
            if iid == id {
                if sep {
                    return vec![("type".into(), Value::Str("separator".into()), "s")];
                }
                return vec![
                    ("label".into(), Value::Str(label), "s"),
                    ("enabled".into(), Value::Bool(true), "b"),
                    ("visible".into(), Value::Bool(true), "b"),
                ];
            }
        }
        vec![]
    }

    fn layout_struct(id: i32, depth: i32, shared: &DesktopShared) -> Value {
        let children: Vec<Value> = if id == 0 && depth != 0 {
            menu_items(
                shared.paused.load(Ordering::SeqCst),
                shared.unread.load(Ordering::SeqCst),
                shared.pending.load(Ordering::SeqCst),
            ).iter()
                .map(|(cid, _, _)| variant(layout_struct(*cid, 0, shared), "(ia{sv}av)"))
                .collect()
        } else {
            vec![]
        };
        let props = if id == 0 { vec![] } else { menu_item_props(id, shared) };
        Value::Struct(vec![
            Value::I32(id),
            dict(props.into_iter().map(|(k, v, s)| (k, v, s)).collect()),
            Value::Array(children),
        ])
    }

    const SNI_XML: &str = "<node><interface name=\"org.kde.StatusNotifierItem\">\
<property name=\"Category\" type=\"s\" access=\"read\"/>\
<property name=\"Id\" type=\"s\" access=\"read\"/>\
<property name=\"Title\" type=\"s\" access=\"read\"/>\
<property name=\"Status\" type=\"s\" access=\"read\"/>\
<property name=\"WindowId\" type=\"i\" access=\"read\"/>\
<property name=\"IconName\" type=\"s\" access=\"read\"/>\
<property name=\"IconPixmap\" type=\"a(iiay)\" access=\"read\"/>\
<property name=\"OverlayIconName\" type=\"s\" access=\"read\"/>\
<property name=\"OverlayIconPixmap\" type=\"a(iiay)\" access=\"read\"/>\
<property name=\"AttentionIconName\" type=\"s\" access=\"read\"/>\
<property name=\"AttentionIconPixmap\" type=\"a(iiay)\" access=\"read\"/>\
<property name=\"AttentionMovieName\" type=\"s\" access=\"read\"/>\
<property name=\"ToolTip\" type=\"(sa(iiay)ss)\" access=\"read\"/>\
<property name=\"ItemIsMenu\" type=\"b\" access=\"read\"/>\
<property name=\"Menu\" type=\"o\" access=\"read\"/>\
<method name=\"ContextMenu\"><arg name=\"x\" type=\"i\" direction=\"in\"/><arg name=\"y\" type=\"i\" direction=\"in\"/></method>\
<method name=\"Activate\"><arg name=\"x\" type=\"i\" direction=\"in\"/><arg name=\"y\" type=\"i\" direction=\"in\"/></method>\
<method name=\"SecondaryActivate\"><arg name=\"x\" type=\"i\" direction=\"in\"/><arg name=\"y\" type=\"i\" direction=\"in\"/></method>\
<method name=\"Scroll\"><arg name=\"delta\" type=\"i\" direction=\"in\"/><arg name=\"orientation\" type=\"s\" direction=\"in\"/></method>\
<signal name=\"NewTitle\"/><signal name=\"NewIcon\"/><signal name=\"NewAttentionIcon\"/>\
<signal name=\"NewOverlayIcon\"/><signal name=\"NewToolTip\"/>\
<signal name=\"NewStatus\"><arg name=\"status\" type=\"s\"/></signal>\
</interface></node>";

    const MENU_XML: &str = "<node><interface name=\"com.canonical.dbusmenu\">\
<property name=\"Version\" type=\"u\" access=\"read\"/>\
<property name=\"TextDirection\" type=\"s\" access=\"read\"/>\
<property name=\"Status\" type=\"s\" access=\"read\"/>\
<property name=\"IconThemePath\" type=\"as\" access=\"read\"/>\
<method name=\"GetLayout\"><arg name=\"parentId\" type=\"i\" direction=\"in\"/><arg name=\"recursionDepth\" type=\"i\" direction=\"in\"/><arg name=\"propertyNames\" type=\"as\" direction=\"in\"/><arg name=\"revision\" type=\"u\" direction=\"out\"/><arg name=\"layout\" type=\"(ia{sv}av)\" direction=\"out\"/></method>\
<method name=\"GetGroupProperties\"><arg name=\"ids\" type=\"ai\" direction=\"in\"/><arg name=\"propertyNames\" type=\"as\" direction=\"in\"/><arg name=\"properties\" type=\"a(ia{sv})\" direction=\"out\"/></method>\
<method name=\"GetProperty\"><arg name=\"id\" type=\"i\" direction=\"in\"/><arg name=\"name\" type=\"s\" direction=\"in\"/><arg name=\"value\" type=\"v\" direction=\"out\"/></method>\
<method name=\"Event\"><arg name=\"id\" type=\"i\" direction=\"in\"/><arg name=\"eventId\" type=\"s\" direction=\"in\"/><arg name=\"data\" type=\"v\" direction=\"in\"/><arg name=\"timestamp\" type=\"u\" direction=\"in\"/></method>\
<method name=\"EventGroup\"><arg name=\"events\" type=\"a(isvu)\" direction=\"in\"/><arg name=\"idErrors\" type=\"ai\" direction=\"out\"/></method>\
<method name=\"AboutToShow\"><arg name=\"id\" type=\"i\" direction=\"in\"/><arg name=\"needUpdate\" type=\"b\" direction=\"out\"/></method>\
<method name=\"AboutToShowGroup\"><arg name=\"ids\" type=\"ai\" direction=\"in\"/><arg name=\"updatesNeeded\" type=\"ai\" direction=\"out\"/><arg name=\"idErrors\" type=\"ai\" direction=\"out\"/></method>\
<signal name=\"LayoutUpdated\"><arg name=\"revision\" type=\"u\"/><arg name=\"parent\" type=\"i\"/></signal>\
<signal name=\"ItemsPropertiesUpdated\"><arg name=\"updatedProps\" type=\"a(ia{sv})\"/><arg name=\"removedProps\" type=\"a(ias)\"/></signal>\
</interface></node>";

    pub fn start_tray(hooks: Arc<TrayHooks>) {
        std::thread::spawn(move || {
            if let Err(e) = tray_loop(&hooks) {
                let msg = format!("unavailable: {} (server keeps running; use the web UI)", e);
                eprintln!("[desktop] tray {}", msg);
                hooks.shared.set_tray_status(msg);
            }
        });
    }

    fn tray_loop(hooks: &Arc<TrayHooks>) -> Result<(), String> {
        let mut conn = Conn::connect()?;
        let bus_name = format!("org.kde.StatusNotifierItem-{}-1", std::process::id());
        let r = conn.call("org.freedesktop.DBus", "/org/freedesktop/DBus",
            "org.freedesktop.DBus", "RequestName", "su",
            &[Value::Str(bus_name.clone()), Value::U32(0)])?;
        if r.first() != Some(&Value::U32(1)) {
            return Err(format!("RequestName {} not granted: {:?}", bus_name, r.first()));
        }
        let mut registered = false;
        let mut revision: u32 = 1;
        let mut last_counts = (usize::MAX, usize::MAX, false, String::new());
        let mut ticks = 0u32;
        conn.set_read_timeout(Some(Duration::from_secs(2)));
        loop {
            // 註冊/重試 watcher（GNOME 無 AppIndicator 時 watcher 不存在 → 誠實降級但持續重試）
            if !registered && ticks % 8 == 0 {
                if conn.name_has_owner("org.kde.StatusNotifierWatcher") {
                    match conn.call("org.kde.StatusNotifierWatcher", "/StatusNotifierWatcher",
                        "org.kde.StatusNotifierWatcher", "RegisterStatusNotifierItem",
                        "s", &[Value::Str(bus_name.clone())])
                    {
                        Ok(_) => {
                            registered = true;
                            hooks.shared.set_tray_status(format!(
                                "active: StatusNotifierItem {} registered with watcher", bus_name));
                        }
                        Err(e) => hooks.shared.set_tray_status(format!(
                            "degraded: watcher present but register failed: {}", e)),
                    }
                } else {
                    hooks.shared.set_tray_status(
                        "degraded: no StatusNotifierWatcher on session bus \
                         (GNOME needs the AppIndicator extension; KDE/XFCE/Cinnamon work natively). \
                         Item is exported and will register when a watcher appears.");
                }
            }
            // counts 變化 → 推 signal 更新 tooltip/status/menu
            let counts = (
                hooks.shared.unread.load(Ordering::SeqCst),
                hooks.shared.pending.load(Ordering::SeqCst),
                hooks.shared.paused.load(Ordering::SeqCst),
                hooks.shared.status_line(),
            );
            if counts != last_counts {
                last_counts = counts.clone();
                revision += 1;
                let _ = conn.signal("/StatusNotifierItem", "org.kde.StatusNotifierItem", "NewToolTip", "", &[]);
                let status = if counts.1 > 0 { "NeedsAttention" } else { "Active" };
                let _ = conn.signal("/StatusNotifierItem", "org.kde.StatusNotifierItem", "NewStatus",
                    "s", &[Value::Str(status.into())]);
                let _ = conn.signal("/MenuBar", "com.canonical.dbusmenu", "LayoutUpdated",
                    "ui", &[Value::U32(revision), Value::I32(0)]);
            }
            ticks = ticks.wrapping_add(1);
            let msg = if let Some(m) = conn.pending.pop_front() {
                m
            } else {
                match conn.recv() {
                    Ok(m) => m,
                    Err(e) if e.contains("timed out") || e.contains("WouldBlock") || e.contains("Resource temporarily") => continue,
                    Err(e) => return Err(format!("bus connection lost: {}", e)),
                }
            };
            if msg.msg_type != 1 {
                continue;
            }
            dispatch(&mut conn, hooks, &msg, revision);
        }
    }

    fn dispatch(conn: &mut Conn, hooks: &Arc<TrayHooks>, msg: &Message, revision: u32) {
        let shared = &hooks.shared;
        let args = msg.args().unwrap_or_default();
        let arg_str = |i: usize| match args.get(i) {
            Some(Value::Str(s)) => s.clone(),
            _ => String::new(),
        };
        let result: Result<(), String> = (|| {
            match (msg.path.as_str(), msg.interface.as_str(), msg.member.as_str()) {
                (_, "org.freedesktop.DBus.Introspectable", "Introspect") => {
                    let xml = if msg.path == "/MenuBar" { MENU_XML } else { SNI_XML };
                    conn.reply(msg, "s", &[Value::Str(xml.into())])
                }
                (_, "org.freedesktop.DBus.Peer", "Ping") => conn.reply(msg, "", &[]),
                (_, "org.freedesktop.DBus.Properties", "Get") => {
                    let iface = arg_str(0);
                    let name = arg_str(1);
                    let props = properties_for(&iface, shared);
                    match props.into_iter().find(|(k, _, _)| *k == name) {
                        Some((_, v, sig)) => conn.reply(msg, "v", &[variant(v, sig)]),
                        None => conn.error_reply(msg, "org.freedesktop.DBus.Error.InvalidArgs",
                            &format!("no property {}.{}", iface, name)),
                    }
                }
                (_, "org.freedesktop.DBus.Properties", "GetAll") => {
                    let iface = arg_str(0);
                    let props = properties_for(&iface, shared);
                    conn.reply(msg, "a{sv}", &[dict(props)])
                }
                (_, "org.freedesktop.DBus.Properties", "Set") => conn.error_reply(
                    msg, "org.freedesktop.DBus.Error.PropertyReadOnly", "read-only"),
                ("/StatusNotifierItem", "org.kde.StatusNotifierItem", "Activate")
                | ("/StatusNotifierItem", "org.kde.StatusNotifierItem", "SecondaryActivate") => {
                    hooks.open_ui(false);
                    conn.reply(msg, "", &[])
                }
                ("/StatusNotifierItem", "org.kde.StatusNotifierItem", "ContextMenu")
                | ("/StatusNotifierItem", "org.kde.StatusNotifierItem", "Scroll") => {
                    conn.reply(msg, "", &[]) // 選單由 host 經 dbusmenu 呈現
                }
                ("/MenuBar", "com.canonical.dbusmenu", "GetLayout") => {
                    let parent = match args.first() { Some(Value::I32(n)) => *n, _ => 0 };
                    let depth = match args.get(1) { Some(Value::I32(n)) => *n, _ => -1 };
                    conn.reply(msg, "u(ia{sv}av)",
                        &[Value::U32(revision), layout_struct(parent, depth, shared)])
                }
                ("/MenuBar", "com.canonical.dbusmenu", "GetGroupProperties") => {
                    let ids: Vec<i32> = match args.first() {
                        Some(Value::Array(items)) => items.iter().filter_map(|v| match v {
                            Value::I32(n) => Some(*n), _ => None,
                        }).collect(),
                        _ => vec![],
                    };
                    let rows: Vec<Value> = ids.iter().map(|id| Value::Struct(vec![
                        Value::I32(*id),
                        dict(menu_item_props(*id, shared)),
                    ])).collect();
                    conn.reply(msg, "a(ia{sv})", &[Value::Array(rows)])
                }
                ("/MenuBar", "com.canonical.dbusmenu", "GetProperty") => {
                    let id = match args.first() { Some(Value::I32(n)) => *n, _ => 0 };
                    let name = arg_str(1);
                    match menu_item_props(id, shared).into_iter().find(|(k, _, _)| *k == name) {
                        Some((_, v, sig)) => conn.reply(msg, "v", &[variant(v, sig)]),
                        None => conn.error_reply(msg, "org.freedesktop.DBus.Error.InvalidArgs",
                            "no such menu property"),
                    }
                }
                ("/MenuBar", "com.canonical.dbusmenu", "Event") => {
                    let id = match args.first() { Some(Value::I32(n)) => *n, _ => 0 };
                    if arg_str(1) == "clicked" {
                        menu_action(hooks, id);
                    }
                    conn.reply(msg, "", &[])
                }
                ("/MenuBar", "com.canonical.dbusmenu", "EventGroup") => {
                    if let Some(Value::Array(events)) = args.first() {
                        for ev in events {
                            if let Value::Struct(f) = ev {
                                if let (Some(Value::I32(id)), Some(Value::Str(kind))) =
                                    (f.first(), f.get(1))
                                {
                                    if kind == "clicked" {
                                        menu_action(hooks, *id);
                                    }
                                }
                            }
                        }
                    }
                    conn.reply(msg, "ai", &[Value::Array(vec![])])
                }
                ("/MenuBar", "com.canonical.dbusmenu", "AboutToShow") => {
                    conn.reply(msg, "b", &[Value::Bool(false)])
                }
                ("/MenuBar", "com.canonical.dbusmenu", "AboutToShowGroup") => {
                    conn.reply(msg, "aiai", &[Value::Array(vec![]), Value::Array(vec![])])
                }
                _ => conn.error_reply(msg, "org.freedesktop.DBus.Error.UnknownMethod",
                    &format!("{}.{} on {}", msg.interface, msg.member, msg.path)),
            }
        })();
        if let Err(e) = result {
            eprintln!("[desktop] tray dispatch error: {}", e);
        }
    }

    fn properties_for(iface: &str, shared: &DesktopShared) -> Vec<(String, Value, &'static str)> {
        match iface {
            "org.kde.StatusNotifierItem" => sni_properties(shared),
            "com.canonical.dbusmenu" => vec![
                ("Version".into(), Value::U32(3), "u"),
                ("TextDirection".into(), Value::Str("ltr".into()), "s"),
                ("Status".into(), Value::Str("normal".into()), "s"),
                ("IconThemePath".into(), Value::Array(vec![]), "as"),
            ],
            _ => vec![],
        }
    }

    // ------------------------------------------------------------ X11 全域快捷鍵

    pub fn start_hotkey(hooks: Arc<TrayHooks>, hotkey_raw: &str) {
        let hk = match parse_hotkey(hotkey_raw) {
            Ok(hk) => hk,
            Err(e) => {
                hooks.shared.set_hotkey_status(format!("disabled: {}", e));
                return;
            }
        };
        let session = session_type();
        if session == "wayland" && std::env::var_os("MEOWSE_FORCE_X11_HOTKEY").is_none() {
            hooks.shared.set_hotkey_status(format!(
                "unsupported on Wayland (no standard global-hotkey API; XWayland grabs are not global). \
                 Bind `{}` in your desktop environment's custom shortcuts to: meowse quick-chat --start",
                hotkey_raw));
            return;
        }
        if std::env::var_os("DISPLAY").is_none() {
            hooks.shared.set_hotkey_status(
                "unavailable: no DISPLAY (headless). Use `meowse quick-chat` from a terminal/shortcut.");
            return;
        }
        std::thread::spawn(move || {
            if let Err(e) = x11_hotkey_loop(&hooks, &hk) {
                hooks.shared.set_hotkey_status(format!("unavailable: {}", e));
            }
        });
    }

    fn x11_hotkey_loop(hooks: &Arc<TrayHooks>, hk: &Hotkey) -> Result<(), String> {
        use std::ffi::{c_char, c_int, c_ulong, c_void, CString};
        extern "C" {
            fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
            fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
        }
        type XOpenDisplay = unsafe extern "C" fn(*const c_char) -> *mut c_void;
        type XDefaultScreen = unsafe extern "C" fn(*mut c_void) -> c_int;
        type XRootWindow = unsafe extern "C" fn(*mut c_void, c_int) -> c_ulong;
        type XKeysymToKeycode = unsafe extern "C" fn(*mut c_void, c_ulong) -> u8;
        type XGrabKey = unsafe extern "C" fn(*mut c_void, c_int, u32, c_ulong, c_int, c_int, c_int) -> c_int;
        type XSelectInput = unsafe extern "C" fn(*mut c_void, c_ulong, i64) -> c_int;
        type XNextEvent = unsafe extern "C" fn(*mut c_void, *mut u8) -> c_int;
        type XSync = unsafe extern "C" fn(*mut c_void, c_int) -> c_int;
        type XSetErrorHandler = unsafe extern "C" fn(Option<unsafe extern "C" fn(*mut c_void, *mut c_void) -> c_int>) -> usize;

        static X_ERROR: AtomicBool = AtomicBool::new(false);
        unsafe extern "C" fn on_x_error(_dpy: *mut c_void, _ev: *mut c_void) -> c_int {
            X_ERROR.store(true, Ordering::SeqCst);
            0
        }

        unsafe {
            let mut lib: *mut c_void = std::ptr::null_mut();
            for name in ["libX11.so.6", "libX11.so"] {
                let cname = CString::new(name).unwrap();
                lib = dlopen(cname.as_ptr(), 1); // RTLD_LAZY
                if !lib.is_null() { break; }
            }
            if lib.is_null() {
                return Err("libX11 not found (dlopen failed)".into());
            }
            macro_rules! sym {
                ($name:literal, $ty:ty) => {{
                    let cname = CString::new($name).unwrap();
                    let p = dlsym(lib, cname.as_ptr());
                    if p.is_null() {
                        return Err(format!("libX11 missing {}", $name));
                    }
                    std::mem::transmute::<*mut c_void, $ty>(p)
                }};
            }
            let x_open: XOpenDisplay = sym!("XOpenDisplay", XOpenDisplay);
            let x_screen: XDefaultScreen = sym!("XDefaultScreen", XDefaultScreen);
            let x_root: XRootWindow = sym!("XRootWindow", XRootWindow);
            let x_keycode: XKeysymToKeycode = sym!("XKeysymToKeycode", XKeysymToKeycode);
            let x_grab: XGrabKey = sym!("XGrabKey", XGrabKey);
            let x_select: XSelectInput = sym!("XSelectInput", XSelectInput);
            let x_next: XNextEvent = sym!("XNextEvent", XNextEvent);
            let x_sync: XSync = sym!("XSync", XSync);
            let x_err: XSetErrorHandler = sym!("XSetErrorHandler", XSetErrorHandler);

            let dpy = x_open(std::ptr::null());
            if dpy.is_null() {
                return Err("XOpenDisplay failed (DISPLAY unreachable)".into());
            }
            x_err(Some(on_x_error));
            let root = x_root(dpy, x_screen(dpy));
            let keycode = x_keycode(dpy, hk.keysym as c_ulong);
            if keycode == 0 {
                return Err(format!("keysym 0x{:X} has no keycode on this layout", hk.keysym));
            }
            let mut mods: u32 = 0;
            if hk.shift { mods |= 1; }        // ShiftMask
            if hk.ctrl { mods |= 4; }         // ControlMask
            if hk.alt { mods |= 8; }          // Mod1Mask
            if hk.meta { mods |= 64; }        // Mod4Mask
            // 連同 CapsLock(LockMask=2)/NumLock(Mod2Mask=16) 組合一起 grab
            X_ERROR.store(false, Ordering::SeqCst);
            for extra in [0u32, 2, 16, 18] {
                x_grab(dpy, keycode as c_int, mods | extra, root, 0, 1, 1);
            }
            x_sync(dpy, 0);
            if X_ERROR.load(Ordering::SeqCst) {
                return Err("XGrabKey failed (hotkey already taken by another app?)".into());
            }
            x_select(dpy, root, 1); // KeyPressMask
            hooks.shared.set_hotkey_status(format!(
                "active: X11 XGrabKey {} (keycode {})", hk.key, keycode));
            let mut event = [0u8; 192];
            loop {
                x_next(dpy, event.as_mut_ptr());
                let ev_type = i32::from_ne_bytes(event[0..4].try_into().unwrap());
                // XKeyEvent: state @80 (u32), keycode @84 (u32)
                let state = u32::from_ne_bytes(event[80..84].try_into().unwrap());
                let code = u32::from_ne_bytes(event[84..88].try_into().unwrap());
                if ev_type == 2 && code == keycode as u32 && (state & mods) == mods {
                    eprintln!("[desktop] quick-chat hotkey triggered");
                    hooks.open_ui(true);
                }
            }
        }
    }

    pub fn doctor_lines() -> Vec<String> {
        let mut lines = Vec::new();
        match Conn::connect() {
            Ok(mut conn) => {
                let watcher = conn.name_has_owner("org.kde.StatusNotifierWatcher");
                let notif = conn.name_has_owner("org.freedesktop.Notifications");
                lines.push(format!(
                    "Linux 匣：StatusNotifierItem（手寫 D-Bus）；watcher {}",
                    if watcher { "存在，匣可註冊" } else { "不存在 ⚠️（GNOME 需 AppIndicator 擴充；無匣時 server 照常常駐、關分頁不退出）" }
                ));
                lines.push(format!(
                    "Linux 通知：org.freedesktop.Notifications {}；fallback notify-send {}",
                    if notif { "存在" } else { "不存在 ⚠️（將退 notify-send，再失敗落 Inbox）" },
                    if std::process::Command::new("notify-send").arg("--version")
                        .stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null())
                        .status().map(|s| s.success()).unwrap_or(false) { "可用" } else { "不可用" }
                ));
            }
            Err(e) => {
                lines.push(format!("Linux 匣/通知：無 session bus ⚠️ {}（headless 降級：log + desktop-status.json + Inbox）", e));
            }
        }
        match session_type().as_str() {
            "wayland" => lines.push(
                "Linux 快捷鍵：Wayland 無標準全域快捷鍵 ⚠️ 替代：桌面環境自訂快捷鍵綁 `meowse quick-chat --start`（GNOME 設定>鍵盤>自訂捷徑 / KDE 系統設定>捷徑）".into()),
            "x11" => lines.push("Linux 快捷鍵：X11 XGrabKey（dlopen libX11，不硬連結）".into()),
            other => lines.push(format!("Linux 快捷鍵：session={}，無 DISPLAY 時不可用，`meowse quick-chat` 仍可用", other)),
        }
        lines
    }
}

// ================================================================ Windows platform
// Hand-written Win32 FFI, zero new dependencies. All string literals in this
// module are ASCII-only (PowerShell 5.1 encoding lesson); runtime title/body
// text is passed through as UTF-16 and may contain any language.
#[cfg(windows)]
mod platform {
    use super::*;
    use std::ffi::c_void;
    use std::sync::OnceLock;

    type Hwnd = *mut c_void;
    type Hmenu = *mut c_void;
    type Hicon = *mut c_void;

    const WM_APP: u32 = 0x8000;
    const WM_TRAY: u32 = WM_APP + 1;
    const WM_MEOWSE_NOTIFY: u32 = WM_APP + 2;
    const WM_COMMAND: u32 = 0x0111;
    const WM_HOTKEY: u32 = 0x0312;
    const WM_TIMER: u32 = 0x0113;
    const WM_DESTROY: u32 = 0x0002;
    const WM_LBUTTONDBLCLK: u32 = 0x0203;
    const WM_RBUTTONUP: u32 = 0x0205;
    const NIM_ADD: u32 = 0;
    const NIM_MODIFY: u32 = 1;
    const NIM_DELETE: u32 = 2;
    const NIF_MESSAGE: u32 = 0x01;
    const NIF_ICON: u32 = 0x02;
    const NIF_TIP: u32 = 0x04;
    const NIF_INFO: u32 = 0x10;
    const NIIF_INFO: u32 = 0x01;
    const NIIF_WARNING: u32 = 0x02;
    const MF_STRING: u32 = 0;
    const MF_SEPARATOR: u32 = 0x0800;
    const MF_CHECKED: u32 = 0x0008;
    const TPM_RETURNCMD: u32 = 0x0100;
    const TPM_RIGHTBUTTON: u32 = 0x0002;
    const MOD_ALT: u32 = 0x0001;
    const MOD_CONTROL: u32 = 0x0002;
    const MOD_SHIFT: u32 = 0x0004;
    const MOD_WIN: u32 = 0x0008;
    const MOD_NOREPEAT: u32 = 0x4000;
    const HOTKEY_ID: i32 = 1;

    #[repr(C)]
    struct WndClassW {
        style: u32,
        lpfn_wnd_proc: Option<unsafe extern "system" fn(Hwnd, u32, usize, isize) -> isize>,
        cb_cls_extra: i32,
        cb_wnd_extra: i32,
        h_instance: *mut c_void,
        h_icon: Hicon,
        h_cursor: *mut c_void,
        hbr_background: *mut c_void,
        lpsz_menu_name: *const u16,
        lpsz_class_name: *const u16,
    }

    #[repr(C)]
    struct Msg {
        hwnd: Hwnd,
        message: u32,
        w_param: usize,
        l_param: isize,
        time: u32,
        pt_x: i32,
        pt_y: i32,
        l_private: u32,
    }

    #[repr(C)]
    struct NotifyIconDataW {
        cb_size: u32,
        hwnd: Hwnd,
        uid: u32,
        flags: u32,
        callback_message: u32,
        icon: Hicon,
        tip: [u16; 128],
        state: u32,
        state_mask: u32,
        info: [u16; 256],
        timeout_or_version: u32,
        info_title: [u16; 64],
        info_flags: u32,
        guid_item: [u8; 16],
        balloon_icon: Hicon,
    }

    #[link(name = "user32")]
    extern "system" {
        fn RegisterClassW(cls: *const WndClassW) -> u16;
        fn CreateWindowExW(ex_style: u32, class: *const u16, name: *const u16, style: u32,
            x: i32, y: i32, w: i32, h: i32, parent: Hwnd, menu: Hmenu,
            instance: *mut c_void, param: *mut c_void) -> Hwnd;
        fn DefWindowProcW(hwnd: Hwnd, msg: u32, wp: usize, lp: isize) -> isize;
        fn GetMessageW(msg: *mut Msg, hwnd: Hwnd, min: u32, max: u32) -> i32;
        fn TranslateMessage(msg: *const Msg) -> i32;
        fn DispatchMessageW(msg: *const Msg) -> isize;
        fn PostMessageW(hwnd: Hwnd, msg: u32, wp: usize, lp: isize) -> i32;
        fn PostQuitMessage(code: i32);
        fn DestroyWindow(hwnd: Hwnd) -> i32;
        fn LoadIconW(instance: *mut c_void, name: *const u16) -> Hicon;
        fn CreatePopupMenu() -> Hmenu;
        fn AppendMenuW(menu: Hmenu, flags: u32, id: usize, item: *const u16) -> i32;
        fn TrackPopupMenu(menu: Hmenu, flags: u32, x: i32, y: i32, reserved: i32,
            hwnd: Hwnd, rect: *const c_void) -> i32;
        fn DestroyMenu(menu: Hmenu) -> i32;
        fn GetCursorPos(pt: *mut [i32; 2]) -> i32;
        fn SetForegroundWindow(hwnd: Hwnd) -> i32;
        fn RegisterHotKey(hwnd: Hwnd, id: i32, mods: u32, vk: u32) -> i32;
        fn UnregisterHotKey(hwnd: Hwnd, id: i32) -> i32;
        fn SetTimer(hwnd: Hwnd, id: usize, elapse_ms: u32, proc: *const c_void) -> usize;
    }

    #[link(name = "shell32")]
    extern "system" {
        fn Shell_NotifyIconW(message: u32, data: *mut NotifyIconDataW) -> i32;
        fn ShellExecuteW(hwnd: Hwnd, op: *const u16, file: *const u16,
            params: *const u16, dir: *const u16, show: i32) -> *mut c_void;
    }

    #[link(name = "advapi32")]
    extern "system" {
        fn RegOpenKeyExW(key: isize, sub: *const u16, options: u32, access: u32,
            result: *mut isize) -> i32;
        fn RegSetValueExW(key: isize, name: *const u16, reserved: u32, ty: u32,
            data: *const u8, len: u32) -> i32;
        fn RegQueryValueExW(key: isize, name: *const u16, reserved: *mut u32,
            ty: *mut u32, data: *mut u8, len: *mut u32) -> i32;
        fn RegDeleteValueW(key: isize, name: *const u16) -> i32;
        fn RegCloseKey(key: isize) -> i32;
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn fill_wide(dst: &mut [u16], s: &str) {
        for slot in dst.iter_mut() { *slot = 0; }
        for (i, u) in s.encode_utf16().take(dst.len() - 1).enumerate() {
            dst[i] = u;
        }
    }

    static HOOKS: OnceLock<Arc<TrayHooks>> = OnceLock::new();
    static TRAY_HWND: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

    pub fn open_url(url: &str) -> Result<(), String> {
        let op = wide("open");
        let file = wide(url);
        let r = unsafe {
            ShellExecuteW(std::ptr::null_mut(), op.as_ptr(), file.as_ptr(),
                std::ptr::null(), std::ptr::null(), 1)
        };
        if (r as usize) > 32 {
            Ok(())
        } else {
            Err(format!("ShellExecute failed ({})", r as usize))
        }
    }

    const HKCU: isize = 0x8000_0001u32 as i32 as isize;
    const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
    const RUN_VALUE: &str = "Meowse";

    fn reg_open(access: u32) -> Result<isize, String> {
        let sub = wide(RUN_KEY);
        let mut key: isize = 0;
        let rc = unsafe { RegOpenKeyExW(HKCU, sub.as_ptr(), 0, access, &mut key) };
        if rc == 0 { Ok(key) } else { Err(format!("RegOpenKeyExW HKCU Run failed ({})", rc)) }
    }

    pub fn autostart_status() -> (bool, String) {
        let key = match reg_open(0x20019) { // KEY_READ
            Ok(k) => k,
            Err(e) => return (false, e),
        };
        let name = wide(RUN_VALUE);
        let mut ty: u32 = 0;
        let mut buf = [0u8; 2048];
        let mut len = buf.len() as u32;
        let rc = unsafe {
            RegQueryValueExW(key, name.as_ptr(), std::ptr::null_mut(), &mut ty,
                buf.as_mut_ptr(), &mut len)
        };
        unsafe { RegCloseKey(key) };
        if rc != 0 {
            return (false, "HKCU Run has no Meowse value".into());
        }
        let units: Vec<u16> = buf[..(len as usize).min(buf.len())]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .take_while(|u| *u != 0)
            .collect();
        (true, format!("HKCU Run Meowse = {}", String::from_utf16_lossy(&units)))
    }

    pub fn autostart_set(on: bool) -> Result<String, String> {
        let key = reg_open(0x20006)?; // KEY_WRITE, no admin needed (HKCU)
        let name = wide(RUN_VALUE);
        let rc = if on {
            let value = wide(&autostart_command(&exe_path()));
            unsafe {
                RegSetValueExW(key, name.as_ptr(), 0, 1, // REG_SZ
                    value.as_ptr() as *const u8, (value.len() * 2) as u32)
            }
        } else {
            unsafe { RegDeleteValueW(key, name.as_ptr()) }
        };
        unsafe { RegCloseKey(key) };
        if rc == 0 || (!on && rc == 2) {
            Ok(if on { "HKCU Run Meowse set".into() } else { "HKCU Run Meowse removed".into() })
        } else {
            Err(format!("registry write failed ({})", rc))
        }
    }

    fn tray_data(hwnd: Hwnd) -> NotifyIconDataW {
        let mut data: NotifyIconDataW = unsafe { std::mem::zeroed() };
        data.cb_size = std::mem::size_of::<NotifyIconDataW>() as u32;
        data.hwnd = hwnd;
        data.uid = 1;
        data
    }

    fn show_balloon(hwnd: Hwnd, title: &str, body: &str, urgent: bool) -> bool {
        let mut data = tray_data(hwnd);
        data.flags = NIF_INFO;
        fill_wide(&mut data.info_title, title);
        fill_wide(&mut data.info, body);
        data.info_flags = if urgent { NIIF_WARNING } else { NIIF_INFO };
        unsafe { Shell_NotifyIconW(NIM_MODIFY, &mut data) != 0 }
    }

    pub fn notify_native(title: &str, body: &str, urgent: bool) -> Result<String, String> {
        let hwnd = TRAY_HWND.load(Ordering::SeqCst);
        if hwnd != 0 {
            let payload = Box::new((title.to_string(), body.to_string(), urgent));
            let ok = unsafe {
                PostMessageW(hwnd as Hwnd, WM_MEOWSE_NOTIFY, 0,
                    Box::into_raw(payload) as isize)
            };
            if ok != 0 {
                return Ok("tray balloon (renders as toast on Win10/11)".into());
            }
        }
        // No tray running (e.g. CLI notify): temporary icon + balloon.
        let (title, body) = (title.to_string(), body.to_string());
        std::thread::spawn(move || {
            if let Some(hwnd) = create_hidden_window() {
                let mut data = tray_data(hwnd);
                data.flags = NIF_ICON | NIF_TIP;
                data.icon = unsafe { LoadIconW(std::ptr::null_mut(), 32512usize as *const u16) };
                fill_wide(&mut data.tip, "Meowse");
                unsafe {
                    Shell_NotifyIconW(NIM_ADD, &mut data);
                    show_balloon(hwnd, &title, &body, urgent);
                    std::thread::sleep(std::time::Duration::from_secs(8));
                    Shell_NotifyIconW(NIM_DELETE, &mut data);
                    DestroyWindow(hwnd);
                }
            }
        });
        Ok("temporary tray balloon (renders as toast on Win10/11)".into())
    }

    fn create_hidden_window() -> Option<Hwnd> {
        let class = wide("MeowseTrayWindow");
        let cls = WndClassW {
            style: 0,
            lpfn_wnd_proc: Some(wnd_proc),
            cb_cls_extra: 0,
            cb_wnd_extra: 0,
            h_instance: std::ptr::null_mut(),
            h_icon: std::ptr::null_mut(),
            h_cursor: std::ptr::null_mut(),
            hbr_background: std::ptr::null_mut(),
            lpsz_menu_name: std::ptr::null(),
            lpsz_class_name: class.as_ptr(),
        };
        unsafe {
            RegisterClassW(&cls); // already-registered is fine
            let hwnd = CreateWindowExW(0, class.as_ptr(), class.as_ptr(), 0,
                0, 0, 0, 0, std::ptr::null_mut(), std::ptr::null_mut(),
                std::ptr::null_mut(), std::ptr::null_mut());
            if hwnd.is_null() { None } else { Some(hwnd) }
        }
    }

    unsafe extern "system" fn wnd_proc(hwnd: Hwnd, msg: u32, wp: usize, lp: isize) -> isize {
        let hooks = HOOKS.get();
        match msg {
            WM_TRAY => {
                let event = (lp as u32) & 0xFFFF;
                if event == WM_RBUTTONUP {
                    if let Some(hooks) = hooks {
                        show_menu(hwnd, hooks);
                    }
                } else if event == WM_LBUTTONDBLCLK {
                    if let Some(hooks) = hooks {
                        hooks.open_ui(false);
                    }
                }
                0
            }
            WM_HOTKEY => {
                if let Some(hooks) = hooks {
                    hooks.open_ui(true);
                }
                0
            }
            WM_MEOWSE_NOTIFY => {
                let payload = Box::from_raw(lp as *mut (String, String, bool));
                show_balloon(hwnd, &payload.0, &payload.1, payload.2);
                0
            }
            WM_TIMER => {
                if let Some(hooks) = hooks {
                    let mut data = tray_data(hwnd);
                    data.flags = NIF_TIP;
                    fill_wide(&mut data.tip, &hooks.shared.tooltip());
                    Shell_NotifyIconW(NIM_MODIFY, &mut data);
                }
                0
            }
            WM_COMMAND => 0,
            WM_DESTROY => {
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }

    unsafe fn show_menu(hwnd: Hwnd, hooks: &Arc<TrayHooks>) {
        let menu = CreatePopupMenu();
        if menu.is_null() { return; }
        let items = menu_items(
            hooks.shared.paused.load(Ordering::SeqCst),
            hooks.shared.unread.load(Ordering::SeqCst),
            hooks.shared.pending.load(Ordering::SeqCst),
        );
        for (id, label, sep) in &items {
            if *sep {
                AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
            } else {
                let mut flags = MF_STRING;
                if *id == 3 && hooks.shared.paused.load(Ordering::SeqCst) {
                    flags |= MF_CHECKED;
                }
                let text = wide(label);
                AppendMenuW(menu, flags, *id as usize, text.as_ptr());
            }
        }
        let mut pt = [0i32; 2];
        GetCursorPos(&mut pt);
        SetForegroundWindow(hwnd);
        let cmd = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON,
            pt[0], pt[1], 0, hwnd, std::ptr::null());
        PostMessageW(hwnd, 0, 0, 0); // WM_NULL quirk: menu dismiss fix
        DestroyMenu(menu);
        if cmd != 0 {
            if cmd == 5 {
                let mut data = tray_data(hwnd);
                Shell_NotifyIconW(NIM_DELETE, &mut data);
            }
            menu_action(hooks, cmd);
        }
    }

    pub fn start_tray(hooks: Arc<TrayHooks>) {
        let _ = HOOKS.set(hooks.clone());
        std::thread::spawn(move || {
            let hwnd = match create_hidden_window() {
                Some(h) => h,
                None => {
                    hooks.shared.set_tray_status("unavailable: CreateWindowExW failed");
                    return;
                }
            };
            TRAY_HWND.store(hwnd as usize, Ordering::SeqCst);
            let mut data = tray_data(hwnd);
            data.flags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
            data.callback_message = WM_TRAY;
            data.icon = unsafe { LoadIconW(std::ptr::null_mut(), 32512usize as *const u16) };
            fill_wide(&mut data.tip, &hooks.shared.tooltip());
            let ok = unsafe { Shell_NotifyIconW(NIM_ADD, &mut data) };
            if ok == 0 {
                hooks.shared.set_tray_status("unavailable: Shell_NotifyIconW NIM_ADD failed");
                return;
            }
            hooks.shared.set_tray_status(
                "active: Shell_NotifyIcon tray (closing the browser tab does not quit; use tray Quit)");
            unsafe { SetTimer(hwnd, 1, 5000, std::ptr::null()) };
            // RegisterHotKey lives on this thread's message loop.
            let settings = load_settings(&hooks.shared.home);
            match parse_hotkey(&settings.hotkey) {
                Ok(hk) => {
                    let mut mods = MOD_NOREPEAT;
                    if hk.ctrl { mods |= MOD_CONTROL; }
                    if hk.alt { mods |= MOD_ALT; }
                    if hk.shift { mods |= MOD_SHIFT; }
                    if hk.meta { mods |= MOD_WIN; }
                    let ok = unsafe { RegisterHotKey(hwnd, HOTKEY_ID, mods, hk.vk) };
                    if ok != 0 {
                        hooks.shared.set_hotkey_status(format!(
                            "active: RegisterHotKey {}", settings.hotkey));
                    } else {
                        hooks.shared.set_hotkey_status(format!(
                            "unavailable: RegisterHotKey {} failed (already taken?)",
                            settings.hotkey));
                    }
                }
                Err(e) => hooks.shared.set_hotkey_status(format!("disabled: {}", e)),
            }
            let mut msg: Msg = unsafe { std::mem::zeroed() };
            loop {
                let r = unsafe { GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) };
                if r <= 0 { break; }
                unsafe {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            unsafe {
                UnregisterHotKey(hwnd, HOTKEY_ID);
                let mut data = tray_data(hwnd);
                Shell_NotifyIconW(NIM_DELETE, &mut data);
            }
            TRAY_HWND.store(0, Ordering::SeqCst);
        });
    }

    pub fn start_hotkey(_hooks: Arc<TrayHooks>, _hotkey_raw: &str) {
        // Handled inside the tray thread (same message loop). If tray is
        // disabled in settings, hotkey is unavailable; status says so.
        if !load_settings(&_hooks.shared.home).tray_enabled {
            _hooks.shared.set_hotkey_status(
                "unavailable: tray disabled (Windows hotkey shares the tray message loop)");
        }
    }

    pub fn doctor_lines() -> Vec<String> {
        vec![
            "Windows tray: Shell_NotifyIcon (hand-written FFI); menu Open/Quick chat/Pause proactive/Quit; tooltip shows unread/approvals".into(),
            "Windows notifications: tray balloon via NIF_INFO (renders as toast on Win10/11; WinRT toast needs packaged app identity)".into(),
            "Windows hotkey: RegisterHotKey on the tray message loop (default ctrl+alt+space)".into(),
            "Windows autostart: HKCU Run registry value (no admin, portable exe)".into(),
        ]
    }
}

// ================================================================ 其他平台
#[cfg(not(any(target_os = "linux", windows)))]
mod platform {
    use super::*;

    pub fn open_url(url: &str) -> Result<(), String> {
        #[cfg(target_os = "macos")]
        {
            return std::process::Command::new("open").arg(url).spawn()
                .map(|_| ()).map_err(|e| e.to_string());
        }
        #[cfg(not(target_os = "macos"))]
        Err(format!("open_url unsupported on this platform: {}", url))
    }
    pub fn autostart_status() -> (bool, String) {
        (false, "autostart unsupported on this platform".into())
    }
    pub fn autostart_set(_on: bool) -> Result<String, String> {
        Err("autostart unsupported on this platform".into())
    }
    pub fn notify_native(_t: &str, _b: &str, _u: bool) -> Result<String, String> {
        Err("native notifications unsupported on this platform".into())
    }
    pub fn start_tray(hooks: Arc<TrayHooks>) {
        hooks.shared.set_tray_status("unavailable: tray unsupported on this platform");
    }
    pub fn start_hotkey(hooks: Arc<TrayHooks>, _h: &str) {
        hooks.shared.set_hotkey_status(
            "unavailable: global hotkey unsupported on this platform; use meowse quick-chat");
    }
    pub fn doctor_lines() -> Vec<String> {
        vec!["desktop tray/hotkey/autostart: unsupported on this platform (honest degrade)".into()]
    }
}

// ================================================================ 測試
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hotkey_parse() {
        let hk = parse_hotkey("ctrl+alt+space").unwrap();
        assert!(hk.ctrl && hk.alt && !hk.shift && !hk.meta);
        assert_eq!(hk.vk, 0x20);
        assert_eq!(hk.keysym, 0x20);
        let hk = parse_hotkey("Super+Shift+M").unwrap();
        assert!(hk.meta && hk.shift);
        assert_eq!(hk.vk, b'M' as u32);
        assert_eq!(hk.keysym, b'm' as u32);
        assert_eq!(parse_hotkey("f9").unwrap().vk, 0x78);
        assert!(parse_hotkey("space").is_err()); // 無修飾鍵
        assert!(parse_hotkey("ctrl+alt").is_err()); // 無主鍵
        assert!(parse_hotkey("ctrl+a+b").is_err()); // 兩個主鍵
        assert!(parse_hotkey("ctrl+banana").is_err());
        assert!(parse_hotkey("").is_err());
    }

    #[test]
    fn autostart_paths_and_entry() {
        assert_eq!(
            autostart_command(Path::new("C:\\tools\\meowse.exe")),
            "\"C:\\tools\\meowse.exe\" --autostart"
        );
        let entry = desktop_entry_content(Path::new("/home/u/my apps/meowse"));
        assert!(entry.contains("Exec=\"/home/u/my apps/meowse\" --autostart"));
        assert!(entry.contains("X-GNOME-Autostart-enabled=true"));
        assert!(desktop_entry_enabled(&entry));
        assert!(!desktop_entry_enabled("[Desktop Entry]\nExec=/x --autostart\nHidden=true\n"));
        assert!(!desktop_entry_enabled("[Desktop Entry]\nExec=/x\nX-GNOME-Autostart-enabled=false\n"));
        assert!(!desktop_entry_enabled("[Desktop Entry]\nName=Meowse\n"));
        let p = linux_autostart_path();
        assert!(p.ends_with("autostart/meowse.desktop"), "{}", p.display());
    }

    #[test]
    fn notify_gate() {
        // 台北 10:00（offset 480）不在免打擾；23:30 在
        let day = util::ms_from_civil(2026, 12, 20, 10, 0, 480);
        let night = util::ms_from_civil(2026, 12, 20, 23, 30, 480);
        let q = "22:00-08:00";
        assert_eq!(notify_suppression(true, true, q, 480, day, NotifyKind::Schedule, false, true), None);
        assert!(notify_suppression(true, true, q, 480, night, NotifyKind::Schedule, false, true).is_some());
        // 核准繞過免打擾
        assert_eq!(notify_suppression(true, true, q, 480, night, NotifyKind::Approval, false, true), None);
        // 總開關擋全部（含核准）
        assert!(notify_suppression(false, true, q, 480, day, NotifyKind::Approval, false, true).is_some());
        assert!(notify_suppression(true, false, q, 480, day, NotifyKind::Approval, false, true).is_some());
        // 巡邏被暫停擋；排程不受暫停影響
        assert!(notify_suppression(true, true, q, 480, day, NotifyKind::Patrol, true, true).is_some());
        assert_eq!(notify_suppression(true, true, q, 480, day, NotifyKind::Schedule, true, true), None);
    }

    #[test]
    fn menu_and_tooltip() {
        let items = menu_items(false, 3, 1);
        assert_eq!(items.len(), 5);
        assert!(items[0].1.contains("unread 3"));
        assert!(items[0].1.contains("approvals 1"));
        assert_eq!(items[2].1, "Pause proactive");
        assert_eq!(menu_items(true, 0, 0)[2].1, "Resume proactive");
        assert!(items[3].2); // separator
    }

    #[test]
    fn settings_roundtrip() {
        let dir = std::env::temp_dir().join(format!("meowse-desktop-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let s = DesktopSettings { autostart: true, hotkey: "ctrl+shift+m".into(), ..Default::default() };
        save_settings(&dir, &s).unwrap();
        let back = load_settings(&dir);
        assert!(back.autostart);
        assert_eq!(back.hotkey, "ctrl+shift+m");
        assert!(back.tray_enabled);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn dbus_marshal_roundtrip() {
        use super::dbus::{marshal, unmarshal, Value};
        // Notify 簽名 susssasa{sv}i
        let args = vec![
            Value::Str("Meowse".into()),
            Value::U32(0),
            Value::Str(String::new()),
            Value::Str("標題".into()),
            Value::Str("內容 body".into()),
            Value::Array(vec![]),
            Value::Array(vec![Value::Struct(vec![
                Value::Str("urgency".into()),
                Value::Variant(Box::new(Value::Byte(2)), "y".into()),
            ])]),
            Value::I32(8000),
        ];
        let bytes = marshal(&args, "susssasa{sv}i").unwrap();
        assert_eq!(unmarshal(&bytes, "susssasa{sv}i").unwrap(), args);
        // dbusmenu layout (ia{sv}av) 巢狀 variant
        let layout = Value::Struct(vec![
            Value::I32(0),
            Value::Array(vec![]),
            Value::Array(vec![Value::Variant(
                Box::new(Value::Struct(vec![
                    Value::I32(1),
                    Value::Array(vec![Value::Struct(vec![
                        Value::Str("label".into()),
                        Value::Variant(Box::new(Value::Str("Open Meowse".into())), "s".into()),
                    ])]),
                    Value::Array(vec![]),
                ])),
                "(ia{sv}av)".into(),
            )]),
        ]);
        let bytes = marshal(&[Value::U32(3), layout.clone()], "u(ia{sv}av)").unwrap();
        assert_eq!(unmarshal(&bytes, "u(ia{sv}av)").unwrap(), vec![Value::U32(3), layout]);
        // ToolTip (sa(iiay)ss) 與 pixmap
        let tip = Value::Struct(vec![
            Value::Str(String::new()),
            Value::Array(vec![Value::Struct(vec![
                Value::I32(2), Value::I32(1),
                Value::Array(vec![Value::Byte(255), Value::Byte(1), Value::Byte(2), Value::Byte(3)]),
            ])]),
            Value::Str("Meowse".into()),
            Value::Str("unread 1".into()),
        ]);
        let bytes = marshal(std::slice::from_ref(&tip), "(sa(iiay)ss)").unwrap();
        assert_eq!(unmarshal(&bytes, "(sa(iiay)ss)").unwrap(), vec![tip]);
        // header fields a(yv)
        let fields = Value::Array(vec![
            Value::Struct(vec![Value::Byte(1), Value::Variant(
                Box::new(Value::ObjPath("/StatusNotifierItem".into())), "o".into())]),
            Value::Struct(vec![Value::Byte(8), Value::Variant(
                Box::new(Value::Sig("s".into())), "g".into())]),
        ]);
        let bytes = marshal(std::slice::from_ref(&fields), "a(yv)").unwrap();
        assert_eq!(unmarshal(&bytes, "a(yv)").unwrap(), vec![fields]);
        assert!(marshal(&[Value::Str("x".into())], "i").is_err());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn icon_pixmap_size() {
        let px = super::platform::icon_pixmap(22);
        assert_eq!(px.len(), 22 * 22 * 4);
        assert!(px.chunks(4).any(|p| p[0] == 255)); // 有不透明像素
    }
}
