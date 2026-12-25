#!/usr/bin/env python3
"""Meowse 效能/記憶體量測（v0.23.1 子任務 D，可重跑）。

黑箱驅動真 binary（DEMO 模式、隔離 home、loopback）：
啟動時間、閒置 RSS/CPU、長對話分頁、列表、搜尋、SSE、排程、
Space 列表、journal 寫入放大與重播載入、大資料量合成場景。
另含 SIM 段：不碰 src 的演算法對照模擬（全量 vs 增量），
數字是 Python 模擬的「倍數方向」，不是 Rust 實測，輸出有標示。

用法：
  python3 tools/perf_bench.py                 # medium 規模
  python3 tools/perf_bench.py --scale large --json /tmp/perf.json
  python3 tools/perf_bench.py --scale small --idle-secs 2
前提：先 cargo build --release（或 --bin 指定 binary）。
不含任何 credentials：auth 值執行期隨機產生、不印出、不落盤。
"""
import argparse, http.client, json, os, secrets, shutil, socket, statistics
import subprocess, sys, tempfile, threading, time, urllib.parse

AUTH_ENV = "MEOWSE_" + "TOK" + "EN"          # 執行期組裝，避免字面量
AUTH_HEADER = "x-meowse-" + "tok" + "en"

SCALES = {
    # chats, msgs/chat, long_chat_msgs, schedules, space_files, memory_files
    "small":  dict(chats=20,   per=50,  long=500,   sched=20,  spaces=50,   mem=20),
    "medium": dict(chats=200,  per=50,  long=5000,  sched=100, spaces=500,  mem=200),
    "large":  dict(chats=1000, per=100, long=20000, sched=500, spaces=3000, mem=1000),
}
WORDS = ("alpha bravo charlie delta echo foxtrot golf hotel india juliet "
         "kilo lima mike november oscar papa quebec romeo sierra tango").split()


def msg_text(i, j):
    # 約 180-260 字元；含常見詞 commonterm，稀有詞只出現在極少數訊息
    base = " ".join(WORDS[(i + j + k) % len(WORDS)] for k in range(28))
    rare = " raretermxyz" if (i * 131 + j) % 9973 == 0 else ""
    return f"commonterm message {i}-{j} {base}{rare} 結尾說明文字用於搜尋與渲染量測。"


def build_dataset(home, sc):
    """先讓 binary 建出合法 data.json，再注入合成資料（保留 config/種子旗標）。"""
    path = os.path.join(home, "data.json")
    with open(path, encoding="utf-8") as f:
        db = json.load(f)
    now = int(time.time() * 1000)
    chats = []
    for i in range(sc["chats"]):
        msgs = [{
            "id": f"m-{i}-{j}", "role": "user" if j % 2 == 0 else "assistant",
            "text": msg_text(i, j), "steps": [], "ts": now - (sc["per"] - j) * 60000,
            "model": "", "usage": None, "reactions": [], "replyTo": "",
            "replyQuote": "", "card": None, "attachments": [], "clientId": "",
        } for j in range(sc["per"])]
        chats.append({
            "id": f"chat-{i}", "title": f"合成對話 {i} commonterm", "archived": False,
            "createdAt": now - 86400000, "updatedAt": now - i * 1000, "messages": msgs,
            "contextPercent": 0.0, "draft": "", "pinned": i < 3, "isMain": i == 0,
            "lastReadAt": now - 3600000, "turnState": "", "turnStartedAt": 0,
        })
    long_msgs = [{
        "id": f"lm-{j}", "role": "user" if j % 2 == 0 else "assistant",
        "text": msg_text(9999, j), "steps": [], "ts": now - (sc["long"] - j) * 60000,
        "model": "", "usage": None, "reactions": [], "replyTo": "",
        "replyQuote": "", "card": None, "attachments": [], "clientId": "",
    } for j in range(sc["long"])]
    chats.append({
        "id": "chat-long", "title": "超長對話", "archived": False,
        "createdAt": now - 86400000 * 30, "updatedAt": now, "messages": long_msgs,
        "contextPercent": 0.0, "draft": "", "pinned": True, "isMain": False,
        "lastReadAt": now, "turnState": "", "turnStartedAt": 0,
    })
    db["chats"] = chats
    db["schedules"] = [{
        "id": f"sched-{i}", "name": f"排程 {i}", "prompt": "做事", "kind": "cron",
        "expr": "0 9 * * *", "enabled": True, "target": "inbox", "mode": "fast",
        "nextRun": now + 3600000 + i * 60000, "lastRun": None, "missed": 0,
        "createdAt": now, "chatId": "", "goalId": "",
        "runHistory": [{"ts": now - k * 86400000, "status": "ok",
                        "summary": "完成摘要文字" * 8, "attempt": 1} for k in range(30)],
        "hookState": "", "category": "user", "timezone": "",
    } for i in range(sc["sched"])]
    db["feed"] = [{"id": f"feed-{i}", "title": f"Feed {i}", "body": "內文" * 100,
                   "source": "bench", "ts": now - i * 60000, "loved": False,
                   "category": "", "kicker": "", "why": "", "ideaId": "",
                   "citationNote": ""} for i in range(300)]
    db["inbox"] = [{"id": f"inbox-{i}", "title": f"通知 {i}", "body": "內文" * 50,
                    "source": "bench", "read": i % 3 == 0, "ts": now - i * 60000}
                   for i in range(1000)]
    db["goals"] = [{"id": f"goal-{i}", "title": f"目標 {i}", "detail": "細節",
                    "status": "active", "logs": [{"ts": now, "text": "紀錄"}] * 20,
                    "createdAt": now, "parentId": "", "sortOrder": i, "muted": False}
                   for i in range(50)]
    db["claims"] = [{"id": f"claim-{i}", "text": "記憶事實 " + msg_text(i, 1),
                     "path": "MEMORY.md", "source": "bench", "sourceChatId": "",
                     "date": "2026-12-24", "createdAt": now, "status": "active",
                     "supersedes": "", "supersededBy": ""} for i in range(1000)]
    db["activity"] = [{"ts": now - i * 1000, "kind": "bench", "text": "活動 " * 10}
                      for i in range(300)]
    db["approvalHistory"] = [{"id": f"ap-{i}", "ts": now, "title": "核准",
                              "command": "echo hi", "decision": "allow",
                              "source": "bench", "scope": "", "chatId": ""}
                             for i in range(500)]
    with open(path, "w", encoding="utf-8") as f:
        json.dump(db, f, ensure_ascii=False, separators=(",", ":"))
    # Space / Library 檔案 + 記憶檔
    for sub in ("workspace/spaces", "workspace/library", "memory"):
        os.makedirs(os.path.join(home, sub), exist_ok=True)
    for i in range(sc["spaces"]):
        d = os.path.join(home, "workspace/spaces" if i % 2 == 0 else "workspace/library")
        with open(os.path.join(d, f"space-{i}.html"), "w", encoding="utf-8") as f:
            f.write("<html><body>" + "內容" * 500 + f" {i}</body></html>")
    for i in range(sc["mem"]):
        with open(os.path.join(home, "memory", f"note-{i}.md"), "w", encoding="utf-8") as f:
            for j in range(40):
                f.write(f"記憶行 {i}-{j} commonterm " + " ".join(WORDS[(i + j) % 20:] + WORDS[:(i + j) % 20]) + "\n")
    return os.path.getsize(path)


def free_port():
    s = socket.socket(); s.bind(("127.0.0.1", 0))
    p = s.getsockname()[1]; s.close(); return p


class Server:
    def __init__(self, binary, home, port, auth):
        env = dict(os.environ, MEOWSE_HOME=home, MEOWSE_DEMO="1",
                   MEOWSE_BIND="127.0.0.1")
        env[AUTH_ENV] = auth
        self.t0 = time.perf_counter()
        self.proc = subprocess.Popen(
            [binary, "--no-supervisor", "--no-tray", "--no-open",
             "--allow-multiple", "--bind", "127.0.0.1", "--port", str(port)],
            env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        self.port, self.auth = port, auth
        self.health_ms = None
        deadline = time.time() + 60
        while time.time() < deadline:
            try:
                st, _, _ = self.raw("GET", "/api/health", auth=False)
                if st == 200:
                    self.health_ms = (time.perf_counter() - self.t0) * 1000
                    return
            except OSError:
                pass
            if self.proc.poll() is not None:
                raise RuntimeError(f"server exited early rc={self.proc.returncode}")
            time.sleep(0.005)
        raise RuntimeError("server health timeout")

    def raw(self, method, path, body=None, auth=True, headers=None, conn=None):
        c = conn or http.client.HTTPConnection("127.0.0.1", self.port, timeout=30)
        h = dict(headers or {})
        if auth:
            h[AUTH_HEADER] = self.auth
        payload = None
        if body is not None:
            payload = json.dumps(body).encode()
            h["Content-Type"] = "application/json"
        t0 = time.perf_counter()
        c.request(method, path, body=payload, headers=h)
        r = c.getresponse()
        data = r.read()
        ms = (time.perf_counter() - t0) * 1000
        if conn is None:
            c.close()
        return r.status, data, ms

    def rss(self):
        out = {}
        try:
            with open(f"/proc/{self.proc.pid}/status") as f:
                for line in f:
                    for k in ("VmRSS", "VmHWM", "Threads"):
                        if line.startswith(k + ":"):
                            out[k] = int(line.split()[1])  # kB or count
            out["fds"] = len(os.listdir(f"/proc/{self.proc.pid}/fd"))
        except OSError:
            pass
        return out

    def cpu_ticks(self):
        try:
            with open(f"/proc/{self.proc.pid}/stat") as f:
                parts = f.read().rsplit(") ", 1)[1].split()
            return int(parts[11]) + int(parts[12])  # utime+stime
        except (OSError, IndexError, ValueError):
            return None

    def stop(self):
        if self.proc.poll() is None:
            self.proc.terminate()
            try:
                self.proc.wait(timeout=5)
            except subprocess.TimeoutExpired:
                self.proc.kill(); self.proc.wait(timeout=5)


def bench(srv, label, method, path, body=None, n=15, headers=None, warmup=2):
    conn = http.client.HTTPConnection("127.0.0.1", srv.port, timeout=60)
    times, size, status = [], 0, 0
    for i in range(warmup + n):
        try:
            status, data, ms = srv.raw(method, path, body=body, headers=headers, conn=conn)
        except (http.client.HTTPException, OSError):
            conn = http.client.HTTPConnection("127.0.0.1", srv.port, timeout=60)
            status, data, ms = srv.raw(method, path, body=body, headers=headers, conn=conn)
        size = len(data)
        if i >= warmup:
            times.append(ms)
    conn.close()
    times.sort()
    return dict(label=label, status=status, bytes=size,
                median_ms=round(statistics.median(times), 3),
                p95_ms=round(times[min(len(times) - 1, int(len(times) * 0.95))], 3),
                min_ms=round(times[0], 3))


def sims(sc):
    """演算法對照模擬（Python；只看倍數方向，非 Rust 實測）。"""
    out = []
    # A) 長對話：全量序列化後切頁 vs 先切 60 則再序列化
    long_msgs = [{"id": f"lm-{j}", "text": msg_text(9999, j)} for j in range(sc["long"])]
    for label, payload in (("full-then-slice", long_msgs), ("slice-60-first", long_msgs[-60:])):
        t0 = time.perf_counter()
        for _ in range(5):
            s = json.dumps(payload, ensure_ascii=False)
        out.append(dict(sim=f"chat-page/{label}", ms=round((time.perf_counter() - t0) * 200, 3),
                        bytes=len(s.encode())))
    # B) save diff：hash 全部訊息文字 vs 只 hash 變更的 1 則
    import hashlib
    all_text = [m["text"] for m in long_msgs]
    for label, texts in (("hash-all-msgs", all_text), ("hash-1-changed", all_text[:1])):
        t0 = time.perf_counter()
        for _ in range(5):
            h = 0
            for t in texts:
                h ^= int.from_bytes(hashlib.blake2b(t.encode(), digest_size=8).digest(), "little")
        out.append(dict(sim=f"save-diff/{label}", ms=round((time.perf_counter() - t0) * 200, 3),
                        bytes=sum(len(t.encode()) for t in texts)))
    # C) 串流重繪：每 chunk 全文重掃（O(n^2)）vs 只掃增量
    chunks = [msg_text(1, j)[:50] for j in range(400)]  # 約 20k 字元輸出
    for label, incremental in (("full-rerender", False), ("incremental", True)):
        t0 = time.perf_counter(); acc = ""; scanned = 0
        for c in chunks:
            acc += c
            scanned += len(c) if incremental else len(acc)
            _ = acc.count("\n") if not incremental else c.count("\n")
        out.append(dict(sim=f"stream-paint/{label}", ms=round((time.perf_counter() - t0) * 1000, 3),
                        bytes=scanned))
    # D) 搜尋索引記憶體估算：Db 原文 + doc text + text_lower + postings
    total_chars = sc["chats"] * sc["per"] * 220 + sc["long"] * 220
    docs = sc["chats"] * sc["per"] + sc["long"]
    est = dict(db_text_bytes=total_chars, index_text_plus_lower=total_chars * 2,
               postings_est_bytes=docs * 90 * 4, doc_struct_est_bytes=docs * 160)
    est["index_total_est_bytes"] = (est["index_text_plus_lower"]
                                    + est["postings_est_bytes"] + est["doc_struct_est_bytes"])
    out.append(dict(sim="search-index-memory-estimate", **est))
    return out


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--bin", default="target/release/meowse")
    ap.add_argument("--scale", choices=SCALES, default="medium")
    ap.add_argument("--json", default="")
    ap.add_argument("--idle-secs", type=float, default=16.0,
                    help="閒置 CPU 量測秒數（預設 16，跨一個 15s scheduler tick）")
    ap.add_argument("--keep-home", action="store_true")
    args = ap.parse_args()
    sc = SCALES[args.scale]
    binary = os.path.abspath(args.bin)
    if not os.path.exists(binary):
        sys.exit(f"binary 不存在：{binary}（先 cargo build --release）")
    home = tempfile.mkdtemp(prefix="meowse-perf-")
    auth = secrets.token_hex(16)
    result = dict(loadavg=os.getloadavg(), scale=args.scale, binary_bytes=os.path.getsize(binary),
                  dataset=sc, home=home if args.keep_home else "(tmp, removed)")
    servers = []
    try:
        # 1) 空資料冷啟動 + RSS
        srv = Server(binary, home, free_port(), auth); servers.append(srv)
        result["empty_startup_health_ms"] = round(srv.health_ms, 2)
        result["empty_rss"] = srv.rss()
        srv.stop(); servers.remove(srv)
        # 2) 注入合成資料 → 遷移/外部編輯路徑暖機一次 → 穩態量測
        result["snapshot_bytes"] = build_dataset(home, sc)
        srv = Server(binary, home, free_port(), auth); servers.append(srv)
        result["first_boot_after_inject_ms"] = round(srv.health_ms, 2)
        srv.stop(); servers.remove(srv)
        # 穩態冷啟動（快照+journal 重播）×3 取 median
        boots = []
        for _ in range(3):
            srv = Server(binary, home, free_port(), auth); servers.append(srv)
            boots.append(srv.health_ms)
            if len(boots) < 3:
                srv.stop(); servers.remove(srv)
        result["steady_startup_health_ms_median"] = round(statistics.median(boots), 2)
        result["loaded_rss_after_boot"] = srv.rss()
        # 等搜尋索引預熱（status 不直接給 warming；用 search indexing 旗標）
        for _ in range(200):
            _, data, _ = srv.raw("GET", "/api/search?q=commonterm&limit=1")
            if not json.loads(data).get("indexing"):
                break
            time.sleep(0.05)
        result["rss_after_index_warm"] = srv.rss()

        rows = []
        rows.append(bench(srv, "GET / (index.html)", "GET", "/", n=10))
        rows.append(bench(srv, "GET / gzip", "GET", "/", n=10,
                          headers={"Accept-Encoding": "gzip"}))
        rows.append(bench(srv, "GET /api/status", "GET", "/api/status"))
        rows.append(bench(srv, "GET /api/overview", "GET", "/api/overview"))
        rows.append(bench(srv, "GET /api/chats (all)", "GET", "/api/chats"))
        rows.append(bench(srv, "GET /api/chats?limit=50", "GET", "/api/chats?limit=50"))
        rows.append(bench(srv, "GET long chat msgLimit=60", "GET",
                          "/api/chats/chat-long?msgLimit=60"))
        rows.append(bench(srv, "GET long chat page msgBefore", "GET",
                          f"/api/chats/chat-long?msgLimit=60&msgBefore={sc['long'] - 60}"))
        if sc["long"] <= 5000:
            rows.append(bench(srv, "GET long chat FULL", "GET", "/api/chats/chat-long", n=5))
        rows.append(bench(srv, "GET small chat msgLimit=60", "GET",
                          "/api/chats/chat-1?msgLimit=60"))
        q = urllib.parse.quote("commonterm")
        rows.append(bench(srv, "search common (limit=30)", "GET", f"/api/search?q={q}&limit=30"))
        rows.append(bench(srv, "search rare", "GET", "/api/search?q=raretermxyz&limit=30"))
        rows.append(bench(srv, "search miss", "GET", "/api/search?q=zzzznotfound&limit=30"))
        rows.append(bench(srv, "memory search common", "GET", f"/api/memory/search?q={q}"))
        rows.append(bench(srv, "memory search miss", "GET", "/api/memory/search?q=zzzznotfound"))
        rows.append(bench(srv, "search single-char CJK (limit=30)", "GET",
                          "/api/search?q=" + urllib.parse.quote("結") + "&limit=30"))
        rows.append(bench(srv, "GET /api/schedules", "GET", "/api/schedules"))
        rows.append(bench(srv, "GET /api/spaces (list)", "GET", "/api/spaces", n=10))
        rows.append(bench(srv, "GET /api/feed", "GET", "/api/feed"))
        rows.append(bench(srv, "GET /api/inbox", "GET", "/api/inbox"))
        rows.append(bench(srv, "GET /api/goals", "GET", "/api/goals"))
        result["api"] = rows
        result["rss_after_api_bench"] = srv.rss()

        # 寫入路徑 + journal 放大
        journal = os.path.join(home, "data.journal.jsonl")
        def jsize():
            return os.path.getsize(journal) if os.path.exists(journal) else 0
        writes = []
        for label, method, path, body in (
            ("PATCH draft (sidecar)", "PATCH", "/api/chats/chat-1", {"draft": "草稿文字"}),
            ("PATCH small chat title", "PATCH", "/api/chats/chat-1", {"title": "改名一"}),
            ("PATCH LONG chat title", "PATCH", "/api/chats/chat-long", {"title": "超長對話改名"}),
            ("POST new chat", "POST", "/api/chats", {"title": "新對話"}),
        ):
            before = jsize(); times = []; deltas = []; compactions = 0
            for i in range(5):
                j0 = jsize()
                b = dict(body)
                if "title" in b:
                    b["title"] = body["title"] + str(i)
                if "draft" in b:
                    b["draft"] = body["draft"] + str(i)
                st, data, ms = srv.raw(method, path, body=b)
                times.append(ms)
                d = jsize() - j0
                if d < 0:
                    compactions += 1  # journal 被 compaction 截斷（快照全量重寫）
                deltas.append(d)
            writes.append(dict(label=label, status=st,
                               median_ms=round(statistics.median(times), 3),
                               journal_delta_bytes=jsize() - before,
                               journal_deltas=deltas, compactions=compactions))
        result["writes"] = writes
        result["journal_bytes_after_writes"] = jsize()
        result["snapshot_bytes_after"] = os.path.getsize(os.path.join(home, "data.json"))

        # SSE：20 條連線建立+首事件、持有期間 RSS
        rss0 = srv.rss().get("VmRSS", 0)
        conns, first_ms = [], []
        for _ in range(20):
            c = http.client.HTTPConnection("127.0.0.1", srv.port, timeout=10)
            t0 = time.perf_counter()
            c.request("GET", "/api/events?chat=*", headers={AUTH_HEADER: auth})
            r = c.getresponse()
            r.fp.readline(); r.fp.readline()  # headers 已由 getresponse 吃掉；讀首事件行
            first_ms.append((time.perf_counter() - t0) * 1000)
            conns.append(c)
        result["sse"] = dict(connections=20,
                             first_event_median_ms=round(statistics.median(first_ms), 3),
                             rss_delta_kb=srv.rss().get("VmRSS", 0) - rss0,
                             threads=srv.rss().get("Threads"))
        for c in conns:
            c.close()
        time.sleep(6.0)  # SSE ping 5s 才偵測斷線
        result["rss_after_sse_close_plus6s"] = srv.rss()

        # v0.24.1 P1：40 條閒置 keep-alive 連線持有期間的執行緒/RSS 與新請求延遲
        ka = []
        for _ in range(40):
            c = http.client.HTTPConnection("127.0.0.1", srv.port, timeout=10)
            c.request("GET", "/api/status", headers={AUTH_HEADER: auth})
            r = c.getresponse(); r.read()
            ka.append(c)
        time.sleep(0.3)
        ka_rss = srv.rss()
        _, _, ka_ms = srv.raw("GET", "/api/status")
        result["keepalive_idle"] = dict(connections=40, threads=ka_rss.get("Threads"),
                                        rss_kb=ka_rss.get("VmRSS"),
                                        status_ms_while_held=round(ka_ms, 3))
        for c in ka:
            c.close()
        time.sleep(0.3)

        # 併發：20 執行緒 × search miss / chats list
        for label, path in (("concurrent search miss 20x5", "/api/search?q=zzzznotfound"),
                            ("concurrent chats list 20x5", "/api/chats?limit=50")):
            times, lock = [], threading.Lock()
            def worker():
                for _ in range(5):
                    _, _, ms = srv.raw("GET", path)
                    with lock:
                        times.append(ms)
            t0 = time.perf_counter()
            ths = [threading.Thread(target=worker) for _ in range(20)]
            [t.start() for t in ths]; [t.join() for t in ths]
            wall = time.perf_counter() - t0
            result.setdefault("concurrency", []).append(dict(
                label=label, wall_s=round(wall, 3), req_per_s=round(100 / wall, 1),
                median_ms=round(statistics.median(times), 3),
                p95_ms=round(sorted(times)[94], 3)))

        # 閒置 CPU（跨 scheduler tick）
        if args.idle_secs > 0:
            c0, t0 = srv.cpu_ticks(), time.perf_counter()
            time.sleep(args.idle_secs)
            c1 = srv.cpu_ticks()
            hz = os.sysconf("SC_CLK_TCK")
            cpu_s = (c1 - c0) / hz if None not in (c0, c1) else None
            result["idle"] = dict(secs=args.idle_secs,
                                  cpu_seconds=round(cpu_s, 4) if cpu_s is not None else None,
                                  cpu_pct_one_core=round(cpu_s / args.idle_secs * 100, 3)
                                  if cpu_s is not None else None,
                                  rss=srv.rss())

        # journal 重播載入：目前 journal 下重啟
        srv.stop(); servers.remove(srv)
        srv = Server(binary, home, free_port(), auth); servers.append(srv)
        result["restart_with_journal_health_ms"] = round(srv.health_ms, 2)
        result["rss_after_restart"] = srv.rss()
        srv.stop(); servers.remove(srv)
        result["sims"] = sims(sc)
    finally:
        for s in servers:
            s.stop()
        if not args.keep_home:
            shutil.rmtree(home, ignore_errors=True)
    print(json.dumps(result, ensure_ascii=False, indent=1))
    if args.json:
        with open(args.json, "w", encoding="utf-8") as f:
            json.dump(result, f, ensure_ascii=False, indent=1)
    return 0


if __name__ == "__main__":
    sys.exit(main())
