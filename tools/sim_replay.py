#!/usr/bin/env python3
"""Deterministic simulation + record & replay (v0.23 layer 5b).

Simulates an abstract event stream over the same state machines as
formal/ (turn lifecycle + network share-ask + schedule runs) driven by a
fixed-seed LCG -- no wall clock, no randomness source, no network, stdlib
only. Every event is recorded as one JSONL line; replay re-applies the
recorded events from the initial state and must reproduce the exact same
final state digest. A tampered recording must be detected.

This proves determinism of the *model*, not of the Rust binary; the Rust
side is covered by tests/. Use it to reproduce a reported event sequence:
record once, replay anywhere, compare digests.

Usage:
  python3 tools/sim_replay.py                 # record+replay self-check
  python3 tools/sim_replay.py --seed 42 --events 500 --out /tmp/sim.jsonl
  python3 tools/sim_replay.py --replay /tmp/sim.jsonl
"""
import argparse
import hashlib
import json
import sys
import tempfile
from pathlib import Path

DEFAULT_SEED = 20261224
# Weighted by repetition: happy-path events are more frequent so the
# share/turn flows complete often; rare paths still occur.
EVENTS = [
    "send_new", "send_new", "send_new", "send_dup", "complete", "complete",
    "complete", "fail_spawn", "restart", "resume",
    "issue_invite", "issue_invite", "accept_invite", "accept_invite",
    "expire_invite", "request_share", "request_share", "approve_share",
    "approve_share", "reject_share", "send_share", "send_share", "block",
    "unblock", "disconnect", "set_rule_ask", "set_rule_coord",
    "schedule_run", "schedule_miss",
]


class Lcg:
    """Numerical Recipes LCG; identical on every platform/Python version."""

    def __init__(self, seed):
        self.state = seed & 0xFFFFFFFF

    def next(self, bound):
        self.state = (1664525 * self.state + 1013904223) & 0xFFFFFFFF
        return self.state % bound


def initial_state():
    return {
        "turn": "idle", "msgs": 0, "queued": False, "seen_client": False,
        "invite": "none", "conn": "none", "rule": "ask",
        "pending": False, "approved": False, "sent": 0, "bad_send": False,
        "sched_runs": 0, "sched_missed": 0, "rejected": 0,
    }


def apply_event(st, event):
    """Pure transition; illegal events are counted as rejected, never crash.
    Mirrors formal/NetworkShare.tla + formal/TurnLifecycle.tla guards."""
    s = dict(st)
    ok = True
    if event == "send_new" and s["turn"] in ("idle", "interrupted"):
        s["turn"], s["msgs"], s["seen_client"] = "running", s["msgs"] + 1, True
    elif event == "send_dup" and s["seen_client"]:
        pass  # idempotent: no new message
    elif event == "complete" and s["turn"] == "running":
        s["turn"] = "running" if s["queued"] else "idle"
        s["seen_client"], s["queued"] = s["queued"], False
    elif event == "fail_spawn" and s["turn"] == "running":
        s["turn"], s["queued"] = "interrupted", False
    elif event == "restart":
        if s["turn"] == "running":
            s["turn"] = "interrupted"
        s["queued"] = False
    elif event == "resume" and s["turn"] == "interrupted":
        s["turn"] = "running"
    elif event == "issue_invite" and s["conn"] == "none" and s["invite"] != "issued":
        s["invite"] = "issued"
    elif event == "accept_invite" and s["invite"] == "issued" and s["conn"] == "none":
        s["invite"], s["conn"], s["rule"] = "used", "connected", "ask"
        s["pending"] = s["approved"] = False
    elif event == "expire_invite" and s["invite"] == "issued":
        s["invite"] = "expired"
    elif event == "request_share" and s["conn"] == "connected" and not s["pending"]:
        s["pending"], s["approved"] = True, False
    elif event == "approve_share" and s["pending"]:
        s["approved"] = True
    elif event == "reject_share" and s["pending"]:
        s["pending"] = s["approved"] = False
    elif (event == "send_share" and s["pending"] and s["conn"] == "connected"
          and (s["rule"] != "ask" or s["approved"])):
        if s["rule"] == "ask" and not s["approved"]:
            s["bad_send"] = True  # unreachable if the guard above holds
        s["sent"] += 1
        s["pending"] = s["approved"] = False
    elif event == "block" and s["conn"] == "connected":
        s["conn"] = "blocked"
        s["pending"] = s["approved"] = False
    elif event == "unblock" and s["conn"] == "blocked":
        s["conn"] = "connected"
    elif event == "disconnect" and s["conn"] in ("connected", "blocked"):
        s["conn"] = "none"
        s["pending"] = s["approved"] = False
    elif event == "set_rule_ask" and s["conn"] == "connected":
        s["rule"] = "ask"
    elif event == "set_rule_coord" and s["conn"] == "connected":
        s["rule"] = "coordination"
    elif event == "schedule_run":
        s["sched_runs"] += 1
    elif event == "schedule_miss":
        s["sched_missed"] += 1
    else:
        ok = False
        s["rejected"] += 1
    return s, ok


def digest(state):
    blob = json.dumps(state, sort_keys=True, separators=(",", ":")).encode()
    return hashlib.sha256(blob).hexdigest()


def check_invariants(st):
    assert st["bad_send"] is False, "ask share sent without approval"
    assert not st["pending"] or st["conn"] == "connected"
    assert not st["approved"] or st["pending"]
    assert st["turn"] != "running" or st["msgs"] >= 1
    assert st["turn"] != "interrupted" or st["msgs"] >= 1


def record(seed, n_events, out_path):
    rng = Lcg(seed)
    st = initial_state()
    lines = [json.dumps({"kind": "header", "seed": seed, "events": n_events,
                         "initial_digest": digest(st)}, sort_keys=True)]
    for i in range(n_events):
        event = EVENTS[rng.next(len(EVENTS))]
        st, ok = apply_event(st, event)
        check_invariants(st)
        lines.append(json.dumps({"kind": "event", "i": i, "event": event,
                                 "applied": ok, "digest": digest(st)},
                                sort_keys=True))
    lines.append(json.dumps({"kind": "final", "state": st, "digest": digest(st)},
                            sort_keys=True))
    Path(out_path).write_text("\n".join(lines) + "\n", encoding="utf-8")
    return st


def replay(path):
    rows = [json.loads(line) for line in
            Path(path).read_text(encoding="utf-8").splitlines() if line.strip()]
    header, final = rows[0], rows[-1]
    assert header["kind"] == "header" and final["kind"] == "final", "bad recording"
    st = initial_state()
    assert digest(st) == header["initial_digest"], "initial digest mismatch"
    for row in rows[1:-1]:
        st, ok = apply_event(st, row["event"])
        check_invariants(st)
        assert ok == row["applied"], f"applied mismatch at {row['i']}"
        assert digest(st) == row["digest"], f"digest mismatch at event {row['i']}"
    assert st == final["state"] and digest(st) == final["digest"], "final mismatch"
    return st


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--seed", type=int, default=DEFAULT_SEED)
    ap.add_argument("--events", type=int, default=1000)
    ap.add_argument("--out", default=None, help="JSONL recording path")
    ap.add_argument("--replay", default=None, help="replay an existing JSONL")
    args = ap.parse_args()

    if args.replay:
        st = replay(args.replay)
        print(f"replay OK: {args.replay} final digest {digest(st)[:16]}... "
              f"sent={st['sent']} msgs={st['msgs']} rejected={st['rejected']}")
        return 0

    out = args.out or str(Path(tempfile.mkdtemp(prefix="meowse-sim-")) / "sim.jsonl")
    recorded = record(args.seed, args.events, out)
    replayed = replay(out)
    assert recorded == replayed, "record/replay divergence"
    # Determinism: same seed again must produce byte-identical recording.
    out2 = out + ".again"
    record(args.seed, args.events, out2)
    assert Path(out).read_bytes() == Path(out2).read_bytes(), "non-deterministic"
    # Tamper evidence: flipping one recorded event must break replay.
    rows = Path(out).read_text(encoding="utf-8").splitlines()
    mid = json.loads(rows[len(rows) // 2])
    mid["event"] = "schedule_run" if mid["event"] != "schedule_run" else "schedule_miss"
    rows[len(rows) // 2] = json.dumps(mid, sort_keys=True)
    tampered = out + ".tampered"
    Path(tampered).write_text("\n".join(rows) + "\n", encoding="utf-8")
    try:
        replay(tampered)
    except AssertionError:
        pass
    else:
        print("FAIL: tampered recording replayed cleanly")
        return 1
    print(f"sim OK: seed={args.seed} events={args.events} recording={out}")
    print(f"final digest {digest(recorded)}")
    print(f"state: sent={recorded['sent']} msgs={recorded['msgs']} "
          f"sched_runs={recorded['sched_runs']} missed={recorded['sched_missed']} "
          f"rejected={recorded['rejected']} bad_send={recorded['bad_send']}")
    print("replay matches, re-record byte-identical, tamper detected")
    return 0


if __name__ == "__main__":
    sys.exit(main())
