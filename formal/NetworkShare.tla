--------------------------- MODULE NetworkShare ---------------------------
(***************************************************************************)
(* Meowse Network 連線邀請 + 分享先問（rule=ask）狀態機抽象。              *)
(* 對應實作：src/app.rs network_create_invite / network_hello /            *)
(* network_accept_invite（邀請碼一次性、24h 過期、連線預設 rule="ask"、    *)
(* 重複 peerId 拒絕）與分享路由（rule=ask 且未 approved 拒送，含          *)
(* /api/v20/share/network 與 network_send 的 ask 閘門）。                   *)
(* 抽象取捨：單一 peer、單一邀請碼；時間只分 issued/expired；密鑰、簽章、  *)
(* vault、限流不在本模型（見 formal/README.md 的誠實缺口）。               *)
(***************************************************************************)
EXTENDS Naturals

VARIABLES
    invite,        \* "none" | "issued" | "used" | "expired"
    conn,          \* "none" | "connected" | "blocked"
    rule,          \* "ask" | "coordination" | "work"
    pendingShare,  \* 有一筆分享等主人確認
    approved,      \* 主人已確認本筆分享
    sent,          \* 已送出分享數（上限 2，防狀態爆炸）
    badSend        \* 歷史旗標：曾在 ask 未核准下送出（不變量要求永遠 FALSE）

vars == <<invite, conn, rule, pendingShare, approved, sent, badSend>>

TypeOK ==
    /\ invite \in {"none", "issued", "used", "expired"}
    /\ conn \in {"none", "connected", "blocked"}
    /\ rule \in {"ask", "coordination", "work"}
    /\ pendingShare \in BOOLEAN
    /\ approved \in BOOLEAN
    /\ sent \in 0..2
    /\ badSend \in BOOLEAN

Init ==
    /\ invite = "none"
    /\ conn = "none"
    /\ rule = "ask"
    /\ pendingShare = FALSE
    /\ approved = FALSE
    /\ sent = 0
    /\ badSend = FALSE

\* 建立邀請：實作可隨時建立並清掉過期/已用舊碼；模型只在未連線時建立，
\* 讓「connected => invite=used」可檢查（重連須先刪舊連線，同實作 409）。
IssueInvite ==
    /\ conn = "none"
    /\ invite \in {"none", "used", "expired"}
    /\ invite' = "issued"
    /\ UNCHANGED <<conn, rule, pendingShare, approved, sent, badSend>>

ExpireInvite ==
    /\ invite = "issued"
    /\ invite' = "expired"
    /\ UNCHANGED <<conn, rule, pendingShare, approved, sent, badSend>>

\* hello 成功：邀請碼原子消耗（used）+ 建連線 + 規則回到預設 ask。
AcceptInvite ==
    /\ invite = "issued"
    /\ conn = "none"
    /\ invite' = "used"
    /\ conn' = "connected"
    /\ rule' = "ask"
    /\ pendingShare' = FALSE
    /\ approved' = FALSE
    /\ UNCHANGED <<sent, badSend>>

\* hello 失敗（無效/已用/過期/重複 peer）：不消耗、不建連線。
RejectHello ==
    /\ invite \in {"none", "used", "expired"}
    /\ UNCHANGED vars

Block ==
    /\ conn = "connected"
    /\ conn' = "blocked"
    /\ pendingShare' = FALSE
    /\ approved' = FALSE
    /\ UNCHANGED <<invite, rule, sent, badSend>>

Unblock ==
    /\ conn = "blocked"
    /\ conn' = "connected"
    /\ UNCHANGED <<invite, rule, pendingShare, approved, sent, badSend>>

Disconnect ==
    /\ conn \in {"connected", "blocked"}
    /\ conn' = "none"
    /\ pendingShare' = FALSE
    /\ approved' = FALSE
    /\ UNCHANGED <<invite, rule, sent, badSend>>

SetRule(r) ==
    /\ conn = "connected"
    /\ r \in {"ask", "coordination", "work"}
    /\ rule' = r
    /\ UNCHANGED <<invite, conn, pendingShare, approved, sent, badSend>>

RequestShare ==
    /\ conn = "connected"
    /\ ~pendingShare
    /\ sent < 2
    /\ pendingShare' = TRUE
    /\ approved' = FALSE
    /\ UNCHANGED <<invite, conn, rule, sent, badSend>>

ApproveShare ==
    /\ pendingShare
    /\ approved' = TRUE
    /\ UNCHANGED <<invite, conn, rule, pendingShare, sent, badSend>>

RejectShare ==
    /\ pendingShare
    /\ pendingShare' = FALSE
    /\ approved' = FALSE
    /\ UNCHANGED <<invite, conn, rule, sent, badSend>>

\* 送出閘門：rule=ask 必須先 approved；coordination/work 可直接送。
\* badSend 記錄「若閘門被繞過」會不會被不變量抓到——正確模型下此動作
\* 在 ask 未核准時根本不可用，所以 badSend 永遠 FALSE。
SendShare ==
    /\ pendingShare
    /\ conn = "connected"
    /\ (rule # "ask" \/ approved)
    /\ sent' = sent + 1
    /\ pendingShare' = FALSE
    /\ approved' = FALSE
    /\ badSend' = (badSend \/ (rule = "ask" /\ ~approved))
    /\ UNCHANGED <<invite, conn, rule>>

Next ==
    \/ IssueInvite \/ ExpireInvite \/ AcceptInvite \/ RejectHello
    \/ Block \/ Unblock \/ Disconnect
    \/ \E r \in {"ask", "coordination", "work"} : SetRule(r)
    \/ RequestShare \/ ApproveShare \/ RejectShare \/ SendShare

Spec == Init /\ [][Next]_vars

\* ---- 不變量（TLC 與 formal/check_models.py 檢查同一組） ----
NoUnapprovedAskSend == badSend = FALSE
PendingImpliesConnected == pendingShare => conn = "connected"
ApprovedImpliesPending == approved => pendingShare
ConnectedImpliesInviteUsed == conn \in {"connected", "blocked"} => invite = "used"
BlockedHasNoPending == conn = "blocked" => ~pendingShare

Invariants ==
    /\ TypeOK
    /\ NoUnapprovedAskSend
    /\ PendingImpliesConnected
    /\ ApprovedImpliesPending
    /\ ConnectedImpliesInviteUsed
    /\ BlockedHasNoPending
=============================================================================
