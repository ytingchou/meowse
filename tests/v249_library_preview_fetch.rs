//! v0.24.9 Library 預覽 fetch 修復：Markdown 新分頁殼在 CSP sandbox
//! allow-scripts（opaque origin、無 allow-same-origin）下 fetch 原文
//! 會被 CORS 擋成 TypeError: Failed to fetch。修法：殼自包含
//! （renderer + 原文伺服器端內嵌、零 fetch），HTML 只放行同目錄
//! 受限連結範圍內的靜態資源 fetch，不給 same-origin、不打 Meowse API。
//! 硬規則：不含任何 credentials 字面量，auth 值執行期產生。
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use meowse::app::App;
use meowse::http::{Request, Response};
use meowse::util;
use serde_json::{json, Value};

fn tmp_home(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("meowse-v249-{}-{}", tag, util::new_id("t")));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}
fn req(method: &str, path: &str, auth: Option<&str>, body: Value) -> Request {
    let mut headers = HashMap::new();
    headers.insert("host".to_string(), "127.0.0.1:8765".to_string());
    if let Some(a) = auth {
        headers.insert(["x-meowse", "token"].join("-"), a.to_string());
    }
    let (p, query) = match path.split_once('?') {
        Some((p, q)) => {
            let mut m = HashMap::new();
            for pair in q.split('&') {
                if let Some((k, v)) = pair.split_once('=') {
                    m.insert(meowse::http::url_decode(k), meowse::http::url_decode(v));
                }
            }
            (meowse::http::url_decode(p), m)
        }
        None => (meowse::http::url_decode(path), HashMap::new()),
    };
    Request {
        method: method.into(),
        path: p,
        http_version: "HTTP/1.1".into(),
        query,
        headers,
        body: body.to_string().into_bytes(),
        peer: "127.0.0.1".into(),
    }
}
struct Resp {
    status: u16,
    body: String,
    headers: Vec<(String, String)>,
}
fn call(app: &Arc<App>, method: &str, path: &str, auth: Option<&str>, body: Value) -> Resp {
    match app.handle(req(method, path, auth, body)) {
        Response::Bytes {
            status,
            body,
            extra_headers,
            ..
        } => Resp {
            status,
            body: String::from_utf8_lossy(&body).to_string(),
            headers: extra_headers,
        },
        Response::Sse(_) => panic!("unexpected SSE"),
    }
}
fn header<'a>(r: &'a Resp, name: &str) -> &'a str {
    r.headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
        .unwrap_or("")
}
fn seed(home: &std::path::Path) {
    let wiki = home.join("workspace/library/wiki");
    std::fs::create_dir_all(wiki.join("images")).unwrap();
    std::fs::write(
        wiki.join("page.html"),
        "<html><body><h1>Wiki</h1><script>fetch('data.json').then(r=>r.json())</script></body></html>",
    )
    .unwrap();
    std::fs::write(wiki.join("data.json"), "{\"rows\":[1,2,3]}").unwrap();
    std::fs::write(wiki.join("secret.txt"), "sibling-secret").unwrap();
    std::fs::write(wiki.join("images/pic.png"), b"\x89PNG-fake").unwrap();
    // 原文含 script 結尾與註解開頭：內嵌時必須跳脫、不可突破殼的 script 區塊
    std::fs::write(
        wiki.join("doc.md"),
        "# 標題249\n\n![圖](images/pic.png)\n\n```mermaid\nflowchart TD\n  A[開始] --> B[完成]\n```\n\n</script><script>window.pwned=1</script>\n\n<!-- comment -->\n",
    )
    .unwrap();
    let space = home.join("workspace/spaces/demo");
    std::fs::create_dir_all(&space).unwrap();
    std::fs::write(
        space.join("index.html"),
        "<html><body><script>fetch('data.json')</script></body></html>",
    )
    .unwrap();
    std::fs::write(space.join("data.json"), "{\"space\":true}").unwrap();
}
fn open_link(app: &Arc<App>, auth: &str, path: &str) -> String {
    let r = call(
        app,
        "POST",
        "/api/spaces/open-link",
        Some(auth),
        json!({"path": path}),
    );
    assert_eq!(r.status, 200, "open-link {path}: {}", r.body);
    let v: Value = serde_json::from_str(&r.body).unwrap();
    v["url"].as_str().unwrap().to_string()
}

#[test]
fn v249_markdown_shell_self_contained_no_fetch() {
    let home = tmp_home("md");
    seed(&home);
    let auth = util::new_id("auth");
    let app = Arc::new(App::new(home.clone(), auth.clone(), true));
    let url = open_link(&app, &auth, "workspace/library/wiki/doc.md");
    let r = call(&app, "GET", &url, None, json!({}));
    assert_eq!(r.status, 200, "{}", r.body);
    // 根因回歸：opaque origin 下任何 fetch/外部 script 都會失敗，殼必須零 fetch
    assert!(
        !r.body.contains("fetch("),
        "MD 殼不可 fetch（opaque origin 必失敗）: {}",
        r.body
    );
    assert!(
        !r.body.contains("<script src="),
        "MD 殼不可載外部 script: {}",
        r.body
    );
    assert!(
        !r.body.contains("/assets/library-preview.js"),
        "renderer 應內嵌、不是外部載入"
    );
    assert!(r.body.contains("libMdHtml"), "殼應內嵌 renderer");
    assert!(r.body.contains("標題249"), "殼應內嵌 Markdown 原文");
    // 內嵌跳脫：原文的 script 結尾不可突破殼（殼只有 renderer + boot 兩段 script）
    assert_eq!(
        r.body.matches("</script>").count(),
        2,
        "原文 </script> 必須跳脫、不可多出 script 區塊"
    );
    assert!(
        !r.body.contains("window.pwned=1</script>"),
        "原文 script 不可原樣內嵌"
    );
    // CSP：維持 sandbox 無 same-origin，connect 全擋、script 只准 inline
    let csp = header(&r, "Content-Security-Policy");
    assert!(csp.contains("sandbox allow-scripts"), "{csp}");
    assert!(
        !csp.contains("allow-same-origin"),
        "不可 allow-same-origin: {csp}"
    );
    assert!(
        csp.contains("connect-src 'none'"),
        "MD 殼不需任何連線: {csp}"
    );
    assert!(
        !csp.contains("script-src 'self'"),
        "script 只准 inline: {csp}"
    );
    // 錯誤白話訊息與下一步，不只丟 TypeError
    assert!(
        r.body.contains("原始碼"),
        "失敗訊息應給下一步（原始碼檢視）"
    );
    assert!(r.body.contains("raw=1"), "失敗訊息應提示 ?raw=1 看原文");
    // raw 與相對圖片維持
    let raw = call(&app, "GET", &format!("{url}?raw=1"), None, json!({}));
    assert_eq!(raw.status, 200);
    assert!(raw.body.contains("標題249"), "raw 應回原文");
    let dir = url.rsplit_once('/').unwrap().0.to_string();
    let img = call(
        &app,
        "GET",
        &format!("{dir}/images/pic.png"),
        None,
        json!({}),
    );
    assert_eq!(img.status, 200, "相對圖片應可載入");
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn v249_markdown_shell_node_boot_without_fetch() {
    // node 真跑殼的 inline script：fetch 被呼叫就爆，證明渲染不依賴 fetch
    let home = tmp_home("node");
    seed(&home);
    let auth = util::new_id("auth");
    let app = Arc::new(App::new(home.clone(), auth.clone(), true));
    let url = open_link(&app, &auth, "workspace/library/wiki/doc.md");
    let r = call(&app, "GET", &url, None, json!({}));
    let mut scripts = Vec::new();
    let mut rest = r.body.as_str();
    while let Some(start) = rest.find("<script>") {
        let after = &rest[start + "<script>".len()..];
        let Some(end) = after.find("</script>") else {
            break;
        };
        scripts.push(after[..end].to_string());
        rest = &after[end + "</script>".len()..];
    }
    assert_eq!(
        scripts.len(),
        2,
        "殼應有 renderer + boot 兩段 inline script"
    );
    let dir = url.rsplit_once('/').unwrap().0.to_string();
    let harness = format!(
        "let fetchCalls=0;globalThis.fetch=()=>{{fetchCalls++;throw new TypeError('Failed to fetch')}};\n\
         const el={{innerHTML:'',textContent:''}};\n\
         globalThis.document={{getElementById:()=>el}};\n\
         globalThis.location={{pathname:{:?}}};\n{}\n{}\n\
         const assert=(c,m)=>{{if(!c)throw new Error(m+': '+el.innerHTML+' / '+el.textContent)}};\n\
         assert(fetchCalls===0,'boot 不可呼叫 fetch');\n\
         assert(el.innerHTML.includes('<h1'),'標題應渲染');\n\
         assert(el.innerHTML.includes('<svg'),'mermaid 應渲染');\n\
         assert(el.innerHTML.includes({:?}),'相對圖片應以 preview 目錄解析');\n\
         assert(!el.innerHTML.includes('<script>window.pwned'),'原文 script 不可執行');
         assert(el.innerHTML.includes('&lt;script&gt;window.pwned'),'原文 script 應 escape 顯示');\n\
         console.log('v249 md shell boot OK');\n",
        url,
        scripts[0],
        scripts[1],
        format!("src=\"{dir}/images/pic.png\"")
    );
    let file = home.join("boot-check.js");
    std::fs::write(&file, harness).unwrap();
    match std::process::Command::new("node").arg(&file).output() {
        Ok(out) => {
            let stdout = String::from_utf8_lossy(&out.stdout);
            let stderr = String::from_utf8_lossy(&out.stderr);
            assert!(
                out.status.success() && stdout.contains("v249 md shell boot OK"),
                "node boot 失敗：stdout={stdout} stderr={stderr}"
            );
        }
        Err(e) => eprintln!("node 不可用，跳過殼 boot 真跑驗證：{e}"),
    }
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn v249_html_preview_static_fetch_scoped_not_api() {
    let home = tmp_home("html");
    seed(&home);
    let auth = util::new_id("auth");
    let app = Arc::new(App::new(home.clone(), auth.clone(), true));
    let url = open_link(&app, &auth, "workspace/library/wiki/page.html");
    let dir = url.rsplit_once('/').unwrap().0.to_string();
    let r = call(&app, "GET", &url, None, json!({}));
    assert_eq!(r.status, 200, "{}", r.body);
    let csp = header(&r, "Content-Security-Policy");
    assert!(csp.contains("sandbox allow-scripts"), "{csp}");
    assert!(
        !csp.contains("allow-same-origin"),
        "不可 allow-same-origin: {csp}"
    );
    // fetch 只准自己這條受限連結目錄（path 前綴），不是整個同源/API
    assert!(
        csp.contains(&format!("connect-src http://127.0.0.1:8765{dir}/")),
        "connect-src 應限受限連結目錄: {csp}"
    );
    assert!(
        !csp.contains("connect-src 'self'"),
        "不可放行整個同源 fetch: {csp}"
    );
    assert!(
        !csp.contains("connect-src 'none'"),
        "同目錄靜態 fetch 應可支援: {csp}"
    );
    // 相對靜態資源 fetch 可讀：opaque origin 需 ACAO，且只給 preview 範圍回應
    let data = call(&app, "GET", &format!("{dir}/data.json"), None, json!({}));
    assert_eq!(data.status, 200, "{}", data.body);
    assert_eq!(
        header(&data, "Access-Control-Allow-Origin"),
        "*",
        "preview 靜態資源需 ACAO 供 opaque origin fetch 讀取"
    );
    // 同目錄非資源檔仍拒絕、且不給 ACAO
    let secret = call(&app, "GET", &format!("{dir}/secret.txt"), None, json!({}));
    assert!(
        secret.status == 401 || secret.status == 400,
        "{}",
        secret.status
    );
    assert!(!secret.body.contains("sibling-secret"));
    assert_eq!(header(&secret, "Access-Control-Allow-Origin"), "");
    // Meowse API 不給 ACAO：預覽內容 fetch API 讀不到回應（且無主 token）
    let api = call(&app, "GET", "/api/spaces", None, json!({}));
    assert_eq!(api.status, 401);
    assert_eq!(header(&api, "Access-Control-Allow-Origin"), "");
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn v249_space_preview_relative_fetch_readable() {
    let home = tmp_home("space");
    seed(&home);
    let auth = util::new_id("auth");
    let app = Arc::new(App::new(home.clone(), auth.clone(), true));
    let url = open_link(&app, &auth, "workspace/spaces/demo/index.html");
    let dir = url.rsplit_once('/').unwrap().0.to_string();
    let r = call(&app, "GET", &url, None, json!({}));
    assert_eq!(r.status, 200, "{}", r.body);
    let csp = header(&r, "Content-Security-Policy");
    assert!(csp.contains("sandbox allow-scripts"), "{csp}");
    assert!(
        !csp.contains("allow-same-origin"),
        "不可 allow-same-origin: {csp}"
    );
    let data = call(&app, "GET", &format!("{dir}/data.json"), None, json!({}));
    assert_eq!(data.status, 200, "{}", data.body);
    assert_eq!(header(&data, "Access-Control-Allow-Origin"), "*");
    let _ = std::fs::remove_dir_all(&home);
}
