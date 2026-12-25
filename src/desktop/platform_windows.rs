// Phase3 拆分：自 src/desktop.rs 機械搬移（原 mod platform），行為不變。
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

pub(super) fn notify_native(title: &str, body: &str, urgent: bool) -> Result<String, String> {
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
    effects::spawn_thread(move || {
        if let Some(hwnd) = create_hidden_window() {
            let mut data = tray_data(hwnd);
            data.flags = NIF_ICON | NIF_TIP;
            data.icon = unsafe { LoadIconW(std::ptr::null_mut(), 32512usize as *const u16) };
            fill_wide(&mut data.tip, "Meowse");
            unsafe {
                Shell_NotifyIconW(NIM_ADD, &mut data);
                show_balloon(hwnd, &title, &body, urgent);
                effects::pause(std::time::Duration::from_secs(8));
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

pub(super) fn start_tray(hooks: Arc<TrayHooks>) {
    let _ = HOOKS.set(hooks.clone());
    effects::spawn_thread(move || {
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

pub(super) fn start_hotkey(_hooks: Arc<TrayHooks>, _hotkey_raw: &str) {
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
