"""Submit one reviewed Codex answer. The command never starts a provider."""
import argparse
import json
from pathlib import Path
import subprocess
import time

from fixture import THO, checked, project, public, require


def generate(double, workspace, path):
    # No project, plan, daemon or evaluator is needed to make this request.
    workspace.mkdir()
    (workspace / "response.schema.json").write_bytes(public("response.schema.json"))
    argv = public("argv.txt").decode().splitlines()
    env = dict(HOME=workspace, TMPDIR=workspace, CODEX_HOME=workspace.parent / ".codex", PATH=path)
    started = time.time_ns() // 1_000_000
    result = subprocess.run([double, *argv], input=public("prompt.txt"), cwd=workspace,
                            env=env, capture_output=True, timeout=300, check=True)
    require(max(len(result.stdout), len(result.stderr)) <= 65536, "oversized response")
    # Deliberately read only the fixed double's four events. The operator
    # reviews a real CLI transcript separately before using the same handoff.
    events = [json.loads(line) for line in result.stdout.splitlines()]
    require([e["type"] for e in events] == [
        "thread.started", "turn.started", "item.completed", "turn.completed"
    ], "expected one offline turn")
    item = events[2]["item"]
    require(item["type"] == "agent_message" and item["phase"] == "final_answer", "no answer")
    return json.loads(item["text"]), started + 300_000


def freeze(root, answer, approved, deadline_ms):
    # Use the reviewed bytes once. Never interpolate the claim as raw TOML.
    require(set(answer) == {"source", "claim"}, "expected exactly source and claim")
    data = checked(answer["source"].encode(), approved)
    claim = json.dumps(answer["claim"], ensure_ascii=False)
    require(answer["claim"].strip(), "empty claim")
    project(root, "supplied")
    source = root / "source"
    source.mkdir(mode=0o700)
    (source / "candidate.go").write_bytes(data)
    # Leave a second for process startup before tho freezes its own clock.
    remaining = deadline_ms - time.time_ns() // 1_000_000
    require(2000 <= remaining <= 300_000, "no review time left or invalid deadline")
    budget = remaining // 1000 - 1
    (root / "supplied.toml").write_text(
        f'version = 1\nclaim = {claim}\ncandidate = "candidate.go"\n'
        f'evaluator = "strings"\nbudget_seconds = {budget}\n'
    )
    return budget


def submit(root, answer, approved, deadline_ms, env=None):
    budget = freeze(root, answer, approved, deadline_ms)
    subprocess.run([THO, "run", "supplied", "--foreground", "--out", "result"],
                   cwd=root, env=env, check=True, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE)
    status = json.loads(subprocess.check_output([THO, "status", "result", "--json"],
                                                cwd=root, env=env))
    require(status["deadline_unix_ms"] <= deadline_ms, "handoff extended the deadline")
    checked((root / "result/candidate").read_bytes(), approved)
    return dict(run_id=status["run_id"], deadline_unix_ms=deadline_ms,
                evaluation_budget_seconds=budget, evaluation_deadline_ms=status["deadline_unix_ms"])


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("answer", type=Path, help="original JSON object from the final message")
    parser.add_argument("out", type=Path, help="new private directory")
    parser.add_argument("--candidate-sha256", required=True)
    parser.add_argument("--started-unix-ms", type=int, required=True, help="direct CLI launch time")
    parser.add_argument("--trust-local", action="store_true", required=True)
    args = parser.parse_args()
    args.out.mkdir(mode=0o700)
    result = submit(args.out.resolve(), json.loads(args.answer.read_bytes()),
                    args.candidate_sha256, args.started_unix_ms + 300_000)
    print(json.dumps(result, indent=2))
    print((args.out / "result/report.txt").read_text())
