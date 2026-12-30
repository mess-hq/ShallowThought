"""Independent arithmetic for shorter-poll controls and cold evidence.

Use exact fractional medians and a literal order. This reader is never a
source of inputs to the candidate, the selector or an execution grant.
"""

import argparse
import hashlib
import json
import re
import sqlite3
from collections import Counter
from contextlib import closing
from fractions import Fraction
from pathlib import Path
from statistics import median

CHECKS = ("block", "pass", "latency_miss", "insufficient", "inconclusive")
OUTCOMES = dict(zip("PLB", CHECKS[1:4], strict=True))


def order(cap):
    return [50, cap] + [50, cap, cap, 50] * 6


def category(saved, ratio):
    if saved < 20_000:
        return "B"
    return "P" if ratio <= Fraction(21, 20) else "L"


def score(record):
    cap, expected = record["cap"], record["expected"]
    rows = record["observations"]
    if (record["version"] != 1 or cap not in (10, 25) or expected <= 0
            or [r["poll"] for r in rows] != order(cap)):
        return None
    for i, row in enumerate(rows, 1):
        if (row["id"] != str(i) or row["valid"] is not True or row["bytes"] != expected
                or any(type(row.get(k)) is not int or not 0 <= row[k] < 2**32
                       for k in ("user", "system", "wall"))
                or not 1 <= row["wall"] <= 10_000_000):
            return None

    pairs = []
    for left, right in zip(rows[2::2], rows[3::2], strict=True):
        a, b = sorted((left, right), key=lambda r: r["poll"], reverse=True)
        saving = sum(a[k] - b[k] for k in ("user", "system"))
        pairs.append((Fraction(saving), Fraction(b["wall"], a["wall"])))

    def center(group):
        return tuple(median(column) for column in zip(*group, strict=True))

    counts = Counter(category(*pair) for pair in pairs)
    winner, votes = counts.most_common(1)[0]
    medians = [center(group) for group in (pairs, pairs[::2], pairs[1::2])]
    if votes < 10 or any(category(*point) != winner for point in medians[1:]):
        winner = "inconclusive"
    return winner, counts, medians


def expected(record):
    result = score(record)
    checks = []
    ids = [row["id"] for row in record["observations"]]
    for name in CHECKS:
        item = dict(name=name, state="blocked", observations=ids)
        if result is not None:
            decision, counts, _ = result
            positive = {"block", OUTCOMES.get(decision, decision)}
            item["state"] = "holds" if name in positive else "fails"
            if name == "block":
                item["quantities"] = [dict(name=k, value=counts[k], unit="pairs") for k in "PLB"]
        checks.append(item)
    return checks


def require(ok):
    if not ok:
        raise ValueError("unverified paired evidence")


def digest(data):
    return hashlib.sha256(data).hexdigest()


def encoded(doc):
    return json.dumps(doc, ensure_ascii=False, separators=(",", ":")).encode()


def read_event(path, pin):
    """Use only a closed private copy after the full released replay."""
    require(re.fullmatch(r"[a-f0-9]{64}", pin))
    require(path.is_file() and not path.is_symlink())
    path = path.resolve(strict=True)
    require(not any(path.parent.glob(path.name + "-*")))
    with closing(sqlite3.connect(path.as_uri() + "?mode=ro&immutable=1", uri=True)) as db:
        [(raw,)] = db.execute(
            "SELECT body FROM experiment_events WHERE sha256=? AND length(body)<=4194304", (pin,))
    require(digest(raw) == pin)
    return json.loads(raw)["entry"]["experiment"]


def observation(attempt, setup, i, poll):
    require(attempt["loss"] is None)
    data = attempt["receipt"]["outcome"]["scan"]
    measured, stream = data["measurement"], data["capture"]
    images = {50: "stock_sha256", 10: "ten_sha256", 25: "twenty_five_sha256"}
    require(data["started"] and measured["poll"] == poll
            and measured["request_sha256"] == attempt["payload_sha256"]
            and measured["executable_sha256"] == setup[images[poll]]
            and measured["tree_sha256"] == setup["tree_sha256"])
    require(stream["status"] == {"exit": 0} and not stream["stderr"])
    report = json.loads(bytes(stream["stdout"]))
    totals, scan = report["totals"], report["scan"]
    require(scan["complete"] and not scan["interrupted"] and scan["workers"] == 4
            and scan["entries"] == 224693 and report["issues"]["total"] == 0
            and not totals["lower_bound"] and totals["files"] == 187245
            and totals["dirs"] == 37448 and totals["logical_bytes"] == 154327329
            and totals["allocated_bytes"] == totals["unique_bytes"] == setup["expected_bytes"])
    if i == 26:
        require(data["recheck"]["matched"])
    usage = measured["usage"]
    require(scan["duration_ms"] * 1000 <= usage["wall_us"] <= 3_000_000)
    return dict(id=str(i), poll=poll, valid=True, bytes=totals["unique_bytes"],
                user=usage["user_us"], system=usage["system_us"], wall=usage["wall_us"])


def tools(attempt, names):
    require(attempt["loss"] is None and attempt["receipt"]["outcome"] == "guarded")
    row = attempt["progress"]["row"]
    steps = row["steps"]
    require(row["stop"] is None and row["leaf_removed"] and row["unmounted"]
            and row["tree_removed"] and row["no_children"] and not row["unexpected_children"])
    require([step["program"] for step in steps] == names)
    for step in steps:
        require(step["started"] and step["executed_sha256"] and step["reaped"] == {"Code": 0}
                and not step["truncated"])
    return steps[-1]


def normalized(checks):
    return sorted((c["name"], c["state"], sorted(c["observations"]),
                   sorted((q["name"], q["unit"], q["value"]) for q in c.get("quantities", [])))
                  for c in checks)


def recompute(run):
    terms = run["grant"]["terms"]
    setup = terms["setup"]
    require(terms["purpose"] == "sweep-poll-blocks-v1" and terms["reviewed"]
            and run["stop"] is None and 0 <= run["admitted_us"] <= run["settled_us"] < 300_000_000)
    closed = run["disposal"]["confirmed"]
    require(closed["claim"] == terms["id"] and closed["disposed"] and closed["exit"] == {"Code": 0})
    forecasts = {"both": ["P", "P"], "little": ["B", "B"], "short": ["L", "P"]}
    require(setup["predictions"] == forecasts)
    attempts = run["attempts"]
    require(len(attempts) in (28, 55))
    artifact = tools(attempts[26], ["compile", "link"])["product"]["sha256"]
    blocks, surviving = [], set(forecasts)
    for index, cap in enumerate((10, 25)):
        offset = 28 * index
        scans = attempts[offset:offset+26]
        rows = [observation(a, setup, i, p)
                for i, (a, p) in enumerate(zip(scans, order(cap), strict=True), 1)]
        record = dict(version=1, cap=cap, expected=setup["expected_bytes"], observations=rows)
        attempt = attempts[27 if index == 0 else 54]
        require(digest(encoded(record)) == attempt["payload_sha256"])
        tool = tools(attempt, ["artifact"])
        require(tool["executed_sha256"] == artifact)
        output = json.loads(bytes(tool["stdout"]))
        require(output["version"] == 1 and normalized(output["checks"]) == normalized(expected(record)))
        result, votes, centers = score(record)
        if result != "inconclusive":
            surviving = {key for key in surviving if forecasts[key][index] == result}
        blocks.append(dict(cap=cap, result=result, pairs={k: votes[k] for k in "PLB"},
                           medians=[[str(a), str(b)] for a, b in centers], survivors=sorted(surviving)))
        if index == 0:
            require((result in ("L", "B")) == (len(attempts) == 55))
            if len(attempts) == 28:
                break
    return dict(mode=terms["tested"]["mode"], blocks=blocks, scans=26*len(blocks),
                tool_starts=2+len(blocks), elapsed_us=run["settled_us"])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("database", type=Path)
    parser.add_argument("experiment_sha256")
    args = parser.parse_args()
    try:
        result = recompute(read_event(args.database, args.experiment_sha256))
    except (OSError, sqlite3.Error, TypeError, KeyError, ValueError, IndexError, RecursionError):
        parser.exit(1, "HOLD. No verified complete comparison. Preserve the private copy.\n")
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    main()
