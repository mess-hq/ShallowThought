"""Offline acceptance for the methodology gate, with no live fallback."""

import json
import signal
import subprocess
import sys
import unittest
from contextlib import contextmanager
from pathlib import Path

from methodology import exercise
from review import CHANGE, assessment, canonical, events, planned, preview, settled, submit
from fixture import QUESTION, HERE, Lab, sha, until


@contextmanager
def owner(lab):
    """Only the service started here may be killed at a fixture checkpoint."""
    process = lab.serve(stderr=subprocess.DEVNULL)
    try:
        until(lambda: (lab.home / "daemon.identity").exists())
        yield
        assert process.poll() is None
    finally:
        process.kill()
        assert process.wait(timeout=10) == -signal.SIGKILL


def request(client):
    prompt = client.discuss("methodology")
    for marker in ("one read-only call", "without regenerating", "Cost unknown", "seconds maximum"):
        assert marker in prompt
    return prompt


def confirm(client, verb="approve"):
    client.reload()
    prompt = client.decision(verb)
    return client.commit(prompt)


class Methodology(unittest.TestCase):
    def setUp(self):
        self.lab = Lab(BINARY)
        self.addCleanup(self.lab.close)

    def tearDown(self):
        error = self.lab.login / "double-error"
        if error.exists():
            self.fail(error.read_text())

    def open(self, proposal):
        return self.lab.open(self.lab.empty, review=True, saved=proposal)

    def pending(self):
        lab = self.lab
        lab.mode("block-methodology")
        client = lab.open()
        draft = client.create(QUESTION)
        client.grant(client.preview())
        record = lab.settled(draft)
        until(lambda: (lab.login / "3.process").exists())
        client.close()
        return record["inputs"]["id"], draft

    def recover(self, client, proposal):
        lab = self.lab
        starting = len(lab.calls())
        prior = events(lab, proposal)
        lab.mode("ok")
        submit(client, request(client))
        history = settled(lab, proposal, len(prior) + 2)
        self.assertEqual(len(lab.calls()), starting + 1)
        self.assertEqual(lab.calls()[-1]["role"], "methodology")
        self.assertEqual(history[:-2], prior)
        ref = assessment(history, len(prior), None, "supported")
        client.reload("Ready for your decision")
        client.view("method", ref["sha256"])
        return ref

    def test_sweep_cause_then_feasibility(self):
        self.lab.profiles()
        exercise(self.lab)
        # Keep the published excerpts in order and verbatim even when
        # timestamps and private identities vary.
        lines = iter(self.lab.public_transcript().splitlines())
        guide = (HERE / "methodology-92/README.md").read_text()
        excerpts = guide.split("```text\n")[1:]
        self.assertEqual(len(excerpts), 2)
        for excerpt in excerpts:
            for line in excerpt.split("\n```")[0].splitlines():
                self.assertIn(line, lines)

    def test_without_files_a_counterexample_and_a_passing_input_differ(self):
        lab = self.lab
        client = lab.open()
        draft = client.create("Does reversing a list always preserve its first item?")
        grant = client.preview(inventory=False)
        self.assertIn("up to 2 calls", grant)
        client.grant(grant)
        record = lab.assessed(draft)
        proposal = record["inputs"]["id"]
        self.assertFalse(record["selected"])
        self.assertFalse(events(lab, proposal)[0]["stamp"]["source"]["review_required"])
        client.reload("Proposal ")
        client.reload("One passing input cannot establish")
        client.view("method", "Blocker · plan.stop")
        client.decision("approve", error=True)
        self.assertEqual(len(lab.calls()), 2)
        words = "Apply the suggested correction."
        submit(client, preview(client, "change", words))
        history = settled(lab, proposal, 6)
        ref = assessment(history, 4, history[2]["entry"]["intent"], "supported")
        client.reload("Ready for your decision")
        client.view("method", "single verified counterexample")
        confirm(client)
        action = events(lab, proposal)[-1]["entry"]["decision"]["action"]["approve"]
        self.assertEqual(action, {
            "assessment": ref, "review_flag": False, "evaluator_review_required": False,
        })
        self.assertEqual([c["role"] for c in lab.calls()],
                         ["propose", "methodology", "change", "methodology"])
        for call in lab.calls()[1:]:
            self.assertEqual(call["excerpts"], [])
            self.assertEqual(call["plan"]["observations"], [])
            self.assertNotIn("Sweep", str(call))
        self.assertEqual(lab.calls()[-1]["corrections"], [words])
        self.assertEqual(lab.calls()[2]["methodology"]["findings"][0]["citations"], [])

    def test_clarification_is_a_valid_verdict_and_cannot_be_resampled(self):
        lab = self.lab
        lab.mode("method-missing")
        client, record = planned(lab)
        proposal = record["inputs"]["id"]
        history = events(lab, proposal)
        assessment(history, 0, record, "clarification")
        client.reload("Which sampling modes are permitted?")
        client.decision("approve", "researcher decision is missing", error=True)
        client.discuss("methodology", error=True)
        lab.mode("no-op")
        submit(client, preview(client, "change", CHANGE))
        unchanged = settled(lab, proposal, 4)
        self.assertEqual(unchanged[:2], history)
        self.assertNotIn("assessment_sha256", unchanged[-1]["entry"]["completion"])
        client.reload("no change")
        client.discuss("methodology", error=True)
        self.assertEqual(len(lab.calls()), 4)
        lab.mode("ok")
        submit(client, preview(client, "change", CHANGE))
        history = settled(lab, proposal, 8)
        assessment(history, 6, history[4]["entry"]["intent"], "supported")
        client.reload("Plan v2 · Methodology reviewed")
        self.assertEqual(lab.calls()[-2]["methodology"]["outcome"], "clarification")
        self.assertEqual(lab.calls()[-1]["corrections"], [CHANGE])
        self.assertEqual(len(lab.calls()), 6)

    def test_invalid_verdicts_require_separate_review_only_grants(self):
        lab = self.lab
        lab.mode("method-target")
        client, record = planned(lab)
        proposal = record["inputs"]["id"]
        for i, mode in enumerate((
            "method-target", "method-constraint", "method-bad-quote", "method-contradiction",
            "method-wrong-decision", "method-oversize",
        ), 1):
            if i > 1:
                lab.mode(mode)
                submit(client, request(client))
            history = settled(lab, proposal, 2 * i)
            done = history[-1]["entry"]["completion"]
            oversized = mode == "method-oversize"
            self.assertEqual(done["result"]["validation"], "oversized" if oversized else "invalid_reply")
            self.assertNotIn("assessment_sha256", done)
            self.assertEqual(len(lab.calls()), 2 + i)
            self.assertEqual(lab.calls()[2], lab.calls()[-1])
            client.reload("reply too large" if oversized else "invalid reply")
            client.decision("approve", "Methodology review incomplete", error=True)
            client.view("plan", "Collect user and kernel stacks")
        lab.mode("method-source")
        submit(client, request(client))
        history = settled(lab, proposal, 14)
        ref = assessment(history, 12, None, "supported")
        client.reload("Ready for your decision")
        client.view("method", "Duration::from_micros(50)")
        confirm(client)
        confirm(client, "withdraw")
        client.discuss("methodology", error=True)
        confirm(client)
        for e in events(lab, proposal)[14::2]:
            self.assertEqual(e["entry"]["decision"]["action"]["approve"]["assessment"], ref)
        self.assertEqual(len(lab.calls()), 9)
        self.assertEqual(record, lab.settled(record["inputs"]["draft_id"]))

    def test_pending_detach_cancel_and_stale_review_only_grants(self):
        lab = self.lab
        proposal, _ = self.pending()
        client = self.open(proposal)
        self.assertIn("pending", client.transcript)
        self.assertNotIn("   approve", client.transcript)
        self.assertNotEqual(lab.daemon("stop").returncode, 0)
        client.decision("approve", "Methodology review incomplete", error=True)
        client.discuss("methodology", error=True)
        client.cancel()
        history = settled(lab, proposal, 3)
        self.assertEqual(history[2]["entry"]["completion"]["result"]["status"], "cancelled")
        client.reload("cancelled")
        prompt = request(client)
        inspect = client.inspect("Exact Codex stdin")
        self.assertNotEqual(prompt.handle, inspect.handle)
        client.commit(prompt, error=True)
        settings = request(client)
        lab.configure(30)
        client.commit(settings, "settings or preview changed", error=True)
        self.assertEqual(len(lab.calls()), 3)
        stale = request(client)
        other = self.open(proposal)
        self.recover(other, proposal)
        client.commit(stale, "changed. Reload", error=True)
        self.assertEqual(len(lab.calls()), 4)
        self.assertEqual(lab.calls()[2], lab.calls()[3])

    def test_author_and_reviewer_share_the_operator_deadline(self):
        lab = self.lab
        lab.configure(2)
        lab.mode("block-methodology")
        client = lab.open()
        draft = client.create(QUESTION)
        client.grant(client.preview())
        record = lab.assessed(draft)
        proposal = record["inputs"]["id"]
        intent, completion = events(lab, proposal)
        self.assertEqual(intent["entry"]["intent"]["deadline_ms"], record["accepted_ms"] + 2000)
        self.assertEqual(completion["entry"]["completion"]["result"]["status"], "timeout")
        self.assertEqual(len(lab.calls()), 3)
        back = self.open(proposal)
        self.assertIn("deadline expired", back.transcript)
        back.decision("approve", "Methodology review incomplete", error=True)
        self.recover(back, proposal)

    def test_changed_settings_between_phases_do_not_expand_the_grant(self):
        lab = self.lab
        lab.mode("block-propose")
        client = lab.open()
        draft = client.create(QUESTION)
        client.grant(client.preview())
        until(lambda: (lab.login / "2.process").exists())
        lab.configure(60)
        (lab.login / "release").touch()
        record = lab.settled(draft)
        proposal = record["inputs"]["id"]
        history = settled(lab, proposal, 1)
        self.assertEqual(history[0]["entry"], {"skipped": "settings"})
        self.assertEqual(len(lab.calls()), 2)
        back = self.open(proposal)
        self.assertIn("previewed operator settings", back.transcript)
        self.recover(back, proposal)

    def test_a_late_assessment_after_a_draft_edit_stays_historical(self):
        lab = self.lab
        proposal, draft = self.pending()
        editor = lab.open()
        editor.load(draft)
        editor.save_edit("toggle_review", "historical")
        (lab.login / "release").touch()
        history = settled(lab, proposal, 2)
        reply = history[1]["entry"]["completion"]
        self.assertTrue(reply["superseded"])
        self.assertEqual(reply["result"]["validation"], {"assessment": "supported"})
        self.assertNotIn("assessment_sha256", reply)
        view = self.open(proposal)
        view.view("method", "superseded while pending")
        view.decision("approve", error=True)
        view.discuss("methodology", error=True)
        self.assertEqual(len(lab.calls()), 3)

    def test_restart_between_saving_the_replacement_and_reviewer_intent(self):
        lab = self.lab
        client, record = planned(lab)
        proposal = record["inputs"]["id"]
        client.reload("Ready for your decision")
        lab.stop()
        # Stop just the next intent from committing in this disposable DB.
        # The owner can still save the complete replacement and its digest.
        with lab.connection() as db:
            db.execute("""
                CREATE TRIGGER hold_method BEFORE INSERT ON review_events
                WHEN instr(CAST(NEW.body AS TEXT), '"role":"methodology"') > 0
                BEGIN SELECT RAISE(ABORT, 'offline checkpoint'); END
            """)
        with owner(lab):
            submit(client, preview(client, "change", CHANGE))
            before = settled(lab, proposal, 4)
            v2 = before[3]["entry"]["completion"]["revision_sha256"]
            self.assertTrue(v2)
        with lab.connection() as db:
            db.execute("DROP TRIGGER hold_method")
        self.assertEqual(lab.daemon("start").returncode, 0)
        view = self.open(proposal)
        self.assertIn(v2, view.transcript)
        view.view("plan", "Sample user-space stacks only")
        view.view("method", "no assessment saved")
        view.decision("approve", "Methodology review incomplete", error=True)
        self.assertEqual(events(lab, proposal), before)
        self.assertEqual(len(lab.calls()), 4)
        self.recover(view, proposal)
        self.assertEqual(lab.calls()[-1]["revision"], 2)
        self.assertEqual(lab.calls()[-1]["corrections"], [CHANGE])

    def test_owner_loss_during_review_requires_accounting(self):
        lab = self.lab
        with owner(lab):
            proposal, _ = self.pending()
        back = self.open(proposal)
        self.assertIn("Do not retry", back.transcript)
        back.discuss("methodology", error=True)
        back.decision("approve", "Methodology review incomplete", error=True)
        other = lab.open(lab.empty)
        other.create("Another question?")
        other.commit(other.preview(inventory=False), "holds the execution slot", error=True)
        (lab.login / "release").touch()
        orphan = lab.login / "double-error"
        until(lambda: orphan.exists() and "BrokenPipeError" in orphan.read_text())
        orphan.unlink()
        back.account(back.lost())
        back.view("review", "Settlement, usage and cost unknown")
        self.assertEqual(len(lab.calls()), 3)
        self.recover(back, proposal)

    def test_lost_owner_cannot_resume_or_reuse_a_claude_login_check(self):
        lab = self.lab
        lab.profiles()
        lab.mode("block-check-1")
        with owner(lab):
            client = lab.open()
            draft = client.create(QUESTION)
            client.grant(client.preview())
            proposal = lab.settled(draft)["inputs"]["id"]
            until(lambda: (lab.login / "1.auth").exists())
            client.close()
        back = self.open(proposal)
        self.assertIn("Do not retry", back.transcript)
        back.discuss("methodology", error=True)
        back.decision("approve", "Methodology review incomplete", error=True)
        (lab.login / "release").touch()
        orphan = lab.login / "double-error"
        until(lambda: orphan.exists() and "BrokenPipeError" in orphan.read_text())
        orphan.unlink()
        back.account(back.lost())
        self.assertEqual((len(lab.calls()), len(lab.checks())), (2, 1))
        self.recover(back, proposal)
        self.assertEqual((len(lab.calls()), len(lab.checks())), (3, 2))
        self.assertEqual(lab.recipients()[-1], ["claude", "claude-fable-5"])

    def test_format_four_receipt_needs_withdrawal_review_and_a_fresh_decision(self):
        lab = self.lab
        old = lab.open()
        old.create("Why?")
        old.close()
        fixtures = HERE.parents[1] / "src/experiment/planning"
        raw = (fixtures / "tests/v1/proposal.json").read_bytes().strip()
        receipt = (fixtures / "review/tests/v1.jsonl").read_bytes().splitlines()[0]
        inputs = json.loads(raw)["inputs"]
        draft, proposal = inputs["draft_id"], inputs["id"]
        with lab.connection() as db:
            db.execute("UPDATE drafts SET id=?,directory=?,directory_id=?",
                       (draft, inputs["directory"], inputs["directory_id"]))
            db.execute("INSERT INTO proposals VALUES (?,?,1,0,?,?)", (proposal, draft, sha(raw), raw))
            db.execute("INSERT INTO proposal_heads(draft,proposal,number) VALUES (?,?,1)", (draft, proposal))
            db.execute("INSERT INTO review_events VALUES(?,1,?,?,NULL)", (proposal, sha(receipt), receipt))
            db.execute("INSERT INTO review_heads VALUES(?,?,1,?,NULL)", (proposal, draft, sha(receipt)))
            db.execute("PRAGMA user_version=4")
        client = self.open(proposal)
        self.assertIn("legacy approval without methodology review", client.transcript)
        client.view("review", sha(receipt))
        client.discuss("methodology", error=True)
        self.assertIn("withdraw the approval", client.discuss("change", CHANGE, error=True))
        self.assertIn("no methodology review", client.call("prepare", error=True))
        client.decision("approve", error=True)
        with lab.connection() as db:
            self.assertEqual(db.execute("PRAGMA user_version").fetchone(), (4,))
        self.assertEqual(lab.calls(), [])
        self.assertFalse((lab.home / "daemon.sock").exists())
        confirm(client, "withdraw")
        client.decision("approve", "Methodology review incomplete", error=True)
        submit(client, request(client))
        history = settled(lab, proposal, 4, legacy=1)
        ref = assessment(history, 2, None, "supported")
        client.reload("approval withdrawn")
        confirm(client)
        result = events(lab, proposal, legacy=1)
        self.assertEqual(canonical(result[0]), receipt)
        self.assertEqual(result[-1]["stamp"]["plan_sha256"], result[0]["stamp"]["plan_sha256"])
        self.assertEqual(result[-1]["entry"]["decision"]["action"]["approve"]["assessment"], ref)
        with lab.connection() as db:
            self.assertEqual(db.execute("PRAGMA user_version").fetchone(), (8,))
        self.assertEqual([r["role"] for r in lab.calls()], ["methodology"])

    def test_swapped_assessment_cannot_back_a_pending_approval(self):
        lab = self.lab
        client, first = planned(lab)
        proposal = first["inputs"]["id"]
        client.reload("Ready for your decision")
        previewed = client.decision("approve")
        _, second = planned(lab)
        older = events(lab, proposal)[1]
        newer = events(lab, second["inputs"]["id"])[1]
        substitution = newer["entry"]["completion"]["assessment_sha256"]
        self.assertNotEqual(older["entry"]["completion"]["assessment_sha256"], substitution)
        older["entry"]["completion"]["assessment_sha256"] = substitution
        altered = canonical(older)
        with lab.connection() as db:
            db.execute("UPDATE review_events SET body=?,sha256=? WHERE proposal=? AND number=2",
                       (altered, sha(altered), proposal))
            db.execute("UPDATE review_heads SET sha256=? WHERE proposal=?", (sha(altered), proposal))
        client.commit(previewed, error=True)
        damaged = self.open(proposal)
        self.assertIn("damaged review history", damaged.transcript)
        damaged.decision("approve", error=True)
        self.assertEqual(len(events(lab, proposal)), 2)
        self.assertEqual(len(lab.calls()), 6)


if __name__ == "__main__":
    BINARY = Path(sys.argv.pop(1)).resolve(strict=True)
    unittest.main(verbosity=2)
