//! v0.23.1 E2E（黑箱）：真 binary + HTTP API 全流程回歸。
//! 每個測試起一個 DEMO 實例（獨立 home/埠），只斷言 API 行為與
//! 使用者可見效果——重構內部模組不該讓這些碎；碎了就是行為變了。

include!("v231_e2e_common.rs");

fn arr_contains(v: &Value, key: &str, want: &str) -> bool {
    v.as_array()
        .map(|a| a.iter().any(|x| x[key].as_str() == Some(want)))
        .unwrap_or(false)
}

#[test]
fn auth_health_and_unknown_routes() {
    let srv = Server::start("api-auth");
    // health 免 token（supervisor/監控用），只含存活資訊
    let (status, health) = http_json(srv.port, "GET", "/api/health", None, None);
    assert_eq!(status, 200);
    assert_eq!(health["ok"], true);
    assert_eq!(health["version"], env!("CARGO_PKG_VERSION"));

    // API 無 token / 錯 token → 401；對 token → 200 且標 DEMO
    let (status, _) = http_json(srv.port, "GET", "/api/status", None, None);
    assert_eq!(status, 401);
    let (status, _) = http_json(srv.port, "GET", "/api/status", Some("wrong"), None);
    assert_eq!(status, 401);
    let (status, v) = srv.get("/api/status");
    assert_eq!(status, 200, "{}", v);
    assert_eq!(v["demo"], true);
    assert_eq!(v["version"], env!("CARGO_PKG_VERSION"));

    // 未知路由誠實 4xx，不假裝成功、不 500
    let (status, _v) = srv.get("/api/no-such-thing");
    assert!((400..500).contains(&status), "未知路由 status={}", status);
    let (status, _v) = srv.post("/api/chats/nope/messages", json!({ "text": "hi" }));
    assert!((400..500).contains(&status), "不存在對話 status={}", status);
}

#[test]
fn chat_full_lifecycle() {
    let srv = Server::start("api-chat");
    let (status, chat) = srv.post("/api/chats", json!({ "title": "生命週期" }));
    assert_eq!(status, 200, "{}", chat);
    let id = chat["id"].as_str().unwrap().to_string();

    // 草稿存取（切換對話/重整不遺失）
    let (status, _) = srv.call(
        "PUT",
        &format!("/api/chats/{}/draft", id),
        Some(json!({ "draft": "還沒寫完" })),
    );
    assert_eq!(status, 200);
    let (_s, c) = srv.get(&format!("/api/chats/{}", id));
    assert_eq!(c["draft"], "還沒寫完");
    // 佇列/串流欄位形狀（UI 插話/排隊/催進度靠它）
    assert!(c["queue"]["steering"].is_array(), "{}", c["queue"]);
    assert!(c["queue"]["followUp"].is_array());
    assert!(c["queue"]["pending"].is_number());
    assert_eq!(c["running"], false);

    // 空訊息拒絕
    let (status, _v) = srv.post(&format!("/api/chats/{}/messages", id), json!({ "text": "  " }));
    assert_eq!(status, 400);

    // 送訊息 → DEMO 回覆落盤、草稿清除、步驟有記錄
    let (status, v) = srv.post(
        &format!("/api/chats/{}/messages", id),
        json!({ "text": "幫我記住烏龍茶", "mode": "auto" }),
    );
    assert_eq!(status, 200, "{}", v);
    let mut assistant_id = String::new();
    wait_for("DEMO 回覆", 20, || {
        let (_s, c) = srv.get(&format!("/api/chats/{}", id));
        if let Some(m) = c["messages"]
            .as_array()
            .and_then(|ms| ms.iter().find(|m| m["role"] == "assistant"))
        {
            assistant_id = m["id"].as_str().unwrap_or("").to_string();
            assert_eq!(c["draft"], "", "送出後草稿應清除");
            return !assistant_id.is_empty();
        }
        false
    });

    // 反應 toggle + 非法 emoji 拒絕
    let (status, v) = srv.post(
        &format!("/api/chats/{}/messages/{}/reaction", id, assistant_id),
        json!({ "emoji": "🐱" }),
    );
    assert_eq!(status, 200, "{}", v);
    assert_eq!(v["reactions"][0], "🐱");
    let (status, _v) = srv.post(
        &format!("/api/chats/{}/messages/{}/reaction", id, assistant_id),
        json!({ "emoji": "💩" }),
    );
    assert_eq!(status, 400);

    // 跨對話搜尋找得到
    let (status, v) = srv.get("/api/search?q=%E7%83%8F%E9%BE%8D%E8%8C%B6");
    assert_eq!(status, 200, "{}", v);
    assert!(
        !v["results"].as_array().map(|a| a.is_empty()).unwrap_or(true),
        "搜尋應命中：{}",
        v
    );

    // 改名/釘選/封存 + 清單反映
    let (status, _) = srv.call(
        "PATCH",
        &format!("/api/chats/{}", id),
        Some(json!({ "title": "改名後", "pinned": true })),
    );
    assert_eq!(status, 200);
    let (_s, list) = srv.get("/api/chats");
    assert!(arr_contains(&list, "title", "改名後"), "{}", list);

    // 標已讀、重新產生（再跑一輪）、停止（閒置也安全）
    let (status, v) = srv.post(&format!("/api/chats/{}/read", id), json!({}));
    assert_eq!(status, 200);
    assert_eq!(v["unread"], 0);
    let (status, _v) = srv.post(&format!("/api/chats/{}/abort", id), json!({}));
    assert_eq!(status, 200);

    // 只能刪自己的訊息：assistant 訊息拒絕、user 訊息可刪
    let (status, _v) = srv.call(
        "DELETE",
        &format!("/api/chats/{}/messages/{}", id, assistant_id),
        None,
    );
    assert_eq!(status, 400, "assistant 訊息不可刪");
    let (_s, c) = srv.get(&format!("/api/chats/{}", id));
    let user_id = c["messages"]
        .as_array()
        .and_then(|ms| ms.iter().find(|m| m["role"] == "user"))
        .map(|m| m["id"].as_str().unwrap().to_string())
        .unwrap();
    let (status, _v) = srv.call(
        "DELETE",
        &format!("/api/chats/{}/messages/{}", id, user_id),
        None,
    );
    assert_eq!(status, 200);
    let (status, _v) = srv.call("DELETE", &format!("/api/chats/{}", id), None);
    assert_eq!(status, 200);
    let (_s, list) = srv.get("/api/chats");
    assert!(!arr_contains(&list, "id", &id), "刪除後不應在清單：{}", list);
}

#[test]
fn chat_idempotent_resend_steer_and_followup_prefixes() {
    let srv = Server::start("api-idem");
    let (_s, chat) = srv.post("/api/chats", json!({ "title": "冪等" }));
    let id = chat["id"].as_str().unwrap().to_string();
    let body = json!({ "text": "只送一次", "clientMsgId": "e2e-client-1", "tabId": "tabA" });
    let (status, _v) = srv.post(&format!("/api/chats/{}/messages", id), body.clone());
    assert_eq!(status, 200);
    // 斷線重送同 clientMsgId → duplicate，不重複記、不重複執行
    let (status, v) = srv.post(&format!("/api/chats/{}/messages", id), body);
    assert_eq!(status, 200);
    assert_eq!(v["duplicate"], true, "重送應冪等去重：{}", v);
    wait_for("回覆完成", 20, || {
        let (_s, c) = srv.get(&format!("/api/chats/{}", id));
        c["messages"]
            .as_array()
            .map(|ms| {
                ms.iter().filter(|m| m["role"] == "user").count() == 1
                    && ms.iter().any(|m| m["role"] == "assistant")
            })
            .unwrap_or(false)
    });

    // 插話（steer，催進度走這條）與排隊（followUp）：訊息前綴可辨識
    for (behavior, prefix) in [("steer", "↪ 插話："), ("followUp", "⏭ 排隊：")] {
        let (status, v) = srv.post(
            &format!("/api/chats/{}/messages", id),
            json!({ "text": format!("{}訊息", behavior), "behavior": behavior }),
        );
        assert_eq!(status, 200, "{}：{}", behavior, v);
        wait_for("插話/排隊訊息落盤", 20, || {
            let (_s, c) = srv.get(&format!("/api/chats/{}", id));
            c["messages"]
                .as_array()
                .map(|ms| {
                    ms.iter().any(|m| {
                        m["role"] == "user"
                            && m["text"].as_str().unwrap_or("").starts_with(prefix)
                    })
                })
                .unwrap_or(false)
        });
    }
}

#[test]
fn chat_attachment_lands_in_library() {
    let srv = Server::start("api-attach");
    let (_s, chat) = srv.post("/api/chats", json!({ "title": "附件" }));
    let id = chat["id"].as_str().unwrap().to_string();
    // "hello e2e" 的 base64（一般文字，非憑證）
    let (status, v) = srv.post(
        &format!("/api/chats/{}/messages", id),
        json!({
            "text": "看附件",
            "files": [{ "name": "note.txt", "mimeType": "text/plain", "data": "aGVsbG8gZTJl" }]
        }),
    );
    assert_eq!(status, 200, "{}", v);
    let att = &v["attachments"][0];
    let path = att["path"].as_str().unwrap_or("").to_string();
    assert!(path.contains("library"), "附件應存 Library：{}", v);
    assert_eq!(att["size"], 9);
    // Library 清單看得到、內容讀得回來
    let (_s, spaces) = srv.get("/api/spaces");
    assert!(arr_contains(&spaces, "path", &path), "{}", spaces);
    let (status, _h, body) = http_raw(
        srv.port,
        "GET",
        &format!("/api/spaces/file?path={}", path),
        Some(&srv.auth),
        None,
        &[],
    );
    assert_eq!(status, 200);
    assert_eq!(body, "hello e2e");
    // 壞 base64 誠實拒絕
    let (status, _v) = srv.post(
        &format!("/api/chats/{}/messages", id),
        json!({ "text": "壞附件", "files": [{ "name": "x.bin", "data": "!!!" }] }),
    );
    assert_eq!(status, 400);
}

#[test]
fn goals_and_tracking_crud() {
    let srv = Server::start("api-goals");
    let (status, goal) = srv.post("/api/goals", json!({ "title": "學 Rust", "detail": "每天一章" }));
    assert_eq!(status, 200, "{}", goal);
    let gid = goal["id"].as_str().unwrap().to_string();
    assert_eq!(goal["status"], "active");

    // 子目標 + 不合法 parent 拒絕
    let (status, child) = srv.post(
        "/api/goals",
        json!({ "title": "子目標", "parentId": gid }),
    );
    assert_eq!(status, 200, "{}", child);
    let (status, _v) = srv.post("/api/goals", json!({ "title": "孤兒", "parentId": "nope" }));
    assert_eq!(status, 400);

    // log / patch 狀態 / 非法狀態拒絕
    let (status, _) = srv.post(&format!("/api/goals/{}/log", gid), json!({ "text": "完成第一章" }));
    assert_eq!(status, 200);
    let (status, _v) = srv.call(
        "PATCH",
        &format!("/api/goals/{}", gid),
        Some(json!({ "status": "bogus" })),
    );
    assert_eq!(status, 400);
    let (status, _) = srv.call(
        "PATCH",
        &format!("/api/goals/{}", gid),
        Some(json!({ "status": "done" })),
    );
    assert_eq!(status, 200);

    // 追蹤（待辦/期限）：建 → 完成 → 刪；空標題拒絕
    let (status, _v) = srv.post("/api/tracking", json!({ "title": "" }));
    assert_eq!(status, 400);
    let (status, item) = srv.post(
        "/api/tracking",
        json!({ "title": "繳費", "goalId": gid }),
    );
    assert_eq!(status, 200, "{}", item);
    let tid = item["id"].as_str().unwrap().to_string();
    let (status, done) = srv.post(&format!("/api/tracking/{}/complete", tid), json!({}));
    assert_eq!(status, 200);
    assert_eq!(done["status"], "done");
    let (status, _v) = srv.call("DELETE", &format!("/api/tracking/{}", tid), None);
    assert_eq!(status, 200);

    // 刪父目標連子目標一起清
    let (status, _v) = srv.call("DELETE", &format!("/api/goals/{}", gid), None);
    assert_eq!(status, 200);
    let (_s, goals) = srv.get("/api/goals");
    assert!(!arr_contains(&goals, "id", &gid), "{}", goals);
}

#[test]
fn schedules_crud_template_run_and_validation() {
    let srv = Server::start("api-sched");
    // 範本建立 + 重複範本拒絕 + 未知範本拒絕
    let (status, sched) = srv.post("/api/schedules/template", json!({ "name": "morning-brief" }));
    assert_eq!(status, 200, "{}", sched);
    let (status, _v) = srv.post("/api/schedules/template", json!({ "name": "morning-brief" }));
    assert_eq!(status, 400, "重複範本應拒絕");
    let (status, _v) = srv.post("/api/schedules/template", json!({ "name": "no-such" }));
    assert_eq!(status, 400);

    // 自訂排程 + 壞 cron 拒絕
    let (status, _v) = srv.post(
        "/api/schedules",
        json!({ "name": "壞", "prompt": "x", "kind": "cron", "expr": "99 * * * *" }),
    );
    assert_eq!(status, 400);
    let (status, mine) = srv.post(
        "/api/schedules",
        json!({ "name": "我的排程", "prompt": "整理今日重點", "kind": "cron", "expr": "0 9 * * 1-5", "target": "inbox" }),
    );
    assert_eq!(status, 200, "{}", mine);
    let sid = mine["id"].as_str().unwrap().to_string();
    assert!(mine["nextRun"].as_i64().unwrap_or(0) > 0, "應算下次執行：{}", mine);

    // 單筆讀取 / 停用 / 解除阻擋（未阻擋也安全）/ 立即執行進背景
    let (status, one) = srv.get(&format!("/api/schedules/{}", sid));
    assert_eq!(status, 200);
    assert_eq!(one["name"], "我的排程");
    let (status, _v) = srv.post(&format!("/api/schedules/{}/unblock", sid), json!({}));
    assert_eq!(status, 200);
    let (status, v) = srv.post(&format!("/api/schedules/{}/run", sid), json!({}));
    assert_eq!(status, 200, "{}", v);
    // 執行結果進 Feed 或 Inbox（DEMO echo），不無聲消失
    wait_for("排程執行結果落地", 30, || {
        let (_s, feed) = srv.get("/api/feed");
        let (_s, inbox) = srv.get("/api/inbox");
        let feed_n = feed.as_array().map(|a| a.len()).unwrap_or(0);
        let inbox_n = inbox.as_array().map(|a| a.len()).unwrap_or(0);
        feed_n + inbox_n > 0
    });
    let (status, _) = srv.call(
        "PATCH",
        &format!("/api/schedules/{}", sid),
        Some(json!({ "enabled": false })),
    );
    assert_eq!(status, 200);
    let (status, _v) = srv.call("DELETE", &format!("/api/schedules/{}", sid), None);
    assert_eq!(status, 200);
    let (status, _v) = srv.get(&format!("/api/schedules/{}", sid));
    assert_eq!(status, 400, "刪除後應找不到");
}

#[test]
fn feed_ideas_inbox_flow() {
    let srv = Server::start("api-feed");
    // Feed 手動帖：建 → loved → discuss → 刪
    let (status, item) = srv.post(
        "/api/feed",
        json!({ "title": "測試帖", "body": "內容", "category": "手動" }),
    );
    assert_eq!(status, 200, "{}", item);
    let fid = item["id"].as_str().unwrap().to_string();
    let (status, _v) = srv.call(
        "PATCH",
        &format!("/api/feed/{}", fid),
        Some(json!({ "loved": true })),
    );
    assert_eq!(status, 200);
    let (status, v) = srv.post(&format!("/api/feed/{}/discuss", fid), json!({}));
    assert_eq!(status, 200);
    assert_eq!(v["tasteRecorded"], "discuss");

    // Feed 背景產生（DEMO）
    let (status, _v) = srv.post("/api/feed/generate", json!({ "prompt": "產生測試 Feed" }));
    assert_eq!(status, 200);
    wait_for("Feed 背景產生", 30, || {
        let (_s, feed) = srv.get("/api/feed");
        feed.as_array().map(|a| a.len() >= 2).unwrap_or(false)
    });
    let (status, _v) = srv.call("DELETE", &format!("/api/feed/{}", fid), None);
    assert_eq!(status, 200);

    // Ideas：建 → 執行（spawn 子代理）→ 狀態 done
    let (status, idea) = srv.post(
        "/api/ideas",
        json!({ "title": "整理桌面", "body": "把檔案分類" }),
    );
    assert_eq!(status, 200, "{}", idea);
    let iid = idea["id"].as_str().unwrap().to_string();
    let (status, v) = srv.post(&format!("/api/ideas/{}/run", iid), json!({}));
    assert_eq!(status, 200, "{}", v);
    assert_eq!(v["ok"], true);
    let (_s, ideas) = srv.get("/api/ideas");
    assert!(
        ideas
            .as_array()
            .map(|a| a.iter().any(|i| i["id"] == iid && i["status"] == "done"))
            .unwrap_or(false),
        "{}",
        ideas
    );

    // Inbox：子代理完成進未讀 → 單筆已讀/全部已讀 → 刪
    wait_for("Inbox 未讀", 30, || {
        let (_s, inbox) = srv.get("/api/inbox");
        inbox
            .as_array()
            .map(|a| a.iter().any(|i| i["read"] == false))
            .unwrap_or(false)
    });
    let (_s, inbox) = srv.get("/api/inbox");
    let first_id = inbox[0]["id"].as_str().unwrap().to_string();
    let (status, _) = srv.call(
        "PATCH",
        &format!("/api/inbox/{}", first_id),
        Some(json!({ "read": true })),
    );
    assert_eq!(status, 200);
    let (status, v) = srv.post("/api/inbox/read-all", json!({}));
    assert_eq!(status, 200);
    assert_eq!(v["unread"], 0);
    let (status, _v) = srv.call("DELETE", &format!("/api/inbox/{}", first_id), None);
    assert_eq!(status, 200);
}

#[test]
fn subagents_background_activity_and_approvals() {
    let srv = Server::start("api-sub");
    let (status, _v) = srv.post("/api/subagents", json!({ "task": "" }));
    assert_eq!(status, 400, "空任務應拒絕");
    let (status, v) = srv.post("/api/subagents", json!({ "task": "背景小任務" }));
    assert_eq!(status, 200, "{}", v);
    let sid = v["subagentId"].as_str().unwrap_or("").to_string();
    assert!(!sid.is_empty(), "{}", v);

    // 背景任務完成後在清單可見（狀態離開 running 或進 Inbox）
    wait_for("子代理完成", 30, || {
        let (_s, subs) = srv.get("/api/subagents");
        let (_s, inbox) = srv.get("/api/inbox");
        let done = subs
            .as_array()
            .map(|a| {
                a.iter()
                    .any(|x| x["id"] == sid && x["status"].as_str() != Some("running"))
            })
            .unwrap_or(false);
        let inboxed = inbox.as_array().map(|a| !a.is_empty()).unwrap_or(false);
        done || inboxed
    });

    // 停不存在的子代理誠實報錯；activity/approvals 形狀穩定
    let (status, _v) = srv.post("/api/subagents/nope/stop", json!({}));
    assert_eq!(status, 400);
    let (status, act) = srv.get("/api/activity");
    assert_eq!(status, 200);
    for key in ["activity", "subagents", "schedules", "inbox", "tracking"] {
        assert!(act.get(key).is_some(), "activity 缺 {}：{}", key, act);
    }
    let (status, appr) = srv.get("/api/approvals");
    assert_eq!(status, 200);
    assert!(appr["pending"].is_array());
    assert!(appr["history"].is_array());
    // 核准歷史清除需確認字串
    let (status, _v) = srv.post("/api/approvals/history/clear", json!({}));
    assert_eq!(status, 400);
}

#[test]
fn spaces_library_versions_state_trash_and_open_link() {
    let srv = Server::start("api-spaces");
    let rel = "workspace/library/e2e-note.md";
    // 寫檔 → 清單 → 讀回
    let (status, v) = srv.post(
        "/api/spaces/file",
        json!({ "path": rel, "content": "# 第一版" }),
    );
    assert_eq!(status, 200, "{}", v);
    let (_s, spaces) = srv.get("/api/spaces");
    assert!(arr_contains(&spaces, "path", rel), "{}", spaces);
    let (status, _h, body) = http_raw(
        srv.port,
        "GET",
        &format!("/api/spaces/file?path={}", rel),
        Some(&srv.auth),
        None,
        &[],
    );
    assert_eq!(status, 200);
    assert_eq!(body, "# 第一版");

    // 釘選 + Space state 存取
    let (status, _v) = srv.post("/api/spaces/pin", json!({ "path": rel, "pinned": true }));
    assert_eq!(status, 200);
    let space_rel = "workspace/spaces/e2e-space/index.html";
    let (status, v) = srv.post(
        "/api/spaces/file",
        json!({ "path": space_rel, "content": "<html><body>hi</body></html>" }),
    );
    assert_eq!(status, 200, "{}", v);
    let (status, _v) = srv.call(
        "PUT",
        "/api/spaces/state",
        Some(json!({ "path": space_rel, "state": { "count": 3 } })),
    );
    assert_eq!(status, 200);
    let (status, v) = srv.get(&format!("/api/spaces/state?path={}", space_rel));
    assert_eq!(status, 200, "{}", v);
    assert_eq!(v["state"]["count"], 3);

    // HTML 檔回 CSP sandbox（不可信內容隔離同源）
    let (status, headers, _b) = http_raw(
        srv.port,
        "GET",
        &format!("/api/spaces/file?path={}", space_rel),
        Some(&srv.auth),
        None,
        &[],
    );
    assert_eq!(status, 200);
    assert!(
        headers.to_lowercase().contains("content-security-policy"),
        "HTML 應帶 CSP：{}",
        headers
    );

    // 受限開啟連結：不帶主 token 也能開該檔（ftoken），但開不了別的
    let (status, v) = srv.post("/api/spaces/open-link", json!({ "path": rel }));
    assert_eq!(status, 200, "{}", v);
    let url = v["url"].as_str().unwrap().to_string();
    let (status, _h, body) = http_raw(srv.port, "GET", &url, None, None, &[]);
    assert_eq!(status, 200, "ftoken 連結應可開：{}", body);
    // v0.24.9 Markdown 開啟連結回自包含渲染殼（內嵌 renderer、零 fetch），?raw=1 回原文
    assert!(
        body.contains("libMdHtml") && !body.contains("fetch("),
        "MD 連結應回自包含渲染殼：{}",
        body
    );
    let (status, _h, body) = http_raw(srv.port, "GET", &format!("{}?raw=1", url), None, None, &[]);
    assert_eq!(status, 200);
    assert_eq!(body, "# 第一版");

    // 覆寫留版本 → 還原舊版
    let (status, _v) = srv.post(
        "/api/spaces/file",
        json!({ "path": rel, "content": "# 第二版" }),
    );
    assert_eq!(status, 200);
    let (status, versions) = srv.get(&format!("/api/spaces/versions?path={}", rel));
    assert_eq!(status, 200, "{}", versions);
    let ver = versions[0]["version"].as_str().unwrap_or("").to_string();
    assert!(!ver.is_empty(), "覆寫應留版本快照：{}", versions);
    let (status, v) = srv.post(
        "/api/spaces/restore",
        json!({ "path": rel, "version": ver }),
    );
    assert_eq!(status, 200, "還原失敗：{}", v);
    let (_s, _h, body) = http_raw(
        srv.port,
        "GET",
        &format!("/api/spaces/file?path={}", rel),
        Some(&srv.auth),
        None,
        &[],
    );
    assert_eq!(body, "# 第一版", "還原後應為第一版");

    // 路徑穿越一律拒絕（含正規化後離開 Library 但仍在 home 內的）
    for evil in [
        "workspace/library/../../../evil.md",
        "workspace/library/../../evil.md",
        "workspace/library/sub/../../evil.md",
        "workspace/spaces/../../data.json",
        "workspace\\library\\..\\..\\evil.md",
    ] {
        let (status, _v) = srv.post(
            "/api/spaces/file",
            json!({ "path": evil, "content": "x" }),
        );
        assert_eq!(status, 400, "穿越路徑應拒：{evil}");
    }
    // 刪除同樣正規化後驗前綴
    let (status, _v) = srv.call(
        "DELETE",
        "/api/spaces/file?path=workspace/library/../../data.json",
        None,
    );
    assert_eq!(status, 400);
    let (status, _h, _b) = http_raw(
        srv.port,
        "GET",
        "/api/spaces/file?path=../data.json",
        Some(&srv.auth),
        None,
        &[],
    );
    assert_eq!(status, 400);

    // 刪除進回收桶 → 還原 → 再刪 → 永久刪除
    let (status, v) = srv.call("DELETE", &format!("/api/spaces/file?path={}", rel), None);
    assert_eq!(status, 200, "{}", v);
    assert_eq!(v["trashed"], true);
    let (_s, trash) = srv.get("/api/trash");
    let trash_path = trash[0]["trashPath"].as_str().unwrap().to_string();
    let (status, _v) = srv.post("/api/trash/restore", json!({ "trashPath": trash_path }));
    assert_eq!(status, 200);
    let (_s, spaces) = srv.get("/api/spaces");
    assert!(arr_contains(&spaces, "path", rel), "還原後應回 Library");
    let (status, _v) = srv.call("DELETE", &format!("/api/spaces/file?path={}", rel), None);
    assert_eq!(status, 200);
    let (_s, trash) = srv.get("/api/trash");
    let trash_path = trash[0]["trashPath"].as_str().unwrap().to_string();
    let (status, _v) = srv.post("/api/trash/purge", json!({ "trashPath": trash_path }));
    assert_eq!(status, 200);
    let (_s, trash) = srv.get("/api/trash");
    assert_eq!(trash.as_array().map(|a| a.len()).unwrap_or(0), 0);
}

#[test]
fn memory_files_search_claims_and_forget() {
    let srv = Server::start("api-memory");
    // 寫記憶檔 → 清單 → 讀回 → 搜尋命中
    let (status, v) = srv.call(
        "PUT",
        "/api/memory/file",
        Some(json!({ "path": "memory/e2e.md", "content": "# 測試\n使用者喜歡烏龍茶與晨跑。" })),
    );
    assert_eq!(status, 200, "{}", v);
    let (status, files) = srv.get("/api/memory/files");
    assert_eq!(status, 200);
    assert!(
        files.to_string().contains("e2e.md"),
        "記憶清單應含新檔：{}",
        files
    );
    let (status, v) = srv.get("/api/memory/file?path=memory/e2e.md");
    assert_eq!(status, 200, "{}", v);
    assert!(v["content"].as_str().unwrap().contains("烏龍茶"));
    wait_for("記憶搜尋命中", 15, || {
        let (_s, hits) = srv.get("/api/memory/search?q=%E7%83%8F%E9%BE%8D%E8%8C%B6");
        hits["results"]
            .as_array()
            .map(|a| !a.is_empty())
            .unwrap_or(false)
    });

    // claims 清單形狀 + forget 掃描（不實際刪，只驗形狀與不報錯）
    let (status, claims) = srv.get("/api/memory/claims");
    assert_eq!(status, 200, "{}", claims);
    let (status, v) = srv.post(
        "/api/memory/forget",
        json!({ "query": "烏龍茶", "scanOnly": true }),
    );
    assert!(
        status == 200 || status == 400,
        "forget 掃描不應 500：{} {}",
        status,
        v
    );

    // 非記憶路徑拒絕（不能用記憶 API 寫任意檔）
    let (status, _v) = srv.call(
        "PUT",
        "/api/memory/file",
        Some(json!({ "path": "workspace/evil.md", "content": "x" })),
    );
    assert_eq!(status, 400);
    let (status, _v) = srv.get("/api/memory/file?path=../data.json");
    assert_eq!(status, 400);
}

#[test]
fn identity_avatar_config_and_settings_panes() {
    let srv = Server::start("api-settings");
    // 身分：合法套用 / 非法 theme 拒絕且不改動
    let (status, v) = srv.call(
        "PUT",
        "/api/identity",
        Some(json!({ "assistantName": "小喵", "assistantEmoji": "😺", "theme": "dark" })),
    );
    assert_eq!(status, 200, "{}", v);
    assert_eq!(v["assistantName"], "小喵");
    let (status, _v) = srv.call("PUT", "/api/identity", Some(json!({ "theme": "neon" })));
    assert_eq!(status, 400);
    let (_s, id) = srv.get("/api/identity");
    assert_eq!(id["theme"], "dark", "拒絕後不應改動：{}", id);

    // avatar：套用 → identity 反映 → 非法配件拒絕 → reset
    let (status, v) = srv.post(
        "/api/avatar/apply",
        json!({ "avatar": { "color": "pink", "accessory": "sunglasses", "expression": "happy" } }),
    );
    assert_eq!(status, 200, "{}", v);
    assert_eq!(v["avatar"]["accessory"], "sunglasses");
    let (status, _v) = srv.post(
        "/api/avatar/apply",
        json!({ "avatar": { "accessory": "rocket" } }),
    );
    assert_eq!(status, 400);
    let (status, v) = srv.post("/api/avatar/apply", json!({ "reset": true }));
    assert_eq!(status, 200);
    assert_eq!(v["avatar"], json!({}));

    // config：預設綁 0.0.0.0、改 127.0.0.1 roundtrip、非法整筆拒絕
    let (status, cfg) = srv.get("/api/config");
    assert_eq!(status, 200);
    assert_eq!(cfg["bindAddr"], "0.0.0.0", "{}", cfg);
    let (status, _v) = srv.call(
        "PUT",
        "/api/config",
        Some(json!({ "bindAddr": "127.0.0.1", "language": "zh-TW", "notifications": true })),
    );
    assert_eq!(status, 200);
    let (_s, cfg) = srv.get("/api/config");
    assert_eq!(cfg["bindAddr"], "127.0.0.1");
    let (status, _v) = srv.call(
        "PUT",
        "/api/config",
        Some(json!({ "bindAddr": "192.168.1.10" })),
    );
    assert_eq!(status, 400);
    let (_s, cfg) = srv.get("/api/config");
    assert_eq!(cfg["bindAddr"], "127.0.0.1", "拒絕後不應改動");

    // doctor 同步顯示綁定判讀
    let (status, doc) = srv.get("/api/doctor");
    assert_eq!(status, 200);
    assert_eq!(doc["demo"], true);
    assert_eq!(doc["bind"]["addr"], "127.0.0.1", "{}", doc["bind"]);
    assert_eq!(doc["bind"]["lanReachable"], false);

    // onboarding / overview / usage / timezone 形狀
    let (status, _v) = srv.post("/api/onboarding", json!({ "assistantName": "小喵" }));
    assert_eq!(status, 200);
    let (status, ov) = srv.get("/api/overview");
    assert_eq!(status, 200, "{}", ov);
    assert!(ov["counts"].is_object(), "{}", ov);
    assert!(!ov["greeting"].as_str().unwrap_or("").is_empty());
    let (status, _v) = srv.get("/api/usage");
    assert_eq!(status, 200);
    let (status, _v) = srv.get("/api/timezone");
    assert_eq!(status, 200);

    // 桌面設定 roundtrip（不碰 autostart，避免改真實系統）
    let (status, desk) = srv.get("/api/desktop");
    assert_eq!(status, 200, "{}", desk);
    assert!(desk["settings"].is_object());
    let (status, v) = srv.call(
        "PUT",
        "/api/desktop",
        Some(json!({ "nativeNotifications": false })),
    );
    assert_eq!(status, 200, "{}", v);

    // 權限：形狀 / 非法值拒絕 / reset
    let (status, perms) = srv.get("/api/permissions");
    assert_eq!(status, 200, "{}", perms);
    assert!(perms.get("permissions").is_some());
    let (status, _v) = srv.call(
        "PUT",
        "/api/permissions",
        Some(json!({ "permissions": { "schedules": { "x": "maybe" } } })),
    );
    assert_eq!(status, 400, "權限只能 allow/ask/deny");
    let (status, _v) = srv.call("PUT", "/api/permissions", Some(json!({ "reset": true })));
    assert_eq!(status, 200);

    // connector 設定 roundtrip（無密鑰內容）+ 格式錯誤拒絕
    let (status, _v) = srv.call(
        "PUT",
        "/api/connectors",
        Some(json!({ "connectors": [{ "name": "e2e-conn", "enabled": false }] })),
    );
    assert_eq!(status, 200);
    let (status, conns) = srv.get("/api/connectors");
    assert_eq!(status, 200);
    assert!(arr_contains(&conns, "name", "e2e-conn"), "{}", conns);
    let (status, _v) = srv.call("PUT", "/api/connectors", Some(json!({ "nope": 1 })));
    assert_eq!(status, 400);

    // 更新設定（只讀狀態/改模式，不連外網檢查）
    let (status, upd) = srv.get("/api/update");
    assert_eq!(status, 200, "{}", upd);
    let (status, _v) = srv.call("PUT", "/api/update", Some(json!({ "mode": "notify" })));
    assert_eq!(status, 200);

    // v11 設定：讀取形狀 + ntfy 非法 topic 拒絕
    let (status, v11) = srv.get("/api/v11/settings");
    assert_eq!(status, 200, "{}", v11);
    assert!(v11["settings"].is_object());
    assert_eq!(v11["settings"]["lan"]["enabled"], false, "區網預設關");
    let (status, _v) = srv.call(
        "PUT",
        "/api/v11/settings",
        Some(json!({ "ntfy": { "topic": "bad topic!" } })),
    );
    assert_eq!(status, 400);

    // 瀏覽器：狀態/設定/權限（不起真瀏覽器）
    let (status, browser) = srv.get("/api/browser");
    assert_eq!(status, 200, "{}", browser);
    let (status, v) = srv.call(
        "PUT",
        "/api/browser/config",
        Some(json!({ "evaluate": "ask" })),
    );
    assert_eq!(status, 200, "{}", v);
    let (status, _v) = srv.call(
        "PUT",
        "/api/browser/config",
        Some(json!({ "evaluate": "sometimes" })),
    );
    assert_eq!(status, 400);
    let (status, _v) = srv.post("/api/browser/action", json!({}));
    assert_eq!(status, 400, "缺 action 應拒絕");

    // 語音狀態 / self-improve 唯讀形狀
    let (status, _v) = srv.get("/api/voice/status");
    assert_eq!(status, 200);
    let (status, _v) = srv.get("/api/self-improve");
    assert_eq!(status, 200);
}

#[test]
fn skills_hot_reload_toggle_import_export() {
    let srv = Server::start("api-skills");
    // server 執行中直接放 skill 檔 → 下一次 list 就看得到（hot reload，不重啟）
    let dir = srv.home.join("skills/e2e-skill");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("SKILL.md"),
        "---\nname: e2e-skill\ndescription: E2E 測試技能。當使用者說 e2e 時使用。\nversion: 1.0.0\n---\n\n# E2E\n\n步驟：回報完成。\n",
    )
    .unwrap();
    wait_for("skill hot reload 出現在清單", 10, || {
        let (_s, skills) = srv.get("/api/skills");
        arr_contains(&skills, "name", "e2e-skill")
    });

    // 停用 → 清單 enabled=false → 再啟用
    let (status, v) = srv.post(
        "/api/skills/toggle",
        json!({ "name": "e2e-skill", "enabled": false }),
    );
    assert_eq!(status, 200, "{}", v);
    let (_s, skills) = srv.get("/api/skills");
    assert!(
        skills
            .as_array()
            .map(|a| a.iter().any(|s| s["name"] == "e2e-skill" && s["enabled"] == false))
            .unwrap_or(false),
        "{}",
        skills
    );
    let (status, _v) = srv.post(
        "/api/skills/toggle",
        json!({ "name": "e2e-skill", "enabled": true }),
    );
    assert_eq!(status, 200);
    let (status, _v) = srv.post(
        "/api/skills/toggle",
        json!({ "name": "no-such-skill", "enabled": true }),
    );
    assert_eq!(status, 400);

    // preview / export 內容一致
    let (status, v) = srv.get("/api/skills/preview?name=e2e-skill");
    assert_eq!(status, 200, "{}", v);
    assert!(v["content"].as_str().unwrap().contains("E2E 測試技能"));
    let (status, v) = srv.get("/api/skills/export?name=e2e-skill");
    assert_eq!(status, 200, "{}", v);
    assert!(v["content"].as_str().unwrap().contains("name: e2e-skill"));

    // import 新 skill → 立刻可用；同名不覆寫拒絕；壞內容拒絕
    let content = "---\nname: imported-skill\ndescription: 匯入的技能。當使用者說匯入時使用。\nversion: 0.1.0\n---\n\n# 匯入\n";
    let (status, v) = srv.post(
        "/api/skills/import",
        json!({ "name": "imported-skill", "content": content }),
    );
    assert_eq!(status, 200, "{}", v);
    let (_s, skills) = srv.get("/api/skills");
    assert!(arr_contains(&skills, "name", "imported-skill"), "{}", skills);
    let (status, _v) = srv.post(
        "/api/skills/import",
        json!({ "name": "imported-skill", "content": content }),
    );
    assert_eq!(status, 400, "同名未勾覆寫應拒絕");
    let (status, _v) = srv.post(
        "/api/skills/import",
        json!({ "name": "Bad Name!", "content": "not a skill" }),
    );
    assert_eq!(status, 400);
}

#[test]
fn mcp_empty_config_and_error_paths() {
    let srv = Server::start("api-mcp");
    let (status, v) = srv.get("/api/mcp");
    assert_eq!(status, 200, "{}", v);
    assert!(v["servers"].is_array());
    // 寫入空清單合法；格式錯誤拒絕
    let (status, _v) = srv.call("PUT", "/api/mcp", Some(json!({ "servers": [] })));
    assert_eq!(status, 200);
    let (status, _v) = srv.call("PUT", "/api/mcp", Some(json!({ "nope": 1 })));
    assert_eq!(status, 400);
    // 不存在的 server：test/call 誠實報錯，不假裝成功
    let (status, v) = srv.post("/api/mcp/test", json!({ "name": "no-such" }));
    assert!(status != 200 || v["ok"] != true, "{} {}", status, v);
    let (status, v) = srv.post(
        "/api/mcp/call",
        json!({ "server": "no-such", "tool": "x", "arguments": {} }),
    );
    assert!(status != 200 || v["ok"] != true, "{} {}", status, v);
}

#[test]
fn backup_preview_dryrun_and_cross_instance_import() {
    let a = Server::start("api-backup-a");
    let (status, _g) = a.post("/api/goals", json!({ "title": "跨實例目標" }));
    assert_eq!(status, 200);
    let (status, v) = a.post("/api/export", json!({}));
    assert_eq!(status, 200, "{}", v);
    let content = v["content"].as_str().unwrap().to_string();
    assert!(content.contains("跨實例目標"));

    // preview / dry-run 不改動現況
    let (status, prev) = a.post("/api/backup/preview", json!({ "content": content }));
    assert_eq!(status, 200, "{}", prev);
    let (status, dry) = a.post("/api/backup/dry-run", json!({ "content": content }));
    assert_eq!(status, 200, "{}", dry);
    let (status, st) = a.get("/api/backup/status");
    assert_eq!(status, 200, "{}", st);
    // 壞備份 preview 誠實拒絕
    let (status, _v) = a.post("/api/backup/preview", json!({ "content": "{broken" }));
    assert_eq!(status, 400);

    // 匯入另一實例 → 資料出現
    let b = Server::start("api-backup-b");
    let (status, v) = b.post("/api/import", json!({ "content": content }));
    assert_eq!(status, 200, "{}", v);
    let (_s, goals) = b.get("/api/goals");
    assert!(arr_contains(&goals, "title", "跨實例目標"), "{}", goals);
}

#[test]
fn agent_tools_cards_and_options_answer() {
    let srv = Server::start("api-cards");
    let (_s, chat) = srv.post("/api/chats", json!({ "title": "卡片" }));
    let chat_id = chat["id"].as_str().unwrap().to_string();

    // agent 工具閉環：建排程 → API 清單看得到；未知工具拒絕
    let (status, v) = srv.post(
        "/api/agent/tools",
        json!({
            "tool": "schedule_create",
            "chatId": chat_id,
            "arguments": { "name": "工具建的排程", "prompt": "做事", "kind": "cron", "expr": "0 8 * * *" }
        }),
    );
    assert_eq!(status, 200, "{}", v);
    let (_s, scheds) = srv.get("/api/schedules");
    assert!(arr_contains(&scheds, "name", "工具建的排程"), "{}", scheds);
    let (status, _v) = srv.post(
        "/api/agent/tools",
        json!({ "tool": "no_such_tool", "chatId": chat_id, "arguments": {} }),
    );
    assert_eq!(status, 400);
    // 歸屬驗證：不存在的 chatId 拒絕執行
    let (status, _v) = srv.post(
        "/api/agent/tools",
        json!({ "tool": "schedule_list", "chatId": "nope", "arguments": {} }),
    );
    assert_eq!(status, 400);

    // 選項卡：agent 出卡 → 使用者一鍵回答 → 記錄且不可重複回答
    let (status, v) = srv.post(
        "/api/agent/tools",
        json!({
            "tool": "card_options",
            "chatId": chat_id,
            "arguments": {
                "title": "要哪一個？",
                "options": [
                    { "label": "選項甲", "value": "甲" },
                    { "label": "選項乙", "value": "乙" }
                ]
            }
        }),
    );
    assert_eq!(status, 200, "出卡失敗：{}", v);
    let card_id = v["card"]["id"].as_str().unwrap_or("").to_string();
    assert!(!card_id.is_empty(), "{}", v);
    let (status, v) = srv.post(
        "/api/cards/options/answer",
        json!({ "chatId": chat_id, "cardId": card_id, "value": "甲" }),
    );
    assert_eq!(status, 200, "回答失敗：{}", v);
    let (status, _v) = srv.post(
        "/api/cards/options/answer",
        json!({ "chatId": chat_id, "cardId": card_id, "value": "乙" }),
    );
    assert_eq!(status, 400, "已回答的卡不可重複回答");
}

#[test]
fn sse_events_stream_delivers_status() {
    let srv = Server::start("api-sse");
    let mut stream = TcpStream::connect(("127.0.0.1", srv.port)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let req = format!(
        "GET /api/events?chat=* HTTP/1.1\r\nHost: 127.0.0.1\r\nX-Meowse-Token: {}\r\nConnection: close\r\n\r\n",
        srv.auth
    );
    stream.write_all(req.as_bytes()).unwrap();
    // 連上先推一次狀態（狀態列不必等變化）
    let mut buf = [0u8; 8192];
    let mut got = String::new();
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline && !got.contains("\"status\"") {
        match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => got.push_str(&String::from_utf8_lossy(&buf[..n])),
            Err(_) => break,
        }
    }
    assert!(got.contains("200"), "SSE 應回 200：{}", &got[..got.len().min(200)]);
    assert!(got.contains("\"status\""), "SSE 首推應含 status：{}", got);
}

#[test]
fn pagination_shapes_and_reset_guard() {
    let srv = Server::start("api-page");
    for i in 0..3 {
        let (status, _g) = srv.post("/api/goals", json!({ "title": format!("目標{}", i) }));
        assert_eq!(status, 200);
    }
    // 無 limit 維持陣列；有 limit 回 {items,total,offset,limit}
    let (_s, all) = srv.get("/api/goals");
    assert!(all.is_array());
    let (status, page) = srv.get("/api/goals?limit=2&offset=0");
    assert_eq!(status, 200);
    assert_eq!(page["items"].as_array().unwrap().len(), 2);
    assert_eq!(page["total"], 3);
    let (_s, chats_page) = srv.get("/api/chats?limit=1");
    assert!(chats_page["items"].is_array(), "{}", chats_page);

    // reset 需輸入 RESET；確認後資料清空但服務仍可用
    let (status, _v) = srv.post("/api/reset", json!({}));
    assert_eq!(status, 400);
    let (status, _v) = srv.post("/api/reset", json!({ "confirm": "RESET" }));
    assert_eq!(status, 200);
    let (_s, goals) = srv.get("/api/goals");
    assert_eq!(goals.as_array().map(|a| a.len()).unwrap_or(0), 0);
    assert!(http_probe(srv.port, "/api/health"));
}

#[test]
fn proactive_disable_all_stops_schedules() {
    let srv = Server::start("api-proactive");
    let (status, _s) = srv.post(
        "/api/schedules",
        json!({ "name": "主動排程", "prompt": "巡邏", "kind": "cron", "expr": "0 9 * * *", "category": "patrol" }),
    );
    assert_eq!(status, 200);
    let (status, v) = srv.post("/api/proactive/disable-all", json!({}));
    assert_eq!(status, 200, "{}", v);
    assert!(v["disabled"].as_i64().unwrap_or(0) >= 1, "{}", v);
    let (_s, scheds) = srv.get("/api/schedules");
    // 主動類（patrol/feed/ideas/memory-extract）與自建 patrol 全停；
    // self-improve 等非主動排程不在全關範圍（定版行為）
    assert!(
        scheds
            .as_array()
            .map(|a| {
                a.iter()
                    .filter(|s| {
                        ["patrol", "feed", "ideas", "memory-extract"]
                            .contains(&s["category"].as_str().unwrap_or(""))
                    })
                    .all(|s| s["enabled"] == false)
            })
            .unwrap_or(false),
        "全關後主動排程不應啟用：{}",
        scheds
    );
}
