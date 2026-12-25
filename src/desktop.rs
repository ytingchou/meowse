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

use crate::util::LockExt;

use crate::effects;

mod core;
pub use self::core::*;

#[cfg(target_os = "linux")]
mod dbus;

#[cfg(target_os = "linux")]
#[path = "desktop/platform_linux.rs"]
mod platform;

#[cfg(windows)]
#[path = "desktop/platform_windows.rs"]
mod platform;

#[cfg(not(any(target_os = "linux", windows)))]
#[path = "desktop/platform_other.rs"]
mod platform;

#[cfg(test)]
mod tests;
