"""Exercise the documented Bash blocks with a private local guest. No VM or Go."""

import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import unittest


HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
PRODUCER = ("experiment::process::isolated::tests::exchange::recovery::probe::go::"
            "tests::backup::offline_recovery_recordings")


def block(needle, guide="go-fixture.md"):
    blocks = re.findall(r"\x60{3}bash\n(.*?)\x60{3}", (HERE / guide).read_text(), re.S)
    [script] = [text for text in blocks if needle in text]
    return script


CAPTURE = block("delegated observe 2>&1")
OUTPUT_CAPTURE = block("delegated observe-output 2>&1", "stdout.md")
BACKUP = block("go_recovery.py backup")
REMINDER = "HOLD · preserve this reservation and its evidence · no retry\n".encode()

# Use the actual wrapper and its pipeline, with only a fixed stand-in
# executable in a private working directory. Even the action is read-only.
OBSERVER = r"""
delegated() {
    test "$1" = "$EXPECTED" || return 99
    echo observation >> "$TRACE"
    printf '%s' "$PREAMBLE"
    (cd "$STUB" && "$WRAPPER" inspect "$SIMULATED")
}
"""

IMAGE = r"""#!/bin/bash
set -euo pipefail
test "$ST_GO_ACTION" = inspect
status=$(cat "$ST_GO_PATH.exit")
echo 'running 1 test'
cat "$ST_GO_PATH"
if (( status != 0 )); then
    echo 'HOLD · preserve this reservation and its evidence · no retry'
    echo 'test result: FAILED. 0 passed; 1 failed'
else
    echo 'test result: ok. 1 passed; 0 failed'
fi
exit "$status"
"""

# Only Lima is replaced during backup. Execute the guest's manifest and the
# real Rust readers on the original and copied bytes.
LIMA = r"""#!/bin/bash
set -euo pipefail
test -s "$mac/observation/trusted"
echo "$1" >> "$TRACE"
case "$1" in
    shell)
        test "$2" = "--workdir=$LAB/source"
        test "$3" = st-owner-arm64
        test "$4 $5 $6 $7" = 'python3 -IB examples/isolated-runner/go_recovery.py manifest'
        shift 3
        exec "$@" ;;
    copy)
        source_file=${2#st-owner-arm64:}
        [[ "$source_file" == "$LAB/"* && "$3" == "$mac/backup-"* ]]
        cp "$source_file" "$3"
        if [[ "$3" == */go-fixture.json ]]; then
            case "$FAULT" in
                changed) printf x >> "$3" ;;
                interrupted) exit 23 ;;
            esac
        fi ;;
    *) exit 98 ;;
esac
"""

# Log the test image's actual action at exec, forwarding every argument.
TRACE_ENV = r"""#!/bin/bash
for arg in "$@"; do
    case "$arg" in ST_GO_ACTION=*) echo "$$ $arg" >> "$TRACE" ;; esac
done
exec /usr/bin/env "$@"
"""


def snapshot(home):
    return {p: p.read_bytes() for p in home.rglob("*") if p.is_file()
            and not p.parent.name.startswith("reads-")}


class Recovery(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        temp = tempfile.TemporaryDirectory()
        cls.addClassCleanup(temp.cleanup)
        cls.root = Path(temp.name).resolve()
        cls.fixtures = cls.root / "fixtures"
        (cls.root / "target").mkdir()
        for name, script in (("limactl", LIMA), ("env", TRACE_ENV), ("target/go-fixture-observer", IMAGE)):
            path = cls.root / name
            path.write_text(script)
            path.chmod(0o700)
        produced = subprocess.run(
            ["cargo", "test", "--offline", "--locked", "--lib", PRODUCER, "--", "--exact", "--ignored"],
            cwd=ROOT, env=dict(os.environ, ST_GO_REHEARSAL=str(cls.fixtures)),
            capture_output=True, check=True,
        )
        if b"1 passed" not in produced.stdout:
            raise RuntimeError("missing simulated fixture producer")

    def prepare(self, case="exit-unknown"):
        work = Path(tempfile.mkdtemp(dir=self.root))
        self.home = shutil.copytree(self.fixtures / case, work / "guest")
        self.lab = self.home / "lab"
        self.mac = work / "mac"
        self.mac.mkdir(mode=0o700)
        self.capture = self.mac / "observation"
        self.trace = work / "trace"
        self.console = self.home / "simulated-console"
        (self.mac / "lab").write_text(f"{self.lab}\n")
        for name in ("candidate.json", "selection.json"):
            shutil.copyfile(self.lab / name, self.mac / name)
        self.env = dict(os.environ, mac=str(self.mac), LAB=str(self.lab), TRACE=str(self.trace),
                        STUB=str(self.root), WRAPPER=str(HERE / "go-fixture.sh"),
                        FAULT="", PATH=f"{self.root}:{os.environ['PATH']}", CARGO_NET_OFFLINE="true")
        self.assertEqual(shutil.which("limactl", path=self.env["PATH"]), str(self.root / "limactl"))

    def bash(self, script, ok=True, **extra):
        result = subprocess.run(["bash", "-c", script], cwd=ROOT, capture_output=True,
                                env=self.env | extra, text=True)
        self.assertEqual(result.returncode == 0, ok, result.stdout + result.stderr)
        return result.stdout + result.stderr

    def record(self, status=17, ok=True, script=CAPTURE):
        selection = (self.mac / "selection.json").read_bytes()
        approval = hashlib.sha256(selection).hexdigest()
        policy = json.loads(selection)["policy_sha256"]
        self.preamble = f"cpu memory pids\nRead-only preflight · 0 workload starts · policy SHA-256 {policy}\n"
        self.console.with_suffix(".exit").write_text(f"{status}\n")
        expected_action = "observe-output" if script == OUTPUT_CAPTURE else "observe"
        self.bash(OBSERVER + script, ok, SIMULATED=str(self.console), APPROVAL=approval,
                  PREAMBLE=self.preamble, EXPECTED=expected_action)
        expected = self.preamble.encode() + self.console.read_bytes() + (REMINDER if status else b"")
        self.assertEqual((self.capture / "console").read_bytes(), expected)
        self.observed = self.trace.read_text()
        self.assertRegex(self.observed, r"^observation\n[0-9]+ ST_GO_ACTION=inspect\n$")
        return (self.capture / "status").read_text()

    def recover(self, ok=True, cleanup="unconfirmed", fault=""):
        before = snapshot(self.home)
        original = (self.capture / "console").read_bytes()
        out = self.bash(BACKUP, ok, cleanup=cleanup, FAULT=fault)
        self.assertEqual(snapshot(self.home), before)
        self.assertEqual((self.capture / "console").read_bytes(), original)
        self.assertTrue(self.trace.read_text().startswith(self.observed))
        trace = self.trace.read_text().removeprefix(self.observed).splitlines()
        self.assertNotIn("observation", trace)
        actions = [line.split(" ") for line in trace if "ST_GO_ACTION=" in line]
        self.assertTrue(all(a in ("ST_GO_ACTION=replay", "ST_GO_ACTION=verify-copy") for _, a in actions))
        verified = list(self.mac.glob("backup-*/VERIFIED"))
        self.assertNotIn("DEMONSTRATED", out)
        if ok:
            self.assertEqual([a for _, a in actions], ["ST_GO_ACTION=" + action for action in
                             ("replay", "replay", "verify-copy", "replay")])
            self.assertEqual(len({pid for pid, _ in actions}), 4)
            [marker] = verified
            self.assertIn("Backup verified", out)
            self.assertIn(marker.read_text(), out)
            copy = marker.parent
            self.assertEqual((copy / "mac-read").read_bytes(), (copy / "read-1").read_bytes())
            self.assertEqual((copy / "mac-read").read_bytes(), (copy / "read-2").read_bytes())
            self.assertEqual((copy / "mac-read").read_bytes(), self.console.read_bytes().split(b"go-fixture.json")[0])
            manifest = json.loads((copy / "manifest.json").read_bytes())
            for name, sha in manifest["sha256"].items():
                self.assertEqual(hashlib.sha256((copy / name).read_bytes()).hexdigest(), sha)
        else:
            self.assertFalse(verified)
            self.assertIn("HOLD", out)
            self.assertNotRegex(out, "Backup verified|Experiment ·|Checker ·")
        return out

    def test_nonzero_exit_preserves_two_matches_without_guard_success(self):
        self.prepare()
        self.assertEqual(self.record(), "17 0\n")
        out = self.recover(cleanup="confirmed")
        self.assertIn("Observer exit 17 · console capture exit 0", out)
        self.assertIn("console agrees True", out)
        self.assertIn("Experiment · HOLD · simulated", out)
        self.assertIn("PASSED THE LISTED CONTROLS · 2/2", out)
        self.assertIn("Guard exit unconfirmed", out)
        self.assertIn('"protocol_complete": false', out)
        self.assertIn("Guard cleanup recorded · journal cleanup recorded", out)

    def test_empty_selection_cannot_succeed_on_a_zero_exit(self):
        self.prepare()
        self.console.write_bytes(b"")
        self.assertEqual(self.record(0, ok=False), "1 0\n")
        self.assertFalse((self.capture / "trusted").exists())

    def test_interrupted_build_and_wrong_answer_are_replayable_holds(self):
        for case, detail in (("interrupted", "no complete bundle"), ("wrong", "FAILED A CONTROL · 1/2")):
            with self.subTest(case):
                self.prepare(case)
                self.record()
                out = self.recover()
                self.assertIn("Experiment · HOLD · simulated", out)
                self.assertIn("independent cleanup unconfirmed", out)
                self.assertIn(detail, out)

    def test_complete_double_and_independent_cleanup_gate(self):
        for cleanup, outcome in (("confirmed", "SIMULATED · scripted readings"),
                                 ("unconfirmed", "HOLD · simulated")):
            with self.subTest(cleanup):
                self.prepare("complete")
                self.assertEqual(self.record(0), "0 0\n")
                self.assertIn(f"Experiment · {outcome}", self.recover(cleanup=cleanup))
                summary = self.console.read_text()
                self.assertIn("4/4 confirmed exec · 3/3 receipts", summary)
                self.assertIn("One artifact", summary)
                self.assertIn("2/2", summary)

    def test_stdout_experiment_and_checker_reopen_separately(self):
        self.prepare("stdout")
        self.assertEqual(self.record(0, script=OUTPUT_CAPTURE), "0 0\n")
        out = self.recover(cleanup="confirmed")
        self.assertIn("Experiment · SIMULATED · scripted readings", out)
        self.assertIn("Checker INCOMPLETE · 1 matched · 1 incomplete", out)
        [backup] = self.mac.glob("backup-*")
        expected = (backup / "mac-read").read_bytes()
        self.assertIn(b"output_limit", expected)
        self.assertIn(b"4 simulated starts", expected)

        # The copied report, plan, guard and SQLite bytes must stand alone.
        shutil.rmtree(self.home)
        trusted = (self.capture / "trusted").read_text().strip()
        for action, path in (("replay", backup / "result/go-fixture.json"),
                             ("verify-copy", backup / "result")):
            result = subprocess.run([HERE / "go-fixture.sh", action, path, trusted],
                                    env=self.env, cwd=ROOT, capture_output=True, check=True)
            self.assertEqual(result.stdout, expected)
        self.assertEqual(self.trace.read_text().count("observation"), 1)

    def test_stdout_missing_eof_and_an_interrupted_transfer_stay_on_hold(self):
        self.prepare("stdout-hold")
        self.record(script=OUTPUT_CAPTURE)
        out = self.recover()
        self.assertIn("Experiment · HOLD · simulated", out)
        self.assertIn("Checker no complete bundle", out)
        [read] = self.mac.glob("backup-*/mac-read")
        self.assertIn("n-is-2 · 1 Started · no receipt · charge possible", read.read_text())
        self.assertIn("unconfirmed EOF · wait exit 0", read.read_text())
        saved = json.loads((read.parent / "result/go-fixture.json").read_bytes())
        first, last = saved["guard"]["rows"][1:]
        step = last["steps"][0]
        self.assertEqual(len(step["stdout"]), 4096)
        self.assertEqual(step["stdout"], first["steps"][0]["stdout"])
        self.assertEqual(bytes(step["stderr"]), b"scratch held 0 bytes")
        self.assertEqual((step["stdout_discarded"], step["stderr_discarded"]), (1, 0))
        self.assertTrue(step["truncated"])
        self.assertIsNone(step.get("capture"))
        self.assertIsNone(last["receipt"])
        self.assertIsNone(saved["guard"]["disposal"])
        self.assertEqual(len(saved["cold"][0]["receipts"]), 2)
        self.prepare("stdout")
        self.record(0, script=OUTPUT_CAPTURE)
        self.recover(ok=False, fault="interrupted")
        self.assertTrue(list(self.mac.glob("backup-*/result/go-fixture.json")))

    def test_complete_bytes_cannot_clear_remaining_files_status_or_console_disagreement(self):
        for issue in ("files", "status", "console"):
            with self.subTest(issue):
                self.prepare("complete")
                self.record(17 if issue == "status" else 0)
                if issue == "files":
                    (self.lab / "result/unfinished").mkdir()
                    (self.lab / "result/unfinished/private").write_bytes(b"retain")
                if issue == "console":
                    console = self.capture / "console"
                    console.write_bytes(console.read_bytes().replace(b"2/2", b"1/2"))
                out = self.recover(cleanup="confirmed")
                self.assertIn("Experiment · HOLD · simulated", out)
                self.assertIn("Guard exit confirmed", out)
                self.assertIn(f"unresolved files {issue == 'files'}", out)
                self.assertIn(f"console agrees {issue != 'console'}", out)

    def test_closed_shell_after_status_can_still_pin_the_original(self):
        self.prepare()
        self.record(script=CAPTURE.split("python3 -IB")[0])
        self.assertFalse((self.capture / "trusted").exists())
        self.recover()

    def test_console_requires_one_complete_uncontested_summary(self):
        conflicts = [
            "HOLD\n",
            "Checker failed\n",
            "Cleanup recorded · guard exit unconfirmed · preserve the directory · no retry\n",
            "Observer saw exit 1 · protocol incomplete\n",
            "build · 0 Started · no receipt · charge possible\n",
            "n-is-1 · 0 Started · unstarted\n",
        ]
        cases = [("NOT ", "")] + [(line, "") for line in conflicts] + [("", line) for line in conflicts]
        for prefix, suffix in cases:
            with self.subTest(prefix=prefix, suffix=suffix):
                self.prepare("complete")
                self.record(0)
                console = self.capture / "console"
                console.write_bytes((self.preamble + prefix).encode() + self.console.read_bytes() + suffix.encode())
                out = self.recover(cleanup="confirmed")
                self.assertIn("console agrees False", out)
                self.assertIn("Experiment · HOLD · simulated", out)

    def test_absent_malformed_duplicate_or_conflicting_digest_prevents_transfer(self):
        for change in ("missing", "short", "repeated", "conflict", "extra"):
            with self.subTest(change):
                self.prepare()
                prefix, line = self.console.read_bytes().rsplit(b"go-fixture.json", 1)
                pin = b"go-fixture.json" + line
                other = pin[:-65] + b"0" * 64 + b"\n"
                self.console.write_bytes(prefix + {
                    "missing": b"", "short": pin[:-2] + b"\n", "repeated": pin * 2,
                    "conflict": pin + other, "extra": pin[:-1] + b" extra\n",
                }[change])
                self.record(ok=False)
                self.recover(ok=False)
                self.assertFalse((self.capture / "trusted").exists())
                self.assertEqual(self.trace.read_text(), self.observed)

    def test_failed_capture_or_changed_pin_never_contacts_guest(self):
        for name, value in (("status", "17 1\n"), ("trusted", "0" * 64 + "\n")):
            with self.subTest(name):
                self.prepare()
                self.record()
                (self.capture / name).write_text(value)
                self.recover(ok=False)
                self.assertEqual(self.trace.read_text(), self.observed)

    def test_changed_or_interrupted_transfer_preserves_partial_files(self):
        for fault in ("changed", "interrupted"):
            with self.subTest(fault):
                self.prepare()
                self.record()
                self.recover(ok=False, fault=fault)
                self.assertTrue(list(self.mac.glob("backup-*/result/go-fixture.json")))

    def test_missing_report_or_spent_marker_mismatch_stops_before_copy(self):
        for issue in ("report", "marker"):
            with self.subTest(issue):
                self.prepare()
                self.record()
                if issue == "report":
                    (self.lab / "result/go-fixture.json").rename(self.lab / "result/partial")
                else:
                    next(self.home.glob(".st-go-spent-*")).write_bytes(b"other")
                self.recover(ok=False)
                self.assertNotIn("copy", self.trace.read_text())

    def test_a_consistent_manifest_cannot_replace_observation_evidence(self):
        for name in ("plan.json", "go-guard.json", "rehearsal.sqlite3", "guard-admitted"):
            with self.subTest(name):
                self.prepare()
                self.record()
                file = self.lab / "result" / name
                if name == "rehearsal.sqlite3":
                    shutil.copyfile(self.fixtures / "wrong/lab/result" / name, file)
                else:
                    file.write_bytes(file.read_bytes() + b" ")
                self.recover(ok=False)


if __name__ == "__main__":
    os.umask(0o077)
    unittest.main(verbosity=2)
