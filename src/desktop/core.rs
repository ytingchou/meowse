// Phase3 拆分：自 src/desktop.rs 機械搬移，行為不變。
#[allow(unused_imports)]
use super::*;


// ---------------------------------------------------------------- 設定

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase", default)]
pub struct DesktopSettings {
    pub(crate) autostart: bool,
    pub(crate) tray_enabled: bool,
    pub(crate) native_notifications: bool,
    pub(crate) hotkey: String,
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


fn settings_path(home: &Path) -> PathBuf {
    home.join("desktop.json")
}


pub fn load_settings(home: &Path) -> DesktopSettings {
    effects::read_string(settings_path(home))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}


pub(crate) fn save_settings(home: &Path, s: &DesktopSettings) -> Result<(), String> {
    let _ = effects::ensure_dir_all(home);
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
        *self.tray_status.lock_recover() = s.into();
        self.write_status_file();
    }
    pub fn set_hotkey_status(&self, s: impl Into<String>) {
        *self.hotkey_status.lock_recover() = s.into();
        self.write_status_file();
    }
    /// v0.14 狀態列文字更新（匣 tooltip 與 desktop-status.json 同步）
    pub(crate) fn set_status_line(&self, s: impl Into<String>) {
        let s = s.into();
        let mut cur = self.status_line.lock_recover();
        if *cur == s {
            return;
        }
        *cur = s;
        drop(cur);
        self.write_status_file();
    }
    #[allow(dead_code)] // Phase3 窄化後顯露：保留供平台/未來呼叫，行為不變
    pub(super) fn status_line(&self) -> String {
        self.status_line.lock_recover().clone()
    }
    /// desktop-status.json：UI/doctor 讀取降級狀態（無匣/無 watcher/Wayland 等誠實標示）
    pub(crate) fn write_status_file(&self) {
        let doc = serde_json::json!({
            "tray": self.tray_status.lock_recover().clone(),
            "hotkey": self.hotkey_status.lock_recover().clone(),
            "unread": self.unread.load(Ordering::SeqCst),
            "pendingApprovals": self.pending.load(Ordering::SeqCst),
            "statusLine": self.status_line.lock_recover().clone(),
            "proactivePaused": self.paused.load(Ordering::SeqCst),
            "platform": std::env::consts::OS,
            "sessionType": session_type(),
            "updatedAt": util::now_ms(),
        });
        let _ = effects::ensure_dir_all(&self.home);
        let _ = util::atomic_write(
            &self.home.join("desktop-status.json"),
            doc.to_string().as_bytes(),
        );
    }
    pub(super) fn tooltip(&self) -> String {
        let line = self.status_line.lock_recover().clone();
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
    pub(super) fn open_ui(&self, quick: bool) {
        let url = if quick {
            format!("{}#quick-chat", self.shared.url)
        } else {
            self.shared.url.clone()
        };
        let _ = open_url(&url);
    }
    fn toggle_pause(&self) {
        let next = !self.shared.paused.load(Ordering::SeqCst);
        self.shared.paused.store(next, Ordering::SeqCst);
        let mut s = load_settings(&self.shared.home);
        s.proactive_paused = next;
        let _ = save_settings(&self.shared.home, &s);
        self.shared.write_status_file();
        (self.on_pause)(next);
    }
    fn quit(&self) {
        let _ = effects::delete_file(self.shared.home.join("runtime.json"));
        (self.on_quit)();
    }
}


/// 匣選單（雙平台共用，ASCII 標籤）：(id, label, is_separator)
pub(super) fn menu_items(paused: bool, unread: usize, pending: usize) -> Vec<(i32, String, bool)> {
    vec![
        (1, format!("Open Meowse (unread {}, approvals {})", unread, pending), false),
        (2, "Quick chat".into(), false),
        (3, if paused { "Resume proactive".into() } else { "Pause proactive".into() }, false),
        (4, String::new(), true),
        (5, "Quit Meowse".into(), false),
    ]
}


pub(super) fn menu_action(hooks: &TrayHooks, id: i32) {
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
    pub(crate) ctrl: bool,
    pub(crate) alt: bool,
    pub(crate) shift: bool,
    /// Windows 鍵 / Super
    pub(crate) meta: bool,
    pub(crate) key: String,
    /// Windows virtual-key code
    pub(crate) vk: u32,
    /// X11 keysym
    pub(crate) keysym: u32,
}


pub(crate) fn parse_hotkey(raw: &str) -> Result<Hotkey, String> {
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
    effects::current_exe().unwrap_or_else(|_| PathBuf::from("meowse"))
}


/// Windows HKCU Run 值 / 通用命令列（引號包路徑，--autostart 隱含 --no-open）
#[allow(dead_code)] // Phase3 窄化後顯露：保留供平台/未來呼叫，行為不變
pub(super) fn autostart_command(exe: &Path) -> String {
    format!("\"{}\" --autostart", exe.display())
}


/// Linux XDG autostart .desktop 內容（ASCII；Exec 依 Desktop Entry 規格跳脫）
#[allow(dead_code)] // Phase3 窄化後顯露：保留供平台/未來呼叫，行為不變
pub(super) fn desktop_entry_content(exe: &Path) -> String {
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


#[allow(dead_code)] // Phase3 窄化後顯露：保留供平台/未來呼叫，行為不變
pub(super) fn linux_autostart_path() -> PathBuf {
    let base = effects::env_var("XDG_CONFIG_HOME")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| util::user_home().join(".config"));
    base.join("autostart").join("meowse.desktop")
}


/// 解析 .desktop 是否啟用（Hidden=true 或 X-GNOME-Autostart-enabled=false 視為停用）
#[allow(dead_code)] // Phase3 窄化後顯露：保留供平台/未來呼叫，行為不變
pub(super) fn desktop_entry_enabled(content: &str) -> bool {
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
    let _ = effects::ensure_dir_all(home);
    let doc = serde_json::json!({
        "url": url, "port": port, "pid": effects::process_id(), "startedAt": util::now_ms(),
    });
    let path = home.join("runtime.json");
    let _ = util::atomic_write(&path, doc.to_string().as_bytes());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = effects::set_file_permissions(&path, std::fs::Permissions::from_mode(0o600));
    }
}


pub fn read_runtime(home: &Path) -> Option<serde_json::Value> {
    effects::read_string(home.join("runtime.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
}


fn server_alive(port: u16) -> bool {
    use std::net::ToSocketAddrs;
    let addr = ("127.0.0.1", port).to_socket_addrs().ok().and_then(|mut a| a.next());
    match addr {
        Some(a) => effects::tcp_connect_timeout(&a, std::time::Duration::from_millis(600)).is_ok(),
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
    let mut cmd = effects::command(&exe);
    cmd.arg("--no-open")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    effects::spawn_child(&mut cmd).map_err(|e| format!("拉起 server 失敗：{}", e))?;
    for _ in 0..50 {
        effects::pause(std::time::Duration::from_millis(200));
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


pub(crate) fn session_type() -> String {
    if cfg!(windows) {
        return "windows".into();
    }
    if let Ok(t) = effects::env_var("XDG_SESSION_TYPE") {
        if !t.trim().is_empty() {
            return t;
        }
    }
    if effects::env_var_os("WAYLAND_DISPLAY").is_some() {
        "wayland".into()
    } else if effects::env_var_os("DISPLAY").is_some() {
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
    if let Some(st) = effects::read_string(home.join("desktop-status.json"))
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
