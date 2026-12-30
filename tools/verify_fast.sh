#!/bin/sh
# Fast local feedback loop (v0.23 layer 7). No network, no release.
# Usage: sh tools/verify_fast.sh [--full]
#   default: python gates + fmt check + targeted tests (secret_scan,
#            v23_invariants). --full adds clippy + whole test suite.
set -eu
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"

step() { echo "== $1"; }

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

if command -v cargo >/dev/null 2>&1; then
  if cargo fmt --version >/dev/null 2>&1; then
    step "cargo fmt --check"
    cargo fmt --check
  else
    echo "WARN: rustfmt component not installed; fmt check skipped locally (CI enforces it)"
  fi
  step "secret_scan + v23_invariants + v245 extension conflict rules + v246 cmd line limit + v247 scroll follow + v248 library preview + v249 preview fetch + v249 pending send resume + v2410 identity live + v2411 space sandbox storage + v2412 network + main chat menu + vault autounlock + v2414 proactive reminders"
  cargo test --offline --locked --test secret_scan --test v23_invariants --test v245_extension_conflict_rules --test v246_cmd_line_limit --test v247_scroll_follow --test v248_library_preview --test v249_library_preview_fetch --test v249_pending_send_resume --test v2410_identity_live --test v2411_space_sandbox_storage --test v2412_network --test main_chat_menu --test vault_autounlock --test v2414_proactive_reminders
  if [ "${1:-}" = "--full" ]; then
    if cargo clippy --version >/dev/null 2>&1; then
      step "clippy -D warnings"
      cargo clippy --all-targets --offline --locked -- -D warnings
    else
      echo "WARN: clippy component not installed; clippy skipped locally (CI enforces it)"
    fi
    step "cargo test (full)"
    cargo test --offline --locked
  fi
else
  echo "WARN: cargo not found; rust checks skipped on this machine"
fi
echo "verify_fast: ALL OK"
