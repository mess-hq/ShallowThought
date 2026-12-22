"""Run the reviewed local controls, then check copies after deleting private state."""

import argparse
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time
import tomllib

from prepare import CONTROLS, HERE, fixture, implementation, project, tools

# Assertions for the demonstration only. The campaign contains no routes.
EXPECTED = {
    "wrong": ("line-feed", ["tab-only"], "rejected"),
    "replacement": ("euro", ["replacement-only"], "rejected"),
    "both-long": ("line-feed", ["all-short-escapes-long"], "rejected"),
    "baseline": (None, ["reference"], "passed"),
    "mutation": (None, None, "rejected"),
}


def command(binary, cwd, env, *args):
    result = subprocess.run(
        [binary, *args], cwd=cwd, env=env, capture_output=True, text=True, timeout=320
    )
    fixture.require(result.returncode == 0, f"{args[0]} failed: {result.stderr.strip()}")
    return result.stdout


def calls(log):
    if not log.exists():
        return []
    return [json.loads(line) for line in log.read_text().splitlines()]


def check_calls(log, control, probes):
    contract = json.loads((HERE / "contract.json").read_bytes())
    inputs = {case["name"]: case["input"] for case in contract["cases"]}
    expected = [{"action": "version"}]
    for probe in probes:
        for candidate in ("baseline", control):
            expected.append(dict(
                action="check", probe=probe, input=inputs[probe],
                implementation_sha256=fixture.sha(implementation(candidate)),
            ))
    fixture.require(calls(log) == expected, f"{control} unexpected Go calls: {calls(log)}")


def publish(root, tho, preview, destination, *extra, campaign="quoting"):
    (destination / "plan.json").write_text(json.dumps(preview, indent=2) + "\n")
    receipt = json.loads(tho("run", campaign, "--approve-plan", preview["plan_id"],
                             *extra, "--out", "../bundle", "--detach", "--json"))
    (destination / "receipt.json").write_text(json.dumps(receipt, indent=2) + "\n")
    # The submitting process has exited. Wait for atomic publication without
    # even a read-only client while the owner chooses and runs the probe.
    deadline = time.monotonic() + 315
    while not (root / "bundle").is_dir():
        fixture.require(time.monotonic() < deadline, "no publication before deadline")
        time.sleep(0.1)
    while True:
        status = json.loads(tho("status", receipt["run_id"], "--json"))
        if status["state"] == "finished":
            fixture.require(status["cleanup"] == "confirmed" and status["publication"] == "published",
                            "cannot confirm cleanup and publication")
            break
        fixture.require(status["state"] in ("running", "settling", "publishing")
                        and time.monotonic() < deadline, f"unexpected state {status['state']}")
        time.sleep(0.1)
    tho("daemon", "stop")
    for key in ("plan_id", "run_id", "deadline_unix_ms"):
        fixture.require(status[key] == receipt[key], f"changed {key}")
    return status


def investigate(root, control, destination):
    work = root / "project"
    project(work, control)
    env = {"PATH": tools(root / "tools"), "HOME": str(root)}
    log = root / "tools/calls.jsonl"

    def tho(*args):
        return command(fixture.THO, work, env, *args)

    preview = json.loads(tho("plan", "quoting", "--json"))
    authored = tomllib.loads((HERE / "quoting.toml").read_text())
    fixture.require(preview["effective"]["investigation"] == authored["investigation"],
                    "preview differs from the reviewed predictions")
    fixture.require(preview["timing"] == "never" and not log.exists(), "unexpected preview")
    fixture.require(preview["input_sha256"]["candidate"] == fixture.sha(implementation(control)),
                    "unexpected candidate")
    status = publish(root, tho, preview, destination)
    finding = status["finding"]
    probe, survivors, verdict = EXPECTED[control]
    chosen = (finding["selection"] or {}).get("probe")
    fixture.require(chosen == probe and status["result"] == verdict, f"{control} wrong result")
    if probe:
        selection = finding["selection"]
        rows = finding["observations"]
        fixture.require(
            selection["parent"] == "combined" and len(selection["predictions"]) == 2
            and rows[0]["actual"] != rows[0]["expected"] and rows[1]["probe"] == probe
            and (rows[1]["actual"] == rows[1]["expected"]) == (control != "both-long"),
            f"{control} wrong observations",
        )
    if survivors is None:
        fixture.require(finding["stop_reason"] == "input_mutated", "mutation missed")
    else:
        fixture.require(finding["survivors"] == survivors, f"{control} wrong survivors")
    probes = ["combined"] + ([probe] if probe else [])
    check_calls(log, control, probes)
    shutil.copytree(root / "bundle", destination / "bundle")
    shutil.copyfile(log, destination / "run.jsonl")
    return finding, probes


def run_control(control, destination):
    # The owner can outlive this driver, even if its receipt never arrived.
    root = Path(tempfile.mkdtemp(prefix="st2c-", dir="/tmp")).resolve()
    try:
        result = investigate(root, control, destination)
    except BaseException:
        print(f"Preserved {root} for inspection. Set THO_HOME to {root / '.tho'} "
              "and check tho list before retrying.", file=sys.stderr, flush=True)
        raise
    # Only a settled run with an acknowledged stop and a complete copy can retire.
    shutil.rmtree(root)
    return result


def check_copy(root, control, destination, finding, probes):
    binary = root / "tho"
    shutil.copy2(fixture.THO, binary)
    env = {"HOME": str(root), "PATH": tools(root / "tools")}
    log = root / "tools/calls.jsonl"
    record = json.loads(command(binary, destination, env, "verify", "bundle", "--json"))
    fixture.require(not log.exists() and record["investigation"]["finding"] == finding,
                    "offline verification launched Go or changed the finding")
    replay = command(binary, destination, env, "replay", "--trust-local", "bundle")
    fixture.require("REPLAY AGREES" in replay and not (root / ".tho").exists(), "replay failed")
    check_calls(log, control, probes)
    shutil.copyfile(log, destination / "replay.jsonl")
    (destination / "replay.txt").write_text(replay)
    print(f"{control}: {probes}, {finding['stop_reason']}, {finding['correctness']}, "
          f"{len(calls(log))} run / 0 verify / {len(calls(log))} replay calls", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("destination", type=Path, help="new directory for portable evidence")
    args = parser.parse_args()
    output = args.destination.resolve()
    output.mkdir(mode=0o700)
    findings = {}
    for control in CONTROLS:
        destination = output / control
        destination.mkdir(mode=0o700)
        finding, probes = run_control(control, destination)
        with tempfile.TemporaryDirectory() as portable:
            check_copy(Path(portable).resolve(), control, destination, finding, probes)
        findings[control] = finding

    a, b = (findings[k]["observations"] for k in ("wrong", "both-long"))
    fixture.require(a[0] == b[0] and a[1]["actual"] != b[1]["actual"], "control did not separate")


if __name__ == "__main__":
    main()
