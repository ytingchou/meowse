#!/usr/bin/env python3
"""Canary / staged-rollout checklist check (v0.23 layer 6).

Honest scope: Meowse has NO server-side staged rollout (local-first,
single binary, no cloud relay). What exists today:
  - feature flags: config.advancedFeatures (5 keys, default hidden),
    config.localApproval, MEOWSE_DEMO / MEOWSE_BIND env vars;
  - release artifacts in dist/ with SHA256SUMS.txt.
So "canary" here = a local staged-enable checklist for a new binary:
stage 0 self -> stage 1 one trusted machine -> stage 2 small group ->
stage 3 everyone, each gated on the checks below. MEOWSE_CANARY_STAGE
(0..3) is a checklist convention read by THIS script only; the app does
not read it. See docs/canary.zh-TW.md.

Usage: python3 tools/canary_check.py [--strict]
Default: missing dist/ is a warning (fresh clone). --strict: any
missing/mismatched artifact fails. Stdlib only, no network.
"""
import argparse
import hashlib
import os
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
STAGES = {
    0: "self: run new binary on own machine, verify_fast + smoke chat",
    1: "one trusted machine: same checks + one real Pi conversation",
    2: "small group: share binary + SHA256SUMS, collect doctor output",
    3: "everyone: publish release only after stages 0-2 pass",
}


def cargo_version():
    text = (ROOT / "Cargo.toml").read_text(encoding="utf-8")
    m = re.search(r'^version\s*=\s*"([^"]+)"', text, flags=re.M)
    return m.group(1) if m else None


def sha256(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--strict", action="store_true")
    args = ap.parse_args()
    problems, warnings = [], []

    stage_raw = os.environ.get("MEOWSE_CANARY_STAGE", "0")
    try:
        stage = int(stage_raw)
        assert stage in STAGES
    except (ValueError, AssertionError):
        problems.append(f"MEOWSE_CANARY_STAGE={stage_raw!r} not in 0..3")
        stage = 0
    print(f"canary stage {stage}: {STAGES[stage]}")
    print("(stage is a checklist convention; the app does not read it)")

    version = cargo_version()
    print(f"Cargo.toml version: {version}")
    if not version:
        problems.append("cannot parse version from Cargo.toml")

    dist = ROOT / "dist"
    sums_file = dist / "SHA256SUMS.txt"
    if not sums_file.exists():
        (problems if args.strict else warnings).append(
            "dist/SHA256SUMS.txt missing (no local release artifacts)")
    else:
        for line in sums_file.read_text(encoding="utf-8").splitlines():
            parts = line.split()
            if len(parts) != 2:
                continue
            expected, name = parts
            artifact = dist / name
            if not artifact.exists():
                problems.append(f"dist/{name} listed in SHA256SUMS but missing")
            elif sha256(artifact) != expected:
                problems.append(f"dist/{name} sha256 mismatch vs SHA256SUMS.txt")
            else:
                print(f"dist/{name}: sha256 OK ({artifact.stat().st_size} bytes)")
            if version and "source" in name and f"v{version}" not in name:
                warnings.append(
                    f"dist/{name} does not match Cargo.toml version {version} "
                    "(stale dist? rebuild before canary stage >= 1)")

    # Feature-flag surface that staged enable actually uses today.
    # Phase3 store 拆子模組：掃 store.rs + store/*.rs 合併
    store_rs = (ROOT / "src" / "store.rs").read_text(encoding="utf-8") + "".join(
        f.read_text(encoding="utf-8")
        for f in sorted((ROOT / "src" / "store").glob("*.rs")))
    for needle, label in [("advanced_features", "advancedFeatures flags"),
                          ("local_approval", "localApproval flag")]:
        if needle not in store_rs:
            problems.append(f"flag surface missing: {label} ({needle})")
    print("flag surface: advancedFeatures (default hidden) + localApproval present")

    for w in warnings:
        print(f"WARN: {w}")
    if problems:
        print("FAIL")
        for p in problems:
            print(" -", p)
        return 1
    print("OK: canary checklist artifacts consistent"
          + (" (with warnings above)" if warnings else ""))
    return 0


if __name__ == "__main__":
    sys.exit(main())
