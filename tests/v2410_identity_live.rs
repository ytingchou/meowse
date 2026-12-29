//! 改名/個性/頭像即時生效：不用手動重新整理頁面、不用重啟。
//! 根因回歸守衛：
//! - 後端改身分（/api/identity、/api/config、avatar、範本/同步匯入）
//!   必須 SSE 推播 identity 事件，其他分頁/裝置即時更新；
//! - session 簽名必須含名字/emoji/個性，進行中對話下一則訊息
//!   自動以新 system prompt 重啟 session（上下文重放、不中斷對話）；
//! - 前端 applyIdentity 一次更新標題/側欄/歡迎語/頭像/設定欄位，
//!   設定頁有直接改名欄位（不再只能靠對話預填）。
//! 驗證方式（誠實標示）：真 App API + 真 SSE 訂閱收事件；前端純接線
//! 以原始碼守衛 + node 抽出 applyIdentity 真跑（無 node 跳過並明示）；
//! 真瀏覽器目視仍待實機驗證。
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use meowse::app::App;
use meowse::http::{Request, Response, SseReceiver};
use meowse::util;
use serde_json::{json, Value};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}
fn read(rel: &str) -> String {
    std::fs::read_to_string(root().join(rel)).unwrap_or_else(|e| panic!("讀不到 {rel}：{e}"))
}
fn tmp_home(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("meowse-v2410-{}-{}", tag, util::new_id("t")));
    std::fs::create_dir_all(&dir).unwrap();
    dir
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
fn resp_json(resp: Response) -> Value {
    match resp {
        Response::Bytes { body, .. } => serde_json::from_slice(&body).unwrap_or(json!({})),
        Response::Sse(_) => json!({}),
    }
}
fn subscribe(app: &Arc<App>, auth: &str) -> SseReceiver {
    match app.handle(req("GET", "/api/events", auth, json!({}))) {
        Response::Sse(rx) => {
            // 排掉連上先推的 status 事件
            while rx.recv_timeout(Duration::from_millis(50)).is_ok() {}
            rx
        }
        _ => panic!("/api/events 應回 SSE"),
    }
}
/// 等到指定 type 的事件（略過 status 等其他事件），逾時 panic。
fn wait_event(rx: &SseReceiver, want: &str) -> Value {
    for _ in 0..20 {
        let s = rx
            .recv_timeout(Duration::from_secs(2))
            .unwrap_or_else(|_| panic!("等不到 SSE {want} 事件（改名沒有推播，前端只能重整）"));
        let v: Value = serde_json::from_str(&s).unwrap_or(json!({}));
        if v["type"] == want {
            return v;
        }
    }
    panic!("SSE 事件裡沒有 {want}");
}

#[test]
fn v2410_rename_broadcasts_identity_event() {
    let home = tmp_home("rename");
    let auth = util::new_id("auth");
    let app = Arc::new(App::new(home.clone(), auth.clone(), true));
    let rx = subscribe(&app, &auth);
    let r = resp_json(app.handle(req(
        "PUT",
        "/api/identity",
        &auth,
        json!({"assistantName": "歐喵", "assistantEmoji": "😺",
               "personality": "溫暖直接", "avatar": {"color": "pink"}}),
    )));
    assert_eq!(r["assistantName"], "歐喵");
    let ev = wait_event(&rx, "identity");
    assert_eq!(ev["identity"]["assistantName"], "歐喵", "推播要帶新名字");
    assert_eq!(ev["identity"]["personality"], "溫暖直接", "推播要帶新個性");
    assert_eq!(ev["identity"]["avatar"]["color"], "pink", "推播要帶新頭像");
    // 查詢立即是新值（後端無快取失效問題）
    let id = resp_json(app.handle(req("GET", "/api/identity", &auth, json!({}))));
    assert_eq!(id["assistantName"], "歐喵");
    // IDENTITY.md 同步新名字，system prompt 兩處不互相矛盾
    let md = std::fs::read_to_string(home.join("IDENTITY.md")).unwrap_or_default();
    assert!(md.contains("歐喵"), "IDENTITY.md 應同步新名字：{md}");
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn v2410_config_and_avatar_paths_also_broadcast() {
    let home = tmp_home("paths");
    let auth = util::new_id("auth");
    let app = Arc::new(App::new(home.clone(), auth.clone(), true));
    let rx = subscribe(&app, &auth);
    // /api/config 帶身分欄位（onboarding 走同一路徑）
    resp_json(app.handle(req(
        "PUT",
        "/api/config",
        &auth,
        json!({"assistantName": "小橘", "personality": "活潑"}),
    )));
    let ev = wait_event(&rx, "identity");
    assert_eq!(ev["identity"]["assistantName"], "小橘");
    // avatar 套用也要推完整 identity（不只 header，設定/狀態/對話頭像一起換）
    resp_json(app.handle(req(
        "POST",
        "/api/avatar/apply",
        &auth,
        json!({"avatar": {"color": "mint", "accessory": "bow"}}),
    )));
    let ev = wait_event(&rx, "identity");
    assert_eq!(ev["identity"]["avatar"]["color"], "mint");
    assert_eq!(ev["identity"]["assistantName"], "小橘");
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn v2410_bot_import_persona_without_schedules() {
    // 範本包沒有 schedules 陣列時，人設也要套用並推播（舊版被 schedules 擋住）
    let home = tmp_home("bot");
    let auth = util::new_id("auth");
    let app = Arc::new(App::new(home.clone(), auth.clone(), true));
    let rx = subscribe(&app, &auth);
    let pkg = json!({"kind": "meowse-bot", "version": 1,
        "persona": {"name": "晨編喵", "emoji": "📰", "personality": "先給結論",
                    "avatar": {"color": "blue"}}});
    let r = resp_json(app.handle(req(
        "POST",
        "/api/v20/bot/import",
        &auth,
        json!({"package": pkg, "applyPersona": true}),
    )));
    assert_eq!(r["ok"], true, "匯入應成功：{r}");
    let id = resp_json(app.handle(req("GET", "/api/identity", &auth, json!({}))));
    assert_eq!(id["assistantName"], "晨編喵", "無 schedules 也要套用人設");
    let ev = wait_event(&rx, "identity");
    assert_eq!(ev["identity"]["assistantName"], "晨編喵");
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn v2410_session_signature_includes_identity() {
    // 進行中對話免重啟的關鍵：簽名含身分，下一則訊息自動刷新 session
    let messages = read("src/app/chat/messages.rs");
    let sig = messages
        .split("fn session_signature")
        .nth(1)
        .expect("應有 session_signature");
    for needle in ["assistant_name", "assistant_emoji", "personality", "local_approval"] {
        assert!(sig.contains(needle), "session 簽名缺 {needle}（改了不會刷新 session）");
    }
    // 刷新走既有機制：非執行中才殺舊 session、上下文重放保留對話
    let session = read("src/app/chat/session.rs");
    assert!(session.contains("refresh_session_if_memory_changed"));
    assert!(session.contains("context_replay_block"));
}

#[test]
fn v2410_frontend_apply_identity_node() {
    let src = read("assets/js/02-ui.js");
    let section = src
        .split("/*identity-live-start*/")
        .nth(1)
        .and_then(|s| s.split("/*identity-live-end*/").next())
        .expect("02-ui.js 應有 identity-live 區段（可抽出真跑）");
    let harness = format!(
        r##"{section}
const assert=(c,m)=>{{if(!c)throw new Error(m)}};
// fake DOM：記錄每個選擇器被寫入的內容
const els={{}};
function mkEl(){{return {{textContent:"",placeholder:"",dataset:{{}},inner:""}}}}
globalThis.state={{identity:{{assistantName:"喵斯",assistantEmoji:"🐱",theme:"light",avatar:{{color:"orange"}}}},
  config:{{language:"zh-TW",theme:"light"}}}};
globalThis.$=s=>els[s]||(els[s]=mkEl());
globalThis.$$=s=>els["all:"+s]||(els["all:"+s]=[mkEl(),mkEl()]);
globalThis.setHtml=(el,h)=>{{el.inner=h}};
globalThis.setTitle=t=>{{els.title=t}};
globalThis.renderHeaderAvatar=()=>{{els.header=(state.identity.avatar||{{}}).color}};
globalThis.avatarSpec=()=>state.identity.avatar||{{}};
globalThis.avatarSvg=s=>"svg:"+s.color+":"+(s.accessory||"none");
globalThis.esc=s=>String(s);
globalThis.activeEl=()=>null;
globalThis.applyTheme=()=>{{els.theme=state.config.theme}};
applyIdentity({{assistantName:"歐喵",assistantEmoji:"😺",personality:"溫暖",
  theme:"dark",avatar:{{color:"pink",accessory:"bow"}}}});
assert(state.identity.assistantName==="歐喵","state 名字更新");
assert(els["#assistantName"].textContent==="歐喵","側欄/標題名字即時更新");
assert(els["all:[data-identity-name]"].every(e=>e.textContent==="歐喵"),"所有名字位置一起更新");
assert(els.title.includes("歐喵"),"分頁標題更新："+els.title);
assert(els["#input"].placeholder.includes("歐喵"),"輸入框提示更新");
assert(els.header==="pink","header 頭像更新");
assert(els["all:[data-avatar-live]"].every(e=>e.inner.includes("pink")&&e.inner.includes("bow")),
  "對話/設定/狀態頭像一起更新");
assert(state.config.assistantName==="歐喵"&&state.config.personality==="溫暖","config 鏡像同步");
assert(els.theme==="dark","主題即時套用");
console.log("identity-live ok");
"##
    );
    let dir = tmp_home("node");
    let file = dir.join("harness.js");
    std::fs::write(&file, harness).unwrap();
    match std::process::Command::new("node").arg(&file).output() {
        Ok(out) => assert!(
            out.status.success(),
            "node 真跑 applyIdentity 失敗：{}",
            String::from_utf8_lossy(&out.stderr)
        ),
        Err(_) => eprintln!("無 node，跳過 applyIdentity 真跑（接線守衛仍驗）"),
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn v2410_frontend_wiring_guards() {
    let ui = read("assets/js/02-ui.js");
    let composer = read("assets/js/05-composer.js");
    let settings = read("assets/js/11-settings-general.js");
    let status = read("assets/js/09-status.js");
    let chat = read("assets/js/04-chat.js");
    let data = read("assets/js/08-data.js");
    // SSE 接 identity / config 事件（config 是設定同步匯入推的，舊版沒人接）
    assert!(composer.contains("case \"identity\""), "SSE 應接 identity 事件");
    assert!(composer.contains("applyIdentity(d.identity)"), "identity 事件要即時套用");
    assert!(composer.contains("case \"config\""), "SSE 應接 config 事件");
    assert!(composer.contains("case \"avatar\""), "avatar 事件保留相容");
    // 所有顯示名字/頭像的位置都標記，applyIdentity 一次全更新
    assert!(ui.contains("data-avatar-live"), "avatarHtml 應標 live 頭像");
    for (name, src) in [("04-chat", &chat), ("08-data", &data), ("09-status", &status),
                        ("11-settings", &settings)] {
        assert!(src.contains("data-identity-name"), "{name} 名字位置應標 data-identity-name");
    }
    // 設定頁直接改名/個性欄位（不再只能靠對話預填、改完還要重整）
    for needle in ["cfgAssistantName", "cfgPersonality", "cfgAssistantEmoji",
                   "不用重新整理", "applyIdentity"] {
        assert!(settings.contains(needle), "設定頁缺即時改名接線：{needle}");
    }
    // 狀態面板「改名字」直接改，不再丟回對話輸入框
    assert!(!status.contains("把你的名字改成"), "改名字不應再預填對話");
    assert!(status.contains("promptDialog"), "改名字應直接跳輸入框");
    assert!(status.contains("applyIdentity"), "改完即時套用");
}
