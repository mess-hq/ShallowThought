"""Submit one reviewed Codex answer. The command never starts a provider."""
import argparse
import json
import os
from pathlib import Path
import re
import subprocess
import time

from fixture import THO, checked, project, public, require

STREAM_LIMIT = 65536
COMPLETION_LIMIT = 4096
# Characters that can hide code from a reviewer. Keep in step with
# `reviewable` in src/experiment/worker.rs.
HIDDEN = re.compile("[\x00-\x08\x0b-\x1f\x7f-\x9f\u00ad\u061c\u180e\u200b-\u200f"
                    "\u2028-\u202e\u2060-\u2069\ufeff]")


def generate(double, workspace, path):
    # No project, plan, daemon or evaluator is needed to make this request.
    workspace.mkdir()
    (workspace / "response.schema.json").write_bytes(public("response.schema.json"))
    argv = public("argv.txt").decode().splitlines()
    env = dict(HOME=workspace, TMPDIR=workspace, CODEX_HOME=workspace.parent / ".codex", PATH=path)
    started = time.time_ns() // 1_000_000
    result = subprocess.run([double, *argv], input=public("prompt.txt"), cwd=workspace,
                            env=env, capture_output=True, timeout=300, check=True)
    require(max(len(result.stdout), len(result.stderr)) <= STREAM_LIMIT, "oversized response")
    # Deliberately read only the fixed double's four events. The operator
    # reviews a real CLI transcript separately before using the same handoff.
    events = [json.loads(line) for line in result.stdout.splitlines()]
    require([e["type"] for e in events] == [
        "thread.started", "turn.started", "item.completed", "turn.completed"
    ], "expected one offline turn")
    item = events[2]["item"]
    require(item["type"] == "agent_message" and item["phase"] == "final_answer", "no answer")
    return json.loads(item["text"]), started + 300_000


def compact(value):
    return json.dumps(value, ensure_ascii=False, separators=(",", ":"))


def completion(claim, digest, assignment="0" * 64, attempt="0" * 32):
    # The record tho keeps for a managed answer. Its ID widths are fixed, so
    # placeholders give an ordinary answer the same room for a claim.
    return compact(dict(assignment_id=assignment, attempt_id=attempt, result=dict(
        kind="completed", claim=claim, candidate_sha256=digest)))


def admit(answer, approved):
    """Apply the managed path's admission limits to one ordinary answer."""
    require(set(answer) == {"source", "claim"}, "expected exactly source and claim")
    claim, source = answer["claim"], answer["source"]
    data = checked(source.encode(), approved)
    require(claim.strip(), "empty claim")
    # The captured stream contained this answer, so it was at least as long.
    # Its limit is below the 1 MiB file limit, which therefore holds too.
    require(len(compact(answer).encode()) <= STREAM_LIMIT, "answer exceeds the stream limit")
    require(len(completion(claim, approved).encode()) <= COMPLETION_LIMIT,
            "claim exceeds the completion limit")
    require(not HIDDEN.search(source), "source has characters that can hide code from review")
    package, _, body = source.lstrip().partition("\n")
    require(package.rstrip() == "package main" and body.strip(),
            "source needs package main on its first line, then a body")
    return data


def freeze(root, answer, approved, deadline_ms):
    # Use the reviewed bytes once. Never interpolate the claim as raw TOML.
    data = admit(answer, approved)
    claim = json.dumps(answer["claim"], ensure_ascii=False)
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


def submit(root, answer, approved, deadline_ms, path=None):
    budget = freeze(root, answer, approved, deadline_ms)
    # The standalone handoff and the rehearsal must use the same lab defaults.
    env = dict(HOME=root, PATH=os.environ["PATH"] if path is None else path)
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
