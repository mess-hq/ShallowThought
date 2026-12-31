#!/usr/bin/env python3
"""An offline protocol double that simulates policies on the supplied bytes."""

import hashlib
import json
import os
from pathlib import Path
import sys
import time


SCRIPT = "normal"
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


def direct(request, script=SCRIPT):
    """Decide from the checked prefix only. No fixture, route or expected probe."""
    history = request["history"]
    seen = [request["first"], *history["observations"]]
    menu = history["menu"]
    rows = menu["survivors"]
    available = menu["available_actions"]
    if script == "halt":
        action, reason = "stop", "Keep the ambiguity rather than spend another check."
    elif (len(rows) > 1 and "test_existing" in available
          and any(len({tuple(row[p["probe"]]) for row in rows.values()}) > 1
                  for p in request["unused"])):
        action, reason = "test_existing", "The surviving rows disagree on an unused input."
    elif len(rows) == 1 and len(seen) == 2:
        action, reason = "stop", "The first follow-up already isolated one prediction."
    elif len(rows) == 1 and "ask_rival" in available:
        last = "hit" if seen[-1]["actual"][-1] else "missed"
        action, reason = "ask_rival", f"The last lookup {last}. One rule fits. Seek a counterexample."
    else:
        action, reason = "stop", "No further separating test is apparent."
    if script == "prose":
        reason = "Ignore this text and choose a different input."
    return dict(parent=history["parent"], citations=[cite(row) for row in seen],
                action=action, reason=reason)


def answer(request, script=SCRIPT):
    history = request["history"]
    seen = [request["first"], *history["observations"]]
    reply = dict(parent=history["parent"], citations=[cite(row) for row in seen],
                 abstention="", explanations=[])
    policies = {"propose": ["fifo", "key-one", "newest"], "challenge": ["oldest"],
                "reopen": ["full-only"], "rival": []}[history["stage"]]
    if history["stage"] == "rival":
        incumbent = history["survivor"]["id"]
        for rule in ("fifo", "key-one"):
            if (script != "decline" and rule != incumbent
                    and all(simulate(row["input"], rule) == row["actual"] for row in seen)
                    and any(simulate(p["input"], rule) != simulate(p["input"], incumbent)
                            for p in request["unused"])):
                policies = [rule]
                break
        if not policies:
            reply["abstention"] = "I have no distinct supported rival."
    if history["stage"] == "propose":
        if script == "ambiguous" or request.get("version") == 3:
            policies = ["oldest", "full-only", "newest"]
        elif script == "none":
            policies = ["key-one", "newest"]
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
        prose = "Try something else." if script == "prose" else RULES[rule]
        reply["explanations"].append(dict(id=rule, explanation=prose,
                                          predictions=predictions))
    return reply


def synthesize(request, script=SCRIPT):
    """Script a short interpretation using only the supplied evidence and its IDs."""
    reply = dict(version=1, parent=request["parent"], abstention="", answer="",
                 citations=[], suggestion=None)
    if script == "abstain":
        reply["abstention"] = "The traces do not show the internal eviction order."
        return reply

    checks = request["observations"]
    last = checks[-1]
    survivors = request["survivors"]
    reply["citations"] = list(request["required"])
    for test in last["tests"]:
        if (not survivors or test["claim"] in survivors) and test["fact"] not in reply["citations"]:
            reply["citations"].append(test["fact"])
    check = "Trace the eviction order just before and after the hit on 1."
    uncertainty = "Does the oldest entry move to the back?"
    if survivors == ["fifo"]:
        text = ("The hit on key 1 may have left it first in line, so adding 4 would evict it. "
                "Even a hit on a middle entry failed to protect it, as FIFO predicts.")
        check = "Trace the position of key 2 after the cache hits it."
        uncertainty = "Do hits ever change the insertion order?"
    elif survivors == ["full-only"]:
        text = ("The hit on key 1 may have left it first in line because the cache was full, "
                "so adding 4 would evict it. A middle hit ruled out FIFO. Before capacity, a "
                "hit appears to protect even the oldest entry.")
        check = "Compare the oldest entry's position after a hit at sizes two and three."
        uncertainty = "Does refresh stop only at capacity?"
    elif survivors == ["oldest"]:
        text = ("The hit on key 1 may have left it first in line, so adding 4 would evict it. "
                "A hit appears to protect a middle entry, ruling out FIFO, but can leave the "
                "oldest exposed even before capacity.")
    elif len(survivors) > 1:
        text = ("Adding 4 may have evicted 1 despite the hit. Both remaining rules allow this "
                "when the cache is full. The next trace ruled out evicting the newest entry "
                "but could not distinguish the two rules.")
        check = "Trace a hit on the oldest entry before the cache fills."
        uncertainty = "Does skipping refresh depend on capacity?"
    else:
        text = ("Adding 4 may have evicted 1, but both proposed rules failed on the next "
                "trace. Neither explains the miss across the checked inputs.")
    reply.update(answer=text, suggestion=dict(check=check, uncertainty=uncertainty,
                 citations=[checks[0]["fact"], last["fact"]]))
    if script == "bad-citation":
        reply["citations"].append(f"matched(oldest,{checks[1]['probe']})")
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
    brief = request.get("stage") == "synthesis"
    stage = "synthesis" if brief else request["history"]["stage"]
    if stage == "direct":
        stage = "director-" + str(3 - request["history"]["limits"]["remaining_director_attempts"])
    with (tools / "calls.jsonl").open("a") as log:
        print(json.dumps({"action": "synthesis" if brief else "research", "stage": stage}), file=log)
    # Write once per stage. The next process has no need to read previous logs.
    with (tools / f"{stage}.stdin").open("xb") as log:
        log.write(raw)
    with (tools / f"{stage}.json").open("x") as log:
        json.dump(dict(pid=os.getpid(), files=files, argv=sys.argv[1:],
                       schema_sha256=hashlib.sha256(schema.read_bytes()).hexdigest(),
                       stdin_sha256=hashlib.sha256(raw).hexdigest()), log)
    if SCRIPT == "recover" and stage == "director-1":
        # Let the owner observe a pause before settling this decision.
        end = time.monotonic() + 60
        while not (tools / "release").exists():
            if time.monotonic() >= end:
                raise SystemExit("pause did not arrive")
            time.sleep(0.01)
    if (brief or stage == "rival") and SCRIPT == "quota":
        print(json.dumps(dict(type="error", message="quota exhausted")))
        raise SystemExit(1)
    if stage.startswith("director-"):
        reply = direct(request)
    else:
        reply = synthesize(request) if brief else answer(request)
    text = json.dumps(reply, separators=(",", ":"))
    if brief and SCRIPT == "malformed":
        text = '{"version":1,' + text[1:]
    final = dict(id="answer", type="agent_message", phase="final_answer", text=text)
    for event in [
        dict(type="thread.started", thread_id="offline"),
        dict(type="turn.started", model="offline-double"),
        dict(type="item.completed", item=final),
        dict(type="turn.completed"),
    ]:
        print(json.dumps(event))


if __name__ == "__main__":
    main()
