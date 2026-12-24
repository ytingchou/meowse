//! v0.23.1 E2E（黑箱）：兩個真 binary 實例的 Meowse Network 全流程。
//! 邀請 → 接受 → 分享規則（預設先問）→ 核准傳訊 → 對方收到 →
//! 封鎖/斷線。只走公開 HTTP API，重構不該碎。

include!("v231_e2e_common.rs");

fn pair(a: &Server, b: &Server) -> (String, String) {
    // A 建邀請，B 接受（真 HTTP hello 到 A）
    let (status, inv) = a.post("/api/network/invite", json!({ "endpoint": a.endpoint() }));
    assert_eq!(status, 200, "建邀請失敗：{}", inv);
    let invite = inv["invite"].as_str().unwrap().to_string();
    let (status, acc) = b.post(
        "/api/network/accept",
        json!({ "invite": invite, "endpoint": b.endpoint() }),
    );
    assert_eq!(status, 200, "接受邀請失敗：{}", acc);
    assert_eq!(acc["ok"], true, "{}", acc);
    let (_s, net_a) = a.get("/api/network");
    let (_s, net_b) = b.get("/api/network");
    let conn_a = net_a["connections"][0]["id"].as_str().unwrap().to_string();
    let conn_b = net_b["connections"][0]["id"].as_str().unwrap().to_string();
    (conn_a, conn_b)
}

fn set_identity(srv: &Server, owner: &str) {
    let (status, v) = srv.post(
        "/api/network/identity",
        json!({ "ownerName": owner, "endpoint": srv.endpoint() }),
    );
    assert_eq!(status, 200, "設定身分失敗：{}", v);
}

#[test]
fn two_binary_instances_connect_message_and_rule_gate() {
    let a = Server::start("net-a");
    let b = Server::start("net-b");
    set_identity(&a, "小安");
    set_identity(&b, "小博");
    let (_conn_a, conn_b) = pair(&a, &b);

    // 雙方都有連線、規則預設 ask（分享先問）、清單不洩漏 secret
    let (_s, net_b) = b.get("/api/network");
    assert_eq!(net_b["connections"].as_array().unwrap().len(), 1);
    assert_eq!(net_b["connections"][0]["rule"], "ask", "預設應先問：{}", net_b);
    assert!(
        net_b["connections"][0].get("secret").is_none(),
        "UI 清單不得含 secret"
    );

    // ask 未核准 → 攔截，不送出
    let (status, v) = b.post(
        "/api/network/send",
        json!({ "connectionId": conn_b, "kind": "message", "text": "哈囉" }),
    );
    assert!(
        status != 200 || v["ok"] != true,
        "ask 未核准應攔截：{} {}",
        status,
        v
    );

    // 核准後送出 → A 收到且標示來源對話
    let (status, v) = b.post(
        "/api/network/send",
        json!({ "connectionId": conn_b, "kind": "message", "text": "哈囉，我是小博的助理", "approved": true }),
    );
    assert_eq!(status, 200, "核准後傳送失敗：{}", v);
    assert_eq!(v["ok"], true);
    wait_for("A 收到對方訊息", 15, || {
        let (_s, chats) = a.get("/api/chats");
        chats
            .as_array()
            .map(|cs| {
                cs.iter()
                    .any(|c| c["title"].as_str().unwrap_or("").contains("小博"))
            })
            .unwrap_or(false)
    });

    // 偽造簽章的對端訊息被拒（免 token 端點靠 HMAC 把關）
    let (_s, net_b) = b.get("/api/network");
    let (status, v) = http_json(
        a.port,
        "POST",
        "/api/network/message",
        None,
        Some(json!({
            "fromPeerId": net_b["peerId"],
            "kind": "message",
            "text": "偽造",
            "ts": 0,
            "nonce": "x",
            "sig": "deadbeef"
        })),
    );
    assert!(
        status != 200 || v["ok"] != true,
        "偽造簽章應拒絕：{} {}",
        status,
        v
    );
}

#[test]
fn invite_is_one_time_and_wrong_invite_rejected() {
    let a = Server::start("net-inv-a");
    let b = Server::start("net-inv-b");
    set_identity(&a, "小安");
    set_identity(&b, "小博");
    let (_s, inv) = a.post("/api/network/invite", json!({ "endpoint": a.endpoint() }));
    let invite = inv["invite"].as_str().unwrap().to_string();

    // 亂填邀請碼 → 拒絕
    let (status, v) = b.post(
        "/api/network/accept",
        json!({ "invite": "not-a-real-invite", "endpoint": b.endpoint() }),
    );
    assert!(
        status != 200 || v["ok"] != true,
        "假邀請應拒絕：{} {}",
        status,
        v
    );

    // 正確接受一次後，同一邀請碼不可重用
    let (status, v) = b.post(
        "/api/network/accept",
        json!({ "invite": invite.clone(), "endpoint": b.endpoint() }),
    );
    assert_eq!(status, 200, "{}", v);
    assert_eq!(v["ok"], true);
    let (status, v) = b.post(
        "/api/network/accept",
        json!({ "invite": invite, "endpoint": b.endpoint() }),
    );
    assert!(
        status != 200 || v["ok"] != true,
        "邀請碼應只能用一次：{} {}",
        status,
        v
    );
}

#[test]
fn block_and_disconnect_stop_messages() {
    let a = Server::start("net-blk-a");
    let b = Server::start("net-blk-b");
    set_identity(&a, "小安");
    set_identity(&b, "小博");
    let (conn_a, conn_b) = pair(&a, &b);

    // 規則改 coordination 後可直接送（不需逐次核准）
    let (status, v) = b.post(
        "/api/network/rule",
        json!({ "connectionId": conn_b, "rule": "coordination" }),
    );
    assert_eq!(status, 200, "{}", v);
    let (status, v) = b.post(
        "/api/network/send",
        json!({ "connectionId": conn_b, "kind": "message", "text": "coordination 直送" }),
    );
    assert_eq!(status, 200, "coordination 應直送：{}", v);
    assert_eq!(v["ok"], true);

    // B 封鎖 A 後，A 傳給 B 被拒
    let (status, _v) = b.post(
        "/api/network/block",
        json!({ "connectionId": conn_b, "blocked": true }),
    );
    assert_eq!(status, 200);
    let (status, _v) = a.post(
        "/api/network/rule",
        json!({ "connectionId": conn_a, "rule": "coordination" }),
    );
    assert_eq!(status, 200);
    let (status, v) = a.post(
        "/api/network/send",
        json!({ "connectionId": conn_a, "kind": "message", "text": "封鎖後不該收到" }),
    );
    assert!(
        status != 200 || v["ok"] != true,
        "封鎖後應拒絕：{} {}",
        status,
        v
    );

    // 斷線後連線清單移除
    let (status, _v) = b.post(
        "/api/network/disconnect",
        json!({ "connectionId": conn_b }),
    );
    assert_eq!(status, 200);
    let (_s, net_b) = b.get("/api/network");
    assert_eq!(
        net_b["connections"].as_array().map(|c| c.len()).unwrap_or(0),
        0,
        "斷線後清單應空：{}",
        net_b
    );
}
