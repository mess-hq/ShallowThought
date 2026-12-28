"""Replay source evidence only. This version has no live observation or launch path."""

import hashlib
import json
import sys
from pathlib import Path


CEILING = {
    "wall_ms": 60_000, "cpu_ms": 30_000, "memory_bytes": 2 << 30,
    "processes": 256, "scratch_bytes": 8 << 30, "stdout_bytes": 4096, "stderr_bytes": 4096,
}
RESERVE_MS = 10_000
STREAM_CAP = 65_536
NO_RUN = {
    "starts": 0, "active_backend": None, "cleanup": "not-started",
    "delivery": "none", "measurement": None,
}

# Pin identities separately. Check claims along both axes so a changed
# statement can be located without storing a second copy of the matrix.
HEADER = "ca05eabfe5bc60fa2a1a3745c28c36ca44835f3c09d4305fb807c12a3a0b5e51"
ROWS = {
    "msb-mac": "68e2e2a2fd6d2c3a846035594a993592fd10637a47e6bd170c146279b4d426fd",
    "tokimo-mac": "feb9afcda92dbbab5dc9603d89533da0afcaa4f40cda8e13c9c3f8b2adbf8d28",
    "msb-linux": "0c10916472da8843888889b0c2fa5cdd4542acb5ddea2b17220c4cedcc6c7eda",
    "tokimo-ch": "1d9b848cce142053dd0fd331b721d0c3c5c3065e0ac6b1c0c5f42f24a1adf9d1",
    "tokimo-bwrap": "0c31f11f156004dcebde2a49b2d60c77ffe6bb8cfb746e7387d8c6a87892dcfa",
}
CONTROLS = {
    "wall_ms": "b11833ce7b4509927fd11a4a11c8683829e3b20a58abcf46b175658c1bd22e78",
    "cpu_ms": "8707a711bbd148c44e32f5bab2aeaced422ee45537ede29d48452c28fc50f094",
    "memory_bytes": "55b5f614ec7ef929094b7881fdda19ecadd1d489396434fe67da0aad5f4d9864",
    "processes": "8f818194d5bbe9096fe90f3f26c107b7bf2bacbfbbe4e13403d007799d102902",
    "scratch_bytes": "edf04001d89385bb92fb5cba0d02aec7978c482a32617e15aa5fcc6e74006368",
    "stdout_bytes": "9133896abffa5e0e890d04454f63a3d9669872dc3ea0dfb76b497f43148b8afd",
    "stderr_bytes": "44c29d950fe2f146567e42fcd283177a1760c3ccf7da20f6c5a7a0e4e1ac12f3",
    "teardown": "a298c0512e9cfb8390c29bc7ee679ce78fde579cf6cea407861294e61f09e515",
}
SCOPES = {
    "all rows": "ee0082c23151d7aa05b00afc2b800c1e32409ff3b5b590e36696814c03258fd4",
    "macos/arm64": "002d83cd43a1b2c2d8bee208803c0ae6a9462e0041d325e510551b67d6644ee6",
    "linux/amd64": "2834927ca095996326c55f781cfd76a4e5d95552949537c6557fbeee11c8aa92",
    "msb-mac": "5ec7be0edf0c2f4532c6e346857e1e13f2882256858a4c273054bb6c2dcb62a4",
    "tokimo-mac": "147ef80d18fb3ab5a51010cd133093fc44b0895850afde51e9ac27ce961fe975",
    "msb-linux": "3a789979a52a0e21fa8f70544a0cf4e286ced79f9a39e3a3ebaa0ac5dd83a65f",
    "tokimo-ch": "2fb5dadd5cd2a2919676ea164cd642532172213203ba1f070b02c6195db8cdab",
    "tokimo-bwrap": "6fa4a92baa1f149a1d9d62dffebd140a79a6d16d95c3b61583861e15b52c67b5",
}


def require(ok, reason):
    if not ok:
        raise ValueError(reason)


def fields(value, keys, where):
    require(type(value) is dict, f"{where} needs an object")
    for key in keys:
        require(key in value, f"{where} missing {key}")
    require(len(value) == len(keys), f"{where} unexpected field")


def canonical(value):
    # Python equality alone would allow false or 0.0 to stand in for zero starts.
    return json.dumps(value, sort_keys=True, allow_nan=False, separators=(",", ":")).encode()


def digest(value):
    return hashlib.sha256(canonical(value)).hexdigest()


def unique(pairs):
    result = {}
    for key, value in pairs:
        require(key not in result, "duplicate JSON key")
        result[key] = value
    return result


def read(path):
    require(path.is_file() and not path.is_symlink(), "expected regular matrix.json")
    with path.open("rb") as stream:
        raw = stream.read(65_537)
    require(len(raw) <= 65_536, "oversized matrix.json")
    return json.loads(raw.decode("utf-8"), object_pairs_hook=unique)


def policy(value):
    fields(value, ("asked", "held", "command_ms", "cleanup_reserve_ms", "retention_bytes"),
           "phase policy")
    require(canonical(value["asked"]) == canonical(CEILING), "changed proposed envelope")
    held = value["held"]
    fields(held, CEILING, "held limits")
    for key, ceiling in CEILING.items():
        limit = held[key]
        require(type(limit) is int and 0 < limit <= ceiling, f"{key} must be positive and within ask")

    command = value["command_ms"]
    require(type(command) is int and 0 < command <= 5000, "command deadline exceeds five seconds")
    require(canonical(value["cleanup_reserve_ms"]) == canonical(RESERVE_MS)
            and held["wall_ms"] > RESERVE_MS, "preserve the ten-second cleanup reserve")
    require(canonical(value["retention_bytes"]) == canonical(STREAM_CAP), "changed retention rule")
    return held


def first_gap(gates):
    """ISO.0a ordering. An empty list of gaps carries no authority."""
    for key, state in gates:
        if state == "missing":
            return "BLOCKED", key
        if state == "unresolved":
            return "HOLD", key
        require(state == "met", f"{key} invalid state")
    return None


def assess(row, run):
    if canonical(run) != canonical(NO_RUN):
        return "HOLD", "reconcile"
    prerequisite = row["prerequisite"]
    return first_gap([
        (prerequisite["id"], prerequisite["state"]),
        ("installation", row["installation"]["state"]),
        # Source review cannot establish live admission or whole-phase guarantees.
        ("common", "unresolved"),
        ("phase-accounting", "unresolved"),
    ])


def expand(matrix, name, key):
    row = matrix["rows"][name]
    host = matrix["platforms"][row["host"]][key]
    common = matrix["controls"][key]
    return {"scope": common["scope"], "unit": common["unit"],
            "held": matrix["policy"]["held"].get(key, "independent confirmation"),
            "owner": common["owner"], "requires": common["requires"],
            "runtime": row["runtime"][key], "observe": host["observe"],
            "enforce": host["enforce"], "after_loss": host["after_loss"],
            "gap": host["gap"], "next": host["next"],
            "source": host["source"], "trace": row["trace"]}


def verify_controls(matrix):
    """Check every claim, even behind a blocked prerequisite."""
    rows = matrix["rows"]
    platforms = matrix["platforms"]
    controls = matrix["controls"]
    fields(platforms, ("macos/arm64", "linux/amd64"), "host designs")
    fields(controls, CONTROLS, "whole-phase controls")
    for host, entries in platforms.items():
        fields(entries, CONTROLS, host)
        for key, details in entries.items():
            fields(details, ("observe", "enforce", "after_loss", "gap", "next", "source"),
                   f"{host} {key}")

    runtimes = {name: row["runtime"] for name, row in rows.items()}
    scopes = {"all rows": controls, **platforms, **runtimes}
    changed = []
    for scope, expected in SCOPES.items():
        if digest(scopes[scope]) != expected:
            if scope in platforms:
                affected = ", ".join(name for name in ROWS if rows[name]["host"] == scope)
                scope = f"{scope} ({affected})"
            changed.append(scope)

    columns = []
    for key, expected in CONTROLS.items():
        fields(controls[key], ("unit", "scope", "owner", "requires"), f"all rows {key}")
        evidence = [controls[key], {h: p[key] for h, p in platforms.items()},
                    {name: claims[key] for name, claims in runtimes.items()}]
        if digest(evidence) != expected:
            columns.append(key)
    # Multiple edits can affect different intersections. Report the two
    # sets independently instead of guessing which pairs changed.
    require(not changed and not columns,
            f"changed control evidence in {', '.join(changed)} for {', '.join(columns)}")


def validate(matrix):
    header = ("schema", "base", "kind", "iso_0a_sha256", "sources")
    fields(matrix, (*header, "policy", "run", "controls", "platforms", "rows"), "matrix")
    require(digest({k: matrix[k] for k in header}) == HEADER,
            "changed source snapshot, pin or provenance")
    policy(matrix["policy"])
    require(canonical(matrix["run"]) == canonical(NO_RUN),
            "unsupported run or measurement, hold charges and reconcile possible effects")

    rows = matrix["rows"]
    fields(rows, ROWS, "configuration set")
    for name, expected in ROWS.items():
        row = rows[name]
        require(type(row) is dict, f"{name} needs a row")
        fields(row.get("runtime"), CONTROLS, name)
        require(digest({k: v for k, v in row.items() if k != "runtime"}) == expected,
                f"{name} changed configuration, asset, starting outcome or prerequisite")

    verify_controls(matrix)
    return matrix


def replay(root):
    try:
        return validate(read(root / "matrix.json"))
    except ValueError as error:
        raise ValueError(f"{error}. Preserve the input and compare with the pinned matrix "
                         "before replaying a clean copy.") from error


def main():
    try:
        require(sys.argv[1:] in ([], ["--details"]), "usage: python3 -IB check.py [--details]")
        matrix = replay(Path(__file__).resolve().parent)
    except (ValueError, OSError, RecursionError) as error:
        print(f"ISO.0c.1 failed: {error}", file=sys.stderr)
        return 1

    print("configuration   ISO.0a    ISO.0c.1  first gap")
    for name in ROWS:
        row = matrix["rows"][name]
        status, key = assess(row, matrix["run"])
        print(f"{name:16}{row['iso_0a']['decision']:10}{status:10}{key}")
        print(f"  {row['prerequisite']['gap']} {row['prerequisite']['next']}")
        if sys.argv[1:]:
            print(f"  {row['host']} -> {row['target']} / expected {row['engine']}")
            print("  Required controls and gaps. No enforcement observed.")
            for control in CONTROLS:
                print(f"  {name} / {control}")
                for field, value in expand(matrix, name, control).items():
                    print(f"    {field:12} {value}")
    print("0 starts. Unmeasured. No trial authorized.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
