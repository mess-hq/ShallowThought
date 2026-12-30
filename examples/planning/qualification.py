"""Install one synthetic journal in a fresh private home or inspect and cancel.

The only inputs this driver ever sends at a qualification prompt are I and
an empty line. The normal assignment rehearsal needs no installed runner.
"""

import argparse
import fcntl
import json
import os
import re
import tempfile
from pathlib import Path
from types import SimpleNamespace

from assignment import ASSIGNED, activity, existing, stage, verify
from evaluator import exercise, inert, shown_source
from terminal import HERE, Lab, Window, code, sha


def draft():
    return json.loads((HERE / "evaluator-92/sweep-observed.json").read_bytes())


def private(home):
    if not __debug__:
        raise RuntimeError("run the verification with assertions enabled")
    if (home != home.resolve(strict=True) or not home.is_dir()
            or home.stat().st_uid != os.geteuid() or home.stat().st_mode & 0o077):
        raise ValueError("a fresh, private home is required")
    if (home / "daemon.sock").exists():
        raise RuntimeError("the service must be stopped")


def seed(lab, home, *, version=1):
    """Create once. The source of the copy is disposable and already offline."""
    private(home)
    database = home / "drafts.sqlite3"
    if any(p.name != "go-boundary-v1" for p in home.iterdir()):
        raise FileExistsError("use a fresh qualification home")
    if version == 2:
        from poll import prepare, submission
        record = prepare(lab)
        expected = submission()
    else:
        record = exercise(lab)["preparation"]
        expected = draft()
    proposal = record["basis"]["source"]["proposal"]
    assert record["draft"]["source_sha256"] == sha(expected["source"].encode())
    spent = activity(lab)
    window = lab.open(lab.empty, ("--review", proposal))
    catalog = stage(lab, version)
    window.enter("assign checks", ASSIGNED.replace("v1", f"v{version}"))
    window.close()
    verify(lab, catalog.read_bytes(), [record], version)
    existing(lab)
    assert activity(lab) == spent
    assert not (lab.home / "daemon.sock").exists()
    assert not any(lab.home.glob("drafts.sqlite3-*"))
    inert(lab)
    lock = os.open(home, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW)
    try:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        private(home)
        if any(p.name != "go-boundary-v1" for p in home.iterdir()):
            raise FileExistsError("the destination changed")
        with database.open("xb") as target:
            database.chmod(0o600)
            target.write(lab.database.read_bytes())
            target.flush()
            os.fsync(target.fileno())
        assert database.read_bytes() == lab.database.read_bytes()
    finally:
        os.close(lock)
    return proposal


def cancel_preview(binary, home, proposal, *, eligible, version=1):
    """No terminal, PATH entry or source of commands can supply a grant code."""
    private(home)
    assert re.fullmatch(r"proposal-[0-9a-f]{32}", proposal)
    database = home / "drafts.sqlite3"
    assert not database.is_symlink() and database.is_file()
    before = database.read_bytes()
    if version == 2:
        from poll import submission
        expected = submission()["source"]
        purpose = "isolated-sweep-poll-qualification-v1"
    else:
        expected = draft()["source"]
        purpose = "isolated-sweep-qualification-v2"
    digest = sha(expected.encode())
    with tempfile.TemporaryDirectory() as empty:
        client = SimpleNamespace(binary=binary.resolve(strict=True),
                                 env={"HOME": empty, "THO_HOME": str(home), "PATH": ""})
        window = Window(client, empty, ("--review", proposal))
        try:
            window.enter("evaluator checks", ASSIGNED.replace("v1", f"v{version}"))
            assert shown_source(window.enter("evaluator source", digest)) == expected
            screen = window.enter("evaluator qualify", "19 workload starts")
            if eligible:
                assert digest in screen and "allow this one qualification" in screen
                assert "69,632 B maximum" in screen
                spare = "2,113" if version == 1 else "2,938"
                assert f"{spare} B spare" in screen
                inspected = window.enter("i", "Exact Go source")
                assert code(inspected) != code(screen)
                assert purpose in inspected
                assert "expected_sha256" not in inspected and "input_sha256" not in inspected
                window.enter("", "Cancelled. No grant or starts.")
            else:
                assert "No grant · 0 starts" in screen and "allow this one qualification" not in screen
        finally:
            window.close()
    assert database.read_bytes() == before
    assert not (home / "daemon.sock").exists()
    return screen


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("operation", choices=("seed", "blocked", "cancel"))
    parser.add_argument("proposal", nargs="?")
    parser.add_argument("--poll", action="store_true", help="use the independent shorter-poll assignment")
    args = parser.parse_args()
    home = Path(os.environ["THO_HOME"])
    if args.operation == "seed" and not args.proposal:
        lab = Lab(args.binary)
        try:
            proposal = seed(lab, home, version=2 if args.poll else 1)
        finally:
            lab.close()
        print(proposal)
    elif args.operation != "seed" and args.proposal:
        eligible = args.operation == "cancel"
        screen = cancel_preview(args.binary, home, args.proposal, eligible=eligible, version=2 if args.poll else 1)
        print(screen.split("Type ", 1)[0].strip())
        print("Cancelled" if eligible else "Blocked", "· journal unchanged · 0 grants · 0 starts")
    else:
        parser.error("blocked and cancel require the proposal ID from seed")


if __name__ == "__main__":
    main()
