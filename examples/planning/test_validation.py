"""Drive the real interactive review and recovery paths with isolated offline clients."""

import json
import os
import sys
import unittest
from copy import deepcopy
from pathlib import Path

from evaluator import ask, finished, guard, inert, preparations, start
from generated import approve, author, design, grant, quoted
from perspectives import ASTRA, FABLE, SOL
from review import canonical
from terminal import HERE, Lab, code, sha, until
from test_methodology import confirm, owner
from test_profiles import choose, save
from validation import (
    BLIND, DUPLICATE, GOOD, WRONG, capture, exercise, inspect, offline, preview, reviewer_only,
)


def suite(pair):
    reply = json.loads(pair["products"]["second"]["completion"]["message"]["Ok"])
    return json.loads(reply["answer"]["suite"])["cases"]


def derivations(saved):
    return saved["products"]["review"]["answers"]


class Case(unittest.TestCase):
    def fresh(self, single=False):
        lab = self.lab = Lab(BINARY)
        self.addCleanup(lab.close)
        self.addCleanup(inert, lab)
        guard(lab)
        if not single:
            lab.pooled()
        window, self.proposal = approve(lab)
        return window

    def ready(self, mode="ok", single=False):
        window = self.fresh(single)
        if mode in ("rename", "impossible") or mode.startswith("limit-"):
            self.lab.mode(mode)
        self.designer = design(window, self.proposal)
        self.lab.mode(mode)
        self.pair = author(window, self.proposal)
        if self.pair["products"]["proposed"]:
            self.separate(window)
        return window

    def separate(self, window):
        self.public = quoted(window.enter("evaluator blind", BLIND), BLIND)
        reviewer_only(self.lab)

    def reopen(self):
        return self.lab.open(self.lab.empty, ("--review", self.proposal))

    def spent(self):
        return len(self.lab.calls()), len(self.lab.checks())

    def rows(self):
        return preparations(self.lab, self.proposal)

    def saved(self, number=3):
        return finished(self.lab, self.proposal, number)

    def review(self, window, recipient=None, number=3):
        prompt = inspect(window, recipient)
        grant(window, prompt)
        record = self.saved(number)
        wire = capture(self.lab, prompt, record, self.pair, self.public)
        self.assertEqual(self.rows()[number - 2][1], self.pair)
        return record, wire

    def private(self, window):
        return window.enter("evaluator validation", "Private · Synthetic")


class Separation(Case):
    def test_reopened_release_sessions(self):
        proof = {}
        for mode in ("ok", "wrong", "contradiction"):
            lab = Lab(BINARY)
            self.addCleanup(lab.close)
            transcript, proof[mode] = exercise(lab, mode)
            self.assertIn({"ok": GOOD, "wrong": WRONG, "contradiction": DUPLICATE}[mode],
                          transcript)
        example = (HERE / "page-order/README.md").read_text()
        fence = "```"
        excerpts = example.split(fence + "console\n")[1:]
        self.assertEqual(len(excerpts), 2)
        for excerpt, view in zip(excerpts, ("summary", "private"), strict=True):
            lines = iter(proof["wrong"][view].splitlines())
            for line in excerpt.split("\n" + fence)[0].splitlines():
                self.assertIn(line, lines)
        for key in ("stdin_sha256", "schema_sha256", "raw_reply_sha256", "review_sha256"):
            self.assertEqual(proof["ok"][key], proof["wrong"][key])
        self.assertNotEqual(proof["ok"]["authority"]["suite_sha256"],
                            proof["wrong"]["authority"]["suite_sha256"])
        self.assertEqual(proof["contradiction"]["after_approval"]["review"], 0)

    def check_answers(self, saved, name):
        # This answer table belongs to the test only. The client gets the rows.
        expected = {
            ((7,), (7, 9)): ("holds", "holds", 3),
            ((7,), (9,)): ("holds", "fails", 2),
            ((7, 9), (7,)): ("holds", "fails", 3),
            ((7,),): ("blocked", "blocked", None),
        }
        for handle, record in self.public["records"].items():
            rows = record["observations"]
            ids = "ids" if name == "sequence" else "private_ids_marker"
            self.assertEqual(rows[0][ids], [7, 7, 9])
            delivery, sequence, count = expected.pop(tuple(tuple(r[ids]) for r in rows[1:]))
            checks = derivations(saved)[handle]["answers"]
            self.assertEqual(checks["delivery"]["state"], delivery)
            self.assertEqual(checks[name]["state"], sequence)
            amounts = {} if count is None else {"delivered": {"value": count, "unit": "IDs"}}
            self.assertEqual(checks[name]["quantities"], amounts)
        self.assertFalse(expected)

    def variant(self, mode, recipient):
        window = self.ready(mode)
        saved, wire = self.review(window, recipient)
        lab = self.lab
        args = json.loads((lab.login / "1.args").read_bytes())
        if recipient:
            self.assertEqual(lab.recipients(), [["claude", FABLE]])
            self.assertEqual([check["input"] for check in lab.checks()], [0])
            self.assertIn("--no-session-persistence", args)
            self.assertEqual(args[args.index("--tools") + 1], "")
            self.assertEqual(args[args.index("--json-schema") + 1].encode(), wire[1])
        else:
            self.assertEqual(lab.recipients(), [["codex", ASTRA]])
            self.assertFalse(lab.checks())
            self.assertIn("--ephemeral", args)
            self.assertEqual(args[args.index("--sandbox") + 1], "read-only")
        name = "preserved" if mode == "rename" else "sequence"
        if mode != "change-pages":
            self.check_answers(saved, name)
        if mode == "rename":
            self.assertIn(b"private_ids_marker", wire[0])
            self.assertIn(b"preserved", wire[0])
            self.assertIn("p1.private_ids_marker[2] = 9", self.private(window))
        window.enter("evaluator checks", WRONG if mode in ("wrong", "change-pages") else GOOD)
        window.close()
        lab.stop()
        return wire, derivations(saved), suite(self.pair), self.pair["draft"]

    def test_disclosure_and_derivation_for_both_native_clients(self):
        direct = None
        for profile in (None, "claude-fable"):
            wire, results, cases, draft = self.variant("ok", profile)
            if direct:
                self.assertEqual((wire, results), direct)
            direct = wire, results
            for mode in ("wrong", "change-id", "change-reason", "change-target",
                         "reverse-cases", "changed-source"):
                with self.subTest(profile=profile, mode=mode):
                    other, answers, changed, source = self.variant(mode, profile)
                    self.assertEqual((other, answers), (wire, results))
                    expected = deepcopy(cases)
                    if mode == "wrong":
                        expected[2]["expected"][1]["state"] = "holds"
                    elif mode == "reverse-cases":
                        expected.reverse()
                    elif mode != "changed-source":
                        key = mode.split("-")[1]
                        self.assertNotEqual(expected[2][key], changed[2][key])
                        expected[2][key] = changed[2][key]
                    self.assertEqual(expected, changed)
                    self.assertEqual(source["source_sha256"] != draft["source_sha256"], mode == "changed-source")
            other, answers, _, _ = self.variant("change-pages", profile)
            self.assertEqual(other[1], wire[1])
            original = json.loads(wire[0])
            rows = original["blind"]["records"]["record-01"]["observations"]
            rows[1]["ids"], rows[2]["ids"] = [7, 7], [9]
            self.assertNotEqual(other[0], wire[0])
            self.assertEqual(json.loads(other[0]), original)
            for handle in results:
                if handle == "record-01":
                    for report, state in ((results, "fails"), (answers, "holds")):
                        self.assertEqual(report[handle]["answers"]["sequence"]["state"], state)
                else:
                    self.assertEqual(results[handle], answers[handle])
            renamed, _, _, _ = self.variant("rename", profile)
            self.assertNotEqual(renamed[0], wire[0])
            self.assertEqual(renamed[1], wire[1])

    def test_matching_errors_only_corroborate_the_synthetic_cases(self):
        window = self.ready("wrong")
        lab = self.lab
        (lab.login / "multiplicities-only").touch()
        saved, _ = self.review(window)
        rows = self.public["records"]["record-01"]["observations"]
        self.assertEqual(rows[0]["ids"], [7, 7, 9])
        self.assertEqual([item for row in rows[1:] for item in row["ids"]], [7, 9, 7])
        self.assertEqual(derivations(saved)["record-01"]["answers"]["sequence"]["state"], "holds")
        offline(lab, window)
        before = lab.database.read_bytes()
        for _ in range(2):
            back = self.reopen()
            view = back.enter("validate checks", GOOD)
            for text in ("Shared mistakes remain possible", "Qualification unavailable",
                         "3 authoring calls · 1 review call · 0 builds · 0 trials"):
                self.assertIn(text, view)
            self.assertNotIn("to allow", view)
            refused = back.enter("assign checks", "Generated controls are proposals")
            self.assertIn(GOOD, refused)
            self.assertNotIn("Assigned     ", refused)
            self.assertNotIn("Reply size", refused)
            self.assertNotIn("Reply size", back.enter("evaluator checks", GOOD))
            case = self.private(back).split("record-01 · author case reordered\n")[1]
            first = case.split("record-02 · author case")[0]
            for text in ("sequence · author holds · 3 IDs", "sequence · reviewer holds · 3 IDs",
                         "ID multiplicities agree."):
                self.assertIn(text, first)
            back.close()
            self.assertEqual(self.spent(), (1, 0))
            self.assertEqual(lab.database.read_bytes(), before)

    def test_decisions_reopen_without_another_offer(self):
        for mode, result, detail in (
            ("equivalent", "5 of 5 cases agree", "4 distinct inputs · 5 handles"),
            ("three-inputs", GOOD, "3 distinct inputs · 4 handles"),
            ("sparse", "insufficient coverage", "no support for ambiguous or missing evidence"),
            ("wrong-quantity", WRONG, "sequence · quantities"),
            ("different-citations", WRONG, "sequence · citations"),
            ("wrong-prerequisite", WRONG, "delivery · state"),
        ):
            with self.subTest(mode=mode):
                window = self.ready(mode)
                self.review(window)
                private = self.private(window)
                self.assertIn(detail, private)
                if mode == "different-citations":
                    first = private.split("Saved synthetic input")[0]
                    self.assertIn("Author cites      original\n", first)
                    self.assertIn("Reviewer cites    original, p1, p2", first)
                for action in ("evaluator checks", "validate checks", "prepare checks"):
                    view = window.enter(action, result)
                    self.assertNotIn("to allow", view)
                before = self.lab.database.read_bytes()
                refused = window.enter("assign checks", "Generated controls are proposals")
                self.assertIn(result, refused)
                self.assertNotIn("Assigned     ", refused)
                self.assertEqual(self.lab.database.read_bytes(), before)
                self.assertEqual(self.spent(), (1, 0))
                self.assertEqual(len(list(self.lab.login.glob("*.launch"))), 1)
                self.assertEqual(len(self.rows()), 3)
                window.close()
                self.lab.stop()


class Consent(Case):
    def test_too_few_distinct_inputs_hold_before_any_review(self):
        for mode, distinct in (("one-input", 1), ("two-inputs", 2), ("two-conflict", 2)):
            with self.subTest(mode=mode):
                window = self.ready(mode)
                lab = self.lab
                original = self.rows()
                cases = suite(self.pair)
                self.assertEqual(len(original), 2)
                self.assertEqual(len(cases), 3)
                self.assertEqual(len({canonical(c["input"]) for c in cases}), distinct)
                if mode == "two-inputs":
                    self.assertEqual([c["id"] for c in cases], ["boundary", "loss", "duplicate"])
                    self.assertEqual(cases[0], dict(cases[2], id="boundary"))
                summary, private = self.check_local_hold(window, mode, distinct)
                self.assertEqual(self.spent(), (0, 0))
                self.assertEqual(list(lab.login.iterdir()), [])
                self.assertEqual(self.rows(), original)
                offline(lab, window)
                before = lab.database.read_bytes()
                for _ in range(2):
                    back = self.reopen()
                    self.assertEqual(self.check_local_hold(back, mode, distinct), (summary, private))
                    back.close()
                    self.assertEqual(lab.database.read_bytes(), before)
                    self.assertEqual(list(lab.home.iterdir()), [lab.database])
                    self.assertEqual(self.spent(), (0, 0))

    def check_local_hold(self, window, mode, distinct):
        inputs = "1 distinct input" if distinct == 1 else "2 distinct inputs"
        label = (DUPLICATE if mode == "two-conflict"
                 else f"Controls on hold · {inputs} across 3 proposed cases")
        for action in ("validate checks", "prepare checks", "evaluator checks"):
            summary = window.enter(action, label)
            for hidden in ("to allow", "validate checks to preview", "validation pending",
                           " · validate checks", "1 model call", "Independent control reviewer",
                           "cases agree", "Coverage gap", "record-0", "CONTROL_ONLY",
                           "author case", "7,7,9"):
                self.assertNotIn(hidden, summary)
            self.assertIn("Type evaluator validation", summary)
            self.assertIn("Qualification unavailable", summary)
            if mode != "two-conflict":
                self.assertIn("Coverage requires at least 3 distinct inputs. No review requested.", summary)
                self.assertIn("3 authoring calls · 0 review calls · 0 builds · 0 trials", summary)
        private = self.private(window)
        self.assertIn("No independent review recorded", private)
        self.assertNotIn("Reviewer category", private)
        self.assertEqual(private.count(" · author case "), 3)
        for handle, name in self.pair["products"]["proposed"]["mapping"].items():
            self.assertIn(f"{handle} · author case {name}", private)
        if mode == "two-conflict":
            self.assertNotIn("Coverage requires", private)
            self.assertIn("second author claim", private)
            self.assertIn("sequence · author holds · 3 IDs", private)
            self.assertIn("sequence · author fails · 3 IDs", private)
        self.assertEqual(quoted(window.enter("evaluator blind", BLIND), BLIND), self.public)
        self.assertNotIn("author case", window.enter("evaluator 1 validation", "No verified"))
        return summary, private

    def test_complete_answer_cannot_fit_and_no_call_is_offered(self):
        # The two narrow failures need 32,773 bytes. Removing two characters from
        # one check name saves 64 bytes across 16 answers and their support.
        for mode in ("impossible", "limit-quantities", "limit-rows", "limit-fits"):
            with self.subTest(mode=mode):
                window = self.ready(mode)
                self.assertEqual(len(self.public["records"]), 16)
                if mode == "limit-fits":
                    preview(window)
                    window.enter("", "Cancelled")
                else:
                    view = window.enter("validate checks")
                    self.assertNotIn("allow one independent review", view)
                    self.assertIn("even a minimal complete review would exceed 32 KiB", view)
                self.assertEqual(len(self.rows()), 2)
                self.assertEqual(self.spent(), (0, 0))
                window.close()
                self.lab.stop()

    def test_cancel_inspect_reselect_eof_and_stale_confirmation(self):
        window = self.ready()
        first = preview(window)
        for phrase in ("codex-astra", ASTRA, "reasoning effort high", "cost rating high",
                       "300 s", "192 KiB", "64 KiB", "32 KiB", "expires"):
            self.assertIn(phrase, first)
        changed = window.enter("i", "Exact stdin")
        self.assertNotEqual(code(first), code(changed))
        window.enter(code(first), "Cancelled. No request sent.")
        first = preview(window)
        window.enter("agents", "Choose one independent reviewer")
        changed = window.enter("claude-fable", "Control author · preparation 2")
        self.assertIn("Shared model", changed)
        self.assertIn("private subscription check runs without the prompt", changed)
        self.assertNotEqual(code(first), code(changed))
        window.enter(code(first), "Cancelled. No request sent.")
        preview(window)
        window.enter("", "Cancelled. No request sent.")
        preview(window)
        os.write(window.master, b"\x04")
        self.assertEqual(window.child.wait(timeout=10), 0)
        window.close()
        window = self.reopen()
        stale = preview(window)
        self.lower_ceiling()
        self.assertNotIn("Checks requested", window.enter(code(stale)))
        self.assertIn("120 s", preview(window))
        window.enter("", "Cancelled")
        self.assertEqual(len(self.rows()), 2)
        self.assertEqual(self.spent(), (0, 0))

    def lower_ceiling(self):
        config = self.lab.config
        config.write_text(config.read_text().replace("seconds = 300", "seconds = 120"))

    def test_withdrawn_and_replaced_approval_cannot_review_an_older_suite(self):
        window = self.ready()
        rival = self.reopen()
        prompt = preview(window)
        confirm(rival, "withdraw")
        rival.enter("validate checks", "withdrawn")
        confirm(rival)
        rival.enter("validate checks", "no successful control proposal")
        self.assertNotIn("Checks requested", window.enter(code(prompt)))
        window.enter("evaluator 2 checks", "Historical")
        self.assertEqual(len(self.rows()), 2)
        self.assertEqual(self.spent(), (0, 0))

    def test_one_model_fresh_session_and_no_export_or_history_leaks(self):
        window = self.ready(single=True)
        prompt = inspect(window)
        for phrase in ("Shared model", "Contract designer · preparation 1",
                       "Evaluator author · preparation 2", "Control author · preparation 2"):
            self.assertIn(phrase, prompt)
        grant(window, prompt)
        capture(self.lab, prompt, self.saved(), self.pair, self.public)
        self.assertIn("Shared model", window.enter("evaluator checks", GOOD))
        self.assertIn("multiplicities", self.private(window))
        hidden = ("CONTROL_ONLY", "SOURCE_ONLY", "record-01", "7,7,9", "p1.ids", "multiplicities",
                  "The delivery prerequisite", "The source confirms", "author case")
        for action in ("l", "show", "history", "evaluator history", "evaluator 3 history",
                       "evaluator checks", "prepare checks", "validate checks", "prepare"):
            view = window.enter(action)
            for term in hidden:
                self.assertNotIn(term, view)
        window.enter("back", "Back to draft")
        path, _ = save(window, "m", "page-order")
        for term in hidden:
            self.assertNotIn(term, path.read_text())
        self.assertEqual(self.spent(), (1, 0))

    def test_concurrent_grants_and_detach(self):
        window = self.ready("wrong")
        lab = self.lab
        (lab.login / "hold-delivery").touch()
        # One confirmation from --review and one from the ordinary interactive prompt.
        interactive = lab.open(lab.empty)
        interactive.enter(self.proposal, "Plan v2 · approved")
        peers = (window, interactive)
        prompts = [preview(w) for w in peers]
        for w, prompt in zip(peers, prompts, strict=True):
            w.send(code(prompt))
        self.assertEqual(sum("Checks requested" in w.read() for w in peers), 1)
        until((lab.login / "waiting-delivery").exists)
        for w in peers:
            w.close()
        back = self.reopen()
        live = back.enter("evaluator checks", "Independent control review in progress")
        self.assertNotIn("Incomplete", live)
        back.enter("validate checks", "Control review unavailable")
        self.assertTrue(self.rows()[2][0])
        self.assertEqual(len(self.rows()), 3)
        (lab.login / "release").touch()
        self.saved()
        back.enter("validate checks", WRONG)
        self.assertEqual(self.spent(), (1, 0))

    def test_loss_of_approval_or_settings_during_login_or_delivery(self):
        for stage in ("login", "delivery"):
            for reason in ("withdraw", "settings"):
                with self.subTest(stage=stage, reason=reason):
                    window = self.ready()
                    lab = self.lab
                    (lab.login / f"hold-{stage}").touch()
                    login = stage == "login"
                    grant(window, preview(window, "claude-fable" if login else None))
                    until((lab.login / f"waiting-{stage}").exists)
                    if reason == "withdraw":
                        confirm(window, "withdraw")
                    else:
                        self.lower_ceiling()
                    (lab.login / "release").touch()
                    record = self.saved()
                    self.assertEqual(record["attempt"]["sent_ms"] is None, login)
                    self.assertEqual(self.spent(), (int(not login), int(login)))
                    self.assertTrue(record["products"]["receipts"][0])
                    if reason == "withdraw":
                        self.assertEqual(record["retired"]["reason"], "withdrawn")
                        window.enter("validate checks", "withdrawn")
                    else:
                        self.assertTrue(record["products"]["settings_changed"])
                        self.assertEqual(record["stop"], "cancelled")
                    view = window.enter("evaluator checks", "Incomplete")
                    self.assertIn("no review calls" if login else "1 review call", view)
                    self.assertNotIn("Corroborated", view)
                    self.assertIn("historical only", self.private(window))
                    self.assertEqual(len(self.rows()), 3)
                    window.close()
                    lab.stop()


class History(Case):
    def test_local_hold_preserves_missing_evaluator_recovery(self):
        window = self.fresh()
        lab = self.lab
        design(window, self.proposal)
        lab.mode("two-inputs")
        lab.mode("fail-evaluator", SOL)
        self.pair = author(window, self.proposal)
        self.assertIsNone(self.pair["draft"])
        self.separate(window)
        view = window.enter("validate checks", "2 distinct inputs across 3 proposed cases")
        self.assertIn("missing evaluator author", view)
        self.assertEqual(self.spent(), (0, 0))
        lab.install()
        lab.mode("ok")
        grant(window, window.enter("prepare checks", "allow only this one replacement call"))
        self.assertTrue(self.saved()["draft"])
        self.assertEqual([call["role"] for call in lab.calls()], ["evaluator"])
        self.assertEqual(self.rows()[1][1], self.pair)
        view = window.enter("validate checks", "4 authoring calls · 0 review calls")
        self.assertNotIn("to allow", view)
        self.assertEqual(self.spent(), (1, 0))

    def test_control_only_retry_is_the_authority_and_all_models_are_disclosed(self):
        window = self.ready("bad-target")
        self.assertTrue(self.pair["draft"])
        self.assertIsNone(self.pair["products"]["proposed"])
        lab = self.lab
        window.enter("validate checks", "no successful control proposal")
        lab.mode("ok")
        window.enter("prepare checks", "allow only this one replacement call")
        choose(window, "reviewer", "codex-astra")
        grant(window, window.enter("2", "allow only this one replacement call"))
        self.pair = self.saved()
        self.separate(window)
        suggested = preview(window)
        self.assertIn("Independent control reviewer · claude-fable", suggested)
        self.assertIn("Control author · preparation 2", suggested)
        window.enter("", "Cancelled")
        self.assertIn("Control author · preparation 3", preview(window, "codex-astra"))
        window.enter("", "Cancelled")
        saved, _ = self.review(window, "codex-sol", number=4)
        link = saved["inputs"]["generated"]["validation"]
        self.assertEqual(link["attempt"], 0)
        self.assertEqual(lab.recipients(), [["codex", SOL]])
        summary = window.enter("evaluator checks", GOOD)
        self.assertIn("4 authoring calls · 1 review call", summary)
        for text in ("Shared model", "Contract designer", "Evaluator author"):
            self.assertIn(text, summary)
        self.assertEqual(self.spent(), (1, 0))

    def test_review_before_a_later_evaluator_only_retry(self):
        window = self.ready("fail-evaluator")
        self.assertIsNone(self.pair["draft"])
        reviewed, _ = self.review(window)
        self.assertIn("missing evaluator author", window.enter("evaluator checks", GOOD))
        lab = self.lab
        lab.install()
        lab.mode("ok")
        grant(window, window.enter("prepare checks", "allow only this one replacement call"))
        self.assertTrue(self.saved(4)["draft"])
        self.assertEqual(self.rows()[2][1], reviewed)
        self.assertEqual(self.rows()[1][1], self.pair)
        self.assertEqual(self.spent(), (2, 0))
        request = lab.calls()[1]
        self.assertEqual(request["role"], "evaluator")
        for term in (b"CONTROL_ONLY", b"multiplicities", b"record-01", b"7,7,9", b"p1.ids"):
            self.assertNotIn(term, canonical(request))
        self.assertIn("4 authoring calls · 1 review call", window.enter("validate checks", GOOD))
        self.assertIn("3 authoring calls · 1 review call", window.enter("evaluator 3 checks", GOOD))
        self.assertIn("review preparation 3", window.enter("evaluator 4 validation", GOOD))
        self.assertNotIn("review call", window.enter("evaluator 2 checks").split("Next ")[0])

    def test_generic_inability_counts_but_never_authorizes_a_review(self):
        window = self.fresh()
        lab = self.lab
        lab.mode("evaluator-inability")
        start(window, ask(window, version=1))
        self.assertEqual(self.saved(1)["attempt"]["completion"]["validation"], "inability")
        window.enter("validate checks", "no successful control proposal")
        lab.mode("ok")
        grant(window, window.enter("prepare checks", "one contract design call"))
        self.saved(2)
        grant(window, window.enter("prepare checks", "allow these two calls"))
        self.pair = self.saved(3)
        # Wire bytes captured from the merged v1/v3 implementation. Runtime,
        # decision and author receipt IDs vary between homes.
        self.assertEqual([r["inputs"]["stdin_sha256"] for _, r in self.rows()], [
            "30d32d3cdfa411a1dd0f6472988a2bf4c69387d78345b6716bbdd99dc1475b11",
            "3193435aae48dfc910c5335dd05f485ff5cf96d488fa8d80c99a451abde14486",
            "9fcf904645f3437d8f8c6ccb18517ef054239508206bb7d53c95028931ac694e",
        ])
        self.separate(window)
        self.review(window, number=4)
        for command, expected in (
            ("evaluator 2 checks", "2 authoring calls · 0 builds"),
            ("evaluator 3 checks", "4 authoring calls · 0 builds"),
            ("evaluator checks", "4 authoring calls · 1 review call · 0 builds"),
        ):
            window.enter(command, expected)
        self.assertEqual(self.spent(), (1, 0))


class Recovery(Case):
    def test_clarification_and_hints_cannot_be_retried(self):
        for kind, state in (("hint", "independence in doubt"),
                            ("clarification", "Needs clarification")):
            with self.subTest(kind=kind):
                window = self.ready()
                (self.lab.login / kind).touch()
                grant(window, preview(window))
                self.assertEqual(self.saved()["products"]["review"]["issue"]["kind"], kind)
                for command in ("evaluator checks", "validate checks"):
                    view = window.enter(command, state)
                    self.assertNotIn("REVIEW_PRIVATE", view)
                    self.assertNotIn("to allow", view)
                private = self.private(window)
                self.assertIn("REVIEW_PRIVATE", private)
                self.assertIn("plan.stop", private)
                self.assertEqual(self.spent(), (1, 0))
                window.close()
                self.lab.stop()

    def test_invalid_or_refused_requires_a_new_request_and_an_explicit_fresh_grant(self):
        for fault, detail in (("inability", "REVIEW_PRIVATE"), ("invalid", "Admission refused"),
                              ("overflow", "exceeds 32 KiB"), ("bad-unit", "Admission refused"),
                              ("missing", "Expected one answer for every supplied handle")):
            with self.subTest(fault=fault):
                window = self.ready()
                lab = self.lab
                (lab.login / fault).touch()
                grant(window, preview(window))
                first = self.saved()
                products = first["products"]
                self.assertTrue(products["receipts"][0])
                self.assertNotIn("answers", products["review"])
                if fault == "overflow":
                    self.assertEqual(len(first["attempt"]["completion"]["message"]["Ok"]), 33000)
                for action in ("evaluator checks", "prepare checks"):
                    view = window.enter(action, "Incomplete")
                    self.assertNotIn("REVIEW_PRIVATE", view)
                    self.assertIn("1 review call", view)
                self.assertIn(detail, self.private(window))
                self.assertEqual(self.spent(), (1, 0))
                (lab.login / fault).unlink()
                grant(window, preview(window))
                self.assertTrue(derivations(self.saved(4)))
                self.assertIn("2 review calls", window.enter("evaluator checks", GOOD))
                self.assertIn("1 review call", window.enter("evaluator 3 checks", "Incomplete"))
                self.assertEqual(self.rows()[2][1], first)
                self.assertEqual(self.spent(), (2, 0))
                self.assertEqual(lab.calls()[0], lab.calls()[1])
                window.close()
                lab.stop()

    def test_lost_owner_before_receipt_blocks_until_accounted(self):
        window = self.ready()
        lab = self.lab
        lab.stop()
        (lab.login / "hold-delivery").touch()
        with owner(lab):
            grant(window, preview(window))
            until((lab.login / "waiting-delivery").exists)
            window.close()
            held, incomplete = self.rows()[-1]
            self.assertTrue(held and incomplete["attempt"]["sent_ms"])
            self.assertIsNone(incomplete["attempt"]["completion"])
        (lab.login / "release").touch()
        until((lab.login / "broken-pipe").exists)
        before = lab.database.read_bytes()
        for _ in range(2):
            back = self.reopen()
            view = back.enter("evaluator checks", "owner lost")
            self.assertIn("1 review call", view)
            self.assertIn("delivery possible", view)
            back.enter("validate checks", "Control review unavailable")
            back.close()
            self.assertEqual(before, lab.database.read_bytes())
        self.assertEqual(lab.daemon("start").returncode, 0)
        back = self.reopen()
        back.enter("validate checks", "Control review unavailable")
        prompt = back.enter("a", "Nothing is retried")
        back.enter(code(prompt, "record"), "Accounting recorded")
        lost = self.saved()
        self.assertEqual(lost["stop"], "accounted")
        self.assertIsNone(lost["attempt"]["completion"])
        self.assertEqual(lost["products"]["receipts"], [None, None])
        self.assertNotIn("review", lost["products"])
        self.assertEqual(self.spent(), (1, 0))
        grant(back, preview(back))
        self.assertTrue(derivations(self.saved(4)))
        self.assertEqual(self.rows()[2][1], lost)
        self.assertEqual(self.spent(), (2, 0))
        self.assertIn("2 review calls", back.enter("evaluator checks", GOOD))

    def test_loss_after_receipt_before_any_inspection_needs_only_local_comparison(self):
        window = self.ready("wrong")
        lab = self.lab
        lab.stop()
        (lab.login / "hold-delivery").touch()
        with owner(lab):
            grant(window, preview(window))
            until((lab.login / "waiting-delivery").exists)
            window.close()
            (lab.login / "release").touch()
            settled = self.saved()
            self.assertTrue(settled["products"]["receipts"][0])
            self.assertTrue(derivations(settled))
            self.assertNotIn("decision", settled["products"])
        offline(lab, window)
        before = lab.database.read_bytes()
        for _ in range(2):
            back = self.reopen()
            self.assertIn("1 review call", back.enter("validate checks", WRONG))
            self.assertIn("p1.ids[2] = 9", self.private(back))
            back.close()
            self.assertEqual(self.spent(), (1, 0))
            self.assertEqual(self.saved(), settled)
            self.assertEqual(before, lab.database.read_bytes())

    def test_damage_blocks_current_reads_and_never_selects_an_earlier_verdict(self):
        window = self.ready("fail-evaluator")
        lab = self.lab
        reviewed, _ = self.review(window)
        lab.install()
        lab.mode("ok")
        grant(window, window.enter("prepare checks", "allow only this one replacement call"))
        newest = self.saved(4)
        window.enter("evaluator checks", GOOD)
        offline(lab, window)
        initial = lab.database.read_bytes()
        for fault in ("link", "mapping", "receipt", "normalized", "newest", "missing"):
            with self.subTest(fault=fault):
                lab.database.write_bytes(initial)
                number = 2 if fault == "mapping" else 4 if fault in ("newest", "missing") else 3
                record = deepcopy({2: self.pair, 3: reviewed, 4: newest}[number])
                if fault == "link":
                    record["inputs"]["generated"]["validation"]["control"] = "another-attempt"
                elif fault == "mapping":
                    record["products"]["proposed"]["mapping"]["record-02"] = "other"
                elif fault == "receipt":
                    record["products"]["receipts"][0] = None
                elif fault == "normalized":
                    derivations(record)["record-01"]["answers"]["sequence"]["state"] = "holds"
                elif fault == "newest":
                    record["attempt"]["completion"]["message"]["Ok"] = "{}"
                body = canonical(record)
                with lab.connection() as db:
                    if fault == "missing":
                        db.execute("DELETE FROM preparations WHERE number=?", (number,))
                    else:
                        db.execute("UPDATE preparations SET body=?,sha256=? WHERE number=?",
                                   (body, sha(body), number))
                        db.execute("UPDATE preparation_outcomes SET sha256=? WHERE id=?",
                                   (sha(body), record["inputs"]["id"]))
                damaged = lab.database.read_bytes()
                back = self.reopen()
                for action in ("evaluator checks", "evaluator validation", "validate checks"):
                    view = back.enter(action)
                    self.assertNotIn(GOOD, view)
                    self.assertNotIn("allow one independent review", view)
                    if action == "validate checks":
                        self.assertIn("Control review unavailable", view)
                        self.assertIn("missing or replaced" if fault == "missing"
                                      else "damaged evaluator record", view)
                    else:
                        self.assertIn("Only numbered reads", view)
                back.enter("evaluator 1 contract", "sequence")
                if number == 4:
                    back.enter("evaluator 3 validation", GOOD)
                back.close()
                self.assertEqual(self.spent(), (2, 0))
                self.assertEqual(lab.database.read_bytes(), damaged)


if __name__ == "__main__":
    BINARY = Path(sys.argv.pop(1)).resolve(strict=True)
    unittest.main(verbosity=2)
