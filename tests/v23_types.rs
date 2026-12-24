//! v0.23 層1 型別強化：BindAddr / Port 非法狀態寫不出來。
//! 硬規則：本檔不含任何 credentials 形狀字面量（也不需要）。
use std::str::FromStr;

use meowse::http::{normalize_bind_addr, resolve_bind_addr, BindAddr, Port};

#[test]
fn bind_addr_only_two_legal_states() {
    assert_eq!(BindAddr::parse("0.0.0.0"), Some(BindAddr::AllInterfaces));
    assert_eq!(BindAddr::parse("127.0.0.1"), Some(BindAddr::Loopback));
    assert_eq!(BindAddr::parse(" localhost "), Some(BindAddr::Loopback));
    assert_eq!(BindAddr::parse("LOCALHOST"), Some(BindAddr::Loopback));
    // 非法狀態：特定網卡 IP、IPv6、主機名、空字串、帶埠一律進不來
    for bad in ["192.168.1.10", "::1", "[::]", "example.com", "", "0.0.0.0:8080", "127.0.0.2"] {
        assert_eq!(BindAddr::parse(bad), None, "應拒絕: {bad}");
        assert!(BindAddr::from_str(bad).is_err(), "FromStr 應拒絕: {bad}");
    }
}

#[test]
fn bind_addr_roundtrip_and_lan_flag() {
    for a in [BindAddr::AllInterfaces, BindAddr::Loopback] {
        assert_eq!(BindAddr::parse(a.as_str()), Some(a));
        assert_eq!(a.to_string(), a.as_str());
    }
    assert!(BindAddr::AllInterfaces.is_lan_reachable());
    assert!(!BindAddr::Loopback.is_lan_reachable());
}

#[test]
fn legacy_string_api_unchanged() {
    // 既有呼叫端行為不變（normalize/resolve 內部改走 BindAddr）
    assert_eq!(normalize_bind_addr("localhost").as_deref(), Some("127.0.0.1"));
    assert_eq!(normalize_bind_addr("10.0.0.5"), None);
    assert_eq!(
        resolve_bind_addr(Some("127.0.0.1"), None, "0.0.0.0").unwrap().0,
        "127.0.0.1"
    );
    assert!(resolve_bind_addr(Some("10.0.0.5"), None, "0.0.0.0").is_err());
    assert_eq!(resolve_bind_addr(None, None, "").unwrap().0, "0.0.0.0");
}

#[test]
fn port_rejects_zero_and_out_of_range() {
    assert_eq!(Port::new(0), None);
    assert_eq!(Port::parse("0"), None);
    assert_eq!(Port::parse("65536"), None);
    assert_eq!(Port::parse("-1"), None);
    assert_eq!(Port::parse("abc"), None);
    assert_eq!(Port::parse(" 8080 ").map(|p| p.get()), Some(8080));
    assert_eq!(Port::new(65535).map(|p| p.to_string()).as_deref(), Some("65535"));
}
