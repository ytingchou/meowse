//! v0.24.7 長對話捲動 UX：回到底部浮動按鈕、送出/串流自動跟隨、
//! 使用者上捲暫停跟隨、新訊息提示、可關閉的自動跟隨開關。
//! 驗證方式（誠實標示）：
//! - 純邏輯狀態機 makeScrollFollow 自 assets/js/04-chat.js 標記區段抽出，
//!   用 node 真跑情境（無 node 時跳過並明示，同 v09/v244 先例）；
//! - DOM 接線（wheel/touch/鍵盤/捲軸、按鈕位置、送出路徑）以原始碼
//!   守衛斷言，真瀏覽器手感仍待實機目視驗證；
//! - 設定開關走真 App API 驗證預設開、關閉與重開持久化。
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use meowse::app::App;
use meowse::http::{Request, Response};
use meowse::util;
use serde_json::{json, Value};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}
fn read(rel: &str) -> String {
    std::fs::read_to_string(root().join(rel)).unwrap_or_else(|e| panic!("讀不到 {rel}：{e}"))
}

#[test]
fn v247_scroll_follow_state_machine_node() {
    let src = read("assets/js/04-chat.js");
    let machine = src
        .split("/*scroll-follow-start*/")
        .nth(1)
        .and_then(|s| s.split("/*scroll-follow-end*/").next())
        .expect("04-chat.js 應有 scroll-follow 純邏輯區段（可抽出真跑）");
    // 情境驅動：fake 環境記錄 toBottom 呼叫與 paint 檢視，不碰真 DOM。
    let harness = format!(
        r#"{machine}
const assert=(c,m)=>{{if(!c)throw new Error(m)}};
function rig(auto){{let dist=0;const calls=[];let view=null;
  const f=makeScrollFollow({{dist:()=>dist,viewport:()=>800,auto:()=>auto,
    toBottom:s=>{{calls.push(s);dist=0}},paint:v=>{{view=v}}}});
  return{{f,calls,get dist(){{return dist}},set dist(v){{dist=v}},get view(){{return view}}}}}}
// 1. 上捲離開底部超過門檻 -> 按鈕出現；小幅上捲不閃爍
{{const r=rig(true);r.f.paint();assert(!r.view.show,"貼底不應顯示按鈕");
  r.f.userUp();r.dist=120;r.f.paint();assert(!r.view.show,"小幅上捲不應閃爍出現");
  r.dist=600;r.f.onScrollPos(600,-1);assert(r.view.show,"上捲離底應顯示回到底部按鈕");
  assert(r.view.label.includes("回到最新"),"無新訊息時標籤應為回到最新："+r.view.label)}}
// 2. 送出自動跟隨：原本上捲看舊訊息，送出後恢復跟隨，串流內容跟著捲
{{const r=rig(true);r.f.userUp();r.dist=3000;r.f.onScrollPos(3000,-1);
  assert(r.f.send()===true,"自動跟隨開時送出應恢復跟隨");
  r.dist=900;r.f.contentGrown("stream");
  assert(r.calls.length===1&&r.calls[0]===false,"串流應即時捲到底（非平滑）");
  r.dist=500;r.f.contentGrown("stream");assert(r.calls.length===2,"串流持續跟隨")}}
// 3. 串流中使用者上捲 -> 暫停跟隨、不搶捲動；新內容只提示不捲
{{const r=rig(true);r.f.send();r.f.userUp();r.dist=700;r.f.onScrollPos(700,-1);
  const before=r.calls.length;
  r.dist=1400;r.f.contentGrown("stream");
  assert(r.calls.length===before,"上捲後串流不可搶捲動");
  assert(r.view.show&&r.view.label.includes("新回覆"),"未跟隨時串流應提示新回覆："+r.view.label);
  r.f.contentGrown("message");r.f.contentGrown("message");
  assert(r.view.unseen===2&&r.view.label.includes("2 則新訊息"),"新訊息應計數："+r.view.label)}}
// 4. 自己捲回底部附近 -> 自動恢復跟隨、提示清除、按鈕消失
{{const r=rig(true);r.f.userUp();r.dist=2000;r.f.contentGrown("message");
  assert(r.view.show,"有新訊息且離底應顯示按鈕");
  r.dist=40;r.f.onScrollPos(40,1);
  assert(r.view.following&&r.view.unseen===0&&!r.view.show,"捲回底部應恢復跟隨並清提示");
  r.dist=600;r.f.contentGrown("stream");assert(r.calls.length===1,"恢復後串流再跟隨")}}
// 5. 上捲途中（方向向上）即使距底小也不誤判恢復（程式化/慣性捲動不搶）
{{const r=rig(true);r.f.userUp();r.dist=50;r.f.onScrollPos(50,-1);
  assert(!r.view.following,"向上捲動中不可誤判已回底部")}}
// 6. 點按鈕跳最新：近距離平滑、遠距離直接跳；跳完恢復跟隨清計數
{{const r=rig(true);r.f.userUp();r.dist=500;r.f.contentGrown("message");
  r.f.jump();assert(r.calls[0]===true,"近距離應平滑捲到底");
  assert(r.view.following&&r.view.unseen===0&&!r.view.show,"跳完應恢復跟隨");
  const r2=rig(true);r2.f.userUp();r2.dist=9000;r2.f.jump();
  assert(r2.calls[0]===false,"遠距離應直接跳（不長距離平滑捲）")}}
// 7. 開關關閉：送出/串流不自動捲，但按鈕與新回覆提示仍在；手動跳仍可用
{{const r=rig(false);r.dist=0;assert(r.f.send()===false,"關閉時送出不自動跟隨");
  r.dist=900;r.f.contentGrown("stream");
  assert(r.calls.length===0,"關閉時串流不可自動捲");
  assert(r.view.show&&r.view.label.includes("新回覆"),"關閉時仍應提示新回覆");
  r.f.jump();assert(r.calls.length===1,"關閉時手動回到底部仍可用")}}
// 8. 切換對話還原：上次不在底部 -> 不跟隨、按鈕顯示；貼底 -> 跟隨
{{const r=rig(true);r.f.restore(false);r.dist=2500;r.f.paint();
  assert(!r.view.following&&r.view.show,"還原到舊位置應顯示按鈕且不跟隨");
  r.dist=3000;r.f.contentGrown("stream");assert(r.calls.length===0,"還原後串流不搶捲");
  const r2=rig(true);r2.f.restore(true);r2.dist=400;r2.f.contentGrown("stream");
  assert(r2.calls.length===1,"還原貼底應跟隨串流")}}
// 9. 停止串流：清「新回覆」提示，但未讀計數保留、仍不跟隨
{{const r=rig(true);r.f.userUp();r.dist=1500;r.f.contentGrown("stream");
  assert(r.view.label.includes("新回覆"),"串流中應提示新回覆");
  r.f.settled();assert(!r.view.streaming&&r.view.label.includes("回到最新"),
    "停止後不應殘留新回覆提示："+r.view.label);assert(r.view.show,"離底按鈕仍應在")}}
console.log("v247 scroll-follow machine OK");
"#
    );
    let dir = std::env::temp_dir().join(format!("meowse-v247-{}", util::new_id("t")));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("scroll-follow-check.js");
    std::fs::write(&file, harness).unwrap();
    match std::process::Command::new("node").arg(&file).output() {
        Ok(out) => {
            let stdout = String::from_utf8_lossy(&out.stdout);
            let stderr = String::from_utf8_lossy(&out.stderr);
            assert!(
                out.status.success() && stdout.contains("v247 scroll-follow machine OK"),
                "node 情境失敗：stdout={stdout} stderr={stderr}"
            );
        }
        Err(e) => eprintln!("node 不可用，跳過狀態機真跑驗證：{e}"),
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn v247_dom_wiring_guards() {
    let chat = read("assets/js/04-chat.js");
    let composer = read("assets/js/05-composer.js");
    let nav = read("assets/js/03-nav-chat.js");
    let body = read("assets/shell/body.html");
    let css = read("assets/app-base.css");
    let fx = read("assets/js/01-effects.js");
    let settings = read("assets/js/11-settings-general.js");
    // 按鈕在捲動容器外（absolute 浮動，不擋 composer）、有無障礙標籤
    assert!(body.contains("id=\"messagesWrap\""), "應有 messagesWrap 定位容器");
    assert!(body.contains("id=\"jumpBottom\""), "應有回到底部按鈕");
    assert!(
        body.find("id=\"jumpBottom\"").unwrap() > body.find("id=\"msgWrap\"").unwrap(),
        "按鈕應在訊息內容之後"
    );
    assert!(css.contains("#jumpBottom{position:absolute"), "按鈕應 absolute 浮動");
    assert!(css.contains("#messagesWrap{"), "應有 wrap 樣式");
    // 使用者主動上捲偵測：wheel / touch / 鍵盤 / 捲軸拖曳（scroll 方向）
    for needle in [
        "\"wheel\"",
        "\"touchmove\"",
        "\"keydown\"",
        "PageUp",
        "scrollFollowUserUp",
        "progScrollUntil",
    ] {
        assert!(chat.contains(needle), "04-chat.js 缺上捲偵測接線：{needle}");
    }
    // 捲動副作用走 fx 閘門
    assert!(fx.contains("fxScrollToBottom"), "fx 閘門應有捲到底包裝");
    assert!(fx.contains("fxScrollTop"), "fx 閘門應有設定捲動位置包裝");
    // 送出路徑恢復跟隨；串流/完成/新訊息走 contentGrown 分流
    assert!(composer.contains("scrollFollowSend()"), "送出應恢復跟隨");
    assert!(composer.contains("scrollFollowContent(\"message\")"), "完成/新訊息應計數提示");
    assert!(chat.contains("scrollFollowContent(\"stream\")"), "串流應跟隨或提示");
    assert!(!chat.contains("maybeScrollBottom"), "舊 maybeScrollBottom 應退場");
    assert!(!composer.contains("maybeScrollBottom"), "舊 maybeScrollBottom 應退場");
    // 切換對話：還原舊位置或貼底，未讀分隔線不動
    assert!(nav.contains("scrollFollowRestore(false)"), "還原舊位置應暫停跟隨");
    assert!(
        nav.contains("scrollTop:box?box.scrollTop:0,nearBottom:state.nearBottom"),
        "捲動位置應落 localStorage，重新整理可還原"
    );
    assert!(nav.contains("firstUnreadId"), "未讀分隔線邏輯不可移除");
    assert!(chat.contains("以下為未讀"), "未讀分隔線文案不可移除");
    // 設定開關：白話文案 + 持久化欄位
    assert!(settings.contains("cfgAutoScroll"), "設定應有自動跟隨開關");
    assert!(settings.contains("自動跟隨最新訊息"), "開關應白話命名");
    assert!(settings.contains("autoScrollFollow"), "開關應存 autoScrollFollow");
}

fn tmp_home(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("meowse-v247-{}-{}", tag, util::new_id("t")));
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

#[test]
fn v247_auto_scroll_setting_defaults_on_and_persists() {
    let home = tmp_home("cfg");
    let auth = util::new_id("auth");
    let app = Arc::new(App::new(home.clone(), auth.clone(), true));
    let cfg = resp_json(app.handle(req("GET", "/api/config", &auth, json!({}))));
    assert_eq!(cfg["autoScrollFollow"], true, "自動跟隨預設應開");
    resp_json(app.handle(req(
        "PUT",
        "/api/config",
        &auth,
        json!({"autoScrollFollow": false}),
    )));
    let cfg = resp_json(app.handle(req("GET", "/api/config", &auth, json!({}))));
    assert_eq!(cfg["autoScrollFollow"], false, "關閉應生效");
    drop(app);
    let app2 = App::new(home.clone(), auth.clone(), true);
    let cfg = resp_json(app2.handle(req("GET", "/api/config", &auth, json!({}))));
    assert_eq!(cfg["autoScrollFollow"], false, "重開後應持久化");
    let _ = std::fs::remove_dir_all(&home);
}
