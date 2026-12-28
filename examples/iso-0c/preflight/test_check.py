"""Only synthetic controls. Never load the published assessment or operator data."""

import copy
import hashlib
import io
import json
import os
from pathlib import Path
import subprocess
import sys
import unittest
from unittest.mock import patch

import check


HERE = Path(__file__).resolve().parent
MISSING = json.loads((HERE / "fixtures/missing.json").read_bytes())
COMPLETE = json.loads((HERE / "fixtures/complete.json").read_bytes())


def bind_example(record, source):
    """In-memory protocol exercise. No permission or actual observation."""
    record["source"] = source
    record["authority"]["kind"] = check.SOURCES[source]
    binding = ["C2", "H2", "B2", 11, 31, "R3", "R4", "D2"]
    record["authority"]["binding"] = binding
    for key, group in record["evidence"].items():
        for row in group if key == "ancestors" else [group]:
            row["at"] = binding.copy()
    if source == "snapshot":
        payload = {"prior_work": record["prior_work"], "evidence": record["evidence"]}
        raw = json.dumps(payload, sort_keys=True, separators=(",", ":")).encode()
        record["authority"]["snapshot_sha256"] = hashlib.sha256(raw).hexdigest()
    record["claim"]["direct_inspections"] = int(source == "direct")
    record["claim"]["operator_reports"] = int(source == "snapshot")


def cli(raw, *args):
    return subprocess.run([sys.executable, "-IB", "check.py", *args], cwd=HERE,
                          input=raw, capture_output=True, timeout=10)


class Preflight(unittest.TestCase):
    def setUp(self):
        self.record = copy.deepcopy(COMPLETE)
        self.groups = self.record["evidence"]
        self.values = {k: v["values"] for k, v in self.groups.items() if k != "ancestors"}
        self.parent = self.groups["ancestors"][-1]["values"]

    def blocked(self, reason, record=None):
        record = self.record if record is None else record
        record["claim"]["decision"] = "BLOCKED"
        report = check.report(record)
        self.assertIn(reason, report)
        self.assertIn("No launch permission", report)
        return report

    def test_copied_fixtures_and_exit_status(self):
        for fixture, outcome in ((MISSING, "BLOCKED"), (COMPLETE, "HOLD")):
            result = cli(json.dumps(fixture).encode())
            self.assertEqual((result.returncode, result.stderr), (0, b""))
            self.assertIn(f"{outcome} | source FIXTURE", result.stdout.decode())
            self.assertIn(b"0 direct inspections, 0 operator reports", result.stdout)
            self.assertIn(b"0 candidate, 0 guest and 0 workload starts", result.stdout)
            self.assertIn(b"No launch permission", result.stdout)
            self.assertIn(b"Terminal waits", result.stdout)

    def test_no_host_reasons_cannot_be_upgraded(self):
        for reason in ("missing", "ambiguous", "expired", "mismatched", "unavailable"):
            record = dict(MISSING, authority={"kind": "synthetic", "reason": reason})
            self.assertIn(f"snapshot {reason}", check.report(record))
        for key, value in (("authority", "approved"), ("source", "direct"), ("source", "snapshot")):
            with self.assertRaises(ValueError):
                check.report({**MISSING, key: value})

    def test_no_capture_fixture_and_actual_shape_cannot_swap_sources(self):
        with self.assertRaisesRegex(ValueError, "relabelled missing fixture"):
            check.report(dict(MISSING, source="none"))
        with self.assertRaisesRegex(ValueError, "missing fixture authority"):
            check.report(dict(MISSING, authority="unavailable"))

    def test_reserved_fixture_alias_and_payload(self):
        data = check.capture(self.record)
        self.assertEqual(check.fixture_digest(data), check.FIXTURE)
        for source in ("direct", "snapshot"):
            record = copy.deepcopy(COMPLETE)
            record["source"] = source
            with self.assertRaises(ValueError):
                check.report(record)
            record["evidence"]["stderr"]["values"]["writers"].reverse()
            record["evidence"]["budget"]["values"]["invocation_ms"] -= 1
            bind_example(record, source)
            with self.assertRaisesRegex(ValueError, "relabelled complete fixture"):
                check.report(record)

    def test_changing_visibility_cannot_turn_a_fixture_into_host_evidence(self):
        for source in ("direct", "snapshot"):
            record = copy.deepcopy(COMPLETE)
            record["evidence"]["ancestors"][0]["values"]["source"] = "visible"
            record["evidence"]["operator"]["values"].update(hidden_levels=0, visible_levels=2)
            bind_example(record, source)
            with self.assertRaisesRegex(ValueError, "relabelled complete fixture"):
                check.report(record)

    def test_direct_and_snapshot_are_exclusive(self):
        for source, counts in (("direct", (1, 0)), ("snapshot", (0, 1))):
            record = copy.deepcopy(COMPLETE)
            record["evidence"]["observer"]["values"]["usage_us"] = 320
            bind_example(record, source)
            _, claim, _ = check.assess(record)
            self.assertEqual((claim["direct_inspections"], claim["operator_reports"]), counts)
            self.assertFalse(claim["launch"])
            record["authority"]["kind"] = "synthetic"
            with self.assertRaisesRegex(ValueError, "authority"):
                check.report(record)

    def test_snapshot_covers_exact_evidence(self):
        self.parent["free_tasks"] -= 1
        bind_example(self.record, "snapshot")
        self.assertIn("HOLD", check.report(self.record))
        self.parent["free_tasks"] -= 1
        with self.assertRaisesRegex(ValueError, "snapshot digest mismatch"):
            check.report(self.record)

    def test_operator_warning_is_part_of_the_approved_copy(self):
        self.parent["free_tasks"] -= 1
        self.record["prior_work"] = "accounting-lost"
        self.record["claim"]["decision"] = "HOLD for reconciliation"
        bind_example(self.record, "snapshot")
        self.assertIn("No retry", check.report(self.record))
        self.record["prior_work"] = "none"
        self.record["claim"]["decision"] = "HOLD"
        with self.assertRaisesRegex(ValueError, "snapshot digest mismatch"):
            check.report(self.record)

    def test_no_mixed_identity_boot_window_or_roles(self):
        for index, wrong in enumerate(["F2", "H2", "B2", 11, 31, "R3", "R4", "D2"]):
            record = copy.deepcopy(COMPLETE)
            record["evidence"]["ancestors"][0]["at"][index] = wrong
            with self.assertRaisesRegex(ValueError, "ancestor 1 capture mismatch"):
                check.report(record)
        self.record["authority"]["window_s"][1] = 29
        with self.assertRaisesRegex(ValueError, "outside approved window"):
            check.report(self.record)

    def test_order_and_retention(self):
        self.values["host"]["arch"] = "aarch64"
        self.parent["enabled"].remove("memory")
        self.values["assets"]["amd64_musl_helpers"] = "absent"
        self.values["stderr"]["before_decode"] = "no"
        report = self.blocked("First gap · host.arch aarch64")
        self.assertIn("ancestor 2.enabled missing memory", report)
        self.assertIn("assets.amd64_musl_helpers absent", report)
        self.assertIn("stderr.before_decode no", report)
        self.assertEqual(report, check.replay(io.BytesIO(check.canonical(self.record))))

    def test_delegation_then_assets_then_proposed_guarantees(self):
        self.values["assets"]["fuse_helper"] = "absent"
        self.values["budget"]["worst_delay_us"] = "uncollected"
        report = self.blocked("First gap · assets.fuse_helper absent")
        self.assertIn("resolving assets.fuse_helper absent", report)
        self.assertIn("Other gap · budget.worst_delay_us uncollected", report)
        self.parent["pids_max"] = 261
        report = self.blocked("First gap · ancestor 2.pids_max tighter")
        self.assertIn("Other gap · assets.fuse_helper absent", report)

    def test_build_must_have_matching_review_even_for_reference(self):
        for kernel in ("v6.12-adc2186", "other"):
            self.values["host"]["kernel"] = kernel
            self.values["host"]["config_and_backports_checked"] = "denied"
            self.blocked("host.config_and_backports_checked denied")

    def test_fuse_metadata_is_separate_from_policy_and_helper(self):
        for status in ("absent", "denied", "uncollected"):
            self.values["assets"]["fuse_device_metadata"] = status
            self.blocked(f"assets.fuse_device_metadata {status}")

    def test_parent_enablement_is_not_availability(self):
        self.assertEqual(self.values["workload"]["enabled"], [])
        self.assertIn("HOLD", check.report(self.record))
        self.parent["enabled"].remove("cpu")
        self.assertIn("cpu", self.parent["available"])
        self.blocked("ancestor 2.enabled missing cpu")

    def test_ancestor_authority_occupancy_and_effective_limits(self):
        for field, bad, reason in (
            ("source", "visible", "ancestor 1.source"),
            ("direct_tasks", 1, "occupied distributor"),
            ("effective", ["cpu", "memory"], "missing pids"),
            ("type", "threaded", "ancestor 1.type"),
            ("quota_us", 59999, "tighter CPU bandwidth"),
            ("free_mcpu", 599, "free_mcpu insufficient"),
            ("memory_max_bytes", (1792 + 256) * 2**20 - 1, "memory_max_bytes tighter"),
            ("pids_max", 277, "pids_max tighter"),
            ("free_tasks", 253, "insufficient headroom"),
        ):
            with self.subTest(field=field):
                record = copy.deepcopy(COMPLETE)
                record["evidence"]["ancestors"][0]["values"][field] = bad
                self.blocked(reason, record)
        self.groups["ancestors"].pop()
        self.blocked("incomplete cgroup ancestor path")

    def test_unknown_ancestor_count_keeps_known_gaps_without_guessing_visibility(self):
        self.values["operator"]["hidden_levels"] = "uncollected"
        report = self.blocked("operator.hidden_levels uncollected")
        self.assertNotIn("delegation, sibling and counters", report)
        self.assertNotIn("ancestor 1.source", report)
        self.groups["ancestors"] = []
        self.blocked("visible ancestor count")
        self.values["operator"].update(hidden_levels=1, visible_levels="denied")
        self.blocked("independent ancestor count")

    def test_task_cap_must_fit_the_pinned_process_tree(self):
        for tasks in (1, 2, 5):
            with self.subTest(tasks=tasks):
                self.values["workload"]["pids_max"] = tasks
                report = self.blocked("First gap · workload.pids_max below pinned task minimum")
                self.assertNotIn("paper reservations", report)
        self.record["claim"]["decision"] = "HOLD for reconciliation"
        self.values["workload"]["usage_us"] = 1
        self.assertIn("No retry", check.report(self.record))

    def test_headroom_only_reserves_remaining_sibling_capacity(self):
        self.parent.update(pids_max=262, free_tasks=254,
                           memory_max_bytes=(2048 + 128 - 16) << 20,
                           free_bytes=(2048 - 16) << 20)
        self.assertIn("HOLD", check.report(self.record))
        self.parent["free_bytes"] -= 1
        self.blocked("ancestor 2.free_bytes insufficient headroom")

    def test_parent_cannot_omit_the_nested_parent_occupancy(self):
        outer = self.groups["ancestors"][0]["values"]
        outer.update(pids_max=256, pids_current=2, free_tasks=254, memory_current_bytes=16 << 20)
        report = self.blocked("ancestor 1.pids_current below child occupancy")
        self.assertIn("ancestor 1.memory_current_bytes below child occupancy", report)
        self.assertNotIn("paper reservations", report)

    def test_observer_occupancy_must_agree_before_crediting_headroom(self):
        for procs, threads in ((35, 39), (1, 513), (3, 2), (1, 1)):
            with self.subTest(procs=procs, threads=threads):
                self.values["observer"].update(procs=procs, threads=threads)
                report = self.blocked("observer task counts disagree")
                self.assertNotIn("paper reservations", report)

    def test_observer_with_no_free_tasks_stops_before_assets(self):
        self.values["observer"]["pids_max"] = 2
        self.values["assets"]["fuse_helper"] = "no"
        self.blocked("First gap · observer.pids_max no spare capacity")

    def test_occupied_or_distributing_leaf_is_unsuitable(self):
        self.values["workload"]["enabled"] = ["memory"]
        self.values["observer"]["memory_peak_bytes"] = 0
        report = self.blocked("workload.enabled distributing controllers")
        self.assertIn("observer.memory_peak_bytes below current", report)

    def test_sibling_required_even_if_access_declared(self):
        self.values["observer"]["location"] = "inside"
        self.values["observer"]["pids_current"] = 25
        self.values["access"]["subtree_stop"] = "writable"
        report = self.blocked("observer.location inside")
        self.assertIn("observer task headroom", report)
        self.assertIn("access.subtree_stop writable", report)

    def test_distinct_source_status_never_supplies_zero(self):
        self.assertEqual(self.values["workload"]["usage_us"], 0)
        self.assertIn("HOLD", check.report(self.record))
        for status in check.MISSING:
            self.values["workload"]["usage_us"] = status
            self.blocked(f"workload.usage_us {status}")
        del self.values["workload"]["usage_us"]
        with self.assertRaisesRegex(ValueError, "workload.usage_us missing"):
            check.report(self.record)

    def test_prior_work_overrides_even_missing_authority_or_controllers(self):
        for prior in ("possible-effect", "accounting-lost"):
            for original in (MISSING, COMPLETE):
                record = copy.deepcopy(original)
                record["prior_work"] = prior
                if record["evidence"]:
                    record["evidence"]["workload"]["values"]["pids_peak"] = "lost"
                    record["evidence"]["workload"]["values"]["effective"] = []
                record["claim"]["decision"] = "HOLD for reconciliation"
                report = check.report(record)
                self.assertIn(f"First gap · {prior}", report)
                self.assertIn("No retry, stop, deletion or release", report)

    def test_previous_charge_even_when_now_empty(self):
        self.values["workload"]["memory_peak_bytes"] = 1
        self.values["workload"]["usage_us"] = "lost"
        self.record["claim"]["decision"] = "HOLD for reconciliation"
        report = check.report(self.record)
        self.assertIn("workload.memory_peak_bytes nonzero", report)
        self.assertIn("workload.usage_us lost", report)

    def test_missing_control_cannot_support_dependent_reservations(self):
        self.values["workload"]["pids_max"] = "uncollected"
        report = self.blocked("workload.pids_max uncollected")
        self.assertIn("combined tasks unknown", report)
        self.assertIn("CPU preventive margin unknown", report)
        self.assertNotIn("paper reservations", report)

    def test_no_implicit_defaults_for_any_reading(self):
        def observations(obj):
            for key, value in obj.items():
                if key == "ancestors":
                    for ancestor in value:
                        yield from observations(ancestor)
                elif isinstance(value, dict):
                    yield from observations(value)
                elif key != "at":
                    yield obj, key, value

        for obj, key, old in observations(self.groups):
            for status in ("absent", "denied", "malformed", "uncollected", "lost"):
                with self.subTest(key=key, status=status):
                    obj[key] = status
                    report = self.blocked(f".{key} {status}")
                    self.assertNotIn("paper reservations", report)
            obj[key] = old

    def test_phase_ceiling_and_tighter_holds(self):
        for key, ceiling in check.CEILING.items():
            with self.subTest(key=key):
                record = copy.deepcopy(COMPLETE)
                limits = record["evidence"]["budget"]["values"]["held"]
                limits[key] = ceiling + 1
                with self.assertRaisesRegex(ValueError, "outside phase policy"):
                    check.report(record)
                limits[key] = 14999 if key == "wall_ms" else ceiling - 1
                self.blocked("exceeds bound", record)

    def test_shared_deadline_and_margin(self):
        budget = self.values["budget"]
        budget["invocation_ms"] = 5001
        with self.assertRaisesRegex(ValueError, "one invocation"):
            check.report(self.record)
        budget["invocation_ms"] = 5000
        budget["cleanup_ms"] = 9999
        with self.assertRaisesRegex(ValueError, "cleanup reserve"):
            check.report(self.record)
        budget["cleanup_ms"] = 10000
        budget["worst_delay_us"] = "uncollected"
        self.blocked("budget.worst_delay_us uncollected")
        budget["worst_delay_us"] = 120000
        self.blocked("CPU preventive margin leaves no work")
        budget["cleanup_cpu_us"] = "uncollected"
        report = self.blocked("CPU preventive margin unknown")
        self.assertNotIn("CPU preventive margin leaves no work", report)
        budget["worst_delay_us"] = 121000
        self.assertIn("CPU preventive margin unknown", self.blocked("CPU preventive margin leaves no work"))

    def test_paper_total_requires_a_disjoint_mapping(self):
        self.values["storage"]["disjoint_domains"] = "uncollected"
        report = self.blocked("storage.disjoint_domains uncollected")
        self.assertNotIn("mapped storage caps", report)

    def test_missing_observer_share_cannot_hide_tighter_ancestors(self):
        self.values["observer"].update(pids_max="denied", quota_us="uncollected")
        self.parent.update(pids_max=60, free_tasks=52, quota_us=49999, free_mcpu=499)
        report = self.blocked("combined tasks unknown")
        for detail in ("pids_max tighter", "free_tasks insufficient", "quota_us tighter",
                       "free_mcpu insufficient"):
            self.assertIn("ancestor 2." + detail, report)
        # The known worker and the eight requested spare observer slots
        # just fit. The missing sibling caps still prevent a conclusion.
        self.parent.update(pids_max=240, free_tasks=232, quota_us=50000, free_mcpu=500)
        report = self.blocked("observer.pids_max denied")
        self.assertNotIn("ancestor 2.", report)
        self.assertNotIn("paper reservations", report)
        self.parent["free_tasks"] -= 1
        self.blocked("ancestor 2.free_tasks insufficient")

    def test_unknown_mount_keeps_definite_storage_overrun(self):
        self.values["storage"]["tmpfs"]["dev"]["hard_bytes"] = "absent"
        quota = self.values["quotas"]["private"]
        quota["hard_bytes"] = (8 << 30) + 1
        report = self.blocked("aggregate storage exceeds bound")
        self.assertIn("aggregate storage unknown", report)
        self.assertNotIn("mapped storage caps", report)
        quota["hard_bytes"] = (7 << 30) + (64 << 20)
        self.assertNotIn("aggregate storage exceeds", self.blocked("aggregate storage unknown"))
        # Known domains exceed the limit only if disjoint.
        quota["hard_bytes"] += 1
        self.blocked("aggregate storage exceeds bound")
        self.values["storage"]["disjoint_domains"] = "uncollected"
        self.assertNotIn("aggregate storage exceeds", self.blocked("aggregate storage unknown"))
        quota["hard_bytes"] = (8 << 30) + 1
        self.blocked("aggregate storage exceeds bound on one domain alone")

    def test_unknown_stream_share_cannot_hide_known_excess(self):
        for stream in ("stdout", "stderr"):
            values = self.values[stream]
            values.update(worker_bytes=4097, observer_bytes="uncollected")
            report = self.blocked(f"{stream} raw bytes exceeds bound")
            self.assertIn(f"{stream} raw bytes unknown", report)
            values["worker_bytes"] = 4096
            self.assertNotIn(f"{stream} raw bytes exceeds", self.blocked(f"{stream} raw bytes unknown"))

    def test_storage_ceiling_includes_outside_quota_once(self):
        self.assertIn("mapped storage caps 8589934592 bytes", check.report(self.record))
        self.values["quotas"]["outside"]["hard_bytes"] += 1
        report = self.blocked("aggregate storage exceeds bound")
        self.assertIn("8589934593 bytes", report)
        self.assertNotIn("paper reservations", report)

    def test_tmpfs_and_quota_gaps_are_independent(self):
        del self.values["storage"]["tmpfs"]["shm"]
        self.values["storage"]["tmpfs"]["run"]["hard_inodes"] = "max"
        self.values["storage"]["private"]["writers"].remove("fuse-backing")
        self.values["quotas"]["private"]["used_inodes"] = 40001
        report = self.blocked("tmpfs.shm uncovered")
        self.assertIn("tmpfs.run lacks finite positive inodes cap", report)
        self.assertIn("private.writers missing fuse-backing", report)
        self.assertIn("private inodes headroom exceeds bound", report)
        self.assertNotIn("mapped storage caps", report)

    def test_stream_writer_and_route_coverage(self):
        for stream, route in (("stdout", "before_null"), ("stderr", "before_inherit")):
            values = self.values[stream]
            values["writers"].remove("helpers")
            values["observer_bytes"] += 1
            values["independent_drain"] = "absent"
            values[route] = "no"
            report = self.blocked(f"{stream}.writers missing helpers")
            self.assertIn(f"{stream}.{route} no", report)
            self.assertIn(f"{stream} raw bytes exceeds bound", report)
            self.assertIn(f"{stream}.independent_drain absent", report)

    def test_both_fixed_command_outputs_must_fit_worker_shares(self):
        for stream, minimum in (("stdout", 4), ("stderr", 5)):
            record = copy.deepcopy(COMPLETE)
            values = record["evidence"][stream]["values"]
            values.update(worker_bytes=minimum, observer_bytes=1, queue_bytes=1)
            record["evidence"]["budget"]["values"]["held"][stream + "_bytes"] = minimum + 1
            self.assertIn("HOLD", check.report(record))
            values["worker_bytes"] -= 1
            report = self.blocked(f"{stream} worker share below fixed job output", record)
            self.assertNotIn("paper reservations", report)

    def test_claims_cannot_grant_authority_or_rewrite_decision(self):
        for key, value in (("decision", "READY"), ("decision", "GO"), ("decision", "BLOCKED"),
                           ("launch", True), ("launch", 0), ("candidate_starts", False),
                           ("guest_starts", 1), ("workload_starts", 1),
                           ("operator_reports", 1), ("direct_inspections", 1)):
            record = copy.deepcopy(COMPLETE)
            record["claim"][key] = value
            with self.assertRaisesRegex(ValueError, f"claim.{key} inconsistent"):
                check.report(record)

    def test_invalid_data_is_neither_a_gap_nor_echoed(self):
        for data in (b'{"extra":"private-marker"}', b'{"a":0,"a":1}', b"NaN", b"0.0", b"\xff",
                     b" " * 65537, b"[" * 1500 + b"]" * 1500):
            with self.assertRaises(ValueError):
                check.replay(io.BytesIO(data))
        self.values["access"]["subtree_stop"] = "private-marker"
        result = cli(check.canonical(self.record))
        self.assertEqual((result.returncode, result.stdout), (1, b""))
        self.assertIn(b"access.subtree_stop", result.stderr)
        self.assertNotIn(b"private-marker", result.stderr)
        self.assertEqual(cli(b"", "private-marker").returncode, 2)

    def test_replay_has_one_input_and_zero_target_reads(self):
        events = []
        enabled = False

        def audit(event, _args):
            if enabled and (event == "open" or event.startswith(("socket.", "os.", "subprocess."))):
                events.append(event)
                raise AssertionError(event)

        sys.addaudithook(audit)
        with patch.object(os, "uname", side_effect=AssertionError, create=True), \
                patch.object(os, "stat", side_effect=AssertionError), \
                patch.object(sys, "argv", ["check.py"]):
            for fixture in (MISSING, COMPLETE):
                raw = check.canonical(fixture)
                output = io.StringIO()
                with patch.object(sys, "stdin", io.TextIOWrapper(io.BytesIO(raw))), \
                        patch.object(sys, "stdout", output):
                    enabled = True
                    try:
                        status = check.main()
                    finally:
                        enabled = False
                self.assertEqual(status, 0)
                self.assertEqual(output.getvalue(), check.report(fixture) + "\n")
        self.assertEqual(events, [])


if __name__ == "__main__":
    unittest.main()
