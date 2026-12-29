//! Space/Library 沙箱 same-origin 依賴盤點回歸（專案看板 localStorage 錯誤）。
//! 硬規則：不放寬 allow-same-origin；範本/內建程式碼不得裸用
//! localStorage/sessionStorage/IndexedDB/cookie/BroadcastChannel/
//! Cache Storage/service worker/WebSocket/XHR/fetch/window.top 等
//! same-origin API，儲存一律走 space-action bridge 或安全包裝
//! （meowse-storage-core 標記區段內才准碰 localStorage，且 try/catch
//! 探測、不可用時記憶體 fallback＋白話提示）。
//! 不含任何 credentials 字面量，auth 值執行期產生。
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

const TEMPLATES: [&str; 6] = [
    "project-board",
    "meeting-notes",
    "daily-brief",
    "todo-focus",
    "habit-garden",
    "reading-shelf",
];

/// 剝除安全包裝標記區段後，剩餘程式碼不得出現的 same-origin API。
const FORBIDDEN: [&str; 14] = [
    "localStorage",
    "sessionStorage",
    "indexedDB",
    "document.cookie",
    "BroadcastChannel",
    "caches.",
    "serviceWorker",
    "new WebSocket",
    "XMLHttpRequest",
    "fetch(",
    "window.top",
    "document.domain",
    "allow-same-origin",
    "location.origin",
];

fn strip_core(html: &str) -> String {
    let (Some(a), Some(b)) = (
        html.find("/* meowse-storage-core-start */"),
        html.find("/* meowse-storage-core-end */"),
    ) else {
        return html.to_string();
    };
    let mut out = html[..a].to_string();
    out.push_str(&html[b..]);
    out
}

#[test]
fn v2411_templates_no_naked_same_origin_apis() {
    for key in TEMPLATES {
        let html = read(&format!("assets/space-templates/{key}.html"));
        assert!(
            html.contains("/* meowse-storage-core-start */")
                && html.contains("/* meowse-storage-core-end */"),
            "{key} 缺安全儲存核心標記區段"
        );
        let outside = strip_core(&html);
        for bad in FORBIDDEN {
            assert!(
                !outside.contains(bad),
                "{key} 在安全包裝外裸用 {bad}（沙箱 opaque origin 會 throw 或被擋）"
            );
        }
        // 原始英文錯誤不得再被組進使用者訊息
        assert!(
            !html.contains("本機儲存失敗：\"+e.message"),
            "{key} 仍把原始錯誤訊息丟給使用者"
        );
        assert!(
            !html.contains("設定已存在本機"),
            "{key} 仍假裝設定已存在本機（沙箱下不成立）"
        );
        // 記憶體 fallback 白話提示與下一步
        assert!(
            html.contains("重新整理就會消失") && html.contains("Library"),
            "{key} 缺記憶體 fallback 白話提示（說明不保存＋回 Library 開啟）"
        );
        assert!(
            html.contains("mode=\"memory\"") || html.contains("\"memory\""),
            "{key} 缺 memory 模式"
        );
    }
    // 內建記帳範例 Space：只走 bridge、不得裸用 same-origin API
    let example = read("src/v13/example.rs");
    for bad in FORBIDDEN {
        assert!(!example.contains(bad), "記帳範例裸用 {bad}");
    }
    assert!(
        example.contains("回 Meowse 的 Library"),
        "記帳範例新分頁開啟（無 bridge）缺白話降級提示"
    );
    // Library MD renderer（沙箱殼內嵌）：零 same-origin 依賴
    let renderer = read("assets/js/15-library-preview.js");
    for bad in FORBIDDEN {
        assert!(!renderer.contains(bad), "MD renderer 裸用 {bad}");
    }
    // 主 UI 沙箱接線不退化：Space iframe 只給 allow-scripts、HTML 預覽 sandbox=""
    let lib = read("assets/js/07-library.js");
    assert!(
        lib.contains("sandbox=\"allow-scripts\""),
        "Space iframe 沙箱退化"
    );
    assert!(lib.contains("sandbox=\"\""), "HTML 預覽沙箱退化");
    assert!(
        !lib.contains("allow-same-origin"),
        "不得放寬 allow-same-origin"
    );
    let nav = read("assets/js/03-nav-chat.js");
    assert!(
        nav.contains("sandbox=\"allow-scripts\"") && !nav.contains("allow-same-origin"),
        "widget 沙箱退化或被放寬"
    );
    // agent 指引：space_create / widget 工具說明必須明講沙箱限制
    let ext = read("extensions/meowse-agent-tools.ts");
    assert!(
        ext.contains("localStorage") && ext.contains("space-action"),
        "extension 工具說明缺沙箱儲存指引（禁用 localStorage、改走 bridge）"
    );
    // 盤點文件存在且涵蓋全部依賴項
    let doc = read("docs/sandbox-same-origin-audit.zh-TW.md");
    for item in [
        "localStorage",
        "sessionStorage",
        "IndexedDB",
        "cookie",
        "BroadcastChannel",
        "Cache Storage",
        "service worker",
        "WebSocket",
        "fetch",
        "postMessage",
        "allow-same-origin",
    ] {
        assert!(doc.contains(item), "盤點文件缺 {item}");
    }
}

#[test]
fn v2411_storage_core_node_sandbox_behavior() {
    let html = read("assets/space-templates/project-board.html");
    let a = html
        .find("/* meowse-storage-core-start */")
        .expect("core start");
    let b = html
        .find("/* meowse-storage-core-end */")
        .expect("core end");
    let core = &html[a..b];
    let dir = std::env::temp_dir().join(format!("meowse-v2411-{}", util::new_id("t")));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("core-test.js");
    let script = format!(
        r#""use strict";
const assert=require("assert");
{core}
// 情境 1：sandbox opaque origin——讀 localStorage 直接 throw
Object.defineProperty(globalThis,"localStorage",{{configurable:true,
  get(){{throw new Error("Failed to read the 'localStorage' property from 'Window': the document is sandboxed and lacks the 'allow-same-origin' flag.");}}}});
const s1=makeSafeLocal("/board-a");
assert.strictEqual(s1.ok,false,"sandbox 下應偵測不可用");
assert.strictEqual(s1.write({{items:[1],seeded:1}}),false,"記憶體模式 write 應回報未持久化");
assert.deepStrictEqual(s1.read().items,[1],"記憶體 fallback 應可讀回");
s1.write({{config:{{title:"x"}}}});
assert.deepStrictEqual(s1.read().items,[1],"patch 合併不應清掉既有欄位");
assert.strictEqual(s1.read().config.title,"x");
// 情境 2：localStorage 可用（獨立檔案開啟）——真的持久化、跨實例讀回、key 隔離
const backing={{}};
Object.defineProperty(globalThis,"localStorage",{{configurable:true,value:{{
  getItem:k=>(k in backing?backing[k]:null),
  setItem:(k,v)=>{{backing[k]=String(v);}},
  removeItem:k=>{{delete backing[k];}}}}}});
const s2=makeSafeLocal("/board-a");
assert.strictEqual(s2.ok,true);
assert.strictEqual(s2.write({{items:[2]}}),true,"可用時 write 應回報已持久化");
const s2b=makeSafeLocal("/board-a");
assert.deepStrictEqual(s2b.read().items,[2],"同 key 新實例應讀回持久化資料");
const s3=makeSafeLocal("/board-b");
assert.strictEqual(s3.read(),null,"不同 Space/key 不得互相讀到資料");
// 情境 3：bridge 成功——parent 回覆 space-action-result 後 resolve
let listener=null,sent=null;
const winOk={{parent:{{postMessage:(m)=>{{sent=m;
  setTimeout(()=>listener({{data:{{meowse:"space-action-result",id:m.id,ok:true,
    result:{{rows:[{{id:1}}]}}}}}}),0);}}}},
  addEventListener:(t,fn)=>{{listener=fn;}}}};
winOk.parent!==winOk;
const bridgeOk=makeSpaceBridge(winOk,"pb");
// 情境 4：新分頁開啟（parent===自己、無 bridge）——逾時白話拒絕、不含英文原始錯誤
const winSolo={{addEventListener:()=>{{}},postMessage:()=>{{}}}};
winSolo.parent=winSolo;
const bridgeSolo=makeSpaceBridge(winSolo,"pb");
// 情境 5：server 回英文沙箱錯誤——轉白話，不透傳
let listener5=null;
const winErr={{parent:{{postMessage:(m)=>{{
  setTimeout(()=>listener5({{data:{{meowse:"space-action-result",id:m.id,ok:false,
    error:"Failed to read the 'localStorage' property"}}}}),0);}}}},
  addEventListener:(t,fn)=>{{listener5=fn;}}}};
const bridgeErr=makeSpaceBridge(winErr,"pb");
(async()=>{{
  const r=await bridgeOk("list_items",{{}});
  assert.deepStrictEqual(r.rows,[{{id:1}}],"bridge 應回傳 server 結果");
  assert.strictEqual(sent.meowse,"space-action");
  assert.strictEqual(sent.action,"list_items");
  await assert.rejects(bridgeSolo("list_items",{{}},30),e=>{{
    assert.ok(!/localStorage|allow-same-origin|Failed/.test(e.message),
      "逾時錯誤不得含英文原始訊息："+e.message);
    assert.ok(e.message.includes("Library"),"逾時錯誤應給下一步："+e.message);
    return true;}});
  await assert.rejects(bridgeErr("add_item",{{}}),e=>{{
    assert.ok(!/localStorage|Failed/.test(e.message),
      "server 英文錯誤不得透傳："+e.message);
    return true;}});
  assert.ok(MEMORY_HINT.includes("重新整理就會消失")&&MEMORY_HINT.includes("Library"),
    "MEMORY_HINT 應說明不保存＋下一步");
  console.log("v2411 storage core OK");
}})().catch(e=>{{console.error(e);process.exit(1);}});
"#
    );
    std::fs::write(&file, script).unwrap();
    match std::process::Command::new("node").arg(&file).output() {
        Ok(out) => {
            let stdout = String::from_utf8_lossy(&out.stdout);
            let stderr = String::from_utf8_lossy(&out.stderr);
            assert!(
                out.status.success() && stdout.contains("v2411 storage core OK"),
                "node 情境失敗：stdout={stdout} stderr={stderr}"
            );
        }
        Err(e) => eprintln!("node 不可用，跳過儲存核心真跑驗證：{e}"),
    }
    let _ = std::fs::remove_dir_all(&dir);
}

fn req(method: &str, path: &str, auth: Option<&str>, body: Value) -> Request {
    let mut headers = HashMap::new();
    headers.insert("host".to_string(), "127.0.0.1:8765".to_string());
    if let Some(a) = auth {
        headers.insert(["x-meowse", "token"].join("-"), a.to_string());
    }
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
fn call(app: &Arc<App>, method: &str, path: &str, auth: &str, body: Value) -> (u16, Value) {
    match app.handle(req(method, path, Some(auth), body)) {
        Response::Bytes { status, body, .. } => {
            (status, serde_json::from_slice(&body).unwrap_or(json!({})))
        }
        Response::Sse(_) => panic!("unexpected SSE"),
    }
}

#[test]
fn v2411_bridge_server_side_cross_space_isolation() {
    let home = std::env::temp_dir().join(format!("meowse-v2411-iso-{}", util::new_id("t")));
    std::fs::create_dir_all(&home).unwrap();
    let auth = util::new_id("auth");
    let app = Arc::new(App::new(home.clone(), auth.clone(), true));
    let mut paths = Vec::new();
    for name in ["board-a", "board-b"] {
        let (s, r) = call(
            &app,
            "POST",
            "/api/v20/spaces/create",
            &auth,
            json!({"template": "project-board", "name": name}),
        );
        assert_eq!(s, 200, "create {name}: {r}");
        paths.push(r["path"].as_str().unwrap().to_string());
    }
    // 經 bridge 轉發路徑（parent 以開啟中 space 路徑為準）寫入 A
    let (s, r) = call(
        &app,
        "POST",
        "/api/spaces/action",
        &auth,
        json!({"path": paths[0], "action": "add_item",
               "params": {"kind": "card", "title": "只屬於 A", "status": "todo"}}),
    );
    assert_eq!(s, 200, "add_item A: {r}");
    let (s, ra) = call(
        &app,
        "POST",
        "/api/spaces/action",
        &auth,
        json!({"path": paths[0], "action": "list_items", "params": {}}),
    );
    assert_eq!(s, 200, "list A: {ra}");
    assert!(
        ra["result"]["rows"]
            .as_array()
            .map(|rows| rows.iter().any(|x| x["title"] == "只屬於 A"))
            .unwrap_or(false),
        "A 應讀回自己寫入的卡片：{ra}"
    );
    let (s, rb) = call(
        &app,
        "POST",
        "/api/spaces/action",
        &auth,
        json!({"path": paths[1], "action": "list_items", "params": {}}),
    );
    assert_eq!(s, 200, "list B: {rb}");
    assert!(
        rb["result"]["rows"]
            .as_array()
            .map(|rows| rows.iter().all(|x| x["title"] != "只屬於 A"))
            .unwrap_or(false),
        "B 不得讀到 A 的資料（跨 Space 隔離）：{rb}"
    );
    let _ = std::fs::remove_dir_all(&home);
}
