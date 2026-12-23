"""Offline production-path plan review. Launch only the supplied tho and the double."""

import json
import os
import shutil
import signal
import subprocess
import sys
import unittest
from pathlib import Path

from review import ASK, CHANGE, canonical, events, exercise, planned, preview, settled, submit
from terminal import Lab, code, draft_id, sha, until

BINARY = Path("target/debug/tho")
EXAMPLE = Path(__file__).resolve().parent / "review-92"
CHANGED = (
    "The approval changed in another terminal.\n"
    "Nothing was saved or started. Press L to reload and try again."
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
        if flag:
            window.enter("l", "Plan v1 · Methodology reviewed")
        else:
            window.enter("l", "Type review to open")
            window.enter("review", "Plan v1 · Methodology reviewed")
        return window

    def reopen(self):
        return self.lab.open(self.lab.empty, ("--review", self.proposal))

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
        return window.enter("l", marker)

    def confirm(self, window, action="approve"):
        prompt = window.enter(action, "to confirm")
        return window.enter(code(prompt, "confirm"), "Approval recorded" if action == "approve"
                            else "Approval withdrawn")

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
        window = lab.open(args=("--review",))
        draft = draft_id(window.enter("/open ./original.toml", "Requested before experiments"))
        window.grant(window.preview())
        record = lab.assessed(draft)
        self.proposal = record["inputs"]["id"]
        self.assertIn("review_required = true", record["inputs"]["brief"])
        self.assertEqual(record["inputs"]["origin"]["file"]["sha256"], sha(original))
        self.assertEqual(file.read_bytes(), original)
        self.assert_review_only()
        other = lab.open(args=("--review", draft))
        self.assertIn("Plan v1 · Methodology reviewed", other.transcript)
        self.assertIn("Plan v1 · Methodology reviewed", self.reopen().transcript)
        self.assertEqual(lab.settled(draft), record)
        self.assert_review_only()
        self.assertEqual(len(lab.calls()), 3)
        # The preference alone is sufficient to require later evaluator review.
        ordinary = lab.open()
        ordinary.enter(draft, "Plan v1 · Methodology reviewed")
        self.confirm(ordinary)
        action = self.events()[-1]["entry"]["decision"]["action"]["approve"]
        self.assertFalse(action["review_flag"])
        self.assertTrue(action["evaluator_review_required"])
        self.assertEqual(action["assessment"]["sha256"], self.events()[1]["entry"]["completion"]["assessment_sha256"])
        self.assertNotIn("Nothing has been approved", ordinary.enter("back", "Plan v1 · approved"))
        self.assertNotIn("Nothing has been approved", ordinary.enter("v", "verified locally"))

    def test_unchanged_v1_offline_and_lost_acknowledgement(self):
        lab = self.lab
        self.start(False).close()
        lab.stop()
        lab.executable.unlink()
        lab.config.unlink()
        shutil.rmtree(lab.project)
        window = self.reopen()
        window.enter("ask")
        window.enter(ASK, "Review request unavailable")
        self.assert_review_only()
        prompt = window.enter("approve", "Approve plan v1 as written")
        self.assertIn("Frozen review preference false", prompt)
        self.assertIn("Evaluator review requested", prompt)
        # Do not read the receipt. Wait only for the commit before disconnecting.
        os.write(window.master, (code(prompt, "confirm") + "\n").encode())
        recorded = settled(lab, self.proposal, 3)
        window.close()
        again = self.reopen()
        self.assertEqual(self.events(), recorded)
        decision = recorded[-1]["entry"]["decision"]
        self.assertIn(decision["id"], again.transcript)
        self.assertIn("Plan v1 · approved", again.transcript)
        self.assertIn("Evaluator review requested", again.transcript)
        again.enter("approve", "already approved")
        self.assertEqual(self.events(), recorded)
        self.confirm(again, "withdraw")
        self.assertIn("approval withdrawn", self.reopen().transcript)
        self.assertFalse((lab.home / "daemon.sock").exists())
        self.assertEqual(len(lab.calls()), 3)

    def test_confirmation_codes_are_consumed_and_stale_settings_spend_nothing(self):
        lab = self.lab
        window = self.start()
        first = preview(window, "ask", ASK)
        inspected = window.enter("i", "Exact Codex stdin")
        self.assertNotEqual(code(inspected), code(first))
        self.assertIn(ASK, inspected)
        self.assertNotIn("UNSELECTED", inspected)
        window.enter(code(first), "Cancelled")
        stale = preview(window, "change", CHANGE)
        lab.configure(3)
        window.enter(code(stale), "settings or preview changed")
        for wrong in ("", "y", "wrong"):
            preview(window, "ask", ASK)
            window.enter(wrong, "Cancelled")
            window.enter("approve", "to confirm")
            window.enter(wrong, "Cancelled")
        prompt = window.enter("approve", "to confirm")
        window.enter("", "Cancelled")
        second = window.enter("approve", "to confirm")
        self.assertNotEqual(code(prompt, "confirm"), code(second, "confirm"))
        window.enter(code(prompt, "confirm"), "Cancelled")
        window.enter("approve", "to confirm")
        os.write(window.master, b"\x04")
        window.child.wait(timeout=10)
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
        window.enter("back", "Plan v1 · approved")
        guard = window.enter("r", "to save the edit and retire this approval")
        self.assertIn(f"retires approval {decision} of plan v1", guard)
        window.enter("", "Nothing changed. Approval kept")
        request = window.preview("b")
        self.assertIn(f"retires approval {decision} of plan v1", request)
        self.assertIn("even if the request fails", request)
        window.enter("", "Planning cancelled. No request sent")
        self.assertIn("Plan v1 · approved", self.reopen().transcript)
        self.assertEqual(len(self.events()), 3)
        self.assertEqual(len(self.lab.calls()), 3)

    def test_ask_is_never_authority_and_change_requires_withdrawal(self):
        window = self.start(False)
        self.confirm(window)
        approval = self.events()[-1]["entry"]["decision"]
        self.assertFalse(approval["action"]["approve"]["evaluator_review_required"])
        window.enter("change", "withdraw the approval before")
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
        self.assertIn("Which profiles", window.enter("inspect", "Exact Codex stdin"))
        window.enter("", "Cancelled")
        changed = self.turn(window, "ok", "change", "Only user space.", "Plan v2 · Methodology reviewed")
        self.assertIn("Local diff", changed)
        self.assertEqual(self.lab.calls()[-2]["awaiting_clarification"], [CHANGE])
        self.turn(window, "ok", "ask", "Why?", "Agent answer")
        self.assertEqual(self.lab.calls()[-1]["corrections"], [CHANGE, "Only user space."])
        self.assertIn("historical revision", window.enter("show v1"))
        self.assertNotIn("to confirm", window.enter("approve"))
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
        history = window.enter("history", "worker reported a different model")
        self.assertNotIn("PRIVATE_INVALID_REPLY", history)
        self.assertNotIn(b"PRIVATE_DIAGNOSTIC", self.lab.database.read_bytes())
        self.assertIn("Plan v1 · approved", self.confirm(window))
        self.assertEqual(len(self.lab.calls()), 9)

    def test_r_only_edit_invalidates_grant_and_confirmation(self):
        first = self.start(False)
        second = self.reopen()
        decision = first.enter("approve", "to confirm")
        ask = preview(second, "ask", ASK)
        edit = self.lab.open()
        edit.enter(self.draft, "Type review to open")
        edit.enter("r", "historical")
        first.enter(code(decision, "confirm"), "changed. Reload")
        second.enter(code(ask), "changed. Reload")
        self.assertEqual(len(self.lab.calls()), 3)
        self.assert_review_only()
        saved = self.reopen()
        self.assertIn("historical proposal", saved.transcript)
        saved.enter("show", "Collect user and kernel stacks")
        saved.enter("approve", "Decision unavailable")

    def test_pending_correction_and_second_approval_win_over_old_previews(self):
        lab = self.lab
        first = self.start()
        other = self.reopen()
        prompt = first.enter("approve", "to confirm")
        lab.mode("block-change")
        submit(other, preview(other, "change", CHANGE))
        until(lambda: (lab.login / "4.schema").exists())
        first.enter(code(prompt, "confirm"), "changed. Reload")
        first.enter("approve", "correction is pending")
        other.close()
        (lab.login / "release").touch()
        settled(lab, self.proposal, 6)
        first.enter("l", "Plan v2 · Methodology reviewed")
        waiting = first.enter("approve", "to confirm")
        self.confirm(self.reopen())
        first.enter(code(waiting, "confirm"), "changed. Reload")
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
        other.enter("x", "Cancellation recorded")
        settled(lab, self.proposal, 5)
        other.enter("l", "cancelled")
        lab.configure(2)
        lab.mode("block-change")
        prompt = preview(other, "change", CHANGE)
        self.assertIn("2 seconds maximum", prompt)
        submit(other, prompt)
        settled(lab, self.proposal, 7)
        other.enter("l", "deadline expired")
        self.assertEqual(len(lab.calls()), 5)
        self.assertIn("Plan v1 · Methodology reviewed", self.reopen().transcript)

    def test_lost_owner_holds_planning_slot_and_never_redispatches(self):
        lab = self.lab
        window = self.start()
        lab.stop()
        lab.mode("block-change")
        owner = subprocess.Popen(
            [lab.binary, "daemon", "serve"], cwd=lab.empty, env=lab.env,
            stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
        )
        try:
            until(lambda: (lab.home / "daemon.identity").exists())
            submit(window, preview(window, "change", CHANGE))
            until(lambda: (lab.login / "4.schema").exists())
        finally:
            owner.kill()
            owner.wait(timeout=10)
        window.enter("l", "Do not retry")
        other = lab.open()
        other.draft("Which host can profile?")
        other.enter(code(other.preview("b")), "holds the execution slot")
        self.assertEqual(len(lab.calls()), 4)
        window.enter("a", "Nothing is retried")
        window.enter("", "Nothing recorded")
        other.enter(code(other.preview("b")), "holds the execution slot")
        (lab.login / "release").touch()
        orphan = lab.login / "double-error"
        until(lambda: orphan.exists() and "BrokenPipeError" in orphan.read_text())
        orphan.unlink()
        account = window.enter("a", "Nothing is retried")
        window.enter(code(account, "record"), "Accounting recorded")
        self.assertIn("unsettled call accounted for", self.reopen().transcript)
        self.assertEqual(len(lab.calls()), 4)
        lab.mode("ok")
        other.grant(other.preview("b"))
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
        view.enter("approve", "Decision unavailable")
        view.enter("show v1", "Collect user and kernel stacks")


class Retirement(Case):
    """An approval ends once, and only by the action that named it."""

    # The new question, added context and replacement context for E, C and W.
    WORDS = {"e": "Why does Sweep use more CPU?", "c": "Only Linux.", "w": "Keep every check."}

    def propose(self, window, key, marker=""):
        """Stop at the consent for G or at the guard for one of the four edits."""
        if key == "g":
            return window.preview("b")
        if key in self.WORDS:
            window.enter(key, "Enter alone")
            return window.enter(self.WORDS[key], marker)
        return window.enter(key, marker)

    def code(self, prompt, key):
        return code(prompt, "allow" if key == "g" else "save the edit")

    def edit(self):
        """Open the draft menu. A current plan opens its review first."""
        window = self.lab.open(self.lab.empty)
        if "[E] Edit" not in window.enter(self.draft):
            window.enter("back", "[E] Edit")
        return window

    def test_a_lost_replacement_never_restores_the_approval_it_retired(self):
        for mode, calls in (("ok", 6), ("malformed", 4), ("block-select", 4)):
            with self.subTest(replacement=mode):
                self.fresh()
                lab = self.lab
                window = self.start()
                self.confirm(window)
                approval = self.decision()
                window.enter("back", "Plan v1 · approved")
                lab.mode(mode)
                window.grant(window.preview())
                if mode == "block-select":
                    until(lambda: (lab.login / "4.schema").exists())
                    window.enter("x", "Cancellation recorded")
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
                by_id.enter("show", "Collect user and kernel stacks")
                by_id.enter("history", approval)
                by_id.enter("approve", "Decision unavailable")
                by_id.enter("withdraw", "Decision unavailable")
                by_id.enter("ask", "Review request unavailable")
                by_draft = lab.open(lab.empty)
                shown = by_draft.enter(self.draft, "Proposal 1")
                self.assertNotIn("Plan v1 · approved", shown)
                self.assertIn("request 2", shown)
                by_draft.enter("v 1", "Original agent proposal")
                by_draft.enter("v 2", "Cannot verify proposal")
                by_draft.enter("g", "Original directory")
                self.assertNotIn("to allow", by_draft.enter("b", "Planning unavailable"))
                self.assertNotIn("to save the edit", by_draft.enter("r", "Not saved"))
                self.assertEqual(self.saved(), before)

                lab.mode("ok")
                other = lab.open()
                draft = other.draft("Which host can profile?")
                other.enter("r", "Draft saved locally")
                other.grant(other.preview())
                self.assertEqual(lab.assessed(draft)["inputs"]["number"], 1)
                self.assertEqual(len(lab.calls()), calls + 3)
                self.assertNotIn("Plan v1 · approved", self.reopen().transcript)

    def test_an_old_code_never_retires_a_decision_it_did_not_name(self):
        cases = [(key, "replaced") for key in "ecwrg"]
        cases += [("r", "withdrawn"), ("g", "withdrawn"), ("g", "approved")]
        for key, change in cases:
            with self.subTest(key=key, change=change):
                self.fresh()
                first = self.start()
                other = self.reopen()
                shown = None
                if change != "approved":
                    self.confirm(other)
                    shown = self.decision()
                first.enter("back", "Back to draft")
                prompt = self.propose(first, key, "retire this approval")
                if shown:
                    self.assertIn(f"retires approval {shown} of plan v1", prompt)
                else:
                    self.assertNotIn("retires approval", prompt)
                # The first terminal is waiting for its code. The same plan
                # bytes, draft revision and request number stay in place.
                if change != "approved":
                    self.confirm(other, "withdraw")
                if change != "withdrawn":
                    self.confirm(other)
                standing = None if change == "withdrawn" else self.decision()
                self.assertNotEqual(standing, shown)
                before = self.saved()
                refused = first.enter(self.code(prompt, key))
                self.assertEqual(self.saved(), before)
                self.assertIn(CHANGED, refused)
                self.assertIn("[L]", refused)
                self.assertNotIn("[G]", refused)

                # Reload, read a fresh prompt and mean it.
                first.enter("l", "Plan v1 · approv")
                first.enter("back", "Back to draft")
                history = self.events()
                if key == "r" and not standing:
                    first.enter("r", "Draft saved locally")
                else:
                    again = self.propose(first, key, "retire this approval")
                    self.assertNotEqual(self.code(again, key), self.code(prompt, key))
                    if standing:
                        self.assertIn(f"retires approval {standing} of plan v1", again)
                    else:
                        self.assertNotIn("retires approval", again)
                    first.enter(self.code(again, key), "Planning started" if key == "g"
                                else "Draft saved locally")
                if key == "g":
                    self.lab.settled(self.draft, 2)
                self.assertEqual(self.events(), history)
                self.assertIn("Plan v1 · historical proposal", self.reopen().transcript)
                self.assertEqual(len(self.lab.calls()), 4 if key == "g" else 3)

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
                first.enter("back", "Plan v1 · approved")
                other = self.edit()
                edit = self.propose(first, "r", "retire this approval")
                request = self.propose(other, "g")
                with self.lab.connection() as db:
                    db.execute(damage)
                before = self.saved()
                # Codes from a verified preview fail once the check does.
                first.enter(self.code(edit, "r"), "Not saved")
                other.enter(self.code(request, "g"), "Planning request")
                self.assertEqual(self.saved(), before)
                # Without a verified answer there is no code to type.
                for key in ("r", *self.WORDS):
                    refused = self.propose(first, key, "Not saved")
                    self.assertIn("cannot verify", refused)
                    self.assertNotIn("to save the edit", refused)
                fresh = self.edit()
                fresh.enter("g", "Original directory")
                self.assertNotIn("to allow", fresh.enter("b", "Planning unavailable"))
                self.assertEqual(self.saved(), before)
                self.assertEqual(len(self.lab.calls()), 3)

    def test_each_edit_key_retires_only_the_approval_on_its_own_prompt(self):
        lab = self.lab
        window = self.start()
        for number, key in enumerate(("e", "c", "w", "r"), 1):
            if number > 1:
                window.grant(window.preview())
                self.proposal = lab.assessed(self.draft, number)["inputs"]["id"]
                window.enter("l", "Plan v1 · Methodology reviewed")
            self.confirm(window)
            window.enter("back", "Plan v1 · approved")
            before = self.saved()
            guard = self.propose(window, key, "retire this approval")
            self.assertIn(f"retires approval {self.decision()} of plan v1", guard)
            window.enter("", "Nothing changed. Approval kept")
            for reply in ("y", self.code(guard, key)):
                self.propose(window, key, "retire this approval")
                window.enter(reply, "Nothing changed. Approval kept")
            if key in self.WORDS:
                window.enter(key, "Enter alone")
                unchanged = window.enter("", "Nothing changed")
                self.assertNotIn("to save the edit", unchanged)
            self.assertEqual(self.saved(), before)
            guard = self.propose(window, key, "retire this approval")
            window.enter(self.code(guard, key), "Draft saved locally")
            self.assertEqual(len(self.events()), 3)
            self.assertIn("Plan v1 · historical proposal", self.reopen().transcript)
        self.assertEqual(len(lab.calls()), 12)


if __name__ == "__main__":
    BINARY = Path(sys.argv.pop(1)).resolve(strict=True)
    unittest.main(verbosity=2)
