"""Offline acceptance of research pools, visible costs and concurrent rounds."""

import json
import re
import shutil
import sys
import tomllib
import unittest
from pathlib import Path

from perspectives import (
    ASTRA, FABLE, MODELS, QUESTION, SOL, ask, attempts, check_inputs, comparison,
    exercise, finished, rounds, start,
)
from review import CHANGE, assessment, events, planned, preview, settled, submit
from terminal import CONTEXT, HERE, Lab, code, draft_id, until
from terminal import QUESTION as SWEEP
from test_methodology import confirm, owner


OPUS = "claude-opus-4-6"
SHARED = f"""version = 1
kind = "question"
question = "{SWEEP}"
context = "{CONTEXT}"

[agents]
codex-sol = {{ provider = "codex", model = "{SOL}" }}
critic = {{ provider = "claude", model = "{OPUS}" }}

[roles]
planner = "codex-sol"
methodology_reviewer = "codex-sol"
research_pool = "research"

[pools.research]
agents = ["critic", "codex-sol"]
max_parallel = 2
"""


SCAN = "Why is the first scan slower?"
REPORT = "The slowdown appears only on the first scan."
ASIDE = "What could explain the difference?"


def unrated(text):
    """The operator's own critic is Fable. No profile has a rating."""
    text = text.replace("claude-fable", "critic").replace('model = "critic-5"', f'model = "{FABLE}"')
    text = text.replace('["codex-sol", "codex-astra", "critic"]', '["critic", "codex-sol"]')
    text = text.replace('methodology_reviewer = "critic"', 'methodology_reviewer = "codex-sol"')
    return re.sub(r'cost = .*\n|description = .*\n', "", text)


class Perspectives(unittest.TestCase):
    def setUp(self):
        self.fresh()

    def fresh(self, edit=lambda text: text):
        self.lab = Lab(BINARY)
        self.addCleanup(self.lab.close)
        self.addCleanup(self.check_double, self.lab)
        self.lab.pooled(edit)

    def check_double(self, lab):
        failure = lab.login / "double-error"
        if failure.exists():
            self.fail(failure.read_text())

    def settle(self):
        """A settled plan. Later counts leave its three calls out."""
        window, record = planned(self.lab)
        self.plan = record
        self.proposal = record["inputs"]["id"]
        self.offset = len(self.lab.calls())
        self.checks = len(self.lab.checks())
        self.history = events(self.lab, self.proposal)
        window.enter("l", "Ready for your decision")
        return window

    def spent(self):
        lab = self.lab
        return len(lab.calls()) - self.offset, len(lab.checks()) - self.checks

    def asked(self):
        return [model for _, model in self.lab.recipients()[self.offset:]]

    def reopen(self):
        return self.lab.open(self.lab.empty, ("--review", self.proposal))

    def edit(self, old, new):
        text = self.lab.config.read_text()
        self.assertIn(old, text)
        self.lab.config.write_text(text.replace(old, new, 1))

    def orphaned(self):
        """A reply to a dead owner has nowhere to go. Wait for it to fail."""
        orphan = self.lab.login / "double-error"
        until(lambda: orphan.exists() and "BrokenPipeError" in orphan.read_text())
        orphan.unlink()

    def test_sweep_disagreement_in_both_completion_orders(self):
        lines = {}
        for first in (ASTRA, FABLE):
            with self.subTest(first=first):
                self.fresh()
                evidence = exercise(self.lab, first)
                self.assertEqual([a["agent"] for a in evidence["comparison"]],
                                 ["codex-astra", "claude-fable"])
                lines[first] = comparison(self.lab.windows[-1].transcript)
                self.assertEqual([a["cost_rating"] for a in evidence["round"]["agents"]], ["high"] * 2)
                transcript = iter(self.lab.public_transcript().splitlines())
                guide = (HERE / "perspectives-92/README.md").read_text()
                excerpts = guide.split("```text\n")[1:]
                self.assertEqual(len(excerpts), 2)
                for excerpt in excerpts:
                    for line in excerpt.split("\n```")[0].splitlines():
                        self.assertIn(line, transcript)
        self.assertEqual(lines[ASTRA], lines[FABLE])

    def test_third_agent_queues_for_the_same_input_under_the_original_deadline(self):
        lab = self.lab
        window = self.settle()
        lab.hold(SOL, ASTRA, FABLE)
        prompt = ask(window, "all")
        for marker in ("3 independent responses requested · up to 3 model calls",
                       "1 low-cost call · 2 high-cost calls · up to 2 at once · 300 seconds shared"):
            self.assertIn(marker, prompt)
        start(window, prompt)
        lab.ready(SOL, ASTRA)
        self.assertIn("claude-fable · queued", window.enter("l"))
        admitted = rounds(lab, self.proposal)[0][1]
        self.assertEqual(admitted["deadline_ms"], admitted["accepted_ms"] + 300_000)
        self.assertEqual(len(admitted["attempts"]), 2)
        # The queued agent has not even checked its login.
        self.assertEqual(self.spent(), (2, 0))
        lab.release(ASTRA)
        lab.ready(FABLE)
        self.assertEqual(attempts(lab, self.proposal), [1])
        self.assertEqual(self.spent(), (3, 1))
        lab.release(FABLE)
        until(lambda: attempts(lab, self.proposal) == [1, 2])
        self.assertNotIn("may dominate", window.enter("l", "codex-sol · asked"))
        lab.release(SOL)
        record = finished(lab, self.proposal)
        for key in ("deadline_ms", "accepted_ms", "inputs", "grant", "stamp"):
            self.assertEqual(record[key], admitted[key])
        check_inputs(lab, record, self.offset)
        shown = window.enter("l", "3 of 3 replies · 1 answered unknown · cause unresolved")
        places = [shown.index(f"\n{name} · ") for name in MODELS]
        self.assertEqual(places, sorted(places))
        self.assertIn("codex-sol · unknown · No per-thread samples", shown)
        self.assertEqual(sorted(self.asked()), sorted((SOL, ASTRA, FABLE)))
        self.assertEqual(self.spent(), (3, 1))

    def test_subset_unknown_rating_and_an_omitted_limit(self):
        lab = self.lab
        window = self.settle()
        self.edit('model = "gpt-6.2-sol"\ncost = "low"\n', 'model = "gpt-6.2-sol"\n')
        self.edit("max_parallel = 2\n", "")
        prompt = ask(window, "1 3")
        self.assertIn("1 high-cost call · 1 call with unknown cost rating · up to 1 at once", prompt)
        self.assertIn("  [ ] codex-astra", prompt)
        lab.hold(SOL, FABLE)
        start(window, prompt)
        lab.ready(SOL)
        self.assertEqual(self.spent(), (1, 0))
        lab.release(SOL)
        lab.ready(FABLE)
        lab.release(FABLE)
        finished(lab, self.proposal)
        self.assertEqual(self.asked(), [SOL, FABLE])
        window.enter("l", "2 of 2 replies")
        window.enter("history", "codex-sol · Codex · gpt-6.2-sol · cost rating unknown")
        prompt = ask(window, "codex-astra")
        self.assertIn("1 independent response requested · up to 1 model call\n", prompt)
        self.assertIn("Perspectives 2 on plan v1", prompt)
        start(window, prompt)
        record = finished(lab, self.proposal, 2)
        self.assertEqual(len(record["attempts"]), 1)
        self.assertEqual(self.asked(), [SOL, FABLE, ASTRA])
        window.enter("l", "1 of 1 reply · cause unresolved")
        window.enter("perspectives 1", "2 of 2 replies")

    def test_no_browsing_refusal_or_stale_grant_starts_a_process(self):
        lab = self.lab
        window = self.settle()
        window.enter("perspectives", "Enter alone cancels")
        window.enter("", "No request sent")
        for refused in ("4", "0", "2 2", "2 codex-astra", "claude-opus", "all 1"):
            window.enter("perspectives", "Enter alone cancels")
            window.enter(QUESTION, "Research pool")
            window.enter(refused, "Not chosen")
            window.enter("", "No request sent")

        # Inspection replaces the code. The earlier one then cancels.
        prompt = ask(window, "2 3")
        inspected = window.enter("i", "Exact stdin for every selected agent")
        self.assertNotEqual(code(prompt, "authorize this round"), code(inspected, "authorize this round"))
        window.enter(code(prompt, "authorize this round"), "No request sent")

        for old, new in (
            ('cost = "high"', 'cost = "medium"'),
            ("max_parallel = 2", "max_parallel = 1"),
            ('"codex-astra", "claude-fable"]', '"claude-fable", "codex-astra"]'),
            ("max_elapsed_seconds = 300", "max_elapsed_seconds = 299"),
            ('model = "claude-fable-5"', 'model = "claude-opus-4-6"'),
        ):
            with self.subTest(changed=new):
                lab.pooled()
                prompt = ask(window, "2 3")
                self.edit(old, new)
                window.enter(code(prompt, "authorize this round"), "Request a fresh preview")
        lab.pooled()
        self.edit("[agents.codex-astra]\n", "[agents.codex-astra]\n# A private remark.\n")
        self.assertIn("medium", self.repriced(window))

        # An agent that cannot start is shown, and `all` never drops it.
        (lab.bin / "claude").chmod(0o600)
        window.enter("perspectives", "Enter alone cancels")
        self.assertIn("unavailable · ", window.enter(QUESTION, "Research pool"))
        window.enter("all", "Nothing was dropped")
        self.assertIn("up to 2 model calls", window.enter("1 2", "to authorize this round"))
        window.enter("", "No request sent")
        (lab.bin / "claude").chmod(0o700)

        self.assertEqual(rounds(lab, self.proposal), [])
        self.assertEqual(self.spent(), (0, 0))
        self.assertEqual(events(lab, self.proposal), self.history)

    def repriced(self, window):
        """A fresh preview shows the rating the operator has now."""
        self.edit('cost = "high"', 'cost = "medium"')
        prompt = ask(window, "2")
        window.enter("", "No request sent")
        return prompt

    def shared(self):
        """One imported draft with a settled plan, open in two terminals."""
        lab = self.lab
        lab.pooled(unrated)
        (lab.project / "shared.toml").write_text(SHARED)
        first = lab.open()
        draft = draft_id(first.enter("/open ./shared.toml", "New draft saved"))
        first.grant(first.preview())
        self.proposal = lab.assessed(draft)["inputs"]["id"]
        self.offset, self.checks = len(lab.calls()), len(lab.checks())
        self.history = events(lab, self.proposal)
        window_at(first)
        second = lab.open(lab.empty)
        second.enter(draft, "Draft")
        return first, second

    def pick(self, window):
        window.enter("perspectives", "Enter alone cancels")
        self.assertIn(OPUS, window.enter(QUESTION, "Research pool"))

    def restore(self, window):
        window.enter("agents", "Change research pool")
        window.enter("restore", "Copy these defaults")
        window.enter("1", "Back to draft")

    def nothing_ran(self):
        self.assertEqual(self.spent(), (0, 0))
        self.assertEqual(rounds(self.lab, self.proposal), [])
        self.assertEqual(events(self.lab, self.proposal), self.history)

    def test_a_restore_while_choosing_never_authorizes_another_model(self):
        lab = self.lab
        first, second = self.shared()
        self.pick(first)
        # The other terminal commits before this answer. Every rating is
        # unknown, so no total can reveal that the model moved.
        self.restore(second)
        shown = first.enter("critic", "Research pool")
        self.assertIn("Your answer was not used. No request sent.", shown)
        self.assertIn(f"  critic · Claude Code · {OPUS} · cost unknown → "
                      f"Claude Code · {FABLE} · cost unknown", shown)
        self.assertNotIn("to authorize", shown)
        self.nothing_ran()

        # The slot is free, and only a new choice and code start one call.
        prompt = first.enter("critic", "1 independent response requested")
        self.assertIn(f"  [x] critic     Claude Code · {FABLE} · cost unknown", prompt)
        self.assertNotIn(OPUS, prompt)
        self.nothing_ran()
        inspected = first.enter("i", "Exact stdin for every selected agent")
        self.assertIn(f"  critic · Claude Code · {FABLE}", inspected)
        start(first, inspected)
        record = finished(lab, self.proposal)
        self.assertEqual((self.asked(), self.spent()), ([FABLE], (1, 1)))
        self.assertEqual(len(record["attempts"]), 1)
        self.assertEqual(events(lab, self.proposal), self.history)
        first.enter("l", "1 of 1 reply · cause unresolved · plan v1 unchanged")

    def test_a_number_or_all_never_carries_into_a_reordered_or_larger_pool(self):
        first, second = self.shared()
        mine = lambda text: unrated(text).replace(FABLE, OPUS)
        for answer, pool, change in (
            ("1", '["codex-sol", "critic"]', "  order · critic, codex-sol → codex-sol, critic"),
            ("all", '["codex-sol", "critic", "codex-astra"]',
             f"  codex-astra · added · Codex · {ASTRA} · reasoning effort high · cost unknown"),
        ):
            with self.subTest(answer=answer):
                # Only the draft moves once the picker is on screen.
                self.lab.pooled(lambda text: mine(text).replace('["critic", "codex-sol"]', pool))
                self.pick(first)
                self.restore(second)
                shown = first.enter(answer, "Your answer was not used")
                self.assertIn(change, shown)
                self.assertNotIn("to authorize", shown)
                first.enter("", "No request sent")
        self.nothing_ran()

    def test_a_rating_or_limit_never_moves_under_an_answer(self):
        window = self.settle()
        for old, new, change in (
            ('cost = "low"', 'cost = "high"',
             f"  codex-sol · Codex · {SOL} · cost low → Codex · {SOL} · cost high"),
            ("max_parallel = 2", "max_parallel = 1", "  up to 2 at once → 1"),
            ("max_elapsed_seconds = 300", "max_elapsed_seconds = 299", "The listed agents look the same"),
        ):
            with self.subTest(changed=new):
                self.lab.pooled()
                window.enter("perspectives", "Enter alone cancels")
                window.enter(QUESTION, "Research pool")
                self.edit(old, new)
                shown = window.enter("codex-sol", "Your answer was not used")
                self.assertIn(change, shown)
                self.assertIn("Type numbers or names, or all.", shown)
                self.assertNotIn("to authorize", shown)
                window.enter("", "No request sent")
        self.nothing_ran()

    def test_a_stale_window_cannot_reuse_or_enlarge_a_round(self):
        lab = self.lab
        window = self.settle()
        stale = ask(window, "2")
        other = self.reopen()
        start(other, ask(other, "3"))
        finished(lab, self.proposal)
        window.enter(code(stale, "authorize this round"), "changed")
        self.assertEqual(self.asked(), [FABLE])
        self.assertEqual(len(rounds(lab, self.proposal)), 1)
        # A review call and a round share one execution slot.
        lab.hold(ASTRA)
        start(window, ask(window, "2"))
        lab.ready(ASTRA)
        for verb in ("ask", "change", "perspectives"):
            window.enter(verb, "pending")
        self.assertNotEqual(lab.daemon("stop").returncode, 0)
        lab.release(ASTRA)
        finished(lab, self.proposal, 2)
        self.assertEqual(self.asked(), [FABLE, ASTRA])

    def test_one_failure_or_bad_reference_never_hides_or_counts_for_a_peer(self):
        lab = self.lab
        window = self.settle()
        lab.mode("fail-perspective", SOL)
        lab.mode("fabricated", ASTRA)
        start(window, ask(window, "all"))
        record = finished(lab, self.proposal)
        done = [a["completion"] for a in record["attempts"]]
        self.assertEqual([d["validation"] for d in done], ["failed", "invalid_reply", "hypothesis"])
        shown = window.enter("l", "1 of 3 replies · incomplete coverage · cause unresolved")
        self.assertIn("codex-sol · provider attempt failed", shown)
        self.assertIn("codex-astra · invalid reply or citation", shown)
        self.assertIn("Tree construction may dominate", shown)
        self.assertNotIn("Coordinator polling", shown)
        details = window.enter("perspectives 1", "Potentially billed 3")
        self.assertIn("exit 3", details)
        self.assertIn("observed model unknown", details)
        # Nothing was retried or handed to another agent.
        self.assertEqual(sorted(self.asked()), sorted((SOL, ASTRA, FABLE)))
        self.assertEqual(events(lab, self.proposal), self.history)

    def test_a_brief_quote_never_replaces_a_source(self):
        lab = self.lab
        window = self.settle()
        lab.mode("brief-quote", ASTRA)
        lab.mode("brief-and-source", FABLE)
        prompt = ask(window, "2 3")
        self.assertIn("Basis · selected excerpts. A hypothesis must quote them.", prompt)
        start(window, prompt)
        record = finished(lab, self.proposal)
        self.assertEqual([a["completion"]["validation"] for a in record["attempts"]], ["invalid_reply"] * 2)
        window.enter("l", "0 of 2 replies · incomplete coverage · cause unresolved")

    def reported(self, scope="b", context=REPORT):
        """A settled plan that rests on the researcher's account alone."""
        lab = self.lab
        directory = lab.project
        if scope == "d":
            # The inventory has one file and the planner selects none.
            directory = lab.base / "unrelated"
            directory.mkdir()
            (directory / "README.md").write_text("UNSELECTED")
        window = lab.open(directory)
        draft = window.draft(SCAN)
        if context:
            window.enter("c", "Add context")
            window.enter(context, "Draft saved locally")
        window.grant(window.preview(scope))
        record = lab.assessed(draft)
        self.assertEqual(record["selected"], [])
        self.assertEqual([c["role"] for c in lab.calls()][:-2], ["select"] * (scope == "d"))
        self.proposal = record["inputs"]["id"]
        self.offset, self.checks = len(lab.calls()), len(lab.checks())
        self.history = events(lab, self.proposal)
        return window_at(window)

    def test_a_brief_without_excerpts_supports_hypotheses_and_replays_offline(self):
        for scope, context in (("b", REPORT), ("b", None), ("d", REPORT), ("d", None)):
            with self.subTest(scope=scope, context=context):
                self.fresh()
                lab = self.lab
                window = self.reported(scope, context)
                field = "context" if context else "question"
                prompt = ask(window, "all", ASIDE)
                self.assertIn("Basis · researcher-provided brief. No excerpts were selected", prompt)
                self.assertIn("question or context." if context else "It has no context.", prompt)
                self.assertNotIn("selected excerpts", prompt)
                self.assertEqual(self.spent(), (0, 0))
                start(window, prompt)
                record = finished(lab, self.proposal)
                request = check_inputs(lab, record, self.offset)
                self.assertEqual((request["excerpts"], request["question"]), ([], ASIDE))
                self.assertEqual([a["completion"]["validation"] for a in record["attempts"]],
                                 ["unknown", "hypothesis", "hypothesis"])
                self.assertEqual(sorted(self.asked()), sorted((SOL, ASTRA, FABLE)))
                shown = window.enter("l", "3 of 3 replies · 1 answered unknown · cause unresolved")
                self.assertIn("Basis · researcher-provided brief. No source or measurement was quoted.", shown)
                details = window.enter("perspectives 1", "It does not show that it is true.")
                self.assertEqual(details.count(f"Checked quote · researcher-provided {field}"), 2)
                self.assertEqual(events(lab, self.proposal), self.history)
                window.close()

                lab.stop()
                lab.config.unlink()
                shutil.rmtree(lab.bin)
                shutil.rmtree(lab.project)
                offline = lab.open(lab.empty, ("--review", self.proposal))
                self.assertEqual(offline.enter("perspectives 1"), details)
                self.assertEqual(self.spent(), (3, 1))
                if (scope, context) == ("b", REPORT):
                    self.guide(HERE.parents[1] / "docs/questions.md", "› What could explain the difference?")

    def guide(self, path, start):
        """A published transcript is a subset of this session, in order."""
        transcript = iter(self.lab.public_transcript().splitlines())
        blocks = [b.split("\n```")[0] for b in path.read_text().split("```text\n")[1:]]
        excerpt, = (b for b in blocks if start in b)
        for line in excerpt.splitlines():
            self.assertIn(line, transcript)

    def test_an_unsupported_brief_quote_never_counts(self):
        lab = self.lab
        window = self.reported()
        for number, modes, expected in (
            (1, ("wrong-field", "fabricated", "source-id"), ["invalid_reply"] * 3),
            (2, ("round-question", "ok", "unknown"), ["invalid_reply", "hypothesis", "unknown"]),
        ):
            for model, mode in zip((SOL, ASTRA, FABLE), modes):
                lab.mode(mode, model)
            start(window, ask(window, "all", ASIDE))
            record = finished(lab, self.proposal, number)
            self.assertEqual([a["completion"]["validation"] for a in record["attempts"]], expected)
            window.enter("l", ("0 of 3 replies · incomplete coverage",
                               "2 of 3 replies · 1 answered unknown · incomplete coverage")[number - 1])
        self.assertIn("codex-sol · invalid reply or citation", window.enter("perspectives 1", "0 of 3 replies"))
        # Nothing was retried, corrected or handed to another agent.
        self.assertEqual(self.spent(), (6, 2))
        self.assertEqual(events(lab, self.proposal), self.history)

    def test_a_refused_login_is_not_a_potentially_billed_call(self):
        lab = self.lab
        window = self.settle()
        lab.mode(f"deny-check-{self.checks + 1}", "claude")
        start(window, ask(window, "2 3"))
        record = finished(lab, self.proposal)
        self.assertIsNone(record["attempts"][1]["sent_ms"])
        self.assertIsNotNone(record["attempts"][0]["sent_ms"])
        self.assertEqual(self.spent(), (1, 1))
        window.enter("l", "claude-fable · stopped before the prompt was sent")
        shown = window.enter("perspectives 1", "1 of 2 replies · incomplete coverage")
        self.assertIn("claude-fable · stopped before the prompt was sent", shown)
        self.assertIn("Potentially billed 1 · stopped before sending 1 · not started 0", shown)
        self.assertNotIn("PRIVATE", shown)

    def test_detached_round_is_cancelled_with_an_agent_still_queued(self):
        lab = self.lab
        window = self.settle()
        lab.hold(ASTRA, FABLE)
        start(window, ask(window, "all"))
        lab.ready(ASTRA, FABLE)
        window.close()
        # Sol answered first. The owner keeps working without a client.
        self.assertEqual(attempts(lab, self.proposal), [0])
        self.assertEqual(self.spent(), (3, 1))
        back = self.reopen()
        back.enter("x", "Cancellation recorded")
        record = finished(lab, self.proposal)
        self.assertEqual(record["stop"], "cancelled")
        shown = back.enter("l", "1 of 3 replies · 1 answered unknown · incomplete coverage · cancelled")
        self.assertIn("codex-sol · unknown", shown)

        # With both slots busy, the third agent never starts.
        lab.hold(SOL, ASTRA)
        start(back, ask(back, "all"))
        lab.ready(ASTRA, SOL)
        back.enter("x", "Cancellation recorded")
        record = finished(lab, self.proposal, 2)
        self.assertEqual(len(record["attempts"]), 2)
        back.enter("l", "claude-fable · not started")
        shown = back.enter("perspectives 2", "0 of 3 replies · incomplete coverage · cancelled")
        self.assertIn("claude-fable · not started", shown)
        self.assertIn("Potentially billed 2 · stopped before sending 0 · not started 1", shown)
        self.assertEqual(self.spent(), (5, 1))

    def test_the_shared_deadline_stops_the_queue(self):
        lab = self.lab
        window = self.settle()
        self.edit("max_elapsed_seconds = 300", "max_elapsed_seconds = 2")
        self.edit("max_parallel = 2", "max_parallel = 1")
        lab.hold(ASTRA)
        prompt = ask(window, "all")
        self.assertIn("up to 1 at once · 2 seconds shared", prompt)
        start(window, prompt)
        record = finished(lab, self.proposal)
        self.assertEqual(record["stop"], "expired")
        self.assertEqual(record["deadline_ms"], record["accepted_ms"] + 2000)
        self.assertEqual(record["attempts"][1]["completion"]["status"], "timeout")
        shown = window.enter("l", "1 of 3 replies · 1 answered unknown · incomplete coverage · deadline expired")
        self.assertIn("claude-fable · not started", shown)
        self.assertEqual(self.asked(), [SOL, ASTRA])

    def test_changed_settings_stop_a_queued_agent_before_it_starts(self):
        lab = self.lab
        window = self.settle()
        self.edit("max_parallel = 2", "max_parallel = 1")
        lab.hold(ASTRA)
        start(window, ask(window, "2 3"))
        lab.ready(ASTRA)
        self.edit('model = "claude-fable-5"', 'model = "claude-opus-4-6"')
        lab.release(ASTRA)
        record = finished(lab, self.proposal)
        self.assertIsNone(record["attempts"][1]["sent_ms"])
        self.assertEqual((self.asked(), self.spent()), ([ASTRA], (1, 0)))
        window.enter("l", "1 of 2 replies · incomplete coverage")
        window.enter("perspectives 1", "Potentially billed 1 · stopped before sending 1")

    def test_owner_loss_keeps_the_answer_and_never_dispatches_again(self):
        lab = self.lab
        self.edit("max_parallel = 2\n", "")
        with owner(lab):
            window = self.settle()
            lab.hold(ASTRA)
            prompt = ask(window, "codex-sol codex-astra claude-fable")
            start(window, prompt)
            lab.ready(ASTRA)
            window.close()
        back = self.reopen()
        self.assertIn("codex-sol · unknown · No per-thread samples", back.transcript)
        shown = back.enter("perspectives 1", "1 of 3 replies")
        self.assertIn("codex-astra · owner lost or cleanup uncertain", shown)
        self.assertIn("claude-fable · not started", shown)
        self.assertIn("Potentially billed 2 · stopped before sending 0 · not started 1", shown)
        back.enter("perspectives", "pending")

        # A new owner starts nothing, for this draft or another.
        other = lab.open(lab.empty)
        other.draft("Another question?")
        other.enter(code(other.preview("b")), "holds the execution slot")
        self.assertEqual(self.spent(), (2, 0))
        lab.release(ASTRA)
        self.orphaned()
        prompt = back.enter("a", "Nothing is retried")
        back.enter(code(prompt, "record"), "Accounting recorded")
        record = finished(lab, self.proposal)
        self.assertEqual((record["stop"], len(record["attempts"])), ("accounted", 2))
        self.assertIsNone(record["attempts"][1]["completion"])
        shown = back.enter("perspectives 1", "codex-astra · accounted for")
        self.assertIn("codex-sol · unknown", shown)
        self.assertIn("Elapsed time, observed model and usage unknown", shown)
        self.assertEqual((self.asked(), self.spent()), ([SOL, ASTRA], (2, 0)))
        # Only a new question with its own consent spends another call.
        lab.mode("ok", ASTRA)
        start(back, ask(back, "2"))
        finished(lab, self.proposal, 2)
        self.assertEqual(self.asked(), [SOL, ASTRA, ASTRA])

    def test_answers_change_no_plan_assessment_approval_or_call_limit(self):
        lab = self.lab
        window = self.settle()
        confirm(window)
        approved = events(lab, self.proposal)
        start(window, ask(window, "all"))
        finished(lab, self.proposal)
        shown = window.enter("l", "Plan v1 · approved")
        self.assertIn("plan v1 unchanged", shown)
        self.assertEqual(events(lab, self.proposal), approved)
        self.assertEqual(self.spent(), (3, 1))
        window.enter("change", "withdraw the approval")
        confirm(window, "withdraw")
        prompt = preview(window, "change", CHANGE)
        self.assertIn("up to 2 read-only calls", prompt)
        self.assertIn("codex-sol · Codex · gpt-6.2-sol · cost rating low", prompt)
        submit(window, prompt)
        history = settled(lab, self.proposal, 8)
        assessment(history, 6, history[4]["entry"]["intent"], "supported")
        self.assertEqual(self.spent(), (5, 2))
        # No reply travels to the planner or the reviewer.
        for request in lab.calls()[-2:]:
            self.assertNotIn("may dominate", json.dumps(request))
            self.assertNotIn("per-thread samples were supplied", json.dumps(request))
        shown = window.enter("l", "Perspectives 1 on plan v1 · the plan is now v2")
        self.assertIn("Plan v2 · Methodology reviewed", shown)
        start(window, ask(window, "2"))
        record = finished(lab, self.proposal, 2)
        self.assertEqual(record["stamp"]["revision"], 2)

    def test_an_assessment_blocker_survives_agreement(self):
        lab = self.lab
        lab.mode("causal")
        window, record = planned(lab)
        proposal = record["inputs"]["id"]
        window.enter("l", "Revision needed")
        start(window, ask(window, "2 3"))
        finished(lab, proposal)
        window.enter("l", "Revision needed")
        window.enter("approve", "Methodology review blocks approval")

    def save(self, window, name):
        window.enter("", "Save a reusable copy")
        window.enter("m", "Name the")
        prompt = window.enter(name, "will contain")
        window.send("y")
        self.assertEqual(window.child.wait(timeout=10), 0)
        for private in ("cost", "Routine exploration", "scheduling", "hidden assumptions"):
            self.assertNotIn(private, prompt)
        path = self.lab.home / "investigations" / f"{name}.toml"
        return path, tomllib.loads(path.read_text())

    def test_saved_pool_survives_global_edits_and_ratings_follow_matches(self):
        lab = self.lab
        window = lab.open()
        window.draft()
        path, data = self.save(window, "pooled")
        original = path.read_bytes()
        self.assertEqual(data["roles"]["research_pool"], "research")
        self.assertEqual(data["pools"], {"research": {
            "agents": ["codex-sol", "codex-astra", "claude-fable"], "max_parallel": 2}})
        self.assertEqual(data["agents"]["codex-astra"], {
            "provider": "codex", "model": "gpt-6.3-astra", "options": {"reasoning_effort": "high"}})

        # The global pool shrinks and slows, and one name gets a new model.
        self.edit('agents = ["codex-sol", "codex-astra", "claude-fable"]', 'agents = ["codex-sol"]')
        self.edit("max_parallel = 2", "max_parallel = 1")
        self.edit("gpt-6.3-astra", "gpt-6.2-astra")
        window = lab.open()
        draft = draft_id(window.enter("/open pooled", "New draft saved"))
        window.enter("c", "Add context")
        window.enter("Keep identity and automount checks.", "Draft saved locally")
        window.grant(window.preview())
        self.proposal = lab.assessed(draft)["inputs"]["id"]
        self.offset, self.checks = len(lab.calls()), len(lab.checks())
        prompt = ask(window_at(window), "all")
        self.assertIn("codex-astra   Codex · gpt-6.3-astra · reasoning effort high · cost unknown", prompt)
        self.assertIn(
            "1 low-cost call · 1 high-cost call · 1 call with unknown cost rating · up to 1 at once", prompt)
        self.assertNotIn("gpt-6.2-astra", prompt)
        start(window, prompt)
        finished(lab, self.proposal)
        self.assertEqual(self.asked(), [SOL, ASTRA, FABLE])
        self.assertEqual(path.read_bytes(), original)

    def test_pool_choice_uses_the_existing_save_scopes(self):
        lab = self.lab
        lab.pooled(lambda text: text + '\n[pools.second]\nagents = ["claude-fable", "codex-sol"]\n')
        before = lab.config.read_text()
        window = self.settle()
        window.enter("perspectives", "Enter alone cancels")
        pools = window.enter(QUESTION, "Choose a research pool")
        self.assertNotIn("to authorize", pools)
        self.assertIn("claude-fable · Claude Code · claude-fable-5 · cost rating high", pools)
        window.enter("second", "Preferences only. No calls or file exports.")
        self.assertIn("up to 1 at once", window.enter("2", "Research pool · second"))
        self.assertEqual(lab.config.read_text(), before)
        prompt = window.enter("all", "2 independent responses requested")
        self.assertLess(prompt.index("[x] claude-fable"), prompt.index("[x] codex-sol"))
        window.enter("agents", "Change research pool")
        window.enter("3", "Choose a research pool")
        window.enter("research", "remember")
        self.assertIn("up to 2 at once", window.enter("1", "Research pool · research"))
        window.enter("", "No request sent")
        saved = tomllib.loads(lab.config.read_text())
        self.assertEqual(saved["roles"]["research_pool"], "research")
        self.assertEqual(saved["pools"], tomllib.loads(before)["pools"])
        self.assertIn("# Offline example.", lab.config.read_text())
        self.assertEqual(self.spent(), (0, 0))

    def test_no_pool_explains_setup_without_changing_other_prompts(self):
        lab = self.lab
        lab.pooled(lambda text: re.sub(r"\[pools.research\]\n.*\n.*\n\n", "", text))
        self.assertNotIn("pools", lab.config.read_text())
        window = self.settle()
        window.enter("perspectives", "Enter alone cancels")
        shown = window.enter(QUESTION)
        self.assertIn("[pools.NAME]", shown)
        self.assertEqual(self.spent(), (0, 0))

    def test_invalid_pools_stop_before_any_choice(self):
        lab = self.lab
        window = self.settle()
        good = 'agents = ["codex-sol", "codex-astra", "claude-fable"]'
        for bad, reason in (
            ("agents = []", "list at least one agent"),
            ('agents = ["codex-sol", "private-missing-member"]', "member 2 is not in [agents]"),
            ('agents = ["codex-sol", "codex-sol"]', "codex-sol"),
        ):
            with self.subTest(pool=bad):
                lab.pooled()
                self.edit(good, bad)
                window.enter("perspectives", "Enter alone cancels")
                shown = window.enter(QUESTION, "Perspectives unavailable")
                self.assertIn(reason, shown)
                self.assertNotIn("private-missing-member", shown)
        lab.pooled()
        self.edit("max_parallel = 2", "max_parallel = 0")
        window.enter("perspectives", "Enter alone cancels")
        window.enter(QUESTION, "Perspectives unavailable")
        lab.pooled(lambda text: text.replace(good, 'agents = ["codex-sol", "alias"]')
                   + '\n[agents.alias]\nprovider = "codex"\nmodel = "gpt-6.2-sol"\ncost = "high"\n')
        window.enter("perspectives", "Enter alone cancels")
        self.assertIn("alias", window.enter(QUESTION, "Perspectives unavailable"))
        self.assertEqual(self.spent(), (0, 0))


def window_at(window):
    """Open the settled plan from its draft menu."""
    window.enter("l", "Type review to open")
    window.enter("review", "Ready for your decision")
    return window


if __name__ == "__main__":
    BINARY = Path(sys.argv.pop(1)).resolve(strict=True)
    unittest.main(verbosity=2)
