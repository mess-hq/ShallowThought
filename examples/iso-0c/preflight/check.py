"""ISO.0c.2: one sanitized record on stdin. No collection or execution path."""

import hashlib
import json
import re
import sys
from fractions import Fraction


SCHEMA = "iso-0c.2/tokimo-bwrap/1"
MISSING = ("absent", "denied", "malformed", "uncollected", "lost")
SOURCES = {"direct": "written-read-only", "snapshot": "snapshot-only", "fixture": "synthetic"}
GROUPS = ("operator", "host", "ancestors", "workload", "observer", "access", "assets",
          "quotas", "budget", "storage", "stdout", "stderr")
CEILING = dict(wall_ms=60_000, cpu_us=30_000_000, memory_bytes=2 << 30, tasks=256,
               scratch_bytes=8 << 30, stdout_bytes=4096, stderr_bytes=4096)
CONTROLLERS = ("cpu", "memory", "pids")
# Lower bound only. See ../lifecycle.md#tokimo-bwrap for the remaining helpers.
TASK_FLOOR = len(("caller", "keeper", "monitor", "namespace PID 1", "init", "job"))
DOMAINS = {
    "private": "staging writable-copy binds configs temporary cache fuse-backing helper-logs "
               "metadata deleted-open pending-cleanup",
    "outside": "logs drains journal evidence metadata deleted-open pending-cleanup",
}
MOUNTS = ("base", "dev", "tmp", "run", "shm")
WRITERS = ("caller keeper monitor namespace-init helpers fuse tun gateway host-exec "
           "boot-shell command-1 command-2 descendants teardown observer")
# Exclude aliases, capture labels, claims and set ordering from the known fixture identity.
FIXTURE = "2f6f8280f817a7cfa7d73214c1baf65b7f0f497aa4de87cb2111ee43c21db29f"
UNPROVED = (
    "Placement before staging, membership, migration exclusion and independent stop",
    "Preventive CPU margin, wall deadline through cleanup, peaks and final charges after caller loss",
    "Every writable mount and quota, deleted-open files and pending disposal",
    "Raw helper stdout before discard, inherited stderr, job bytes before decoding, queues and both EOFs",
    "Terminal waits including adopted children, empty namespaces, FUSE and mount release",
    "Actual forced backend, helper protocol, network denial, rejected host execution and read-only input",
)


def require(condition, message):
    if not condition:
        raise ValueError(message)


def fields(obj, keys, where):
    require(type(obj) is dict, f"{where} needs an object")
    for key in keys:
        require(key in obj, f"{where}.{key} missing, give an explicit source status")
    require(len(obj) == len(keys), f"{where} has an unexpected field")


def unique(pairs):
    result = {}
    for key, value in pairs:
        require(key not in result, "duplicate JSON key")
        result[key] = value
    return result


def canonical(value):
    return json.dumps(value, sort_keys=True, separators=(",", ":"), allow_nan=False).encode()


def digest(value):
    return hashlib.sha256(canonical(value)).hexdigest()


def fixture_digest(data):
    def unordered(value):
        if type(value) is dict:
            # Ancestor origin and ordinal describe the view, not a reading.
            return {k: unordered(v) for k, v in value.items() if k not in ("source", "level")}
        if type(value) is list:
            return sorted(map(unordered, value), key=canonical)
        return value

    # Changing the proposed budget or an operator statement cannot make
    # these invented observations independent evidence.
    observed = ("host", "ancestors", "workload", "observer", "access", "assets", "quotas")
    return digest(unordered({key: data[key] for key in observed}))


def integer(value):
    return type(value) is int and 0 <= value < 2**64


def capture(record):
    """Bind whole source groups before interpreting any of their values."""
    authority, source, evidence = record["authority"], record["source"], record["evidence"]
    keys = ["kind", "window_s", "binding"]
    if source == "snapshot":
        keys.append("snapshot_sha256")
    fields(authority, keys, "authority")
    require(authority["kind"] == SOURCES[source], "authority does not cover this source")
    at = authority["binding"]
    window = authority["window_s"]
    require(type(at) is list and len(at) == 8, "invalid capture binding")
    prefix = "F" if source == "fixture" else "C"
    for alias, tag in zip(at[:3] + at[5:], prefix + "HBRRD", strict=True):
        require(type(alias) is str and re.fullmatch(tag + "[1-9][0-9]{0,3}", alias),
                "invalid capture alias or relabelled fixture")
    require(at[5] != at[6], "observer and worker aliases must differ")
    require(type(window) is list and len(window) == 2 and all(map(integer, window + at[3:5]))
            and window[0] <= at[3] < at[4] <= window[1], "capture outside approved window")

    def bound(group, where):
        fields(group, ("at", "values"), where)
        require(canonical(group["at"]) == canonical(at), f"{where} capture mismatch")
        return group["values"]

    fields(evidence, GROUPS, "evidence")
    data = {}
    for key in GROUPS:
        if key == "ancestors":
            require(type(evidence[key]) is list, "ancestors needs an ordered path")
            data[key] = [bound(row, f"ancestor {i}") for i, row in enumerate(evidence[key], 1)]
        else:
            data[key] = bound(evidence[key], key)
    if source != "fixture":
        require(fixture_digest(data) != FIXTURE, "relabelled complete fixture")
    if source == "snapshot":
        approved = {"prior_work": record["prior_work"], "evidence": evidence}
        require(authority["snapshot_sha256"] == digest(approved), "snapshot digest mismatch")
    return data


class Review:
    def __init__(self):
        self.gaps = []
        self.supported = []
        self.prior = []
        self.totals = []

    def check(self, condition, reason):
        if not condition:
            self.gaps.append(reason)

    def readings(self, name, values, *, flags="", counts="", limits="", choices=None,
                 lists=None, nested=()):
        """The field fixes the unit. Missing observations stay unknown, including in sums."""
        choices = choices or {}
        lists = lists or {}
        flags, counts, limits = flags.split(), counts.split(), limits.split()
        keys = (*flags, *counts, *limits, *choices, *lists, *nested)
        fields(values, keys, name)
        result = dict(values)
        for key in keys:
            path = f"{name}.{key}"
            value = values[key]
            if key in nested:
                continue
            if value in MISSING:
                self.gaps.append(f"{path} {value}")
                result[key] = None
            elif key in counts or key in limits:
                require(integer(value) or (key in limits and value == "max"),
                        f"{path} needs a nonnegative integer in the recorded unit")
            elif key in lists:
                expected = lists[key]
                require(type(value) is list and all(v in expected for v in value)
                        and len(set(value)) == len(value), f"{path} invalid or duplicate entry")
                if key == "enabled" and name in ("workload", "observer"):
                    self.check(not value, f"{path} distributing controllers")
                else:
                    for item in expected:
                        self.check(item in value, f"{path} missing {item}")
            else:
                allowed = ("yes", "no") if key in flags else choices[key]
                require(value in allowed, f"{path} invalid category")
                self.check(value == allowed[0], f"{path} {value}")
        return result

    def section(self, label, inspect, *args):
        start = len(self.gaps), len(self.prior)
        result = inspect(*args)
        if (len(self.gaps), len(self.prior)) == start:
            self.supported.append(label)
        return result

    def host(self, data):
        op = self.readings("operator", data["operator"],
                           flags="disposable delegated_v2 root_path_checked exclusive_lifetime "
                                 "independent_oom_domain other_movers_excluded",
                           counts="hidden_levels visible_levels")
        self.readings("host", data["host"],
                      flags="matching_build_source config_and_backports_checked "
                            "v2_mount_and_view_matched stable_directories same_time_namespace "
                            "scheduler_and_cpuset_checked no_rt_escape swap_zswap_hugepage_policy "
                            "event_scope_checked",
                      choices={"os": ("Linux", "other"), "arch": ("x86_64", "aarch64", "other"),
                               "clock": ("CLOCK_BOOTTIME", "other")},
                      nested=("kernel",))
        build = data["host"]["kernel"]
        require(build in ("v6.12-adc2186", "other", *MISSING), "host.kernel invalid build class")
        self.check(build not in MISSING, f"host.kernel {build}")
        return op

    def domain(self, name, values, *, parent=False):
        counts = ("period_us memory_current_bytes swap_current_bytes pids_current "
                  "local_max local_oom local_oom_kill pids_events_max ")
        choices = {"type": ("domain", "threaded", "domain threaded", "domain invalid")}
        if parent:
            counts += "direct_tasks free_mcpu free_bytes free_tasks level"
        else:
            counts += ("usage_us memory_peak_bytes swap_peak_bytes hierarchical_oom "
                       "pids_peak populated procs threads")
            location = "sibling" if name == "observer" else "non-root-leaf"
            choices["location"] = (location, "inside", "root", "other")

        node = self.readings(name, values, counts=counts, choices=choices,
                             nested=("source",) if parent else (),
                             limits="quota_us memory_max_bytes swap_max_bytes pids_max",
                             lists=dict.fromkeys(("available", "enabled", "effective"), CONTROLLERS))
        for key in ("quota_us", "period_us", "memory_max_bytes", "pids_max"):
            self.check(node[key] != 0, f"{name}.{key} zero capacity")
            if not parent:
                self.check(node[key] != "max", f"{name}.{key} unlimited")
        if parent:
            origin = node["source"]
            require(origin in ("independent", "visible", *MISSING), f"{name}.source invalid category")
            self.check(origin not in MISSING, f"{name}.source {origin}")
            self.check(node["direct_tasks"] in (None, 0), f"{name} occupied distributor")
            return node

        for key in ("swap_max_bytes", "swap_current_bytes", "swap_peak_bytes"):
            self.check(node[key] in (None, 0), f"{name}.{key} swap not excluded")
        require(node["populated"] in (None, 0, 1), f"{name}.populated invalid flag")
        for peak, current in (("memory_peak_bytes", "memory_current_bytes"),
                              ("swap_peak_bytes", "swap_current_bytes"), ("pids_peak", "pids_current")):
            if finite(node[peak], node[current]):
                self.check(node[peak] >= node[current], f"{name}.{peak} below current")
        if name == "workload":
            if finite(node["pids_max"]):
                self.check(node["pids_max"] >= TASK_FLOOR,
                           f"workload.pids_max below pinned task minimum of {TASK_FLOOR}")
            for key in ("populated", "procs", "threads", "usage_us", "memory_current_bytes",
                        "memory_peak_bytes", "pids_current", "pids_peak", "local_max", "local_oom",
                        "local_oom_kill", "hierarchical_oom", "pids_events_max", "swap_current_bytes",
                        "swap_peak_bytes"):
                if node[key] not in (None, 0):
                    self.prior.append(f"workload.{key} nonzero on proposed fresh leaf")
        else:
            self.check(node["populated"] != 0, "observer absent from sibling")
            for key in ("procs", "threads", "pids_current"):
                self.check(node[key] != 0, f"observer.{key} missing occupancy")
            for current, cap in (("pids_current", "pids_max"), ("memory_current_bytes", "memory_max_bytes")):
                if finite(node[current], node[cap]):
                    self.check(node[current] < node[cap], f"observer.{cap} no spare capacity")
            if finite(node["procs"], node["threads"], node["pids_current"]):
                self.check(node["procs"] <= node["threads"] == node["pids_current"],
                           "observer task counts disagree")
        return node

    def hierarchy(self, data, op):
        path = data["ancestors"]
        hidden, visible = op["hidden_levels"], op["visible_levels"]
        self.check(None not in (hidden, visible) and visible > 0 and len(path) == hidden + visible,
                   "incomplete cgroup ancestor path")
        parents = []
        for i, raw in enumerate(path, 1):
            node = self.domain(f"ancestor {i}", raw, parent=True)
            require(node["level"] in (None, i), f"ancestor {i} out of order")
            if hidden is not None and node["source"] not in MISSING:
                expected = "independent" if i <= hidden else "visible"
                self.check(node["source"] == expected, f"ancestor {i}.source needs {expected} evidence")
            parents.append(node)

        sources = [node["source"] for node in parents]
        for origin, count in (("independent", hidden), ("visible", visible)):
            if count is not None:
                self.check(sources.count(origin) == count, f"{origin} ancestor count mismatch")

        work = self.domain("workload", data["workload"])
        watch = self.domain("observer", data["observer"])
        require(type(data["budget"]) is dict, "budget needs an object")
        for i, parent in enumerate(parents, 1):
            children = [parents[i]] if i < len(parents) else [work, watch]
            name = f"ancestor {i}"
            for key in ("pids_current", "memory_current_bytes", "swap_current_bytes"):
                counts = [child[key] for child in children]
                if finite(parent[key]):
                    self.check(known_sum(*counts) <= parent[key], f"{name}.{key} below child occupancy")
            self.capacity(name, parent, work, watch, data["budget"])
        return work, watch

    def capacity(self, name, parent, work, watch, plan):
        # The parent's usage already includes both children. The observer
        # must still have its requested spare even if its cap is unknown.
        for limit, current, free, reserve, extra in (
            ("memory_max_bytes", "memory_current_bytes", "free_bytes",
             plan.get("observer_spare_bytes"), plan.get("memory_margin_bytes")),
            ("pids_max", "pids_current", "free_tasks", plan.get("observer_spare_tasks"), 0),
        ):
            spare = known_sum(reserve)
            if finite(watch[limit], watch[current]):
                spare = max(spare, watch[limit] - watch[current])
            if finite(work[limit], work[current]):
                spare += max(0, work[limit] - work[current])
            # Current usage overlaps the child caps. These are two lower
            # bounds on the same reservation, even with a partial baseline.
            required = max(known_sum(work[limit], watch[limit]),
                           known_sum(parent[current], spare))
            if finite(parent[limit]):
                self.check(known_sum(required, extra) <= parent[limit],
                           f"{name}.{limit} tighter than combined reservation")
            if finite(parent[free]):
                self.check(known_sum(spare, extra) <= parent[free],
                           f"{name}.{free} insufficient headroom")
        combined = known_sum(rate(work), rate(watch))
        if rate(parent) is not None:
            self.check(combined <= rate(parent), f"{name}.quota_us tighter CPU bandwidth")
        if finite(parent["free_mcpu"]):
            self.check(combined <= parent["free_mcpu"], f"{name}.free_mcpu insufficient")

    def access(self, values):
        rights = "placement_before_helper admission migration subtree_stop reaping"
        self.readings("access", values,
                      flags="ordinary_observer worker_separate_ids namespace_visibility "
                            "acl_and_mount_review destination_and_ancestor_access "
                            "worker_control_excluded no_inherited_handles no_external_launcher",
                      choices=dict.fromkeys(rights.split(), ("observer", "worker", "writable", "other")))

    def assets(self, values):
        self.readings("assets", values,
                      flags="native_tokimo_cd088a1 forced_bwrap_no_fallback "
                            "ordinary_bwrap_0.13.1_libcap amd64_musl_helpers kernel_0.2.1 "
                            "initrd_0.2.1 debian_rootfs_0.2.1 pinned_hashes_and_expanded_ownership "
                            "protocol_review user_mappings namespaces_and_capabilities fuse_policy "
                            "fuse_device_metadata fuse_helper tun_policy offline_assets "
                            "network_denial host_exec_rejected "
                            "read_only_inputs fresh_session_policy")

    def budget(self, values, work, watch):
        b = self.readings("budget", values, nested=("held",),
                          counts="cleanup_ms invocation_ms worker_cpu_us observer_cpu_us "
                                 "worst_delay_us cleanup_cpu_us burst_and_precision_us "
                                 "memory_margin_bytes observer_spare_bytes observer_spare_tasks")
        held = self.readings("held", b["held"], counts=" ".join(CEILING))
        for key, ceiling in CEILING.items():
            if held[key] is not None:
                require(0 < held[key] <= ceiling, f"held.{key} outside phase policy")
        for key in sorted(b.keys() - {"held"}):
            self.check(b[key] != 0, f"budget.{key} has no reserve")
        require(b["cleanup_ms"] in (None, 10_000), "cleanup reserve must be 10000 ms")
        if b["invocation_ms"] is not None:
            require(b["invocation_ms"] <= 5000, "one invocation must fit 5000 ms")
        self.within("invocation plus cleanup", held["wall_ms"], b["invocation_ms"], b["cleanup_ms"])
        self.within("combined CPU", held["cpu_us"], b["worker_cpu_us"], b["observer_cpu_us"])
        self.within("combined memory", held["memory_bytes"], work["memory_max_bytes"],
                    watch["memory_max_bytes"], b["memory_margin_bytes"])
        self.within("combined tasks", held["tasks"], work["pids_max"], watch["pids_max"])
        self.within("observer memory headroom", watch["memory_max_bytes"],
                    watch["memory_current_bytes"], b["observer_spare_bytes"])
        self.within("observer task headroom", watch["pids_max"],
                    watch["pids_current"], b["observer_spare_tasks"])
        # Use the task cap as a conservative parallel bound, never the average CPU rate.
        delay = None
        if finite(work["pids_max"], b["worst_delay_us"]) and work["pids_max"] >= TASK_FLOOR:
            delay = work["pids_max"] * b["worst_delay_us"]
        costs = delay, b["cleanup_cpu_us"], b["burst_and_precision_us"]
        if finite(b["worker_cpu_us"]):
            self.check(known_sum(*costs) < b["worker_cpu_us"], "CPU preventive margin leaves no work")
        if finite(*costs, b["worker_cpu_us"]):
            self.totals.append(f"worker preventive margin {sum(costs)} us")
        else:
            self.gaps.append("CPU preventive margin unknown")
        return held

    def within(self, label, cap, *charges):
        if not finite(cap, *charges):
            self.gaps.append(f"{label} unknown")
        if finite(cap):
            detail = "" if finite(*charges) else " on known charges alone"
            self.check(known_sum(*charges) <= cap, f"{label} exceeds bound{detail}")

    def storage(self, quotas, plan, held, work):
        fields(quotas, DOMAINS, "quotas")
        self.readings("storage", plan, flags="disjoint_domains remount_excluded all_mounts_mapped",
                      nested=(*DOMAINS, "tmpfs"))
        caps = []
        for name, writers in DOMAINS.items():
            quota = self.readings(f"quotas.{name}", quotas[name],
                                  flags="enforced membership_and_inheritance",
                                  counts="used_bytes used_inodes", limits="hard_bytes hard_inodes")
            need = self.readings(f"storage.{name}", plan[name], counts="need_bytes need_inodes",
                                 lists={"writers": writers.split()})
            caps.append(self.destination(name, quota, need))

        mounts = plan["tmpfs"]
        require(type(mounts) is dict and set(mounts) <= set(MOUNTS), "invalid tmpfs inventory")
        tmpfs = []
        for name in MOUNTS:
            if name not in mounts:
                self.gaps.append(f"tmpfs.{name} uncovered")
                tmpfs.append(None)
                continue
            mount = self.readings(f"tmpfs.{name}", mounts[name], limits="hard_bytes hard_inodes",
                                  counts="need_bytes need_inodes")
            tmpfs.append(self.destination(f"tmpfs.{name}", mount, mount, proposed=True))

        self.within("tmpfs memory", work["memory_max_bytes"], *tmpfs)
        domains = caps + tmpfs
        if plan["disjoint_domains"] == "yes":
            self.within("aggregate storage", held["scratch_bytes"], *domains)
            if finite(*domains):
                self.totals.append(f"mapped storage caps {sum(domains)} bytes")
        else:
            # Without disjointness, only an individual cap can establish excess.
            self.gaps.append("aggregate storage unknown")
            cap = held["scratch_bytes"]
            if finite(cap):
                self.check(all(size <= cap for size in domains if finite(size)),
                           "aggregate storage exceeds bound on one domain alone")

    def destination(self, name, quota, need, proposed=False):
        for unit in ("bytes", "inodes"):
            hard = quota[f"hard_{unit}"]
            amount = need[f"need_{unit}"]
            self.check(hard not in ("max", 0), f"{name} lacks finite positive {unit} cap")
            self.check(amount != 0, f"{name} lacks {unit} reservation")
            # Future mounts have a total allocation plan, no observed occupancy.
            charges = [amount] if proposed else [amount, quota[f"used_{unit}"]]
            self.within(f"{name} {unit} headroom", hard, *charges)
        return quota["hard_bytes"]

    def stream(self, name, values, held):
        route = "before_null" if name == "stdout" else "before_inherit"
        s = self.readings(name, values, lists={"writers": WRITERS.split()},
                          flags=f"{route} before_decode relay_once independent_drain bounded_queues",
                          counts="queue_bytes worker_bytes observer_bytes")
        for key in ("queue_bytes", "worker_bytes", "observer_bytes"):
            self.check(s[key] != 0, f"{name}.{key} zero allocation")
        # The pinned job alone emits these bytes, before helper diagnostics.
        minimum = len(b"x\nx\n") if name == "stdout" else len(b"done\n")
        if finite(s["worker_bytes"]):
            self.check(s["worker_bytes"] >= minimum, f"{name} worker share below fixed job output")
        self.within(f"{name} raw bytes", held[f"{name}_bytes"], s["worker_bytes"], s["observer_bytes"])
        self.within(f"{name} queue", held[f"{name}_bytes"], s["queue_bytes"])

    def inspect(self, data):
        op = self.section("operator and host metadata", self.host, data)
        work, watch = self.section("delegation, sibling and counters", self.hierarchy, data, op)
        self.section("access records", self.access, data["access"])
        self.section("pinned assets and policy", self.assets, data["assets"])
        held = self.budget(data["budget"], work, watch)
        self.section("storage map", self.storage, data["quotas"], data["storage"], held, work)
        for name in ("stdout", "stderr"):
            self.section(f"{name} plan", self.stream, name, data[name], held)
        if not self.gaps and not self.prior:
            self.supported.append("paper reservations")


def finite(*values):
    return all(type(v) is int for v in values)


def known_sum(*values):
    """Known nonnegative terms can prove excess. Never use a subtotal to prove fit."""
    return sum(v for v in values if type(v) in (int, Fraction))


def rate(node):
    if finite(node["quota_us"], node["period_us"]) and node["period_us"]:
        return Fraction(1000 * node["quota_us"], node["period_us"])
    return None


def assess(record):
    fields(record, ("schema", "source", "authority", "prior_work", "evidence", "claim"), "record")
    require(record["schema"] == SCHEMA, "unsupported schema or row")
    source, authority = record["source"], record["authority"]
    require(source in ("none", *SOURCES), "unknown evidence source")
    prior = record["prior_work"]
    require(prior in ("none", "possible-effect", "accounting-lost"), "invalid prior work state")
    review = Review()
    if prior != "none":
        review.prior.append(prior)

    if record["evidence"] is None:
        require(source in ("none", "fixture"), "inspection or report without a capture")
        if source == "fixture":
            fields(authority, ("kind", "reason"), "missing fixture authority")
            require(authority["kind"] == "synthetic", "missing fixture needs synthetic authority")
            authority = authority["reason"]
        else:
            require(type(authority) is str, "unexpected authority object or relabelled missing fixture")
        require(authority in ("missing", "ambiguous", "expired", "mismatched", "unavailable"),
                "absent evidence needs an explicit reason")
        review.gaps.extend([f"one-host grant or approved snapshot {authority}",
                            "host, roles, cgroup delegation, independent access and counters unknown",
                            "pinned assets, policy, preventive margin, quotas, mounts and writers unknown"])
    else:
        require(source != "none", "capture without authority")
        review.inspect(capture(record))

    if review.prior:
        decision = "HOLD for reconciliation"
        action = "Preserve evidence and reconcile possible prior work. No retry, stop, deletion or release."
    elif review.gaps:
        decision = "BLOCKED"
        if record["evidence"] is None:
            action = ("Ask the responsible operator privately for one approved, sanitized disposable "
                      "Linux x86_64 snapshot with window, boot, roles and delegated scope.")
        else:
            action = f"Ask the operator for matched evidence resolving {review.gaps[0]}."
    else:
        decision = "HOLD"
        action = "Review the missing independent placement proof before considering any trial."

    expected = dict(decision=decision, direct_inspections=int(source == "direct"),
                    operator_reports=int(source == "snapshot"), candidate_starts=0,
                    guest_starts=0, workload_starts=0, launch=False)
    fields(record["claim"], expected, "claim")
    for key, value in expected.items():
        require(canonical(record["claim"][key]) == canonical(value),
                f"claim.{key} inconsistent, expected {value}")
    return review, expected, action


def report(record):
    review, claim, action = assess(record)
    source = record["source"]
    label = "FIXTURE (synthetic)" if source == "fixture" else source
    if record["evidence"] is None:
        label += " (no Linux host assessed)"
    gaps = review.prior + review.gaps
    first = gaps[0] if gaps else UNPROVED[0]
    lines = [
        f"tokimo-bwrap | {claim['decision']} | source {label} | "
        f"{claim['direct_inspections']} direct inspections, {claim['operator_reports']} operator reports",
        f"First gap · {first}",
        "Uncertain · whole-phase accounting, enforcement and cleanup after caller loss",
        f"Next · {action}",
        "0 candidate, 0 guest and 0 workload starts. No launch permission.",
    ]
    if review.supported:
        lines.append("Documented in this record · " + ", ".join(review.supported))
    if review.totals:
        lines.append("On paper · " + ", ".join(review.totals))
    lines.extend(f"Other gap · {gap}" for gap in gaps[1:])
    lines.extend(f"Unproved · {item}" for item in UNPROVED)
    return "\n".join(lines)


def invalid_number(_):
    raise ValueError("expected finite integer JSON numbers")


def replay(stream):
    raw = stream.read(65_537)
    require(len(raw) <= 65_536, "record exceeds 65536 bytes")
    try:
        record = json.loads(raw.decode("utf-8"), object_pairs_hook=unique,
                            parse_constant=invalid_number, parse_float=invalid_number)
    except (UnicodeError, json.JSONDecodeError, RecursionError):
        raise ValueError("invalid UTF-8 JSON or excessive nesting") from None
    return report(record)


def main():
    if sys.argv[1:]:
        print("Usage: python3 -IB check.py < record.json", file=sys.stderr)
        return 2
    try:
        print(replay(sys.stdin.buffer))
    except (ValueError, OSError, RecursionError) as error:
        reason = str(error) if isinstance(error, ValueError) else "cannot read bounded record"
        print(f"ISO.0c.2 rejected · {reason}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
