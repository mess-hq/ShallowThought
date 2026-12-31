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
    # The reference always refreshes a hit and evicts the oldest resident.
    baseline = (HERE / "baseline.go").read_text()
    if control == "newest":
        eviction = "cache = cache[1:]"
        assert baseline.count(eviction) == 1
        return baseline.replace(eviction, "cache = cache[:len(cache)-1]")
    if control == "fifo":
        refresh = "\t\t\tcopy(cache[index:], cache[index+1:])\n\t\t\tcache[len(cache)-1] = key\n"
        assert baseline.count(refresh) == 1
        return baseline.replace(refresh, "")
    condition = "index == 0 && len(cache) == 3" if control == "full-only" else "index == 0"
    if control == "key-one":
        condition = "key == 1"
    hit = "hits[i] = 1\n"
    assert baseline.count(hit) == 1
    return baseline.replace(hit, hit + f"\t\t\tif {condition} {{\n\t\t\t\tcontinue\n\t\t\t}}\n")


def setup(root, control, brief=False, *, policy=None, script=None):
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
    if policy:
        campaign = project / "cache.toml"
        campaign.write_text(campaign.read_text().replace("challenge-v1", policy))
    if brief:
        with (project / "cache.toml").open("a") as campaign:
            campaign.write('\nsynthesis = "brief-v1"\n')
    if control in ("renamed", "none"):
        path = project / "contract.json"
        data = json.loads(path.read_bytes())
        # Keep the newly lowest tied ID *last* so "first in menu" cannot pass.
        cases = data["cases"]
        if control == "renamed":
            cases[-1]["name"] = "r3a" if policy == "adaptive-v1" else "a7"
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
    if script is None:
        script = "normal" if control in CONTROLS else control
    double.write_text(source.replace('SCRIPT = "normal"', f"SCRIPT = {script!r}"))
    double.chmod(0o700)
    return {"HOME": str(root), "PATH": path}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("control", choices=CONTROLS + ("oldest", "newest", "key-one"))
    parser.add_argument("directory", type=Path)
    options = parser.add_mutually_exclusive_group()
    options.add_argument("--synthesis", action="store_true")
    options.add_argument("--adaptive", action="store_true", help="use the adaptive-v1 policy")
    args = parser.parse_args()
    args.directory.mkdir(mode=0o700)
    setup(args.directory.resolve(), args.control, args.synthesis,
          policy="adaptive-v1" if args.adaptive else None, script="normal")
