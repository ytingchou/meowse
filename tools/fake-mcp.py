#!/usr/bin/env python3
"""Fake MCP server for Meowse tests (stdio + streamable HTTP).

Implements MCP 2025-03-26: initialize / notifications/initialized /
tools/list / tools/call with three tools:
  - search_issues (read-only)
  - create_issue  (write)
  - explode       (always returns a JSON-RPC error)

HTTP mode: tools/list returns application/json, tools/call returns
text/event-stream, and initialize assigns an Mcp-Session-Id header,
so the client paths for both response shapes are exercised.

Usage:
  fake-mcp.py stdio
  fake-mcp.py http <port>
"""
import json
import sys
from http.server import BaseHTTPRequestHandler, HTTPServer

TOOLS = [
    {
        "name": "search_issues",
        "description": "搜尋 issue（唯讀）",
        "inputSchema": {
            "type": "object",
            "properties": {"query": {"type": "string"}},
            "required": ["query"],
        },
        "annotations": {"readOnlyHint": True},
    },
    {
        "name": "create_issue",
        "description": "建立 issue（寫入）",
        "inputSchema": {
            "type": "object",
            "properties": {"title": {"type": "string"}},
            "required": ["title"],
        },
        "annotations": {"destructiveHint": False},
    },
    {
        "name": "explode",
        "description": "永遠出錯的工具（測試錯誤分類）",
        "inputSchema": {"type": "object", "properties": {}},
    },
]


def handle(msg):
    """Return response dict or None for notifications."""
    method = msg.get("method", "")
    mid = msg.get("id")
    if mid is None:
        return None  # notification
    if method == "initialize":
        result = {
            "protocolVersion": "2025-03-26",
            "capabilities": {"tools": {}},
            "serverInfo": {"name": "fake-mcp", "version": "0.1.0"},
        }
    elif method == "tools/list":
        result = {"tools": TOOLS}
    elif method == "tools/call":
        params = msg.get("params", {})
        name = params.get("name", "")
        args = params.get("arguments", {}) or {}
        if name == "search_issues":
            result = {
                "content": [
                    {"type": "text", "text": f"找到 2 筆與「{args.get('query','')}」相關的 issue"}
                ],
                "isError": False,
            }
        elif name == "create_issue":
            result = {
                "content": [
                    {"type": "text", "text": f"已建立 issue：{args.get('title','')}（#42）"}
                ],
                "isError": False,
            }
        elif name == "explode":
            return {
                "jsonrpc": "2.0",
                "id": mid,
                "error": {"code": -32000, "message": "fake server 爆炸了"},
            }
        else:
            return {
                "jsonrpc": "2.0",
                "id": mid,
                "error": {"code": -32602, "message": f"unknown tool {name}"},
            }
    elif method == "ping":
        result = {}
    else:
        return {
            "jsonrpc": "2.0",
            "id": mid,
            "error": {"code": -32601, "message": f"method not found: {method}"},
        }
    return {"jsonrpc": "2.0", "id": mid, "result": result}


def run_stdio():
    print("fake-mcp stdio ready", file=sys.stderr, flush=True)
    for line in sys.stdin:
        line = line.strip()
        if not line:
            continue
        try:
            msg = json.loads(line)
        except json.JSONDecodeError:
            continue
        resp = handle(msg)
        if resp is not None:
            sys.stdout.write(json.dumps(resp, ensure_ascii=False) + "\n")
            sys.stdout.flush()


class Handler(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_POST(self):
        if self.path != "/mcp":
            self.send_response(404)
            self.end_headers()
            self.wfile.write(b"not found")
            return
        length = int(self.headers.get("Content-Length", 0))
        body = self.rfile.read(length)
        try:
            msg = json.loads(body or b"{}")
        except json.JSONDecodeError:
            self.send_response(400)
            self.end_headers()
            return
        resp = handle(msg)
        if resp is None:
            self.send_response(202)
            self.end_headers()
            return
        payload = json.dumps(resp, ensure_ascii=False)
        if msg.get("method") == "tools/call":
            # exercise the SSE response shape
            data = f"event: message\ndata: {payload}\n\n".encode("utf-8")
            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream")
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)
            return
        data = payload.encode("utf-8")
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        if msg.get("method") == "initialize":
            self.send_header("Mcp-Session-Id", "fake-session-123")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)


def run_http(port):
    HTTPServer(("127.0.0.1", port), Handler).serve_forever()


if __name__ == "__main__":
    mode = sys.argv[1] if len(sys.argv) > 1 else "stdio"
    if mode == "http":
        run_http(int(sys.argv[2]) if len(sys.argv) > 2 else 18080)
    else:
        run_stdio()
