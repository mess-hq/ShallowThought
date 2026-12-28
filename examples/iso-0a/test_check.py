"""Adverse controls on copies only. No probe execution or runtime dependencies."""

import json
import tempfile
import unittest
from copy import deepcopy
from pathlib import Path

import check


HERE = Path(__file__).resolve().parent


class Snapshot(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name) / "copy"
        # Use only the verified evidence list. Leave unrelated local files alone.
        record = check.read(HERE / "evidence/record.json", check.RECORD_SHA256)
        for name in [*json.loads(record)["inputs_sha256"], "evidence/record.json",
                     "fixtures/asymmetric.json", "matrix.json"]:
            target = self.root / name
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_bytes(check.read(HERE / name))
        self.path = self.root / "matrix.json"
        self.matrix = json.loads(self.path.read_text(encoding="utf-8"))

    def reject(self, matrix):
        self.path.write_text(json.dumps(matrix), encoding="utf-8")
        with self.assertRaises(ValueError):
            check.replay(self.root)

    def test_copy_and_order(self):
        rows = check.replay(self.root)
        self.assertEqual(len(rows), 5)
        self.assertEqual(sum(r["starts"] for r in rows.values()), 0)
        for case, row in rows.items():
            self.assertEqual(row["lifecycle"]["decision"], "HOLD")
            decision = "HOLD" if case.endswith("-mac") else "BLOCKED"
            self.assertEqual(row["resources"]["decision"], decision)
        self.matrix["cases"] = dict(reversed(list(rows.items())))
        self.path.write_text(json.dumps(self.matrix), encoding="utf-8")
        self.assertEqual(check.replay(self.root), rows)

    def test_configuration_set(self):
        for key in check.CASES:
            changed = deepcopy(self.matrix)
            del changed["cases"][key]
            self.reject(changed)
        self.matrix["cases"]["unreviewed"] = {}
        self.reject(self.matrix)

    def test_asset_accounting(self):
        rows = check.replay(self.root)
        expected = {
            "msb-mac": 36_475_359 + 4_190_221,
            "msb-linux": 35_782_138 + 3_852_589,
            "tokimo-mac": 17_400_486 + 627_524_416,
            "tokimo-ch": 17_073_662 + 652_395_335 + 4_989_648 + 1_060_535,
            "tokimo-bwrap": 17_073_662 + 652_395_335 + 886_336 + 129_472,
        }
        self.assertEqual({k: r["selected_asset_bytes"] for k, r in rows.items()}, expected)
        self.matrix["cases"]["tokimo-bwrap"]["selected_asset_bytes"] -= 886_336
        self.reject(self.matrix)

    def test_schema_and_attribution(self):
        for key, value in [("schema", 1), ("base", "main"), ("controls", {}),
                           ("trial_approved", True), ("cases", [])]:
            self.reject({**self.matrix, key: value})

    def test_no_duplicate_or_nonfinite_claims(self):
        original = self.path.read_text(encoding="utf-8")
        for raw in ('{"schema": "simulated", ' + original[1:],
                    original.replace('"starts": 0', '"starts": NaN'),
                    original.replace('"starts": 0', '"starts": 0, "starts": 0')):
            self.path.write_text(raw, encoding="utf-8")
            with self.assertRaises(ValueError):
                check.replay(self.root)

    def test_contradictory_decisions_and_missing_gaps(self):
        for key, row in self.matrix["cases"].items():
            for track in ("lifecycle", "resources"):
                old = row[track]
                for field, value in [("decision", "READY FOR TRIAL"), ("decision", "GO"),
                                     ("first_gap", None), ("reason", ""), ("next", "")]:
                    with self.subTest(case=key, track=track, field=field):
                        row[track] = {**old, field: value}
                        self.reject(self.matrix)
                row[track] = old

    def test_no_substitution_or_promotion(self):
        for field, value in [
            ("revision", "cd088a1"), ("host", "macos/arm64"), ("target", "linux/arm64"),
            ("image", "latest"), ("releases", []), ("request", "auto"),
            ("request", "force bwrap"), ("request", "remote"), ("expected_backend", "bwrap"),
            ("active_backend", "bwrap"), ("active_backend", "ch"), ("network", "AllowAll"),
            ("basis", ["measured"]), ("measurement", {"wall_ms": 1}),
            ("unavailable", ""), ("starts", False), ("starts", 0.0), ("starts", 1),
            ("starts", None), ("cleanup", "confirmed"), ("delivery", "unknown"),
        ]:
            with self.subTest(field=field, value=value):
                changed = deepcopy(self.matrix)
                changed["cases"]["tokimo-ch"][field] = value
                self.reject(changed)

    def test_evidence_and_handoffs_bound(self):
        index = self.root / "evidence/record.json"
        files = json.loads(index.read_bytes())["inputs_sha256"]
        for name in [*files, "evidence/record.json"]:
            with self.subTest(name=name):
                path = self.root / name
                original = path.read_bytes()
                path.unlink()
                with self.assertRaises(ValueError):
                    check.replay(self.root)
                path.write_bytes(original + b" ")
                with self.assertRaises(ValueError):
                    check.replay(self.root)
                path.write_bytes(original)

    def test_fixture_is_never_observation(self):
        fixture = self.root / "fixtures/asymmetric.json"
        fake = json.loads(fixture.read_bytes())
        fake["kind"] = "measurement"
        (self.root / "evidence/record.json").write_text(json.dumps(fake), encoding="utf-8")
        with self.assertRaises(ValueError):
            check.replay(self.root)

    def test_input_boundaries(self):
        self.path.write_bytes(b" " * (128 * 1024 + 1))
        with self.assertRaisesRegex(ValueError, "oversized"):
            check.replay(self.root)
        self.path.unlink()
        self.path.symlink_to(HERE / "matrix.json")
        with self.assertRaisesRegex(ValueError, "regular file"):
            check.replay(self.root)


class Handoffs(unittest.TestCase):
    def test_literal_guest_argv(self):
        # Read the published arguments as data. No shell, runtime or workload.
        def example(stem):
            doc = (HERE / f"{stem}.md").read_text(encoding="utf-8")
            self.assertEqual(doc.count("```json\n"), 1, stem)
            return json.loads(doc.split("```json\n")[1].split("```")[0])

        cli = example("microsandbox")
        guest = example("tokimo")
        self.assertEqual(cli[:3], ["<MSB_PATH>", "--local", "run"])
        self.assertEqual(cli[cli.index("--pull") + 1], "never")
        network = [arg for arg in cli if arg.startswith(("--net", "--no-net"))]
        self.assertEqual(network, ["--no-net"])
        self.assertEqual(cli[cli.index("--entrypoint") + 1], "/bin/sh")
        marker = r'printf "iso-a\n" && printf "trace\n" >&2 && exit 7'
        self.assertEqual(guest, ["/bin/sh", "-c", marker])
        self.assertEqual(cli[cli.index("--"):], ["--", "-c", guest[-1]])

        bodies = example("iso-0b") | example("iso-0c")
        expected = {
            "B1": r"cat /input/seed && sleep 30 && printf 'B-done\n'",
            "A1": r"cat /input/seed && printf 'step-1\n' && sleep 30",
            "A2": r"cat /input/seed /input/progress && printf 'step-2\n'",
            "phase": ("/bin/sh -c 'cat /input/seed' && "
                      r"""/bin/sh -c 'cat /input/seed && printf "done\n" >&2'"""),
        }
        self.assertEqual(bodies.keys(), expected.keys())
        for key, body in bodies.items():
            cli[-1] = guest[-1] = body
            self.assertEqual(cli[cli.index("--"):], ["--", "-c", expected[key]])
            self.assertEqual(guest, ["/bin/sh", "-c", expected[key]])


class Rules(unittest.TestCase):
    def setUp(self):
        record = json.loads((HERE / "evidence/record.json").read_bytes())
        self.run = record["run"]
        self.gates = record["gates"]

    def test_independent_follow_ups_simulated_only(self):
        fixture = json.loads((HERE / "fixtures/asymmetric.json").read_bytes())
        self.assertEqual(fixture["kind"], "simulation")
        for key in fixture["assume_met"]:
            self.gates[key]["state"] = "met"
        for track in ("lifecycle", "resources"):
            status, _ = check.decision(fixture["case"], track, self.gates, self.run)
            self.assertEqual(status, fixture[track])
        self.assertEqual(fixture["resources"], "READY FOR TRIAL")
        self.assertEqual(fixture["lifecycle"], "HOLD")

    def test_each_prerequisite_can_stop_its_own_track(self):
        for case in check.CASES:
            common = [case, "common"]
            if not case.endswith("-mac"):
                common.append("linux-host")
            identity = "cli-identity" if case.startswith("msb-") else "handle-identity"
            gates_by_track = {
                "lifecycle": [*common, identity, "private-recovery"],
                "resources": [*common, "phase-accounting"],
            }
            if case.endswith("-mac"):
                gates_by_track["resources"].append("mac-phase")
            for track, required in gates_by_track.items():
                # Synthetic inputs. An unrelated hold cannot veto this track.
                gates = {key: {"state": "met" if key in required else "unresolved"}
                         for key in self.gates}
                self.assertEqual(check.decision(case, track, gates, self.run),
                                 ("READY FOR TRIAL", None))
                for key in required:
                    for state, status in [("missing", "BLOCKED"), ("unresolved", "HOLD")]:
                        with self.subTest(case=case, track=track, key=key, state=state):
                            changed = gates | {key: {"state": state}}
                            self.assertEqual(check.decision(case, track, changed, self.run),
                                             (status, key))

    def test_unsettled_effect_overrides_every_gate(self):
        for gate in self.gates.values():
            gate["state"] = "met"
        for case in check.CASES:
            for track in ("resources", "lifecycle"):
                clean = check.decision(case, track, self.gates, self.run)
                self.assertEqual(clean, ("READY FOR TRIAL", None))
                for partial in ({"starts": None}, {"starts": 1, "cleanup": "unknown"},
                                {"cleanup": "unknown"}, {"delivery": "unknown"}):
                    result = check.decision(case, track, self.gates, self.run | partial)
                    self.assertEqual(result, ("HOLD", "reconcile"))


if __name__ == "__main__":
    unittest.main()
