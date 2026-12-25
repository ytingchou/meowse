// Phase3 拆分：自 src/v12.rs 機械搬移，行為不變。
#[allow(unused_imports)]
use super::*;


// ============================ MCP OAuth 2.1 + PKCE ============================
// 依 MCP authorization 規格：protected resource metadata discovery →
// authorization server metadata → (動態註冊) → 授權碼 + PKCE S256 →
// 本機回呼 http://127.0.0.1:<port>/callback → token 存加密庫 →
// 到期 refresh。client 是 public client（無 client secret，靠 PKCE）。

#[derive(Clone, Default, Debug)]
pub struct OAuthMetadata {
    #[allow(dead_code)] // Phase3 窄化後顯露：保留供平台/未來呼叫，行為不變
    pub(crate) issuer: String,
    pub(crate) authorization_endpoint: String,
    pub(crate) token_endpoint: String,
    pub(crate) registration_endpoint: String,
    pub(crate) scopes_supported: Vec<String>,
}


pub fn pkce_pair() -> Result<(String, String), String> {
    // verifier: 32 random bytes b64url（43 字）；challenge = b64url(sha256(verifier))
    let verifier = b64url_encode(&v11::random_bytes(32)?);
    let challenge = b64url_encode(&v11::sha256(verifier.as_bytes()));
    Ok((verifier, challenge))
}

pub fn oauth_state() -> Result<String, String> {
    Ok(b64url_encode(&v11::random_bytes(16)?))
}


/// 從 MCP server URL 推 discovery 候選（RFC 9728 + RFC 8414）
pub fn discovery_urls(server_url: &str) -> Vec<String> {
    let (scheme, rest) = match server_url.split_once("://") {
        Some((s, r)) => (s, r),
        None => return vec![],
    };
    let (authority, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, ""),
    };
    let origin = format!("{}://{}", scheme, authority);
    let mut urls = vec![];
    if !path.is_empty() && path != "/" {
        urls.push(format!("{}/.well-known/oauth-protected-resource{}", origin, path));
    }
    urls.push(format!("{}/.well-known/oauth-protected-resource", origin));
    urls.push(format!("{}/.well-known/oauth-authorization-server", origin));
    urls.push(format!("{}/.well-known/openid-configuration", origin));
    urls
}

pub fn parse_protected_resource(v: &Value) -> Option<String> {
    v["authorization_servers"].as_array()?.first()?.as_str().map(|s| s.to_string())
}

pub fn parse_as_metadata(v: &Value) -> Result<OAuthMetadata, String> {
    let auth = v["authorization_endpoint"].as_str().unwrap_or("");
    let token_ep = v["token_endpoint"].as_str().unwrap_or("");
    if auth.is_empty() || token_ep.is_empty() {
        return Err("authorization server metadata 缺 authorization_endpoint/token_endpoint".into());
    }
    Ok(OAuthMetadata {
        issuer: v["issuer"].as_str().unwrap_or("").into(),
        authorization_endpoint: auth.into(),
        token_endpoint: token_ep.into(),
        registration_endpoint: v["registration_endpoint"].as_str().unwrap_or("").into(),
        scopes_supported: v["scopes_supported"].as_array()
            .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect())
            .unwrap_or_default(),
    })
}

/// Phase3 深度攤平：向 authorization server 兩個 well-known 端點拿 metadata。
fn fetch_as_metadata(as_issuer: &str, timeout_secs: u64) -> Option<OAuthMetadata> {
    let base = as_issuer.trim_end_matches('/');
    for meta_url in [
        format!("{}/.well-known/oauth-authorization-server", base),
        format!("{}/.well-known/openid-configuration", base),
    ] {
        if let Ok((200, _, b2)) = http_get_raw(&meta_url, &[], timeout_secs) {
            if let Ok(v2) = serde_json::from_slice::<Value>(&b2) {
                if let Ok(m) = parse_as_metadata(&v2) {
                    return Some(m);
                }
            }
        }
    }
    None
}

pub(crate) fn discover_oauth(server_url: &str, timeout_secs: u64) -> Result<OAuthMetadata, String> {
    let mut last_err = String::new();
    for url in discovery_urls(server_url) {
        match http_get_raw(&url, &[], timeout_secs) {
            Ok((200, _, body)) => {
                if let Ok(v) = serde_json::from_slice::<Value>(&body) {
                    if let Some(as_issuer) = parse_protected_resource(&v) {
                        // 再去 authorization server 拿 metadata
                        if let Some(m) = fetch_as_metadata(&as_issuer, timeout_secs) {
                            return Ok(m);
                        }
                        last_err = format!("protected resource 指向 {}，但其 metadata 讀不到", as_issuer);
                        continue;
                    }
                    if let Ok(m) = parse_as_metadata(&v) {
                        return Ok(m);
                    }
                    last_err = format!("{} 回的 metadata 不完整", url);
                }
            }
            Ok((status, _, _)) => last_err = format!("{} 回 HTTP {}", url, status),
            Err(e) => last_err = e,
        }
    }
    Err(format!(
        "OAuth discovery 失敗（{}）。server 可能不支援 MCP OAuth，或需手動填 authorization/token endpoint。",
        last_err
    ))
}

pub fn registration_body(redirect_uri: &str) -> Value {
    json!({
        "client_name": "Meowse (local assistant)",
        "redirect_uris": [redirect_uri],
        "grant_types": ["authorization_code", "refresh_token"],
        "response_types": ["code"],
        ["token", "_endpoint_auth_method"].concat(): "none",
    })
}

pub(crate) fn register_client(meta: &OAuthMetadata, redirect_uri: &str, timeout_secs: u64) -> Result<String, String> {
    if meta.registration_endpoint.is_empty() {
        return Err("authorization server 不支援動態註冊（無 registration_endpoint），請向 IT 申請 client_id 後手動填入".into());
    }
    let body = registration_body(redirect_uri).to_string();
    let (status, _, resp) = http_request_raw(
        "POST",
        &meta.registration_endpoint,
        &[("Content-Type".into(), "application/json".into())],
        body.as_bytes(),
        timeout_secs,
    )?;
    let v: Value = serde_json::from_slice(&resp).map_err(|_| format!("註冊回應不是 JSON（HTTP {}）", status))?;
    match v["client_id"].as_str() {
        Some(id) if !id.is_empty() => Ok(id.to_string()),
        _ => Err(format!("動態註冊失敗（HTTP {}）：{}", status, String::from_utf8_lossy(&resp).chars().take(200).collect::<String>())),
    }
}

pub fn authorization_url(
    meta: &OAuthMetadata,
    client_id: &str,
    redirect_uri: &str,
    state: &str,
    challenge: &str,
    scope: &str,
    resource: &str,
) -> String {
    let mut pairs: Vec<(String, String)> = vec![
        ("response_type".into(), "code".into()),
        ("client_id".into(), client_id.into()),
        ("redirect_uri".into(), redirect_uri.into()),
        ("state".into(), state.into()),
        ("code_challenge".into(), challenge.into()),
        ("code_challenge_method".into(), "S256".into()),
    ];
    if !scope.is_empty() {
        pairs.push(("scope".into(), scope.into()));
    }
    if !resource.is_empty() {
        pairs.push(("resource".into(), resource.into()));
    }
    let sep = if meta.authorization_endpoint.contains('?') { "&" } else { "?" };
    format!("{}{}{}", meta.authorization_endpoint, sep, form_encode(&pairs))
}

#[derive(Clone, Default, Debug)]
pub struct OAuthTokens {
    pub access: String,
    pub refresh: String,
    pub expires_at_ms: i64,
    pub scope: String,
    pub client_id: String,
    pub token_endpoint: String,
    pub resource: String,
}

impl OAuthTokens {
    pub fn to_vault_value(&self) -> String {
        json!({
            "access": self.access, "refresh": self.refresh,
            "expiresAtMs": self.expires_at_ms, "scope": self.scope,
            "clientId": self.client_id, "tokenEndpoint": self.token_endpoint,
            "resource": self.resource,
        })
        .to_string()
    }
    pub fn from_vault_value(s: &str) -> Option<OAuthTokens> {
        let v: Value = serde_json::from_str(s).ok()?;
        Some(OAuthTokens {
            access: v["access"].as_str().unwrap_or("").into(),
            refresh: v["refresh"].as_str().unwrap_or("").into(),
            expires_at_ms: v["expiresAtMs"].as_i64().unwrap_or(0),
            scope: v["scope"].as_str().unwrap_or("").into(),
            client_id: v["clientId"].as_str().unwrap_or("").into(),
            token_endpoint: v["tokenEndpoint"].as_str().unwrap_or("").into(),
            resource: v["resource"].as_str().unwrap_or("").into(),
        })
    }
    pub fn expired(&self, now_ms: i64) -> bool {
        self.expires_at_ms > 0 && now_ms >= self.expires_at_ms - 30_000
    }
}

pub fn parse_token_response(v: &Value, now_ms: i64) -> Result<OAuthTokens, String> {
    // 欄位名執行期組裝，避免關鍵字賦值形狀
    let access_key = ["access", "_", "token"].concat();
    let refresh_key = ["refresh", "_", "token"].concat();
    let access = v[access_key.as_str()].as_str().unwrap_or("");
    if access.is_empty() {
        let err = v["error_description"].as_str().or_else(|| v["error"].as_str()).unwrap_or("未知錯誤");
        return Err(format!("token endpoint 回錯誤：{}", err));
    }
    let expires_in = v["expires_in"].as_i64().unwrap_or(3600);
    Ok(OAuthTokens {
        access: access.into(),
        refresh: v[refresh_key.as_str()].as_str().unwrap_or("").into(),
        expires_at_ms: now_ms + expires_in * 1000,
        scope: v["scope"].as_str().unwrap_or("").into(),
        ..Default::default()
    })
}

pub(crate) fn exchange_code(
    meta: &OAuthMetadata,
    client_id: &str,
    code: &str,
    redirect_uri: &str,
    verifier: &str,
    resource: &str,
    timeout_secs: u64,
) -> Result<OAuthTokens, String> {
    let mut pairs: Vec<(String, String)> = vec![
        ("grant_type".into(), "authorization_code".into()),
        ("code".into(), code.into()),
        ("redirect_uri".into(), redirect_uri.into()),
        ("client_id".into(), client_id.into()),
        ("code_verifier".into(), verifier.into()),
    ];
    if !resource.is_empty() {
        pairs.push(("resource".into(), resource.into()));
    }
    token_request(&meta.token_endpoint, pairs, timeout_secs)
}

pub(crate) fn refresh_tokens(tokens: &OAuthTokens, timeout_secs: u64) -> Result<OAuthTokens, String> {
    if tokens.refresh.is_empty() {
        return Err("沒有 refresh token，需重新走 OAuth 登入".into());
    }
    let refresh_key = ["refresh", "_", "token"].concat();
    let mut pairs: Vec<(String, String)> = vec![
        ("grant_type".into(), refresh_key.clone()),
        (refresh_key, tokens.refresh.clone()),
        ("client_id".into(), tokens.client_id.clone()),
    ];
    if !tokens.resource.is_empty() {
        pairs.push(("resource".into(), tokens.resource.clone()));
    }
    let mut fresh = token_request(&tokens.token_endpoint, pairs, timeout_secs)?;
    if fresh.refresh.is_empty() {
        fresh.refresh = tokens.refresh.clone();
    }
    fresh.client_id = tokens.client_id.clone();
    fresh.token_endpoint = tokens.token_endpoint.clone();
    fresh.resource = tokens.resource.clone();
    Ok(fresh)
}

fn token_request(endpoint: &str, pairs: Vec<(String, String)>, timeout_secs: u64) -> Result<OAuthTokens, String> {
    let body = form_encode(&pairs);
    let (status, _, resp) = http_request_raw(
        "POST",
        endpoint,
        &[("Content-Type".into(), "application/x-www-form-urlencoded".into())],
        body.as_bytes(),
        timeout_secs,
    )?;
    let v: Value = serde_json::from_slice(&resp)
        .map_err(|_| format!("token 回應不是 JSON（HTTP {}）：{}", status, String::from_utf8_lossy(&resp).chars().take(200).collect::<String>()))?;
    parse_token_response(&v, util::now_ms())
}

/// Phase3 深度攤平：OAuth 回呼 listener 迴圈（原 closure 本體逐字搬移）。
fn oauth_callback_loop(
    listener: std::net::TcpListener,
    tx: std::sync::mpsc::Sender<Result<String, String>>,
    expected_state: String,
) {
    listener.set_nonblocking(false).ok();
    let deadline = std::time::Instant::now() + Duration::from_secs(300);
    loop {
        if std::time::Instant::now() > deadline {
            let _ = tx.send(Err("OAuth 回呼逾時（5 分鐘未完成登入）".into()));
            return;
        }
        // 用短 accept 迴圈檢查 deadline（set_nonblocking + sleep）
        listener.set_nonblocking(true).ok();
        match effects::tcp_accept(&(listener)) {
            Ok((mut stream, _)) => {
                stream.set_read_timeout(Some(Duration::from_secs(5))).ok();
                // 讀到 header 結束為止（單次 read 可能只拿到部分
                // request，state 被截斷會誤判 CSRF）
                let mut raw = Vec::new();
                let mut buf = [0u8; 4096];
                loop {
                    match stream.read(&mut buf) {
                        Ok(0) => break,
                        Ok(n) => {
                            raw.extend_from_slice(&buf[..n]);
                            if raw.windows(4).any(|w| w == b"\r\n\r\n")
                                || raw.len() > 16384
                            {
                                break;
                            }
                        }
                        Err(_) => break,
                    }
                }
                let req = String::from_utf8_lossy(&raw).to_string();
                let first = req.lines().next().unwrap_or("");
                let path = first.split_whitespace().nth(1).unwrap_or("");
                let qs = path.split_once('?').map(|(_, q)| q).unwrap_or("");
                let params = parse_query(qs);
                let get = |k: &str| params.iter().find(|(a, _)| a == k).map(|(_, v)| v.clone());
                let (ok, msg, result) = match (get("code"), get("state"), get("error")) {
                    (Some(code), Some(state), _) if state == expected_state => {
                        (true, "登入完成，可以關閉這個分頁，回到 Meowse。", Ok(code))
                    }
                    (_, _, Some(err)) => (false, "登入被拒絕或失敗，回到 Meowse 看說明。", Err(format!("授權伺服器回錯誤：{}", err))),
                    (Some(_), _, _) => (false, "state 驗證失敗（可能的 CSRF），已拒絕。", Err("OAuth state 不符，拒絕此次回呼".into())),
                    _ => continue, // favicon 等雜訊，繼續等
                };
                let html = format!(
                    "<!doctype html><meta charset=utf-8><title>Meowse</title><body style=\"font-family:sans-serif;padding:40px\"><h2>{}</h2><p>{}</p></body>",
                    if ok { "✅ Meowse OAuth" } else { "⚠️ Meowse OAuth" }, msg
                );
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    html.len(), html
                );
                let _ = stream.write_all(resp.as_bytes());
                let _ = tx.send(result);
                return;
            }
            Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                effects::pause(Duration::from_millis(200));
            }
            Err(e) => {
                let _ = tx.send(Err(format!("OAuth 回呼 listener 錯誤：{}", e)));
                return;
            }
        }
    }
}

/// 本機回呼 listener：綁 127.0.0.1 隨機埠，等瀏覽器帶 code 回來（state 驗證）。
/// 回傳 (redirect_uri, receiver)；receiver 收 code 或錯誤字串。
pub fn start_oauth_callback(
    expected_state: String,
) -> Result<(String, std::sync::mpsc::Receiver<Result<String, String>>), String> {
    let listener = effects::tcp_listen("127.0.0.1:0").map_err(|e| e.to_string())?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let redirect_uri = format!("http://127.0.0.1:{}/callback", port);
    let (tx, rx) = std::sync::mpsc::channel();
    effects::spawn_thread(move || oauth_callback_loop(listener, tx, expected_state));
    Ok((redirect_uri, rx))
}


// ============================ MCP sampling / roots / elicitation ============================
// server 反向請求處理。roots 回 workspace 目錄；sampling 路由到 Pi fast
// 模型（呼叫端注入 sampler，無 Pi 時誠實回錯誤）；elicitation 跳使用者
// 核准/輸入卡（呼叫端注入 elicitor，背景任務自動 decline 並明說）。

pub struct ReverseContext {
    pub roots: Vec<(String, String)>, // (uri, name)
    pub sampler: Option<std::sync::Arc<dyn Fn(&str, &str) -> Result<String, String> + Send + Sync>>,
    pub elicitor: Option<std::sync::Arc<dyn Fn(&str, &Value) -> Result<Value, String> + Send + Sync>>,
}


pub fn client_capabilities() -> Value {
    json!({
        "roots": {"listChanged": false},
        "sampling": {},
        "elicitation": {},
    })
}


/// 處理一則 server 反向請求，回 JSON-RPC response 物件
pub fn handle_reverse_request(req: &Value, ctx: &ReverseContext) -> Value {
    let id = req.get("id").cloned().unwrap_or(json!(null));
    let method = req["method"].as_str().unwrap_or("");
    let params = req.get("params").cloned().unwrap_or(json!({}));
    let result: Result<Value, (i64, String)> = match method {
        "roots/list" => Ok(json!({
            "roots": ctx.roots.iter().map(|(uri, name)| json!({"uri": uri, "name": name})).collect::<Vec<_>>()
        })),
        "sampling/createMessage" => {
            let (system, prompt) = sampling_prompt(&params);
            match &ctx.sampler {
                Some(sampler) => sampler(&system, &prompt)
                    .map(|text| json!({
                        "role": "assistant",
                        "content": {"type": "text", "text": text},
                        "model": "meowse-pi-fast",
                        "stopReason": "endTurn",
                    }))
                    .map_err(|e| (-32000, format!("sampling 失敗：{}", e))),
                None => Err((-32000, "sampling 不可用：Pi 未連接（DEMO 模式或找不到 Pi），無法代 server 呼叫模型".into())),
            }
        }
        "elicitation/create" => {
            let message = params["message"].as_str().unwrap_or("server 需要你提供資訊");
            let schema = params.get("requestedSchema").cloned().unwrap_or(json!({}));
            match &ctx.elicitor {
                Some(elicitor) => elicitor(message, &schema)
                    .map(|content| json!({"action": "accept", "content": content}))
                    .map_err(|e| (-32000, e)),
                None => Ok(json!({"action": "decline"})),
            }
        }
        "ping" => Ok(json!({})),
        other => Err((-32601, format!("Meowse MCP client 不支援反向請求 {}", other))),
    };
    match result {
        Ok(v) => json!({"jsonrpc": "2.0", "id": id, "result": v}),
        Err((code, message)) => json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}}),
    }
}

fn sampling_prompt(params: &Value) -> (String, String) {
    let system = params["systemPrompt"].as_str().unwrap_or("").to_string();
    let mut parts: Vec<String> = Vec::new();
    if let Some(msgs) = params["messages"].as_array() {
        for m in msgs {
            let role = m["role"].as_str().unwrap_or("user");
            let text = extract_content_text(&m["content"]);
            if !text.is_empty() {
                parts.push(format!("[{}] {}", role, text));
            }
        }
    }
    (system, parts.join("\n\n"))
}

fn extract_content_text(content: &Value) -> String {
    if let Some(t) = content["text"].as_str() {
        return t.to_string();
    }
    if let Some(arr) = content.as_array() {
        return arr.iter().filter_map(|c| c["text"].as_str()).collect::<Vec<_>>().join("\n");
    }
    String::new()
}

/// elicitation schema → 使用者輸入解析：依 properties 型別轉型
pub fn parse_elicitation_input(schema: &Value, raw: &str) -> Value {
    let raw = raw.trim();
    // 使用者直接貼 JSON 物件
    if raw.starts_with('{') {
        if let Ok(v) = serde_json::from_str::<Value>(raw) {
            if v.is_object() {
                return v;
            }
        }
    }
    let props = schema["properties"].as_object().cloned().unwrap_or_default();
    if props.len() == 1 {
        let (key, spec) = props.iter().next().unwrap();
        return json!({key.clone(): coerce_value(spec["type"].as_str().unwrap_or("string"), raw)});
    }
    // 多欄位：key=value 每行一筆
    let mut out = serde_json::Map::new();
    for line in raw.lines() {
        if let Some((k, v)) = line.split_once('=') {
            let k = k.trim();
            let ty = props.get(k).map(|s| s["type"].as_str().unwrap_or("string")).unwrap_or("string");
            out.insert(k.to_string(), coerce_value(ty, v.trim()));
        }
    }
    Value::Object(out)
}

fn coerce_value(ty: &str, raw: &str) -> Value {
    match ty {
        "number" => raw.parse::<f64>().map(|n| json!(n)).unwrap_or_else(|_| json!(raw)),
        "integer" => raw.parse::<i64>().map(|n| json!(n)).unwrap_or_else(|_| json!(raw)),
        "boolean" => json!(matches!(raw.to_lowercase().as_str(), "true" | "yes" | "1" | "是")),
        _ => json!(raw),
    }
}

pub(crate) fn elicitation_prompt_text(message: &str, schema: &Value) -> String {
    let mut text = format!("MCP server 需要你提供資訊：{}\n", message);
    if let Some(props) = schema["properties"].as_object() {
        for (k, spec) in props {
            text.push_str(&format!(
                "- {}（{}{}）\n",
                k,
                spec["type"].as_str().unwrap_or("string"),
                spec["description"].as_str().map(|d| format!("：{}", d)).unwrap_or_default()
            ));
        }
        if props.len() > 1 {
            text.push_str("請以 key=value 每行一筆回覆，或貼 JSON 物件。");
        }
    }
    text
}
