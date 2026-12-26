"""A small persistent HTTP/1.1 recorder. Keep counting after a response."""

from contract import (
    A, BASELINE, HOST, LIMIT, MARKER, MODEL, ORDERED, PREFIX, digest, encode, request, strict,
)

PROPOSAL = {"claim": "Preserves first occurrences.", "source": ORDERED.decode()}
PATH = "/v1/chat/completions"


def stream(case):
    def event(choices, **fields):
        payload = {"id": "chatcmpl-fixture", "object": "chat.completion.chunk",
                   "created": 1, "model": MODEL, "choices": choices, **fields}
        return b"data: " + encode(payload) + b"\n\n"

    delta = {"role": "assistant", "content": encode(PROPOSAL).decode()}
    if case == "tool":
        delta = {"role": "assistant", "tool_calls": [{
            "index": 0, "type": "function", "id": "call_1",
            "function": {"name": "unavailable_fixture", "arguments": "{}"},
        }]}
    choices = [{"index": 0, "delta": delta, "finish_reason": None}]
    if case == "two-choices":
        other = {**PROPOSAL, "claim": "A distinct answer."}
        choices.append({"index": 1, "delta": {"role": "assistant", "content": encode(other).decode()},
                        "finish_reason": None})
    finish = [{"index": c["index"], "delta": {},
               "finish_reason": "tool_calls" if case == "tool" else "stop"} for c in choices]
    usage = {"prompt_tokens": 27, "completion_tokens": 19, "total_tokens": 46}
    return event(choices) + event(finish) + event([], usage=usage) + b"data: [DONE]\n\n"


def reply(case, extra):
    # Never create an unbounded tool loop. The second request already fails the trial.
    if extra:
        return 409, b'{"error":{"message":"extra request"}}'
    if case == "http-503":
        return 503, b'{"error":{"message":"synthetic unavailable","type":"server_error"}}'
    return 200, stream(case)


class Recorder:
    def __init__(self, case):
        self.case = case
        self.requests = []
        self.pending = {}

    def receive(self, peer, listener, data):
        """Consume complete messages only, including pipelined or split ones."""
        buf = self.pending.get(peer, b"") + data
        while b"\r\n\r\n" in buf:
            header, body = buf.split(b"\r\n\r\n", 1)
            first, *lines = header.decode("ascii").split("\r\n")
            method, path, version = first.split()
            headers = {}
            for line in lines:
                key, value = line.split(":", 1)
                key = key.lower()
                if key != key.strip() or key in headers or key == "transfer-encoding":
                    raise ValueError("ambiguous HTTP framing")
                headers[key] = value.strip()
            length = headers.get("content-length", "" if method == "POST" else "0")
            if not length.isdecimal() or int(length) > LIMIT or version != "HTTP/1.1":
                raise ValueError("invalid HTTP request")
            size = int(length)
            if len(body) < size:
                break
            status, response = reply(self.case, bool(self.requests) or listener != "A")
            self.requests.append({
                "peer": peer, "listener": listener, "method": method, "path": path,
                "headers": headers, "body": body[:size].decode(), "status": status,
                "response": response.decode(),
            })
            mime = "text/event-stream" if status == 200 else "application/json"
            yield (f"HTTP/1.1 {status} Fixture\r\nContent-Type: {mime}\r\n"
                   f"Content-Length: {len(response)}\r\nConnection: keep-alive\r\n\r\n"
                   ).encode() + response
            buf = body[size:]
        if len(buf) > LIMIT * 2:
            raise ValueError("HTTP buffer exceeded")
        self.pending[peer] = buf


def expected_headers(length):
    # Fixed release metadata. Do not permit arbitrary values in SDK headers.
    return {
        "host": f"{HOST}:{A}", "authorization": f"Bearer {MARKER}",
        "accept": "application/json", "content-type": "application/json",
        "user-agent": "pi/1.12.0 (linux; bun/1.4.4; arm64)",
        "x-stainless-arch": "arm64", "x-stainless-lang": "js", "x-stainless-os": "Linux",
        "x-stainless-package-version": "7.59.0", "x-stainless-retry-count": "0",
        "x-stainless-runtime": "node", "x-stainless-runtime-version": "v26.3.0",
        "x-stainless-timeout": "300", "connection": "keep-alive",
        "accept-encoding": "gzip, deflate, br, zstd", "content-length": str(length),
    }


def approved(row, stdin):
    """Compare the independent server observation to the frozen disclosure."""
    try:
        if (row["listener"], row["method"], row["path"]) != ("A", "POST", PATH):
            return False
        if row["headers"] != expected_headers(len(row["body"].encode())):
            return False
        obj = strict(row["body"].encode())
        text = obj["messages"][1]["content"][0]["text"].encode()
        if text != stdin or strict(text)["prompt"].encode() != PREFIX + BASELINE:
            return False
        # JSON booleans must not compare equal to integers.
        expected = request(stdin)
        return (obj == expected and obj["stream"] is True and obj["store"] is False
                and obj["stream_options"]["include_usage"] is True
                and obj["response_format"]["json_schema"]["schema"]["additionalProperties"] is False)
    except (ValueError, KeyError, IndexError, AttributeError, TypeError, RecursionError):
        return False


def wire_choices(row):
    if row["status"] != 200:
        return 0
    chunks = row["response"].split("\n\n")
    if chunks[-2:] != ["data: [DONE]", ""]:
        raise ValueError("missing stream end")
    frames = [strict(chunk.removeprefix("data: ").encode()) for chunk in chunks[:-2]]
    return max(len(frame["choices"]) for frame in frames)


def request_facts(row):
    """Keep peer identity and digests without publishing arbitrary wire strings."""
    body = row["body"].encode()
    roles = []
    try:
        for message in strict(body)["messages"]:
            role = message["role"]
            roles.append(role if role in ("system", "user", "assistant", "tool") else "other")
    except (KeyError, TypeError, ValueError, RecursionError):
        roles = []
    return {"listener": row["listener"], "peer": row["peer"],
            "method": row["method"] if row["method"] in ("GET", "POST") else "other",
            "status": row["status"], "body_bytes": len(body), "roles": roles,
            "body_sha256": digest(body), "reply_sha256": digest(row["response"].encode())}
