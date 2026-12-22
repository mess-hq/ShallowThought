"""Prepare a disposable ST.2c project without touching the comparison."""

import argparse
import os
from pathlib import Path
import shutil
import sys

HERE = Path(__file__).resolve().parent
FERRET = HERE.parent / "ferret"
sys.path.insert(0, str(FERRET))
import fixture

CONTROLS = ("wrong", "replacement", "both-long", "baseline", "mutation")


def implementation(control):
    if control == "both-long":
        # The first result is identical to wrong. Change just line feed.
        tab = fixture.control("wrong")
        long_line = tab.replace(rb"WriteString(`\n`)", rb"WriteString(`\u000a`)")
        fixture.require(tab != long_line, "missing line feed escape")
        return long_line
    return fixture.control(control)


def project(root, control, campaign=HERE / "quoting.toml"):
    root.mkdir(mode=0o700)
    shutil.copyfile(campaign, root / "quoting.toml")
    for name in ("tho.toml", "strings.toml", "contract.json"):
        shutil.copyfile(HERE / name, root / name)
    for name, path in (
        ("baseline", FERRET / "baseline.go"),
        ("evaluator", FERRET / "evaluator.go"),
        ("evaluate.sh", HERE.parent / "dedup" / "evaluate.sh"),
    ):
        data = fixture.checked(path.read_bytes(), fixture.PIN["checks"][name])
        (root / path.name).write_bytes(data)
    (root / "candidate.go").write_bytes(implementation(control))


def tools(root):
    root.mkdir(mode=0o700)
    local = root / "local"
    local.mkdir(mode=0o700)
    for name in ("go", "mv"):
        binary = shutil.which(name)
        fixture.require(binary, f"need a local {name}")
        (local / name).symlink_to(Path(binary).resolve())
    (local / "python3").symlink_to(Path(sys.executable).resolve())
    shutil.copyfile(HERE / "log_go.py", root / "go")
    (root / "go").chmod(0o700)
    return os.pathsep.join(map(str, [root, local]))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("control", choices=CONTROLS)
    parser.add_argument("directory", type=Path, help="new disposable directory")
    args = parser.parse_args()
    args.directory.mkdir(mode=0o700)
    project(args.directory / "project", args.control)
    tools(args.directory / "tools")
