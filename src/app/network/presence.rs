//! v0.24.12 Network 連線強化：內網 HTTP 同 port、自動偵測位址、
//! 白話診斷、連線狀態（presence）探測與退避重連。
//!
//! 根因回顧：助理連線的 hello/message 本來就走主 server 的 port，
//! 但舊引導範例寫的是區網裝置 TLS port（7789，預設關閉＋自簽憑證），
//! 位址又全靠使用者手填、填錯沒有任何檢查，所以「很難連上」。
//! 本模組把位址偵測、誤填修正、失敗分類、狀態探測收在同一處：
//! 使用者只需要按「一鍵產生邀請」、複製整段文字給對方貼上。
#[allow(unused_imports)]
use crate::app::*;

/// 離線退避：15s 起倍增、上限 300s（狀態可見，見 presence.nextRetryAt）。
pub fn network_backoff_ms(failures: u32) -> i64 {
    let shift = failures.saturating_sub(1).min(5);
    (15_000i64 << shift).min(300_000)
}

fn is_private_ip(host: &str) -> bool {
    match host.parse::<std::net::Ipv4Addr>() {
        Ok(ip) => {
            ip.is_private()
                || ip.is_loopback()
                || (ip.octets()[0] == 100 && (64..128).contains(&ip.octets()[1]))
        }
        Err(_) => false,
    }
}

fn is_loopback_host(host: &str) -> bool {
    host == "localhost"
        || host == "::1"
        || host
            .parse::<std::net::Ipv4Addr>()
            .map(|ip| ip.is_loopback())
            .unwrap_or(false)
}

/// 解析使用者填的位址：裸 IP、IP:port、http(s)://host[:port] 都接受，
/// 缺 scheme 補 http（內網不強制 https）、缺 port 補 default_port。
/// 回傳 (scheme, host, port, 正規化位址)。
pub(crate) fn parse_endpoint(
    raw: &str,
    default_port: u16,
) -> Result<(String, String, u16, String), String> {
    let raw = raw.trim().trim_end_matches('/');
    if raw.is_empty() {
        return Err("位址是空的".into());
    }
    if raw.contains(char::is_whitespace) || raw.contains('@') || raw.len() > 300 {
        return Err(
            "位址格式不正確：請填像 192.168.1.10 或 http://192.168.1.10:7788 這樣的位址".into(),
        );
    }
    let (scheme, rest) = if let Some(r) = raw.strip_prefix("http://") {
        ("http", r)
    } else if let Some(r) = raw.strip_prefix("https://") {
        ("https", r)
    } else if raw.contains("://") {
        return Err(
            "位址只支援 http（內網）或 https（反向代理）：請改成 http://你的區網IP:主port".into(),
        );
    } else {
        ("http", raw)
    };
    let authority = rest.split('/').next().unwrap_or("");
    let (host, port) = if let Some(bracket) = authority.strip_prefix('[') {
        let (h, tail) = bracket
            .split_once(']')
            .ok_or("位址格式不正確：IPv6 位址要用 [ ] 包起來")?;
        let p = tail
            .strip_prefix(':')
            .map(|p| p.parse::<u16>().map_err(|_| "port 不是數字".to_string()))
            .transpose()?
            .unwrap_or(default_port);
        (h.to_string(), p)
    } else if let Some((h, p)) = authority.rsplit_once(':') {
        if p.is_empty() || !p.chars().all(|c| c.is_ascii_digit()) {
            return Err("port 不是數字：請確認位址最後的 :數字 是 Meowse 的主 port".into());
        }
        (
            h.to_string(),
            p.parse::<u16>().map_err(|_| "port 超出範圍".to_string())?,
        )
    } else {
        (authority.to_string(), default_port)
    };
    if host.is_empty()
        || !host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ':'))
    {
        return Err(
            "位址格式不正確：請填像 192.168.1.10 或 http://192.168.1.10:7788 這樣的位址".into(),
        );
    }
    let shown_host = if host.contains(':') {
        format!("[{}]", host)
    } else {
        host.clone()
    };
    Ok((
        scheme.into(),
        host,
        port,
        format!("{}://{}:{}", scheme, shown_host, port),
    ))
}

fn diag(code: &str, title: &str, next_step: &str) -> Value {
    json!({"code": code, "title": title, "nextStep": next_step})
}

/// 把傳輸層原始錯誤分類成白話診斷（不把英文 OS 錯誤丟給使用者）。
pub(crate) fn classify_transport_error(endpoint: &str, raw: &str) -> Value {
    let r = raw.to_ascii_lowercase();
    if r.contains("dns")
        || r.contains("name or service")
        || r.contains("no such host")
        || r.contains("11001")
    {
        diag(
            "dns",
            &format!("找不到這個位址（{}）：主機名稱解析不到", endpoint),
            "確認位址沒打錯；內網建議直接用對方的區網 IP（例如 192.168.1.10），不要用主機名稱。",
        )
    } else if r.contains("tls") || r.contains("certificate") || r.contains("handshake") {
        diag("tls", &format!("連到 {} 了，但 https 加密交握失敗", endpoint),
            "內網連線不需要 https：把位址改成 http://對方區網IP:主port（與 Meowse 主畫面同一個 port）再試。")
    } else if r.contains("refused") || r.contains("10061") {
        diag("refused", &format!("{} 有回應拒絕：那個 port 沒有 Meowse 在聽", endpoint),
            "請對方確認 Meowse 已開啟、且位址的 port 是主 port（預設 7788，不是區網裝置的 7789）；也可能是對方防火牆直接拒絕，請對方允許 Meowse 通訊。")
    } else if r.contains("unreachable")
        || r.contains("10051")
        || r.contains("10065")
        || r.contains("no route")
    {
        diag("unreachable", &format!("到不了 {}：不在同一個網路", endpoint),
            "兩台電腦要在同一個區網或 VPN：確認 Wi-Fi/公司網路相同、在家連公司先連 VPN，再重新產生邀請（位址可能已變）。")
    } else if r.contains("timed out")
        || r.contains("timeout")
        || r.contains("10060")
        || r.contains("would block")
    {
        diag("timeout", &format!("連 {} 等太久沒回應", endpoint),
            "常見原因：不在同一個區網/VPN、對方電腦休眠或 Meowse 沒開、或防火牆默默擋下。先確認同網路與對方開機中，再請對方檢查 Windows 防火牆是否允許 Meowse。")
    } else if r.contains("reset") || r.contains("10054") || r.contains("broken pipe") {
        diag("reset", &format!("連到 {} 後被中斷", endpoint),
            "對方 Meowse 可能剛重啟或那個 port 不是 Meowse：請對方確認 Meowse 開著、位址是主 port，再試一次。")
    } else {
        diag("unknown", &format!("連不到 {}", endpoint),
            "先確認：同一個區網/VPN、對方 Meowse 開著、位址是 http://區網IP:主port（預設 7788）。可用「自我檢測」把結果複製給對方對照。")
    }
}

/// 對方 HTTP 回應的錯誤分類（邀請碼、封鎖、簽章、版本等）。
pub(crate) fn classify_peer_error(status: u16, resp_error: &str) -> Value {
    let e = resp_error;
    if e.contains("邀請碼") {
        diag("invite_invalid", "邀請碼無效、已使用或已過期",
            "請對方重新按「一鍵產生邀請」給你一組新的（24 小時內有效、只能用一次），整段文字貼上即可。")
    } else if e.contains("已有連線") {
        diag(
            "already_connected",
            "你們已經連線過了",
            "到設定＞連線看已連線清單；要重新互加，先雙方都「解除連線」刪掉舊的，再重新邀請。",
        )
    } else if e.contains("封鎖") {
        diag(
            "blocked",
            "這條連線被封鎖了",
            "到設定＞連線解除封鎖後再試；若是對方封鎖你，需要對方那邊解除。",
        )
    } else if e.contains("簽章") || e.contains("未連線的助理") {
        diag(
            "signature",
            "對方不認得這條連線（密鑰對不上）",
            "通常是其中一邊刪過連線或換了資料目錄：雙方都解除連線，重新邀請互加一次。",
        )
    } else if status == 429 || e.contains("太頻繁") {
        diag(
            "rate_limited",
            "嘗試太頻繁，被暫時擋下",
            "等一分鐘後再試一次就好，不用改設定。",
        )
    } else if e.contains("時間戳") {
        diag(
            "clock",
            "兩台電腦的時間差太多",
            "請雙方把系統時間設為自動同步後再試（訊息防重放需要時間接近）。",
        )
    } else {
        diag(
            "peer_error",
            &format!("對方 Meowse 回覆錯誤：{}", e),
            "確認雙方 Meowse 都更新到最新版後再試；還是不行，把這段訊息複製給對方對照。",
        )
    }
}

impl App {
    /// main 啟動時告知實際綁定位址與主 port（port 被占用會往上找，
    /// 邀請位址必須用實際 port，不能假設 7788）。
    pub fn set_serve_addr(&self, bind: &str, port: u16) {
        *self.serve_addr.lock_recover() = Some((bind.to_string(), port));
    }

    pub(crate) fn serve_bind_port(&self) -> (String, u16) {
        if let Some(v) = self.serve_addr.lock_recover().clone() {
            return v;
        }
        let cfg = self.store.lock_recover().db.config.clone();
        let port = self
            .api_base
            .lock_recover()
            .rsplit(':')
            .next()
            .and_then(|p| p.trim_end_matches('/').parse::<u16>().ok())
            .unwrap_or(cfg.port);
        (cfg.bind_addr, port)
    }

    /// 我的可達位址：自動偵測區網 IP＋主 port（http，同 port）。
    pub(crate) fn my_address_json(&self) -> Value {
        let (bind, port) = self.serve_bind_port();
        let lan_reachable = bind == "0.0.0.0";
        let candidates: Vec<String> = if lan_reachable {
            crate::v11::lan_ipv4_addresses()
                .iter()
                .map(|ip| format!("http://{}:{}", ip, port))
                .collect()
        } else {
            Vec::new()
        };
        let warning = if !lan_reachable {
            "目前只綁 127.0.0.1（只限本機），對方連不到你。到設定＞一般把綁定位址改回 0.0.0.0 並重新啟動 Meowse，再產生邀請。"
        } else if candidates.is_empty() {
            "偵測不到區網 IP：確認這台電腦有連上區網/VPN；或在進階欄位手動填你的區網 IP。"
        } else {
            ""
        };
        json!({"bind": bind, "port": port, "lanReachable": lan_reachable,
               "candidates": candidates,
               "recommended": candidates.first().cloned().unwrap_or_default(),
               "warning": warning})
    }

    /// 正規化「我的位址」：空值自動偵測；誤填區網 TLS port 或內網 https
    /// 自動修正回主 port http 並附 note 告知（不默默改）。
    pub(crate) fn normalize_my_endpoint(
        &self,
        raw: &str,
    ) -> Result<(String, Option<String>), String> {
        let (_, main_port) = self.serve_bind_port();
        if raw.trim().is_empty() {
            let mine = self.my_address_json();
            let rec = mine["recommended"].as_str().unwrap_or("");
            if rec.is_empty() {
                return Err(mine["warning"]
                    .as_str()
                    .unwrap_or("偵測不到你的區網位址")
                    .into());
            }
            return Ok((rec.to_string(), None));
        }
        let (scheme, host, port, normalized) = parse_endpoint(raw, main_port)?;
        let lan = crate::v11::load_v11_settings(&self.home).lan;
        if port == lan.port && port != main_port {
            let fixed = format!("http://{}:{}", host, main_port);
            return Ok((fixed, Some(format!(
                "已自動修正：{} 是區網裝置存取的 port（預設關閉、還要 https），助理連線不用另外開 port，已改用主 port {}（http，同一個 port）。",
                lan.port, main_port))));
        }
        if scheme == "https" && is_private_ip(&host) && port == main_port {
            return Ok((format!("http://{}:{}", host, port), Some(
                "已自動修正：內網連線不需要 https，已改成 http（同一個 port）；訊息仍有簽章保護。".into())));
        }
        if is_loopback_host(&host) {
            return Ok((normalized, Some(
                "提醒：127.0.0.1 只有你自己這台電腦連得到，對方在另一台電腦會連不上；同機測試才用這個位址。".into())));
        }
        Ok((normalized, None))
    }

    /// 健康檢查探測：GET /api/health（免 token、只回版本與存活）。
    pub(crate) fn probe_health(&self, endpoint: &str, timeout_secs: u64) -> Result<Value, Value> {
        let (status, _h, body) = crate::v12::http_request_raw(
            "GET",
            &format!("{}/api/health", endpoint.trim_end_matches('/')),
            &[],
            &[],
            timeout_secs,
        )
        .map_err(|e| classify_transport_error(endpoint, &e))?;
        let resp: Value = serde_json::from_slice(&body).unwrap_or(json!({}));
        if status != 200 || resp["ok"].as_bool() != Some(true) || resp["version"].as_str().is_none()
        {
            return Err(diag("not_meowse",
                &format!("{} 有服務在回應，但不是 Meowse", endpoint),
                "確認位址的 port 是 Meowse 主 port（預設 7788）；那個 port 可能被其他程式占用，請對方看 Meowse 啟動時印出的實際 port。"));
        }
        Ok(resp)
    }

    /// 一鍵診斷任意位址（對方給的位址先測通不通、卡在哪一層）。
    pub(crate) fn network_diagnose(&self, raw_endpoint: &str) -> Value {
        let parsed = parse_endpoint(raw_endpoint, 7788);
        let endpoint = match parsed {
            Ok((_, _, _, n)) => n,
            Err(e) => {
                return json!({"ok": false, "endpoint": raw_endpoint,
                "diagnosis": diag("bad_address", &e,
                    "位址範例：http://192.168.1.10:7788（對方區網 IP＋主 port，http 即可）。")})
            }
        };
        match self.probe_health(&endpoint, 5) {
            Ok(health) => json!({"ok": true, "endpoint": endpoint,
                "version": health["version"],
                "diagnosis": diag("ok", "連得到，對方 Meowse 正常運作",
                    "位址沒問題：直接貼上邀請文字配對，或傳訊息試試。")}),
            Err(d) => {
                let copy = format!(
                    "Meowse 連線診斷：位址 {}；結果：{}；下一步：{}",
                    endpoint,
                    d["title"].as_str().unwrap_or(""),
                    d["nextStep"].as_str().unwrap_or("")
                );
                json!({"ok": false, "endpoint": endpoint, "diagnosis": d, "copyText": copy})
            }
        }
    }

    /// 自我檢測：綁定、候選位址、本機健康、候選介面可達性＋可複製資訊。
    pub(crate) fn network_selftest(&self) -> Value {
        let mine = self.my_address_json();
        let port = mine["port"].as_u64().unwrap_or(7788) as u16;
        let mut checks = Vec::new();
        checks.push(json!({"label": "區網可達（綁定位址）",
            "ok": mine["lanReachable"],
            "detail": if mine["lanReachable"].as_bool() == Some(true) {
                format!("綁 {}:{}，同區網裝置連得到（靠 token 與簽章保護）", mine["bind"], port)
            } else { mine["warning"].as_str().unwrap_or("").to_string() }}));
        let cands = mine["candidates"].as_array().cloned().unwrap_or_default();
        checks.push(json!({"label": "自動偵測到的我的位址",
        "ok": !cands.is_empty(),
        "detail": if cands.is_empty() {
            "偵測不到區網 IP：確認有連上區網/VPN，或手動填區網 IP".to_string()
        } else {
            cands.iter().filter_map(|c| c.as_str()).collect::<Vec<_>>().join("、")
        }}));
        let self_health = self.probe_health(&format!("http://127.0.0.1:{}", port), 3);
        checks.push(json!({"label": "本機 Meowse 健康檢查",
        "ok": self_health.is_ok(),
        "detail": match &self_health {
            Ok(h) => format!("正常（版本 {}）", h["version"].as_str().unwrap_or("?")),
            Err(d) => d["title"].as_str().unwrap_or("").to_string(),
        }}));
        // 候選 IP 自連：證明該介面有在聽；防火牆入站擋不擋只有對方測得出，誠實標示
        let mut iface_ok = Vec::new();
        for c in &cands {
            if let Some(ep) = c.as_str() {
                if let Ok((_, host, p, _)) = parse_endpoint(ep, port) {
                    if let Ok(addr) = format!("{}:{}", host, p).parse::<std::net::SocketAddr>() {
                        if effects::tcp_connect_timeout(&addr, Duration::from_secs(2)).is_ok() {
                            iface_ok.push(ep.to_string());
                        }
                    }
                }
            }
        }
        checks.push(json!({"label": "區網介面監聽中",
            "ok": !iface_ok.is_empty(),
            "detail": if iface_ok.is_empty() {
                "候選位址自連失敗：Meowse 可能只綁本機，或介面已變更，重新啟動 Meowse 再測".to_string()
            } else {
                format!("{} 自連成功。注意：防火牆是否放行入站，只有對方實際連一次才知道；對方連不到時先檢查 Windows 防火牆是否允許 Meowse。",
                    iface_ok.join("、"))
            }}));
        let rec = mine["recommended"].as_str().unwrap_or("");
        let copy = format!(
            "我的 Meowse 位址：{}（http、主 port {}，不用 https、不用另外開 port）。版本 {}。連不到時請告訴我你那邊的診斷結果。",
            if rec.is_empty() { "（偵測不到，請看自我檢測）" } else { rec },
            port, VERSION);
        json!({"ok": checks.iter().all(|c| c["ok"].as_bool() == Some(true)),
               "checks": checks, "myAddress": mine, "copyText": copy})
    }

    pub(crate) fn presence_of(&self, conn_id: &str) -> Value {
        self.network_presence
            .lock_recover()
            .get(conn_id)
            .cloned()
            .unwrap_or_else(|| {
                json!({"state": "unknown", "detail": "尚未檢測",
                "checkedAt": 0, "failures": 0, "nextRetryAt": 0})
            })
    }

    pub(crate) fn network_summary(&self) -> Value {
        let conns = {
            let store = self.store.lock_recover();
            store
                .db
                .connections
                .iter()
                .map(|c| {
                    (
                        c["id"].as_str().unwrap_or("").to_string(),
                        c["blocked"].as_bool() == Some(true),
                    )
                })
                .collect::<Vec<_>>()
        };
        let (mut online, mut offline, mut blocked) = (0u64, 0u64, 0u64);
        for (id, is_blocked) in &conns {
            if *is_blocked {
                blocked += 1;
                continue;
            }
            match self.presence_of(id)["state"].as_str() {
                Some("online") => online += 1,
                Some("offline") => offline += 1,
                _ => {}
            }
        }
        let total = conns.len() as u64;
        let state = if total == 0 {
            "none"
        } else if offline > 0 && online == 0 {
            "offline"
        } else if offline > 0 {
            "partial"
        } else if online > 0 {
            "online"
        } else {
            "unknown"
        };
        json!({"total": total, "online": online, "offline": offline,
               "blocked": blocked, "state": state,
               "label": if total == 0 { "尚未連線".to_string() }
                   else { format!("助理連線 {}/{} 線上", online, total) }})
    }

    fn set_presence(&self, conn_id: &str, presence: Value) {
        let changed = {
            let mut map = self.network_presence.lock_recover();
            let old = map.get(conn_id).map(|p| p["state"].clone());
            let changed = old.as_ref() != Some(&presence["state"]);
            map.insert(conn_id.to_string(), presence);
            changed
        };
        if changed {
            self.broadcast(
                "*",
                json!({"type": "network",
                "summary": self.network_summary()}),
            );
            self.publish_status();
        }
    }

    /// 探測一條連線（主位址＋備援位址依序試，成功自動更新主位址）；
    /// 失敗排退避重試。回傳 presence。
    pub(crate) fn network_probe_conn(&self, conn_id: &str) -> Result<Value, String> {
        let conn = {
            let store = self.store.lock_recover();
            store
                .db
                .connections
                .iter()
                .find(|c| c["id"].as_str() == Some(conn_id))
                .cloned()
                .ok_or("找不到連線")?
        };
        let now = util::now_ms();
        if conn["blocked"].as_bool() == Some(true) {
            let p = json!({"state": "blocked", "detail": "已封鎖（不會探測）",
                "checkedAt": now, "failures": 0, "nextRetryAt": 0});
            self.set_presence(conn_id, p.clone());
            return Ok(p);
        }
        let mut endpoints = vec![conn["endpoint"].as_str().unwrap_or("").to_string()];
        if let Some(alts) = conn["endpoints"].as_array() {
            for a in alts.iter().filter_map(|a| a.as_str()) {
                if !endpoints.iter().any(|e| e == a) {
                    endpoints.push(a.to_string());
                }
            }
        }
        endpoints.retain(|e| !e.is_empty());
        let mut last_diag = diag(
            "unknown",
            "沒有可探測的位址",
            "請對方重新產生邀請，重新互加一次。",
        );
        for ep in &endpoints {
            match self.probe_health(ep, 4) {
                Ok(health) => {
                    {
                        let mut store = self.store.lock_recover();
                        if let Some(c) = store
                            .db
                            .connections
                            .iter_mut()
                            .find(|c| c["id"].as_str() == Some(conn_id))
                        {
                            c["endpoint"] = json!(ep);
                            c["lastSeenAt"] = json!(now);
                            c["peerVersion"] = health["version"].clone();
                        }
                        store.save();
                    }
                    let p = json!({"state": "online",
                        "detail": format!("已連線（對方版本 {}）",
                            health["version"].as_str().unwrap_or("?")),
                        "checkedAt": now, "failures": 0,
                        "nextRetryAt": now + 60_000, "endpoint": ep});
                    self.set_presence(conn_id, p.clone());
                    return Ok(p);
                }
                Err(d) => last_diag = d,
            }
        }
        let failures = self.presence_of(conn_id)["failures"].as_u64().unwrap_or(0) as u32 + 1;
        let p = json!({"state": "offline",
            "detail": format!("對方離線或連不到：{}", last_diag["title"].as_str().unwrap_or("")),
            "diagnosis": last_diag, "checkedAt": now, "failures": failures,
            "nextRetryAt": now + network_backoff_ms(failures)
                + (now % 997) % (network_backoff_ms(failures) / 4 + 1)});
        self.set_presence(conn_id, p.clone());
        Ok(p)
    }

    /// 背景探測迴圈（自動重連）：線上 60s 複查、離線退避重試，
    /// 狀態變化即 SSE 推送。只探測已配對連線的位址（備援位址已過濾）。
    pub fn ensure_presence_loop(self: &Arc<Self>) {
        if self
            .presence_loop_started
            .swap(true, std::sync::atomic::Ordering::SeqCst)
        {
            return;
        }
        let app = self.clone();
        effects::spawn_thread(move || loop {
            effects::pause(Duration::from_secs(5));
            let now = util::now_ms();
            let due: Vec<String> = {
                let store = app.store.lock_recover();
                store
                    .db
                    .connections
                    .iter()
                    .filter(|c| c["blocked"].as_bool() != Some(true))
                    .filter_map(|c| c["id"].as_str().map(|s| s.to_string()))
                    .filter(|id| app.presence_of(id)["nextRetryAt"].as_i64().unwrap_or(0) <= now)
                    .collect()
            };
            for id in due {
                let _ = app.network_probe_conn(&id);
            }
            app.collab_sweep_timeouts();
            let conn_ids: Vec<String> = {
                let store = app.store.lock_recover();
                store.db.connections.iter()
                    .filter(|c| c["outbox"].as_array().map(|a| !a.is_empty()).unwrap_or(false))
                    .filter_map(|c| c["id"].as_str().map(|s| s.to_string())).collect()
            };
            for id in conn_ids { app.network_flush_outbox(&id); }
        });
    }
}

/// 備援位址過濾（自動探測的 SSRF 邊界）：只收 http、私有/loopback/CGNAT
/// IP 字面或 .local、port 與主位址相同、最多 4 個。
pub(crate) fn sanitize_alternates(list: &[String], primary: &str) -> Vec<String> {
    let Ok((_, _, primary_port, _)) = parse_endpoint(primary, 7788) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for raw in list {
        if out.len() >= 4 {
            break;
        }
        if let Ok((scheme, host, port, normalized)) = parse_endpoint(raw, primary_port) {
            let host_ok = is_private_ip(&host) || host.ends_with(".local");
            if scheme == "http"
                && port == primary_port
                && host_ok
                && normalized != primary
                && !out.contains(&normalized)
            {
                out.push(normalized);
            }
        }
    }
    out
}
