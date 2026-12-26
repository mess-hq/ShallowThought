"""Offline controls. No Pi, Docker, network, settings, accounts or installed tools."""

import copy
import json
from pathlib import Path
import tempfile
import unittest

from contract import (
    A, B, BASELINE, HOST, MARKER, MODEL, MODELS, PREFIX, SECTIONS, SETTINGS,
    authorize, digest, encode, fixtures, frame, request,
)
from decoder import decode
from guest import PI
from run import evaluate
from service import PATH, PROPOSAL, Recorder, approved, wire_choices


def events(text=None):
    text = encode(PROPOSAL).decode() if text is None else text
    system = {"role": "system", "content": "", "sections": SECTIONS}
    user = {"role": "user", "content": [{"type": "text", "text": frame().decode()}]}
    zero = {"input": 0, "output": 0, "cacheRead": 0, "cacheWrite": 0, "totalTokens": 0}
    initial = {"role": "assistant", "api": "openai-completions", "provider": "st-local",
               "model": MODEL, "content": [], "stopReason": "pending", "usage": zero}
    final = {**initial, "content": [{"type": "text", "text": text}],
             "stopReason": "stop", "rawStopReason": "stop", "thinkingLevel": "off"}
    rows = [{"type": "session", "cwd": "/work"}, {"type": "agent_start"}, {"type": "turn_start"}]
    for message in (system, user):
        for action in ("message_start", "message_end"):
            rows.append({"type": action, "message": message})
    rows.append({"type": "message_start", "message": initial})
    for update in [{"type": "text_start"}, {"type": "text_delta", "delta": text[:7]},
                   {"type": "text_delta", "delta": text[7:]}, {"type": "text_end", "content": text}]:
        rows.append({"type": "message_update", "usage": zero,
                     "assistantMessageEvent": {"contentIndex": 0, **update}})
    rows.extend([
        {"type": "message_end", "message": final},
        {"type": "turn_end", "message": final, "toolResults": []},
        {"type": "agent_end", "messages": [system, user, final], "willRetry": False},
        {"type": "agent_settled", "aborted": False},
    ])
    return rows


def lines(rows):
    return b"".join(encode(row) + b"\n" for row in rows)


def http():
    body = encode(request(frame()))
    headers = (f"POST {PATH} HTTP/1.1\r\nHost: {HOST}:{A}\r\nAuthorization: Bearer {MARKER}\r\n"
               f"Content-Length: {len(body)}\r\nContent-Type: application/json\r\n"
               "User-Agent: pi/1.12.0 (linux; bun/1.3.0; arm64)\r\n\r\n")
    return headers.encode() + body


def capture(recorder):
    return {
        "stdout": lines(events()).hex(), "stderr": "", "exit": 0, "elapsed_ms": 1, "faults": [],
        "traces": [f'execve("{PI}", [], []) = 0\n'
                   f'connect(3, {{sin_port=htons({A}), sin_addr=inet_addr("{HOST}")}}, 16) = 0\n'
                   '+++ exited with 0 +++\n'],
        "requests": recorder.requests, "handoffs": [digest(frame())], "read_bytes": len(frame()),
    }


class Controls(unittest.TestCase):
    def test_refuse_before_truncation_and_preserve_trailing_bytes(self):
        for end in (b"\n", b"  ", b""):
            original = BASELINE.rstrip() + end
            self.assertEqual(json.loads(frame(original))["prompt"].encode(), PREFIX + original)
        overhead = len(encode(frame(b"").decode()))
        for size in (4095, 4096):
            self.assertEqual(len(encode(frame(b"x" * (size - overhead)).decode())), size)
        for bad in [b"x" * (4097 - overhead), b"x" * 40960, b"\xff"]:
            with self.assertRaises(ValueError):
                frame(bad)

    def test_refuse_missing_or_changed_private_configuration(self):
        with tempfile.TemporaryDirectory() as tmp:
            agent = Path(tmp)
            (agent / "settings.json").write_bytes(encode(SETTINGS))
            models = agent / "models.json"
            models.write_bytes(encode(MODELS))
            approval = fixtures()
            self.assertEqual(authorize(approval, agent), frame())
            for old, new in [(str(A), str(B)), (MODEL, "alias")]:
                models.write_bytes(encode(MODELS).replace(old.encode(), new.encode()))
                with self.assertRaises(ValueError):
                    authorize(approval, agent)
            models.write_bytes(encode(MODELS))
            with self.assertRaises(ValueError):
                authorize({}, agent)
            (agent / "auth.json").touch()
            with self.assertRaises(ValueError):
                authorize(approval, agent)

    def test_reused_connection_and_other_destination(self):
        wire = Recorder("valid")
        message = http()
        self.assertEqual(list(wire.receive(1, "A", message[:-1])), [])
        self.assertEqual(wire.requests, [])
        list(wire.receive(1, "A", message[-1:]))
        self.assertEqual(evaluate("valid", capture(wire))["problems"], [])
        list(wire.receive(1, "A", message))
        verdict = evaluate("valid", capture(wire))
        self.assertEqual(verdict["counts"]["inference"], 2)
        self.assertIn("expected exactly one inference", verdict["problems"])
        list(wire.receive(2, "B", message))
        verdict = evaluate("valid", capture(wire))
        self.assertIn("forbidden traffic", verdict["problems"])
        self.assertEqual([r["peer"] for r in wire.requests], [1, 1, 2])

    def test_503_only_after_full_body(self):
        wire = Recorder("http-503")
        data = http()
        self.assertFalse(list(wire.receive(1, "A", data[:-1])))
        self.assertTrue(next(wire.receive(1, "A", data[-1:])).startswith(b"HTTP/1.1 503 "))
        self.assertTrue(approved(wire.requests[0], frame()))

    def test_two_choices_hidden_by_a_clean_transcript(self):
        wire = Recorder("two-choices")
        list(wire.receive(1, "A", http()))
        self.assertEqual(wire_choices(wire.requests[0]), 2)
        result = evaluate("two-choices", capture(wire))
        self.assertEqual(result["terminal"], "answer")
        self.assertTrue(result["problems"])

    def test_exact_schema_context_and_headers(self):
        wire = Recorder("valid")
        list(wire.receive(1, "A", http()))
        row = wire.requests[0]
        self.assertTrue(approved(row, frame()))
        for change in [{"response_format": {}}, {"model": "alias"}, {"tools": []},
                       {"messages": []}, {"stream": False}, {"unplanned": "private-marker"}]:
            body = encode({**request(frame()), **change}).decode()
            self.assertFalse(approved({**row, "body": body}, frame()))
        for change in [{"authorization": "other"}, {"x-extra": "private-marker"}]:
            headers = {**row["headers"], **change}
            self.assertFalse(approved({**row, "headers": headers}, frame()))

    def test_strict_terminal_copies_and_content(self):
        valid = events()
        ok = decode(lines(valid), b"", 0, frame())
        self.assertEqual(ok["answer"], PROPOSAL)
        self.assertIsNone(ok["usage"])
        for index, edit in [(-3, {"message": {}}), (-2, {"willRetry": True}),
                            (-1, {"aborted": True}), (-2, {"messages": []}),
                            (-3, {"toolResults": ["unwanted"]})]:
            changed = copy.deepcopy(valid)
            changed[index].update(edit)
            self.assertEqual(decode(lines(changed), b"", 0, frame())["terminal"], "rejected")
        for text in ['{"claim":"a","claim":"b","source":"package main\\n// x"}',
                     encode(PROPOSAL).decode() + " {}", encode({**PROPOSAL, "more": 0}).decode(),
                     '{"claim":"","source":"x"}', '{"claim":"ok","source":"package main"}']:
            self.assertEqual(decode(lines(events(text)), b"", 0, frame())["terminal"], "rejected")
        data = lines(valid)
        for stream, status in [(data[:-1], 0), (data, 9), (data + b"{}\n", 0),
                               (data * 2, 0), (b"\xff\n", 0)]:
            self.assertEqual(decode(stream, b"", status, frame())["terminal"], "rejected")


if __name__ == "__main__":
    unittest.main()
