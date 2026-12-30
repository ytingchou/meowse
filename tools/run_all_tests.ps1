# Meowse regression / E2E safety net (v0.23.1). ASCII-only on purpose:
# Windows PowerShell 5.1 reads BOM-less scripts as ANSI.
# Usage:
#   powershell -ExecutionPolicy Bypass -File tools\run_all_tests.ps1
#   powershell -ExecutionPolicy Bypass -File tools\run_all_tests.ps1 -Layer e2e
#   powershell -ExecutionPolicy Bypass -File tools\run_all_tests.ps1 -Layer full
# Refactor workflow: full before, fast while iterating, full before commit.
# See docs/test-coverage-matrix.zh-TW.md.
param([ValidateSet("fast", "e2e", "full")][string]$Layer = "fast")
$ErrorActionPreference = "Stop"
Set-Location (Join-Path $PSScriptRoot "..")

function Step($name, $block) {
    Write-Host "== $name"
    & $block
    if ($LASTEXITCODE -ne 0) { throw "FAILED: $name (exit $LASTEXITCODE)" }
}
function Py {
    if (Get-Command python -ErrorAction SilentlyContinue) { return "python" }
    return "py"
}
$py = Py

if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) {
    throw "cargo not found; cannot run regression tests on this machine"
}

if ($Layer -eq "fast" -or $Layer -eq "full") {
    Step "boundaries" { & $py tools/check_boundaries.py }
    Step "formal models (python BFS mirror)" { & $py formal/check_models.py }
    Step "sim record/replay" { & $py tools/sim_replay.py | Out-Null; Write-Host "sim OK" }
    Step "hermetic inputs" { & $py tools/check_hermetic.py }
    Step "canary checklist" { & $py tools/canary_check.py }
    cargo fmt --version | Out-Null
    if ($LASTEXITCODE -eq 0) {
        Step "cargo fmt --check" { cargo fmt --check }
    } else {
        Write-Host "WARN: rustfmt not installed; fmt skipped locally (CI enforces it)"
    }
    Step "secret_scan + v23_invariants + v245 extension conflict rules + v246 cmd line limit + v247 scroll follow + v248 library preview + v249 preview fetch + v249 pending send resume + v2410 identity live + v2411 space sandbox storage + v2412 network + main chat menu + vault autounlock + v2414 proactive reminders (fast gate)" {
        cargo test --offline --locked --test secret_scan --test v23_invariants --test v245_extension_conflict_rules --test v246_cmd_line_limit --test v247_scroll_follow --test v248_library_preview --test v249_library_preview_fetch --test v249_pending_send_resume --test v2410_identity_live --test v2411_space_sandbox_storage --test v2412_network --test main_chat_menu --test vault_autounlock --test v2414_proactive_reminders
    }
}

if ($Layer -eq "e2e" -or $Layer -eq "full") {
    # Black-box: spawn the real binary (DEMO), drive CLI + HTTP + two
    # instances + UI assets. Behavior assertions only, refactor-proof.
    # Note: encrypted-backup KDF makes one binary test slow in debug.
    Step "E2E black-box (v231_e2e_*)" {
        cargo test --offline --locked --test v231_e2e_binary --test v231_e2e_api --test v231_e2e_network --test v231_e2e_ui
    }
}

if ($Layer -eq "full") {
    cargo clippy --version | Out-Null
    if ($LASTEXITCODE -eq 0) {
        Step "clippy -D warnings" {
            cargo clippy --all-targets --offline --locked -- -D warnings
        }
    } else {
        Write-Host "WARN: clippy not installed; clippy skipped locally (CI enforces it)"
    }
    Step "cargo test (full suite)" { cargo test --offline --locked }
}

Write-Host "run_all_tests [$Layer]: ALL OK"
