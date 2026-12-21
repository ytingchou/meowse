#!/usr/bin/env python3
"""fake-pi.py -- simulate the Pi Coding Agent RPC protocol for Meowse dev/tests.

Protocol: JSONL over stdin/stdout, one JSON object per line, LF (``\\n``)
separated.  Framing note: a ``text_delta`` segment deliberately contains a
U+2028 LINE SEPARATOR character.  Consumers must split the stream on LF
only, never on Unicode line boundaries, or that segment will corrupt the
framing.

Usage:
    python3 tools/fake-pi.py

Then send one JSON command per line, e.g.::

    {"id": "1", "type": "get_state"}
    {"id": "2", "type": "prompt", "message": "你好"}
    {"id": "3", "type": "prompt", "message": "做一件危險的事"}
    {"type": "extension_ui_response", "id": "help-1", "confirmed": true}

The dangerous prompt pauses after emitting ``extension_ui_request`` and
waits (via a main-loop state machine, so stdin stays readable and other
commands such as ``abort``/``get_state`` are still answered) for the
matching ``extension_ui_response`` before finishing the turn.

No third-party packages.  Nothing is ever really executed: the ``bash``
command only echoes.
"""

import json
import os
import re
import shlex
import sys
import time
import urllib.request

MODELS = [
    {
        "provider": "fake",
        "id": "fake-opus-5.5",
        "name": "Fake Opus 5.5",
        "reasoning": True,
        "contextWindow": 200000,
    },
    {
        "provider": "fake",
        "id": "fake-sonnet-5.5",
        "name": "Fake Sonnet 5.5",
        "reasoning": True,
        "contextWindow": 200000,
    },
]

# The model reported by get_state (subset shape, per spec).
DEFAULT_STATE_MODEL = {
    "provider": "fake",
    "id": "fake-sonnet-5.5",
    "name": "Fake Sonnet 5.5",
}

DANGEROUS_COMMAND = "rm -rf /tmp/demo"
CONFIRM_ID = "help-1"


def emit(obj):
    """Write one JSON object as a single LF-terminated line and flush."""
    sys.stdout.write(json.dumps(obj, ensure_ascii=False) + "\n")
    sys.stdout.flush()


class FakePi:
    def __init__(self):
        self.model = dict(DEFAULT_STATE_MODEL)
        self.thinking_level = "medium"
        self.message_count = 0
        self.session_name = None
        self.auto_compaction = True
        self.auto_retry = True
        # When a dangerous prompt is waiting for extension_ui_response,
        # this holds everything needed to finish the turn:
        # {"user_message": str, "segments_before": [str, ...]}
        self.pending_confirm = None

    # ------------------------------------------------------------------
    # helpers
    # ------------------------------------------------------------------
    def respond(self, cmd, success=True, data=None, error=None):
        resp = {"type": "response", "command": cmd.get("type"), "success": success}
        if cmd.get("id") is not None:
            resp = {"id": cmd["id"], **resp}
        if data is not None:
            resp["data"] = data
        if error is not None:
            resp["error"] = error
        emit(resp)

    def find_model(self, provider, model_id):
        for model in MODELS:
            if model["id"] == model_id and (
                provider is None or model["provider"] == provider
            ):
                return model
        return None

    # ------------------------------------------------------------------
    # prompt turn emission
    # ------------------------------------------------------------------
    def emit_text_delta(self, delta, accumulated):
        emit(
            {
                "type": "message_update",
                "message": {
                    "role": "assistant",
                    "content": [{"type": "text", "text": accumulated}],
                },
                "assistantMessageEvent": {
                    "type": "text_delta",
                    "contentIndex": 0,
                    "delta": delta,
                },
                "delta": delta,
            }
        )

    def handle_prompt(self, cmd):
        user_message = (
            cmd.get("message") or cmd.get("prompt") or cmd.get("text") or ""
        )
        if not isinstance(user_message, str):
            user_message = str(user_message)

        # Response first, then the event stream.
        self.respond(cmd)

        emit({"type": "agent_start"})
        emit({"type": "turn_start"})
        emit(
            {
                "type": "message_start",
                "message": {"role": "assistant", "content": []},
            }
        )

        summary = user_message.strip()
        if len(summary) > 60:
            summary = summary[:60] + "…"
        intro = "收到你的訊息：「%s」。我來處理。" % summary


        # v0.7: slow marker for subagent true-Stop test (killed before reply)
        if "[[meowse-slow]]" in user_message:
            time.sleep(30)
            self.emit_text_delta("slow done", "slow done")
            self._emit_turn_tail("slow done")
            return

        # v0.16.4: 處理中狀態殘留三情境（agent_end 後狀態必清）
        if "[[meowse-end-no-settled]]" in user_message:
            self.emit_text_delta("完成回覆", "完成回覆")
            emit({"type": "message_end", "message": {
                "role": "assistant",
                "content": [{"type": "text", "text": "完成回覆"}],
                "stopReason": "stop"}})
            emit({"type": "agent_end", "messages": [], "willRetry": False})
            return
        if "[[meowse-end-queue-stuck]]" in user_message:
            emit({"type": "queue_update", "steering": [], "followUp": ["排隊訊息"]})
            self.emit_text_delta("佇列卡住回覆", "佇列卡住回覆")
            emit({"type": "agent_end", "messages": [], "willRetry": False})
            return
        if "[[meowse-end-will-retry]]" in user_message:
            emit({"type": "agent_end", "messages": [], "willRetry": True})
            emit({"type": "agent_start"})
            self.emit_text_delta("重試後回覆", "重試後回覆")
            emit({"type": "agent_end", "messages": [], "willRetry": False})
            return

        # v0.16.2: provider 錯誤三情境（錯誤浮現測試；舊版 UI 只剩空文字）
        if "[[meowse-err-message-end]]" in user_message:
            msg = {"role": "assistant", "content": [],
                   "stopReason": "error",
                   "errorMessage": "fake provider 拒絕工具 schema：tools[0].parameters 不合法（模擬）"}
            emit({"type": "message_end", "message": msg})
            emit({"type": "agent_end", "messages": [msg], "willRetry": False})
            emit({"type": "agent_settled"})
            return
        if "[[meowse-err-assistant-event]]" in user_message:
            emit({"type": "message_update",
                  "assistantMessageEvent": {
                      "type": "error", "reason": "error",
                      "error": {"role": "assistant", "content": [],
                                "stopReason": "error",
                                "errorMessage": "fake provider 連線失敗：upstream 502（模擬）"}}})
            # message_end 只帶 stopReason 不帶 errorMessage：
            # 具體錯誤不應被泛型訊息覆蓋
            emit({"type": "message_end", "message": {
                "role": "assistant", "content": [], "stopReason": "error"}})
            emit({"type": "agent_end", "messages": [], "willRetry": False})
            emit({"type": "agent_settled"})
            return
        if "[[meowse-err-agent-end]]" in user_message:
            emit({"type": "agent_end", "messages": [
                {"role": "user", "content": "hi"},
                {"role": "assistant", "content": [],
                 "stopReason": "error",
                 "errorMessage": "fake provider 額度不足：quota exceeded（模擬）"}],
                "willRetry": False})
            emit({"type": "agent_settled"})
            return
        if "[[meowse-err-partial]]" in user_message:
            self.emit_text_delta("這是部分回覆，", "這是部分回覆，")
            emit({"type": "message_end", "message": {
                "role": "assistant",
                "content": [{"type": "text", "text": "這是部分回覆，"}],
                "stopReason": "error",
                "errorMessage": "fake provider 中途斷線（模擬）"}})
            emit({"type": "agent_end", "messages": [], "willRetry": False})
            emit({"type": "agent_settled"})
            return
        # v0.6: Meowse 主動/工具標記（模擬 extension 工具呼叫與主動 prompt）
        if "[[meowse-fail]]" in user_message:
            emit({"type": "error", "error": "fake-pi 模擬失敗（[[meowse-fail]]）"})
            emit({"type": "agent_end", "messages": [], "willRetry": False})
            emit({"type": "agent_settled"})
            return
        tool_m = re.search(r"\[\[meowse-tool:([a-z_]+):(\{.*?\})\]\]", user_message, re.S)
        if tool_m:
            tool_name, args_json = tool_m.group(1), tool_m.group(2)
            emit({"type": "tool_execution_start", "toolCallId": "call-tool",
                  "toolName": tool_name, "args": json.loads(args_json)})
            result_text = ""
            is_error = False
            try:
                base = os.environ.get("MEOWSE_API", "").rstrip("/")
                if not base:
                    raise RuntimeError("MEOWSE_API 未設定")
                req = urllib.request.Request(
                    base + "/api/agent/tools",
                    data=json.dumps({
                        "tool": tool_name,
                        "arguments": json.loads(args_json),
                        "chatId": os.environ.get("MEOWSE_CHAT_ID", ""),
                        "background": os.environ.get("MEOWSE_BACKGROUND") == "1",
                    }).encode(),
                    headers={"Content-Type": "application/json",
                             "x-meowse-token": os.environ.get("MEOWSE_TOKEN", "")},
                    method="POST",
                )
                with urllib.request.urlopen(req, timeout=30) as resp:
                    result_text = resp.read().decode()
            except Exception as e:  # noqa: BLE001 - fake 回報錯誤即可
                is_error = True
                body = ""
                if hasattr(e, "read"):
                    try:
                        body = e.read().decode()
                    except Exception:
                        body = ""
                result_text = body or str(e)
            emit({"type": "tool_execution_end", "toolCallId": "call-tool",
                  "toolName": tool_name, "isError": is_error,
                  "result": {"content": [{"type": "text", "text": result_text[:500]}]}})
            reply = "工具 %s 結果：%s" % (tool_name, result_text[:800])
            self.emit_text_delta(reply, reply)
            self._emit_turn_tail(reply)
            return
        canned = None
        if "[MEOWSE_IDEAS]" in user_message:
            canned = ("整理記憶筆記｜把 MEMORY.md 去重並分主題\n"
                      "建立晨報排程｜每天早上整理目標與待辦\n"
                      "盤點 Library 檔案｜找出可封存的舊成果")
        elif "[MEOWSE_EXTRACT]" in user_message:
            canned = ("- 使用者喜歡烏龍茶（fake 萃取）\n"
                      "- 使用者決定每週五做回顧（fake 萃取）")
        elif "[MEOWSE_QUIET_REVIEW]" in user_message:
            canned = ("- 事實：使用者喜歡烏龍茶（fake 回顧）\n"
                      "- 待跟進：確認下週回顧時間")
        elif "[MEOWSE_PATROL]" in user_message:
            canned = "巡邏發現變化：請看 Inbox 說明（fake 巡邏回覆）。"
        elif "[MEOWSE_SEMANTIC_TIDY]" in user_message:
            # v0.10 語意整理 canned：引用 prompt 裡 MEMORY.md 的 bullet 原文
            # 做合併示範（找含「烏龍茶」的兩條不同 bullet，keep 第一條）
            bullets = []
            in_mem = False
            for line in user_message.splitlines():
                if line.startswith("--- MEMORY.md"):
                    in_mem = True
                    continue
                if line.startswith("--- ") and in_mem:
                    break
                if in_mem and line.strip().startswith("- "):
                    t = line.strip()[2:].split("<!--")[0].strip()
                    bullets.append(t)
            tea = [b for b in bullets if "烏龍茶" in b]
            merges = []
            if len(tea) >= 2:
                merges = [{"keep": tea[0], "remove": tea[1:]}]
            canned = json.dumps({
                "merges": merges,
                "contradictions": [],
                "preferences": ["使用者偏好繁體中文回覆（fake 語意萃取）"],
                "relationships": [{"name": "小明", "relation": "同事",
                                   "note": "常一起討論半導體（fake 語意萃取）"}],
                "alignment": "直接實用、先給結論（fake 語意合成）",
            }, ensure_ascii=False)
        elif "[MEOWSE_FEED]" in user_message:
            canned = "今日 Feed（fake）：依 brief 與口味整理的重點，無捏造來源。"
        if canned is not None:
            self.emit_text_delta(canned, canned)
            self._emit_turn_tail(canned)
            return

        dangerous = "危險" in user_message or "danger" in user_message.lower()

        if dangerous:
            # Intro delta, then the dangerous tool call, then pause for
            # the user's confirm via extension_ui_request.  The rest of
            # the turn is emitted from handle_extension_ui_response().
            self.emit_text_delta(intro, intro)
            emit(
                {
                    "type": "tool_execution_start",
                    "toolCallId": "call1",
                    "toolName": "bash",
                    "args": {"command": DANGEROUS_COMMAND},
                }
            )
            emit(
                {
                    "type": "extension_ui_request",
                    "id": CONFIRM_ID,
                    "method": "confirm",
                    "title": "核准危險指令？",
                    "message": "bash: " + DANGEROUS_COMMAND,
                }
            )
            self.pending_confirm = {"intro": intro, "summary": summary}
            return

        # Ordinary prompt: show one harmless read step, then reply.
        # One segment contains U+2028 to verify LF-only framing.
        segments = [
            intro,
            "先讀一下相關檔案確認現況，",
            "讀完了。\u2028這一段含有 U+2028 字元，用來驗證 JSONL framing 只以 LF 分隔。",
            "結論：已依「%s」完成（fake 回覆，未真的執行任何工具）。" % summary,
        ]
        accumulated = segments[0]
        self.emit_text_delta(segments[0], accumulated)
        emit(
            {
                "type": "tool_execution_start",
                "toolCallId": "call-read-1",
                "toolName": "read",
                "args": {"path": "README.md"},
            }
        )
        emit(
            {
                "type": "tool_execution_end",
                "toolCallId": "call-read-1",
                "toolName": "read",
                "result": {
                    "content": [
                        {"type": "text", "text": "(fake) README.md 內容摘要"}
                    ]
                },
                "isError": False,
            }
        )
        # Remaining deltas, keeping the accumulated text in sync so
        # message_end carries exactly the concatenation of all deltas.
        for segment in segments[1:]:
            accumulated += segment
            self.emit_text_delta(segment, accumulated)
        self._emit_turn_tail(accumulated)

    def _emit_turn_tail(self, full_text):
        emit(
            {
                "type": "message_end",
                "message": {
                    "role": "assistant",
                    "content": [{"type": "text", "text": full_text}],
                    "usage": {
                        "input": 120,
                        "output": 80,
                        "cacheRead": 0,
                        "cacheWrite": 0,
                        "totalTokens": 200,
                        "cost": {
                            "input": 0.001,
                            "output": 0.002,
                            "cacheRead": 0,
                            "cacheWrite": 0,
                            "total": 0.003,
                        },
                    },
                    "stopReason": "stop",
                },
            }
        )
        emit({"type": "turn_end"})
        emit({"type": "agent_end", "messages": [], "willRetry": False})
        emit({"type": "agent_settled"})
        self.message_count += 2

    def handle_extension_ui_response(self, cmd):
        pending = self.pending_confirm
        if pending is None:
            return  # stray response; nothing waiting
        if cmd.get("id") not in (None, CONFIRM_ID):
            return  # not the request we are waiting on; keep waiting
        self.pending_confirm = None

        confirmed = cmd.get("confirmed")
        if confirmed is None:
            confirmed = cmd.get("value", cmd.get("approved", False))
        confirmed = bool(confirmed) and not cmd.get("cancelled", False)

        if confirmed:
            result_text = "(fake) 已執行：%s（模擬，未真的執行）" % DANGEROUS_COMMAND
            outcome = "你已核准，指令已（模擬）執行完畢。"
        else:
            result_text = "已阻擋：使用者未核准，未執行 %s" % DANGEROUS_COMMAND
            outcome = "你未核准，危險指令已被阻擋，沒有執行任何東西。"

        emit(
            {
                "type": "tool_execution_end",
                "toolCallId": "call1",
                "toolName": "bash",
                "result": {"content": [{"type": "text", "text": result_text}]},
                "isError": not confirmed,
            }
        )

        segments = [
            "這個操作需要你的核准。",
            "\u2028這一段含有 U+2028 字元，用來驗證 JSONL framing 只以 LF 分隔。",
            outcome,
            "（fake 回覆，針對訊息摘要：「%s」）" % pending["summary"],
        ]
        accumulated = pending["intro"]
        for segment in segments:
            accumulated += segment
            self.emit_text_delta(segment, accumulated)
        self._emit_turn_tail(accumulated)

    # ------------------------------------------------------------------
    # command dispatch
    # ------------------------------------------------------------------
    def handle(self, cmd):
        ctype = cmd.get("type")

        if ctype == "extension_ui_response":
            self.handle_extension_ui_response(cmd)
            return

        if ctype == "prompt":
            self.handle_prompt(cmd)
            return

        if ctype == "get_state":
            self.respond(
                cmd,
                data={
                    "model": dict(self.model),
                    "thinkingLevel": self.thinking_level,
                    "isStreaming": self.pending_confirm is not None,
                    "sessionId": "fake-session",
                    "autoCompactionEnabled": self.auto_compaction,
                    "messageCount": self.message_count,
                    "pendingMessageCount": 0,
                },
            )
            return

        if ctype == "get_available_models":
            self.respond(cmd, data={"models": [dict(m) for m in MODELS]})
            return

        if ctype == "set_model":
            provider = cmd.get("provider")
            model_id = cmd.get("modelId") or cmd.get("model_id") or cmd.get("id_model")
            nested = cmd.get("model")
            if isinstance(nested, dict):
                provider = provider or nested.get("provider")
                model_id = model_id or nested.get("id")
            elif isinstance(nested, str):
                model_id = model_id or nested
            model = self.find_model(provider, model_id)
            if model is None:
                # Tolerate unknown ids: echo back a constructed model.
                model = {
                    "provider": provider or "fake",
                    "id": model_id or self.model["id"],
                    "name": model_id or self.model["name"],
                    "reasoning": True,
                    "contextWindow": 200000,
                }
            self.model = {
                "provider": model["provider"],
                "id": model["id"],
                "name": model["name"],
            }
            self.respond(cmd, data=dict(model))
            return

        if ctype == "set_thinking_level":
            level = cmd.get("level") or cmd.get("thinkingLevel")
            if isinstance(level, str) and level:
                self.thinking_level = level
            self.respond(cmd)
            return

        if ctype == "set_auto_compaction":
            if isinstance(cmd.get("enabled"), bool):
                self.auto_compaction = cmd["enabled"]
            self.respond(cmd)
            return

        if ctype == "set_auto_retry":
            if isinstance(cmd.get("enabled"), bool):
                self.auto_retry = cmd["enabled"]
            self.respond(cmd)
            return

        if ctype == "set_session_name":
            self.session_name = cmd.get("name")
            self.respond(cmd)
            return

        if ctype == "new_session":
            self.message_count = 0
            self.pending_confirm = None
            self.respond(cmd, data={"cancelled": False})
            return

        if ctype in ("steer", "follow_up"):
            self.respond(cmd)
            return

        if ctype == "abort":
            self.respond(cmd)
            if self.pending_confirm is not None:
                # Unblock a turn waiting on confirm: treat as blocked.
                self.handle_extension_ui_response(
                    {"type": "extension_ui_response", "id": CONFIRM_ID,
                     "confirmed": False}
                )
            return

        if ctype == "get_session_stats":
            self.respond(
                cmd,
                data={
                    "sessionId": "fake-session",
                    "userMessages": self.message_count // 2,
                    "assistantMessages": self.message_count // 2,
                    "toolCalls": 1,
                    "toolResults": 1,
                    "totalMessages": self.message_count,
                    "tokens": {
                        "input": 120,
                        "output": 80,
                        "cacheRead": 0,
                        "cacheWrite": 0,
                        "total": 200,
                    },
                    "cost": 0.003,
                    "contextUsage": {
                        "tokens": 200,
                        "contextWindow": 200000,
                        "percent": 0.1,
                    },
                },
            )
            return

        if ctype == "compact":
            self.respond(
                cmd,
                data={
                    "summary": "(fake) 已壓縮",
                    "tokensBefore": 1000,
                    "estimatedTokensAfter": 200,
                },
            )
            return

        if ctype == "bash":
            command = cmd.get("command") or ""
            output = fake_bash_output(command)
            update = {"type": "bash_execution_update", "output": output}
            if cmd.get("id") is not None:
                update["id"] = cmd["id"]
            emit(update)
            self.respond(
                cmd,
                data={
                    "output": output,
                    "exitCode": 0,
                    "cancelled": False,
                    "truncated": False,
                },
            )
            return

        # Unknown command: honest failure, keep the loop alive.
        self.respond(cmd, success=False, error="unknown command: %r" % (ctype,))


def fake_bash_output(command):
    """Never execute anything.  Echo-like commands echo; others fake it."""
    if not isinstance(command, str):
        command = str(command)
    try:
        parts = shlex.split(command)
    except ValueError:
        parts = command.split()
    if parts and parts[0] == "echo":
        return " ".join(parts[1:]) + "\n"
    return "(fake) $ %s\n" % command


def main():
    # LF-only framing on both sides; UTF-8 for the Chinese text + U+2028.
    try:
        sys.stdin.reconfigure(encoding="utf-8", newline="\n")
        sys.stdout.reconfigure(encoding="utf-8", newline="\n")
    except (AttributeError, ValueError):
        pass

    fake = FakePi()
    for line in sys.stdin:
        line = line.strip("\r\n")
        if not line.strip():
            continue
        try:
            cmd = json.loads(line)
        except json.JSONDecodeError:
            continue  # ignore garbage lines; never crash the stream
        if isinstance(cmd, dict):
            fake.handle(cmd)
    # EOF: exit quietly, even if a confirm was still pending.
    return 0


if __name__ == "__main__":
    sys.exit(main())
