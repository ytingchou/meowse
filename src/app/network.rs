//! app::network — Meowse Network 連線、邀請、簽章訊息與區網 listener。
//! 自 src/app.rs 機械式拆出（v0.23.1）：方法本體逐字搬移，
//! 私有方法改 pub(super) 供 app 子模組互呼，行為不變。

#[allow(unused_imports)]
use super::*;

mod secrets;
mod invite;
mod deliver;
pub(super) mod presence;
pub(super) mod auto;
pub(super) mod collab;
pub(super) mod pr_review;

impl App {
    pub(super) fn authorized(&self, req: &Request) -> bool {
        let presented = req
            .query
            .get("token")
            .cloned()
            .or_else(|| req.header("x-meowse-token").map(|t| t.to_string()))
            .unwrap_or_default();
        if presented.is_empty() {
            // 受限開啟連結不帶主 token，ftoken 檢查在下方仍須執行
            if !(req.method == "GET" && ((req.path == "/api/spaces/file"
                && req.query.contains_key("ftoken"))
                || req.path.starts_with("/api/spaces/preview/"))) {
                return false;
            }
        }
        let current = self.token_override.lock_recover().clone()
            .unwrap_or_else(|| self.token.clone());
        if crate::v11::ct_eq(presented.as_bytes(), current.as_bytes()) {
            return true;
        }
        // v0.20.1 agent 範圍受限短期 token：只准白名單端點
        if agent_token_allowed(&req.method, &req.path) {
            let now = util::now_ms();
            let mut map = self.agent_tokens.lock_recover();
            map.retain(|_, exp| *exp > now);
            if map.contains_key(&presented) {
                return true;
            }
        }
        // v0.20.1 受限開啟連結：單檔只准該檔（ftoken 參數）
        if req.method == "GET" && req.path == "/api/spaces/file" {
            if let Some(ft) = req.query.get("ftoken") {
                let want = req.query.get("path").cloned().unwrap_or_default();
                if self.file_token_entry(ft).as_deref() == Some(want.as_str()) {
                    return true;
                }
            }
        }
        // v0.24.8 HTML/MD preview：目錄範圍受限連結（相對資源同目錄子樹，
        // 入口檔或資源副檔名才放行；穿越/越界在 preview_scope_ok 擋下）
        if req.method == "GET" {
            if let Some(rest) = req.path.strip_prefix("/api/spaces/preview/") {
                if let Some((ft, rel)) = rest.split_once('/') {
                    if self.preview_scope_ok(ft, rel) {
                        return true;
                    }
                }
            }
        }
        // v0.11 區網裝置 token：只在區網模式開啟時生效，可撤銷
        let settings = crate::v11::load_v11_settings(&self.home);
        if settings.lan.enabled {
            if let Some(id) = crate::v11::verify_lan_token(&self.home, &presented) {
                crate::v11::touch_lan_token(&self.home, &id);
                return true;
            }
        }
        false
    }

    /// 授權失敗限流：同 IP 一分鐘內失敗 20 次後暫時拒絕（防區網暴力猜 token）
    pub(super) fn auth_rate_limited(&self, peer: &str) -> bool {
        let now = util::now_ms();
        let mut map = self.auth_failures.lock_recover();
        map.retain(|_, (_, start)| now - *start <= 60_000);
        let entry = map.entry(peer.to_string()).or_insert((0, now));
        entry.0 >= 20
    }

    pub(super) fn record_auth_failure(&self, peer: &str) {
        let now = util::now_ms();
        let mut map = self.auth_failures.lock_recover();
        map.retain(|_, (_, start)| now - *start <= 60_000);
        let entry = map.entry(peer.to_string()).or_insert((0, now));
        entry.0 += 1;
    }

    /// v0.11 啟動區網 listener（0.0.0.0:lan.port，TLS 預設開、無憑證自動自簽）
    pub fn start_lan_server(self: &Arc<Self>) -> Result<Value, String> {
        if self.lan_stop.lock_recover().is_some() {
            return Ok(self.lan_status_json());
        }
        let settings = crate::v11::load_v11_settings(&self.home);
        let port = settings.lan.port;
        let tls = if settings.lan.use_tls {
            match crate::v11::load_tls_config(&self.home)? {
                Some((cfg, _info)) => Some(Arc::new(cfg)),
                None => {
                    // 首次啟用自動產生自簽憑證（SAN 含本機與區網 IP）
                    let mut sans = vec!["localhost".to_string(), "127.0.0.1".to_string()];
                    sans.extend(crate::v11::lan_ipv4_addresses());
                    crate::v11::generate_and_store_cert(&self.home, "Meowse LAN", &sans, 825)?;
                    let (cfg, _info) = crate::v11::load_tls_config(&self.home)?
                        .ok_or("憑證產生後載入失敗")?;
                    Some(Arc::new(cfg))
                }
            }
        } else {
            None
        };
        // 先試綁確認埠可用，再交給 serve_bind
        {
            let probe = effects::tcp_listen(("0.0.0.0", port))
                .map_err(|e| format!("區網埠 {} 無法綁定：{}（換一個埠再試）", port, e))?;
            drop(probe);
        }
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let app = self.clone();
        let handler: crate::http::Handler =
            Arc::new(move |req: Request| -> Response { app.handle(req) });
        let stop2 = stop.clone();
        effects::spawn_thread(move || {
            let _ = crate::http::serve_bind("0.0.0.0", port, handler, stop2, tls);
        });
        *self.lan_stop.lock_recover() = Some(stop);
        {
            let mut store = self.store.lock_recover();
            store.log_activity(
                "lan",
                &format!(
                    "區網存取已開啟：0.0.0.0:{}（{}）",
                    port,
                    if settings.lan.use_tls { "HTTPS 自簽" } else { "HTTP 明文" }
                ),
            );
            store.save();
        }
        Ok(self.lan_status_json())
    }

    pub(in crate::app) fn stop_lan_server(&self) {
        if let Some(stop) = self.lan_stop.lock_recover().take() {
            stop.store(true, std::sync::atomic::Ordering::SeqCst);
            let mut store = self.store.lock_recover();
            store.log_activity("lan", "區網存取已關閉");
            store.save();
        }
    }

    pub(in crate::app) fn lan_status_json(&self) -> Value {
        let settings = crate::v11::load_v11_settings(&self.home);
        let running = self.lan_stop.lock_recover().is_some();
        let scheme = if settings.lan.use_tls { "https" } else { "http" };
        let mut urls: Vec<String> = crate::v11::lan_ipv4_addresses()
            .iter()
            .map(|ip| format!("{}://{}:{}/", scheme, ip, settings.lan.port))
            .collect();
        urls.push(format!("{}://127.0.0.1:{}/", scheme, settings.lan.port));
        let cert = match crate::v11::load_tls_config(&self.home) {
            Ok(Some((_, info))) => crate::v11::cert_info_json(&info),
            Ok(None) => json!(null),
            Err(e) => json!({"error": e}),
        };
        json!({
            "enabled": settings.lan.enabled,
            "running": running,
            "port": settings.lan.port,
            "useTls": settings.lan.use_tls,
            "urls": urls,
            "cert": cert,
            "tokens": crate::v11::lan_tokens_public(&self.home),
            "warning": "⚠️ 區網模式開啟後，同一網路的裝置可用裝置 token 存取全部對話/記憶/排程。只在信任的網路開啟；token 外洩立即撤銷；自簽憑證瀏覽器會警告，核對指紋後再繼續。公司網路請先確認資安政策。",
        })
    }

    // ================= v0.19 Meowse Network（助理連線） =================
    // 本地優先：同區網/VPN 直連，無雲端 relay；雙方需有可達位址（區網模式
    // 或自架反向代理）。邀請碼一次性（只存 hash、24h 過期）；連線後訊息以
    // 共享密鑰 HMAC-SHA256 簽章（ts+nonce 防重放）；分享規則預設 ask（先問主人）。
    // v0.21：共享密鑰移入加密憑證庫（條目 network-<connId>-<hash>，kind=network），
    // 連線只留 secretRef + secretStorage；vault 未建立/未解鎖時無法加密，
    // 明文暫留並標 plaintext-pending-vault，解鎖/建立 vault 時自動遷移；
    // 遷移成功才清 data.json 明文並強制 compaction 截斷 journal（舊明文
    // 不殘留在 journal 歷史行），失敗保留明文並誠實標示。

    pub(super) fn share_package_network(&self, conn_id: &str, package: &Value, label: &str,
                             client_msg_id: &str) -> Result<Value, String> {
        crate::v20::package_scan_gate(package)?;
        let text = json!({"kind": "meowse-share", "label": label, "package": package}).to_string();
        if text.len() > 600_000 {
            return Err("分享包過大（上限約 600KB），請改用匯出檔案傳送".into());
        }
        self.network_send(conn_id, "share-package", &text, client_msg_id)
    }

    pub(super) fn pending_shares(&self) -> Vec<Value> {
        let dir = self.home.join("workspace/library/imports");
        let mut out = Vec::new();
        if let Ok(rd) = effects::read_dir(&dir) {
            for e in rd.flatten() {
                let p = e.path();
                if p.extension().map(|x| x == "json").unwrap_or(false) {
                    if let Ok(content) = effects::read_string(&p) {
                        if let Ok(v) = serde_json::from_str::<Value>(&content) {
                            out.push(json!({
                                "id": p.file_stem().unwrap_or_default().to_string_lossy(),
                                "label": v["label"], "from": v["from"],
                                "receivedAt": v["receivedAt"],
                                "packageKind": v["packageKind"].as_str()
                                    .filter(|k| !k.is_empty())
                                    .unwrap_or_else(|| v["package"]["kind"].as_str().unwrap_or("")),
                                "packageName": v["packageName"].as_str()
                                    .filter(|n| !n.is_empty())
                                    .or_else(|| v["package"]["name"].as_str())
                                    .or_else(|| v["package"]["persona"]["name"].as_str())
                                    .unwrap_or(""),
                            }));
                        }
                    }
                }
            }
        }
        out.sort_by_key(|v| -v["receivedAt"].as_i64().unwrap_or(0));
        out
    }

}
