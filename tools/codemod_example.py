#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""Meowse AST/regex codemod 範例 + 禁用 pattern 檢查（v0.23 層2）。

誠實範圍：本機只有 Python 標準函式庫、無 TS/JS AST parser（不新增外部
依賴是硬約束），所以這支是「regex codemod」而非真 AST：只做兩種
形狀明確、可冪等重跑的機械改寫，複雜語意改寫仍需人工或真 AST 工具。

改寫規則（--apply 才寫檔；預設 --check 只擋不改）：
T1 assets 主 UI（shell/*.html、js/*.js）：裸 alert( / window.alert( -> toast(
   （assets 已有 toast()，原生 alert 會凍結 UI 且樣式不一致；
    物件方法如 installPrompt.prompt() 不在此限）
T2 extensions/*.ts：console.log( -> console.debug(
   （extension 的 stdout 可能污染 Pi 協定通道；debug 至少可被過濾。
    含敏感字眼的行不自動改，--check 直接擋下人工處理）

檢查規則（--check，違規 exit 1）：
C1 assets：alert( / 裸 prompt( / eval(；confirm( 禁主 UI（shell/js/css，space-templates 豁免）
   （space-templates 無 modal 基礎設施，confirm 為既有 UI，明文豁免）
C2 extensions：console.* 行含敏感字眼（token/secret/password/...）

用法：
    python3 tools/codemod_example.py --check      # 擋禁用 pattern（CI 用）
    python3 tools/codemod_example.py --dry-run    # 印 codemod 會改什麼（不寫檔）
    python3 tools/codemod_example.py --apply      # 實際改寫（冪等，可重跑）
    python3 tools/codemod_example.py --self-test  # fixture 證明改寫+檢查有效
"""
import difflib
import re
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SENSITIVE = ("token", "secret", "password", "passwd", "api_key",
             "apikey", "authorization", "credential")

ALERT_RE = re.compile(r"(?<![\w.])(?:window\.)?alert\s*\(")
CONSOLE_LOG_RE = re.compile(r"\bconsole\.log\s*\(")
BANNED_ASSET_RE = re.compile(r"(?<![\w.])(alert|prompt)\(\s*[\"\'`]|(?<![\w.])eval\s*\(")
BANNED_INDEX_RE = re.compile(r"(?<![\w.])confirm\(\s*[\"\'`]")
CONSOLE_ANY_RE = re.compile(r"\bconsole\.(log|info|warn|error|debug)\s*\(")


def transform(path, text):
    """回傳 (新文字, 改寫次數)。冪等：改完再跑次數為 0。"""
    if path.suffix in (".html", ".js"):
        new, n = ALERT_RE.subn("toast(", text)
        return new, n
    if path.suffix == ".ts":
        out, n = [], 0
        for line in text.splitlines(keepends=True):
            if any(w in line.lower() for w in SENSITIVE):
                out.append(line)  # 敏感行不自動改，交 --check 擋
                continue
            new, k = CONSOLE_LOG_RE.subn("console.debug(", line)
            out.append(new)
            n += k
        return "".join(out), n
    return text, 0


def targets(root):
    files = sorted(p for p in (root / "assets").rglob("*")
                   if p.suffix in (".html", ".js", ".css")) if (root / "assets").is_dir() else []
    files += sorted((root / "extensions").glob("*.ts")) if (root / "extensions").is_dir() else []
    return files


def check(root):
    problems = []
    for f in targets(root):
        rel = f.relative_to(root)
        for i, line in enumerate(f.read_text(encoding="utf-8", errors="replace").splitlines(), 1):
            if f.suffix in (".html", ".js", ".css") and (BANNED_ASSET_RE.search(line) or
                    ("space-templates" not in f.parts
                     and BANNED_INDEX_RE.search(line))):
                problems.append(f"C1 {rel}:{i}: 禁用 alert/prompt/eval/confirm（space-templates 豁免 confirm；alert 跑 --apply 改 toast）")
            if f.suffix == ".ts" and CONSOLE_ANY_RE.search(line) and \
                    any(w in line.lower() for w in SENSITIVE):
                problems.append(f"C2 {rel}:{i}: console 輸出含敏感字眼，人工移除")
    return problems


def run_codemod(root, apply):
    total = 0
    for f in targets(root):
        text = f.read_text(encoding="utf-8", errors="replace")
        new, n = transform(f, text)
        if n == 0:
            continue
        total += n
        rel = f.relative_to(root)
        if apply:
            f.write_text(new, encoding="utf-8")
            print(f"  {rel}: {n} 處已改寫")
        else:
            print(f"  {rel}: {n} 處待改寫（dry-run）")
            for d in difflib.unified_diff(text.splitlines(), new.splitlines(),
                                          lineterm="", n=0):
                if d.startswith(("+", "-")) and not d.startswith(("+++", "---")):
                    print("    " + d[:160])
    print(f"codemod {'apply' if apply else 'dry-run'}：共 {total} 處"
          + ("" if total else "（現況已乾淨，冪等重跑為 0）"))
    return 0


def self_test():
    with tempfile.TemporaryDirectory() as td:
        root = Path(td)
        (root / "assets" / "js").mkdir(parents=True); (root / "extensions").mkdir()
        (root / "assets" / "js" / "01-x.js").write_text(
            "<script>alert('hi'); window.alert('yo'); p.prompt();</script>\n", encoding="utf-8")
        (root / "extensions" / "x.ts").write_text(
            "console.log('start');\nconsole.log('the token is', t);\n", encoding="utf-8")
        probs = check(root)
        assert any(p.startswith("C1") for p in probs), probs
        assert any(p.startswith("C2") for p in probs), probs
        run_codemod(root, apply=True)
        html = (root / "assets" / "js" / "01-x.js").read_text(encoding="utf-8")
        assert html.count("toast(") == 2 and "p.prompt()" in html, html
        ts = (root / "extensions" / "x.ts").read_text(encoding="utf-8")
        assert "console.debug('start')" in ts, ts
        assert "console.log('the token is'" in ts, "敏感行不得自動改"
        # 冪等：再跑一次 0 改寫；C1 消失、C2 仍擋（人工處理）
        _, n = transform(root / "assets" / "js" / "01-x.js", html)
        assert n == 0
        probs2 = check(root)
        assert not any(p.startswith("C1") for p in probs2), probs2
        assert any(p.startswith("C2") for p in probs2), probs2
        print("self-test PASS：T1/T2 改寫、冪等、C1/C2 檢查全數成立")
    return 0


def main(argv):
    if "--self-test" in argv:
        return self_test()
    if "--apply" in argv:
        return run_codemod(ROOT, apply=True)
    if "--dry-run" in argv:
        return run_codemod(ROOT, apply=False)
    problems = check(ROOT)  # 預設 --check
    if problems:
        print(f"codemod check FAIL（{len(problems)} 筆）：")
        for p in problems:
            print("  " + p)
        return 1
    print("codemod check PASS：assets 無 alert/prompt/eval/confirm（space-templates 豁免 confirm），extensions 無敏感 console 輸出")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
