"""Exercise the shared setup transaction, starting with an absent home."""

import json
import subprocess
import sys
import tomllib
import unittest
from pathlib import Path

from perspectives import ask, finished
from perspectives import start as start_round
from review import events, settled, submit
from fixture import CONTEXT, QUESTION, Lab, until
from test_methodology import confirm, owner, request
from test_profiles import choose, save

# Declared by hand. Nothing here asks a CLI for them.
VERSION, MODEL = "0.179.0", "gpt-6.2-sol"


def install(provider, path, version=VERSION):
    return {"install": dict(provider=provider, executable=str(path), version=version)}


def add(model, provider="codex", name=None):
    return {"add": dict(name=name, profile=dict(provider=provider, model=model))}


def effort(name, value):
    return {"option": dict(name=name, key="effort", value=value)}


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

    def defaults(self, model=MODEL):
        return [install("codex", self.lab.bin / "codex"), add(model),
                {"planner": "codex-" + model.split("-")[-1]}]

    def direct(self, *changes):
        client = self.lab.open(self.lab.empty)
        return client.call("setup", changes=changes)

    def configured(self, *changes):
        offer = self.direct(*changes)
        self.assertEqual(offer.client.commit(offer), "true")
        return offer

    def unchanged(self, *changes):
        offer = self.direct(*changes)
        self.assertEqual(offer, "")
        self.assertEqual(offer.client.commit(offer), "false")

    def test_first_question_return_and_second_question(self):
        lab = self.lab
        client = lab.open()
        draft = client.create(QUESTION)
        self.assertEqual([p.name for p in lab.home.iterdir()], ["drafts.sqlite3"])
        client.close()

        changes = self.defaults()
        for count in range(len(changes) + 1):
            client = lab.open(saved=draft)
            self.assertIn("No planning agent yet", client.preview(inventory=False, error=True))
            client.call("setup", changes=changes[:count])
            client.discard()
            client.close()
            self.assertIn(QUESTION, lab.history(draft))
            self.assertFalse(lab.config.exists())

        client = lab.open(saved=draft)
        inventory = json.loads(client.call("inventory"))
        self.assertEqual(inventory["installed"], [["codex", str(lab.bin / "codex")]])
        self.assertEqual(client.commit(client.call("setup", changes=changes)), "true")
        ready = client.preview(inventory=False)
        self.assertIn("up to 2 calls · 300 seconds total", ready)
        self.assertEqual(lab.config.stat().st_mode & 0o777, 0o600)
        self.assertEqual(lab.home.stat().st_mode & 0o777, 0o700)
        found = tomllib.loads(lab.config.read_text())
        self.assertEqual(found["providers"]["codex"]["executable"], str(lab.bin / "codex"))
        self.assertNotIn("worker", found)
        client.discard()
        client.close()

        # A later question uses those defaults without changing the file.
        before = lab.config.read_bytes()
        client = lab.open()
        client.create("Which of two builds starts faster?")
        shown = client.preview(inventory=False)
        self.assertIn("codex-sol · Codex · gpt-6.2-sol", shown)
        self.assertIn(QUESTION, lab.history(draft))
        self.assertEqual(lab.config.read_bytes(), before)
        self.untouched()

    def test_corrections_keep_earlier_answers(self):
        lab = self.lab
        client = lab.open()
        invalid = install("codex", lab.bin / "codex", "codex-cli 0.179.0")
        client.call("setup", "number alone", changes=[invalid], error=True)
        cli = self.defaults()[0]
        client.call("setup", "not a model ID", changes=[cli, add("--model")], error=True)
        self.assertFalse(lab.config.exists())
        summary = self.configured(cli, add(MODEL), {"planner": "codex-sol"})
        self.assertIn(f"{VERSION} at {lab.bin / 'codex'}", summary)
        self.assertIn(MODEL, summary)
        self.untouched()

    def test_cancelling_a_profile_discards_its_shared_cli_change(self):
        self.fresh(("codex", "claude"))
        lab = self.lab
        original = lab.bin / "codex"
        other = lab.empty / "codex"
        other.write_bytes(original.read_bytes())
        other.chmod(0o700)
        proposal = self.direct(*self.defaults(), install("codex", other, "0.180.0"))
        self.assertIn(str(other), proposal)
        proposal.client.discard()
        self.assertFalse(lab.config.exists())
        summary = self.configured(*self.defaults())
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
        inventory = json.loads(lab.open().call("inventory"))
        self.assertEqual(inventory["installed"], [["codex", str(first)], ["codex", str(second)]])
        summary = self.configured(*self.defaults())
        saved = tomllib.loads(lab.config.read_text())
        self.assertEqual(saved["providers"]["codex"]["executable"], str(first))
        self.assertIn(f"{VERSION} at codex → {VERSION} at {first}", summary)

        first.unlink()
        client = lab.open()
        client.create(QUESTION)
        self.assertIn("configured executable unavailable", client.preview(inventory=False, error=True))
        self.untouched()

    def test_two_efforts_of_one_claude_model_from_setup_to_a_copy(self):
        self.fresh(("claude",))
        lab = self.lab
        sonnet = "claude-sonnet-4-6"
        first = [install("claude", lab.bin / "claude", "2.1.353"),
                 add(sonnet, "claude", "quick"), {"planner": "quick"}]
        invalid = lab.open()
        invalid.call("setup", "value unavailable",
                    changes=first + [effort("quick", "xhigh")], error=True)
        invalid.call("setup", "unsupported setting", changes=first + [
            {"option": dict(name="quick", key="reasoning_effort", value="high")}
        ], error=True)
        self.assertFalse(lab.config.exists())
        summary = self.configured(*first, effort("quick", "low"), add(sonnet, "claude", "careful"),
                                  effort("careful", "high"))
        self.assertIn("requested effort low", summary)
        self.assertIn("requested effort high", summary)
        profiles = {name: {"provider": "claude", "model": sonnet, "options": {"effort": level}}
                    for name, level in (("quick", "low"), ("careful", "high"))}
        self.assertEqual(tomllib.loads(lab.config.read_text())["agents"], profiles)

        before = lab.config.read_bytes()
        self.unchanged(effort("careful", "high"))
        self.assertEqual(lab.config.read_bytes(), before)

        # A draft and its copy carry the option, and the copy opens again.
        client = lab.open()
        client.create("Which build is slower?")
        choose(client, "reviewer", "careful")
        copy, data = save(client, "personal", "both")
        self.assertEqual(data["agents"], profiles)
        self.configured(effort("careful", None))
        saved = tomllib.loads(lab.config.read_text())["agents"]
        self.assertEqual(saved, {**profiles, "careful": {"provider": "claude", "model": sonnet}})
        client = lab.open()
        client.import_file(copy)
        shown = client.preview(inventory=False)
        self.assertIn("requested effort low", shown)
        self.assertIn("requested effort high", shown)
        self.assertEqual(tomllib.loads(copy.read_text()), data)
        self.untouched()

    # Fresh home and conflicting edits.

    def test_two_creators_leave_one_complete_file(self):
        lab = self.lab
        models = (MODEL, "gpt-6.3-astra")
        offers = [self.direct(*self.defaults(model)) for model in models]
        for offer in offers:
            offer.client.submit(offer)
        ended = [offer.client.receive(error=None) for offer in offers]
        self.assertEqual(ended.count("true"), 1)
        won = ended.index("true")
        self.assertIn("Preview again", ended[1 - won])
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
        remembering.create(QUESTION)
        first = remembering.settings(reviewer="codex-astra", remember=True)
        editing = self.direct({"limit": 120})
        remembering.commit(first)
        kept = lab.config.read_bytes()
        editing.client.commit(editing, "Preview again", error=True)
        self.assertEqual(lab.config.read_bytes(), kept)

        # The other order. The draft's older view cannot win either.
        pending = remembering.settings(reviewer="claude-fable", remember=True)
        self.configured({"limit": 120})
        kept = lab.config.read_bytes()
        remembering.commit(pending, "Preview again", error=True)
        self.assertEqual(lab.config.read_bytes(), kept)
        self.assertEqual(tomllib.loads(kept.decode())["max_elapsed_seconds"], 120)
        self.untouched()

    def test_a_question_edited_during_setup_is_never_previewed_with_old_words(self):
        lab = self.lab
        client = lab.open()
        draft = client.create(QUESTION)
        setup = client.call("setup", changes=self.defaults())
        editor = lab.open(saved=draft)
        editor.save_edit({"question": "Which stacks differ on tree?"})
        self.assertEqual(client.commit(setup), "true")
        self.assertIn("draft revision changed", client.preview(inventory=False, error=True))
        self.assertIsNone(client.pending)
        client.reload("Which stacks differ on tree?")
        self.assertIn("Which stacks differ on tree?", client.preview(inventory=False))
        self.untouched()

    def test_setup_works_beside_a_running_owner(self):
        lab = self.lab
        lab.home.mkdir(mode=0o700)
        with owner(lab):
            self.configured(*self.defaults())
            self.configured({"limit": 60})
        self.assertEqual(tomllib.loads(lab.config.read_text())["max_elapsed_seconds"], 60)
        self.assertEqual((lab.calls(), lab.checks()), ([], []))

    def test_a_lost_executable_is_named_and_never_replaced_silently(self):
        lab = self.lab
        elsewhere = lab.base / "elsewhere"
        elsewhere.mkdir()
        other = elsewhere / "codex"
        other.write_bytes((lab.bin / "codex").read_bytes())
        other.chmod(0o700)
        client = lab.open()
        client.create(QUESTION)
        first = client.call("setup", changes=self.defaults())

        # A second executable stays on PATH while the selected one vanishes.
        lab.env["PATH"] = f"{lab.bin}:{elsewhere}"
        (lab.bin / "codex").unlink()
        self.assertEqual(client.commit(first), "true")
        self.assertIn("unavailable", client.preview(inventory=False, error=True))
        client.close()

        client = lab.open()
        client.create("Which build is slower?")
        self.assertIn("configured executable unavailable", client.preview(inventory=False, error=True))
        inventory = json.loads(client.call("inventory"))
        self.assertEqual(inventory["missing"], [str(lab.bin / "codex")])
        self.assertEqual(inventory["installed"], [["codex", str(other)]])
        summary = self.configured(install("codex", other, "0.180.0"))
        self.assertIn("Also affects codex-sol (planner, reviewer)", summary)
        self.assertIn(MODEL, client.preview(inventory=False))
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
                client = lab.open()
                shown = client.call("setup", changes=self.defaults(), error=True)
                self.assertIn(reason, shown)
                self.assertNotIn("PRIVATE", shown)
                self.assertIsNone(client.pending)
                self.assertEqual(lab.config.is_symlink(), text is None)
                self.assertEqual(lab.config.read_text(), text or "version = 1\n")
        client = lab.open()
        client.create(QUESTION)
        client.preview(inventory=False, error=True)
        self.assertIsNone(client.pending)
        self.untouched()

    def test_discard_disconnect_and_redirected_input_write_nothing(self):
        lab = self.lab
        self.direct(*self.defaults()).client.discard()
        self.direct(*self.defaults()).client.disconnect()
        for given in (b"", b"0.179.0\ngpt-6.2-sol\ny\n"):
            done = subprocess.run([lab.binary, "setup"], cwd=lab.empty, env=lab.env,
                                  input=given, capture_output=True, timeout=20)
            self.assertEqual((done.returncode, done.stdout), (2, b""))
            self.assertIn(b"setup", done.stderr)
        self.assertFalse(lab.home.exists())
        self.untouched()

    # Full catalog and portability.

    def test_the_whole_catalog_survives_and_copies_keep_their_own_models(self):
        self.fresh(("codex", "claude"))
        lab = self.lab
        lab.home.mkdir(mode=0o700)
        lab.pooled()
        before = lab.config.read_text()
        client = lab.open()
        client.create(QUESTION)
        copy, data = save(client, "personal", "older")
        original = copy.read_bytes()
        self.assertEqual(data["pools"]["research"]["max_parallel"], 2)

        self.configured(
            add("gpt-6.2-luna"),
            {"reviewer": "codex-sol"},
            {"reassign": dict(name="codex-astra", profile=dict(provider="codex", model="gpt-7-astra"))},
            {"pool": dict(name="research", pool=dict(agents=["claude-fable", "codex-astra"], max_parallel=1))},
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
        inventory = json.loads(lab.open().call("inventory"))
        self.assertEqual(len(inventory["names"]), 4)
        self.assertIn("research", inventory["pool"])
        self.assertTrue(any("codex-luna" in row for row in inventory["spares"]))
        self.unchanged()
        self.assertEqual(lab.config.read_text(), text)

        # The older copy keeps its model, and only its own exact match a rating.
        client = lab.open()
        client.import_file(copy)
        draft = client.draft_id
        client.save_edit({"add": CONTEXT})
        client.grant(client.preview())
        proposal = lab.assessed(draft)["inputs"]["id"]
        client.reload("Ready for your decision")
        prompt = ask(client, "all")
        self.assertIn("codex-astra   Codex · gpt-6.3-astra · reasoning effort high · cost unknown", prompt)
        self.assertIn("up to 1 at once", prompt)
        self.assertNotIn("gpt-7-astra", prompt)
        start_round(client, prompt)
        finished(lab, proposal)
        self.assertEqual(copy.read_bytes(), original)

        # Later settings change no decision that was already made.
        client.reload()
        confirm(client)
        decided = events(lab, proposal)
        self.configured({"note": dict(name="codex-sol", text="Another private note.")})
        self.assertEqual(events(lab, proposal), decided)
        again = lab.open(lab.empty, review=True, saved=proposal)
        self.assertIn("Approved", again.transcript)

        # `save` also refuses every private field in the copy.
        client = lab.open()
        client.create("Which build is slower?")
        _, data = save(client, "project", "newer")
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
            self.configured(*self.defaults())
        lab.mode("block-propose")
        client = lab.open()
        draft = client.create(QUESTION)
        client.grant(client.preview())
        until(lambda: (lab.login / "2.process").exists())
        return draft

    def test_an_unchanged_save_lets_the_granted_review_run(self):
        lab = self.lab
        draft = self.paused()
        self.unchanged()
        (lab.login / "release").touch()
        proposal = lab.assessed(draft)["inputs"]["id"]
        self.assertEqual([c["role"] for c in lab.calls()], ["select", "propose", "methodology"])
        self.assertEqual(len(events(lab, proposal)), 2)

    def test_restoring_inherited_defaults_keeps_the_granted_review(self):
        lab = self.lab
        draft = self.paused(inherited=True)
        before = lab.config.read_bytes()
        identity = lab.config.stat()
        for moves in (({"planner": "other"}, {"planner": "codex-sol"}),
                      ({"limit": 120}, {"limit": 300})):
            self.unchanged(*moves)
            self.assertEqual(lab.config.read_bytes(), before)
            after = lab.config.stat()
            self.assertEqual((identity.st_ino, identity.st_ctime_ns), (after.st_ino, after.st_ctime_ns))
        (lab.login / "release").touch()
        lab.assessed(draft)
        self.assertEqual([c["role"] for c in lab.calls()], ["select", "propose", "methodology"])

    def test_a_note_edit_keeps_the_plan_and_needs_a_new_request(self):
        lab = self.lab
        draft = self.paused()
        summary = self.configured({"note": dict(name="codex-sol", text="Quick checks.")})
        self.assertIn("Quick checks.", summary)
        (lab.login / "release").touch()
        record = lab.settled(draft)
        proposal = record["inputs"]["id"]
        history = settled(lab, proposal, 1)
        self.assertEqual(history[0]["entry"], {"skipped": "settings"})
        self.assertEqual(len(lab.calls()), 2)

        back = lab.open(lab.empty, review=True, saved=proposal)
        self.assertIn("previewed operator settings", back.transcript)
        back.view("plan", "Collect user and kernel stacks")
        back.decision("approve", "Methodology review incomplete", error=True)
        self.assertEqual(len(lab.calls()), 2)
        lab.mode("ok")
        submit(back, request(back))
        settled(lab, proposal, 3)
        self.assertEqual([c["role"] for c in lab.calls()], ["select", "propose", "methodology"])
        self.assertEqual(lab.settled(draft), record)
        back.reload("Ready for your decision")

    # Sweep #92.

    def sweep(self, *, inventory, limit):
        lab = self.lab
        client = lab.open()
        draft = client.create(QUESTION)
        client.save_edit({"add": CONTEXT})
        self.assertIn("No planning agent yet", client.preview(inventory=inventory, error=True))
        self.configured(*self.defaults())
        self.untouched()
        prompt = client.preview(inventory=inventory)
        self.assertIn(f"up to {limit} calls", prompt)
        self.assertIn("300 seconds total", prompt)
        self.untouched()

        # Only a separate grant may start the owner.
        client.grant(prompt)
        record = lab.settled(draft)
        lab.check_wire(record)
        client.close()
        return draft, record

    def reopened(self, identity):
        """Rereading needs neither the owner, the settings nor a CLI."""
        lab = self.lab
        lab.stop()
        lab.config.unlink()
        (lab.bin / "codex").unlink()
        before = len(lab.calls())
        client = lab.reader(identity)
        client.view()
        self.assertEqual(len(lab.calls()), before)
        return client

    def test_sweep_from_a_clean_home_with_an_inventory(self):
        lab = self.lab
        draft, record = self.sweep(inventory=True, limit=3)
        lab.assessed(draft)
        self.assertEqual([c["role"] for c in lab.calls()], ["select", "propose", "methodology"])
        self.assertEqual(lab.recipients(), [["codex", MODEL]] * 3)
        client = self.reopened(record["inputs"]["id"])
        self.assertIn("Hold tuning", client.transcript)
        shown = client.view("plan", "one matched profile pair per workload as a feasibility check")
        for open_question in (
            "Still unknown · Repeatability and the value of tuning remain open.",
            "Keep all unassigned CPU unexplained.",
            "Hold tuning. Decide whether a poll change warrants investigation.",
        ):
            self.assertIn(open_question, shown)
        self.assertNotIn("Approved", client.transcript)
        self.assertEqual(len(lab.calls()), 3)

    def test_sweep_from_a_clean_home_with_a_brief_only(self):
        lab = self.lab
        draft, record = self.sweep(inventory=False, limit=2)
        # The brief holds no measurement, so the planner asks for one. There
        # is no plan to review, and the second call is never made.
        self.assertEqual([c["role"] for c in lab.calls()], ["propose"])
        self.assertFalse(record["selected"])
        client = self.reopened(draft)
        client.view("request", "Can you paste the issue text")
        self.assertEqual(len(lab.calls()), 1)


if __name__ == "__main__":
    BINARY = Path(sys.argv.pop(1)).resolve(strict=True)
    unittest.main(verbosity=2)
