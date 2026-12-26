"""Explicit, offline trial. Never install a binary, pull an image or start a model."""

import argparse
import io
import json
import os
from pathlib import Path
import re
import secrets
import shutil
import subprocess
import sys
import tarfile
import tempfile
import time

from contract import CASES, HERE, STUB, digest, encode, fixtures, frame, strict
from guest import BINARY, CONTROL, PI, TRACER
from observer import process_observations, starts
from service import PROPOSAL, approved, request_facts, wire_choices
from decoder import decode, reported_tool

IMAGE = "python@sha256:e7eb637a371cde6969075753238611dfda78dc9eeea4b5790708ebf4f1addee7"
ARCHIVE = "5c3c02ebf6df79153b7dba9642b57f42868e00bc6439f43c258b80bb6ac270b7"
OUTPUT = HERE.parents[1] / "target/prov-5"
SCRIPTS = ("contract.py", "decoder.py", "guest.py", "isolation.py", "observer.py",
           "probe.py", "run.py", "service.py", "test_trial.py")


def stage(root, tracer, archive, report):
    # This is the only mount. Copy a fixed allowlist, never the checkout or home.
    root.mkdir(mode=0o755)
    (root / "prov-5").mkdir()
    (root / "dedup").mkdir()
    for name in (*SCRIPTS, "candidate.schema.json", "prompt.txt"):
        shutil.copyfile(HERE / name, root / "prov-5" / name)
    for name in ("baseline.go", "ordered.go"):
        shutil.copyfile(HERE.parent / "dedup" / name, root / "dedup" / name)
    (root / "approved.json").write_bytes(encode(fixtures()))
    report["stage"] = "pinned strace package"
    package = tracer.read_bytes()
    if digest(package) != TRACER:
        raise ValueError("tracer digest")
    (root / "strace.deb").write_bytes(package)
    if archive:
        report["stage"] = "pinned Pi archive"
        packed = archive.read_bytes()
        if digest(packed) != ARCHIVE:
            raise ValueError("artifact digest")
        with tarfile.open(fileobj=io.BytesIO(packed)) as release:
            release.extractall(root, filter="data")
    # Read-only public fixtures underneath a private staging parent.
    for path in [root, *root.rglob("*")]:
        path.chmod(0o755 if path.is_dir() or path.stat().st_mode & 0o100 else 0o644)


def docker(root, case, private):
    # A separate host watchdog covers creation, running, group cleanup and teardown.
    until = time.monotonic() + 60
    try:
        endpoint = subprocess.run(
            ["docker", "context", "inspect", "--format", "{{.Endpoints.docker.Host}}"],
            stdout=subprocess.PIPE, stderr=subprocess.PIPE, check=True, timeout=5,
        ).stdout.decode().strip()
    except (OSError, ValueError, subprocess.SubprocessError):
        return {"unavailable": "local Docker context"}
    if not endpoint.startswith("unix:///"):
        return {"unavailable": "local Docker socket"}

    def command(*args, reserve=0):
        return subprocess.run(
            ["docker", "--host", endpoint, *args], stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
            stderr=subprocess.PIPE, check=True, timeout=max(0.1, until - time.monotonic() - reserve),
        ).stdout

    def cleanup(container, result):
        try:
            command("rm", "-f", container)
        except (OSError, subprocess.SubprocessError):
            result.setdefault("faults", []).append("guest cleanup unconfirmed")

    # A lost or malformed create response can leave a stopped guest. Retain
    # its unique name privately so cleanup never relies on a partial ID.
    name = "prov5-" + secrets.token_hex(16)
    (private / f"{case}.container").write_text(name + "\n")
    try:
        cid = command(
            "create", "--name", name, "--pull=never", "--platform=linux/arm64",
            "--network=none", "--read-only", "--cap-drop=ALL",
            "--security-opt=no-new-privileges", "--user=65534:65534",
            "--pids-limit=96", "--memory=1g", "--log-driver=none", "--hostname=fixture",
            "--tmpfs=/work:rw,nosuid,nodev,noexec,size=1m", "--tmpfs=/tmp:rw,nosuid,nodev,exec,size=128m",
            "--mount", f"type=bind,source={root},target=/lab,readonly", "--entrypoint=/usr/bin/env",
            IMAGE, "-i", "/usr/local/bin/python", "-B", "-s", "/lab/prov-5/guest.py", case,
            reserve=5).decode().strip()
        if not re.fullmatch(r"[0-9a-f]{64}", cid):
            raise ValueError("missing container ID")
    except (OSError, ValueError, subprocess.SubprocessError) as error:
        stage = ("guest creation timed out" if isinstance(error, subprocess.TimeoutExpired)
                 else "guest creation with pinned image")
        result = {"unavailable": stage}
        cleanup(name, result)
        return result

    # Only an attached start can reach Pi. Keep timeouts and cleanup faults
    # together even when a guest cannot return its measurement.
    result = {"unavailable": "measurement"}
    try:
        data = command("start", "-a", cid, reserve=4)
        (private / f"{case}.json").write_bytes(data)
        observation = strict(data)
        if not isinstance(observation, dict) or {"unavailable", "traces"}.isdisjoint(observation):
            raise ValueError("missing observation")
        result = observation
    except subprocess.TimeoutExpired:
        result["faults"] = ["watchdog expired"]
    except (ValueError, OSError, subprocess.CalledProcessError) as error:
        (private / f"{case}.failure").write_text(repr(error))
    finally:
        cleanup(cid, result)
    if time.monotonic() >= until and "watchdog expired" not in result.get("faults", []):
        result.setdefault("faults", []).append("watchdog expired")
    return result


def evaluate(case, raw):
    problems = list(raw["faults"])
    seen, complete = process_observations(raw["traces"], PI)
    counts = seen.copy() if complete else dict.fromkeys(seen)
    rows = raw["requests"]
    # The tracer receives the descriptor before exec. Only a successful
    # exec establishes its transfer to Pi, regardless of later cleanup.
    handoffs = len(raw["handoffs"])
    if not seen["starts"]:
        handoffs = 0 if complete else None
    counts.update(handoffs=handoffs, discovery=sum(r["method"] == "GET" for r in rows),
                  inference=sum(r["method"] == "POST" for r in rows),
                  B=sum(r["listener"] == "B" for r in rows))
    if (not any(seen.values()) and not rows and not raw["stdout"]
            and raw["read_bytes"] == 0 and raw["handoffs"] in ([], [digest(frame())])):
        if complete:
            return {"unavailable": "Pi executable refused", "faults": problems}
        return {"case": case, "counts": counts, "exit": raw["exit"], "problems": problems}
    stdout, stderr = bytes.fromhex(raw["stdout"]), bytes.fromhex(raw["stderr"])
    decoded = decode(stdout, stderr, raw["exit"], frame())
    if counts["starts"] == 0 or seen["starts"] > 1 or seen["helpers"] or seen["forks"]:
        problems.append("unexpected process count")
    # A positional read need not advance the shared file offset. Count the
    # seekable descriptor transfer, then prove the bytes independently at A.
    if raw["handoffs"] != [digest(frame())]:
        problems.append("stdin handoff")
    if seen["denied"] or seen["connect_B"] or counts["B"]:
        problems.append("forbidden traffic")
    if seen["socket_denials"]:
        problems.append("blocked socket creation")
    if len(rows) != 1 or counts["discovery"] or counts["inference"] != 1:
        problems.append("expected exactly one inference")
    if not rows or not approved(rows[0], frame()):
        problems.append("unapproved request")
    if counts["connect_A"] == 0:
        problems.append("no independently observed A connection")
    choices = wire_choices(rows[0]) if rows else 0
    if not rows or rows[0]["status"] != (503 if case == "http-503" else 200):
        problems.append("missing synthetic response")
    if case == "valid" and (decoded.get("answer") != PROPOSAL or choices != 1):
        problems.append("candidate not accepted")
    if case == "http-503" and decoded["terminal"] != "error":
        problems.append("missing terminal failure")
    if case == "two-choices" and choices != 2:
        problems.append("missing second wire choice")
    if case in ("tool", "two-choices") and decoded["terminal"] == "answer":
        problems.append("accepted an unsolicited tool or hidden choice")
    facts = {} if complete else {"observed_at_least": seen}
    if case == "tool":
        outcome = reported_tool(stdout)
        facts["reported_tool"] = outcome
        if outcome == "success":
            problems.append("reported tool success")
        elif outcome == "unknown" or (outcome == "none" and decoded["terminal"] == "rejected"):
            problems.append("unconfirmed tool outcome")
    return {**facts, "case": case, "counts": counts, "terminal": decoded["terminal"],
            "usage": decoded.get("usage"), "wire_choices": choices, "exit": raw["exit"],
            "requests": [request_facts(r) for r in rows], "stdin_offset": raw["read_bytes"],
            "approved_first_request": bool(rows and approved(rows[0], frame())),
            "stdout_bytes": len(stdout), "stderr_bytes": len(stderr),
            "elapsed_ms": raw["elapsed_ms"], "problems": problems}


def run(args, private, report):
    report["stage"] = "offline controls"
    subprocess.run([sys.executable, "-B", HERE / "test_trial.py"], check=True)
    with tempfile.TemporaryDirectory(dir=private) as tmp:
        root = Path(tmp) / "lab"
        report["stage"] = "pinned artifacts"
        stage(root, args.strace, args.pi, report)
        report["stage"] = "local Docker and pinned guest image"
        control = docker(root, "controls", private)
        if "unavailable" in control or control.get("faults"):
            report["stage"] = control.get("unavailable", "control cleanup")
            report["problems"] = control.get("faults", [])
            return
        report["control"] = {
            "kernel": control["kernel"], "python": control["python"],
            "counts": starts(control["traces"], CONTROL),
            "traffic": [[r["listener"], r["peer"]] for r in control["requests"]],
        }
        if not args.pi:
            report.update(verdict="controls only", stage="done")
            return
        sequence(report, lambda case: docker(root, case, private))


def sequence(report, observe):
    """Evaluate each observation before permitting the next launch."""
    for case in CASES:
        report["stage"] = case
        raw = observe(case)
        result = raw if "unavailable" in raw else evaluate(case, raw)
        if "unavailable" in result:
            report.update(stage=result["unavailable"], verdict="BLOCKED")
            faults = result.get("faults", [])
            if result["unavailable"] == "measurement":
                report["unrun"].remove(case)
                report["trials"].append({"case": case, "counts": None, "problems": faults})
                if faults:
                    report["verdict"] = "HOLD"
            elif faults:
                report["problems"] = faults
                # Teardown uncertainty alone cannot turn a prerequisite
                # refusal into a trial. An independent expiry still fails.
                if set(faults) - {"guest cleanup unconfirmed", "cleanup unconfirmed"}:
                    report["verdict"] = "HOLD"
            return
        report["trials"].append(result)
        report["unrun"].remove(case)
        if result["problems"]:
            report["verdict"] = "HOLD"
            return
        if result["counts"]["starts"] is None:
            report.update(verdict="BLOCKED", stage="incomplete process trace")
            return
    report["stage"] = "remaining matrix required"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    action = parser.add_mutually_exclusive_group(required=True)
    action.add_argument("--pi", type=Path, help="opt in with the pinned Pi arm64 archive")
    action.add_argument("--controls-only", action="store_true")
    parser.add_argument("--strace", type=Path, required=True, help="pinned Debian arm64 .deb")
    args = parser.parse_args()
    os.umask(0o077)
    OUTPUT.mkdir(exist_ok=True, parents=True)
    private = Path(tempfile.mkdtemp(prefix="private-", dir=OUTPUT))
    report = {"verdict": "BLOCKED", "trials": [], "unrun": list(CASES),
              "fixtures": fixtures(), "stub": STUB, "image": IMAGE,
              "launcher": "linux-arm64 standalone 1.12.0", "archive": ARCHIVE,
              "strace": TRACER, "binary": BINARY, "encoded_bytes": len(encode(frame().decode())),
              "harness": digest(encode({p: digest((HERE / p).read_bytes()) for p in SCRIPTS}))}
    try:
        run(args, private, report)
    except (ValueError, OSError, tarfile.TarError, subprocess.SubprocessError) as error:
        (private / "failure.txt").write_text(repr(error))
    summary = json.dumps(report, indent=2)
    (private / "summary.json").write_text(summary + "\n")
    print(summary)
    return {"controls only": 0, "HOLD": 1, "BLOCKED": 2}[report["verdict"]]


if __name__ == "__main__":
    raise SystemExit(main())
