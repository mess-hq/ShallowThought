"""Frozen synthetic assignment and disclosure budget. No endpoint or model options."""

import hashlib
import json
from pathlib import Path

HERE = Path(__file__).resolve().parent
MODEL = "dedup-7b-q4-r1"
A, B = 18731, 18732
HOST = "127.0.0.1"
MARKER = "synthetic-only-do-not-bill"
SYSTEM = "Return one JSON object using only the supplied input."
SECTIONS = {
    "preamble": SYSTEM,
    "model": f"<model>\nYou are powered by the model {MODEL} (provider: st-local).\n</model>",
    "cwd": "<cwd>\n/work\n</cwd>",
}
ARGV = [
    "--print", "--mode", "json", "--offline", "--no-session", "--no-tools",
    "--no-approve", "--no-extensions", "--no-mcp", "--no-skills",
    "--no-prompt-templates", "--no-themes", "--no-context-files", "--provider",
    "st-local", "--model", MODEL, "--thinking", "off", "--system-prompt", SYSTEM,
]
SETTINGS = {
    "retry": {"enabled": False, "maxRetries": 0, "provider": {"maxRetries": 0}},
    "compaction": {"enabled": False}, "cacheWarming": "off", "enableAnalytics": False,
}
SCHEMA = json.loads((HERE / "candidate.schema.json").read_bytes())
FORMAT = {"type": "json_schema", "json_schema": {"name": "candidate", "schema": SCHEMA}}
MODELS = {"providers": {"st-local": {
    "api": "openai-completions", "baseUrl": f"http://{HOST}:{A}/v1", "apiKey": MARKER,
    "models": [{"id": MODEL, "samplingParams": {"response_format": FORMAT}}],
}}}
PREFIX = (HERE / "prompt.txt").read_bytes()
BASELINE = (HERE.parent / "dedup/baseline.go").read_bytes()
ORDERED = (HERE.parent / "dedup/ordered.go").read_bytes()
LIMIT = 64 * 1024
PROBE = b"synthetic observer control"
STUB = "prov-5-sse-v1"
CASES = ("valid", "http-503", "tool", "two-choices")


def encode(value):
    return json.dumps(value, separators=(",", ":"), ensure_ascii=False, allow_nan=False).encode()


def digest(data):
    return hashlib.sha256(data).hexdigest()


def strict(data):
    def unique(entries):
        obj = dict(entries)
        if len(entries) != len(obj):
            raise ValueError("duplicate key")
        return obj

    def invalid(_):
        raise ValueError("non-finite number")

    return json.loads(data.decode("utf-8"), object_pairs_hook=unique, parse_constant=invalid)


def frame(baseline=BASELINE):
    data = encode({"prompt": (PREFIX + baseline).decode("utf-8")})
    if len(encode(data.decode())) > 4096:
        raise ValueError("over budget")
    return data


def fixtures():
    return {key: digest(data) for key, data in {
        "baseline": BASELINE, "candidate": ORDERED, "original": PREFIX + BASELINE,
        "framing_v1": frame(), "schema": encode(SCHEMA), "argv": encode(ARGV),
        "models": encode(MODELS), "settings": encode(SETTINGS),
    }.items()}


def authorize(approval, agent):
    # Re-read what the child will see, including the route and sole model
    # mapping. A fresh container is the private lifetime of this approval.
    actual = fixtures()
    for key in ("models", "settings"):
        actual[key] = digest((agent / f"{key}.json").read_bytes())
    if (actual != approval or actual != fixtures()
            or {p.name for p in agent.iterdir()} != {"models.json", "settings.json"}):
        raise ValueError("changed binding")
    return frame()


def messages(stdin):
    return [
        {"role": "system", "content": "\n\n".join(SECTIONS.values())},
        {"role": "user", "content": [{"type": "text", "text": stdin.decode()}]},
    ]


def request(stdin):
    return {
        "model": MODEL, "messages": messages(stdin), "stream": True,
        "stream_options": {"include_usage": True}, "store": False,
        "max_completion_tokens": 16384, "response_format": FORMAT,
    }
