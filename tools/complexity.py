#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""Meowse 結構複雜度量測（重構 Phase 1：只量測，不改產品碼）。

用法：
    python3 tools/complexity.py                 # 人類可讀表
    python3 tools/complexity.py --json          # 機器可讀（基線存檔用）
    python3 tools/complexity.py --md            # Markdown 摘要
    python3 tools/complexity.py --json > docs/refactor-baseline.json
    python3 tools/complexity.py --md   > docs/refactor-baseline.md

範圍（寫死，改範圍 = 前後不可直接對照，須在 PR 說明）：
    Rust       src/**/*.rs
    前端 JS    assets/js/*.js（Phase4 自 index.html <script> 按領域拆出，
               組裝順序 = 檔名序；無此類檔時 fallback 讀
               assets/index.html 的 <script> 區段，基線樹可原樣重跑）
    前端 CSS   assets/*.css（Phase4 自 index.html <style> 拆出；
               基線 6e72b8e 無此類檔，納入不影響基線分數）
    擴充 TS    extensions/*.ts
    不含 tests/、space-templates、文件與產生檔。

量測方式（stdlib only、離線、近似值，誠實標示）：
    先把字串/字元/樣板字面量與註解遮罩成空白（保留行結構），再在遮罩後
    文字上做括號配對與 regex 偵測。函式偵測涵蓋具名 fn/function 與
    指派給變數的箭頭函式；閉包、物件方法、trait 宣告（無 body）另計或
    不計，見 JSON 的 method_notes。巢狀函式各自計一次，父函式長度含子函式。
    重複以「正規化後連續 6 行 code」滑動窗雜湊近似。副作用以分類 regex
    計呼叫點出現次數（同一行多處各計）。這些都是結構近似，不是語意分析。

結構複雜度分數（0-100，越低越好；權重與尺度全部公開如下，不可灌水）：
    每個子項用飽和函數 f(x,K)=x/(x+K)（x=K 時得半分，永遠對增減敏感、
    不設死區），K 取圓整的參考尺度；改權重/K = 改分數定義，基線須重跑。
      函式大小 30 = 30*(0.5*f(p95函式長,150)+0.3*f(最大函式長,1000)
                        +0.2*f(>100行函式所含行數占比,0.50))
      檔案大小 20 = 20*(0.6*f(最大檔code行,3000)
                        +0.4*f(>1500行檔案code行占比,0.60))
      巢狀深度 10 = 10*(0.5*f(最大brace深度,12)
                        +0.5*f(函式內最大相對深度p95,8))
      耦合     15 = 15*(0.5*f(每檔平均跨模組邊數,6)
                        +0.5*f(跨模組引用次數/每千code行,20))
      重複     10 = 10*f(重複行占比,0.25)
      副作用   10 = 10*f(副作用呼叫點/每千code行,30)
      公開介面  5 =  5*f(公開介面數/每千code行,40)
    函式統計只算非測試函式（#[test] / mod tests 內另列）；檔案行數含
    內嵌測試（另列 test_fn_lines 供判讀）。單純拆檔會降檔案分項、但
    耦合與公開介面分項會上升，分數不獎勵「拆了但更糾纏」。分數只准
    同工具版本、同範圍前後對照；它量結構形狀，不量正確性與產品價值。
"""
import argparse
import hashlib
import json
import math
import re
import subprocess
import sys
from collections import Counter, defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

# ---------------------------------------------------------------- 遮罩

def _blank(out, a, b):
    for i in range(a, min(b, len(out))):
        if out[i] != "\n":
            out[i] = " "


def mask_rust(text):
    out = list(text)
    i, n = 0, len(text)
    while i < n:
        c = text[i]
        if text.startswith("//", i):
            j = text.find("\n", i)
            j = n if j < 0 else j
            _blank(out, i, j); i = j
        elif text.startswith("/*", i):
            depth, j = 1, i + 2
            while j < n and depth:
                if text.startswith("/*", j):
                    depth += 1; j += 2
                elif text.startswith("*/", j):
                    depth -= 1; j += 2
                else:
                    j += 1
            _blank(out, i, j); i = j
        elif c == "r" and re.match(r'r(#+)"', text[i:i + 12]):
            m = re.match(r'r(#+)"', text[i:])
            close = '"' + m.group(1)
            j = text.find(close, i + m.end())
            j = n if j < 0 else j + len(close)
            _blank(out, i, j); i = j
        elif c == '"' or (c == "b" and i + 1 < n and text[i + 1] == '"'):
            j = i + (2 if c == "b" else 1)
            while j < n:
                if text[j] == "\\":
                    j += 2; continue
                if text[j] == '"':
                    j += 1; break
                j += 1
            _blank(out, i, j); i = j
        elif c == "'":
            m = re.match(r"'(\\.|[^'\\\n])'", text[i:])
            if m:  # char literal；lifetime 'a 不符合此形狀，不遮
                _blank(out, i, i + m.end()); i += m.end()
            else:
                i += 1
        else:
            i += 1
    return "".join(out)


_REGEX_PREV = set("=(,:[!&|?{};+-*%<>^~")


def mask_js(text):
    """堆疊式遮罩：字串/註解/regex/樣板字面量文字部分遮成空白，
    樣板 ${...} 內的程式碼保留（巢狀樣板正確處理），${ 與配對 }
    本身遮掉以免污染 brace 深度。"""
    out = list(text)
    i, n = 0, len(text)
    # stack 元素：["code", interpolation_brace_depth 或 None] / ["template"]
    stack = [["code", None]]
    prev = ""       # 上一個有意義字元（判斷 / 是 regex 還是除法）
    prev_word = ""
    regex_words = {"return", "typeof", "case", "in", "of", "new", "delete",
                   "void", "instanceof", "yield", "await", "else", "do"}
    while i < n:
        c = text[i]
        if stack[-1][0] == "template":
            if c == "\\":
                _blank(out, i, i + 2); i += 2
            elif c == "`":
                _blank(out, i, i + 1); i += 1
                stack.pop(); prev, prev_word = "x", ""
            elif text.startswith("${", i):
                _blank(out, i, i + 2); i += 2
                stack.append(["code", 0]); prev, prev_word = "(", ""
            else:
                _blank(out, i, i + 1); i += 1
            continue
        # code 狀態
        if text.startswith("//", i):
            j = text.find("\n", i)
            j = n if j < 0 else j
            _blank(out, i, j); i = j
        elif text.startswith("/*", i):
            j = text.find("*/", i + 2)
            j = n if j < 0 else j + 2
            _blank(out, i, j); i = j
        elif c in "\"'":
            j = i + 1
            while j < n and text[j] != "\n":
                if text[j] == "\\":
                    j += 2; continue
                if text[j] == c:
                    j += 1; break
                j += 1
            _blank(out, i, j); i = j; prev, prev_word = "x", ""
        elif c == "`":
            _blank(out, i, i + 1); i += 1
            stack.append(["template"])
        elif c == "/" and (prev in _REGEX_PREV or prev == ""
                           or prev_word in regex_words):
            j, in_class, ok = i + 1, False, False
            while j < n and text[j] != "\n":
                if text[j] == "\\":
                    j += 2; continue
                if text[j] == "[":
                    in_class = True
                elif text[j] == "]":
                    in_class = False
                elif text[j] == "/" and not in_class:
                    ok = True; j += 1; break
                j += 1
            if ok:
                while j < n and text[j].isalpha():
                    j += 1
                _blank(out, i, j); i = j; prev, prev_word = "x", ""
            else:
                prev, prev_word = c, ""; i += 1
        elif c == "{" and stack[-1][1] is not None:
            stack[-1][1] += 1; prev, prev_word = c, ""; i += 1
        elif c == "}" and stack[-1][1] is not None:
            if stack[-1][1] == 0:  # ${ 的配對 }：遮掉、回 template
                _blank(out, i, i + 1); i += 1
                stack.pop()
            else:
                stack[-1][1] -= 1; prev, prev_word = c, ""; i += 1
        elif c.isalnum() or c in "_$":
            j = i
            while j < n and (text[j].isalnum() or text[j] in "_$"):
                j += 1
            prev_word = text[i:j]; prev = "x"; i = j
        else:
            if not c.isspace():
                prev, prev_word = c, ""
            i += 1
    return "".join(out)


def mask_css(text):
    """CSS 遮罩：/* */ 註解與字串遮成空白（保留行結構）。"""
    out = list(text)
    i, n = 0, len(text)
    while i < n:
        if text.startswith("/*", i):
            j = text.find("*/", i + 2)
            j = n if j < 0 else j + 2
            _blank(out, i, j); i = j
        elif text[i] in "\"'":
            q, j = text[i], i + 1
            while j < n and text[j] != "\n":
                if text[j] == "\\":
                    j += 2; continue
                if text[j] == q:
                    j += 1; break
                j += 1
            _blank(out, i, j); i = j
        else:
            i += 1
    return "".join(out)


# ---------------------------------------------------------------- 基本量測

def line_kinds(orig_lines, masked_lines):
    code = blank = comment = 0
    for o, m in zip(orig_lines, masked_lines):
        if m.strip():
            code += 1
        elif o.strip():
            comment += 1
        else:
            blank += 1
    return code, blank, comment


def brace_profile(masked_lines):
    """回傳每行行首深度、檔案最大深度。"""
    depths, d, mx = [], 0, 0
    for line in masked_lines:
        depths.append(d)
        for ch in line:
            if ch == "{":
                d += 1; mx = max(mx, d)
            elif ch == "}":
                d = max(0, d - 1)
    return depths, mx


def find_body_end(masked_lines, start_idx, search_limit=40):
    """自 start_idx 起找第一個 { 並配對到對應 }；先遇到 ; 視為宣告。
    回傳 (end_idx, max_rel_depth) 或 (None, 0)。"""
    d = 0
    started = False
    mx = 0
    for idx in range(start_idx, len(masked_lines)):
        if not started and idx - start_idx > search_limit:
            return None, 0
        for ch in masked_lines[idx]:
            if ch == "{":
                started = True
                d += 1; mx = max(mx, d)
            elif ch == "}":
                if started:
                    d -= 1
                    if d == 0:
                        return idx, mx
            elif ch == ";" and not started:
                return idx, 0  # 宣告/表達式本體，結束於此行
    return (len(masked_lines) - 1, mx) if started else (None, 0)


RUST_FN = re.compile(
    r"^\s*(pub(?:\([^)]*\))?\s+)?(?:async\s+)?(?:unsafe\s+)?"
    r"(?:extern\s+)?fn\s+([A-Za-z_][A-Za-z0-9_]*)")
JS_FN = re.compile(
    r"^\s*(?:export\s+(?:default\s+)?)?(?:async\s+)?function\s*\*?\s*"
    r"([A-Za-z_$][A-Za-z0-9_$]*)?\s*\(")
JS_ARROW = re.compile(
    r"^\s*(?:export\s+)?(?:const|let|var)\s+([A-Za-z_$][A-Za-z0-9_$]*)\s*=\s*"
    r"(?:async\s*)?(?:\([^)]*\)|[A-Za-z_$][A-Za-z0-9_$]*)\s*(?::[^=]+)?=>")
JS_ASSIGN_FN = re.compile(
    r"^\s*(?:const|let|var)\s+([A-Za-z_$][A-Za-z0-9_$]*)\s*=\s*"
    r"(?:async\s+)?function\s*\(")


def detect_functions(lang, masked_lines, line_offset):
    if lang == "css":
        return []
    fns = []
    test_mod_start = None
    if lang == "rust":
        for idx, line in enumerate(masked_lines):
            if re.match(r"\s*(?:pub\s+)?mod\s+tests\s*\{", line):
                test_mod_start = idx
                break
    for idx, line in enumerate(masked_lines):
        name = None
        if lang == "rust":
            m = RUST_FN.match(line)
            if m:
                name = m.group(2)
        else:
            m = JS_FN.match(line) or JS_ARROW.match(line) or JS_ASSIGN_FN.match(line)
            if m:
                name = m.group(1) or "(default)"
        if not name:
            continue
        end, rel_depth = find_body_end(masked_lines, idx)
        if end is None:
            continue
        is_test = False
        if lang == "rust":
            prev = "\n".join(masked_lines[max(0, idx - 3):idx])
            is_test = ("#[test]" in prev or "#[tokio::test]" in prev
                       or (test_mod_start is not None and idx > test_mod_start))
        fns.append({
            "name": name,
            "start": idx + 1 + line_offset,
            "end": end + 1 + line_offset,
            "length": end - idx + 1,
            "max_rel_brace_depth": rel_depth,
            "is_test": is_test,
            "no_brace_body": rel_depth == 0,
        })
    return fns


# ---------------------------------------------------------------- 副作用

SIDE_EFFECTS = {
    "rust": {
        "process_spawn": [r"Command::new", r"\.spawn\s*\(", r"process::Command"],
        "thread_spawn": [r"thread::spawn", r"thread::Builder"],
        "fs_read": [r"fs::read", r"File::open", r"fs::read_dir", r"fs::metadata",
                    r"\.exists\s*\(", r"fs::canonicalize"],
        "fs_write": [r"fs::write", r"File::create", r"OpenOptions", r"fs::copy"],
        "fs_mutate": [r"remove_file", r"remove_dir", r"create_dir", r"\brename\s*\(",
                      r"set_permissions", r"symlink"],
        "network": [r"TcpListener", r"TcpStream", r"UdpSocket", r"\.connect\s*\(",
                    r"\.accept\s*\("],
        "timer_sleep": [r"thread::sleep", r"recv_timeout", r"sleep\s*\("],
        "env_process": [r"env::var", r"env::set_var", r"env::args", r"current_exe",
                        r"current_dir", r"process::exit", r"process::abort"],
        "stdio_log": [r"println!", r"eprintln!", r"\bprint!", r"\beprint!",
                      r"io::stdin", r"io::stdout", r"io::stderr"],
    },
    "js": {
        "network": [r"\bfetch\s*\(", r"WebSocket", r"EventSource",
                    r"XMLHttpRequest", r"sendBeacon"],
        "dom": [r"document\.", r"innerHTML", r"insertAdjacentHTML",
                r"appendChild", r"replaceChildren"],
        "browser_storage": [r"localStorage", r"sessionStorage", r"indexedDB",
                            r"document\.cookie"],
        "navigation": [r"window\.open", r"location\.(?:href|assign|replace|reload)",
                       r"history\.(?:pushState|replaceState|back|forward)"],
        "event": [r"addEventListener", r"removeEventListener"],
        "timer": [r"setTimeout", r"setInterval", r"requestAnimationFrame"],
        "log": [r"console\."],
        "browser_api": [r"navigator\."],
    },
    "css": {},
    "ts": {
        "process_spawn": [r"\bspawn\s*\(", r"\bexecFile\s*\(", r"child_process"],
        "fs_read": [r"readFile", r"readdir", r"existsSync"],
        "fs_write": [r"writeFile", r"appendFile"],
        "fs_mutate": [r"unlink", r"\brm\s*\(", r"mkdir", r"\brename\s*\("],
        "network": [r"\bfetch\s*\(", r"WebSocket"],
        "timer": [r"setTimeout", r"setInterval"],
        "env_process": [r"process\.env", r"process\.exit", r"process\.cwd"],
        "log": [r"console\."],
        "tool_registration": [r"registerTool", r"\.on\s*\("],
    },
}


def count_side_effects(lang, masked_text):
    out = {}
    for cat, pats in SIDE_EFFECTS[lang].items():
        n = sum(len(re.findall(p, masked_text)) for p in pats)
        if n:
            out[cat] = n
    return out


# ---------------------------------------------------------------- 耦合/介面

def rust_coupling(rel, masked_text):
    uses = re.findall(r"^\s*(?:pub(?:\([^)]*\))?\s+)?use\s+([^;]+);",
                      masked_text, re.M)
    use_roots = sorted({u.strip().split("::")[0].split("{")[0].strip()
                        for u in uses})
    own = Path(rel).stem
    if "/app/" in "/" + rel:
        own = "app"
    crate_refs = re.findall(r"\b(?:crate|meowse)::([A-Za-z_][A-Za-z0-9_]*)",
                            masked_text)
    cross = [m for m in crate_refs if m != own]
    return {
        "use_statements": len(uses),
        "use_roots": use_roots,
        "cross_module_refs": len(cross),
        "cross_module_edges": sorted(set(cross)),
        "super_self_refs": len(re.findall(r"\b(?:super|self)::", masked_text)),
    }


def js_ts_coupling(lang, masked_text, orig_text):
    imports = re.findall(r"""(?:from\s+|require\s*\(\s*|import\s+)["']([^"']+)["']""",
                         orig_text)
    endpoints = re.findall(
        r"""\b(?:api|apiRaw|fetch|fetchRaw|get|post|patch|put|del)\s*\(\s*["'`](\/[^"'`?\s]*)""",
        orig_text)
    env_names = sorted(set(re.findall(r"process\.env\.([A-Z_][A-Z0-9_]*)",
                                      orig_text)))
    # 邊的單位與 Rust 模組邊對齊：endpoint 以 /api/<區段> 分組，
    # 不以完整路徑計（/api/chats/ 與 /api/chats/x 是同一後端區段）
    groups = sorted({"/".join(e.split("/")[:3]) for e in endpoints})
    return {
        "import_statements": len(imports),
        "import_targets": sorted(set(imports)),
        "backend_endpoint_refs": len(endpoints),
        "backend_endpoints_distinct": len(set(endpoints)),
        "backend_endpoint_groups": groups,
        "env_names": env_names,
        # JS 單檔內嵌、TS 靠注入值溝通：跨模組引用以 endpoint+env 近似
        "cross_module_refs": len(endpoints) + len(env_names),
        "cross_module_edges": sorted(set(imports) | set(groups)),
    }


def public_surface(lang, masked_lines):
    kinds = Counter()
    if lang == "rust":
        for line in masked_lines:
            m = re.match(r"\s*pub(?:\((\w+)\))?\s+"
                         r"(fn|struct|enum|trait|type|const|static|mod|use)\b", line)
            if m:
                kinds[("pub(%s) " % m.group(1) if m.group(1) else "pub ")
                      + m.group(2)] += 1
            elif re.match(r"\s*pub\s+[a-z_][a-z0-9_]*\s*:", line):
                kinds["pub field"] += 1
    elif lang == "ts":
        for line in masked_lines:
            m = re.match(r"\s*export\s+(?:default\s+)?"
                         r"(function|const|let|var|class|interface|type|enum)?", line)
            if m:
                kinds["export " + (m.group(1) or "default")] += 1
    elif lang == "css":
        pass  # CSS 無公開介面概念
    else:  # js：掛到 window 的全域 + 頂層宣告近似
        for line in masked_lines:
            if re.match(r"\s*window\.[A-Za-z_$][A-Za-z0-9_$]*\s*=", line):
                kinds["window global"] += 1
            elif re.match(r"(?:async\s+)?function\s+[A-Za-z_$]", line):
                kinds["top-level function"] += 1
            elif re.match(r"(?:const|let|var)\s+[A-Za-z_$]", line):
                kinds["top-level binding"] += 1
    return dict(sorted(kinds.items()))


# ---------------------------------------------------------------- 彙總

def percentile(values, q):
    if not values:
        return 0
    s = sorted(values)
    k = max(0, min(len(s) - 1, math.ceil(q * len(s)) - 1))
    return s[k]


def fn_stats(fns):
    lens = [f["length"] for f in fns if not f["no_brace_body"]]
    return {
        "count": len(fns),
        "with_body": len(lens),
        "no_brace_body": len(fns) - len(lens),
        "gt50": sum(1 for x in lens if x > 50),
        "gt100": sum(1 for x in lens if x > 100),
        "gt300": sum(1 for x in lens if x > 300),
        "max": max(lens) if lens else 0,
        "p50": percentile(lens, 0.50),
        "p95": percentile(lens, 0.95),
        "mean": round(sum(lens) / len(lens), 1) if lens else 0,
        "lines_in_gt100": sum(x for x in lens if x > 100),
        "max_rel_depth_p95": percentile(
            [f["max_rel_brace_depth"] for f in fns], 0.95),
    }


def analyze_file(root, rel, lang):
    path = root / rel
    raw = path.read_text(encoding="utf-8", errors="replace")
    all_lines = raw.splitlines()
    line_offset = 0
    text = raw
    if lang == "js" and rel == "assets/index.html":
        # 基線 fallback：Phase4 前 JS 內嵌於 index.html <script>
        start = raw.find("<script>")
        end = raw.rfind("</script>")
        if start < 0 or end < 0 or end <= start:
            raise SystemExit("assets/index.html 找不到 <script> 區段")
        line_offset = raw[:start].count("\n")
        text = raw[start:end]
    masked = (mask_rust(text) if lang == "rust"
              else mask_css(text) if lang == "css" else mask_js(text))
    orig_lines = text.splitlines()
    masked_lines = masked.splitlines()
    # 遮罩保留換行，行數應一致；補齊以防尾行差異
    while len(masked_lines) < len(orig_lines):
        masked_lines.append("")
    code, blank, comment = line_kinds(orig_lines, masked_lines)
    _, max_depth = brace_profile(masked_lines)
    max_indent = max((len(l) - len(l.lstrip(" \t")) +
                      3 * l[:len(l) - len(l.lstrip(" \t"))].count("\t")
                      for l in orig_lines if l.strip()), default=0)
    fns = detect_functions(lang, masked_lines, line_offset)
    coupling = (rust_coupling(rel, masked) if lang == "rust"
                else {"cross_module_refs": 0, "cross_module_edges": []}
                if lang == "css" else js_ts_coupling(lang, masked, text))
    surface = public_surface(lang, masked_lines)
    return {
        "path": rel,
        "lang": lang,
        "file_lines": len(all_lines),
        "scoped_lines": len(orig_lines),
        "code_lines": code,
        "blank_lines": blank,
        "comment_or_string_lines": comment,
        "max_brace_depth": max_depth,
        "max_indent_spaces": max_indent,
        "functions": fns,
        "function_stats": fn_stats([f for f in fns if not f["is_test"]]),
        "test_function_stats": fn_stats([f for f in fns if f["is_test"]]),
        "coupling": coupling,
        "side_effects": count_side_effects(lang, masked),
        "public_surface": surface,
        "public_surface_total": sum(surface.values()),
        "_norm_lines": [re.sub(r"\s+", " ", l.strip()) for l in masked_lines],
    }


def duplication(files, window=6):
    seen = defaultdict(list)
    total_norm = 0
    for fi, f in enumerate(files):
        norm = [(i, l) for i, l in enumerate(f["_norm_lines"])
                if len(l) >= 4 and l not in ("}", "};", "})", "});", "{")]
        total_norm += len(norm)
        for k in range(len(norm) - window + 1):
            chunk = tuple(l for _, l in norm[k:k + window])
            h = hashlib.sha1("\n".join(chunk).encode()).hexdigest()
            seen[h].append((fi, tuple(i for i, _ in norm[k:k + window])))
    dup_windows = {h: v for h, v in seen.items() if len(v) >= 2}
    covered = set()
    for occs in dup_windows.values():
        for fi, idxs in occs:
            for i in idxs:
                covered.add((fi, i))
    return {
        "window_lines": window,
        "normalized_code_lines": total_norm,
        "duplicated_windows": len(dup_windows),
        "duplicated_line_occurrences": len(covered),
        "duplicated_line_ratio": round(len(covered) / total_norm, 4)
        if total_norm else 0,
    }


def score(totals, all_prod_fns, files, dup):
    code = totals["code_lines"] or 1
    kloc = code / 1000.0
    stats = fn_stats(all_prod_fns)
    big_file_lines = sum(f["code_lines"] for f in files
                         if f["code_lines"] > 1500)
    edges_per_file = (sum(len(f["coupling"]["cross_module_edges"])
                          for f in files) / len(files)) if files else 0
    cross_per_kloc = totals["cross_module_refs"] / kloc
    side_per_kloc = totals["side_effect_total"] / kloc
    pub_per_kloc = totals["public_surface_total"] / kloc
    gt100_share = stats["lines_in_gt100"] / code
    big_share = big_file_lines / code
    cap = lambda v, k: v / (v + k) if (v + k) else 0.0  # f(x,K)=x/(x+K)
    parts = {
        "function_size": (30, 0.5 * cap(stats["p95"], 150)
                          + 0.3 * cap(stats["max"], 1000)
                          + 0.2 * cap(gt100_share, 0.50)),
        "file_size": (20, 0.6 * cap(totals["max_file_code_lines"], 3000)
                      + 0.4 * cap(big_share, 0.60)),
        "nesting": (10, 0.5 * cap(totals["max_brace_depth"], 12)
                    + 0.5 * cap(stats["max_rel_depth_p95"], 8)),
        "coupling": (15, 0.5 * cap(edges_per_file, 6)
                     + 0.5 * cap(cross_per_kloc, 20)),
        "duplication": (10, cap(dup["duplicated_line_ratio"], 0.25)),
        "side_effects": (10, cap(side_per_kloc, 30)),
        "public_surface": (5, cap(pub_per_kloc, 40)),
    }
    breakdown = {k: {"weight": w, "fraction": round(fr, 4),
                     "points": round(w * fr, 2)}
                 for k, (w, fr) in parts.items()}
    inputs = {
        "fn_p95_length": stats["p95"], "fn_max_length": stats["max"],
        "lines_in_gt100_fn_share_of_code": round(gt100_share, 4),
        "max_file_code_lines": totals["max_file_code_lines"],
        "big_file_gt1500_code_share": round(big_share, 4),
        "max_brace_depth": totals["max_brace_depth"],
        "fn_max_rel_depth_p95": stats["max_rel_depth_p95"],
        "avg_cross_module_edges_per_file": round(edges_per_file, 2),
        "cross_module_refs_per_kloc": round(cross_per_kloc, 2),
        "duplicated_line_ratio": dup["duplicated_line_ratio"],
        "side_effects_per_kloc": round(side_per_kloc, 2),
        "public_surface_per_kloc": round(pub_per_kloc, 2),
    }
    return {"total": round(sum(v["points"] for v in breakdown.values()), 2),
            "scale": "0-100, lower is better",
            "breakdown": breakdown, "inputs": inputs}


def git_commit(root):
    try:
        r = subprocess.run(["git", "-C", str(root), "rev-parse", "--short",
                            "HEAD"], capture_output=True, text=True,
                           timeout=10)
        return r.stdout.strip() or None
    except Exception:
        return None


def collect(root):
    targets = []
    for p in sorted((root / "src").rglob("*.rs")):
        targets.append((str(p.relative_to(root)), "rust"))
    js_files = sorted((root / "assets" / "js").glob("*.js")) \
        if (root / "assets" / "js").is_dir() else []
    if js_files:
        for p in js_files:
            targets.append((str(p.relative_to(root)), "js"))
    elif (root / "assets" / "index.html").exists():
        # 基線樹（6e72b8e）無 assets/js/*.js、assets/*.css：
        # fallback 與 Phase4 前完全相同，基線分數不受範圍更新影響
        targets.append(("assets/index.html", "js"))
    for p in sorted((root / "assets").glob("*.css")):
        targets.append((str(p.relative_to(root)), "css"))
    for p in sorted((root / "extensions").glob("*.ts")):
        targets.append((str(p.relative_to(root)), "ts"))
    files = [analyze_file(root, rel, lang) for rel, lang in targets]
    dup = duplication(files)
    for f in files:
        del f["_norm_lines"]

    all_prod, all_test = [], []
    for f in files:
        for fn in f["functions"]:
            entry = dict(fn, file=f["path"], lang=f["lang"])
            (all_test if fn["is_test"] else all_prod).append(entry)
    side_by_cat, side_by_lang = Counter(), defaultdict(Counter)
    for f in files:
        for cat, n in f["side_effects"].items():
            side_by_cat[cat] += n
            side_by_lang[f["lang"]][cat] += n
    surface_by_kind = Counter()
    for f in files:
        surface_by_kind.update(f["public_surface"])
    totals = {
        "files": len(files),
        "file_lines": sum(f["file_lines"] for f in files),
        "scoped_lines": sum(f["scoped_lines"] for f in files),
        "code_lines": sum(f["code_lines"] for f in files),
        "comment_or_string_lines": sum(f["comment_or_string_lines"] for f in files),
        "blank_lines": sum(f["blank_lines"] for f in files),
        "max_file_code_lines": max(f["code_lines"] for f in files),
        "max_brace_depth": max(f["max_brace_depth"] for f in files),
        "cross_module_refs": sum(f["coupling"]["cross_module_refs"]
                                 for f in files),
        "cross_module_edges_total": sum(
            len(f["coupling"]["cross_module_edges"]) for f in files),
        "side_effect_total": sum(side_by_cat.values()),
        "public_surface_total": sum(surface_by_kind.values()),
        "test_fn_lines": sum(f["length"] for f in all_test),
    }
    by_lang = {}
    for lang in ("rust", "js", "css", "ts"):
        lf = [f for f in files if f["lang"] == lang]
        by_lang[lang] = {
            "files": len(lf),
            "code_lines": sum(f["code_lines"] for f in lf),
            "scoped_lines": sum(f["scoped_lines"] for f in lf),
            "function_stats": fn_stats(
                [fn for f in lf for fn in f["functions"]
                 if not fn["is_test"]]),
            "side_effect_total": sum(side_by_lang[lang].values()),
            "public_surface_total": sum(f["public_surface_total"] for f in lf),
            "cross_module_refs": sum(f["coupling"]["cross_module_refs"]
                                     for f in lf),
        }
    return {
        "tool": "tools/complexity.py",
        "commit": git_commit(root),
        "scope": ["src/**/*.rs", "assets/js/*.js", "assets/*.css",
                  "extensions/*.ts"],
        "method_notes": [
            "字串/註解遮罩後 regex+括號配對近似，非語意分析",
            "函式含具名 fn/function 與指派箭頭函式；閉包與物件方法不計",
            "巢狀函式各自計，父函式長度含子函式",
            "trait 宣告與表達式箭頭（無 brace body）計入 count 但不進長度分布",
            "重複 = 正規化連續 6 行 code 窗口雜湊，涵蓋行聯集占比",
            "副作用 = 分類 regex 呼叫點出現次數，同一行多處各計",
            "JS 跨模組引用以 backend endpoint 呼叫近似（api/apiRaw/fetch/fetchRaw/get/post/patch/put/del；Phase4 新增 apiRaw/fetchRaw 計入，基線無此呼叫不受影響）、邊以 /api/<區段> 分組；TS 另加 env 名數、邊含 import 目標",
        ],
        "totals": totals,
        "by_lang": by_lang,
        "function_stats_prod": fn_stats(all_prod),
        "function_stats_test": fn_stats(all_test),
        "top_functions": sorted(all_prod, key=lambda f: -f["length"])[:20],
        "top_files": [
            {k: f[k] for k in ("path", "lang", "file_lines", "scoped_lines",
                               "code_lines", "max_brace_depth",
                               "max_indent_spaces", "public_surface_total")}
            | {"functions": f["function_stats"]["count"],
               "side_effect_total": sum(f["side_effects"].values()),
               "cross_module_edges":
                   len(f["coupling"]["cross_module_edges"])}
            for f in sorted(files, key=lambda f: -f["code_lines"])[:20]],
        "coupling_top": sorted(
            ({"path": f["path"], "lang": f["lang"],
              "cross_module_refs": f["coupling"]["cross_module_refs"],
              "cross_module_edges": f["coupling"]["cross_module_edges"]}
             for f in files),
            key=lambda x: -x["cross_module_refs"])[:15],
        "side_effects_by_category": dict(side_by_cat.most_common()),
        "side_effects_by_lang": {k: dict(v.most_common())
                                 for k, v in side_by_lang.items()},
        "public_surface_by_kind": dict(surface_by_kind.most_common()),
        "duplication": dup,
        "score": score(totals, all_prod, files, dup),
        "files": files,
    }


# ---------------------------------------------------------------- 輸出

def render_text(r, top):
    t, s, fs = r["totals"], r["score"], r["function_stats_prod"]
    out = []
    out.append("Meowse 結構複雜度（commit %s）" % (r["commit"] or "?"))
    out.append("範圍：%s" % "、".join(r["scope"]))
    out.append("")
    out.append("== 總覽 ==")
    out.append("檔案 %d｜scoped 行 %d｜code 行 %d｜註解/字串行 %d｜空白 %d"
               % (t["files"], t["scoped_lines"], t["code_lines"],
                  t["comment_or_string_lines"], t["blank_lines"]))
    for lang in ("rust", "js", "css", "ts"):
        b = r["by_lang"][lang]
        out.append("  %-4s 檔 %2d｜code %6d｜函式 %4d｜副作用 %4d｜"
                   "公開介面 %4d｜跨模組引用 %4d"
                   % (lang, b["files"], b["code_lines"],
                      b["function_stats"]["count"], b["side_effect_total"],
                      b["public_surface_total"], b["cross_module_refs"]))
    out.append("")
    out.append("== 結構複雜度分數：%.2f / 100（越低越好）==" % s["total"])
    for k, v in s["breakdown"].items():
        out.append("  %-15s %5.2f / %2d（飽和占比 %.3f）"
                   % (k, v["points"], v["weight"], v["fraction"]))
    out.append("  原始輸入：%s" % json.dumps(s["inputs"], ensure_ascii=False))
    out.append("")
    out.append("== 函式長度（非測試，含 body %d 個）==" % fs["with_body"])
    out.append("  >50 行 %d｜>100 行 %d｜>300 行 %d｜max %d｜p95 %d｜"
               "p50 %d｜mean %.1f"
               % (fs["gt50"], fs["gt100"], fs["gt300"], fs["max"],
                  fs["p95"], fs["p50"], fs["mean"]))
    ts = r["function_stats_test"]
    out.append("  測試函式 %d 個（共 %d 行，不進分數函式統計）"
               % (ts["count"], t["test_fn_lines"]))
    out.append("  最大函式 top%d：" % top)
    for f in r["top_functions"][:top]:
        out.append("    %5d 行  %s:%d  %s（深度 %d）"
                   % (f["length"], f["file"], f["start"], f["name"],
                      f["max_rel_brace_depth"]))
    out.append("")
    out.append("== 最大檔案 top%d（依 code 行）==" % top)
    for f in r["top_files"][:top]:
        out.append("  %6d code / %6d 行  %-32s 函式 %3d 深度 %2d "
                   "副作用 %3d 邊 %d 介面 %d"
                   % (f["code_lines"], f["file_lines"], f["path"],
                      f["functions"], f["max_brace_depth"],
                      f["side_effect_total"], f["cross_module_edges"],
                      f["public_surface_total"]))
    out.append("")
    out.append("== 耦合（跨模組引用 top%d）==" % top)
    for c in r["coupling_top"][:top]:
        out.append("  %4d 次 / %d 邊  %s -> %s"
                   % (c["cross_module_refs"], len(c["cross_module_edges"]),
                      c["path"], ", ".join(c["cross_module_edges"][:12])))
    out.append("")
    out.append("== 副作用呼叫點：共 %d ==" % t["side_effect_total"])
    for cat, n in r["side_effects_by_category"].items():
        out.append("  %-20s %d" % (cat, n))
    out.append("")
    d = r["duplication"]
    out.append("== 重複（連續 %d 行窗口）==" % d["window_lines"])
    out.append("  重複窗口 %d｜涵蓋行 %d / %d（%.2f%%）"
               % (d["duplicated_windows"], d["duplicated_line_occurrences"],
                  d["normalized_code_lines"],
                  100 * d["duplicated_line_ratio"]))
    out.append("")
    out.append("== 公開介面：共 %d ==" % t["public_surface_total"])
    for k, n in r["public_surface_by_kind"].items():
        out.append("  %-22s %d" % (k, n))
    out.append("")
    out.append("方法註記：" + "；".join(r["method_notes"]))
    return "\n".join(out) + "\n"


def render_md(r, top):
    t, s, fs = r["totals"], r["score"], r["function_stats_prod"]
    out = ["# Meowse 重構基線（Phase 1 量測）", "",
           "- commit：`%s`" % (r["commit"] or "?"),
           "- 工具：`python3 tools/complexity.py`（公式與權重見該檔 docstring）",
           "- 範圍：" + "、".join("`%s`" % x for x in r["scope"]),
           "- 重跑：`python3 tools/complexity.py --json > docs/refactor-baseline.json`",
           "",
           "## 總覽", "",
           "| 指標 | 值 |", "|---|---|",
           "| 結構複雜度分數（0-100，越低越好） | **%.2f** |" % s["total"],
           "| 檔案 / scoped 行 / code 行 | %d / %d / %d |"
           % (t["files"], t["scoped_lines"], t["code_lines"]),
           "| 函式（非測試，含 body） | %d（>50 行 %d、>100 行 %d、>300 行 %d） |"
           % (fs["with_body"], fs["gt50"], fs["gt100"], fs["gt300"]),
           "| 函式長 max / p95 / p50 | %d / %d / %d |"
           % (fs["max"], fs["p95"], fs["p50"]),
           "| 最大 brace 深度 | %d |" % t["max_brace_depth"],
           "| 跨模組引用 / 邊總數 | %d / %d |"
           % (t["cross_module_refs"], t["cross_module_edges_total"]),
           "| 副作用呼叫點 | %d |" % t["side_effect_total"],
           "| 公開介面 | %d |" % t["public_surface_total"],
           "| 重複行占比（6 行窗口） | %.2f%% |"
           % (100 * r["duplication"]["duplicated_line_ratio"]),
           "", "## 分數分項", "",
           "| 分項 | 得分 | 權重 | 飽和占比 |", "|---|---|---|---|"]
    for k, v in s["breakdown"].items():
        out.append("| %s | %.2f | %d | %.3f |"
                   % (k, v["points"], v["weight"], v["fraction"]))
    out += ["", "原始輸入：`%s`" % json.dumps(s["inputs"], ensure_ascii=False),
            "", "## 最大函式 top%d" % top, "",
            "| 行數 | 位置 | 函式 | 深度 |", "|---|---|---|---|"]
    for f in r["top_functions"][:top]:
        out.append("| %d | `%s:%d` | `%s` | %d |"
                   % (f["length"], f["file"], f["start"], f["name"],
                      f["max_rel_brace_depth"]))
    out += ["", "## 最大檔案 top%d" % top, "",
            "| code 行 | 檔案 | 函式 | 深度 | 副作用 | 邊 | 介面 |",
            "|---|---|---|---|---|---|---|"]
    for f in r["top_files"][:top]:
        out.append("| %d | `%s` | %d | %d | %d | %d | %d |"
                   % (f["code_lines"], f["path"], f["functions"],
                      f["max_brace_depth"], f["side_effect_total"],
                      f["cross_module_edges"], f["public_surface_total"]))
    out += ["", "## 副作用分類", "", "| 分類 | 呼叫點 |", "|---|---|"]
    for cat, n in r["side_effects_by_category"].items():
        out.append("| %s | %d |" % (cat, n))
    out += ["", "## 公開介面分類", "", "| 分類 | 數 |", "|---|---|"]
    for k, n in r["public_surface_by_kind"].items():
        out.append("| %s | %d |" % (k, n))
    out += ["", "## 方法註記", ""]
    out += ["- " + note for note in r["method_notes"]]
    out.append("")
    return "\n".join(out)


def main(argv=None):
    ap = argparse.ArgumentParser(description="Meowse 結構複雜度量測")
    ap.add_argument("--json", action="store_true", help="輸出 JSON")
    ap.add_argument("--md", action="store_true", help="輸出 Markdown 摘要")
    ap.add_argument("--top", type=int, default=10, help="排行榜筆數")
    ap.add_argument("--root", default=str(ROOT), help="repo 根目錄")
    args = ap.parse_args(argv)
    result = collect(Path(args.root))
    if args.json:
        print(json.dumps(result, ensure_ascii=False, indent=2))
    elif args.md:
        sys.stdout.write(render_md(result, args.top))
    else:
        sys.stdout.write(render_text(result, args.top))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
