"""Run eight offline controls and verify and replay copies without a provider."""

import argparse
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import tomllib

import lab
import providers
from demo import calls, command, publish
from prepare import fixture, implementation, tools

require = fixture.require

# Independent acceptance checks. No control label is available in the worker.
EXPECTED = {
    "wrong": ("line-feed", "only-0009", "all-short"),
    "both-long": ("line-feed", "all-short", "only-0009"),
    "replacement": ("euro", "only-fffd", "each-byte"),
    "opaque": ("z7", "only-0009", "all-short"),
    "carriage": ("z7", "only-0009", "all-short"),
}
STOPS = {"baseline": "first_match", "mutation": "input_mutated", "abstain": "abstained"}


def check_inputs(tools_dir, status, preview, destination):
    turn = status["research"]
    worker = json.loads((tools_dir / "worker.json").read_bytes())
    raw = (tools_dir / "stdin.json").read_bytes()
    request = json.loads(raw)
    policy = preview["effective"]["investigation"]["research"]
    require(request == turn["request"] and worker["stdin_sha256"] == fixture.sha(raw),
            "the recorded request differs from the actual stdin")
    providers.worker(worker, turn["completion"], policy["runtime"], policy["schema_sha256"])
    require(set(request) == {"version", "question", "requirements", "framing", "first",
                             "unused", "remaining_ms", "remaining_probes", "max_reply_bytes",
                             "instructions"}, "unexpected disclosure")
    finding = status["finding"]
    observation = finding["observations"][0]
    require(request["first"] == {k: observation[k] for k in
                                 ("probe", "input", "expected", "actual", "after")},
            "wrong first evidence")
    require(request["unused"] == [{"probe": p["name"], "input": p["input"]}
                                  for p in preview["probes"] if p["name"] != finding["first"]],
            "unexpected unused probe information")
    require(request["question"] == finding["question"]
            and all(request[k] == v for k, v in policy["public"].items())
            and fixture.sha(request["instructions"].encode()) == policy["instructions_sha256"]
            and request["remaining_ms"] == status["deadline_unix_ms"] - turn["started_unix_ms"]
            and request["remaining_probes"] == 1
            and request["max_reply_bytes"] == policy["max_reply_bytes"], "wrong public context")
    done = turn["completion"]
    require(json.loads(done["disposition"]["accepted"]["answer"]) == finding["proposal"],
            "wrong admitted proposal")
    for name in ("worker.json", "stdin.json"):
        shutil.copyfile(tools_dir / name, destination / name)


def check_outcome(control, status):
    finding = status["finding"]
    verdict = "passed" if control == "baseline" else "rejected"
    require(status["result"] == finding["correctness"] == verdict, f"{control} wrong verdict")
    require(finding["stop_reason"] == STOPS.get(control, "one_survivor"), f"{control} wrong stop")
    require(bool(status.get("research")) == (control not in ("baseline", "mutation")), "wrong turns")
    if control in STOPS:
        require(finding["selection"] is None and len(finding["observations"]) == 1, "extra work")
        if control == "abstain":
            require(finding["proposal"]["abstention"] and not finding["proposal"]["explanations"],
                    "missing reason")
        return
    probe, fits, excluded = EXPECTED[control]
    selected = finding["selection"]
    first, second = finding["observations"]
    require(first["actual"] != first["expected"] and first["after"] == first["input"],
            "no verified first mismatch")
    require(selected["probe"] == second["probe"] == probe
            and selected["parent"] == first["probe"]
            and selected["predictions"][fits] == second["actual"]
            and selected["predictions"][excluded] != second["actual"]
            and finding["survivors"] == [fits] and finding["contradicted_by"] == {excluded: probe}
            and finding["largest_groups"][probe] == 1 and len(finding["unchecked"]) == 1,
            f"{control} wrong decision or finding")
    if control == "carriage":
        require(selected["predictions"] == {fits: list(rb'"\r"'), excluded: list(rb'"\u000d"')},
                "did not predict both complete carriage return spellings")


def go_calls(preview, finding):
    expected = [{"action": "version"}]
    for row in finding["observations"]:
        for role in ("baseline", "candidate"):
            expected.append(dict(action="check", probe=row["probe"], input=row["input"],
                                 implementation_sha256=preview["input_sha256"][role]))
    return expected


def investigate(root, control, destination, provider="codex"):
    env = lab.setup(root, control)
    providers.select(root, provider)
    project = root / "project"
    log = root / "tools/calls.jsonl"

    def tho(*args):
        return command(fixture.THO, project, env, *args)

    preview = providers.preview(tho, "quoting", provider, destination)
    setting = "operator.toml" if provider == "codex" else "claude.toml"
    explicit = tho("plan", "quoting", "--environment", str(lab.HERE / setting), "--json")
    require(preview["environment_source"] == "home"
            and json.loads(explicit) == {**preview, "environment_source": "explicit"},
            "the default and the same explicit file must give one plan")
    authored = tomllib.loads((project / "quoting.toml").read_text())["investigation"]
    approved = preview["effective"]["investigation"]
    require("predictions" not in authored and "predictions" not in approved
            and authored["research"] == approved["research"]["public"]
            and preview["timing"] == "never" and not log.exists(), "unexpected preview")
    require(preview["input_sha256"]["candidate"] == fixture.sha(implementation(lab.candidate(control))),
            "unexpected candidate")
    status = publish(root, tho, preview, destination, "--allow-provider", provider)
    (destination / "status.json").write_text(json.dumps(dict(status, destination="bundle"), indent=2) + "\n")
    check_outcome(control, status)
    expected = go_calls(preview, status["finding"])
    if status.get("research"):
        check_inputs(log.parent, status, preview, destination)
        expected.insert(3, {"action": "research"})
    require(calls(log) == providers.dispatch(expected, provider), f"{control} unexpected launches {calls(log)}")
    shutil.copytree(root / "bundle", destination / "bundle")
    shutil.copyfile(log, destination / "run.jsonl")
    return preview, status


def run_control(control, destination, provider="codex"):
    root = Path(tempfile.mkdtemp(prefix="st2d-", dir="/tmp")).resolve()
    try:
        result = investigate(root, control, destination, provider)
    except BaseException:
        # A lost response can leave an owner behind. Retain every journal
        # until cleanup, publication, daemon stop and the copy have succeeded.
        print(f"Preserved {root}. Set THO_HOME to {root / '.tho'} and check tho list before retrying.",
              file=sys.stderr, flush=True)
        raise
    shutil.rmtree(root)
    return result


def check_tampering(binary, root, destination, env):
    copy = root / "edited"
    shutil.copytree(destination / "bundle", copy)
    record = json.loads((copy / "record.json").read_bytes())
    record["investigation"]["research"]["request"]["first"]["actual"] = [99]
    edited = json.dumps(record).encode()
    (copy / "record.json").write_bytes(edited)
    (copy / "record.sha256").write_text(f"{fixture.sha(edited)}  record.json\n")
    for args in (["verify"], ["replay", "--trust-local"]):
        result = subprocess.run([binary, *args, "edited"], cwd=root, env=env,
                                capture_output=True, text=True, timeout=10)
        require(result.returncode == 1 and "research request or parent" in result.stderr,
                "altered request went undetected")


def check_copy(root, control, destination, preview, status):
    binary = root / "tho"
    shutil.copy2(fixture.THO, binary)
    env = {"HOME": str(root), "PATH": tools(root / "tools")}
    log = root / "tools/calls.jsonl"
    require(not (root / "tools/research-double").exists(), "worker still present")
    record = providers.views(binary, destination, env, status, log)
    if control == "wrong":
        check_tampering(binary, root, destination, env)
    require(not log.exists(), "verification or refused replay invoked a tool")
    replay = command(binary, destination, env, "replay", "--trust-local", "bundle")
    require("REPLAY AGREES" in replay and not (root / ".tho").exists(), "replay failed")
    finding = status["finding"]
    expected = go_calls(preview, finding)
    require(calls(log) == expected, f"{control} unexpected replay launches")
    shutil.copyfile(log, destination / "replay.jsonl")
    (destination / "replay.txt").write_text(replay)
    provider = status["research_runtime"]["runtime"]
    logins = sum(e["action"] == "login" for e in calls(destination / "run.jsonl"))
    print(f"{provider} {control}  {finding['stop_reason']}  {finding['correctness']}  "
          f"ruled out {finding['contradicted_by']}  fits {finding['survivors']}  "
          f"{len(expected)} Go + {logins} login + {int(bool(status.get('research')))} worker / 0 verify / "
          f"{len(expected)} Go replay", flush=True)
    return record


def compare_providers(output):
    records = []
    for provider in ("codex", "claude"):
        destination = output / provider
        destination.mkdir(mode=0o700)
        preview, status = run_control("wrong", destination, provider)
        with tempfile.TemporaryDirectory() as tmp:
            records.append(check_copy(Path(tmp).resolve(), "wrong", destination, preview, status))
    providers.compare(*records)
    for record in records:
        evidence = record["investigation"]
        selection = evidence["finding"]["selection"]
        require(selection.pop("response_id") == evidence["research"]["completion"]["response_id"],
                "selection and response disagree")
    require(records[0]["investigation"]["finding"] == records[1]["investigation"]["finding"],
            "providers disagreed about the single-turn decision")
    print("Both protocols agree on the single-turn proposal, probe and finding.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("destination", type=Path, help="new directory for portable evidence")
    parser.add_argument("--providers", action="store_true",
                        help="compare the wrong-escape case on both native protocols")
    args = parser.parse_args()
    output = args.destination.resolve()
    output.mkdir(mode=0o700)
    if args.providers:
        return compare_providers(output)
    results = {}
    for control in lab.CONTROLS:
        destination = output / control
        destination.mkdir(mode=0o700)
        preview, status = run_control(control, destination)
        with tempfile.TemporaryDirectory() as tmp:
            check_copy(Path(tmp).resolve(), control, destination, preview, status)
        if control in ("wrong", "both-long"):
            context = status["research"]["request"].copy()
            del context["remaining_ms"]
            finding = status["finding"]
            results[control] = (context, finding["proposal"], finding["selection"]["probe"])
    require(results["wrong"] == results["both-long"], "first scientific contexts or choices differ")
    print("Long-tab controls shared scientific context, proposal and choice. Only later evidence split them.")


if __name__ == "__main__":
    main()
