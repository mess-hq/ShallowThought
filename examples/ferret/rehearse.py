"""One offline workflow at a time. Only the four pinned controls may execute."""
import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import time
import tomllib

from fixture import HERE, PIN, CLAIM, THO, checked, control, project, public, reply, require, sha
import ordinary

CALLS = ["version", "check", "check", "time", "time"]
COUNTEREXAMPLES = {
    "wrong": ("case      tab", "input     [0, 0, 0, 1, 9]", "expected  [34, 92, 116, 34]",
              "actual    [34, 92, 117, 48, 48, 48, 57, 34]"),
    "replacement": ("case      replacement", "input     [0, 0, 0, 3, 239, 191, 189]",
                    "expected  [34, 239, 191, 189, 34]",
                    "actual    [34, 239, 191, 189, 239, 191, 189, 239, 191, 189, 34]"),
    "mutation": ("case      ascii", "input     [0, 0, 0, 6, 70, 101, 114, 114, 101, 116]",
                 "expected  [34, 70, 101, 114, 114, 101, 116, 34]",
                 "actual    [34, 70, 101, 114, 114, 101, 116, 34]",
                 "input mutated to [0, 0, 0, 6, 0, 0, 0, 0, 0, 0]"),
}
GO_LOG = """#!/bin/sh
set -eu
printf '%s\\n' "${5:-$1}" >> "${0%/*}/calls"
PATH=${PATH#*:}
export PATH
exec go "$@"
"""


def tools(root, git=False):
    # No provider is on PATH, even if the double disappears. The Go wrapper
    # logs phases independently of tho, including the identical-file case.
    commands, real = root / "bin", root / "tools"
    commands.mkdir()
    real.mkdir()
    for name in (["go", "mv", "git"] if git else ["go", "mv"]):
        (real / name).symlink_to(Path(shutil.which(name)).resolve())
    (commands / "go").write_text(GO_LOG)
    (commands / "go").chmod(0o700)
    return dict(HOME=root, PATH=f"{commands}:{real}")


def calls(root):
    log = root / "bin/calls"
    return log.read_text().splitlines() if log.exists() else []


def pin(root):
    project(root, "propose")
    src = root / "source"
    src.mkdir()
    shutil.copyfile(root / "baseline.go", src / "baseline.go")
    env = dict(PATH=os.environ["PATH"], GIT_CONFIG_NOSYSTEM="1", GIT_CONFIG_GLOBAL=os.devnull,
               GIT_AUTHOR_DATE="2000-01-01T00:00:00Z", GIT_COMMITTER_DATE="2000-01-01T00:00:00Z")

    def git(*args):
        return subprocess.check_output(["git", "-c", "user.name=Fixture", "-c",
                                        "user.email=fixture@example.invalid", *args], cwd=src, env=env)

    git("init", "--quiet", "--template=", "--object-format=sha1")
    git("add", "baseline.go")
    git("commit", "--quiet", "-m", "Pin baseline")
    task = checked((HERE / "propose.toml").read_bytes(), PIN["propose.toml"])
    require(git("rev-parse", "HEAD").decode().strip() == tomllib.loads(task.decode())["assignment"]["revision"],
            "unexpected baseline commit")
    (root / "propose.toml").write_bytes(task)
    entry = root / "bin/ferret-medium"
    entry.write_bytes(checked((HERE / "medium.sh").read_bytes(), PIN["medium.sh"]))
    entry.chmod(0o700)
    (root / "operator.toml").write_text(
        'version = 1\nworker = "codex"\n[providers.codex]\nexecutable = "ferret-medium"\n'
        'cli_version = "0.179.0"\nsandbox = "read-only"\n'
        '[agents.codex]\nprovider = "codex"\nmodel = "gpt-6.2-sol"\n'
    )


class Trial:
    def __init__(self, arm, name, dest):
        self.last = time.monotonic_ns()
        self.dest = dest
        dest.mkdir(mode=0o700)
        self.root = root = Path(tempfile.mkdtemp(prefix="st2-", dir="/tmp")).resolve()
        self.env = tools(root, git=True)
        self.double = root / "bin/ferret-cli"
        shutil.copyfile(HERE / "double.sh", self.double)
        self.double.chmod(0o700)
        source = control(name)
        self.approved = sha(source)
        (root / "bin/reply").write_bytes(reply(source))
        self.phases = {}
        self.info = dict(arm=arm, control=name, active_human_ms=None, elapsed_ms=self.phases,
                         provider_calls=0, candidate_sha256=self.approved)

    def phase(self, name):
        now = time.monotonic_ns()
        self.phases[name] = round((now - self.last) / 1e6, 3)
        self.last = now

    def tho(self, *args, denied=None):
        p = subprocess.run([THO, *args], cwd=self.root, env=self.env, capture_output=True,
                           stdin=subprocess.DEVNULL)
        if denied:
            require(p.returncode == 1 and denied in p.stderr, f"expected denial: {p.stderr!r}")
        else:
            require(p.returncode == 0, f"{args}: {p.stderr!r}")
        return p.stdout

    def check_request(self):
        captured = self.dest / "capture"
        captured.mkdir()
        for name in PIN["public"]:
            data = (self.root / "bin" / name).read_bytes()
            require(data == public(name), f"different {name}")
            (captured / name).write_bytes(data)
        require((self.root / "bin/launches").read_text() == "exec\n", "expected one launch")
        require(not calls(self.root), "evaluation before review")

    def direct(self):
        self.phase("setup")
        answer, deadline = ordinary.generate(self.double, self.root / "workspace", self.env["PATH"])
        self.check_request()
        self.phase("generation")
        self.phases["interruption"] = None
        require(answer["claim"] == CLAIM, "unexpected claim")
        checked(answer["source"].encode(), self.approved)
        self.info["calls_before_approval"] = calls(self.root)
        self.phase("review")
        self.info.update(ordinary.submit(self.root, answer, self.approved, deadline, self.env["PATH"]))

    def managed(self):
        root = self.root
        pin(root)
        options = ["propose", "--environment", "operator.toml"]
        preview = json.loads(self.tho("plan", *options, "--json"))
        require(preview["input_sha256"] == PIN["checks"] and preview["candidate"] == "pending"
                and "dedup" not in json.dumps(preview), "unexpected assignment")
        owner = subprocess.Popen([THO, "daemon", "serve"], cwd=root, env=self.env)
        limit = time.monotonic() + 10
        while not (root / ".tho/daemon.identity").exists():
            require(owner.poll() is None and time.monotonic() < limit, "daemon startup failed")
            time.sleep(.01)
        require(f"(pid {owner.pid})" in self.tho("daemon", "status").decode(), "wrong owner")
        self.phase("setup")
        receipt = json.loads(self.tho("run", *options, "--allow-provider", "codex",
                                       "--out", "result", "--detach", "--json"))
        run = receipt["run_id"]
        require(receipt["plan_id"] == preview["plan_id"], "plan changed")
        self.tho("attach", run)
        accepted = json.loads(self.tho("status", run, "--json"))
        worker = accepted["worker"]
        self.info.update(run_id=run, attempt_id=worker["attempts"][0]["id"],
                         deadline_unix_ms=receipt["deadline_unix_ms"])
        require(accepted["state"] == "paused" and accepted["cleanup"] == "confirmed"
                and not accepted.get("approved_candidate_sha256") and not accepted["completed"]
                and worker["candidate_sha256"] == self.approved and len(worker["attempts"]) == 1
                and not calls(root), "expected one settled proposal awaiting review")
        self.check_request()
        self.phase("generation")
        # Only kill our own child after the writer is confirmed gone.
        owner.kill()
        require(owner.wait() == -9, "failed to interrupt owner")
        shutil.rmtree(root / "source")
        for name in ("propose.toml", "operator.toml", "bin/reply"):
            (root / name).unlink()
        offline = json.loads(self.tho("status", run, "--json"))
        require(offline["service_health"] == "offline" and offline["state"] == "paused",
                "failed offline recovery")
        self.phase("interruption")
        checked(self.tho("candidate", run), self.approved)
        require(worker["claim"] == CLAIM, "unexpected claim")
        resume = ["resume", "--trust-local", run]
        self.tho(*resume, denied=b"--candidate-sha256")
        self.tho(*resume, "--candidate-sha256", "0" * 64, denied=b"matching")
        self.info["calls_before_approval"] = calls(root)
        require(not self.info["calls_before_approval"], "evaluated without approval")
        self.phase("review")
        self.tho(*resume, "--candidate-sha256", self.approved)
        self.tho("attach", run)
        final = json.loads(self.tho("status", run, "--json"))
        require(final["state"] == "finished" and final["publication"] == "published"
                and final["approved_candidate_sha256"] == self.approved, "unpublished result")
        self.info["recovery"] = []
        for state in (accepted, offline, final):
            require(all(state[k] == receipt[k] for k in ("run_id", "plan_id", "deadline_unix_ms"))
                    and state["worker"] == worker, "recovery changed worker or run")
            self.info["recovery"].append([state["state"], state["service_health"],
                                         state.get("approved_candidate_sha256")])
        self.tho("daemon", "stop")

    def finish(self):
        self.phase("handoff_and_evaluation")
        root = self.root
        launches = (root / "bin/launches").read_text().splitlines()
        require(launches == ["exec"], "wrong launch count")
        bundle = self.dest / "bundle"
        shutil.copytree(root / "result", bundle)
        steps = calls(root)
        shutil.rmtree(root)
        # Only the binary, portable bundle and the Go and mv tools survive.
        with tempfile.TemporaryDirectory() as temp:
            fresh = Path(temp).resolve()
            binary = shutil.copy2(THO, fresh / "tho")
            replay = subprocess.check_output([binary, "replay", "--trust-local", bundle],
                                             env=tools(fresh), cwd=fresh)
            replay_calls = calls(fresh)
            require(replay_calls == CALLS[:3] and b"REPLAY AGREES" in replay, "replay failed")
        self.phase("verification")
        record = json.loads((bundle / "record.json").read_bytes())
        submission = json.loads((bundle / "submission.json").read_bytes())
        require(submission == dict(candidate="candidate.go", claim=CLAIM), "changed submission")
        require(record["version"] == (4 if self.info["arm"] == "managed" else 2),
                "unexpected evidence version")
        if self.info["arm"] == "managed":
            # The ordinary handoff bounds a claim by this same record.
            attempt = record["worker"]["attempts"][0]
            require(attempt["completion"]["stdout"] == ordinary.completion(
                CLAIM, self.approved, record["plan"]["plan_id"], attempt["id"]), "different completion record")
        passed = self.info["control"] == "baseline"
        verdict = "passed" if passed else "rejected"
        require(record["verdict"] == verdict and verdict.upper().encode() in replay,
                "unexpected verdict")
        for role, digest in {**PIN["checks"], "candidate": self.approved}.items():
            require(record["input_sha256"][role] == digest, f"different {role}")
        require(steps == (CALLS if passed else CALLS[:3]), "unexpected evaluation calls")
        require(len(steps) == len(record["attempts"]), "call count disagrees with journal")
        if not passed:
            report = (bundle / "report.txt").read_text()
            for line in COUNTEREXAMPLES[self.info["control"]]:
                require(line in report, "missing counterexample")
            require(not list(bundle.glob("*-time.*")), "timed a rejection")
        evaluation = sum(a["elapsed_ms"] for a in record["attempts"])
        self.phases["shared_evaluation"] = evaluation
        self.phases["handoff"] = round(self.phases.pop("handoff_and_evaluation") - evaluation, 3)
        self.info.update(verdict=verdict, launches=len(launches), calls=steps,
                         replay_calls=len(replay_calls), plan_id=record["plan"]["plan_id"],
                         build=record["tho"], evidence_version=record["version"])
        self.phase("decision")
        data = json.dumps(self.info, indent=2) + "\n"
        (self.dest / "observations.json").write_text(data)
        print(data, flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("arm", choices=("ordinary", "managed"))
    parser.add_argument("out", type=Path)
    args = parser.parse_args()
    args.out.mkdir(mode=0o700)
    for name in ("baseline", *COUNTEREXAMPLES):
        trial = Trial(args.arm, name, args.out.resolve() / name)
        try:
            if args.arm == "ordinary":
                trial.direct()
            else:
                trial.managed()
            trial.finish()
        except BaseException:
            if trial.root.exists():
                trial.info["calls"] = calls(trial.root)
                if args.arm == "managed":
                    # Stop an idle owner only. A busy owner keeps its journal
                    # and slot for explicit inspection and reconciliation.
                    subprocess.run([THO, "daemon", "stop"], cwd=trial.root, env=trial.env)
            (trial.dest / "interrupted.json").write_text(json.dumps(trial.info, indent=2) + "\n")
            print(f"Stopped. Preserve {trial.root} and {trial.dest} for inspection.", flush=True)
            raise
