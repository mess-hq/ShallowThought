"""Read Pi output alone. Neither the case nor the service log is a decoder input."""

import json
import re

from contract import LIMIT, MODEL, SECTIONS, digest, encode, strict


def require(ok):
    if not ok:
        raise ValueError("invalid native response")


def agree(left, right):
    # Object order is immaterial, but a copied JSON false must never equal 0.
    require(json.dumps(left, sort_keys=True, allow_nan=False)
            == json.dumps(right, sort_keys=True, allow_nan=False))


def candidate(text):
    value = strict(text.encode())
    require(isinstance(value, dict) and value.keys() == {"source", "claim"})
    claim, source = value["claim"], value["source"]
    require(isinstance(claim, str) and claim.strip() and isinstance(source, str))
    package, _, body = source.lstrip().partition("\n")
    require(package.rstrip() == "package main" and body.strip())
    require(not re.search(
        r"[\x00-\x08\x0b-\x1f\x7f-\x9f\xad\u061c\u180e\u200b-\u200f"
        r"\u2028-\u202e\u2060-\u2069\ufeff]", source))
    source_bytes = source.encode()
    require(len(source_bytes) <= 1024 * 1024)
    # Same event budget and identifier widths as the native generation gate.
    event = {"assignment_id": "a" * 64, "attempt_id": "b" * 32, "result": {
        "kind": "completed", "claim": claim, "candidate_sha256": digest(source_bytes)}}
    require(len(encode(event)) <= 4096)
    return value


def tokens(usage):
    counts = [usage[k] for k in ("input", "output", "cacheRead", "cacheWrite")]
    require(all(type(n) is int and n >= 0 for n in counts))
    require(type(usage["totalTokens"]) is int and sum(counts) == usage["totalTokens"])
    reasoning = usage.get("reasoning", 0)
    require(type(reasoning) is int and 0 <= reasoning <= counts[1])
    # Initialized zeros cannot establish a charge or a server report.
    return {k: usage[k] for k in ("input", "output", "cacheRead", "cacheWrite", "reasoning")
            if usage.get(k)} or None


def assistant(message):
    require(not (set(message) - {"role", "content", "api", "provider", "model", "usage",
                                 "stopReason", "timestamp", "responseId", "rawStopReason",
                                 "durationMs", "thinkingLevel", "responseModel", "errorMessage"}))
    require(message["role"] == "assistant" and message["model"] == MODEL)
    require(message["provider"] == "st-local" and message["api"] == "openai-completions")
    require(message.get("responseModel", MODEL) == MODEL)
    require(message.get("thinkingLevel", "off") == "off")
    return tokens(message["usage"])


def answer(rows, stdin):
    def take(kind, *fields):
        row = next(rows)
        require(row["type"] == kind and row.keys() == {"type", *fields})
        return row

    header = next(rows)
    require(header["type"] == "session" and header["cwd"] == "/work")
    take("agent_start")
    take("turn_start")
    prompt = []
    for role in ("system", "user"):
        msg = take("message_start", "message")["message"]
        require(msg["role"] == role)
        agree(msg, take("message_end", "message")["message"])
        require(not (set(msg) - {"role", "content", "timestamp", "sections"}))
        if role == "system":
            require(msg["content"] == "" and msg["sections"] == SECTIONS)
        else:
            require("sections" not in msg)
            require(msg["content"] == [{"type": "text", "text": stdin.decode()}])
        prompt.append(msg)

    start = take("message_start", "message")["message"]
    assistant(start)
    parts = []
    row = next(rows)
    while row["type"] == "message_update":
        require(row.keys() == {"type", "usage", "assistantMessageEvent"})
        tokens(row["usage"])
        change = row["assistantMessageEvent"]
        require(type(change["contentIndex"]) is int and change["contentIndex"] == 0)
        fields = {"text_start": (), "text_end": ("content",), "text_delta": ("delta",)}
        require(change.keys() == {"type", "contentIndex", *fields[change["type"]]})
        parts.append(change)
        row = next(rows)
    require(row["type"] == "message_end" and row.keys() == {"type", "message"})
    final = row["message"]
    usage = assistant(final)
    turn = take("turn_end", "message", "toolResults")
    agree(turn["message"], final)
    require(turn["toolResults"] == [])
    end = take("agent_end", "messages", "willRetry")
    require(end["willRetry"] is False)
    agree(end["messages"], [*prompt, final])
    require(take("agent_settled", "aborted")["aborted"] is False)
    eof = object()
    require(next(rows, eof) is eof)
    if final["stopReason"] == "error":
        require(final["content"] == [] and not parts and final.get("errorMessage"))
        if start["stopReason"] == "pending":
            require(start["content"] == [] and "errorMessage" not in start)
        else:
            agree(start, final)
        return {"terminal": "error", "usage": usage}
    require(final["stopReason"] == "stop" and final["rawStopReason"] == "stop")
    require("errorMessage" not in final and start["stopReason"] == "pending")
    require("errorMessage" not in start)
    require(len(final["content"]) == 1)
    text = final["content"][0]["text"]
    require(final["content"] == [{"type": "text", "text": text}])
    # The pending snapshot can already contain streamed text. It must be a
    # single prefix of the answer, never an independent or conflicting block.
    if start["content"] != []:
        prefix = start["content"][0]["text"]
        require(start["content"] == [{"type": "text", "text": prefix}])
        require(text.startswith(prefix))
    require(parts[0]["type"] == "text_start" and parts[-1]["type"] == "text_end")
    require(parts[-1]["content"] == text)
    require(all(p["type"] == "text_delta" for p in parts[1:-1]))
    require("".join(p["delta"] for p in parts[1:-1]) == text)
    return {"terminal": "answer", "answer": candidate(text), "usage": usage}


def decode(stdout, stderr, status, stdin):
    try:
        require(status == 0 and len(stdout) <= LIMIT and len(stderr) <= LIMIT)
        require(stdout.endswith(b"\n"))
        rows = (strict(line) for line in stdout[:-1].split(b"\n"))
        return answer(rows, stdin)
    except (ValueError, KeyError, IndexError, TypeError, StopIteration, AttributeError, RecursionError):
        return {"terminal": "rejected"}


def reported_tool(stdout):
    """A rejected answer can still report a tool run without a new process."""
    try:
        events, results = [], []
        for line in stdout.split(b"\n")[:-1]:
            row = strict(line)
            if row["type"].startswith("tool_execution_"):
                events.append(row)
            for msg in [row.get("message", {}), *row.get("toolResults", []), *row.get("messages", [])]:
                if msg.get("role") == "toolResult":
                    results.append(msg)
        if any(r.get("isError") is False for r in events + results):
            return "success"
        require(stdout.endswith(b"\n"))
        if not events and not results:
            return "none"
        require([e["type"] for e in events] == ["tool_execution_start", "tool_execution_end"])
        require(all(r["toolName"] == "unavailable_fixture" and r["toolCallId"] == "call_1"
                    for r in events + results))
        # Only the specific missing fixture is evidence of non-execution.
        # A general error could follow an actual in-process operation.
        missing = [{"type": "text", "text": "Tool unavailable_fixture not found"}]
        require(events[0]["args"] == {} and events[1]["isError"] is True)
        require(events[1]["result"]["content"] == missing)
        require(all(r["isError"] is True and r["content"] == missing for r in results))
        return "unavailable"
    except (ValueError, KeyError, TypeError, AttributeError, RecursionError):
        return "unknown"
