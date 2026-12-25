// Phase3 拆分：自 src/browser.rs 機械搬移，行為不變。
#[allow(unused_imports)]
use super::*;


// ---------------------------------------------------------------------------
// 設定與 per-site 權限（browser.json）
// ---------------------------------------------------------------------------

#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase", default)]
pub struct BrowserConfig {
    /// host -> allow | ask | deny
    pub(crate) sites: BTreeMap<String, String>,
    pub(crate) headless: bool,
    /// evaluate 權限：ask（預設，每次跳卡）| off（停用）| allow
    pub(crate) evaluate: String,
    /// 使用者指定的 Chrome/Edge 執行檔（留空自動偵測）
    pub(crate) browser_path: String,
    /// attach 既有 CDP endpoint（host:port，僅 localhost；留空 = 自己啟動）
    pub(crate) attach: String,
}


impl Default for BrowserConfig {
    fn default() -> Self {
        BrowserConfig {
            sites: BTreeMap::new(),
            headless: false,
            evaluate: "ask".into(),
            browser_path: String::new(),
            attach: String::new(),
        }
    }
}


pub(crate) fn config_path(home: &Path) -> PathBuf {
    home.join("browser.json")
}


pub fn load_config(home: &Path) -> BrowserConfig {
    effects::read_string(config_path(home))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}


pub fn save_config(home: &Path, cfg: &BrowserConfig) -> Result<(), String> {
    let s = serde_json::to_string_pretty(cfg).map_err(|e| e.to_string())?;
    util::atomic_write(&config_path(home), s.as_bytes()).map_err(|e| e.to_string())
}


pub(crate) fn is_local_host(host: &str) -> bool {
    matches!(host.to_lowercase().as_str(), "localhost" | "127.0.0.1" | "::1" | "[::1]")
}


/// 從 URL 取 host（小寫、去埠）；data:/about:/file: 回傳 scheme 本身
pub(super) fn url_host(url: &str) -> String {
    let u = url.trim();
    if let Some(rest) = u.split("://").nth(1) {
        let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
        let authority = authority.rsplit('@').next().unwrap_or(authority);
        if let Some(stripped) = authority.strip_prefix('[') {
            // IPv6 [::1]:port
            return stripped.split(']').next().unwrap_or("").to_lowercase();
        }
        return authority.split(':').next().unwrap_or("").to_lowercase();
    }
    // data:text/html,... / about:blank / file:///...
    u.split(':').next().unwrap_or("").to_lowercase()
}


/// per-site 權限判定：明確設定優先；localhost/data/about 預設 allow；其餘新網域預設 ask
pub fn permission_for_url(cfg: &BrowserConfig, url: &str) -> (String, String) {
    let host = url_host(url);
    if let Some(p) = cfg.sites.get(&host) {
        let p = p.to_lowercase();
        if ["allow", "ask", "deny"].contains(&p.as_str()) {
            return (host, p);
        }
    }
    if is_local_host(&host) || host == "data" || host == "about" || host.is_empty() {
        (host, "allow".into())
    } else {
        (host, "ask".into())
    }
}


/// attach endpoint 驗證：只接受 localhost
pub(super) fn validate_attach(s: &str) -> BResult<(String, u16)> {
    let s = s.trim();
    let (host, port) = s
        .rsplit_once(':')
        .ok_or_else(|| BrowserError::bad_request(format!("attach 格式需為 host:port，收到：{}", s)))?;
    let host = host.trim().trim_matches(['[', ']']);
    if !is_local_host(host) {
        return Err(BrowserError::denied(format!(
            "拒絕 attach 非 localhost 的 CDP endpoint：{}（安全邊界：CDP 只連本機，避免把瀏覽器控制權交給遠端）",
            s
        )));
    }
    let port: u16 = port
        .trim()
        .parse()
        .map_err(|_| BrowserError::bad_request(format!("attach 埠不合法：{}", s)))?;
    Ok(("127.0.0.1".into(), port))
}


/// evaluate 守門：擋讀 cookie / web storage 的 expression
pub(super) fn evaluate_guard(expression: &str) -> BResult<()> {
    let lower = expression.to_lowercase();
    // 去掉空白與引號拼接的小把戲（document['coo'+'kie'] 仍可能繞過，屬已知限制，
    // 所以 evaluate 預設 ask 跳卡、結果不回傳這些內容，雙層防護）
    let squashed: String = lower.chars().filter(|c| !c.is_whitespace()).collect();
    for needle in ["cookie", "localstorage", "sessionstorage", "indexeddb"] {
        if squashed.contains(needle) {
            return Err(BrowserError::denied(format!(
                "evaluate 擋下：expression 含 {}。Meowse 不讓 agent 讀 cookie / web storage（登入憑證不外流）。",
                needle
            )));
        }
    }
    Ok(())
}


/// 敏感欄位判定：password / 信用卡 / 驗證碼類，agent 絕不輸入
#[allow(dead_code)] // Phase3 窄化後顯露：保留供平台/未來呼叫，行為不變
pub(super) fn is_sensitive_field(input_type: &str, autocomplete: &str, name: &str, id: &str) -> bool {
    let t = input_type.to_lowercase();
    if t == "password" {
        return true;
    }
    let ac = autocomplete.to_lowercase();
    if ac.starts_with("cc-") || ac == "one-time-code" || ac == "current-password" || ac == "new-password" {
        return true;
    }
    let hint = format!("{} {}", name.to_lowercase(), id.to_lowercase());
    ["password", "passwd", "cardnumber", "card-number", "ccnum", "cvv", "cvc", "otp", "verification-code"]
        .iter()
        .any(|k| hint.contains(k))
}


/// activity log 用的 URL（去 query，避免 token 進紀錄）
pub(crate) fn url_for_log(url: &str) -> String {
    url.split(['?', '#']).next().unwrap_or(url).chars().take(200).collect()
}


// ---------------------------------------------------------------------------
// Chrome/Edge 偵測
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct BrowserExe {
    pub path: String,
    pub kind: String, // Chrome | Edge | Chromium
    pub version: String,
}


fn kind_of(path: &str) -> String {
    let lower = path.to_lowercase();
    if lower.contains("msedge") || lower.contains("microsoft-edge") || lower.contains("edge") {
        "Edge".into()
    } else if lower.contains("chromium") {
        "Chromium".into()
    } else {
        "Chrome".into()
    }
}


fn exe_version(path: &Path) -> String {
    // Windows 的 chrome.exe/msedge.exe 不是主控台程式：--version 不印版本
    // 就結束，而是把請求轉給已在跑的瀏覽器、開一個新（空白）視窗。
    // 設定＞一般每次載入都會打 /api/doctor 偵測瀏覽器，舊版因此每點一次
    // 設定就多開一個 Chrome 視窗。Windows 一律不執行瀏覽器探版本，
    // 版本誠實留空（UI 只顯示 kind，不假裝知道版本）。
    #[cfg(windows)]
    {
        let _ = path;
        return String::new();
    }
    #[cfg(not(windows))]
    match effects::command_output(util::command_no_window(path).arg("--version")) {
        Ok(out) => {
            let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
            let text = if text.is_empty() {
                String::from_utf8_lossy(&out.stderr).trim().to_string()
            } else {
                text
            };
            text.lines().next().unwrap_or("").trim().chars().take(80).collect()
        }
        Err(_) => String::new(),
    }
}


fn candidate_paths() -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    // PATH 搜尋
    let names = [
        "google-chrome",
        "google-chrome-stable",
        "chromium",
        "chromium-browser",
        "microsoft-edge",
        "microsoft-edge-stable",
        "msedge",
        "chrome",
    ];
    if let Ok(path_var) = effects::env_var("PATH") {
        for dir in std::env::split_paths(&path_var) {
            for name in names {
                out.push(dir.join(name));
                #[cfg(windows)]
                out.push(dir.join(format!("{}.exe", name)));
            }
        }
    }
    // Windows 常見安裝路徑
    for var in ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"] {
        if let Ok(base) = effects::env_var(var) {
            let base = PathBuf::from(base);
            out.push(base.join("Google\\Chrome\\Application\\chrome.exe"));
            out.push(base.join("Microsoft\\Edge\\Application\\msedge.exe"));
            out.push(base.join("Chromium\\Application\\chrome.exe"));
        }
    }
    // Linux / macOS 常見路徑
    for p in [
        "/usr/bin/google-chrome",
        "/usr/bin/google-chrome-stable",
        "/usr/bin/chromium",
        "/usr/bin/chromium-browser",
        "/usr/bin/microsoft-edge",
        "/usr/bin/microsoft-edge-stable",
        "/opt/google/chrome/chrome",
        "/opt/microsoft/msedge/msedge",
        "/snap/bin/chromium",
        "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
        "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
        "/Applications/Chromium.app/Contents/MacOS/Chromium",
    ] {
        out.push(PathBuf::from(p));
    }
    out
}


/// 偵測順序：MEOWSE_BROWSER 環境變數 > 設定 browserPath > PATH/常見路徑。
/// 指定路徑不存在時回 None（呼叫端誠實報錯，不默默換別的）。
pub fn detect_browser(configured: &str) -> Option<BrowserExe> {
    let specified = effects::env_var("MEOWSE_BROWSER")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            if configured.trim().is_empty() {
                None
            } else {
                Some(configured.trim().to_string())
            }
        });
    if let Some(p) = specified {
        let path = PathBuf::from(&p);
        if path.is_file() {
            return Some(BrowserExe { kind: kind_of(&p), version: exe_version(&path), path: p });
        }
        return None;
    }
    let mut seen: Vec<PathBuf> = Vec::new();
    for p in candidate_paths() {
        if seen.contains(&p) {
            continue;
        }
        seen.push(p.clone());
        if p.is_file() {
            let path = p.display().to_string();
            return Some(BrowserExe { kind: kind_of(&path), version: exe_version(&p), path });
        }
    }
    None
}


// ---------------------------------------------------------------------------
// CDP HTTP 端點（/json/*）
// ---------------------------------------------------------------------------

pub(super) fn cdp_http(port: u16, method: &str, path: &str) -> BResult<Value> {
    let mut stream = effects::tcp_connect(("127.0.0.1", port))
        .map_err(|e| BrowserError::crashed(format!("連不上 CDP HTTP（127.0.0.1:{}）：{}", port, e)))?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let req = format!(
        "{} {} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        method, path, port
    );
    stream
        .write_all(req.as_bytes())
        .map_err(|e| BrowserError::crashed(format!("CDP HTTP 送出失敗：{}", e)))?;
    // Chrome 的 CDP HTTP 可能 keep-alive 不關連線：依 Content-Length / chunked
    // 判斷 body 讀完就停，不能 read_to_end 等關閉。
    let mut raw: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 16384];
    let (head, body) = loop {
        if let Some(pos) = find_subslice(&raw, b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&raw[..pos]).to_string();
            let rest = &raw[pos + 4..];
            let lower = head.to_lowercase();
            if lower.contains("transfer-encoding: chunked") {
                if let Some(body) = decode_chunked(rest) {
                    break (head, body);
                }
            } else if let Some(len) = lower
                .lines()
                .find_map(|l| l.strip_prefix("content-length:"))
                .and_then(|v| v.trim().parse::<usize>().ok())
            {
                if rest.len() >= len {
                    break (head, String::from_utf8_lossy(&rest[..len]).to_string());
                }
            } else if !rest.is_empty() {
                // 無長度資訊：已有 body 就嘗試解析（/json/* 實務上有 Content-Length）
                break (head, String::from_utf8_lossy(rest).to_string());
            }
        }
        match stream.read(&mut chunk) {
            Ok(0) => {
                let text = String::from_utf8_lossy(&raw).to_string();
                match text.split_once("\r\n\r\n") {
                    Some((h, b)) => break (h.to_string(), b.to_string()),
                    None => break (text, String::new()),
                }
            }
            Ok(n) => raw.extend_from_slice(&chunk[..n]),
            Err(e) => {
                return Err(BrowserError::crashed(format!("CDP HTTP 讀取失敗：{}", e)));
            }
        }
        if raw.len() > 16 * 1024 * 1024 {
            return Err(BrowserError::crashed("CDP HTTP 回應過大".into()));
        }
    };
    let status: u32 = head
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    if status >= 400 {
        return Err(BrowserError::crashed(format!(
            "CDP HTTP {} {} 回 {}：{}",
            method,
            path,
            status,
            body.chars().take(200).collect::<String>()
        )));
    }
    if body.trim().is_empty() {
        return Ok(json!({}));
    }
    // /json/close、/json/activate 回純文字（如 "Target is closing"），容忍非 JSON
    Ok(serde_json::from_str(body.trim()).unwrap_or_else(|_| json!({"text": body.trim()})))
}


/// 解 chunked transfer encoding；資料未齊回 None
fn decode_chunked(data: &[u8]) -> Option<String> {
    let mut out: Vec<u8> = Vec::new();
    let mut pos = 0;
    loop {
        let line_end = find_subslice(&data[pos..], b"\r\n")? + pos;
        let size_str = String::from_utf8_lossy(&data[pos..line_end]).trim().to_string();
        let size = usize::from_str_radix(size_str.split(';').next().unwrap_or("0"), 16).ok()?;
        pos = line_end + 2;
        if size == 0 {
            return Some(String::from_utf8_lossy(&out).to_string());
        }
        if data.len() < pos + size + 2 {
            return None;
        }
        out.extend_from_slice(&data[pos..pos + size]);
        pos += size + 2;
    }
}


pub(super) fn cdp_reachable(port: u16) -> bool {
    effects::tcp_connect_timeout(
        &format!("127.0.0.1:{}", port).parse().unwrap(),
        Duration::from_millis(600),
    )
    .is_ok()
        && cdp_http(port, "GET", "/json/version").is_ok()
}


pub(super) fn url_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}


// ---------------------------------------------------------------------------
// 頁面 JS（extract / click / type / select / scroll / 守門偵測）
// ---------------------------------------------------------------------------

pub(super) const CHECKOUT_JS: &str = r#"
function __meowseIsCheckout(){
  try{
    var u=(location.href+' '+document.title).toLowerCase();
    if(/(checkout|payment|pay\/|結帳|付款|刷卡)/.test(u)) return true;
    if(document.querySelector('input[autocomplete^="cc-"],input[name*="card" i],input[id*="card" i]')) return true;
    var t=(document.body?document.body.innerText:'').slice(0,4000);
    if(/(信用卡卡號|card number|確認付款|pay now|place order|送出訂單)/i.test(t)) return true;
  }catch(e){}
  return false;
}
function __meowseSensitive(el){
  if(!el) return false;
  var t=(el.getAttribute('type')||'').toLowerCase();
  if(t==='password') return true;
  var ac=(el.getAttribute('autocomplete')||'').toLowerCase();
  if(ac.indexOf('cc-')===0||ac==='one-time-code'||ac==='current-password'||ac==='new-password') return true;
  var hint=((el.getAttribute('name')||'')+' '+(el.id||'')).toLowerCase();
  return /(password|passwd|cardnumber|card-number|ccnum|cvv|cvc|otp|verification-code)/.test(hint);
}
"#;


pub(super) const EXTRACT_JS: &str = r#"
(function(){
  __CHECKOUT__
  function sel(el){
    if(el.id) return '#'+CSS.escape(el.id);
    var parts=[];var n=el;
    while(n&&n.nodeType===1&&parts.length<5){
      var tag=n.tagName.toLowerCase();
      var parent=n.parentElement;
      if(parent){
        var same=[].filter.call(parent.children,function(c){return c.tagName===n.tagName});
        if(same.length>1) tag+=':nth-of-type('+(same.indexOf(n)+1)+')';
      }
      parts.unshift(tag);n=parent;
      if(n&&n.id){parts.unshift('#'+CSS.escape(n.id));break;}
    }
    return parts.join(' > ');
  }
  function vis(el){
    var r=el.getBoundingClientRect();
    var s=getComputedStyle(el);
    return r.width>0&&r.height>0&&s.visibility!=='hidden'&&s.display!=='none';
  }
  var text=(document.body?document.body.innerText:'')||'';
  var links=[].slice.call(document.querySelectorAll('a[href]')).slice(0,60).map(function(a){
    return {text:(a.innerText||a.textContent||'').trim().slice(0,80),href:a.href};
  }).filter(function(l){return l.href});
  var els=[].slice.call(document.querySelectorAll(
    'a[href],button,input,select,textarea,[role="button"],[onclick]')).slice(0,120)
    .filter(vis).map(function(el){
      var tag=el.tagName.toLowerCase();
      var type=(el.getAttribute('type')||'').toLowerCase();
      return {tag:tag,type:type||undefined,
        text:((el.innerText||el.value||el.getAttribute('aria-label')||el.placeholder||'')+'').trim().slice(0,80),
        placeholder:el.placeholder||undefined,
        name:el.getAttribute('name')||undefined,
        sensitive:__meowseSensitive(el)||undefined,
        selector:sel(el)};
    });
  return JSON.stringify({
    url:location.href,title:document.title,
    text:text.slice(0,12000),textTruncated:text.length>12000,
    links:links,elements:els,
    hasPassword:!!document.querySelector('input[type="password"]'),
    isCheckout:__meowseIsCheckout()
  });
})()
"#;


pub(super) fn page_info_js() -> String {
    format!(
        "(function(){{ {} return JSON.stringify({{url:location.href,title:document.title,hasPassword:!!document.querySelector('input[type=\"password\"]'),isCheckout:__meowseIsCheckout()}}); }})()",
        CHECKOUT_JS
    )
}
