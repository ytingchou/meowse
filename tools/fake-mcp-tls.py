#!/usr/bin/env python3
"""Fake MCP server for Meowse v0.8 tests: tools + resources + prompts.

Modes:
  fake-mcp-tls.py stdio
  fake-mcp-tls.py http <port>
  fake-mcp-tls.py https <port> <cert-pem-path> <key-pem-path>

Certificate material is always supplied by the caller at runtime
(tests generate it with openssl into a temp dir); nothing is embedded
in this file. Implements MCP 2025-03-26 initialize / tools/list /
tools/call / resources/list / resources/templates/list / resources/read /
prompts/list / prompts/get.
"""
import json
import ssl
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
    }
]

RESOURCES = [
    {
        "uri": "fake://docs/readme",
        "name": "readme",
        "description": "假文件資源",
        "mimeType": "text/plain",
    },
    {
        "uri": "fake://docs/big",
        "name": "big",
        "description": "過長文字資源（測截斷）",
        "mimeType": "text/plain",
    },
]

TEMPLATES = [
    {
        "uriTemplate": "fake://docs/{name}",
        "name": "doc-by-name",
        "description": "依名稱取文件",
        "mimeType": "text/plain",
    }
]

PROMPTS = [
    {
        "name": "summarize",
        "description": "摘要提示範本",
        "arguments": [
            {"name": "topic", "description": "主題", "required": True}
        ],
    }
]


def handle(msg):
    method = msg.get("method", "")
    mid = msg.get("id")
    if mid is None:
        return None
    params = msg.get("params", {}) or {}
    if method == "initialize":
        result = {
            "protocolVersion": "2025-03-26",
            "capabilities": {"tools": {}, "resources": {}, "prompts": {}},
            "serverInfo": {"name": "fake-mcp-tls", "version": "0.1.0"},
        }
    elif method == "tools/list":
        result = {"tools": TOOLS}
    elif method == "tools/call":
        args = params.get("arguments", {}) or {}
        result = {
            "content": [
                {"type": "text", "text": f"找到與「{args.get('query', '')}」相關的 issue"}
            ],
            "isError": False,
        }
    elif method == "resources/list":
        result = {"resources": RESOURCES}
    elif method == "resources/templates/list":
        result = {"resourceTemplates": TEMPLATES}
    elif method == "resources/read":
        uri = params.get("uri", "")
        if uri == "fake://docs/readme":
            text = "這是假文件內容：MCP resources 往返成功。"
        elif uri == "fake://docs/big":
            text = "長" * 5000
        else:
            return {
                "jsonrpc": "2.0",
                "id": mid,
                "error": {"code": -32002, "message": f"resource not found: {uri}"},
            }
        result = {
            "contents": [{"uri": uri, "mimeType": "text/plain", "text": text}]
        }
    elif method == "prompts/list":
        result = {"prompts": PROMPTS}
    elif method == "prompts/get":
        name = params.get("name", "")
        args = params.get("arguments", {}) or {}
        if name != "summarize":
            return {
                "jsonrpc": "2.0",
                "id": mid,
                "error": {"code": -32602, "message": f"unknown prompt {name}"},
            }
        result = {
            "description": "摘要提示",
            "messages": [
                {
                    "role": "user",
                    "content": {
                        "type": "text",
                        "text": f"請摘要主題：{args.get('topic', '')}",
                    },
                }
            ],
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
        data = json.dumps(resp, ensure_ascii=False).encode("utf-8")
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        if msg.get("method") == "initialize":
            self.send_header("Mcp-Session-Id", "fake-tls-session")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)


def run_http(port, cert_path=None, key_path=None):
    server = HTTPServer(("127.0.0.1", port), Handler)
    if cert_path:
        ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        ctx.minimum_version = ssl.TLSVersion.TLSv1_2
        ctx.load_cert_chain(certfile=cert_path, keyfile=key_path)
        server.socket = ctx.wrap_socket(server.socket, server_side=True)
    server.serve_forever()


if __name__ == "__main__":
    mode = sys.argv[1] if len(sys.argv) > 1 else "stdio"
    if mode == "http":
        run_http(int(sys.argv[2]) if len(sys.argv) > 2 else 18081)
    elif mode == "https":
        run_http(int(sys.argv[2]), sys.argv[3], sys.argv[4])
    else:
        run_stdio()
