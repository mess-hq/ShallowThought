"""Drive both first visits through actual GPUI windows and audit the disposable home."""

import tomllib

from ledger import bookmark, no_start, rows, verify, verify_disclosure
from offline import QUESTION, offline, until
from window import Window

SELECTED = "10 or 25 µs"
SOL = "gpt-6.2-sol"


def draft(lab):
    [(identity, revision, question, saved)] = rows(
        lab.db, "SELECT id, drafts.revision, question, desktop_session.draft FROM drafts "
                "LEFT JOIN desktop_session ON desktop_session.draft=drafts.id"
    )
    assert identity == saved and question == QUESTION and bookmark(lab) is None
    return identity, revision


def select(w):
    # Keep GPUI's selection direction too. Extend from the end to the left.
    suffix = len(QUESTION) - QUESTION.index(SELECTED) - len(SELECTED)
    w.send("key secondary-a right" + " left" * suffix + " shift-left" * len(SELECTED))


def returned(w, before):
    w.ready()
    assert draft(w.lab) == before
    assert w.editor()["value"] == QUESTION and w.editor()["focused"]
    # A collapsed cursor, displaced range or changed focus all fail this check.
    w.type("X")
    assert w.editor()["value"] == QUESTION.replace(SELECTED, "X")
    w.send("key shift-left")
    w.type(SELECTED)
    w.saved()
    assert w.editor()["value"] == QUESTION
    assert draft(w.lab)[0] == before[0]
    no_start(w.lab)


def fresh(w):
    assert not list(w.lab.home.iterdir())
    assert w.editor()["value"] == "" and w.editor()["focused"]
    assert w.element("notice")["label"] == "No AI agents configured"
    assert w.element("local-only")["label"] == "Only on this device"
    assert w.element("start")["disabled"] and w.element("open-settings")["visible"]
    assert not w.lab.launches()


def configure(w, *, probe):
    assert w.field("Executable")["value"] == str(w.lab.tools / "codex")
    assert not w.lab.launches()
    assert not w.field("CLI version")["value"] and not w.field("Model ID")["value"]
    if probe:
        w.send("click id:read-version")
        until(lambda: w.field("CLI version")["value"] == "0.179.0")
        w.send("click id:models")
        w.send(f'click label:"{SOL}"')
    else:
        w.replace("CLI version", "0.179.0")
        w.replace("Model ID", SOL)
    until(lambda: w.enabled("save-settings"))
    assignments = w.element("assignments")["label"]
    assert "codex-sol" in assignments and "Follow planner" in assignments
    assert w.field("Model ID")["value"] == SOL


def settings(lab):
    return tomllib.loads(lab.config.read_text())


def file_state(lab):
    stat = lab.config.stat()
    return stat.st_ino, stat.st_mtime_ns, lab.config.read_bytes()


def configured(w):
    config = settings(w.lab)
    assert config["providers"]["codex"] == {
        "cli_version": "0.179.0", "executable": str(w.lab.tools / "codex"), "sandbox": "read-only"
    }
    assert config["roles"] == {"planner": "codex-sol"}
    assert config["agents"] == {"codex-sol": {"model": SOL, "provider": "codex"}}
    assert w.lab.config.stat().st_mode & 0o777 == 0o600
    for key in ("Planner", "Reviewer"):
        assert SOL in w.element(key)["label"]
    budget = w.element("budget")["label"]
    assert "2 calls" in budget and "300 s" in budget and "Charges may apply" in budget
    no_start(w.lab)


def configure_first(captures, show):
    with offline(first_run=True) as lab:
        with Window(lab, foreground=show) as w:
            fresh(w)
            w.settings("click id:open-settings")
            w.leave("key escape")
            fresh(w)
            w.settings("click id:open-settings")
            configure(w, probe=False)
            w.leave()
            assert not lab.db.exists() and not lab.launches()
            assert w.editor()["value"] == "" and w.editor()["focused"]
            assert w.element("start")["disabled"] and not w.element("open-settings")
            configured(w)
            w.capture(captures, "ready-to-write")
            w.close()

        before = file_state(lab)
        with Window(lab, foreground=show) as w:
            configured(w)
            assert not lab.db.exists() and w.editor()["focused"]
            w.settings()
            assert w.field("CLI version")["value"] == "0.179.0"
            w.send("click id:defaults")
            assert w.element("planner")["label"] == "codex-sol"
            assert w.element("reviewer")["label"] == "Follow planner"
            w.leave()
            assert file_state(lab) == before and not lab.db.exists()
            w.type(QUESTION)
            w.ready()
            configured(w)
            assert w.element("inspect") and not lab.launches()
            w.send("click id:inspect")
            shown = w.disclosure()
            w.send("click id:start count=2")
            w.phase("Method reviewed")
        with Window(lab) as w:
            w.phase("Method reviewed")
        verify(lab, 2, planner=SOL, profiles=("codex-sol", "codex-sol"))
        verify_disclosure(lab, shown)
        assert len(lab.launches()) == 2 and not lab.probes()
    print("Configured first, no draft on save or reopen, unchanged file, 0 probes. "
          "Fresh Start: 1 grant, 1 proposal, 1 conditional review, 2 offline calls, 0 experiments.")


def cancel_and_reopen(w):
    lab = w.lab
    for action in ("click id:cancel", "key escape", "key secondary-w"):
        before = draft(lab)
        select(w)
        handle = w.settings("click id:start")
        w.replace("Model ID", SOL)
        w.composer()
        assert w.element("start")["disabled"]
        assert w.settings()["id"] == handle["id"]
        assert w.field("Model ID")["value"] == SOL
        w.leave(action)
        assert not lab.config.exists() and not lab.launches()
        returned(w, before)


def pin_and_change(w):
    lab = w.lab
    w.send("click id:inspect")
    prior = w.field("Request ID")["value"]
    # Hold the pointer over Start, leave through a different input path,
    # change a relationship without changing the current recipient, then release.
    w.send("down id:start")
    w.settings("key secondary-,")
    w.send("click id:defaults")
    w.send("click id:reviewer")
    w.send("click id:review-option-1")
    assert w.element("reviewer")["label"] == "codex-sol"
    w.leave()
    w.ready()
    w.send("up id:start")
    no_start(lab)
    assert settings(lab)["roles"] == {"planner": "codex-sol", "methodology_reviewer": "codex-sol"}
    pinned = w.field("Request ID")["value"]
    assert pinned != prior and w.element("inspect")["expanded"]

    w.settings()
    w.replace("Model ID", "offline-planner")
    until(lambda: "codex-planner" in w.element("assignments")["label"])
    w.leave()
    w.ready()
    assert settings(lab)["roles"] == {"planner": "codex-planner", "methodology_reviewer": "codex-sol"}
    assert w.element("inspect")["expanded"]
    assert "offline-planner" in w.element("Planner")["label"]
    assert SOL in w.element("Reviewer")["label"]
    no_start(lab)
    shown = w.disclosure()
    assert shown["Request ID"] not in (prior, pinned)
    return shown


def write_first(captures, appearance, show):
    with offline(first_run=True) as lab:
        with Window(lab, appearance, foreground=show) as w:
            fresh(w)
            w.capture(captures, "first-launch")
            w.type(QUESTION)
            w.ready()
            identity, _ = draft(lab)
            assert not w.element("inspect")
            cancel_and_reopen(w)
            select(w)
            before = draft(lab)
            assert before[0] == identity
            child = w.settings("click id:start")
            assert (child["width"], child["height"]) == (1060, 742)
            configure(w, probe=True)
            w.capture(captures, "settings")
            assert not lab.config.exists()
            w.leave()
            w.ready()
            configured(w)
            w.capture(captures, "return")
            returned(w, before)
            shown = pin_and_change(w)
            assert len(lab.probes()) == 1 and draft(lab)[0] == identity
            no_start(lab)
            w.send("click id:start count=2")
            w.phase("Method reviewed")
            request = bookmark(lab)
            assert request == shown["Request ID"]
            w.close()
        with Window(lab) as w:
            w.phase("Method reviewed")
            assert bookmark(lab) == request and not w.element("start")
        verify(lab, 2, profiles=("codex-planner", "codex-sol"))
        verify_disclosure(lab, shown)
        assert len(lab.launches()) == 3 and len(lab.probes()) == 1
    print(f"{appearance}: wrote first, kept one draft, exact Unicode selection and focus. "
          "1 probe, 0 grants before fresh Start. Changed planner, retained pinned reviewer. "
          "1 grant, 1 proposal, 1 conditional review, 2 offline calls, 0 experiments.")


def keyboard_setup(captures, show):
    model = "claude-fable-5"
    # Force the long-path hint even on systems where /tmp has no prefix.
    with offline(first_run=True, prefix="st-gpui-keyboard-") as lab:
        with Window(lab, "dark", foreground=show) as w:
            fresh(w)
            w.settings("key secondary-,")
            w.send("resize 360 440")
            until(lambda: w.field("CLI version")["visible"])
            assert w.field("CLI version")["focused"]
            w.send("key shift-tab shift-tab shift-tab shift-tab enter")
            path = str(lab.tools / "claude")
            assert w.field("Executable")["value"] == path
            assert w.element("selected-file")["label"] == path
            w.send("key tab tab tab tab")
            until(lambda: w.field("CLI version")["visible"])
            assert w.field("CLI version")["focused"]
            w.type("2.1.353")
            w.send("key tab tab")
            until(lambda: w.field("Model ID")["visible"])
            assert w.field("Model ID")["focused"]
            w.type(model)
            until(lambda: w.enabled("save-settings"))
            assert w.element("cancel")["visible"] and w.element("save-settings")["visible"]
            w.send("resize 575 960")
            w.send("frame 3")
            w.send("key pageup")
            w.capture(captures, "narrow-settings")
            w.send("resize 360 440")
            w.send("key tab tab tab")
            w.leave("key enter")
            assert settings(lab)["roles"] == {"planner": "claude-fable"}
            assert not lab.db.exists() and w.editor()["focused"]
            w.type(QUESTION)
            w.ready()
            w.send("click id:inspect")
            shown = w.disclosure()
            assert not lab.launches()
            no_start(lab)
            w.send("click id:start count=2")
            w.phase("Method reviewed")
        verify(lab, 2, planner=model, reviewer=model, provider="claude",
               profiles=("claude-fable", "claude-fable"))
        verify_disclosure(lab, shown)
        assert [row.split()[0] for row in lab.launches()] == ["login", "call"] * 2
    print("Keyboard setup at 360 × 440. Claude Code double launched only after Start. "
          "2 empty-input login checks, 2 calls, 1 grant, 1 proposal, 1 review, 0 experiments.")
