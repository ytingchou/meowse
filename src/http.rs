use crate::effects;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::util;
use crate::util::LockExt;

mod pool;
pub use self::pool::thread_pool_stats;
use self::pool::{ConnPool, SseHub};

pub struct Request {
    pub method: String,
    pub path: String,
    pub http_version: String,
    pub query: HashMap<String, String>,
    pub headers: HashMap<String, String>,
    pub body: Vec<u8>,
    /// v0.11 對端 IP（區網存取稽核/限流用；本機連線為 127.0.0.1）
    pub peer: String,
}

impl Request {
    pub fn json(&self) -> serde_json::Value {
        serde_json::from_slice(&self.body).unwrap_or(serde_json::json!({}))
    }
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(&name.to_lowercase()).map(|s| s.as_str())
    }
}

/// v0.21.2 soak：SSE 接收端 drop 時標記 alive=false，broadcast/訂閱
/// 立即清掉斷線 entry，不再等下一次對應事件才 retain。
pub struct SseReceiver {
    rx: Receiver<String>,
    alive: Arc<AtomicBool>,
}
impl Drop for SseReceiver {
    fn drop(&mut self) { self.alive.store(false, Ordering::SeqCst); }
}
impl SseReceiver {
    pub fn recv_timeout(&self, d: Duration) -> Result<String, std::sync::mpsc::RecvTimeoutError> {
        self.rx.recv_timeout(d)
    }
}

pub enum Response {
    Bytes {
        status: u16,
        content_type: String,
        body: Vec<u8>,
        extra_headers: Vec<(String, String)>,
    },
    Sse(SseReceiver),
}

impl Response {
    pub fn json(status: u16, v: &serde_json::Value) -> Response {
        Response::Bytes {
            status,
            content_type: "application/json; charset=utf-8".into(),
            body: v.to_string().into_bytes(),
            extra_headers: vec![],
        }
    }
    pub fn html(body: &str) -> Response {
        Response::Bytes {
            status: 200,
            content_type: "text/html; charset=utf-8".into(),
            body: body.as_bytes().to_vec(),
            extra_headers: vec![],
        }
    }
    pub fn text(status: u16, body: &str) -> Response {
        Response::Bytes {
            status,
            content_type: "text/plain; charset=utf-8".into(),
            body: body.as_bytes().to_vec(),
            extra_headers: vec![],
        }
    }
}

pub fn url_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => out.push(b as char),
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

pub fn url_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out: Vec<u8> = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' if i + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
                if let Ok(v) = u8::from_str_radix(hex, 16) {
                    out.push(v);
                    i += 3;
                } else {
                    out.push(bytes[i]);
                    i += 1;
                }
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).to_string()
}

enum ParseResult {
    Req(Request),
    Closed,
    TooLarge,
}

const MAX_BODY: usize = 64 * 1024 * 1024;

/// v0.15：header 行長上限（原 read_line 無界，2MB 未結束 header 全進記憶體）
const MAX_HEADER_LINE: u64 = 64 * 1024;
const MAX_HEADERS: usize = 100;

fn read_line_limited<S: Read>(reader: &mut BufReader<S>, out: &mut String) -> std::io::Result<usize> {
    let n = reader.by_ref().take(MAX_HEADER_LINE).read_line(out)?;
    if n as u64 >= MAX_HEADER_LINE && !out.ends_with('\n') {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "header line too long",
        ));
    }
    Ok(n)
}

fn parse_request<S: Read>(reader: &mut BufReader<S>) -> ParseResult {
    let mut line = String::new();
    match read_line_limited(reader, &mut line) {
        Ok(0) | Err(_) => return ParseResult::Closed,
        Ok(_) => {}
    }
    let mut parts = line.split_whitespace();
    let (Some(method), Some(target)) = (parts.next(), parts.next()) else {
        return ParseResult::Closed;
    };
    let method = method.to_string();
    let target = target.to_string();
    let http_version = parts.next().unwrap_or("HTTP/1.1").to_string();
    let (path, query) = match target.split_once('?') {
        Some((p, q)) => {
            let mut map = HashMap::new();
            for pair in q.split('&') {
                if let Some((k, v)) = pair.split_once('=') {
                    map.insert(url_decode(k), url_decode(v));
                }
            }
            (url_decode(p), map)
        }
        None => (url_decode(&target), HashMap::new()),
    };
    let mut headers = HashMap::new();
    loop {
        if headers.len() >= MAX_HEADERS {
            return ParseResult::Closed;
        }
        let mut h = String::new();
        match read_line_limited(reader, &mut h) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        let h = h.trim_end();
        if h.is_empty() {
            break;
        }
        if let Some((k, v)) = h.split_once(':') {
            headers.insert(k.trim().to_lowercase(), v.trim().to_string());
        }
    }
    let len: usize = headers
        .get("content-length")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    if len > MAX_BODY {
        // v0.8：明確 413，不再靜默截斷讓 JSON 變空物件
        return ParseResult::TooLarge;
    }
    // v0.21.2 soak：依實際到達量增量配置，不依 Content-Length 預配置
    let mut body = Vec::with_capacity(len.min(64 * 1024));
    if len > 0 && reader.by_ref().take(len as u64).read_to_end(&mut body).is_err() {
        return ParseResult::Closed;
    }
    if body.len() != len {
        return ParseResult::Closed;
    }
    ParseResult::Req(Request {
        method,
        path,
        http_version,
        query,
        headers,
        body,
        peer: String::new(),
    })
}

/// Accept-Encoding 是否接受 gzip（處理 q=0 拒絕）
pub fn accepts_gzip(req: &Request) -> bool {
    let Some(v) = req.header("accept-encoding") else {
        return false;
    };
    v.split(',').any(|part| {
        let mut it = part.split(';');
        let name = it.next().unwrap_or("").trim();
        if name != "gzip" && name != "*" {
            return false;
        }
        !it.any(|p| {
            let p = p.trim();
            p == "q=0" || p == "q=0.0" || p == "q=0.00"
        })
    })
}

fn etag_of(body: &[u8]) -> String {
    format!("\"{:016x}-{:x}\"", util::fnv1a64(body), body.len())
}

/// gzip 快取（首頁 HTML 等重複大 body 只壓一次）；上限 4 筆防膨脹
fn gzip_cached(body: &[u8]) -> Vec<u8> {
    static CACHE: std::sync::OnceLock<Mutex<Vec<(u64, usize, Arc<Vec<u8>>)>>> =
        std::sync::OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(Vec::new()));
    let key = util::fnv1a64(body);
    {
        let guard = cache.lock_recover();
        if let Some((_, _, hit)) = guard.iter().find(|(k, l, _)| *k == key && *l == body.len()) {
            return (**hit).clone();
        }
    }
    let compressed = Arc::new(util::gzip_compress(body));
    let mut guard = cache.lock_recover();
    if guard.len() >= 4 {
        guard.remove(0);
    }
    guard.push((key, body.len(), compressed.clone()));
    (*compressed).clone()
}

fn status_text(code: u16) -> &'static str {
    match code {
        200 => "OK",
        201 => "Created",
        206 => "Partial Content",
        400 => "Bad Request",
        401 => "Unauthorized",
        404 => "Not Found",
        413 => "Payload Too Large",
        304 => "Not Modified",
        500 => "Internal Server Error",
        _ => "OK",
    }
}

/// 解析 Range header（單段 bytes=start-end / start- / -suffix），
/// 回傳含尾的 (start, end)；不合法或超出範圍回 None（呼叫端回完整內容）。
/// v0.17.1：Library 影片預覽拖曳/串流用。
pub fn parse_range(header: &str, total: u64) -> Option<(u64, u64)> {
    if total == 0 {
        return None;
    }
    let spec = header.trim().strip_prefix("bytes=")?.trim();
    if spec.contains(',') {
        return None; // 多段 range 不支援，回完整內容
    }
    let (a, b) = spec.split_once('-')?;
    let (a, b) = (a.trim(), b.trim());
    if a.is_empty() {
        // suffix：最後 N bytes
        let n: u64 = b.parse().ok()?;
        if n == 0 {
            return None;
        }
        let start = total.saturating_sub(n);
        return Some((start, total - 1));
    }
    let start: u64 = a.parse().ok()?;
    if start >= total {
        return None;
    }
    let end: u64 = if b.is_empty() {
        total - 1
    } else {
        b.parse().ok()?
    };
    if end < start {
        return None;
    }
    Some((start, end.min(total - 1)))
}

pub type Handler = Arc<dyn Fn(Request) -> Response + Send + Sync>;

/// 主 server 預設綁定位址：所有 IPv4 介面（區網可達，靠隨機 token 保護）。
pub const DEFAULT_BIND_ADDR: &str = "0.0.0.0";
/// 只限本機的綁定位址（設定 bindAddr / MEOWSE_BIND / --bind 可改回）。
const LOOPBACK_BIND_ADDR: &str = "127.0.0.1";

/// v0.23 型別強化：主 server 綁定位址只有兩種合法狀態，非法位址
/// （特定網卡 IP、IPv6、主機名）在型別層就寫不出來——字串只能經
/// `BindAddr::parse` 進來，之後全程用 enum，不再傳裸 String 比對。
/// 避免使用者以為改了某個位址就安全、實際暴露範圍不如預期。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BindAddr {
    /// 0.0.0.0：所有 IPv4 介面，區網可達（靠隨機 token 保護）。
    AllInterfaces,
    /// 127.0.0.1：只限本機。
    Loopback,
}

impl BindAddr {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "0.0.0.0" => Some(Self::AllInterfaces),
            "127.0.0.1" | "localhost" => Some(Self::Loopback),
            _ => None,
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::AllInterfaces => DEFAULT_BIND_ADDR,
            Self::Loopback => LOOPBACK_BIND_ADDR,
        }
    }
    /// 是否區網可達（UI 警示與 lanReachable 判讀用，不再比對字串）。
    pub fn is_lan_reachable(self) -> bool {
        matches!(self, Self::AllInterfaces)
    }
}

impl std::fmt::Display for BindAddr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::str::FromStr for BindAddr {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s).ok_or_else(|| {
            format!("綁定位址「{}」不合法：只允許 0.0.0.0（區網可達）或 127.0.0.1（只限本機）", s.trim())
        })
    }
}

/// v0.23 型別強化：TCP 埠 newtype，0（交給 OS 隨機指派）與超出
/// u16 範圍的值在型別層寫不出來；字串解析走 `Port::parse`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Port(std::num::NonZeroU16);

impl Port {
    pub fn new(raw: u16) -> Option<Self> {
        std::num::NonZeroU16::new(raw).map(Self)
    }
    pub fn parse(raw: &str) -> Option<Self> {
        raw.trim().parse::<u16>().ok().and_then(Self::new)
    }
    pub fn get(self) -> u16 {
        self.0.get()
    }
}

impl std::fmt::Display for Port {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.get())
    }
}

/// 正規化綁定位址（相容既有呼叫端）：內部走 `BindAddr::parse`，
/// 新程式碼請直接用 `BindAddr`，不要再傳裸字串。
pub fn normalize_bind_addr(raw: &str) -> Option<String> {
    BindAddr::parse(raw).map(|a| a.as_str().to_string())
}

/// 解析主 server 綁定位址，優先序：--bind > MEOWSE_BIND > 設定 bindAddr。
/// 回傳 (位址, 來源標籤)。任一來源給了不合法值就 Err（不靜默退回預設，
/// 免得使用者以為已改回只限本機、實際仍區網可達）。
pub fn resolve_bind_addr(
    cli: Option<&str>,
    env: Option<&str>,
    config: &str,
) -> Result<(String, &'static str), String> {
    for (value, source) in [(cli, "--bind"), (env, "MEOWSE_BIND")] {
        if let Some(v) = value.map(str::trim).filter(|v| !v.is_empty()) {
            return normalize_bind_addr(v).map(|a| (a, source)).ok_or_else(|| {
                format!("{} 的綁定位址「{}」不合法：只允許 0.0.0.0（區網可達）或 127.0.0.1（只限本機）", source, v)
            });
        }
    }
    let cfg = if config.trim().is_empty() { DEFAULT_BIND_ADDR } else { config };
    normalize_bind_addr(cfg)
        .map(|a| (a, "設定 bindAddr"))
        .ok_or_else(|| format!(
            "設定 bindAddr「{}」不合法：只允許 0.0.0.0（區網可達）或 127.0.0.1（只限本機）；可用 MEOWSE_BIND=127.0.0.1 覆寫後到設定頁修正",
            config.trim()))
}

/// 手寫 HTTP server：動態執行緒池（上限 64 worker + 佇列 64，
/// 總連線上限 128，超限直接關閉；SSE 走單執行緒 multiplexer，
/// 見 http/pool.rs）。
/// v0.8：keep-alive、gzip（Accept-Encoding 協商）、ETag/304、413 明確錯誤。
/// v0.11：可綁任意位址（區網模式）、可停（stop flag）、可選 TLS 1.3
/// （手寫，見 v11::TlsStream）。主 server 預設綁 0.0.0.0 明文（區網可達，
/// 設定可改回 127.0.0.1）；v11 區網 listener 另開埠（TLS+裝置 token），
/// 預設關閉，與主 server 綁定互不影響。
/// serve() 只綁 loopback，僅供 ask 臨時 API 與測試等內部用途，不得用於主 server。
pub fn serve(port: u16, handler: Handler) -> std::io::Result<()> {
    serve_on(LOOPBACK_BIND_ADDR, port, handler)
}

/// 主 server 入口：綁指定位址（呼叫端先以 resolve_bind_addr 驗證）。
pub fn serve_on(bind_addr: &str, port: u16, handler: Handler) -> std::io::Result<()> {
    serve_bind(
        bind_addr,
        port,
        handler,
        Arc::new(std::sync::atomic::AtomicBool::new(false)),
        None,
    )
}

pub fn serve_bind(
    bind_addr: &str,
    port: u16,
    handler: Handler,
    stop: Arc<std::sync::atomic::AtomicBool>,
    tls: Option<Arc<crate::v11::TlsServerConfig>>,
) -> std::io::Result<()> {
    let listener = effects::tcp_listen((bind_addr, port))?;
    // v0.15：blocking accept，消除非阻塞輪詢的 100ms 延遲地板
    // （每條新連線原本平均等半個輪詢週期、p50 約 100ms）。
    // stop 時由喚醒執行緒自連線把 accept 叫醒，檢查旗標後退出。
    let local = listener.local_addr()?;
    {
        let stop = stop.clone();
        effects::spawn_thread(move || loop {
            if stop.load(Ordering::SeqCst) {
                let wake = if local.ip().is_unspecified() {
                    std::net::SocketAddr::new(
                        if local.is_ipv6() {
                            std::net::IpAddr::V6(std::net::Ipv6Addr::LOCALHOST)
                        } else {
                            std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST)
                        },
                        local.port(),
                    )
                } else {
                    local
                };
                let _ = effects::tcp_connect_timeout(&wake, Duration::from_millis(500));
                return;
            }
            effects::pause(Duration::from_millis(50));
        });
    }
    let active = Arc::new(AtomicUsize::new(0));
    let conn_pool = ConnPool::new();
    let sse_hub = SseHub::new(stop.clone());
    loop {
        if stop.load(Ordering::SeqCst) {
            return Ok(());
        }
        match effects::tcp_accept(&(listener)) {
            Ok((s, peer_addr)) => {
                if stop.load(Ordering::SeqCst) {
                    return Ok(());
                }
                if active.load(Ordering::SeqCst) >= 128 {
                    drop(s);
                    continue;
                }
                let h = handler.clone();
                let active = active.clone();
                let tls = tls.clone();
                let hub = sse_hub.clone();
                let peer = peer_addr.ip().to_string();
                active.fetch_add(1, Ordering::SeqCst);
                let active_job = active.clone();
                let submitted = conn_pool.submit(move || {
                    serve_conn(s, h, peer, active_job, tls, hub)
                });
                if !submitted {
                    // 佇列滿背壓：關閉連線（s 已移入 job 一併 drop），
                    // 計數由 job 內的 ActiveGuard 在 drop 時歸還——
                    // job 未執行即 drop，guard 不存在，這裡手動歸還。
                    active.fetch_sub(1, Ordering::SeqCst);
                }
            }
            Err(_) => {
                if stop.load(Ordering::SeqCst) {
                    return Ok(());
                }
                // accept 暫時性錯誤（EMFILE 等）短暫退避，不忙迴圈
                effects::pause(Duration::from_millis(10));
            }
        }
    }
}

fn wants_keep_alive(req: &Request) -> bool {
    match req.header("connection").map(|v| v.to_lowercase()) {
        Some(v) if v.contains("close") => false,
        Some(v) if v.contains("keep-alive") => true,
        _ => req.http_version != "HTTP/1.0",
    }
}

enum ConnEnd<S> {
    Done,
    /// SSE：把 stream 還給呼叫端決定 mux 交接或原地寫入
    Sse(BufReader<S>, SseReceiver),
}

fn handle_conn<S: Read + Write>(stream: S, handler: Handler, peer: String) -> ConnEnd<S> {
    let mut reader = BufReader::new(stream);
    loop {
        let mut req = match parse_request(&mut reader) {
            ParseResult::Req(r) => r,
            ParseResult::Closed => return ConnEnd::Done,
            ParseResult::TooLarge => {
                let body = "{\"error\":\"請求 body 超過 64MB 上限\"}";
                let head = format!(
                    "HTTP/1.1 413 Payload Too Large\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = reader.get_mut().write_all(head.as_bytes());
                let _ = reader.get_mut().write_all(body.as_bytes());
                let _ = reader.get_mut().flush();
                return ConnEnd::Done;
            }
        };
        req.peer = peer.clone();
        let keep_alive = wants_keep_alive(&req);
        let accept_gzip = accepts_gzip(&req);
        let if_none_match = req.header("if-none-match").map(|s| s.to_string());
        let is_get = req.method == "GET";
        // v0.15：handler panic 隔離成 500，不殺連線執行緒、不洩漏計數
        let resp = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| handler(req))) {
            Ok(r) => r,
            Err(_) => {
                effects::log!("[meowse] handler panic 已隔離，回 500");
                Response::json(
                    500,
                    &serde_json::json!({"error": "內部錯誤（已記錄），請重試；若持續發生請看 Activity/doctor"}),
                )
            }
        };
        match resp {
            Response::Bytes { status, content_type, body, extra_headers } => {
                if !write_bytes_response(reader.get_mut(), status, content_type, body,
                    extra_headers, keep_alive, accept_gzip, &if_none_match, is_get) {
                    return ConnEnd::Done;
                }
            }
            Response::Sse(rx) => {
                return ConnEnd::Sse(reader, rx);
            }
        }
    }
}

/// Phase5：handle_conn 階段抽出（本體逐字搬移；true=keep-alive 續讀下一請求）
#[allow(clippy::too_many_arguments)]
fn write_bytes_response<S: Write>(w: &mut S, status: u16, content_type: String, body: Vec<u8>,
    extra_headers: Vec<(String, String)>, keep_alive: bool, accept_gzip: bool,
    if_none_match: &Option<String>, is_get: bool) -> bool {
        let compressible = status == 200
            && body.len() >= 512
            && (content_type.starts_with("text/")
                || content_type.starts_with("application/json"));
        // ETag：GET 大 body（首頁 HTML 等）可 304 省流量；
        // HTML 改 no-cache（可重驗證）而非 no-store，API 維持 no-store。
        let is_html = content_type.starts_with("text/html");
        let etag = if is_get && status == 200 && body.len() >= 512 {
            Some(etag_of(&body))
        } else {
            None
        };
        if let (Some(tag), Some(inm)) = (&etag, &if_none_match) {
            if inm.trim() == tag || inm.trim() == "*" {
                let head = format!(
                    "HTTP/1.1 304 Not Modified\r\nETag: {}\r\nCache-Control: {}\r\nConnection: {}\r\n\r\n",
                    tag,
                    if is_html { "no-cache" } else { "no-store" },
                    if keep_alive { "keep-alive" } else { "close" }
                );
                if w.write_all(head.as_bytes()).is_err() || w.flush().is_err() {
                    return false;
                }
                if keep_alive {
                    return true;
                }
                return false;
            }
        }
        let (out_body, encoding) = if compressible && accept_gzip {
            let gz = gzip_cached(&body);
            if gz.len() < body.len() {
                (gz, Some("gzip"))
            } else {
                (body, None)
            }
        } else {
            (body, None)
        };
        let mut head = format!(
            "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: {}\r\nCache-Control: {}\r\n",
            status,
            status_text(status),
            content_type,
            out_body.len(),
            if keep_alive { "keep-alive" } else { "close" },
            if is_html { "no-cache" } else { "no-store" }
        );
        if let Some(enc) = encoding {
            head.push_str(&format!("Content-Encoding: {}\r\nVary: Accept-Encoding\r\n", enc));
        }
        if let Some(tag) = &etag {
            head.push_str(&format!("ETag: {}\r\n", tag));
        }
        for (k, v) in extra_headers {
            head.push_str(&format!("{}: {}\r\n", k, v));
        }
        head.push_str("\r\n");
        if w.write_all(head.as_bytes()).is_err()
            || w.write_all(&out_body).is_err()
            || w.flush().is_err()
        {
            return false;
        }
        if !keep_alive {
            return false;
        }
    true
}

/// Phase5：handle_conn 階段抽出（本體逐字搬移）
fn write_sse_response<S: Write>(w: &mut S, rx: SseReceiver) {
        let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream; charset=utf-8\r\nCache-Control: no-store\r\nConnection: keep-alive\r\n\r\n";
        if w.write_all(head.as_bytes()).is_err() {
        }
        let _ = w.flush();
        loop {
            // v0.15：ping 5 秒，斷線 SSE 更快回收（原 25 秒滯留）
            match rx.recv_timeout(Duration::from_secs(5)) {
                Ok(data) => {
                    if w.write_all(format!("data: {}\n\n", data).as_bytes())
                        .is_err()
                    {
                        break;
                    }
                    let _ = w.flush();
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                    if w.write_all(b": ping\n\n").is_err() {
                        break;
                    }
                    let _ = w.flush();
                }
                Err(_) => break,
            }
        }
}

/// v0.20.1：有界佇列（256）——慢訂閱者不再無界累積記憶體；
/// broadcast 端 try_send，滿了就斷開該訂閱（前端 EventSource 自動重連）。
pub fn sse_channel() -> (SyncSender<String>, SseReceiver, Arc<AtomicBool>) {
    let (tx, rx) = sync_channel(256);
    let alive = Arc::new(AtomicBool::new(true));
    (tx, SseReceiver { rx, alive: alive.clone() }, alive)
}


/// Phase3 深度攤平：單條連線處理（原 spawn closure 本體逐字搬移）。
fn serve_conn(
    s: std::net::TcpStream,
    h: Handler,
    peer: String,
    active: Arc<AtomicUsize>,
    tls: Option<Arc<crate::v11::TlsServerConfig>>,
    hub: SseHub,
) {
    // v0.15：RAII 歸還計數＋catch_unwind 隔離。
    // handler panic 不再洩漏 active 計數（累積 128 次
    // 永久拒服，gap-audit S-1），連線執行緒死、服務活。
    struct ActiveGuard(Arc<AtomicUsize>);
    impl Drop for ActiveGuard {
        fn drop(&mut self) {
            self.0.fetch_sub(1, Ordering::SeqCst);
        }
    }
    let _guard = ActiveGuard(active);
    let _ = s.set_nodelay(true);
    // 握手/讀取逾時：慢速連線不佔執行緒太久
    let _ = s.set_read_timeout(Some(Duration::from_secs(30)));
    // v0.21.2 soak：慢讀者（含 SSE）寫入不永久佔執行緒
    let _ = s.set_write_timeout(Some(Duration::from_secs(30)));
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        match tls {
            // TLS 握手失敗直接關閉（不洩漏細節）；TLS SSE 維持
            // 連線執行緒寫入（TlsStream 無法進 mux，量少語意不變）
            Some(cfg) => {
                if let Ok(stream) = crate::v11::TlsStream::accept(s, &cfg) {
                    if let ConnEnd::Sse(mut reader, rx) = handle_conn(stream, h, peer) {
                        write_sse_response(reader.get_mut(), rx);
                    }
                }
            }
            None => {
                if let ConnEnd::Sse(reader, rx) = handle_conn(s, h, peer) {
                    // 明文 SSE 交 mux 單執行緒管理，worker 立即釋放；
                    // mux 滿退回原地寫入（舊行為）
                    if let Err((mut stream, rx)) = hub.submit(reader.into_inner(), rx) {
                        write_sse_response(&mut stream, rx);
                    }
                }
            }
        }
    }));
    if result.is_err() {
        effects::log!("[meowse] HTTP handler panic 已隔離，連線關閉、服務繼續");
    }
}