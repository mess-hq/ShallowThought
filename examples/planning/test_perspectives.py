"""Offline acceptance of research pools, visible costs and concurrent rounds."""

import json
import re
import shutil
import sys
import tomllib
import unittest
from pathlib import Path

import question_caller
from accounting import check_older_receipt, check_without_parent
from client import account
from perspectives import (
    ASTRA, FABLE, MODELS, QUESTION, SOL, ask, attempts, check_inputs, comparison,
    exercise, finished, rounds, start,
)
from review import CHANGE, assessment, events, planned, preview, settled, submit
from fixture import CONTEXT, HERE, Lab, until
from fixture import QUESTION as SWEEP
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
        client, record = planned(self.lab)
        self.plan = record
        self.proposal = record["inputs"]["id"]
        self.offset = len(self.lab.calls())
        self.checks = len(self.lab.checks())
        self.history = events(self.lab, self.proposal)
        client.reload("Ready for your decision")
        return client

    def spent(self):
        lab = self.lab
        return len(lab.calls()) - self.offset, len(lab.checks()) - self.checks

    def asked(self):
        return [model for _, model in self.lab.recipients()[self.offset:]]

    def reopen(self):
        return self.lab.open(self.lab.empty, review=True, saved=self.proposal)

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
                lines[first] = comparison(self.lab.reader(self.lab.clients[-1].proposal).view("perspectives", number=1))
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
        client = self.settle()
        lab.hold(SOL, ASTRA, FABLE)
        prompt = ask(client, "all")
        for marker in ("3 independent responses requested · up to 3 model calls",
                       "1 low-cost call · 2 high-cost calls · up to 2 at once · 300 seconds shared"):
            self.assertIn(marker, prompt)
        start(client, prompt)
        lab.ready(SOL, ASTRA)
        self.assertIn("claude-fable · queued", client.reload())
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
        self.assertNotIn("may dominate", client.reload("codex-sol · asked"))
        lab.release(SOL)
        record = finished(lab, self.proposal)
        for key in ("deadline_ms", "accepted_ms", "inputs", "grant", "stamp"):
            self.assertEqual(record[key], admitted[key])
        check_inputs(lab, record, self.offset)
        shown = client.reload("3 of 3 replies · 1 answered unknown · cause unresolved")
        places = [shown.index(f"\n{name} · ") for name in MODELS]
        self.assertEqual(places, sorted(places))
        self.assertIn("codex-sol · unknown · No per-thread samples", shown)
        self.assertEqual(sorted(self.asked()), sorted((SOL, ASTRA, FABLE)))
        self.assertEqual(self.spent(), (3, 1))

    def test_subset_unknown_rating_and_an_omitted_limit(self):
        lab = self.lab
        client = self.settle()
        self.edit('model = "gpt-6.2-sol"\ncost = "low"\n', 'model = "gpt-6.2-sol"\n')
        self.edit("max_parallel = 2\n", "")
        prompt = ask(client, "1 3")
        self.assertIn("1 high-cost call · 1 call with unknown cost rating · up to 1 at once", prompt)
        self.assertIn("  [ ] codex-astra", prompt)
        lab.hold(SOL, FABLE)
        start(client, prompt)
        lab.ready(SOL)
        self.assertEqual(self.spent(), (1, 0))
        lab.release(SOL)
        lab.ready(FABLE)
        lab.release(FABLE)
        finished(lab, self.proposal)
        self.assertEqual(self.asked(), [SOL, FABLE])
        client.reload("2 of 2 replies")
        client.view("review", "codex-sol · Codex · gpt-6.2-sol · cost rating unknown")
        prompt = ask(client, "codex-astra")
        self.assertIn("1 independent response requested · up to 1 model call\n", prompt)
        self.assertIn("Perspectives 2 on plan v1", prompt)
        start(client, prompt)
        record = finished(lab, self.proposal, 2)
        self.assertEqual(len(record["attempts"]), 1)
        self.assertEqual(self.asked(), [SOL, FABLE, ASTRA])
        client.reload("1 of 1 reply · cause unresolved")
        client.view("perspectives", "2 of 2 replies", number=1)

    def test_no_browsing_refusal_or_stale_grant_starts_a_process(self):
        lab = self.lab
        client = self.settle()
        client.call("roster")
        client.discard()
        for refused in ("4", "0", "2 2", "2 codex-astra", "claude-opus", "all 1"):
            client.call("roster")
            reason = client.call("perspectives", question=QUESTION, agents=refused, error=True)
            self.assertRegex(reason, "listed twice|not in this pool")
            self.assertIsNone(client.pending)

        # Inspection retires the earlier preview.
        prompt = ask(client, "2 3")
        inspected = client.inspect("Exact stdin for every selected agent")
        self.assertNotEqual(prompt.handle, inspected.handle)
        client.commit(prompt, "stale or consumed", error=True)

        for old, new in (
            ('cost = "high"', 'cost = "medium"'),
            ("max_parallel = 2", "max_parallel = 1"),
            ('"codex-astra", "claude-fable"]', '"claude-fable", "codex-astra"]'),
            ("max_elapsed_seconds = 300", "max_elapsed_seconds = 299"),
            ('model = "claude-fable-5"', 'model = "claude-opus-4-6"'),
        ):
            with self.subTest(changed=new):
                lab.pooled()
                prompt = ask(client, "2 3")
                self.edit(old, new)
                client.commit(prompt, "Request a fresh preview", error=True)
        lab.pooled()
        self.edit("[agents.codex-astra]\n", "[agents.codex-astra]\n# A private remark.\n")
        self.assertIn("medium", self.repriced(client))

        # An agent that cannot start is shown, and `all` never drops it.
        (lab.bin / "claude").chmod(0o600)
        self.assertIn("unavailable · ", client.call("roster"))
        client.call("perspectives", "Nothing was dropped", question=QUESTION, agents="all", error=True)
        self.assertIn("up to 2 model calls", ask(client, "1 2"))
        client.discard()
        (lab.bin / "claude").chmod(0o700)

        self.assertEqual(rounds(lab, self.proposal), [])
        self.assertEqual(self.spent(), (0, 0))
        self.assertEqual(events(lab, self.proposal), self.history)

    def repriced(self, client):
        """A fresh preview shows the rating the operator has now."""
        self.edit('cost = "high"', 'cost = "medium"')
        prompt = ask(client, "2")
        client.discard()
        return prompt

    def shared(self):
        """One imported draft with a settled plan, open in two clients."""
        lab = self.lab
        lab.pooled(unrated)
        (lab.project / "shared.toml").write_text(SHARED)
        first = lab.open()
        first.import_file("./shared.toml")
        draft = first.draft_id
        first.grant(first.preview())
        self.proposal = lab.assessed(draft)["inputs"]["id"]
        self.offset, self.checks = len(lab.calls()), len(lab.checks())
        self.history = events(lab, self.proposal)
        window_at(first)
        second = lab.open(lab.empty)
        second.load(draft, "Draft")
        return first, second

    def pick(self, client):
        self.assertIn(OPUS, client.call("roster", "Research pool"))

    def restore(self, client):
        client.commit(client.settings(restore=True))

    def nothing_ran(self):
        self.assertEqual(self.spent(), (0, 0))
        self.assertEqual(rounds(self.lab, self.proposal), [])
        self.assertEqual(events(self.lab, self.proposal), self.history)

    def test_a_restore_while_choosing_never_authorizes_another_model(self):
        lab = self.lab
        first, second = self.shared()
        self.pick(first)
        # The other client commits before this answer. Every rating is
        # unknown, so no total can reveal that the model moved.
        self.restore(second)
        shown = first.call("perspectives", question=QUESTION, agents="critic", error=True)
        self.assertIn("Your answer was not used. No request sent.", shown)
        self.assertIn(f"  critic · Claude Code · {OPUS} · cost unknown → "
                      f"Claude Code · {FABLE} · cost unknown", shown)
        self.assertNotIn("to authorize", shown)
        self.nothing_ran()

        # The slot is free, and only a new choice and grant start one call.
        prompt = ask(first, "critic")
        self.assertIn("1 independent response requested", prompt)
        self.assertIn(f"  [x] critic     Claude Code · {FABLE} · cost unknown", prompt)
        self.assertNotIn(OPUS, prompt)
        self.nothing_ran()
        inspected = first.inspect("Exact stdin for every selected agent")
        self.assertIn(f"  critic · Claude Code · {FABLE}", inspected)
        start(first, inspected)
        record = finished(lab, self.proposal)
        self.assertEqual((self.asked(), self.spent()), ([FABLE], (1, 1)))
        self.assertEqual(len(record["attempts"]), 1)
        self.assertEqual(events(lab, self.proposal), self.history)
        first.reload("1 of 1 reply · cause unresolved · plan v1 unchanged")

    def test_a_number_or_all_never_carries_into_a_reordered_or_larger_pool(self):
        first, second = self.shared()
        mine = lambda text: unrated(text).replace(FABLE, OPUS)
        for answer, pool, change in (
            ("1", '["codex-sol", "critic"]', "  order · critic, codex-sol → codex-sol, critic"),
            ("all", '["codex-sol", "critic", "codex-astra"]',
             f"  codex-astra · added · Codex · {ASTRA} · reasoning effort high · cost unknown"),
        ):
            with self.subTest(answer=answer):
                # Only the draft changes after reading the roster.
                self.lab.pooled(lambda text: mine(text).replace('["critic", "codex-sol"]', pool))
                self.pick(first)
                self.restore(second)
                shown = first.call("perspectives", "Your answer was not used",
                                   question=QUESTION, agents=answer, error=True)
                self.assertIn(change, shown)
                self.assertNotIn("to authorize", shown)
                self.assertIsNone(first.pending)
        self.nothing_ran()

    def test_a_rating_or_limit_never_moves_under_an_answer(self):
        client = self.settle()
        for old, new, change in (
            ('cost = "low"', 'cost = "high"',
             f"  codex-sol · Codex · {SOL} · cost low → Codex · {SOL} · cost high"),
            ("max_parallel = 2", "max_parallel = 1", "  up to 2 at once → 1"),
            ("max_elapsed_seconds = 300", "max_elapsed_seconds = 299", "The listed agents look the same"),
        ):
            with self.subTest(changed=new):
                self.lab.pooled()
                client.call("roster")
                self.edit(old, new)
                shown = client.call("perspectives", "Your answer was not used",
                                    question=QUESTION, agents="codex-sol", error=True)
                self.assertIn(change, shown)
                self.assertIsNone(client.pending)
                self.assertIn("Research pool", client.call("roster"))
        self.nothing_ran()

    def test_a_stale_window_cannot_reuse_or_enlarge_a_round(self):
        lab = self.lab
        client = self.settle()
        stale = ask(client, "2")
        other = self.reopen()
        start(other, ask(other, "3"))
        finished(lab, self.proposal)
        client.commit(stale, "another round was saved", error=True)
        self.assertEqual(self.asked(), [FABLE])
        self.assertEqual(len(rounds(lab, self.proposal)), 1)
        client.reload()
        # A review call and a round share one execution slot.
        lab.hold(ASTRA)
        start(client, ask(client, "2"))
        lab.ready(ASTRA)
        client.reload()
        for role in ("ask", "change"):
            self.assertIn("pending", client.discuss(role, QUESTION, error=True))
        client.call("roster", "pending", error=True)
        self.assertNotEqual(lab.daemon("stop").returncode, 0)
        lab.release(ASTRA)
        finished(lab, self.proposal, 2)
        self.assertEqual(self.asked(), [FABLE, ASTRA])

    def test_one_failure_or_bad_reference_never_hides_or_counts_for_a_peer(self):
        lab = self.lab
        client = self.settle()
        lab.mode("fail-perspective", SOL)
        lab.mode("fabricated", ASTRA)
        start(client, ask(client, "all"))
        record = finished(lab, self.proposal)
        done = [a["completion"] for a in record["attempts"]]
        self.assertEqual([d["validation"] for d in done], ["failed", "invalid_reply", "hypothesis"])
        shown = client.reload("1 of 3 replies · incomplete coverage · cause unresolved")
        self.assertIn("codex-sol · provider attempt failed", shown)
        self.assertIn("codex-astra · invalid reply or citation", shown)
        self.assertIn("Tree construction may dominate", shown)
        self.assertNotIn("Coordinator polling", shown)
        details = client.view("perspectives", "Potentially billed 3", number=1)
        self.assertIn("exit 3", details)
        self.assertIn("observed model unknown", details)
        # Nothing was retried or handed to another agent.
        self.assertEqual(sorted(self.asked()), sorted((SOL, ASTRA, FABLE)))
        self.assertEqual(events(lab, self.proposal), self.history)

    def test_a_brief_quote_never_replaces_a_source(self):
        lab = self.lab
        client = self.settle()
        lab.mode("brief-quote", ASTRA)
        lab.mode("brief-and-source", FABLE)
        prompt = ask(client, "2 3")
        self.assertIn("Basis · selected excerpts. A hypothesis must quote them.", prompt)
        start(client, prompt)
        record = finished(lab, self.proposal)
        self.assertEqual([a["completion"]["validation"] for a in record["attempts"]], ["invalid_reply"] * 2)
        client.reload("0 of 2 replies · incomplete coverage · cause unresolved")

    def reported(self, inventory=False, context=REPORT):
        """A settled plan that rests on the researcher's account alone."""
        lab = self.lab
        directory = lab.project
        if inventory:
            # The inventory has one file and the planner selects none.
            directory = lab.base / "unrelated"
            directory.mkdir()
            (directory / "README.md").write_text("UNSELECTED")
        client = lab.open(directory)
        draft = client.create(SCAN)
        if context:
            client.save_edit({"add": context})
        client.grant(client.preview(inventory=inventory))
        record = lab.assessed(draft)
        self.assertEqual(record["selected"], [])
        self.assertEqual([c["role"] for c in lab.calls()][:-2], ["select"] * inventory)
        self.proposal = record["inputs"]["id"]
        self.offset, self.checks = len(lab.calls()), len(lab.checks())
        self.history = events(lab, self.proposal)
        return window_at(client)

    def test_a_brief_without_excerpts_supports_hypotheses_and_replays_offline(self):
        for inventory, context in ((False, REPORT), (False, None), (True, REPORT), (True, None)):
            with self.subTest(inventory=inventory, context=context):
                self.fresh()
                lab = self.lab
                client = self.reported(inventory, context)
                field = "context" if context else "question"
                prompt = ask(client, "all", ASIDE)
                self.assertIn("Basis · researcher-provided brief. No excerpts were selected", prompt)
                self.assertIn("question or context." if context else "It has no context.", prompt)
                self.assertNotIn("selected excerpts", prompt)
                self.assertEqual(self.spent(), (0, 0))
                start(client, prompt)
                record = finished(lab, self.proposal)
                request = check_inputs(lab, record, self.offset)
                self.assertEqual((request["excerpts"], request["question"]), ([], ASIDE))
                self.assertEqual([a["completion"]["validation"] for a in record["attempts"]],
                                 ["unknown", "hypothesis", "hypothesis"])
                self.assertEqual(sorted(self.asked()), sorted((SOL, ASTRA, FABLE)))
                shown = client.reload("3 of 3 replies · 1 answered unknown · cause unresolved")
                self.assertIn("Basis · researcher-provided brief. No source or measurement was quoted.", shown)
                details = client.view("perspectives", "It does not show that it is true.", number=1)
                self.assertEqual(details.count(f"Checked quote · researcher-provided {field}"), 2)
                self.assertEqual(events(lab, self.proposal), self.history)
                client.close()

                lab.stop()
                lab.config.unlink()
                shutil.rmtree(lab.bin)
                shutil.rmtree(lab.project)
                offline = lab.reader(self.proposal)
                self.assertEqual(offline.view("perspectives", number=1), details)
                self.assertEqual(self.spent(), (3, 1))
                if not inventory and context == REPORT:
                    self.guide(HERE.parents[1] / "docs/questions.md", "Basis · researcher-provided brief. No excerpts were selected")

    def guide(self, path, start):
        """A published transcript is a subset of this session, in order."""
        transcript = iter(self.lab.public_transcript().splitlines())
        blocks = [b.split("\n```")[0] for b in path.read_text().split("```text\n")[1:]]
        excerpt, = (b for b in blocks if start in b)
        for line in excerpt.splitlines():
            self.assertIn(line, transcript)

    def test_an_unsupported_brief_quote_never_counts(self):
        lab = self.lab
        client = self.reported()
        for number, modes, expected in (
            (1, ("wrong-field", "fabricated", "source-id"), ["invalid_reply"] * 3),
            (2, ("round-question", "ok", "unknown"), ["invalid_reply", "hypothesis", "unknown"]),
        ):
            for model, mode in zip((SOL, ASTRA, FABLE), modes):
                lab.mode(mode, model)
            start(client, ask(client, "all", ASIDE))
            record = finished(lab, self.proposal, number)
            self.assertEqual([a["completion"]["validation"] for a in record["attempts"]], expected)
            client.reload(("0 of 3 replies · incomplete coverage",
                               "2 of 3 replies · 1 answered unknown · incomplete coverage")[number - 1])
        self.assertIn("codex-sol · invalid reply or citation", client.view("perspectives", "0 of 3 replies", number=1))
        # Nothing was retried, corrected or handed to another agent.
        self.assertEqual(self.spent(), (6, 2))
        self.assertEqual(events(lab, self.proposal), self.history)

    def test_a_refused_login_is_not_a_potentially_billed_call(self):
        lab = self.lab
        client = self.settle()
        lab.mode(f"deny-check-{self.checks + 1}", "claude")
        start(client, ask(client, "2 3"))
        record = finished(lab, self.proposal)
        self.assertIsNone(record["attempts"][1]["sent_ms"])
        self.assertIsNotNone(record["attempts"][0]["sent_ms"])
        self.assertEqual(self.spent(), (1, 1))
        client.reload("claude-fable · stopped before the prompt was sent")
        shown = client.view("perspectives", "1 of 2 replies · incomplete coverage", number=1)
        self.assertIn("claude-fable · stopped before the prompt was sent", shown)
        self.assertIn("Potentially billed 1 · stopped before sending 1 · not started 0", shown)
        self.assertNotIn("PRIVATE", shown)

    def test_detached_round_is_cancelled_with_an_agent_still_queued(self):
        lab = self.lab
        client = self.settle()
        lab.hold(ASTRA, FABLE)
        start(client, ask(client, "all"))
        lab.ready(ASTRA, FABLE)
        client.close()
        # Sol answered first. The owner keeps working without a client.
        self.assertEqual(attempts(lab, self.proposal), [0])
        self.assertEqual(self.spent(), (3, 1))
        back = self.reopen()
        back.cancel()
        record = finished(lab, self.proposal)
        self.assertEqual(record["stop"], "cancelled")
        shown = back.reload("1 of 3 replies · 1 answered unknown · incomplete coverage · cancelled")
        self.assertIn("codex-sol · unknown", shown)

        # With both slots busy, the third agent never starts.
        lab.hold(SOL, ASTRA)
        held = start(back, ask(back, "all"))
        lab.ready(ASTRA, SOL)
        active = question_caller.read(lab.binary, self.proposal, cwd=lab.empty, env=lab.env)
        self.assertEqual((active["reason_code"], active["job_id"]), ("provider_pending", held))
        providers = active["providers"]
        job = providers["held"]
        self.assertEqual((job["id"], job["call_limit"], job["attempts"], job["receipts"], job["remaining_calls"]),
                         (held, 3, 2, 0, 1))
        self.assertEqual(providers["total"]["attempts"], self.offset + 5)
        self.assertEqual(providers["planning"]["attempts"], self.offset)
        self.assertIsNone(providers["total"]["input_tokens"])
        back.cancel()
        record = finished(lab, self.proposal, 2)
        self.assertEqual(len(record["attempts"]), 2)
        back.reload("claude-fable · not started")
        shown = back.view("perspectives", "0 of 3 replies · incomplete coverage · cancelled", number=2)
        self.assertIn("claude-fable · not started", shown)
        self.assertIn("Potentially billed 2 · stopped before sending 0 · not started 1", shown)
        self.assertEqual(self.spent(), (5, 1))

    def test_the_shared_deadline_stops_the_queue(self):
        lab = self.lab
        client = self.settle()
        self.edit("max_elapsed_seconds = 300", "max_elapsed_seconds = 2")
        self.edit("max_parallel = 2", "max_parallel = 1")
        lab.hold(ASTRA)
        prompt = ask(client, "all")
        self.assertIn("up to 1 at once · 2 seconds shared", prompt)
        start(client, prompt)
        record = finished(lab, self.proposal)
        self.assertEqual(record["stop"], "expired")
        self.assertEqual(record["deadline_ms"], record["accepted_ms"] + 2000)
        self.assertEqual(record["attempts"][1]["completion"]["status"], "timeout")
        shown = client.reload("1 of 3 replies · 1 answered unknown · incomplete coverage · deadline expired")
        self.assertIn("claude-fable · not started", shown)
        self.assertEqual(self.asked(), [SOL, ASTRA])

    def test_changed_settings_stop_a_queued_agent_before_it_starts(self):
        lab = self.lab
        client = self.settle()
        self.edit("max_parallel = 2", "max_parallel = 1")
        lab.hold(ASTRA)
        start(client, ask(client, "2 3"))
        lab.ready(ASTRA)
        self.edit('model = "claude-fable-5"', 'model = "claude-opus-4-6"')
        lab.release(ASTRA)
        record = finished(lab, self.proposal)
        self.assertIsNone(record["attempts"][1]["sent_ms"])
        self.assertEqual((self.asked(), self.spent()), ([ASTRA], (1, 0)))
        client.reload("1 of 2 replies · incomplete coverage")
        client.view("perspectives", "Potentially billed 1 · stopped before sending 1", number=1)

    def test_owner_loss_keeps_the_answer_and_never_dispatches_again(self):
        lab = self.lab
        self.edit("max_parallel = 2\n", "")
        with owner(lab):
            client = self.settle()
            lab.hold(ASTRA)
            prompt = ask(client, "codex-sol codex-astra claude-fable")
            start(client, prompt)
            lab.ready(ASTRA)
            client.close()
        back = self.reopen()
        self.assertIn("codex-sol · unknown · No per-thread samples", back.transcript)
        shown = back.view("perspectives", "1 of 3 replies", number=1)
        self.assertIn("codex-astra · owner lost or cleanup uncertain", shown)
        self.assertIn("claude-fable · not started", shown)
        self.assertIn("Potentially billed 2 · stopped before sending 0 · not started 1", shown)
        back.call("roster", "pending", error=True)

        # A new owner starts nothing, for this draft or another.
        other = lab.open(lab.empty)
        other.create("Another question?")
        other.commit(other.preview(inventory=False), "holds the execution slot", error=True)
        self.assertEqual(self.spent(), (2, 0))
        lab.release(ASTRA)
        self.orphaned()
        check_without_parent(lab, back.draft_id, self.proposal, back.lost())
        back.account(back.lost())
        record = finished(lab, self.proposal)
        self.assertEqual((record["stop"], len(record["attempts"])), ("accounted", 2))
        self.assertIsNone(record["attempts"][1]["completion"])
        check_older_receipt(lab, back.draft_id, self.proposal, record["inputs"]["id"])
        shown = back.view("perspectives", "codex-astra · accounted for", number=1)
        self.assertIn("codex-sol · unknown", shown)
        self.assertIn("Elapsed time, observed model and usage unknown", shown)
        self.assertEqual((self.asked(), self.spent()), ([SOL, ASTRA], (2, 0)))
        # Only a new question with its own consent spends another call.
        lab.mode("ok", ASTRA)
        start(back, ask(back, "2"))
        finished(lab, self.proposal, 2)
        self.assertEqual(self.asked(), [SOL, ASTRA, ASTRA])
        self.check_interrupted_replacement(back.draft_id, record["inputs"]["id"])

    def check_interrupted_replacement(self, draft, receipt):
        # An interrupted successor can open without the review index.
        # The intact predecessor then has no readable review view.
        lab = self.lab
        lab.stop()
        lab.mode("block-select", SOL)
        with owner(lab):
            client = lab.open(saved=draft)
            replacement = client.grant(client.preview())
            lab.ready(SOL)
        lab.release(SOL)
        self.orphaned()
        calls = lab.calls()
        self.assertIn(receipt, lab.history(self.proposal, "review"))
        with lab.connection() as db:
            db.execute("ALTER TABLE review_heads RENAME TO missing_heads")

        for accounted in (False, True):
            if accounted:
                result = account(lab.binary, lab.env, lab.empty, replacement)
                self.assertEqual((result.returncode, result.stderr), (0, ""))
                lab.stop()
            before = lab.database.read_bytes()
            shown = lab.history(draft)
            self.assertIn(replacement, shown)
            self.assertEqual("unsettled call accounted for" in shown, accounted)
            self.assertIn("Approval status is unknown", shown)
            self.assertEqual(shown.count(f"Accounted perspectives request {receipt}"), 1)
            self.assertNotIn("No per-thread samples", shown)
            self.assertEqual(lab.database.read_bytes(), before)

        with lab.connection() as db:
            self.assertEqual(db.execute("UPDATE rounds SET sha256='damaged' WHERE id=?", (receipt,)).rowcount, 1)
        self.assertNotIn(receipt, lab.history(draft))
        self.assertEqual(lab.calls(), calls)

    def test_answers_change_no_plan_assessment_approval_or_call_limit(self):
        lab = self.lab
        client = self.settle()
        confirm(client)
        approved = events(lab, self.proposal)
        start(client, ask(client, "all"))
        finished(lab, self.proposal)
        shown = client.reload("Plan v1 · approved")
        self.assertIn("plan v1 unchanged", shown)
        self.assertEqual(events(lab, self.proposal), approved)
        self.assertEqual(self.spent(), (3, 1))
        self.assertIn("withdraw the approval", client.discuss("change", CHANGE, error=True))
        confirm(client, "withdraw")
        prompt = preview(client, "change", CHANGE)
        self.assertIn("up to 2 read-only calls", prompt)
        self.assertIn("codex-sol · Codex · gpt-6.2-sol · cost rating low", prompt)
        submit(client, prompt)
        history = settled(lab, self.proposal, 8)
        assessment(history, 6, history[4]["entry"]["intent"], "supported")
        self.assertEqual(self.spent(), (5, 2))
        # No reply travels to the planner or the reviewer.
        for request in lab.calls()[-2:]:
            self.assertNotIn("may dominate", json.dumps(request))
            self.assertNotIn("per-thread samples were supplied", json.dumps(request))
        shown = client.reload("Perspectives 1 on plan v1 · the plan is now v2")
        self.assertIn("Plan v2 · Methodology reviewed", shown)
        start(client, ask(client, "2"))
        record = finished(lab, self.proposal, 2)
        self.assertEqual(record["stamp"]["revision"], 2)

    def test_an_assessment_blocker_survives_agreement(self):
        lab = self.lab
        lab.mode("causal")
        client, record = planned(lab)
        proposal = record["inputs"]["id"]
        client.reload("Revision needed")
        start(client, ask(client, "2 3"))
        finished(lab, proposal)
        client.reload("Revision needed")
        client.decision("approve", error=True)

    def save(self, client, name):
        prompt = client.call("copy", project=False, name=name)
        saved = client.commit(prompt)
        for private in ("cost", "Routine exploration", "scheduling", "hidden assumptions"):
            self.assertNotIn(private, prompt)
        path = self.lab.home / "investigations" / f"{name}.toml"
        self.assertEqual(Path(saved), path)
        self.assertEqual(path.read_text(), prompt)
        return path, tomllib.loads(path.read_text())

    def test_saved_pool_survives_global_edits_and_ratings_follow_matches(self):
        lab = self.lab
        client = lab.open()
        client.create(QUESTION)
        path, data = self.save(client, "pooled")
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
        client = lab.open()
        client.import_file(path)
        draft = client.draft_id
        client.save_edit({"add": "Keep identity and automount checks."})
        client.grant(client.preview())
        self.proposal = lab.assessed(draft)["inputs"]["id"]
        self.offset, self.checks = len(lab.calls()), len(lab.checks())
        prompt = ask(window_at(client), "all")
        self.assertIn("codex-astra   Codex · gpt-6.3-astra · reasoning effort high · cost unknown", prompt)
        self.assertIn(
            "1 low-cost call · 1 high-cost call · 1 call with unknown cost rating · up to 1 at once", prompt)
        self.assertNotIn("gpt-6.2-astra", prompt)
        start(client, prompt)
        finished(lab, self.proposal)
        self.assertEqual(self.asked(), [SOL, ASTRA, FABLE])
        self.assertEqual(path.read_bytes(), original)

    def test_pool_choice_uses_the_existing_save_scopes(self):
        lab = self.lab
        lab.pooled(lambda text: text + '\n[pools.second]\nagents = ["claude-fable", "codex-sol"]\n')
        before = lab.config.read_text()
        client = self.settle()
        client.call("roster", "no research pool", error=True)
        pools = client.call("pools")
        self.assertIn("claude-fable · Claude Code · claude-fable-5 · cost rating high", pools)
        client.commit(client.settings(pool="second"))
        self.assertIn("up to 1 at once", client.call("roster", "Research pool · second"))
        self.assertEqual(lab.config.read_text(), before)
        prompt = ask(client, "all")
        self.assertIn("2 independent responses requested", prompt)
        self.assertLess(prompt.index("[x] claude-fable"), prompt.index("[x] codex-sol"))
        client.commit(client.settings(pool="research", remember=True))
        self.assertIn("up to 2 at once", client.call("roster", "Research pool · research"))
        self.assertIsNone(client.pending)
        saved = tomllib.loads(lab.config.read_text())
        self.assertEqual(saved["roles"]["research_pool"], "research")
        self.assertEqual(saved["pools"], tomllib.loads(before)["pools"])
        self.assertIn("# Offline example.", lab.config.read_text())
        self.assertEqual(self.spent(), (0, 0))

    def test_no_pool_explains_setup_without_changing_other_prompts(self):
        lab = self.lab
        lab.pooled(lambda text: re.sub(r"\[pools.research\]\n.*\n.*\n\n", "", text))
        self.assertNotIn("pools", lab.config.read_text())
        client = self.settle()
        client.call("roster", "no research pool", error=True)
        self.assertEqual(client.call("pools"), "")
        self.assertEqual(self.spent(), (0, 0))

    def test_invalid_pools_stop_before_any_choice(self):
        lab = self.lab
        client = self.settle()
        good = 'agents = ["codex-sol", "codex-astra", "claude-fable"]'
        for bad, reason in (
            ("agents = []", "list at least one agent"),
            ('agents = ["codex-sol", "private-missing-member"]', "member 2 is not in [agents]"),
            ('agents = ["codex-sol", "codex-sol"]', "codex-sol"),
        ):
            with self.subTest(pool=bad):
                lab.pooled()
                self.edit(good, bad)
                shown = client.call("roster", error=True)
                self.assertIn(reason, shown)
                self.assertNotIn("private-missing-member", shown)
        lab.pooled()
        self.edit("max_parallel = 2", "max_parallel = 0")
        client.call("roster", error=True)
        lab.pooled(lambda text: text.replace(good, 'agents = ["codex-sol", "alias"]')
                   + '\n[agents.alias]\nprovider = "codex"\nmodel = "gpt-6.2-sol"\ncost = "high"\n')
        self.assertIn("alias", client.call("roster", error=True))
        self.assertEqual(self.spent(), (0, 0))


def window_at(client):
    """Load the settled plan for a draft."""
    client.reload("Ready for your decision")
    return client


if __name__ == "__main__":
    BINARY = Path(sys.argv.pop(1)).resolve(strict=True)
    unittest.main(verbosity=2)
