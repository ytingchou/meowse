//! Vault 自動解鎖 UX 回歸：首次解鎖後主動詢問、同意一次後更新/重開
//! 免重輸、停用/拒絕不再詢問、條目失效/後端錯誤白話降級不靜默。
//! 硬規則：不含任何 credentials 字面量，值一律執行期產生；
//! keychain 存/讀/清以注入假後端模擬，不碰真 OS keychain。
//! Windows DPAPI / Linux secret-tool 真機仍待實機驗證。

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use meowse::app::App;
use meowse::http::{Request, Response};
use meowse::util;
use meowse::v12::*;
use serde_json::{json, Value};

fn tmp_home(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("meowse-vault-au-{}-{}", tag, util::new_id("t")));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn runtime_value(tag: &str) -> String {
    util::new_id(tag)
}

fn state_file_text(home: &std::path::Path) -> String {
    std::fs::read_to_string(home.join(VAULT_AUTOUNLOCK_STATE_FILE)).unwrap_or_default()
}

#[test]
fn default_off_prompts_after_unlock_and_decline_sticks_across_restart() {
    let home = tmp_home("default");
    let phrase = runtime_value("phrase");
    vault_create(&home, &phrase).unwrap();
    // 預設關、未拒絕：已解鎖才該詢問（手上有主密碼可保存）
    let au = auto_unlock_status_json(&home, true);
    assert_eq!(au["enabled"], false);
    assert_eq!(au["declined"], false);
    assert_eq!(au["shouldPrompt"], au["available"], "後端可用才詢問：{au}");
    if au["available"] == false {
        let reason = au["unavailableReason"].as_str().unwrap_or("");
        assert!(reason.contains("下一步"), "不可用要白話給下一步：{reason}");
    }
    // 未解鎖不詢問（沒主密碼可保存，問了也啟用不了）
    assert_eq!(auto_unlock_status_json(&home, false)["shouldPrompt"], false);
    // 選「先不要」：記 declined，重開（重新讀狀態）不再詢問
    auto_unlock_decline(&home);
    let au = auto_unlock_status_json(&home, true);
    assert_eq!(au["declined"], true);
    assert_eq!(au["shouldPrompt"], false);
    assert!(load_auto_unlock_state(&home).declined);
    // 狀態檔永不含主密碼
    assert!(!state_file_text(&home).contains(&phrase));
    std::fs::remove_dir_all(&home).ok();
}

#[test]
fn enable_then_restart_auto_unlocks_and_disable_stops_it() {
    let home = tmp_home("enable");
    let phrase = runtime_value("phrase");
    let mut data = vault_create(&home, &phrase).unwrap();
    let entry_value = runtime_value("entry");
    data.upsert("svc", "generic", &entry_value, "ask").unwrap();
    vault_save(&home, &phrase, &data).unwrap();

    // 啟用：假後端收到主密碼（正式走 OS keychain/DPAPI，stdin 傳遞）
    let stored = RefCell::new(String::new());
    auto_unlock_enable_with(&home, &phrase, |_, pass| {
        *stored.borrow_mut() = pass.to_string();
        Ok("已保存".into())
    })
    .unwrap();
    assert_eq!(*stored.borrow(), phrase);
    let au = auto_unlock_status_json(&home, true);
    assert_eq!(au["enabled"], true);
    assert_eq!(au["shouldPrompt"], false);
    assert!(!state_file_text(&home).contains(&phrase), "狀態檔不得含主密碼");

    // 模擬更新後重開：同一 home、同一條目名稱，自動解鎖成功
    let saved = stored.borrow().clone();
    let (outcome, unlocked) = try_auto_unlock_with(&home, |_| Ok(Some(saved)));
    assert_eq!(outcome.code, "unlocked");
    let (_, opened) = unlocked.expect("重開應自動解鎖");
    assert_eq!(opened.get("svc").unwrap().value, entry_value);
    assert_eq!(opened.get("svc").unwrap().permission, "ask", "ask 核准不變");
    assert_eq!(auto_unlock_status_json(&home, true)["lastOutcome"], "unlocked");

    // 停用：清條目＋不再詢問；之後重開連後端都不讀（不跳鑰匙圈框）
    let cleared = RefCell::new(false);
    auto_unlock_disable_with(&home, |_| {
        *cleared.borrow_mut() = true;
        Ok("已清除".into())
    })
    .unwrap();
    assert!(*cleared.borrow());
    let au = auto_unlock_status_json(&home, true);
    assert_eq!(au["enabled"], false);
    assert_eq!(au["declined"], true);
    assert_eq!(au["shouldPrompt"], false);
    let (outcome, unlocked) = try_auto_unlock_with(&home, |_| {
        panic!("停用後不應再讀 keychain 後端")
    });
    assert_eq!(outcome.code, "not-enabled");
    assert!(unlocked.is_none());
    std::fs::remove_dir_all(&home).ok();
}

#[test]
fn stale_entry_and_backend_error_degrade_with_plain_reason() {
    let home = tmp_home("stale");
    let phrase = runtime_value("phrase");
    vault_create(&home, &phrase).unwrap();
    auto_unlock_enable_with(&home, &phrase, |_, _| Ok("已保存".into())).unwrap();

    // 條目失效（保存的是舊主密碼）：不靜默，原因＋修復下一步都記下來
    let stale = runtime_value("stale");
    let (outcome, unlocked) = try_auto_unlock_with(&home, |_| Ok(Some(stale.clone())));
    assert_eq!(outcome.code, "stale-entry");
    assert!(unlocked.is_none());
    assert!(outcome.reason.contains("重新啟用自動解鎖"), "{}", outcome.reason);
    let au = auto_unlock_status_json(&home, false);
    assert_eq!(au["enabled"], true, "失效不自動停用，等使用者修復");
    assert_eq!(au["needsRepair"], true);
    assert_eq!(au["lastOutcome"], "stale-entry");
    assert!(!au.to_string().contains(&phrase) && !au.to_string().contains(&stale));
    // 手動解鎖仍可（降級不鎖死）
    assert!(vault_unlock(&home, &phrase).is_ok());

    // 後端錯誤（鑰匙圈鎖定/DPAPI 解密失敗）：同樣記錄原因
    let (outcome, _) = try_auto_unlock_with(&home, |_| {
        Err("讀取 OS keychain 失敗。下一步：先解鎖桌面鑰匙圈再重開。".into())
    });
    assert_eq!(outcome.code, "backend-error");
    assert!(outcome.reason.contains("下一步"));
    assert_eq!(auto_unlock_status_json(&home, false)["needsRepair"], true);

    // 條目不見了（被清除/換裝置）
    let (outcome, _) = try_auto_unlock_with(&home, |_| Ok(None));
    assert_eq!(outcome.code, "no-entry");
    assert!(outcome.reason.contains("重新啟用自動解鎖"), "{}", outcome.reason);
    std::fs::remove_dir_all(&home).ok();
}

#[test]
fn legacy_enabled_entry_without_state_file_still_auto_unlocks() {
    // 條目名稱/檔名跨版本固定，更新不失效（改名=舊條目讀不到）
    assert_eq!(VAULT_DPAPI_FILE, "vault-key.dpapi");
    assert_eq!(KEYCHAIN_ATTR_APPLICATION, "meowse");
    assert_eq!(KEYCHAIN_ATTR_KIND, "vault-passphrase");

    // 舊版已啟用、無狀態檔：升級後第一次重開照樣自動解鎖並補記狀態
    let home = tmp_home("legacy");
    let phrase = runtime_value("phrase");
    vault_create(&home, &phrase).unwrap();
    assert!(!home.join(VAULT_AUTOUNLOCK_STATE_FILE).exists());
    let saved = phrase.clone();
    let (outcome, unlocked) = try_auto_unlock_with(&home, |_| Ok(Some(saved)));
    assert_eq!(outcome.code, "unlocked");
    assert!(unlocked.is_some());
    assert!(load_auto_unlock_state(&home).enabled, "應補記 enabled");
    std::fs::remove_dir_all(&home).ok();

    // 從未啟用、無狀態檔、無條目：不報錯、不建狀態檔，
    // 等手動解鎖後 UI 詢問（shouldPrompt 路徑）
    let home = tmp_home("never");
    let phrase = runtime_value("phrase");
    vault_create(&home, &phrase).unwrap();
    let (outcome, unlocked) = try_auto_unlock_with(&home, |_| Ok(None));
    assert_eq!(outcome.code, "not-enabled");
    assert!(unlocked.is_none());
    assert!(!home.join(VAULT_AUTOUNLOCK_STATE_FILE).exists());
    std::fs::remove_dir_all(&home).ok();
}

#[test]
fn change_passphrase_refreshes_saved_entry() {
    let home = tmp_home("refresh");
    let old_phrase = runtime_value("phrase");
    let new_phrase = runtime_value("phrase");
    let data = vault_create(&home, &old_phrase).unwrap();

    // 未啟用：不刷新、後端不被呼叫
    let none = auto_unlock_refresh_with(&home, &new_phrase, |_, _| {
        panic!("未啟用不應寫 keychain")
    });
    assert!(none.is_none());

    // 已啟用：改主密碼後保存條目同步更新，重開用新密碼自動解鎖
    auto_unlock_enable_with(&home, &old_phrase, |_, _| Ok("已保存".into())).unwrap();
    vault_save(&home, &new_phrase, &data).unwrap();
    let stored = RefCell::new(String::new());
    let refreshed = auto_unlock_refresh_with(&home, &new_phrase, |_, pass| {
        *stored.borrow_mut() = pass.to_string();
        Ok("已更新".into())
    });
    assert!(matches!(refreshed, Some(Ok(_))));
    assert_eq!(*stored.borrow(), new_phrase);
    let saved = stored.borrow().clone();
    let (outcome, unlocked) = try_auto_unlock_with(&home, |_| Ok(Some(saved)));
    assert_eq!(outcome.code, "unlocked", "改密碼後重開不應失效");
    assert!(unlocked.is_some());

    // 刷新失敗：誠實回 Err 並記原因（needsRepair），不假裝成功
    let failed = auto_unlock_refresh_with(&home, &new_phrase, |_, _| {
        Err("存入 OS keychain 失敗。下一步：解鎖鑰匙圈後再試。".into())
    });
    assert!(matches!(failed, Some(Err(_))));
    assert_eq!(auto_unlock_status_json(&home, true)["needsRepair"], true);
    std::fs::remove_dir_all(&home).ok();
}

fn req(method: &str, path: &str, auth: &str, body: Value) -> Request {
    let mut headers = HashMap::new();
    headers.insert(["x-meowse", "token"].join("-"), auth.to_string());
    Request {
        method: method.into(),
        path: path.into(),
        http_version: "HTTP/1.1".into(),
        query: HashMap::new(),
        headers,
        body: body.to_string().into_bytes(),
        peer: "127.0.0.1".into(),
    }
}

fn resp_parts(resp: Response) -> (u16, Value) {
    match resp {
        Response::Bytes { status, body, .. } => {
            (status, serde_json::from_slice(&body).unwrap_or(json!({})))
        }
        Response::Sse(_) => (0, json!({})),
    }
}

#[test]
fn api_create_returns_prompt_state_decline_and_lock_status() {
    let home = tmp_home("api");
    let auth = runtime_value("auth");
    let app = Arc::new(App::new(home.clone(), auth.clone(), true));
    let phrase = runtime_value("phrase");

    // 建立成功回應帶 autoUnlock，UI 據此主動詢問
    let (st, v) = resp_parts(app.handle(req(
        "POST",
        "/api/v12/vault/create",
        &auth,
        json!({ "passphrase": phrase }),
    )));
    assert_eq!(st, 200, "{v}");
    assert_eq!(v["autoUnlock"]["enabled"], false);
    assert_eq!(v["autoUnlock"]["shouldPrompt"], v["autoUnlock"]["available"]);
    assert!(!v.to_string().contains(&phrase), "回應不得回傳主密碼");

    // 後端不可用時啟用要白話失敗（不默默）；可用時不碰真 keychain，跳過
    if v["autoUnlock"]["available"] == false {
        let (st, v) = resp_parts(app.handle(req(
            "POST",
            "/api/v12/vault/keychain",
            &auth,
            json!({ "enable": true }),
        )));
        assert_ne!(st, 200, "{v}");
        assert!(v.to_string().contains("下一步"), "失敗要給下一步：{v}");
        assert_eq!(auto_unlock_status_json(&home, true)["enabled"], false);
    }

    // 選「先不要」後狀態持久化，之後解鎖不再詢問
    let (st, v) = resp_parts(app.handle(req(
        "POST",
        "/api/v12/vault/keychain",
        &auth,
        json!({ "decline": true }),
    )));
    assert_eq!(st, 200, "{v}");
    assert_eq!(v["autoUnlock"]["declined"], true);
    let (st, _) = resp_parts(app.handle(req("POST", "/api/v12/vault/lock", &auth, json!({}))));
    assert_eq!(st, 200);
    // 鎖定狀態下啟用被擋並白話說明；狀態查詢仍看得到 autoUnlock
    let (st, v) = resp_parts(app.handle(req(
        "POST",
        "/api/v12/vault/keychain",
        &auth,
        json!({ "enable": true }),
    )));
    assert_ne!(st, 200, "{v}");
    let (st, v) = resp_parts(app.handle(req("GET", "/api/v12/vault", &auth, json!({}))));
    assert_eq!(st, 200, "{v}");
    assert_eq!(v["unlocked"], false);
    assert_eq!(v["autoUnlock"]["declined"], true);
    assert_eq!(v["autoUnlock"]["shouldPrompt"], false);
    drop(app);
    std::fs::remove_dir_all(&home).ok();
}

#[test]
fn ui_prompts_after_unlock_and_shows_status_with_disable() {
    let js = std::fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets/js/13-settings-data.js"),
    )
    .unwrap();
    for needle in [
        "maybePromptVaultAutoUnlock(r.autoUnlock)",
        "記住這台裝置，之後自動解鎖？",
        "vaultAutoUnlockHtml(d)",
        "vaultKeychainEnable",
        "vaultKeychainDisable",
        "停用自動解鎖",
        "重新啟用自動解鎖（修復）",
        "{decline:true}",
        "needsRepair",
        "unavailableReason",
    ] {
        assert!(js.contains(needle), "UI 缺自動解鎖接線：{needle}");
    }
    // 舊版只有啟用鈕、無狀態/停用/詢問的接線不可回歸
    assert!(!js.contains("id=\"vaultKeychain\""), "舊啟用鈕應已取代");
}
