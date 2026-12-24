#!/usr/bin/env python3
"""Hermetic build check (v0.23 layer 7).

Verifies the build inputs are locked and reproducible offline:
  - Cargo.lock exists and pins every dependency with a checksum;
  - Cargo.toml declares only the allowlisted direct dependencies
    (serde, serde_json -- adding one is a deliberate, reviewed change);
  - no git/path dependencies (nothing fetched from a moving source);
  - `cargo metadata --offline --locked --no-deps` succeeds when cargo
    is available (proves the lockfile resolves without network).
The offline build command itself is:
  cargo build --release --offline --locked
(company registry only caches serde/serde_json; see src/store.rs note.)
Stdlib only. Exit 0 = hermetic inputs OK.
"""
import re
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
ALLOWED_DIRECT = {"serde", "serde_json"}


def main():
    problems = []
    lock = ROOT / "Cargo.lock"
    toml = (ROOT / "Cargo.toml").read_text(encoding="utf-8")

    if not lock.exists():
        problems.append("Cargo.lock missing: dependencies are not locked")
        lock_text = ""
    else:
        lock_text = lock.read_text(encoding="utf-8")
    packages = re.findall(r"\[\[package\]\]\s*\nname = \"([^\"]+)\"\s*\nversion = \"([^\"]+)\"",
                          lock_text)
    print(f"Cargo.lock packages: {len(packages)} "
          f"({', '.join(f'{n} {v}' for n, v in packages)})")
    # Every registry package must carry a checksum (the root package has none).
    blocks = lock_text.split("[[package]]")[1:]
    for block in blocks:
        name = re.search(r'name = "([^"]+)"', block).group(1)
        if "source =" in block and "checksum =" not in block:
            problems.append(f"Cargo.lock package {name} has source but no checksum")
        if "git+" in block:
            problems.append(f"Cargo.lock package {name} comes from git (not hermetic)")

    deps_section = re.search(r"\[dependencies\](.*?)(?:\n\[|\Z)", toml, flags=re.S)
    direct = set()
    if deps_section:
        for line in deps_section.group(1).splitlines():
            m = re.match(r"\s*([A-Za-z0-9_-]+)\s*=", line)
            if m:
                direct.add(m.group(1))
    print(f"direct dependencies: {sorted(direct)}")
    extra = direct - ALLOWED_DIRECT
    if extra:
        problems.append(f"new direct dependencies {sorted(extra)} not in allowlist "
                        f"{sorted(ALLOWED_DIRECT)}: review + update this check deliberately")
    if re.search(r"^\s*(git|path)\s*=", toml, flags=re.M):
        problems.append("Cargo.toml has a git/path dependency (not hermetic)")

    cargo = shutil.which("cargo") or str(Path.home() / ".cargo" / "bin" / "cargo")
    if Path(cargo).exists():
        proc = subprocess.run(
            [cargo, "metadata", "--offline", "--locked", "--no-deps",
             "--format-version", "1"],
            cwd=ROOT, capture_output=True, text=True, timeout=120)
        if proc.returncode != 0:
            problems.append("cargo metadata --offline --locked failed: "
                            + proc.stderr.strip()[:400])
        else:
            print("cargo metadata --offline --locked --no-deps: OK")
    else:
        print("WARN: cargo not found; lockfile checks only "
              "(offline resolution unverified on this machine)")

    print("offline build command: cargo build --release --offline --locked")
    if problems:
        print("FAIL")
        for p in problems:
            print(" -", p)
        return 1
    print("OK: hermetic build inputs locked")
    return 0


if __name__ == "__main__":
    sys.exit(main())
