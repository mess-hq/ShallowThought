"""Fixture-only comparison. Freeze all five rules and the entire schedule before any run."""

import json
import os
from pathlib import Path
import shutil
import signal
import subprocess
import tempfile
import time

import double
import lab
from demo import calls
from prepare import fixture, tools

require = fixture.require
SCHEDULE = ("incident", "r3", "r4", "r6")
CANDIDATES = ("oldest", "fifo", "full-only", "key-one", "newest")
BUDGET = 300


def save(path, data):
    with path.open("x") as stream:
        json.dump(data, stream, indent=2)
        stream.write("\n")


def inputs():
    return {"contract.json": (lab.HERE / "contract.json").read_bytes(),
            "evaluate.sh": (lab.HERE.parent / "dedup/evaluate.sh").read_bytes(),
            "evaluator": (lab.HERE / "evaluator.go").read_bytes(),
            "baseline": (lab.HERE / "baseline.go").read_bytes()}


def freeze(output):
    start = time.monotonic_ns()
    frozen = inputs()
    contract = json.loads(frozen["contract.json"])
    cases = {case["name"]: case for case in contract["cases"]}
    rows = {rule: {name: double.simulate(cases[name]["input"], rule) for name in SCHEDULE}
            for rule in CANDIDATES}
    signatures = {tuple(tuple(row[name]) for name in SCHEDULE[1:]) for row in rows.values()}
    require(len(signatures) == len(rows) == 5, "the fixed schedule must separate all five rules")
    plan = dict(schedule=SCHEDULE, rules=double.RULES, predictions=rows, contract=contract,
                input_sha256={k: fixture.sha(v) for k, v in frozen.items()},
                budget_seconds=BUDGET, max_probes=4,
                generation_ns=time.monotonic_ns() - start,
                prediction_bytes=sum(len(v) for row in rows.values() for v in row.values()),
                follow_up_bytes=sum(len(row[p]) for row in rows.values() for p in SCHEDULE[1:]),
                author_minutes=None, provider_attempts=0)
    path = output / "fixed-plan.json"
    save(path, plan)
    return path, fixture.sha(path.read_bytes())


def invoke(root, env, frozen, case, implementation, deadline):
    with tempfile.TemporaryDirectory(dir=root) as folder:
        scratch = Path(folder)
        (scratch / "evaluate.sh").write_bytes(frozen["evaluate.sh"])
        action = "version"
        if case is not None:
            action = "check"
            (scratch / "implementation").write_bytes(implementation)
            (scratch / "evaluator").write_bytes(frozen["evaluator"])
            save(scratch / "contract.json", dict(version=1, baseline="baseline.go",
                                                 evaluator="evaluator.go", cases=[case], workload={}))
        before = time.monotonic()
        require(before < deadline, "fixed schedule expired")
        # The trusted wrapper execs Go, which can itself start compiler children.
        with subprocess.Popen(["/bin/sh", "./evaluate.sh", action], cwd=scratch,
                              env=dict(env, TMPDIR=folder), stdin=subprocess.DEVNULL,
                              start_new_session=True, stdout=subprocess.PIPE,
                              stderr=subprocess.PIPE) as process:
            try:
                stdout, stderr = process.communicate(timeout=deadline - time.monotonic())
            except BaseException:
                try:
                    os.killpg(process.pid, signal.SIGKILL)
                except ProcessLookupError:
                    pass
                process.communicate()
                raise
        after = time.monotonic()
        require(after < deadline and process.returncode == 0 and not stderr
                and len(stdout) <= 65536, "fixed schedule tool failure")
        return dict(stdout=stdout.decode(), elapsed_ms=round((after - before) * 1000))


def run(destination, candidate, commitment):
    path, digest = commitment
    plan = json.loads(fixture.checked(path.read_bytes(), digest))
    require(tuple(plan["schedule"]) == SCHEDULE and len(set(SCHEDULE)) == plan["max_probes"]
            and plan["budget_seconds"] == BUDGET, "changed fixed schedule")
    cases = {case["name"]: case for case in plan["contract"]["cases"]}
    frozen = {k: fixture.checked(v, plan["input_sha256"][k]) for k, v in inputs().items()}
    baseline = frozen["baseline"]
    implementation = lab.implementation(candidate).encode()
    rows = plan["predictions"]
    survivors = sorted(rows)
    records = []
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp).resolve()
        env = {"HOME": str(root), "PATH": tools(root / "tools")}
        start = time.monotonic()
        deadline = start + BUDGET
        version = invoke(root, env, frozen, None, None, deadline)
        expected_calls = [dict(action="version")]
        for name in SCHEDULE:
            case = cases[name]
            pair = []
            for source in (baseline, implementation):
                check = invoke(root, env, frozen, case, source, deadline)
                row, = json.loads(check["stdout"])
                require(row["name"] == name and row["after"] == case["input"]
                        and all(type(v) is int and 0 <= v <= 255 for v in row["actual"]),
                        "invalid fixed observation")
                pair.append(check)
                expected_calls.append(dict(action="check", probe=name, input=case["input"],
                                           implementation_sha256=fixture.sha(source)))
            require(json.loads(pair[0]["stdout"])[0]["actual"] == case["expected"],
                    "fixed reference failed")
            actual = json.loads(pair[1]["stdout"])[0]["actual"]
            survivors = [rule for rule in survivors if rows[rule][name] == actual]
            records.append(dict(probe=name, actual=actual, survivors=survivors, captures=pair))
        elapsed = round((time.monotonic() - start) * 1000)
        log = root / "tools/calls.jsonl"
        require(calls(log) == expected_calls, "wrong fixed local calls")
        shutil.copyfile(log, destination / "run.jsonl")
    require(records[0]["actual"] != cases[SCHEDULE[0]]["expected"]
            and survivors == [candidate], "fixed schedule failed to identify its fixture")
    save(destination / "checks.json", dict(plan_sha256=digest, version=version, checks=records))
    return dict(policy="fixed", candidate=candidate, probes=list(SCHEDULE), go=len(expected_calls),
                workers=0, directors=0, failures=0, interventions=0, repeated=0,
                elapsed_ms=elapsed, active_human_minutes=None, usage=None, billed_cost=None,
                verify=None, replay=None, survivors=survivors, correctness="rejected",
                stop="schedule_complete")
