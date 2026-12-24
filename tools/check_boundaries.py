#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""Meowse 模組邊界 / 依賴規則檢查（v0.23 層1+2）。

用法：
    python3 tools/check_boundaries.py            # 檢查 repo，違規 exit 1
    python3 tools/check_boundaries.py --self-test # 用暫存 fixture 證明抓得到違規
    python3 tools/check_boundaries.py --inventory # 只印模組形狀盤點

規則（寫死在本檔，改規則 = 改這裡並在 PR 說明理由）：
R1 模組邊界：src/**/*.rs 的 crate::<mod> 引用只能走 ALLOWED_EDGES 白名單
   （2026-12-24 v0.22.4 實測圖；v0.23.1 app.rs 拆成 src/app/*.rs 領域
   子模組，子模組共用 app 的邊、另可引用 app 本身，逐一登記在下）。
   新增邊 = 先在這裡登記並說明，避免巨型耦合繼續擴散、避免循環依賴
   悄悄長出來。已知例外：util -> v11（random_hex 強亂數，葉子模組唯一破例）。
R2 外部依賴：src 的 use 根只能是 std / serde / serde_json / crate / meowse /
   super / self（含 pub use / pub(crate) use）。
   新外部 crate 要先過 Cargo.toml 審查（單一執行檔、免安裝約束）。
R3 extensions/*.ts：process.env 只准讀 MEOWSE_* 白名單（API 位址與
   執行期注入值）；不得 console.* 印出含敏感字眼的內容；
   不得出現密鑰形狀字面量（前綴型 token / 私鑰區塊 / 長 Bearer 值，
   模式以片段組裝，本檔自身不含形狀字面量）。
R4 assets/：不得 alert( / 裸 prompt( / eval(（UI 一律走自家 modal/toast；
   installPrompt.prompt() 物件方法、字串裡的 "system prompt (" 不在此限，
   故要求括號後接引號）。confirm( 只禁 assets/index.html（有 modal 可用）；
   space-templates 是獨立示範空間、無 modal 基礎設施，confirm 為其既有
   UI（2026-12-24 實測 11 處），明文豁免、新範本沿用前先想清楚。
   不得出現密鑰形狀字面量。
R5 src/**/*.rs：不得 dbg! / todo! / unimplemented!（與 clippy.toml deny 一致，
   clippy 未安裝的環境也能靠本腳本擋）。
"""
import re
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

# R1：實測模組圖（模組 -> 允許引用的 crate 內模組）
# app 子模組（src/app/*.rs，v0.23.1 拆分）共用 app 的邊 + app 本身；
# 新增子模組必須在此逐一登記，否則 R1 擋下。
_APP_EDGES = {"browser", "desktop", "http", "mcp", "pi", "store", "util",
              "v09", "v10", "v11", "v12", "v13", "v14", "v162", "v20"}
ALLOWED_EDGES = {
    "app": set(_APP_EDGES),
    "app/agent_tools": _APP_EDGES | {"app"},
    "app/api": _APP_EDGES | {"app"},
    "app/approvals": _APP_EDGES | {"app"},
    "app/backup": _APP_EDGES | {"app"},
    "app/chat": _APP_EDGES | {"app"},
    "app/integrations": _APP_EDGES | {"app"},
    "app/memory": _APP_EDGES | {"app"},
    "app/network": _APP_EDGES | {"app"},
    "app/schedule": _APP_EDGES | {"app"},
    "app/settings": _APP_EDGES | {"app"},
    "app/space": _APP_EDGES | {"app"},
    "app/status": _APP_EDGES | {"app"},
    "app/web": _APP_EDGES | {"app"},
    "browser": {"util", "v15"},
    "desktop": {"store", "util"},
    "http": {"util", "v11"},
    "lib": set(),
    "main": {"app", "browser", "desktop", "http", "mcp", "pi", "store",
             "util", "v10", "v11", "v12", "v13", "v14", "v15", "v162"},
    "mcp": {"util", "v12", "v15"},
    "pi": {"util", "v15"},
    "store": {"util", "v09", "v11"},
    "util": {"v11"},  # 已知例外：random_hex 強亂數
    "v09": set(),
    "v10": {"mcp", "util", "v09"},
    "v11": {"browser", "mcp", "util", "v09"},
    "v12": {"browser", "mcp", "util", "v11"},
    "v13": {"browser", "util"},
    "v14": {"desktop", "util", "v15"},
    "v15": set(),
    "v162": {"util"},
    "v20": set(),
}
# R2
ALLOWED_USE_ROOTS = {"std", "serde", "serde_json", "crate", "meowse", "super", "self"}
# R3
ALLOWED_ENV = {"MEOWSE_API", "MEOWSE_BACKGROUND", "MEOWSE_CHAT_ID",
               "MEOWSE_LOCAL_APPROVAL", "MEOWSE_TOKEN"}
SENSITIVE_WORDS = ("token", "secret", "password", "passwd", "api_key",
                   "apikey", "authorization", "credential")


def _join(*parts):
    return "".join(parts)


def secret_shape_hit(line):
    """R3/R4 共用：密鑰形狀（前綴在執行期組裝，避免本檔含形狀字面量）。"""
    prefixes = [_join("s", "k", "-"), _join("g", "h", "p", "_"),
                _join("g", "h", "o", "_"), _join("git", "hub", "_", "pat", "_"),
                _join("x", "o", "x", "b", "-"), _join("A", "I", "z", "a"),
                _join("g", "l", "pat", "-"), _join("A", "K", "I", "A")]
    for pre in prefixes:
        for m in re.finditer(re.escape(pre) + r"[A-Za-z0-9_\-]{12,}", line):
            if m.start() == 0 or not (line[m.start() - 1].isalnum() or line[m.start() - 1] == "_"):
                return True
    if "BEGIN" in line and _join("PRIV", "ATE", " KEY") in line:
        return True
    if re.search(_join("Bear", "er") + r"\s+[A-Za-z0-9._\-]{20,}", line):
        return True
    return False


def check(root):
    problems = []
    src = root / "src"
    for f in sorted(src.rglob("*.rs")):
        mod = f.relative_to(src).with_suffix("").as_posix()
        text = f.read_text(encoding="utf-8", errors="replace")
        if mod not in ALLOWED_EDGES:
            problems.append(f"R1 {mod}.rs: 新模組未登記 ALLOWED_EDGES（先登記邊界再進版）")
            continue
        refs = set(re.findall(r"\bcrate::([a-z0-9_]+)", text))
        refs |= set(re.findall(r"\bmeowse::([a-z0-9_]+)", text))
        refs.discard(mod)
        for ref in sorted(refs - ALLOWED_EDGES[mod]):
            problems.append(f"R1 {mod}.rs: 未登記的模組邊 {mod} -> {ref}")
        for m in re.finditer(r"^(?:pub(?:\([^)]*\))?\s+)?use\s+([a-z_][a-z0-9_]*)", text, re.M):
            if m.group(1) not in ALLOWED_USE_ROOTS:
                problems.append(f"R2 {mod}.rs: 未核准的外部依賴根 use {m.group(1)}")
        for i, line in enumerate(text.splitlines(), 1):
            if re.search(r"\b(dbg|todo|unimplemented)!\s*\(", line):
                problems.append(f"R5 {mod}.rs:{i}: 禁用 macro（dbg/todo/unimplemented）")
    ext = root / "extensions"
    if ext.is_dir():
        for f in sorted(ext.glob("*.ts")):
            for i, line in enumerate(f.read_text(encoding="utf-8", errors="replace").splitlines(), 1):
                for m in re.finditer(r"process\.env\.([A-Z_][A-Z0-9_]*)", line):
                    if m.group(1) not in ALLOWED_ENV:
                        problems.append(f"R3 {f.name}:{i}: env {m.group(1)} 不在白名單")
                if re.search(r"console\.(log|info|warn|error|debug)\s*\(", line) and \
                        any(w in line.lower() for w in SENSITIVE_WORDS):
                    problems.append(f"R3 {f.name}:{i}: console 輸出含敏感字眼")
                if secret_shape_hit(line):
                    problems.append(f"R3 {f.name}:{i}: 密鑰形狀字面量")
    assets = root / "assets"
    if assets.is_dir():
        for f in sorted(p for p in assets.rglob("*") if p.suffix in (".html", ".js", ".ts")):
            for i, line in enumerate(f.read_text(encoding="utf-8", errors="replace").splitlines(), 1):
                banned = r"(?<![\w.])(alert|prompt)\(\s*[\"\'`]|(?<![\w.])eval\s*\("
                if f.name == "index.html" and f.parent.name == "assets":
                    banned += r"|(?<![\w.])confirm\(\s*[\"\'`]"
                if re.search(banned, line):
                    problems.append(f"R4 {f.relative_to(root)}:{i}: 禁用 alert/prompt/eval（index.html 另禁 confirm）")
                if secret_shape_hit(line):
                    problems.append(f"R4 {f.relative_to(root)}:{i}: 密鑰形狀字面量")
    return problems


def inventory(root):
    print(f"{'模組':<18} {'行數':>7}  crate 內引用")
    total = 0
    src = root / "src"
    for f in sorted(src.rglob("*.rs")):
        mod = f.relative_to(src).with_suffix("").as_posix()
        text = f.read_text(encoding="utf-8", errors="replace")
        n = text.count("\n") + 1
        total += n
        refs = sorted(set(re.findall(r"\bcrate::([a-z0-9_]+)", text)) |
                      set(re.findall(r"\bmeowse::([a-z0-9_]+)", text)))
        print(f"{mod:<18} {n:>7}  {', '.join(refs) or '(葉子)'}")
    print(f"{'合計':<18} {total:>7}")


def self_test():
    """fixture 證明每條規則都抓得到（不碰真 repo）。"""
    with tempfile.TemporaryDirectory() as td:
        root = Path(td)
        (root / "src").mkdir(); (root / "extensions").mkdir(); (root / "assets").mkdir()
        # 合法基線：每個已登記模組給空檔
        for mod in ALLOWED_EDGES:
            f = root / "src" / f"{mod}.rs"
            f.parent.mkdir(parents=True, exist_ok=True)
            f.write_text("", encoding="utf-8")
        assert check(root) == [], check(root)
        (root / "src" / "v09.rs").write_text(
            "use reqwest::Client;\nfn f() { crate::app::x(); dbg!(1); }\n", encoding="utf-8")
        # app 子模組也要被掃到：未登記邊（app/chat -> v15）+ 禁用 macro，
        # 以及未登記的新子模組本身
        (root / "src" / "app" / "chat.rs").write_text(
            "pub(crate) use reqwest::Client;\nfn g() { crate::v15::y(); todo!(); }\n",
            encoding="utf-8")
        (root / "src" / "app" / "rogue.rs").write_text("", encoding="utf-8")
        (root / "extensions" / "x.ts").write_text(
            "const a = process.env.HOME;\nconsole.log('the token is', a);\n", encoding="utf-8")
        (root / "assets" / "index.html").write_text(
            "<script>alert('x'); el.prompt();</script>\n", encoding="utf-8")
        probs = check(root)
        joined = "\n".join(probs)
        for tag in ("R1", "R2", "R3", "R4", "R5"):
            assert tag in joined, f"self-test 未抓到 {tag}:\n{joined}"
        # installPrompt.prompt() 物件方法不誤傷：R4 只應有一筆（alert）
        assert joined.count("R4") == 1, joined
        # 子模組違規確實抓到（不是只掃 src/*.rs）
        assert "app/chat.rs" in joined and "app/rogue.rs" in joined, joined
        print(f"self-test PASS：{len(probs)} 筆違規全數抓到（R1-R5）")
        for p in probs:
            print("  " + p)
    return 0


def main(argv):
    if "--self-test" in argv:
        return self_test()
    if "--inventory" in argv:
        inventory(ROOT)
        return 0
    problems = check(ROOT)
    if problems:
        print(f"邊界檢查 FAIL（{len(problems)} 筆）：")
        for p in problems:
            print("  " + p)
        return 1
    print("邊界檢查 PASS：R1 模組邊 / R2 外部依賴 / R3 extensions / R4 assets / R5 禁用 macro 全數通過")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
