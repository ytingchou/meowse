#!/usr/bin/env python3
"""v0.23 層3 mutation 抽查：對一小段邏輯做變異，跑對應 v23 測試，
證明測試抓得到（或誠實記錄漏掉）。

安全規則：
- 變異前記錄原檔 hash；還原前確認檔案仍是變異後內容，
  若期間被其他工作改動則中止還原並大聲報錯，絕不覆蓋他人改動。
- finally 一律嘗試還原；結束後跑一次 baseline 確認工作樹回到綠燈。
- 不 commit、不 push、不觸發 CI。用法：python3 tools/mutation_spotcheck.py

首輪實跑（2026-12-24）：3 caught / 1 survived——「移除大小寫正規化」
漏掉，因 p3 未測大寫單位。已補 p3 大寫/空白案例，重跑應 4 caught。
"""
import hashlib
import os
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

# (名稱, 檔案, 原字串, 變異字串, 測試檔, 測試名)
MUTANTS = [
    (
        "interval 分鐘換算 60000->59000",
        "src/util.rs",
        "(x, 60_000i64)",
        "(x, 59_000i64)",
        "v23_property",
        "p3_interval_and_schedule",
    ),
    (
        "parse_range 上界 total-1 -> total（off-by-one）",
        "src/http.rs",
        "Some((start, end.min(total - 1)))",
        "Some((start, end.min(total)))",
        "v23_property",
        "p5_parse_range_bounds",
    ),
    (
        "cron_next 步進 1 分鐘 -> 2 分鐘（跳過命中分鐘）",
        "src/util.rs",
        "        t += 60_000;",
        "        t += 120_000;",
        "v23_differential",
        "d4_cron_next_vs_brute_force",
    ),
    (
        "interval_ms 移除大小寫正規化（大寫單位應仍可用）",
        "src/util.rs",
        "    let s = expr.trim().to_lowercase();",
        "    let s = expr.trim().to_string();",
        "v23_property",
        "p3_interval_and_schedule",
    ),
]


def cargo() -> str:
    found = shutil.which("cargo")
    if found:
        return found
    candidate = Path.home() / ".cargo" / "bin" / "cargo"
    if candidate.exists():
        return str(candidate)
    sys.exit("找不到 cargo（PATH 與 ~/.cargo/bin 都沒有）")


def run_test(test_file: str, test_name: str) -> bool:
    """回傳 True=通過。"""
    proc = subprocess.run(
        [cargo(), "test", "--test", test_file, test_name, "--", "--exact"],
        cwd=ROOT,
        capture_output=True,
        text=True,
        timeout=900,
    )
    return proc.returncode == 0


def sha(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()[:12]


def main() -> int:
    results = []
    for name, rel, old, new, test_file, test_name in MUTANTS:
        path = ROOT / rel
        original = path.read_bytes()
        text = original.decode("utf-8")
        if text.count(old) != 1:
            print(f"[SKIP] {name}: 原字串在 {rel} 出現 {text.count(old)} 次（需恰 1）")
            results.append((name, "skipped"))
            continue
        mutated = text.replace(old, new).encode("utf-8")
        print(f"[MUT ] {name}  ({rel} {sha(original)} -> {sha(mutated)})")
        try:
            path.write_bytes(mutated)
            passed = run_test(test_file, test_name)
        finally:
            current = path.read_bytes()
            if current == mutated:
                path.write_bytes(original)
                assert path.read_bytes() == original, f"{rel} 還原失敗"
            elif current != original:
                print(f"[FATAL] {rel} 在變異期間被外部改動，未還原以免覆蓋，請人工檢查")
                return 2
        verdict = "SURVIVED（漏掉）" if passed else "CAUGHT（抓到）"
        print(f"       -> {test_file}::{test_name} {'通過' if passed else '失敗'} = {verdict}")
        results.append((name, "survived" if passed else "caught"))

    print("[BASE] 還原後 baseline：v23_property p3 應通過")
    if not run_test("v23_property", "p3_interval_and_schedule"):
        print("[FATAL] baseline 未通過，工作樹可能未還原乾淨")
        return 2
    caught = sum(1 for _, v in results if v == "caught")
    survived = sum(1 for _, v in results if v == "survived")
    skipped = sum(1 for _, v in results if v == "skipped")
    print(f"結果：{caught} caught / {survived} survived / {skipped} skipped（共 {len(results)}）")
    for name, verdict in results:
        print(f"  - {verdict}: {name}")
    # survived 不是腳本失敗，是覆蓋缺口證據；以 0 結束並在輸出明示
    return 0


if __name__ == "__main__":
    os.chdir(ROOT)
    sys.exit(main())
