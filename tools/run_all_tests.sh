#!/bin/sh
# Meowse regression / E2E safety net (v0.23.1). No network, no release.
# Usage:
#   sh tools/run_all_tests.sh            # fast: python gates + secret/invariants
#   sh tools/run_all_tests.sh fast       # same as above (quick loop)
#   sh tools/run_all_tests.sh e2e        # black-box E2E vs real binary only
#   sh tools/run_all_tests.sh full       # everything: gates + clippy + all tests
# Refactor workflow: run `full` before the refactor (baseline green),
# then `fast` while iterating, then `full` again before commit.
# See docs/test-coverage-matrix.zh-TW.md for what each layer covers.
set -eu
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
LAYER="${1:-fast}"

step() { echo "== $1"; }

case "$LAYER" in
  fast|e2e|full) ;;
  *)
    echo "usage: sh tools/run_all_tests.sh [fast|e2e|full]" >&2
    exit 2
    ;;
esac

if ! command -v cargo >/dev/null 2>&1; then
  echo "ERROR: cargo not found; cannot run regression tests on this machine" >&2
  exit 1
fi

if [ "$LAYER" = "fast" ] || [ "$LAYER" = "full" ]; then
  step "boundaries"
  python3 tools/check_boundaries.py
  step "formal models (python BFS mirror)"
  python3 formal/check_models.py
  step "sim record/replay"
  python3 tools/sim_replay.py >/dev/null && echo "sim OK"
  step "hermetic inputs"
  python3 tools/check_hermetic.py
  step "canary checklist"
  python3 tools/canary_check.py
  if cargo fmt --version >/dev/null 2>&1; then
    step "cargo fmt --check"
    cargo fmt --check
  else
    echo "WARN: rustfmt not installed; fmt check skipped locally (CI enforces it)"
  fi
  step "secret_scan + v23_invariants + v245 extension conflict rules + v246 cmd line limit + v247 scroll follow + v248 library preview + v249 preview fetch + v249 pending send resume + v2410 identity live + v2411 space sandbox storage + v2412 network + main chat menu + vault autounlock + v2414 proactive reminders (fast gate)"
  cargo test --offline --locked --test secret_scan --test v23_invariants --test v245_extension_conflict_rules --test v246_cmd_line_limit --test v247_scroll_follow --test v248_library_preview --test v249_library_preview_fetch --test v249_pending_send_resume --test v2410_identity_live --test v2411_space_sandbox_storage --test v2412_network --test main_chat_menu --test vault_autounlock --test v2414_proactive_reminders
fi

if [ "$LAYER" = "e2e" ] || [ "$LAYER" = "full" ]; then
  # Black-box: spawn the real binary (DEMO), drive CLI + HTTP + two
  # instances + UI assets. Behavior assertions only, refactor-proof.
  # Note: encrypted-backup KDF makes one binary test slow (~40s debug).
  step "E2E black-box (v231_e2e_*)"
  cargo test --offline --locked \
    --test v231_e2e_binary \
    --test v231_e2e_api \
    --test v231_e2e_network \
    --test v231_e2e_ui
fi

if [ "$LAYER" = "full" ]; then
  if cargo clippy --version >/dev/null 2>&1; then
    step "clippy -D warnings"
    cargo clippy --all-targets --offline --locked -- -D warnings
  else
    echo "WARN: clippy not installed; clippy skipped locally (CI enforces it)"
  fi
  step "cargo test (full suite)"
  cargo test --offline --locked
fi

echo "run_all_tests [$LAYER]: ALL OK"
