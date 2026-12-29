"""Offline acceptance of guided setup, from a home that does not exist yet."""

import json
import subprocess
import sys
import tempfile
import tomllib
import unittest
from pathlib import Path

from perspectives import ask, finished
from perspectives import start as start_round
from review import events, preview, settled, submit
from terminal import CONTEXT, HERE, QUESTION, Lab, Window, code, draft_id, until
from test_methodology import confirm, owner, request
from test_profiles import choose, save

# Declared by hand. Nothing here asks a CLI for them.
VERSION, MODEL = "0.179.0", "gpt-6.2-sol"
FIRST = ("1", VERSION, MODEL)
SAVED = "Defaults saved. Nothing sent."
ALLOW = "to allow this planning request"


def dialogue(window, lines):
    for line in lines:
        window.enter(line)


class Setup(unittest.TestCase):
    def setUp(self):
        self.fresh()

    def fresh(self, clients=("codex",)):
        self.lab = lab = Lab(BINARY)
        self.addCleanup(lab.close)
        self.addCleanup(self.check_double, lab)
        lab.clean(clients)

    def check_double(self, lab):
        failure = lab.login / "double-error"
        if failure.exists():
            self.fail(failure.read_text())

    def untouched(self):
        """Nothing ran, not even a login check or the local service."""
        self.assertEqual((self.lab.calls(), self.lab.checks()), ([], []))
        self.assertFalse((self.lab.home / "daemon.sock").exists())

    def direct(self, *lines):
        """`tho setup` up to its next prompt."""
        window = self.lab.open(self.lab.empty, ("setup",))
        dialogue(window, lines)
        return window

    def configured(self, *lines):
        window = self.direct(*lines)
        text, status = window.finish("y")
        self.assertEqual((SAVED in text, status), (True, 0), text)
        return window

    # First question and return.

    def test_first_question_return_and_second_question(self):
        lab = self.lab
        window = lab.open()
        draft = window.draft()
        self.assertEqual([p.name for p in lab.home.iterdir()], ["drafts.sqlite3"])
        window.close()

        # Leave after each answer. The question stays and settings do not start.
        for count in range(len(FIRST) + 1):
            window = lab.open()
            window.enter(draft, "Draft reopened")
            window.enter("g", "Original directory")
            window.enter("b", "No planning agent yet. Your question is saved.")
            dialogue(window, FIRST[:count])
            back = window.enter("", "[G] Generate proposal")
            self.assertIn(QUESTION, back)
            window.close()
            self.assertFalse(lab.config.exists())

        # The complete path. Every line below is something a person types.
        window = lab.open()
        typed = [draft, "g", "b", "1", VERSION, MODEL, "y"]
        dialogue(window, typed[:-1])
        ready = window.enter(typed[-1], ALLOW)
        self.assertIn(SAVED, ready)
        self.assertIn("up to 2 calls · 300 seconds total", ready)
        self.assertEqual(window.transcript.count(QUESTION), 2)
        prompts = [line.split(" › ")[0] for line in window.transcript.splitlines() if " › " in line]
        self.assertEqual(prompts, ["CLI version", "Model ID"])
        self.assertEqual(lab.config.stat().st_mode & 0o777, 0o600)
        self.assertEqual(lab.home.stat().st_mode & 0o777, 0o700)
        found = tomllib.loads(lab.config.read_text())
        self.assertEqual(found["providers"]["codex"]["executable"], str(lab.bin / "codex"))
        self.assertNotIn("worker", found)
        window.enter("", "Planning cancelled")
        window.close()

        # Setup never returns once it is done.
        before = lab.config.read_bytes()
        window = lab.open()
        window.draft("Which of two builds starts faster?")
        shown = window.preview("b")
        self.assertIn("codex-sol · Codex · gpt-6.2-sol", shown)
        self.assertNotIn("Set up", window.transcript)
        self.assertEqual(lab.config.read_bytes(), before)
        self.untouched()

    def test_corrections_keep_earlier_answers(self):
        window = self.direct("codex-cli 0.179.0")
        self.assertIn("not supported", window.transcript)
        dialogue(window, [VERSION, "--model"])
        self.assertIn("not a model ID", window.transcript)
        window.enter(MODEL, "[Y] Save defaults")
        text, status = window.finish("y")
        self.assertEqual((SAVED in text, status), (True, 0))
        self.assertEqual(window.transcript.count("CLI version › "), 2)
        self.untouched()

    def test_cancelling_a_profile_discards_its_shared_cli_change(self):
        self.fresh(("codex", "claude"))
        lab = self.lab
        original = lab.bin / "codex"
        other = lab.empty / "codex"
        other.write_bytes(original.read_bytes())
        other.chmod(0o700)
        window = self.direct("1", VERSION, MODEL, "a", "3", "p", str(other), "0.180.0")
        window.enter("", "More options")
        summary = window.enter("", "[Y] Save defaults")
        self.assertIn(SAVED, window.finish("y")[0])
        settings = tomllib.loads(lab.config.read_text())
        self.assertEqual(settings["providers"]["codex"], {
            "executable": str(original), "cli_version": VERSION, "sandbox": "read-only",
        })
        self.assertEqual(settings["agents"], {"codex-sol": {"provider": "codex", "model": MODEL}})
        self.assertIn(f"{VERSION} at {original}", summary)
        self.assertNotIn(str(other), summary)
        self.untouched()

    def test_adopting_a_bare_command_pins_the_file_shown(self):
        lab = self.lab
        lab.home.mkdir(mode=0o700)
        lab.config.write_text(
            'version = 1\n[providers.codex]\nexecutable = "codex"\n'
            f'cli_version = "{VERSION}"\nsandbox = "read-only"\n'
        )
        first = lab.bin / "codex"
        second = lab.empty / "codex"
        second.write_bytes(first.read_bytes())
        second.chmod(0o700)
        lab.env["PATH"] = f"{lab.bin}:{lab.empty}"
        window = self.direct()
        self.assertIn(f"Found Codex at {first}", window.transcript)
        summary = window.enter(MODEL, "[Y] Save defaults")
        self.assertIn(SAVED, window.finish("y")[0])
        saved = tomllib.loads(lab.config.read_text())
        self.assertEqual(saved["providers"]["codex"]["executable"], str(first))
        self.assertIn(f"{VERSION} at codex → {VERSION} at {first}", summary)

        first.unlink()
        window = lab.open()
        window.draft()
        window.enter("g")
        shown = window.enter("b", "configured executable unavailable")
        self.assertNotIn(ALLOW, shown)
        self.untouched()

    def test_two_efforts_of_one_claude_model_from_setup_to_a_copy(self):
        self.fresh(("claude",))
        lab = self.lab
        sonnet = "claude-sonnet-4-6"
        window = self.direct("2.1.353", sonnet, "a", "4", "1", "n", "quick")
        menu = window.enter("4") + window.enter("quick", "[M] Model ID")
        self.assertIn("[E] Effort", menu)
        self.assertNotIn("[R] Reasoning effort", menu)
        self.assertIn("Type low, medium, high, max or default.", window.enter("e", "Effort › "))
        self.assertIn("Not changed", window.enter("xhigh"))
        dialogue(window, ["4", "quick", "e", "low", "3", "1", sonnet])
        dialogue(window, ["4", "claude-sonnet", "n", "careful", "4", "careful", "e", "high"])
        summary = window.enter("", "[Y] Save defaults")
        self.assertIn("requested effort low", summary)
        self.assertIn("requested effort high", summary)
        self.assertIn(SAVED, window.finish("y")[0])
        profiles = {name: {"provider": "claude", "model": sonnet, "options": {"effort": level}}
                    for name, level in (("quick", "low"), ("careful", "high"))}
        self.assertEqual(tomllib.loads(lab.config.read_text())["agents"], profiles)

        # Enter keeps the level, and an unchanged save keeps the bytes.
        before = lab.config.read_bytes()
        window = self.direct("a", "4", "careful", "e", "", "")
        self.assertIn("Nothing changed", window.finish("y")[0])
        self.assertEqual(lab.config.read_bytes(), before)

        # A draft and its copy carry the option, and the copy opens again.
        window = lab.open()
        window.draft("Which build is slower?")
        choose(window, "reviewer", "careful")
        window.enter("1", "Back to draft")
        copy, data = save(window, "m", "both")
        self.assertEqual(data["agents"], profiles)
        self.configured("a", "4", "careful", "e", "default", "")
        saved = tomllib.loads(lab.config.read_text())["agents"]
        self.assertEqual(saved, {**profiles, "careful": {"provider": "claude", "model": sonnet}})
        window = lab.open()
        window.enter("/open both", "New draft saved")
        shown = window.preview("b")
        self.assertIn("requested effort low", shown)
        self.assertIn("requested effort high", shown)
        self.assertEqual(tomllib.loads(copy.read_text()), data)
        self.untouched()

    # Fresh home and conflicting edits.

    def test_two_creators_leave_one_complete_file(self):
        lab = self.lab
        windows = [self.direct(VERSION, model) for model in (MODEL, "gpt-6.3-astra")]
        for window in windows:
            window.send("y")
        ended = [window.finish() for window in windows]
        self.assertEqual(sorted(status for _, status in ended), [0, 1])
        won = [status for _, status in ended].index(0)
        self.assertIn(SAVED, ended[won][0])
        self.assertIn("Preview again", ended[1 - won][0])
        saved = lab.config.read_text()
        self.assertIn((MODEL, "gpt-6.3-astra")[won], saved)
        self.assertNotIn((MODEL, "gpt-6.3-astra")[1 - won], saved)
        self.assertEqual([p.name for p in lab.home.iterdir()], ["environment.toml"])
        self.untouched()

    def test_setup_and_remembered_defaults_never_overwrite_each_other(self):
        self.fresh(("codex", "claude"))
        lab = self.lab
        lab.home.mkdir(mode=0o700)
        lab.profiles()
        remembering = lab.open()
        remembering.draft()
        choose(remembering, "reviewer", "codex-astra")
        editing = self.direct("a", "5", "120", "")
        remembering.enter("1", "Back to draft")
        kept = lab.config.read_bytes()
        text, status = editing.finish("y")
        self.assertEqual(status, 1)
        self.assertIn("Preview again", text)
        self.assertEqual(lab.config.read_bytes(), kept)

        # The other order. The draft's older view cannot win either.
        choose(remembering, "reviewer", "claude-fable")
        self.configured("a", "5", "120", "")
        kept = lab.config.read_bytes()
        remembering.enter("1", "Preview again")
        self.assertEqual(lab.config.read_bytes(), kept)
        self.assertEqual(tomllib.loads(kept.decode())["max_elapsed_seconds"], 120)
        self.untouched()

    def test_a_question_edited_during_setup_is_never_previewed_with_old_words(self):
        lab = self.lab
        window = lab.open()
        draft = window.draft()
        window.enter("g")
        window.enter("b", "[1] Set up an agent")
        dialogue(window, FIRST)
        editor = lab.open()
        editor.enter(draft, "Draft reopened")
        editor.enter("e")
        editor.enter("Which stacks differ on tree?", "Draft saved locally")
        after = window.enter("y", SAVED)
        self.assertIn("Type L to reload", after)
        self.assertNotIn(ALLOW, after)
        window.enter("l", "Which stacks differ on tree?")
        self.assertIn("Which stacks differ on tree?", window.preview("b"))
        self.untouched()

    def test_setup_works_beside_a_running_owner(self):
        lab = self.lab
        lab.home.mkdir(mode=0o700)
        with owner(lab):
            self.configured(VERSION, MODEL)
            self.configured("a", "5", "60", "")
        self.assertEqual(tomllib.loads(lab.config.read_text())["max_elapsed_seconds"], 60)
        self.assertEqual((lab.calls(), lab.checks()), ([], []))

    def test_a_lost_executable_is_named_and_never_replaced_silently(self):
        lab = self.lab
        elsewhere = lab.base / "elsewhere"
        elsewhere.mkdir()
        other = elsewhere / "codex"
        other.write_bytes((lab.bin / "codex").read_bytes())
        other.chmod(0o700)
        window = lab.open()
        window.draft()
        window.enter("g")
        window.enter("b")
        dialogue(window, FIRST)

        # It goes while the summary is open. A second copy stays on PATH.
        lab.env["PATH"] = f"{lab.bin}:{elsewhere}"
        (lab.bin / "codex").unlink()
        after = window.enter("y", "Planning unavailable")
        self.assertNotIn(ALLOW, after)
        window.close()

        # A later question already holds the saved agent. Another copy on
        # PATH is not taken for it, and the way to repair it is named.
        window = lab.open()
        window.draft("Which build is slower?")
        window.enter("g")
        shown = window.enter("b", "configured executable unavailable")
        self.assertIn("Run tho setup to add or repair one. The draft is safe.", shown)
        self.assertNotIn("Set up an agent", shown)

        repair = self.direct()
        self.assertIn(f"Codex is configured at {lab.bin / 'codex'}, which is missing", repair.transcript)
        self.assertIn(f"[1] Codex at {other}", repair.transcript)
        self.assertNotIn("CLI version › ", repair.transcript)
        repair.enter("1", f"Found Codex at {other}")
        repair.enter("0.180.0", "Also affects codex-sol (planner, reviewer)")
        self.assertEqual(repair.finish("y")[1], 0)
        self.assertIn(MODEL, window.preview("b"))
        self.untouched()

    def test_unusable_files_are_explained_and_kept(self):
        lab = self.lab
        lab.home.mkdir(mode=0o700)
        elsewhere = lab.base / "elsewhere.toml"
        elsewhere.write_text("version = 1\n")
        for text, reason in (
            ("version = 1\nworker = 'PRIVATE\n", "line 2"),
            ("version = 1\n[codex]\nmodel = 'PRIVATE'\n", "codex"),
            ("version = 1\nmax_elapsed_seconds = 'PRIVATE'\n", "line 2"),
            ("version = 1\n[agents.one]\nprovider = 'PRIVATE'\n", "line 3 (provider)"),
            ("version = 1\n[agents.one]\ncost = 'PRIVATE'\n", "line 3 (cost)"),
            ("version = 1\n[agents.one.options]\nreasoning_effort = 'PRIVATE'\n", "line 3"),
            ("version = 1\n[pools.solo]\nagents = ['PRIVATE']\n", "not in [agents]"),
            (None, "environment.toml"),
        ):
            with self.subTest(text=text):
                lab.config.unlink(missing_ok=True)
                if text is None:
                    lab.config.symlink_to(elsewhere)
                else:
                    lab.config.write_text(text)
                # A fast refusal can close the macOS PTY before the reader
                # drains it. Keep stdin and stdout interactive and require
                # the diagnostic on its own stream, even after child exit.
                with tempfile.TemporaryFile() as errors:
                    window = Window(lab, lab.empty, ("setup",), prompts=False, stderr=errors)
                    self.addCleanup(window.close)
                    output, status = window.finish()
                    errors.seek(0)
                    shown = errors.read().decode()
                self.assertEqual(status, 1, shown)
                self.assertIn(reason, shown)
                self.assertIn("never replaces settings it cannot use", shown)
                self.assertNotIn("PRIVATE", output + shown)
                self.assertEqual(lab.config.is_symlink(), text is None)
                self.assertEqual(lab.config.read_text(), text or "version = 1\n")
        window = lab.open()
        window.draft()
        window.enter("g")
        self.assertNotIn("Set up an agent", window.enter("b", "Planning unavailable"))
        self.untouched()

    def test_cancel_a_lost_terminal_and_no_terminal_write_nothing(self):
        lab = self.lab
        text, status = self.direct(VERSION, MODEL).finish("")
        self.assertEqual((text.splitlines()[-1], status), ("Setup cancelled. No settings saved.", 0))
        window = self.direct(VERSION, MODEL)
        window.close()
        for given in (b"", b"0.179.0\ngpt-6.2-sol\ny\n"):
            done = subprocess.run([lab.binary, "setup"], cwd=lab.empty, env=lab.env,
                                  input=given, capture_output=True, timeout=20)
            self.assertEqual((done.returncode, done.stdout), (2, b""))
            self.assertIn(b"needs a terminal", done.stderr)
        self.assertFalse(lab.home.exists())
        self.untouched()

    # Full catalog and portability.

    def test_the_whole_catalog_survives_and_copies_keep_their_own_models(self):
        self.fresh(("codex", "claude"))
        lab = self.lab
        lab.home.mkdir(mode=0o700)
        lab.pooled()
        before = lab.config.read_text()
        window = lab.open()
        window.draft()
        copy, data = save(window, "m", "older")
        original = copy.read_bytes()
        self.assertEqual(data["pools"]["research"]["max_parallel"], 2)

        self.configured(
            "a",
            "3", "1", "gpt-6.2-luna",  # A spare. No role uses it.
            "2", "codex-sol",  # The reviewer now stays when the planner moves.
            "4", "codex-astra", "m", "gpt-7-astra",
            "6", "research", "claude-fable codex-astra", "1",
            "",
        )
        text = lab.config.read_text()
        saved = tomllib.loads(text)
        self.assertEqual(saved["agents"]["codex-luna"], {"provider": "codex", "model": "gpt-6.2-luna"})
        self.assertEqual(saved["roles"]["methodology_reviewer"], "codex-sol")
        self.assertEqual(saved["agents"]["codex-astra"]["model"], "gpt-7-astra")
        self.assertNotIn("cost", saved["agents"]["codex-astra"])
        self.assertEqual(saved["pools"]["research"],
                         {"agents": ["claude-fable", "codex-astra"], "max_parallel": 1})
        for line in before.splitlines()[:2]:
            self.assertIn(line, text)
        self.assertEqual(saved["worker"], "codex-sol")

        # An unchanged save after a restart keeps the spare and the bytes.
        window = self.direct("a")
        self.assertIn("[3] Add a profile     4 in the catalog", window.transcript)
        window.enter("")
        self.assertIn("Nothing changed", window.finish("y")[0])
        self.assertEqual(lab.config.read_text(), text)

        # The older copy keeps its model, and only its own exact match a rating.
        window = lab.open()
        draft = draft_id(window.enter("/open older", "New draft saved"))
        window.enter("c", "Add context")
        window.enter(CONTEXT, "Draft saved locally")
        window.grant(window.preview())
        proposal = lab.assessed(draft)["inputs"]["id"]
        window.enter("l", "Type review to open")
        window.enter("review", "Ready for your decision")
        prompt = ask(window, "all")
        self.assertIn("codex-astra   Codex · gpt-6.3-astra · reasoning effort high · cost unknown", prompt)
        self.assertIn("up to 1 at once", prompt)
        self.assertNotIn("gpt-7-astra", prompt)
        start_round(window, prompt)
        finished(lab, proposal)
        self.assertEqual(copy.read_bytes(), original)

        # Later settings change no decision that was already made.
        confirm(window)
        decided = events(lab, proposal)
        self.configured("a", "4", "codex-sol", "t", "Another private note.", "")
        self.assertEqual(events(lab, proposal), decided)
        again = lab.open(lab.empty, ("--review", proposal))
        self.assertIn("Approved", again.transcript)

        # `save` also refuses every private field in the copy.
        window = lab.open()
        window.draft("Which build is slower?")
        _, data = save(window, "p", "newer")
        self.assertNotIn("codex-luna", data["agents"])
        self.assertEqual(data["agents"]["codex-astra"]["model"], "gpt-7-astra")
        for private in ("cost", "description", "Another private note", "competing explanations"):
            self.assertNotIn(private, (lab.project / "research/newer.toml").read_text())

    # Interrupted review.

    def paused(self, *, inherited=False):
        lab = self.lab
        if inherited:
            lab.home.mkdir(mode=0o700)
            lab.config.write_text(
                'version = 1\nworker = "codex-sol"\n[providers.codex]\nexecutable = "codex"\n'
                f'cli_version = "{VERSION}"\nsandbox = "read-only"\n[agents]\n'
                f'codex-sol = {{provider = "codex", model = "{MODEL}"}}\n'
                'other = {provider = "codex", model = "gpt-6.3-astra"}\n'
            )
        else:
            self.configured(VERSION, MODEL)
        lab.mode("block-propose")
        window = lab.open()
        draft = window.draft()
        window.grant(window.preview())
        until(lambda: (lab.login / "2.process").exists())
        return draft

    def test_an_unchanged_save_lets_the_granted_review_run(self):
        lab = self.lab
        draft = self.paused()
        self.assertIn("Nothing changed", self.direct().finish("y")[0])
        (lab.login / "release").touch()
        proposal = lab.assessed(draft)["inputs"]["id"]
        self.assertEqual([c["role"] for c in lab.calls()], ["select", "propose", "methodology"])
        self.assertEqual(len(events(lab, proposal)), 2)

    def test_restoring_inherited_defaults_keeps_the_granted_review(self):
        lab = self.lab
        draft = self.paused(inherited=True)
        before = lab.config.read_bytes()
        identity = lab.config.stat()
        for moves in (("1", "other", "1", "codex-sol"), ("5", "120", "5", "300")):
            window = self.direct("a", *moves)
            summary = window.enter("", "[Y] Save defaults")
            self.assertNotIn("may expire", summary)
            self.assertIn("Nothing changed", window.finish("y")[0])
            self.assertEqual(lab.config.read_bytes(), before)
            after = lab.config.stat()
            self.assertEqual((identity.st_ino, identity.st_ctime_ns), (after.st_ino, after.st_ctime_ns))
        (lab.login / "release").touch()
        lab.assessed(draft)
        self.assertEqual([c["role"] for c in lab.calls()], ["select", "propose", "methodology"])

    def test_a_note_edit_keeps_the_plan_and_needs_a_new_request(self):
        lab = self.lab
        draft = self.paused()
        window = self.configured("a", "4", "codex-sol", "t", "Quick checks.", "")
        self.assertIn("pending calls may stop", window.transcript)
        (lab.login / "release").touch()
        record = lab.settled(draft)
        proposal = record["inputs"]["id"]
        history = settled(lab, proposal, 1)
        self.assertEqual(history[0]["entry"], {"skipped": "settings"})
        self.assertEqual(len(lab.calls()), 2)

        back = lab.open(lab.empty, ("--review", proposal))
        self.assertIn("previewed operator settings", back.transcript)
        back.enter("show", "Collect user and kernel stacks")
        back.enter("approve", "Methodology review incomplete")
        self.assertEqual(len(lab.calls()), 2)
        lab.mode("ok")
        submit(back, request(back))
        settled(lab, proposal, 3)
        self.assertEqual([c["role"] for c in lab.calls()], ["select", "propose", "methodology"])
        self.assertEqual(lab.settled(draft), record)
        back.enter("l", "Ready for your decision")

    # Sweep #92.

    def sweep(self, scope, limit):
        lab = self.lab
        window = lab.open()
        draft = window.draft()
        window.enter("c", "Add context")
        window.enter(CONTEXT, "Draft saved locally")
        window.enter("g", "Original directory")
        window.enter(scope, "No planning agent yet.")
        dialogue(window, FIRST)
        prompt = window.enter("y", ALLOW)
        self.assertIn(f"up to {limit} calls", prompt)
        self.assertIn("300 seconds total", prompt)
        self.untouched()

        # Saving was no consent. Only this separate code is.
        window.grant(prompt)
        record = lab.settled(draft)
        lab.check_wire(record)
        window.close()
        return draft, record

    def reopened(self, *args):
        """Rereading needs neither the owner, the settings nor a CLI."""
        lab = self.lab
        lab.stop()
        lab.config.unlink()
        (lab.bin / "codex").unlink()
        before = len(lab.calls())
        window = lab.open(lab.empty, args)
        self.assertEqual(len(lab.calls()), before)
        return window

    def test_sweep_from_a_clean_home_with_an_inventory(self):
        lab = self.lab
        draft, record = self.sweep("d", 3)
        lab.assessed(draft)
        self.assertEqual([c["role"] for c in lab.calls()], ["select", "propose", "methodology"])
        self.assertEqual(lab.recipients(), [["codex", MODEL]] * 3)
        window = self.reopened("--review", record["inputs"]["id"])
        self.assertIn("Hold tuning", window.transcript)
        shown = window.enter("show", "one matched profile pair per workload as a feasibility check")
        for open_question in (
            "Still unknown · Repeatability and the value of tuning remain open.",
            "Keep all unassigned CPU unexplained.",
            "Hold tuning. Decide whether a poll change warrants investigation.",
        ):
            self.assertIn(open_question, shown)
        self.assertNotIn("Approved", window.transcript)
        self.assertEqual(len(lab.calls()), 3)

    def test_sweep_from_a_clean_home_with_a_brief_only(self):
        lab = self.lab
        draft, record = self.sweep("b", 2)
        # The brief holds no measurement, so the planner asks for one. There
        # is no plan to review, and the second call is never made.
        self.assertEqual([c["role"] for c in lab.calls()], ["propose"])
        self.assertFalse(record["selected"])
        window = self.reopened()
        window.enter(draft, "Can you paste the issue text")
        self.assertEqual(len(lab.calls()), 1)


if __name__ == "__main__":
    BINARY = Path(sys.argv.pop(1)).resolve(strict=True)
    unittest.main(verbosity=2)
