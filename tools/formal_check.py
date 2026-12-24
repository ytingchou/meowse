#!/usr/bin/env python3
"""Run every formal-verification layer that is available on this machine.

Layers (see formal/README.md):
  1. Python BFS mirror of the TLA+ specs   -- always runs (stdlib only)
  2. TLC on formal/*.tla                   -- needs Java + tla2tools.jar
  3. Lean proofs in formal/lean/*.lean     -- needs lean (elan)
  4. Z3 constraints in formal/z3/          -- needs z3-solver

A missing tool is reported as SKIP with the install command, never as
a pass.  This script downloads nothing.  Tool locations are searched
on PATH plus the conventional scratch locations used when these layers
were first run; override with MEOWSE_JAVA / TLA2TOOLS_JAR / MEOWSE_LEAN
/ MEOWSE_Z3_PYTHON.

Usage: python3 tools/formal_check.py [--strict]
  --strict   exit 1 if any layer was skipped (for machines that are
             supposed to have all tools installed)
Exit code 0 = every layer that ran passed (and, with --strict, none
was skipped).
"""
import os
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
STRICT = "--strict" in sys.argv[1:]
results = []  # (layer, status) status in PASS/FAIL/SKIP


def run(layer, cmd, **kw):
    print(f"\n== {layer}: {' '.join(str(c) for c in cmd)}")
    proc = subprocess.run(cmd, cwd=ROOT, **kw)
    status = "PASS" if proc.returncode == 0 else "FAIL"
    print(f"== {layer}: {status} (exit {proc.returncode})")
    results.append((layer, status))
    return proc.returncode == 0


def skip(layer, hint):
    print(f"\n== {layer}: SKIP (tool not found; nothing was checked)")
    print(f"   install: {hint}")
    results.append((layer, "SKIP"))


def first_existing(candidates):
    for c in candidates:
        if c and Path(c).exists():
            return str(c)
    return None


def main():
    # 1. BFS mirror -- always available.
    run("bfs-mirror", [sys.executable, "formal/check_models.py"])

    # 2. TLC.
    java = first_existing([os.environ.get("MEOWSE_JAVA"),
                           shutil.which("java"),
                           "/tmp/formal-tools/jre/bin/java"])
    jar = first_existing([os.environ.get("TLA2TOOLS_JAR"),
                          "/tmp/formal-tools/tla2tools.jar",
                          str(ROOT / "formal" / "tla2tools.jar")])
    if java and jar:
        for spec in ("NetworkShare", "TurnLifecycle"):
            run(f"tlc-{spec}",
                [java, "-jar", jar, "-config", f"formal/{spec}.cfg",
                 f"formal/{spec}.tla"])
    else:
        skip("tlc", "install a JRE (Temurin 21) and download tla2tools.jar "
                    "from the TLA+ releases page; see formal/README.md")

    # 3. Lean.
    lean = first_existing([os.environ.get("MEOWSE_LEAN"),
                           shutil.which("lean"),
                           str(Path.home() / ".elan" / "bin" / "lean")])
    lean_files = sorted((ROOT / "formal" / "lean").glob("*.lean"))
    if lean and lean_files:
        for f in lean_files:
            run(f"lean-{f.name}", [lean, str(f.relative_to(ROOT))])
    else:
        skip("lean", "curl the elan installer from the leanprover/elan "
                     "repo and run it with --default-toolchain "
                     "leanprover/lean4:stable; see formal/README.md")

    # 4. Z3 (via a python that can import z3).
    z3_py = (first_existing([os.environ.get("MEOWSE_Z3_PYTHON"),
                             "/tmp/formal-tools/venv/bin/python"])
             or sys.executable)
    probe = subprocess.run([z3_py, "-c", "import z3"],
                           capture_output=True)
    if probe.returncode == 0:
        run("z3", [z3_py, "formal/z3/check_constraints.py"])
    else:
        skip("z3", "python3 -m venv /tmp/formal-tools/venv && "
                   "/tmp/formal-tools/venv/bin/pip install z3-solver")

    print("\n---- summary ----")
    for layer, status in results:
        print(f"{status}  {layer}")
    failed = [layer for layer, s in results if s == "FAIL"]
    skipped = [layer for layer, s in results if s == "SKIP"]
    if failed:
        print(f"FAILED: {', '.join(failed)}")
        return 1
    if STRICT and skipped:
        print(f"STRICT: skipped layers count as failure: "
              f"{', '.join(skipped)}")
        return 1
    if skipped:
        print(f"note: skipped (not passed): {', '.join(skipped)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
