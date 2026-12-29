"""Release-CLI proof for generated checks. All provider processes are doubles."""

import json
import os
import shutil
import sys
import time
import unittest
from pathlib import Path

from evaluator import ask, finished, guard, inert, preparations, shown_source, start
from generated import (
    QUESTION, ROLES, approve, author, captures, design, exercise, grant, quoted, verify_preparations,
)
from perspectives import ASTRA, FABLE, SOL, ask as round_preview, finished as round_finished
from review import canonical, planned
from terminal import HERE, Lab, code, sha, until
from test_methodology import confirm, owner
from test_profiles import choose, save


def reply(attempt):
    return json.loads(attempt["completion"]["message"]["Ok"])["answer"]


def blind(window):
    label = "Private blind input · local projection only"
    return quoted(window.enter("evaluator blind", label), label)


def pair_prompt(window):
    return window.enter("prepare checks", "allow these two calls")


class Case(unittest.TestCase):
    def fresh(self, parallel=2, shared=False):
        lab = self.lab = Lab(BINARY)
        self.addCleanup(lab.close)
        self.addCleanup(self.intact, lab)
        guard(lab)
        def settings(text):
            if shared:
                text = text.replace('methodology_reviewer = "claude-fable"',
                                    'methodology_reviewer = "codex-sol"')
            return text.replace("max_parallel = 2", f"max_parallel = {parallel}")
        lab.pooled(settings)
        window, self.proposal = approve(lab)
        self.offset = len(lab.calls())
        self.logins = len(lab.checks())
        return window

    def intact(self, lab):
        (lab.login / "release").touch()
        failure = lab.login / "double-error"
        if failure.exists():
            self.fail(failure.read_text())
        inert(lab)

    def designed(self, parallel=2, shared=False):
        window = self.fresh(parallel, shared)
        self.designer = design(window, self.proposal)
        self.assertEqual(self.spent(), (1, 0))
        return window

    def spent(self):
        return len(self.lab.calls()) - self.offset, len(self.lab.checks()) - self.logins

    def saved(self, number=2):
        return finished(self.lab, self.proposal, number)

    def rows(self):
        return preparations(self.lab, self.proposal)

    def reopen(self):
        return self.lab.open(self.lab.empty, ("--review", self.proposal))

    def controls(self, pair):
        return json.loads(reply(pair["products"]["second"])["suite"])["cases"]

    def retry(self, window, number=3):
        prompt = window.enter("prepare checks", "allow only this one replacement call")
        self.assertIn("1 model call", prompt)
        grant(window, prompt)
        return self.saved(number)


class Separation(Case):
    def test_release_transcript_and_exact_disclosures(self):
        lab = Lab(BINARY)
        self.addCleanup(lab.close)
        transcript, evidence = exercise(lab)
        self.assertEqual(evidence["after_approval"], {
            "confirmations": 2, "calls": 3, "login_checks": 1, "generated_builds": 0,
            "trials": 0, "replay_calls": 0,
        })
        self.assertIn("cost rating low", transcript)
        self.assertIn("cost rating high", transcript)
        lines = iter(transcript.splitlines())
        excerpts = (HERE / "page-order/README.md").read_text().split("```text\n")[1:]
        self.assertEqual(len(excerpts), 3)
        for excerpt in excerpts:
            for line in excerpt.split("\n```")[0].splitlines():
                self.assertIn(line, lines)

    def run_variant(self, mode):
        window = self.designed()
        lab = self.lab
        lab.mode(mode)
        pair = author(window, self.proposal)
        self.assertTrue(pair["draft"] and pair["products"]["proposed"])
        self.assertEqual(self.spent(), (3, 1))
        self.assertIsNone(pair["stop"])
        self.assertIn("proposed answers as received", window.enter("evaluator controls"))
        result = window.enter("prepare checks", "4 proposed · independent validation pending")
        self.assertIn("Qualification unavailable", result)
        self.assertNotIn("verdict", result)
        private = pair["products"]["proposed"]
        public = blind(window)
        self.assertEqual(set(public), {"version", "requirements", "public_contract", "records"})
        self.assertEqual(len(public["requirements"]), 4)
        self.assertEqual(set(public["records"]), {f"record-{n:02}" for n in range(1, 5)})
        self.assertEqual(sha(canonical(public)), private["blind_sha256"])
        cases = self.controls(pair)
        self.assertEqual(set(private["mapping"].values()), {c["id"] for c in cases})
        for handle, name in private["mapping"].items():
            original = next(c for c in cases if c["id"] == name)
            self.assertEqual(public["records"][handle], original["input"])
        for key in ("CONTROL_ONLY", "SOURCE_ONLY", "OTHER_PRIVATE", "REVIEW_ONLY",
                    '"expected"', '"target"', '"exercises"', '"reason"', "sha256"):
            self.assertNotIn(key.encode(), canonical(public))
        wire = captures(lab, self.offset)
        for raw, schema in wire.values():
            for marker in (b"CONTROL_ONLY", b"SOURCE_ONLY", b"OTHER_PRIVATE", b"7,7,9"):
                self.assertNotIn(marker, raw + schema)
        window.close()
        lab.stop()
        return wire, cases, pair["draft"]["source_sha256"], canonical(public)

    def test_answer_source_and_private_case_metadata_do_not_cross(self):
        wire, cases, source, public = self.run_variant("ok")
        for case, (pages, state) in zip(cases, [
            ([[7], [7, 9]], "holds"), ([[7], [9]], "fails"),
            ([[7, 9], [7]], "fails"), ([[7]], "blocked"),
        ], strict=True):
            original, *delivery = case["input"]["observations"]
            self.assertEqual(original["ids"], [7, 7, 9])
            self.assertEqual(original.get("complete"), True if state != "blocked" else None)
            self.assertEqual([row["ids"] for row in delivery], pages)
            self.assertEqual(case["expected"][1]["state"], state)
            self.assertEqual(case["target"], "sequence")

        sent, wrong, same_source, same_public = self.run_variant("wrong")
        self.assertEqual(wire, sent)
        self.assertEqual((source, public), (same_source, same_public))
        self.assertEqual(wrong[2]["expected"][1]["state"], "holds")
        wrong[2]["expected"][1]["state"] = "fails"
        self.assertEqual(wrong, cases)
        sent, same_cases, other_source, same_public = self.run_variant("changed-source")
        self.assertEqual((wire, cases, public), (sent, same_cases, same_public))
        self.assertNotEqual(source, other_source)
        sent, changed, _, same_public = self.run_variant("new-labels")
        self.assertNotEqual(cases, changed)
        self.assertEqual((wire, public), (sent, same_public))

    def test_designer_renames_reach_both_assignments_without_a_rebuild(self):
        for mode, field, check in (("ok", "ids", "sequence"), ("rename", "private_ids_marker", "preserved")):
            window = self.fresh()
            self.lab.mode(mode)
            frozen = design(window, self.proposal)["products"]["contract"]["files"]
            pair = author(window, self.proposal)
            wire = captures(self.lab, self.offset)
            for role in ROLES[1:]:
                self.assertEqual(json.loads(wire[role][0])["public_contract"], frozen)
            self.assertEqual(json.loads(frozen["guide"])["interface"]["fields"][1]["name"], field)
            self.assertEqual(json.loads(frozen["declaration"])["checks"][1]["name"], check)
            self.assertIn(f'json:"{field}"', reply(pair["attempt"])["source"])
            self.assertIn(field, self.controls(pair)[0]["input"]["observations"][0])
            self.assertEqual(check, self.controls(pair)[0]["target"])
            self.assertNotIn(f'"{field}"'.encode(), wire["control_author"][1])
            if mode == "ok":
                first = wire
            else:
                self.assertEqual(first["contract_designer"], wire["contract_designer"])
                for role in ROLES[1:]:
                    self.assertNotEqual(first[role][0], wire[role][0])
                    self.assertEqual(first[role][1], wire[role][1])
            window.close()
            self.lab.stop()

    def test_same_profile_distinct_sessions_and_no_material_in_export(self):
        window = self.designed(shared=True)
        prompt = pair_prompt(window)
        self.assertIn("Shared model", prompt)
        self.assertIn("correlated mistakes", prompt)
        grant(window, prompt)
        self.saved()
        self.assertEqual(self.spent(), (3, 0))
        captures(self.lab, self.offset)
        self.assertEqual(self.lab.recipients()[-3:], [["codex", SOL]] * 3)
        window.enter("evaluator source", "SOURCE_ONLY")
        window.enter("evaluator controls", "CONTROL_ONLY")
        for action in ("l", "show", "history", "evaluator history", "evaluator 2 history",
                       "evaluator checks", "prepare checks"):
            view = window.enter(action)
            self.assertNotIn("CONTROL_ONLY", view)
            self.assertNotIn("SOURCE_ONLY", view)
        window.enter("back", "Back to draft")
        path, saved = save(window, "m", "page-order")
        self.assertEqual(saved["question"], QUESTION)
        for marker in ("CONTROL_ONLY", "SOURCE_ONLY", "7,7,9", "public_contract",
                       "contract_designer", "record-01", "preserves every original ID"):
            self.assertNotIn(marker, path.read_text())
        self.assertEqual(self.spent(), (3, 0))

    def test_both_completion_orders_and_serial_delivery_have_identical_inputs(self):
        for parallel, first in ((2, SOL), (2, FABLE), (1, SOL)):
            window = self.designed(parallel)
            lab = self.lab
            lab.mode("block-evaluator", SOL)
            lab.mode("block-control_author", FABLE)
            grant(window, pair_prompt(window))
            lab.ready(SOL)
            if parallel == 2:
                lab.ready(FABLE)
            else:
                self.assertEqual(self.spent(), (2, 0))
            lab.release(first)

            def one_settled():
                held, row = self.rows()[1]
                a, b = row["attempt"], row["products"]["second"]
                done = [model for model, attempt in ((SOL, a), (FABLE, b))
                        if attempt and attempt["completion"]]
                return held and done == [first]

            until(one_settled)
            lab.ready(FABLE)
            lab.release(FABLE if first == SOL else SOL)
            pair = self.saved()
            self.assertEqual(pair["inputs"]["generated"]["parallel"], parallel)
            self.assertEqual(pair["deadline_ms"] - pair["accepted_ms"], 300000)
            self.assertEqual(self.spent(), (3, 1))
            sample = captures(lab, self.offset), canonical(blind(window)), pair["draft"]["source_sha256"]
            if parallel == 2 and first == SOL:
                baseline = sample
            else:
                self.assertEqual(baseline, sample)
            window.close()
            lab.stop()


class Consent(Case):
    def test_cancel_eof_and_inspection_use_no_calls_at_either_gate(self):
        window = self.fresh()
        for expected, purpose in ((0, "allow"), (1, "accept")):
            if expected:
                design(window, self.proposal)
            prompt = window.enter("prepare checks", "Type ")
            after = window.enter("i", "Exact stdin")
            self.assertNotEqual(code(after, purpose), code(prompt, purpose))
            window.enter(code(prompt, purpose), "Cancelled. No request sent.")
            window.enter("prepare checks", "Type ")
            window.enter("", "Cancelled. No request sent.")
            window.enter("prepare checks", "Type ")
            os.write(window.master, b"\x04")
            self.assertEqual(window.child.wait(timeout=10), 0)
            window.close()
            self.assertEqual(len(self.rows()), expected)
            self.assertEqual(self.spent(), (expected, 0))
            window = self.reopen()
        before = self.rows()
        window.enter("evaluator contract", "Generated public contract")
        prompt = pair_prompt(window)
        choose(window, "reviewer", "codex-astra")
        changed = window.enter("2", "allow these two calls")
        self.assertNotEqual(code(prompt, "accept"), code(changed, "accept"))
        self.assertIn("codex-astra", changed)
        window.enter(code(prompt, "accept"), "Cancelled. No request sent.")
        self.assertEqual(before, self.rows())
        self.assertEqual(self.spent(), (1, 0))

    def test_changed_contract_and_replaced_approval_invalidate_pending_codes(self):
        window = self.designed()
        other = self.reopen()
        first = pair_prompt(window)
        other.enter("prepare checks redesign", "one contract design call")
        other.enter("", "Cancelled")
        self.assertEqual(len(self.rows()), 1)
        self.lab.mode("rename")
        grant(other, other.enter("prepare checks redesign", "one contract design call"))
        changed = self.saved()
        self.assertNotEqual(self.designer["products"]["contract"]["files"],
                            changed["products"]["contract"]["files"])
        window.enter(code(first, "accept"), "another evaluator preparation was saved")
        window.enter("evaluator 1 contract", "sequence")
        window.enter("evaluator contract", "preserved")
        later = pair_prompt(window)
        confirm(other, "withdraw")
        confirm(other)
        self.assertNotIn("Checks requested", window.enter(code(later, "accept")))
        window.enter("evaluator checks", "Historical")
        window.enter("prepare checks", "one contract design call")
        window.enter("", "Cancelled")
        self.assertEqual(len(self.rows()), 2)
        self.assertEqual(self.spent(), (2, 0))

    def test_invalid_and_unsupported_design_leave_authors_unspent(self):
        window = self.fresh()
        for n, (mode, reason) in enumerate([
            ("unable-contract_designer", "Which snapshot is authoritative?"),
            ("gap", "has no check or collector duty"),
            ("cycle", "cyclic check dependency"),
        ], 1):
            self.lab.mode(mode)
            grant(window, window.enter("prepare checks", "one contract design call"))
            refused = self.saved(n)
            self.assertIsNone(refused["products"]["contract"])
            self.assertIsNone(refused["products"]["second"])
            self.assertTrue(refused["products"]["receipts"][0])
            self.assertIsNone(refused["products"]["receipts"][1])
            summary = window.enter("evaluator checks", "unable to complete" if n == 1 else reason)
            private = window.enter("evaluator contract", "Designer reply as received")
            if n == 1:
                self.assertNotIn(reason, summary)
                self.assertIn(reason, private)
            self.assertEqual(self.spent(), (n, 0))
            self.assertEqual([r["role"] for r in self.lab.calls()[self.offset:]], [ROLES[0]] * n)

    def test_two_author_codes_compete_for_one_reservation_and_share_the_slot(self):
        window = self.designed()
        lab = self.lab
        rival, plan = planned(lab)
        rival.enter("l", "Ready for your decision")
        self.offset, self.logins = len(lab.calls()), len(lab.checks())
        first = pair_prompt(window)
        lab.hold(ASTRA)
        prompt = round_preview(rival, "codex-astra")
        rival.enter(code(prompt, "authorize this round"), "Perspectives started")
        lab.ready(ASTRA)
        window.enter(code(first, "accept"), "holds the execution slot")
        self.assertEqual(len(self.rows()), 1)
        lab.release(ASTRA)
        round_finished(lab, plan["inputs"]["id"])
        rival.enter("l", "1 of 1 reply")
        self.assertEqual(self.spent(), (1, 0))
        other = self.reopen()
        prompts = [pair_prompt(w) for w in (window, other)]
        lab.mode("block-evaluator", SOL)
        lab.mode("block-control_author", FABLE)
        for w, prompt in zip((window, other), prompts, strict=True):
            w.send(code(prompt, "accept"))
        self.assertEqual(sum("Checks requested" in w.read() for w in (window, other)), 1)
        lab.ready(SOL, FABLE)
        self.assertEqual(len(self.rows()), 2)
        blocked = round_preview(rival, "codex-astra")
        rival.enter(code(blocked, "authorize this round"), "holds the execution slot")
        lab.release(FABLE)
        lab.release(SOL)
        self.assertTrue(self.saved()["draft"])
        self.assertEqual(self.spent(), (3, 1))


class Retry(Case):
    def test_explicit_replacement_discloses_a_shared_model_in_either_direction(self):
        for role, mode, failed, seat, replacement, checks in (
            ("control_author", "bad-type", FABLE, "reviewer", "codex-sol", 1),
            ("evaluator", "fail-evaluator", SOL, "planner", "claude-fable", 2),
        ):
            with self.subTest(role=role):
                window = self.designed()
                lab = self.lab
                lab.mode(mode, failed)
                pair = author(window, self.proposal)
                wire = captures(lab, self.offset)
                original = window.enter("prepare checks", "allow only this one replacement call")
                self.assertNotIn("Shared model", original)
                choose(window, seat, replacement)
                updated = window.enter("2", "allow only this one replacement call")
                self.assertNotEqual(code(original), code(updated))
                self.assertIn("Shared model", updated)
                self.assertIn("1 model call", updated)
                inspected = window.enter("i", "correlated mistakes")
                self.assertNotEqual(code(updated), code(inspected))
                self.assertEqual(self.spent(), (3, 1))
                grant(window, inspected)
                result = self.saved(3)
                self.assertTrue(result["draft"] or result["products"]["proposed"])
                self.assertEqual(self.spent(), (4, checks))
                self.assertEqual(pair, self.rows()[1][1])
                self.assertEqual(wire[role], tuple(
                    (lab.login / f"{self.offset+4}.{s}").read_bytes()
                    for s in ("stdin", "schema-bytes")))
                window.enter("evaluator checks", "4 proposed")
                window.enter("evaluator 3 history", "Shared model")
                window.close()
                lab.stop()

    def test_refused_controls_keep_the_draft_and_retry_only_the_missing_role(self):
        window = self.designed()
        lab = self.lab
        lab.mode("bad-type", FABLE)
        pair = author(window, self.proposal)
        wire = captures(lab, self.offset)
        self.assertTrue(pair["draft"])
        self.assertIsNone(pair["products"]["proposed"])
        self.assertEqual(len(self.controls(pair)), 4)
        window.enter("evaluator checks", "only the missing control author")
        window.enter("evaluator controls", "mistyped observation field")
        window.enter("prepare", "already has a draft")
        window.enter("prepare checks redesign", "no counted author work")
        lab.mode("oversize-cases", FABLE)
        oversized = self.retry(window)
        self.assertEqual(oversized["attempt"]["completion"]["validation"], "oversized")
        self.assertGreater(len(oversized["attempt"]["completion"]["message"]["Ok"]), 32768)
        self.assertIsNone(oversized["products"]["proposed"])
        prompt = window.enter("prepare checks", "Control author only")
        choose(window, "reviewer", "codex-astra")
        changed = window.enter("2", "allow only this one replacement call")
        self.assertNotEqual(code(prompt), code(changed))
        self.assertIn("codex-astra", changed)
        window.enter(code(prompt), "Cancelled")
        self.assertEqual(self.spent(), (4, 2))
        result = self.retry(window, 4)
        self.assertTrue(result["products"]["proposed"])
        self.assertEqual(lab.recipients()[-1], ["codex", ASTRA])
        self.assertEqual(self.spent(), (5, 2))
        for n in (4, 5):
            self.assertEqual(wire["control_author"],
                             tuple((lab.login / f"{self.offset+n}.{s}").read_bytes()
                                   for s in ("stdin", "schema-bytes")))
        self.assertEqual(pair, self.rows()[1][1])
        self.assertEqual(sum(r["draft"] is not None for _, r in self.rows()), 1)
        window.enter("prepare checks", "4 proposed")
        window.enter("evaluator 2 controls", "mistyped observation field")
        source = shown_source(window.enter("evaluator source", "SOURCE_ONLY"))
        self.assertEqual(pair["draft"]["source_sha256"], sha(source.encode()))
        self.assertEqual(self.spent(), (5, 2))

    def test_failed_evaluator_retains_controls_and_needs_no_control_runtime_on_retry(self):
        window = self.designed()
        lab = self.lab
        lab.mode("fail-evaluator", SOL)
        pair = author(window, self.proposal)
        self.assertIsNone(pair["draft"])
        self.assertTrue(pair["products"]["proposed"])
        before = blind(window)
        window.enter("prepare checks redesign", "no counted author work")
        window.enter("prepare", "only the missing author")
        window.enter("evaluator checks", "only the missing evaluator author")
        lab.mode("ok", SOL)
        (lab.bin / "claude").unlink()
        result = self.retry(window)
        self.assertTrue(result["draft"])
        self.assertEqual(result["inputs"]["stdin_sha256"], pair["inputs"]["stdin_sha256"])
        self.assertEqual(self.spent(), (4, 1))
        self.assertEqual(before, blind(window))
        self.assertEqual(pair, self.rows()[1][1])
        window.enter("prepare checks", "independent validation pending")
        self.assertEqual(self.spent(), (4, 1))

    def test_failed_login_and_refusal_each_need_one_fresh_grant(self):
        window = self.designed()
        lab = self.lab
        lab.mode(f"deny-check-{self.logins+1}")
        lab.mode("unable-evaluator", SOL)
        pair = author(window, self.proposal)
        self.assertIsNone(pair["products"]["second"]["sent_ms"])
        self.assertIsNone(pair["draft"])
        self.assertEqual(self.spent(), (2, 1))
        status = window.enter("evaluator checks", "no prompt sent")
        self.assertIn("2 authoring calls · 0 builds · 0 trials", status)
        lab.mode("ok", SOL)
        self.assertTrue(self.retry(window)["draft"])
        self.assertEqual(self.spent(), (3, 1))
        self.assertTrue(self.retry(window, 4)["products"]["proposed"])
        self.assertEqual(self.spent(), (4, 2))
        self.assertEqual([r["role"] for r in lab.calls()[self.offset:]],
                         ["contract_designer", "evaluator", "evaluator", "control_author"])


class Recovery(Case):
    def test_failed_cancel_checkpoint_closes_the_queue_but_keeps_the_receipt(self):
        window = self.designed(1)
        lab = self.lab
        owner_before = lab.daemon("status").stdout
        lab.mode("block-evaluator", SOL)
        grant(window, pair_prompt(window))
        lab.ready(SOL)
        window.enter("l", "Evaluator · pending")
        with lab.connection() as db:
            db.execute("""
                CREATE TRIGGER reject_cancel BEFORE UPDATE ON preparations
                WHEN json_extract(CAST(NEW.body AS TEXT), '$.stop') = 'cancelled'
                BEGIN SELECT RAISE(ABORT, 'offline cancellation checkpoint'); END
            """)
        window.enter("x", "Cannot confirm cancellation")
        with lab.connection() as db:
            db.execute("DROP TRIGGER reject_cancel")
        lab.release(SOL)
        interrupted = self.saved()
        self.assertEqual(interrupted["stop"], "interrupted")
        self.assertIsNotNone(interrupted["draft"])
        self.assertIsNone(interrupted["products"]["second"])
        window.enter("prepare checks", "Control author only")
        window.enter("", "Cancelled")
        self.assertEqual(self.spent(), (2, 0))
        self.assertEqual(lab.daemon("status").stdout, owner_before)

    def test_failed_send_checkpoint_releases_the_serial_slot_without_restart(self):
        window = self.designed(1)
        lab = self.lab
        owner_before = lab.daemon("status").stdout
        self.assertIn("daemon ready", owner_before)
        pair_prompt(window)
        choose(window, "planner", "claude-fable")
        preview = window.enter("2", "allow these two calls")
        # A successful prompt-free check is followed by a failed send
        # transaction. Recording the unsent launch failure still works.
        with lab.connection() as db:
            db.execute("""
                CREATE TRIGGER reject_send BEFORE UPDATE ON preparations
                WHEN json_type(CAST(OLD.body AS TEXT), '$.attempt.sent_ms') = 'null'
                 AND json_type(CAST(NEW.body AS TEXT), '$.attempt.sent_ms') = 'integer'
                BEGIN SELECT RAISE(ABORT, 'offline send checkpoint'); END
            """)
        grant(window, preview)
        until(lambda: (self.rows()[1][1]["attempt"] or {}).get("completion"))
        with lab.connection() as db:
            db.execute("DROP TRIGGER reject_send")
        interrupted = self.saved()
        self.assertEqual(interrupted["stop"], "interrupted")
        self.assertIsNone(interrupted["attempt"]["sent_ms"])
        completion = interrupted["attempt"]["completion"]
        self.assertTrue(completion["preflight_confirmed"])
        self.assertEqual(completion["message"], {"Err": "launch"})
        self.assertIsNone(interrupted["products"]["second"])
        self.assertEqual(self.spent(), (1, 1))
        window.enter("evaluator checks", "only the missing evaluator author")
        window.enter("prepare checks", "Evaluator author only")
        window.enter("", "Cancelled")
        self.assertEqual(self.spent(), (1, 1))
        self.assertEqual(lab.daemon("status").stdout, owner_before)

    def reject_evaluator_receipt(self):
        # Refuse only the evaluator's attempted receipt. The other call can
        # still write its own disposition and the owner can reconcile.
        with self.lab.connection() as db:
            db.execute("""
                CREATE TRIGGER reject_receipt BEFORE UPDATE ON preparations
                WHEN instr(CAST(NEW.body AS TEXT), '"validation":"evaluator"') > 0
                BEGIN SELECT RAISE(ABORT, 'offline write failure'); END
            """)

    def test_failed_settlement_closes_an_unfinished_login_and_blocks_new_work(self):
        window = self.designed()
        lab = self.lab
        lab.mode("block-evaluator", SOL)
        lab.mode(f"block-check-{self.logins+1}")
        grant(window, pair_prompt(window))
        lab.ready(SOL, "claude")
        self.reject_evaluator_receipt()
        lab.release(SOL)
        try:
            until(lambda: self.rows()[1][1]["stop"] == "uncertain")
        finally:
            lab.release("claude")
        held, failed = self.rows()[1]
        self.assertTrue(held)
        self.assertIsNone(failed["attempt"]["completion"])
        self.assertIsNone(failed["products"]["receipts"][0])
        self.assertIsNone(failed["products"]["second"]["sent_ms"])
        self.assertTrue(failed["products"]["receipts"][1])
        self.assertEqual(self.spent(), (2, 1))
        window.enter("prepare checks", "Evaluator preparation unavailable")
        with lab.connection() as db:
            db.execute("DROP TRIGGER reject_receipt")
        prompt = window.enter("a", "Nothing is retried")
        window.enter(code(prompt, "record"), "Accounting recorded")
        self.assertEqual(self.saved()["stop"], "accounted")
        window.enter("prepare checks", "Evaluator author only")
        window.enter("", "Cancelled")
        self.assertEqual(self.spent(), (2, 1))

    def test_failed_settlement_preserves_an_already_delivered_sibling(self):
        window = self.designed()
        lab = self.lab
        lab.mode("block-evaluator", SOL)
        lab.mode("block-control_author", FABLE)
        grant(window, pair_prompt(window))
        lab.ready(SOL, FABLE)
        self.reject_evaluator_receipt()
        sent = lab.calls()
        number = next(i for i, call in enumerate(sent, 1) if call["role"] == "evaluator")
        _, workspace = json.loads((lab.login / f"{number}.process").read_bytes())
        lab.release(SOL)
        until(lambda: not Path(workspace).exists())
        lab.release(FABLE)
        until(lambda: self.rows()[1][1]["stop"] == "uncertain")
        held, failed = self.rows()[1]
        self.assertTrue(held)
        self.assertIsNone(failed["attempt"]["completion"])
        self.assertTrue(failed["products"]["proposed"])
        self.assertFalse(failed["products"]["second"]["late"])
        self.assertEqual(self.spent(), (3, 1))
        window.enter("l", "4 proposed")
        window.enter("prepare checks", "Evaluator preparation unavailable")
        with lab.connection() as db:
            db.execute("DROP TRIGGER reject_receipt")
        prompt = window.enter("a", "Nothing is retried")
        window.enter(code(prompt, "record"), "Accounting recorded")
        self.assertEqual(self.saved()["stop"], "accounted")
        lab.mode("ok", SOL)
        self.assertTrue(self.retry(window)["draft"])
        self.assertEqual(self.spent(), (4, 1))
        window.enter("evaluator checks", "4 proposed")

    def test_expiry_while_waiting_to_settle_retains_only_timely_results(self):
        for parallel in (1, 2):
            with self.subTest(parallel=parallel):
                window = self.designed(parallel)
                lab = self.lab
                lab.config.write_text(lab.config.read_text().replace("seconds = 300", "seconds = 3"))
                lab.mode("block-evaluator", SOL)
                grant(window, pair_prompt(window))
                lab.ready(SOL)
                if parallel == 2:
                    until(lambda: self.rows()[1][1]["products"]["proposed"])
                deadline = self.rows()[1][1]["deadline_ms"]
                # The double can return a valid response now. Only the owner's
                # write transaction has to wait until the common grant expires.
                with lab.connection() as writer:
                    writer.execute("BEGIN IMMEDIATE")
                    lab.release(SOL)
                    until(lambda: time.time_ns() // 1_000_000 >= deadline)
                    writer.execute("COMMIT")
                pair = self.saved()
                completion = pair["attempt"]["completion"]
                self.assertEqual(completion["validation"], "evaluator")
                self.assertGreaterEqual(completion["settled_ms"], deadline)
                self.assertEqual(pair["stop"], "expired")
                self.assertTrue(pair["attempt"]["late"])
                self.assertTrue(pair["products"]["receipts"][0])
                self.assertEqual(self.spent(), (1 + parallel, parallel - 1))
                status = window.enter("evaluator checks", "No counted draft")
                self.assertIn("only the missing evaluator author", status)
                self.assertIn("Evaluator · draft received · historical only, not counted", status)
                self.assertNotIn("Historical ·", status)
                window.enter("evaluator 2 source", "Historical · it arrived after its call was stopped")
                if parallel == 1:
                    self.assertIsNone(pair["products"]["second"])
                else:
                    self.assertIn("4 proposed", status)
                    self.assertFalse(pair["products"]["second"]["late"])
                    views = ("contract", "controls", "blind", "history", "2 history")
                    for part in views:
                        view = window.enter(f"evaluator {part}", "For approved plan")
                        self.assertNotIn("Historical ·", view)
                    confirm(window, "withdraw")
                    for part in views:
                        window.enter(f"evaluator {part}", "Historical ·")
                    self.assertEqual(self.spent(), (3, 1))
                window.close()
                lab.stop()

    def test_detach_after_either_grant_and_reopen_twice(self):
        window = self.fresh()
        lab = self.lab
        lab.mode("block-contract_designer", SOL)
        grant(window, window.enter("prepare checks", "one contract design call"))
        lab.ready(SOL)
        window.close()
        back = self.reopen()
        back.enter("evaluator checks", "Designer · pending")
        lab.release(SOL)
        self.assertTrue(self.saved(1)["products"]["contract"])
        lab.mode("ok", SOL)
        lab.mode("block-control_author", FABLE)
        grant(back, pair_prompt(back))
        lab.ready(FABLE)
        back.close()
        again = self.reopen()
        again.enter("evaluator checks", "Controls · pending")
        lab.release(FABLE)
        pair = self.saved()
        again.close()
        for _ in range(2):
            returned = self.reopen()
            self.assertIn("4 proposed", returned.transcript)
            returned.enter("prepare checks", "independent validation pending")
            returned.close()
        self.assertEqual(self.rows()[1], (False, pair))
        self.assertEqual(self.spent(), (3, 1))

    def test_withdrawal_before_intent_and_restart_suppress_both_launches(self):
        window = self.designed()
        lab = self.lab
        lab.stop()
        with owner(lab):
            prompt = pair_prompt(window)
            with lab.connection() as db:
                db.execute("""
                    CREATE TRIGGER pause_dispatch BEFORE UPDATE ON preparations
                    BEGIN SELECT RAISE(ABORT, 'offline barrier'); END
                """)
            grant(window, prompt)
            held, record = self.rows()[1]
            self.assertTrue(held)
            self.assertIsNone(record["attempt"])
            self.assertIsNone(record["products"]["second"])
            confirm(window, "withdraw")
        with lab.connection() as db:
            db.execute("DROP TRIGGER pause_dispatch")
        self.assertEqual(lab.daemon("start").returncode, 0)
        stopped = self.saved()
        self.assertEqual(stopped["stop"], "interrupted")
        self.assertEqual(stopped["products"]["receipts"], [None, None])
        window.enter("evaluator checks", "Historical")
        confirm(window)
        window.enter("prepare checks", "one contract design call")
        window.enter("", "Cancelled")
        self.assertEqual(self.spent(), (1, 0))

    def test_withdrawal_during_designer_login_spends_no_model_call(self):
        window = self.fresh()
        lab = self.lab
        lab.mode(f"block-check-{self.logins+1}")
        window.enter("prepare checks", "one contract design call")
        choose(window, "planner", "claude-fable")
        grant(window, window.enter("2", "one contract design call"))
        lab.ready("claude")
        self.assertEqual(lab.logins()[-1]["stdin"], 0)
        confirm(window, "withdraw")
        lab.release("claude")
        lost = self.saved(1)
        self.assertEqual(lost["retired"]["reason"], "withdrawn")
        self.assertIsNone(lost["attempt"]["sent_ms"])
        self.assertIsNone(lost["products"]["contract"])
        self.assertEqual(self.spent(), (0, 1))
        window.enter("evaluator checks", "Historical")
        window.enter("prepare checks", "Evaluator preparation unavailable")

    def test_changed_settings_close_the_login_gate_and_preserve_a_settled_sibling(self):
        window = self.designed(1)
        lab = self.lab
        lab.mode(f"block-check-{self.logins+1}")
        grant(window, pair_prompt(window))
        lab.ready("claude")
        original = lab.config.read_text()
        lab.config.write_text(original.replace("seconds = 300", "seconds = 120"))
        lab.release("claude")
        stopped = self.saved()
        self.assertEqual(stopped["stop"], "cancelled")
        self.assertTrue(stopped["products"]["settings_changed"])
        self.assertTrue(stopped["draft"])
        self.assertIsNone(stopped["products"]["second"]["sent_ms"])
        self.assertEqual(self.spent(), (2, 1))
        window.enter("evaluator checks", "settings could no longer be verified")
        self.assertTrue(self.retry(window)["products"]["proposed"])
        self.assertEqual(self.spent(), (3, 2))

    def test_withdrawal_after_one_delivery_stops_the_queued_sibling(self):
        for mode, who in (("block-evaluator", SOL), ("block-check", "claude")):
            window = self.designed(1)
            lab = self.lab
            login = who == "claude"
            lab.mode(f"block-check-{self.logins+1}" if login else mode)
            grant(window, pair_prompt(window))
            lab.ready(who)
            self.assertEqual(self.spent(), (2, int(login)))
            confirm(window, "withdraw")
            lab.release(who)
            lost = self.saved()
            self.assertEqual(lost["retired"]["reason"], "withdrawn")
            if login:
                self.assertTrue(lost["draft"])
                self.assertIsNone(lost["products"]["second"]["sent_ms"])
            else:
                self.assertTrue(lost["attempt"]["late"])
                self.assertIsNone(lost["products"]["second"])
            self.assertIsNone(lost["products"]["proposed"])
            self.assertEqual(self.spent(), (2, int(login)))
            window.enter("evaluator checks", "Historical")
            confirm(window)
            window.enter("evaluator checks", "a later decision replaced it")
            window.enter("prepare checks", "one contract design call")
            window.enter("", "Cancelled")
            self.assertEqual(self.spent(), (2, int(login)))
            window.close()
            lab.stop()

    def test_lost_owner_never_dispatches_the_queue_or_invents_a_receipt(self):
        window = self.designed(1)
        lab = self.lab
        lab.stop()
        lab.mode("block-evaluator", SOL)
        with owner(lab):
            grant(window, pair_prompt(window))
            lab.ready(SOL)
            window.close()
            self.assertEqual(self.spent(), (2, 0))
        for _ in range(2):
            back = self.reopen()
            back.enter("evaluator checks", "owner lost")
            back.enter("prepare checks", "Evaluator preparation unavailable")
            back.close()
        self.assertEqual(lab.daemon("start").returncode, 0)
        lab.release(SOL)
        orphan = lab.login / "double-error"
        until(lambda: orphan.exists() and "BrokenPipeError" in orphan.read_text())
        orphan.unlink()
        back = self.reopen()
        prompt = back.enter("a", "Nothing is retried")
        self.assertIn("every outstanding process", prompt)
        back.enter(code(prompt, "record"), "Accounting recorded")
        lost = self.saved()
        self.assertEqual(lost["stop"], "accounted")
        self.assertIsNone(lost["attempt"]["completion"])
        self.assertIsNone(lost["products"]["second"])
        self.assertEqual(lost["products"]["receipts"], [None, None])
        self.assertEqual(self.spent(), (2, 0))
        lab.mode("ok", SOL)
        self.assertTrue(self.retry(back)["draft"])
        self.assertTrue(self.retry(back, 4)["products"]["proposed"])
        self.assertEqual(self.spent(), (4, 1))
        self.assertEqual(self.rows()[1][1], lost)
        self.assertEqual(sum(r["draft"] is not None for _, r in self.rows()), 1)

    def test_loss_with_both_authors_in_flight_accounts_for_each_uncertain_delivery(self):
        window = self.designed()
        lab = self.lab
        lab.stop()
        lab.mode("block-evaluator", SOL)
        lab.mode("block-control_author", FABLE)
        with owner(lab):
            grant(window, pair_prompt(window))
            lab.ready(SOL, FABLE)
        self.assertEqual(self.spent(), (3, 1))
        for model in (SOL, FABLE):
            lab.release(model)
            orphan = lab.login / "double-error"
            until(lambda: orphan.exists() and "BrokenPipeError" in orphan.read_text())
            orphan.unlink()
        for _ in range(2):
            status = window.enter("evaluator checks", "owner lost")
            self.assertEqual(status.count("owner lost or cleanup uncertain"), 2)
            window.enter("prepare checks", "Evaluator preparation unavailable")
        window.enter("evaluator 2 history", "Potentially billed 2")
        window.enter("a", "every outstanding process")
        window.enter("", "Nothing recorded")
        window.enter("prepare checks", "Evaluator preparation unavailable")
        prompt = window.enter("a", "every outstanding process")
        window.enter(code(prompt, "record"), "Accounting recorded")
        record = self.saved()
        self.assertEqual(record["stop"], "accounted")
        self.assertEqual(record["products"]["receipts"], [None, None])
        self.assertIsNone(record["attempt"]["completion"])
        self.assertIsNone(record["products"]["second"]["completion"])
        window.enter("prepare checks", "Evaluator author only")
        window.enter("", "Cancelled")
        self.assertEqual(self.spent(), (3, 1))

    def test_cancellation_and_expiry_end_the_serial_assignment(self):
        for outcome in ("cancelled", "expired"):
            window = self.designed(1)
            lab = self.lab
            if outcome == "expired":
                lab.config.write_text(lab.config.read_text().replace("seconds = 300", "seconds = 2"))
            lab.mode("block-evaluator", SOL)
            grant(window, pair_prompt(window))
            lab.ready(SOL)
            if outcome == "cancelled":
                window.enter("l", "Evaluator · pending")
                window.enter("x", "Cancellation recorded")
            pair = self.saved()
            self.assertEqual(pair["stop"], outcome)
            self.assertTrue(pair["attempt"]["late"])
            self.assertIsNone(pair["products"]["second"])
            self.assertEqual(self.spent(), (2, 0))
            window.enter("evaluator checks", "only the missing evaluator author")
            window.close()
            lab.stop()


class Replay(Case):
    def copy(self, window, pair_number=2):
        lab = self.lab
        window.close()
        lab.stop()
        lab.config.write_text("unreadable settings")
        back = self.reopen()
        back.enter("evaluator checks", "4 proposed")
        back.enter(f"evaluator {pair_number} history", "control_author")
        back.close()
        home = lab.base / "replay"
        home.mkdir(mode=0o700)
        shutil.copyfile(lab.database, home / "drafts.sqlite3")
        original = sha(lab.binary.read_bytes())
        shutil.copyfile(lab.binary, lab.bin / "tho")
        lab.binary = lab.bin / "tho"
        self.addCleanup(lambda: self.assertEqual(sha(lab.binary.read_bytes()), original))
        lab.binary.chmod(0o700)
        shutil.rmtree(lab.home)
        shutil.rmtree(lab.project)
        for cli in ("codex", "claude"):
            (lab.bin / cli).unlink()
        lab.home = home
        lab.database = home / "drafts.sqlite3"
        lab.env["THO_HOME"] = str(home)
        lab.env.pop("CODEX_HOME")
        lab.env.pop("CLAUDE_CONFIG_DIR")
        self.assertEqual(list(home.iterdir()), [lab.database])

    def test_generic_inability_counts_toward_the_same_approval(self):
        window = self.fresh()
        lab = self.lab
        lab.mode("evaluator-inability")
        start(window, ask(window, version=1))
        generic = self.saved(1)
        self.assertIsNotNone(generic["attempt"]["sent_ms"])
        self.assertEqual(generic["attempt"]["completion"]["validation"], "inability")
        self.assertIsNone(generic["draft"])
        self.assertEqual(self.spent(), (1, 0))

        lab.mode("ok")
        grant(window, window.enter("prepare checks", "one contract design call"))
        designer = self.saved(2)
        self.assertTrue(designer["products"]["contract"])
        grant(window, pair_prompt(window))
        pair = self.saved(3)
        self.assertTrue(pair["draft"] and pair["products"]["proposed"])
        self.assertEqual(generic["basis"], designer["basis"])
        self.assertEqual(designer["basis"], pair["basis"])
        self.assertEqual(self.spent(), (4, 1))
        status = window.enter("evaluator checks", "4 proposed")
        self.assertIn("4 authoring calls · 0 builds · 0 trials", status)
        self.assertIn("Billed amount unknown", status)

        self.copy(window, pair_number=3)
        before = lab.database.read_bytes()
        for _ in range(2):
            back = self.reopen()
            view = back.enter("evaluator checks", "4 proposed")
            self.assertIn("4 authoring calls · 0 builds · 0 trials", view)
            self.assertIn("Billed amount unknown", view)
            earlier = back.enter("evaluator 2 checks", "Generated from approved plan")
            self.assertIn("2 authoring calls · 0 builds · 0 trials", earlier)
            back.close()
            self.assertEqual(lab.database.read_bytes(), before)
            self.assertEqual(self.spent(), (4, 1))

    def test_binary_and_private_database_are_sufficient_for_exact_replay(self):
        window = self.designed()
        lab = self.lab
        pair = author(window, self.proposal)
        wire = captures(lab, self.offset)
        original = blind(window)
        self.copy(window)
        before = lab.database.read_bytes()
        for _ in range(2):
            verify_preparations(lab, self.proposal, wire)
            back = self.reopen()
            status = back.enter("prepare checks", "independent validation pending")
            self.assertIn("3 authoring calls · 0 builds · 0 trials", status)
            self.assertIn("Billed amount unknown", status)
            self.assertEqual(blind(back), original)
            self.assertEqual(sha(shown_source(back.enter("evaluator source")).encode()),
                             pair["draft"]["source_sha256"])
            back.enter("evaluator controls", "CONTROL_ONLY")
            contract = back.enter("evaluator contract")
            files = self.designer["products"]["contract"]["files"]
            for key in ("declaration", "guide"):
                self.assertIn("  │ " + files[key].replace("\n", "\n  │ "), contract)
            for n, roles in ((1, ROLES[:1]), (2, ROLES[1:])):
                history = back.enter(f"evaluator {n} history")
                for role in roles:
                    raw, schema = wire[role]
                    self.assertIn(raw.decode(), history)
                    self.assertIn("  │ " + schema.decode().replace("\n", "\n  │ "), history)
                    self.assertIn(sha(raw), history)
                    self.assertIn(sha(schema), history)
            back.close()
            self.assertEqual(lab.database.read_bytes(), before)
            self.assertFalse((lab.home / "daemon.sock").exists())
            self.assertEqual(self.spent(), (3, 1))

    def test_damage_never_promotes_a_verified_prefix(self):
        window = self.designed()
        lab = self.lab
        lab.mode("bad-target", FABLE)
        pair = author(window, self.proposal)
        self.assertTrue(pair["draft"])
        lab.mode("ok", FABLE)
        self.retry(window)
        self.copy(window)
        before = lab.database.read_bytes()
        for fault in ("link", "missing", "mapping", "receipt", "newest"):
            lab.database.write_bytes(before)
            with lab.connection() as db:
                if fault == "missing":
                    db.execute("DELETE FROM preparations WHERE number=3")
                else:
                    record = self.rows()[-1][1]
                    if fault == "link":
                        record["inputs"]["generated"]["interface"]["guide_sha256"] = "a" * 64
                    elif fault == "mapping":
                        record["products"]["proposed"]["mapping"]["record-02"] = "other"
                    elif fault == "receipt":
                        record["products"]["receipts"][0] = None
                    else:
                        record["attempt"]["completion"]["message"]["Ok"] = "{}"
                    body = canonical(record)
                    db.execute("UPDATE preparations SET body=?,sha256=? WHERE number=3",
                               (body, sha(body)))
                    # Reach semantic replay even with both stored hashes updated.
                    db.execute("UPDATE preparation_outcomes SET sha256=? WHERE id=?",
                               (sha(body), record["inputs"]["id"]))
            damaged = lab.database.read_bytes()
            back = self.reopen()
            status = back.enter("evaluator checks", "Only numbered reads")
            self.assertNotIn("Saved as text", status)
            self.assertNotIn("4 proposed", status)
            back.enter("evaluator 2 source", "SOURCE_ONLY")
            back.enter("prepare checks", "Evaluator preparation unavailable")
            back.close()
            self.assertEqual(lab.database.read_bytes(), damaged)
            self.assertEqual(self.spent(), (4, 2))


if __name__ == "__main__":
    BINARY = Path(sys.argv.pop(1)).resolve(strict=True)
    unittest.main(verbosity=2)
