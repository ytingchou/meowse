//! v0.24.8 Library HTML/Markdown 預覽：沙箱 iframe、相對資源目錄範圍
//! 受限連結、外部圖片 click-to-load、Markdown+Mermaid 離線渲染。
//! 硬規則：不含任何 credentials 字面量，auth 值執行期產生；
//! 外部圖片 URL 以片段組裝，避免測試檔出現可直接連外的完整參照。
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
fn tmp_home(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("meowse-v248-{}-{}", tag, util::new_id("t")));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}
fn req(method: &str, path: &str, auth: Option<&str>, body: Value) -> Request {
    let mut headers = HashMap::new();
    headers.insert("host".to_string(), "127.0.0.1:8765".to_string());
    if let Some(a) = auth {
        headers.insert(["x-meowse", "token"].join("-"), a.to_string());
    }
    // path 可帶 ?query（模擬 http.rs 解析後 path/query 分離）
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
    ct: String,
    body: String,
    headers: Vec<(String, String)>,
}
fn call(app: &Arc<App>, method: &str, path: &str, auth: Option<&str>, body: Value) -> Resp {
    match app.handle(req(method, path, auth, body)) {
        Response::Bytes {
            status,
            content_type,
            body,
            extra_headers,
        } => Resp {
            status,
            ct: content_type,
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
    std::fs::create_dir_all(home.join("workspace/library/other")).unwrap();
    let ext_img = ["https://example", ".invalid/track.png"].concat();
    std::fs::write(
        wiki.join("page.html"),
        format!(
            "<html><head><link rel=\"stylesheet\" href=\"style.css\"></head><body>\
         <h1>Wiki</h1><img src=\"images/pic.png\" alt=\"rel\">\
         <img src=\"{ext_img}\" alt=\"ext\">\
         <script src=\"app.js\"></script><script>window.x=1</script></body></html>"
        ),
    )
    .unwrap();
    std::fs::write(wiki.join("images/pic.png"), b"\x89PNG-fake").unwrap();
    std::fs::write(wiki.join("style.css"), "h1{color:red}").unwrap();
    std::fs::write(wiki.join("app.js"), "window.y=2").unwrap();
    std::fs::write(wiki.join("sibling.html"), "<html>sibling</html>").unwrap();
    std::fs::write(wiki.join("secret.txt"), "sibling-secret").unwrap();
    std::fs::write(home.join("workspace/library/other/outside.png"), b"out").unwrap();
    std::fs::write(home.join("data-secret.txt"), "top-secret").unwrap();
    std::fs::write(wiki.join("doc.md"),
        "# 標題\n\n- 項目\n\n| A | B |\n|---|---|\n| 1 | 2 |\n\n![圖](images/pic.png)\n\n```mermaid\nflowchart TD\n  A[開始] --> B{判斷}\n  B -->|是| C[完成]\n```\n")
    .unwrap();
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
fn v248_html_preview_relative_resources_and_traversal() {
    let home = tmp_home("html");
    seed(&home);
    let auth = util::new_id("auth");
    let app = Arc::new(App::new(home.clone(), auth.clone(), true));
    let url = open_link(&app, &auth, "workspace/library/wiki/page.html");
    assert!(
        url.starts_with("/api/spaces/preview/"),
        "HTML 開啟連結應走 preview 路徑: {url}"
    );
    assert!(!url.contains(&auth), "主 token 不得進開啟連結");
    // 本體：無主 token、靠受限連結可讀；CSP 沙箱隔離且不給 same-origin
    let r = call(&app, "GET", &url, None, json!({}));
    assert_eq!(r.status, 200, "{}", r.body);
    assert!(r.ct.contains("text/html"), "{}", r.ct);
    let csp = header(&r, "Content-Security-Policy");
    assert!(
        csp.contains("sandbox allow-scripts"),
        "CSP 應 sandbox: {csp}"
    );
    assert!(
        !csp.contains("allow-same-origin"),
        "不可 allow-same-origin: {csp}"
    );
    assert!(csp.contains("object-src 'none'"), "CSP 應擋 object: {csp}");
    // v0.24.9 connect-src 只放行受限連結目錄 path（同目錄靜態 fetch），
    // 不是整個同源；細節見 tests/v249_library_preview_fetch.rs
    assert!(
        csp.contains("connect-src http") && csp.contains("/api/spaces/preview/"),
        "library HTML fetch 應限受限連結目錄: {csp}"
    );
    assert!(
        !csp.contains("connect-src 'self'"),
        "不可放行整個同源 fetch: {csp}"
    );
    // 相對圖片/CSS/JS：以頁面 URL 目錄解析（瀏覽器相對解析等價路徑）
    let dir = url.rsplit_once('/').unwrap().0.to_string();
    for (rel, needle) in [
        ("images/pic.png", "PNG"),
        ("style.css", "color:red"),
        ("app.js", "window.y"),
    ] {
        let r = call(&app, "GET", &format!("{dir}/{rel}"), None, json!({}));
        assert_eq!(r.status, 200, "相對資源 {rel} 應可載入: {}", r.body);
        assert!(r.body.contains(needle), "{rel} 內容不符");
    }
    let r = call(&app, "GET", &format!("{dir}/style.css"), None, json!({}));
    assert!(r.ct.contains("text/css"), "CSS MIME: {}", r.ct);
    let r = call(&app, "GET", &format!("{dir}/app.js"), None, json!({}));
    assert!(r.ct.contains("javascript"), "JS MIME: {}", r.ct);
    // 外部圖片不自動載入：src 被改成 click-to-load 標記
    let r = call(&app, "GET", &url, None, json!({}));
    assert!(
        !r.body.contains("src=\"https://"),
        "外部圖片不可保留自動載入 src: {}",
        r.body
    );
    assert!(
        r.body.contains("data-meowse-ext"),
        "外部圖片應標記 click-to-load"
    );
    assert!(r.body.contains("images/pic.png"), "相對圖片 src 應保留");
    // 路徑穿越 / 逃出目錄 / 同目錄非資源檔：一律拒絕且不洩內容
    for evil in [
        format!("{dir}/../other/outside.png"),
        format!("{dir}/../../data-secret.txt"),
        format!("{dir}/%2e%2e/%2e%2e/data-secret.txt"),
        format!("{dir}/..%2fother%2foutside.png"),
        format!("{dir}/sibling.html"),
        format!("{dir}/secret.txt"),
        "/api/spaces/preview/deadbeef/workspace/library/wiki/images/pic.png".to_string(),
    ] {
        let r = call(&app, "GET", &evil, None, json!({}));
        assert!(
            r.status == 401 || r.status == 400 || r.status == 404,
            "穿越/越界應拒絕 {evil} got {}",
            r.status
        );
        assert!(
            !r.body.contains("top-secret")
                && !r.body.contains("sibling-secret")
                && !r.body.contains("sibling</html>"),
            "不可洩漏內容 {evil}"
        );
    }
    // 無受限連結、無主 token：不可讀
    let r = call(
        &app,
        "GET",
        "/api/spaces/preview/x/workspace/library/wiki/page.html",
        None,
        json!({}),
    );
    assert_eq!(r.status, 401);
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn v248_markdown_preview_shell_and_lazy_asset() {
    let home = tmp_home("md");
    seed(&home);
    let auth = util::new_id("auth");
    let app = Arc::new(App::new(home.clone(), auth.clone(), true));
    let url = open_link(&app, &auth, "workspace/library/wiki/doc.md");
    assert!(
        url.starts_with("/api/spaces/preview/"),
        "MD 開啟連結應走 preview: {url}"
    );
    // 新分頁：自包含渲染殼（renderer+原文內嵌、零 fetch，無 CDN），raw 走 ?raw=1
    let r = call(&app, "GET", &url, None, json!({}));
    assert_eq!(r.status, 200, "{}", r.body);
    assert!(
        r.ct.contains("text/html"),
        "MD 新分頁應渲染成 HTML: {}",
        r.ct
    );
    assert!(
        !r.body.contains("/assets/library-preview.js") && !r.body.contains("fetch("),
        "v0.24.9 殼自包含：不可外部載入 renderer 或 fetch 原文"
    );
    assert!(r.body.contains("libMdHtml"), "殼應內嵌 renderer");
    assert!(
        !r.body.contains("cdn") && !r.body.contains("src=\"http"),
        "不可引用外部 CDN: {}",
        r.body
    );
    let csp = header(&r, "Content-Security-Policy");
    assert!(
        csp.contains("sandbox allow-scripts") && !csp.contains("allow-same-origin"),
        "{csp}"
    );
    let r = call(&app, "GET", &format!("{url}?raw=1"), None, json!({}));
    assert_eq!(r.status, 200);
    assert!(r.body.contains("```mermaid"), "raw 應回原始 Markdown");
    // 相對圖片同機制
    let dir = url.rsplit_once('/').unwrap().0.to_string();
    let r = call(
        &app,
        "GET",
        &format!("{dir}/images/pic.png"),
        None,
        json!({}),
    );
    assert_eq!(r.status, 200, "MD 相對圖片應可載入");
    // 懶載入 asset 本身：公開殼資源（無資料）、離線、含 mermaid 渲染
    let r = call(&app, "GET", "/assets/library-preview.js", None, json!({}));
    assert_eq!(r.status, 200, "{}", r.body);
    assert!(r.ct.contains("javascript"), "{}", r.ct);
    assert!(
        r.body.contains("libMdHtml") && r.body.contains("mermaid"),
        "renderer 應含 MD+mermaid"
    );
    assert!(
        !r.body.contains("cdn.jsdelivr") && !r.body.contains("unpkg"),
        "renderer 不可連 CDN"
    );
    // 主頁面首載不含 renderer（懶載入，不拖爆 gzip）
    let r = call(&app, "GET", "/", None, json!({}));
    assert!(
        !r.body.contains("libMermaidSvg"),
        "主頁面不可內嵌 mermaid renderer"
    );
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn v248_md_mermaid_renderer_node() {
    // 純邏輯 renderer 以 node 真跑（無 node 跳過並明示，同 v247 先例）
    let src = read("assets/js/15-library-preview.js");
    let ext = ["https://example", ".invalid/x.png"].concat();
    let harness = format!(
        r##"{src}
const assert=(c,m)=>{{if(!c)throw new Error(m)}};
const base="/api/spaces/preview/T/workspace/library/wiki/";
const md=["# 標題","","- 甲","- 乙","","| A | B |","|---|---|","| 1 | 2 |","",
 "![相對](images/pic.png)","","![外部]({ext})","",
 "[連結](https://example.invalid/)","[壞連結](javascript:alert(1))","",
 "<script>alert(1)</"+"script>","","`code` **粗**","",
 "```mermaid","flowchart TD","  A[開始] --> B{{判斷}}","  B -->|是| C[完成]","  B -->|否| A","```","",
 "```mermaid","sequenceDiagram","  participant U as 使用者","  U->>S: 請求","  S-->>U: 回應","```","",
 "```js","const x=1;","```"].join("\n");
const html=libMdHtml(md,base);
assert(html.includes("<h1"),"標題應渲染: "+html);
assert(html.includes("<li>甲</li>")&&html.includes("<table"),"清單/表格應渲染");
assert(html.includes('src="'+base+'images/pic.png"'),"相對圖片應以 preview 目錄解析: "+html);
assert(!html.includes('src="{ext}"'),"外部圖片不可自動載入");
assert(html.includes("data-extimg"),"外部圖片應 click-to-load");
assert(!html.includes("<script>alert"),"raw HTML 必須消毒（escape）");
assert(!html.includes("javascript:"),"javascript: 連結必須擋下");
assert(html.includes("<svg")&&html.includes("開始")&&html.includes("判斷")&&html.includes("完成"),
  "mermaid flowchart 應渲染成 SVG: "+html);
assert(html.includes("使用者")&&html.includes("請求")&&html.includes("回應"),
  "mermaid sequence 應渲染");
assert(html.includes("const x=1"),"一般程式碼區塊應保留");
// mermaid 標籤 XSS：標籤內的 HTML 必須 escape、click 指令忽略
const evil=libMermaidSvg("flowchart TD\n A[<img src=x onerror=alert(1)>] --> B[ok]\n click A href \"javascript:alert(1)\"");
assert(!evil.includes("<img"),"mermaid 標籤 HTML 必須 escape: "+evil);
assert(!evil.includes("javascript:"),"mermaid click 連結必須忽略");
// 不支援的圖型誠實降級為程式碼，不假裝渲染
const un=libMdHtml("```mermaid\ngantt\n title 計畫\n```",base);
assert(un.includes("尚未支援")||un.includes("gantt"),"不支援圖型應誠實降級: "+un);
console.log("v248 md/mermaid renderer OK");
"##
    );
    let dir = tmp_home("node");
    let file = dir.join("check.js");
    std::fs::write(&file, harness).unwrap();
    match std::process::Command::new("node").arg(&file).output() {
        Ok(out) => {
            let stdout = String::from_utf8_lossy(&out.stdout);
            let stderr = String::from_utf8_lossy(&out.stderr);
            assert!(
                out.status.success() && stdout.contains("v248 md/mermaid renderer OK"),
                "node 渲染情境失敗：stdout={stdout} stderr={stderr}"
            );
        }
        Err(e) => eprintln!("node 不可用，跳過 renderer 真跑驗證：{e}"),
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn v248_frontend_wiring_guards() {
    let lib = read("assets/js/07-library.js");
    // HTML（非 Space）走沙箱 iframe 預覽，不再當文字原始碼
    assert!(lib.contains("isHtml"), "應有 isHtml 分流");
    assert!(
        lib.contains("sandbox=\"\""),
        "Library HTML iframe 應 sandbox 空值（不執行 script）"
    );
    assert!(
        !lib.contains("allow-same-origin"),
        "前端不可開 allow-same-origin"
    );
    // 原始碼切換 + 編輯保留
    assert!(lib.contains("原始碼"), "應保留原始碼切換");
    assert!(lib.contains("libActEdit"), "編輯入口不可退化");
    assert!(lib.contains("/api/spaces/file"), "編輯儲存路徑不可退化");
    // Markdown（含 .markdown）渲染 + 懶載入 renderer
    assert!(lib.contains("\"markdown\""), ".markdown 應納入預覽");
    assert!(
        lib.contains("library-preview.js"),
        "MD 預覽應懶載入 renderer"
    );
    assert!(lib.contains("libMdHtml"), "MD 預覽應走 libMdHtml");
    // Space 既有 allow-scripts + bridge 不退化
    assert!(
        lib.contains("sandbox=\"allow-scripts\""),
        "Space iframe 維持 allow-scripts"
    );
    assert!(lib.contains("space-state"), "Space bridge 不可退化");
    // 懶載入走 fx 閘門
    let fx = read("assets/js/01-effects.js");
    assert!(
        fx.contains("loadScript"),
        "動態載入 script 應走 fx 閘門 loadScript"
    );
}
