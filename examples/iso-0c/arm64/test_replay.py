"""Offline checks only. No build, VM, runtime, provider or workload."""

import copy
import hashlib
import json
import os
import shutil
import subprocess
import sys
import tempfile
import tomllib
import unittest
from pathlib import Path


HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import replay
import synthetic


RECORD = (HERE / "record.json").read_bytes()
FAILED = (HERE / "fixtures/failed.json").read_bytes()


def cli(directory, raw, *args):
    return subprocess.run([sys.executable, "-IB", "replay.py", *args], cwd=directory,
                          input=raw, capture_output=True, timeout=10)


class Observation(unittest.TestCase):
    def test_result_separates_the_double_from_the_job(self):
        report = replay.replay(RECORD)
        self.assertEqual(report["result"], "BLOCKED")
        self.assertEqual(report["first_gap"], "helper stdout missing at outer drain")
        self.assertEqual(report["guest"], dict(prepared=1, state="Stopped", disk="retained"))
        self.assertEqual(report["trial"], dict(cleanup="NotStarted", job=None, usage=None,
                         counts=dict(candidate_starts=0, submissions=0, job_entries=0,
                                     steps=0, releases=0, retries=0)))
        self.assertEqual(report["setup_marker_test"], {
            "stdout": dict(written_bytes=2, observed_bytes=1, missing_bytes=1),
            "stderr": dict(written_bytes=2, observed_bytes=2, missing_bytes=0),
        })
        self.assertEqual(report["setup"], dict(window_ms=824300, guest_busy_ms=194740,
                         root_growth_bytes=4828438528, measured_child_cpu_us=172756093,
                         largest_child_rss_KiB=766084, double_worker_cpu_us=94537,
                         observer_cpu_us_at_last_read=174767))

    def test_reproduce_route_with_local_descriptors_and_positive_control(self):
        # No candidate needed. A successful write and outer EOF coexist with a missing byte.
        for name, pipe in json.loads(RECORD)["control"]["pipes"].items():
            for route in ("inherit", "null"):
                with self.subTest(stream=name, route=route):
                    read_fd, write_fd = os.pipe()
                    with os.fdopen(read_fd, "rb") as reader:
                        with os.fdopen(write_fd, "wb", buffering=0) as sink, open(os.devnull, "wb", 0) as null:
                            self.assertEqual(sink.write(bytes.fromhex(pipe["caller_hex"])), 1)
                            child = sink if route == "inherit" else null
                            n = child.write(bytes.fromhex(pipe["helper_hex"]))
                        observed = reader.read()
                    self.assertEqual(n, pipe["helper_reported_bytes"])
                    self.assertEqual(len(observed), 2 if route == "inherit" else 1)
                    if route == pipe["helper_route"]:
                        self.assertEqual(observed.hex(), pipe["observed_hex"])

    def test_frozen_build_inputs_and_fixture(self):
        build = HERE / "build"
        record = json.loads(RECORD)
        hashes = record["build"]["input_sha256"]
        for name in ("Cargo.toml.in", "Cargo.lock", "caller.rs", "argv.json", "native.txt"):
            self.assertEqual(hashlib.sha256((build / name).read_bytes()).hexdigest(), hashes[name])
        lock = tomllib.loads((build / "Cargo.lock").read_text())
        packages = {(p["name"], "v" + p["version"]) for p in lock["package"]}
        native = {tuple(r.split()[:2]) for r in (build / "native.txt").read_text().splitlines()}
        self.assertEqual(len(native), 85)
        self.assertTrue(native <= packages)
        fixture = record["fixture"]
        self.assertEqual(json.loads((build / "argv.json").read_bytes()), fixture["argv"])
        self.assertEqual(bytes.fromhex(fixture["seed_hex"]), b"x\n")
        self.assertEqual(hashlib.sha256(b"x\n").hexdigest(), fixture["seed_sha256"])
        self.assertEqual(synthetic.RESERVATION[-2:], [fixture["seed_sha256"], hashes["argv.json"]])

    def test_clean_copy_twice(self):
        with tempfile.TemporaryDirectory() as tmp:
            script = Path(tmp) / "replay.py"
            shutil.copyfile(HERE / "replay.py", script)
            for _ in range(2):
                result = cli(tmp, RECORD)
                self.assertEqual((result.returncode, result.stderr), (0, b""))
                self.assertEqual(json.loads(result.stdout), replay.replay(RECORD))
            self.assertEqual(list(Path(tmp).iterdir()), [script])
            self.assertEqual(script.read_bytes(), (HERE / "replay.py").read_bytes())

    def test_refusal_needs_a_gap_and_exclusion_of_dispatch_even_after_binding(self):
        data = json.loads(RECORD)
        stdout = data["control"]["pipes"]["stdout"]
        stdout.update(helper_route="inherit", observed_hex="4143")
        with self.assertRaisesRegex(ValueError, "no observed marker loss"):
            replay.summarize(data)
        for change in (dict(dispatch_intents=["unknown"]), dict(activation="Bwrap"),
                       dict(exit=0), dict(worker_usage=0), dict(reservation="pending")):
            data = json.loads(RECORD)
            data["trial"].update(change)
            with self.assertRaisesRegex(ValueError, "possible dispatch"):
                replay.summarize(data)

    def test_control_needs_survivor_stop_and_adopted_wait(self):
        for change in (dict(adopted_wait=None), dict(children_remaining=1), dict(boot="other"),
                       dict(worker_threads_after_stop=1), dict(worker="O1")):
            data = json.loads(RECORD)
            data["control"].update(change)
            with self.assertRaises(ValueError):
                replay.summarize(data)

    def test_changed_snapshot_or_synthetic_never_gets_guest_credit(self):
        for old, new in [(b'"B1"', b'"B2"'), (b'"O1"', b'"W1"'), (b'"D1"', b'"D2"'),
                         (b'"Bwrap"', b'"Auto"'), (b'"candidate_starts": 0', b'"candidate_starts": 1'),
                         (b'"observed_hex": "41"', b'"observed_hex": "4143"'),
                         (b'"releases": 0', b'"releases": 1'), (b'"cpu_us": 0', b'"cpu_us": false')]:
            with self.subTest(old=old):
                changed = RECORD.replace(old, new)
                self.assertNotEqual(RECORD, changed)
                with self.assertRaises(ValueError):
                    replay.replay(changed)
        for raw in (b"", FAILED, RECORD[:-1], RECORD + RECORD, b"!" * (replay.MAX_RECORD + 1)):
            result = cli(HERE, raw)
            self.assertEqual((result.returncode, result.stdout), (1, b""))
            self.assertTrue(result.stderr.startswith(b"replay rejected:"))
        result = cli(HERE, RECORD, "--run")
        self.assertEqual((result.returncode, result.stdout), (2, b""))


def event(rows, action, *prefix):
    return next(r for r in rows if r[3:4 + len(prefix)] == [action, *prefix])


def seal(rows):
    # Re-number and re-seal mutations to exercise semantic checks independently of the digest.
    for i, row in enumerate(rows):
        row[0] = i
        if row[3] == "release":
            row[5] = synthetic.release_digest(rows[:i])
    return rows


def success():
    rows = json.loads(FAILED)
    event(rows, "wait-step", "job-F", 2)[6] = 0
    event(rows, "exit")[5] = 0
    return seal(rows)


class Settlement(unittest.TestCase):
    def assert_held(self, rows):
        report = synthetic.assess(rows)
        self.assertFalse(report["passed"])
        self.assertEqual(report["cleanup"], "Unknown")
        self.assertEqual(report["settlement"], "held")
        self.assertIn("gap", report)
        return report

    def test_exit_failure_survives_confirmed_cleanup(self):
        report = synthetic.assess(json.loads(FAILED))
        self.assertEqual(report, dict(source="synthetic", job="Fail", exit=1, passed=False,
                         cleanup="Confirmed", settlement="synced", cpu_us=980000, violations=[]))
        control = synthetic.assess(success())
        self.assertEqual(control["source"], "synthetic")
        self.assertEqual(control["cleanup"], "Confirmed")
        self.assertTrue(control["passed"])

    def test_each_cut_and_each_omission_is_incomplete(self):
        for i, row in enumerate(success()):
            with self.subTest(missing=row[3], seq=i):
                self.assert_held(success()[:i])
                rows = success()
                del rows[i]
                self.assert_held(seal(rows))

    def test_exact_output_and_eofs_are_insufficient_without_helper_wait(self):
        rows = success()
        rows.remove(event(rows, "wait", "helper-F"))
        report = self.assert_held(seal(rows))
        self.assertEqual(report["job"], "Pass")

    def test_no_identity_or_backend_substitutions(self):
        for index in range(len(synthetic.RESERVATION)):
            with self.subTest(identity=index):
                rows = success()
                rows[0][4][index] = "another"
                self.assert_held(seal(rows))
        for action, column, value in [
            ("stage", 4, "78"), ("start", 4, "Auto"), ("ready", 4, "Ch"), ("ready", 7, 4),
            ("ready", 8, "rw"), ("entry", 2, "F2"), ("entry", 4, "boot"),
            ("stop", 4, "other-group"), ("release", 4, "worker-F"),
        ]:
            with self.subTest(event=action, column=column):
                rows = success()
                event(rows, action)[column] = value
                self.assert_held(seal(rows))

    def test_wrong_job_output_is_preserved_with_cleanup(self):
        rows = success()
        event(rows, "chunk", "job-F", "stdout")[-1] = "790a"
        report = synthetic.assess(seal(rows))
        self.assertEqual((report["job"], report["cleanup"]), ("Fail", "Confirmed"))
        self.assertFalse(report["passed"])

    def test_correct_concatenation_cannot_hide_a_different_step(self):
        rows = success()
        first, second = [r for r in rows if r[3:6] == ["chunk", "job-F", "stdout"]]
        first[7:] = [1, "78"]
        second[6:] = [1, 3, "0a780a"]
        report = synthetic.assess(seal(rows))
        self.assertEqual((report["job"], report["cleanup"]), ("Fail", "Confirmed"))
        self.assertFalse(report["passed"])

    def test_stream_loss_offset_and_wrong_writer(self):
        for action, column, value in [
            ("chunk", 4, "boot"), ("chunk", 6, 1), ("chunk", 7, 3),
            ("chunk", 8, "xx"), ("eof", 5, 0), ("exit", 6, 9),
        ]:
            with self.subTest(event=action, column=column):
                rows = success()
                event(rows, action)[column] = value
                self.assert_held(seal(rows))

    def test_diagnostic_bytes_spend_the_same_stream_budget(self):
        for size in (4091, 4092):
            rows = success()
            event(rows, "chunk", "diagnostics")[7:] = [size, "ff" * size]
            event(rows, "chunk", "job-F", "stderr")[6] = size
            event(rows, "eof", "stderr")[5] = size + 5
            if size == 4091:
                self.assertTrue(synthetic.assess(seal(rows))["passed"])
            else:
                self.assertEqual(self.assert_held(seal(rows))["gap"], "stream overrun")

    def test_stdout_limit_spans_commands(self):
        rows = success()
        first, second = [r for r in rows if r[3:6] == ["chunk", "job-F", "stdout"]]
        first[7:] = [4095, "78" * 4095]
        second[6] = 4095
        event(rows, "eof", "stdout")[5] = 4097
        self.assertEqual(self.assert_held(seal(rows))["gap"], "stream overrun")

    def test_both_steps_and_observer_share_cpu_at_native_precision(self):
        rows = success()
        final = event(rows, "final")[4]
        final["worker_us"] = 30_000_000 - final["observer_us"]
        self.assertTrue(synthetic.assess(seal(rows))["passed"])
        final["observer_us"] += 1
        report = synthetic.assess(seal(rows))
        self.assertFalse(report["passed"])
        self.assertEqual(report["violations"], ["cpu_us"])
        middle = event(rows, "between")[4]
        middle["worker_us"] = 30_000_000 - middle["observer_us"]
        self.assertEqual(self.assert_held(seal(rows))["gap"], "no admission for second step")

    def test_final_charges_peaks_and_limit_events(self):
        for name in ("peak_bytes", "peak_tasks", "storage_peak_bytes", "max_events",
                     "oom_events", "swap_peak_bytes"):
            with self.subTest(counter=name):
                rows = success()
                event(rows, "final")[4][name] = synthetic.CEILINGS[name] + 1
                report = synthetic.assess(seal(rows))
                self.assertFalse(report["passed"])
                self.assertEqual(report["violations"], [name])

    def test_no_counter_reset_or_unreconciled_storage(self):
        for key, value in [("worker_us", 100), ("observer_us", False), ("peak_bytes", 1),
                           ("written_bytes", 12), ("live_bytes", 1), ("peak_tasks", 3.0)]:
            with self.subTest(counter=key):
                rows = success()
                event(rows, "final")[4][key] = value
                self.assert_held(seal(rows))

    def test_storage_allocation_and_cumulative_writes_are_distinct(self):
        rows = success()
        event(rows, "final")[4]["written_bytes"] = 9 * 2**30
        self.assertTrue(synthetic.assess(seal(rows))["passed"])
        event(rows, "between")[4]["live_bytes"] = 0
        self.assertEqual(self.assert_held(seal(rows))["gap"], "missing staged storage")

    def test_shared_clock_and_cleanup_reserve(self):
        for action, at, violation in [("exit", 9001, "command_ms"),
                                      ("stop", 50001, "cleanup_start_ms"),
                                      ("release", 60001, "wall_ms")]:
            with self.subTest(action=action):
                rows = success()
                for row in rows[event(rows, action)[0]:]:
                    row[1] = at
                report = synthetic.assess(seal(rows))
                self.assertFalse(report["passed"])
                self.assertIn(violation, report["violations"])
        rows = success()
        event(rows, "stop")[1] = 0
        self.assert_held(seal(rows))

    def test_no_second_start_submission_or_step(self):
        for action in ("consume", "start", "submit", "entry"):
            rows = success()
            first = event(rows, action)
            rows.insert(first[0] + 1, copy.deepcopy(first))
            self.assert_held(seal(rows))

    def test_premature_wrong_unsynced_or_duplicate_release(self):
        rows = success()
        rows.insert(-2, rows.pop())
        self.assert_held(seal(rows))
        rows = success()
        event(rows, "release")[5] = "0" * 64
        self.assert_held(rows)
        event(rows, "release")[6] = "pending"
        self.assert_held(seal(rows))
        rows = success()
        rows.append(copy.deepcopy(rows[-1]))
        report = synthetic.assess(seal(rows))
        self.assertFalse(report["passed"])
        self.assertEqual(report["settlement"], "synced")
        self.assertEqual(report["gap"], "data after settlement")


if __name__ == "__main__":
    unittest.main()
