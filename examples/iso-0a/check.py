"""Replay the ISO.0a snapshot with Python 3.11+. Never probe the machine doing replay."""

import hashlib
import json
import sys
from pathlib import Path


RECORD_SHA256 = "8c82277e9df4e3b9618242feaa7a084e7be843c11b600ca4ba9222de0e6334a1"
CASES = {
    # Host, execution target, expected backend, ownership profile, evidence beyond source.
    "msb-mac": ("macos/arm64", "linux/arm64", "hvf", "cli", "cli-build-blocked"),
    "msb-linux": ("linux/amd64", "linux/amd64", "kvm", "cli", "cli-graph"),
    "tokimo-mac": ("macos/arm64", "linux/arm64", "macos", "tokimo-vm", "caller-linked"),
    "tokimo-ch": ("linux/amd64", "linux/amd64", "ch", "tokimo-vm", "cross-check-blocked"),
    "tokimo-bwrap": ("linux/amd64", "linux/amd64", "bwrap", "namespace", "cross-check-blocked"),
}


def require(ok, reason):
    if not ok:
        raise ValueError(reason)


def unique(pairs):
    result = {}
    for key, value in pairs:
        require(key not in result, "duplicate JSON key")
        result[key] = value
    return result


def canonical(value):
    # Distinguish true, 1 and 1.0 even where Python equality would equate them.
    return json.dumps(value, sort_keys=True, allow_nan=False, separators=(",", ":")).encode()


def read(path, digest=None):
    require(path.is_file() and not path.is_symlink(), f"missing regular file {path.name}")
    with path.open("rb") as stream:
        data = stream.read(128 * 1024 + 1)
    require(len(data) <= 128 * 1024, f"oversized {path.name}")
    if digest is not None:
        require(hashlib.sha256(data).hexdigest() == digest, f"changed evidence {path.name}")
    return data


def decision(case, track, gates, run):
    """The first unmet prerequisite decides. Ambiguous effects always take priority."""
    host, _, _, profile, _ = CASES[case]
    # This edition has no live observation protocol. Never interpret a partial
    # start, a stop request or a missing reply as a clean non-launch.
    if (type(run["starts"]) is not int or run["starts"] != 0
            or run["cleanup"] != "not-started" or run["delivery"] != "none"
            or run["active_backend"] is not None or run["measurement"] is not None):
        return "HOLD", "reconcile"

    if track == "lifecycle":
        first = "cli-identity" if profile == "cli" else "handle-identity"
        last = "private-recovery"
    elif track == "resources":
        first = "mac-phase" if host == "macos/arm64" else "linux-host"
        last = "phase-accounting"
    else:
        raise ValueError("unknown follow-up")

    host_gates = ["linux-host"] if host == "linux/amd64" and track == "lifecycle" else []
    for key in (first, *host_gates, case, "common", last):
        state = gates[key]["state"]
        if state == "unresolved":
            return "HOLD", key
        if state == "missing":
            return "BLOCKED", key
        require(state == "met", f"invalid state for {key}")
    return "READY FOR TRIAL", None


def expected(case, record, pins):
    host, target, backend, profile, build = CASES[case]
    cli = profile == "cli"
    source = "microsandbox" if cli else "tokimo"
    if cli:
        request = "msb --local"
        image = pins["alpine"]["image"] + "@" + pins["alpine"][target]["manifest"]
        platform = "darwin-aarch64" if backend == "hvf" else "linux-x86_64"
        releases = {"v0.8.7": [f"microsandbox-{platform}.tar.gz"]}
        layer_bytes = pins["alpine"][target]["layer_bytes"]
    else:
        request = "Mac platform" if backend == "macos" else "force " + backend
        arch = "arm64" if backend == "macos" else "x86_64"
        image = f"tokimo-linux-rootfs-{arch}.tar.zst"
        releases = {"vm-kernel-0.2.1": [f"tokimo-linux-kernel-{arch}.tar.zst"],
                    "vm-rootfs-0.2.1": [image]}
        layer_bytes = 0
        if backend == "ch":
            releases["v51.1"] = ["cloud-hypervisor-static"]
            releases["virtiofsd-v1.13.3"] = ["tokimo-virtiofsd-x86_64.tar.zst"]
        if backend == "bwrap":
            releases["vm-kernel-0.2.1"].append("tokimo-sandbox-host-linux-amd64-musl.tar.zst")
            releases["v0.13.1"] = ["bubblewrap-0.13.1.tar.xz"]

    gates = record["gates"]
    release_bytes = sum(pins["releases"][tag]["assets"][name]["bytes"]
                        for tag, assets in releases.items() for name in assets)
    row = {
        "host": host, "target": target, "profile": profile,
        "revision": pins[source]["revision"], "releases": releases, "image": image,
        "selected_asset_bytes": release_bytes + layer_bytes,
        "request": request, "expected_backend": backend,
        "network": "--no-net" if cli else "NetworkPolicy::Blocked",
        "basis": ["source", "release-metadata", build],
        "unavailable": gates[case]["gap"],
        **record["run"],
    }
    for track in ("lifecycle", "resources"):
        status, key = decision(case, track, gates, record["run"])
        step = gates[key]["next"] if key else "Request separate review of the bounded fixture."
        row[track] = {"decision": status, "first_gap": key,
                      "reason": gates[key]["gap"] if key else None, "next": step}
    return row


def replay(root):
    for directory in ("evidence", "probes"):
        require(not (root / directory).is_symlink(), "expected local evidence directories")
    record = json.loads(read(root / "evidence/record.json", RECORD_SHA256), object_pairs_hook=unique)
    # Only the frozen record supplies filenames. The matrix cannot designate evidence.
    files = {name: read(root / name, digest) for name, digest in record["inputs_sha256"].items()}
    pins = json.loads(files["evidence/pins.json"], object_pairs_hook=unique)
    matrix = json.loads(read(root / "matrix.json"), object_pairs_hook=unique)
    require(isinstance(matrix, dict) and set(matrix) == {"schema", "base", "controls", "cases"},
            "expected an ISO.0a matrix")
    require(matrix["schema"] == "iso-0a/matrix/1" and matrix["base"] == record["base"],
            "changed schema or base")
    digest = hashlib.sha256(canonical(matrix["controls"])).hexdigest()
    require(digest == record["controls_sha256"], "changed control attribution")
    rows = matrix["cases"]
    require(isinstance(rows, dict) and rows.keys() == CASES.keys(), "wrong configuration set")
    for case in CASES:
        want = expected(case, record, pins)
        row = rows[case]
        require(isinstance(row, dict) and row.keys() == want.keys(), f"{case} fields")
        for field, value in want.items():
            require(canonical(row[field]) == canonical(value), f"{case} inconsistent {field}")
    return rows


def main():
    try:
        require(len(sys.argv) == 1, "usage: python3 -IB check.py")
        rows = replay(Path(__file__).resolve().parent)
    except (OSError, ValueError, RecursionError) as error:
        print(f"ISO.0a failed: {error}", file=sys.stderr)
        return 1

    print("configuration   lifecycle         resources         starts")
    for name in CASES:
        row = rows[name]
        print(f"{name:16}{row['lifecycle']['decision']:18}{row['resources']['decision']:18}"
              f"{row['starts']}")
    print("Offline consistency only. No runtime trial authorized.")
    return 0


if __name__ == "__main__":
    sys.exit(main())
