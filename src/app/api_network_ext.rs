//! app::api_network_ext — v0.24.12 自主協作與 Azure PR 委派路由。
#[allow(unused_imports)]
use super::*;
use super::api::{api_err, api_ok, ApiCtx};

impl App {
    pub(super) fn api_network_ext(self: &Arc<Self>, ctx: &ApiCtx) -> Option<Response> {
        let body = &ctx.body;
        let err = api_err;
        let ok = api_ok;
        match (ctx.req.method.as_str(), ctx.seg) {
            ("POST", ["api", "network", "collab", "start"]) => Some({
                let options: Vec<String> = body["options"].as_array()
                    .map(|a| a.iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect())
                    .unwrap_or_default();
                match self.collab_start(body["connectionId"].as_str().unwrap_or(""),
                    body["topic"].as_str().unwrap_or(""),
                    body["goal"].as_str().unwrap_or(""), options,
                    body["maxRounds"].as_u64().unwrap_or(6),
                    body["costLimit"].as_i64().unwrap_or(0)) {
                    Ok(v) => ok(v), Err(e) => err(&e),
                }
            }),
            ("POST", ["api", "network", "collab", "choose"]) => Some({
                match self.collab_choose(body["connectionId"].as_str().unwrap_or(""),
                    body["sessionId"].as_str().unwrap_or(""),
                    body["choice"].as_str().unwrap_or("")) {
                    Ok(v) => ok(v), Err(e) => err(&e),
                }
            }),
            ("POST", ["api", "network", "collab", "stop"]) => Some({
                match self.collab_stop(body["connectionId"].as_str().unwrap_or(""),
                    body["sessionId"].as_str().unwrap_or("")) {
                    Ok(v) => ok(v), Err(e) => err(&e),
                }
            }),
            ("GET", ["api", "azure-pr"]) => Some(ok(self.azure_pr_list())),
            ("POST", ["api", "azure-pr", "settings"]) => Some({
                match self.azure_pr_save_settings(body) {
                    Ok(v) => ok(v), Err(e) => err(&e),
                }
            }),
            ("POST", ["api", "azure-pr", "review"]) => Some({
                match self.azure_pr_review(body["prId"].as_i64().unwrap_or(0),
                    body["connectionId"].as_str().unwrap_or("")) {
                    Ok(v) => ok(v), Err(e) => err(&e),
                }
            }),
            ("POST", ["api", "azure-pr", "decide"]) => Some({
                match self.azure_pr_decide(body["reviewId"].as_str().unwrap_or(""),
                    body["decision"].as_str().unwrap_or(""),
                    body["comment"].as_str().unwrap_or("")) {
                    Ok(v) => ok(v), Err(e) => err(&e),
                }
            }),
            ("POST", ["api", "azure-pr", "request"]) => Some({
                match self.azure_pr_request_send(
                    body["connectionId"].as_str().unwrap_or(""),
                    body["prId"].as_i64().unwrap_or(0),
                    body["prUrl"].as_str().unwrap_or(""),
                    body["context"].as_str().unwrap_or(""),
                    body["approved"].as_bool() == Some(true)) {
                    Ok(v) => ok(v), Err(e) => err(&e),
                }
            }),
            ("POST", ["api", "azure-pr", "request", "start"]) => Some({
                match self.pr_request_start(body["requestId"].as_str().unwrap_or("")) {
                    Ok(v) => ok(v), Err(e) => err(&e),
                }
            }),
            ("POST", ["api", "azure-pr", "request", "cancel"]) => Some({
                match self.azure_pr_request_cancel(body["requestId"].as_str().unwrap_or("")) {
                    Ok(v) => ok(v), Err(e) => err(&e),
                }
            }),
            ("POST", ["api", "azure-pr", "request", "remind"]) => Some({
                match self.azure_pr_request_remind(body["requestId"].as_str().unwrap_or("")) {
                    Ok(v) => ok(v), Err(e) => err(&e),
                }
            }),
            _ => None,
        }
    }
}
