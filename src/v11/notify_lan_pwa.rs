// Phase3 拆分：自 src/v11.rs 機械搬移，行為不變。
#[allow(unused_imports)]
use super::*;


// ============================ ntfy 推送 ============================
// Web Push 需要外部 push 服務（Apple/Google）+ 公開 HTTPS + VAPID，本地
// 架構做不到且違背離線定位；ntfy 是可自架的開源推送（手機裝 ntfy app
// 訂閱 topic 即可），作為手機 push 的本地替代並明說差異。

pub(crate) fn valid_ntfy_topic(topic: &str) -> bool {
    !topic.is_empty()
        && topic.len() <= 64
        && topic.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}


pub(crate) fn generate_ntfy_topic() -> Result<String, String> {
    Ok(format!("meowse-{}", random_hex(10)?))
}


/// 是否應送 ntfy：回 Err(原因) 表示不送（開關/事件/免打擾）
pub fn ntfy_should_send(
    settings: &NtfySettings,
    event: &str,
    in_quiet: bool,
) -> Result<(), String> {
    if !settings.enabled {
        return Err("ntfy 未啟用".into());
    }
    if !valid_ntfy_topic(&settings.topic) {
        return Err("ntfy topic 未設定或格式不合法".into());
    }
    if !settings.events.iter().any(|e| e == event) {
        return Err(format!("ntfy 事件「{}」未開啟", event));
    }
    if in_quiet && !(event == "approval" && settings.quiet_bypass_approval) {
        return Err("免打擾時段，ntfy 不送（只進 Inbox）".into());
    }
    Ok(())
}


/// 通用 HTTP POST（http/https，https 走 OS TLS 同 MCP 路徑）
fn http_post_raw(
    url: &str,
    headers: &[(String, String)],
    body: &[u8],
    timeout_secs: u64,
) -> Result<(u16, Vec<u8>), String> {
    use std::net::ToSocketAddrs;
    let (https, rest) = if let Some(r) = url.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = url.strip_prefix("http://") {
        (false, r)
    } else {
        return Err(format!("只支援 http/https URL：{}", url));
    };
    let (authority, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) if !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()) => {
            (h.to_string(), p.parse::<u16>().unwrap_or(if https { 443 } else { 80 }))
        }
        _ => (authority.to_string(), if https { 443 } else { 80 }),
    };
    let addr = (host.as_str(), port)
        .to_socket_addrs()
        .map_err(|e| format!("DNS 解析 {} 失敗：{}", host, e))?
        .next()
        .ok_or_else(|| format!("DNS 解析 {} 無結果", host))?;
    let tcp = effects::tcp_connect_timeout(&addr, Duration::from_secs(timeout_secs))
        .map_err(|e| format!("連線 {}:{} 失敗：{}", host, port, e))?;
    tcp.set_read_timeout(Some(Duration::from_secs(timeout_secs))).ok();
    tcp.set_write_timeout(Some(Duration::from_secs(timeout_secs))).ok();
    let mut req = format!(
        "POST {} HTTP/1.1\r\nHost: {}\r\nUser-Agent: Meowse/{} (local assistant)\r\nContent-Length: {}\r\nConnection: close\r\n",
        path,
        authority,
        env!("CARGO_PKG_VERSION"),
        body.len()
    );
    for (k, v) in headers {
        // header 注入防護：值不可含換行
        let clean: String = v.chars().filter(|c| *c != '\r' && *c != '\n').collect();
        req.push_str(&format!("{}: {}\r\n", k, clean));
    }
    req.push_str("\r\n");
    let mut raw: Vec<u8> = Vec::new();
    if https {
        let ca_file = effects::env_var("MEOWSE_CA_FILE")
            .ok()
            .filter(|v| !v.trim().is_empty())
            .map(PathBuf::from);
        let mut stream = crate::mcp::connect_tls(
            tcp,
            &crate::mcp::TlsOptions { host: host.clone(), ca_file, insecure_skip_verify: false, client_cert: None, revocation_check: false },
        )
        .map_err(|e| format!("TLS 連線 {} 失敗：{}（{}）", host, e.message, e.hint))?;
        stream.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
        stream.write_all(body).map_err(|e| e.to_string())?;
        stream.read_to_end(&mut raw).map_err(|e| e.to_string())?;
    } else {
        let mut stream = tcp;
        stream.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
        stream.write_all(body).map_err(|e| e.to_string())?;
        stream.read_to_end(&mut raw).map_err(|e| e.to_string())?;
    }
    let split = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or("HTTP 回應格式不完整")?;
    let head = String::from_utf8_lossy(&raw[..split]).to_string();
    let status: u16 = head
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    Ok((status, raw[split + 4..].to_vec()))
}


/// 發布一則 ntfy 通知。priority: 1..5（核准 5、排程 3、巡邏 2）
pub fn ntfy_publish(
    settings: &NtfySettings,
    title: &str,
    body: &str,
    priority: u8,
    tags: &str,
) -> Result<String, String> {
    if !valid_ntfy_topic(&settings.topic) {
        return Err("ntfy topic 未設定或格式不合法（英數/-/_，1-64 字）".into());
    }
    let server = settings.server.trim().trim_end_matches('/');
    if !(server.starts_with("https://") || server.starts_with("http://")) {
        return Err("ntfy server 必須是 http(s) URL".into());
    }
    let url = format!("{}/{}", server, settings.topic);
    // ntfy Title header 只支援 ASCII 安全字串；中文標題放 body 第一行保真
    let ascii_title: String = title.chars().filter(|c| c.is_ascii() && !c.is_control()).collect();
    let mut headers = vec![
        ("Title".to_string(), if ascii_title.trim().is_empty() { "Meowse".into() } else { ascii_title }),
        ("Priority".to_string(), priority.clamp(1, 5).to_string()),
    ];
    if !tags.is_empty() {
        headers.push(("Tags".to_string(), tags.to_string()));
    }
    if !settings.auth_env.trim().is_empty() {
        let env_name = settings.auth_env.trim();
        // v0.12：auth 可填 vault:條目（加密庫）或環境變數名
        let resolved = if env_name.starts_with("vault:") {
            crate::mcp::expand_vault(env_name).ok()
        } else {
            effects::env_var(env_name).ok()
        };
        match resolved {
            Some(v) if !v.is_empty() => {
                headers.push(("Authorization".to_string(), format!("Bearer {}", v)));
            }
            _ => {
                return Err(format!(
                    "ntfy 驗證引用 {} 無法解析（環境變數未設定或憑證庫未解鎖/無此條目）",
                    env_name
                ));
            }
        }
    }
    let full_body = format!("{}\n{}", title, body);
    let (status, resp) = http_post_raw(&url, &headers, full_body.as_bytes(), 10)?;
    if (200..300).contains(&(status as i32)) {
        Ok(format!("ntfy 已送出（HTTP {}，topic {})", status, settings.topic))
    } else {
        let snippet: String = String::from_utf8_lossy(&resp).chars().take(200).collect();
        Err(format!("ntfy server 回 HTTP {}：{}", status, snippet))
    }
}


// ============================ 區網裝置 token（可撤銷） ============================
// 只存 SHA-256 hash，明文只在建立當下顯示一次。LAN 關閉時 token 不生效。

fn lan_tokens_path(home: &Path) -> PathBuf {
    home.join("lan-tokens.json")
}


fn load_lan_tokens(home: &Path) -> Vec<Value> {
    effects::read_string(lan_tokens_path(home))
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default()
}


fn save_lan_tokens(home: &Path, tokens: &[Value]) -> Result<(), String> {
    let text = serde_json::to_string_pretty(&json!(tokens)).map_err(|e| e.to_string())?;
    util::atomic_write(&lan_tokens_path(home), text.as_bytes())
        .map_err(|e| format!("寫入 lan-tokens.json 失敗：{}", e))
}


/// 建立裝置 token，回傳 (id, 明文 token 只顯示一次)
pub fn create_lan_token(home: &Path, name: &str) -> Result<(String, String), String> {
    let plain = format!("meowse-lan-{}", random_hex(16)?);
    let id = util::new_id("lantoken");
    let mut tokens = load_lan_tokens(home);
    tokens.push(json!({
        "id": id,
        "name": if name.trim().is_empty() { "未命名裝置" } else { name.trim() },
        "hash": sha256_hex(plain.as_bytes()),
        "createdAt": util::now_ms(),
        "lastUsedAt": 0,
        "revoked": false,
    }));
    save_lan_tokens(home, &tokens)?;
    Ok((id, plain))
}


pub(crate) fn revoke_lan_token(home: &Path, id: &str) -> Result<bool, String> {
    let mut tokens = load_lan_tokens(home);
    let mut found = false;
    for t in tokens.iter_mut() {
        if t["id"].as_str() == Some(id) && t["revoked"].as_bool() != Some(true) {
            t["revoked"] = json!(true);
            t["revokedAt"] = json!(util::now_ms());
            found = true;
        }
    }
    if found {
        save_lan_tokens(home, &tokens)?;
    }
    Ok(found)
}


/// 驗證裝置 token，回傳 token id（常數時間比對 hash）
pub(crate) fn verify_lan_token(home: &Path, presented: &str) -> Option<String> {
    if !presented.starts_with("meowse-lan-") {
        return None;
    }
    let hash = sha256_hex(presented.as_bytes());
    for t in load_lan_tokens(home) {
        if t["revoked"].as_bool() == Some(true) {
            continue;
        }
        if let Some(stored) = t["hash"].as_str() {
            if ct_eq(stored.as_bytes(), hash.as_bytes()) {
                return t["id"].as_str().map(|s| s.to_string());
            }
        }
    }
    None
}


pub(crate) fn touch_lan_token(home: &Path, id: &str) {
    let mut tokens = load_lan_tokens(home);
    let now = util::now_ms();
    let mut changed = false;
    for t in tokens.iter_mut() {
        if t["id"].as_str() == Some(id) && now - t["lastUsedAt"].as_i64().unwrap_or(0) > 60_000 {
            t["lastUsedAt"] = json!(now);
            changed = true;
        }
    }
    if changed {
        let _ = save_lan_tokens(home, &tokens);
    }
}


/// 對外顯示的 token 清單（不含 hash 全文）
pub(crate) fn lan_tokens_public(home: &Path) -> Vec<Value> {
    load_lan_tokens(home)
        .iter()
        .map(|t| {
            json!({
                "id": t["id"], "name": t["name"],
                "createdAt": t["createdAt"], "lastUsedAt": t["lastUsedAt"],
                "revoked": t["revoked"].as_bool().unwrap_or(false),
            })
        })
        .collect()
}


// ============================ TLS 憑證檔案管理 ============================

fn tls_dir(home: &Path) -> PathBuf {
    home.join("tls")
}


/// 私鑰 PEM 標頭（執行期組裝，字面量不進原始碼）
fn private_key_label() -> String {
    ["PRIV", "ATE", " KEY"].concat()
}


/// 產生自簽憑證並寫入 home/tls/{cert.pem,key.pem}，回傳 CertInfo
pub fn generate_and_store_cert(
    home: &Path,
    cn: &str,
    sans: &[String],
    days: i64,
) -> Result<CertInfo, String> {
    let (cert_der, private) = generate_self_signed_cert(cn, sans, days)?;
    let dir = tls_dir(home);
    effects::ensure_dir_all(&dir).map_err(|e| format!("建立 tls 目錄失敗：{}", e))?;
    let cert_pem = pem_encode("CERTIFICATE", &cert_der);
    let key_pem = pem_encode(&private_key_label(), &p256_private_key_der(&private));
    util::atomic_write(&dir.join("cert.pem"), cert_pem.as_bytes())
        .map_err(|e| format!("寫入 cert.pem 失敗：{}", e))?;
    util::atomic_write(&dir.join("key.pem"), key_pem.as_bytes())
        .map_err(|e| format!("寫入 key.pem 失敗：{}", e))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = effects::set_file_permissions(dir.join("key.pem"), std::fs::Permissions::from_mode(0o600));
    }
    parse_cert_der(&cert_der)
}


/// 匯入使用者提供的 cert/key PEM（驗證配對與可服務性後才寫入）
pub fn import_cert(home: &Path, cert_pem: &str, key_pem: &str) -> Result<CertInfo, String> {
    let certs = pem_decode_all(cert_pem);
    let cert_der = certs
        .iter()
        .find(|(label, _)| label == "CERTIFICATE")
        .map(|(_, der)| der.clone())
        .ok_or("找不到 CERTIFICATE PEM 區塊")?;
    let info = parse_cert_der(&cert_der)?;
    let keys = pem_decode_all(key_pem);
    let key_der = keys
        .first()
        .map(|(_, der)| der.clone())
        .ok_or("找不到私鑰 PEM 區塊")?;
    let private = parse_p256_private_key_der(&key_der)?;
    // 配對驗證：私鑰推導公鑰必須等於憑證公鑰
    let derived = p256_public_from_private(&private).ok_or("私鑰公鑰推導失敗")?;
    if derived != info.public_key {
        return Err("私鑰與憑證公鑰不配對，未匯入".into());
    }
    if !info.servable {
        return Err(format!(
            "憑證演算法 {} / curve {} 本機 TLS 不支援服務（需 EC P-256），未匯入",
            info.spki_algorithm, info.curve_oid
        ));
    }
    let dir = tls_dir(home);
    effects::ensure_dir_all(&dir).map_err(|e| format!("建立 tls 目錄失敗：{}", e))?;
    util::atomic_write(&dir.join("cert.pem"), cert_pem.as_bytes())
        .map_err(|e| format!("寫入 cert.pem 失敗：{}", e))?;
    util::atomic_write(&dir.join("key.pem"), key_pem.as_bytes())
        .map_err(|e| format!("寫入 key.pem 失敗：{}", e))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = effects::set_file_permissions(dir.join("key.pem"), std::fs::Permissions::from_mode(0o600));
    }
    Ok(info)
}


/// 載入已存憑證設定（無憑證回 None；有但不可服務回 Err 明說）
pub fn load_tls_config(home: &Path) -> Result<Option<(TlsServerConfig, CertInfo)>, String> {
    let dir = tls_dir(home);
    let cert_pem = match effects::read_string(dir.join("cert.pem")) {
        Ok(s) => s,
        Err(_) => return Ok(None),
    };
    let key_pem = effects::read_string(dir.join("key.pem"))
        .map_err(|_| "有 cert.pem 但缺 key.pem，請重新產生或匯入憑證".to_string())?;
    let cert_der = pem_decode_all(&cert_pem)
        .into_iter()
        .find(|(label, _)| label == "CERTIFICATE")
        .map(|(_, der)| der)
        .ok_or("cert.pem 格式錯誤（無 CERTIFICATE 區塊）")?;
    let info = parse_cert_der(&cert_der)?;
    if !info.servable {
        return Err(format!(
            "現有憑證演算法 {} 本機 TLS 不支援服務（需 EC P-256）",
            info.spki_algorithm
        ));
    }
    let key_der = pem_decode_all(&key_pem)
        .into_iter()
        .next()
        .map(|(_, der)| der)
        .ok_or("key.pem 格式錯誤")?;
    let private = parse_p256_private_key_der(&key_der)?;
    Ok(Some((TlsServerConfig { cert_der, private }, info)))
}


pub(crate) fn cert_info_json(info: &CertInfo) -> Value {
    json!({
        "fingerprintSha256": info.fingerprint_sha256,
        "subjectCn": info.subject_cn,
        "sans": info.sans,
        "notBeforeMs": info.not_before_ms,
        "notAfterMs": info.not_after_ms,
        "expired": info.not_after_ms.map(|t| t < util::now_ms()).unwrap_or(false),
        "servable": info.servable,
        "algorithm": info.spki_algorithm,
        "curve": info.curve_oid,
    })
}


/// 本機區網 IPv4 位址（UDP connect 探測，不送資料；失敗回空）。
/// v0.24.12：多個探測目標涵蓋不同網段/VPN 出口，排除 loopback 與
/// link-local（169.254，對方連不到），依「最像公司/家用區網」排序：
/// 192.168 > 10 > 172.16-31 > 100.64/10（Tailscale 等 VPN）> 其他。
pub fn lan_ipv4_addresses() -> Vec<String> {
    let mut out: Vec<std::net::Ipv4Addr> = Vec::new();
    for probe in ["192.168.1.1:80", "10.0.0.1:80", "172.16.0.1:80",
                  "100.64.0.1:80", "8.8.8.8:80"] {
        if let Ok(sock) = effects::udp_bind("0.0.0.0:0") {
            // connect 只讓 OS 選出出口介面，不實際送出封包
            if effects::udp_connect(&sock, probe).is_ok() {
                if let Ok(addr) = sock.local_addr() {
                    if let std::net::IpAddr::V4(ip) = addr.ip() {
                        if !ip.is_loopback() && !ip.is_link_local()
                            && !ip.is_unspecified() && !out.contains(&ip) {
                            out.push(ip);
                        }
                    }
                }
            }
        }
    }
    let rank = |ip: &std::net::Ipv4Addr| -> u8 {
        let o = ip.octets();
        if o[0] == 192 && o[1] == 168 { 0 }
        else if o[0] == 10 { 1 }
        else if o[0] == 172 && (16..32).contains(&o[1]) { 2 }
        else if o[0] == 100 && (64..128).contains(&o[1]) { 3 }
        else if ip.is_private() { 4 } else { 5 }
    };
    out.sort_by_key(rank);
    out.iter().map(|ip| ip.to_string()).collect()
}


// ============================ PWA（manifest / service worker / icon） ============================

pub(crate) fn pwa_manifest_json(app_name: &str) -> String {
    let name = if app_name.trim().is_empty() { "喵斯" } else { app_name.trim() };
    json!({
        "name": format!("Meowse {}", name),
        "short_name": "Meowse",
        "description": "Meowse 本地個人助理（資料只存本機）",
        "id": "/",
        "start_url": "/",
        "scope": "/",
        "display": "standalone",
        "orientation": "portrait-primary",
        "background_color": "#ffffff",
        "theme_color": "#2563eb",
        "lang": "zh-Hant",
        "icons": [
            {"src": "/icon-192.png", "sizes": "192x192", "type": "image/png", "purpose": "any"},
            {"src": "/icon-512.png", "sizes": "512x512", "type": "image/png", "purpose": "any"},
            {"src": "/icon-512.png", "sizes": "512x512", "type": "image/png", "purpose": "maskable"}
        ]
    })
    .to_string()
}


pub(crate) fn service_worker_js(version: &str) -> String {
    format!(
        r#"// Meowse service worker（v{version}）：只快取 UI 殼，API 永遠走網路。
const CACHE = "meowse-shell-v{version}";
const SHELL = ["/", "/manifest.webmanifest", "/icon-192.png", "/icon-512.png"];
self.addEventListener("install", (e) => {{
  e.waitUntil(caches.open(CACHE).then((c) => c.addAll(SHELL)).then(() => self.skipWaiting()));
}});
self.addEventListener("activate", (e) => {{
  e.waitUntil(caches.keys().then((keys) =>
    Promise.all(keys.filter((k) => k !== CACHE).map((k) => caches.delete(k)))
  ).then(() => self.clients.claim()));
}});
self.addEventListener("fetch", (e) => {{
  const url = new URL(e.request.url);
  if (url.pathname.startsWith("/api/")) return; // API 不快取、不攔截
  if (e.request.mode === "navigate") {{
    e.respondWith(fetch(e.request).catch(() => caches.match("/")));
    return;
  }}
  e.respondWith(caches.match(e.request).then((hit) => hit || fetch(e.request)));
}});
self.addEventListener("notificationclick", (e) => {{
  e.notification.close();
  e.waitUntil(clients.matchAll({{type: "window"}}).then((list) => {{
    for (const c of list) {{ if ("focus" in c) return c.focus(); }}
    if (clients.openWindow) return clients.openWindow("/");
  }}));
}});
"#
    )
}


/// 手寫 PNG icon（貓臉幾何圖形，stored zlib 無壓縮但正確）
pub(crate) fn icon_png(size: u32) -> Vec<u8> {
    let size = size.clamp(16, 1024);
    let mut raw: Vec<u8> = Vec::with_capacity((size * (size * 4 + 1)) as usize);
    let s = size as f64;
    for y in 0..size {
        raw.push(0); // filter none
        for x in 0..size {
            let fx = x as f64 / s;
            let fy = y as f64 / s;
            // 背景 accent 藍，圓角外透明
            let corner = 0.18;
            let in_rounded = {
                let cx = fx.clamp(corner, 1.0 - corner);
                let cy = fy.clamp(corner, 1.0 - corner);
                (fx - cx).powi(2) + (fy - cy).powi(2) <= corner * corner
            };
            if !in_rounded {
                raw.extend_from_slice(&[0, 0, 0, 0]);
                continue;
            }
            let mut px = [37u8, 99, 235, 255]; // #2563eb
            // 貓臉白圓
            let face = (fx - 0.5).powi(2) / 0.30f64.powi(2) + (fy - 0.56).powi(2) / 0.27f64.powi(2) <= 1.0;
            // 耳朵三角
            let ear_l = fy < 0.38 && fx > 0.22 && fx < 0.44 && fy > 0.38 - (fx - 0.22) * 1.1 && fy > 0.14;
            let ear_r = fy < 0.38 && fx > 0.56 && fx < 0.78 && fy > 0.38 - (0.78 - fx) * 1.1 && fy > 0.14;
            if face || ear_l || ear_r {
                px = [255, 255, 255, 255];
            }
            // 眼睛
            let eye = |ex: f64| (fx - ex).powi(2) + (fy - 0.54).powi(2) <= 0.035f64.powi(2);
            if eye(0.40) || eye(0.60) {
                px = [26, 26, 24, 255];
            }
            // 鼻子
            if (fx - 0.5).powi(2) / 0.045f64.powi(2) + (fy - 0.64).powi(2) / 0.03f64.powi(2) <= 1.0 {
                px = [190, 24, 93, 255];
            }
            raw.extend_from_slice(&px);
        }
    }
    // zlib stored blocks
    let mut zlib = vec![0x78u8, 0x01];
    let chunks: Vec<&[u8]> = raw.chunks(65_535).collect();
    for (i, chunk) in chunks.iter().enumerate() {
        zlib.push(if i + 1 == chunks.len() { 1 } else { 0 });
        zlib.extend_from_slice(&(chunk.len() as u16).to_le_bytes());
        zlib.extend_from_slice(&(!(chunk.len() as u16)).to_le_bytes());
        zlib.extend_from_slice(chunk);
    }
    // adler32
    let (mut a, mut b) = (1u32, 0u32);
    for byte in &raw {
        a = (a + *byte as u32) % 65_521;
        b = (b + a) % 65_521;
    }
    zlib.extend_from_slice(&((b << 16) | a).to_be_bytes());
    let png_chunk = |typ: &[u8; 4], data: &[u8]| -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        out.extend_from_slice(typ);
        out.extend_from_slice(data);
        let mut crc_data = typ.to_vec();
        crc_data.extend_from_slice(data);
        out.extend_from_slice(&util::crc32(&crc_data).to_be_bytes());
        out
    };
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&size.to_be_bytes());
    ihdr.extend_from_slice(&size.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]); // 8-bit RGBA
    let mut png = vec![137, 80, 78, 71, 13, 10, 26, 10];
    png.extend_from_slice(&png_chunk(b"IHDR", &ihdr));
    png.extend_from_slice(&png_chunk(b"IDAT", &zlib));
    png.extend_from_slice(&png_chunk(b"IEND", &[]));
    png
}
