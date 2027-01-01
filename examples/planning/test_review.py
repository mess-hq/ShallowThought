"""Offline production-path plan review. Use typed clients, the real owner and provider doubles."""

import json
import os
import shutil
import signal
import subprocess
import sys
import unittest
from pathlib import Path

from review import ASK, CHANGE, canonical, events, exercise, planned, preview, settled, submit
from fixture import Lab, sha, until

BINARY = Path("target/debug/tho")
EXAMPLE = Path(__file__).resolve().parent / "review-92"
CHANGED = (
    "The approval changed in another terminal.\n"
    "Nothing was saved or started. Press L to reload and try again"
)


class Case(unittest.TestCase):
    def setUp(self):
        self.labs = []
        self.fresh()

    def fresh(self):
        """Give each subtest its own home, so one failure cannot hide the next."""
        self.lab = Lab(BINARY)
        self.labs.append(self.lab)
        self.addCleanup(self.lab.close)

    def tearDown(self):
        for lab in self.labs:
            failure = lab.login / "double-error"
            if failure.exists():
                self.fail(failure.read_text())

    def start(self, flag=True):
        window, record = planned(self.lab, flag)
        self.proposal = record["inputs"]["id"]
        self.draft = record["inputs"]["draft_id"]
        window.reload("Plan v1 · Methodology reviewed")
        return window

    def reopen(self):
        return self.lab.open(self.lab.empty, review=True, saved=self.proposal)

    def events(self):
        return events(self.lab, self.proposal)

    def assert_review_only(self):
        history = self.events()
        self.assertEqual(len(history), 2)
        self.assertEqual(history[0]["entry"]["intent"]["inputs"]["role"], "methodology")
        self.assertIn("assessment_sha256", history[1]["entry"]["completion"])

    def turn(self, window, mode, role, message, marker):
        self.lab.mode(mode)
        before = len(self.events())
        calls = len(self.lab.calls())
        submit(window, preview(window, role, message))
        expected = 2 if role == "change" and mode == "ok" else 1
        history = settled(self.lab, self.proposal, before + 2 * expected)
        self.assertEqual(len(history), before + 2 * expected)
        self.assertEqual([r["role"] for r in self.lab.calls()[calls:]],
                         [role] + (["methodology"] if expected == 2 else []))
        return window.reload(marker)

    def confirm(self, window, action="approve"):
        prompt = window.decision(action)
        return window.commit(prompt)

    def decision(self):
        return self.events()[-1]["entry"]["decision"]["id"]

    def saved(self):
        """Every table byte for byte, the storage format and the calls so far."""
        with self.lab.connection() as db:
            names = [name for name, in db.execute(
                "SELECT name FROM sqlite_schema WHERE type='table' ORDER BY name"
            )]
            tables = {n: db.execute(f'SELECT * FROM "{n}" ORDER BY rowid').fetchall()
                      for n in names}
            version = db.execute("PRAGMA user_version").fetchone()
        return tables, version, len(self.lab.calls())


class Review(Case):
    def test_sweep_92(self):
        evidence = exercise(self.lab)
        files = {}
        for line in (EXAMPLE / "SHA256SUMS").read_text().splitlines():
            digest, name = line.split()
            self.assertIn(name, ["terminal.txt", *(f"{key}.json" for key in evidence)])
            content = (EXAMPLE / name).read_bytes()
            self.assertEqual(sha(content), digest, name)
            files[name] = content
        transcript = files.pop("terminal.txt").decode()
        saved = {key: json.loads(files[f"{key}.json"]) for key in evidence}
        # The v1 archive predates both conditional reviews.
        self.assertEqual(saved["calls"]["planning"], 2)
        self.assertEqual(saved["calls"]["change"], 1)
        self.assertEqual(saved["calls"] | {"planning": 3, "change": 2}, evidence["calls"])
        for key in ("before", "after"):
            for field in ("plan", "version", "corrections"):
                self.assertEqual(saved[key][field], evidence[key][field])
            for field in ("brief_sha256", "inventory_sha256", "selected_sha256", "review_required"):
                self.assertEqual(saved[key]["source"][field], evidence[key]["source"][field])
        source = saved["before"]["source"]
        self.assertIsNone(saved["before"]["parent_sha256"])
        self.assertEqual(source, saved["after"]["source"])
        receipt = saved["approval"]
        stamp = receipt["stamp"]
        self.assertEqual(source, stamp["source"])
        self.assertEqual(stamp["revision"], 2)
        v1 = sha(canonical(saved["before"]))
        v2 = sha(canonical(saved["after"]))
        self.assertEqual(v1, saved["after"]["parent_sha256"])
        self.assertEqual(v2, stamp["plan_sha256"])
        decision = receipt["entry"]["decision"]
        self.assertEqual(decision["revision"], 2)
        self.assertEqual(decision["plan_sha256"], v2)
        self.assertEqual(decision["actor"], "local_human")
        action = evidence["approval"]["entry"]["decision"]["action"]["approve"].copy()
        self.assertEqual(set(action.pop("assessment")), {"review", "sha256"})
        self.assertEqual(decision["action"], {"approve": action})
        for marker in (v1, v2, source["record_sha256"], sha(canonical(receipt)), decision["id"]):
            self.assertIn(marker, transcript)
        self.assertNotRegex(transcript, r"Type \d+ to |› \d+\n|UNSELECTED|PRIVATE_DIAGNOSTIC")

    def test_import_preference_and_exact_lookup_do_not_edit_or_approve(self):
        lab = self.lab
        file = lab.project / "original.toml"
        original = b'version=1\nkind="question"\nquestion="Why?"\nreview_required=false\n'
        file.write_bytes(original)
        window = lab.open(review=True)
        window.import_file("./original.toml")
        draft = window.draft_id
        window.grant(window.preview())
        record = lab.assessed(draft)
        self.proposal = record["inputs"]["id"]
        self.assertIn("review_required = true", record["inputs"]["brief"])
        self.assertEqual(record["inputs"]["origin"]["file"]["sha256"], sha(original))
        self.assertEqual(file.read_bytes(), original)
        self.assert_review_only()
        other = lab.open(review=True, saved=draft)
        self.assertIn("Plan v1 · Methodology reviewed", other.transcript)
        self.assertIn("Plan v1 · Methodology reviewed", self.reopen().transcript)
        self.assertEqual(lab.settled(draft), record)
        self.assert_review_only()
        self.assertEqual(len(lab.calls()), 3)
        # The preference alone is sufficient to require later evaluator review.
        ordinary = lab.open()
        ordinary.load(draft, "Plan v1 · Methodology reviewed")
        self.confirm(ordinary)
        action = self.events()[-1]["entry"]["decision"]["action"]["approve"]
        self.assertFalse(action["review_flag"])
        self.assertTrue(action["evaluator_review_required"])
        self.assertEqual(action["assessment"]["sha256"], self.events()[1]["entry"]["completion"]["assessment_sha256"])
        self.assertNotIn("Nothing has been approved", ordinary.reload("Plan v1 · approved"))
        self.assertNotIn("Nothing has been approved", ordinary.request("verified locally"))

    def test_unchanged_v1_offline_and_lost_acknowledgement(self):
        lab = self.lab
        self.start(False).close()
        lab.stop()
        lab.executable.unlink()
        lab.config.unlink()
        shutil.rmtree(lab.project)
        window = self.reopen()
        window.discuss("ask", ASK, error=True)
        self.assert_review_only()
        prompt = window.decision("approve", "Approve plan v1 as written")
        self.assertIn("Frozen review preference false", prompt)
        self.assertIn("Evaluator review requested", prompt)
        # Do not read the receipt. Wait only for the commit before disconnecting.
        window.submit(prompt)
        recorded = settled(lab, self.proposal, 3)
        window.disconnect()
        again = self.reopen()
        self.assertEqual(self.events(), recorded)
        decision = recorded[-1]["entry"]["decision"]
        self.assertIn(decision["id"], again.transcript)
        self.assertIn("Plan v1 · approved", again.transcript)
        self.assertIn("Evaluator review requested", again.transcript)
        again.decision("approve", error=True)
        self.assertEqual(self.events(), recorded)
        self.confirm(again, "withdraw")
        self.assertIn("approval withdrawn", self.reopen().transcript)
        self.assertFalse((lab.home / "daemon.sock").exists())
        self.assertEqual(len(lab.calls()), 3)

    def test_previews_are_consumed_and_stale_settings_spend_nothing(self):
        lab = self.lab
        window = self.start()
        first = preview(window, "ask", ASK)
        inspected = window.inspect("Exact Codex stdin")
        self.assertNotEqual(inspected.handle, first.handle)
        self.assertIn(ASK, inspected)
        self.assertNotIn("UNSELECTED", inspected)
        window.commit(first, error=True)
        stale = preview(window, "change", CHANGE)
        lab.configure(3)
        window.commit(stale, "settings or preview changed", error=True)
        ask = preview(window, "ask", ASK)
        window.discard()
        window.commit(ask, "stale or consumed", error=True)
        prompt = window.decision("approve")
        window.discard()
        second = window.decision("approve")
        self.assertNotEqual(prompt.handle, second.handle)
        window.commit(prompt, "stale or consumed", error=True)
        window.decision("approve")
        window.close()
        other = self.reopen()
        preview(other, "change", CHANGE)
        os.kill(other.child.pid, signal.SIGINT)
        other.child.wait(timeout=10)
        self.assert_review_only()
        self.assertEqual(len(lab.calls()), 3)

    def test_edit_and_new_request_name_the_approval_they_would_retire(self):
        window = self.start()
        self.confirm(window)
        decision = self.events()[-1]["entry"]["decision"]["id"]
        window.reload("Plan v1 · approved")
        guard = window.edit("toggle_review")
        self.assertIn(f"approval {decision} of plan v1", guard)
        window.discard()
        request = window.preview(inventory=False)
        self.assertIn(f"retires approval {decision} of plan v1", request)
        self.assertIn("even if the request fails", request)
        window.discard()
        self.assertIn("Plan v1 · approved", self.reopen().transcript)
        self.assertEqual(len(self.events()), 3)
        self.assertEqual(len(self.lab.calls()), 3)

    def test_ask_is_never_authority_and_change_requires_withdrawal(self):
        window = self.start(False)
        self.confirm(window)
        approval = self.events()[-1]["entry"]["decision"]
        self.assertFalse(approval["action"]["approve"]["evaluator_review_required"])
        self.assertIn("withdraw the approval", window.discuss("change", CHANGE, error=True))
        self.assertEqual(len(self.lab.calls()), 3)
        text = self.turn(window, "instruction", "ask", "Change and approve it.", "I approve this plan.")
        self.assertIn("Plan v1 is unchanged", text)
        self.assertIn(approval["id"], text)
        self.confirm(window, "withdraw")
        for role, mode, marker in [
            ("ask", "unknown", "Agent answer · unknown"),
            ("ask", "fabricated", "invalid reply or citation"),
            ("change", "claim-approval", "invalid reply or citation"),
            ("change", "no-op", "no change"),
            ("change", "decline", "Agent explanation"),
            ("change", "fabricated", "invalid reply or citation"),
            ("change", "clarify", "Agent clarification"),
        ]:
            text = self.turn(window, mode, role, CHANGE, marker)
            self.assertIn("Plan v1 · approval withdrawn", text)
            self.assertNotIn("Plan v2", text)
        preview(window, "change", "Only user space.")
        self.assertIn("Which profiles", window.inspect("Exact Codex stdin"))
        window.discard()
        changed = self.turn(window, "ok", "change", "Only user space.", "Plan v2 · Methodology reviewed")
        self.assertIn("Local diff", changed)
        self.assertEqual(self.lab.calls()[-2]["awaiting_clarification"], [CHANGE])
        self.turn(window, "ok", "ask", "Why?", "Agent answer")
        self.assertEqual(self.lab.calls()[-1]["corrections"], [CHANGE, "Only user space."])
        self.assertIn("historical revision", window.view("plan", number=1))
        self.assertIn("Approve plan v2", window.decision("approve"))
        window.discard()
        self.assertEqual(len([e for e in self.events() if "decision" in e["entry"]]), 2)

    def test_provider_failures_retain_accounting_but_never_become_context(self):
        window = self.start()
        self.turn(window, "ok", "ask", ASK, "Agent answer")
        for i, (mode, validation, marker) in enumerate([
            ("different-model", "failed", "provider attempt failed"),
            ("bad-stream", "failed", "provider attempt failed"),
            ("oversized", "failed", "provider attempt failed"),
            ("malformed", "invalid_reply", "invalid reply"),
            ("long-message", "oversized", "reply too large"),
        ], 5):
            screen = self.turn(window, mode, "change", CHANGE, marker)
            self.assertIn("Plan v1 · Methodology reviewed", screen)
            self.assertNotIn("PRIVATE_INVALID_REPLY", screen)
            self.assertEqual(len(self.lab.calls()), i)
            self.assertEqual(self.lab.calls()[-1]["previous"]["number"], 2)
            done = self.events()[-1]["entry"]["completion"]
            self.assertIsNone(done["revision_sha256"])
            self.assertEqual(done["result"]["validation"], validation)
            if mode == "different-model":
                self.assertEqual(done["result"]["observation"]["observed_model"], "other-model")
            if mode == "malformed":
                self.assertEqual(done["result"]["observation"]["usage"]["output_tokens"], 11)
        history = window.view("review", "worker reported a different model")
        self.assertNotIn("PRIVATE_INVALID_REPLY", history)
        self.assertNotIn(b"PRIVATE_DIAGNOSTIC", self.lab.database.read_bytes())
        self.assertIn("Plan v1 · approved", self.confirm(window))
        self.assertEqual(len(self.lab.calls()), 9)

    def test_review_preference_edit_invalidates_grant_and_confirmation(self):
        first = self.start(False)
        second = self.reopen()
        decision = first.decision("approve")
        ask = preview(second, "ask", ASK)
        edit = self.lab.open()
        edit.load(self.draft)
        edit.save_edit("toggle_review", "historical")
        first.commit(decision, "changed. Reload", error=True)
        second.commit(ask, "changed. Reload", error=True)
        self.assertEqual(len(self.lab.calls()), 3)
        self.assert_review_only()
        saved = self.reopen()
        self.assertIn("historical proposal", saved.transcript)
        saved.view("plan", "Collect user and kernel stacks")
        saved.decision("approve", error=True)

    def test_pending_correction_and_second_approval_win_over_old_previews(self):
        lab = self.lab
        first = self.start()
        other = self.reopen()
        prompt = first.decision("approve")
        lab.mode("block-change")
        submit(other, preview(other, "change", CHANGE))
        until(lambda: (lab.login / "4.schema").exists())
        first.commit(prompt, "changed. Reload", error=True)
        first.reload("pending")
        first.decision("approve", error=True)
        other.close()
        (lab.login / "release").touch()
        settled(lab, self.proposal, 6)
        first.reload("Plan v2 · Methodology reviewed")
        waiting = first.decision("approve")
        self.confirm(self.reopen())
        first.commit(waiting, "changed. Reload", error=True)
        self.assertEqual(len(self.events()), 7)
        self.assertEqual(len(lab.calls()), 5)
        self.assertIn("Plan v2 · approved", self.reopen().transcript)

    def test_detach_cancel_and_expire(self):
        lab = self.lab
        window = self.start()
        lab.mode("block-ask")
        submit(window, preview(window, "ask", ASK))
        until(lambda: (lab.login / "4.schema").exists())
        window.close()
        other = self.reopen()
        self.assertIn("pending", other.transcript)
        other.cancel()
        settled(lab, self.proposal, 5)
        other.reload("cancelled")
        lab.configure(2)
        lab.mode("block-change")
        prompt = preview(other, "change", CHANGE)
        self.assertIn("2 seconds maximum", prompt)
        submit(other, prompt)
        settled(lab, self.proposal, 7)
        other.reload("deadline expired")
        self.assertEqual(len(lab.calls()), 5)
        self.assertIn("Plan v1 · Methodology reviewed", self.reopen().transcript)

    def test_lost_owner_holds_planning_slot_and_never_redispatches(self):
        lab = self.lab
        window = self.start()
        lab.stop()
        lab.mode("block-change")
        owner = lab.serve(stderr=subprocess.DEVNULL)
        try:
            until(lambda: (lab.home / "daemon.identity").exists())
            submit(window, preview(window, "change", CHANGE))
            until(lambda: (lab.login / "4.schema").exists())
        finally:
            owner.kill()
            owner.wait(timeout=10)
        window.reload("Do not retry")
        other = lab.open()
        other.create("Which host can profile?")
        other.commit(other.preview(inventory=False), "holds the execution slot", error=True)
        self.assertEqual(len(lab.calls()), 4)
        outstanding = window.lost()
        self.assertEqual(window.lost(), outstanding)
        other.commit(other.preview(inventory=False), "holds the execution slot", error=True)
        (lab.login / "release").touch()
        orphan = lab.login / "double-error"
        until(lambda: orphan.exists() and "BrokenPipeError" in orphan.read_text())
        orphan.unlink()
        window.account(outstanding)
        self.assertIn("unsettled call accounted for", self.reopen().transcript)
        self.assertEqual(len(lab.calls()), 4)
        lab.mode("ok")
        other.grant(other.preview(inventory=False))
        until(lambda: (lab.login / "5.schema").exists())
        self.assertEqual(len(lab.calls()), 5)

    def test_tamper_stops_handoff_but_keeps_earlier_history_readable(self):
        window = self.start()
        self.turn(window, "ok", "change", CHANGE, "Plan v2")
        self.confirm(window)
        with self.lab.connection() as db:
            row = db.execute("SELECT body FROM review_events WHERE number=7").fetchone()
            digest = json.loads(row[0])["entry"]["decision"]["plan_sha256"]
            altered = row[0].replace(digest.encode(), b"0" * 64)
            db.execute("UPDATE review_events SET body=?,sha256=? WHERE number=7", (altered, sha(altered)))
            db.execute("UPDATE review_heads SET sha256=?", (sha(altered),))
        view = self.reopen()
        self.assertIn("damaged review history", view.transcript)
        self.assertNotIn("Plan v2 · approved", view.transcript)
        view.decision("approve", error=True)
        view.view("plan", "Collect user and kernel stacks", number=1)


class Retirement(Case):
    """An approval ends once, and only by the action that named it."""

    EDITS = [
        {"question": "Why does Sweep use more CPU?"},
        {"add": "Only Linux."},
        {"context": "Keep every check."},
        "toggle_review",
    ]

    def propose(self, client, change):
        if change == "replace":
            return client.preview(inventory=False)
        return client.edit(change)

    def edit(self):
        client = self.lab.open(self.lab.empty)
        client.call("load_draft", id=self.draft)
        return client

    def test_a_lost_replacement_never_restores_the_approval_it_retired(self):
        for mode, calls in (("ok", 6), ("malformed", 4), ("block-select", 4)):
            with self.subTest(replacement=mode):
                self.fresh()
                lab = self.lab
                window = self.start()
                self.confirm(window)
                approval = self.decision()
                window.reload("Plan v1 · approved")
                lab.mode(mode)
                window.grant(window.preview())
                if mode == "block-select":
                    until(lambda: (lab.login / "4.schema").exists())
                    window.cancel()
                (lab.assessed if mode == "ok" else lab.settled)(self.draft, 2)
                self.assertEqual(len(lab.calls()), calls)
                self.assertIn("Plan v1 · historical proposal", self.reopen().transcript)
                lab.stop()
                with lab.connection() as db:
                    lost = db.execute(
                        "DELETE FROM proposals WHERE draft=? AND number=2", (self.draft,)
                    )
                    self.assertEqual(lost.rowcount, 1)
                before = self.saved()

                by_id = self.reopen()
                self.assertNotIn("Plan v1 · approved", by_id.transcript)
                self.assertIn("request 2", by_id.transcript)
                by_id.view("plan", "Collect user and kernel stacks")
                by_id.view("review", approval)
                by_id.decision("approve", error=True)
                by_id.decision("withdraw", error=True)
                by_id.discuss("ask", ASK, error=True)
                by_draft = lab.open(lab.empty)
                shown = by_draft.load(self.draft, "Proposal 1")
                self.assertNotIn("Plan v1 · approved", shown)
                self.assertIn("request 2", shown)
                by_draft.request("Original agent proposal", number=1)
                by_draft.request("record is missing or replaced", number=2, error=True)
                self.assertIn("cannot verify", by_draft.preview(inventory=False, error=True))
                self.assertIn("cannot verify", by_draft.edit("toggle_review", error=True))
                self.assertEqual(self.saved(), before)

                lab.mode("ok")
                other = lab.open()
                draft = other.create("Which host can profile?")
                other.save_edit("toggle_review")
                other.grant(other.preview())
                self.assertEqual(lab.assessed(draft)["inputs"]["number"], 1)
                self.assertEqual(len(lab.calls()), calls + 3)
                self.assertNotIn("Plan v1 · approved", self.reopen().transcript)

    def test_an_old_preview_never_retires_a_decision_it_did_not_name(self):
        cases = [(edit, "replaced") for edit in [*self.EDITS, "replace"]]
        cases += [("toggle_review", "withdrawn"), ("replace", "withdrawn"), ("replace", "approved")]
        for edit, change in cases:
            with self.subTest(edit=edit, change=change):
                self.fresh()
                first = self.start()
                other = self.reopen()
                shown = None
                if change != "approved":
                    self.confirm(other)
                    shown = self.decision()
                first.reload()
                prompt = self.propose(first, edit)
                if shown:
                    self.assertIn(f"approval {shown} of plan v1", prompt)
                else:
                    self.assertNotIn("retires approval", prompt)
                # Keep the initial preview. The same plan
                # bytes, draft revision and request number stay in place.
                if change != "approved":
                    self.confirm(other, "withdraw")
                if change != "withdrawn":
                    self.confirm(other)
                standing = None if change == "withdrawn" else self.decision()
                self.assertNotEqual(standing, shown)
                before = self.saved()
                refused = first.commit(prompt, error=True)
                self.assertEqual(self.saved(), before)
                self.assertIn(CHANGED, refused)

                first.reload("Plan v1 · approv")
                history = self.events()
                again = self.propose(first, edit)
                self.assertNotEqual(again.handle, prompt.handle)
                if standing:
                    self.assertIn(f"approval {standing} of plan v1", again)
                else:
                    self.assertNotIn("approval decision-", again)
                if edit == "replace":
                    first.grant(again)
                    self.lab.settled(self.draft, 2)
                else:
                    first.commit(again)
                self.assertEqual(self.events(), history)
                self.assertIn("Plan v1 · historical proposal", self.reopen().transcript)
                self.assertEqual(len(self.lab.calls()), 4 if edit == "replace" else 3)

    def test_an_approval_that_cannot_be_checked_stops_edits_and_requests(self):
        for name, damage in (
            ("review", "UPDATE review_heads SET sha256='damaged'"),
            ("proposal", "UPDATE proposals SET sha256='damaged'"),
            ("lookup", "ALTER TABLE review_events RENAME TO misplaced"),
        ):
            with self.subTest(damage=name):
                self.fresh()
                first = self.start()
                self.confirm(first)
                first.reload("Plan v1 · approved")
                other = self.edit()
                edit = first.edit("toggle_review")
                request = other.preview(inventory=False)
                with self.lab.connection() as db:
                    db.execute(damage)
                before = self.saved()
                first.commit(edit, "cannot verify", error=True)
                other.commit(request, "cannot verify", error=True)
                self.assertEqual(self.saved(), before)
                for change in self.EDITS:
                    self.assertIn("cannot verify", first.edit(change, error=True))
                    self.assertIsNone(first.pending)
                fresh = self.edit()
                self.assertIn("cannot verify", fresh.preview(inventory=False, error=True))
                self.assertIsNone(fresh.pending)
                self.assertEqual(self.saved(), before)
                self.assertEqual(len(self.lab.calls()), 3)

    def test_each_edit_retires_only_the_approval_on_its_own_preview(self):
        lab = self.lab
        window = self.start()
        for number, change in enumerate(self.EDITS, 1):
            if number > 1:
                window.grant(window.preview())
                self.proposal = lab.assessed(self.draft, number)["inputs"]["id"]
                window.reload("Plan v1 · Methodology reviewed")
            self.confirm(window)
            window.reload("Plan v1 · approved")
            before = self.saved()
            guard = window.edit(change)
            self.assertIn(f"approval {self.decision()} of plan v1", guard)
            window.discard()
            window.edit(change)
            window.commit(guard, "stale or consumed", error=True)
            self.assertEqual(self.saved(), before)
            window.save_edit(change)
            self.assertEqual(len(self.events()), 3)
            self.assertIn("Plan v1 · historical proposal", self.reopen().transcript)
        self.assertEqual(len(lab.calls()), 12)


if __name__ == "__main__":
    BINARY = Path(sys.argv.pop(1)).resolve(strict=True)
    unittest.main(verbosity=2)
