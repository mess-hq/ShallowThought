"""Release-binary handoff and independent numeric controls. No Sweep or Go."""

import json
import os
import re
import sqlite3
import subprocess
import sys
import tempfile
import unittest
from contextlib import closing
from pathlib import Path
from types import SimpleNamespace

from assignment import mapping
from poll import ROOT, SOURCE
from poll_verify import expected, read_event, recompute
from qualification import cancel_preview, seed
from review import canonical
from terminal import Lab, Window, sha

BINARY = Path(sys.argv.pop(1)).resolve(strict=True)


class Poll(unittest.TestCase):
    def test_published_controls_are_independent_and_fit(self):
        raw = (ROOT / "withheld/cases.json").read_text()
        cases = json.loads(raw)["cases"]
        pins = mapping(raw)
        self.assertEqual(len(set(pair[0] for pair in pins.values())), 17)
        for case in cases:
            with self.subTest(case=case["id"]):
                record = case["input"]
                self.assertEqual(sha(canonical(record)), pins[case["id"]][0])
                self.assertLessEqual(len(canonical(record)), 4096)
                self.assertEqual(case["expected"], expected(record))
                out = canonical(dict(version=1, checks=case["expected"])) + b"\n"
                self.assertLessEqual(len(out), 1158)

    def test_independent_cold_read_of_a_synthetic_owner_record(self):
        with tempfile.TemporaryDirectory() as tmp:
            home = Path(tmp).resolve()
            db = home / "drafts.sqlite3"
            fixture = ("experiment::planning::review::evaluator::tests::qualification::"
                       "released::supervision::poll::export_simulated_pair_journal")
            made = subprocess.run(
                ["cargo", "test", "--offline", "--locked", "--lib", fixture,
                 "--", "--exact", "--ignored", "--nocapture"],
                cwd=ROOT.parents[2], env=dict(os.environ, ST_POLL_COLD_COPY=str(db)),
                text=True, stdout=subprocess.PIPE, check=True)
            [pin] = re.findall(r"^Synthetic paired evidence ([0-9a-f]{64})$", made.stdout, re.M)
            before = db.read_bytes()
            run = read_event(db, pin)
            decision = recompute(run)
            self.assertEqual(decision["mode"], "simulated")
            self.assertEqual((decision["scans"], decision["tool_starts"]), (52, 4))
            first, second = decision["blocks"]
            self.assertEqual((first["cap"], first["result"]), (10, "L"))
            self.assertEqual((second["cap"], second["result"]), (25, "P"))
            self.assertEqual(second["medians"], [["20000", "21/20"]] * 3)
            self.assertEqual(second["survivors"], ["short"])
            with self.assertRaises(ValueError):
                read_event(db, "0" * 64)
            for change in ("measurement", "disposal", "trailing", "order"):
                bad = read_event(db, pin)
                if change == "measurement":
                    scan = bad["attempts"][2]["receipt"]["outcome"]["scan"]
                    scan["measurement"]["usage"]["user_us"] += 1
                elif change == "disposal":
                    bad["disposal"]["confirmed"]["disposed"] = False
                elif change == "trailing":
                    bad["attempts"] = bad["attempts"][:28]
                else:
                    bad["attempts"][:2] = bad["attempts"][:2][::-1]
                with self.assertRaises(ValueError, msg=change):
                    recompute(bad)

            # A test-only owner can synthesize a complete chain. The release
            # must still refuse it as an isolated qualification or decision.
            proposal = run["grant"]["terms"]["tested"]["basis"]["source"]["proposal"]
            empty = home / "empty"
            empty.mkdir(mode=0o700)
            client = SimpleNamespace(binary=BINARY, env={"PATH": "", "HOME": str(empty),
                                                         "THO_HOME": str(home)})
            window = Window(client, empty, ("--review", proposal))
            try:
                refused = window.enter("experiment verify " + pin)
                self.assertIn("Cannot verify", refused)
                self.assertNotIn("independently confirm", refused)
            finally:
                window.close()
            self.assertEqual(db.read_bytes(), before)
            self.assertFalse(any(empty.iterdir()))

    def test_exact_submission_assignment_and_blocked_preview(self):
        lab = Lab(BINARY)
        self.addCleanup(lab.close)
        with tempfile.TemporaryDirectory() as tmp:
            home = Path(tmp).resolve()
            proposal = seed(lab, home, version=2)
            screen = cancel_preview(BINARY, home, proposal, eligible=False, version=2)
            self.assertIn("Sweep #92 shorter polls", screen)
            self.assertIn("1,158 B required", screen)
            self.assertIn("0 project operations", screen)
            database = home / "drafts.sqlite3"
            before = database.read_bytes()
            with closing(sqlite3.connect(database.as_uri() + "?mode=ro", uri=True)) as db:
                [(identity, body)] = db.execute("SELECT id,body FROM evaluator_assignments")
                self.assertEqual(identity, "assignment-" + sha(body))
                assigned = json.loads(body)
                self.assertEqual(assigned["target"]["draft"]["source_sha256"], SOURCE)
                self.assertEqual(assigned["checks"]["catalog_version"], 2)
                self.assertEqual(len(assigned["checks"]["cases"]), 17)
                tables = {r[0] for r in db.execute("SELECT name FROM sqlite_schema")}
                self.assertFalse({"experiment_events", "experiment_head"} & tables)
            self.assertEqual(database.read_bytes(), before)
            with self.assertRaises(FileExistsError):
                seed(lab, home, version=2)
            self.assertEqual(database.read_bytes(), before)

        # The withheld inputs stay out of both the distribution and the prompt.
        release = BINARY.read_bytes()
        sent = (lab.login / "4.stdin").read_bytes()
        for case in json.loads((ROOT / "withheld/cases.json").read_text())["cases"]:
            for material in (release, sent):
                self.assertNotIn(canonical(case["input"]), material)
                self.assertNotIn(canonical(case["expected"]), material)
                self.assertNotIn(case["reason"].encode(), material)


if __name__ == "__main__":
    unittest.main(verbosity=2)
