//! v0.4 本機瀏覽器自動化：Chrome DevTools Protocol（CDP）直連使用者自己的
//! Chrome/Edge，不用 Playwright/Puppeteer（公司離線環境不能下載）。
//! WebSocket client 手寫（handshake、frame masking、fragmentation、ping/pong、close），
//! 只用 std + serde_json。CDP 只連 localhost；登入狀態存在獨立 profile
//! （<home>/browser-profile），不碰日常 profile。
//!
//! 安全邊界：agent 絕不輸入密碼/驗證碼/信用卡——type 到 password / cc-* 欄位、
//! 或在結帳頁 click/type/select，一律回 kind="takeover" 錯誤，由 app 層跳
//! 「需要你幫忙」卡請使用者接管可見視窗。per-site 權限 allow/ask/deny 存
//! browser.json，首次新網域預設 ask（localhost/data/about 預設 allow，
//! 但明確設 deny 時照擋）。evaluate 擋 cookie/localStorage/sessionStorage。

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::util;

// ---------------------------------------------------------------------------
// 錯誤分類（白話修法，沿用 mcp.rs McpError 慣例）
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct BrowserError {
    pub kind: String,
    pub message: String,
    pub hint: String,
}

impl BrowserError {
    fn new(kind: &str, message: String, hint: &str) -> Self {
        BrowserError { kind: kind.into(), message, hint: hint.into() }
    }
    pub fn not_found(message: String) -> Self {
        Self::new(
            "browser_not_found",
            message,
            "安裝 Chrome 或 Edge 後重試；或在瀏覽器分頁填執行檔完整路徑（也可設環境變數 MEOWSE_BROWSER）。公司電腦通常已有 Edge。",
        )
    }
    pub fn takeover(message: String) -> Self {
        Self::new(
            "takeover",
            message,
            "請使用者在可見的瀏覽器視窗自己完成登入/驗證/付款，agent 不輸入密碼、驗證碼或信用卡。完成後重新 extract 確認頁面狀態再繼續。",
        )
    }
    pub fn denied(message: String) -> Self {
        Self::new("denied", message, "到 Meowse「瀏覽器」分頁調整該網站權限（allow/ask/deny）。")
    }
    pub fn timeout(message: String) -> Self {
        Self::new("timeout", message, "頁面可能載入很慢或瀏覽器卡住；先 extract/screenshot 看現況，或到瀏覽器分頁停止後重啟。")
    }
    pub fn crashed(message: String) -> Self {
        Self::new("browser_crashed", message, "到瀏覽器分頁重新啟動；若一直失敗，看資料目錄 browser.log 最後幾行。")
    }
    pub fn bad_request(message: String) -> Self {
        Self::new("bad_request", message, "檢查參數（url/selector/text）後再試；先用 browser_extract 看元素清單與 selector。")
    }
    pub fn to_json(&self) -> Value {
        json!({"ok": false, "error": self.message, "errorKind": self.kind, "hint": self.hint})
    }
}

impl std::fmt::Display for BrowserError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}（{}）", self.message, self.hint)
    }
}

type BResult<T> = Result<T, BrowserError>;

// ---------------------------------------------------------------------------
// base64 / SHA-1（手寫，WebSocket handshake 與截圖解碼用）
// ---------------------------------------------------------------------------

const B64: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn base64_encode(data: &[u8]) -> String {
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(B64[(n >> 18) as usize & 63] as char);
        out.push(B64[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { B64[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { B64[n as usize & 63] as char } else { '=' });
    }
    out
}

pub fn base64_decode(s: &str) -> Result<Vec<u8>, String> {
    let mut table = [255u8; 256];
    for (i, c) in B64.iter().enumerate() {
        table[*c as usize] = i as u8;
    }
    let clean: Vec<u8> = s.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    let mut out = Vec::new();
    for chunk in clean.chunks(4) {
        if chunk.len() < 2 {
            return Err("base64 長度不合法".into());
        }
        let mut vals = [0u32; 4];
        let mut pad = 0;
        for (i, c) in chunk.iter().enumerate() {
            if *c == b'=' {
                pad += 1;
            } else {
                let v = table[*c as usize];
                if v == 255 {
                    return Err("base64 字元不合法".into());
                }
                vals[i] = v as u32;
            }
        }
        let n = (vals[0] << 18) | (vals[1] << 12) | (vals[2] << 6) | vals[3];
        out.push((n >> 16) as u8);
        if pad < 2 {
            out.push((n >> 8) as u8);
        }
        if pad < 1 {
            out.push(n as u8);
        }
    }
    Ok(out)
}

pub fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    let bit_len = (data.len() as u64) * 8;
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for block in msg.chunks(64) {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([block[i * 4], block[i * 4 + 1], block[i * 4 + 2], block[i * 4 + 3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let (mut a, mut b, mut c, mut d, mut e) = (h[0], h[1], h[2], h[3], h[4]);
        for (i, wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A827999u32),
                20..=39 => (b ^ c ^ d, 0x6ED9EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDC),
                _ => (b ^ c ^ d, 0xCA62C1D6),
            };
            let tmp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(*wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = tmp;
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
    }
    let mut out = [0u8; 20];
    for (i, v) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&v.to_be_bytes());
    }
    out
}

// ---------------------------------------------------------------------------
// WebSocket frame 編解碼（RFC 6455；client 送出必 masking）
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub struct WsFrame {
    pub fin: bool,
    pub opcode: u8, // 0 continuation, 1 text, 2 binary, 8 close, 9 ping, 10 pong
    pub payload: Vec<u8>,
}

pub fn encode_frame(opcode: u8, payload: &[u8], mask_key: Option<[u8; 4]>) -> Vec<u8> {
    let mut out = Vec::with_capacity(payload.len() + 14);
    out.push(0x80 | (opcode & 0x0f));
    let mask_bit = if mask_key.is_some() { 0x80 } else { 0 };
    let len = payload.len();
    if len < 126 {
        out.push(mask_bit | len as u8);
    } else if len <= 0xffff {
        out.push(mask_bit | 126);
        out.extend_from_slice(&(len as u16).to_be_bytes());
    } else {
        out.push(mask_bit | 127);
        out.extend_from_slice(&(len as u64).to_be_bytes());
    }
    match mask_key {
        Some(key) => {
            out.extend_from_slice(&key);
            out.extend(payload.iter().enumerate().map(|(i, b)| b ^ key[i % 4]));
        }
        None => out.extend_from_slice(payload),
    }
    out
}

/// 從緩衝解一個 frame；資料不足回 None（等更多 bytes）。回傳 (frame, 消耗 bytes)。
pub fn decode_frame(buf: &[u8]) -> Option<(WsFrame, usize)> {
    if buf.len() < 2 {
        return None;
    }
    let fin = buf[0] & 0x80 != 0;
    let opcode = buf[0] & 0x0f;
    let masked = buf[1] & 0x80 != 0;
    let mut len = (buf[1] & 0x7f) as usize;
    let mut pos = 2;
    if len == 126 {
        if buf.len() < pos + 2 {
            return None;
        }
        len = u16::from_be_bytes([buf[pos], buf[pos + 1]]) as usize;
        pos += 2;
    } else if len == 127 {
        if buf.len() < pos + 8 {
            return None;
        }
        let v = u64::from_be_bytes(buf[pos..pos + 8].try_into().ok()?);
        if v > 64 * 1024 * 1024 {
            return None; // 異常大 frame，視為協定錯誤由上層逾時/斷線處理
        }
        len = v as usize;
        pos += 8;
    }
    let mask_key = if masked {
        if buf.len() < pos + 4 {
            return None;
        }
        let k = [buf[pos], buf[pos + 1], buf[pos + 2], buf[pos + 3]];
        pos += 4;
        Some(k)
    } else {
        None
    };
    if buf.len() < pos + len {
        return None;
    }
    let mut payload = buf[pos..pos + len].to_vec();
    if let Some(key) = mask_key {
        for (i, b) in payload.iter_mut().enumerate() {
            *b ^= key[i % 4];
        }
    }
    Some((WsFrame { fin, opcode, payload }, pos + len))
}

struct WsConn {
    stream: TcpStream,
    buf: Vec<u8>,
}

impl WsConn {
    /// 連 ws://127.0.0.1:<port>/<path>（只允許 localhost，呼叫端已驗證 host）
    fn connect(host: &str, port: u16, path: &str) -> BResult<WsConn> {
        let addr = format!("{}:{}", host, port);
        let mut stream = TcpStream::connect(&addr)
            .map_err(|e| BrowserError::crashed(format!("連不上 CDP WebSocket {}：{}", addr, e)))?;
        let _ = stream.set_nodelay(true);
        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
        let key_bytes: Vec<u8> = (0..16).map(|i| (util::now_ms() >> (i % 8)) as u8 ^ (i as u8).wrapping_mul(37)).collect();
        let key = base64_encode(&key_bytes);
        let req = format!(
            "GET {} HTTP/1.1\r\nHost: {}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {}\r\nSec-WebSocket-Version: 13\r\n\r\n",
            path, addr, key
        );
        stream
            .write_all(req.as_bytes())
            .map_err(|e| BrowserError::crashed(format!("CDP handshake 送出失敗：{}", e)))?;
        // 讀 HTTP 回應頭（保留頭之後多讀到的 bytes，可能是第一個 frame）
        let mut buf: Vec<u8> = Vec::new();
        let mut chunk = [0u8; 4096];
        let header_end = loop {
            if let Some(pos) = find_subslice(&buf, b"\r\n\r\n") {
                break pos + 4;
            }
            if buf.len() > 64 * 1024 {
                return Err(BrowserError::crashed("CDP handshake 回應異常（頭太長）".into()));
            }
            match stream.read(&mut chunk) {
                Ok(0) => return Err(BrowserError::crashed("CDP handshake 時連線被關閉".into())),
                Ok(n) => buf.extend_from_slice(&chunk[..n]),
                Err(e) => return Err(BrowserError::crashed(format!("CDP handshake 讀取失敗：{}", e))),
            }
        };
        let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
        if !head.contains("101") {
            return Err(BrowserError::crashed(format!(
                "CDP handshake 被拒：{}",
                head.lines().next().unwrap_or("")
            )));
        }
        // 驗證 Sec-WebSocket-Accept（有給才驗，錯了就斷）
        let expected = base64_encode(&sha1(format!("{}258EAFA5-E914-47DA-95CA-C5AB0DC85B11", key).as_bytes()));
        for line in head.lines() {
            let lower = line.to_lowercase();
            if lower.starts_with("sec-websocket-accept:") {
                let got = line.split(':').nth(1).unwrap_or("").trim();
                if got != expected {
                    return Err(BrowserError::crashed("CDP handshake Sec-WebSocket-Accept 驗證失敗".into()));
                }
            }
        }
        let rest = buf.split_off(header_end);
        Ok(WsConn { stream, buf: rest })
    }

    fn send_text(&mut self, text: &str) -> BResult<()> {
        let mask = [
            (util::now_ms() & 0xff) as u8,
            ((util::now_ms() >> 8) & 0xff) as u8,
            0x5a,
            0xa5,
        ];
        let frame = encode_frame(1, text.as_bytes(), Some(mask));
        self.stream
            .write_all(&frame)
            .map_err(|e| BrowserError::crashed(format!("CDP 送出失敗（瀏覽器可能已關閉）：{}", e)))
    }

    fn send_frame(&mut self, opcode: u8, payload: &[u8]) {
        let _ = self.stream.write_all(&encode_frame(opcode, payload, Some([1, 2, 3, 4])));
    }

    /// 收一則完整訊息（處理 fragmentation、ping→pong、close）。逾時回 timeout 錯誤。
    fn recv_message(&mut self, deadline: Instant) -> BResult<String> {
        let mut assembled: Vec<u8> = Vec::new();
        let mut started = false;
        loop {
            if let Some((frame, consumed)) = decode_frame(&self.buf) {
                self.buf.drain(..consumed);
                match frame.opcode {
                    9 => {
                        // ping → pong（帶相同 payload）
                        self.send_frame(10, &frame.payload);
                        continue;
                    }
                    10 => continue, // pong，忽略
                    8 => {
                        self.send_frame(8, &[]);
                        return Err(BrowserError::crashed("CDP 連線被瀏覽器關閉（分頁或瀏覽器已關）".into()));
                    }
                    0 | 1 | 2 => {
                        if frame.opcode != 0 {
                            if started {
                                return Err(BrowserError::crashed("WebSocket fragmentation 協定錯誤".into()));
                            }
                            started = true;
                        }
                        assembled.extend_from_slice(&frame.payload);
                        if frame.fin {
                            return String::from_utf8(assembled)
                                .map_err(|_| BrowserError::crashed("CDP 訊息不是合法 UTF-8".into()));
                        }
                        continue;
                    }
                    _ => continue,
                }
            }
            let now = Instant::now();
            if now >= deadline {
                return Err(BrowserError::timeout("等待瀏覽器回應逾時".into()));
            }
            let remain = deadline - now;
            let _ = self.stream.set_read_timeout(Some(remain.min(Duration::from_secs(2))));
            let mut chunk = [0u8; 65536];
            match self.stream.read(&mut chunk) {
                Ok(0) => return Err(BrowserError::crashed("CDP 連線中斷（瀏覽器可能已結束）".into())),
                Ok(n) => self.buf.extend_from_slice(&chunk[..n]),
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock || e.kind() == std::io::ErrorKind::TimedOut => {
                    continue;
                }
                Err(e) => return Err(BrowserError::crashed(format!("CDP 讀取失敗：{}", e))),
            }
        }
    }

    fn close(&mut self) {
        self.send_frame(8, &[]);
        let _ = self.stream.shutdown(std::net::Shutdown::Both);
    }
}

fn find_subslice(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

// ---------------------------------------------------------------------------
// CDP client（單一 page target；id 對應、事件收集）
// ---------------------------------------------------------------------------

struct Cdp {
    ws: WsConn,
    next_id: i64,
    events: Vec<Value>,
    console: Vec<String>,
}

impl Cdp {
    fn connect_ws_url(url: &str) -> BResult<Cdp> {
        // ws://127.0.0.1:PORT/devtools/page/ID（只接受 localhost）
        let rest = url.strip_prefix("ws://").ok_or_else(|| {
            BrowserError::bad_request(format!("CDP WebSocket URL 格式不支援：{}", url))
        })?;
        let (hostport, path) = match rest.find('/') {
            Some(i) => (&rest[..i], &rest[i..]),
            None => (rest, "/"),
        };
        let (host, port) = hostport
            .rsplit_once(':')
            .ok_or_else(|| BrowserError::bad_request(format!("CDP 位址缺埠：{}", hostport)))?;
        if !is_local_host(host) {
            return Err(BrowserError::denied(format!(
                "拒絕連非 localhost 的 CDP endpoint：{}（安全邊界：CDP 只連本機）",
                host
            )));
        }
        let port: u16 = port.parse().map_err(|_| BrowserError::bad_request("CDP 埠不合法".into()))?;
        Ok(Cdp { ws: WsConn::connect(host, port, path)?, next_id: 0, events: vec![], console: vec![] })
    }

    /// 收一則訊息：事件存起來，response 回傳 Some
    fn recv_one(&mut self, deadline: Instant) -> BResult<Option<Value>> {
        let text = self.ws.recv_message(deadline)?;
        let v: Value = serde_json::from_str(&text)
            .map_err(|e| BrowserError::crashed(format!("CDP 回應不是 JSON：{}", e)))?;
        if v.get("id").is_some() {
            return Ok(Some(v));
        }
        if let Some(method) = v.get("method").and_then(|m| m.as_str()) {
            if method == "Runtime.consoleAPICalled" {
                let args = v["params"]["args"].as_array().cloned().unwrap_or_default();
                let line: Vec<String> = args
                    .iter()
                    .map(|a| {
                        a["value"]
                            .as_str()
                            .map(|s| s.to_string())
                            .unwrap_or_else(|| a["description"].as_str().unwrap_or("").to_string())
                    })
                    .collect();
                self.console.push(format!(
                    "[{}] {}",
                    v["params"]["type"].as_str().unwrap_or("log"),
                    line.join(" ").chars().take(300).collect::<String>()
                ));
                if self.console.len() > 50 {
                    self.console.remove(0);
                }
            }
            self.events.push(v);
            if self.events.len() > 200 {
                self.events.remove(0);
            }
        }
        Ok(None)
    }

    fn call(&mut self, method: &str, params: Value, timeout: Duration) -> BResult<Value> {
        self.next_id += 1;
        let id = self.next_id;
        let msg = json!({"id": id, "method": method, "params": params});
        self.ws.send_text(&msg.to_string())?;
        let deadline = Instant::now() + timeout;
        loop {
            match self.recv_one(deadline) {
                Ok(Some(v)) => {
                    if v["id"].as_i64() == Some(id) {
                        if let Some(err) = v.get("error") {
                            return Err(BrowserError::new(
                                "cdp_error",
                                format!(
                                    "CDP {} 失敗：{}",
                                    method,
                                    err["message"].as_str().unwrap_or("未知錯誤")
                                ),
                                "頁面狀態可能已變（導航中/分頁關閉）；先 extract 確認現況再重試。",
                            ));
                        }
                        return Ok(v.get("result").cloned().unwrap_or(json!({})));
                    }
                    // 其他 id 的 response（不該發生）忽略
                }
                Ok(None) => continue,
                Err(mut e) => {
                    if e.kind == "timeout" {
                        e.message = format!("CDP {} 等待回應逾時（{} 秒）", method, timeout.as_secs());
                    }
                    return Err(e);
                }
            }
        }
    }

    fn enable(&mut self) {
        let _ = self.call("Page.enable", json!({}), Duration::from_secs(5));
        let _ = self.call("Runtime.enable", json!({}), Duration::from_secs(5));
    }

    /// Runtime.evaluate（returnByValue）；JS 例外轉白話錯誤
    fn eval(&mut self, expression: &str, timeout: Duration) -> BResult<Value> {
        let r = self.call(
            "Runtime.evaluate",
            json!({"expression": expression, "returnByValue": true, "awaitPromise": true}),
            timeout,
        )?;
        if let Some(exc) = r.get("exceptionDetails") {
            let desc = exc["exception"]["description"]
                .as_str()
                .unwrap_or_else(|| exc["text"].as_str().unwrap_or("JS 例外"));
            return Err(BrowserError::new(
                "js_error",
                format!("頁面 JS 執行失敗：{}", desc.chars().take(400).collect::<String>()),
                "檢查 selector 是否存在（先 browser_extract 看元素清單），或頁面是否已導航離開。",
            ));
        }
        Ok(r["result"]["value"].clone())
    }

    fn eval_json(&mut self, expression: &str, timeout: Duration) -> BResult<Value> {
        let v = self.eval(expression, timeout)?;
        match v.as_str() {
            Some(s) => serde_json::from_str(s)
                .map_err(|e| BrowserError::crashed(format!("頁面回傳解析失敗：{}", e))),
            None => Ok(v),
        }
    }

    fn saw_event(&self, method: &str) -> bool {
        self.events.iter().any(|e| e["method"].as_str() == Some(method))
    }

    /// 等頁面載入：load/DOMContentLoaded 事件或 readyState 非 loading
    fn wait_load(&mut self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        loop {
            if self.saw_event("Page.loadEventFired") || self.saw_event("Page.domContentEventFired") {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            match self.eval("document.readyState", Duration::from_secs(3)) {
                Ok(v) => {
                    if v.as_str().map(|s| s != "loading").unwrap_or(false) {
                        return true;
                    }
                }
                Err(_) => {
                    // 導航中 context 可能暫時不存在，稍等再試
                    std::thread::sleep(Duration::from_millis(250));
                }
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }
}

// ---------------------------------------------------------------------------
// 設定與 per-site 權限（browser.json）
// ---------------------------------------------------------------------------

#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase", default)]
pub struct BrowserConfig {
    /// host -> allow | ask | deny
    pub sites: BTreeMap<String, String>,
    pub headless: bool,
    /// evaluate 權限：ask（預設，每次跳卡）| off（停用）| allow
    pub evaluate: String,
    /// 使用者指定的 Chrome/Edge 執行檔（留空自動偵測）
    pub browser_path: String,
    /// attach 既有 CDP endpoint（host:port，僅 localhost；留空 = 自己啟動）
    pub attach: String,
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

pub fn config_path(home: &Path) -> PathBuf {
    home.join("browser.json")
}

pub fn load_config(home: &Path) -> BrowserConfig {
    std::fs::read_to_string(config_path(home))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save_config(home: &Path, cfg: &BrowserConfig) -> Result<(), String> {
    let s = serde_json::to_string_pretty(cfg).map_err(|e| e.to_string())?;
    util::atomic_write(&config_path(home), s.as_bytes()).map_err(|e| e.to_string())
}

pub fn is_local_host(host: &str) -> bool {
    matches!(host.to_lowercase().as_str(), "localhost" | "127.0.0.1" | "::1" | "[::1]")
}

/// 從 URL 取 host（小寫、去埠）；data:/about:/file: 回傳 scheme 本身
pub fn url_host(url: &str) -> String {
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
pub fn validate_attach(s: &str) -> BResult<(String, u16)> {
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
pub fn evaluate_guard(expression: &str) -> BResult<()> {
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
pub fn is_sensitive_field(input_type: &str, autocomplete: &str, name: &str, id: &str) -> bool {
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
pub fn url_for_log(url: &str) -> String {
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
    match util::command_no_window(path).arg("--version").output() {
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
    if let Ok(path_var) = std::env::var("PATH") {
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
        if let Ok(base) = std::env::var(var) {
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
    let specified = std::env::var("MEOWSE_BROWSER")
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

fn cdp_http(port: u16, method: &str, path: &str) -> BResult<Value> {
    let mut stream = TcpStream::connect(("127.0.0.1", port))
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

fn cdp_reachable(port: u16) -> bool {
    TcpStream::connect_timeout(
        &format!("127.0.0.1:{}", port).parse().unwrap(),
        Duration::from_millis(600),
    )
    .is_ok()
        && cdp_http(port, "GET", "/json/version").is_ok()
}

fn url_encode(s: &str) -> String {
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

const CHECKOUT_JS: &str = r#"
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

const EXTRACT_JS: &str = r#"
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

fn page_info_js() -> String {
    format!(
        "(function(){{ {} return JSON.stringify({{url:location.href,title:document.title,hasPassword:!!document.querySelector('input[type=\"password\"]'),isCheckout:__meowseIsCheckout()}}); }})()",
        CHECKOUT_JS
    )
}

// ---------------------------------------------------------------------------
// BrowserManager
// ---------------------------------------------------------------------------

struct Inner {
    child: Option<Child>,
    port: Option<u16>,
    headless: bool,
    attached: bool,
    active_tab: String,
    last_error: String,
    last_hint: String,
    console: Vec<String>,
    known_downloads: Vec<String>,
    detected: Option<Option<BrowserExe>>,
}

pub struct BrowserManager {
    pub home: PathBuf,
    inner: Mutex<Inner>,
}

impl BrowserManager {
    pub fn new(home: PathBuf) -> BrowserManager {
        let mgr = BrowserManager {
            home,
            inner: Mutex::new(Inner {
                child: None,
                port: None,
                headless: false,
                attached: false,
                active_tab: String::new(),
                last_error: String::new(),
                last_hint: String::new(),
                console: vec![],
                known_downloads: vec![],
                detected: None,
            }),
        };
        mgr.adopt_runtime();
        mgr
    }

    pub fn profile_dir(&self) -> PathBuf {
        self.home.join("browser-profile")
    }
    pub fn downloads_dir(&self) -> PathBuf {
        self.home.join("workspace/library/downloads")
    }
    fn runtime_path(&self) -> PathBuf {
        self.home.join("browser-runtime.json")
    }

    /// 採用先前程序（CLI/server 重啟）留下的瀏覽器實例：runtime 檔記 port，
    /// CDP 還活著就接手管理（stop 時用 Browser.close 關，不靠 kill 子程序）。
    fn adopt_runtime(&self) {
        let Ok(text) = std::fs::read_to_string(self.runtime_path()) else { return };
        let Ok(v) = serde_json::from_str::<Value>(&text) else { return };
        let Some(port) = v["port"].as_u64().map(|p| p as u16) else { return };
        if cdp_reachable(port) {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            inner.port = Some(port);
            inner.headless = v["headless"].as_bool().unwrap_or(false);
            inner.attached = v["attached"].as_bool().unwrap_or(false);
            inner.known_downloads = self.scan_downloads();
        } else {
            let _ = std::fs::remove_file(self.runtime_path());
        }
    }

    fn write_runtime(&self, port: u16, headless: bool, attached: bool) {
        let v = json!({"port": port, "headless": headless, "attached": attached,
                       "startedAt": util::now_ms(), "profileDir": self.profile_dir().display().to_string()});
        let _ = util::atomic_write(&self.runtime_path(), v.to_string().as_bytes());
    }

    pub fn log_activity(&self, action: &str, detail: &str, ok: bool, source: &str) {
        let line = json!({"ts": util::now_ms(), "action": action,
                          "detail": detail.chars().take(300).collect::<String>(),
                          "ok": ok, "source": source});
        let path = self.home.join("browser-activity.jsonl");
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
            let _ = writeln!(f, "{}", line);
        }
    }

    fn recent_activity(&self, limit: usize) -> Vec<Value> {
        let Ok(text) = std::fs::read_to_string(self.home.join("browser-activity.jsonl")) else {
            return vec![];
        };
        let mut lines: Vec<Value> = text
            .lines()
            .filter_map(|l| serde_json::from_str(l).ok())
            .collect();
        if lines.len() > limit {
            lines = lines.split_off(lines.len() - limit);
        }
        lines.reverse();
        lines
    }

    fn latest_screenshot(&self) -> Option<String> {
        let dir = self.home.join("workspace/library");
        let mut best: Option<(std::time::SystemTime, String)> = None;
        if let Ok(rd) = std::fs::read_dir(&dir) {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                if name.starts_with("browser-screenshot-") && name.ends_with(".png") {
                    if let Ok(m) = e.metadata() {
                        if let Ok(t) = m.modified() {
                            if best.as_ref().map(|(bt, _)| t > *bt).unwrap_or(true) {
                                best = Some((t, format!("workspace/library/{}", name)));
                            }
                        }
                    }
                }
            }
        }
        best.map(|(_, p)| p)
    }

    fn scan_downloads(&self) -> Vec<String> {
        let mut out = vec![];
        if let Ok(rd) = std::fs::read_dir(self.downloads_dir()) {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                if !name.ends_with(".crdownload") && e.path().is_file() {
                    out.push(name);
                }
            }
        }
        out.sort();
        out
    }

    fn detected(&self) -> Option<BrowserExe> {
        let cfg = load_config(&self.home);
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if inner.detected.is_none() {
            inner.detected = Some(detect_browser(&cfg.browser_path));
        }
        inner.detected.clone().unwrap()
    }

    fn invalidate_detected(&self) {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).detected = None;
    }

    /// 目前狀態（不啟動瀏覽器）：stopped | running | error
    pub fn status_json(&self) -> Value {
        let cfg = load_config(&self.home);
        let exe = self.detected();
        let (port, headless, attached, last_error, last_hint, console, active_tab) = {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            // 子程序死亡偵測
            if let Some(child) = inner.child.as_mut() {
                if let Ok(Some(status)) = child.try_wait() {
                    inner.child = None;
                    if inner.port.is_some() {
                        inner.last_error = format!("瀏覽器程序已結束（{}）", status);
                        inner.last_hint = "到瀏覽器分頁重新啟動；若一直失敗，看資料目錄 browser.log。".into();
                        inner.port = None;
                        let _ = std::fs::remove_file(self.runtime_path());
                    }
                }
            }
            (
                inner.port,
                inner.headless,
                inner.attached,
                inner.last_error.clone(),
                inner.last_hint.clone(),
                inner.console.clone(),
                inner.active_tab.clone(),
            )
        };
        let running = port.map(cdp_reachable).unwrap_or(false);
        let tabs = if running {
            self.list_tabs(port.unwrap()).unwrap_or_default()
        } else {
            vec![]
        };
        let state = if running {
            "running"
        } else if !last_error.is_empty() {
            "error"
        } else {
            "stopped"
        };
        json!({
            "ok": true,
            "state": state,
            "running": running,
            "headless": headless,
            "attached": attached,
            "port": port,
            "activeTab": active_tab,
            "profileDir": self.profile_dir().display().to_string(),
            "downloadsDir": self.downloads_dir().display().to_string(),
            "browser": exe.as_ref().map(|e| json!({"path": e.path, "kind": e.kind, "version": e.version})),
            "browserFound": exe.is_some(),
            "lastError": last_error,
            "lastHint": last_hint,
            "tabs": tabs,
            "sites": cfg.sites,
            "evaluate": cfg.evaluate,
            "browserPath": cfg.browser_path,
            "attach": cfg.attach,
            "configHeadless": cfg.headless,
            "activity": self.recent_activity(30),
            "downloads": self.scan_downloads(),
            "latestScreenshot": self.latest_screenshot(),
            "console": console,
        })
    }

    pub fn doctor_json(&self) -> Value {
        let cfg = load_config(&self.home);
        // 用快取偵測（與 status_json 共用，update_config 會失效）：
        // 設定＞一般每次渲染都打 /api/doctor，不可每次重新探測/執行瀏覽器。
        let exe = self.detected();
        let status = self.status_json();
        json!({
            "browserFound": exe.is_some(),
            "browser": exe.as_ref().map(|e| json!({"path": e.path, "kind": e.kind, "version": e.version})),
            "configuredPath": cfg.browser_path,
            "envPath": std::env::var("MEOWSE_BROWSER").unwrap_or_default(),
            "profileDir": self.profile_dir().display().to_string(),
            "profileExists": self.profile_dir().exists(),
            "attach": cfg.attach,
            "evaluate": cfg.evaluate,
            "state": status["state"],
            "cdpPort": status["port"],
            "hint": if exe.is_none() {
                "找不到 Chrome/Edge：安裝後重試，或在瀏覽器分頁填執行檔路徑 / 設 MEOWSE_BROWSER。公司電腦通常已有 Edge（C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe）。"
            } else { "" },
        })
    }

    /// 啟動（或 attach）。headless=None 用設定值；已在跑且模式不同則重啟切換。
    pub fn start(&self, headless: Option<bool>, source: &str) -> BResult<Value> {
        let cfg = load_config(&self.home);
        let want_headless = headless.unwrap_or(cfg.headless);
        {
            let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(port) = inner.port {
                if cdp_reachable(port) {
                    if inner.attached || inner.headless == want_headless {
                        return Ok(json!({"ok": true, "state": "running", "port": port,
                                         "headless": inner.headless, "attached": inner.attached,
                                         "message": "瀏覽器已在執行"}));
                    }
                    // 模式不同：往下重啟
                }
            }
        }
        // 需要重啟切換模式時先停（attach 不停使用者的瀏覽器，上面已 return）
        let _ = self.stop(source);

        if !cfg.attach.trim().is_empty() {
            let (_host, port) = validate_attach(&cfg.attach)?;
            if !cdp_reachable(port) {
                let err = BrowserError::crashed(format!(
                    "attach 失敗：127.0.0.1:{} 沒有 CDP 回應",
                    port
                ));
                self.set_error(&err);
                return Err(BrowserError {
                    hint: "先用 --remote-debugging-port=<port> --user-data-dir=<獨立資料夾> 啟動 Chrome/Edge，或清空 attach 設定讓 Meowse 自己啟動。".into(),
                    ..err
                });
            }
            {
                let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                inner.port = Some(port);
                inner.attached = true;
                inner.headless = want_headless;
                inner.last_error.clear();
                inner.known_downloads = self.scan_downloads();
            }
            self.write_runtime(port, want_headless, true);
            self.set_download_behavior(port);
            self.log_activity("start", &format!("attach 既有 CDP 127.0.0.1:{}", port), true, source);
            return Ok(json!({"ok": true, "state": "running", "port": port, "attached": true,
                             "message": "已 attach 既有瀏覽器（停止時只會解除連接，不會關閉它）"}));
        }

        let exe = detect_browser(&cfg.browser_path).ok_or_else(|| {
            let specified = std::env::var("MEOWSE_BROWSER").unwrap_or_default();
            let msg = if !specified.is_empty() {
                format!("MEOWSE_BROWSER 指定的路徑不存在：{}", specified)
            } else if !cfg.browser_path.trim().is_empty() {
                format!("設定的瀏覽器路徑不存在：{}", cfg.browser_path)
            } else {
                "找不到 Chrome/Edge（已查 PATH 與常見安裝路徑）".into()
            };
            BrowserError::not_found(msg)
        })?;

        let profile = self.profile_dir();
        std::fs::create_dir_all(&profile)
            .map_err(|e| BrowserError::crashed(format!("建立獨立 profile 失敗：{}", e)))?;
        std::fs::create_dir_all(self.downloads_dir()).ok();
        // 隨機埠：先綁 0 取得空埠再放掉（小競態可接受，啟動失敗會誠實報錯）
        let port = {
            let listener = std::net::TcpListener::bind(("127.0.0.1", 0))
                .map_err(|e| BrowserError::crashed(format!("找不到空埠：{}", e)))?;
            listener.local_addr().map(|a| a.port()).unwrap_or(0)
        };
        let mut cmd = Command::new(&exe.path);
        cmd.arg(format!("--remote-debugging-port={}", port))
            .arg("--remote-debugging-address=127.0.0.1")
            .arg(format!("--user-data-dir={}", profile.display()))
            .arg("--no-first-run")
            .arg("--no-default-browser-check")
            .arg("--disable-dev-shm-usage");
        if want_headless {
            cmd.arg("--headless").arg("--disable-gpu");
        }
        if std::env::var("MEOWSE_BROWSER_NO_SANDBOX").map(|v| v == "1").unwrap_or(false)
            || std::env::var("USER").map(|u| u == "root").unwrap_or(false)
        {
            cmd.arg("--no-sandbox");
        }
        cmd.arg("about:blank");
        let log_path = self.home.join("browser.log");
        if let Ok(log) = std::fs::File::create(&log_path) {
            if let Ok(log2) = log.try_clone() {
                cmd.stdout(Stdio::from(log)).stderr(Stdio::from(log2));
            }
        }
        crate::v15::configure_child_tree(&mut cmd);
        let mut child = cmd.spawn().map_err(|e| {
            BrowserError::crashed(format!("啟動 {} 失敗：{}", exe.path, e))
        })?;
        // 等 CDP 就緒（最多 20 秒），期間子程序死亡就誠實報錯
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            if cdp_reachable(port) {
                break;
            }
            if let Ok(Some(status)) = child.try_wait() {
                let tail = std::fs::read_to_string(&log_path)
                    .unwrap_or_default()
                    .lines()
                    .rev()
                    .take(5)
                    .collect::<Vec<_>>()
                    .join(" / ");
                let err = BrowserError::crashed(format!(
                    "瀏覽器啟動後立刻結束（{}）{}",
                    status,
                    if tail.is_empty() { String::new() } else { format!("：{}", tail.chars().take(300).collect::<String>()) }
                ));
                self.set_error(&err);
                return Err(err);
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                let err = BrowserError::timeout("瀏覽器啟動 20 秒內 CDP 未就緒".into());
                self.set_error(&err);
                return Err(err);
            }
            std::thread::sleep(Duration::from_millis(250));
        }
        {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            inner.child = Some(child);
            inner.port = Some(port);
            inner.headless = want_headless;
            inner.attached = false;
            inner.last_error.clear();
            inner.last_hint.clear();
            inner.known_downloads = self.scan_downloads();
        }
        self.write_runtime(port, want_headless, false);
        self.set_download_behavior(port);
        self.log_activity(
            "start",
            &format!("啟動 {}（{}，CDP 127.0.0.1:{}，獨立 profile）", exe.kind,
                     if want_headless { "headless" } else { "headed 可見視窗" }, port),
            true,
            source,
        );
        Ok(json!({"ok": true, "state": "running", "port": port, "headless": want_headless,
                  "browser": {"path": exe.path, "kind": exe.kind, "version": exe.version},
                  "profileDir": profile.display().to_string(),
                  "message": if want_headless { "瀏覽器已啟動（headless，看不到視窗；需要登入接管時請切 headed）" }
                             else { "瀏覽器已啟動（可見視窗，需要登入/驗證時你可以直接接管）" }}))
    }

    pub fn stop(&self, source: &str) -> BResult<Value> {
        let (port, attached) = {
            let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            (inner.port, inner.attached)
        };
        let Some(port) = port else {
            return Ok(json!({"ok": true, "state": "stopped", "message": "瀏覽器未啟動"}));
        };
        if attached {
            // attach 模式只解除連接，不關使用者的瀏覽器
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            inner.port = None;
            inner.attached = false;
            drop(inner);
            let _ = std::fs::remove_file(self.runtime_path());
            self.log_activity("stop", "解除 attach（未關閉使用者的瀏覽器）", true, source);
            return Ok(json!({"ok": true, "state": "stopped", "message": "已解除 attach（你的瀏覽器仍在執行）"}));
        }
        // 先請瀏覽器自己關（Browser.close），再 kill 子程序兜底
        if let Ok(version) = cdp_http(port, "GET", "/json/version") {
            if let Some(ws_url) = version["webSocketDebuggerUrl"].as_str() {
                if let Ok(mut cdp) = Cdp::connect_ws_url(ws_url) {
                    let _ = cdp.call("Browser.close", json!({}), Duration::from_secs(3));
                    cdp.ws.close();
                }
            }
        }
        {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(mut child) = inner.child.take() {
                std::thread::sleep(Duration::from_millis(300));
                if matches!(child.try_wait(), Ok(None)) {
                    let _ = crate::v15::kill_tree(&mut child);
                } else {
                    let _ = child.wait();
                }
            }
            inner.port = None;
            inner.active_tab.clear();
        }
        let _ = std::fs::remove_file(self.runtime_path());
        self.log_activity("stop", "關閉瀏覽器（登入狀態保留在獨立 profile）", true, source);
        Ok(json!({"ok": true, "state": "stopped", "message": "瀏覽器已關閉（登入狀態保留在獨立 profile，下次啟動還在）"}))
    }

    fn set_error(&self, err: &BrowserError) {
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.last_error = err.message.clone();
        inner.last_hint = err.hint.clone();
    }

    fn set_download_behavior(&self, port: u16) {
        let _ = std::fs::create_dir_all(self.downloads_dir());
        if let Ok(version) = cdp_http(port, "GET", "/json/version") {
            if let Some(ws_url) = version["webSocketDebuggerUrl"].as_str() {
                if let Ok(mut cdp) = Cdp::connect_ws_url(ws_url) {
                    if let Err(e) = cdp.call(
                        "Browser.setDownloadBehavior",
                        json!({"behavior": "allow",
                               "downloadPath": self.downloads_dir().display().to_string(),
                               "eventsEnabled": true}),
                        Duration::from_secs(5),
                    ) {
                        self.log_activity(
                            "download_behavior",
                            &format!("Browser.setDownloadBehavior 失敗（改靠 page-level）：{}", e.message),
                            false,
                            "system",
                        );
                    }
                    cdp.ws.close();
                }
            }
        }
    }

    /// 確保瀏覽器在跑（死亡自動重啟一次）；回傳 CDP port
    fn ensure_running(&self, source: &str) -> BResult<u16> {
        {
            let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(port) = inner.port {
                if cdp_reachable(port) {
                    return Ok(port);
                }
            }
        }
        let was_running = self.inner.lock().unwrap_or_else(|e| e.into_inner()).port.is_some();
        if was_running {
            self.log_activity("restart", "瀏覽器已結束或無回應，自動重啟", true, source);
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            inner.port = None;
            // v0.15 S-5：先整樹 kill 再丟 handle，卡死瀏覽器不變孤兒佔 profile
            if let Some(mut old) = inner.child.take() {
                drop(inner);
                let _ = crate::v15::kill_tree(&mut old);
            }
        }
        let headless = {
            let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if was_running { Some(inner.headless) } else { None }
        };
        let v = self.start(headless, source)?;
        v["port"].as_u64().map(|p| p as u16).ok_or_else(|| {
            BrowserError::crashed("瀏覽器啟動後拿不到 CDP port".into())
        })
    }

    fn list_tabs(&self, port: u16) -> BResult<Vec<Value>> {
        let list = cdp_http(port, "GET", "/json/list")?;
        let active = self.inner.lock().unwrap_or_else(|e| e.into_inner()).active_tab.clone();
        let mut tabs: Vec<Value> = list
            .as_array()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .filter(|t| t["type"].as_str() == Some("page"))
            .map(|t| {
                json!({"id": t["id"], "title": t["title"],
                       "url": url_for_log(t["url"].as_str().unwrap_or("")),
                       "active": t["id"].as_str() == Some(active.as_str())})
            })
            .collect();
        if !tabs.iter().any(|t| t["active"].as_bool().unwrap_or(false)) {
            if let Some(first) = tabs.first_mut() {
                first["active"] = json!(true);
            }
        }
        Ok(tabs)
    }

    /// 找要操作的 page target（指定 tabId > active > 第一個 page）
    fn target(&self, port: u16, tab_id: Option<&str>) -> BResult<Value> {
        let list = cdp_http(port, "GET", "/json/list")?;
        let pages: Vec<Value> = list
            .as_array()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .filter(|t| t["type"].as_str() == Some("page"))
            .collect();
        if pages.is_empty() {
            // 沒有分頁就開一個 about:blank
            return self.new_tab_raw(port, "about:blank");
        }
        if let Some(id) = tab_id.filter(|s| !s.is_empty()) {
            if let Some(t) = pages.iter().find(|t| t["id"].as_str() == Some(id)) {
                return Ok(t.clone());
            }
            return Err(BrowserError::bad_request(format!("找不到分頁 {}", id)));
        }
        let active = self.inner.lock().unwrap_or_else(|e| e.into_inner()).active_tab.clone();
        if let Some(t) = pages.iter().find(|t| t["id"].as_str() == Some(active.as_str())) {
            return Ok(t.clone());
        }
        Ok(pages[0].clone())
    }

    fn new_tab_raw(&self, port: u16, url: &str) -> BResult<Value> {
        let path = format!("/json/new?{}", url_encode(url));
        // 新版 Chrome 要求 PUT，舊版 GET；先 PUT 失敗再 GET
        let target = cdp_http(port, "PUT", &path).or_else(|_| cdp_http(port, "GET", &path))?;
        if let Some(id) = target["id"].as_str() {
            self.inner.lock().unwrap_or_else(|e| e.into_inner()).active_tab = id.to_string();
        }
        Ok(target)
    }

    pub fn current_url(&self) -> Option<String> {
        let port = self.inner.lock().unwrap_or_else(|e| e.into_inner()).port?;
        if !cdp_reachable(port) {
            return None;
        }
        self.target(port, None)
            .ok()
            .and_then(|t| t["url"].as_str().map(|s| s.to_string()))
    }

    pub fn set_permission(&self, host: &str, permission: Option<&str>) -> BResult<Value> {
        let host = host.trim().to_lowercase();
        if host.is_empty() {
            return Err(BrowserError::bad_request("host 不可為空".into()));
        }
        let mut cfg = load_config(&self.home);
        match permission {
            Some(p) => {
                let p = p.to_lowercase();
                if !["allow", "ask", "deny"].contains(&p.as_str()) {
                    return Err(BrowserError::bad_request(format!("權限只能是 allow/ask/deny，收到 {}", p)));
                }
                cfg.sites.insert(host.clone(), p.clone());
                save_config(&self.home, &cfg).map_err(BrowserError::bad_request)?;
                self.log_activity("permission", &format!("{} → {}", host, p), true, "user");
            }
            None => {
                cfg.sites.remove(&host);
                save_config(&self.home, &cfg).map_err(BrowserError::bad_request)?;
                self.log_activity("permission", &format!("撤銷 {} 的權限設定（回到預設 ask）", host), true, "user");
            }
        }
        Ok(json!({"ok": true, "sites": cfg.sites}))
    }

    pub fn update_config(&self, patch: &Value) -> BResult<Value> {
        let mut cfg = load_config(&self.home);
        if let Some(v) = patch["headless"].as_bool() {
            cfg.headless = v;
        }
        if let Some(v) = patch["evaluate"].as_str() {
            if !["ask", "off", "allow"].contains(&v) {
                return Err(BrowserError::bad_request("evaluate 只能是 ask/off/allow".into()));
            }
            cfg.evaluate = v.to_string();
        }
        if let Some(v) = patch["browserPath"].as_str() {
            cfg.browser_path = v.trim().to_string();
        }
        if let Some(v) = patch["attach"].as_str() {
            let v = v.trim();
            if !v.is_empty() {
                validate_attach(v)?;
            }
            cfg.attach = v.to_string();
        }
        save_config(&self.home, &cfg).map_err(BrowserError::bad_request)?;
        self.invalidate_detected();
        Ok(json!({"ok": true, "headless": cfg.headless, "evaluate": cfg.evaluate,
                  "browserPath": cfg.browser_path, "attach": cfg.attach}))
    }

    /// 執行一個瀏覽器動作（原始執行；per-site/evaluate/upload 核准閘門在 app 層，
    /// password/結帳接管守門在這裡）。source: agent | user | cli
    pub fn action(&self, action: &str, params: &Value, source: &str) -> BResult<Value> {
        let downloads_before = self.scan_downloads();
        let result = self.action_inner(action, params, source);
        match &result {
            Ok(v) => {
                let detail = v["activityDetail"].as_str().unwrap_or(action).to_string();
                self.log_activity(action, &detail, true, source);
            }
            Err(e) => {
                self.log_activity(action, &format!("失敗：{}", e.message), false, source);
                if e.kind != "takeover" && e.kind != "denied" {
                    self.set_error(e);
                }
            }
        }
        let mut result = result?;
        // 下載偵測：新完成的檔案進 Library 並告知
        if matches!(action, "navigate" | "open" | "click") {
            std::thread::sleep(Duration::from_millis(400));
            let after = self.scan_downloads();
            let new_files: Vec<&String> =
                after.iter().filter(|f| !downloads_before.contains(f)).collect();
            if !new_files.is_empty() {
                let names: Vec<String> = new_files.iter().map(|s| s.to_string()).collect();
                self.log_activity(
                    "download",
                    &format!("下載完成進 Library：{}", names.join("、")),
                    true,
                    source,
                );
                result["downloads"] = json!(names
                    .iter()
                    .map(|n| format!("workspace/library/downloads/{}", n))
                    .collect::<Vec<_>>());
                result["downloadNote"] =
                    json!("檔案已下載到 Library（workspace/library/downloads/），可在 Library 分頁查看。");
            }
        }
        if let Some(obj) = result.as_object_mut() {
            obj.remove("activityDetail");
        }
        Ok(result)
    }

    fn action_inner(&self, action: &str, params: &Value, source: &str) -> BResult<Value> {
        match action {
            "status" => Ok(self.status_json()),
            "start" => self.start(params["headless"].as_bool(), source),
            "stop" | "close_browser" => self.stop(source),
            "tabs" => {
                let port = self.ensure_running(source)?;
                Ok(json!({"ok": true, "tabs": self.list_tabs(port)?,
                          "activityDetail": "列出分頁"}))
            }
            "new_tab" => {
                let port = self.ensure_running(source)?;
                let url = params["url"].as_str().unwrap_or("about:blank");
                let t = self.new_tab_raw(port, url)?;
                Ok(json!({"ok": true, "tab": {"id": t["id"], "title": t["title"], "url": t["url"]},
                          "activityDetail": format!("開新分頁 {}", url_for_log(url))}))
            }
            "close_tab" | "close" => {
                let port = self.ensure_running(source)?;
                let target = self.target(port, params["tabId"].as_str())?;
                let id = target["id"].as_str().unwrap_or("").to_string();
                let url = target["url"].as_str().unwrap_or("").to_string();
                cdp_http(port, "GET", &format!("/json/close/{}", id))?;
                let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
                if inner.active_tab == id {
                    inner.active_tab.clear();
                }
                Ok(json!({"ok": true, "closedTab": id,
                          "activityDetail": format!("關閉分頁 {}", url_for_log(&url))}))
            }
            "activate_tab" => {
                let port = self.ensure_running(source)?;
                let id = params["tabId"].as_str().unwrap_or("");
                if id.is_empty() {
                    return Err(BrowserError::bad_request("需要 tabId".into()));
                }
                cdp_http(port, "GET", &format!("/json/activate/{}", id))?;
                self.inner.lock().unwrap_or_else(|e| e.into_inner()).active_tab = id.to_string();
                Ok(json!({"ok": true, "activeTab": id, "activityDetail": "切換分頁"}))
            }
            "open" | "navigate" => {
                let url = params["url"].as_str().unwrap_or("").trim().to_string();
                if url.is_empty() {
                    return Err(BrowserError::bad_request("需要 url".into()));
                }
                let url = normalize_url(&url);
                let port = self.ensure_running(source)?;
                self.set_download_behavior(port);
                let target = if params["newTab"].as_bool().unwrap_or(false) {
                    self.new_tab_raw(port, "about:blank")?
                } else {
                    self.target(port, params["tabId"].as_str())?
                };
                let mut cdp = self.connect_target(&target)?;
                self.page_download_behavior(&mut cdp);
                let nav = cdp.call("Page.navigate", json!({"url": url}), Duration::from_secs(30))?;
                if let Some(err_text) = nav["errorText"].as_str().filter(|s| !s.is_empty()) {
                    return Err(BrowserError::new(
                        "navigation_failed",
                        format!("導航失敗：{}（{}）", err_text, url_for_log(&url)),
                        "檢查網址是否正確、公司內網是否連得到該站；需要 VPN/內網權限的站先確認網路。",
                    ));
                }
                let loaded = cdp.wait_load(Duration::from_secs(20));
                let info = cdp.eval_json(&page_info_js(), Duration::from_secs(5)).unwrap_or(json!({}));
                self.save_console(&cdp);
                let mut out = json!({
                    "ok": true, "url": info["url"], "title": info["title"],
                    "loaded": loaded, "hasPassword": info["hasPassword"],
                    "isCheckout": info["isCheckout"],
                    "activityDetail": format!("導航到 {}", url_for_log(&url)),
                });
                if info["hasPassword"].as_bool().unwrap_or(false) {
                    out["takeoverHint"] = json!("此頁有密碼欄位（登入頁）：agent 不輸入密碼。需要登入時請使用者在可見視窗接管輸入，完成後再 extract。");
                }
                if info["isCheckout"].as_bool().unwrap_or(false) {
                    out["takeoverHint"] = json!("此頁看起來是結帳/付款頁：agent 停下不操作，請使用者接管完成付款。");
                }
                if !loaded {
                    out["warning"] = json!("頁面 20 秒內未完全載入（可能還在載入或被擋）；先 extract/screenshot 看現況。");
                }
                Ok(out)
            }
            "extract" => {
                let port = self.ensure_running(source)?;
                let target = self.target(port, params["tabId"].as_str())?;
                let mut cdp = self.connect_target(&target)?;
                let js = EXTRACT_JS.replace("__CHECKOUT__", CHECKOUT_JS);
                let mut v = cdp.eval_json(&js, Duration::from_secs(15))?;
                self.save_console(&cdp);
                v["ok"] = json!(true);
                v["console"] = json!(cdp.console);
                v["activityDetail"] = json!(format!(
                    "擷取頁面文字 {}",
                    url_for_log(v["url"].as_str().unwrap_or(""))
                ));
                Ok(v)
            }
            "screenshot" => {
                let port = self.ensure_running(source)?;
                let target = self.target(port, params["tabId"].as_str())?;
                let mut cdp = self.connect_target(&target)?;
                let full = params["fullPage"].as_bool().unwrap_or(false);
                // 可指定 viewport 尺寸（UI 截圖/響應式檢查用）
                let (w, h) = (params["width"].as_i64(), params["height"].as_i64());
                if let (Some(w), Some(h)) = (w, h) {
                    let _ = cdp.call(
                        "Emulation.setDeviceMetricsOverride",
                        json!({"width": w, "height": h, "deviceScaleFactor": 1, "mobile": false}),
                        Duration::from_secs(5),
                    );
                    std::thread::sleep(Duration::from_millis(400));
                }
                let r = cdp.call(
                    "Page.captureScreenshot",
                    json!({"format": "png", "captureBeyondViewport": full, "fromSurface": true}),
                    Duration::from_secs(25),
                )?;
                if w.is_some() && h.is_some() {
                    let _ = cdp.call(
                        "Emulation.clearDeviceMetricsOverride",
                        json!({}),
                        Duration::from_secs(5),
                    );
                }
                let data = r["data"].as_str().unwrap_or("");
                let png = base64_decode(data)
                    .map_err(|e| BrowserError::crashed(format!("截圖資料解碼失敗：{}", e)))?;
                if png.len() < 8 || &png[..8] != b"\x89PNG\r\n\x1a\n" {
                    return Err(BrowserError::crashed("截圖回傳不是 PNG".into()));
                }
                let info = cdp.eval_json(&page_info_js(), Duration::from_secs(5)).unwrap_or(json!({}));
                self.save_console(&cdp);
                let dir = self.home.join("workspace/library");
                std::fs::create_dir_all(&dir).ok();
                let name = format!("browser-screenshot-{}.png", util::now_ms());
                let path = dir.join(&name);
                std::fs::write(&path, &png)
                    .map_err(|e| BrowserError::crashed(format!("截圖存檔失敗：{}", e)))?;
                Ok(json!({
                    "ok": true, "path": path.display().to_string(),
                    "libraryPath": format!("workspace/library/{}", name),
                    "bytes": png.len(), "url": info["url"], "title": info["title"],
                    "note": "截圖已存 Library；agent 看不到圖片內容，請引用 extract 的實際文字，不要捏造畫面。",
                    "activityDetail": format!("截圖 {}（{} bytes）", name, png.len()),
                }))
            }
            "click" => {
                let selector = params["selector"].as_str().unwrap_or("").to_string();
                let text = params["text"].as_str().unwrap_or("").to_string();
                if selector.is_empty() && text.is_empty() {
                    return Err(BrowserError::bad_request("click 需要 selector 或 text".into()));
                }
                let port = self.ensure_running(source)?;
                let target = self.target(port, params["tabId"].as_str())?;
                let mut cdp = self.connect_target(&target)?;
                self.page_download_behavior(&mut cdp);
                self.guard_checkout(&mut cdp, "click")?;
                let js = format!(
                    r#"(function(){{ {checkout}
                      var el=null;
                      var sel={sel}, txt={txt};
                      if(sel) el=document.querySelector(sel);
                      if(!el&&txt){{
                        var cands=[].slice.call(document.querySelectorAll('a,button,[role="button"],input[type="submit"],input[type="button"]'));
                        el=cands.find(function(e){{return ((e.innerText||e.value||'')+'').trim()===txt}})
                          ||cands.find(function(e){{return ((e.innerText||e.value||'')+'').indexOf(txt)>=0}});
                      }}
                      if(!el) return JSON.stringify({{ok:false,error:'找不到元素（selector/text 都沒命中）'}});
                      if(__meowseSensitive(el)) return JSON.stringify({{ok:false,needsTakeover:true,error:'目標是密碼/信用卡/驗證碼欄位'}});
                      el.scrollIntoView({{block:'center'}});
                      var label=((el.innerText||el.value||el.tagName)+'') .trim().slice(0,80);
                      el.click();
                      return JSON.stringify({{ok:true,tag:el.tagName.toLowerCase(),text:label,url:location.href}});
                    }})()"#,
                    checkout = CHECKOUT_JS,
                    sel = serde_json::to_string(&selector).unwrap(),
                    txt = serde_json::to_string(&text).unwrap(),
                );
                let v = cdp.eval_json(&js, Duration::from_secs(10))?;
                self.check_takeover(&v)?;
                if v["ok"].as_bool() != Some(true) {
                    return Err(BrowserError::bad_request(
                        v["error"].as_str().unwrap_or("click 失敗").to_string(),
                    ));
                }
                // click 可能觸發導航，等一下再回報新 URL
                std::thread::sleep(Duration::from_millis(600));
                let info = cdp.eval_json(&page_info_js(), Duration::from_secs(5)).unwrap_or(json!({}));
                self.save_console(&cdp);
                Ok(json!({"ok": true, "clicked": v["text"], "tag": v["tag"],
                          "url": info["url"], "title": info["title"],
                          "hasPassword": info["hasPassword"], "isCheckout": info["isCheckout"],
                          "activityDetail": format!("點擊「{}」", v["text"].as_str().unwrap_or(""))}))
            }
            "type" => {
                let selector = params["selector"].as_str().unwrap_or("").to_string();
                let value = params["value"].as_str().unwrap_or("").to_string();
                if selector.is_empty() {
                    return Err(BrowserError::bad_request("type 需要 selector（先 browser_extract 看元素清單）".into()));
                }
                let port = self.ensure_running(source)?;
                let target = self.target(port, params["tabId"].as_str())?;
                let mut cdp = self.connect_target(&target)?;
                self.guard_checkout(&mut cdp, "type")?;
                let clear = params["clear"].as_bool().unwrap_or(true);
                let js = format!(
                    r#"(function(){{ {checkout}
                      var el=document.querySelector({sel});
                      if(!el) return JSON.stringify({{ok:false,error:'找不到元素：'+{sel}}});
                      if(__meowseSensitive(el)) return JSON.stringify({{ok:false,needsTakeover:true,
                        error:'目標是密碼/信用卡/驗證碼欄位（type='+(el.getAttribute('type')||'')+'），agent 絕不輸入'}});
                      el.scrollIntoView({{block:'center'}});el.focus();
                      var val={val};
                      if(el.isContentEditable){{ el.textContent=val; }}
                      else {{
                        var proto=el.tagName==='TEXTAREA'?HTMLTextAreaElement.prototype:HTMLInputElement.prototype;
                        var setter=Object.getOwnPropertyDescriptor(proto,'value');
                        var next={clear}?val:(el.value+val);
                        if(setter&&setter.set) setter.set.call(el,next); else el.value=next;
                      }}
                      el.dispatchEvent(new Event('input',{{bubbles:true}}));
                      el.dispatchEvent(new Event('change',{{bubbles:true}}));
                      return JSON.stringify({{ok:true,tag:el.tagName.toLowerCase(),
                        type:(el.getAttribute('type')||''),length:val.length,url:location.href}});
                    }})()"#,
                    checkout = CHECKOUT_JS,
                    sel = serde_json::to_string(&selector).unwrap(),
                    val = serde_json::to_string(&value).unwrap(),
                    clear = clear,
                );
                let v = cdp.eval_json(&js, Duration::from_secs(10))?;
                self.check_takeover(&v)?;
                if v["ok"].as_bool() != Some(true) {
                    return Err(BrowserError::bad_request(
                        v["error"].as_str().unwrap_or("type 失敗").to_string(),
                    ));
                }
                self.save_console(&cdp);
                // activity 不記輸入內容，只記長度
                Ok(json!({"ok": true, "typed": v["length"], "selector": selector,
                          "activityDetail": format!("輸入 {} 字到 {}", value.chars().count(), selector)}))
            }
            "select" => {
                let selector = params["selector"].as_str().unwrap_or("").to_string();
                let value = params["value"].as_str().unwrap_or("").to_string();
                if selector.is_empty() || value.is_empty() {
                    return Err(BrowserError::bad_request("select 需要 selector 與 value（選項 value 或文字）".into()));
                }
                let port = self.ensure_running(source)?;
                let target = self.target(port, params["tabId"].as_str())?;
                let mut cdp = self.connect_target(&target)?;
                self.guard_checkout(&mut cdp, "select")?;
                let js = format!(
                    r#"(function(){{
                      var el=document.querySelector({sel});
                      if(!el||el.tagName!=='SELECT') return JSON.stringify({{ok:false,error:'找不到 select 元素'}});
                      var want={val};var hit=null;
                      [].slice.call(el.options).forEach(function(o){{
                        if(o.value===want||o.text.trim()===want) hit=o;
                      }});
                      if(!hit) return JSON.stringify({{ok:false,error:'沒有這個選項：'+want,
                        options:[].slice.call(el.options).map(function(o){{return o.text.trim()}}).slice(0,30)}});
                      el.value=hit.value;
                      el.dispatchEvent(new Event('input',{{bubbles:true}}));
                      el.dispatchEvent(new Event('change',{{bubbles:true}}));
                      return JSON.stringify({{ok:true,value:hit.value,text:hit.text.trim()}});
                    }})()"#,
                    sel = serde_json::to_string(&selector).unwrap(),
                    val = serde_json::to_string(&value).unwrap(),
                );
                let v = cdp.eval_json(&js, Duration::from_secs(10))?;
                if v["ok"].as_bool() != Some(true) {
                    return Err(BrowserError::bad_request(format!(
                        "{}（可用選項：{}）",
                        v["error"].as_str().unwrap_or("select 失敗"),
                        v["options"].to_string()
                    )));
                }
                Ok(json!({"ok": true, "selected": v["text"], "value": v["value"],
                          "activityDetail": format!("選擇「{}」", v["text"].as_str().unwrap_or(""))}))
            }
            "scroll" => {
                let port = self.ensure_running(source)?;
                let target = self.target(port, params["tabId"].as_str())?;
                let mut cdp = self.connect_target(&target)?;
                let selector = params["selector"].as_str().unwrap_or("");
                let dy = params["dy"].as_i64().unwrap_or(600);
                let js = if !selector.is_empty() {
                    format!(
                        "(function(){{var el=document.querySelector({});if(!el)return JSON.stringify({{ok:false,error:'找不到元素'}});el.scrollIntoView({{block:'center'}});return JSON.stringify({{ok:true,scrollY:window.scrollY}});}})()",
                        serde_json::to_string(selector).unwrap()
                    )
                } else {
                    format!(
                        "(function(){{window.scrollBy(0,{});return JSON.stringify({{ok:true,scrollY:window.scrollY}});}})()",
                        dy
                    )
                };
                let v = cdp.eval_json(&js, Duration::from_secs(10))?;
                if v["ok"].as_bool() != Some(true) {
                    return Err(BrowserError::bad_request(v["error"].as_str().unwrap_or("scroll 失敗").into()));
                }
                Ok(json!({"ok": true, "scrollY": v["scrollY"], "activityDetail": "捲動頁面"}))
            }
            "key" => {
                let key = params["key"].as_str().unwrap_or("").to_string();
                if key.is_empty() {
                    return Err(BrowserError::bad_request("key 需要 key（如 Enter/Tab/Escape/ArrowDown）".into()));
                }
                let port = self.ensure_running(source)?;
                let target = self.target(port, params["tabId"].as_str())?;
                let mut cdp = self.connect_target(&target)?;
                self.guard_checkout(&mut cdp, "key")?;
                let code = key_code(&key);
                let mut down = json!({"type": "keyDown", "key": key, "code": code});
                if key == "Enter" {
                    down["text"] = json!("\r");
                }
                cdp.call("Input.dispatchKeyEvent", down, Duration::from_secs(5))?;
                cdp.call(
                    "Input.dispatchKeyEvent",
                    json!({"type": "keyUp", "key": key, "code": code}),
                    Duration::from_secs(5),
                )?;
                std::thread::sleep(Duration::from_millis(400));
                let info = cdp.eval_json(&page_info_js(), Duration::from_secs(5)).unwrap_or(json!({}));
                Ok(json!({"ok": true, "key": key, "url": info["url"], "title": info["title"],
                          "activityDetail": format!("按鍵 {}", key)}))
            }
            "evaluate" => {
                let expression = params["expression"].as_str().unwrap_or("").to_string();
                if expression.trim().is_empty() {
                    return Err(BrowserError::bad_request("evaluate 需要 expression".into()));
                }
                evaluate_guard(&expression)?;
                let port = self.ensure_running(source)?;
                let target = self.target(port, params["tabId"].as_str())?;
                let mut cdp = self.connect_target(&target)?;
                let v = cdp.eval(&expression, Duration::from_secs(15))?;
                self.save_console(&cdp);
                let text = match &v {
                    Value::String(s) => s.clone(),
                    Value::Null => "null".into(),
                    other => other.to_string(),
                };
                let truncated = text.chars().count() > 8000;
                Ok(json!({"ok": true,
                          "result": text.chars().take(8000).collect::<String>(),
                          "truncated": truncated,
                          "activityDetail": format!("evaluate（{} 字 expression）", expression.chars().count())}))
            }
            "upload" => {
                // 上傳需核准（app 層 ask 卡）；這裡只做執行
                let selector = params["selector"].as_str().unwrap_or("").to_string();
                let path = params["path"].as_str().unwrap_or("").to_string();
                if selector.is_empty() || path.is_empty() {
                    return Err(BrowserError::bad_request("upload 需要 selector 與本機檔案 path".into()));
                }
                if !Path::new(&path).is_file() {
                    return Err(BrowserError::bad_request(format!("上傳檔案不存在：{}", path)));
                }
                let port = self.ensure_running(source)?;
                let target = self.target(port, params["tabId"].as_str())?;
                let mut cdp = self.connect_target(&target)?;
                self.guard_checkout(&mut cdp, "upload")?;
                cdp.call("DOM.enable", json!({}), Duration::from_secs(5))?;
                let doc = cdp.call("DOM.getDocument", json!({"depth": 0}), Duration::from_secs(5))?;
                let root_id = doc["root"]["nodeId"].as_i64().unwrap_or(0);
                let found = cdp.call(
                    "DOM.querySelector",
                    json!({"nodeId": root_id, "selector": selector}),
                    Duration::from_secs(5),
                )?;
                let node_id = found["nodeId"].as_i64().unwrap_or(0);
                if node_id == 0 {
                    return Err(BrowserError::bad_request(format!("找不到上傳欄位：{}", selector)));
                }
                cdp.call(
                    "DOM.setFileInputFiles",
                    json!({"nodeId": node_id, "files": [path]}),
                    Duration::from_secs(10),
                )?;
                let file_name = Path::new(&path)
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default();
                Ok(json!({"ok": true, "uploaded": file_name,
                          "activityDetail": format!("上傳檔案 {}", file_name)}))
            }
            other => Err(BrowserError::bad_request(format!("未知瀏覽器動作：{}", other))),
        }
    }

    fn connect_target(&self, target: &Value) -> BResult<Cdp> {
        let ws_url = target["webSocketDebuggerUrl"].as_str().ok_or_else(|| {
            BrowserError::crashed("分頁沒有 webSocketDebuggerUrl（可能已關閉）".into())
        })?;
        let mut cdp = Cdp::connect_ws_url(ws_url)?;
        cdp.enable();
        if let Some(id) = target["id"].as_str() {
            self.inner.lock().unwrap_or_else(|e| e.into_inner()).active_tab = id.to_string();
        }
        Ok(cdp)
    }

    /// page-level 下載行為（Browser-level 在某些 Chrome 版本不生效，雙保險）
    fn page_download_behavior(&self, cdp: &mut Cdp) {
        let _ = std::fs::create_dir_all(self.downloads_dir());
        let _ = cdp.call(
            "Page.setDownloadBehavior",
            json!({"behavior": "allow",
                   "downloadPath": self.downloads_dir().display().to_string()}),
            Duration::from_secs(5),
        );
    }

    fn save_console(&self, cdp: &Cdp) {
        if !cdp.console.is_empty() {
            self.inner.lock().unwrap_or_else(|e| e.into_inner()).console = cdp.console.clone();
        }
    }

    /// 結帳頁守門：click/type/select/key/upload 前檢查
    fn guard_checkout(&self, cdp: &mut Cdp, action: &str) -> BResult<()> {
        let info = cdp.eval_json(&page_info_js(), Duration::from_secs(5)).unwrap_or(json!({}));
        if info["isCheckout"].as_bool().unwrap_or(false) {
            return Err(BrowserError::takeover(format!(
                "目前是結帳/付款頁（{}），agent 停下不執行 {}，請使用者接管完成付款",
                url_for_log(info["url"].as_str().unwrap_or("")),
                action
            )));
        }
        Ok(())
    }

    fn check_takeover(&self, v: &Value) -> BResult<()> {
        if v["needsTakeover"].as_bool().unwrap_or(false) {
            return Err(BrowserError::takeover(
                v["error"].as_str().unwrap_or("需要使用者接管").to_string(),
            ));
        }
        Ok(())
    }
}

pub fn normalize_url(url: &str) -> String {
    let u = url.trim();
    if u.contains("://") || u.starts_with("data:") || u.starts_with("about:") || u.starts_with("file:") {
        u.to_string()
    } else {
        // 沒寫 scheme：localhost/內網 IP 用 http，其餘 https
        let host = url_host(&format!("http://{}", u));
        if is_local_host(&host) || host.chars().all(|c| c.is_ascii_digit() || c == '.') {
            format!("http://{}", u)
        } else {
            format!("https://{}", u)
        }
    }
}

fn key_code(key: &str) -> String {
    match key {
        "Enter" => "Enter".into(),
        "Tab" => "Tab".into(),
        "Escape" => "Escape".into(),
        "Backspace" => "Backspace".into(),
        "Delete" => "Delete".into(),
        "ArrowUp" | "ArrowDown" | "ArrowLeft" | "ArrowRight" => key.into(),
        "PageUp" | "PageDown" | "Home" | "End" => key.into(),
        " " => "Space".into(),
        other if other.chars().count() == 1 => {
            let c = other.chars().next().unwrap();
            if c.is_ascii_alphabetic() {
                format!("Key{}", c.to_ascii_uppercase())
            } else if c.is_ascii_digit() {
                format!("Digit{}", c)
            } else {
                other.into()
            }
        }
        other => other.into(),
    }
}

// ---------------------------------------------------------------------------
// 單元測試
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha1_and_base64_known_vectors() {
        // RFC 3174 / RFC 6455 範例
        let digest = sha1(b"abc");
        let hex: String = digest.iter().map(|b| format!("{:02x}", b)).collect();
        assert_eq!(hex, "a9993e364706816aba3e25717850c26c9cd0d89d");
        let accept = base64_encode(&sha1(b"dGhlIHNhbXBsZSBub25jZQ==258EAFA5-E914-47DA-95CA-C5AB0DC85B11"));
        assert_eq!(accept, "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=");
        assert_eq!(base64_encode(b"hello"), "aGVsbG8=");
        assert_eq!(base64_decode("aGVsbG8=").unwrap(), b"hello");
        assert_eq!(base64_decode(&base64_encode(&[0u8, 1, 2, 250, 251, 252])).unwrap(),
                   vec![0, 1, 2, 250, 251, 252]);
        assert!(base64_decode("!!!").is_err());
    }

    #[test]
    fn ws_frame_roundtrip_masking_and_lengths() {
        // 小 payload + masking
        let frame = encode_frame(1, b"hello", Some([1, 2, 3, 4]));
        assert_eq!(frame[1] & 0x80, 0x80, "client frame 必須 masking");
        let (decoded, consumed) = decode_frame(&frame).unwrap();
        assert_eq!(consumed, frame.len());
        assert!(decoded.fin);
        assert_eq!(decoded.opcode, 1);
        assert_eq!(decoded.payload, b"hello");
        // 中 payload（126 擴展長度）不 masking（server 方向）
        let payload = vec![b'x'; 300];
        let frame = encode_frame(2, &payload, None);
        let (decoded, _) = decode_frame(&frame).unwrap();
        assert_eq!(decoded.payload.len(), 300);
        // 大 payload（127 擴展長度）+ masking
        let payload = vec![b'y'; 70_000];
        let frame = encode_frame(1, &payload, Some([9, 8, 7, 6]));
        let (decoded, consumed) = decode_frame(&frame).unwrap();
        assert_eq!(consumed, frame.len());
        assert_eq!(decoded.payload, payload);
        // 資料不足回 None
        assert!(decode_frame(&frame[..10]).is_none());
        assert!(decode_frame(&[]).is_none());
    }

    #[test]
    fn ws_fragmentation_and_ping_pong_frames() {
        // 手工組 fragmented message：text(fin=0,"hel") + continuation(fin=1,"lo") + ping
        let mut f1 = encode_frame(1, b"hel", None);
        f1[0] &= 0x7f; // fin=0
        let f2 = encode_frame(0, b"lo", None);
        let ping = encode_frame(9, b"hb", None);
        let pong = encode_frame(10, b"hb", Some([1, 1, 1, 1]));
        let mut buf = Vec::new();
        buf.extend_from_slice(&f1);
        buf.extend_from_slice(&ping);
        buf.extend_from_slice(&f2);
        let (a, n) = decode_frame(&buf).unwrap();
        assert!(!a.fin && a.opcode == 1 && a.payload == b"hel");
        buf.drain(..n);
        let (b, n) = decode_frame(&buf).unwrap();
        assert_eq!(b.opcode, 9);
        assert_eq!(b.payload, b"hb");
        buf.drain(..n);
        let (c, _) = decode_frame(&buf).unwrap();
        assert!(c.fin && c.opcode == 0 && c.payload == b"lo");
        // pong 回應 frame 可解
        let (p, _) = decode_frame(&pong).unwrap();
        assert_eq!(p.opcode, 10);
        assert_eq!(p.payload, b"hb");
    }

    #[test]
    fn permission_defaults_and_explicit() {
        let mut cfg = BrowserConfig::default();
        // 新網域預設 ask
        assert_eq!(permission_for_url(&cfg, "https://example.com/a").1, "ask");
        assert_eq!(permission_for_url(&cfg, "https://sub.example.com:8443/a").0, "sub.example.com");
        // localhost / data / about 預設 allow
        assert_eq!(permission_for_url(&cfg, "http://127.0.0.1:8080/x").1, "allow");
        assert_eq!(permission_for_url(&cfg, "http://localhost/x").1, "allow");
        assert_eq!(permission_for_url(&cfg, "data:text/html,hi").1, "allow");
        assert_eq!(permission_for_url(&cfg, "about:blank").1, "allow");
        // 明確設定優先（含 localhost deny 也照擋）
        cfg.sites.insert("example.com".into(), "allow".into());
        cfg.sites.insert("127.0.0.1".into(), "deny".into());
        assert_eq!(permission_for_url(&cfg, "https://example.com/").1, "allow");
        assert_eq!(permission_for_url(&cfg, "http://127.0.0.1:9/").1, "deny");
    }

    #[test]
    fn password_and_sensitive_detection() {
        assert!(is_sensitive_field("password", "", "", ""));
        assert!(is_sensitive_field("text", "cc-number", "", ""));
        assert!(is_sensitive_field("text", "one-time-code", "", ""));
        assert!(is_sensitive_field("text", "", "user_password", ""));
        assert!(is_sensitive_field("tel", "", "", "cardNumber"));
        assert!(!is_sensitive_field("text", "username", "user", "user"));
        assert!(!is_sensitive_field("email", "email", "email", ""));
        assert!(!is_sensitive_field("search", "", "q", ""));
    }

    #[test]
    fn evaluate_guard_blocks_storage() {
        assert!(evaluate_guard("document.cookie").is_err());
        assert!(evaluate_guard("localStorage.getItem('x')").is_err());
        assert!(evaluate_guard("window.sessionStorage.length").is_err());
        assert!(evaluate_guard("indexedDB.open('db')").is_err());
        assert!(evaluate_guard("document . cookie").is_err());
        assert!(evaluate_guard("document.title").is_ok());
        assert!(evaluate_guard("document.querySelectorAll('a').length").is_ok());
    }

    #[test]
    fn attach_only_localhost() {
        assert_eq!(validate_attach("127.0.0.1:9222").unwrap(), ("127.0.0.1".into(), 9222));
        assert!(validate_attach("localhost:9222").is_ok());
        assert!(validate_attach("[::1]:9222").is_ok());
        assert!(validate_attach("192.168.1.10:9222").is_err());
        assert!(validate_attach("example.com:9222").is_err());
        assert!(validate_attach("9222").is_err());
    }

    #[test]
    fn url_host_and_log_scrubbing() {
        assert_eq!(url_host("https://User@Example.COM:443/a?b=1"), "example.com");
        assert_eq!(url_host("http://[::1]:8080/"), "::1");
        assert_eq!(url_host("data:text/html,x"), "data");
        assert_eq!(url_for_log("https://example.com/a?token=secret#x"), "https://example.com/a");
        assert_eq!(normalize_url("example.com"), "https://example.com");
        assert_eq!(normalize_url("127.0.0.1:8080/x"), "http://127.0.0.1:8080/x");
        assert_eq!(normalize_url("https://example.com"), "https://example.com");
    }
}
