"""All fixtures below are synthetic. No candidate, shell, inventory or network."""

import json
import tempfile
import unittest
from copy import deepcopy
from dataclasses import dataclass, replace
from pathlib import Path

import check
from simulation import Final, Interval, capture, simulate, subject


HERE = Path(__file__).resolve().parent
CONTROLS = (*check.CEILING, "teardown")


class Snapshot(unittest.TestCase):
    def setUp(self):
        self.source = check.replay(HERE)
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.file = self.root / "matrix.json"

    def copy(self, matrix):
        self.file.write_text(json.dumps(matrix), encoding="utf-8")
        return check.replay(self.root)

    def reject(self, matrix, reason):
        with self.assertRaisesRegex(ValueError, reason) as error:
            self.copy(matrix)
        return str(error.exception)

    def test_five_independent_rows_and_expanded_evidence(self):
        rows = self.source["rows"]
        matrix = self.copy(self.source | {"rows": dict(reversed(list(rows.items())))})
        self.assertEqual(len(rows), 5)
        for name, row in rows.items():
            self.assertEqual(check.assess(row, matrix["run"]),
                             (row["iso_0a"]["decision"], row["iso_0a"]["first_gap"]))
            for key in CONTROLS:
                with self.subTest(row=name, control=key):
                    detail = check.expand(matrix, name, key)
                    for field in ("unit", "scope", "owner", "requires", "runtime", "observe",
                                  "enforce", "after_loss", "gap", "next", "source", "trace"):
                        self.assertTrue(detail[field].strip())
                    self.assertEqual(detail["trace"], f"lifecycle.md#{name}")

    def test_every_row_and_control_required_even_if_blocked(self):
        for name in check.ROWS:
            changed = deepcopy(self.source)
            del changed["rows"][name]
            self.reject(changed, name)
            for key in CONTROLS:
                changed = deepcopy(self.source)
                del changed["rows"][name]["runtime"][key]
                self.reject(changed, f"{name} missing {key}")
        for key in CONTROLS:
            changed = deepcopy(self.source)
            del changed["controls"][key]
            self.reject(changed, key)
            for host in self.source["platforms"]:
                changed = deepcopy(self.source)
                del changed["platforms"][host][key]["after_loss"]
                self.reject(changed, f"{host} {key} missing after_loss")

    def test_source_and_asset_substitution(self):
        for name, row in self.source["rows"].items():
            for key in ("host", "target", "revision", "image", "network", "expected_backend",
                        "request", "basis", "iso_0a", "installation", "prerequisite"):
                changed = deepcopy(self.source)
                changed["rows"][name][key] = "substitution"
                self.reject(changed, name)
            for tag, pin in row["assets"].items():
                changed = deepcopy(self.source)
                changed["rows"][name]["assets"][tag] = pin | {"revision": "latest"}
                self.reject(changed, name)
                if "sha256" in pin:
                    changed = deepcopy(self.source)
                    asset = next(iter(pin["sha256"]))
                    changed["rows"][name]["assets"][tag]["sha256"][asset] = "0" * 64
                    self.reject(changed, name)
        self.reject(self.source | {"base": "main"}, "source snapshot")
        self.reject(self.source | {"iso_0a_sha256": {}}, "source snapshot")
        self.reject(self.source | {"approved": True}, "unexpected field")

    def test_changed_evidence_identifies_affected_scope_and_recovery(self):
        for name in check.ROWS:
            for key in CONTROLS:
                with self.subTest(row=name, control=key):
                    changed = deepcopy(self.source)
                    changed["rows"][name]["runtime"][key] = "verified"
                    message = self.reject(changed, key)
                    self.assertIn(name, message)
                    self.assertIn("pinned", message)
                    for other in check.ROWS:
                        if other != name:
                            self.assertNotIn(other, message)

        for host in self.source["platforms"]:
            changed = deepcopy(self.source)
            changed["platforms"][host]["memory_bytes"]["after_loss"] = "verified"
            message = self.reject(changed, "memory_bytes")
            self.assertIn(host, message)
            for name, row in self.source["rows"].items():
                self.assertEqual(name in message, row["host"] == host)
        changed = deepcopy(self.source)
        changed["controls"]["processes"]["unit"] = "leaders"
        self.assertIn("all rows", self.reject(changed, "processes"))

    def test_no_promotion_of_claims_or_simulations(self):
        for key in CONTROLS:
            changed = deepcopy(self.source)
            changed["platforms"]["linux/amd64"][key]["enforce"] = "verified"
            self.reject(changed, key)
        for field, value in (("measurement", {"cpu_ms": 1}), ("delivery", "unknown"),
                             ("cleanup", "confirmed"), ("active_backend", "ch"),
                             ("starts", False), ("starts", 0.0), ("starts", 1)):
            run = check.NO_RUN | {field: value}
            self.reject(self.source | {"run": run}, "reconcile")
            for row in self.source["rows"].values():
                self.assertEqual(check.assess(row, run), ("HOLD", "reconcile"))
        self.reject(self.source | {"kind": "simulation"}, "source snapshot")
        sample = example_preflight()
        self.assertEqual(sample["kind"], "simulation")
        self.assertEqual(sample["cpu.stat"]["usage_usec"], 0)
        self.assertEqual(sample["pids.peak"], {"absent": "ENOENT"})
        self.assertEqual(sample["project_limit"], {"denied": "EPERM"})
        for label in ("simulation", "host"):
            changed = deepcopy(self.source)
            changed["sources"]["host_observation"] = sample | {"kind": label}
            self.reject(changed, "provenance")

    def test_limits_may_only_tighten(self):
        for key, ceiling in check.CEILING.items():
            changed = deepcopy(self.source)
            changed["policy"]["held"][key] = ceiling - 1
            self.copy(changed)
            for value in (ceiling + 1, True, 1.0, -1, 0, None):
                changed["policy"]["held"][key] = value
                self.reject(changed, key)
            changed["policy"]["asked"][key] = ceiling + 1
            self.reject(changed, "envelope")
        for key, value in (("command_ms", 5001), ("cleanup_reserve_ms", 9999),
                           ("retention_bytes", 65537)):
            changed = deepcopy(self.source)
            changed["policy"][key] = value
            self.reject(changed, "deadline|reserve|retention")
        self.source["policy"]["held"]["wall_ms"] = 10_000
        self.reject(self.source, "reserve")

    def test_bounded_unambiguous_json_only(self):
        original = json.dumps(self.source)
        for raw in ('{"kind": "simulation",' + original[1:], " " * 65537,
                    original.replace('"starts": 0', '"starts": NaN'), "[]", "{}"):
            self.file.write_text(raw, encoding="utf-8")
            with self.assertRaises(ValueError):
                check.replay(self.root)
        self.file.unlink()
        self.file.symlink_to(HERE / "matrix.json")
        with self.assertRaisesRegex(ValueError, "regular"):
            check.replay(self.root)


def example_preflight():
    text = (HERE / "linux.md").read_text(encoding="utf-8")
    return json.loads(text.split("```json\n")[1].split("```")[0], object_pairs_hook=check.unique)


# Values are independent of the arithmetic under test. The last interval
# includes observed retirement work. The two commands are always one phase.
PREP = Interval(50, 2000, 1 << 20, 3, 128, 0, 0)
ONE = Interval(100, 70000, 8 << 20, 7, 256, 2, 0)
TWO = Interval(50, 30000, 4 << 20, 5, 1024, 2, 5)
RETIRE = Interval(10, 4000, 1 << 20, 2, 64, 0, 0)
TOTAL = {"wall_ms": 210, "cpu_us": 106000, "memory_bytes": 8 << 20, "processes": 7,
         "scratch_bytes": 1024, "stdout_bytes": 4, "stderr_bytes": 5}


def receipt(matrix, name):
    key = subject(matrix, name)
    guest = None if name == "tokimo-bwrap" else {
        "subject": key.copy(), "boot": "G/1", "state": "reconciled",
    }
    return Final(
        kind="simulation", subject=key, witness="outside", usage=TOTAL.copy(), guest=guest,
        members=("launcher", "worker", "helper"), writable=("staging", "private", "logs", "tmp"),
        retained_peaks=("memory_bytes", "processes", "scratch_bytes"),
        bounded_queues=("stdout_bytes", "stderr_bytes"),
        complete_streams=("stdout_bytes", "stderr_bytes"),
        reaped=True, empty=True, mounts_released=True, storage_clear=True,
    )


class Synthetic(unittest.TestCase):
    def setUp(self):
        self.matrix = check.replay(HERE)
        self.name = "tokimo-ch"

    def model(self, *, name=None, **overrides):
        name = name or self.name
        args = dict(prepare=PREP, first=ONE, second=TWO, cleanup=RETIRE,
                    final=receipt(self.matrix, name))
        result = simulate(self.matrix, name, **(args | overrides))
        for row, control, reason, follow in result["gaps"]:
            self.assertEqual(row, name)
            self.assertIn(control, (*CONTROLS, "command"))
            self.assertTrue(reason and follow)
        self.assertIs(result["retry"], False)
        return result

    def gap(self, result, key):
        self.assertEqual(result["result"], "HOLD")
        self.assertIn(key, [g[1] for g in result["gaps"]])

    def unknown(self, result, key):
        self.gap(result, key)
        self.assertEqual(result["cleanup"], "Unknown")
        self.assertEqual(result["charge"], "reserved")

    def test_complete_transcripts_do_not_upgrade_real_rows(self):
        for name in check.ROWS:
            result = self.model(name=name)
            self.assertEqual(result["result"], "SIMULATED_COMPLETE")
            self.assertEqual(result["usage"], TOTAL)
            self.assertEqual(result["cleanup"], "Confirmed")
            self.assertEqual(result["command"], "exit 0")
            case = self.matrix["rows"][name]
            self.assertIn(check.assess(case, check.NO_RUN)[0], ("HOLD", "BLOCKED"))

    def test_partial_intervals_cannot_silently_drop_charges(self):
        @dataclass(frozen=True)
        class Partial:
            wall_ms: int

        for phase, interval in (("prepare", PREP), ("first", ONE), ("second", TWO),
                                ("cleanup", RETIRE)):
            with self.subTest(phase=phase):
                # The terminal CPU agrees with the incomplete sum. Even then the
                # interval must supply its own independent counter evidence.
                end = receipt(self.matrix, self.name)
                end.usage["cpu_us"] -= interval.cpu_us
                with self.assertRaisesRegex(ValueError, f"{self.name} {phase}.*Interval"):
                    self.model(**{phase: Partial(interval.wall_ms)}, final=end)
                with self.assertRaisesRegex(ValueError, f"{self.name} {phase}.*cpu_us"):
                    self.model(**{phase: replace(interval, cpu_us=False)})

    def test_asymmetric_synthetic_readiness(self):
        # Only one hypothetical row has all prerequisites. No dispatch for the other.
        outcomes = {}
        for name, state in (("tokimo-bwrap", "met"), ("msb-linux", "missing")):
            gate = check.first_gap([("linux-host", state), ("installation", "met"),
                                    ("common", "met"), ("phase-accounting", "met")])
            outcomes[name] = gate[0] if gate else self.model(name=name)["result"]
        self.assertEqual(outcomes, {"tokimo-bwrap": "SIMULATED_COMPLETE", "msb-linux": "BLOCKED"})

    def test_receipt_cannot_redefine_the_pinned_backend(self):
        self.matrix["rows"][self.name]["expected_backend"] = "bwrap"
        # Even a mutually consistent simulated intent and receipt must refer
        # to the original row. Changing CH to Bwrap would drop the guest check.
        end = replace(receipt(self.matrix, self.name), guest=None)
        with self.assertRaisesRegex(ValueError, self.name):
            self.model(final=end)

    def test_inventory_order_has_no_authority(self):
        end = receipt(self.matrix, self.name)
        reverse = replace(end, members=end.members[::-1], writable=end.writable[::-1])
        self.assertEqual(self.model(final=reverse), self.model(final=end))
        self.unknown(self.model(final=replace(end, members=end.members + ("worker",))), "processes")
        self.unknown(self.model(final=replace(end, writable=end.writable + ("tmp",))), "scratch_bytes")

    def test_cpu_allowance_is_not_renewed(self):
        self.matrix["policy"]["held"]["cpu_ms"] = 100
        # Isolate the crossing, then check additional retirement CPU separately.
        prep, stop = replace(PREP, cpu_us=0), replace(RETIRE, cpu_us=0)
        for one, two, steps in ((70000, 30000, 2), (100000, 1, 1)):
            result = self.model(prepare=prep, first=replace(ONE, cpu_us=one),
                                second=replace(TWO, cpu_us=two), cleanup=stop, final=None)
            self.gap(result, "cpu_ms")
            self.assertEqual((result["steps"], result["usage"]["cpu_us"]), (steps, 100000))
        result = self.model(prepare=prep, first=replace(ONE, cpu_us=69999))
        self.assertEqual(result["command"], "exit 0")
        self.gap(result, "cpu_ms")
        self.assertEqual(result["usage"]["cpu_us"], 103999)
        result = self.model(first=replace(ONE, cpu_us=98000))
        self.assertEqual(result["steps"], 1)
        self.assertEqual(result["usage"]["cpu_us"], 104000)

    def test_cpu_crossing_with_complete_final_counter(self):
        self.matrix["policy"]["held"]["cpu_ms"] = 100
        for delta in (-1, 0, 1):
            end = receipt(self.matrix, self.name)
            end.usage["cpu_us"] = 100000 + delta
            result = self.model(prepare=replace(PREP, cpu_us=0), second=replace(TWO, cpu_us=30000 + delta),
                                cleanup=replace(RETIRE, cpu_us=0), final=end)
            self.assertEqual(result["steps"], 2)
            self.assertEqual(result["cleanup"], "Confirmed")
            if delta < 0:
                self.assertEqual(result["result"], "SIMULATED_COMPLETE")
            else:
                self.gap(result, "cpu_ms")

    def test_deadlines_share_the_reserve_and_include_cleanup(self):
        before = self.model(prepare=replace(PREP, wall_ms=50000))
        self.gap(before, "wall_ms")
        self.assertEqual(before["steps"], 0)
        command = self.model(first=replace(ONE, wall_ms=4950), second=TWO)
        self.gap(command, "wall_ms")
        self.assertEqual(command["command"], "unknown")
        end = receipt(self.matrix, self.name)
        end.usage["wall_ms"] = 60001
        after = self.model(cleanup=replace(RETIRE, wall_ms=59801), final=end)
        self.gap(after, "wall_ms")
        self.assertEqual(after["usage"]["wall_ms"], 60001)

    def test_streams_independent_at_and_beyond_full(self):
        for key, other in (("stdout_bytes", "stderr_bytes"), ("stderr_bytes", "stdout_bytes")):
            for total in (4096, 4097):
                end = receipt(self.matrix, self.name)
                end.usage.update({key: total, other: 0})
                first = replace(ONE, **{key: 3000, other: 0})
                second = replace(TWO, **{key: total - 3000, other: 0})
                result = self.model(first=first, second=second, final=end)
                self.assertEqual(result["streams"][key],
                                 dict(produced=total, seen=total, kept=4096, truncated=total > 4096))
                self.assertEqual(result["streams"][other]["produced"], 0)
                if total == 4096:
                    self.assertEqual(result["result"], "SIMULATED_COMPLETE")
                else:
                    self.gap(result, key)
                    self.assertEqual(result["cleanup"], "Confirmed")
        self.assertEqual(capture(80000, 90000, True)["kept"], 65536)
        self.matrix["policy"]["held"]["stderr_bytes"] = 3
        tighter = self.model()
        self.gap(tighter, "stderr_bytes")
        self.assertEqual(tighter["streams"]["stderr_bytes"]["kept"], 3)

    def test_incomplete_streams_and_unbounded_queues(self):
        end = receipt(self.matrix, self.name)
        for key in ("stdout_bytes", "stderr_bytes"):
            rest = tuple(k for k in end.complete_streams if k != key)
            result = self.model(final=replace(end, complete_streams=rest))
            self.unknown(result, key)
            self.assertIsNone(result["streams"][key]["produced"])
            self.unknown(self.model(final=replace(end, bounded_queues=rest)), key)

    def test_transient_peaks_extra_helper_and_outside_cache(self):
        for key in ("memory_bytes", "processes", "scratch_bytes"):
            end = receipt(self.matrix, self.name)
            peaks = tuple(k for k in end.retained_peaks if k != key)
            self.unknown(self.model(final=replace(end, retained_peaks=peaks)), key)
            spike = replace(ONE, **{key: check.CEILING[key] + 1})
            result = self.model(first=spike)
            self.gap(result, key)
            self.assertEqual(result["steps"], 1)
            self.assertGreater(result["usage"][key], getattr(RETIRE, key))
        self.unknown(self.model(extra_member=True), "processes")
        self.unknown(self.model(external_cache=True), "scratch_bytes")

    def test_cut_points_never_infer_non_launch_or_retry(self):
        for loss, steps, charged in (("before-receipt", 0, 6000), ("between", 1, 76000),
                                     ("during-second", 2, 106000)):
            result = self.model(loss=loss, final=None)
            self.unknown(result, "teardown")
            self.assertEqual(result["command"], "unknown")
            self.assertEqual(result["dispatch"], "possible" if not steps else "observed")
            self.assertEqual((result["steps"], result["usage"]["cpu_us"]), (steps, charged))

    def test_owner_lost_during_second_requires_independent_retirement(self):
        complete = self.model(loss="during-second")
        self.assertEqual(complete["result"], "HOLD")
        self.assertEqual(complete["command"], "unknown")
        self.assertEqual(complete["cleanup"], "Confirmed")
        self.assertEqual(complete["usage"], TOTAL)
        survivor = replace(receipt(self.matrix, self.name), empty=False)
        incomplete = self.model(loss="during-second", final=survivor)
        self.assertEqual(incomplete["stop_request_ms"], 200)
        self.unknown(incomplete, "teardown")

    def test_command_is_independent_of_cleanup(self):
        end = receipt(self.matrix, self.name)
        for fact in ("reaped", "empty", "mounts_released", "storage_clear"):
            result = self.model(final=replace(end, **{fact: False}))
            self.assertEqual(result["command"], "exit 0")
            self.assertEqual(result["stop_request_ms"], 200)
            self.unknown(result, "teardown")
        result = self.model(exit_code=7)
        self.assertEqual((result["command"], result["cleanup"]), ("exit 7", "Confirmed"))
        self.assertEqual(result["result"], "HOLD")
        self.assertEqual([g[1] for g in result["gaps"]], ["command"])

    def test_missing_evidence_requests_the_corresponding_check(self):
        end = receipt(self.matrix, self.name)
        for change, control, expected in (
            ({"guest": None}, "teardown", "guest"),
            ({"subject": end.subject | {"attempt": "old"}}, "teardown", "attempt"),
            ({"usage": end.usage | {"cpu_us": None}}, "cpu_ms", "final cpu_us"),
            ({"reaped": False}, "teardown", "wait"),
            ({"empty": False}, "teardown", "member"),
            ({"storage_clear": False}, "teardown", "storage"),
            ({"mounts_released": False}, "teardown", "mount"),
            ({"bounded_queues": ()}, "stdout_bytes", "queue"),
            ({"complete_streams": ()}, "stderr_bytes", "writer"),
        ):
            with self.subTest(check=expected):
                result = self.model(final=replace(end, **change))
                self.unknown(result, control)
                follow = [g[3].lower() for g in result["gaps"] if g[1] == control]
                self.assertTrue(any(expected in step for step in follow), follow)

    def test_final_usage_and_identity_must_match(self):
        end = receipt(self.matrix, self.name)
        for key in TOTAL:
            for bad in (None, False, TOTAL[key] - 1):
                usage = TOTAL | {key: bad}
                self.unknown(self.model(final=replace(end, usage=usage)),
                             "cpu_ms" if key == "cpu_us" else key)
        for key in end.subject:
            wrong = replace(end, subject=end.subject | {key: "stale"})
            self.unknown(self.model(final=wrong), "teardown")
        self.unknown(self.model(final=replace(end, witness="owner")), "teardown")
        self.unknown(self.model(final=replace(end, guest=None)), "teardown")
        self.unknown(self.model(final=replace(end, guest=end.guest | {"boot": "G/0"})), "teardown")
        with self.assertRaisesRegex(ValueError, "simulation only"):
            self.model(final=replace(end, kind="host"))


if __name__ == "__main__":
    unittest.main()
