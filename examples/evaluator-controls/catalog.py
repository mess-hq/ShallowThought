"""Stage the reviewed data for a disposable private home, without running any program."""

import argparse
import hashlib
import json
import os
from pathlib import Path

HERE = Path(__file__).resolve().parent
PIN = HERE.parents[1] / "src/experiment/reviewed_controls/catalog-v1.sha256"
FILENAME = "checks-v1.json"


def package():
    entries = []
    for domain in ("sweep", "reversal"):
        def text(name):
            # Preserve whitespace and line endings inside each file.
            return (HERE / domain / name).read_bytes().decode("utf-8")

        entries.append(dict(format="quantities_v1", plan=text("plan.json"),
                            declaration=text("public/contract.json"), guide=text("public/contract.md"),
                            cases=text("withheld/cases.json")))
    catalog = dict(version=1, rule="evaluator-controls-v3", entries=entries)
    return json.dumps(catalog, ensure_ascii=False, separators=(",", ":")).encode()


def stage(home):
    data = package()
    if hashlib.sha256(data).hexdigest() != PIN.read_text().strip():
        raise ValueError("Catalog differs from the reviewed release policy.")
    if home.is_symlink() or not home.is_dir() or home.stat().st_mode & 0o077:
        raise ValueError("Use an existing private directory with mode 0700.")
    fd = os.open(home / FILENAME, os.O_CREAT | os.O_EXCL | os.O_WRONLY, 0o600)
    with os.fdopen(fd, "wb") as output:
        output.write(data)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("home", type=Path, help="private demo home (existing catalog is never replaced)")
    try:
        stage(parser.parse_args().home)
    except (OSError, ValueError) as error:
        parser.exit(1, f"Catalog setup failed. Check the reviewed inputs and use a fresh private home ({type(error).__name__}).\n")
    print("Staged reviewed catalog v1. No draft was assigned.")
