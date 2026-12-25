// v0.24.3 更新下載 HTTP(S) 傳輸：http 直連、https 走 OS TLS
// （mcp::connect_tls）；redirect 跨主機剝除認證 header；錯誤訊息
// URL 去 query。網路副作用走 effects 閘門。
#[allow(unused_imports)]
use super::*;

/// 錯誤訊息用 URL 去敏：去掉 query（可能含簽名參數）。
fn redact_url(url: &str) -> String {
    url.split('?').next().unwrap_or(url).to_string()
}

/// 二進位 HTTP(S) GET（無認證版，相容既有呼叫）。
pub fn http_get_bytes(url: &str) -> Result<(u16, Vec<u8>), String> {
    http_get_bytes_auth(url, &[])
}

/// 二進位 HTTP(S) GET（更新檢查/下載用）：http 直連、https 走 OS TLS
/// （mcp::connect_tls，系統 CA + MEOWSE_CA_FILE）。跟 redirect 最多 5 次；
/// 跨主機 redirect 剝除認證 header，避免認證外洩到第三方。上限 64MB。
pub fn http_get_bytes_auth(
    url: &str,
    headers: &[(String, String)],
) -> Result<(u16, Vec<u8>), String> {
    http_get_inner(url, headers, 5)
}

fn http_get_inner(
    url: &str,
    headers: &[(String, String)],
    redirects_left: u8,
) -> Result<(u16, Vec<u8>), String> {
    use std::net::ToSocketAddrs;
    let (https, rest) = if let Some(r) = url.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = url.strip_prefix("http://") {
        (false, r)
    } else {
        return Err(format!("只支援 http/https URL：{}", redact_url(url)));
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
        .map_err(|e| {
            format!(
                "DNS 解析 {} 失敗：{}；下一步：確認更新來源位址正確、公司內網/VPN 已連上，再按檢查更新",
                host, e
            )
        })?
        .next()
        .ok_or_else(|| format!("DNS 解析 {} 無結果；下一步：確認更新來源位址與內網連線", host))?;
    let tcp = effects::tcp_connect_timeout(&addr, Duration::from_secs(10)).map_err(|e| {
        format!(
            "連線 {}:{} 失敗：{}；下一步：確認私人 GitLab/Azure 位址可達（內網/VPN/防火牆），或先手動 sync 新版",
            host, port, e
        )
    })?;
    tcp.set_read_timeout(Some(Duration::from_secs(60))).ok();
    let mut req = format!(
        "GET {} HTTP/1.1\r\nHost: {}\r\nUser-Agent: Meowse/{} (local assistant)\r\n\
Accept: application/json, application/octet-stream, */*\r\n\
Accept-Encoding: identity\r\nConnection: close\r\n",
        path,
        authority,
        env!("CARGO_PKG_VERSION")
    );
    for (k, v) in headers {
        req.push_str(&format!("{}: {}\r\n", k, v));
    }
    req.push_str("\r\n");
    let raw = if https {
        let ca_file = effects::env_var("MEOWSE_CA_FILE")
            .ok()
            .filter(|v| !v.trim().is_empty())
            .map(PathBuf::from);
        let mut stream = crate::mcp::connect_tls(
            tcp,
            &crate::mcp::TlsOptions {
                host: host.clone(),
                ca_file,
                insecure_skip_verify: false,
                client_cert: None,
                revocation_check: false,
            },
        )
        .map_err(|e| {
            format!(
                "TLS 連線 {} 失敗：{}（{}）；下一步：公司內網自簽憑證請設定 MEOWSE_CA_FILE 指向公司 CA",
                host, e.message, e.hint
            )
        })?;
        stream.write_all(req.as_bytes()).map_err(|e| format!("送出請求失敗：{}", e))?;
        read_all_capped(&mut stream)?
    } else {
        let mut stream = tcp;
        stream.write_all(req.as_bytes()).map_err(|e| format!("送出請求失敗：{}", e))?;
        read_all_capped(&mut stream)?
    };
    parse_http_bytes(url, authority, https, &raw, headers, redirects_left)
}

fn read_all_capped<S: Read>(stream: &mut S) -> Result<Vec<u8>, String> {
    let mut raw: Vec<u8> = Vec::new();
    let mut buf = [0u8; 65536];
    loop {
        match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                raw.extend_from_slice(&buf[..n]);
                if raw.len() > 64 * 1024 * 1024 {
                    return Err("回應超過 64MB 上限，已中止".into());
                }
            }
            Err(e) => return Err(format!("讀取回應失敗：{}", e)),
        }
    }
    Ok(raw)
}

fn parse_http_bytes(
    url: &str,
    authority: &str,
    https: bool,
    raw: &[u8],
    headers: &[(String, String)],
    redirects_left: u8,
) -> Result<(u16, Vec<u8>), String> {
    let split = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or("HTTP 回應格式不完整（無 header 結尾）")?;
    let head = String::from_utf8_lossy(&raw[..split]).to_string();
    let mut body = raw[split + 4..].to_vec();
    let status: u16 = head.split_whitespace().nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
    let header = |name: &str| -> String {
        head.lines()
            .skip(1)
            .find_map(|l| {
                let (k, v) = l.split_once(':')?;
                if k.trim().eq_ignore_ascii_case(name) {
                    Some(v.trim().to_string())
                } else {
                    None
                }
            })
            .unwrap_or_default()
    };
    if [301, 302, 303, 307, 308].contains(&status) {
        let loc = header("location");
        if loc.is_empty() {
            return Err(format!("HTTP {} redirect 無 Location", status));
        }
        if redirects_left == 0 {
            return Err("redirect 次數過多".into());
        }
        let next = if loc.starts_with("http://") || loc.starts_with("https://") {
            loc
        } else if let Some(p) = loc.strip_prefix('/') {
            format!("{}://{}/{}", if https { "https" } else { "http" }, authority, p)
        } else {
            format!("{}://{}/{}", if https { "https" } else { "http" }, authority, loc)
        };
        // 跨主機 redirect 剝除認證，避免外洩
        let next_authority = next
            .split("://")
            .nth(1)
            .unwrap_or("")
            .split('/')
            .next()
            .unwrap_or("");
        let next_headers: Vec<(String, String)> = if next_authority == authority {
            headers.to_vec()
        } else {
            headers
                .iter()
                .filter(|(k, _)| {
                    !k.eq_ignore_ascii_case("authorization")
                        && !k.eq_ignore_ascii_case("private-token")
                })
                .cloned()
                .collect()
        };
        return http_get_inner(&next, &next_headers, redirects_left - 1);
    }
    if header("transfer-encoding").to_lowercase().contains("chunked") {
        body = decode_chunked_bytes(&body);
    }
    if status >= 400 {
        let hint = match status {
            401 | 403 => "；下一步：確認認證方式與權限（環境變數/憑證庫條目是否有效、帳號是否有該專案讀取權）",
            404 => "；下一步：確認來源位址、專案路徑與 repo 名稱正確",
            _ => "；下一步：稍後再試，或確認更新來源服務正常",
        };
        return Err(format!(
            "HTTP {} 抓取 {} 失敗{}",
            status,
            redact_url(url),
            hint
        ));
    }
    Ok((status, body))
}

fn decode_chunked_bytes(data: &[u8]) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::new();
    let mut pos = 0usize;
    while pos < data.len() {
        let Some(nl) = data[pos..].windows(2).position(|w| w == b"\r\n") else { break };
        let size_str = String::from_utf8_lossy(&data[pos..pos + nl]).to_string();
        let size = usize::from_str_radix(size_str.trim().split(';').next().unwrap_or(""), 16)
            .unwrap_or(0);
        pos += nl + 2;
        if size == 0 {
            break;
        }
        let end = (pos + size).min(data.len());
        out.extend_from_slice(&data[pos..end]);
        pos = end + 2;
    }
    out
}

