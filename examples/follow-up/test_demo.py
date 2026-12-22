"""Exercise the driver's ownership boundary without Go or a running service."""

import io
import json
from pathlib import Path
import tempfile
import tomllib
import unittest
from unittest.mock import patch

import demo


class DriverTest(unittest.TestCase):
    def setUp(self):
        tmp = self.enterContext(tempfile.TemporaryDirectory())
        self.root = Path(tmp).resolve() / "owner"
        self.root.mkdir(mode=0o700)
        self.output = Path(tmp) / "output"
        self.output.mkdir()
        self.stderr = self.enterContext(patch("sys.stderr", new_callable=io.StringIO))
        self.enterContext(patch.object(tempfile, "mkdtemp", return_value=str(self.root)))
        self.enterContext(patch.object(demo, "tools", return_value="unused"))
        self.enterContext(patch.object(demo, "command", side_effect=self.command))
        self.receipt = dict(run_id="run-fixture", plan_id="approved", deadline_unix_ms=300000)
        self.stopped = False
        self.mode = "success"

    def command(self, binary, cwd, env, action, *args):
        self.assertEqual(env["HOME"], str(self.root))
        if action == "plan":
            campaign = tomllib.loads((cwd / "quoting.toml").read_text())
            return json.dumps(dict(
                plan_id="approved", effective=dict(investigation=campaign["investigation"]),
                timing="never",
                input_sha256=dict(candidate=demo.fixture.sha(demo.implementation("baseline"))),
            ))
        if action == "run":
            self.assertIn("--detach", args)
            (self.root / ".tho").mkdir()
            (self.root / ".bundle.tho").mkdir()
            (self.root / ".bundle.tho/run.sqlite3").write_bytes(b"outstanding intent")
            if self.mode == "lost":
                raise ValueError("receipt lost")
            if self.mode != "waiting":
                (self.root / "bundle").mkdir()
            (self.root / "tools").mkdir()
            (self.root / "tools/calls.jsonl").write_text("fixture log")
            return json.dumps(self.receipt)
        if action == "status":
            return json.dumps(dict(
                **self.receipt, state="finished", publication="published", result="passed",
                cleanup="unconfirmed" if self.mode == "unknown" else "confirmed",
                finding=dict(selection=None, survivors=["reference"]),
            ))
        self.assertEqual((action, *args), ("daemon", "stop"))
        if self.mode == "busy":
            raise ValueError("owner busy")
        self.stopped = True

    def assert_preserved(self, error):
        with self.assertRaises(error):
            demo.run_control("baseline", self.output)
        self.assertTrue((self.root / ".tho").is_dir())
        self.assertEqual((self.root / ".bundle.tho/run.sqlite3").read_bytes(), b"outstanding intent")
        self.assertIn(str(self.root), self.stderr.getvalue())
        self.assertIn("tho list", self.stderr.getvalue())
        self.assertFalse(self.stopped)
        self.assertTrue((self.output / "plan.json").exists())
        if self.mode != "lost":
            self.assertEqual(json.loads((self.output / "receipt.json").read_text()), self.receipt)

    def test_interrupt_after_detach(self):
        self.mode = "waiting"
        with patch.object(demo.time, "sleep", side_effect=KeyboardInterrupt):
            self.assert_preserved(KeyboardInterrupt)

    def test_lost_receipt(self):
        self.mode = "lost"
        self.assert_preserved(ValueError)

    def test_publication_timeout(self):
        self.mode = "waiting"
        with patch.object(demo.time, "monotonic", side_effect=[0, 316]):
            self.assert_preserved(ValueError)

    def test_unconfirmed_cleanup(self):
        self.mode = "unknown"
        self.assert_preserved(ValueError)

    def test_stop_refused(self):
        self.mode = "busy"
        self.assert_preserved(ValueError)

    def test_retire_only_after_stop_and_copy(self):
        with patch.object(demo, "check_calls"):
            demo.run_control("baseline", self.output)
        self.assertTrue(self.stopped)
        self.assertEqual((self.output / "run.jsonl").read_text(), "fixture log")
        self.assertTrue((self.output / "bundle").is_dir())
        self.assertFalse(self.root.exists())

    def test_failed_copy_preserves_original(self):
        with patch.object(demo, "check_calls"), patch.object(demo.shutil, "copytree", side_effect=OSError):
            with self.assertRaises(OSError):
                demo.run_control("baseline", self.output)
        self.assertTrue(self.stopped)
        self.assertTrue((self.root / "bundle").is_dir())


if __name__ == "__main__":
    unittest.main()
