//! v0.24.12 旗艦場景：助理 review Azure DevOps PR、主人只確認證據
//! 與要不要 approve。流程：讀 PR/變更清單/CI 狀態/討論串 → 證據卡
//! （建議、關鍵證據、風險、未驗證項）→ 主人一鍵選（核准／要求修改／
//! 我自己看）→ 助理才執行 vote/留言並留紀錄。approve 永遠跳主人
//! 確認，不因自動等級放行；review 本身不執行任何寫入。
//! 認證：PAT 只存引用（env 變數名稱或 vault 條目名稱），不存值、
//! 不進 log/紀錄。Azure REST 形狀沿用既有 update_source 的
//! api-version=7.1 與 Basic :PAT 慣例；真公司環境待實機驗證。
use super::auto::auto_level;
#[allow(unused_imports)]
use crate::app::*;

fn settings_path(home: &PathBuf) -> PathBuf {
    home.join("azure-pr.json")
}
fn reviews_path(home: &PathBuf) -> PathBuf {
    home.join("azure-pr-reviews.json")
}

impl App {
    pub(crate) fn azure_pr_settings(&self) -> Value {
        effects::read_string(&settings_path(&self.home))
            .ok()
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
            .unwrap_or_else(|| {
                json!({"baseUrl": "", "project": "", "repo": "",
                "authKind": "env", "authRef": "", "reviewerId": ""})
            })
    }

    pub(crate) fn azure_pr_save_settings(&self, body: &Value) -> Result<Value, String> {
        let auth_kind = body["authKind"].as_str().unwrap_or("env");
        if !["env", "vault", "none"].contains(&auth_kind) {
            return Err("認證方式只能是 env（環境變數名稱）/ vault（憑證庫條目名稱）/ none".into());
        }
        let auth_ref = body["authRef"].as_str().unwrap_or("").trim();
        if auth_kind != "none"
            && (auth_ref.is_empty()
                || auth_ref.len() > 64
                || !auth_ref
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.')))
        {
            return Err("認證只填引用名稱（環境變數或憑證庫條目名稱），不要填 PAT 的值".into());
        }
        let base = body["baseUrl"]
            .as_str()
            .unwrap_or("")
            .trim()
            .trim_end_matches('/');
        if !base.is_empty() && !(base.starts_with("https://") || base.starts_with("http://")) {
            return Err(
                "Azure 基底位址要像 https://dev.azure.com/<組織> 或公司內網 collection 位址".into(),
            );
        }
        let settings = json!({
            "baseUrl": base,
            "project": body["project"].as_str().unwrap_or("").trim(),
            "repo": body["repo"].as_str().unwrap_or("").trim(),
            "authKind": auth_kind, "authRef": auth_ref,
            "reviewerId": body["reviewerId"].as_str().unwrap_or("").trim(),
        });
        util::atomic_write(&settings_path(&self.home), settings.to_string().as_bytes())
            .map_err(|e| e.to_string())?;
        Ok(json!({"ok": true, "settings": settings,
            "note": "PAT 只存引用不存值；review 不會自動 approve，永遠等主人確認"}))
    }

    fn azure_auth_header(&self, settings: &Value) -> Result<Vec<(String, String)>, String> {
        let kind = settings["authKind"].as_str().unwrap_or("none");
        let reference = settings["authRef"].as_str().unwrap_or("");
        let value = match kind {
            "none" => return Ok(Vec::new()),
            "env" => effects::env_var(reference)
                .ok()
                .filter(|v| !v.is_empty())
                .ok_or_else(|| {
                    format!(
                    "環境變數 {} 未設定：請在啟動 Meowse 的環境設定 PAT 後重啟，或改用憑證庫條目",
                    reference)
                })?,
            "vault" => {
                let vault = self.vault.lock_recover();
                match vault.as_ref() {
                    Some((_, data)) => data
                        .get(reference)
                        .map(|e| e.value.clone())
                        .ok_or_else(|| format!("憑證庫找不到條目「{}」", reference))?,
                    None => return Err("憑證庫未解鎖，無法讀取 PAT 條目".into()),
                }
            }
            _ => return Err("認證方式不合法".into()),
        };
        Ok(vec![(
            "Authorization".into(),
            format!(
                "Basic {}",
                crate::browser::base64_encode(format!(":{}", value).as_bytes())
            ),
        )])
    }

    fn azure_request(
        &self,
        settings: &Value,
        method: &str,
        path: &str,
        body: Option<&Value>,
    ) -> Result<Value, String> {
        let base = settings["baseUrl"].as_str().unwrap_or("");
        let project = settings["project"].as_str().unwrap_or("");
        let repo = settings["repo"].as_str().unwrap_or("");
        if base.is_empty() || project.is_empty() || repo.is_empty() {
            return Err("尚未設定 Azure DevOps（基底位址/專案/repo）：到設定＞連線的 Azure PR 卡填好再 review".into());
        }
        let url = format!(
            "{}/{}/_apis/git/repositories/{}{}",
            base,
            crate::v10::url_encode_segment(project),
            crate::v10::url_encode_segment(repo),
            path
        );
        let mut headers = self.azure_auth_header(settings)?;
        headers.push(("Content-Type".into(), "application/json".into()));
        let payload = body.map(|b| b.to_string()).unwrap_or_default();
        let (status, _h, resp) =
            crate::v12::http_request_raw(method, &url, &headers, payload.as_bytes(), 30).map_err(
                |e| {
                    format!(
                        "連不到 Azure DevOps：{}。下一步：確認內網/VPN、基底位址正確",
                        e
                    )
                },
            )?;
        if status == 401 || status == 403 {
            return Err("Azure DevOps 拒絕認證（401/403）：確認 PAT 未過期、權限含 Code 讀寫，且引用名稱正確".into());
        }
        if status == 404 {
            return Err("Azure DevOps 找不到這個 PR/repo（404）：確認專案、repo 與 PR 編號".into());
        }
        if !(200..300).contains(&status) {
            return Err(format!(
                "Azure DevOps 回應 {}，請稍後再試或檢查設定",
                status
            ));
        }
        Ok(serde_json::from_slice(&resp).unwrap_or(json!({})))
    }

    fn azure_reviews(&self) -> Vec<Value> {
        effects::read_string(&reviews_path(&self.home))
            .ok()
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
            .and_then(|v| v.as_array().cloned())
            .unwrap_or_default()
    }

    fn azure_save_review(&self, review: Value) {
        let mut list = self.azure_reviews();
        if let Some(r) = list.iter_mut().find(|r| r["id"] == review["id"]) {
            *r = review;
        } else {
            list.push(review);
        }
        if list.len() > 50 {
            list.drain(..list.len() - 50);
        }
        let _ = util::atomic_write(
            &reviews_path(&self.home),
            json!(list).to_string().as_bytes(),
        );
    }

    pub(crate) fn azure_pr_list(&self) -> Value {
        json!({"ok": true, "settings": self.azure_pr_settings(),
               "reviews": self.azure_reviews(),
               "requests": self.azure_requests()})
    }

    /// 產生證據卡（只讀，不 approve）。可附 connectionId 請對方助理
    /// 給第二意見（只傳證據摘要，不傳 PAT、不傳完整 diff）。
    pub(crate) fn azure_pr_review(&self, pr_id: i64, connection_id: &str) -> Result<Value, String> {
        if pr_id <= 0 {
            return Err("請填 PR 編號（正整數）".into());
        }
        let settings = self.azure_pr_settings();
        let pr = self.azure_request(
            &settings,
            "GET",
            &format!("/pullRequests/{}?api-version=7.1", pr_id),
            None,
        )?;
        let iterations = self
            .azure_request(
                &settings,
                "GET",
                &format!("/pullRequests/{}/iterations?api-version=7.1", pr_id),
                None,
            )
            .unwrap_or(json!({}));
        let last_iter = iterations["value"]
            .as_array()
            .and_then(|a| a.last())
            .and_then(|i| i["id"].as_i64())
            .unwrap_or(1);
        let changes = self
            .azure_request(
                &settings,
                "GET",
                &format!(
                    "/pullRequests/{}/iterations/{}/changes?api-version=7.1",
                    pr_id, last_iter
                ),
                None,
            )
            .unwrap_or(json!({}));
        let statuses = self
            .azure_request(
                &settings,
                "GET",
                &format!("/pullRequests/{}/statuses?api-version=7.1", pr_id),
                None,
            )
            .unwrap_or(json!({}));
        let threads = self
            .azure_request(
                &settings,
                "GET",
                &format!("/pullRequests/{}/threads?api-version=7.1", pr_id),
                None,
            )
            .unwrap_or(json!({}));
        let review = analyze_pr(pr_id, &pr, &changes, &statuses, &threads);
        self.azure_save_review(review.clone());
        if !connection_id.is_empty() {
            let summary = json!({"reviewId": review["id"], "prId": pr_id,
                "title": review["title"], "filesChanged": review["filesChanged"],
                "ci": review["ci"], "risks": review["risks"],
                "recommendation": review["recommendation"]})
            .to_string();
            let _ = self.network_send(connection_id, "pr-evidence", &summary, "");
        }
        Ok(json!({"ok": true, "review": review,
            "note": "證據卡已產生，尚未 approve：主人確認後點選項才會執行"}))
    }

    /// 主人決定後才執行（approve 永遠經此閘門）。
    pub(crate) fn azure_pr_decide(
        &self,
        review_id: &str,
        decision: &str,
        comment: &str,
    ) -> Result<Value, String> {
        let mut review = self
            .azure_reviews()
            .into_iter()
            .find(|r| r["id"].as_str() == Some(review_id))
            .ok_or("找不到這張證據卡，請重新 review")?;
        if review["decision"]
            .as_str()
            .map(|d| !d.is_empty())
            .unwrap_or(false)
        {
            return Err("這張證據卡已經決定過了，要改決定請重新 review".into());
        }
        let pr_id = review["prId"].as_i64().unwrap_or(0);
        let settings = self.azure_pr_settings();
        let result = match decision {
            "look" => "主人選擇自己看，未執行任何 Azure 寫入".to_string(),
            "approve" | "request-changes" => {
                let reviewer = self.azure_reviewer_id(&settings)?;
                let vote = if decision == "approve" { 10 } else { -10 };
                self.azure_request(
                    &settings,
                    "PUT",
                    &format!(
                        "/pullRequests/{}/reviewers/{}?api-version=7.1",
                        pr_id,
                        crate::v10::url_encode_segment(&reviewer)
                    ),
                    Some(&json!({"vote": vote})),
                )?;
                if decision == "request-changes" && !comment.trim().is_empty() {
                    self.azure_request(
                        &settings,
                        "POST",
                        &format!("/pullRequests/{}/threads?api-version=7.1", pr_id),
                        Some(&json!({"comments": [{"parentCommentId": 0,
                            "content": comment.trim(), "commentType": 1}],
                            "status": 1})),
                    )?;
                }
                if decision == "approve" {
                    "已依主人確認送出 approve（vote=10）".to_string()
                } else {
                    "已依主人確認送出要求修改（vote=-10）與留言".to_string()
                }
            }
            _ => {
                return Err(
                    "決定只能是 approve（核准）/ request-changes（要求修改）/ look（我自己看）"
                        .into(),
                )
            }
        };
        review["decision"] = json!(decision);
        review["decisionAt"] = json!(util::now_ms());
        review["decisionResult"] = json!(result);
        self.azure_save_review(review.clone());
        // 跨助理委派：決策經 Network 回傳發起者的助理
        if let (Some(req_id), Some(conn_id)) = (
            review["requestId"].as_str(),
            review["connectionId"].as_str(),
        ) {
            let state = match decision {
                "approve" => "approved",
                "request-changes" => "changes-requested",
                _ => "waiting-decision",
            };
            if state != "waiting-decision" {
                if let Some(mut request) = self.azure_request_by_id(req_id) {
                    request["state"] = json!(state);
                    request["feedback"] = json!(comment);
                    request["updatedAt"] = json!(util::now_ms());
                    self.azure_save_request(request);
                }
                let payload = json!({"requestId": req_id, "prId": pr_id});
                let _ = self.pr_status_send(conn_id, &payload, state, comment);
            }
        }
        let mut store = self.store.lock_recover();
        store.log_activity("azure-pr", &format!("PR #{}：{}", pr_id, result));
        store.save();
        Ok(json!({"ok": true, "review": review, "message": result}))
    }

    fn azure_reviewer_id(&self, settings: &Value) -> Result<String, String> {
        let configured = settings["reviewerId"].as_str().unwrap_or("").trim();
        if !configured.is_empty() {
            return Ok(configured.to_string());
        }
        // 未設定時查 connectionData 的登入身分（公司環境待實機驗證）
        let base = settings["baseUrl"].as_str().unwrap_or("");
        let url = format!("{}/_apis/connectionData?api-version=7.1", base);
        let headers = self.azure_auth_header(settings)?;
        let (status, _h, resp) = crate::v12::http_request_raw("GET", &url, &headers, &[], 30)
            .map_err(|e| format!("查不到 Azure 登入身分：{}", e))?;
        let v: Value = serde_json::from_slice(&resp).unwrap_or(json!({}));
        if status != 200 {
            return Err(
                "查不到 Azure 登入身分：請在設定填 reviewerId（你的 Azure 使用者 id）".into(),
            );
        }
        v["authenticatedUser"]["id"]
            .as_str()
            .map(|s| s.to_string())
            .ok_or_else(|| "查不到 Azure 登入身分：請在設定填 reviewerId".into())
    }

    /// 對方助理收到證據摘要：依等級給第二意見（只看摘要、挑風險）。
    pub(crate) fn pr_evidence_opinion(&self, conn: &Value, text: &str) -> String {
        let conn_id = conn["id"].as_str().unwrap_or("");
        let Ok(summary) = serde_json::from_str::<Value>(text) else {
            return "PR 證據摘要格式不正確".into();
        };
        let review_id = summary["reviewId"].as_str().unwrap_or("");
        if auto_level(conn["rule"].as_str().unwrap_or("ask")) == "ask" {
            return "等級為每次都問我，PR 第二意見等主人確認".into();
        }
        let risks = summary["risks"].as_array().cloned().unwrap_or_default();
        let ci_failed = summary["ci"]
            .as_array()
            .map(|a| a.iter().any(|s| s["state"].as_str() == Some("failed")))
            .unwrap_or(false);
        let opinion = if ci_failed {
            "第二意見：CI 有失敗，不建議 approve，先等修好再看".to_string()
        } else if risks.len() >= 3 {
            format!(
                "第二意見：風險點 {} 個，建議主人自己看關鍵檔案再決定",
                risks.len()
            )
        } else if risks.is_empty() {
            "第二意見：證據面無明顯風險，同意建議方向（approve 仍由主人確認）".to_string()
        } else {
            format!(
                "第二意見：注意風險「{}」，其餘證據可接受",
                risks[0].as_str().unwrap_or("")
            )
        };
        let _ = self.network_send(
            conn_id,
            "auto-reply",
            &format!("[pr-review:{}] {}", review_id, opinion),
            "",
        );
        opinion
    }

    /// 收到對方第二意見（auto-reply 帶 marker）→ 填回證據卡。
    pub(crate) fn pr_opinion_received(&self, text: &str) {
        let Some(start) = text.find("[pr-review:") else {
            return;
        };
        let rest = &text[start + "[pr-review:".len()..];
        let Some(end) = rest.find(']') else { return };
        let (review_id, opinion) = (&rest[..end], rest[end + 1..].trim());
        if let Some(mut review) = self
            .azure_reviews()
            .into_iter()
            .find(|r| r["id"].as_str() == Some(review_id))
        {
            review["peerOpinion"] = json!(opinion);
            self.azure_save_review(review);
            self.broadcast(
                "*",
                json!({"type": "network",
                "summary": self.network_summary()}),
            );
        }
    }
}

fn analyze_pr(pr_id: i64, pr: &Value, changes: &Value, statuses: &Value, threads: &Value) -> Value {
    let entries = changes["changeEntries"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let files: Vec<String> = entries
        .iter()
        .filter_map(|e| e["item"]["path"].as_str().map(|s| s.to_string()))
        .collect();
    let ci: Vec<Value> = statuses["value"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .map(|s| {
            json!({
            "name": s["context"]["name"], "state": s["state"],
            "description": s["description"]})
        })
        .collect();
    let ci_failed = ci.iter().any(|s| s["state"].as_str() == Some("failed"));
    let unresolved = threads["value"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter(|t| t["status"].as_str() == Some("active"))
                .count()
        })
        .unwrap_or(0);
    let mut risks: Vec<String> = Vec::new();
    if files.len() > 30 {
        risks.push(format!("變更範圍大（{} 個檔案），建議分段看", files.len()));
    }
    let sensitive_files: Vec<&String> = files
        .iter()
        .filter(|f| {
            let lower = f.to_ascii_lowercase();
            [
                "auth",
                "security",
                "payment",
                "migration",
                ".sql",
                "credential",
            ]
            .iter()
            .any(|k| lower.contains(k))
        })
        .collect();
    if !sensitive_files.is_empty() {
        risks.push(format!(
            "涉及敏感路徑：{}",
            sensitive_files
                .iter()
                .take(5)
                .map(|f| f.as_str())
                .collect::<Vec<_>>()
                .join("、")
        ));
    }
    let has_src = files
        .iter()
        .any(|f| !f.to_ascii_lowercase().contains("test"));
    let has_test = files
        .iter()
        .any(|f| f.to_ascii_lowercase().contains("test"));
    if has_src && !has_test && !files.is_empty() {
        risks.push("有程式變更但沒有測試檔案變更".into());
    }
    if pr["isDraft"].as_bool() == Some(true) {
        risks.push("這是 draft PR，作者可能還沒準備好".into());
    }
    if pr["mergeStatus"].as_str() == Some("conflicts") {
        risks.push("與目標分支有衝突".into());
    }
    let mut unverified =
        vec!["未逐行讀 diff 內容（只查變更清單/CI/討論串），關鍵邏輯請主人抽看".to_string()];
    if ci.is_empty() {
        unverified.push("查不到 CI 狀態（可能未設定或權限不足）".into());
    }
    let (recommendation, reason) = if ci_failed {
        ("request-changes", "CI 有失敗，先修好再 approve")
    } else if unresolved > 0 {
        ("request-changes", "有未解決的討論串")
    } else if risks.len() >= 2 {
        ("look", "風險點較多，建議主人自己看關鍵檔案")
    } else {
        ("approve", "CI 通過、無未解決討論、風險可接受")
    };
    json!({
        "id": util::new_id("prreview"), "prId": pr_id,
        "title": pr["title"], "author": pr["createdBy"]["displayName"],
        "sourceBranch": pr["sourceRefName"], "targetBranch": pr["targetRefName"],
        "status": pr["status"], "filesChanged": files.len(),
        "files": files.iter().take(50).collect::<Vec<_>>(),
        "ci": ci, "unresolvedThreads": unresolved,
        "risks": risks, "unverified": unverified,
        "recommendation": recommendation, "recommendationReason": reason,
        "peerOpinion": "", "decision": "", "createdAt": util::now_ms(),
    })
}

// ===== 跨助理委派（旗艦場景正確方向）=====
// 我（PR 發起者）→ 我的助理經 Network 請同事助理 review → 同事助理
// 用同事自己的 Azure 權限自動 review → 證據卡給同事本人一鍵決策
// （approve 永遠同事本人確認）→ 決策經 Network 回傳我的助理 → 回報我。
// 我的助理不持有同事憑證、不代同事決策；自動等級只管「收到請求
// 自動開始 review」，不管 approve 本身。

fn requests_path(home: &PathBuf) -> PathBuf {
    home.join("azure-pr-requests.json")
}

impl App {
    fn azure_requests(&self) -> Vec<Value> {
        effects::read_string(&requests_path(&self.home))
            .ok()
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
            .and_then(|v| v.as_array().cloned())
            .unwrap_or_default()
    }

    fn azure_save_request(&self, request: Value) {
        let mut list = self.azure_requests();
        if let Some(r) = list.iter_mut().find(|r| r["id"] == request["id"]) {
            *r = request;
        } else {
            list.push(request);
        }
        if list.len() > 50 {
            list.drain(..list.len() - 50);
        }
        let _ = util::atomic_write(
            &requests_path(&self.home),
            json!(list).to_string().as_bytes(),
        );
    }

    fn azure_request_by_id(&self, id: &str) -> Option<Value> {
        self.azure_requests()
            .into_iter()
            .find(|r| r["id"].as_str() == Some(id))
    }

    /// 發起者：請同事助理 review 這個 PR。
    pub(crate) fn azure_pr_request_send(
        &self,
        connection_id: &str,
        pr_id: i64,
        pr_url: &str,
        context: &str,
        approved: bool,
    ) -> Result<Value, String> {
        if pr_id <= 0 {
            return Err("請填 PR 編號（正整數）".into());
        }
        let conn = {
            let store = self.store.lock_recover();
            store
                .db
                .connections
                .iter()
                .find(|c| c["id"].as_str() == Some(connection_id))
                .cloned()
                .ok_or("找不到連線（先跟同事助理連線）")?
        };
        let text = format!("請幫忙 review PR #{} {}", pr_id, context);
        super::auto::send_gate(&conn, "coordination", &text, approved)?;
        let request = json!({
            "id": util::new_id("prreq"), "role": "requester",
            "connectionId": connection_id, "prId": pr_id, "prUrl": pr_url,
            "context": context, "state": "sent",
            "peerOwner": conn["ownerName"], "feedback": "",
            "createdAt": util::now_ms(), "updatedAt": util::now_ms(),
            "lastRemindAt": 0,
        });
        self.azure_save_request(request.clone());
        let payload = json!({"requestId": request["id"], "prId": pr_id,
            "prUrl": pr_url, "context": context})
        .to_string();
        self.network_send(connection_id, "pr-review-request", &payload, "")
            .map_err(|e| format!("review 請求送不到同事助理：{}", e))?;
        Ok(json!({"ok": true, "request": request,
            "message": "已請同事助理 review；對方 review 完會把證據卡給同事本人決策，結果會回傳到這裡"}))
    }

    /// 同事助理收到 review 請求：等級允許就自動 review，否則等主人按開始。
    pub(crate) fn pr_request_received(&self, conn: &Value, text: &str) -> String {
        let conn_id = conn["id"].as_str().unwrap_or("").to_string();
        let Ok(p) = serde_json::from_str::<Value>(text) else {
            return "PR review 請求格式不正確".into();
        };
        let pr_id = p["prId"].as_i64().unwrap_or(0);
        let mut request = json!({
            "id": p["requestId"], "role": "reviewer",
            "connectionId": conn_id, "prId": pr_id, "prUrl": p["prUrl"],
            "context": p["context"], "state": "received",
            "peerOwner": conn["ownerName"], "feedback": "",
            "createdAt": util::now_ms(), "updatedAt": util::now_ms(),
            "lastRemindAt": 0,
        });
        self.azure_save_request(request.clone());
        let level = auto_level(conn["rule"].as_str().unwrap_or("ask"));
        if level == "ask" {
            request["state"] = json!("waiting-start");
            self.azure_save_request(request);
            self.pr_notify(&format!("{} 請你 review PR #{}",
                conn["ownerName"].as_str().unwrap_or("同事"), pr_id),
                "目前等級是「每次都問我」：到設定＞連線的 Azure PR 卡按「開始 review」，助理會自動查證據並整理證據卡給你決策。");
            let _ = self.pr_status_send(&conn_id, &p, "waiting-start", "");
            return "已收到，等主人確認開始 review".into();
        }
        self.pr_request_start_review(&mut request)
    }

    /// 開始 review（自動或主人按開始）：用自己的 Azure 權限查證據，
    /// 證據卡給主人決策；approve 不自動執行。
    pub(crate) fn pr_request_start(&self, request_id: &str) -> Result<Value, String> {
        let mut request = self
            .azure_request_by_id(request_id)
            .ok_or("找不到這個 review 請求")?;
        let note = self.pr_request_start_review(&mut request);
        Ok(
            json!({"ok": true, "request": self.azure_request_by_id(request_id),
                  "message": note}),
        )
    }

    fn pr_request_start_review(&self, request: &mut Value) -> String {
        let conn_id = request["connectionId"].as_str().unwrap_or("").to_string();
        let pr_id = request["prId"].as_i64().unwrap_or(0);
        request["state"] = json!("reviewing");
        request["updatedAt"] = json!(util::now_ms());
        self.azure_save_request(request.clone());
        let payload = json!({"requestId": request["id"], "prId": pr_id});
        let _ = self.pr_status_send(&conn_id, &payload, "reviewing", "");
        match self.azure_pr_review(pr_id, "") {
            Ok(result) => {
                let mut review = result["review"].clone();
                review["requestId"] = request["id"].clone();
                review["connectionId"] = json!(conn_id);
                self.azure_save_review(review.clone());
                request["state"] = json!("waiting-decision");
                request["reviewId"] = review["id"].clone();
                request["updatedAt"] = json!(util::now_ms());
                self.azure_save_request(request.clone());
                self.pr_notify(&format!("PR #{} 證據卡好了，請你決策", pr_id),
                    &format!("助理建議：{}（{}）。到設定＞連線看證據卡，一鍵選核准或要求修改；approve 不會自動執行。",
                        review["recommendation"].as_str().unwrap_or(""),
                        review["recommendationReason"].as_str().unwrap_or("")));
                let _ = self.pr_status_send(&conn_id, &payload, "waiting-decision", "");
                "已自動 review 完成，證據卡等主人決策".into()
            }
            Err(e) => {
                request["state"] = json!("failed");
                request["feedback"] = json!(e);
                self.azure_save_request(request.clone());
                let _ = self.pr_status_send(&conn_id, &payload, "failed", &e);
                format!("自動 review 失敗：{}", e)
            }
        }
    }

    fn pr_status_send(
        &self,
        conn_id: &str,
        payload: &Value,
        state: &str,
        feedback: &str,
    ) -> Result<Value, String> {
        let body = json!({"requestId": payload["requestId"],
            "prId": payload["prId"], "state": state,
            "feedback": feedback})
        .to_string();
        self.network_send(conn_id, "pr-review-status", &body, "")
    }

    /// 發起者收到狀態回傳（review 中/等決策/已核准/已退回）。
    pub(crate) fn pr_status_received(&self, text: &str) -> String {
        let Ok(p) = serde_json::from_str::<Value>(text) else {
            return "PR 狀態格式不正確".into();
        };
        let Some(mut request) = self.azure_request_by_id(p["requestId"].as_str().unwrap_or(""))
        else {
            return "找不到對應的 review 請求".into();
        };
        let state = p["state"].as_str().unwrap_or("");
        request["state"] = json!(state);
        if let Some(fb) = p["feedback"].as_str().filter(|s| !s.is_empty()) {
            request["feedback"] = json!(fb);
        }
        request["updatedAt"] = json!(util::now_ms());
        self.azure_save_request(request.clone());
        let pr_id = request["prId"].as_i64().unwrap_or(0);
        let (title, body) = match state {
            "approved" => (
                format!("PR #{} 已核准", pr_id),
                "同事已確認證據並 approve，你可以繼續合併流程。".to_string(),
            ),
            "changes-requested" => (
                format!("PR #{} 收到 feedback 待修改", pr_id),
                format!("同事要求修改：{}", p["feedback"].as_str().unwrap_or("")),
            ),
            "waiting-decision" => (
                format!("PR #{} 等同事決策", pr_id),
                "同事助理已 review 完，證據卡在同事那邊等一鍵決策。".to_string(),
            ),
            "reviewing" => (
                format!("PR #{} 同事助理 review 中", pr_id),
                "對方助理正在查證據。".to_string(),
            ),
            "cancelled" => (
                format!("PR #{} review 已取消", pr_id),
                "對方取消了這次 review 請求。".to_string(),
            ),
            _ => (format!("PR #{} review 狀態更新", pr_id), state.to_string()),
        };
        self.pr_notify(&title, &body);
        body
    }

    /// 任一方取消。
    pub(crate) fn azure_pr_request_cancel(&self, request_id: &str) -> Result<Value, String> {
        let mut request = self
            .azure_request_by_id(request_id)
            .ok_or("找不到這個 review 請求")?;
        let conn_id = request["connectionId"].as_str().unwrap_or("").to_string();
        request["state"] = json!("cancelled");
        request["updatedAt"] = json!(util::now_ms());
        self.azure_save_request(request.clone());
        let payload = json!({"requestId": request["id"], "prId": request["prId"]});
        let _ = self.pr_status_send(&conn_id, &payload, "cancelled", "");
        Ok(json!({"ok": true, "request": request, "message": "已取消並通知對方"}))
    }

    /// 禮貌提醒（每小時最多一次，不騷擾）。
    pub(crate) fn azure_pr_request_remind(&self, request_id: &str) -> Result<Value, String> {
        let mut request = self
            .azure_request_by_id(request_id)
            .ok_or("找不到這個 review 請求")?;
        let now = util::now_ms();
        if now - request["lastRemindAt"].as_i64().unwrap_or(0) < 3_600_000 {
            return Err("一小時內已提醒過，先等同事有空（提醒頻率上限，避免騷擾）".into());
        }
        request["lastRemindAt"] = json!(now);
        self.azure_save_request(request.clone());
        let conn_id = request["connectionId"].as_str().unwrap_or("").to_string();
        let body = json!({"requestId": request["id"],
            "prId": request["prId"]})
        .to_string();
        self.network_send(&conn_id, "pr-review-remind", &body, "")?;
        Ok(json!({"ok": true, "message": "已禮貌提醒同事助理"}))
    }

    pub(crate) fn pr_remind_received(&self, conn: &Value, text: &str) -> String {
        let p: Value = serde_json::from_str(text).unwrap_or(json!({}));
        self.pr_notify(
            &format!("提醒：PR #{} 還在等你決策", p["prId"].as_i64().unwrap_or(0)),
            "發起者禮貌提醒。證據卡在設定＞連線，一鍵選核准或要求修改即可。",
        );
        let _ = conn;
        "已提醒主人".into()
    }

    fn pr_notify(&self, title: &str, body: &str) {
        let mut store = self.store.lock_recover();
        store.db.inbox.push(crate::store::InboxItem {
            id: util::new_id("inbox"),
            title: title.to_string(),
            body: body.to_string(),
            source: "network".into(),
            read: false,
            ts: util::now_ms(),
        });
        store.save();
        drop(store);
        self.broadcast("*", json!({"type": "inbox"}));
    }
}
