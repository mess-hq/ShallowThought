"""Release-binary acceptance for evaluator drafts, with no live fallback."""

import json
import shutil
import sys
import termios
import unittest
from pathlib import Path

from assignment import cold, demonstrate, screen, stage
from evaluator import (
    FREE_READ, UNCHECKED, ask, exercise, finished, guard, inert, preparations, shown_source, start,
)
from evaluator_double import program
from evaluator_evidence import (
    SCHEMA, baseline, check_draft, check_history, check_inspection, generic, preparation_id, verify_draft,
)
from qualification import cancel_preview, seed
from review import canonical, events, planned, preview, settled, submit
from terminal import HERE, Lab, code, sha, until
from test_methodology import confirm, owner
from test_profiles import choose

REVERSAL = "Does reversing a list always preserve its first item?"
RETIRED = "It can never be used again."


class Case(unittest.TestCase):
    def setUp(self):
        self.fresh()

    def fresh(self):
        self.lab = Lab(BINARY)
        guard(self.lab)
        self.addCleanup(self.lab.close)
        self.addCleanup(self.check, self.lab)

    def check(self, lab):
        failure = lab.login / "double-error"
        if failure.exists():
            self.fail(failure.read_text())
        inert(lab, getattr(self, "correction", None))

    def approved(self, flag=True):
        """A settled and approved plan. Later counts leave its calls out."""
        window, record = planned(self.lab, flag)
        self.draft = record["inputs"]["draft_id"]
        self.proposal = record["inputs"]["id"]
        if flag:
            window.enter("l", "Ready for your decision")
        else:
            window.enter("l", "Type review to open")
            window.enter("review", "Ready for your decision")
        confirm(window)
        self.baseline()
        return window

    def reversal(self, mode="ok"):
        lab = self.lab
        window = lab.open()
        draft = window.draft(REVERSAL)
        window.grant(window.preview("b"))
        self.proposal = lab.assessed(draft)["inputs"]["id"]
        window.enter("l", "Type review to open")
        window.enter("review", "One passing input cannot establish")
        window.enter("prepare", "Evaluator preparation unavailable")
        lab.mode(mode)
        submit(window, preview(window, "change", "Apply the suggested correction."))
        settled(lab, self.proposal, 6)
        window.enter("l", "Ready for your decision")
        window.enter("prepare", "Evaluator preparation unavailable")
        confirm(window)
        self.baseline()
        missing = window.enter("evaluator checks", "No evaluator has been prepared")
        self.assertIn("Type prepare to preview", missing)
        self.assertIn("separate confirmation", missing)
        self.assertNotIn("Approve a supported plan", missing)
        return window

    def baseline(self):
        self.calls = len(self.lab.calls())
        self.checks = len(self.lab.checks())

    def spent(self):
        lab = self.lab
        return len(lab.calls()) - self.calls, len(lab.checks()) - self.checks

    def reopen(self):
        return self.lab.open(self.lab.empty, ("--review", self.proposal))

    def approval(self):
        return next(e for e in reversed(events(self.lab, self.proposal))
                    if "approve" in e["entry"].get("decision", {}).get("action", {}))

    def drafted(self, window, number=1):
        """One successful draft. Return its record."""
        start(window, ask(window))
        record = finished(self.lab, self.proposal, number)
        self.assertTrue(record["draft"])
        window.enter("evaluator", f"Draft {number} · {UNCHECKED}")
        return record

    def orphaned(self):
        """A reply to a dead owner has nowhere to go. Wait for it to fail."""
        orphan = self.lab.login / "double-error"
        until(lambda: orphan.exists() and "BrokenPipeError" in orphan.read_text())
        orphan.unlink()

    def assert_historical(self, window, reason, number=1):
        view = window.enter(f"evaluator {number}", reason)
        self.assertIn("Historical · ", view)
        self.assertIn(RETIRED, view)


class Examples(Case):
    def test_fresh_private_home_has_the_exact_draft_and_no_execution_authority(self):
        home = self.lab.base / "prepared"
        home.mkdir(mode=0o700)
        proposal = seed(self.lab, home)
        screen = cancel_preview(BINARY, home, proposal, eligible=False)
        self.assertIn("No grant · 0 starts", screen)
        self.assertIn("No reviewed boundary report", screen)
        with self.assertRaises(FileExistsError):
            seed(self.lab, home)

    def test_sweep_assignment_reapproval_and_cold_replay(self):
        screens = demonstrate(self.lab)
        guide = (HERE.parents[1] / "docs/questions.md").read_text()
        checks = guide.split("### Assign reviewed checks\n")[1].split("```text\n")[1]
        self.assertEqual(checks.split("\n```")[0], "› assign checks\n\n" + screens[1])
        authors = [call for call in self.lab.calls() if call["role"] == "evaluator"]
        self.assertEqual(len(authors), 2)
        self.assertEqual(authors[0], authors[1])
        for domain in ("sweep", "reversal"):
            self.assert_withheld(domain, authors[0], "\n".join(screens).encode())

    def test_unchecked_reversal_assignment_and_damaged_copy(self):
        window = self.reversal()
        lab = self.lab
        catalog = stage(lab)
        lab.mode("evaluator-always-pass")
        record = self.drafted(window)
        window.enter("show v1", "Inspecting an earlier revision")
        before = lab.database.read_bytes()
        window.enter("assign checks", "Inspecting an earlier revision")
        window.enter("l", "Plan v2 · approved")
        window.enter("assign checks 1", "Use show, method or diff")
        self.assertEqual(lab.database.read_bytes(), before)
        read = window.enter("assign checks", "Assigned     5 synthetic cases")
        reply = "Reply size   Allow 293 bytes of stdout per trial for compact JSON with a final newline."
        self.assertIn(reply, read)
        self.assertEqual(read.count("Reply size"), 1)
        self.assert_withheld("reversal", lab.calls()[-1], read.encode())
        for marker in ("Evaluator review is optional", "Behavior unchecked", FREE_READ):
            self.assertIn(marker, read)
        self.assertNotIn("Every check passed", read)
        self.assertEqual(self.spent(), (1, 0))
        window.close()
        lab.stop()
        catalog.unlink()
        lab.config.unlink()
        shutil.rmtree(lab.project)
        with lab.connection() as db:
            identity, = db.execute("SELECT id FROM evaluator_assignments").fetchone()
        cold(lab, self.proposal, screen(read), record, identity, lambda _: None, cases=5)
        with lab.connection() as db:
            self.assertEqual(db.execute("UPDATE evaluator_assignments SET body=x'00'").rowcount, 1)
        before = lab.database.read_bytes()
        for _ in range(2):
            back = self.reopen()
            for command in ("assign checks", "evaluator checks", "evaluator checks 1"):
                view = back.enter(command, "Cannot verify the saved assignment")
                self.assertNotIn("Assigned     ", view)
                self.assertNotIn("Reply size", view)
                self.assertIn("Preserve the private history", view)
            back.enter("evaluator 1 history", "Potentially billed 1")
            back.close()
            self.assertEqual(preparations(lab, self.proposal), [(False, record)])
            self.assertEqual(lab.database.read_bytes(), before)
            self.assertEqual(self.spent(), (1, 0))

    def test_program_correction_and_experiment_gates_are_separate(self):
        window = self.reversal()
        lab = self.lab
        stage(lab)
        parent = self.drafted(window)
        window.enter("assign checks", "Assigned     5 synthetic cases")
        before = lab.database.read_bytes()
        window.enter("evaluator review", "only the reviewed Sweep")
        window.enter("experiment run", "No grant · 0 starts")
        window.enter("experiment evidence", "No evaluator review or experiment recorded")
        self.assertEqual(lab.database.read_bytes(), before)
        lab.mode("evaluator-correction")
        change = "Check the whole list, including its middle positions."
        window.enter("evaluator correct", "Correction for evaluator 1")
        prompt = window.enter(change, "to allow this one call")
        self.assertIn("evaluator-correction-v1", prompt)
        self.assertIn(parent["draft"]["submission_sha256"], prompt)
        inspected = window.enter("i", "Response schema · SHA-256")
        self.assertIn("amendment", inspected)
        self.assertIn(change, inspected)
        self.assertNotEqual(code(prompt), code(inspected))
        self.assertEqual(self.spent(), (1, 0))
        start(window, inspected)
        second = finished(lab, self.proposal, 2)
        self.assertEqual(parent["basis"], second["basis"])
        self.assertEqual(parent["draft"]["source_sha256"], second["draft"]["source_sha256"])
        self.assertNotEqual(parent["draft"]["submission_sha256"], second["draft"]["submission_sha256"])
        original, replacement = lab.calls()[-2:]
        self.assertEqual({k: v for k, v in replacement.items() if k not in {"instructions", "amendment"}},
                         {k: v for k, v in original.items() if k != "instructions"})
        amendment = replacement["amendment"]
        self.assertEqual(sha(canonical(replacement)), second["inputs"]["stdin_sha256"])
        self.correction = lab.login / f"{self.calls + 2}.stdin", second["inputs"]["stdin_sha256"]
        self.assertEqual(sha(amendment["source"].encode()), parent["draft"]["source_sha256"])
        self.assertEqual(amendment["correction"], {
            "number": 1, "instruction": change,
            "submission_sha256": parent["draft"]["submission_sha256"],
        })
        window.enter("evaluator checks", "No trusted private assignment")
        window.enter("evaluator 1 checks", "A newer preparation replaced this one")
        window.enter("assign checks", "Assigned     5 synthetic cases")
        window.enter("experiment run", "No grant · 0 starts")
        self.assertEqual(self.spent(), (2, 0))
        window.close()
        lab.stop()
        back = self.reopen()
        back.enter("evaluator 2 history", change)
        back.enter("evaluator 1 source", "package main")
        self.assertEqual(self.spent(), (2, 0))

    def test_prepare_checks_keeps_the_reviewed_one_call_path(self):
        window = self.reversal()
        prompt = window.enter("prepare checks", "to allow this one call")
        self.assertIn("evaluator-author-v2", prompt)
        self.assertIn("List reversal v1 contract and guide", prompt)
        self.assertNotIn("Contract designer", prompt)
        start(window, prompt)
        record = finished(self.lab, self.proposal)
        self.assertEqual(record["version"], 2)
        self.assertNotIn("generated", record["inputs"])
        self.assertTrue(record["draft"])
        window.enter("prepare checks", "5 synthetic cases match")
        self.assertEqual(self.spent(), (1, 0))

    def check_control_plan(self, domain, request):
        pinned = HERE.parent / "evaluator-controls" / domain / "plan.json"
        self.assertEqual(request["revision"], 2)
        self.assertEqual(canonical(request["plan"]), pinned.read_bytes())
        self.assert_withheld(domain, request)

    def test_sweep_sends_the_corrected_plan_to_exactly_one_author(self):
        evidence = exercise(self.lab)
        self.check_control_plan("sweep", evidence["request"])
        roster = json.loads((HERE.parent / "evaluator-controls/sweep/programs.json").read_bytes())
        source = evidence["preparation"]["draft"]["source_sha256"]
        self.assertNotIn(source, {entry["sha256"] for entry in roster["programs"]})
        # The Rust owner test submits this precise answer without a Go process.
        message = evidence["preparation"]["attempt"]["completion"]["message"]["Ok"]
        self.assertEqual(json.loads(message)["answer"],
                         json.loads((HERE / "evaluator-92/sweep-observed.json").read_bytes()))
        raw = canonical(evidence["request"])
        self.assertEqual(len(raw), 18296)
        self.assertEqual(sha(raw), "db61f91f7eaefc85d9a8b4ea152aa280536cd9755a0f361511cc9532cef58e8f")
        old = program(json.loads(generic(evidence["request"])))
        units = {field["name"]: field["unit"] for field in old["inputs"]}
        self.assertEqual(units["user_s"], "seconds")
        self.assertEqual(units["system_s"], "seconds")
        self.assertNotIn("wall_us", units)
        self.assertEqual(sha(old["source"].encode()),
                         "a0503a0a5d7382f16e883acce4a10ff304a4d5e59f3c911a109f173d30bf6e02")
        self.assertEqual(evidence["counts"], {
            "planning": 3, "correction": 2, "approval": 0, "evaluator_author": 1,
            "login_checks_before": 2, "login_checks_for_the_author": 0,
        })
        # Published excerpts stay in order and verbatim.
        lines = iter(self.lab.public_transcript().splitlines())
        excerpts = (HERE / "evaluator-92/README.md").read_text().split("```text\n")[1:]
        self.assertEqual(len(excerpts), 3)
        for excerpt in excerpts:
            for line in excerpt.split("\n```")[0].splitlines():
                self.assertIn(line, lines)
        guide = (HERE.parents[1] / "docs/questions.md").read_text()
        checks = guide.split("### Inspect evaluator checks\n")[1].split("```text\n")[1]
        excerpt = checks.split("\n```")[0]
        self.assertIn(excerpt, self.lab.public_transcript())
        self.check_sweep_copy(evidence, excerpt.split("\n\n", 1)[1])

    def check_sweep_copy(self, evidence, excerpt):
        """Reopen with only the release binary and an immutable private copy."""
        lab = self.lab
        private = lab.base / "copy"
        private.mkdir(mode=0o700)
        lab.binary = Path(shutil.copy2(lab.binary, lab.bin / "tho"))
        database = Path(shutil.copy2(lab.database, private))
        original = database.read_bytes()
        database.chmod(0o400)
        shutil.rmtree(lab.home)
        lab.home, lab.database = private, database
        lab.env = {"PATH": str(lab.bin), "HOME": str(lab.empty), "THO_HOME": str(private)}
        self.assertFalse(lab.project.exists())
        calls = lab.calls(), lab.checks()
        proposal = evidence["approval"]["stamp"]["source"]["proposal"]
        for _ in range(2):
            back = lab.open(lab.empty, ("--review", proposal))
            for command in ("evaluator checks", "evaluator checks 1", "evaluator 1 checks"):
                shown = back.enter(command, FREE_READ)
                self.assertIn(excerpt, shown)
            back.enter("qualify", "Use a verb from the menu")
            blocked = back.enter("evaluator qualify", "No grant · 0 starts")
            self.assertIn("No trusted private assignment", blocked)
            self.assertNotIn("allow this one qualification", blocked)
            back.close()
            self.assertEqual(list(private.iterdir()), [database])
            self.assertEqual(database.read_bytes(), original)
            self.assertEqual((lab.calls(), lab.checks()), calls)
            inert(lab)

    def test_sweep_counts_a_claude_login_check_apart_from_the_call(self):
        evidence = exercise(self.lab, "claude-opus", "codex-sol")
        self.check_control_plan("sweep", evidence["request"])
        self.assertEqual(evidence["counts"]["evaluator_author"], 1)
        self.assertEqual(evidence["counts"]["login_checks_for_the_author"], 1)
        preview = self.lab.public_transcript().split("Evaluator preparation 1")[1]
        self.assertIn("a private subscription check runs without the prompt", preview.split("Will send")[0])

        # A plausible reply cannot establish that the approved request
        # reached this checked author in time.
        lab = self.lab
        record = evidence["preparation"]
        proposal = record["basis"]["source"]["proposal"]
        stage(lab)
        window = lab.open(lab.empty, ("--review", proposal))
        window.enter("evaluator checks", "Type assign checks")
        window.close()
        record["attempt"]["sent_ms"] = record["deadline_ms"] + 1
        record["draft"]["submission_sha256"] = sha(canonical(
            [2, record["basis"], record["inputs"], record["grant"], record["attempt"]]
        ))
        body = canonical(record)
        with lab.connection() as db:
            self.assertEqual(db.execute("UPDATE preparations SET body=?,sha256=? WHERE number=1",
                                        (body, sha(body))).rowcount, 1)
        before = lab.database.read_bytes()
        window = lab.open(lab.empty, ("--review", proposal))
        for command in ("evaluator checks", "assign checks"):
            refused = window.enter(command, "Cannot verify timely delivery")
            self.assertNotIn("Assigned     ", refused)
        window.close()
        self.assertEqual(lab.database.read_bytes(), before)

    def test_checks_before_preparing_from_an_earlier_revision(self):
        window = self.reversal()
        decisions = events(self.lab, self.proposal)
        window.enter("show v1", "Inspecting an earlier revision")
        earlier = window.enter("evaluator checks", "No evaluator has been prepared")
        self.assertIn("type L first", earlier.split("Local ·")[0])
        window.enter("l", "Plan v2 · approved")
        window.enter("evaluator checks", "Type prepare to preview")
        self.assertEqual(events(self.lab, self.proposal), decisions)
        self.assertEqual(preparations(self.lab, self.proposal), [])
        self.assertEqual(self.spent(), (0, 0))

    def check_earlier_refusals(self, window, calls):
        decisions = events(self.lab, self.proposal)
        for number, key, public, reason in (
            (1, "evaluator 1 checks", "the author could not prepare", "How one trial is written down."),
            (2, "evaluator checks 2", "a reference is outside", "plan.comparisons[7].measure is not"),
        ):
            earlier = window.enter(key, public)
            self.assertNotIn(reason, earlier)
            self.assertIn(FREE_READ, earlier)
            possible = "call" if number == 1 else "calls"
            self.assertIn(f"{number} possible authoring {possible} under this approval", earlier)
            window.enter(f"evaluator {number}", reason)
            self.assertIn("type evaluator checks", earlier)
            self.assertNotIn("withdraw, then", earlier)
            self.assertNotIn("preview a new request", earlier)
            self.assertNotIn("approve a supported", earlier)
        self.assertEqual(events(self.lab, self.proposal), decisions)
        self.assertEqual(self.spent(), (calls, 0))

    def test_list_reversal_needs_no_files_and_refuses_what_does_not_match(self):
        lab = self.lab
        window = self.reversal()

        for number, (mode, validation, missing) in enumerate((
            ("evaluator-inability", "inability", "How one trial is written down."),
            ("evaluator-unknown-reference", "unknown_reference", "plan.comparisons[7].measure is not"),
            ("evaluator-missing-reference", "missing_reference", "nothing accounts for plan.stop"),
            ("evaluator-bad-lines", "invalid_lines", "names lines 1–9000"),
            ("evaluator-claims-result", "invalid_reply", "does not match the version 1 schema"),
            ("evaluator-too-long", "oversized", "Missing · "),
            ("oversized", "failed", "Missing · "),
            ("malformed", "invalid_reply", "does not match the version 1 schema"),
            ("fail-evaluator", "failed", "Missing · "),
        ), 1):
            with self.subTest(mode=mode):
                lab.mode(mode)
                start(window, ask(window))
                record = finished(lab, self.proposal, number)
                self.assertIsNone(record["draft"])
                self.assertEqual(record["attempt"]["completion"]["validation"], validation)
                shown = window.enter("evaluator", f"Preparation {number} · No evaluator draft")
                self.assertIn(missing, shown)
                public = {
                    "inability": "the author could not prepare",
                    "unknown_reference": "a reference is outside the approved plan",
                    "missing_reference": "an approved reference has no mapping",
                    "invalid_lines": "a mapping names invalid source lines",
                }.get(validation, missing)
                checks = window.enter("evaluator checks", public)
                if public != missing:
                    self.assertNotIn(missing, checks)
                self.assertIn(FREE_READ, checks)
                self.assertNotIn("synthetic cases match", checks)
                self.assertEqual(shown.count("Next · "), 1)
                self.assertIn("No evaluator has been created", window.enter("l"))
                self.assertEqual(self.spent(), (number, 0))

        # A program that always says pass has the right shape and stays unchecked.
        lab.mode("evaluator-always-pass")
        start(window, ask(window))
        record = finished(lab, self.proposal, 10)
        request, answer = check_draft(lab, record, self.calls + 10, self.approval())
        self.assertEqual((request["excerpts"], request["plan"]["observations"]), ([], []))
        self.assertIn("counterexample", request["plan"]["decision"])
        self.assertNotIn("Sweep", json.dumps(request))
        view = window.enter("evaluator", f"Draft 10 · {UNCHECKED}")
        checks = window.enter("evaluator checks 10", "5 synthetic cases match this plan")
        self.assertIn("Included the List reversal v1 contract and guide · 3 required checks", checks)
        self.assertIn("10 possible authoring calls under this approval", checks)
        self.assertIn(FREE_READ, checks)
        self.assertNotIn("did not bind this draft", checks)
        self.assertNotIn("Every check passed", checks)
        claims = view.index("nobody has checked these claims")
        self.assertLess(claims, view.index("Verified. Every check passed."))
        self.assertIn("Evaluator review is optional because you did not request it", view)
        self.assertEqual(shown_source(window.enter("evaluator 10 source")), answer["source"])
        self.check_earlier_refusals(window, 10)
        window.enter("prepare", "already has a draft. No request sent")

        # A fresh decision needs its own draft. The honest one maps each text.
        confirm(window, "withdraw")
        confirm(window)
        lab.mode("ok")
        start(window, ask(window))
        record = finished(lab, self.proposal, 11)
        request, _ = check_draft(lab, record, self.calls + 11, self.approval())
        self.check_control_plan("reversal", request)
        current = window.enter("evaluator 11 checks", "1 build and up to 5 trials")
        self.assertIn("1 possible authoring call under this approval", current)
        old = window.enter("evaluator 10 checks", "a later decision replaced it")
        self.assertLess(old.index("Historical"), old.index("Draft 10"))
        self.check_earlier_refusals(window, 11)
        view = window.enter("evaluator refs", "Record both lists from one reversal.")
        self.assertIn("in.Before[i] != in.After[len(in.After)-1-i]", view)
        self.assertEqual(self.spent(), (11, 0))

    def test_an_authors_own_digest_or_compatibility_claim_is_never_a_binding(self):
        for mode in ("ok", "different-permission"):
            self.fresh()
            window = self.reversal(mode)
            version = 2 if mode == "ok" else 1
            for number, claim in enumerate(("contract", "digest"), 1):
                with self.subTest(version=version, claim=claim):
                    self.lab.mode("evaluator-claims-" + claim)
                    start(window, ask(window, version))
                    record = finished(self.lab, self.proposal, number)
                    self.assertEqual(record["version"], version)
                    self.assertEqual(record["attempt"]["completion"]["validation"], "invalid_reply")
                    self.assertIsNone(record["draft"])
                    self.assertEqual(self.spent(), (number, 0))
                    shown = window.enter("evaluator checks", "does not match the version 1 schema")
                    self.assertIn("Reply received · no draft", shown)
                    self.assertNotIn("synthetic cases", shown)

    def test_checks_use_exact_content_in_a_copy_with_only_the_binary_and_database(self):
        for mode in ("ok", "different-permission"):
            with self.subTest(mode=mode):
                self.fresh()
                lab = self.lab
                window = self.reversal(mode)
                prompt = ask(window, 2 if mode == "ok" else 1)
                exact = window.enter("i", "Response schema · SHA-256")
                self.assertNotEqual(code(exact), code(prompt))
                self.assertEqual(self.spent(), (0, 0))
                start(window, exact)
                record = finished(lab, self.proposal)
                request, _ = check_draft(lab, record, self.calls + 1, self.approval(), exact)
                self.assertEqual(record["version"], 2 if mode == "ok" else 1)
                self.assert_withheld("reversal", request)
                pinned = HERE.parent / "evaluator-controls/reversal/plan.json"
                plan = json.loads(pinned.read_bytes())
                changed = {k for k in plan if plan[k] != request["plan"][k]}
                self.assertEqual(changed, set() if mode == "ok" else {"permissions"})
                window.enter("help", "evaluator checks")
                before = lab.database.read_bytes()
                live = window.enter("evaluator checks 1", "Behavior unchecked")
                self.assertNotIn("Reply size", live)
                self.assertIn(FREE_READ, live)
                self.assertIn("Qualification on hold", live)
                self.assertEqual(lab.database.read_bytes(), before)
                if changed:
                    self.assertIn("No reviewed controls match this exact plan", live)
                    self.assertNotIn("synthetic cases match", live)
                    self.assertIn("evaluator 1 for constraints and open permissions", live)
                else:
                    self.assertIn("5 synthetic cases", live)
                    self.assertIn("No trusted private assignment for this submission", live)
                    self.assertIn("No reviewed execution path for this saved draft", live)
                    self.assertIn("endpoints", live)
                    self.assertIn("both lists from the same reversal", live)
                    self.assertIn("3 required checks", live)
                    self.assertNotIn("did not bind", live)
                    self.assertIn("evaluator 1 history for the recorded request and schema", live)
                self.assertIn("Evaluator review is optional", live)
                confirm(window, "withdraw")
                window.close()
                lab.stop()
                lab.config.unlink()
                shutil.rmtree(lab.project)
                for cli in ("codex", "claude"):
                    (lab.bin / cli).unlink()

                isolated = lab.base / "copy"
                isolated.mkdir(mode=0o700)
                binary = sha(lab.binary.read_bytes())
                lab.binary = Path(shutil.copy2(lab.binary, lab.bin / "tho"))
                lab.env["THO_HOME"] = str(isolated)
                database = Path(shutil.copy2(lab.database, isolated))
                before = database.read_bytes()
                back = self.reopen()
                restored = back.enter("evaluator 1 history", "Response schema · SHA-256")
                check_inspection(restored, canonical(request), SCHEMA.read_bytes())
                for key in ("evaluator 1 checks", "evaluator checks 1", "evaluator checks"):
                    old = back.enter(key, "its approval was withdrawn")
                    self.assertLess(old.index("Historical"), old.index("Draft 1"))
                    self.assertIn("No grant issued · 0 builds · 0 trials · 0 model calls", old)
                    self.assertEqual("5 synthetic cases" in old, not changed)
                blocked = back.enter("evaluator qualify", "No grant · 0 starts")
                self.assertIn("approval was withdrawn", blocked)
                self.assertNotIn("allow this one qualification", blocked)
                for key in ("evaluator 0 checks", "evaluator checks source"):
                    back.enter(key, "Use evaluator, optionally")
                back.enter("qualify", "Use a verb from the menu")
                back.close()
                self.assertEqual(list(isolated.iterdir()), [database])
                self.assertEqual(database.read_bytes(), before)
                self.assertEqual(sha(lab.binary.read_bytes()), binary)
                self.assertEqual(self.spent(), (1, 0))

    def assert_withheld(self, domain, request, *screens):
        self.assertNotIn(b"Reply size", canonical(request))
        folder = HERE.parent / "evaluator-controls" / domain
        cases = json.loads((folder / "withheld/cases.json").read_bytes())["cases"]
        suite = {"reversal": "88ac65dfa2e2f9737fbd27eb4fb4a91e84e61cfdc1ae8682c0f9a9b99853db29",
                 "sweep": "0838e899f27f57f4cbb07d16b8999e85a63f63a928ab588a014add1bb17a3e86"}
        # The unrelated starter project has a field named "baseline".
        binary = BINARY.read_bytes().replace(b'"baseline": "baseline.go"', b'')
        ordinary = json.loads((HERE / "evaluator-92/sweep-observed.json").read_bytes())
        self.assertNotIn(ordinary["source"].encode(), binary)
        self.assertNotIn(sha(ordinary["source"].encode()).encode(), binary)
        for data in (binary, canonical(request), *screens):
            for source in (folder / "programs").glob("*.go"):
                self.assertFalse(source.read_bytes() in data, source.name)
                self.assertFalse(canonical(source.read_text())[1:-1] in data, source.name)
                self.assertFalse(sha(source.read_bytes()).encode() in data, source.name)
            self.assertFalse(suite[domain].encode() in data)
            self.assertFalse(sha((folder / "withheld/cases.json").read_bytes()).encode() in data)
            # The released reader needs the comparison rule, historical
            # journal identifiers and sizing rule. None is simulation data.
            if data is not binary:
                for label in (b"evaluator-controls-v3", b"simulated-qualification",
                              b"simulation_slot", b"compact-json-lf-v1"):
                    self.assertNotIn(label, data, label)
            for case in cases:
                # Common words like "counterexample" occur in approved prose.
                self.assertFalse(canonical(case["id"]) in data, case["id"])
                self.assertFalse(case["reason"].encode() in data, case["id"])
                self.assertFalse(canonical(case["input"]) in data, case["id"])
                self.assertFalse(canonical(case["expected"]) in data, case["id"])
                for key in ("input", "expected"):
                    embedded = canonical(canonical(case[key]).decode())[1:-1]
                    self.assertFalse(embedded in data, case["id"])
            for marker in (b"SIMULATION ONLY", b"synthetic-sweep-qualification-v1",
                           b"synthetic-sweep-qualification-v2",
                           b"records-only-v1", b"none-simulated-v1", b"synthetic-records-v1",
                           b"simulated-boundary", b"double-compiler", b"one simulated artifact",
                           b"No matching simulated program", b"last_row_wins", b"endpoints_only"):
                self.assertFalse(marker in data, marker)


class Terminals(Case):
    """Two terminals, with one stopped at its confirmation."""

    def test_checks_after_a_refusal_follow_the_current_decision(self):
        lab = self.lab
        window = self.approved()
        lab.mode("evaluator-unknown-reference")
        start(window, ask(window))
        refused = finished(lab, self.proposal)
        window.enter("evaluator checks", "preview a new request")
        count = len(events(lab, self.proposal))
        lab.mode("block-ask")
        submit(window, preview(window, "ask", "Why not tune first?"))
        until(lambda: self.spent() == (2, 0))
        try:
            pending = window.enter("evaluator checks", "reply refused")
            self.assertIn("a review call is pending", pending)
            self.assertNotIn("preview a new request", pending)
        finally:
            (lab.login / "release").touch()
        settled(lab, self.proposal, count + 2)
        window.enter("evaluator checks", "preview a new request")
        confirm(window, "withdraw")
        confirm(window)
        decisions = events(lab, self.proposal)
        old = window.enter("evaluator checks", "a later decision replaced it")
        self.assertIn("reply refused", old)
        self.assertIn("type history", old)
        self.assertNotIn("approve a supported", old)
        self.assertEqual(events(lab, self.proposal), decisions)
        self.assertEqual(preparations(lab, self.proposal), [(False, refused)])

        lab.stop()
        with lab.connection() as db:
            self.assertEqual(db.execute("DELETE FROM preparation_heads").rowcount, 1)
        damaged = window.enter("evaluator 1 checks", "Preserve the private")
        self.assertIn("reply refused", damaged)
        self.assertIn("type evaluator 1 history", damaged)
        window.enter("evaluator 1 history", "Response schema · SHA-256")
        self.assertNotIn("preview a new request", damaged)
        self.assertEqual(self.spent(), (2, 0))

    def test_checks_show_what_blocks_the_first_preparation(self):
        lab = self.lab
        window = self.approved()
        count = len(events(lab, self.proposal))
        lab.mode("block-ask")
        submit(window, preview(window, "ask", "Why not tune first?"))
        until(lambda: self.spent() == (1, 0))
        try:
            pending = window.enter("evaluator checks", "No evaluator has been prepared")
            self.assertIn("a review call is pending", pending)
            self.assertIn("Reload", pending)
            self.assertNotIn("Approve a supported plan", pending)
        finally:
            (lab.login / "release").touch()
        settled(lab, self.proposal, count + 2)
        window.enter("evaluator checks", "Type prepare to preview")
        window.enter("back", "Back to draft")
        guard = window.enter("r", "to save the edit and retire this approval")
        window.enter(code(guard, "save"), "Draft saved locally")
        old = self.reopen().enter("evaluator checks", "historical proposal")
        self.assertNotIn("Approve a supported plan", old)
        self.assertEqual(self.spent(), (1, 0))
        self.assertEqual(preparations(lab, self.proposal), [])

    def refused(self, window, prompt):
        answer = window.enter(code(prompt))
        self.assertNotIn("Evaluator requested", answer)
        self.assertEqual(self.spent()[0], 0)
        self.assertEqual(preparations(self.lab, self.proposal), [])

    def test_a_stale_confirmation_never_starts_a_process(self):
        def replace(mode):
            def request(other):
                editor = self.lab.open()
                editor.enter(self.draft, "Plan v1 · approved")
                editor.enter("back", "Back to draft")
                self.lab.mode(mode)
                prompt = editor.preview()
                editor.enter(code(prompt), "Planning started")
                self.lab.settled(self.draft, 2)
                # Planning calls belong to the newer request, not the author.
                roles = [c["role"] for c in self.lab.calls()[self.calls:]]
                self.assertNotIn("evaluator", roles)
                self.calls += len(roles)
            return request

        def edit(other):
            other.enter("back", "Back to draft")
            guard = other.enter("r", "to save the edit and retire this approval")
            other.enter(code(guard, "save"), "Draft saved locally")

        def reapprove(other):
            confirm(other, "withdraw")
            confirm(other)

        def remodel(other):
            text = self.lab.config.read_text()
            self.lab.config.write_text(text.replace('"offline-planner"', '"gpt-6.2-sol"'))

        for name, change in (
            ("withdraw", lambda other: confirm(other, "withdraw")),
            ("withdraw and reapprove", reapprove),
            ("edit", edit),
            ("failed newer request", replace("fail-select")),
            ("newer request", replace("bad-id")),
            ("same alias, other model", remodel),
        ):
            with self.subTest(change=name):
                self.fresh()
                first = self.approved()
                other = self.reopen()
                prompt = ask(first)
                change(other)
                self.refused(first, prompt)

    def test_an_inspected_request_replaces_the_earlier_code(self):
        window = self.reversal()
        prompt = ask(window)
        exact = window.enter("i", "Response schema · SHA-256")
        self.assertNotEqual(code(prompt), code(exact))
        self.refused(window, prompt)
        window.enter("prepare", "to allow this one call")
        window.enter("", "Cancelled. No request sent.")
        self.assertEqual(self.spent(), (0, 0))

    def test_agents_requires_a_fresh_preview_before_a_claude_author_can_receive_v2(self):
        self.lab.profiles()
        window = self.reversal()
        first = ask(window, 2)
        self.assertIn("codex-sol", first)
        choose(window, "planner", "claude-opus")
        replacement = window.enter("2", "to allow this one call")
        self.assertIn("claude-opus", replacement)
        self.assertIn("List reversal v1 contract and guide", replacement)
        self.assertNotEqual(code(first), code(replacement))
        self.refused(window, first)
        self.assertEqual(self.spent(), (0, 0))
        prompt = ask(window, 2)
        inspected = window.enter("i", "Response schema · SHA-256")
        self.assertNotEqual(code(prompt), code(inspected))
        self.assertEqual(self.spent(), (0, 0))
        start(window, inspected)
        record = finished(self.lab, self.proposal)
        check_draft(self.lab, record, self.calls + 1, self.approval(), inspected)
        self.assertEqual(record["inputs"]["settings"]["profile"], "claude-opus")
        self.assertEqual(self.spent(), (1, 1))
        self.assertEqual(self.lab.logins()[-1]["stdin"], 0)

    def test_duplicate_confirmations_admit_one_call(self):
        first = self.reversal()
        second = self.reopen()
        prompts = [ask(window, 2) for window in (first, second)]
        self.lab.mode("block-evaluator")
        for window, prompt in zip((first, second), prompts):
            window.send(code(prompt))
        answers = [window.read() for window in (first, second)]
        self.assertEqual(sum("Evaluator requested" in a for a in answers), 1)
        until(lambda: self.spent() == (1, 0))
        # Neither terminal can ask again while the first call is open.
        for window in (first, second):
            self.assertNotIn("to allow", window.enter("prepare", "Evaluator preparation unavailable"))
        (self.lab.login / "release").touch()
        finished(self.lab, self.proposal)
        for window in (first, second):
            window.enter("prepare", "already has a draft. No request sent")
        self.assertEqual(len(preparations(self.lab, self.proposal)), 1)
        self.assertEqual(self.spent(), (1, 0))

    def test_one_slot_serves_the_author_and_a_rival_plan(self):
        lab = self.lab
        first = self.approved()
        rival = lab.open()
        rival_draft = rival.draft("Another question?")
        prompt = ask(first)
        lab.mode("block-propose")
        rival.grant(rival.preview("b"))
        until(lambda: self.spent() == (1, 0))
        self.assertNotIn("Evaluator requested", first.enter(code(prompt)))
        self.assertEqual(preparations(lab, self.proposal), [])
        (lab.login / "release").touch()
        lab.settled(rival_draft)
        (lab.login / "release").unlink()
        self.baseline()

        lab.mode("block-evaluator")
        first.enter("l", "Plan v1 · approved")
        start(first, ask(first))
        until(lambda: self.spent() == (1, 0))
        rival.enter(code(rival.preview("b")), "holds the execution slot")
        (lab.login / "release").touch()
        self.assertTrue(finished(lab, self.proposal)["draft"])
        self.assertEqual(self.spent(), (1, 0))


class DispatchChecks(Case):
    def test_head_lost_during_login_stops_before_sending(self):
        lab = self.lab
        lab.profiles("claude-opus", "codex-sol")
        window = self.reversal()
        lab.mode(f"block-check-{self.checks + 1}")
        start(window, ask(window))
        until(lambda: self.spent() == (0, 1))
        with lab.connection() as db:
            self.assertEqual(db.execute("DELETE FROM preparation_heads").rowcount, 1)
        window.enter("evaluator", "damaged evaluator record")
        (lab.login / "release").touch()
        record = finished(lab, self.proposal)
        self.assertEqual(self.spent(), (0, 1), "Prompt sent despite unreadable preparation history")
        self.assertIsNone(record["attempt"]["sent_ms"])

    def test_withdrawal_cancels_even_when_retirement_write_fails(self):
        window = self.approved()
        lab = self.lab
        lab.mode("block-evaluator")
        start(window, ask(window))
        until(lambda: self.spent() == (1, 0))
        # Refuse a retirement checkpoint but allow the final settlement.
        with lab.connection() as db:
            db.execute("""CREATE TRIGGER hold_watch BEFORE UPDATE ON preparations
                WHEN instr(CAST(NEW.body AS TEXT), '"completion":null') > 0
                BEGIN SELECT RAISE(ABORT, 'offline checkpoint'); END""")
        confirm(window, "withdraw")
        # Wait for cancellation without ever unblocking the scripted author.
        record = finished(lab, self.proposal)
        self.assertTrue(record["attempt"]["late"])
        self.assertEqual(record["attempt"]["completion"]["status"], "cancelled")
        self.assertEqual(record["retired"]["reason"], "withdrawn")
        window.enter("evaluator history", "Potentially billed 1")
        self.assertEqual(self.spent(), (1, 0))

    def test_numbered_source_reconstructs_the_recorded_bytes(self):
        window = self.approved()
        self.lab.mode("evaluator-unicode")
        record = self.drafted(window)
        _, answer = check_draft(self.lab, record, self.calls + 1, self.approval())
        comment = "//\tcafe\u0301 and cafe\\u{301}"
        self.assertTrue(answer["source"].endswith(comment))
        view = window.enter("evaluator source", "[no final newline]")
        visible = shown_source(view).encode()
        self.assertEqual(visible, answer["source"].encode())
        self.assertEqual(sha(visible), record["draft"]["source_sha256"])
        window.enter("evaluator refs", comment)


class Retirement(Case):
    def test_a_draft_stays_readable_and_never_returns_after_reapproval(self):
        window = self.approved()
        first = self.drafted(window)
        source = window.enter("evaluator source")
        old = self.approval()
        prompt = window.enter("withdraw", "Retire future use. Keep the record.")
        self.assertIn(f"Draft 1 · {first['inputs']['id']}", prompt)
        self.assertIn(old["entry"]["decision"]["id"], prompt)
        receipt = window.enter(code(prompt, "confirm"), "Approval withdrawn")
        self.assertIn(first["inputs"]["id"], receipt)
        self.assert_historical(window, "its approval was withdrawn")
        window.enter("prepare", "Evaluator preparation unavailable")

        confirm(window)
        self.assertEqual(old["stamp"]["plan_sha256"], self.approval()["stamp"]["plan_sha256"])
        self.assert_historical(window, "a later decision replaced it")
        second = self.drafted(window, 2)
        self.assert_historical(window, "a later decision replaced it")
        self.assertEqual(first["draft"]["source_sha256"], second["draft"]["source_sha256"])
        self.assertNotEqual(first["draft"]["submission_sha256"], second["draft"]["submission_sha256"])
        self.assertEqual(shown_source(window.enter("evaluator 1 source")), shown_source(source))
        self.assertEqual(preparations(self.lab, self.proposal)[0][1], first)
        self.assertEqual(self.spent(), (2, 0))

    def test_an_edit_or_a_failed_newer_request_names_and_retires_the_draft(self):
        for key in ("r", "g"):
            with self.subTest(key=key):
                self.fresh()
                window = self.approved()
                record = self.drafted(window)
                window.enter("back", "Back to draft")
                if key == "r":
                    prompt = window.enter("r", "to save the edit and retire this approval")
                    accepted = window.enter(code(prompt, "save"), "Draft saved locally")
                    self.assertNotIn("Plan v1 · approved", accepted)
                    # Undoing the edit does not bring the approval back.
                    window.enter("r", "Draft saved locally")
                else:
                    self.lab.mode("fail-select")
                    prompt = window.preview()
                    window.enter(code(prompt), "Planning started")
                    self.lab.settled(self.draft, 2)
                self.assertIn(record["inputs"]["id"], prompt)
                self.assert_historical(self.reopen(), "Historical")
                self.assertEqual(preparations(self.lab, self.proposal)[0][1], record)

    def test_questions_perspectives_and_profiles_leave_a_draft_current(self):
        from perspectives import ask as ask_round, finished as round_finished, start as start_round
        lab = self.lab
        lab.pooled()
        window = self.approved()
        record = self.drafted(window)
        lab.mode("unknown")
        count = len(events(lab, self.proposal))
        submit(window, preview(window, "ask", "Why not tune first?"))
        settled(lab, self.proposal, count + 2)
        lab.mode("ok")
        window.enter("l", "Plan v1 · approved")
        start_round(window, ask_round(window, "2"))
        round_finished(lab, self.proposal)
        lab.config.write_text(lab.config.read_text().replace("gpt-6.2-sol", "gpt-6.3-astra"))
        view = window.enter("evaluator", f"Draft 1 · {UNCHECKED}")
        self.assertNotIn("Historical", view)
        self.assertIn("gpt-6.2-sol", view)
        window.enter("prepare", "already has a draft. No request sent")
        self.assertEqual(preparations(lab, self.proposal), [(False, record)])

    def test_withdrawal_during_a_login_check_sends_no_prompt(self):
        lab = self.lab
        lab.profiles("claude-opus", "codex-sol")
        window = self.reversal()
        lab.mode(f"block-check-{self.checks + 1}")
        start(window, ask(window))
        until(lambda: self.spent() == (0, 1))
        prompt = window.enter("withdraw", "unsettled")
        window.enter(code(prompt, "confirm"), "Approval withdrawn")
        record = finished(lab, self.proposal)
        self.assertEqual(record["retired"]["reason"], "withdrawn")
        self.assertIsNone(record["attempt"]["sent_ms"])
        history = window.enter("evaluator history", "Potentially billed 0")
        self.assertIn("stopped before the prompt was sent", history)
        self.assertIn("Author request v2 · Unsent", history)
        self.assertNotIn("Included the", window.enter("evaluator checks", "Unsent"))
        self.assertEqual(self.spent(), (0, 1))
        # The next approval starts over with its own login check and call.
        lab.mode("ok")
        confirm(window)
        self.drafted(window, 2)
        self.assertEqual(self.spent(), (1, 2))

    def test_withdrawal_after_dispatch_cancels_and_keeps_the_possible_charge(self):
        window = self.reversal()
        self.lab.mode("block-evaluator")
        start(window, ask(window))
        until(lambda: self.spent() == (1, 0))
        prompt = window.enter("withdraw", "cannot be recalled and may be billed")
        window.enter(code(prompt, "confirm"), "Approval withdrawn")
        record = finished(self.lab, self.proposal)
        self.assertEqual(record["attempt"]["completion"]["status"], "cancelled")
        self.assertEqual(record["retired"]["reason"], "withdrawn")
        self.assertIsNotNone(record["attempt"]["sent_ms"])
        history = window.enter("evaluator history", "Potentially billed 1")
        self.assertIn("Author request v2 · Delivery possible", history)
        self.assertNotIn("Included the", window.enter("evaluator checks", "Delivery possible"))
        self.assertEqual(self.spent(), (1, 0))

    def test_a_late_reply_after_reapproval_is_history_only(self):
        lab = self.lab
        window = self.reversal()
        lab.mode("block-evaluator")
        start(window, ask(window))
        until(lambda: self.spent() == (1, 0))
        confirm(window, "withdraw")
        confirm(window)
        (lab.login / "release").touch()
        record = finished(lab, self.proposal)
        self.assertTrue(record["attempt"]["late"])
        # The watcher can win the race with the reply. The Rust retirement
        # test separately delivers a valid reply after reapproval.
        history = window.enter("evaluator history", "Potentially billed 1")
        if record["attempt"]["completion"]["status"] == "cancelled":
            self.assertIn(record["retired"]["reason"], ("withdrawn", "reapproved"))
            self.assertIsNone(record["draft"])
        else:
            self.assertEqual(record["retired"]["reason"], "reapproved")
            self.assertTrue(record["draft"])
            self.assertIn("Not counted", history)
        self.assert_historical(window, "a later decision replaced it")
        ask(window)
        window.enter("", "Cancelled. No request sent.")
        self.assertEqual(self.spent(), (1, 0))


class Recovery(Case):
    def test_an_owner_lost_before_dispatch_starts_nothing_and_owes_nothing(self):
        lab = self.lab
        window = self.approved()
        lab.stop()
        with owner(lab):
            prompt = ask(window)
            # The intent cannot commit, so nothing may start.
            self.block_intent()
            start(window, prompt)
            self.assertTrue(preparations(lab, self.proposal)[0][0])
            confirm(window, "withdraw")
        with lab.connection() as db:
            db.execute("DROP TRIGGER hold_intent")
        self.assertEqual(lab.daemon("start").returncode, 0)
        record = finished(lab, self.proposal)
        self.assertIsNone(record["attempt"])
        window.enter("evaluator history", "Potentially billed 0")
        confirm(window)
        self.drafted(window, 2)
        self.assertEqual(self.spent(), (1, 0))

    def block_intent(self):
        with self.lab.connection() as db:
            db.execute("""
                CREATE TRIGGER hold_intent BEFORE UPDATE ON preparations
                BEGIN SELECT RAISE(ABORT, 'offline checkpoint'); END
            """)

    def test_a_lost_owner_needs_an_account_while_a_closed_terminal_does_not(self):
        lab = self.lab
        window = self.approved()
        lab.stop()
        lab.mode("block-evaluator")
        with owner(lab):
            start(window, ask(window))
            until(lambda: self.spent() == (1, 0))
            # Closing the terminal leaves the call with its owner.
            window.close()
            back = self.reopen()
            self.assertIn("delivery possible. Waiting for the reply", back.transcript)
        back.enter("l", "Do not retry")
        back.enter("evaluator", "Its result and cost are unknown")
        lost = back.enter("evaluator checks", "owner lost")
        self.assertIn("type A to account", lost)
        back.enter("prepare", "Evaluator preparation unavailable")
        self.assertEqual(lab.daemon("start").returncode, 0)
        (lab.login / "release").touch()
        self.orphaned()
        prompt = back.enter("a", "Nothing is retried")
        back.enter(code(prompt, "record"), "Accounting recorded")
        back.enter("evaluator history", "Potentially billed 1")
        self.assertEqual(self.spent(), (1, 0))
        self.drafted(back, 2)
        self.assertEqual(self.spent(), (2, 0))

    def test_a_cancelled_or_expired_call_settles_once(self):
        lab = self.lab
        window = self.approved()
        lab.mode("block-evaluator")
        start(window, ask(window))
        until(lambda: self.spent() == (1, 0))
        window.enter("l", "delivery possible. Waiting for the reply")
        window.enter("x", "Cancellation recorded")
        self.assertEqual(finished(lab, self.proposal)["stop"], "cancelled")
        lab.configure(2)
        start(window, ask(window))
        record = finished(lab, self.proposal, 2)
        self.assertEqual((record["stop"], record["attempt"]["completion"]["status"]), ("expired", "timeout"))
        self.assertIn("Plan v1 · approved", window.enter("l"))
        self.assertEqual(self.spent(), (2, 0))

    def lose_owner(self):
        window = self.approved()
        lab = self.lab
        lab.stop()
        lab.mode("block-evaluator")
        with owner(lab):
            start(window, ask(window))
            until(lambda: (lab.login / "ready-offline-planner").exists())
            held, record = preparations(lab, self.proposal)[0]
            self.assertTrue(held and record["attempt"]["sent_ms"] is not None)
        return window

    def release_orphan(self):
        (self.lab.login / "release").touch()
        self.orphaned()

    def check_slot(self, statement):
        self.lose_owner()
        self.addCleanup(self.release_orphan)
        lab = self.lab
        with lab.connection() as db:
            self.assertEqual(db.execute(statement).rowcount, 1)
        self.assertEqual(lab.daemon("start").returncode, 0)
        other = lab.open()
        other.draft("A different question?")
        answer = other.enter(code(other.preview("b")))
        if "Planning started" in answer:
            until(lambda: self.spent()[0] > 1)
        roles = [req["role"] for req in lab.calls()[self.calls:]]
        self.assertEqual(roles, ["evaluator"], "Second request started before accounting")
        self.assertIn("execution slot stays blocked", answer)
        self.assertIn(self.draft, answer)

    def test_lost_worker_with_cleared_held_flag(self):
        self.check_slot("UPDATE preparations SET held=0 WHERE held=1")

    def test_lost_worker_with_missing_attempt(self):
        self.check_slot("DELETE FROM preparations WHERE held=1")

    def test_intact_lost_call_can_be_accounted_for_without_a_head(self):
        window = self.lose_owner()
        lab = self.lab
        with lab.connection() as db:
            self.assertEqual(db.execute("DELETE FROM preparation_heads").rowcount, 1)
        self.assertEqual(lab.daemon("start").returncode, 0)
        try:
            window.enter("evaluator history", "owner lost")
        finally:
            self.release_orphan()
        prompt = window.enter("a", "to record it")
        window.enter(code(prompt, "record"), "Accounting recorded")
        window.enter("evaluator history", "Potentially billed 1")
        window.enter("prepare", "Evaluator preparation unavailable")
        self.assertEqual(self.spent(), (1, 0))
        with lab.connection() as db:
            self.assertEqual(db.execute("SELECT count(*) FROM preparation_heads").fetchone(), (0,))
        other = lab.open()
        rival = other.draft("A different question?")
        other.grant(other.preview("b"))
        lab.settled(rival)

    def test_pre_intent_loss_offers_a_usable_next_step(self):
        window = self.approved()
        lab = self.lab
        lab.stop()
        with owner(lab):
            prompt = ask(window)
            self.block_intent()
            start(window, prompt)
            self.assertIsNone(preparations(lab, self.proposal)[0][1]["attempt"])
        with lab.connection() as db:
            db.execute("DROP TRIGGER hold_intent")
        view = window.enter("evaluator", "stopped before an agent started")
        self.assertNotIn("type A to account", view)
        self.assertIn("type prepare", view)
        self.assertEqual(self.spent(), (0, 0))
        # Confirming a fresh preview starts the successor and closes the old intent.
        self.drafted(window, 2)
        first = finished(lab, self.proposal)
        self.assertEqual(first["stop"], "interrupted")
        self.assertIsNone(first["attempt"])
        self.assertEqual(self.spent(), (1, 0))


class Offline(Case):
    def isolate(self):
        """Leave only the binary and the private database."""
        lab = self.lab
        for window in lab.windows:
            window.close()
        lab.stop()
        lab.config.unlink()
        shutil.rmtree(lab.project)
        for cli in ("codex", "claude"):
            (lab.bin / cli).unlink()

    def assert_quiet(self):
        self.assertFalse((self.lab.home / "daemon.sock").exists())
        self.assertEqual(self.spent(), (1, 0))

    def restore_baseline(self):
        """Install the original rows, preserving every body and its recorded checksum."""
        fixture = baseline()
        lab = self.lab
        lab.profiles(reviewer="same")
        question = lab.open()
        bootstrap = question.draft("Create an empty database.")
        question.close()
        rows = fixture["rows"]
        with lab.connection() as db:
            db.execute("DELETE FROM drafts WHERE id=?", (bootstrap,))
            for table in ("drafts", "draft_agents", "proposals", "proposal_heads", "review_events",
                          "review_heads", "preparations", "preparation_heads"):
                for row in rows[table]:
                    values = dict(row)
                    if "body" in row:
                        values["body"] = canonical(row["body"])
                        self.assertEqual(sha(values["body"]), row["sha256"])
                    fields = ",".join(values)
                    placeholders = ",".join("?" * len(values))
                    db.execute(f"INSERT INTO {table}({fields}) VALUES({placeholders})", tuple(values.values()))
        first = rows["preparations"][0]["body"]
        self.assertIn(fixture["base"][:12], first["build"])
        self.proposal = first["basis"]["source"]["proposal"]
        self.baseline()
        raw = canonical(fixture["stdin"])
        self.assertEqual(len(raw), 3096)
        verify_draft(first, raw, SCHEMA.read_bytes(), self.approval())
        return first, raw

    def mixed(self):
        lab = self.lab
        first, original = self.restore_baseline()
        before = lab.database.read_bytes()
        window = self.reopen()
        window.enter("evaluator checks", "did not bind this draft")
        window.enter("assign checks", "The v1 author request did not bind this draft")
        window.enter("prepare", "already has a draft. No request sent")
        self.assertEqual(self.spent(), (0, 0))
        self.assertEqual(lab.database.read_bytes(), before)
        confirm(window, "withdraw")
        confirm(window)
        lab.mode("evaluator-original")
        prompt = ask(window, 2)
        inspected = window.enter("i", "Response schema · SHA-256")
        self.assertNotEqual(code(inspected), code(prompt))
        self.assertEqual(self.spent(), (0, 0))
        start(window, inspected)
        second = finished(lab, self.proposal, 2)
        request, _ = check_draft(lab, second, 1, self.approval(), inspected)
        self.assertEqual(generic(request), original)
        self.assertEqual(len(canonical(request)), 6184)
        self.assertEqual(sha(canonical(request)), "2334c49284e6c5db9bb2a089406c58f6f217250081519b1a8d62f8676bc134b9")
        self.assertEqual(first["basis"]["plan_sha256"], second["basis"]["plan_sha256"])
        self.assertNotEqual(first["basis"]["decision"], second["basis"]["decision"])
        self.assertEqual(first["draft"]["source_sha256"], second["draft"]["source_sha256"])
        self.assertNotEqual(first["draft"]["submission_sha256"], second["draft"]["submission_sha256"])
        self.assertEqual(preparations(lab, self.proposal), [(False, first), (False, second)])
        self.assertEqual(self.spent(), (1, 0))
        self.isolate()
        return first, second

    def test_two_cold_reads_keep_v1_and_v2_distinct_even_with_identical_source(self):
        lab = self.lab
        first, second = self.mixed()
        isolated = lab.base / "copy"
        isolated.mkdir(mode=0o700)
        lab.binary = Path(shutil.copy2(lab.binary, lab.bin / "tho"))
        lab.env["THO_HOME"] = str(isolated)
        db = Path(shutil.copy2(lab.database, isolated))
        before = db.read_bytes()
        for _ in range(2):
            back = self.reopen()
            # Check the PTY itself before comparing the two byte streams.
            self.assertFalse(termios.tcgetattr(back.master)[1] & termios.ONLCR,
                             "The terminal must preserve the CLI's newlines")
            history = back.enter("evaluator history", "evaluator-author-v1")
            for record in (first, second):
                check_history(history, record)
            old = back.enter("evaluator 1 history", "evaluator-author-v1")
            self.assertNotIn("evaluator-author-v2", old)
            check_inspection(old, canonical(baseline()["stdin"]), SCHEMA.read_bytes())
            new = back.enter("evaluator 2 history", "evaluator-author-v2")
            self.assertNotIn("evaluator-author-v1", new)
            check_inspection(new, (lab.login / "1.stdin").read_bytes(), SCHEMA.read_bytes())
            self.assertIn("Historical", back.enter("evaluator 1 checks", "did not bind this draft"))
            current = back.enter("evaluator checks", "Included the List reversal v1 contract and guide")
            self.assertNotIn("Historical", current)
            self.assertIn("Behavior unchecked", current)
            self.assertIn("3 required checks", current)
            self.assertIn("5 synthetic cases", current)
            self.assertNotIn("SHA-256", current)
            self.assertEqual(shown_source(back.enter("evaluator 1 source")),
                             shown_source(back.enter("evaluator 2 source")))
            back.enter("evaluator refs", "Record both lists from one reversal.")
            back.enter("prepare", "already has a draft. No request sent")
            back.close()
            self.assertEqual(db.read_bytes(), before)
            self.assertEqual(list(isolated.iterdir()), [db])
            self.assert_quiet()

    def test_damaged_v2_never_promotes_its_v1_predecessor(self):
        lab = self.lab
        first, second = self.mixed()
        original = lab.database.read_bytes()
        damaged = json.loads(canonical(second))
        damaged["inputs"]["binding"]["guide_sha256"] = "f" * 64
        # Every dependent identity and row link matches the changed binding.
        new_id = preparation_id(damaged["basis"], damaged["inputs"])
        damaged["inputs"]["id"] = new_id
        damaged["grant"]["inputs_sha256"] = sha(canonical([damaged["basis"], damaged["inputs"]]))
        damaged["draft"]["submission_sha256"] = sha(canonical(
            [2, damaged["basis"], damaged["inputs"], damaged["grant"], damaged["attempt"]]
        ))
        body = canonical(damaged)
        for changes in (
            [("UPDATE preparations SET id=?,body=?,sha256=? WHERE number=2", (new_id, body, sha(body))),
             ("UPDATE preparation_heads SET id=? WHERE number=2", (new_id,))],
            [("DELETE FROM preparations WHERE number=2", ())],
        ):
            with lab.connection() as db:
                for statement, args in changes:
                    self.assertEqual(db.execute(statement, args).rowcount, 1)
            before = lab.database.read_bytes()
            back = self.reopen()
            for verb in ("evaluator checks", "evaluator source", "evaluator history", "evaluator 2 history"):
                broken = back.enter(verb, "Only numbered reads through preparation 1")
                self.assertNotIn(first["draft"]["submission_sha256"], broken)
                self.assertNotIn(second["draft"]["submission_sha256"], broken)
            back.enter("evaluator 1 history", first["draft"]["submission_sha256"])
            back.enter("evaluator 1 checks", "did not bind this draft")
            back.enter("prepare", "Evaluator preparation unavailable")
            back.close()
            self.assertEqual(lab.database.read_bytes(), before)
            self.assert_quiet()
            lab.database.write_bytes(original)

    def test_reading_by_proposal_id_needs_nothing_but_the_database(self):
        for flag, requirement in (
            (True, "Independent checks and your requested evaluator review"),
            (False, "Evaluator review is optional because you did not request it"),
        ):
            with self.subTest(review=flag):
                self.fresh()
                record = self.drafted(self.approved(flag))
                request, answer = check_draft(self.lab, record, self.calls + 1, self.approval())
                # Same question, Sweep vocabulary and project files as the
                # reviewed example. The earlier plan itself does not match.
                self.assertIn("Sweep", request["brief"])
                self.assertTrue(request["excerpts"])
                self.assertEqual(request["version"], 1)
                self.isolate()
                before = self.lab.database.read_bytes()
                back = self.reopen()
                view = back.enter("evaluator", requirement)
                for marker in (UNCHECKED, "codex · Codex · offline-planner", record["inputs"]["id"],
                               record["draft"]["source_sha256"]):
                    self.assertIn(marker, view)
                source = back.enter("evaluator source")
                self.assertEqual(shown_source(source), answer["source"])
                self.assertEqual(sha(shown_source(source).encode()), record["draft"]["source_sha256"])
                back.enter("evaluator refs", "Author leaves this to the experiment owner")
                back.enter("evaluator history", record["draft"]["submission_sha256"])
                back.enter("history", "evaluator-author-v1")
                back.enter("prepare", "already has a draft. No request sent")
                self.assertEqual(self.lab.database.read_bytes(), before)
                self.assert_quiet()

    def test_damage_is_reported_and_an_older_draft_never_stands_in(self):
        lab = self.lab
        window = self.approved()
        self.drafted(window)
        confirm(window, "withdraw")
        confirm(window)
        record = self.drafted(window, 2)
        self.calls += 1
        self.isolate()
        good = lab.database.read_bytes()
        tampered = json.loads(canonical(record))
        done = tampered["attempt"]["completion"]
        done["message"]["Ok"] = done["message"]["Ok"].replace("blocked", "allowed")
        body = canonical(tampered)

        for name, statement, values in (
            ("source changed", "UPDATE preparations SET body=? WHERE number=2", (body,)),
            ("source rehashed", "UPDATE preparations SET body=?,sha256=? WHERE number=2", (body, sha(body))),
            ("latest attempt missing", "DELETE FROM preparations WHERE number=2", ()),
            ("head missing", "DELETE FROM preparation_heads", ()),
        ):
            with self.subTest(damage=name):
                with lab.connection() as db:
                    self.assertGreater(db.execute(statement, values).rowcount, 0)
                back = self.reopen()
                self.assertIn("Plan v1 · approved", back.transcript)
                view = back.enter("evaluator", "Preserve the private")
                self.assertNotIn(UNCHECKED, view)
                checks = back.enter("evaluator checks", "Preserve the private")
                self.assertNotIn("Draft 1 ·", checks)
                back.enter("evaluator checks 1", "Draft 1 · Approved plan")
                back.enter("prepare", "Evaluator preparation unavailable")
                back.close()
                lab.database.write_bytes(good)

        # Lose the newest planning request instead. Nothing is current then.
        with lab.connection() as db:
            db.execute("UPDATE proposal_heads SET number=2,proposal=?", ("proposal-" + "0" * 32,))
        back = self.reopen()
        self.assert_historical(back, "Historical", 2)
        back.enter("prepare", "Evaluator preparation unavailable")
        self.assert_quiet()


if __name__ == "__main__":
    BINARY = Path(sys.argv.pop(1)).resolve(strict=True)
    unittest.main(verbosity=2)
