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
import owner as owner_module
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

    def test_bad_capture_or_command_expiry_retains_reservation(self):
        for attempt in ("A1", "A2", "B1"):
            for case in ("corrupt", "truncated", "late", "timely"):
                if attempt == "A1" and case in ("corrupt", "truncated"):
                    continue  # The first capture was already approved at setup.
                with self.subTest(attempt=attempt, case=case):
                    self.setup_pair()
                    d = self.runtime
                    owner = Owner(self.root)
                    if attempt == "A1":
                        d.witness("before")
                        owner.retire(attempt)
                    else:
                        retire_first(self.book, "success")
                        if attempt == "A2":
                            requests(self.book, "success")
                        d.enter(attempt)
                    end = self.book.last(attempt, "intent")["budget"]["command_end"]
                    now = end + int(case == "late")
                    if attempt != "A1":
                        d.capture(attempt, now, corrupt=case == "corrupt", complete=case != "truncated")
                    d.exit(attempt, None if attempt == "A1" else 0, now)
                    d.empty(attempt)
                    d.storage(attempt)
                    d.usage(attempt, 2, final=True, at=now + 1)
                    owner.retire(attempt)
                    if attempt != "A1":
                        owner.terminal(attempt)
                    ok = case == "timely"
                    self.assertTrue(self.book.has(attempt, "removed", "observer"))
                    self.assertEqual(self.actions(attempt, "release"), int(ok))
                    self.assertEqual(owner.outstanding(attempt[0]), [] if ok else [attempt])
                    self.assertEqual(self.book.has(attempt, "accepted"), ok and attempt != "A1")

    def test_every_usage_delta_is_nonnegative_and_bound(self):
        for invalid in ({"cpu_s": -7}, {"cpu_s": True}, {"cpu_s": 1.5},
                        {"tasks": -1}, {"peak_bytes": False}, {"identity": None}):
            for final in (False, True):
                with self.subTest(invalid=invalid, final=final):
                    self.setup_pair()
                    d = self.runtime
                    d.witness("before")
                    Owner(self.root).retire("A1")
                    d.exit("A1", None, 8)
                    d.empty("A1")
                    usage = dict(cpu_s=2, peak_bytes=128, tasks=3, final=final,
                                 identity=d.identity("A1"))
                    usage.update(invalid)
                    if usage["identity"] is None:
                        usage["identity"] = d.identity("B1")
                    d.observe("A1", "usage", **usage)
                    if not final:
                        d.usage("A1", 2, final=True)
                    d.storage("A1")
                    Owner(self.root).retire("A1")
                    d.witness("after")
                    self.assertFalse(requests(self.book, "success")[1])
                    self.assertEqual(self.actions("A1", "release"), 0)
                    self.assertEqual(self.actions("A2", "dispatch"), 0)
                    a = Owner(self.root).status()["A"]
                    self.assertEqual(a["reservations"], ["A1"])
                    self.assertEqual(a["account"]["cpu_s"], 7 if final else 9)
                    self.assertIsNone(a["remaining"]["cpu_s"])

    def test_later_records_cannot_move_the_frozen_deadline(self):
        for source in ("observer", "action", "owner"):
            with self.subTest(source=source):
                self.setup_pair()
                retire_first(self.book, "success")
                finish(self.book, "B1", "success")
                self.runtime.observe("A1", "clock", at=60)
                plan = self.book.last("A1", "freeze") | {"deadline": 120}
                self.book.record(source, "A1", "freeze", **plan)
                a = Owner(self.root).status()["A"]
                self.assertEqual((a["account"]["deadline"], a["remaining"]["wall_s"]), (60, 0))
                self.assertEqual(a["next"], "hold budget")
                self.assertFalse(requests(self.book, "success")[1])
                self.assertFalse(self.book.has("A2", "intent"))
                self.assertEqual(self.actions("A2", "dispatch"), 0)

    def test_delayed_entry_invalidates_execution_proof_but_a_claim_does_not(self):
        for event in ("entry", "late-result"):
            for phase in ("before-release", "after-release"):
                with self.subTest(event=event, phase=phase):
                    self.setup_pair()
                    retire_first(self.book, "success")
                    requests(self.book, "success")
                    if phase == "before-release":
                        self.runtime.observe("A1", event, step="step-1")
                        finish(self.book, "A2", "success")
                    else:
                        with patch.object(Owner, "terminal", return_value="deferred"):
                            finish(self.book, "A2", "success")
                        self.assertEqual(self.actions("A2", "release"), 1)
                        self.runtime.observe("A1", event, step="step-1")
                        Owner(self.root).terminal("A2")
                    self.assertEqual(self.book.has("A2", "accepted"), event == "late-result")

    def test_lost_provider_reply_never_retries_or_refunds(self):
        self.setup_pair()
        Owner(self.root).provider()
        with self.assertRaisesRegex(ValueError, "no retry"):
            Owner(self.root).provider()
        retire_first(self.book, "success")
        for _ in range(2):
            self.assertFalse(requests(self.book, "success")[1])
            a = Owner(self.root).status()["A"]
            self.assertEqual(a["external"], ["external-1"])
            self.assertEqual(a["reservations"], ["A1"])
            self.assertEqual(a["remaining"]["cpu_s"], 21)
        self.assertEqual(self.actions("A1", "send"), 1)
        self.assertEqual(self.actions("A1", "release"), 0)
        self.assertEqual(self.actions("A2", "dispatch"), 0)

    def interleave(self, module, function, operation, change):
        # Stop exactly after validation has started, while the old prefix is in use.
        reached, resume = threading.Event(), threading.Event()
        original = getattr(module, function)

        def pause(*args, **kwargs):
            result = original(*args, **kwargs)
            if (not reached.is_set()
                    and (function != "restore" or self.book.has("A2", "intent"))):
                reached.set()
                self.assertTrue(resume.wait(10))
            return result

        with patch.object(module, function, pause), ThreadPoolExecutor(max_workers=1) as pool:
            pending = pool.submit(operation)
            try:
                self.assertTrue(reached.wait(10))
                change()
            finally:
                resume.set()
            return pending.result()

    def test_sibling_stop_during_inventory_vetoes_deletion(self):
        self.setup_pair()
        d = self.runtime
        d.witness("before")
        Owner(self.root).retire("A1")
        d.exit("A1", None, 8)
        d.empty("A1")
        d.usage("A1", 2, final=True, at=9)
        d.storage("A1")
        self.interleave(Double, "owned_bytes", lambda: Owner(self.root).retire("A1"),
                        lambda: Owner(self.root).retire("B1"))
        self.assertEqual(self.actions("B1", "stop"), 1)
        self.assertEqual(self.actions("A1", "remove"), 0)
        self.assertEqual(self.actions("A1", "release"), 0)
        self.assertTrue((self.book.work / "A1").is_dir())

    def test_new_observation_during_final_restore_vetoes_dispatch(self):
        for event in ("cancel", "usage-lost", "unrelated"):
            with self.subTest(event=event):
                self.setup_pair()
                retire_first(self.book, "success")
                self.interleave(checkpoint, "restore", lambda: requests(self.book, "success"),
                                lambda: self.runtime.observe("B1" if event == "unrelated" else "A1",
                                                             event))
                self.assertEqual(self.actions("A2", "dispatch"), int(event == "unrelated"))
                self.assertEqual(Owner(self.root).outstanding("A"), ["A2"])
                self.assertFalse(requests(self.book, "success")[1])

    def test_usage_loss_during_settlement_check_vetoes_release_or_acceptance(self):
        for phase in ("release", "acceptance"):
            with self.subTest(phase=phase):
                self.setup_pair()
                retire_first(self.book, "success")
                requests(self.book, "success")
                d = self.runtime
                d.enter("A2")
                d.capture("A2", 12)
                d.exit("A2", 0, 12)
                d.empty("A2")
                d.storage("A2")
                d.usage("A2", 4, final=True, at=13)
                owner = Owner(self.root)
                if phase == "acceptance":
                    owner.retire("A2")
                operation = owner.terminal if phase == "acceptance" else owner.retire
                self.interleave(owner_module, "checked", lambda: operation("A2"),
                                lambda: d.observe("A2", "usage-lost"))
                self.assertEqual(self.actions("A2", "release"), int(phase == "acceptance"))
                self.assertFalse(self.book.has("A2", "accepted"))


if __name__ == "__main__":
    unittest.main()
