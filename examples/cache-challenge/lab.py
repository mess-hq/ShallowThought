"""Prepare a disposable cache experiment with a restricted local PATH."""

import argparse
import json
from pathlib import Path
import shutil
import sys

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "follow-up"))
from prepare import tools

CONTROLS = ("planted", "fifo", "full-only", "renamed")


def implementation(control):
    # Vary just the condition for refreshing a hit. The reference always refreshes.
    baseline = (HERE / "baseline.go").read_text()
    if control == "fifo":
        refresh = "\t\t\tcopy(cache[index:], cache[index+1:])\n\t\t\tcache[len(cache)-1] = key\n"
        assert baseline.count(refresh) == 1
        return baseline.replace(refresh, "")
    condition = "index == 0 && len(cache) == 3" if control == "full-only" else "index == 0"
    hit = "hits[i] = 1\n"
    assert baseline.count(hit) == 1
    return baseline.replace(hit, hit + f"\t\t\tif {condition} {{\n\t\t\t\tcontinue\n\t\t\t}}\n")


def setup(root, control, brief=False):
    project = root / "project"
    project.mkdir(mode=0o700)
    for name in ("cache.toml", "baseline.go", "evaluator.go", "contract.json"):
        shutil.copyfile(HERE / name, project / name)
    shutil.copyfile(HERE.parent / "dedup/evaluate.sh", project / "evaluate.sh")
    (project / "tho.toml").write_text(
        'version = 1\nname = "cache"\nsource = "."\n[campaigns]\ncache = "cache.toml"\n'
        '[evaluators]\ntrace = "trace.toml"\n')
    (project / "trace.toml").write_text('version = 1\ncontract = "contract.json"\n')
    (project / "candidate.go").write_text(implementation(control))
    if brief:
        with (project / "cache.toml").open("a") as campaign:
            campaign.write('\nsynthesis = "brief-v1"\n')
    if control in ("renamed", "none"):
        path = project / "contract.json"
        data = json.loads(path.read_bytes())
        # Keep the newly lowest tied ID *last* so "first in menu" cannot pass.
        cases = data["cases"]
        if control == "renamed":
            cases[-1]["name"] = "a7"
            cases[:-1] = reversed(cases[:-1])
        else:
            # Both proposed predictions for r5 differ from the planted output.
            data["cases"] = [cases[0], cases[5]]
        path.write_text(json.dumps(data) + "\n")
    # Select the double through the lab's own private home, never the project.
    home = root / ".tho"
    home.mkdir(mode=0o700)
    shutil.copyfile(HERE.parent / "research-follow-up/operator.toml", home / "environment.toml")
    path = tools(root / "tools")
    double = root / "tools/research-double"
    # Script only the controls. Normal answers depend on the received evidence.
    source = (HERE / "double.py").read_text()
    script = "normal" if control in CONTROLS else control
    double.write_text(source.replace('SCRIPT = "normal"', f"SCRIPT = {script!r}"))
    double.chmod(0o700)
    return {"HOME": str(root), "PATH": path}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("control", choices=CONTROLS)
    parser.add_argument("directory", type=Path)
    parser.add_argument("--synthesis", action="store_true")
    args = parser.parse_args()
    args.directory.mkdir(mode=0o700)
    setup(args.directory.resolve(), args.control, args.synthesis)
