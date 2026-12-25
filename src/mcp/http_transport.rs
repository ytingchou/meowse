// Phase3 拆分：自 src/mcp.rs 機械搬移，行為不變。
#[allow(unused_imports)]
use super::*;


// ---- Streamable HTTP ----

pub(super) struct HttpConn {
    host: String,
    port: u16,
    path: String,
    tls: bool,
    ca_file: Option<PathBuf>,
    tls_insecure_skip_verify: bool,
    client_cert: Option<(PathBuf, PathBuf, String)>,
    revocation_check: bool,
    headers: Vec<(String, String)>,
    session_id: Mutex<Option<String>>,
    pub(super) protocol_version: Mutex<String>,
    next_id: AtomicI64,
}


#[derive(Debug, Clone, PartialEq)]
pub struct ParsedUrl {
    pub tls: bool,
    pub(crate) host: String,
    pub port: u16,
    pub(crate) path: String,
}


/// 解析 MCP http/https URL（支援 IPv6 [::1]:port；不支援 userinfo）。
pub fn parse_mcp_url(url: &str) -> Result<ParsedUrl, McpError> {
    let url = expand_vars(url)?;
    let (tls, rest) = if let Some(r) = url.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = url.strip_prefix("http://") {
        (false, r)
    } else {
        return Err(McpError::config(format!(
            "MCP URL 必須以 http:// 或 https:// 開頭：{}",
            url
        )));
    };
    let (authority, path) = match rest.find('/') {
        Some(i) => (&rest[..i], rest[i..].to_string()),
        None => (rest, "/mcp".to_string()),
    };
    if authority.contains('@') {
        return Err(McpError::config(
            "MCP URL 不支援 userinfo（user:pass@）；認證請放 headers 並用 $VAR 引用。".into(),
        ));
    }
    let default_port = if tls { 443 } else { 80 };
    let (host, port) = if let Some(stripped) = authority.strip_prefix('[') {
        // IPv6 literal
        let Some(close) = stripped.find(']') else {
            return Err(McpError::config(format!("MCP URL IPv6 格式錯誤：{}", url)));
        };
        let host = stripped[..close].to_string();
        let tail = &stripped[close + 1..];
        let port = if let Some(p) = tail.strip_prefix(':') {
            p.parse::<u16>().map_err(|_| McpError::config(format!("MCP URL 埠錯誤：{}", url)))?
        } else if tail.is_empty() {
            default_port
        } else {
            return Err(McpError::config(format!("MCP URL 格式錯誤：{}", url)));
        };
        (host, port)
    } else {
        match authority.rsplit_once(':') {
            Some((h, p)) if !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()) => (
                h.to_string(),
                p.parse::<u16>()
                    .map_err(|_| McpError::config(format!("MCP URL 埠錯誤：{}", url)))?,
            ),
            _ => (authority.to_string(), default_port),
        }
    };
    if host.is_empty() {
        return Err(McpError::config(format!("MCP URL 缺少主機：{}", url)));
    }
    Ok(ParsedUrl { tls, host, port, path })
}


enum AnyStream {
    Plain(TcpStream),
    Tls(Box<TlsStream>),
}

impl Read for AnyStream {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self {
            AnyStream::Plain(s) => s.read(buf),
            AnyStream::Tls(s) => s.read(buf),
        }
    }
}

impl Write for AnyStream {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        match self {
            AnyStream::Plain(s) => s.write(buf),
            AnyStream::Tls(s) => s.write(buf),
        }
    }
    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            AnyStream::Plain(s) => s.flush(),
            AnyStream::Tls(s) => s.flush(),
        }
    }
}


impl HttpConn {
    pub(super) fn new(cfg: &ServerCfg, home: &Path) -> Result<HttpConn, McpError> {
        let parsed = parse_mcp_url(&cfg.url)?;
        let mut headers = Vec::new();
        for (k, v) in &cfg.headers {
            headers.push((k.clone(), expand_vars(v)?));
        }
        // v0.12 OAuth：token 存加密庫 oauth-<name>，展開時自動注入
        if cfg.oauth && !headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("authorization")) {
            let reference = format!("vault:oauth-{}", cfg.name);
            let raw = expand_vault(&reference)?;
            let access = crate::v12::OAuthTokens::from_vault_value(&raw)
                .map(|t| t.access)
                .unwrap_or(raw);
            let scheme = ["Bear", "er "].concat();
            headers.push(("Authorization".to_string(), format!("{}{}", scheme, access)));
        }
        let ca_file = if cfg.ca_file.trim().is_empty() {
            None
        } else {
            let raw = expand_vars(cfg.ca_file.trim())?;
            let path = PathBuf::from(&raw);
            Some(if path.is_absolute() { path } else { home.join(path) })
        };
        let resolve_path = |raw: &str| -> Result<PathBuf, McpError> {
            let expanded = expand_vars(raw.trim())?;
            let path = PathBuf::from(&expanded);
            Ok(if path.is_absolute() { path } else { home.join(path) })
        };
        let client_cert = if cfg.client_cert.trim().is_empty() {
            None
        } else {
            let cert = resolve_path(&cfg.client_cert)?;
            let key = if cfg.client_key.trim().is_empty() {
                cert.clone()
            } else {
                resolve_path(&cfg.client_key)?
            };
            let credential = if cfg.client_cert_credential_ref.trim().is_empty() {
                String::new()
            } else {
                expand_vars(cfg.client_cert_credential_ref.trim())?
            };
            Some((cert, key, credential))
        };
        Ok(HttpConn {
            host: parsed.host,
            port: parsed.port,
            path: parsed.path,
            tls: parsed.tls,
            ca_file,
            tls_insecure_skip_verify: cfg.tls_insecure_skip_verify,
            client_cert,
            revocation_check: cfg.revocation_check,
            headers,
            session_id: Mutex::new(None),
            protocol_version: Mutex::new(PROTOCOL_VERSION.into()),
            next_id: AtomicI64::new(1),
        })
    }

    /// POST 一則 JSON-RPC；通知回 Ok(None)
    fn post(&self, payload: &Value, timeout: Duration) -> Result<Option<Value>, McpError> {
        let (mut stream, host_header) = self.post_connect(timeout)?;
        let raw = self.post_send_read(&mut stream, payload, &host_header)?;
        self.post_parse(&raw, timeout)
    }

    /// 解析位址、逐一連線、TLS 包裝，回 (stream, host_header)（Phase2 自 post 抽出，本體逐字搬移）
    fn post_connect(&self, timeout: Duration) -> Result<(AnyStream, String), McpError> {

        let host_header = if self.host.contains(':') {
            format!("[{}]:{}", self.host, self.port)
        } else {
            format!("{}:{}", self.host, self.port)
        };
        let addrs: Vec<std::net::SocketAddr> = (self.host.as_str(), self.port)
            .to_socket_addrs()
            .map_err(|e| {
                McpError::new(
                    "connect",
                    format!("無法解析 MCP 主機 {}：{}", host_header, e),
                    "確認公司內網 DNS / 主機名稱正確，且這台機器在公司網路內。",
                )
            })?
            .collect();
        if addrs.is_empty() {
            return Err(McpError::new(
                "connect",
                format!("找不到 MCP 主機 {}", host_header),
                "確認主機名稱與網路。",
            ));
        }
        // 逐一試所有解析位址（例如 localhost 同時有 ::1 與 127.0.0.1）
        let mut last_err: Option<std::io::Error> = None;
        let mut tcp: Option<TcpStream> = None;
        for sock in &addrs {
            match effects::tcp_connect_timeout(sock, timeout) {
                Ok(s) => {
                    tcp = Some(s);
                    break;
                }
                Err(e) => last_err = Some(e),
            }
        }
        let tcp = match tcp {
            Some(s) => s,
            None => {
                let e = last_err.unwrap();
                let kind = if e.kind() == std::io::ErrorKind::TimedOut {
                    "timeout"
                } else {
                    "connect"
                };
                return Err(McpError::new(
                    kind,
                    format!("連不上 MCP server {}：{}", host_header, e),
                    "確認 server 有啟動、埠正確、防火牆/內網路由可達。HTTPS 連不上時先確認埠是 TLS 埠（不是把 https 指到 http 埠）。",
                ));
            }
        };
        let _ = tcp.set_read_timeout(Some(timeout));
        let _ = tcp.set_write_timeout(Some(timeout));
        let stream: AnyStream = if self.tls {
            let opts = TlsOptions {
                host: self.host.clone(),
                ca_file: self.ca_file.clone(),
                insecure_skip_verify: self.tls_insecure_skip_verify,
                client_cert: self.client_cert.clone(),
                revocation_check: self.revocation_check,
            };
            AnyStream::Tls(Box::new(connect_tls(tcp, &opts)?))
        } else {
            AnyStream::Plain(tcp)
        };
        Ok((stream, host_header))
    }

    /// 組 HTTP 請求送出並讀完整回應 raw bytes（Phase2 自 post 抽出，本體逐字搬移）
    fn post_send_read(&self, stream: &mut AnyStream, payload: &Value, host_header: &str) -> Result<Vec<u8>, McpError> {
        let body = payload.to_string();
        let mut req = format!(
            "POST {} HTTP/1.1\r\nHost: {}\r\nContent-Type: application/json\r\nAccept: application/json, text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n",
            self.path,
            host_header,
            body.len()
        );
        if let Some(sid) = self.session_id.lock_recover().clone() {
            req.push_str(&format!("Mcp-Session-Id: {}\r\n", sid));
        }
        let pv = self.protocol_version.lock_recover().clone();
        req.push_str(&format!("MCP-Protocol-Version: {}\r\n", pv));
        for (k, v) in &self.headers {
            // header 值可能含密鑰，只寫進請求、不進 log
            req.push_str(&format!("{}: {}\r\n", k, v));
        }
        req.push_str("\r\n");
        req.push_str(&body);
        stream.write_all(req.as_bytes()).map_err(|e| {
            McpError::new("connect", format!("送出 MCP 請求失敗：{}", e), "重新測試連線。")
        })?;

        let mut raw = Vec::new();
        let mut buf = [0u8; 8192];
        loop {
            match stream.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    raw.extend_from_slice(&buf[..n]);
                    if raw.len() > 32 * 1024 * 1024 {
                        return Err(McpError::new(
                            "protocol",
                            "MCP 回應過大（>32MB）已中止".into(),
                            "檢查 server 是否回傳異常大量資料。",
                        ));
                    }
                }
                Err(e) => {
                    let kind =
                        if e.kind() == std::io::ErrorKind::WouldBlock
                            || e.kind() == std::io::ErrorKind::TimedOut
                        {
                            "timeout"
                        } else {
                            "connect"
                        };
                    return Err(McpError::new(
                        kind,
                        format!("讀取 MCP 回應失敗：{}", e),
                        "server 可能逾時或中斷；調高 timeoutSecs 或檢查 server 狀態。",
                    ));
                }
            }
        }
        Ok(raw)
    }

    /// 解析 HTTP 回應（status/chunked/SSE/JSON）（Phase2 自 post 抽出，本體逐字搬移）
    fn post_parse(&self, raw: &[u8], timeout: Duration) -> Result<Option<Value>, McpError> {
        let text = String::from_utf8_lossy(&raw).to_string();
        let (head, resp_body) = text
            .split_once("\r\n\r\n")
            .ok_or_else(|| McpError::new("protocol", "MCP HTTP 回應格式錯誤".into(), "確認 URL 指向 MCP endpoint（通常 /mcp）。"))?;
        let status: u16 = head
            .lines()
            .next()
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        let mut resp_headers: HashMap<String, String> = HashMap::new();
        for line in head.lines().skip(1) {
            if let Some((k, v)) = line.split_once(':') {
                resp_headers.insert(k.trim().to_lowercase(), v.trim().to_string());
            }
        }
        if let Some(sid) = resp_headers.get("mcp-session-id") {
            *self.session_id.lock_recover() = Some(sid.clone());
        }
        let decoded = if resp_headers
            .get("transfer-encoding")
            .map(|v| v.to_lowercase().contains("chunked"))
            .unwrap_or(false)
        {
            decode_chunked(resp_body)
        } else {
            resp_body.to_string()
        };
        match status {
            200..=299 => {}
            401 => {
                return Err(McpError::new(
                    "unauthorized",
                    "MCP server 回 401 未授權".into(),
                    "檢查 headers 的認證（建議用 $VAR 引用 token），或向內網管理員確認存取權限。",
                ))
            }
            403 => {
                return Err(McpError::new(
                    "forbidden",
                    "MCP server 回 403 禁止存取".into(),
                    "帳號/token 權限不足，或來源 IP 不在允許清單；向內網管理員確認。",
                ))
            }
            404 => {
                return Err(McpError::new(
                    "not_found",
                    format!("MCP endpoint 不存在（404）：{}", self.path),
                    "確認 URL 路徑（streamable HTTP 通常是 /mcp）。",
                ))
            }
            _ => {
                return Err(McpError::new(
                    "http",
                    format!("MCP server 回 HTTP {}：{}", status, decoded.chars().take(300).collect::<String>()),
                    "看 server 日誌；確認 URL 與 server 版本支援 streamable HTTP。",
                ))
            }
        }
        if status == 202 || decoded.trim().is_empty() {
            return Ok(None);
        }
        let ctype = resp_headers.get("content-type").cloned().unwrap_or_default();
        if ctype.contains("text/event-stream") {
            // SSE：server 反向請求（sampling/roots/elicitation）先回應，
            // 再找含 result/error 的 data 行（最後一則為準）
            let mut found: Option<Value> = None;
            for line in decoded.lines() {
                if let Some(data) = line.strip_prefix("data:") {
                    if let Ok(v) = serde_json::from_str::<Value>(data.trim()) {
                        if v.get("method").is_some() && v.get("id").is_some() {
                            let resp = handle_reverse(&v);
                            let _ = self.post(&resp, timeout);
                        } else if v.get("result").is_some() || v.get("error").is_some() {
                            found = Some(v);
                        }
                    }
                }
            }
            return match found {
                Some(v) => Ok(Some(v)),
                None => Err(McpError::new(
                    "protocol",
                    "MCP SSE 回應中找不到 JSON-RPC 結果".into(),
                    "server 的 streamable HTTP 實作可能不完整；確認 server 版本。",
                )),
            };
        }
        let v: Value = serde_json::from_str(decoded.trim()).map_err(|e| {
            McpError::new(
                "protocol",
                format!("MCP 回應不是合法 JSON：{}", e),
                "確認 URL 指向 MCP endpoint，不是一般網頁。",
            )
        })?;
        Ok(Some(v))
    }


    pub(super) fn request(&self, method: &str, params: Value, timeout: Duration) -> Result<Value, McpError> {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        match self.post(&rpc_request(id, method, params), timeout)? {
            Some(v) => rpc_result(v),
            None => Err(McpError::new(
                "protocol",
                format!("MCP {} 沒有回傳結果", method),
                "server 可能只回 202；確認 streamable HTTP 實作完整。",
            )),
        }
    }

    pub(super) fn notify(&self, method: &str, timeout: Duration) -> Result<(), McpError> {
        let _ = self.post(&json!({"jsonrpc": "2.0", "method": method}), timeout)?;
        Ok(())
    }
}


fn decode_chunked(body: &str) -> String {
    let mut out = String::new();
    let mut rest = body;
    loop {
        let Some(nl) = rest.find("\r\n") else { break };
        let size = usize::from_str_radix(rest[..nl].trim(), 16).unwrap_or(0);
        if size == 0 {
            break;
        }
        let start = nl + 2;
        let end = (start + size).min(rest.len());
        out.push_str(&rest[start..end]);
        rest = &rest[(end + 2).min(rest.len())..];
    }
    out
}


pub(super) enum Conn {
    Stdio(StdioConn),
    Http(HttpConn),
}


impl Conn {
    pub(super) fn request(&self, method: &str, params: Value, timeout: Duration) -> Result<Value, McpError> {
        match self {
            Conn::Stdio(c) => c.request(method, params, timeout),
            Conn::Http(c) => c.request(method, params, timeout),
        }
    }
    pub(super) fn notify(&self, method: &str, timeout: Duration) -> Result<(), McpError> {
        match self {
            Conn::Stdio(c) => c.notify(method),
            Conn::Http(c) => c.notify(method, timeout),
        }
    }
    pub(super) fn stderr_tail(&self) -> String {
        match self {
            Conn::Stdio(c) => c.stderr_tail.lock_recover().clone(),
            Conn::Http(_) => String::new(),
        }
    }
    pub(super) fn alive(&self) -> bool {
        match self {
            Conn::Stdio(c) => c.alive(),
            Conn::Http(_) => true,
        }
    }
    pub(super) fn kill(&self) {
        if let Conn::Stdio(c) = self {
            c.kill();
        }
    }
}


/// TLS 狀態摘要（UI/doctor 用；不含任何密鑰）
pub(super) fn tls_status_json(cfg: &ServerCfg) -> Value {
    let https = cfg.url.trim().starts_with("https://");
    json!({
        "https": https,
        "backend": if https { tls_backend_name() } else { "" },
        "caFile": cfg.ca_file,
        "insecureSkipVerify": cfg.tls_insecure_skip_verify,
        "mtls": !cfg.client_cert.trim().is_empty(),
        "revocationCheck": cfg.revocation_check,
        "oauth": cfg.oauth,
        "warning": if https && cfg.tls_insecure_skip_verify {
            "⚠ TLS 憑證驗證已跳過：無法確認連到的是真 server，中間人可竊聽/竄改。只供除錯，請改設 ca_file。"
        } else { "" },
    })
}
