"""Verify a private copy after the writers stop. No admission or launch path."""

import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile


VM = "st-owner-arm64"
READER = "examples/isolated-runner/go-fixture.sh"
HELPER = "examples/isolated-runner/go_recovery.py"
FINAL = "result/go-fixture.json"
REQUIRED = ("selection.json", "candidate.json", "result/plan.json",
            "result/go-guard.json", FINAL, "result/rehearsal.sqlite3")
ADMITTED = "result/guard-admitted"
ROLLBACK = "result/rehearsal.sqlite3-journal"
READS = ("read-1", "read-2")
PIN = "go-fixture.json · SHA-256 ".encode()


def require(ok, reason):
    if not ok:
        sys.exit(f"HOLD · {reason} · preserve all originals and the reservation · no retry")


def contents(path):
    require(path.is_file() and not path.is_symlink(), f"missing or invalid {path.name}")
    return path.read_bytes()


def digest(path):
    return hashlib.sha256(contents(path)).hexdigest()


def pin(mac):
    capture = mac / "observation"
    status = contents(capture / "status")
    require(re.fullmatch(rb"[0-9]{1,3} [0-9]{1,3}\n", status), "incomplete capture status")
    observer, tee = map(int, status.split())
    print(f"Observer exit {observer} · console capture exit {tee}", flush=True)
    require(tee == 0 and observer <= 255, "console capture failed")
    console = contents(capture / "console")
    lines = [line for line in console.splitlines(keepends=True) if b"go-fixture.json" in line]
    require(len(lines) == 1 and re.fullmatch(re.escape(PIN) + rb"[0-9a-f]{64}\n", lines[0]),
            "missing, malformed or conflicting console digest")
    value = lines[0][len(PIN):]
    trusted = capture / "trusted"
    if not trusted.exists():
        with trusted.open("xb") as out:
            out.write(value)
            out.flush()
            os.fsync(out.fileno())
    require(contents(trusted) == value, "console differs from pinned digest")
    return value.strip().decode(), observer


def read(action, path, trusted):
    result = subprocess.run([READER, action, path, trusted], capture_output=True)
    require(result.returncode == 0 and result.stdout, f"{action} rejected the evidence")
    return result.stdout


def manifest(lab, trusted, observation):
    """Guest side. Hash a fixed set in place. Leave unresolved files on disk."""
    require(re.fullmatch("[0-9a-f]{64}", observation), "invalid observation ID")
    require(not (lab / "result").is_symlink(), "invalid result directory")
    marker = lab.parent / f".st-go-spent-{observation}"
    require(contents(marker) == contents(lab / "result/plan.json"), "spent marker mismatch")
    require(digest(lab / FINAL) == trusted, "guest report differs from console")
    entries = {f"result/{p.name}" for p in (lab / "result").iterdir()}
    files = [*REQUIRED, *sorted(entries & {ADMITTED, ROLLBACK})]
    hashes = {name: digest(lab / name) for name in files}
    stage = Path(tempfile.mkdtemp(dir=lab, prefix="reads-"))
    for name in READS:
        (stage / name).write_bytes(read("replay", lab / FINAL, trusted))
        hashes[name] = digest(stage / name)
    require(hashes["read-1"] == hashes["read-2"], "guest replays disagree")
    print(json.dumps({"directory": stage.name, "sha256": hashes,
                      "unresolved": bool(entries.difference(files) or ROLLBACK in entries)}))


def transfer(mac, copy, trusted, observation):
    lab = contents(mac / "lab").decode().strip()
    require(re.fullmatch(r"/[a-zA-Z0-9_./-]+", lab), "invalid lab path")
    # Receive the manifest over the original guest channel before copying
    # any file. No archive paths or commands are taken from the recording.
    raw = subprocess.check_output([
        "limactl", "shell", f"--workdir={lab}/source", VM, "python3", "-IB",
        HELPER, "manifest", lab, trusted, observation,
    ])
    (copy / "manifest.json").write_bytes(raw)
    listing = json.loads(raw)
    stage = listing["directory"]
    require(re.fullmatch("reads-[a-zA-Z0-9_-]+", stage), "invalid replay directory")
    hashes = listing["sha256"]
    required = set(REQUIRED + READS)
    require(isinstance(hashes, dict) and required <= hashes.keys() <= required | {ADMITTED, ROLLBACK}
            and all(re.fullmatch("[0-9a-f]{64}", h) for h in hashes.values())
            and isinstance(listing["unresolved"], bool), "incomplete manifest")
    (copy / "result").mkdir()
    for name, expected in hashes.items():
        source = f"{stage}/{name}" if name in READS else name
        subprocess.run(["limactl", "copy", f"{VM}:{lab}/{source}", copy / name], check=True)
        require(digest(copy / name) == expected, f"manifest mismatch for {name}")
    return listing["unresolved"] or ROLLBACK in hashes


def verify(mac, copy, trusted, approval):
    for name in ("selection.json", "candidate.json"):
        require(contents(mac / name) == contents(copy / name), f"changed {name}")
    require(digest(copy / FINAL) == trusted, "copy differs from console")
    report = json.loads(contents(copy / FINAL))
    guard = report["guard"]
    plan = guard["plan"]
    require(plan["selection"] == json.loads(contents(mac / "selection.json"))
            and plan["candidate"] == json.loads(contents(mac / "candidate.json"))
            and plan["approved_sha256"] == approval, "observation binding mismatch")
    if guard["rows"] or report["cold"][0]["groups"] or (copy / ADMITTED).exists():
        require(contents(copy / ADMITTED) == b"", "invalid guard admission")

    # Reconstruct the two audits from the copied SQLite bytes, including
    # any committed facts that the guard did not manage to save.
    summary = read("verify-copy", copy / "result", trusted)
    (copy / "mac-read").write_bytes(summary)
    require(all(contents(copy / name) == summary for name in READS), "Mac and guest replays disagree")
    wrong = ("1" if trusted[0] == "0" else "0") + trusted[1:]
    bad = subprocess.run([READER, "replay", copy / FINAL, wrong], capture_output=True)
    output = bad.stdout + bad.stderr
    require(bad.returncode != 0 and b"Checker(Untrusted)" in output
            and not re.search(rb"DEMONSTRATED|HOLD|SIMULATED|SIMULATION ONLY|Checker ", output),
            "wrong digest did not fail without a verdict")
    return report, summary


def console_agrees(console, summary, trusted, observer, policy):
    # Delegation prints the enabled controllers. Preflight prints the
    # approved policy. Everything else must match the replay and its pin.
    controllers, _, rest = console.partition(b"\n")
    if sorted(controllers.split()) == [b"cpu", b"memory", b"pids"]:
        console = rest
    preflight = f"Read-only preflight · 0 workload starts · policy SHA-256 {policy}\n".encode()
    console = console.removeprefix(preflight)
    if observer:
        console = console.removesuffix("HOLD · preserve this reservation and its evidence · no retry\n".encode())
    return console == summary + PIN + trusted.encode() + b"\n"


def backup(mac, cleanup):
    require(cleanup in ("confirmed", "unconfirmed"), "unknown cleanup decision")
    trusted, observer = pin(mac)
    approval = contents(mac / "observation/approval").decode().strip()
    require(digest(mac / "selection.json") == approval, "selection differs from approval")
    selection = json.loads(contents(mac / "selection.json"))
    require(digest(mac / "candidate.json") == selection["candidate_sha256"], "candidate mismatch")
    copy = Path(tempfile.mkdtemp(dir=mac, prefix="backup-"))
    unresolved = transfer(mac, copy, trusted, selection["observation"])
    report, summary = verify(mac, copy, trusted, approval)
    guard = report["guard"]
    mode = guard["plan"]["mode"]
    verdict = summary.split()[0].decode()
    if summary.startswith(b"SIMULATION ONLY "):
        verdict = "SIMULATED"
    exited = report["witness"] == {"status": {"Code": 0}, "protocol_complete": True}
    if verdict != "HOLD":
        require((verdict, mode) in (("DEMONSTRATED", "reviewed_fixture"), ("SIMULATED", "simulated"))
                and exited and guard["cleaned"] is True, "inconsistent success evidence")
    console = contents(mac / "observation/console")
    agrees = console_agrees(console, summary, trusted, observer, selection["policy_sha256"])
    if observer or unresolved or cleanup != "confirmed" or not agrees:
        verdict = "HOLD"
    label = "scripted readings" if verdict == "SIMULATED" else mode
    recorded = {True: "recorded", False: "unconfirmed", None: "missing"}
    result = "\n".join([
        f"Backup verified · {copy.name} · two guest replays and Mac agree · wrong digest rejected",
        f"Observer exit {observer} · console agrees {agrees} · report SHA-256 {trusted}",
        f"Experiment · {verdict} · {label}",
        summary.decode().splitlines()[1],
        f"Guard exit {'confirmed' if exited else 'unconfirmed'} · witness {json.dumps(report['witness'])}",
        f"Guard cleanup {recorded[guard['cleaned']]} · journal cleanup {recorded[report['cold'][0]['cleanup']]}"
        f" · independent cleanup {cleanup} · unresolved files {unresolved}",
    ])
    (copy / "VERIFIED").write_text(result + "\n")
    print(result)


if __name__ == "__main__":
    os.umask(0o077)
    try:
        match sys.argv[1:]:
            case ["pin", mac]:
                pin(Path(mac))
            case ["manifest", lab, trusted, observation]:
                manifest(Path(lab), trusted, observation)
            case ["backup", mac, cleanup]:
                backup(Path(mac), cleanup)
            case _:
                sys.exit("usage: go_recovery.py pin MAC | backup MAC confirmed|unconfirmed")
    except (OSError, ValueError, KeyError, IndexError, TypeError, subprocess.CalledProcessError):
        sys.exit("HOLD · incomplete evidence or transfer failed · preserve all files · no retry")
