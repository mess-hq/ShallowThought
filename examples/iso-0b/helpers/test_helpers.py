"""Process ordering, settlement and copied-evidence regressions for ISO.0b.3."""

import fcntl
import json
import os
import shutil
import signal
import stat
import subprocess
import sys
import tempfile
import time
import unittest
from collections import Counter
from pathlib import Path
from unittest.mock import patch

import study
from observer import CEILING, SEED, Observer, read
from peers import A, B, H, line, receive
from replay import replay
from settlement import FILE, OWNER, TREE, assess, barrier, reservation, status

HERE = Path(__file__).resolve().parent
RELEASE = ["model", "released", A, "hold-A1", "Confirmed"]
OMIT = {
    "wait-" + H: ["wait", H, 0],
    "stdout-eof": ["eof", "stdout"],
    "stderr-eof": ["eof", "stderr"],
    "ownership": ["owned", A, TREE, 0],
    "mounts": ["model", "mounts", A, TREE, 0],
    "removed": ["model", "removed", A, TREE, 0],
    "usage": ["model", "usage", A, 9, 2**29, 6, "including-cleanup"],
}


def encode(rows):
    return b"".join(map(line, rows))


def decode(raw):
    return [json.loads(row) for row in raw.splitlines()]


def withhold(raw, fact):
    """Copy a real observation. Explicitly lose one fact and omit the actions it enabled."""
    rows = decode(raw)
    no_wait = fact == "wait-" + H
    no_removal = no_wait or fact in ("ownership", "mounts")
    copy = []
    for row in rows[:-2]:
        if row == OMIT[fact]:
            copy.append(["lost", fact, A])
        elif row == RELEASE or (row[0] in ("intent", "request") and row[1] == "release"):
            continue
        elif no_wait and (row in (OMIT["ownership"], OMIT["mounts"], OMIT["usage"])
                          or row[:2] == ["barrier", "inventory"]):
            continue
        elif no_removal and (row == OMIT["removed"]
                             or (row[0] in ("intent", "request") and row[1] == "remove")):
            continue
        else:
            copy.append(barrier(copy, row[1]) if row[0] == "barrier" else row)
    return encode(copy + [["status", status(copy)], rows[-1]])


def snapshot(raw, name):
    return next(row[2] for row in decode(raw) if row[:2] == ["barrier", name])


class Helpers(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.children = cls.reaped = 0
        cls.forced = []
        cls.roots = []
        close = Observer.__exit__

        def audit(trial, *exc):
            close(trial, *exc)
            cls.roots.append(trial.root)
            cls.children += len(trial.children)
            cls.forced.extend(trial.forced)
            for role, proc in trial.children.items():
                if (proc.returncode is not None and proc.returncode == trial.waits[role]
                        and proc.stdin.closed and proc.stdout.closed):
                    cls.reaped += 1

        track = patch.object(Observer, "__exit__", audit)
        track.start()
        cls.addClassCleanup(track.stop)
        cls.live = {name: study.run(name) for name in study.CASES}
        cls.copies = {fact: withhold(cls.live["survives"], fact) for fact in OMIT}
        cls.records = cls.live | cls.copies
        if any(path.exists() for path in cls.roots):
            raise AssertionError("original root survived")

    @classmethod
    def tearDownClass(cls):
        print(f"{cls.children} children, {cls.reaped} reaped, forced {cls.forced}")
        if cls.reaped != cls.children:
            raise AssertionError("unaccounted child")

    def test_comparison(self):
        for name, first in (("clean", H), ("survives", A)):
            raw = self.live[name]
            rows = decode(raw)
            view = replay(raw)
            print(name, view["streams"], view["storage"], view["waits"],
                  "journal", len(encode(rows[:-2])), "export", len(raw))
            self.assertEqual(raw, (HERE / "evidence" / (name + ".jsonl")).read_bytes())
            self.assertEqual(next(iter(view["waits"])), first)
            self.assertEqual(view["waits"], {A: 0, H: 0})
            kept = [view["streams"][s]["kept"] for s in ("stdout", "stderr")]
            self.assertEqual(kept, ["LH", "E"])
            self.assertTrue(all(stream["complete"] for stream in view["streams"].values()))
            self.assertEqual((view["state"], view["outstanding"]), ("Confirmed", []))
            self.assertEqual((view["requests"]["remove"], view["requests"]["release"],
                              view["releases"]), (1, 1, 1))
            self.assertEqual(snapshot(raw, "termination")["blocked_by"], "ownership")
            self.assertEqual(snapshot(raw, "inventory")["next"], "remove")
            self.assertEqual(snapshot(raw, "accounted")["next"], "release")
            self.assertEqual(snapshot(raw, "decision")["next"], "done")
            self.assertEqual(view["storage"], dict(visible=False, holders=[], live=0, peak=25,
                                                   written=25, physical_growth=None,
                                                   reclaimed_blocks=None))
            self.assertLess(rows.index(["inspect", FILE, 25, 0, "+"]),
                            rows.index(["close", OWNER, FILE, "read"]))
            self.assertLess(rows.index(["close", OWNER, FILE, "read"]),
                            rows.index(["open", H, FILE, 25, 0]))
        clean, survives = (decode(self.live[n]) for n in ("clean", "survives"))
        common = next(i for i, pair in enumerate(zip(clean, survives)) if pair[0] != pair[1])
        self.assertEqual(clean[common - 1][:2], ["barrier", "unlinked"])
        self.assertEqual(clean[common], ["permit", H, "write"])
        self.assertEqual(survives[common], ["permit", A, "exit"])

    def test_earliest_false_success_then_both_eofs_then_no_handles(self):
        raw = self.live["survives"]
        rows = decode(raw)
        for end in range(1, len(rows)):
            view = assess(rows[:end])
            if view["waits"].get(A) == 0 and view["storage"]["visible"] is False:
                break
        self.assertEqual(rows[end - 1], ["wait", A, 0])
        self.assertEqual(view["blocked_by"], "wait-" + H)
        self.assertEqual(view["outstanding"], ["hold-A1"])
        for name, holders, size, kept, complete in (
                ("leader-wait", ["observer-read", H], 24, "L", False),
                ("helper-holds", [H], 25, "LH", True),
                ("file-closed", [], 0, "LH", True)):
            check = snapshot(raw, name)
            self.assertEqual(check["waits"], {A: 0})
            self.assertEqual(check["storage"]["holders"], holders)
            self.assertEqual(check["storage"]["live"], size)
            self.assertEqual(check["streams"]["stdout"]["kept"], kept)
            self.assertEqual(check["streams"]["stdout"]["complete"], complete)
            self.assertTrue(check["streams"]["stderr"]["complete"])
            self.assertFalse(any(check["requests"].values()) or check["releases"])
            self.assertEqual(check["outstanding"], ["hold-A1"])
            self.assertEqual(check["state"], "Unknown")
            self.assertEqual((check["next"], check["blocked_by"]), ("observe", "wait-" + H))
        self.assertLess(rows.index(["alive", H]), rows.index(["permit", H, "exit"]))

    def test_late_stderr_and_queued_stdout(self):
        early = snapshot(self.live["stderr"], "leader-wait")["streams"]
        self.assertTrue(early["stdout"]["complete"])
        self.assertFalse(early["stderr"]["eof"])
        self.assertIsNone(early["stderr"]["total"])
        self.assertEqual(replay(self.live["stderr"])["streams"]["stderr"]["kept"], "EH")
        queued = self.live["queued"]
        held = snapshot(queued, "accounted")
        self.assertEqual(held["waits"], {A: 0, H: 0})
        self.assertEqual(held["requests"]["remove"], 1)
        self.assertEqual(held["streams"]["stdout"]["written"], 2)
        self.assertEqual(held["streams"]["stdout"]["read"], 1)
        self.assertEqual((held["next"], held["blocked_by"], held["lost"]),
                         ("observe", "stdout-eof", []))
        self.assertEqual(snapshot(queued, "drained")["next"], "release")
        self.assertEqual(replay(queued)["streams"]["stdout"]["kept"], "LH")

    def test_no_borrowing_and_no_early_release_on_truncation(self):
        for name, cap, kept, complete in (("exact", 2, "LH", True), ("overflow", 1, "L", False)):
            raw = self.live[name]
            self.assertEqual(decode(raw)[0], reservation(cap=cap))
            view = replay(raw)
            self.assertEqual(view["streams"]["stdout"], dict(
                written=2, read=2, total=2, kept=kept, eof=True, complete=complete,
                truncated=not complete))
            self.assertEqual(view["streams"]["stderr"]["kept"], "E")
            self.assertEqual(view["waits"], {A: 0, H: 0})
            self.assertTrue(view["removed"] and view["final_usage"])
            self.assertEqual(view["requests"]["stop"], int(not complete))
            self.assertEqual(view["releases"], int(complete))
        self.assertNotIn(b'"H"', raw)
        self.assertEqual((view["state"], view["lost"], view["outstanding"]),
                         ("Unknown", ["stdout-truncated"], ["hold-A1"]))

    def test_lost_evidence_and_stale_success(self):
        for fact, raw in self.copies.items():
            with self.subTest(fact=fact):
                view = replay(raw)
                self.assertEqual(view["lost"], [fact])
                self.assertEqual(view["blocked_by"], fact)
                self.assertEqual(view["group_empty"], fact != "wait-" + H)
                self.assertEqual(view["requests"]["remove"],
                                 int(fact not in ("wait-" + H, "ownership", "mounts")))
                self.assertEqual(view["removed"], fact in ("usage", "stdout-eof", "stderr-eof"))
                self.assertEqual(view["requests"]["release"], 0)
                self.assertEqual(view["outstanding"], ["hold-A1"])
                self.assertEqual((view["state"], view["next"]), ("Unknown", "reconcile"))
                rows = decode(raw)[:-2]
                i = rows.index(["lost", fact, A])
                foreign = [B if part in (H, A) else part for part in OMIT[fact]]
                if fact.endswith("-eof"):
                    foreign = ["eof", "B1-" + foreign[1]]
                for extra in (OMIT[fact], foreign):
                    for position in (i, i + 1):
                        changed = rows[:position] + [extra] + rows[position:]
                        self.assertEqual(assess(changed)["blocked_by"], fact)
                        self.assertEqual(assess(changed)["next"], "reconcile")
                        with self.assertRaises(ValueError):
                            replay(encode(changed), interrupted=True)

    def test_copied_records_and_sibling_witnesses(self):
        with tempfile.TemporaryDirectory() as temp:
            copy = Path(temp) / "copy"
            for name, raw in self.records.items():
                copy.write_bytes(raw)
                self.assertLessEqual(len(raw), CEILING)
                self.assertEqual(decode(raw)[-1], ["disposal", B, "mB", [], 0, []])
                for _ in range(2):
                    data = copy.read_bytes()
                    with patch("builtins.open", side_effect=AssertionError), \
                            patch("subprocess.Popen", side_effect=AssertionError):
                        view = replay(data)
                    self.assertEqual(view, status(read(copy)[:-2]))
                    self.assertEqual(view["sibling_probes"], 2)
                    self.assertEqual(view["sibling_actions"], 0)
                    self.assertEqual(view["deadline_s"], 60)
                    self.assertEqual(view["modeled_cpu_s"], 9)
                    self.assertIsNone(view["native_usage"])
                    for op in ("A2", "retry", "continuation", "provider"):
                        self.assertEqual(view["requests"][op], 0)
                    self.assertEqual(data, raw)
        print(f"{len(self.live)} process schedules, {len(self.copies)} copied losses, "
              "each replayed twice")

    def test_standalone_twice(self):
        with tempfile.TemporaryDirectory() as temp:
            dest = Path(temp)
            shutil.copyfile(HERE / "replay.py", dest / "replay.py")
            (dest / "evidence").mkdir()
            expected = {}
            for name in ("clean", "survives"):
                raw = self.live[name]
                (dest / "evidence" / (name + ".jsonl")).write_bytes(raw)
                expected[name] = status(decode(raw)[:-2])
            for _ in range(2):
                result = subprocess.run([sys.executable, "-IB", "replay.py"], cwd=dest, env={},
                                        capture_output=True, text=True, timeout=12, check=True)
                self.assertEqual(result.stderr, "")
                pairs = (item.split(" ", 1) for item in result.stdout.splitlines())
                self.assertEqual({name: json.loads(view) for name, view in pairs}, expected)
                self.assertEqual(sorted(p.name for p in dest.iterdir()), ["evidence", "replay.py"])
            # Same exit order and final status. The late byte was still queued at the file probe.
            (dest / "evidence" / "survives.jsonl").write_bytes(self.live["queued"])
            invalid = subprocess.run([sys.executable, "-IB", "replay.py"], cwd=dest, env={},
                                     capture_output=True, text=True, timeout=12)
            self.assertNotEqual(invalid.returncode, 0)
            self.assertIn("not the principal pair", invalid.stderr)

    def test_every_durable_prefix_twice(self):
        counts = Counter()
        with tempfile.TemporaryDirectory() as temp:
            cold = Observer(Path(temp))
            for name, raw in self.records.items():
                rows = decode(raw)[:-2]
                for end in range(1, len(rows) + 1):
                    with self.subTest(name=name, end=end):
                        seen = rows[:end]
                        settled = RELEASE in seen
                        probes = sum(row[0] == "probe" for row in seen)
                        counts["released" if settled else "held"] += 1
                        prefix = encode(seen)
                        cold.book.write_bytes(prefix)
                        with self.assertRaisesRegex(ValueError, "incomplete export"):
                            replay(prefix)
                        for _ in range(2):
                            view = status(read(cold.book), interrupted=True)
                            self.assertEqual(view, replay(cold.book.read_bytes(), interrupted=True))
                            self.assertFalse(view["observation_complete"])
                            self.assertEqual(view["next"], "reconcile")
                            self.assertEqual(view["sibling_actions"], 0 if probes == 2 else None)
                            self.assertEqual(view["state"], "Confirmed" if settled else "Unknown")
                            self.assertEqual(view["outstanding"], [] if settled else ["hold-A1"])
                            self.assertEqual(view["releases"], int(settled))
                            self.assertEqual(view["requests"]["release"],
                                             int(["request", "release", OWNER, A] in seen))
                            if settled:
                                self.assertEqual(view["modeled_cpu_s"], 9)
                            self.assertIsNone(cold.settle())
                            self.assertEqual(cold.book.read_bytes(), prefix)
                with self.assertRaises(ValueError):
                    replay(encode(decode(raw)[:-1]))
            with self.assertRaises(FileExistsError), cold:
                self.fail("reopen stole the original reservation")
        print(f"{counts.total()} prefixes twice, {counts['held']} held, "
              f"{counts['released']} released")
        self.assertEqual(counts, {"held": 625, "released": 15})

    def test_no_forged_interruption(self):
        raw = self.live["survives"]
        rows = decode(raw)
        i = rows.index(["wait", A, 0])
        before = encode(rows[:i + 1])
        for tail in (b" ", b"\n", b'["eof","stderr"]', b"[\xff\n", line(RELEASE),
                     line(["request", "release", OWNER, A]), line(["eof", "stdout"])):
            with self.assertRaises(ValueError):
                replay(before + tail, interrupted=True)
        for original, changed in (
                (b'"wait","H1.1",0', b'"wait","B1.2",0'),
                (b'"wait","A1.1",0', b'"wait","A1.1",false'),
                (b'"wrote","H1.1","f1"', b'"wrote","H1.1","f2"'),
                (b'"helper":"H1.1"', b'"helper":"A1.1"'),
                (b'"generation":1', b'"generation":2'),
                (b'"deadline_s":60', b'"deadline_s":61'),
                (b'"cpu_s":30', b'"cpu_s":31'),
                (b'"model","cleanup","A1.1",2', b'"model","cleanup","A1.1",1'),
                (b'"probe","after","B1.2","mB",[]', b'"probe","after","B1.2","mB",["stop"]'),
                (b'"probe","after","B1.2","mB"', b'"probe","after","B1.2","new"'),
                (b'"model","released","A1.1"', b'"model","released","B1.2"')):
            self.assertIn(original, raw)
            with self.assertRaises(ValueError):
                replay(raw.replace(original, changed), interrupted=True)
        for invalid in (raw + b"x", raw[:-1], b"", b"x" * (CEILING + 1)):
            with self.assertRaises(ValueError):
                replay(invalid, interrupted=True)

    def test_changing_claims_to_agree_does_not_repair_evidence(self):
        rows = decode(self.live["survives"])
        byte = rows.index(["byte", H, "stdout", 1, "H"])
        eof = rows.index(["eof", "stdout"])
        for end in (eof, len(rows)):
            altered = rows[:end]
            altered[byte] = ["byte", H, "stdout", 1, "X"]
            raw = encode(altered).replace(b'"LH"', b'"LX"')
            with self.assertRaises(ValueError):
                replay(raw, interrupted=True)
        rows[byte], rows[eof] = rows[eof], rows[byte]
        with self.assertRaises(ValueError):
            replay(encode(rows[:byte + 1]), interrupted=True)

        rows = decode(self.live["survives"])
        i = rows.index(["wait", H, 0])
        del rows[i]
        rows[-2] = ["status", status(rows[:-2])]
        self.assertEqual(rows[-2][1]["state"], "Unknown")
        with self.assertRaises(ValueError):
            replay(encode(rows), interrupted=True)
        raw = self.live["survives"]
        with self.assertRaises(ValueError):
            replay(raw.replace(b'"live":24', b'"live":48').replace(b'"peak":25', b'"peak":50'),
                   interrupted=True)

    def test_no_foreign_writer_or_stale_final_charge(self):
        rows = decode(self.live["survives"])[:-2]
        i = rows.index(["byte", H, "stdout", 1, "H"])
        for substitute in ([B, "H"], [H, "X"]):
            altered = rows.copy()
            altered[i] = ["byte", substitute[0], "stdout", 1, substitute[1]]
            self.assertEqual(assess(altered)["state"], "Unknown")
        for missing in (["spawn", H, FILE, "stdout"], ["inspect", FILE, 25, 0, "+"],
                        ["open", H, FILE, 25, 0], ["entry", A, 1, 1], ["close", H, "stdout"]):
            view = assess([r for r in rows if r != missing])
            self.assertEqual(view["state"], "Unknown")
            self.assertEqual(view["releases"], 0)
            # A stream gap alone still permits removal. An unverified file does not.
            self.assertEqual(view["removed"], missing == ["close", H, "stdout"])
        early = rows.copy()
        early.remove(OMIT["usage"])
        early.insert(early.index(OMIT["removed"]), OMIT["usage"])
        self.assertEqual(assess(early)["state"], "Unknown")

    def test_every_omission_duplicate_and_transposition(self):
        for name, raw in self.records.items():
            rows = raw.splitlines(keepends=True)
            for i, item in enumerate(rows):
                for length, replacement in ((1, []), (1, [item, item]), (2, rows[i:i + 2][::-1])):
                    if i + length <= len(rows):
                        changed = b"".join(rows[:i] + replacement + rows[i + length:])
                        with self.subTest(name=name, index=i), self.assertRaises(ValueError):
                            replay(changed)
                        if i < len(rows) - 1:
                            with self.assertRaises(ValueError):
                                replay(changed, interrupted=True)

    def test_live_interruptions_through_last_witness(self):
        class Interrupted(Observer):
            def record(self, *row):
                super().record(*row)
                if list(row) == boundary:
                    raise KeyboardInterrupt

        counts = Counter()
        for name, raw in self.live.items():
            rows = decode(raw)[:-2]
            if RELEASE not in rows:
                continue
            cuts = rows[rows.index(RELEASE):]
            if name == "survives":
                cuts += [["request", "release", OWNER, A],
                         next(r for r in rows if r[:2] == ["barrier", "helper-holds"])]
            for boundary in cuts:
                with self.subTest(name=name, cut=boundary[0]), tempfile.TemporaryDirectory() as temp:
                    trial = Interrupted(Path(temp), rows[0][1]["helper_stream"],
                                        rows[0][1]["limits"]["stdout_bytes"])
                    with self.assertRaises(KeyboardInterrupt), trial:
                        study.execute(trial, name)
                    self.assertFalse(trial.forced)
                    self.assertEqual(set(trial.waits), {A, B, H})
                    frozen = encode(rows[:rows.index(boundary) + 1])
                    self.assertEqual(trial.book.read_bytes(), frozen)
                    view = replay(frozen, interrupted=True)
                    self.assertEqual(view, status(read(trial.book), interrupted=True))
                    self.assertEqual(view["next"], "reconcile")
                    counts[view["state"]] += 1
                    self.assertIsNone(trial.settle())
                    self.assertEqual(trial.book.read_bytes(), frozen)
        print("Live cuts", dict(counts))
        self.assertEqual(counts, {"Unknown": 2, "Confirmed": 15})

    def interrupted_report(self, trial, error, prefix):
        self.assertFalse(trial.root.exists())
        self.assertEqual(set(trial.waits), {A, H, B})
        self.assertEqual(trial.waits[B], 0)
        self.assertFalse(trial.forced)
        self.assertEqual(error.frozen_journal, encode(prefix))
        self.assertIsNone(trial.settle())
        with self.assertRaises(ValueError):
            replay(error.frozen_journal)
        with tempfile.TemporaryDirectory() as temp:
            copy = Path(temp) / "journal"
            copy.write_bytes(error.frozen_journal)
            for _ in range(2):
                view = status(read(copy), interrupted=True)
                self.assertEqual(view, replay(copy.read_bytes(), interrupted=True))
                self.assertIn(str(view), error.__notes__[0])
                self.assertIn(str(trial.waits), error.__notes__[1])
                self.assertFalse(view["observation_complete"])
                self.assertEqual(view["next"], "reconcile")
        return view

    def held_interruption(self, trial, error, prefix):
        view = self.interrupted_report(trial, error, prefix)
        self.assertEqual(view["state"], "Unknown")
        self.assertEqual(view["outstanding"], ["hold-A1"])
        self.assertFalse(view["removed"] or view["releases"] or view["final_usage"])
        self.assertFalse(any(view["requests"].values()))
        self.assertIsNone(view["sibling_actions"])
        return view

    def test_abnormal_direct_wait_survives_disposal(self):
        class FailedExit(Observer):
            def tell(self, role, command):
                if (role, command) != (target, "exit"):
                    return super().tell(role, command)
                # The child is waiting for permission. Exercise the real wait in finish().
                trials.append(self)
                if code < 0:
                    self.children[role].kill()
                else:
                    self.children[role].stdin.close()

        cases = [(name, role, -9) for name in ("clean", "survives") for role in (A, H)]
        for name, target, code in [*cases, ("queued", H, 1)]:
            trials = []
            with self.subTest(name=name, target=target), patch.object(study, "Observer", FailedExit):
                with self.assertRaisesRegex(ValueError, f"exit {code} ") as caught:
                    study.run(name)
                trial, = trials
                self.assertEqual(trial.waits[target], code)
                rows = decode(self.live[name])
                i = rows.index(["wait", target, 0])
                prefix = rows[:i] + [["wait", target, code]]
                view = self.held_interruption(trial, caught.exception, prefix)
                waited = {r[1]: r[2] for r in prefix if r[0] == "wait"}
                self.assertEqual(view["waits"], waited)
                self.assertEqual(view["group_empty"], len(waited) == 2)
                self.assertEqual(view["blocked_by"], "exit-" + target)
                self.assertEqual(assess(prefix)["next"], "reconcile")
                # Neither a second wait nor a successful run's remaining receipts can repair it.
                for suffix in (rows[i:], rows[i + 1:]):
                    altered = assess(prefix + suffix)
                    self.assertFalse(altered["removed"] or altered["releases"])
                    with self.assertRaises(ValueError):
                        replay(encode(prefix + suffix), interrupted=True)

    def test_abnormal_wait_requires_a_canonical_terminal_observation(self):
        rows = decode(self.live["survives"])
        i = rows.index(["wait", H, 0])
        before = encode(rows[:i])
        for code in (-64, -9, -1, 1, 42, 255):
            failed = ["wait", H, code]
            raw = before + line(failed)
            view = replay(raw, interrupted=True)
            self.assertEqual(view["waits"], {A: 0, H: code})
            self.assertEqual(view["next"], "reconcile")
            with self.assertRaises(ValueError):
                replay(raw)
            for tail in (line(RELEASE), line(failed), line(rows[i]), line(rows[i + 1])):
                with self.assertRaises(ValueError):
                    replay(raw + tail, interrupted=True)
        for code in (-65, 256, True, False, -9.0, "-9", None):
            with self.assertRaises(ValueError):
                replay(before + line(["wait", H, code]), interrupted=True)
        for bad in (line(["wait", A, -9]), line(["wait", B, -9]), line(["wait", H, -9, 0]),
                    b'["wait","H1.1", -9]\n', b'["wait","H1.1",-9]', b'["wait","H1.1",-0]\n'):
            with self.assertRaises(ValueError):
                replay(before + bad, interrupted=True)
        with self.assertRaises(ValueError):
            replay(encode(rows[:i - 1]) + line(["wait", H, -9]), interrupted=True)

    def test_acknowledged_append_before_independent_inspection(self):
        class AfterWrite(Observer):
            def record(self, *row):
                super().record(*row)
                if row[:2] == ("wrote", H):
                    # A test-only observation, never supplied to either decision maker.
                    fd = self.reader.fileno()
                    observations.append((self, os.fstat(fd), os.pread(fd, 26, 0)))
                    raise KeyboardInterrupt

        for name, raw in self.live.items():
            observations = []
            with self.subTest(name=name), patch.object(study, "Observer", AfterWrite):
                with self.assertRaises(KeyboardInterrupt) as caught:
                    study.run(name)
                trial, info, data = observations.pop()
                self.assertTrue(os.path.samestat(info, trial.file))
                self.assertEqual((info.st_nlink, info.st_size, data), (0, 25, SEED + b"+"))
                rows = decode(raw)
                i = rows.index(["inspect", FILE, 25, 0, "+"])
                view = self.held_interruption(trial, caught.exception, rows[:i])
                inferred = view["storage"]
                self.assertEqual(inferred["holders"], ["observer-read", H])
                self.assertEqual((inferred["live"], inferred["peak"], inferred["written"]),
                                 (info.st_size, info.st_size, len(data)))
                self.assertEqual(inferred["inferred_append_bytes"], 1)
                for end, size in ((i - 1, 24), (i + 1, 25)):
                    checked = replay(encode(rows[:end]), interrupted=True)
                    self.assertEqual(checked, status(rows[:end], interrupted=True))
                    measured = checked["storage"]
                    self.assertNotIn("inferred_append_bytes", measured)
                    self.assertEqual((measured["live"], measured["peak"], measured["written"]),
                                     (size, size, size))

    def test_sigint_after_sync_preserves_the_committed_observation(self):
        # Direct the interrupt only to this test interpreter, even in a background shell.
        handler = signal.signal(signal.SIGINT, signal.default_int_handler)
        self.addCleanup(signal.signal, signal.SIGINT, handler)
        mask = signal.pthread_sigmask(signal.SIG_UNBLOCK, {signal.SIGINT})
        self.addCleanup(signal.pthread_sigmask, signal.SIG_SETMASK, mask)
        sync = os.fsync

        class AtSync(Observer):
            def tell(self, role, command):
                if boundary[0] == "wait" and (role, command) == (H, "exit"):
                    self.children[H].kill()
                else:
                    super().tell(role, command)

            def record(self, *row):
                if row != boundary:
                    return super().record(*row)

                def interrupt(fd):
                    sync(fd)
                    observed.append((self, self.book.read_bytes()))
                    signal.raise_signal(signal.SIGINT)

                with patch("os.fsync", interrupt):
                    super().record(*row)

        for boundary in (("wrote", H, FILE, 1, "stdout", 1), ("wait", H, -9),
                         ("probe", "after", B, "mB", [])):
            observed = []
            with self.subTest(row=boundary[0]), patch.object(study, "Observer", AtSync):
                with self.assertRaises(KeyboardInterrupt) as caught:
                    study.run("survives")
                (trial, durable), = observed
                self.assertTrue(durable.endswith(line(boundary)))
                self.assertEqual(trial.synced, durable)
                view = self.interrupted_report(trial, caught.exception, decode(durable))
                settled = boundary[0] == "probe"
                self.assertEqual(view["releases"], int(settled))
                self.assertEqual(view["outstanding"], [] if settled else ["hold-A1"])
                self.assertEqual(view["sibling_actions"], 0 if settled else None)
                if boundary[0] == "wait":
                    self.assertEqual(view["waits"], {A: 0, H: -9})
                if boundary[0] == "wrote":
                    self.assertEqual(view["storage"]["live"], 25)
                    self.assertEqual(view["storage"]["inferred_append_bytes"], 1)

    def test_stalled_holder_never_settles_in_disposal(self):
        probe_timeout = 0.05
        with tempfile.TemporaryDirectory() as temp:
            trial = Observer(Path(temp))
            with self.assertRaises(TimeoutError), trial:
                trial.start()
                trial.read_output("stdout", b"L", A)
                trial.read_output("stderr", b"E", A)
                trial.unlink()
                study.mark(trial, "unlinked")
                study.leader_first(trial)
                trial.tell(H, "stall")
                trial.expect(H, "stalled", H)
                frozen = trial.book.read_bytes()
                receive(trial.children[H].stdout.fileno(), time.monotonic() + probe_timeout)
            self.assertLess(time.monotonic(), trial.end)
            self.assertEqual(set(trial.waits), {A, H, B})
            self.assertEqual(trial.forced, [H])
            self.assertLess(trial.waits[H], 0)
            self.assertTrue(trial.reader.closed)
            self.assertTrue(all(reader.closed for reader in trial.readers.values()))
            self.assertEqual(trial.book.read_bytes(), frozen)
            view = replay(frozen, interrupted=True)
            self.assertEqual(view["state"], "Unknown")
            self.assertEqual(view["outstanding"], ["hold-A1"])
            self.assertEqual(view["waits"], {A: 0})
            self.assertFalse(any(view["requests"].values()))
            self.assertIsNone(trial.settle())

    def test_no_launch_on_sync_failure_and_bounded_private_journal(self):
        sync = os.fsync
        for failed in (1, 2, 3):
            calls = []

            def fail(fd):
                calls.append(fd)
                if len(calls) == failed:
                    raise OSError("sync")
                sync(fd)

            with tempfile.TemporaryDirectory() as temp:
                trial = Observer(Path(temp))
                with patch("os.fsync", fail), self.assertRaises(OSError), trial:
                    trial.start()
                self.assertFalse(trial.children or trial.work.exists())
                self.assertTrue(trial.handle.closed)
                self.assertEqual(len(calls), failed)
        with tempfile.TemporaryDirectory() as temp, Observer(Path(temp)) as trial:
            self.assertEqual(stat.S_IMODE(trial.book.stat().st_mode), 0o600)
            self.assertEqual(trial.rows(), [reservation(), ["intent", "launch", OWNER, A]])
            original = trial.book.read_bytes()
            with self.assertRaisesRegex(ValueError, "journal full"):
                trial.record("x" * CEILING)
            self.assertEqual(trial.book.read_bytes(), original)

    def test_failed_release_intent_sync_cannot_issue_a_request(self):
        committed = []

        class FailedIntent(Observer):
            def record(self, *row):
                if row[:2] == ("intent", "release"):
                    committed.append(self.synced)
                    with patch("os.fsync", side_effect=OSError("intent sync")):
                        super().record(*row)
                else:
                    super().record(*row)

        with tempfile.TemporaryDirectory() as temp:
            trial = FailedIntent(Path(temp))
            with self.assertRaisesRegex(OSError, "intent sync"), trial:
                study.execute(trial, "survives")
            self.assertEqual(committed, [trial.synced])
            self.assertEqual(assess(trial.rows())["next"], "release")
            # The unsynced intent may still be visible. Neither ending is a release.
            for raw in (trial.synced, trial.book.read_bytes()):
                view = replay(raw, interrupted=True)
                self.assertEqual(view["requests"]["release"], 0)
                self.assertEqual(view["outstanding"], ["hold-A1"])
            self.assertIsNone(trial.settle())

    def test_failed_receipt_sync_keeps_the_visible_journal_at_request(self):
        for name in ("clean", "survives"):
            rows = decode(self.live[name])
            prefix = rows[:rows.index(RELEASE)]
            with self.subTest(name=name), tempfile.TemporaryDirectory() as temp:
                with Observer(Path(temp)) as trial:
                    for row in prefix[2:]:
                        trial.record(*row)

                    def fail(fd):
                        # The receipt has been written, but no reader may count it yet.
                        self.assertTrue(os.pread(fd, CEILING, 0).endswith(line(RELEASE)))
                        self.assertEqual(trial.book.read_bytes(), encode(prefix))
                        raise OSError("receipt sync")

                    with patch("os.fsync", fail), self.assertRaisesRegex(OSError, "receipt sync"):
                        trial.record(*RELEASE)
                self.assertEqual(list(Path(temp).iterdir()), [trial.book])
                self.assertEqual(trial.synced, encode(prefix))
                view = status(trial.rows(), interrupted=True)
                self.assertEqual(view["state"], "Unknown")
                self.assertEqual(view["outstanding"], ["hold-A1"])
                self.assertEqual((view["requests"]["release"], view["releases"]), (1, 0))
                for _ in range(2):
                    self.assertEqual(status(read(trial.book), interrupted=True), view)
                    self.assertEqual(replay(trial.book.read_bytes(), interrupted=True), view)
                    self.assertIsNone(trial.settle())

    def test_driver_preserves_committed_prefix_and_reports_reconciliation(self):
        class Interrupt(Observer):
            def record(self, *row):
                super().record(*row)
                if list(row) == boundary:
                    trials.append(self)
                    raise KeyboardInterrupt

        rows = decode(self.live["survives"])
        accounted = next(row for row in rows if row[:2] == ["barrier", "accounted"])
        for boundary in (accounted, RELEASE):
            trials = []
            with self.subTest(cut=boundary[:2]), patch.object(study, "Observer", Interrupt):
                with self.assertRaises(KeyboardInterrupt) as caught:
                    study.run("survives")
                trial, = trials
                self.assertEqual(trial.waits, {A: 0, H: 0, B: 0})
                prefix = rows[:rows.index(boundary) + 1]
                view = self.interrupted_report(trial, caught.exception, prefix)
                self.assertIsNone(view["sibling_actions"])
                self.assertEqual(view["outstanding"], [] if boundary == RELEASE else ["hold-A1"])

    def test_disposal_failure_preserves_the_last_sibling_witness(self):
        discard = study.discard
        for name, failure in (("survives", KeyboardInterrupt), ("overflow", OSError)):
            trials = []

            def interrupt(trial):
                trials.append(trial)
                discard(trial)
                raise failure("final disposal")

            with self.subTest(name=name), patch.object(study, "discard", interrupt):
                with self.assertRaisesRegex(failure, "final disposal") as caught:
                    study.run(name)
                trial, = trials
                self.assertEqual(trial.waits, {A: 0, H: 0, B: 0})
                rows = decode(self.live[name])[:-2]
                view = self.interrupted_report(trial, caught.exception, rows)
                self.assertEqual((view["sibling_probes"], view["sibling_actions"]), (2, 0))
                self.assertEqual(view["state"], "Confirmed" if name == "survives" else "Unknown")
                self.assertEqual(view["releases"], int(name == "survives"))
                self.assertEqual(view["outstanding"], [] if name == "survives" else ["hold-A1"])

    def test_release_publication_has_one_visible_boundary(self):
        rows = decode(self.live["survives"])
        prefix = rows[:rows.index(RELEASE)]
        for published in (False, True):
            with self.subTest(published=published), tempfile.TemporaryDirectory() as temp:
                with Observer(Path(temp)) as trial:
                    for row in prefix[2:]:
                        trial.record(*row)
                    failure = OSError("publication interrupted")
                    if published:
                        fault = patch.object(trial, "sync_directory", side_effect=failure)
                    else:
                        fault = patch("os.replace", side_effect=failure)
                    with fault, self.assertRaisesRegex(OSError, "publication interrupted"):
                        trial.record(*RELEASE)
                expected = encode(prefix + ([RELEASE] if published else []))
                self.assertEqual(trial.book.read_bytes(), expected)
                self.assertEqual(trial.synced, expected)
                self.assertEqual(list(Path(temp).iterdir()), [trial.book])
                view = status(read(trial.book), interrupted=True)
                self.assertEqual(view, replay(expected, interrupted=True))
                self.assertEqual(view["outstanding"], [] if published else ["hold-A1"])
                self.assertEqual(view["requests"]["release"], 1)
                self.assertEqual(view["releases"], int(published))

    def test_replaced_or_extra_link_never_unlinked(self):
        for change in ("replace", "link", "symlink"):
            with self.subTest(change=change), tempfile.TemporaryDirectory() as temp:
                with Observer(Path(temp)) as trial:
                    trial.prepare()
                    path = trial.work / "scratch"
                    other = trial.work / "other"
                    if change == "link":
                        os.link(path, other)
                    else:
                        path.rename(other)
                        if change == "replace":
                            path.write_bytes(SEED)
                        else:
                            path.symlink_to(other)
                    before = path.lstat()
                    with self.assertRaisesRegex(ValueError, "scratch rebound"):
                        trial.unlink()
                    self.assertTrue(os.path.samestat(before, path.lstat()))
                    self.assertEqual(other.read_bytes(), SEED)
                    self.assertNotIn(["absent", FILE, 24, 0], trial.rows())

    def test_settlement_requires_original_handle_direct_waits_and_durable_intent(self):
        rows = decode(self.live["survives"])
        for operation in ("remove", "release"):
            prefix = rows[:rows.index(["intent", operation, OWNER, A])]
            self.assertEqual(assess(prefix)["next"], operation)
            with tempfile.TemporaryDirectory() as temp, Observer(Path(temp)) as reader:
                for row in prefix[2:]:
                    reader.record(*row)
                self.assertTrue(reader.owns())
                self.assertIsNone(reader.settle())
                self.assertEqual(reader.book.read_bytes(), encode(prefix))

        test = self

        class Guarded(Observer):
            def spawn(self, role, *ends):
                with patch("subprocess.Popen", wraps=subprocess.Popen) as launch:
                    super().spawn(role, *ends)
                args = launch.call_args.kwargs
                test.assertEqual(args["pass_fds"], tuple(end.fileno() for end in ends))
                test.assertTrue(args["close_fds"])
                passed[role] = ends

            def probe(self, phase):
                if phase == "before":
                    out, err = passed[A]
                    writer, scratch = passed[H]
                    test.assertIs(writer, out)
                    test.assertEqual(passed[B], ())
                    test.assertTrue(out.closed and err.closed and scratch.closed)
                    flags = fcntl.fcntl(self.reader.fileno(), fcntl.F_GETFL)
                    test.assertEqual(flags & os.O_ACCMODE, os.O_RDONLY)
                super().probe(phase)

            def tell(self, role, command):
                if role == B:
                    sibling.append(command)
                super().tell(role, command)

            def settle(self):
                before = self.book.read_bytes()
                for role in (A, H):
                    code = self.waits.pop(role)
                    test.assertIsNone(super().settle())
                    self.waits[role] = code
                test.assertEqual(before, self.book.read_bytes())
                operation = super().settle()
                test.assertIn(operation, ("remove", "release"))
                test.assertIsNone(super().settle())
                return operation

            def record(self, *row):
                if row[0] == "request":
                    test.assertEqual(read(self.book)[-1], ["intent", *row[1:]])
                    test.assertEqual(self.synced, self.book.read_bytes())
                super().record(*row)

        passed, sibling = {}, []
        with tempfile.TemporaryDirectory() as temp, Guarded(Path(temp)) as trial:
            study.execute(trial, "survives")
            self.assertEqual(status(trial.rows())["releases"], 1)
            trial.handle.close()
            trial.finish(B)
            self.assertEqual(sibling, ["probe", "probe", "dispose"])

    def test_rebinding_or_closing_revokes_a_live_observer(self):
        test = self

        class Rebound(Observer):
            def settle(self):
                if assess(self.rows())["next"] == "remove":
                    return super().settle()
                before = self.book.read_bytes()
                test.assertEqual(assess(self.rows())["next"], "release")
                test.assertTrue(self.owns())
                if replace:
                    self.book.rename(self.root / "old")
                    self.book.write_bytes(before)
                else:
                    self.handle.close()
                test.assertFalse(self.owns())
                test.assertIsNone(super().settle())
                test.assertEqual(self.book.read_bytes(), before)
                raise KeyboardInterrupt

        for replace in (True, False):
            with tempfile.TemporaryDirectory() as temp:
                trial = Rebound(Path(temp))
                with self.assertRaises(KeyboardInterrupt), trial:
                    study.execute(trial, "clean")
                self.assertEqual(replay(trial.synced, interrupted=True)["outstanding"], ["hold-A1"])

    def test_partial_launch_cleanup(self):
        class Partial(Observer):
            def spawn(self, role, *ends):
                if role == H:
                    raise OSError("injected launch failure")
                super().spawn(role, *ends)

        with tempfile.TemporaryDirectory() as temp:
            trial = Partial(Path(temp))
            with self.assertRaisesRegex(OSError, "injected launch failure"), trial:
                trial.start()
            self.assertEqual(set(trial.waits), {A})
            self.assertFalse(trial.forced)
            self.assertFalse(trial.owns())
            self.assertTrue(all(end.closed for end in trial.readers.values()))
            self.assertTrue(trial.reader.closed)
            self.assertEqual(replay(trial.synced, interrupted=True)["outstanding"], ["hold-A1"])


if __name__ == "__main__":
    print(sys.platform, sys.version.split()[0])
    unittest.main()
