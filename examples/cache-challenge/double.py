#!/usr/bin/env python3
"""An offline protocol double that simulates policies on the supplied bytes."""

import hashlib
import json
import os
from pathlib import Path
import sys


RULES = {
    "fifo": "Hits never change insertion order.",
    "key-one": "Hits refresh except when the key is 1.",
    "newest": "Hits refresh normally, but a full miss evicts the newest resident.",
    "oldest": "A hit on the oldest resident skips the refresh, even before capacity.",
    "full-only": "Skip refresh on the oldest resident only when the cache is full.",
}


def simulate(trace, policy):
    residents = []
    output = []
    for key in trace:
        hit = key in residents
        output.append(int(hit))
        if hit:
            oldest = residents[0] == key
            if (policy == "fifo" or (policy == "key-one" and key == 1)
                    or (policy == "oldest" and oldest)
                    or (policy == "full-only" and oldest and len(residents) == 3)):
                continue
            residents.remove(key)
        elif len(residents) == 3:
            residents.pop(-1 if policy == "newest" else 0)
        residents.append(key)
    return output


def cite(row):
    expected, actual = row["expected"], row["actual"]
    offset = None
    if expected != actual:
        offset = next((i for i, (a, b) in enumerate(zip(expected, actual)) if a != b),
                      min(len(expected), len(actual)))
    return {"probe": row["probe"], "first_difference": offset}


def answer(request):
    history = request["history"]
    seen = [request["first"], *history["observations"]]
    reply = dict(parent=history["parent"], citations=[cite(row) for row in seen],
                 abstention="", explanations=[])
    policies = {"propose": ["fifo", "key-one", "newest"], "challenge": ["oldest"],
                "reopen": ["full-only"]}[history["stage"]]
    survivor = history["survivor"]
    rows = [survivor["predictions"]] if survivor else []
    for rule in policies:
        predictions = [dict(probe=p["probe"], output=simulate(p["input"], rule))
                       for p in request["unused"]]
        if (any(simulate(row["input"], rule) != row["actual"] for row in seen)
                or predictions in rows or (history["stage"] != "propose" and not survivor)):
            reply.update(abstention="I have no distinct supported rival.", explanations=[])
            break
        rows.append(predictions)
        reply["explanations"].append(dict(id=rule, explanation=RULES[rule],
                                          predictions=predictions))
    return reply


def main():
    tools = Path(__file__).resolve().parent
    raw = sys.stdin.buffer.read()
    request = json.loads(raw)
    schema = Path("response.schema.json")
    files = sorted(p.name for p in Path.cwd().iterdir())
    if (files != [schema.name] or not Path(os.environ["HOME"]).samefile(".")
            or not Path(os.environ["TMPDIR"]).samefile(".")):
        raise SystemExit("unexpected working directory")
    if sys.argv[1] != "exec" or sys.argv[-3:] != ["--output-schema", schema.name, "-"]:
        raise SystemExit("unexpected protocol")
    stage = request["history"]["stage"]
    with (tools / "calls.jsonl").open("a") as log:
        print(json.dumps({"action": "research", "stage": stage}), file=log)
    # Write once per stage. The next process has no need to read previous logs.
    with (tools / f"{stage}.stdin").open("xb") as log:
        log.write(raw)
    with (tools / f"{stage}.json").open("x") as log:
        json.dump(dict(pid=os.getpid(), files=files, argv=sys.argv[1:],
                       schema_sha256=hashlib.sha256(schema.read_bytes()).hexdigest(),
                       stdin_sha256=hashlib.sha256(raw).hexdigest()), log)
    final = dict(id="answer", type="agent_message", phase="final_answer",
                 text=json.dumps(answer(request), separators=(",", ":")))
    for event in [
        dict(type="thread.started", thread_id="offline"),
        dict(type="turn.started", model="offline-double"),
        dict(type="item.completed", item=final),
        dict(type="turn.completed"),
    ]:
        print(json.dumps(event))


if __name__ == "__main__":
    main()
