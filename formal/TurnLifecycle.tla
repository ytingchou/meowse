--------------------------- MODULE TurnLifecycle --------------------------
(***************************************************************************)
(* Meowse 對話回合（turn）狀態機抽象。                                     *)
(* 對應實作：src/store.rs Chat.turn_state（"" | "running" | "interrupted"）、*)
(* src/app.rs 送出冪等（client_id 重送不重複記訊息）、回合完成清 turn_state、*)
(* spawn 失敗標 interrupted、recover_interrupted_work 重啟時 running ->     *)
(* interrupted（一鍵繼續、不自動重送）。                                    *)
(* 抽象取捨：單一對話、訊息數上限 3、串流內容/佇列細節只保留 queued 旗標。  *)
(***************************************************************************)
EXTENDS Naturals

VARIABLES
    turn,        \* "idle"（實作 ""）| "running" | "interrupted"
    msgs,        \* 已記錄的使用者訊息數（上限 3）
    queued,      \* running 中又送了一則、等本回合結束接著跑
    seenClient,  \* 本回合 client_id 已記錄（冪等鍵存在）
    dupGrew      \* 歷史旗標：重送同 client_id 曾讓 msgs 增加（應永遠 FALSE）

vars == <<turn, msgs, queued, seenClient, dupGrew>>

TypeOK ==
    /\ turn \in {"idle", "running", "interrupted"}
    /\ msgs \in 0..3
    /\ queued \in BOOLEAN
    /\ seenClient \in BOOLEAN
    /\ dupGrew \in BOOLEAN

Init ==
    /\ turn = "idle"
    /\ msgs = 0
    /\ queued = FALSE
    /\ seenClient = FALSE
    /\ dupGrew = FALSE

\* 新訊息送出（新 client_id）：記錄訊息並開始回合。
SendNew ==
    /\ turn \in {"idle", "interrupted"}
    /\ msgs < 3
    /\ turn' = "running"
    /\ msgs' = msgs + 1
    /\ seenClient' = TRUE
    /\ UNCHANGED <<queued, dupGrew>>

\* 處理中再送一則：進佇列，不打斷本回合（v0.22 處理中可繼續對話）。
SendWhileRunning ==
    /\ turn = "running"
    /\ ~queued
    /\ msgs < 3
    /\ queued' = TRUE
    /\ msgs' = msgs + 1
    /\ UNCHANGED <<turn, seenClient, dupGrew>>

\* 重送同一 client_id（重試/重連）：冪等，不新增訊息、不重跑。
SendDuplicate ==
    /\ seenClient
    /\ dupGrew' = dupGrew
    /\ UNCHANGED <<turn, msgs, queued, seenClient>>

\* 回合完成：有佇列就直接接下一回合，否則回 idle 並清 turn_state。
Complete ==
    /\ turn = "running"
    /\ turn' = IF queued THEN "running" ELSE "idle"
    /\ queued' = FALSE
    /\ seenClient' = queued
    /\ UNCHANGED <<msgs, dupGrew>>

\* 訊息已記錄但 agent 沒跑起來：誠實標 interrupted 供一鍵繼續。
FailSpawn ==
    /\ turn = "running"
    /\ turn' = "interrupted"
    /\ queued' = FALSE
    /\ UNCHANGED <<msgs, seenClient, dupGrew>>

\* 程序重啟回復：running 一律變 interrupted，絕不假裝還在跑；
\* idle/interrupted 不變，也不自動重送。
Restart ==
    /\ turn' = IF turn = "running" THEN "interrupted" ELSE turn
    /\ queued' = FALSE
    /\ UNCHANGED <<msgs, seenClient, dupGrew>>

\* 一鍵繼續：interrupted -> running（不新增使用者訊息）。
Resume ==
    /\ turn = "interrupted"
    /\ turn' = "running"
    /\ UNCHANGED <<msgs, queued, seenClient, dupGrew>>

Next ==
    \/ SendNew \/ SendWhileRunning \/ SendDuplicate
    \/ Complete \/ FailSpawn \/ Restart \/ Resume

Spec == Init /\ [][Next]_vars

\* ---- 不變量（TLC 與 formal/check_models.py 檢查同一組） ----
DuplicateNeverGrows == dupGrew = FALSE
RunningHasMessage == turn = "running" => msgs >= 1
InterruptedHasMessage == turn = "interrupted" => msgs >= 1
QueuedImpliesRunning == queued => turn = "running"
IdleHasNoQueue == turn = "idle" => ~queued

Invariants ==
    /\ TypeOK
    /\ DuplicateNeverGrows
    /\ RunningHasMessage
    /\ InterruptedHasMessage
    /\ QueuedImpliesRunning
    /\ IdleHasNoQueue
=============================================================================
