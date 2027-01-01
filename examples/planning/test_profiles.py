"""Offline acceptance of profile selection, consent, exports and mixed dispatch."""

import json
import os
import shutil
import sys
import tomllib
import unittest
from pathlib import Path

from methodology import exercise
from review import ASK, CHANGE, assessment, events, planned, preview, settled, submit
from fixture import QUESTION, Lab, until

SOL, ASTRA = "codex-sol", "codex-astra"
FABLE, OPUS = "claude-fable", "claude-opus"
REVERSAL = "Does reversing a list always preserve its first item?"


LIMIT = 64 * 1024
CROWD = 583


def crowded(count):
    """A compact question whose reusable copy is much longer than the file."""
    names = [f"a{n:04}" for n in reversed(range(count))]
    return (
        f"version=1\nkind='question'\nquestion='{REVERSAL}'\n"
        "[roles]\nplanner='a0000'\nmethodology_reviewer='a0001'\nresearch_pool='many'\n"
        f"[pools]\nmany={{agents={names},max_parallel=3}}\n[agents]\n"
        + "".join(f"{n}={{provider='codex',model='m{n}',options={{reasoning_effort='high'}}}}\n"
                  for n in names)
    )


def choose(client, role, profile, **scope):
    preview = client.settings(**{role: profile}, **scope)
    assert client.commit(preview) == client.draft_id
    return preview


def save(client, shelf, name):
    """Compare the export preview byte for byte with the destination."""
    lab = client.lab
    assert shelf in ("project", "personal")
    project = shelf == "project"
    root = lab.project / "research" if project else lab.home / "investigations"
    preview = client.call("copy", project=project, name=name)
    path = root / f"{name}.toml"
    assert Path(client.commit(preview)) == path
    text = path.read_text()
    assert text == preview
    assert not any(field in text for field in (
        "cli_version", "executable", "sandbox", "max_elapsed_seconds", "providers",
        "worker =", "login", str(lab.base),
    ))
    return path, tomllib.loads(text)


class Profiles(unittest.TestCase):
    def setUp(self):
        self.fresh()

    def fresh(self):
        self.lab = Lab(BINARY)
        self.addCleanup(self.lab.close)
        self.addCleanup(self.check_double, self.lab)
        self.catalog = self.lab.profiles()

    def check_double(self, lab):
        failure = lab.login / "double-error"
        if failure.exists():
            self.fail(failure.read_text())

    def preferences(self, draft):
        with self.lab.connection() as db:
            row = db.execute("SELECT revision, settings FROM draft_agents WHERE draft=?",
                             (draft,)).fetchone()
        return (row[0], json.loads(row[1])) if row else None

    def test_same_decision_with_reversed_roles_two_models_and_one_profile(self):
        for planner, reviewer, checks in [
            (FABLE, ASTRA, 3), (SOL, ASTRA, 0), (SOL, "same", 0), (OPUS, "same", 5)
        ]:
            with self.subTest(planner=planner, reviewer=reviewer):
                self.fresh()
                lab = self.lab
                lab.profiles(planner, reviewer)
                evidence = exercise(lab)
                target = planner if reviewer == "same" else reviewer
                expected = [planner, planner, target, planner, target]
                self.assertEqual([c["profile"] for c in evidence["wire"]], expected)
                self.assertEqual(lab.recipients(), [
                    [self.catalog[n]["provider"], self.catalog[n]["model"]] for n in expected
                ])
                self.assertEqual(evidence["login_checks"], checks)

    def test_a_planning_preview_names_the_login_check_once_and_only_for_claude(self):
        notice = "a private subscription check runs without the prompt"
        for planner, reviewer, shown in [
            (FABLE, ASTRA, 1), (SOL, FABLE, 1), (FABLE, OPUS, 1), (OPUS, "same", 1), (SOL, ASTRA, 0)
        ]:
            with self.subTest(planner=planner, reviewer=reviewer):
                self.fresh()
                lab = self.lab
                lab.profiles(planner, reviewer)
                client = lab.open()
                client.create(REVERSAL)
                self.assertEqual(client.preview(inventory=False).count(notice), shown)
                self.assertEqual((lab.calls(), lab.checks()), ([], []))

    def test_remember_defaults_without_authorizing_and_keep_local_choices(self):
        lab = self.lab
        settings = lab.config.read_text()
        first = lab.open()
        original = first.create(QUESTION)
        old = first.preview()
        self.assertIn(FABLE, old)
        choose(first, "reviewer", ASTRA, remember=True)
        current = first.preview()
        self.assertNotEqual(current.handle, old.handle)
        self.assertIn(ASTRA, current)
        self.assertNotIn(FABLE, current)
        self.assertIn("reasoning effort high", current)
        first.commit(old, "stale or consumed", error=True)
        self.assertEqual(lab.config.read_text(), settings.replace(
            'methodology_reviewer = "claude-fable"', 'methodology_reviewer = "codex-astra"'))
        before = lab.config.read_bytes()
        choose(first, "planner", OPUS)
        first.close()
        returning = lab.open()
        returning.load(original)
        request = returning.preview()
        self.assertIn(OPUS, request)
        self.assertIn(ASTRA, request)
        returning.discard()
        saved, data = save(returning, "project", "paired")
        self.assertTrue(saved.is_file())
        self.assertEqual(data["roles"], dict(planner=OPUS, methodology_reviewer=ASTRA))
        self.assertEqual(data["agents"], {n: self.catalog[n] for n in [OPUS, ASTRA]})
        self.assertEqual(lab.config.read_bytes(), before)
        new = lab.open()
        new.create("A new question")
        request = new.preview(inventory=False)
        self.assertIn(SOL, request)
        self.assertIn(ASTRA, request)
        self.assertNotIn(OPUS, request)
        self.assertEqual((lab.calls(), lab.checks()), ([], []))
        self.assertFalse((lab.home / "daemon.sock").exists())

    def test_saved_profiles_survive_deleted_names_local_edits_restore_and_collisions(self):
        lab = self.lab
        first = lab.open()
        first.create(QUESTION)
        path, data = save(first, "personal", "paired")
        original = path.read_bytes()
        self.assertEqual(data["agents"], {n: self.catalog[n] for n in [SOL, FABLE]})
        lab.profiles(ASTRA, OPUS)
        settings = lab.config.read_text().replace("gpt-6.2-sol", "different-model")
        settings = "\n".join(line for line in settings.splitlines()
                             if not line.startswith(FABLE + " =")) + "\n"
        lab.config.write_text(settings)
        second = lab.open()
        second.import_file(path)
        draft = second.draft_id
        shown = second.preview(inventory=False)
        self.assertIn("gpt-6.2-sol", shown)
        self.assertIn(FABLE, shown)
        self.assertNotIn("different-model", shown)
        second.discard()
        before = self.preferences(draft)
        conflict = second.settings(reviewer=OPUS, remember=True)
        self.assertIn("different-model", conflict)
        self.assertIn("gpt-6.2-sol", conflict)
        second.commit(conflict, "conflicting profile", error=True)
        self.assertEqual(before, self.preferences(draft))
        self.assertEqual(lab.config.read_text(), settings)
        choose(second, "reviewer", "same")
        choose(second, "planner", OPUS)
        self.assertEqual(lab.config.read_text(), settings)
        followed = second.preview(inventory=False)
        self.assertEqual(followed.count("claude-opus-4-6"), 2)
        second.commit(second.settings(restore=True))
        lab.profiles()
        second.close()
        third = lab.open()
        third.load(draft)
        shown = third.preview()
        self.assertIn(ASTRA, shown)
        self.assertIn(OPUS, shown)
        self.assertNotIn(FABLE, shown)
        third.discard()
        self.assertEqual(path.read_bytes(), original)
        self.assertEqual((lab.calls(), lab.checks()), ([], []))

    def test_saved_following_survives_restart_and_can_be_explicitly_published(self):
        lab = self.lab
        lab.profiles(ASTRA, "same")
        client = lab.open()
        client.create(QUESTION)
        path, data = save(client, "personal", "follow")
        self.assertEqual(data["roles"], dict(planner=ASTRA))
        self.assertEqual(data["agents"], {ASTRA: self.catalog[ASTRA]})
        original = path.read_bytes()
        lab.profiles()
        lab.config.write_text(lab.config.read_text().replace("gpt-6.3-astra", "other-model"))
        client = lab.open()
        client.import_file(path)
        self.assertIn("same as planner", client.settings())
        conflict = client.settings(reviewer=FABLE, remember=True)
        self.assertIn("other-model", conflict)
        client.commit(conflict, "conflicting profile", error=True)
        choose(client, "reviewer", FABLE, remember=True, replace=True)
        new = tomllib.loads(lab.config.read_text())
        self.assertEqual(new["agents"], self.catalog)
        self.assertEqual(new["roles"], dict(planner=ASTRA, methodology_reviewer=FABLE))
        self.assertEqual(path.read_bytes(), original)
        self.assertEqual((lab.calls(), lab.checks()), ([], []))

    def test_unresolved_and_unavailable_are_never_silently_redirected(self):
        lab = self.lab
        header = lab.config.read_text().split("[roles]")[0].replace('worker = "codex-sol"', '')
        lab.config.write_text(header)
        client = lab.open()
        client.create(QUESTION)
        options = client.preview(inventory=False, error=True)
        self.assertIn("planner", options.lower())
        self.assertIsNone(client.pending)
        choose(client, "planner", SOL)
        shown = client.preview(inventory=False)
        self.assertEqual(shown.count("gpt-6.2-sol"), 2)
        client.discard()
        self.assertEqual(lab.config.read_text(), header)
        lab.config.write_text(header + '[roles]\nplanner = "missing"\n')
        missing = lab.open()
        missing.create(QUESTION)
        options = missing.preview(inventory=False, error=True)
        self.assertIn("Planner missing is not in [agents]", options)
        self.assertIsNone(missing.pending)
        lab.config.write_text(header.split("[agents]")[0]
                              + '[agents.one]\nprovider = "codex"\nmodel = "gpt-6.2-sol"\n')
        only = lab.open()
        only.create(QUESTION)
        self.assertEqual(only.preview().count("gpt-6.2-sol"), 2)
        self.assertEqual((lab.calls(), lab.checks()), ([], []))

    def test_single_eligible_planner_matches_the_export_and_a_later_grant(self):
        lab = self.lab
        header = lab.config.read_text().split("[roles]")[0].replace('worker = "codex-sol"', '')
        available = "\n".join(line for line in header.splitlines()
                              if not line.startswith((OPUS + " =", ASTRA + " ="))) + "\n"
        lab.config.write_text(available)
        (lab.bin / "claude").chmod(0o600)
        first = lab.open()
        first.create(QUESTION)
        self.assertEqual(first.preview(inventory=False).count("gpt-6.2-sol"), 2)
        first.discard()
        _, copy = save(first, "personal", "one")
        self.assertEqual(copy["roles"], dict(planner=SOL))
        self.assertEqual(copy["agents"], {SOL: self.catalog[SOL]})

        # A bare draft can acquire the same choice later. Only the client
        # can see that the Claude login directory is unusable in this session.
        (lab.bin / "claude").chmod(0o700)
        lab.env["CLAUDE_CONFIG_DIR"] = "relative"
        lab.config.unlink()
        second = lab.open()
        draft = second.create(REVERSAL)
        lab.config.write_text(available)
        grant = second.preview(inventory=False)
        self.assertEqual(grant.count("gpt-6.2-sol"), 2)
        self.assertEqual((lab.calls(), lab.checks()), ([], []))
        second.grant(grant)
        lab.assessed(draft)
        self.assertEqual(self.preferences(draft)[1]["roles"],
                         dict(planner=SOL, methodology_reviewer=None))
        self.assertEqual(lab.recipients(), [["codex", "gpt-6.2-sol"]] * 2)
        self.assertEqual(lab.checks(), [])

    def reviewer_only(self):
        lab = self.lab
        text = lab.config.read_text().replace('worker = "codex-sol"', '')
        lab.config.write_text(text.replace('planner = "codex-sol"', ''))
        first = lab.open()
        first.create(REVERSAL)
        path, copy = save(first, "project", "reviewer")
        self.assertEqual(copy["roles"], dict(methodology_reviewer=FABLE))
        self.assertEqual(copy["agents"], {FABLE: self.catalog[FABLE]})
        return path

    def test_a_copy_that_could_not_reopen_is_never_offered(self):
        lab = self.lab
        source = lab.project / "crowded.toml"
        # Measure one real copy. It leaves room for a short context.
        source.write_text(crowded(CROWD))
        first = lab.open()
        first.import_file("./crowded.toml")
        whole, before = save(first, "personal", "whole")
        room = LIMIT - len(whole.read_bytes()) - len('context = ""\n')
        self.assertLess(len(source.read_bytes()), LIMIT)
        self.assertTrue(200 < room < 900, room)
        context = "é" * (room // 2) + "x" * (room % 2)

        def files():
            return {str(path): path.read_bytes() for root in (lab.project, lab.home / "investigations")
                    for path in root.rglob("*") if path.is_file()}

        kept = files()
        client = lab.open()
        client.import_file(whole)
        draft = client.draft_id
        client.save_edit({"add": context + "y"})
        for project in (False, True):
            shown = client.call("copy", project=project, name="too-big", error=True)
            self.assertIn(f"this copy would be {LIMIT + 1} bytes and a saved question can hold {LIMIT}", shown)
            self.assertIsNone(client.pending)
        # No file, folder or staged copy was left behind.
        self.assertEqual(files(), kept)
        self.assertFalse((lab.project / "research").exists())
        client.close()

        # One byte less fits, saves to both places and opens again unchanged.
        for shelf in ("project", "personal"):
            client = lab.open()
            client.import_file(whole)
            client.save_edit({"add": context})
            path, data = save(client, shelf, "full")
            self.assertEqual(len(path.read_bytes()), LIMIT)
            self.assertEqual(data, {**before, "context": context})
            again = lab.open()
            again.import_file(path)
            _, copied = save(again, "personal", f"again-{shelf}")
            self.assertEqual(copied, data)
        self.assertEqual(data["pools"]["many"]["agents"], [f"a{n:04}" for n in reversed(range(CROWD))])
        self.assertEqual(data["pools"]["many"]["max_parallel"], 3)
        self.assertEqual(files()[str(whole)], kept[str(whole)])
        self.assertEqual(lab.calls(), [])
        with lab.connection() as db:
            row = db.execute("SELECT context FROM drafts WHERE id=?", (draft,)).fetchone()
        self.assertEqual(row, (context + "y",))

    def test_reviewer_only_copy_resolves_the_worker_and_pins_it_at_admission(self):
        lab = self.lab
        path = self.reviewer_only()
        original = path.read_bytes()
        lab.profiles(SOL, OPUS)
        lab.config.write_text(lab.config.read_text().replace('planner = "codex-sol"', ''))
        client = lab.open()
        client.import_file(path)
        draft = client.draft_id
        prompt = client.preview(inventory=False)
        self.assertIn(SOL, prompt)
        self.assertIn(FABLE, prompt)
        self.assertNotIn(OPUS, prompt)
        client.discard()
        self.assertEqual(self.preferences(draft)[1]["roles"],
                         dict(planner=None, methodology_reviewer=FABLE))
        client.grant(client.preview(inventory=False))
        lab.assessed(draft)
        self.assertEqual(self.preferences(draft)[1]["roles"],
                         dict(planner=SOL, methodology_reviewer=FABLE))
        self.assertEqual(lab.recipients(), [["codex", "gpt-6.2-sol"], ["claude", "claude-fable-5"]])
        lab.profiles(ASTRA, OPUS)
        client.close()
        back = lab.open()
        back.load(draft)
        _, copy = save(back, "personal", "resolved")
        self.assertEqual(copy["agents"], {n: self.catalog[n] for n in (SOL, FABLE)})
        self.assertEqual(path.read_bytes(), original)

    def test_a_colliding_default_cannot_silently_choose_a_saved_reviewer_as_planner(self):
        lab = self.lab
        path = self.reviewer_only()
        lab.profiles(FABLE, OPUS)
        lab.config.write_text(lab.config.read_text().replace("claude-fable-5", "claude-fable-6"))
        client = lab.open()
        client.import_file(path)
        draft = client.draft_id
        options = client.preview(inventory=False, error=True)
        self.assertIn("conflicts with the saved reviewer", options)
        self.assertIsNone(client.pending)
        choose(client, "planner", SOL)
        grant = client.preview(inventory=False)
        self.assertIn(SOL, grant)
        self.assertIn("claude-fable-5", grant)
        self.assertNotIn("claude-fable-6", grant)
        self.assertEqual(self.preferences(draft)[1]["agents"][FABLE], self.catalog[FABLE])
        self.assertEqual((lab.calls(), lab.checks()), ([], []))

    def test_a_saved_pair_runs_with_no_global_names_or_worker(self):
        lab = self.lab
        first = lab.open()
        first.create(REVERSAL)
        path, data = save(first, "project", "independent")
        original = path.read_bytes()
        providers = lab.config.read_text().split("[agents]")[0]
        lab.config.write_text(providers.replace('worker = "codex-sol"', ""))
        client = lab.open()
        client.import_file(path)
        draft = client.draft_id
        grant = client.preview(inventory=False)
        self.assertIn("up to 2 calls", grant)
        self.assertIn(SOL, grant)
        self.assertIn(FABLE, grant)
        self.assertEqual((lab.calls(), lab.checks()), ([], []))
        client.grant(grant)
        record = lab.assessed(draft)
        self.assertEqual([c["role"] for c in lab.calls()], ["propose", "methodology"])
        self.assertEqual(lab.recipients(), [["codex", "gpt-6.2-sol"], ["claude", "claude-fable-5"]])
        self.assertEqual(len(lab.checks()), 1)
        self.assertEqual(record["inputs"]["profile"], SOL)
        self.assertEqual(record["inputs"]["reviewer"]["profile"], FABLE)
        client.close()
        lab.stop()
        lab.config.unlink()
        back = lab.open()
        back.load(draft)
        _, retained = save(back, "personal", "copied")
        self.assertEqual(retained, data)
        self.assertEqual(original, path.read_bytes())
        self.assertEqual((len(lab.calls()), len(lab.checks())), (2, 1))

    def test_a_question_without_profiles_acquires_them_only_on_admission(self):
        lab = self.lab
        lab.config.unlink()
        start = lab.open()
        start.create(QUESTION)
        path, contents = save(start, "personal", "bare")
        self.assertNotIn("agents", contents)
        self.assertNotIn("roles", contents)
        before = path.read_bytes()
        client = lab.open()
        client.import_file(path)
        draft = client.draft_id
        lab.profiles()
        client.preview()
        client.discard()
        self.assertEqual((lab.calls(), lab.checks()), ([], []))
        lab.profiles(ASTRA, FABLE)
        prompt = client.preview()
        self.assertIn(ASTRA, prompt)
        client.grant(prompt)
        lab.assessed(draft)
        lab.profiles(SOL, OPUS)
        client.close()
        back = lab.open()
        back.load(draft)
        current = back.preview(inventory=False)
        self.assertIn(ASTRA, current)
        self.assertIn(FABLE, current)
        self.assertNotIn(OPUS, current)
        self.assertEqual(path.read_bytes(), before)
        self.assertEqual((len(lab.calls()), len(lab.checks())), (3, 1))

    def test_inspection_keeps_the_original_inputs_when_settings_change(self):
        lab = self.lab
        first, second = lab.open(), lab.open()
        draft = first.create(QUESTION)
        second.load(draft)
        frozen = first.preview()
        choose(second, "planner", ASTRA)
        inspected = first.inspect("Eligible material · the agent may select a subset")
        self.assertIn(SOL, inspected)
        self.assertNotIn(ASTRA, inspected)
        self.assertNotEqual(frozen.handle, inspected.handle)
        first.commit(inspected, "settings or preview changed", error=True)
        self.assertIn(ASTRA, first.preview())
        self.assertEqual((lab.calls(), lab.checks()), ([], []))

    def test_concurrent_settings_edits_block_apply_export_and_grant(self):
        lab = self.lab
        first, second = lab.open(), lab.open()
        draft = first.create(QUESTION)
        second.load(draft)
        before = self.preferences(draft)
        pending = first.settings(planner=ASTRA, remember=True)
        text = lab.config.read_text() + "# another writer\n"
        lab.config.write_text(text)
        first.commit(pending, "environment.toml changed", error=True)
        self.assertEqual(self.preferences(draft), before)
        self.assertEqual(lab.config.read_text(), text)
        pending = first.settings(planner=ASTRA, remember=True)
        choose(second, "reviewer", OPUS)
        first.commit(pending, "draft agent settings changed", error=True)
        self.assertEqual(lab.config.read_text(), text)
        stale = first.preview()
        choose(second, "reviewer", FABLE)
        first.commit(stale, "settings or preview changed", error=True)
        copy = first.call("copy", project=False, name="old")
        choose(second, "planner", ASTRA)
        first.commit(copy, "agent settings changed", error=True)
        self.assertFalse((lab.home / "investigations/old.toml").exists())
        self.assertEqual((lab.calls(), lab.checks()), ([], []))


class Dispatch(unittest.TestCase):
    def setUp(self):
        self.lab = Lab(BINARY)
        self.addCleanup(self.lab.close)
        self.lab.profiles()

    def tearDown(self):
        error = self.lab.login / "double-error"
        if error.exists():
            self.fail(error.read_text())

    def test_one_model_in_two_roles_requests_each_profiles_own_effort(self):
        lab = self.lab
        lab.efforted()
        client = lab.open()
        draft = client.create(REVERSAL)
        grant = client.preview(inventory=False)
        for shown in (
            "quick · Claude Code · claude-sonnet-4-6 · requested effort low",
            "careful · Claude Code · claude-sonnet-4-6 · requested effort high",
            "up to 2 calls",
        ):
            self.assertIn(shown, grant)
        self.assertEqual((lab.calls(), lab.checks()), ([], []))
        client.grant(grant)
        record = lab.assessed(draft)
        lab.check_wire(record)
        self.assertEqual([c["role"] for c in lab.calls()], ["propose", "methodology"])
        self.assertEqual(lab.recipients(), [["claude", "claude-sonnet-4-6"]] * 2)
        self.assertEqual(lab.efforts(), [["low"], ["high"]])

        # Each call has its own fresh login. Neither saw the option or a prompt.
        logins = lab.logins()
        self.assertEqual(len(logins), 2)
        for login in logins:
            self.assertFalse([arg for arg in login["arguments"] if "effort" in arg])
            self.assertEqual(login["stdin"], 0)
        runtimes = (record["inputs"]["runtime"], record["inputs"]["reviewer"]["runtime"])
        self.assertEqual([r["provider"]["effort"] for r in runtimes], ["low", "high"])
        self.assertFalse(any(b"effort" in p.read_bytes() for p in lab.login.glob("*.stdin")))

        # History needs neither the settings nor a CLI, and starts neither.
        client.close()
        lab.stop()
        lab.config.unlink()
        for cli in ("codex", "claude"):
            (lab.bin / cli).unlink()
        back = lab.open(lab.empty)
        back.load(draft)
        history = back.request()
        for shown in ("requested effort low", "requested effort high"):
            self.assertIn(shown, history)
        self.assertEqual((len(lab.calls()), len(lab.checks())), (2, 2))

    def test_changing_only_the_effort_voids_the_preview(self):
        lab = self.lab
        lab.efforted()
        client = lab.open()
        draft = client.create(REVERSAL)
        for change in (dict(quick="max"), dict(careful="medium"), dict(quick=None)):
            old = client.preview(inventory=False)
            lab.efforted(**change)
            client.commit(old, "settings or preview changed", error=True)
            # The draft kept its own copy, so the file alone moves nothing.
            self.assertIn("requested effort low", client.preview(inventory=False))
            client.discard()
            lab.efforted()

        # The same model at another effort is another assignment, even when
        # the settings file has not moved.
        old = client.preview(inventory=False)
        other = lab.open()
        other.load(draft)
        choose(other, "planner", "careful")
        client.commit(old, "settings or preview changed", error=True)
        self.assertEqual((lab.calls(), lab.checks()), ([], []))
        new = client.preview(inventory=False)
        self.assertEqual(new.count("requested effort high"), 2)
        self.assertNotIn("requested effort low", new)
        client.grant(new)
        lab.assessed(draft)
        self.assertEqual(lab.efforts(), [["high"], ["high"]])

    def test_ask_and_no_op_change_use_one_call_and_do_not_resample_a_blocker(self):
        lab = self.lab
        lab.mode("causal")
        first, record = planned(lab)
        proposal = record["inputs"]["id"]
        original = events(lab, proposal)
        first.reload("Revision needed")
        old = preview(first, "ask", ASK)
        self.assertIn(SOL, old)
        self.assertNotIn(FABLE, old)
        choose(first, "planner", ASTRA)
        changed = first.discuss("ask", ASK)
        self.assertNotEqual(changed.handle, old.handle)
        self.assertNotIn(FABLE, changed)
        self.assertIn(ASTRA, changed)
        first.commit(old, error=True)
        self.assertEqual(len(lab.calls()), 3)
        submit(first, preview(first, "ask", ASK))
        settled(lab, proposal, 4)
        first.reload("Revision needed")
        first.discuss("methodology", error=True)
        lab.mode("no-op")
        initial = preview(first, "change", CHANGE)
        self.assertIn(FABLE, initial)
        choose(first, "reviewer", OPUS)
        confirmation = first.discuss("change", CHANGE)
        self.assertIn(OPUS, confirmation)
        self.assertNotEqual(confirmation.handle, initial.handle)
        submit(first, confirmation)
        history = settled(lab, proposal, 6)
        self.assertEqual(original, history[:2])
        self.assertIsNone(history[-1]["entry"]["completion"]["revision_sha256"])
        first.reload("Revision needed")
        first.decision("approve", error=True)
        first.discuss("methodology", error=True)
        self.assertEqual([c["role"] for c in lab.calls()],
                         ["select", "propose", "methodology", "ask", "change"])
        self.assertEqual(lab.recipients()[-2:], [["codex", "gpt-6.3-astra"]] * 2)
        self.assertEqual(len(lab.checks()), 1)
        self.assertNotIn("methodology", lab.calls()[-2])
        self.assertEqual(lab.calls()[-1]["methodology"]["outcome"], "revision_needed")

    def test_approval_survives_reassignment_and_missing_unused_provider(self):
        lab = self.lab
        first, record = planned(lab)
        proposal = record["inputs"]["id"]
        first.reload("Ready for your decision")
        prompt = first.decision("approve")
        first.commit(prompt)
        receipt = events(lab, proposal)[-1]["entry"]["decision"]
        first.reload()
        choose(first, "planner", ASTRA)
        lab.configure()
        first.reload(receipt["id"])
        first.discuss("methodology", error=True)
        question = preview(first, "ask", ASK)
        self.assertIn(ASTRA, question)
        self.assertNotIn("Claude", question)
        submit(first, question)
        saved = settled(lab, proposal, 5)
        self.assertEqual(saved[2]["entry"]["decision"], receipt)
        first.reload(receipt["id"])
        self.assertIn("withdraw", first.discuss("change", CHANGE, error=True))
        self.assertEqual(lab.recipients()[-1], ["codex", "gpt-6.3-astra"])
        self.assertEqual(len(lab.checks()), 1)

    def test_login_failure_leaves_a_plan_and_recovery_needs_only_the_reviewer(self):
        lab = self.lab
        lab.mode("deny-check-1")
        first = lab.open()
        draft = first.create(QUESTION)
        first.grant(first.preview())
        record = lab.assessed(draft)
        proposal = record["inputs"]["id"]
        before = events(lab, proposal)
        result = before[-1]["entry"]["completion"]["result"]
        self.assertFalse(result["preflight_confirmed"])
        self.assertEqual(result["message"], {"Err": "unauthenticated"})
        self.assertEqual(len(lab.calls()), 2)
        self.assertEqual(len(lab.checks()), 1)
        first.close()
        lab.stop()
        lab.mode("ok")
        text = lab.config.read_text()
        lab.config.write_text(text[:text.index("[providers.codex]")] +
                              text[text.index("[providers.claude]"):])
        back = lab.open(lab.empty, review=True, saved=proposal)
        back.view("plan", "Collect user and kernel stacks")
        back.decision("approve", "Methodology review incomplete", error=True)
        back.view("review", "Private login check unconfirmed")
        recovery = back.discuss("methodology")
        self.assertIn(FABLE, recovery)
        self.assertNotIn(SOL, recovery)
        choose(back, "reviewer", OPUS)
        new = back.discuss("methodology")
        self.assertIn("one read-only call", new)
        self.assertIn(OPUS, new)
        self.assertNotEqual(new.handle, recovery.handle)
        back.commit(recovery, error=True)
        self.assertEqual((len(lab.calls()), len(lab.checks())), (2, 1))
        submit(back, back.discuss("methodology"))
        history = settled(lab, proposal, 4)
        self.assertEqual(before, history[:2])
        assessment(history, 2, None, "supported")
        self.assertEqual(lab.calls()[2]["role"], "methodology")
        self.assertEqual(lab.recipients()[2], ["claude", "claude-opus-4-6"])
        self.assertEqual((len(lab.calls()), len(lab.checks())), (3, 2))
        back.reload("Ready for your decision")
        back.discuss("methodology", error=True)
        self.assertNotIn(b"PRIVATE_ACCOUNT", lab.database.read_bytes())

    def test_changed_assignment_after_selection_stops_before_proposal(self):
        lab = self.lab
        lab.mode("block-select")
        client = lab.open()
        draft = client.create(QUESTION)
        client.grant(client.preview())
        until(lambda: (lab.login / "1.process").exists())
        other = lab.open()
        other.load(draft)
        choose(other, "planner", ASTRA)
        (lab.login / "release").touch()
        record = lab.settled(draft)
        self.assertEqual(record["inputs"]["profile"], SOL)
        self.assertEqual(record["attempts"][-1]["completion"]["message"], {"Err": "launch"})
        self.assertEqual([c["role"] for c in lab.calls()], ["select"])
        self.assertEqual(lab.checks(), [])

    def test_changed_settings_during_login_never_release_the_prompt(self):
        lab = self.lab
        lab.mode("block-check-1")
        client = lab.open()
        draft = client.create(QUESTION)
        client.grant(client.preview())
        until(lambda: (lab.login / "1.auth").exists())
        lab.profiles(ASTRA, OPUS)
        (lab.login / "release").touch()
        proposal = lab.assessed(draft)["inputs"]["id"]
        result = events(lab, proposal)[1]["entry"]["completion"]["result"]
        self.assertTrue(result["preflight_confirmed"])
        self.assertEqual(result["message"], {"Err": "launch"})
        self.assertEqual((len(lab.calls()), len(lab.checks())), (2, 1))
        view = lab.open(lab.empty, review=True, saved=proposal)
        view.decision("approve", "Methodology review incomplete", error=True)
        self.assertIn(FABLE, view.discuss("methodology"))
        self.assertEqual((len(lab.calls()), len(lab.checks())), (2, 1))

    def test_cancel_during_subscription_check_after_client_detach(self):
        lab = self.lab
        lab.mode("block-check-1")
        client = lab.open()
        draft = client.create(QUESTION)
        client.grant(client.preview())
        proposal = lab.settled(draft)["inputs"]["id"]
        until(lambda: (lab.login / "1.auth").exists())
        client.close()
        back = lab.open(lab.empty, review=True, saved=proposal)
        back.cancel()
        history = settled(lab, proposal, 3)
        result = history[-1]["entry"]["completion"]["result"]
        self.assertEqual(result["status"], "cancelled")
        self.assertFalse(result["preflight_confirmed"])
        back.reload("cancelled")
        back.decision("approve", "Methodology review incomplete", error=True)
        self.assertEqual((len(lab.calls()), len(lab.checks())), (2, 1))

    def test_disappearing_first_installation_never_uses_another_on_path(self):
        lab = self.lab
        other = lab.base / "other"
        other.mkdir()
        shutil.copy2(lab.bin / "claude", other / "claude")
        lab.env["PATH"] += os.pathsep + str(other)
        client = lab.open()
        client.create(REVERSAL)
        grant = client.preview(inventory=False)
        (lab.bin / "claude").unlink()
        client.commit(grant, "settings or preview changed", error=True)
        self.assertEqual((lab.calls(), lab.checks()), ([], []))
        self.assertIn(FABLE, client.preview(inventory=False))
        self.assertEqual((lab.calls(), lab.checks()), ([], []))

    def test_replacing_the_checked_executable_stops_before_disclosure(self):
        lab = self.lab
        lab.mode("block-check-1")
        client = lab.open()
        draft = client.create(REVERSAL)
        client.grant(client.preview(inventory=False))
        until(lambda: (lab.login / "1.auth").exists())
        executable = lab.bin / "claude"
        replacement = lab.bin / "replacement"
        shutil.copy2(executable, replacement)
        replacement.replace(executable)
        (lab.login / "release").touch()
        proposal = lab.assessed(draft)["inputs"]["id"]
        result = events(lab, proposal)[1]["entry"]["completion"]["result"]
        self.assertTrue(result["preflight_confirmed"])
        self.assertEqual(result["message"], {"Err": "launch"})
        self.assertEqual((len(lab.calls()), len(lab.checks())), (1, 1))
        review = lab.open(lab.empty, review=True, saved=proposal)
        review.decision("approve", "Methodology review incomplete", error=True)
        self.assertIn(FABLE, review.discuss("methodology"))
        self.assertEqual((len(lab.calls()), len(lab.checks())), (1, 1))

    def test_losing_reviewer_never_redirects_or_runs_the_planner_again(self):
        lab = self.lab
        lab.mode("block-propose")
        first = lab.open()
        draft = first.create(QUESTION)
        first.grant(first.preview())
        until(lambda: (lab.login / "2.process").exists())
        (lab.bin / "claude").unlink()
        (lab.login / "release").touch()
        proposal = lab.settled(draft)["inputs"]["id"]
        skipped = settled(lab, proposal, 1)
        self.assertEqual(skipped[0]["entry"], {"skipped": "settings"})
        self.assertEqual((len(lab.calls()), len(lab.checks())), (2, 0))
        back = lab.open(lab.empty, review=True, saved=proposal)
        back.view("plan", "Collect user and kernel stacks")
        back.decision("approve", "Methodology review incomplete", error=True)
        options = back.discuss("methodology", error=True)
        self.assertNotIn(OPUS, options)
        self.assertIn(FABLE, options)
        self.assertNotIn("to allow", options)
        self.assertIsNone(back.pending)
        lab.configure()
        options = back.discuss("methodology", error=True)
        self.assertIn(FABLE, options)
        self.assertNotIn("to allow", options)
        self.assertIsNone(back.pending)
        choose(back, "reviewer", "same")
        prompt = back.discuss("methodology")
        self.assertIn("one read-only call", prompt)
        self.assertIn(SOL, prompt)
        self.assertEqual(len(lab.calls()), 2)
        submit(back, prompt)
        history = settled(lab, proposal, 3)
        self.assertEqual(history[:1], skipped)
        assessment(history, 1, None, "supported")
        self.assertEqual([c["role"] for c in lab.calls()], ["select", "propose", "methodology"])
        self.assertEqual(lab.recipients()[2], ["codex", "gpt-6.2-sol"])

    def test_claude_bad_results_and_changed_login_workspace_never_support_approval(self):
        lab = self.lab
        lab.mode("dirty-check-1")
        first = lab.open()
        draft = first.create(QUESTION)
        first.grant(first.preview())
        proposal = lab.assessed(draft)["inputs"]["id"]
        self.assertEqual(len(lab.calls()), 2)
        view = lab.open(lab.empty, review=True, saved=proposal)
        for index, mode in enumerate(["wrong-model", "two-results", "conflicting", "web-tool"], 2):
            with self.subTest(mode=mode):
                lab.mode(mode)
                submit(view, view.discuss("methodology"))
                history = settled(lab, proposal, index * 2)
                done = history[-1]["entry"]["completion"]
                self.assertNotIn("assessment_sha256", done)
                self.assertEqual(done["result"]["validation"], "failed")
                self.assertTrue(done["result"]["preflight_confirmed"])
                self.assertEqual(done["result"]["observation"]["usage"]["output_tokens"], 11)
                view.reload()
                view.decision("approve", "Methodology review incomplete", error=True)
        lab.mode("duplicate-answer-key")
        submit(view, view.discuss("methodology"))
        final = settled(lab, proposal, 12)[-1]["entry"]["completion"]
        self.assertNotIn("assessment_sha256", final)
        self.assertEqual(final["result"]["validation"], "invalid_reply")
        self.assertIn('"version": 1, "version": 1', final["result"]["message"]["Ok"])
        view.reload()
        view.decision("approve", "Methodology review incomplete", error=True)
        self.assertEqual(len(lab.checks()), 6)
        self.assertEqual(len(lab.calls()), 7)
        for private in [b"PRIVATE_CONTEXT", b"PRIVATE_ACCOUNT", b"PRIVATE_RESULT", b"PRIVATE_DIAGNOSTIC"]:
            self.assertNotIn(private, lab.database.read_bytes())


if __name__ == "__main__":
    BINARY = Path(sys.argv.pop(1)).resolve(strict=True)
    unittest.main(verbosity=2)
