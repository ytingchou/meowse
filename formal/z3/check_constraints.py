#!/usr/bin/env python3
"""Z3 constraint checks for Meowse sharing / permission / schedule rules.

Each theorem-style check asserts the NEGATION of the property and must
come back UNSAT (no counterexample exists).  Sanity checks assert the
property is satisfiable, so an UNSAT above cannot be vacuous (e.g. from
contradictory assumptions).  The one-step invariant-preservation checks
encode the same transition systems as formal/*.tla and prove
Inv(s) and Next(s, s') -> Inv(s') directly in Z3, complementing TLC
(full state exploration) and the Lean induction proof.

Requires z3-solver (NOT a runtime dependency of Meowse; verification
only, never shipped in the binary):
    python3 -m venv /tmp/formal-tools/venv
    /tmp/formal-tools/venv/bin/pip install z3-solver
    /tmp/formal-tools/venv/bin/python formal/z3/check_constraints.py

Exit codes: 0 = every check matched its expected result;
1 = a check failed; 2 = z3 not installed (nothing was checked --
this is a skip, not a pass).
"""
import sys

try:
    import z3
except ImportError:
    print("SKIP: z3-solver not installed; no Z3 checks were run.")
    print("Install: python3 -m venv /tmp/formal-tools/venv && "
          "/tmp/formal-tools/venv/bin/pip install z3-solver")
    sys.exit(2)

CHECKS = []  # (name, expected, build_fn)


def check(name, expected):
    def deco(fn):
        CHECKS.append((name, expected, fn))
        return fn
    return deco


# Enum encodings shared by the gate / step checks.
# conn: 0=none 1=connected 2=blocked ; rule: 0=ask 1=coordination 2=work
# invite: 0=none 1=issued 2=used 3=expired ; phase: 0=idle 1=running 2=interrupted


def can_send(conn, rule, pending, approved):
    return z3.And(conn == 1, pending, z3.Or(rule != 0, approved))


# ---------------------------------------------------------------- share gate
@check("ask_unapproved_never_sends (negation unsat)", z3.unsat)
def _():
    conn, rule = z3.Ints("conn rule")
    pending, approved = z3.Bools("pending approved")
    return [0 <= conn, conn <= 2, rule == 0, z3.Not(approved),
            can_send(conn, rule, pending, approved)]


@check("blocked_never_sends_even_if_approved (negation unsat)", z3.unsat)
def _():
    rule = z3.Int("rule")
    pending, approved = z3.Bools("pending approved")
    return [0 <= rule, rule <= 2, can_send(2, rule, pending, approved)]


@check("send_implies_connected_pending_gate (negation unsat)", z3.unsat)
def _():
    conn, rule = z3.Ints("conn rule")
    pending, approved = z3.Bools("pending approved")
    return [0 <= conn, conn <= 2, 0 <= rule, rule <= 2,
            can_send(conn, rule, pending, approved),
            z3.Not(z3.And(conn == 1, pending,
                          z3.Or(rule != 0, approved)))]


@check("gate_admits_legitimate_send (sanity sat)", z3.sat)
def _():
    return [can_send(1, 0, True, True)]


# ------------------------------------------------------- permission precedence
@check("deny_overrides_allow_and_approval (negation unsat)", z3.unsat)
def _():
    allow, deny, approved = z3.Bools("allow deny approved")
    effective = z3.And(allow, z3.Not(deny), approved)
    return [deny, effective]


@check("ask_default_blocks_until_approved (negation unsat)", z3.unsat)
def _():
    # A fresh connection starts at rule=ask; with no approval the
    # effective permission is false no matter what allow says.
    allow, deny = z3.Bools("allow deny")
    effective = z3.And(allow, z3.Not(deny),
                       can_send(1, 0, True, False))
    return [effective]


@check("permission_can_be_granted (sanity sat)", z3.sat)
def _():
    allow, deny, approved = z3.Bools("allow deny approved")
    return [allow, z3.Not(deny), approved]


# ---------------------------------------------------------------- invite codes
@check("invite_one_time_used_expired_rejected (negation unsat)", z3.unsat)
def _():
    invite = z3.Int("invite")
    can_accept = invite == 1  # only issued
    return [z3.Or(invite == 0, invite == 2, invite == 3), can_accept]


@check("accept_consumes_invite (negation unsat)", z3.unsat)
def _():
    invite, invite2 = z3.Ints("invite invite2")
    accepted = z3.And(invite == 1, invite2 == 2)  # issued -> used
    return [accepted, invite2 == 1]  # cannot still be issued afterwards


# ------------------------------------------------------------------- schedule
@check("schedule_no_overlap_same_resource (negation unsat)", z3.unsat)
def _():
    s1, d1, s2, d2 = z3.Ints("s1 d1 s2 d2")
    # Scheduler constraint: the two runs are ordered, durations positive.
    ordered = z3.Or(s1 + d1 <= s2, s2 + d2 <= s1)
    overlap = z3.And(s1 < s2 + d2, s2 < s1 + d1)
    return [d1 > 0, d2 > 0, ordered, overlap]


@check("schedule_min_interval_respected (negation unsat)", z3.unsat)
def _():
    last, nxt, interval = z3.Ints("last nxt interval")
    return [interval > 0, nxt >= last + interval, nxt - last < interval]


@check("schedule_feasible_example (sanity sat)", z3.sat)
def _():
    s1, d1, s2, d2 = z3.Ints("s1 d1 s2 d2")
    return [s1 == 0, d1 == 30, s2 == 30, d2 == 30,
            z3.Or(s1 + d1 <= s2, s2 + d2 <= s1)]


@check("rate_window_cap_60 (negation unsat)", z3.unsat)
def _():
    # At most 60 sends per window: count only grows below the cap.
    count, count2 = z3.Ints("count count2")
    step = z3.Or(z3.And(count < 60, count2 == count + 1),
                 z3.And(count >= 60, count2 == count))
    return [0 <= count, count <= 60, step, count2 > 60]  # count<=60 is the invariant


# ------------------------------------------- one-step invariant preservation
def _net_state(prefix):
    invite, conn, rule, sent = z3.Ints(
        f"{prefix}_invite {prefix}_conn {prefix}_rule {prefix}_sent")
    pending, approved, bad = z3.Bools(
        f"{prefix}_pending {prefix}_approved {prefix}_bad")
    return invite, conn, rule, pending, approved, sent, bad


def _net_inv(s):
    invite, conn, rule, pending, approved, sent, bad = s
    return z3.And(
        0 <= invite, invite <= 3, 0 <= conn, conn <= 2,
        0 <= rule, rule <= 2, 0 <= sent, sent <= 2,
        z3.Not(bad),                                    # NoUnapprovedAskSend
        z3.Implies(pending, conn == 1),                 # PendingImpliesConnected
        z3.Implies(approved, pending),                  # ApprovedImpliesPending
        z3.Implies(z3.Or(conn == 1, conn == 2), invite == 2),
        z3.Implies(conn == 2, z3.Not(pending)),         # BlockedHasNoPending
        # Inductive strengthening (not a .cfg invariant): RequestShare
        # requires sent < 2, so a pending share implies sent < 2 in every
        # reachable state.  Without it, one-step preservation fails at
        # sent = 2 with a pending share -- a state TLC proves unreachable.
        z3.Implies(pending, sent < 2))


def _net_next(s, t):
    invite, conn, rule, pending, approved, sent, bad = s
    invite2, conn2, rule2, pending2, approved2, sent2, bad2 = t
    return z3.Or(
        # IssueInvite
        z3.And(conn == 0, z3.Or(invite == 0, invite == 2, invite == 3),
               invite2 == 1, conn2 == conn, rule2 == rule,
               pending2 == pending, approved2 == approved,
               sent2 == sent, bad2 == bad),
        # ExpireInvite
        z3.And(invite == 1, invite2 == 3, conn2 == conn, rule2 == rule,
               pending2 == pending, approved2 == approved,
               sent2 == sent, bad2 == bad),
        # AcceptInvite
        z3.And(invite == 1, conn == 0, invite2 == 2, conn2 == 1,
               rule2 == 0, z3.Not(pending2), z3.Not(approved2),
               sent2 == sent, bad2 == bad),
        # Block
        z3.And(conn == 1, conn2 == 2, z3.Not(pending2),
               z3.Not(approved2), invite2 == invite, rule2 == rule,
               sent2 == sent, bad2 == bad),
        # Unblock
        z3.And(conn == 2, conn2 == 1, invite2 == invite, rule2 == rule,
               pending2 == pending, approved2 == approved,
               sent2 == sent, bad2 == bad),
        # Disconnect
        z3.And(z3.Or(conn == 1, conn == 2), conn2 == 0,
               z3.Not(pending2), z3.Not(approved2), invite2 == invite,
               rule2 == rule, sent2 == sent, bad2 == bad),
        # SetRule (any of the three rules, connected only)
        z3.And(conn == 1, 0 <= rule2, rule2 <= 2, invite2 == invite,
               conn2 == conn, pending2 == pending,
               approved2 == approved, sent2 == sent, bad2 == bad),
        # RequestShare
        z3.And(conn == 1, z3.Not(pending), sent < 2, pending2,
               z3.Not(approved2), invite2 == invite, conn2 == conn,
               rule2 == rule, sent2 == sent, bad2 == bad),
        # ApproveShare
        z3.And(pending, approved2, invite2 == invite, conn2 == conn,
               rule2 == rule, pending2 == pending, sent2 == sent,
               bad2 == bad),
        # RejectShare
        z3.And(pending, z3.Not(pending2), z3.Not(approved2),
               invite2 == invite, conn2 == conn, rule2 == rule,
               sent2 == sent, bad2 == bad),
        # SendShare (ask gate)
        z3.And(pending, conn == 1, z3.Or(rule != 0, approved),
               sent2 == sent + 1, z3.Not(pending2), z3.Not(approved2),
               bad2 == z3.Or(bad, z3.And(rule == 0, z3.Not(approved))),
               invite2 == invite, conn2 == conn, rule2 == rule),
    )


@check("network_share_step_preserves_invariants (negation unsat)", z3.unsat)
def _():
    s, t = _net_state("s"), _net_state("t")
    return [_net_inv(s), _net_next(s, t), z3.Not(_net_inv(t))]


@check("network_share_step_exists (sanity sat)", z3.sat)
def _():
    s, t = _net_state("s"), _net_state("t")
    return [_net_inv(s), _net_next(s, t), _net_inv(t)]


def _turn_state(prefix):
    phase, msgs = z3.Ints(f"{prefix}_phase {prefix}_msgs")
    queued, seen, dup = z3.Bools(
        f"{prefix}_queued {prefix}_seen {prefix}_dup")
    return phase, msgs, queued, seen, dup


def _turn_inv(s):
    phase, msgs, queued, seen, dup = s
    return z3.And(
        0 <= phase, phase <= 2, 0 <= msgs, msgs <= 3,
        z3.Not(dup),                                    # DuplicateNeverGrows
        z3.Implies(phase == 1, msgs >= 1),              # RunningHasMessage
        z3.Implies(phase == 2, msgs >= 1),              # InterruptedHasMessage
        z3.Implies(queued, phase == 1),                 # QueuedImpliesRunning
        z3.Implies(phase == 0, z3.Not(queued)))         # IdleHasNoQueue


def _turn_next(s, t):
    phase, msgs, queued, seen, dup = s
    phase2, msgs2, queued2, seen2, dup2 = t
    return z3.Or(
        # SendNew
        z3.And(z3.Or(phase == 0, phase == 2), msgs < 3, phase2 == 1,
               msgs2 == msgs + 1, seen2, queued2 == queued, dup2 == dup),
        # SendWhileRunning
        z3.And(phase == 1, z3.Not(queued), msgs < 3, queued2,
               msgs2 == msgs + 1, phase2 == phase, seen2 == seen,
               dup2 == dup),
        # SendDuplicate (identity)
        z3.And(seen, phase2 == phase, msgs2 == msgs, queued2 == queued,
               seen2 == seen, dup2 == dup),
        # Complete
        z3.And(phase == 1,
               phase2 == z3.If(queued, 1, 0), z3.Not(queued2),
               seen2 == queued, msgs2 == msgs, dup2 == dup),
        # FailSpawn
        z3.And(phase == 1, phase2 == 2, z3.Not(queued2),
               msgs2 == msgs, seen2 == seen, dup2 == dup),
        # Restart
        z3.And(phase2 == z3.If(phase == 1, 2, phase), z3.Not(queued2),
               msgs2 == msgs, seen2 == seen, dup2 == dup),
        # Resume
        z3.And(phase == 2, phase2 == 1, msgs2 == msgs,
               queued2 == queued, seen2 == seen, dup2 == dup),
    )


@check("turn_lifecycle_step_preserves_invariants (negation unsat)", z3.unsat)
def _():
    s, t = _turn_state("s"), _turn_state("t")
    return [_turn_inv(s), _turn_next(s, t), z3.Not(_turn_inv(t))]


@check("turn_lifecycle_step_exists (sanity sat)", z3.sat)
def _():
    s, t = _turn_state("s"), _turn_state("t")
    return [_turn_inv(s), _turn_next(s, t), _turn_inv(t)]


def main():
    print(f"z3 version: {z3.get_version_string()}")
    failures = 0
    for name, expected, build in CHECKS:
        solver = z3.Solver()
        solver.add(build())
        result = solver.check()
        ok = result == expected
        failures += 0 if ok else 1
        print(f"{'PASS' if ok else 'FAIL'}  {name}: got {result}, "
              f"expected {expected}")
        if not ok and result == z3.sat:
            print(f"  counterexample: {solver.model()}")
    print(f"{len(CHECKS) - failures}/{len(CHECKS)} Z3 checks matched")
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
