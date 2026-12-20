use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::util;

pub struct Request {
    pub method: String,
    pub path: String,
    pub http_version: String,
    pub query: HashMap<String, String>,
    pub headers: HashMap<String, String>,
    pub body: Vec<u8>,
}

impl Request {
    pub fn json(&self) -> serde_json::Value {
        serde_json::from_slice(&self.body).unwrap_or(serde_json::json!({}))
    }
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(&name.to_lowercase()).map(|s| s.as_str())
    }
}

pub enum Response {
    Bytes {
        status: u16,
        content_type: String,
        body: Vec<u8>,
        extra_headers: Vec<(String, String)>,
    },
    Sse(Receiver<String>),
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

fn parse_request(reader: &mut BufReader<TcpStream>) -> ParseResult {
    let mut line = String::new();
    match reader.read_line(&mut line) {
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
        let mut h = String::new();
        match reader.read_line(&mut h) {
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
    let mut body = vec![0u8; len];
    if !body.is_empty() && reader.read_exact(&mut body).is_err() {
        return ParseResult::Closed;
    }
    ParseResult::Req(Request {
        method,
        path,
        http_version,
        query,
        headers,
        body,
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

/// gzip 快取（index.html 等重複大 body 只壓一次）；上限 4 筆防膨脹
fn gzip_cached(body: &[u8]) -> Vec<u8> {
    static CACHE: std::sync::OnceLock<Mutex<Vec<(u64, usize, Arc<Vec<u8>>)>>> =
        std::sync::OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(Vec::new()));
    let key = util::fnv1a64(body);
    {
        let guard = cache.lock().unwrap();
        if let Some((_, _, hit)) = guard.iter().find(|(k, l, _)| *k == key && *l == body.len()) {
            return (**hit).clone();
        }
    }
    let compressed = Arc::new(util::gzip_compress(body));
    let mut guard = cache.lock().unwrap();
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
        400 => "Bad Request",
        401 => "Unauthorized",
        404 => "Not Found",
        413 => "Payload Too Large",
        304 => "Not Modified",
        500 => "Internal Server Error",
        _ => "OK",
    }
}

pub type Handler = Arc<dyn Fn(Request) -> Response + Send + Sync>;

/// 手寫 HTTP server：thread-per-connection（上限 128 條，超限直接關閉），
/// 只綁 localhost。v0.8：keep-alive、gzip（Accept-Encoding 協商）、
/// ETag/304（GET 大 body）、413 明確錯誤。
pub fn serve(port: u16, handler: Handler) -> std::io::Result<()> {
    let listener = TcpListener::bind(("127.0.0.1", port))?;
    let active = Arc::new(AtomicUsize::new(0));
    for stream in listener.incoming() {
        match stream {
            Ok(s) => {
                if active.load(Ordering::SeqCst) >= 128 {
                    drop(s);
                    continue;
                }
                let h = handler.clone();
                let active = active.clone();
                active.fetch_add(1, Ordering::SeqCst);
                std::thread::spawn(move || {
                    handle_conn(s, h);
                    active.fetch_sub(1, Ordering::SeqCst);
                });
            }
            Err(_) => continue,
        }
    }
    Ok(())
}

fn wants_keep_alive(req: &Request) -> bool {
    match req.header("connection").map(|v| v.to_lowercase()) {
        Some(v) if v.contains("close") => false,
        Some(v) if v.contains("keep-alive") => true,
        _ => req.http_version != "HTTP/1.0",
    }
}

fn handle_conn(mut stream: TcpStream, handler: Handler) {
    let _ = stream.set_nodelay(true);
    let Ok(read_half) = stream.try_clone() else { return };
    let mut reader = BufReader::new(read_half);
    loop {
        // keep-alive 閒置 30 秒回收執行緒
        let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
        let req = match parse_request(&mut reader) {
            ParseResult::Req(r) => r,
            ParseResult::Closed => return,
            ParseResult::TooLarge => {
                let body = "{\"error\":\"請求 body 超過 64MB 上限\"}";
                let head = format!(
                    "HTTP/1.1 413 Payload Too Large\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(body.as_bytes());
                let _ = stream.flush();
                return;
            }
        };
        let keep_alive = wants_keep_alive(&req);
        let accept_gzip = accepts_gzip(&req);
        let if_none_match = req.header("if-none-match").map(|s| s.to_string());
        let is_get = req.method == "GET";
        match handler(req) {
            Response::Bytes {
                status,
                content_type,
                body,
                extra_headers,
            } => {
                let compressible = status == 200
                    && body.len() >= 512
                    && (content_type.starts_with("text/")
                        || content_type.starts_with("application/json"));
                // ETag：GET 大 body（index.html 等）可 304 省流量；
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
                        if stream.write_all(head.as_bytes()).is_err() || stream.flush().is_err() {
                            return;
                        }
                        if keep_alive {
                            continue;
                        }
                        return;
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
                if stream.write_all(head.as_bytes()).is_err()
                    || stream.write_all(&out_body).is_err()
                    || stream.flush().is_err()
                {
                    return;
                }
                if !keep_alive {
                    return;
                }
            }
            Response::Sse(rx) => {
                let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream; charset=utf-8\r\nCache-Control: no-store\r\nConnection: keep-alive\r\n\r\n";
                if stream.write_all(head.as_bytes()).is_err() {
                    return;
                }
                let _ = stream.flush();
                loop {
                    match rx.recv_timeout(Duration::from_secs(25)) {
                        Ok(data) => {
                            if stream
                                .write_all(format!("data: {}\n\n", data).as_bytes())
                                .is_err()
                            {
                                break;
                            }
                            let _ = stream.flush();
                        }
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                            if stream.write_all(b": ping\n\n").is_err() {
                                break;
                            }
                            let _ = stream.flush();
                        }
                        Err(_) => break,
                    }
                }
                return;
            }
        }
    }
}

pub fn sse_channel() -> (Sender<String>, Receiver<String>) {
    channel()
}
