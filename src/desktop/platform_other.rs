// Phase3 拆分：自 src/desktop.rs 機械搬移（原 mod platform），行為不變。
use super::*;

pub fn open_url(url: &str) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        return effects::spawn_child(effects::command("open").arg(url))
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
pub(super) fn notify_native(_t: &str, _b: &str, _u: bool) -> Result<String, String> {
    Err("native notifications unsupported on this platform".into())
}
pub(super) fn start_tray(hooks: Arc<TrayHooks>) {
    hooks.shared.set_tray_status("unavailable: tray unsupported on this platform");
}
pub(super) fn start_hotkey(hooks: Arc<TrayHooks>, _h: &str) {
    hooks.shared.set_hotkey_status(
        "unavailable: global hotkey unsupported on this platform; use meowse quick-chat");
}
pub fn doctor_lines() -> Vec<String> {
    vec!["desktop tray/hotkey/autostart: unsupported on this platform (honest degrade)".into()]
}
