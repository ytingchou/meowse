// Phase3 拆分：自 src/browser.rs 機械搬移，行為不變。
#[allow(unused_imports)]
use super::*;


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
    pub(super) fn new(kind: &str, message: String, hint: &str) -> Self {
        BrowserError { kind: kind.into(), message, hint: hint.into() }
    }
    pub(super) fn not_found(message: String) -> Self {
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
    pub(super) fn crashed(message: String) -> Self {
        Self::new("browser_crashed", message, "到瀏覽器分頁重新啟動；若一直失敗，看資料目錄 browser.log 最後幾行。")
    }
    pub(super) fn bad_request(message: String) -> Self {
        Self::new("bad_request", message, "檢查參數（url/selector/text）後再試；先用 meowse_browser_extract 看元素清單與 selector。")
    }
    pub(crate) fn to_json(&self) -> Value {
        json!({"ok": false, "error": self.message, "errorKind": self.kind, "hint": self.hint})
    }
}


impl std::fmt::Display for BrowserError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}（{}）", self.message, self.hint)
    }
}


pub(super) type BResult<T> = Result<T, BrowserError>;


/// Phase2：arm 的 BResult<Value> 包成 BResult<Option<Value>>（型別標註用）。
pub(super) fn browser_result(r: BResult<Value>) -> BResult<Option<Value>> {
    Ok(Some(r?))
}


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


pub(crate) fn base64_decode(s: &str) -> Result<Vec<u8>, String> {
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


pub(crate) fn sha1(data: &[u8]) -> [u8; 20] {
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
    pub(crate) fin: bool,
    pub(crate) opcode: u8, // 0 continuation, 1 text, 2 binary, 8 close, 9 ping, 10 pong
    pub(crate) payload: Vec<u8>,
}


pub(super) fn encode_frame(opcode: u8, payload: &[u8], mask_key: Option<[u8; 4]>) -> Vec<u8> {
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
pub(super) fn decode_frame(buf: &[u8]) -> Option<(WsFrame, usize)> {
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


pub(super) struct WsConn {
    stream: TcpStream,
    buf: Vec<u8>,
}


impl WsConn {
    /// 連 ws://127.0.0.1:<port>/<path>（只允許 localhost，呼叫端已驗證 host）
    fn connect(host: &str, port: u16, path: &str) -> BResult<WsConn> {
        let addr = format!("{}:{}", host, port);
        let mut stream = effects::tcp_connect(&addr)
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

    pub(super) fn close(&mut self) {
        self.send_frame(8, &[]);
        let _ = self.stream.shutdown(std::net::Shutdown::Both);
    }
}


pub(super) fn find_subslice(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}


// ---------------------------------------------------------------------------
// CDP client（單一 page target；id 對應、事件收集）
// ---------------------------------------------------------------------------

pub(super) struct Cdp {
    pub(super) ws: WsConn,
    next_id: i64,
    events: Vec<Value>,
    pub(super) console: Vec<String>,
}


impl Cdp {
    pub(super) fn connect_ws_url(url: &str) -> BResult<Cdp> {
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

    pub(super) fn call(&mut self, method: &str, params: Value, timeout: Duration) -> BResult<Value> {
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

    pub(super) fn enable(&mut self) {
        let _ = self.call("Page.enable", json!({}), Duration::from_secs(5));
        let _ = self.call("Runtime.enable", json!({}), Duration::from_secs(5));
    }

    /// Runtime.evaluate（returnByValue）；JS 例外轉白話錯誤
    pub(super) fn eval(&mut self, expression: &str, timeout: Duration) -> BResult<Value> {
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
                "檢查 selector 是否存在（先 meowse_browser_extract 看元素清單），或頁面是否已導航離開。",
            ));
        }
        Ok(r["result"]["value"].clone())
    }

    pub(super) fn eval_json(&mut self, expression: &str, timeout: Duration) -> BResult<Value> {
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
    pub(super) fn wait_load(&mut self, timeout: Duration) -> bool {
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
                    effects::pause(Duration::from_millis(250));
                }
            }
            effects::pause(Duration::from_millis(200));
        }
    }
}
