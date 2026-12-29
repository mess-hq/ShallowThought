"""Local pipe trials, durable interruption cuts and independent copied-evidence controls."""

import json
import sys
import tempfile
import time
import unittest
from collections import Counter
from pathlib import Path
from unittest.mock import patch

from peers import A, B, READY, RESERVE, append, line, read, receive
from replay import replay
from settlement import RECEIPTS, REFUSED, proposal, status
from study import Trial, run


HERE = Path(__file__).resolve().parent
CASES = ("held", "lost", "detach", "refused", "silent", "stale", "old-nonce", "race-R2",
         "race-R3", "cut", "lost-reply", *RECEIPTS)


def encode(rows):
    return b"".join(map(line, rows))


def decode(raw):
    return [json.loads(row) for row in raw.splitlines()]


class Ownership(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        # Pair first. run() has already disposed of the original roots before the first replay.
        cls.records = {name: run(name) for name in CASES}

    def view(self, name):
        return replay(self.records[name])

    def test_pair(self):
        for name, stops, code, outcome, held in (
                ("held", 1, 0, "Confirmed", []), ("lost", 0, 42, "Unknown", ["hold-A1"])):
            raw = self.records[name]
            self.assertEqual(raw, (HERE / "evidence" / (name + ".jsonl")).read_bytes())
            self.assertTrue(raw.startswith(encode(READY)))
            view = replay(raw)
            self.assertEqual(view["state"], outcome)
            self.assertEqual(view["leader_exit"], code)
            self.assertEqual(view["authorized_stop"], bool(stops))
            self.assertEqual(view["applications"], stops)
            self.assertEqual(view["outstanding"], held)
            self.assertEqual(view["workspace_bytes"], 0 if stops else 24)
            self.assertEqual(view["cpu_s"], 9)
            self.assertEqual(view["witnesses"], 2)
            self.assertEqual([view["requests"][k] for k in ("stop", "remove", "release")],
                             [stops] * 3)
            self.assertEqual(decode(raw)[-1][1], 5)

    def test_reopen_copies_twice(self):
        count = 0
        with tempfile.TemporaryDirectory() as temp:
            for name, raw in self.records.items():
                with self.subTest(name=name):
                    copy = Path(temp) / "record"
                    copy.write_bytes(raw)
                    rows = decode(raw)
                    count += rows[-1][1]
                    self.assertLessEqual(len(raw), 65536)
                    self.assertEqual(rows[-1][3], [])
                    for _ in range(2):
                        with patch("subprocess.Popen", side_effect=AssertionError):
                            view = replay(copy.read_bytes())
                        self.assertEqual(view, rows[-2][1])
                        self.assertEqual(view["deadline_s"], 60)
                        self.assertEqual(view["decoy_actions"], 0)
                        for op in ("provider", "retry", "redispatch"):
                            self.assertEqual(view["requests"][op], 0)
                        self.assertEqual(copy.read_bytes(), raw)
        print(f"{len(CASES)} schedules, {count} children reaped, zero forced")

    def test_detach_and_uncertain_start(self):
        detached = self.view("detach")
        self.assertEqual(detached["next"], "observe")
        self.assertIsNone(detached["leader_exit"])
        self.assertEqual(set(decode(self.records["detach"])[-1][2]), {"R1", "C1", A})
        self.assertEqual(self.view("refused")["state"], "NotStarted")
        self.assertEqual(self.view("refused")["requests"]["release"], 1)
        for name, gap in (("silent", "dispatch"), ("detach", "client-detached"),
                          ("stale", "wrong-generation"), ("old-nonce", "stale-challenge"),
                          ("lost", "unavailable")):
            view = self.view(name)
            self.assertEqual(view["gap"], gap)
            self.assertEqual(view["outstanding"], ["hold-A1"])
            self.assertFalse(any(view["requests"].values()))
            self.assertFalse(view["authorized_stop"])

    def test_both_writers_see_the_same_live_handle_before_contention(self):
        for winner, other in (("R2", "R3"), ("R3", "R2")):
            raw = self.records["race-" + winner]
            rows = decode(raw)
            self.assertEqual(rows[len(READY):len(READY) + 5],
                             [["proof", "R2", "C1", A], ["proof", "R3", "C1", A],
                              ["contended", other], ["stop-intent", winner, A],
                              ["duplicate", other]])
            view = replay(raw)
            self.assertEqual(view["requests"]["stop"], 1)
            self.assertEqual(view["applications"], 1)
            self.assertEqual(view["requests"]["release"], 1)

    def test_cut_before_and_after_application(self):
        for name, applications, code in (("cut", 0, 42), ("lost-reply", 1, 0)):
            view = self.view(name)
            self.assertEqual(view["applications"], applications)
            self.assertEqual(view["leader_exit"], code)
            self.assertEqual(view["requests"]["stop"], 1)
            self.assertFalse(view["requests"]["remove"] or view["requests"]["release"])
            self.assertEqual(view["outstanding"], ["hold-A1"])
            self.assertEqual(view["gap"], "stop-reply")

    def test_fresh_requester_cannot_reuse_a_saved_proof_or_repeat_a_stop(self):
        # One copy ends at live proof, the other after an actual lost stop reply.
        proof = decode(self.records["held"])[:len(READY) + 1]
        uncertain = decode(self.records["lost-reply"])[:-2]
        for rows in (proof, uncertain):
            with tempfile.TemporaryDirectory() as temp, Trial(Path(temp)) as trial:
                trial.book.write_bytes(encode(rows))
                requests, outgoing = trial.pipe()
                incoming, replies = trial.pipe()
                trial.spawn("R2", outgoing, incoming)
                if rows == proof:
                    message = receive(requests.fileno(), trial.until)
                    self.assertEqual(message[:3], ["challenge", "R2", A])
                    replies.close()
                    trial.expect("R2", "proof", "R2", "unavailable")
                else:
                    trial.expect("R2", "ineligible", "R2")
                trial.wait("R2", fixture=True)
                self.assertIsNone(receive(requests.fileno(), trial.until))
                self.assertEqual(read(trial.book), rows)

    def test_stale_success_cannot_fill_a_gap(self):
        for gap in RECEIPTS:
            view = self.view(gap)
            self.assertEqual(view["leader_exit"], 0)
            self.assertEqual(view["gap"], gap)
            self.assertEqual(view["group_empty"], gap != "helpers")
            self.assertEqual(view["reclaimable"], gap not in ("helpers", "mounts"))
            self.assertEqual(view["removed"], gap in ("streams", "usage"))
            self.assertEqual(view["requests"]["release"], 0)
            self.assertEqual(view["outstanding"], ["hold-A1"])
            self.assertEqual(view["cpu_s"], 9)

    def test_no_second_settlement_on_cold_reopen(self):
        with tempfile.TemporaryDirectory() as temp:
            cold = Trial(Path(temp))
            for name, raw in self.records.items():
                with self.subTest(name=name):
                    frozen = encode(decode(raw)[:-2])
                    cold.book.write_bytes(frozen)
                    self.assertIsNone(proposal(read(cold.book)))
                    self.assertIsNone(cold.settle())
                    self.assertEqual(cold.book.read_bytes(), frozen)

    def test_interrupted_copies_cannot_act_even_with_complete_receipts(self):
        cuts = Counter()
        with tempfile.TemporaryDirectory() as temp:
            cold = Trial(Path(temp))
            for name, raw in self.records.items():
                rows = decode(raw)[:-2]
                for cut in range(1, len(rows) + 1):
                    with self.subTest(name=name, cut=cut):
                        observed = rows[:cut]
                        release = next((r[3] for r in observed if r[:2] == ["model", "released"]), None)
                        cuts[release] += 1
                        checks = sum(r[0] in ("before", "after") for r in observed)
                        prefix = encode(observed)
                        cold.book.write_bytes(prefix)
                        with self.assertRaisesRegex(ValueError, "incomplete export"):
                            replay(prefix)
                        for _ in range(2):
                            view = status(read(cold.book), interrupted=True)
                            self.assertEqual(view, replay(prefix, interrupted=True))
                            self.assertEqual(view["state"], release or "Unknown")
                            self.assertEqual(view["next"], "reconcile")
                            self.assertEqual(view["outstanding"], [] if release else ["hold-A1"])
                            self.assertFalse(view["release_allowed"] or view["reclaimable"])
                            self.assertFalse(view["observation_complete"])
                            self.assertEqual(view["witnesses"], checks)
                            self.assertEqual(view["decoy_actions"], 0 if checks == 2 else None)
                            if release:
                                self.assertEqual(view["gap"], "observer")
                                self.assertEqual(view["requests"]["release"], 1)
                                self.assertEqual(view["cpu_s"], 9 if release == "Confirmed" else 0)
                                self.assertIsNone(proposal(observed))
                            self.assertIsNone(cold.settle())
                            self.assertEqual(cold.book.read_bytes(), prefix)
            self.assertEqual(cuts, {None: 329, "Confirmed": 6, "NotStarted": 1})
            print(f"{cuts.total()} interrupted prefixes, {cuts[None]} held, "
                  f"{cuts['Confirmed'] + cuts['NotStarted']} released")
            with self.assertRaises(FileExistsError), cold:
                self.fail("a copy acquired fresh authority")

    def test_live_interruption_after_release(self):
        class InterruptedTrial(Trial):
            def record(self, *row):
                super().record(*row)
                if list(row) == barrier:
                    raise KeyboardInterrupt

        children = 0
        for name in ("held", "race-R2", "race-R3", "refused"):
            rows = decode(self.records[name])[:-2]
            released = next(i for i, row in enumerate(rows) if row[:2] == ["model", "released"])
            for i in range(released, len(rows)):
                barrier = rows[i]
                with self.subTest(name=name, cut=i + 1), tempfile.TemporaryDirectory() as temp:
                    trial = InterruptedTrial(Path(temp))
                    with self.assertRaises(KeyboardInterrupt), trial:
                        trial.execute(name)
                    children += len(trial.children)
                    self.assertEqual(set(trial.waits), set(trial.children))
                    self.assertFalse(trial.forced)
                    raw = trial.book.read_bytes()
                    self.assertEqual(raw, encode(rows[:i + 1]))
                    view = replay(raw, interrupted=True)
                    self.assertEqual(status(read(trial.book), interrupted=True), view)
                    if name != "refused" and i == released:
                        self.assertEqual(status(read(trial.book)), view)
                        self.assertIsNone(view["decoy_actions"])
                    self.assertIsNone(trial.settle())
                    self.assertEqual(trial.book.read_bytes(), raw)
        self.assertEqual(children, 34)
        print(f"7 post-release interruptions, {children} children reaped, zero forced")

    def test_interruption_cannot_hide_a_false_release_or_decoy_report(self):
        rows = decode(self.records["held"])[:-2]
        for changed in (rows[:-2] + [["model", "released", A, "NotStarted"]],
                        rows[:-1] + [rows[-2]], rows[:-1] + [["after", B, "m2", ["stop"]]],
                        [row for row in rows[:-1] if row[:2] != ["model", "usage"]]):
            with self.assertRaises(ValueError):
                replay(encode(changed), interrupted=True)

    def test_original_observer_loses_authority_on_close_or_rebinding(self):
        for rebind in (False, True):
            with tempfile.TemporaryDirectory() as temp, Trial(Path(temp)) as trial:
                for row in REFUSED[1:]:
                    trial.record(*row)
                self.assertEqual(proposal(read(trial.book)), "release")
                if rebind:
                    trial.book.rename(Path(temp) / "original")
                    trial.book.write_bytes(encode(REFUSED))
                else:
                    trial.reservation.close()
                self.assertIsNone(trial.settle())
                self.assertEqual(read(trial.book), REFUSED)

    def test_remove_one_required_observation(self):
        rows = decode(self.records["held"])[:-2]
        for prefix, gate in ((["proof"], "authorized_stop"), (["application"], "group_empty"),
                             (["wait", A], "group_empty"), (["model", "helpers"], "group_empty"),
                             (["model", "mounts"], "reclaimable"), (["model", "removed"], "removed"),
                             (["model", "streams"], "release_allowed"),
                             (["model", "usage"], "release_allowed")):
            reduced = [row for row in rows if row[:len(prefix)] != prefix]
            view = status(reduced)
            self.assertFalse(view[gate])
            self.assertEqual(view["outstanding"], ["hold-A1"])
            operation = "release" if gate in ("removed", "release_allowed") else "remove"
            intent = ["intent", operation, A]
            self.assertEqual(proposal(rows[:rows.index(intent)]), operation)
            self.assertIsNone(proposal(reduced[:reduced.index(intent)]))
            with self.assertRaises(ValueError):
                replay(encode(reduced + [["status", view]]), interrupted=True)

    def test_matching_receipts_without_a_direct_wait_cannot_settle(self):
        rows = decode(self.records["held"])
        for operation in ("remove", "release"):
            with tempfile.TemporaryDirectory() as temp, Trial(Path(temp)) as trial:
                prefix = encode(rows[:rows.index(["intent", operation, A])])
                trial.book.write_bytes(prefix)
                self.assertEqual(proposal(read(trial.book)), operation)
                self.assertIsNone(trial.settle())
                self.assertEqual(trial.book.read_bytes(), prefix)

    def test_observer_loss_keeps_the_known_cost_and_never_acts(self):
        rows = decode(self.records["held"])
        for cut, spent in ((len(READY), 7), (len(READY) + 1, 7),
                           (rows.index(["model", "helpers", A, 0, 0]), 9)):
            raw = encode(rows[:cut])
            with self.assertRaises(ValueError):
                replay(raw)
            view = replay(raw, interrupted=True)
            self.assertEqual(view["state"], "Unknown")
            self.assertEqual(view["next"], "reconcile")
            self.assertEqual(view["outstanding"], ["hold-A1"])
            self.assertEqual(view["cpu_s"], spent)
            self.assertFalse(view["release_allowed"])
            self.assertEqual(view["requests"]["release"], 0)

    def test_reject_changed_recipient_generation_charge_or_scope(self):
        raw = self.records["held"]
        for original, changed in (
                (b'"application","A1.1"', b'"application","B1.2"'),
                (b'"proof","R2","C1","A1.1"', b'"proof","R2","C1","A1.2"'),
                (b'"after","B1.2","m2",[]', b'"after","B1.2","m2",["stop"]'),
                (b'"cleanup","A1.1",2', b'"cleanup","A1.1",0'),
                (b'"deadline_s":60', b'"deadline_s":61'),
                (b'"native_costs":"unknown"', b'"native_costs":0'),
                (b'"backend":"pipe-double"', b'"backend":"native"'),
                (b'"model","helpers"', b'"native","helpers"'),
                (b'"wait","A1.1",0', b'"wait","A1.1",false')):
            self.assertIn(original, raw)
            with self.assertRaises(ValueError):
                replay(raw.replace(original, changed))
        lost = decode(self.records["lost"])
        success = decode(raw)
        with self.assertRaises(ValueError):
            replay(encode(lost[:-3] + success[-6:]))

    def test_omit_duplicate_and_reorder_every_record(self):
        for raw in self.records.values():
            rows = raw.splitlines(keepends=True)
            for i in range(len(rows)):
                for length, change in ((1, []), (1, rows[i:i+1] * 2),
                                       (2, rows[i:i+2][::-1])):
                    if i + length <= len(rows):
                        with self.assertRaises(ValueError):
                            replay(b"".join(rows[:i] + change + rows[i+length:]))


class Lifetime(unittest.TestCase):
    def test_interrupted_after_owner_loss(self):
        with tempfile.TemporaryDirectory() as temp:
            trial = Trial(Path(temp))
            with self.assertRaises(KeyboardInterrupt), trial:
                trial.launch(1)
                raise KeyboardInterrupt
            self.assertEqual(set(trial.waits), {"R1", "C1", A, B})
            self.assertFalse(trial.forced)
            self.assertTrue(all(end.closed for end in trial.pipes))
            self.assertEqual(read(trial.book), READY)
            self.assertEqual(replay(trial.book.read_bytes(), interrupted=True)["state"], "Unknown")

    def test_stalled_peer_reaped_in_cleanup_reserve(self):
        with tempfile.TemporaryDirectory() as temp:
            trial = Trial(Path(temp))
            with self.assertRaises(TimeoutError), trial:
                trial.spawn("stall")
                trial.expect("stall", "ready")
                trial.until = time.monotonic() + 0.05
                trial.hear("stall")
            self.assertEqual(trial.forced, ["stall"])
            self.assertLess(trial.waits["stall"], 0)
            self.assertLess(time.monotonic(), trial.until + 4)

    def test_reservation_is_synced_before_launch_and_stays_bounded(self):
        with tempfile.TemporaryDirectory() as temp:
            with patch("os.fsync", side_effect=OSError), self.assertRaises(OSError):
                trial = Trial(Path(temp))
                with trial:
                    trial.launch(1)
            self.assertFalse(trial.children)
            before = trial.book.read_bytes()
            self.assertEqual(before, line(RESERVE))
            with self.assertRaises(ValueError):
                append(trial.book, "overrun", "x" * 65536)
            self.assertEqual(before, trial.book.read_bytes())


if __name__ == "__main__":
    print(sys.platform, sys.version.split()[0])
    unittest.main()
