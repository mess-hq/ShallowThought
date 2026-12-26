"""Private PID 1 in a disposable guest. Never invoke Pi on the host."""

import json
import os
import platform
import subprocess
import sys
import tempfile
from pathlib import Path

from contract import ARGV, CASES, MODELS, PROBE, SETTINGS, authorize, digest, encode
from isolation import check_guest, restrict
from observer import ENV, Observer, starts

PI = "/lab/pi/pi"
CONTROL = "/usr/local/bin/python"
BINARY = "e2719405a4c9ac6629350982a1d7cb62baaf722926157852ac5bea0f04c9bdc0"
TRACER = "751817724af91cb95df566a21a154f9a7dcdd938e700e5cb9a5a47eb19752ea2"


def check_controls(observer, full):
    with tempfile.TemporaryDirectory() as scratch:
        result = observer.measure(
            [CONTROL, "-B", "/lab/prov-5/probe.py", "full" if full else "guard"],
            PROBE, Path(scratch))
        counts = starts(result["traces"], CONTROL)
        if (result["exit"] != 0 or result["stdout"] or result["stderr"] or result["faults"]
                or counts["starts"] != 1 or counts["connect_A"] != int(full)
                or counts["connect_B"] != int(full)
                or counts["helpers"] != 1 or counts["forks"] != 1
                or result["handoffs"] != [digest(PROBE)]
                or counts["denied"] != 1 or result["read_bytes"] != len(PROBE)):
            raise RuntimeError("failed observation control", counts, result)
        rows = result["requests"]
        if full:
            if ([(r["peer"], r["listener"]) for r in rows] != [(1, "A"), (1, "A"), (2, "B")]
                    or any(r["body"].encode() != PROBE for r in rows)):
                raise RuntimeError("failed HTTP control")
        elif rows:
            raise RuntimeError("unexpected control traffic")
        return result


def run(progress):
    progress["stage"] = "isolated Linux arm64 guest"
    check_guest()
    os.umask(0o077)
    case = sys.argv[1]
    if case not in (*CASES, "controls"):
        raise RuntimeError("unknown case")
    progress["stage"] = "pinned tracer"
    package = Path("/lab/strace.deb")
    if digest(package.read_bytes()) != TRACER:
        raise RuntimeError("unknown tracer")
    subprocess.run(["/usr/bin/dpkg-deb", "-x", package, "/tmp/tool"], check=True)
    observer = Observer(case)
    try:
        progress["stage"] = "loopback, Landlock and seccomp"
        observer.listen()
        restrict()
        progress["stage"] = "observation controls"
        result = check_controls(observer, case == "controls")
        if case != "controls":
            progress["stage"] = "executable digest and private configuration"
            if not os.access(PI, os.X_OK) or digest(Path(PI).read_bytes()) != BINARY:
                raise RuntimeError("unapproved executable")
            for root in ENV.values():
                Path(root).mkdir(parents=True, mode=0o700)
            agent = Path(ENV["PI_CODING_AGENT_DIR"])
            for name, value in [("models.json", MODELS), ("settings.json", SETTINGS)]:
                (agent / name).write_bytes(encode(value))
            if any(Path("/work").iterdir()):
                raise RuntimeError("working directory not empty")
            approval = json.loads(Path("/lab/approved.json").read_bytes())
            stdin = authorize(approval, agent)
            progress["stage"] = "Pi tracer setup"
            try:
                result = observer.measure([PI, *ARGV], stdin, Path("/tmp"))
            finally:
                if any(h["executable"] == PI for h in observer.handoffs):
                    progress.update(stage="measurement", faults=sorted(observer.faults))
        result["kernel"] = platform.release()
        result["python"] = platform.python_version()
        return result
    finally:
        observer.close()


if __name__ == "__main__":
    progress = {}
    try:
        observation = run(progress)
    except (OSError, ValueError, RuntimeError, subprocess.SubprocessError):
        # Distinguish refusal before admission from a lost observation after
        # dispatch. Only publish a fixed stage label, never exception text.
        observation = {"unavailable": progress["stage"], "faults": progress.get("faults", [])}
    sys.stdout.buffer.write(encode(observation))
