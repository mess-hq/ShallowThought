"""Pin one original console or verify private copies. Never contacts the guest."""

import argparse
import hashlib
import json
import os
import re
from pathlib import Path


def require(ok):
    if not ok:
        raise ValueError("inconsistent evidence")


def sha(data):
    return hashlib.sha256(data).hexdigest()


def encode(record):
    return json.dumps(record, separators=(",", ":"), ensure_ascii=False).encode()


def read(path):
    require(not path.is_symlink() and path.is_file() and path.stat().st_size <= 2**21)
    return path.read_bytes()


def digest_line(path, label):
    matches = [line for line in read(path).decode().splitlines() if line.startswith(label)]
    require(len(matches) == 1)
    value = matches[0][len(label):]
    require(re.fullmatch("[0-9a-f]{64}", value))
    return value


def pin(root, *, save):
    """The recorded exit and the original console are both required on every read."""
    require(read(root / "observe-status") == b"0\n")
    report = digest_line(root / "observe-console", "Pin before transfer · report SHA-256 ")
    path = root / "report.sha256"
    data = (report + "\n").encode()
    if save and not path.exists():
        require(not (root / "copy").exists())
        with path.open("xb") as target:
            target.write(data)
            target.flush()
            os.fsync(target.fileno())
    require(read(path) == data)
    return report


def selection(root, revision, distribution):
    raw = read(root / "candidate.json")
    plan = json.loads(raw)
    require(encode(plan) == raw)
    require(sha(raw) == digest_line(root / "setup-console", "Selection SHA-256 "))
    require(read(root / "setup-console") == read(root / "inspected"))
    candidate = plan["candidate"]
    require(candidate["revision"] == revision and candidate["distribution_sha256"] == distribution)
    require(candidate["executable_sha256"] == read(root / "executable.sha256").decode().strip())
    require(plan["fixture_sha256"] == sha(read(Path(__file__).parent / "fixtures/qualification.go")))
    require(plan["starts"] == 7 and plan["cumulative_cpu_ms"] == 32)
    # Rust orders paths by components, including directory prefixes.
    items = sorted(plan["tools"].items(), key=lambda pair: pair[0].split("/"))
    listing = "".join(f"{value} {key}\n" for key, value in items)
    require(candidate["toolchain"] == "go1.27.4-linux-arm64+sha256." + sha(listing.encode()))
    imports = "".join(f"packagefile {key[4:-2]}=/{key}\n" for key, _ in items if key.startswith("std/"))
    require(candidate["imports_sha256"] == sha(imports.encode()))
    return sha(raw)


def verify(root):
    report = pin(root, save=False)
    copy = root / "copy"
    raw = read(copy / "report.json")
    require(sha(raw) == report)
    data = json.loads(raw)
    require(encode(data) == raw)
    plan = read(root / "candidate.json")
    require(plan == encode(data["plan"]) == read(copy / "candidate.json"))
    require(data["approved"] == sha(plan) == read(root / "approval").decode().strip())
    spent = json.loads(read(copy / "spent.json"))
    require(spent[0] == data["approved"] and len(spent) == 3)
    require(encode(data["preflight"]) == read(copy / "preflight.json"))
    witness = data["witness"]
    require(encode(witness) == read(copy / "witness.json"))
    require(encode(witness["owner_exit"]) == read(copy / "owner-exit.json"))
    require(encode(data["closed"]) == read(copy / "cumulative-exit.json"))
    adopted = witness["adopted_guard"]
    require(encode([[adopted["guard"], adopted["exit"]]]) == read(copy / "adopted.json"))
    for name, purpose, closed, phases in (
        ("cumulative", "Cumulative", data["closed"], ["limited"]),
        ("four-checks", "Observation", adopted, ["build", "view", "output", "loss"]),
    ):
        folder = copy / name
        start = dict(candidate=data["plan"]["candidate"], claim=name,
                     issued_ms=spent[1], issued_tick=spent[2], purpose=purpose)
        require(encode(start) == read(folder / "start.json"))
        require(encode(name) == read(folder / "disposed.json"))
        require(encode(closed["guard"]) == read(folder / "guard.json"))
        for i, phase in enumerate(phases, 1):
            require(encode(data[phase]) == read(folder / f"phase-{i}.json"))
    received = dict(guard=adopted["guard"], build=data["build"], outside=data["outside"],
                    view=data["view"], output=data["output"])
    require(encode(received) == read(copy / "received.json"))
    folder = copy / "four-checks"
    require(encode([190, sha(data["outside"]["nonce"].encode())]) == read(folder / "descriptor.json"))
    require(encode([witness["active_pid"], witness["marker_sha256"]]) == read(folder / "active.json"))
    mac = read(root / "mac-read")
    require(mac == read(root / "guest-1") == read(root / "guest-2"))
    require(digest_line(root / "mac-read", "Report SHA-256 ") == report)
    require(digest_line(root / "mac-read", "Selection SHA-256 ") == data["approved"])
    require(b"verified 4/4" in mac and b"0 new starts" in mac)
    require(read(root / "wrong-status") == b"1\n" and read(root / "wrong-out") == b"")
    require(b"report digest or boundary evidence failed" in read(root / "wrong-err"))
    return report


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("action", choices=("selection", "pin", "verify"))
    parser.add_argument("root", type=Path)
    parser.add_argument("pins", nargs="*")
    args = parser.parse_args()
    require(args.root.is_dir() and args.root.stat().st_mode & 0o077 == 0)
    if args.action == "selection" and len(args.pins) == 2:
        print(selection(args.root, *args.pins))
    elif args.action == "pin" and not args.pins:
        print(pin(args.root, save=True))
    elif args.action == "verify" and not args.pins:
        print("Private copies agree · report SHA-256", verify(args.root))
    else:
        parser.error("only selection takes revision and distribution pins")


if __name__ == "__main__":
    try:
        main()
    except (ValueError, OSError, KeyError, TypeError, IndexError):
        raise SystemExit("HOLD · preserve the private originals and account for possible starts") from None
