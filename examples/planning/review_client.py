"""Offline provider envelopes. Installed only with page_review_double.py."""

import os
import sys
import time
from pathlib import Path


def capture(home, suffix, data):
    n = 1
    while True:
        try:
            with (home / f"{n}.{suffix}").open("xb") as output:
                output.write(data)
            return n
        except FileExistsError:
            n += 1


def barrier(home, stage):
    if (home / f"hold-{stage}").exists():
        (home / f"waiting-{stage}").touch()
        until = time.monotonic() + 30
        while not (home / "release").exists():
            if time.monotonic() >= until:
                raise TimeoutError(stage)
            time.sleep(.01)


def event(kind, **fields):
    print(json.dumps({"type": kind, **fields}), flush=True)


def serve():
    claude = Path(sys.argv[0]).name == "claude"
    home = Path(os.environ["CLAUDE_CONFIG_DIR" if claude else "CODEX_HOME"])
    # Count starts even if the client never gets a prompt or a login request.
    capture(home, "launch", b"")
    args = sys.argv[1:]
    raw = sys.stdin.buffer.read()
    if claude and args[-3:] == ["auth", "status", "--json"]:
        capture(home, "auth", json.dumps({"args": args, "input": len(raw)}).encode())
        barrier(home, "login")
        print(json.dumps({"loggedIn": True, "authMethod": "claude.ai",
                          "apiProvider": "firstParty", "subscriptionType": "pro"}))
        return

    provider = "claude" if claude else "codex"
    model = args[args.index("--model") + 1]
    schema = args[-1].encode() if claude else Path("response.schema.json").read_bytes()
    n = capture(home, "stdin", raw)
    # Reserve this capture number across a later switch back to the authors.
    (home / f"{n}.call-slot").touch(exist_ok=False)
    (home / f"{n}.schema-bytes").write_bytes(schema)
    (home / f"{n}.args").write_text(json.dumps(args))
    (home / f"{n}.recipient").write_text(json.dumps([provider, model]))
    (home / f"{n}.process").write_text(json.dumps([os.getpid(), str(Path.cwd())]))
    barrier(home, "delivery")
    result = derive(json.loads(raw)["blind"],
                    multiplicities_only=(home / "multiplicities-only").exists())
    if (home / "bad-unit").exists():
        for record in result["answer"]["records"]:
            for check in record["checks"]:
                for quantity in check["quantities"]:
                    quantity["unit"] = "unexpected"
    if (home / "missing").exists():
        result["answer"]["records"].pop()
    for kind in ("inability", "clarification", "hint"):
        if (home / kind).exists():
            result["answer"] = {"kind": kind, "reference": "plan.stop",
                                "reason": "REVIEW_PRIVATE · The stop rule needs attention."}
    text = json.dumps(result, separators=(",", ":"), ensure_ascii=False)
    if claude:
        print(json.dumps({
            "type": "result", "subtype": "success", "is_error": False,
            "num_turns": 1, "model": model, "total_cost_usd": 0.017,
            "usage": {"input_tokens": 19, "cache_read_input_tokens": 3,
                      "cache_creation_input_tokens": 1, "output_tokens": 11},
            "structured_output": result,
        }, ensure_ascii=False))
    else:
        event("thread.started", thread_id="offline", model=model)
        event("turn.started")
        if (home / "invalid").exists():
            text = '{"REVIEW_PRIVATE":true}'
        if (home / "overflow").exists():
            text = "x" * 33000
        event("item.completed", item={"id": "item", "type": "agent_message", "text": text})
        event("turn.completed", usage={"input_tokens": 23, "output_tokens": 11})


if __name__ == "__main__":
    try:
        serve()
    except BrokenPipeError:
        # The launch owner was deliberately lost before a receipt.
        (Path(os.environ["CODEX_HOME"]) / "broken-pipe").touch()
        raise
