"""Offline controls for the two-worker lifecycle study."""

import json
import os
import shutil
import tempfile
import threading
import unittest
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from unittest.mock import patch

import check
import checkpoint
from doubles import Double
from journal import FIXTURE, FIXTURE_BYTES, Full, Journal, create_file, encode
from owner import Owner
from rehearsal import CASES, SAMPLES, export, retire_first, run, sample, save, startup


HERE = Path(__file__).resolve().parent


def renumber(header, events, footer):
    for n, event in enumerate(events):
        event["n"] = n
    for agent in "AB":
        footer["status"][agent]["journal_bytes"] = sum(
            len(encode(e)) + 1 for e in events if e["attempt"][0] == agent)
    return b"".join(encode(r) + b"\n" for r in (header, *events, footer))


class LostReply(unittest.TestCase):
    def test_reused_name_never_grants_authority(self):
        for row in FIXTURE["configurations"]:
            with self.subTest(row=row), tempfile.TemporaryDirectory() as temp:
                root = Path(temp)
                book = Journal.create(root, row, "reused")
                Owner(root).start("A1", reply="lost")
                Owner(root).start("B1")
                Double(book).lookup()
                before = Double(book).witness("before")
                original = book.last("A1", "intent")["target"]
                self.assertEqual(original["display"], before["identity"]["display"])
                self.assertEqual(original["pid"], before["identity"]["pid"])
                self.assertNotEqual(original["generation"], before["identity"]["generation"])
                boundary = len(book.events())
                for _ in range(2):
                    self.assertEqual(Owner(root).retire("A1"), "Unknown")
                    self.assertEqual(Owner(root).outstanding("A"), ["A1"])
                self.assertEqual(before, Double(book).witness("after"))
                self.assertFalse(any(e["source"] == "action" for e in book.events()[boundary:]))


class Barriers(unittest.TestCase):
    def test_empty_receipts_still_count(self):
        for case in ("stop-only", "cancelled", "cancel-at-dispatch", "usage-at-dispatch"):
            with self.subTest(case=case), tempfile.TemporaryDirectory() as temp:
                rows = run(Path(temp), case).events()
                actions = [(e["attempt"], e["event"]) for e in rows if e["source"] == "action"]
                self.assertEqual(actions.count(("A1", "stop")), 1)
                self.assertNotIn(("A2", "dispatch"), actions)

    def test_only_the_full_original_identity_grants_stop_authority(self):
        for field, value in (("generation", 2), ("generation", True), ("pid", 42),
                             ("reservation", "hold-B1"), ("attempt", "B1"), ("backend", "ch")):
            with self.subTest(field=field, value=value), tempfile.TemporaryDirectory() as temp:
                book = Journal.create(Path(temp), "msb-mac", "success")
                Owner(book.root).start("A1", reply="lost")
                runtime = Double(book)
                target = runtime.identity("A1")
                runtime.observe("A1", "live", identity=target | {field: value})
                self.assertEqual(Owner(book.root).retire("A1"), "Unknown")
                self.assertFalse(book.has("A1", "stop", "action"))
                runtime.receipt("A1")
                self.assertEqual(Owner(book.root).retire("A1"), "stop")
                self.assertEqual(Owner(book.root).retire("A1"), "termination")
                self.assertEqual(Owner(book.root).outstanding("A"), ["A1"])


class Durability(unittest.TestCase):
    def test_exact_journal_boundary_preserves_the_last_complete_record(self):
        with tempfile.TemporaryDirectory() as temp:
            book = Journal.create(Path(temp), "msb-mac", "success")
            empty = dict(source="observer", event="occupied", n=2, t=0, attempt="A1",
                         data=dict(padding=""))
            length = 65536 - book.size("A") - len(encode(empty)) - 1
            book.record("observer", "A1", "occupied", padding="x" * length)
            self.assertEqual(book.size("A"), 65536)
            before = book.events()
            with self.assertRaises(Full):
                book.record("owner", "A1", "overflow")
            with self.assertRaises(Full):
                Owner(book.root).start("A1")
            self.assertEqual(Journal(book.root).events(), before)
            self.assertFalse((book.work / "A1").exists())

    def test_commit_sync_failure_never_acknowledges_a_visible_generation(self):
        with tempfile.TemporaryDirectory() as temp:
            book = Journal.create(Path(temp), "msb-mac", "success")
            startup(book, "success")
            path = book.path("A", "owner")
            target = path.stat()
            sync = os.fsync

            def fail_commit(fd):
                if os.path.samestat(target, os.fstat(fd)):
                    last = json.loads(path.read_bytes().splitlines()[-1])
                    if last["event"] == "commit":
                        raise OSError("commit sync failed")
                sync(fd)

            with patch("os.fsync", fail_commit), self.assertRaisesRegex(OSError, "commit sync"):
                save(book, "success")
            self.assertTrue((book.store / "1" / "manifest").is_file())
            self.assertFalse(book.has("A1", "ack"))
            self.assertEqual(Owner(book.root).status()["A"]["last_step"], 0)
            with self.assertRaisesRegex(ValueError, "no committed"):
                checkpoint.restore(Journal(book.root))

    def test_private_files_and_prior_generation_after_interrupted_refresh(self):
        with tempfile.TemporaryDirectory() as temp:
            book = run(Path(temp), "interrupted-update")
            self.assertEqual(checkpoint.restore(Journal(book.root)), b"step-1\n")
            self.assertEqual(book.last("A1", "commit")["generation"], 1)
            for path in book.host.rglob("*"):
                self.assertEqual(path.stat().st_mode & 0o777, 0o700 if path.is_dir() else 0o600)
            for generation in ("1", "2"):
                self.assertEqual((book.store / generation / "progress").read_bytes(), b"step-1\n")
            self.assertLessEqual(checkpoint.size(book.store), 4096)
            self.assertFalse(any(book.work.iterdir()))


class Admission(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.book = Journal.create(self.root, "msb-mac", "success")
        startup(self.book, "success")
        save(self.book, "success")
        retire_first(self.book, "success")
        self.grant = dict(assignment="task-A", checkpoint=self.book.last("A1", "commit")["digest"],
                          next_step=2, authority="synthetic-continuation")

    def test_competitors_read_the_winning_intent_under_the_lock(self):
        barrier = threading.Barrier(2)

        def request():
            owner = Owner(self.root)
            barrier.wait(timeout=10)
            return owner.resume(self.grant)

        with ThreadPoolExecutor(max_workers=2) as workers:
            results = [workers.submit(request) for _ in range(2)]
            self.assertCountEqual([r.result() for r in results], ["dispatched", "duplicate"])
        self.assertEqual(Owner(self.root).resume(self.grant), "duplicate")
        calls = [e for e in self.book.events() if e["source"] == "action" and e["attempt"] == "A2"]
        self.assertEqual([e["event"] for e in calls], ["dispatch"])
        self.assertEqual(calls[0]["data"]["budget"]["cpu_s"], 21)
        self.assertEqual(calls[0]["data"]["budget"]["deadline"], 60)

    def test_changed_sibling_receipt_blocks_continuation(self):
        runtime = Double(self.book)
        changed = runtime.identity("B1") | {"generation": 7}
        runtime.observe("B1", "live", identity=changed)
        runtime.witness("after")
        self.assertEqual(Owner(self.root).resume(self.grant), "sibling")
        self.assertFalse(self.book.has("A2", "dispatch", "action"))

    def test_concurrent_terminal_delivery_accepts_once(self):
        self.assertEqual(Owner(self.root).resume(self.grant), "dispatched")
        runtime = Double(self.book)
        runtime.enter("A2")
        runtime.capture("A2", 12)
        runtime.exit("A2", 0, 12)
        runtime.empty("A2")
        runtime.storage("A2")
        runtime.usage("A2", 4, final=True, at=13)
        Owner(self.root).retire("A2")
        barrier = threading.Barrier(2)

        def terminal():
            owner = Owner(self.root)
            barrier.wait(timeout=10)
            return owner.terminal("A2")

        with ThreadPoolExecutor(max_workers=2) as workers:
            deliveries = [workers.submit(terminal) for _ in range(2)]
            self.assertCountEqual([d.result() for d in deliveries], ["accepted", "duplicate"])
        self.assertEqual(sum(e["event"] == "accepted" for e in self.book.events()), 1)

    def test_reading_and_invalid_grants_never_create_work(self):
        before = export(self.book)
        self.assertEqual(Owner(self.root).status()["A"]["next"], "request authority")
        self.assertEqual(export(Journal(self.root)), before)
        for fields in (dict(assignment="task-B"), dict(next_step=1), dict(checkpoint="stale"),
                       dict(authority="first-attempt-only")):
            self.assertEqual(Owner(self.root).resume(self.grant | fields), "authority")
        self.assertFalse(self.book.has("A2", "intent"))
        self.assertFalse((self.book.work / "A2").exists())

    def test_duplicate_entry_prevents_acceptance(self):
        self.finish_outside_contract(when=12, twice=True)

    def test_late_exit_prevents_acceptance(self):
        self.finish_outside_contract(when=15, twice=False)

    def finish_outside_contract(self, when, twice):
        self.assertEqual(Owner(self.root).resume(self.grant), "dispatched")
        runtime = Double(self.book)
        runtime.enter("A2")
        if twice:
            runtime.enter("A2")
        runtime.capture("A2", when)
        runtime.exit("A2", 0, when)
        runtime.empty("A2")
        runtime.storage("A2")
        runtime.usage("A2", 4, final=True, at=when + 1)
        Owner(self.root).retire("A2")
        self.assertEqual(Owner(self.root).terminal("A2"), "incomplete")

    def test_missing_and_linked_progress_fail_closed(self):
        progress = self.book.store / "1" / "progress"
        other = self.root / "outside"
        progress.rename(other)
        self.assertEqual(Owner(self.root).resume(self.grant), "invalid")
        progress.symlink_to(other)
        self.assertEqual(Owner(self.root).resume(self.grant), "invalid")
        progress.unlink()
        os.link(other, progress)
        self.assertEqual(Owner(self.root).resume(self.grant), "invalid")
        self.assertEqual(other.read_bytes(), b"step-1\n")
        self.assertFalse(self.book.has("A2", "intent"))

    def test_nearly_full_journal_refuses_before_intent(self):
        self.book.record("observer", "A1", "occupied", padding="x" * (62000 - self.book.size("A")))
        self.assertEqual(Owner(self.root).resume(self.grant), "budget")
        self.assertFalse(self.book.has("A2", "intent"))

    def test_oversized_orphan_cannot_hide_from_storage_accounting(self):
        staging = self.book.store / "stage-2"
        staging.mkdir(mode=0o700)
        create_file(staging / "progress", b"x" * 4096)
        a = Owner(self.root).status()["A"]
        self.assertIsNone(a["remaining"]["storage_bytes"])
        self.assertEqual(a["next"], "quarantine")
        self.assertEqual(Owner(self.root).resume(self.grant), "invalid")
        self.assertFalse(self.book.has("A2", "intent"))


class CopiedRecords(unittest.TestCase):
    def test_every_schedule_survives_removal(self):
        self.assertEqual(set(CASES), check.CASES)
        self.assertEqual(SAMPLES, check.SAMPLES)
        schedules = [(case, row) for case in CASES for row in FIXTURE["configurations"]]
        self.assertTrue(set(SAMPLES) <= set(schedules))
        with tempfile.TemporaryDirectory() as temp:
            copy = Path(temp)
            shutil.copyfile(HERE / "fixture.json", copy / "fixture.json")
            for case, row in schedules:
                with self.subTest(case=case, row=row):
                    with tempfile.TemporaryDirectory() as original:
                        book = run(Path(original), case, row)
                        raw = export(book)
                        source = Path(original) / "record.jsonl"
                        create_file(source, raw)
                        path = copy / f"{row}-{case}.jsonl"
                        shutil.copyfile(source, path)
                        expected = check.Audit(raw, FIXTURE_BYTES, case, row).replay()
                    self.assertFalse(Path(original).exists())
                    fixture = (copy / "fixture.json").read_bytes()
                    replay = check.Audit(path.read_bytes(), fixture, case, row)
                    self.assertEqual(replay.replay(), expected)
                    self.assertEqual(path.read_bytes(), raw)
                    if (case, row) in SAMPLES:
                        self.assertEqual(raw, (HERE / "evidence" / path.name).read_bytes())
                    a = expected["A"]
                    if case in check.DAMAGED:
                        self.assertEqual((a["last_step"], a["possible_loss"], a["next"]),
                                         (1, "step-1", "quarantine"))
                    if case == "no-authority":
                        self.assertEqual((a["last_step"], a["possible_loss"], a["next"]),
                                         (1, "scratch", "request authority"))
                    if case in ("truncated", "corrupt-output", "late-output"):
                        self.assertEqual(replay.actions, dict(stop=1, remove=3, dispatch=1, release=2))
                        self.assertEqual(a["reservations"], ["A2"])
                        self.assertEqual(a["next"], "reconcile A2")
                    if case == "reused":
                        self.assertEqual(replay.actions, {})
                        self.assertEqual(expected["A"]["reservations"], ["A1"])
                    if case in ("refresh-limit", "refresh-over"):
                        target = 2**33 + int(case == "refresh-over")
                        self.assertEqual(a["account"]["storage_peak"], target)
                    if case == "refresh-over":
                        self.assertEqual((a["next"], a["reservations"]), ("hold budget", ["A1"]))
                        self.assertEqual(replay.actions, dict(stop=1, remove=1))
                        self.assertEqual(replay.entries, {"step-1": 1})
                    if case in ("success", "lost-ack", "interrupted-update", "refresh-limit",
                                "exact-receipt", "competing-ab", "competing-ba", "late-first",
                                "late-last", "exit-first"):
                        self.assertEqual(replay.actions, dict(stop=1, remove=3, dispatch=1, release=3))
                        self.assertEqual(replay.entries, {"step-1": 1, "step-2": 1, "B-done": 1})
                        self.assertEqual(set(replay.accepted), {"A", "B"})
                        self.assertEqual(expected["A"]["remaining"]["cpu_s"], 17)
                    elif case != "reused":
                        self.assertNotIn("A", replay.accepted)
            print(f"{len(CASES)} schedules, {len(schedules)} copies, {len(SAMPLES)} saved records")

    def test_replay_is_independent_of_record_order_and_reader_count(self):
        def replay(pair):
            case, row = pair
            raw = (HERE / "evidence" / f"{row}-{case}.jsonl").read_bytes()
            return pair, check.Audit(raw, FIXTURE_BYTES, case, row).replay()

        sequential = dict(map(replay, SAMPLES))
        with ThreadPoolExecutor(max_workers=3) as readers:
            self.assertEqual(dict(readers.map(replay, reversed(SAMPLES))), sequential)

    def test_name_only_stop_would_hit_b_and_even_refused_calls_are_visible(self):
        for row in ("msb-mac", "tokimo-ch"):
            for rejected in (False, True):
                with self.subTest(row=row, rejected=rejected), tempfile.TemporaryDirectory() as temp:
                    root = Path(temp)
                    book = Journal.create(root, row, "reused")
                    runtime = Double(book)
                    Owner(root).start("A1", reply="lost")
                    Owner(root).start("B1")
                    runtime.lookup()
                    runtime.witness("before")
                    runtime.observe("A1", "recovery", cause="reused")
                    lookup = book.last("A1", "live", "observer")["identity"]
                    applied = runtime.request("B1" if not rejected else "A1", "stop", lookup)
                    self.assertEqual(applied, not rejected)
                    self.assertEqual(book.events()[-1]["source"], "action")
                    for _ in range(2):
                        Owner(root).retire("A1")
                    self.assertEqual(runtime.witness("after")["running"], rejected)
                    with self.assertRaisesRegex(ValueError, "expected owner A1 hold"):
                        check.Audit(export(book), FIXTURE_BYTES, "reused", row).replay()

    def test_reject_edits_even_with_repaired_sequence_and_byte_counts(self):
        sample = (HERE / "evidence/msb-mac-success.jsonl").read_bytes()
        cases = ("native", "start", "fixture", "backend", "baseline", "deadline", "cpu", "usage",
                 "missing-receipt", "missing-entry", "duplicate-entry", "reordered", "release",
                 "missing-proof", "authority", "foreign", "checkpoint", "ack", "unapproved-file",
                 "wrong-output", "missing-exit", "sibling", "status", "duplicate-result", "extra")
        for case in cases:
            with self.subTest(case=case):
                header, *events, footer = map(json.loads, sample.splitlines())

                def index(kind, who="A1"):
                    return next(i for i, e in enumerate(events)
                                if e["attempt"] == who and e["event"] == kind)

                def data(kind, who="A1"):
                    return events[index(kind, who)]["data"]

                if case == "native":
                    header["provider"] = header["runtime"] = "native"
                elif case == "start":
                    header["starts"] = False
                elif case == "fixture":
                    header["fixture"] = "replacement"
                elif case == "backend":
                    data("live")["identity"]["backend"] = "other"
                elif case == "baseline":
                    data("freeze")["baseline"] = data("freeze", "B1")["baseline"]
                elif case in ("deadline", "cpu"):
                    for kind in ("intent", "dispatch"):
                        data(kind, "A2")["budget"].update(
                            {"deadline": 69} if case == "deadline" else {"cpu_s": 23})
                elif case == "usage":
                    events.pop(next(i for i, e in enumerate(events) if e["event"] == "usage"
                                    and e["data"]["final"]))
                elif case in ("missing-receipt", "missing-entry", "missing-proof", "release"):
                    kind = {"missing-receipt": "live", "missing-entry": "entry",
                            "missing-proof": "group-empty", "release": "release"}[case]
                    events.pop(index(kind))
                elif case in ("duplicate-entry", "duplicate-result"):
                    i = index("entry") if case == "duplicate-entry" else index("accepted", "A2")
                    events.insert(i, events[i].copy())
                elif case in ("reordered", "ack"):
                    i, j = (index("commit"), index("ack")) if case == "ack" else (
                        index("intent", "A2"), index("dispatch", "A2"))
                    events[i], events[j] = events[j], events[i]
                elif case == "authority":
                    data("authority", "A2")["grant"]["next_step"] = 1
                elif case == "foreign":
                    data("approve")["manifest"]["source"] = "B1"
                elif case == "checkpoint":
                    footer["files"]["1"]["progress"]["sha256"] = "0" * 64
                elif case == "unapproved-file":
                    data("staged", "A2")["inputs"]["draft"] = {}
                elif case == "wrong-output":
                    data("capture", "A2")["stdout"] = "A\nstep-1\nstep-3\n"
                elif case == "missing-exit":
                    events.pop(index("leader-exit", "A2"))
                elif case == "sibling":
                    data("witness-after", "B1")["running"] = False
                elif case == "status":
                    footer["status"]["A"]["account"]["tasks"] = 0
                elif case == "extra":
                    data("ack")["unknown"] = True
                edited = renumber(header, events, footer)
                self.assertNotEqual(edited, sample)
                with self.assertRaises(ValueError):
                    check.Audit(edited, FIXTURE_BYTES, "success", "msb-mac").replay()
        print(f"{len(cases)} altered records rejected")

    def test_refresh_replay_rejects_lower_peaks_and_even_refused_dispatches(self):
        allowed = sample("refresh-limit", "msb-mac")
        dispatch = next(e for e in map(json.loads, allowed.splitlines())
                        if e.get("attempt") == "A2" and e["event"] == "dispatch")
        over = sample("refresh-over", "msb-mac")
        for case, raw in (("refresh-limit", allowed), ("refresh-over", over)):
            edits = ["peak", "missing", "stale", "workspace"]
            if case == "refresh-over":
                edits.extend(("dispatch", "refused"))
            for edit in edits:
                with self.subTest(case=case, edit=edit):
                    header, *events, footer = map(json.loads, raw.splitlines())
                    pressure = next(e["data"] for e in events if e["event"] == "disk-pressure")
                    if edit == "peak":
                        footer["status"]["A"]["account"]["storage_peak"] -= 1
                        expected = "checkpoint inventory and operator status"
                    elif edit in ("missing", "stale", "workspace"):
                        if edit == "missing":
                            del pressure["checkpoint_bytes"]
                        if edit == "workspace":
                            pressure["workspace_bytes"] -= 1
                        if edit == "stale":
                            old = next(e for e in events if e["event"] == "checkpoint-size")
                            pressure["checkpoint_bytes"] = old["data"]["bytes"]
                        expected = "observer A1 disk-pressure"
                    else:
                        data = dispatch["data"] | {"applied": edit == "dispatch"}
                        events.insert(-1, dispatch | {"data": data})
                        expected = "owner A2 hold"
                    edited = renumber(header, events, footer)
                    self.assertNotEqual(edited, raw)
                    with self.assertRaisesRegex(ValueError, "expected " + expected):
                        check.Audit(edited, FIXTURE_BYTES, case, "msb-mac").replay()

    def test_ambiguous_delivery_and_inputs_are_not_editable(self):
        raw = (HERE / "evidence/tokimo-ch-delivery-lost.jsonl").read_bytes()
        for edited in (raw[:-1], raw + b"{}\n", raw.replace(b'"lost"', b'"none"'),
                       raw.replace(b'"reservations":["A1"]', b'"reservations":[]'), b"x" * 150000):
            with self.assertRaises(ValueError):
                check.Audit(edited, FIXTURE_BYTES, "delivery-lost", "tokimo-ch").replay()
        with self.assertRaises(ValueError):
            check.Audit(raw, FIXTURE_BYTES.replace(b"step-1", b"step-9"), "delivery-lost", "tokimo-ch")


if __name__ == "__main__":
    unittest.main()
