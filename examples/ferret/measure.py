"""Interleave two trusted, passing artifacts. Never start a provider or change a bundle."""
import argparse
import csv
import json
from pathlib import Path
import re
import shutil
from statistics import median
import subprocess
import tempfile
import time

from fixture import HERE, PIN, checked, passed, require, sha

PAIRS = 24
GROUPS = ("mix", "short", "escape", "text", "repeat", "long")
DURATION = "150ms"


def build(root, inputs, env):
    root.mkdir()
    (root / "contract.json").write_bytes(inputs["contract.json"])
    (root / "implementation.go").write_bytes(inputs["candidate"])
    (root / "evaluator.go").write_bytes(inputs["evaluator"])
    test = checked((HERE / "benchmark_test.go").read_bytes(), PIN["benchmark_test.go"])
    (root / "benchmark_test.go").write_bytes(test)
    # GOPATH and command-line builds can hash the scratch directory into
    # the build ID. Match Ferret's Go directive in an empty local module.
    (root / "go.mod").write_text("module fixture\n\ngo 1.26.0\n")
    subprocess.run(["go", "test", "-trimpath", "-buildvcs=false", "-c", "-o", "bench"],
                   cwd=root, env=env, timeout=90, check=True)
    return sha((root / "bench").read_bytes())


def sample(root, env):
    result = subprocess.check_output(
        ["./bench", "-test.run=^$", "-test.bench=^BenchmarkStrings$", "-test.benchmem",
         "-test.benchtime=" + DURATION, "-test.timeout=30s"],
        cwd=root, env=env, timeout=40, text=True)
    rows = {}
    for line in result.splitlines():
        if not line.startswith("BenchmarkStrings/"):
            continue
        name, count, ns, unit, size, byte_unit, allocs, alloc_unit = line.split()
        group = name.split("/")[1]
        require((unit, byte_unit, alloc_unit) == ("ns/op", "B/op", "allocs/op")
                and group not in rows and int(count) > 0 and float(ns) > 0, "bad observation")
        rows[group] = (int(count), float(ns), int(size), int(allocs))
    require(tuple(rows) == GROUPS, "missing or unexpected group")
    return rows


def parse_power(battery, settings):
    source = re.search(r"^Now drawing from '([^']+)'", battery, re.M)
    modes = re.findall(r"^\s*(powermode|lowpowermode)\s+(\d+)\s*$", settings, re.M)
    # A state that is only half known cannot show equal conditions.
    return dict(source=source[1], **{k: int(v) for k, v in modes}) if source and modes else None


def power(env):
    """The macOS power source and mode, or None when either is unknown."""
    try:
        battery, settings = [
            subprocess.check_output(["pmset", "-g", *topic], env=env, timeout=10,
                                    encoding="utf-8", errors="replace")
            for topic in (["batt"], [])]
    except (OSError, subprocess.SubprocessError):
        return None
    return parse_power(battery, settings)


def collect(out, run, read):
    """Refuse to start off AC. Read the power state before the first pair and after each."""
    state = read()
    require(state is not None, "not started, no samples taken: macOS power source and mode are unknown")
    require(state["source"] == "AC Power", "not started, no samples taken: connect AC power")
    out.mkdir(mode=0o700)
    # Record every change with its place in the series. One entry means none.
    pairs, states = [], [dict(after_pair=0, state=state)]
    with (out / "samples.csv").open("x", newline="") as f:
        log = csv.writer(f, lineterminator="\n")
        log.writerow(["pair", "order", "arm", "group", "N", "ns/op", "B/op", "allocs/op"])
        for i in range(PAIRS):
            order = "BA" if i % 2 else "AB"
            pair = {}
            for label in order:
                pair[label] = run(label)
                for group, values in pair[label].items():
                    log.writerow([i + 1, order, label, group, *values])
                f.flush()
            pairs.append(pair)
            state = read()
            if state != states[-1]["state"]:
                states.append(dict(after_pair=i + 1, state=state))
    return pairs, states


def summarize(pairs):
    require(len(pairs) == PAIRS, "incomplete series")
    stats = {}
    for group in GROUPS:
        a, b = ([p[label][group] for p in pairs] for label in "AB")
        ratios = sorted(y[1] / x[1] for x, y in zip(a, b))
        stats[group] = dict(
            median=median(ratios), band=[ratios[6], ratios[17]],
            median_absolute_gap=median(abs(r - 1) for r in ratios),
            bytes=[median(row[2] for row in arm) for arm in (a, b)],
            allocs=[median(row[3] for row in arm) for arm in (a, b)])
    return stats


def quiet(stats):
    return all(.98 <= row["median"] <= 1.02 and .95 < row["band"][0]
               and row["band"][1] < 1.05 and row["bytes"][0] == row["bytes"][1]
               and row["allocs"][0] == row["allocs"][1] for row in stats.values())


def comparison(stats):
    """B relative to A. Require evidence of safety for every workload group."""
    if any(s[key][1] > s[key][0] for s in stats.values() for key in ("bytes", "allocs")):
        return "allocation regression"
    if any(s["band"][0] >= 1.05 for s in stats.values()):
        return "time regression"
    if any(s["band"][1] >= 1.05 for s in stats.values()):
        return "inconclusive"
    low, high = stats["mix"]["band"]
    if high <= .95:
        return "faster"
    return "comparable" if low > .95 else "inconclusive"


def conclude(stats, states, noise):
    """Keep the numbers from a held series, but never a comparison."""
    numeric = quiet(stats) if noise else None
    hold = None
    if len(states) > 1:
        hold = "the power state changed or became unknown during the series"
    elif numeric is False:
        hold = "identical baseline copies exceeded the noise limits"
    return dict(power=states, noise_pass=numeric, hold=hold,
                comparison=None if noise or hold else comparison(stats))


def measure(tmp, out, inputs):
    env = dict(PATH=f"{Path(shutil.which('go')).parent}:/usr/bin:/bin", HOME=tmp,
               GO111MODULE="on", GOENV="off", GOTOOLCHAIN="local", GOWORK="off",
               GOPROXY="off", CGO_ENABLED="0", GOMAXPROCS="1")
    version = subprocess.check_output(["go", "version"], env=env, text=True).strip()
    binaries = {label: build(tmp / label, inputs[label], env) for label in "AB"}
    candidates = {label: sha(entry["candidate"]) for label, entry in inputs.items()}
    if candidates["A"] == candidates["B"]:
        require(binaries["A"] == binaries["B"], "unequal builds for identical files")
    pairs, states = collect(out, lambda label: sample(tmp / label, env), lambda: power(env))
    stats = summarize(pairs)
    noise = all(value == PIN["checks"]["baseline"] for value in candidates.values())
    return dict(go=version, pairs=PAIRS, benchtime=DURATION, gomaxprocs=1,
                checks=PIN["checks"], candidates=candidates, binaries=binaries,
                benchmark=PIN["benchmark_test.go"], stats=stats, **conclude(stats, states, noise))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("a", type=Path)
    parser.add_argument("b", type=Path)
    parser.add_argument("out", type=Path)
    parser.add_argument("--trust-local", action="store_true", required=True)
    parser.add_argument("--reviewed", nargs=2, default=[PIN["checks"]["baseline"]] * 2,
                        help="approved candidate digests in A B order, defaults to baseline copies")
    args = parser.parse_args()
    start = time.monotonic_ns()
    data = {k: passed(path, digest) for k, path, digest in zip("AB", [args.a, args.b], args.reviewed)}
    require(not args.out.exists(), "choose a new output directory")
    with tempfile.TemporaryDirectory() as directory:
        summary = measure(Path(directory), args.out, data)
    summary["elapsed_ms"] = (time.monotonic_ns() - start) // 1_000_000
    summary["active_human_ms"] = None
    text = json.dumps(summary, indent=2) + "\n"
    (args.out / "summary.json").write_text(text)
    print(text)
    if summary["hold"]:
        raise SystemExit("Hold: " + summary["hold"])
