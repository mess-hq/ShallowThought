"""Check the complete cache experiment, copied evidence and trusted replay offline."""

import argparse
import json
from pathlib import Path
import shutil
import sys
import tempfile

import lab
from demo import calls, command, publish
from prepare import fixture, tools

require = fixture.require
STAGES = ("propose", "challenge", "reopen")
PUBLIC = {"probe", "input", "expected", "actual", "after"}


def check_history(request, finding, index):
    history = request["history"]
    public = {k: v for k, v in request.items() if k != "history"}
    encoded = json.dumps([public, dict(history, parent="")], ensure_ascii=False, separators=(",", ":")).encode()
    require(history["parent"] == fixture.sha(encoded), "wrong public parent")
    eliminated = []
    for i, decision in enumerate(finding["decisions"][:index]):
        observed = finding["observations"][i + 1]
        actual = observed["actual"]
        for name, prediction in decision["selection"]["predictions"].items():
            if prediction == actual:
                continue
            offset = next(j for j, pair in enumerate(zip(prediction, actual)) if pair[0] != pair[1])
            eliminated.append(dict(id=name, probe=observed["probe"], first_difference=offset,
                                   predicted=prediction[offset], actual=actual[offset]))
    require(history["eliminated"] == sorted(eliminated, key=lambda item: item["id"]),
            "wrong contradiction witnesses")


def check_turns(folder, status, preview, destination):
    finding = status["finding"]
    policy = preview["effective"]["investigation"]["research"]
    processes = set()
    for index, turn in enumerate(status["turns"]):
        stage = STAGES[index]
        raw = (folder / f"{stage}.stdin").read_bytes()
        request = json.loads(raw)
        worker = json.loads((folder / f"{stage}.json").read_bytes())
        processes.add(worker["pid"])
        require(worker["files"] == ["response.schema.json"]
                and worker["schema_sha256"] == policy["schema_sha256"]
                and worker["stdin_sha256"] == fixture.sha(raw)
                and request == turn["request"], "wrong handoff")
        require({"--ephemeral", "read-only", "--no-subagents", "--ignore-user-config",
                 "--ignore-rules", "--json", "offline-double"}.issubset(worker["argv"]),
                "unexpected worker arguments")
        require(set(request) == {"version", "question", "requirements", "framing", "first",
                                 "unused", "history", "remaining_ms", "remaining_probes",
                                 "max_reply_bytes", "instructions"}, "unexpected disclosure")
        require(request["question"] == finding["question"]
                and all(request[k] == policy["public"][k] for k in ("requirements", "framing"))
                and fixture.sha(request["instructions"].encode()) == policy["instructions_sha256"]
                and request["remaining_ms"] == status["deadline_unix_ms"] - turn["started_unix_ms"]
                and request["remaining_probes"] == 3 - index, "wrong public inputs or limits")
        history = request["history"]
        require(set(history) == {"stage", "parent", "observations", "survivor", "eliminated",
                                 "remaining_attempts"}, "unexpected history")
        seen = finding["observations"][:index + 1]
        unused = [{"probe": p["name"], "input": p["input"]} for p in preview["probes"]
                  if p["name"] not in {row["probe"] for row in seen}]
        require([request["first"], *history["observations"]]
                == [{k: row[k] for k in PUBLIC} for row in seen]
                and request["unused"] == unused and history["remaining_attempts"] == 3 - index
                and history["stage"] == stage, "wrong observations, limits or unused inputs")
        check_history(request, finding, index)
        expected = (None, "fifo", "oldest")[index]
        require((history["survivor"] or {}).get("id") == expected, "changed survivor")
        if expected:
            frozen = next(item for item in finding["decisions"][index - 1]["proposal"]["explanations"]
                          if item["id"] == expected)
            remaining = [p for p in frozen["predictions"] if p["probe"] in {u["probe"] for u in unused}]
            require(history["survivor"] == dict(frozen, predictions=remaining), "changed predictions")
        done = turn["completion"]
        decision = finding["decisions"][index]
        require(turn["parent_attempt_id"] == status["completed"][2 + 2 * index]["id"]
                and turn["billed_cost"] == "unknown" and done["observation"]["usage"] is None
                and done["observation"]["observed_model"] == "offline-double"
                and decision["response_id"] == done["response_id"]
                and json.loads(done["disposition"]["accepted"]["answer"]) == decision["proposal"],
                "unexpected provenance")
        for suffix in ("json", "stdin"):
            shutil.copyfile(folder / f"{stage}.{suffix}", destination / f"{stage}.{suffix}")
    require(len(processes) == len(status["turns"]), "expected fresh worker processes")


def check_outcome(control, status, preview):
    finding = status["finding"]
    first, second = ("r5", "a7" if control == "renamed" else "r4")
    probes = ["incident", first, second]
    if control != "fifo":
        probes.append("r6")
    require(status["result"] == finding["correctness"] == "rejected", "wrong verdict")
    require(len(status["turns"]) == len(probes) - 1
            and [d["selection"]["probe"] for d in finding["decisions"]] == probes[1:]
            and [r["probe"] for r in finding["observations"]] == probes
            and finding["unchecked"] == [p["name"] for p in preview["probes"]
                                         if p["name"] not in probes],
            "unexpected checks or choices")
    first_choice, challenge = finding["decisions"][:2]
    require(first_choice["selection"]["predictions"] == {
        "fifo": list(map(int, "00000100")), "key-one": list(map(int, "00000101")),
        "newest": list(map(int, "00001011"))}, "unexpected first split")
    require({k for k, v in first_choice["largest_groups"].items() if v == 1} == {"r5"}
            and {k for k, v in challenge["largest_groups"].items() if v == 1}
            == {"r4", "a7" if control == "renamed" else "r7"}, "wrong minimax scores")
    if control == "renamed":
        menu = [p["name"] for p in preview["probes"]]
        require(menu.index("r4") < menu.index("a7"), "tie must defeat menu order")
    else:
        split = challenge["selection"]["predictions"]
        result = finding["observations"][2]
        require(split == {"fifo": list(map(int, "0001000")), "oldest": list(map(int, "0001001"))}
                and result["expected"] == split["oldest"]
                and result["actual"] == split["fifo" if control == "fifo" else "oldest"],
                "wrong evidence on the independent challenge")
    contradictions = {"key-one": first, "newest": first}
    if control == "fifo":
        contradictions["oldest"] = second
        survivor, reason = "fifo", "incumbent_survived"
    else:
        require({k for k, v in finding["decisions"][2]["largest_groups"].items() if v == 1}
                == {"r6"}, "wrong reopened split")
        contradictions["fifo"] = second
        contradictions["oldest" if control == "full-only" else "full-only"] = "r6"
        survivor, reason = ("full-only" if control == "full-only" else "oldest"), "reopen_limit"
        last = finding["observations"][-1]
        require(last["actual"] == list(map(int, "001001" if control == "full-only" else "001000")),
                "wrong final evidence")
    require(finding["contradicted_by"] == contradictions and finding["survivors"] == [survivor]
            and finding["stop_reason"] == reason, "wrong contradictions, survivor or stop")
    return probes


def go_calls(preview, probes):
    expected = [{"action": "version"}]
    for name in probes:
        case = next(p for p in preview["probes"] if p["name"] == name)
        for role in ("baseline", "candidate"):
            expected.append(dict(action="check", probe=name, input=case["input"],
                                 implementation_sha256=preview["input_sha256"][role]))
    return expected


def investigate(root, control, destination):
    env = lab.setup(root, control)
    project = root / "project"
    log = root / "tools/calls.jsonl"

    def tho(*args):
        return command(fixture.THO, project, env, *args)

    operator = ["--environment", "operator.toml"]
    preview = json.loads(tho("plan", "cache", *operator, "--json"))
    policy = preview["effective"]["investigation"]["research"]
    require(preview["timing"] == "never" and not log.exists()
            and policy["max_attempts"] == 3 and policy["max_probes"] == 4
            and policy["public"]["policy"] == "challenge-v1"
            and policy["runtime"]["codex"]["model"] == "offline-double", "wrong preview")
    (destination / "plan.txt").write_text(tho("plan", "cache", *operator))
    status = publish(root, tho, preview, destination, *operator, "--allow-provider", "codex",
                     campaign="cache")
    (destination / "status.json").write_text(json.dumps(status, indent=2) + "\n")
    probes = check_outcome(control, status, preview)
    check_turns(log.parent, status, preview, destination)
    local = go_calls(preview, probes)
    expected = local.copy()
    for i, stage in enumerate(STAGES[:len(probes) - 1]):
        expected.insert(3 + 3 * i, dict(action="research", stage=stage))
    require(calls(log) == expected, "unexpected dispatch")
    shutil.copytree(root / "bundle", destination / "bundle")
    shutil.copyfile(log, destination / "run.jsonl")
    return status, local


def check_copy(root, control, destination, status, expected):
    binary = root / "tho"
    shutil.copy2(fixture.THO, binary)
    env = {"HOME": str(root), "PATH": tools(root / "tools")}
    log = root / "tools/calls.jsonl"
    record = json.loads(command(binary, destination, env, "verify", "bundle", "--json"))
    require(record == json.loads((destination / "bundle/record.json").read_bytes())
            and record["version"] == 8 and record["investigation"]["finding"] == status["finding"]
            and record["investigation"]["turns"] == status["turns"] and not log.exists(),
            "verification changed the evidence or executed a tool")
    replay = command(binary, destination, env, "replay", "--trust-local", "bundle")
    require("REPLAY AGREES" in replay and calls(log) == expected and not (root / ".tho").exists(),
            "wrong replay calls or private state")
    shutil.copyfile(log, destination / "replay.jsonl")
    (destination / "replay.txt").write_text(replay)
    finding = status["finding"]
    print(f"{control}  {finding['stop_reason']}  {finding['correctness']}  "
          f"ruled out {finding['contradicted_by']}  fits {finding['survivors']}  "
          f"{len(expected)} Go + {len(status['turns'])} worker / 0 verify / "
          f"{len(expected)} Go replay", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("destination", type=Path, help="new directory for offline results")
    output = parser.parse_args().destination.resolve()
    output.mkdir(mode=0o700)
    results = {}
    for control in lab.CONTROLS:
        destination = output / control
        destination.mkdir(mode=0o700)
        root = Path(tempfile.mkdtemp(prefix="st2e-", dir="/tmp")).resolve()
        try:
            status, expected = investigate(root, control, destination)
        except BaseException:
            print(f"Preserved {root}. Inspect with THO_HOME={root / '.tho'} before retrying.",
                  file=sys.stderr)
            raise
        shutil.rmtree(root)
        with tempfile.TemporaryDirectory() as tmp:
            check_copy(Path(tmp).resolve(), control, destination, status, expected)
        results[control] = status["finding"]
    planted = results["planted"]
    for control, count in (("fifo", 2), ("full-only", 3)):
        other = results[control]
        require(planted["observations"][:count] == other["observations"][:count]
                and [d["selection"]["probe"] for d in planted["decisions"][:count]]
                == [d["selection"]["probe"] for d in other["decisions"]], "controls diverged early")


if __name__ == "__main__":
    main()
