#!/usr/bin/env python3
"""BFS model checker for the two TLA+ specs in this directory.

This is a *substitute evidence* runner for machines without TLC (Java +
tla2tools.jar). It re-implements the same transition systems as
NetworkShare.tla / TurnLifecycle.tla in plain Python (stdlib only, no
network), explores every reachable state with BFS, and checks the same
invariants. It does NOT parse the .tla files: if you edit a .tla spec,
mirror the change here (and vice versa) -- the invariant names must match
the .cfg files, which this script also cross-checks.

Usage: python3 formal/check_models.py [--verbose]
Exit code 0 = all invariants hold in all reachable states.
"""
import re
import sys
from collections import deque
from pathlib import Path

HERE = Path(__file__).resolve().parent


# ---------------------------------------------------------------- NetworkShare
# state: (invite, conn, rule, pending, approved, sent, bad_send)
def net_next(s):
    invite, conn, rule, pending, approved, sent, bad = s
    out = []
    if conn == "none" and invite in ("none", "used", "expired"):
        out.append(("IssueInvite", ("issued", conn, rule, pending, approved, sent, bad)))
    if invite == "issued":
        out.append(("ExpireInvite", ("expired", conn, rule, pending, approved, sent, bad)))
    if invite == "issued" and conn == "none":
        out.append(("AcceptInvite", ("used", "connected", "ask", False, False, sent, bad)))
    if invite in ("none", "used", "expired"):
        out.append(("RejectHello", s))
    if conn == "connected":
        out.append(("Block", (invite, "blocked", rule, False, False, sent, bad)))
        for r in ("ask", "coordination", "work"):
            out.append((f"SetRule({r})", (invite, conn, r, pending, approved, sent, bad)))
        if not pending and sent < 2:
            out.append(("RequestShare", (invite, conn, rule, True, False, sent, bad)))
    if conn == "blocked":
        out.append(("Unblock", (invite, "connected", rule, pending, approved, sent, bad)))
    if conn in ("connected", "blocked"):
        out.append(("Disconnect", (invite, "none", rule, False, False, sent, bad)))
    if pending:
        out.append(("ApproveShare", (invite, conn, rule, pending, True, sent, bad)))
        out.append(("RejectShare", (invite, conn, rule, False, False, sent, bad)))
        if conn == "connected" and (rule != "ask" or approved):
            new_bad = bad or (rule == "ask" and not approved)
            out.append(("SendShare", (invite, conn, rule, False, False, sent + 1, new_bad)))
    return out


def net_invariants(s):
    invite, conn, rule, pending, approved, sent, bad = s
    return {
        "TypeOK": invite in ("none", "issued", "used", "expired")
        and conn in ("none", "connected", "blocked")
        and rule in ("ask", "coordination", "work")
        and 0 <= sent <= 2,
        "NoUnapprovedAskSend": bad is False,
        "PendingImpliesConnected": (not pending) or conn == "connected",
        "ApprovedImpliesPending": (not approved) or pending,
        "ConnectedImpliesInviteUsed": conn not in ("connected", "blocked") or invite == "used",
        "BlockedHasNoPending": conn != "blocked" or not pending,
    }


# ---------------------------------------------------------------- TurnLifecycle
# state: (turn, msgs, queued, seen_client, dup_grew)
def turn_next(s):
    turn, msgs, queued, seen, dup = s
    out = []
    if turn in ("idle", "interrupted") and msgs < 3:
        out.append(("SendNew", ("running", msgs + 1, queued, True, dup)))
    if turn == "running" and not queued and msgs < 3:
        out.append(("SendWhileRunning", (turn, msgs + 1, True, seen, dup)))
    if seen:
        out.append(("SendDuplicate", s))
    if turn == "running":
        out.append(("Complete", ("running" if queued else "idle", msgs, False, queued, dup)))
        out.append(("FailSpawn", ("interrupted", msgs, False, seen, dup)))
    out.append(("Restart", ("interrupted" if turn == "running" else turn,
                            msgs, False, seen, dup)))
    if turn == "interrupted":
        out.append(("Resume", ("running", msgs, queued, seen, dup)))
    return out


def turn_invariants(s):
    turn, msgs, queued, seen, dup = s
    return {
        "TypeOK": turn in ("idle", "running", "interrupted") and 0 <= msgs <= 3,
        "DuplicateNeverGrows": dup is False,
        "RunningHasMessage": turn != "running" or msgs >= 1,
        "InterruptedHasMessage": turn != "interrupted" or msgs >= 1,
        "QueuedImpliesRunning": (not queued) or turn == "running",
        "IdleHasNoQueue": turn != "idle" or not queued,
    }


MODELS = [
    ("NetworkShare", ("none", "none", "ask", False, False, 0, False),
     net_next, net_invariants,
     lambda seen: any(s[5] == 2 for s in seen) and any(s[1] == "blocked" for s in seen)
     and any(s[0] == "expired" for s in seen)),
    ("TurnLifecycle", ("idle", 0, False, False, False),
     turn_next, turn_invariants,
     lambda seen: any(s[0] == "interrupted" for s in seen)
     and any(s[2] for s in seen) and any(s[1] == 3 for s in seen)),
]


def check_cfg_names(model, invariant_names):
    """The .cfg must list exactly the invariants this script checks."""
    cfg = (HERE / f"{model}.cfg").read_text(encoding="utf-8")
    listed = set(re.findall(r"^INVARIANT\s+(\S+)", cfg, flags=re.M))
    if listed != set(invariant_names):
        return f"{model}.cfg invariants {sorted(listed)} != checker {sorted(invariant_names)}"
    tla = (HERE / f"{model}.tla").read_text(encoding="utf-8")
    missing = [n for n in invariant_names if not re.search(rf"^{n}\s*==", tla, flags=re.M)]
    if missing:
        return f"{model}.tla missing invariant definitions: {missing}"
    return None


def bfs(name, init, nxt, invariants, coverage):
    seen = {init}
    parent = {init: None}
    queue = deque([init])
    transitions = 0
    while queue:
        state = queue.popleft()
        for action, nxt_state in nxt(state):
            transitions += 1
            if nxt_state not in seen:
                seen.add(nxt_state)
                parent[nxt_state] = (state, action)
                queue.append(nxt_state)
    failures = []
    for state in seen:
        for inv, ok in invariants(state).items():
            if not ok:
                # reconstruct a counterexample path
                path, cur = [], state
                while parent[cur] is not None:
                    prev, action = parent[cur]
                    path.append(action)
                    cur = prev
                failures.append(f"{name}: invariant {inv} violated at {state} "
                                f"via {' -> '.join(reversed(path)) or '(init)'}")
    if not coverage(seen):
        failures.append(f"{name}: coverage check failed (interesting states unreachable; "
                        "model may be vacuous)")
    print(f"{name}: {len(seen)} reachable states, {transitions} transitions, "
          f"{len(invariants(init))} invariants checked in every state")
    return failures


def main():
    verbose = "--verbose" in sys.argv
    failures = []
    for name, init, nxt, invariants, coverage in MODELS:
        err = check_cfg_names(name, list(invariants(init).keys()))
        if err:
            failures.append(err)
        failures.extend(bfs(name, init, nxt, invariants, coverage))
    if failures:
        print("FAIL")
        for f in failures:
            print(" -", f)
        return 1
    print("OK: all invariants hold in all reachable states "
          "(python BFS mirror; TLC itself not run by this script)")
    if verbose:
        print("note: this checks the Python mirror, not the .tla text; "
              "run TLC per formal/README.md for the authoritative check")
    return 0


if __name__ == "__main__":
    sys.exit(main())
