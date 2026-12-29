"""Replay one published ARM64 setup observation from stdin. No collector or runner."""

import hashlib
import json
import sys


# Pin the complete redacted capture, including its provenance and explicit unknowns.
# This detects edits to this copy. It cannot authenticate the private observation.
RECORD_SHA256 = "55a519ed4b0ec3da1143b2a8d04b02dcc8ce95c2723441460bb97324e2c984ea"
MAX_RECORD = 32 * 1024


def require(condition, message):
    if not condition:
        raise ValueError(message)


def replay(raw):
    require(len(raw) <= MAX_RECORD, "oversized record")
    require(hashlib.sha256(raw).hexdigest() == RECORD_SHA256, "different setup record")
    return summarize(json.loads(raw))


def summarize(data):
    """Interpret the frozen observation. No branch can admit a candidate."""
    control = data["control"]
    binding = data["binding"]
    teardown = data["teardown"]
    require(data["schema"] == "iso-0c.3/arm64/setup/1" and control["kind"] == "setup-double",
            "wrong evidence class")
    require(all(binding[k] == control[k] for k in ("boot", "boundary", "observer", "worker"))
            and binding["boot"] == teardown["boot"]
            and binding["boundary"] == control["stop"]["boundary"]
            and binding["observer"] != binding["worker"], "different identity")

    check_control(control, binding, data["limits"])
    markers = {name: compare(pipe) for name, pipe in control["pipes"].items()}
    gaps = [name for name, result in markers.items() if result["missing_bytes"]]
    require(gaps, "no observed marker loss to justify this refusal")
    trial = data["trial"]
    require(data["build"]["runtime_invocations"] == 0 and trial["dispatch_intents"] == []
            and all(n == 0 for n in trial["counters"].values())
            and all(n is None for n in trial["whole_phase"].values())
            and all(value is None for key, value in trial.items()
                    if key not in ("dispatch_intents", "counters", "whole_phase")),
            "possible dispatch requires reconciliation")
    require(teardown["private_copy_sha256_match"] and teardown["retired_unit"]
            and teardown["lima"] == "Stopped", "setup reconciliation incomplete")

    return {
        "result": "BLOCKED",
        "first_gap": f"helper {gaps[0]} missing at outer drain",
        "setup_marker_test": markers,
        "setup": setup_usage(data),
        "guest": {"prepared": data["guest"]["prepared"], "state": teardown["lima"],
                  "disk": teardown["disk"]},
        "trial": {"counts": trial["counters"], "job": trial["job_id"],
                  "usage": trial["whole_phase"]["final_usage"], "cleanup": "NotStarted"},
    }


def check_control(control, binding, limits):
    caps = control["caps"]
    for name in ("system", "parent"):
        require({"cpu", "memory", "pids"} <= set(caps[name]["enabled"]), "inactive controller")
    for resource, ceiling in [("memory_bytes", limits["peak_bytes"]), ("tasks", limits["tasks"]),
                              ("swap_bytes", 0)]:
        combined = caps["worker"][resource] + caps["observer"][resource]
        require(combined <= caps["parent"][resource] <= ceiling, "invalid setup split")

    times = control["boottime_offset_ns"]
    order = ("before_entry", "both_eofs", "live_worker", "live_observer", "live_parent",
             "before_kill", "after_wait", "post_worker", "post_observer", "post_parent")
    require(all(times[a] < times[b] for a, b in zip(order, order[1:])), "invalid sample order")
    require(not any(control["worker_before"].values()), "nonempty worker baseline")
    require(control["direct_wait"] == {"child": binding["worker"], "via": "pidfd", "exit": 0},
            "missing direct wait")
    helper = control["after_eof"]["responding"]
    require(control["after_eof"]["members"] == [helper] and
            control["live"]["worker"]["populated"] == 1, "missing survivor")
    require(control["stop"]["target"] == "worker" and control["stop"]["method"] == "cgroup.kill"
            and control["stop"]["writes"] == 1
            and control["adopted_wait"] == {"child": helper, "signal": 9}, "missing helper wait")
    post = control["post"]["worker"]
    require(not (control["children_remaining"] or post["populated"] or post["tasks"]
                 or control["worker_threads_after_stop"]), "worker not empty")
    for role in ("worker", "observer", "parent"):
        live, last = control["live"][role], control["post"][role]
        require(live["cpu_us"] <= last["cpu_us"], "CPU counter regressed")
        require(live["peak_bytes"] <= last["peak_bytes"] <= caps[role]["memory_bytes"]
                and live["peak_tasks"] <= last["peak_tasks"] <= caps[role]["tasks"],
                "inconsistent retained peaks")


def compare(pipe):
    """Use the private test oracle only to measure the outer drain's blind spot."""
    direct = bytes.fromhex(pipe["caller_hex"])
    helper = bytes.fromhex(pipe["helper_hex"])
    observed = bytes.fromhex(pipe["observed_hex"])
    require(pipe["helper_route"] in ("inherit", "null") and pipe["eof"]
            and pipe["helper_reported_bytes"] == len(helper), "incomplete marker test")
    routed = direct + (helper if pipe["helper_route"] == "inherit" else b"")
    require(observed == routed, "positive control or routing mismatch")
    total = len(direct) + pipe["helper_reported_bytes"]
    return {"written_bytes": total, "observed_bytes": len(observed),
            "missing_bytes": total - len(observed)}


def setup_usage(data):
    costs = data["setup"]
    post = data["control"]["post"]
    # Whole-guest ticks overlap both RUSAGE_CHILDREN and the control cgroups.
    ticks = costs["guest_tick_deltas"]
    busy = sum(ticks[k] for k in ("user", "nice", "system", "irq", "softirq"))
    return {
        "window_ms": costs["guest_uptime_delta_ms"],
        "guest_busy_ms": busy * 1000 // costs["ticks_per_second"],
        "root_growth_bytes": costs["root_used_after_bytes"] - costs["root_used_before_bytes"],
        "measured_child_cpu_us": sum(stage["child_cpu_us"] for stage in costs["stages"]),
        "largest_child_rss_KiB": max(stage["child_maxrss_KiB"] for stage in costs["stages"]),
        "double_worker_cpu_us": post["worker"]["cpu_us"] - data["control"]["worker_before"]["cpu_us"],
        "observer_cpu_us_at_last_read": post["observer"]["cpu_us"],
    }


def main():
    if len(sys.argv) != 1:
        print("usage: python3 -IB replay.py < record.json", file=sys.stderr)
        return 2
    try:
        report = replay(sys.stdin.buffer.read(MAX_RECORD + 1))
    except ValueError as error:
        print(f"replay rejected: {error}", file=sys.stderr)
        return 1
    print(json.dumps(report, indent=2, sort_keys=True))
    return 0


if __name__ == "__main__":
    sys.exit(main())
