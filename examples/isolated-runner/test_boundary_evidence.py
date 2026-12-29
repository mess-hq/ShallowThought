"""Offline custody tests with synthetic records. No guest or command runs."""

import copy
from pathlib import Path
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
import boundary_evidence as reader
from boundary_evidence import encode, pin, selection, sha, verify


def write(path, obj):
    path.write_bytes(encode(obj))


class Copies(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = base = Path(temp.name)
        self.revision = "1" * 40
        self.archive = "2" * 64
        key = "std/os.a"
        listing = f"{'3' * 64} {key}\n".encode()
        fingerprint = "go1.27.4-linux-arm64+sha256." + sha(listing)
        imports = sha(b"packagefile os=/std/os.a\n")
        candidate = dict(revision=self.revision, distribution_sha256=self.archive,
                         executable_sha256="4" * 64, toolchain=fingerprint, imports_sha256=imports)
        fixture = Path(reader.__file__).parent / "fixtures/qualification.go"
        self.plan = dict(candidate=candidate, starts=7, cumulative_cpu_ms=32,
                         tools={key: "3" * 64}, fixture_sha256=sha(fixture.read_bytes()))
        self.approval = sha(encode(self.plan))
        write(base / "candidate.json", self.plan)
        (base / "approval").write_text(self.approval + "\n")
        (base / "executable.sha256").write_text("4" * 64 + "\n")
        for path in ["setup-console", "inspected"]:
            (base / path).write_text("Selection SHA-256 " + self.approval + "\n")

        closed = dict(guard=41, exit=dict(Code=0))
        adopted = dict(guard=51, exit=dict(Code=0))
        self.witness = dict(active_pid=52, marker_sha256=sha(b"active\n"), owner_exit=dict(Signal=9),
                            adopted_guard=adopted)
        self.report = dict(plan=self.plan, approved=self.approval, preflight=dict(cpu=True),
                           witness=self.witness, closed=closed, outside=dict(nonce="a" * 32))
        for row in ("limited", "build", "view", "output", "loss"):
            self.report[row] = dict(phase=row)
        self.digest = sha(encode(self.report))
        self.console = "Pin before transfer · report SHA-256 " + self.digest + "\n"
        (base / "observe-console").write_text(self.console)
        (base / "observe-status").write_text("0\n")

    def transferred(self):
        root = self.root
        self.assertEqual(pin(root, save=True), self.digest)
        folder = root / "copy"
        folder.mkdir()
        report = self.report
        write(folder / "report.json", report)
        write(folder / "candidate.json", self.plan)
        write(folder / "spent.json", [self.approval, 100, 20])
        write(folder / "preflight.json", report["preflight"])
        write(folder / "witness.json", self.witness)
        write(folder / "owner-exit.json", self.witness["owner_exit"])
        write(folder / "cumulative-exit.json", report["closed"])
        write(folder / "adopted.json", [[51, dict(Code=0)]])
        for name, purpose, pid, phases in (
            ("cumulative", "Cumulative", 41, ["limited"]),
            ("four-checks", "Observation", 51, ["build", "view", "output", "loss"]),
        ):
            current = folder / name
            current.mkdir()
            write(current / "guard.json", pid)
            write(current / "disposed.json", name)
            write(current / "start.json", dict(candidate=self.plan["candidate"], claim=name,
                                              issued_ms=100, issued_tick=20, purpose=purpose))
            for i, phase in enumerate(phases, 1):
                write(current / f"phase-{i}.json", report[phase])
        write(folder / "received.json", dict(guard=51, **{k: report[k] for k in
                                                           ["build", "outside", "view", "output"]}))
        write(folder / "four-checks/descriptor.json", [190, sha(b"a" * 32)])
        write(folder / "four-checks/active.json", [52, sha(b"active\n")])
        for name in ["guest-1", "guest-2", "mac-read"]:
            (root / name).write_text("verified 4/4 · 0 new starts\nReport SHA-256 " + self.digest
                                     + "\nSelection SHA-256 " + self.approval + "\n")
        (root / "wrong-status").write_text("1\n")
        (root / "wrong-out").touch()
        (root / "wrong-err").write_text("HOLD · report digest or boundary evidence failed")

    def test_selection_matches_independent_pins(self):
        self.assertEqual(selection(self.root, self.revision, self.archive), self.approval)
        for revision, distribution in [(self.revision, "0" * 64), ("0" * 40, self.archive)]:
            with self.assertRaises(ValueError):
                selection(self.root, revision, distribution)
        (self.root / "executable.sha256").write_text("0" * 64)
        with self.assertRaises(ValueError):
            selection(self.root, self.revision, self.archive)

    def test_pin_cannot_be_minted_after_transfer_or_from_an_ambiguous_console(self):
        for status, console in [("1", self.console), ("0", self.console * 2), ("0", "")]:
            (self.root / "observe-console").write_text(console)
            (self.root / "observe-status").write_text(status + "\n")
            with self.assertRaises(ValueError):
                pin(self.root, save=True)
            self.assertFalse((self.root / "report.sha256").exists())
        (self.root / "observe-console").write_text(self.console)
        (self.root / "copy").mkdir()
        with self.assertRaises(ValueError):
            pin(self.root, save=True)

    def test_verify_is_read_only_and_every_copy_matters(self):
        self.transferred()
        files = {p: p.read_bytes() for p in self.root.rglob("*") if p.is_file()}
        for _ in range(2):
            self.assertEqual(verify(self.root), self.digest)
        for path, data in files.items():
            self.assertEqual(path.read_bytes(), data)
            if path.name in ("executable.sha256", "setup-console", "inspected"):
                continue
            with self.subTest(record=path.name):
                path.write_bytes(b"changed")
                with self.assertRaises(ValueError):
                    verify(self.root)
                path.write_bytes(data)

    def test_a_new_claim_does_not_replace_an_original_witness(self):
        self.transferred()
        wrong = copy.deepcopy(self.witness)
        wrong["owner_exit"] = dict(Code=0)
        write(self.root / "copy/witness.json", wrong)
        with self.assertRaises(ValueError):
            verify(self.root)
        (self.root / "observe-console").write_text(self.console.replace(self.digest, "9" * 64))
        with self.assertRaises(ValueError):
            pin(self.root, save=True)
        self.assertEqual((self.root / "report.sha256").read_text().strip(), self.digest)


if __name__ == "__main__":
    unittest.main()
