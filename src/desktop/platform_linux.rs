// Phase3 拆分：自 src/desktop.rs 機械搬移（原 mod platform），行為不變。
use super::*;

use super::dbus::{Conn, Message, Value};
use std::time::Duration;

pub fn open_url(url: &str) -> Result<(), String> {
    effects::spawn_child(effects::command("xdg-open")
        .arg(url)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null()))
        .map(|_| ())
        .map_err(|e| format!("xdg-open 失敗：{}", e))
}

pub fn autostart_status() -> (bool, String) {
    let path = linux_autostart_path();
    match effects::read_string(&path) {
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
            effects::ensure_dir_all(parent).map_err(|e| e.to_string())?;
        }
        util::atomic_write(&path, desktop_entry_content(&exe_path()).as_bytes())
            .map_err(|e| e.to_string())?;
        Ok(format!("已寫入 {}", path.display()))
    } else {
        match effects::delete_file(&path) {
            Ok(()) => Ok(format!("已移除 {}", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                Ok("autostart 本來就不存在".into())
            }
            Err(e) => Err(e.to_string()),
        }
    }
}

pub(super) fn notify_native(title: &str, body: &str, urgent: bool) -> Result<String, String> {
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
    let status = effects::command_status(effects::command("notify-send")
        .args(["-a", "Meowse", "-u", if urgent { "critical" } else { "normal" }, title, body]))
        .map_err(|e| e.to_string())?;
    if status.success() {
        Ok("notify-send".into())
    } else {
        Err(format!("notify-send exit {:?}", status.code()))
    }
}

// ------------------------------------------------------------ SNI 系統匣

/// 22x22 ARGB 圖示（SNI IconPixmap: a(iiay)，每像素 A,R,G,B 網路序）
pub(super) fn icon_pixmap(size: i32) -> Vec<u8> {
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

pub(super) fn start_tray(hooks: Arc<TrayHooks>) {
    effects::spawn_thread(move || {
        if let Err(e) = tray_loop(&hooks) {
            let msg = format!("unavailable: {} (server keeps running; use the web UI)", e);
            effects::log!("[desktop] tray {}", msg);
            hooks.shared.set_tray_status(msg);
        }
    });
}

fn tray_loop(hooks: &Arc<TrayHooks>) -> Result<(), String> {
    let mut conn = Conn::connect()?;
    let bus_name = format!("org.kde.StatusNotifierItem-{}-1", effects::process_id());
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
                        let Value::Struct(f) = ev else { continue };
                        let (Some(Value::I32(id)), Some(Value::Str(kind))) =
                            (f.first(), f.get(1)) else { continue };
                        if kind == "clicked" {
                            menu_action(hooks, *id);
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
        effects::log!("[desktop] tray dispatch error: {}", e);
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

pub(super) fn start_hotkey(hooks: Arc<TrayHooks>, hotkey_raw: &str) {
    let hk = match parse_hotkey(hotkey_raw) {
        Ok(hk) => hk,
        Err(e) => {
            hooks.shared.set_hotkey_status(format!("disabled: {}", e));
            return;
        }
    };
    let session = session_type();
    if session == "wayland" && effects::env_var_os("MEOWSE_FORCE_X11_HOTKEY").is_none() {
        hooks.shared.set_hotkey_status(format!(
            "unsupported on Wayland (no standard global-hotkey API; XWayland grabs are not global). \
             Bind `{}` in your desktop environment's custom shortcuts to: meowse quick-chat --start",
            hotkey_raw));
        return;
    }
    if effects::env_var_os("DISPLAY").is_none() {
        hooks.shared.set_hotkey_status(
            "unavailable: no DISPLAY (headless). Use `meowse quick-chat` from a terminal/shortcut.");
        return;
    }
    effects::spawn_thread(move || {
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
                effects::log!("[desktop] quick-chat hotkey triggered");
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
                if effects::command_status(effects::command("notify-send").arg("--version")
                    .stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null())).map(|s| s.success()).unwrap_or(false) { "可用" } else { "不可用" }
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
