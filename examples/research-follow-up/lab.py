"""Prepare one disposable quoting project with an offline research worker."""

import argparse
import json
from pathlib import Path
import shutil
import sys

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "follow-up"))
import prepare

CONTROLS = (*prepare.CONTROLS, "opaque", "carriage", "abstain")


def candidate(control):
    return control if control in prepare.CONTROLS else "wrong"


def project(root, control):
    prepare.project(root, candidate(control), HERE / "quoting.toml")
    if control in prepare.CONTROLS:
        return

    path = root / "contract.json"
    contract = json.loads(path.read_bytes())
    first, related, other = contract["cases"]
    if control == "abstain":
        contract["cases"] = [first, other]
    else:
        first["name"], related["name"], other["name"] = "k2", "z7", "a1"
        contract["cases"] = [other, first, related]
        campaign = root / "quoting.toml"
        campaign.write_text(campaign.read_text().replace('first = "combined"', 'first = "k2"'))
        if control == "carriage":
            related["input"][-1] = 13
            related["expected"] = list(rb'"\r"')
    path.write_text(json.dumps(contract, indent=2) + "\n")


def operator(home):
    # The project never selects its own worker. Keep the operator's default in
    # the lab's private home, which tho requires to be closed to other users.
    home.mkdir(mode=0o700)
    shutil.copyfile(HERE / "operator.toml", home / "environment.toml")


def setup(root, control):
    project(root / "project", control)
    operator(root / ".tho")
    path = prepare.tools(root / "tools")
    double = root / "tools/research-double"
    shutil.copyfile(HERE / "double.py", double)
    double.chmod(0o700)
    return {"HOME": str(root), "PATH": path}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("control", choices=CONTROLS)
    parser.add_argument("directory", type=Path, help="new disposable directory")
    args = parser.parse_args()
    args.directory.mkdir(mode=0o700)
    setup(args.directory.resolve(), args.control)
