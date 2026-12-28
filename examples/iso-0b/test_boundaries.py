"""Direct owner controls, including cold reopens without any driver repair."""

import json
import os
import tempfile
import threading
import unittest
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from unittest.mock import patch

import checkpoint
from doubles import Double
from journal import Journal
from owner import Owner
from rehearsal import CUTS, damage, finish, requests, retire_first, save, startup


class Boundaries(unittest.TestCase):
    def setup_pair(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.book = Journal.create(self.root, "msb-mac", "success")
        self.runtime = Double(self.book)
        startup(self.book, "success")
        save(self.book, "success")

    def actions(self, attempt, kind):
        return sum(e["source"] == "action" and e["attempt"] == attempt and e["event"] == kind
                   for e in self.book.events())

    def test_raw_reopen_at_every_update_boundary(self):
        for cut in CUTS:
            with self.subTest(cut=cut):
                self.setup_pair()
                error = OSError if cut == "sync-error" else checkpoint.Interrupted
                with self.assertRaises(error):
                    Owner(self.root).checkpoint(cut)
                before = self.book.events()
                size = sum(p.stat().st_size for p in self.book.store.glob("*/*"))
                a = Owner(self.root).status()["A"]
                self.assertEqual(a["account"]["checkpoint_bytes"], size)
                self.assertEqual(a["remaining"]["storage_bytes"], 2**33 - 65536 - 24 - size)
                self.assertEqual(checkpoint.restore(Journal(self.root)), b"step-1\n")
                self.assertEqual(Journal(self.root).events(), before)
                expected = 2 if cut == "lost-ack" else 1
                self.assertEqual(self.book.last("A1", "commit")["generation"], expected)
                retire_first(self.book, "success")
                grant, dispatched = requests(self.book, "success")
                self.assertTrue(dispatched)
                self.assertEqual(Owner(self.root).resume(grant), "duplicate")
                self.assertEqual(self.actions("A2", "dispatch"), 1)
                budget = self.book.last("A2", "intent")["budget"]
                self.assertEqual(budget["storage_bytes"], 2**33 - 65536 - size)

    def test_real_sync_order_including_both_directories(self):
        self.setup_pair()
        operations = []
        sync, rename = os.fsync, Path.rename
        staging, store = self.book.store / "stage-2", self.book.store
        owner = self.book.path("A", "owner")

        def trace_sync(fd):
            sync(fd)
            for path in (staging / "progress", staging / "manifest", staging, store, owner):
                if path.exists() and os.path.samestat(path.stat(), os.fstat(fd)):
                    if path == owner:
                        last = json.loads(owner.read_bytes().splitlines()[-1])
                        operations.append(last["event"])
                    else:
                        operations.append(path.name)

        def trace_rename(source, target):
            result = rename(source, target)
            operations.append("rename")
            return result

        with patch("os.fsync", trace_sync), patch.object(Path, "rename", trace_rename):
            Owner(self.root).checkpoint()
        self.assertEqual(operations, ["approve", "progress", "manifest", "stage-2", "rename",
                                      "checkpoints", "commit", "ack"])

    def test_remaining_cpu_must_include_the_last_second_of_cleanup(self):
        for remaining in (1, 3, 4):
            with self.subTest(remaining=remaining):
                self.setup_pair()
                self.runtime.usage("A1", 21 - remaining)
                retire_first(self.book, "success")
                _, started = requests(self.book, "success")
                self.assertEqual(started, remaining == 4)
                self.assertEqual(self.actions("A2", "dispatch"), int(started))
                if started:
                    finish(self.book, "A2", "success")
                    a = Owner(self.root).status()["A"]
                    self.assertIsNotNone(a["accepted"])
                    self.assertEqual(a["remaining"]["cpu_s"], 0)

    def test_stale_cleanup_proofs_and_pending_sibling_stop(self):
        for case in ("live-again", "early-storage", "sibling-stopping", "early-witness"):
            with self.subTest(case=case):
                self.setup_pair()
                runtime = self.runtime
                runtime.witness("before")
                if case == "live-again":
                    runtime.storage("A1")
                    runtime.empty("A1")
                    runtime.receipt("A1")
                if case == "early-witness":
                    runtime.witness("after")
                Owner(self.root).retire("A1")
                runtime.exit("A1", None, 8)
                if case == "early-storage":
                    runtime.storage("A1")
                if case != "live-again":
                    runtime.empty("A1")
                runtime.usage("A1", 2, final=True, at=9)
                if case in ("early-witness", "sibling-stopping"):
                    runtime.storage("A1")
                if case == "sibling-stopping":
                    Owner(self.root).retire("B1")
                Owner(self.root).retire("A1")
                if case != "early-witness":
                    self.assertEqual(self.actions("A1", "remove"), 0)
                    self.assertEqual(self.actions("A1", "release"), 0)
                    self.assertTrue((self.book.work / "A1").is_dir())
                    runtime.witness("after")
                self.assertFalse(requests(self.book, "success")[1])
                self.assertEqual(self.actions("A2", "dispatch"), 0)

    def test_final_usage_must_survive_until_settlement_and_acceptance(self):
        for case in ("premature", "before-release", "after-release", "overrun"):
            for attempt in ("A1", "A2"):
                with self.subTest(case=case, attempt=attempt):
                    self.setup_pair()
                    runtime = self.runtime
                    if attempt == "A1":
                        runtime.witness("before")
                    else:
                        retire_first(self.book, "success")
                        requests(self.book, "success")
                        runtime.enter("A2")
                        runtime.capture("A2", 12)
                    if case == "premature":
                        runtime.usage(attempt, 2, final=True)
                    if attempt == "A1":
                        Owner(self.root).retire("A1")
                        runtime.exit("A1", None, 8)
                    else:
                        runtime.exit("A2", 0, 12)
                    runtime.empty(attempt)
                    runtime.storage(attempt)
                    if case != "premature":
                        runtime.usage(attempt, 30 if case == "overrun" else 2, final=True)
                    if case == "before-release":
                        runtime.observe(attempt, "usage-lost")
                    Owner(self.root).retire(attempt)
                    if case == "after-release":
                        runtime.observe(attempt, "usage-lost")
                    self.assertEqual(self.actions(attempt, "release"), int(case == "after-release"))
                    if attempt == "A1":
                        runtime.witness("after")
                        self.assertFalse(requests(self.book, "success")[1])
                    else:
                        self.assertNotEqual(Owner(self.root).terminal("A2"), "accepted")
                    self.assertIsNone(Owner(self.root).status()["A"]["accepted"])

    def test_assignment_changes_between_a2_intent_and_dispatch(self):
        for event, reason in (("changed-bytes", "invalid"), ("cancel", "cancelled"),
                              ("usage-lost", "usage")):
            with self.subTest(event=event):
                self.setup_pair()
                retire_first(self.book, "success")
                grant = dict(assignment="task-A", checkpoint=self.book.last("A1", "commit")["digest"],
                             next_step=2, authority="synthetic-continuation")

                def interrupt():
                    if event == "changed-bytes":
                        damage(self.book, event)
                    else:
                        self.runtime.observe("A2", event)

                self.assertEqual(Owner(self.root).resume(grant, after_intent=interrupt), reason)
                self.assertEqual(self.actions("A2", "dispatch"), 0)
                self.assertEqual(Owner(self.root).outstanding("A"), ["A2"])
                self.assertEqual(Owner(self.root).resume(grant), "duplicate")

    def test_simultaneous_terminal_writers_share_one_sequence(self):
        self.setup_pair()
        retire_first(self.book, "success")
        requests(self.book, "success")
        with patch.object(Owner, "terminal", return_value="deferred"):
            finish(self.book, "A2", "success")
            finish(self.book, "B1", "success")

        barrier = threading.Barrier(2)
        append = Journal.record

        def together(book, source, attempt, event, **data):
            if event == "accepted":
                barrier.wait(timeout=10)
            return append(book, source, attempt, event, **data)

        def deliver(attempt):
            return Owner(self.root).terminal(attempt)

        with patch.object(Journal, "record", together), ThreadPoolExecutor(max_workers=2) as pool:
            self.assertEqual(list(pool.map(deliver, ("A2", "B1"))), ["accepted", "accepted"])
        status = Owner(self.root).status()
        for agent, attempt in (("A", "A2"), ("B", "B1")):
            self.assertIsNotNone(status[agent]["accepted"])
            self.assertEqual(deliver(attempt), "duplicate")
        self.assertEqual(sum(e["event"] == "accepted" for e in self.book.events()), 2)


if __name__ == "__main__":
    unittest.main()
