"""Selection, role and publication checks with only disposable installations."""

import fcntl
import os
from contextlib import contextmanager

from first_run import SOL, configure, draft, file_state, returned, select, settings
from ledger import no_start
from offline import QUESTION, offline, until
from settings import probe, reaped
from window import Window


def pin_bare_command():
    for adoption in (False, True):
        with offline() as lab:
            first = lab.tools / "codex"
            second = lab.tools.parent / "other" / "codex"
            lab.install(second)
            lab.env["PATH"] += os.pathsep + str(second.parent)
            if adoption:
                lab.config.write_text(
                    'version = 1\n[providers.codex]\nexecutable = "codex"\n'
                    'cli_version = "0.179.0"\nsandbox = "read-only"\n'
                )
            with Window(lab) as w:
                w.type(QUESTION)
                w.ready()
                before = draft(lab)
                original = file_state(lab)
                w.settings()
                assert w.field("Executable")["value"] == str(first)
                if adoption:
                    w.replace("Model ID", SOL)
                else:
                    w.leave()
                    assert file_state(lab) == original
                    w.settings()
                    w.send("click id:detected-paths")
                    assert w.element("path-option-0")["label"] == str(first)
                    assert w.element("path-option-1")["label"] == str(second)
                    w.send("click id:path-option-0")
                w.leave()
                assert settings(lab)["providers"]["codex"]["executable"] == str(first)
                pinned = file_state(lab)
                w.settings()
                w.send("click id:detected-paths")
                w.send("click id:path-option-0")
                w.leave()
                assert file_state(lab) == pinned
                w.close()
            first.unlink()
            with Window(lab) as w:
                w.ready()
                assert "Check your agent" in w.element("notice")["label"]
                assert not w.element("inspect") and draft(lab) == before
                w.settings("click id:start")
                assert w.field("Executable")["value"] == str(first)
                assert not w.enabled("save-settings")
                assert file_state(lab) == pinned and not lab.launches()
                no_start(lab)
    print("Untouched bare command preserved. Explicit selection and first use pinned the file shown.")


def pending_reviewer():
    with offline(first_run=True) as lab, Window(lab) as w:
        w.settings()
        configure(w, probe=False)
        w.send("click id:defaults")
        w.send("click id:reviewer")
        w.send("click id:review-option-1")
        w.send("click id:providers")
        w.send("click id:models")
        w.send(f'click label:"{SOL}"')
        w.replace("Model ID", SOL)
        w.send("click id:claude")
        w.send("click id:codex")
        w.leave()
        assert settings(lab)["roles"]["methodology_reviewer"] == "codex-sol"
        w.settings()
        w.replace("Model ID", "offline-planner")
        w.leave()
        assert settings(lab)["roles"] == {
            "planner": "codex-planner", "methodology_reviewer": "codex-sol",
        }
        assert not lab.db.exists() and not lab.launches()
        no_start(lab)
    print("Pending reviewer pin survived model reselection, a provider round trip and a new planner.")


def temporary_planner(w):
    w.replace("Model ID", "gpt-6.3-astra")
    until(lambda: "codex-astra" in w.element("assignments")["label"])


def reviewer_after_clear():
    for choice, label in enumerate(("Follow planner", "offline-planner")):
        with offline() as lab, Window(lab) as w:
            w.type(QUESTION)
            w.ready()
            expected = settings(lab)
            w.settings()
            w.send("click id:defaults")
            w.send("click id:reviewer")
            w.send(f"click id:review-option-{choice}")
            assert w.element("reviewer")["label"] == label
            w.send("click id:providers")
            temporary_planner(w)
            w.send("click id:defaults")
            w.send("click id:reviewer")
            w.send("click id:review-option-1")
            assert w.element("reviewer")["label"] == "codex-astra"
            w.send("click id:providers")
            w.send('click label:"Model ID"')
            w.send("key secondary-a backspace")
            for tab in ("codex", "claude", "codex"):
                w.send("click id:" + tab)
                until(lambda: w.enabled("save-settings"))
                assert not w.field("Model ID")["value"]
                assert w.element("assignments")["label"].endswith(label)
                w.send("click id:defaults")
                assert w.element("reviewer")["label"] == label
                w.send("click id:providers")
            w.leave()
            w.ready()
            if choice:
                expected["roles"]["methodology_reviewer"] = label
            else:
                del expected["roles"]["methodology_reviewer"]
            assert settings(lab) == expected
            assert w.element("Reviewer")["label"].startswith("offline-planner ")
            w.settings()
            w.send("click id:defaults")
            assert w.element("reviewer")["label"] == label
            w.leave("click id:cancel")
            assert not lab.launches()
            no_start(lab)
    print("Clearing a pending reviewer restored the shared follow or pin choice on both tabs.")


def planner_after_clear(captures=None, show=False):
    with offline() as lab, Window(lab, foreground=show) as w:
        w.type(QUESTION)
        w.ready()
        before = draft(lab)
        original = settings(lab)
        w.settings()
        w.send("click id:defaults")
        assert w.element("planner")["label"] == "offline-planner"
        w.send("click id:planner")
        w.send("click id:plan-option-1")
        assert w.element("planner")["label"] == "offline-reviewer"
        assert w.element("reviewer")["label"] == "offline-reviewer"
        w.send("click id:providers")
        temporary_planner(w)
        w.send("key secondary-a backspace")

        for provider in (None, "claude", "codex"):
            if provider:
                w.send("click id:" + provider)
            assert w.field("Model ID")["value"] == ""
            until(lambda: w.enabled("save-settings"))
            summary = w.element("assignments")["label"]
            assert summary.count("offline-reviewer") == 2, summary
            if provider == "codex":
                w.capture(captures, "cleared-model")
            w.send("click id:defaults")
            assert w.element("planner")["label"] == "offline-reviewer"
            assert w.element("reviewer")["label"] == "offline-reviewer"
            w.send("click id:providers")

        w.leave()
        w.ready()
        original["roles"]["planner"] = "offline-reviewer"
        assert settings(lab) == original
        assert original["worker"] == "offline-planner"
        assert w.editor()["focused"] and w.editor()["value"] == QUESTION
        w.send("click id:inspect")
        assert QUESTION in w.field("Exact brief")["value"]
        for role in ("Planner", "Reviewer"):
            label = w.element(role)["label"]
            assert label.startswith("offline-reviewer ") and SOL in label, label
        w.settings()
        w.send("click id:defaults")
        assert w.element("planner")["label"] == "offline-reviewer"
        assert w.element("reviewer")["label"] == "offline-reviewer"
        w.leave("click id:cancel")
        assert draft(lab) == before and not lab.launches()
        no_start(lab)
    print("Clearing a model kept the planner and pinned reviewer across providers, Save and reopen.")


def planner_precedence():
    with offline() as lab, Window(lab) as w:
        w.type(QUESTION)
        w.ready()
        original = file_state(lab)
        w.settings()
        temporary_planner(w)
        w.send("key secondary-a backspace")
        until(lambda: w.enabled("save-settings"))
        assert "offline-planner" in w.element("assignments")["label"]
        w.leave()
        assert file_state(lab) == original

        # A later existing-profile choice wins even with a model still entered.
        w.settings()
        temporary_planner(w)
        w.send("click id:defaults")
        w.send("click id:planner")
        assert w.element("plan-option-2")["label"] == "offline-reviewer"
        w.send("click id:plan-option-2")
        w.send("click id:providers")
        w.send("click id:claude")
        w.send("click id:codex")
        assert w.field("Model ID")["value"] == "gpt-6.3-astra"
        w.leave()
        assert settings(lab)["roles"]["planner"] == "offline-reviewer"
        assert settings(lab)["agents"]["codex-astra"]["model"] == "gpt-6.3-astra"
        assert not lab.launches()
        no_start(lab)
    print("Clearing without a choice left disk untouched. Choosing after a model overrode its planner.")


def repair_installations():
    for declared, order in (
        (True, ("codex",)),
        (True, ("claude", "codex")),
        (False, ("codex", "claude")),
        (False, ("claude", "codex")),
    ):
        with offline(first_run=True) as lab:
            repair_assignments(lab, order, declared)
    print("Restored moved or undeclared CLIs in one save, keeping automatic and pinned roles.")


def repair_assignments(lab, order, declared):
    missing = lab.tools.parent / "removed"
    versions = {"codex": "0.179.0", "claude": "2.1.353"}
    pinned = "claude" in order
    text = f"""version = 1
[agents.solver]
provider = "codex"
model = "{SOL}"
"""
    if pinned:
        text += """
[agents.assessor]
provider = "claude"
model = "claude-fable-5"

[roles]
planner = "solver"
methodology_reviewer = "assessor" # independent
"""
    if declared:
        for name in order:
            text += f"""
[providers.{name}]
executable = "{missing}/{name}"
cli_version = "{versions[name]}"
"""
            if name == "codex":
                text += 'sandbox = "read-only"\n'
    lab.config.write_text(text)
    original = file_state(lab)
    with Window(lab) as w:
        w.type(QUESTION)
        w.ready()
        before = draft(lab)
        select(w)
        w.settings("click id:start")
        for name in order:
            repair(w, name, versions[name])
            if name != order[-1]:
                until(lambda: w.element("defaults-error"))
                assert not w.enabled("save-settings")
        until(lambda: w.enabled("save-settings"))
        if pinned:
            changes = w.element("pending-changes")["label"]
            for value in ("solver", "assessor", str(lab.tools / "codex"), str(lab.tools / "claude")):
                assert value in changes
            w.send("click id:" + order[0])
        assert file_state(lab) == original and not lab.launches()
        w.leave()
        saved = file_state(lab)
        if declared:
            assert lab.config.read_text() == text.replace(str(missing), str(lab.tools))
        else:
            assert text in lab.config.read_text()
            assert settings(lab)["providers"] == {
                "codex": {
                    "cli_version": "0.179.0", "executable": str(lab.tools / "codex"),
                    "sandbox": "read-only",
                },
                "claude": {"cli_version": "2.1.353", "executable": str(lab.tools / "claude")},
            }
        assert "solver" in w.element("Planner")["label"]
        assert ("assessor" if pinned else "solver") in w.element("Reviewer")["label"]
        w.settings()
        for name in order:
            w.send("click id:" + name)
            assert w.field("Executable")["value"] == str(lab.tools / name)
            assert w.field("CLI version")["value"] == versions[name]
        w.leave()
        assert file_state(lab) == saved and not lab.launches()
        returned(w, before)


def repair(w, name, version):
    w.send("click id:" + name)
    w.send("click id:detected-paths")
    w.send("click id:path-option-0")
    w.replace("CLI version", version)


@contextmanager
def staged_save(w):
    lab = w.lab
    until(lambda: w.enabled("save-settings"))
    names = set(lab.home.iterdir())
    with lab.config.open("rb") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        w.send("click id:save-settings")
        # The staged file proves that validation finished before we intervene.
        until(lambda: set(lab.home.iterdir()) - names, timeout=5)
        yield names


def follow_planner(w):
    w.send("click id:defaults")
    w.send("click id:reviewer")
    w.send("click id:review-option-0")
    until(lambda: w.enabled("save-settings"))
    assert w.element("reviewer")["label"] == "Follow planner"


def replacement_during_save():
    with offline() as lab, Window(lab) as w:
        w.settings()
        reaped(probe(w, "ok"))
        until(lambda: w.enabled("save-settings"))
        follow_planner(w)
        before = file_state(lab)
        with staged_save(w) as names:
            cli = lab.tools / "codex"
            cli.rename(lab.tools / "old")
            lab.install(cli)
            assert file_state(lab) == before

        error = until(lambda: w.element("settings-error"))
        assert "installation changed" in error["label"], error
        assert file_state(lab) == before and set(lab.home.iterdir()) == names
        w.send("click id:providers")
        reaped(probe(w, "ok"))
        w.leave()
        assert "methodology_reviewer" not in settings(lab)["roles"]
        assert len(lab.probes()) == 2 and not lab.db.exists()
        no_start(lab)
    print("Replaced after staging. The old file survived until a fresh read and another Save.")


def retry_busy(w, outcome, original):
    lab = w.lab
    assert w.element("reviewer")["label"] == "Follow planner"
    assert w.enabled("save-settings") and file_state(lab) == original
    if outcome == "retry":
        expected = settings(lab)
        del expected["roles"]["methodology_reviewer"]
        w.leave()
        assert file_state(lab) != original and settings(lab) == expected
    else:
        w.send("click id:save-settings")
        until(lambda: w.element("conflict"))
        assert file_state(lab) == original
        w.send("click id:back")
        assert w.element("reviewer")["label"] == "Follow planner"
        w.leave("click id:cancel")


def busy_settings(captures=None, show=False):
    for outcome in ("cancel", "retry", "conflict"):
        with offline() as lab, Window(lab, foreground=show) as w:
            w.type(QUESTION)
            w.ready()
            before = draft(lab)
            select(w)
            original = file_state(lab)
            w.settings()
            follow_planner(w)

            with staged_save(w) as names:
                error = until(lambda: w.element("settings-error"), timeout=5)
                assert error["visible"] and "Settings are busy" in error["label"], error
                assert w.enabled("cancel") and w.enabled("save-settings")
                assert w.element("reviewer")["label"] == "Follow planner"
                assert file_state(lab) == original and set(lab.home.iterdir()) == names
                if outcome == "cancel":
                    w.capture(captures, "busy-settings")
                    w.leave("click id:cancel")
                    w.ready()
                    assert w.editor()["focused"] and draft(lab) == before
                elif outcome == "conflict":
                    lab.configure(seconds=180)
                    original = file_state(lab)

            if outcome != "cancel":
                retry_busy(w, outcome, original)
            returned(w, before)
            w.close()
            if outcome != "retry":
                assert file_state(lab) == original
            assert not lab.launches()
            no_start(lab)
            print(f"Busy settings ({outcome}) retained edits with clean staging, no late write or launch.")
