#!/usr/bin/env python3
"""Offline Claude Code protocol double for both scientific fixtures."""

import hashlib
import json
import os
from pathlib import Path
import sys

TOOLS = Path(__file__).resolve().parent
MODEL = "claude-sonnet-4-6"
SETTINGS = {"disableAllHooks": True, "forceLoginMethod": "claudeai", "fallbackModel": []}


def log(event):
    with (TOOLS / "calls.jsonl").open("a") as stream:
        print(json.dumps(event), file=stream)


def main():
    args = sys.argv[1:]
    if (any(Path.cwd().iterdir()) or not Path(os.environ["TMPDIR"]).samefile(".")
            or not Path(os.environ["HOME"]).samefile(TOOLS.parent)
            or json.loads(args[args.index("--settings") + 1]) != SETTINGS
            or not {"--restricted", "--safe-mode", "--strict-mcp-config"}.issubset(args)):
        raise SystemExit("unexpected Claude workspace or settings")

    if args[-3:] == ["auth", "status", "--json"]:
        log({"action": "login"})
        if len(args) != 8 or sys.stdin.buffer.read(1):
            raise SystemExit("unexpected disclosure during login")
        print(json.dumps(dict(loggedIn=True, authMethod="claude.ai", apiProvider="firstParty",
                              subscriptionType="pro", email="private-login-marker")))
        return

    if (args[0] != "-p" or args[-2] != "--json-schema" or "--no-session-persistence" not in args
            or os.environ.get("CLAUDE_CODE_MAX_RETRIES") != "0"
            or os.environ.get("MAX_STRUCTURED_OUTPUT_RETRIES") != "1"):
        raise SystemExit("unexpected Claude print policy")
    for flag, value in (("--tools", ""), ("--disallowedTools", "mcp__*"), ("--model", MODEL),
                        ("--max-turns", "1"), ("--output-format", "json")):
        if args[args.index(flag) + 1] != value:
            raise SystemExit(f"unexpected {flag}")

    raw = sys.stdin.buffer.read()
    request = json.loads(raw)
    brief = request.get("stage") == "synthesis"
    stage = "synthesis" if brief else request.get("history", {}).get("stage")
    event = {"action": "synthesis" if brief else "research"}
    if stage:
        event["stage"] = stage
    log(event)
    # Retain the schema digest just as the JSONL double does for its schema file.
    with (TOOLS / (f"{stage}.stdin" if stage else "stdin.json")).open("xb") as stream:
        stream.write(raw)
    with (TOOLS / (f"{stage}.json" if stage else "worker.json")).open("x") as stream:
        json.dump(dict(pid=os.getpid(), files=[], argv=args[:-1] + ["<schema>"],
                       schema_sha256=hashlib.sha256(args[-1].encode()).hexdigest(),
                       stdin_sha256=hashlib.sha256(raw).hexdigest()), stream)

    # The original double supplies the exact same reasoning functions. Only
    # the native command, schema delivery and result envelope differ.
    sys.dont_write_bytecode = True
    import rules
    reply = rules.synthesize(request) if brief else rules.answer(request)
    print("private-diagnostic-marker", file=sys.stderr)
    print(json.dumps(dict(type="result", subtype="success", is_error=False,
                          model=MODEL, num_turns=1, structured_output=reply,
                          usage=dict(input_tokens=7, cache_read_input_tokens=4,
                                     cache_creation_input_tokens=2, output_tokens=8),
                          total_cost_usd=0.03125), separators=(",", ":")))


if __name__ == "__main__":
    main()
