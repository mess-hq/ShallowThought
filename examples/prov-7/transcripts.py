"""Synthetic `agy` input and output. No line here was captured from a real run.

Event shapes follow Google's headless page and the 1.6.4 changelog, read on
2026-12-26. Counts, identifiers and tool names are invented.

`judge` is the one part that reads real output, if a separately approved trial
ever saves any. It applies the same rules and runs nothing.
"""

from dataclasses import replace
import json
from pathlib import Path
import sys

from checker import Capture, Launch, accept_candidate, check
from contract import BASELINE, PREFIX, digest, encode

MODEL = "gemini-4-hydrogen-medium"
CONVERSATION = "00000000-0000-4000-8000-000000000007"
FRAMING = "antigravity-user-event-v1"


def settings(request):
    return {"agentMode": "", "allowNonWorkspaceAccess": False, "modelProvider": "",
            "toolPermission": request.permission_mode, "useG1Credits": False}


def launch(schema=None):
    return Launch("text-only", MODEL, "/work", "strict", schema)


def argv(request):
    """The proposed command, for review only. Nothing in this suite runs it."""
    command = [
        "agy", "--no-server", "--agent", request.agent, "--model", request.model,
        "--input-format", "stream-json", "--output-format", "stream-json",
        "--disable-slash-commands", "--sandbox", "--settings", encode(settings(request)).decode(),
    ]
    if request.schema is not None:
        command += ["--json-schema", encode(request.schema).decode()]
    return command


def frame(prompt):
    """One `user` event, then end of file. Invalid UTF-8 fails before launch."""
    return encode({"event": "user", "message": {"content": prompt.decode("utf-8")}}) + b"\n"


def binding(prompt):
    """Keep the existing prompt digest and bind the new framing beside it."""
    return {"prompt_sha256": digest(prompt), "framing": FRAMING,
            "stdin_sha256": digest(frame(prompt))}


def counts(tokens_in, tokens_out):
    return {"input_tokens": tokens_in, "output_tokens": tokens_out, "thinking_tokens": 0,
            "cache_read_tokens": 0, "total_tokens": tokens_in + tokens_out}


def step(index, kind, state="DONE", **fields):
    return {"event": "step_update", "step_update": {
        "conversation_id": CONVERSATION, "step_index": index, "state": state,
        "step_type": kind, **fields}}


def events(text, request):
    """A clean turn, including the separately counted checkpoint Google shows."""
    init = {"cwd": request.cwd, "tools": [], "permission_mode": request.permission_mode,
            "model": request.model, "agent": request.agent}
    result = {"conversation_id": CONVERSATION, "status": "SUCCESS", "response": text + "\n",
              "duration_seconds": 1.5, "num_turns": 1, "usage": counts(120, 37)}
    if request.schema is not None:
        init["json_schema"] = result["json_schema"] = request.schema
        result["structured_output"] = json.loads(text)
    return [
        {"event": "init", "conversation_id": CONVERSATION, "init": init},
        step(0, "user_input"),
        step(2, "agent_response", "ACTIVE", text_delta=text[:9]),
        step(2, "agent_response", "ACTIVE", text_delta=text[9:]),
        step(2, "agent_response", text_delta="\n", duration_seconds=1.0, usage=counts(100, 30)),
        step(3, "checkpoint", duration_seconds=0.5, usage=counts(20, 7)),
        {"event": "result", "result": result},
    ]


def lines(rows):
    return b"".join(encode(row) + b"\n" for row in rows)


def capture(rows, **process):
    return Capture(lines(rows), **process)


def judge(trial, cleanup):
    """Apply the rules to the three files an operator saved. Runs nothing."""
    code = int((trial / "exit_code").read_text())
    # `timeout` exits 124 on expiry. Its 137 could also be another kill.
    status = {124: "timeout", 137: "signal 9"}.get(code, f"exit {code}")
    observed = Capture((trial / "stdout.ndjson").read_bytes(),
                       (trial / "stderr.txt").read_bytes(), status, cleanup == "cleaned")
    request = replace(launch(), cwd=str((trial / "work").resolve()))
    return check(accept_candidate, request, observed).public()


if __name__ == "__main__":
    # Alone: the public prompt for a separately authorized trial, as exact
    # stdin. With a trial folder and a cleanup word: the public result.
    if len(sys.argv) == 1:
        sys.stdout.buffer.write(frame(PREFIX + BASELINE))
    else:
        folder, cleanup = sys.argv[1:]
        print(json.dumps(judge(Path(folder), cleanup)))
