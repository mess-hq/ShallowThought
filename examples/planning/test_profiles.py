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
from terminal import Lab, code, draft_id, until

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


def choose(window, role, profile):
    window.enter("agents", "Change planner")
    window.enter(role, "Choose a profile")
    return window.enter(profile, "Preferences only")


def save(window, shelf, name):
    """Exercise the export preview and read back the actual destination."""
    lab = window.lab
    project = shelf == "p"
    root = lab.project / "research" if project else lab.home / "investigations"
    window.enter("", "Save a reusable copy")
    window.enter(shelf, "Name the")
    prompt = window.enter(name, "will contain")
    answer = code(prompt, "confirm") if project else "y"
    os.write(window.master, (answer + "\n").encode())
    assert window.child.wait(timeout=10) == 0
    path = root / f"{name}.toml"
    text = path.read_text()
    assert all("  " + line in prompt for line in text.splitlines())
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
                window = lab.open()
                window.draft(REVERSAL)
                self.assertEqual(window.preview("b").count(notice), shown)
                self.assertEqual((lab.calls(), lab.checks()), ([], []))

    def test_remember_defaults_without_authorizing_and_keep_local_choices(self):
        lab = self.lab
        settings = lab.config.read_text()
        first = lab.open()
        original = first.draft()
        old = first.preview()
        self.assertIn(FABLE, old)
        options = choose(first, "reviewer", ASTRA)
        self.assertIn("[1] Apply and remember", options)
        current = first.enter("1", "to allow this planning request")
        self.assertNotEqual(code(current), code(old))
        self.assertIn(ASTRA, current)
        self.assertNotIn(FABLE, current)
        self.assertIn("reasoning effort high", current)
        first.enter(code(old), "Planning cancelled")
        self.assertEqual(lab.config.read_text(), settings.replace(
            'methodology_reviewer = "claude-fable"', 'methodology_reviewer = "codex-astra"'))
        before = lab.config.read_bytes()
        choose(first, "planner", OPUS)
        first.enter("2", "Back to draft")
        first.close()
        returning = lab.open()
        returning.enter(original, "Draft reopened")
        request = returning.preview()
        self.assertIn(OPUS, request)
        self.assertIn(ASTRA, request)
        returning.enter("")
        saved, data = save(returning, "p", "paired")
        self.assertTrue(saved.is_file())
        self.assertEqual(data["roles"], dict(planner=OPUS, methodology_reviewer=ASTRA))
        self.assertEqual(data["agents"], {n: self.catalog[n] for n in [OPUS, ASTRA]})
        self.assertEqual(lab.config.read_bytes(), before)
        new = lab.open()
        new.draft("A new question")
        request = new.preview("b")
        self.assertIn(SOL, request)
        self.assertIn(ASTRA, request)
        self.assertNotIn(OPUS, request)
        self.assertEqual((lab.calls(), lab.checks()), ([], []))
        self.assertFalse((lab.home / "daemon.sock").exists())

    def test_saved_profiles_survive_deleted_names_local_edits_restore_and_collisions(self):
        lab = self.lab
        first = lab.open()
        first.draft()
        path, data = save(first, "m", "paired")
        original = path.read_bytes()
        self.assertEqual(data["agents"], {n: self.catalog[n] for n in [SOL, FABLE]})
        lab.profiles(ASTRA, OPUS)
        settings = lab.config.read_text().replace("gpt-6.2-sol", "different-model")
        settings = "\n".join(line for line in settings.splitlines()
                             if not line.startswith(FABLE + " =")) + "\n"
        lab.config.write_text(settings)
        second = lab.open()
        draft = draft_id(second.enter("/open paired", "New draft saved"))
        shown = second.preview("b")
        self.assertIn("gpt-6.2-sol", shown)
        self.assertIn(FABLE, shown)
        self.assertNotIn("different-model", shown)
        second.enter("")
        before = self.preferences(draft)
        self.assertIn("[1] Use for this investigation only", choose(second, "reviewer", OPUS))
        conflict = second.enter("2", "Profile name conflict")
        self.assertIn("different-model", conflict)
        self.assertIn("gpt-6.2-sol", conflict)
        second.enter("", "unchanged")
        self.assertEqual(before, self.preferences(draft))
        self.assertEqual(lab.config.read_text(), settings)
        choose(second, "reviewer", "1")
        second.enter("1", "Back to draft")
        choose(second, "planner", OPUS)
        second.enter("1", "Back to draft")
        self.assertEqual(lab.config.read_text(), settings)
        followed = second.preview("b")
        self.assertEqual(followed.count("claude-opus-4-6"), 2)
        second.enter("")
        second.enter("agents")
        second.enter("restore", "Copy these defaults")
        second.enter("1", "Back to draft")
        lab.profiles()
        second.close()
        third = lab.open()
        third.enter(draft)
        shown = third.preview()
        self.assertIn(ASTRA, shown)
        self.assertIn(OPUS, shown)
        self.assertNotIn(FABLE, shown)
        third.enter("")
        self.assertEqual(path.read_bytes(), original)
        self.assertEqual((lab.calls(), lab.checks()), ([], []))

    def test_saved_following_survives_restart_and_can_be_explicitly_published(self):
        lab = self.lab
        lab.profiles(ASTRA, "same")
        window = lab.open()
        window.draft()
        path, data = save(window, "m", "follow")
        self.assertEqual(data["roles"], dict(planner=ASTRA))
        self.assertEqual(data["agents"], {ASTRA: self.catalog[ASTRA]})
        original = path.read_bytes()
        lab.profiles()
        lab.config.write_text(lab.config.read_text().replace("gpt-6.3-astra", "other-model"))
        window = lab.open()
        window.enter("/open follow")
        self.assertIn("same as planner", window.enter("agents"))
        window.enter("reviewer")
        window.enter(FABLE)
        window.enter("2", "Profile name conflict")
        window.enter("replace", "settings saved")
        new = tomllib.loads(lab.config.read_text())
        self.assertEqual(new["agents"], self.catalog)
        self.assertEqual(new["roles"], dict(planner=ASTRA, methodology_reviewer=FABLE))
        self.assertEqual(path.read_bytes(), original)
        self.assertEqual((lab.calls(), lab.checks()), ([], []))

    def test_unresolved_and_unavailable_are_never_silently_redirected(self):
        lab = self.lab
        header = lab.config.read_text().split("[roles]")[0].replace('worker = "codex-sol"', '')
        lab.config.write_text(header)
        window = lab.open()
        window.draft()
        window.enter("g")
        options = window.enter("b", "Choose a profile for Planner")
        self.assertNotIn("to allow", options)
        window.enter(SOL, "Apply and remember")
        shown = window.enter("2", "to allow this planning request")
        self.assertEqual(shown.count("gpt-6.2-sol"), 2)
        window.enter("")
        self.assertEqual(lab.config.read_text(), header)
        lab.config.write_text(header + '[roles]\nplanner = "missing"\n')
        missing = lab.open()
        missing.draft()
        missing.enter("g")
        options = missing.enter("b", "Planner missing is not in [agents]")
        self.assertNotIn("to allow", options)
        missing.enter("", "cancelled")
        lab.config.write_text(header.split("[agents]")[0]
                              + '[agents.one]\nprovider = "codex"\nmodel = "gpt-6.2-sol"\n')
        only = lab.open()
        only.draft()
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
        first.draft()
        self.assertEqual(first.preview("b").count("gpt-6.2-sol"), 2)
        first.enter("")
        _, copy = save(first, "m", "one")
        self.assertEqual(copy["roles"], dict(planner=SOL))
        self.assertEqual(copy["agents"], {SOL: self.catalog[SOL]})

        # A bare draft can acquire the same choice later. Only the client
        # can see that the Claude login directory is unusable in this session.
        (lab.bin / "claude").chmod(0o700)
        lab.env["CLAUDE_CONFIG_DIR"] = "relative"
        lab.config.unlink()
        second = lab.open()
        draft = second.draft(REVERSAL)
        lab.config.write_text(available)
        grant = second.preview("b")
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
        first.draft(REVERSAL)
        path, copy = save(first, "p", "reviewer")
        self.assertEqual(copy["roles"], dict(methodology_reviewer=FABLE))
        self.assertEqual(copy["agents"], {FABLE: self.catalog[FABLE]})
        return path

    def test_a_copy_that_could_not_reopen_is_never_offered(self):
        lab = self.lab
        source = lab.project / "crowded.toml"
        # Measure one real copy. It leaves room for a short context.
        source.write_text(crowded(CROWD))
        first = lab.open()
        first.enter("/open ./crowded.toml", "New draft saved")
        whole, before = save(first, "m", "whole")
        room = LIMIT - len(whole.read_bytes()) - len('context = ""\n')
        self.assertLess(len(source.read_bytes()), LIMIT)
        self.assertTrue(200 < room < 900, room)
        context = "é" * (room // 2) + "x" * (room % 2)

        def files():
            return {str(path): path.read_bytes() for root in (lab.project, lab.home / "investigations")
                    for path in root.rglob("*") if path.is_file()}

        kept = files()
        window = lab.open()
        draft = draft_id(window.enter("/open whole", "New draft saved"))
        window.enter("c", "Add context")
        window.enter(context + "y", "Draft saved locally")
        window.enter("", "Save a reusable copy")
        for shelf in ("p", "m"):
            shown = window.enter(shelf, "Save a reusable copy")
            self.assertIn(f"this copy would be {LIMIT + 1} bytes and a saved question can hold {LIMIT}", shown)
            self.assertIn("Your private draft is unchanged", shown)
            for absent in ("Name the", "will contain", "to confirm", "[y/N]", "Saved "):
                self.assertNotIn(absent, shown)
        # No file, folder or staged copy was left behind.
        self.assertEqual(files(), kept)
        self.assertFalse((lab.project / "research").exists())
        window.close()

        # One byte less fits, saves to both places and opens again unchanged.
        for shelf in ("p", "m"):
            window = lab.open()
            window.enter("/open whole", "New draft saved")
            window.enter("c", "Add context")
            window.enter(context, "Draft saved locally")
            path, data = save(window, shelf, "full")
            self.assertEqual(len(path.read_bytes()), LIMIT)
            self.assertEqual(data, {**before, "context": context})
            again = lab.open()
            again.enter(f"/open {path}", "New draft saved")
            _, copied = save(again, "m", f"again-{shelf}")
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
        window = lab.open()
        draft = draft_id(window.enter("/open reviewer"))
        prompt = window.preview("b")
        self.assertIn(SOL, prompt)
        self.assertIn(FABLE, prompt)
        self.assertNotIn(OPUS, prompt)
        window.enter("")
        self.assertEqual(self.preferences(draft)[1]["roles"],
                         dict(planner=None, methodology_reviewer=FABLE))
        window.grant(window.preview("b"))
        lab.assessed(draft)
        self.assertEqual(self.preferences(draft)[1]["roles"],
                         dict(planner=SOL, methodology_reviewer=FABLE))
        self.assertEqual(lab.recipients(), [["codex", "gpt-6.2-sol"], ["claude", "claude-fable-5"]])
        lab.profiles(ASTRA, OPUS)
        window.close()
        back = lab.open()
        back.enter(draft)
        _, copy = save(back, "m", "resolved")
        self.assertEqual(copy["agents"], {n: self.catalog[n] for n in (SOL, FABLE)})
        self.assertEqual(path.read_bytes(), original)

    def test_a_colliding_default_cannot_silently_choose_a_saved_reviewer_as_planner(self):
        lab = self.lab
        self.reviewer_only()
        lab.profiles(FABLE, OPUS)
        lab.config.write_text(lab.config.read_text().replace("claude-fable-5", "claude-fable-6"))
        window = lab.open()
        draft = draft_id(window.enter("/open reviewer"))
        window.enter("g")
        options = window.enter("b", "conflicts with the saved reviewer")
        self.assertNotIn("to allow", options)
        window.enter(SOL, "Use for this investigation only")
        grant = window.enter("1", "to allow this planning request")
        self.assertIn(SOL, grant)
        self.assertIn("claude-fable-5", grant)
        self.assertNotIn("claude-fable-6", grant)
        self.assertEqual(self.preferences(draft)[1]["agents"][FABLE], self.catalog[FABLE])
        self.assertEqual((lab.calls(), lab.checks()), ([], []))

    def test_a_saved_pair_runs_with_no_global_names_or_worker(self):
        lab = self.lab
        first = lab.open()
        first.draft(REVERSAL)
        path, data = save(first, "p", "independent")
        original = path.read_bytes()
        providers = lab.config.read_text().split("[agents]")[0]
        lab.config.write_text(providers.replace('worker = "codex-sol"', ""))
        window = lab.open()
        draft = draft_id(window.enter("/open independent", "New draft saved"))
        grant = window.preview("b")
        self.assertIn("up to 2 calls", grant)
        self.assertIn(SOL, grant)
        self.assertIn(FABLE, grant)
        self.assertEqual((lab.calls(), lab.checks()), ([], []))
        window.grant(grant)
        record = lab.assessed(draft)
        self.assertEqual([c["role"] for c in lab.calls()], ["propose", "methodology"])
        self.assertEqual(lab.recipients(), [["codex", "gpt-6.2-sol"], ["claude", "claude-fable-5"]])
        self.assertEqual(len(lab.checks()), 1)
        self.assertEqual(record["inputs"]["profile"], SOL)
        self.assertEqual(record["inputs"]["reviewer"]["profile"], FABLE)
        window.close()
        lab.stop()
        lab.config.unlink()
        back = lab.open()
        back.enter(draft)
        _, retained = save(back, "m", "copied")
        self.assertEqual(retained, data)
        self.assertEqual(original, path.read_bytes())
        self.assertEqual((len(lab.calls()), len(lab.checks())), (2, 1))

    def test_a_question_without_profiles_acquires_them_only_on_admission(self):
        lab = self.lab
        lab.config.unlink()
        start = lab.open()
        start.draft()
        path, contents = save(start, "m", "bare")
        self.assertNotIn("agents", contents)
        self.assertNotIn("roles", contents)
        before = path.read_bytes()
        window = lab.open()
        draft = draft_id(window.enter("/open bare"))
        lab.profiles()
        window.preview()
        window.enter("")
        self.assertEqual((lab.calls(), lab.checks()), ([], []))
        lab.profiles(ASTRA, FABLE)
        prompt = window.preview()
        self.assertIn(ASTRA, prompt)
        window.grant(prompt)
        lab.assessed(draft)
        lab.profiles(SOL, OPUS)
        window.close()
        back = lab.open()
        back.enter(draft)
        current = back.preview("b")
        self.assertIn(ASTRA, current)
        self.assertIn(FABLE, current)
        self.assertNotIn(OPUS, current)
        self.assertEqual(path.read_bytes(), before)
        self.assertEqual((len(lab.calls()), len(lab.checks())), (3, 1))

    def test_inspection_keeps_the_original_inputs_when_settings_change(self):
        lab = self.lab
        first, second = lab.open(), lab.open()
        draft = first.draft()
        second.enter(draft)
        frozen = first.preview()
        choose(second, "planner", ASTRA)
        second.enter("2", "settings saved")
        inspected = first.enter("i", "Inspect exact eligible")
        self.assertIn(SOL, inspected)
        self.assertNotIn(ASTRA, inspected)
        self.assertNotEqual(code(frozen), code(inspected))
        first.enter(code(inspected), "settings or preview changed")
        self.assertIn(ASTRA, first.preview())
        self.assertEqual((lab.calls(), lab.checks()), ([], []))

    def test_concurrent_settings_edits_block_apply_export_and_grant(self):
        lab = self.lab
        first, second = lab.open(), lab.open()
        draft = first.draft()
        second.enter(draft)
        before = self.preferences(draft)
        choose(first, "planner", ASTRA)
        text = lab.config.read_text() + "# another writer\n"
        lab.config.write_text(text)
        first.enter("1", "environment.toml changed")
        self.assertEqual(self.preferences(draft), before)
        self.assertEqual(lab.config.read_text(), text)
        choose(first, "planner", ASTRA)
        choose(second, "reviewer", OPUS)
        second.enter("2", "settings saved")
        first.enter("1", "draft agent settings changed")
        self.assertEqual(lab.config.read_text(), text)
        stale = first.preview()
        choose(second, "reviewer", FABLE)
        second.enter("2")
        first.enter(code(stale), "settings or preview changed")
        first.enter("")
        first.enter("m")
        first.enter("old")
        choose(second, "planner", ASTRA)
        second.enter("2")
        first.enter("y", "Agent settings changed")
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
        window = lab.open()
        draft = window.draft(REVERSAL)
        grant = window.preview("b")
        for shown in (
            "quick · Claude Code · claude-sonnet-4-6 · requested effort low",
            "careful · Claude Code · claude-sonnet-4-6 · requested effort high",
            "up to 2 calls",
        ):
            self.assertIn(shown, grant)
        self.assertEqual((lab.calls(), lab.checks()), ([], []))
        window.grant(grant)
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
        window.close()
        lab.stop()
        lab.config.unlink()
        for cli in ("codex", "claude"):
            (lab.bin / cli).unlink()
        back = lab.open(lab.empty)
        back.enter(draft, "Draft reopened")
        history = back.enter("v")
        for shown in ("requested effort low", "requested effort high"):
            self.assertIn(shown, history)
        self.assertEqual((len(lab.calls()), len(lab.checks())), (2, 2))

    def test_changing_only_the_effort_voids_the_code_on_screen(self):
        lab = self.lab
        lab.efforted()
        window = lab.open()
        draft = window.draft(REVERSAL)
        for change in (dict(quick="max"), dict(careful="medium"), dict(quick=None)):
            old = window.preview("b")
            lab.efforted(**change)
            window.enter(code(old), "settings or preview changed")
            # The draft kept its own copy, so the file alone moves nothing.
            self.assertIn("requested effort low", window.preview("b"))
            window.enter("")
            lab.efforted()

        # The same model at another effort is another assignment, even when
        # the settings file has not moved.
        old = window.preview("b")
        other = lab.open()
        other.enter(draft, "Draft reopened")
        choose(other, "planner", "careful")
        other.enter("2", "settings saved")
        window.enter(code(old), "settings or preview changed")
        self.assertEqual((lab.calls(), lab.checks()), ([], []))
        new = window.preview("b")
        self.assertEqual(new.count("requested effort high"), 2)
        self.assertNotIn("requested effort low", new)
        window.grant(new)
        lab.assessed(draft)
        self.assertEqual(lab.efforts(), [["high"], ["high"]])

    def test_ask_and_no_op_change_use_one_call_and_do_not_resample_a_blocker(self):
        lab = self.lab
        lab.mode("causal")
        first, record = planned(lab)
        proposal = record["inputs"]["id"]
        original = events(lab, proposal)
        first.enter("l", "Revision needed")
        old = preview(first, "ask", ASK)
        self.assertIn(SOL, old)
        self.assertNotIn(FABLE, old)
        choose(first, "planner", ASTRA)
        changed = first.enter("2", "to allow this request")
        self.assertNotEqual(code(changed), code(old))
        self.assertNotIn(FABLE, changed)
        self.assertIn(ASTRA, changed)
        first.enter(code(old), "Cancelled")
        self.assertEqual(len(lab.calls()), 3)
        submit(first, preview(first, "ask", ASK))
        settled(lab, proposal, 4)
        first.enter("l", "Revision needed")
        first.enter("request", "already has a methodology review")
        lab.mode("no-op")
        initial = preview(first, "change", CHANGE)
        self.assertIn(FABLE, initial)
        choose(first, "reviewer", OPUS)
        confirmation = first.enter("2", "to allow this request")
        self.assertIn(OPUS, confirmation)
        self.assertNotEqual(code(confirmation), code(initial))
        submit(first, confirmation)
        history = settled(lab, proposal, 6)
        self.assertEqual(original, history[:2])
        self.assertIsNone(history[-1]["entry"]["completion"]["revision_sha256"])
        first.enter("l", "Revision needed")
        first.enter("approve", "blocks approval")
        first.enter("request", "already has a methodology review")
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
        first.enter("l", "Ready for your decision")
        prompt = first.enter("approve", "to confirm")
        first.enter(code(prompt, "confirm"), "Approval recorded")
        receipt = events(lab, proposal)[-1]["entry"]["decision"]
        first.enter("back")
        choose(first, "planner", ASTRA)
        first.enter("2", "settings saved")
        lab.configure()
        first.enter("review", receipt["id"])
        first.enter("request", "withdraw the approval")
        question = preview(first, "ask", ASK)
        self.assertIn(ASTRA, question)
        self.assertNotIn("Claude", question)
        submit(first, question)
        saved = settled(lab, proposal, 5)
        self.assertEqual(saved[2]["entry"]["decision"], receipt)
        first.enter("l", receipt["id"])
        first.enter("change", "withdraw")
        self.assertEqual(lab.recipients()[-1], ["codex", "gpt-6.3-astra"])
        self.assertEqual(len(lab.checks()), 1)

    def test_login_failure_leaves_a_plan_and_recovery_needs_only_the_reviewer(self):
        lab = self.lab
        lab.mode("deny-check-1")
        first = lab.open()
        draft = first.draft()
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
        back = lab.open(lab.empty, ("--review", proposal))
        back.enter("show", "Collect user and kernel stacks")
        back.enter("approve", "Methodology review incomplete")
        back.enter("history", "Private login check unconfirmed")
        recovery = back.enter("request", "one read-only call")
        self.assertIn(FABLE, recovery)
        self.assertNotIn(SOL, recovery)
        choose(back, "reviewer", OPUS)
        new = back.enter("2", "one read-only call")
        self.assertIn(OPUS, new)
        self.assertNotEqual(code(new), code(recovery))
        back.enter(code(recovery), "Cancelled")
        self.assertEqual((len(lab.calls()), len(lab.checks())), (2, 1))
        submit(back, back.enter("request", "one read-only call"))
        history = settled(lab, proposal, 4)
        self.assertEqual(before, history[:2])
        assessment(history, 2, None, "supported")
        self.assertEqual(lab.calls()[2]["role"], "methodology")
        self.assertEqual(lab.recipients()[2], ["claude", "claude-opus-4-6"])
        self.assertEqual((len(lab.calls()), len(lab.checks())), (3, 2))
        back.enter("l", "Ready for your decision")
        back.enter("request", "already has a methodology review")
        self.assertNotIn(b"PRIVATE_ACCOUNT", lab.database.read_bytes())

    def test_changed_assignment_after_selection_stops_before_proposal(self):
        lab = self.lab
        lab.mode("block-select")
        window = lab.open()
        draft = window.draft()
        window.grant(window.preview())
        until(lambda: (lab.login / "1.process").exists())
        other = lab.open()
        other.enter(draft)
        choose(other, "planner", ASTRA)
        other.enter("2", "settings saved")
        (lab.login / "release").touch()
        record = lab.settled(draft)
        self.assertEqual(record["inputs"]["profile"], SOL)
        self.assertEqual(record["attempts"][-1]["completion"]["message"], {"Err": "launch"})
        self.assertEqual([c["role"] for c in lab.calls()], ["select"])
        self.assertEqual(lab.checks(), [])

    def test_changed_settings_during_login_never_release_the_prompt(self):
        lab = self.lab
        lab.mode("block-check-1")
        window = lab.open()
        draft = window.draft()
        window.grant(window.preview())
        until(lambda: (lab.login / "1.auth").exists())
        lab.profiles(ASTRA, OPUS)
        (lab.login / "release").touch()
        proposal = lab.assessed(draft)["inputs"]["id"]
        result = events(lab, proposal)[1]["entry"]["completion"]["result"]
        self.assertTrue(result["preflight_confirmed"])
        self.assertEqual(result["message"], {"Err": "launch"})
        self.assertEqual((len(lab.calls()), len(lab.checks())), (2, 1))
        view = lab.open(lab.empty, ("--review", proposal))
        view.enter("approve", "Methodology review incomplete")
        self.assertIn(FABLE, view.enter("request", "one read-only call"))
        self.assertEqual((len(lab.calls()), len(lab.checks())), (2, 1))

    def test_cancel_during_subscription_check_after_client_detach(self):
        lab = self.lab
        lab.mode("block-check-1")
        window = lab.open()
        draft = window.draft()
        window.grant(window.preview())
        proposal = lab.settled(draft)["inputs"]["id"]
        until(lambda: (lab.login / "1.auth").exists())
        window.close()
        back = lab.open(lab.empty, ("--review", proposal))
        back.enter("x", "Cancellation recorded")
        history = settled(lab, proposal, 3)
        result = history[-1]["entry"]["completion"]["result"]
        self.assertEqual(result["status"], "cancelled")
        self.assertFalse(result["preflight_confirmed"])
        back.enter("l", "cancelled")
        back.enter("approve", "Methodology review incomplete")
        self.assertEqual((len(lab.calls()), len(lab.checks())), (2, 1))

    def test_disappearing_first_installation_never_uses_another_on_path(self):
        lab = self.lab
        other = lab.base / "other"
        other.mkdir()
        shutil.copy2(lab.bin / "claude", other / "claude")
        lab.env["PATH"] += os.pathsep + str(other)
        window = lab.open()
        window.draft(REVERSAL)
        grant = window.preview("b")
        (lab.bin / "claude").unlink()
        window.enter(code(grant), "settings or preview changed")
        self.assertEqual((lab.calls(), lab.checks()), ([], []))
        self.assertIn(FABLE, window.preview("b"))
        self.assertEqual((lab.calls(), lab.checks()), ([], []))

    def test_replacing_the_checked_executable_stops_before_disclosure(self):
        lab = self.lab
        lab.mode("block-check-1")
        window = lab.open()
        draft = window.draft(REVERSAL)
        window.grant(window.preview("b"))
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
        review = lab.open(lab.empty, ("--review", proposal))
        review.enter("approve", "Methodology review incomplete")
        self.assertIn(FABLE, review.enter("request", "one read-only call"))
        self.assertEqual((len(lab.calls()), len(lab.checks())), (1, 1))

    def test_losing_reviewer_never_redirects_or_runs_the_planner_again(self):
        lab = self.lab
        lab.mode("block-propose")
        first = lab.open()
        draft = first.draft()
        first.grant(first.preview())
        until(lambda: (lab.login / "2.process").exists())
        (lab.bin / "claude").unlink()
        (lab.login / "release").touch()
        proposal = lab.settled(draft)["inputs"]["id"]
        skipped = settled(lab, proposal, 1)
        self.assertEqual(skipped[0]["entry"], {"skipped": "settings"})
        self.assertEqual((len(lab.calls()), len(lab.checks())), (2, 0))
        back = lab.open(lab.empty, ("--review", proposal))
        back.enter("show", "Collect user and kernel stacks")
        back.enter("approve", "Methodology review incomplete")
        options = back.enter("request", "configured executable unavailable")
        self.assertNotIn(OPUS, options)
        self.assertIn(FABLE, options)
        self.assertNotIn("to allow", options)
        back.enter("", "Cancelled")
        lab.configure()
        options = back.enter("request", "provider is not configured")
        self.assertIn(FABLE, options)
        self.assertNotIn("to allow", options)
        back.enter("1", "Use for this investigation")
        prompt = back.enter("2", "one read-only call")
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
        draft = first.draft()
        first.grant(first.preview())
        proposal = lab.assessed(draft)["inputs"]["id"]
        self.assertEqual(len(lab.calls()), 2)
        view = lab.open(lab.empty, ("--review", proposal))
        for index, mode in enumerate(["wrong-model", "two-results", "conflicting", "web-tool"], 2):
            with self.subTest(mode=mode):
                lab.mode(mode)
                submit(view, view.enter("request", "one read-only call"))
                history = settled(lab, proposal, index * 2)
                done = history[-1]["entry"]["completion"]
                self.assertNotIn("assessment_sha256", done)
                self.assertEqual(done["result"]["validation"], "failed")
                self.assertTrue(done["result"]["preflight_confirmed"])
                self.assertEqual(done["result"]["observation"]["usage"]["output_tokens"], 11)
                view.enter("l")
                view.enter("approve", "Methodology review incomplete")
        lab.mode("duplicate-answer-key")
        submit(view, view.enter("request", "one read-only call"))
        final = settled(lab, proposal, 12)[-1]["entry"]["completion"]
        self.assertNotIn("assessment_sha256", final)
        self.assertEqual(final["result"]["validation"], "invalid_reply")
        self.assertIn('"version": 1, "version": 1', final["result"]["message"]["Ok"])
        view.enter("l")
        view.enter("approve", "Methodology review incomplete")
        self.assertEqual(len(lab.checks()), 6)
        self.assertEqual(len(lab.calls()), 7)
        for private in [b"PRIVATE_CONTEXT", b"PRIVATE_ACCOUNT", b"PRIVATE_RESULT", b"PRIVATE_DIAGNOSTIC"]:
            self.assertNotIn(private, lab.database.read_bytes())


if __name__ == "__main__":
    BINARY = Path(sys.argv.pop(1)).resolve(strict=True)
    unittest.main(verbosity=2)
