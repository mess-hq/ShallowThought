"""Cold recovery controls for simultaneous workspace, checkpoint and pressure charges."""

import fcntl
import tempfile
import unittest
from concurrent.futures import ThreadPoolExecutor
from itertools import product
from pathlib import Path
from threading import Event
from unittest.mock import patch

import checkpoint
from account import totals
from doubles import Double
from journal import FIXTURE, LIMIT, Journal
from owner import Owner
from rehearsal import damage, finish, requests, retire_first, save, startup


CUTS = ("partial", "sync-stage", "rename", "sync-parent", "lost-ack")


def length(directory):
    return sum(p.stat().st_size for p in directory.rglob("*") if p.is_file())


def files(root):
    return {p.relative_to(root): (p.stat().st_mtime_ns, p.read_bytes() if p.is_file() else None)
            for p in root.rglob("*")}


def authority(book):
    return dict(assignment="task-A", checkpoint=book.last("A1", "commit")["digest"],
                next_step=2, authority="synthetic-continuation")


class StoragePeak(unittest.TestCase):
    def first(self, root, row="msb-mac"):
        book = Journal.create(root, row, "success")
        startup(book, "success")
        save(book, "success")
        return book

    def interrupt(self, root, cut):
        with self.assertRaisesRegex(checkpoint.Interrupted, f"^{cut}$"):
            Owner(root).checkpoint(cut)
        book = Journal(root)
        self.assertEqual(book.last("A1", "commit")["generation"], 2 if cut == "lost-ack" else 1)
        self.assertEqual(book.last("A1", "ack")["generation"], 1)
        return book

    def pulse(self, book, delta, poll):
        target = 2**33 + delta
        retained = length(book.store)
        work = length(book.work / "A1")
        self.assertEqual((LIMIT["journal_bytes"], work), (65536, 24))
        Double(book).observe("A1", "disk-pressure", bytes=target - 65536 - work - retained)
        if poll:
            before = files(book.root)
            for _ in range(2):
                a = Owner(book.root).status()["A"]
                self.assertEqual(a["account"]["storage_peak"], target)
                self.assertEqual(a["account"]["checkpoint_bytes"], retained)
            self.assertEqual(files(book.root), before)
        Double(Journal(book.root)).observe("A1", "disk-pressure", bytes=0)
        cold = Journal(book.root)
        self.assertEqual(totals(cold.events(), "A")["storage_peak"], target)
        a = Owner(book.root).status()["A"]
        self.assertEqual(a["account"]["storage_peak"], target)
        self.assertEqual(a["remaining"]["storage_bytes"], 2**33 - 65536 - work - retained)

    def recover(self, root, delta):
        allowed = delta == 0
        book = Journal(root)
        retained = length(book.store)
        self.assertEqual(checkpoint.restore(book), b"step-1\n")
        sentinel = book.work / "B1" / "scratch" / "sentinel"
        sibling = (book.last("B1", "live", "observer"), sentinel.read_bytes())
        retire_first(book, "success")
        self.assertFalse((book.work / "A1").exists())
        self.assertEqual(book.last("B1", "witness-before", "observer"),
                         book.last("B1", "witness-after", "observer"))
        a = Owner(root).status()["A"]
        self.assertEqual(a["account"]["storage_peak"], 2**33 + delta)
        self.assertEqual(a["account"]["removed_bytes"], 24)
        self.assertEqual(a["reservations"], [] if allowed else ["A1"])
        self.assertEqual(a["next"], "request authority" if allowed else "hold budget")
        grant, sent = requests(Journal(root), "success")
        self.assertEqual(sent, allowed)
        self.assertEqual(book.has("A2", "intent"), allowed)
        if sent:
            budget = book.last("A2", "intent")["budget"]
            self.assertEqual((budget["storage_bytes"], budget["deadline"], budget["cpu_s"]),
                             (2**33 - 65536 - retained, 60, 21))
            finish(Journal(root), "A2", "success")
        for _ in range(2):
            self.assertEqual(Owner(root).retire("A1"), "Confirmed" if allowed else "budget")
            self.assertEqual(Owner(root).resume(grant), "duplicate" if allowed else "budget")
            a = Owner(root).status()["A"]
            self.assertEqual(a["account"]["storage_peak"], 2**33 + delta)
            self.assertEqual(a["next"], "done" if allowed else "hold budget")
            self.assertEqual(bool(a["accepted"]), allowed)
        rows = Journal(root).events()
        actions = [(e["attempt"], e["event"]) for e in rows if e["source"] == "action"]
        self.assertEqual(actions.count(("A1", "remove")), 1)
        self.assertEqual(actions.count(("A1", "release")), int(allowed))
        # A refused dispatch is still a request. Never filter on "applied".
        self.assertEqual(actions.count(("A2", "dispatch")), int(allowed))
        self.assertEqual(sum(e["event"] == "entry" and e["data"]["step"] == "step-1"
                             for e in rows), 1)
        self.assertEqual(sum(e["event"] == "entry" and e["data"]["step"] == "step-2"
                             for e in rows), int(allowed))
        self.assertEqual(sum(e["attempt"] == "A2" and e["event"] == "accepted"
                             for e in rows), int(allowed))
        self.assertTrue(Double(book).running("B1"))
        self.assertEqual((book.last("B1", "live", "observer"), sentinel.read_bytes()), sibling)

    def test_interrupted_refresh_with_and_without_polling(self):
        for cut, delta, poll in product(CUTS, (0, 1), (False, True)):
            case = self.subTest(cut=cut, delta=delta, poll=poll)
            with case, tempfile.TemporaryDirectory() as temp:
                root = Path(temp)
                self.first(root)
                self.pulse(self.interrupt(root, cut), delta, poll)
                self.recover(root, delta)

    def test_pressure_cleared_before_refresh_never_overlaps_new_files(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            self.pulse(self.first(root), 0, False)
            self.interrupt(root, "rename")
            self.recover(root, 0)

    def assert_writer_blocked(self, book):
        lock = book.sequence(fcntl.LOCK_EX | fcntl.LOCK_NB)
        with self.assertRaises(BlockingIOError), lock:
            pass

    def test_pressure_cannot_split_the_draft_write_from_its_receipt(self):
        for delta in (0, 1):
            with self.subTest(delta=delta), tempfile.TemporaryDirectory() as temp:
                root = Path(temp)
                book = Journal.create(root, "msb-mac", "success")
                startup(book, "success")
                writer = Double(book)
                reader = Journal(root)
                written, proceed = Event(), Event()
                original = writer.observe

                def pause(attempt, event, **data):
                    if event == "scratch-write":
                        written.set()
                        self.assertTrue(proceed.wait(10))
                    return original(attempt, event, **data)

                with patch.object(writer, "observe", pause), ThreadPoolExecutor(1) as pool:
                    pending = pool.submit(writer.enter, "A1")
                    try:
                        self.assertTrue(written.wait(10))
                        work = length(reader.work / "A1")
                        self.assertEqual(work, 24)
                        # The second writer must contend before the receipt is visible.
                        self.assert_writer_blocked(reader)
                    finally:
                        proceed.set()
                    amount = 2**33 + delta - 65536 - work
                    Double(reader).observe("A1", "disk-pressure", bytes=amount)
                    Double(reader).observe("A1", "disk-pressure", bytes=0)
                    pending.result()

                writer.capture("A1", 7)
                writer.usage("A1", 7)
                self.assertEqual(totals(reader.events(), "A")["storage_peak"], 2**33 + delta)
                if delta:
                    with self.assertRaisesRegex(ValueError, "invalid storage"):
                        Owner(root).checkpoint()
                    self.assertFalse(book.has("A1", "approve"))
                    retire_first(reader, "success")
                    self.assertFalse(requests(reader, "success")[1])
                    self.assertFalse(book.has("A2", "dispatch", "action"))
                else:
                    Owner(root).checkpoint()
                    self.interrupt(root, "rename")
                    self.recover(root, 0)

    def test_pressure_that_clears_before_the_draft_does_not_overlap_it(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            book = Journal.create(root, "msb-mac", "success")
            startup(book, "success")
            room = 2**33 - 65536 - length(book.work / "A1")
            Double(book).observe("A1", "disk-pressure", bytes=room)
            Double(book).observe("A1", "disk-pressure", bytes=0)
            save(book, "success")
            self.interrupt(root, "rename")
            self.recover(root, 0)

    def test_interrupted_draft_without_a_receipt_has_no_storage_allowance(self):
        for before in (False, True):
            with self.subTest(before=before), tempfile.TemporaryDirectory() as temp:
                self.lose_draft(Path(temp), before)

    def lose_draft(self, root, before):
        book = Journal.create(root, "msb-mac", "success")
        startup(book, "success")
        runtime = Double(book)
        original = runtime.observe

        def lose_receipt(attempt, event, **data):
            if event == "scratch-write":
                raise OSError("lost scratch receipt")
            return original(attempt, event, **data)

        pressure = 2**33 + 1 - 65536 - 24
        if before:
            runtime.observe("A1", "disk-pressure", bytes=pressure)
        failure = self.assertRaisesRegex(OSError, "lost scratch receipt")
        with patch.object(runtime, "observe", lose_receipt), failure:
            runtime.enter("A1")
        runtime.capture("A1", 7)
        runtime.usage("A1", 7)
        self.assertEqual(length(book.work / "A1"), 24)
        if not before:
            Double(Journal(root)).observe("A1", "disk-pressure", bytes=pressure)
        self.held_peak(book, "A1", 2**33 + 1)
        Double(Journal(root)).observe("A1", "disk-pressure", bytes=0)
        self.held_peak(book, "A1", 2**33 + 1)
        # A late receipt cannot establish the workspace size during the gap.
        runtime.observe("A1", "scratch-write", bytes=11)
        self.held_peak(book, "A1", 2**33 + 1)
        with self.assertRaisesRegex(ValueError, "invalid storage"):
            Owner(root).checkpoint()
        self.assertFalse(book.has("A1", "approve"))

    def held_peak(self, book, attempt, peak):
        before = files(book.root)
        for _ in range(2):
            view = Owner(book.root).status()[attempt[0]]
            self.assertEqual(view["account"]["storage_peak"], peak)
            self.assertIsNone(view["remaining"]["storage_bytes"])
            self.assertEqual(view["reservations"], [attempt])
            self.assertIsNone(view["accepted"])
        self.assertEqual(files(book.root), before)

    def test_missing_or_late_staging_receipt_never_authorizes_work_or_acceptance(self):
        for attempt, late, over in product(("A1", "A2", "B1"), (False, True), (False, True)):
            case = self.subTest(attempt=attempt, late=late, over=over)
            with case, tempfile.TemporaryDirectory() as temp:
                self.interrupt_staging(Path(temp), attempt, late, over)

    def lose_staging(self, root, attempt, before=False):
        if attempt == "A2":
            book = self.first(root)
            if before:
                book = self.interrupt(root, "rename")
            retire_first(book, "success")
        else:
            book = Journal.create(root, "msb-mac", "success")
            if attempt == "A1":
                Owner(root).start("B1")
        if before:
            required = {"A1": 24, "A2": 20, "B1": 13}[attempt]
            amount = 2**33 - 65536 - length(book.store) - required
            Double(book).observe(attempt, "disk-pressure", bytes=amount)
        owner = Owner(root)
        receipt = {}

        def lose_receipt(who, event, **data):
            self.assertEqual((who, event), (attempt, "staged"))
            receipt.update(data)
            raise OSError("lost staging receipt")

        failure = self.assertRaisesRegex(OSError, "lost staging receipt")
        with patch.object(owner.runtime, "observe", lose_receipt), failure:
            if attempt == "A2":
                owner.resume(authority(book))
            else:
                owner.start(attempt)
        return book, receipt

    def interrupt_staging(self, root, attempt, late, over):
        book, receipt = self.lose_staging(root, attempt)
        runtime = Double(Journal(root))
        if over:
            size = length(book.work / attempt) + length(book.store)
            runtime.observe(attempt, "disk-pressure", bytes=2**33 + 1 - 65536 - size)
            runtime.observe(attempt, "disk-pressure", bytes=0)
        runtime.receipt(attempt)
        if late:
            runtime.observe(attempt, "staged", **receipt)
        status = Owner(root).status()[attempt[0]]
        if over:
            self.assertEqual(status["account"]["storage_peak"], 2**33 + 1)
        self.assertIsNone(status["remaining"]["storage_bytes"])
        if attempt == "A1":
            with self.assertRaisesRegex(ValueError, "invalid storage"):
                save(book, "success")
            self.assertFalse(book.has("A1", "approve"))
            retire_first(book, "success")
            self.assertFalse(requests(book, "success")[1])
            self.assertFalse(book.has("A2", "dispatch", "action"))
        else:
            finish(book, attempt, "success")
        self.assertTrue(book.has(attempt, "removed", "observer"))
        self.assertFalse(book.has(attempt, "release", "action"))
        self.assertFalse(book.has(attempt, "accepted"))

    def test_pressure_spanning_unconfirmed_staging_and_cleanup(self):
        cases = product(("A1", "A2", "B1"), ("before", "limit", "over"), (False, True))
        for attempt, timing, poll in cases:
            case = self.subTest(attempt=attempt, timing=timing, poll=poll)
            with case, tempfile.TemporaryDirectory() as temp:
                self.held_pressure(Path(temp), attempt, timing, poll)

    def held_pressure(self, root, attempt, timing, poll):
        book, receipt = self.lose_staging(root, attempt, timing == "before")
        runtime = Double(Journal(root))
        target = 2**33 + int(timing == "over")
        base = 65536 + length(book.store)
        staged = length(book.work / attempt)
        if timing != "before":
            amount = target - base - (24 if attempt == "A1" else staged)
            runtime.observe(attempt, "disk-pressure", bytes=amount)
        pressure = book.last(attempt, "disk-pressure", "observer")["bytes"]
        if poll:
            self.held_peak(book, attempt, base + staged + pressure)
        runtime.receipt(attempt)
        if attempt == "A1":
            with self.assertRaisesRegex(ValueError, "invalid storage"):
                save(book, "success")
            self.assertEqual(base + length(book.work / attempt) + pressure, target)
            if timing != "before":
                self.assertEqual(totals(book.events(), "A")["storage_peak"], target)
            if poll:
                self.held_peak(book, attempt, target)
            retire_first(book, "success")
            self.assertFalse(requests(book, "success")[1])
            self.assertFalse(book.has("A2", "dispatch", "action"))
        else:
            finish(book, attempt, "success")
        self.assertFalse((book.work / attempt).exists())
        removed = book.last(attempt, "removed", "observer")["bytes"]
        self.assertEqual(base + removed + pressure, target)
        self.assertEqual(totals(Journal(root).events(), attempt[0])["storage_peak"], target)
        if poll:
            self.held_peak(book, attempt, target)
        runtime.observe(attempt, "disk-pressure", bytes=0)
        self.held_peak(book, attempt, target)
        # The delayed receipt is evidence of the original files, never a new write.
        runtime.observe(attempt, "disk-pressure", bytes=target - base)
        runtime.observe(attempt, "staged", **receipt)
        runtime.observe(attempt, "disk-pressure", bytes=0)
        self.held_peak(book, attempt, target)
        self.assertFalse(book.has(attempt, "release", "action"))

    def test_unconfirmed_removal_never_adds_absent_files_to_later_pressure(self):
        for delta in (0, 1):
            with self.subTest(delta=delta), tempfile.TemporaryDirectory() as temp:
                root = Path(temp)
                self.first(root)
                book = self.interrupt(root, "rename")
                retire_first(book, "removal-lost")
                self.assertFalse((book.work / "A1").exists())
                target = 2**33 + delta
                amount = target - 65536 - length(book.store)
                Double(book).observe("A1", "disk-pressure", bytes=amount)
                self.held_peak(book, "A1", target)
                used = Owner(root).status()["A"]["account"]
                self.assertEqual((used["workspace_bytes"], used["removed_bytes"]), (24, 0))
                Double(book).observe("A1", "disk-pressure", bytes=0)
                self.held_peak(book, "A1", target)
                self.assertFalse(requests(book, "success")[1])
                self.assertFalse(book.has("A2", "dispatch", "action"))

    def stop_for_inventory(self, book):
        runtime = Double(book)
        runtime.witness("before")
        self.assertEqual(Owner(book.root).retire("A1"), "stop")
        runtime.exit("A1", None, 8)
        runtime.empty("A1")
        runtime.usage("A1", 2, final=True, at=9)
        return runtime

    def test_inventory_and_receipt_cannot_straddle_removal(self):
        timings = ("single", "early", "paused")
        cases = product(FIXTURE["configurations"], timings, (False, True), (0, 1))
        for row, timing, lost, delta in cases:
            case = self.subTest(row=row, timing=timing, lost=lost, delta=delta)
            with case, tempfile.TemporaryDirectory() as temp:
                root = Path(temp)
                self.first(root, row)
                self.inventory_race(self.interrupt(root, "rename"), timing, lost, delta)

    def paused_inventory(self, book):
        observer = Double(Journal(book.root))
        measure, observe = observer.owned_bytes, observer.observe
        measured, proceed = Event(), Event()

        def pause(attempt):
            count = measure(attempt)
            self.assertEqual(count, 24)
            measured.set()
            self.assertTrue(proceed.wait(10))
            return count

        def publish(*args, **data):
            # Locking only the read would still leave a gap before record().
            self.assert_writer_blocked(book)
            return observe(*args, **data)

        with (patch.object(observer, "owned_bytes", pause),
              patch.object(observer, "observe", publish), ThreadPoolExecutor(1) as pool):
            pending = pool.submit(observer.storage, "A1")
            try:
                self.assertTrue(measured.wait(10))
                # Removal and pressure both need this lock on a different handle.
                self.assert_writer_blocked(book)
            finally:
                proceed.set()
            pending.result(timeout=10)

    def inventory_race(self, book, timing, lost, delta):
        root = book.root
        sentinel = book.work / "B1" / "scratch" / "sentinel"
        sibling = (book.last("B1", "live", "observer"), sentinel.read_bytes())
        runtime = self.stop_for_inventory(book)
        start = len(book.events())
        runtime.storage("A1")
        if timing == "early":
            Double(Journal(root)).storage("A1")
        elif timing == "paused":
            self.paused_inventory(book)

        result = Owner(root).retire("A1", lose_reply=lost)
        self.assertEqual(result, "removal" if lost else "Confirmed")
        self.assertFalse((book.work / "A1").exists())
        self.assertEqual(runtime.witness("after"), book.last("B1", "witness-before", "observer"))
        # If removal wins, a fresh inspection cannot publish the old count.
        with self.assertRaises(FileNotFoundError):
            runtime.storage("A1")

        self.pressure_after_removal(book, lost, 2**33 + delta)
        rows = Journal(root).events()[start:]
        order = ["reclaimable"] * (1 if timing == "single" else 2) + ["remove-intent", "remove"]
        order += ["hold"] if lost else ["removed", "release-intent", "release", "released"]
        self.assertEqual([e["event"] for e in rows if e["attempt"] == "A1"],
                         order + ["disk-pressure", "disk-pressure"])
        self.recover_after_removal(root, start, lost, delta)
        self.assertTrue(runtime.running("B1"))
        self.assertEqual((book.last("B1", "live", "observer"), sentinel.read_bytes()), sibling)

    def pressure_after_removal(self, book, lost, peak):
        root = book.root
        retained = length(book.store)
        for pressure in (peak - 65536 - retained, 0):
            Double(book).observe("A1", "disk-pressure", bytes=pressure)
            reading = book.last("A1", "disk-pressure", "observer")
            self.assertEqual(reading["workspace_bytes"], 0)
            self.assertEqual(reading["checkpoint_bytes"], retained)
            before = files(root)
            for _ in range(2):
                a = Owner(root).status()["A"]
                self.assertEqual(a["state"], "Unknown" if lost else "Confirmed")
                self.assertEqual(a["reservations"], ["A1"] if lost else [])
                used = a["account"]
                self.assertEqual(used["storage_peak"], peak)
                self.assertEqual((used["workspace_bytes"], used["removed_bytes"]),
                                 (24, 0) if lost else (0, 24))
                if lost:
                    self.assertIsNone(a["remaining"]["storage_bytes"])
            self.assertEqual(files(root), before)

        self.assertEqual(totals(Journal(root).events(), "A")["storage_peak"], peak)

    def recover_after_removal(self, root, start, lost, delta):
        allowed = not lost and delta == 0
        grant, sent = requests(Journal(root), "success")
        self.assertEqual(sent, allowed)
        if sent:
            finish(Journal(root), "A2", "success")
        reason = "cleanup" if lost else "budget"
        for _ in range(2):
            self.assertEqual(Owner(root).retire("A1"), "removal" if lost else "Confirmed")
            self.assertEqual(Owner(root).resume(grant), "duplicate" if allowed else reason)
            if sent:
                self.assertEqual(Owner(root).terminal("A2"), "duplicate")
            a = Owner(root).status()["A"]
            self.assertEqual(a["account"]["storage_peak"], 2**33 + delta)
            self.assertEqual(bool(a["accepted"]), allowed)
            self.assertEqual(a["reservations"], ["A1"] if lost else [])
            self.assertEqual(a["state"], "Unknown" if lost else "Confirmed")

        rows = Journal(root).events()[start:]
        actions = [(e["attempt"], e["event"]) for e in rows if e["source"] == "action"]
        expected = [("A1", "remove")]
        if not lost:
            expected.append(("A1", "release"))
        if allowed:
            expected.extend([("A2", "dispatch"), ("A2", "remove"), ("A2", "release")])
        self.assertEqual(actions, expected)
        entries = [(e["attempt"], e["data"]["step"]) for e in rows if e["event"] == "entry"]
        accepted = [e["attempt"] for e in rows if e["event"] == "accepted"]
        self.assertEqual(entries, [("A2", "step-2")] if allowed else [])
        self.assertEqual(accepted, ["A2"] if allowed else [])

    def test_cold_status_cannot_block_inventory_or_removal(self):
        for operation in ("inventory", "removal"):
            with self.subTest(operation=operation), tempfile.TemporaryDirectory() as temp:
                root = Path(temp)
                self.first(root)
                book = self.interrupt(root, "rename")
                self.stop_for_inventory(book).storage("A1")
                self.cold_status(book, operation)

    def cold_status(self, book, operation):
        root = book.root
        reader = Owner(root)
        read = reader.book.plan
        paused, proceed = Event(), Event()
        calls = 0

        def pause_on_cold_plan(agent):
            nonlocal calls
            plan = read(agent)
            calls += 1
            # Baseline reads the plan directly, then through the cold runtime.
            # Pause after the read so even a blocked writer can unwind on timeout.
            if calls == 2:
                paused.set()
                self.assertTrue(proceed.wait(10))
            return plan

        writer = Double(Journal(root)).storage if operation == "inventory" else Owner(root).retire
        start = len(book.events())
        with patch.object(reader.book, "plan", pause_on_cold_plan), ThreadPoolExecutor(2) as pool:
            view = pool.submit(reader.status)
            try:
                self.assertTrue(paused.wait(10))
                pool.submit(writer, "A1").result(timeout=5)
                after = files(root)
            finally:
                proceed.set()
            self.assertEqual(view.result(timeout=10), Owner(root).status())
        self.assertEqual(files(root), after)
        events = [e["event"] for e in book.events()[start:]]
        expected = ["remove-intent", "remove", "removed", "release-intent", "release", "released"]
        self.assertEqual(events, ["reclaimable"] if operation == "inventory" else expected)

    def test_foreign_inventory_after_a_valid_one_blocks_removal(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            book = self.first(root)
            self.stop_for_inventory(book).storage("A1")
            Double(Journal(root)).storage("A1", foreign=True)
            self.assertEqual(Owner(root).retire("A1"), "storage")
            self.assertFalse(book.has("A1", "remove", "action"))
            self.assertFalse(book.has("A1", "release", "action"))
            self.assertEqual(Owner(root).status()["A"]["reservations"], ["A1"])

    def test_incomplete_inventory_cannot_authorize_removal_or_release(self):
        for size in ({}, {"owned": None}, {"owned": False}, {"owned": -1}, {"owned": 24.0}):
            with self.subTest(size=size), tempfile.TemporaryDirectory() as temp:
                root = Path(temp)
                book = self.first(root)
                runtime = self.stop_for_inventory(book)
                runtime.observe("A1", "reclaimable", identity=runtime.identity("A1"),
                                mounts=0, **size)
                peak = 65536 + length(book.store) + length(book.work / "A1")
                self.held_peak(book, "A1", peak)
                self.assertEqual(Owner(root).retire("A1"), "storage")
                self.assertFalse(book.has("A1", "remove", "action"))
                # A valid inventory can authorize removal without repairing the gap.
                runtime.storage("A1")
                self.assertEqual(Owner(root).retire("A1"), "budget")
                self.assertTrue(book.has("A1", "removed", "observer"))
                self.assertFalse(book.has("A1", "release", "action"))
                runtime.witness("after")
                self.held_peak(book, "A1", peak)
                self.assertFalse(requests(book, "success")[1])
                self.assertFalse(book.has("A2", "dispatch", "action"))

    def test_first_pressure_decrease_after_a_cut_charges_the_previous_level(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            Double(self.first(root)).observe("A1", "disk-pressure", bytes=4096)
            book = self.interrupt(root, "partial")
            expected = 65536 + length(book.work / "A1") + length(book.store) + 4096
            Double(book).observe("A1", "disk-pressure", bytes=1)
            self.assertEqual(Owner(root).status()["A"]["account"]["storage_peak"], expected)

    def test_final_dispatch_check_uses_the_latest_pressure_and_authority(self):
        for change, expected in (("limit", "dispatched"), ("over", "budget"),
                                 ("cancel", "cancelled"), ("usage-lost", "usage"),
                                 ("changed-bytes", "invalid")):
            for at_lock in (False, True):
                case = self.subTest(change=change, at_lock=at_lock)
                with case, tempfile.TemporaryDirectory() as temp:
                    self.check_dispatch(Path(temp), change, expected, at_lock)

    def check_dispatch(self, root, change, expected, at_lock):
        self.first(root)
        book = self.interrupt(root, "rename")
        retire_first(book, "success")

        def observe():
            if change in ("limit", "over"):
                amount = 2**33 + int(change == "over") - 65536 - length(book.store)
                Double(Journal(root)).observe("A2", "disk-pressure", bytes=amount)
                Double(Journal(root)).observe("A2", "disk-pressure", bytes=0)
            elif change == "changed-bytes":
                damage(Journal(root), change)
            else:
                Double(Journal(root)).observe("A2", change)

        self.resume_once(book, observe, at_lock, expected)
        if change in ("limit", "over"):
            peak = Owner(root).status()["A"]["account"]["storage_peak"]
            self.assertEqual(peak, 2**33 + int(change == "over"))
        if change == "over":
            before = files(root)
            for _ in range(2):
                view = Owner(root).status()["A"]
                self.assertEqual((view["state"], view["reservations"]), ("Unknown", ["A2"]))
                self.assertEqual(view["next"], "hold budget")
            self.assertEqual(files(root), before)

    def test_pressure_decrease_cannot_cancel_or_enlarge_a_valid_reservation(self):
        timings = ("before", "after-intent", "at-lock", "never", "less", "insufficient", "clock")
        for cut, timing in product(CUTS, timings):
            with self.subTest(cut=cut, timing=timing), tempfile.TemporaryDirectory() as temp:
                self.decrease(Path(temp), cut, timing)

    def decrease(self, root, cut, timing):
        self.first(root)
        book = self.interrupt(root, cut)
        available = 2**33 - 65536 - length(book.store)
        workspace = length(book.work / "A1")
        pressure = available - workspace
        Double(book).observe("A1", "disk-pressure", bytes=pressure)
        retire_first(Journal(root), "success")

        def change():
            amount = {"less": pressure + 1, "insufficient": available - 19}.get(timing, 0)
            Double(Journal(root)).observe("A1", "disk-pressure", bytes=amount)
            if timing == "clock":
                Double(Journal(root)).observe("A1", "clock", at=10)

        if timing == "before":
            change()
        observe = None if timing in ("before", "never") else change
        expected = "budget" if timing in ("less", "insufficient", "clock") else "dispatched"
        self.resume_once(book, observe, timing == "at-lock", expected)
        budget = book.last("A2", "intent")["budget"]
        self.assertEqual(budget["storage_bytes"], available if timing == "before" else workspace)
        if expected == "dispatched":
            self.assertEqual(book.last("A2", "dispatch", "action")["budget"], budget)
        self.assertEqual(Owner(root).status()["A"]["account"]["storage_peak"], 2**33)

    def resume_once(self, book, observe, at_lock, expected):
        root = book.root
        owner, grant = Owner(root), authority(book)
        armed = Event()
        original = owner.book.sequence

        def before_lock(mode):
            if mode == fcntl.LOCK_EX and armed.is_set():
                armed.clear()
                observe()
            return original(mode)

        with patch.object(owner.book, "sequence", before_lock):
            result = owner.resume(grant, after_intent=armed.set if at_lock else observe)
        self.assertFalse(armed.is_set())
        self.assertEqual(result, expected)
        if result == "dispatched":
            finish(Journal(root), "A2", "success")
            self.assertIsNotNone(Owner(root).status()["A"]["accepted"])
        self.assertEqual(Owner(root).resume(grant), "duplicate")
        events = [e["event"] for e in book.events() if e["attempt"] == "A2"]
        for kind in ("dispatch", "entry", "accepted"):
            self.assertEqual(events.count(kind), int(expected == "dispatched"))

    def test_status_cannot_pair_old_pressure_with_a_later_refresh(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            book = self.first(root)
            room = 2**33 - 65536 - length(book.work / "A1") - length(book.store)
            Double(book).observe("A1", "disk-pressure", bytes=room)
            charged = checkpoint.charged

            def change_between_reads(reader, rows):
                if book.last("A1", "disk-pressure", "observer")["bytes"]:
                    Double(book).observe("A1", "disk-pressure", bytes=0)
                    self.interrupt(root, "rename")
                return charged(reader, rows)

            with patch.object(checkpoint, "charged", change_between_reads):
                a = Owner(root).status()["A"]
            self.assertEqual(a["account"]["storage_peak"], 2**33)
            self.assertEqual(a, Owner(root).status()["A"])

    def test_unmeasured_pressure_keeps_its_hold_but_allows_owned_removal(self):
        for repair_first in (False, True):
            with self.subTest(repair_first=repair_first), tempfile.TemporaryDirectory() as temp:
                root = Path(temp)
                self.first(root)
                book = self.interrupt(root, "rename")
                orphan = book.store / "2" / "progress"
                orphan.chmod(0o400)
                Double(book).observe("A1", "disk-pressure", bytes=1)
                if repair_first:
                    orphan.chmod(0o600)
                Double(book).observe("A1", "disk-pressure", bytes=0)
                retire_first(Journal(root), "success")
                orphan.chmod(0o600)
                self.assertTrue(book.has("A1", "removed", "observer"))
                self.assertFalse(book.has("A1", "release", "action"))
                self.assertFalse(requests(Journal(root), "success")[1])
                self.assertFalse(book.has("A2", "dispatch", "action"))
                a = Owner(root).status()["A"]
                self.assertEqual(a["reservations"], ["A1"])
                self.assertIsNone(a["remaining"]["storage_bytes"])


if __name__ == "__main__":
    unittest.main()
