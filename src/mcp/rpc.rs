// Phase3 拆分：自 src/mcp.rs 機械搬移，行為不變。
#[allow(unused_imports)]
use super::*;


// ---------------------------------------------------------------------------
// 工具分類與權限
// ---------------------------------------------------------------------------

const READ_HINTS: &[&str] = &[
    "get", "list", "search", "read", "query", "fetch", "describe", "show", "view", "count",
    "check", "status", "find", "lookup", "inspect", "load", "download",
];

const WRITE_HINTS: &[&str] = &[
    "create", "update", "delete", "write", "send", "post", "put", "patch", "remove", "add",
    "edit", "execute", "run", "trigger", "merge", "close", "assign", "comment", "upload",
    "import", "insert", "drop", "move", "rename", "approve", "reject", "transition",
];


/// 判斷工具是否唯讀：annotations 優先，其次名稱動詞；不明預設當寫入（安全）
pub(super) fn tool_is_read_only(tool: &Value) -> bool {
    let ann = tool.get("annotations");
    if let Some(b) = ann.and_then(|a| a.get("destructiveHint")).and_then(|v| v.as_bool()) {
        if b {
            return false;
        }
    }
    if let Some(b) = ann.and_then(|a| a.get("readOnlyHint")).and_then(|v| v.as_bool()) {
        return b;
    }
    let name = tool["name"].as_str().unwrap_or("").to_lowercase();
    let tokens: Vec<&str> = name.split(|c: char| !c.is_ascii_alphanumeric()).collect();
    if tokens.iter().any(|t| WRITE_HINTS.contains(t)) {
        return false;
    }
    tokens.iter().any(|t| READ_HINTS.contains(t))
}


/// 有效權限：per-tool 設定優先；預設讀 allow、寫 ask
pub(super) fn effective_permission(cfg: &ServerCfg, tool: &Value) -> String {
    let name = tool["name"].as_str().unwrap_or("");
    if let Some(p) = cfg.tool_permissions.get(name) {
        let p = p.to_lowercase();
        if ["allow", "ask", "deny"].contains(&p.as_str()) {
            return p;
        }
    }
    if tool_is_read_only(tool) {
        "allow".into()
    } else {
        "ask".into()
    }
}


/// 截斷工具結果避免爆 context；回傳 (結果, 是否截斷)
pub(super) fn truncate_result(mut result: Value, limit: usize) -> (Value, bool) {
    let mut truncated = false;
    if let Some(content) = result.get_mut("content").and_then(|c| c.as_array_mut()) {
        for block in content.iter_mut() {
            if let Some(text) = block.get_mut("text").and_then(|t| t.as_str().map(|s| s.to_string())) {
                if text.chars().count() > limit {
                    let cut: String = text.chars().take(limit).collect();
                    block["text"] = json!(format!(
                        "{}\n…（結果過長已截斷，共 {} 字，只顯示前 {} 字）",
                        cut,
                        text.chars().count(),
                        limit
                    ));
                    truncated = true;
                }
            }
            // 圖片等大型 base64 不進 context
            if block.get("type").and_then(|t| t.as_str()) == Some("image") {
                if let Some(data) = block.get("data").and_then(|d| d.as_str()) {
                    if data.len() > 200_000 {
                        block["data"] = json!("");
                        block["note"] = json!("圖片過大已省略");
                        truncated = true;
                    }
                }
            }
        }
    }
    if let Some(sc) = result.get("structuredContent") {
        let s = sc.to_string();
        if s.chars().count() > limit {
            let cut: String = s.chars().take(limit).collect();
            result["structuredContent"] = json!(format!("{}…（已截斷）", cut));
            truncated = true;
        }
    }
    (result, truncated)
}


/// 遞迴截斷 resources/prompts 結果中的長文字與 blob，避免爆 context。
pub(super) fn truncate_deep(mut value: Value, limit: usize) -> (Value, bool) {
    fn walk(v: &mut Value, limit: usize, truncated: &mut bool) {
        match v {
            Value::Object(map) => {
                let mut note: Option<String> = None;
                for (k, val) in map.iter_mut() {
                    if (k == "text" || k == "blob") && val.is_string() {
                        let text = val.as_str().unwrap().to_string();
                        if text.chars().count() > limit {
                            if k == "blob" {
                                *val = json!("");
                                note = Some(format!(
                                    "blob 過大已省略（{} 字元）",
                                    text.chars().count()
                                ));
                            } else {
                                let cut: String = text.chars().take(limit).collect();
                                *val = json!(format!(
                                    "{}\n…（結果過長已截斷，共 {} 字，只顯示前 {} 字）",
                                    cut,
                                    text.chars().count(),
                                    limit
                                ));
                            }
                            *truncated = true;
                            continue;
                        }
                    }
                    walk(val, limit, truncated);
                }
                if let Some(note) = note {
                    map.insert("note".into(), json!(note));
                }
            }
            Value::Array(arr) => {
                for item in arr.iter_mut() {
                    walk(item, limit, truncated);
                }
            }
            _ => {}
        }
    }
    let mut truncated = false;
    walk(&mut value, limit, &mut truncated);
    (value, truncated)
}


// ---------------------------------------------------------------------------
// JSON-RPC 連線（stdio / streamable HTTP）
// ---------------------------------------------------------------------------

pub(super) fn rpc_request(id: i64, method: &str, params: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
}


pub(super) fn initialize_params() -> Value {
    json!({
        "protocolVersion": PROTOCOL_VERSION,
        "capabilities": crate::v12::client_capabilities(),
        "clientInfo": {"name": "meowse", "version": env!("CARGO_PKG_VERSION")},
    })
}


pub(super) struct StdioConn {
    child: Mutex<Child>,
    stdin: Arc<Mutex<ChildStdin>>,
    pending: Arc<Mutex<HashMap<i64, Sender<Value>>>>,
    next_id: AtomicI64,
    pub(super) stderr_tail: Arc<Mutex<String>>,
}


impl StdioConn {
    pub(super) fn spawn(cfg: &ServerCfg) -> Result<StdioConn, McpError> {
        if cfg.command.trim().is_empty() {
            return Err(McpError::config(format!(
                "server「{}」沒有 command 也沒有 url",
                cfg.name
            )));
        }
        // v0.24.6 命令列守門：Windows 經 cmd 啟動 .cmd/.bat 時上限
        // 8191 字元，超限子程序啟動即結束、寫 stdin 變 pipe closed。
        // MCP 參數來自使用者設定，超限明確報錯並引導改走設定檔/env，
        // 不靜默截斷、不硬 spawn。
        let expanded_cmd = expand_vars(&cfg.command)?;
        let expanded_args: Vec<String> = cfg
            .args
            .iter()
            .map(|a| expand_vars(a))
            .collect::<Result<_, _>>()?;
        let batch = {
            let lower = expanded_cmd.to_ascii_lowercase();
            lower.ends_with(".cmd") || lower.ends_with(".bat")
        };
        let arg_refs: Vec<&str> = expanded_args.iter().map(|a| a.as_str()).collect();
        let cmd_line_len =
            effects::estimated_cmd_line_len(&expanded_cmd, &arg_refs, batch);
        if cmd_line_len > effects::CMD_LINE_SAFE_LIMIT {
            return Err(McpError::config(format!(
                "server「{}」的啟動命令列太長（估算 {} 字元，守門上限 {}）：Windows 經 cmd 啟動時超過 8191 字元會被擋下、程序啟動即結束。請把長參數改放 server 自己的設定檔，或用 env 傳遞，不要塞在 args 裡。",
                cfg.name,
                cmd_line_len,
                effects::CMD_LINE_SAFE_LIMIT
            )));
        }
        let mut cmd = effects::command(&expanded_cmd);
        for a in &expanded_args {
            cmd.arg(a);
        }
        for (k, v) in &cfg.env {
            cmd.env(k, expand_vars(v)?);
        }
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        crate::v15::configure_child_tree_with_flags(&mut cmd, crate::v15::TreeMode::ProcessGroup, util::CREATE_NO_WINDOW);
        let mut child = effects::spawn_child(&mut cmd).map_err(|e| {
            McpError::new(
                "spawn",
                format!("無法啟動 MCP server「{}」的指令 {}：{}", cfg.name, cfg.command, e),
                "確認指令存在於 PATH 或填完整路徑；Windows 上 .cmd/.bat 需填完整檔名。",
            )
        })?;
        let stdin = Arc::new(Mutex::new(child.stdin.take().ok_or_else(|| {
            McpError::new("spawn", "無法取得 MCP server stdin".into(), "重試測試連線。")
        })?));
        let stdout = child.stdout.take().ok_or_else(|| {
            McpError::new("spawn", "無法取得 MCP server stdout".into(), "重試測試連線。")
        })?;
        let stderr_tail = Arc::new(Mutex::new(String::new()));
        if let Some(stderr) = child.stderr.take() {
            let tail = stderr_tail.clone();
            effects::spawn_thread(move || drain_stderr_tail(stderr, tail));
        }
        let pending: Arc<Mutex<HashMap<i64, Sender<Value>>>> =
            Arc::new(Mutex::new(HashMap::new()));
        {
            let pending = pending.clone();
            let stdin = stdin.clone();
            effects::spawn_thread(move || {
                let mut reader = BufReader::new(stdout);
                loop {
                    let mut raw: Vec<u8> = Vec::new();
                    use std::io::BufRead as _;
                    match reader.by_ref().take(16 * 1024 * 1024).read_until(b'\n', &mut raw) {
                        Ok(0) | Err(_) => break,
                        Ok(_) => {}
                    }
                    let line = String::from_utf8_lossy(&raw);
                    let line = line.trim();
                    if line.is_empty() {
                        continue;
                    }
                    let v: Value = match serde_json::from_str(line) {
                        Ok(v) => v,
                        Err(_) => continue, // 非 JSON 行忽略（server 雜訊）
                    };
                    let id = v.get("id").and_then(|i| i.as_i64());
                    if v.get("method").is_some() && id.is_some() {
                        // v0.12 server 反向請求：roots/sampling/elicitation 真處理
                        let resp = handle_reverse(&v);
                        if let Ok(mut w) = stdin.lock() {
                            let _ = writeln!(w, "{}", resp);
                            let _ = w.flush();
                        }
                        continue;
                    }
                    if let Some(id) = id {
                        if let Some(tx) = pending.lock_recover().remove(&id) {
                            let _ = tx.send(v);
                        }
                    }
                    // notification 直接忽略
                }
                // 程序結束：喚醒所有等待者
                let mut p = pending.lock_recover();
                for (_, tx) in p.drain() {
                    let _ = tx.send(json!({"_meowse_dead": true}));
                }
            });
        }
        Ok(StdioConn {
            child: Mutex::new(child),
            stdin,
            pending,
            next_id: AtomicI64::new(1),
            stderr_tail,
        })
    }

    pub(super) fn alive(&self) -> bool {
        self.child
            .lock()
            .map(|mut c| matches!(c.try_wait(), Ok(None)))
            .unwrap_or(false)
    }

    fn send(&self, v: &Value) -> Result<(), McpError> {
        let result = {
            let mut w = self.stdin.lock_recover();
            writeln!(w, "{}", v).and_then(|_| w.flush())
        };
        result.map_err(|e| {
            // v0.24.6：pipe closed（Windows os error 232 / BrokenPipe）
            // = server 已結束；附 stderr 尾巴白話說明，不假死。
            let tail = self.stderr_tail.lock_recover().clone();
            let tail = tail.trim();
            let tail_part = if tail.is_empty() {
                String::new()
            } else {
                format!(
                    " server 的錯誤輸出尾巴：{}",
                    tail.chars().take(1000).collect::<String>()
                )
            };
            if effects::is_broken_pipe(&e) {
                McpError::new(
                    "process_died",
                    format!(
                        "MCP server 已結束、連線管線已關閉（{}）。可能原因：server 啟動失敗（例如 Windows 命令列太長被 cmd 擋下）或被關閉。{}",
                        e, tail_part
                    ),
                    "重新測試連線會重啟它；若反覆發生，檢查 command/args 與 server 設定。",
                )
            } else {
                McpError::new(
                    "process_died",
                    format!("寫入 MCP server stdin 失敗：{}。{}", e, tail_part),
                    "server 程序可能已結束；重新測試連線會重啟它。",
                )
            }
        })
    }

    pub(super) fn request(&self, method: &str, params: Value, timeout: Duration) -> Result<Value, McpError> {
        if !self.alive() {
            return Err(McpError::new(
                "process_died",
                "MCP server 程序已結束".into(),
                "重新測試連線會重啟；stderr 尾巴通常有死亡原因。",
            ));
        }
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = channel();
        self.pending.lock_recover().insert(id, tx);
        if let Err(e) = self.send(&rpc_request(id, method, params)) {
            self.pending.lock_recover().remove(&id);
            return Err(e);
        }
        match rx.recv_timeout(timeout) {
            Ok(v) => {
                if v.get("_meowse_dead").is_some() {
                    Err(McpError::new(
                        "process_died",
                        "MCP server 程序在回應前結束".into(),
                        "看 stderr 尾巴找原因；重新測試連線會重啟。",
                    ))
                } else {
                    rpc_result(v)
                }
            }
            Err(_) => {
                self.pending.lock_recover().remove(&id);
                Err(McpError::new(
                    "timeout",
                    format!("MCP {} 逾時（{} 秒）", method, timeout.as_secs()),
                    "server 可能忙碌或卡住；可在設定調高 timeoutSecs，或檢查 server 狀態。",
                ))
            }
        }
    }

    pub(super) fn notify(&self, method: &str) -> Result<(), McpError> {
        self.send(&json!({"jsonrpc": "2.0", "method": method}))
    }

    pub(super) fn kill(&self) {
        if let Ok(mut c) = self.child.lock() {
            let _ = crate::v15::kill_tree(&mut c);
        }
    }
}


pub(super) fn rpc_result(v: Value) -> Result<Value, McpError> {
    if let Some(err) = v.get("error") {
        let msg = err["message"].as_str().unwrap_or("未知 RPC 錯誤");
        let code = err["code"].as_i64().unwrap_or(0);
        if code == -32601 {
            return Err(McpError::new(
                "unsupported",
                format!("MCP server 不支援此方法（code -32601）：{}", msg),
                "此 server 未提供這項能力（例如 resources/prompts）；改用它有提供的 tools，或確認 server 版本。",
            ));
        }
        return Err(McpError::new(
            "rpc",
            format!("MCP server 回傳錯誤（code {}）：{}", code, msg),
            "這是 server 端的錯誤；檢查參數或 server 日誌。",
        ));
    }
    Ok(v.get("result").cloned().unwrap_or(json!(null)))
}


// ---- TLS（https:// MCP transport）----
//
// 選型（v0.8）：不新增 crate（serde 之外 registry 無快取、公司離線建置），
// 改用作業系統內建 TLS：Linux 動態載入系統 OpenSSL（dlopen libssl.so.3 /
// 1.1，不硬連結，缺庫時誠實報錯），Windows 用 Schannel（secur32 FFI，
// 系統憑證存放區驗證）。兩邊都做 SNI、主機名驗證、TLS 1.2+；
// ca_file 為額外信任的公司 CA（PEM），與系統 CA 併用。
// tlsInsecureSkipVerify 預設關，開啟才跳過驗證（強警告見文件）。

#[derive(Clone, Debug)]
pub(crate) struct TlsOptions {
    pub(crate) host: String,
    pub(crate) ca_file: Option<PathBuf>,
    pub(crate) insecure_skip_verify: bool,
    /// v0.12 mTLS：(cert 路徑, key 路徑, PFX 密碼)；Windows cert 指 .pfx、key 可空
    pub(crate) client_cert: Option<(PathBuf, PathBuf, String)>,
    pub(crate) revocation_check: bool,
}


pub(super) fn tls_backend_name() -> &'static str {
    #[cfg(target_os = "linux")]
    {
        "OpenSSL（dlopen 系統 libssl）"
    }
    #[cfg(windows)]
    {
        "Schannel（Windows 系統 TLS）"
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        "不支援（此平台無 TLS 後端）"
    }
}


fn untrusted_hint(ca_configured: bool) -> String {
    if ca_configured {
        "ca_file 已設定但仍驗不過：確認 ca_file 指向簽發此 server 憑證的公司 CA（PEM 格式、含完整鏈），或請 IT 確認 server 憑證是否換發。不要改開 tlsInsecureSkipVerify 繞過。".into()
    } else {
        "server 用的是自簽或公司內部 CA 憑證，系統不信任。修法：向 IT 取得公司 CA 憑證檔（PEM），在該 server 設定 ca_file 指向它（相對路徑以資料目錄為基準）。不要改開 tlsInsecureSkipVerify 繞過。".into()
    }
}


/// OpenSSL X509 verify code -> 白話錯誤分類（0 = 通過回 None）。
/// 公開供測試與 coordinator UI 對照 errorKind。
pub fn classify_openssl_verify_code(
    code: i64,
    host: &str,
    ca_configured: bool,
) -> Option<McpError> {
    let err = match code {
        0 => return None,
        10 => McpError::new(
            "tls_expired",
            format!("MCP server {} 的 TLS 憑證已過期", host),
            "請 IT／server 管理員換發憑證；本機時間若不準也會誤判，先確認系統時間正確。",
        ),
        9 => McpError::new(
            "tls_not_yet_valid",
            format!("MCP server {} 的 TLS 憑證尚未生效", host),
            "確認本機系統時間正確；若時間無誤，請 IT 確認憑證生效日期。",
        ),
        62 | 64 => McpError::new(
            "tls_hostname_mismatch",
            format!("MCP server 憑證的主機名與 URL 的 {} 不符", host),
            "確認 URL 主機名寫的是憑證上的名稱（不要用 IP 連只簽給主機名的憑證）；若主機名正確，請 IT 重簽含正確 SAN 的憑證。",
        ),
        // 18/19 自簽、20/21 找不到發行者、2/3/27/30/32 鏈不完整或用途不符
        2 | 3 | 18 | 19 | 20 | 21 | 27 | 30 | 32 => McpError::new(
            "tls_untrusted",
            format!("MCP server {} 的 TLS 憑證不受信任（自簽或未知 CA，verify code {}）", host, code),
            &untrusted_hint(ca_configured),
        ),
        _ => McpError::new(
            "tls_handshake",
            format!("MCP server {} 的 TLS 憑證驗證失敗（verify code {}）", host, code),
            "把此訊息給 IT 確認憑證鏈；自簽／公司 CA 情境請設定 ca_file，不要跳過驗證。",
        ),
    };
    Some(err)
}


/// Windows Schannel SECURITY_STATUS / CERT_E_* -> 白話錯誤分類。
/// 在非 Windows 也編譯，供邏輯測試覆蓋（Windows 無法在此實機驗證）。
pub fn classify_windows_tls_status(status: u32, host: &str, ca_configured: bool) -> McpError {
    match status {
        // CERT_E_EXPIRED / SEC_E_CERT_EXPIRED
        0x800B_0101 | 0x8009_0328 => McpError::new(
            "tls_expired",
            format!("MCP server {} 的 TLS 憑證已過期或尚未生效", host),
            "請 IT／server 管理員換發憑證；也確認本機系統時間正確。",
        ),
        // CERT_E_CN_NO_MATCH / SEC_E_WRONG_PRINCIPAL
        0x800B_010F | 0x8009_0322 => McpError::new(
            "tls_hostname_mismatch",
            format!("MCP server 憑證的主機名與 URL 的 {} 不符", host),
            "確認 URL 主機名寫的是憑證上的名稱（不要用 IP 連只簽給主機名的憑證）；若主機名正確，請 IT 重簽含正確 SAN 的憑證。",
        ),
        // CERT_E_UNTRUSTEDROOT / SEC_E_UNTRUSTED_ROOT / CERT_E_CHAINING / CERT_E_UNTRUSTEDTESTROOT
        0x800B_0109 | 0x8009_0325 | 0x800B_010A | 0x800B_010D => McpError::new(
            "tls_untrusted",
            format!("MCP server {} 的 TLS 憑證不受信任（自簽或未知 CA）", host),
            &untrusted_hint(ca_configured),
        ),
        // SEC_E_ILLEGAL_MESSAGE / SEC_E_ALGORITHM_MISMATCH / SEC_E_PROTOCOL... 握手層
        _ => McpError::new(
            "tls_handshake",
            format!(
                "與 MCP server {} 的 TLS 握手失敗（Schannel status 0x{:08X}）",
                host, status
            ),
            "確認對方真的是 HTTPS 服務、支援 TLS 1.2+，且埠正確；若公司代理／防火牆攔截 TLS，請 IT 確認。",
        ),
    }
}


pub(super) fn tls_handshake_error(host: &str, detail: &str) -> McpError {
    McpError::new(
        "tls_handshake",
        format!("與 MCP server {} 的 TLS 握手失敗：{}", host, detail),
        "確認對方真的是 HTTPS 服務、支援 TLS 1.2+，且埠正確；若是憑證問題訊息會另外分類，自簽／公司 CA 請設定 ca_file。",
    )
}


fn ca_file_missing(path: &Path) -> McpError {
    McpError::new(
        "config",
        format!("ca_file 指向的檔案不存在：{}", path.display()),
        "確認路徑正確（相對路徑以 Meowse 資料目錄為基準），檔案為公司 CA 的 PEM 憑證。",
    )
}


/// 解析 PEM 內所有憑證區塊為 DER（Windows Schannel 自訂 CA 用；公開供測試）。
pub fn parse_pem_certificates(text: &str) -> Vec<Vec<u8>> {
    let begin = "-----BEGIN CERTIFICATE-----";
    let end = "-----END CERTIFICATE-----";
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(i) = rest.find(begin) {
        let after = &rest[i + begin.len()..];
        let Some(j) = after.find(end) else { break };
        let b64: String = after[..j].chars().filter(|c| !c.is_whitespace()).collect();
        if let Some(der) = base64_decode(&b64) {
            if !der.is_empty() {
                out.push(der);
            }
        }
        rest = &after[j + end.len()..];
    }
    out
}


fn base64_decode(s: &str) -> Option<Vec<u8>> {
    fn val(c: u8) -> Option<u32> {
        match c {
            b'A'..=b'Z' => Some((c - b'A') as u32),
            b'a'..=b'z' => Some((c - b'a' + 26) as u32),
            b'0'..=b'9' => Some((c - b'0' + 52) as u32),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let bytes = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let chunk = &bytes[i..(i + 4).min(bytes.len())];
        if chunk.len() < 2 {
            return None;
        }
        let mut acc: u32 = 0;
        let mut n = 0;
        for &c in chunk {
            if c == b'=' {
                break;
            }
            acc = (acc << 6) | val(c)?;
            n += 1;
        }
        if n < 2 {
            return None;
        }
        acc <<= 6 * (4 - n);
        out.push((acc >> 16) as u8);
        if n > 2 {
            out.push((acc >> 8) as u8);
        }
        if n > 3 {
            out.push(acc as u8);
        }
        i += 4;
    }
    Some(out)
}


pub(crate) struct TlsStream {
    inner: TlsInner,
}


enum TlsInner {
    #[cfg(target_os = "linux")]
    OpenSsl(linux_tls::LinuxTls),
    #[cfg(windows)]
    Schannel(windows_tls::SchannelTls),
    #[cfg(not(any(target_os = "linux", windows)))]
    Never(#[allow(dead_code)] TcpStream),
}


impl Read for TlsStream {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match &mut self.inner {
            #[cfg(target_os = "linux")]
            TlsInner::OpenSsl(t) => t.read(buf),
            #[cfg(windows)]
            TlsInner::Schannel(t) => t.read(buf),
            #[cfg(not(any(target_os = "linux", windows)))]
            TlsInner::Never(_) => Err(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "此平台無 TLS 後端",
            )),
        }
    }
}


impl Write for TlsStream {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        match &mut self.inner {
            #[cfg(target_os = "linux")]
            TlsInner::OpenSsl(t) => t.write(buf),
            #[cfg(windows)]
            TlsInner::Schannel(t) => t.write(buf),
            #[cfg(not(any(target_os = "linux", windows)))]
            TlsInner::Never(_) => Err(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "此平台無 TLS 後端",
            )),
        }
    }
    fn flush(&mut self) -> std::io::Result<()> {
        match &mut self.inner {
            #[cfg(target_os = "linux")]
            TlsInner::OpenSsl(t) => t.flush(),
            #[cfg(windows)]
            TlsInner::Schannel(t) => t.flush(),
            #[cfg(not(any(target_os = "linux", windows)))]
            TlsInner::Never(_) => Ok(()),
        }
    }
}


/// 在已連上的 TCP 上做 TLS 握手（含驗證）。失敗依原因分類，不默默降級明文。
pub(crate) fn connect_tls(tcp: TcpStream, opts: &TlsOptions) -> Result<TlsStream, McpError> {
    if let Some(ca) = &opts.ca_file {
        if !effects::path_exists(&(ca)) {
            return Err(ca_file_missing(ca));
        }
    }
    #[cfg(target_os = "linux")]
    {
        Ok(TlsStream { inner: TlsInner::OpenSsl(linux_tls::connect(tcp, opts)?) })
    }
    #[cfg(windows)]
    {
        Ok(TlsStream { inner: TlsInner::Schannel(windows_tls::connect(tcp, opts)?) })
    }
    #[cfg(not(any(target_os = "linux", windows)))]
    {
        let _ = tcp;
        Err(McpError::new(
            "tls_unavailable",
            format!("此平台沒有可用的 TLS 後端，無法連 https://{}", opts.host),
            "改用 stdio 包裝本機 MCP server，或在 Linux/Windows 上執行 Meowse。",
        ))
    }
}


/// Phase3 深度攤平：MCP server stderr 尾巴收集（原 closure 本體逐字搬移）。
fn drain_stderr_tail(stderr: std::process::ChildStderr, tail: Arc<Mutex<String>>) {
    let mut reader = BufReader::new(stderr);
    let mut line = String::new();
    loop {
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {
                let mut t = tail.lock_recover();
                t.push_str(&line);
                if t.len() > 4000 {
                    let mut cut = t.len() - 4000;
                    while cut < t.len() && !t.is_char_boundary(cut) { cut += 1; }
                    *t = t[cut..].to_string();
                }
            }
        }
    }
}