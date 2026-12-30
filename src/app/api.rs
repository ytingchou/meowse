//! app::api — HTTP 路由分派（handle / handle_api）。
//! Phase2：handle_api 按領域拆到 api_chats / api_plan / api_spaces /
//! api_tools / api_settings / api_v11，本檔只留分派與 ApiCtx。
//! 自 src/app.rs 機械式拆出（v0.23.1）：方法本體逐字搬移，
//! 私有方法改 pub(super) 供 app 子模組互呼，行為不變。

#[allow(unused_imports)]
use super::*;

/// Phase4 前端模組化：assets/shell + assets/*.css + assets/js/*.js
/// 以 include_str!/concat! 編譯期組裝成單一 HTML 內嵌（單一執行檔、
/// 離線、無外部請求、無 build step）。組裝順序即原 index.html 順序：
/// 全域作用域/載入順序/事件綁定與拆分前完全相同，CSP（無 header、
/// widget iframe 自帶 meta）/ETag/gzip 快取/service worker（只快取
/// "/" 殼）行為不變。新增 JS/CSS 檔必須在此登記順序。
const INDEX_HTML: &str = concat!(
    include_str!("../../assets/shell/head.html"),
    include_str!("../../assets/app-base.css"),
    include_str!("../../assets/app-components.css"),
    include_str!("../../assets/app-responsive.css"),
    include_str!("../../assets/shell/body.html"),
    include_str!("../../assets/js/01-effects.js"),
    include_str!("../../assets/js/02-ui.js"),
    include_str!("../../assets/js/03-nav-chat.js"),
    include_str!("../../assets/js/04-chat.js"),
    include_str!("../../assets/js/05-composer.js"),
    include_str!("../../assets/js/06-views.js"),
    include_str!("../../assets/js/07-library.js"),
    include_str!("../../assets/js/08-data.js"),
    include_str!("../../assets/js/09-status.js"),
    include_str!("../../assets/js/10-settings.js"),
    include_str!("../../assets/js/11-settings-general.js"),
    include_str!("../../assets/js/12-settings-integrations.js"),
    include_str!("../../assets/js/13-settings-data.js"),
    include_str!("../../assets/js/14-palette-init.js"),
    include_str!("../../assets/shell/tail.html"),
);

impl App {

/// Phase5：階段抽出（本體逐字搬移，行為不變）
fn handle_public_shell(&self, req: &Request) -> Option<Response> {
        // v0.11 PWA 殼公開（無資料；所有 API 仍需 token）：
        // service worker 快取殼、manifest/icon 供加到主畫面。
        match (req.method.as_str(), req.path.as_str()) {
            ("GET", "/") => {
                return Some(Response::html(INDEX_HTML));
            }
            ("GET", "/manifest.webmanifest") => {
                let name = self.store.lock_recover().db.config.assistant_name.clone();
                return Some(Response::Bytes {
                    status: 200,
                    content_type: "application/manifest+json; charset=utf-8".into(),
                    body: crate::v11::pwa_manifest_json(&name).into_bytes(),
                    extra_headers: vec![],
                });
            }
            // v0.24.8 Library MD/Mermaid 渲染器懶載入 asset（無資料、
            // 不進 INDEX_HTML 首載；預覽 Markdown 時才載入）
            ("GET", "/assets/library-preview.js") => {
                return Some(Response::Bytes {
                    status: 200,
                    content_type: "text/javascript; charset=utf-8".into(),
                    body: include_str!("../../assets/js/15-library-preview.js")
                        .as_bytes().to_vec(),
                    extra_headers: vec![(
                        "Cache-Control".into(),
                        "public, max-age=3600".into(),
                    )],
                });
            }
            ("GET", "/sw.js") => {
                return Some(Response::Bytes {
                    status: 200,
                    content_type: "application/javascript; charset=utf-8".into(),
                    body: crate::v11::service_worker_js(VERSION).into_bytes(),
                    extra_headers: vec![("Service-Worker-Allowed".into(), "/".into())],
                });
            }
            ("GET", "/icon-192.png") | ("GET", "/icon-512.png") => {
                let size = if req.path.contains("512") { 512 } else { 192 };
                return Some(Response::Bytes {
                    status: 200,
                    content_type: "image/png".into(),
                    body: crate::v11::icon_png(size),
                    extra_headers: vec![(
                        "Cache-Control".into(),
                        "public, max-age=86400".into(),
                    )],
                });
            }
            _ => {}
        }
        None
}


/// Phase5：階段抽出（本體逐字搬移，行為不變）
fn idle_lock_gate(&self, req: &Request) -> Option<Response> {
        // v0.12 閒置鎖定：鎖定時只放行解鎖 API（vault 主密碼）
        {
            // H4：無 vault 時閒置鎖不適用，不必每請求讀 v12 設定檔
            let now = util::now_ms();
            let idle_minutes = if crate::v12::vault_exists(&self.home) {
                crate::v12::load_v12_settings(&self.home).security.idle_lock_minutes
            } else { 0 };
            if idle_minutes > 0 {
                let idle_ms = now - *self.last_activity_at.lock_recover();
                if idle_ms > idle_minutes as i64 * 60_000 {
                    *self.idle_locked.lock_recover() = true;
                }
            }
            if *self.idle_locked.lock_recover()
                && req.path != "/api/v12/security/unlock"
                && req.path != "/api/v12/security/status"
            {
                return Some(Response::json(423, &json!({"ok": false, "locked": true,
                    "error": "Meowse 已閒置鎖定，請輸入憑證庫主密碼解鎖"})));
            }
            *self.last_activity_at.lock_recover() = now;
        }
        None
}

    pub fn handle(self: &Arc<Self>, req: Request) -> Response {
        if req.path == "/api/health" {
            // v0.14 健康檢查（免 token，僅存活資訊不含資料）：
            // supervisor/監控腳本可據此判斷服務是否活著與版本
            let supervisor = crate::v14::load_supervisor_state(&self.home);
            return Response::json(200, &json!({
                "ok": true,
                "app": "meowse",
                "networkProtocol": 2,
                "version": VERSION,
                "startedAt": self.started_at,
                "uptimeMs": (util::now_ms() - self.started_at).max(0),
                "supervised": crate::v14::is_supervised(),
                "supervisorState": supervisor.as_ref().map(|s| s.state.clone())
                    .unwrap_or_else(|| "unknown".into()),
                "restartCount": supervisor.as_ref().map(|s| s.restart_count).unwrap_or(0),
                "pendingApprovals": self.pending_helps.lock_recover().len(),
            }));
        }
        // v0.19 Meowse Network 對端端點（免 token：hello 靠一次性邀請碼、
        // message 靠 HMAC 簽章＋連線狀態，見 network_hello/network_message）
        if req.method == "POST" && req.path == "/api/network/hello" {
            let body: Value = serde_json::from_slice(&req.body).unwrap_or(json!({}));
            return self.network_hello(&body, &req.peer);
        }
        if req.method == "POST" && req.path == "/api/network/message" {
            let body: Value = serde_json::from_slice(&req.body).unwrap_or(json!({}));
            return self.network_message(&body, &req.peer);
        }
        if let Some(resp) = self.handle_public_shell(&req) { return resp; }
        if self.auth_rate_limited(&req.peer) {
            return Response::text(429, "Meowse：授權失敗次數過多，請一分鐘後再試。");
        }
        if !self.authorized(&req) {
            self.record_auth_failure(&req.peer);
            return Response::text(
                401,
                "Meowse：需要 token。請用啟動時印出的完整 URL 開啟（?token=...）。",
            );
        }
        if let Some(resp) = self.idle_lock_gate(&req) { return resp; }
        let seg: Vec<&str> = req.path.trim_matches('/').split('/').filter(|s| !s.is_empty()).collect();
        match (req.method.as_str(), seg.as_slice()) {
            ("GET", []) => Response::html(INDEX_HTML),
            ("GET", ["api", "status"]) => Response::json(200, &self.status_json()),
            ("GET", ["api", "events"]) => {
                let (tx, rx, alive) = crate::http::sse_channel();
                let chat = req.query.get("chat").cloned().unwrap_or_else(|| "*".into());
                let local = matches!(req.peer.as_str(), "127.0.0.1" | "::1" | "localhost");
                // v0.14 連上先推一次目前狀態給這個訂閱者（狀態列不必等變化）
                let _ = tx.try_send(json!({"type": "status",
                    "service": self.service_status_json()}).to_string());
                {
                    let mut subs = self.subs.lock_recover();
                    subs.retain(|(_, _, _, a)| a.load(std::sync::atomic::Ordering::SeqCst));
                    // 安全上限：本機 UI 正常 <20 條；異常重連風暴不無界累積
                    if subs.len() >= 512 { let n = subs.len() - 511; subs.drain(..n); }
                    subs.push((chat, tx, local, alive));
                }
                Response::Sse(rx)
            }
            _ => {
                let resp = self.handle_api(&req, &seg);
                // v0.14 變更類請求後校準狀態列（核准/排程/子代理/更新/權限）
                if req.method != "GET" {
                    self.publish_status();
                }
                resp
            }
        }
    }

    /// Phase2：只做分派（<100 行）。領域 handler 在 api_chats / api_plan /
    /// api_spaces / api_tools / api_settings / api_v11，未命中依序落到
    /// v20 / v13 / v12（原 `_` arm 行為不變）。
    pub(super) fn handle_api(self: &Arc<Self>, req: &Request, seg: &[&str]) -> Response {
        let ctx = ApiCtx { req, seg, body: req.json() };
        self.api_chats_1(&ctx)
            .or_else(|| self.api_chats_2(&ctx))
            .or_else(|| self.api_chats_3(&ctx))
            .or_else(|| self.api_help(&ctx))
            .or_else(|| self.api_doctor_identity(&ctx))
            .or_else(|| self.api_network(&ctx))
            .or_else(|| self.api_goals(&ctx))
            .or_else(|| self.api_tracking(&ctx))
            .or_else(|| self.api_schedules_1(&ctx))
            .or_else(|| self.api_schedules_2(&ctx))
            .or_else(|| self.api_feed(&ctx))
            .or_else(|| self.api_ideas(&ctx))
            .or_else(|| self.api_inbox_subagents(&ctx))
            .or_else(|| self.api_spaces_1(&ctx))
            .or_else(|| self.api_spaces_2(&ctx))
            .or_else(|| self.api_memory(&ctx))
            .or_else(|| self.api_mcp(&ctx))
            .or_else(|| self.api_browser_skills(&ctx))
            .or_else(|| self.api_config(&ctx))
            .or_else(|| self.api_permissions(&ctx))
            .or_else(|| self.api_update_service(&ctx))
            .or_else(|| self.api_backup(&ctx))
            .or_else(|| self.api_cards(&ctx))
            .or_else(|| self.api_approvals_activity(&ctx))
            .or_else(|| self.api_v11_1(&ctx))
            .or_else(|| self.api_v11_2(&ctx))
            .or_else(|| self.handle_v20_api(req, seg))
            .or_else(|| self.handle_v13_api(req, seg))
            .or_else(|| self.handle_v12_api(req, seg))
            .unwrap_or_else(|| Response::json(404, &json!({"ok":false,"error":"找不到此 API"})))
    }
}

/// Phase2 共用請求上下文：領域 handler 共用的 req/seg/body，
/// 介面窄化 pub(super)，不外洩到 app 之外。
pub(crate) struct ApiCtx<'a> {
    pub(super) req: &'a Request,
    pub(super) seg: &'a [&'a str],
    pub(super) body: Value,
}

/// 原 handle_api 內 `err` closure（400 + {ok:false,error}），行為不變。
pub(super) fn api_err(msg: &str) -> Response {
    Response::json(400, &json!({"ok":false,"error":msg}))
}

/// 原 handle_api 內 `ok` closure（200 + JSON 本體），行為不變。
pub(super) fn api_ok(v: Value) -> Response {
    Response::json(200, &v)
}

/// H5 列表分頁：?limit=&offset= 回 {items,total,offset,limit} 先切再序列化；
/// 無 limit 維持全量陣列（API 相容）。原 `page_of` closure 逐字搬移。
pub(super) fn api_page_of(req: &Request, total: usize) -> Option<(usize, usize, usize)> {
    let limit = req.query.get("limit").and_then(|v| v.parse::<usize>().ok())?;
    let offset = req.query.get("offset")
        .and_then(|v| v.parse::<usize>().ok()).unwrap_or(0);
    let start = offset.min(total);
    Some((start, (start + limit).min(total), limit))
}
