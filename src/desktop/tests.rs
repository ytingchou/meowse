// Phase3 拆分：自 src/desktop.rs 機械搬移（原 mod tests），行為不變。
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
    let dir = effects::temp_dir().join(format!("meowse-desktop-test-{}", effects::process_id()));
    let _ = effects::delete_dir_all(&dir);
    effects::ensure_dir_all(&dir).unwrap();
    let s = DesktopSettings { autostart: true, hotkey: "ctrl+shift+m".into(), ..Default::default() };
    save_settings(&dir, &s).unwrap();
    let back = load_settings(&dir);
    assert!(back.autostart);
    assert_eq!(back.hotkey, "ctrl+shift+m");
    assert!(back.tray_enabled);
    let _ = effects::delete_dir_all(&dir);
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
