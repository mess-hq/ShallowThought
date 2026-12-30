"""Stage the reviewed data for a disposable private home, without running any program."""

import argparse
import hashlib
import json
import os
from pathlib import Path

HERE = Path(__file__).resolve().parent
PIN = HERE.parents[1] / "src/experiment/reviewed_controls/catalog-v1.sha256"
FILENAME = "checks-v1.json"


def package(version=1):
    if version not in (1, 2):
        raise ValueError("Unsupported catalog version.")
    entries = []
    for domain in (("sweep", "reversal") if version == 1 else ("poll",)):
        def text(name):
            # Preserve whitespace and line endings inside each file.
            return (HERE / domain / name).read_bytes().decode("utf-8")

        entries.append(dict(format="quantities_v1", plan=text("plan.json"),
                            declaration=text("public/contract.json"), guide=text("public/contract.md"),
                            cases=text("withheld/cases.json")))
    catalog = dict(version=version, rule="evaluator-controls-v3", entries=entries)
    return json.dumps(catalog, ensure_ascii=False, separators=(",", ":")).encode()


def stage(home, version=1):
    data = package(version)
    pin = PIN.with_name(f"catalog-v{version}.sha256")
    if hashlib.sha256(data).hexdigest() != pin.read_text().strip():
        raise ValueError("Catalog differs from the reviewed release policy.")
    if home.is_symlink() or not home.is_dir() or home.stat().st_mode & 0o077:
        raise ValueError("Use an existing private directory with mode 0700.")
    fd = os.open(home / f"checks-v{version}.json", os.O_CREAT | os.O_EXCL | os.O_WRONLY, 0o600)
    with os.fdopen(fd, "wb") as output:
        output.write(data)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("home", type=Path, help="private demo home (existing catalog is never replaced)")
    parser.add_argument("--version", type=int, choices=(1, 2), default=1)
    args = parser.parse_args()
    try:
        stage(args.home, args.version)
    except (OSError, ValueError) as error:
        parser.exit(1, f"Catalog setup failed. Check the reviewed inputs and use a fresh private home ({type(error).__name__}).\n")
    print(f"Staged reviewed catalog v{args.version}. No draft was assigned.")
