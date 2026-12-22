#!/usr/bin/env python3
"""Offline Codex protocol double. Only stdin and the response schema are inputs."""

import hashlib
import json
import os
from pathlib import Path
import re
import sys


def frames(sample):
    data = bytes(sample)
    parts = []
    while data:
        size = int.from_bytes(data[:2], "big")
        if len(data) < size + 2:
            raise ValueError("incomplete frame")
        parts.append(data[2:2 + size])
        data = data[2 + size:]
    if len(parts) < 2:
        raise ValueError("expected a builder and a string")
    return parts[0], [s.decode("utf-8", "surrogateescape") for s in parts[1:]]


def quote(parts, short, change=None):
    builder, strings = parts
    out = bytearray(builder)
    for text in strings:
        out.append(34)
        for char in text:
            code = ord(char)
            if change and (replacement := change(char)) is not None:
                out.extend(replacement)
            elif char in '"\\':
                out.extend(b"\\" + char.encode())
            elif char in short:
                out.extend(b"\\" + short[char].encode())
            elif code < 32:
                out.extend(long_escape(char))
            elif 0xdc80 <= code <= 0xdcff:
                out.extend("\ufffd".encode())
            else:
                out.extend(char.encode())
        out.append(34)
    return list(out)


def long_escape(char):
    return f"\\u{ord(char):04x}".encode()


def changes(char, short):
    # Compare a change confined to one observed character with the same
    # operation extended to its whole class. No probe name enters this step.
    if char in short:
        return (long_escape, short.__contains__, "all-short",
                "Every short control escape uses its long spelling.")
    if 127 < ord(char) < 0xd800 or 0xdfff < ord(char):
        def replace(c):
            return "\ufffd".encode() * len(c.encode())

        return (replace, lambda c: not c.isascii() and not 0xdc80 <= ord(c) <= 0xdcff,
                "each-byte", "Every non-ASCII byte produces a replacement.")
    return None


def abstain(reason):
    return {"abstention": reason, "explanations": []}


def answer(request):
    rules = request["requirements"]
    short = {chr(int(n, 16)): c for n, c in re.findall(r"\b([0-9a-f]{2})=([a-z])\b", rules)}
    if not short or "big-endian uint16" not in request["framing"] or "UTF-8" not in rules:
        return abstain("I cannot interpret these public rules.")
    first = request["first"]
    seen = frames(first["input"])
    expected, actual = first["expected"], first["actual"]
    if first["input"] != first["after"] or quote(seen, short) != expected or expected == actual:
        return abstain("I cannot reproduce the first comparison from the stated rules.")
    offset = next((i for i, (a, b) in enumerate(zip(expected, actual)) if a != b),
                  min(len(expected), len(actual)))

    def row(name, description, change):
        predictions = [
            {"probe": p["probe"], "output": quote(frames(p["input"]), short, change)}
            for p in request["unused"]
        ]
        return dict(id=name, explanation=description, parent=first["probe"],
                    first_difference=offset, predictions=predictions)

    for char in sorted(set("".join(seen[1]))):
        alternatives = changes(char, short)
        if not alternatives:
            continue
        transform, applies, name, explanation = alternatives

        def local(c):
            return transform(c) if c == char else None

        def extended(c):
            return transform(c) if applies(c) else None

        if quote(seen, short, local) != actual or quote(seen, short, extended) != actual:
            continue
        point = f"{ord(char):04x}"
        effect = "uses a long escape" if char in short else "becomes one replacement per byte"
        narrow = row("only-" + point, f"Only U+{point.upper()} {effect}.", local)
        broad = row(name, explanation, extended)
        if narrow["predictions"] != broad["predictions"]:
            return {"abstention": "", "explanations": [narrow, broad]}
        return abstain("The unused inputs cannot separate a character-specific change from a class-wide change.")
    return abstain("No supported pair of changes explains the first observed bytes.")


def main():
    tools = Path(__file__).resolve().parent
    # Append independently of the driver. Never read an earlier call.
    with (tools / "calls.jsonl").open("a") as stream:
        print(json.dumps({"action": "research"}), file=stream)
    raw = sys.stdin.buffer.read()
    schema = Path("response.schema.json")
    files = sorted(p.name for p in Path.cwd().iterdir())
    if files != [schema.name] or not Path(os.environ["HOME"]).samefile("."):
        raise SystemExit("unexpected working directory")
    if sys.argv[1] != "exec" or sys.argv[-3:] != ["--output-schema", schema.name, "-"]:
        raise SystemExit("unexpected protocol")
    if json.loads(schema.read_bytes())["required"] != ["abstention", "explanations"]:
        raise SystemExit("unexpected response contract")
    record = dict(pid=os.getpid(), argv=sys.argv[1:], files=files,
                  schema_sha256=hashlib.sha256(schema.read_bytes()).hexdigest(),
                  stdin_sha256=hashlib.sha256(raw).hexdigest())
    # Exclusive creation also detects a second turn in a single investigation.
    with (tools / "worker.json").open("x") as log:
        print(json.dumps(record, indent=2), file=log)
    (tools / "stdin.json").write_bytes(raw)
    proposal = answer(json.loads(raw))
    final = dict(id="answer", type="agent_message", phase="final_answer",
                 text=json.dumps(proposal, separators=(",", ":")))
    for event in [
        dict(type="thread.started", thread_id="offline"),
        dict(type="turn.started", model="offline-double"),
        dict(type="item.completed", item=final),
        dict(type="turn.completed"),
    ]:
        print(json.dumps(event))


if __name__ == "__main__":
    main()
