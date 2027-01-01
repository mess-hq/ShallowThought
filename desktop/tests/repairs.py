"""Selection, role and publication checks with only disposable installations."""

import fcntl
import os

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


def replacement_during_save():
    with offline() as lab, Window(lab) as w:
        w.settings()
        reaped(probe(w, "ok"))
        until(lambda: w.enabled("save-settings"))
        w.send("click id:defaults")
        w.send("click id:reviewer")
        w.send("click id:review-option-0")
        until(lambda: w.enabled("save-settings"))
        before = file_state(lab)
        names = set(lab.home.iterdir())

        # The staged file proves that the initial validation finished. Hold
        # publication until the named file has been replaced.
        with lab.config.open("rb") as lock:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
            w.send("click id:save-settings")
            until(lambda: set(lab.home.iterdir()) - names)
            cli = lab.tools / "codex"
            cli.rename(lab.tools / "old")
            lab.install(cli)
            assert file_state(lab) == before

        until(lambda: w.element("settings-error"))
        assert file_state(lab) == before and set(lab.home.iterdir()) == names
        w.send("click id:providers")
        reaped(probe(w, "ok"))
        w.leave()
        assert "methodology_reviewer" not in settings(lab)["roles"]
        assert len(lab.probes()) == 2 and not lab.db.exists()
        no_start(lab)
    print("Replaced after staging. The old file survived until a fresh read and another Save.")
