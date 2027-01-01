"""Adverse Settings paths. Every executable is an instrumented local double."""

import os
import sqlite3
import time
from contextlib import closing

from first_run import SOL, configure, draft, file_state, returned, select, settings
from ledger import no_start, rows
from offline import QUESTION, offline, until
from window import Window


def conflict(captures, appearance, show=False):
    with offline() as lab, Window(lab, appearance, foreground=show) as w:
        w.type(QUESTION)
        w.ready()
        select(w)
        before = draft(lab)
        w.settings()
        assert "campaign worker" in w.element("affected")["label"]
        w.send("click id:defaults")
        w.send("click id:planner")
        w.send("click id:plan-option-1")
        w.send("click id:reviewer")
        w.send("click id:review-option-0")
        until(lambda: w.enabled("save-settings"))
        assert w.element("planner")["label"] == "offline-reviewer"
        assert w.element("reviewer")["label"] == "Follow planner"
        lab.configure(seconds=180)
        disk = file_state(lab)
        w.send("click id:save-settings")
        until(lambda: w.element("conflict"))
        assert file_state(lab) == disk
        w.capture(captures, "conflict")
        w.send("click id:back")
        assert w.element("planner")["label"] == "offline-reviewer"
        assert w.element("reviewer")["label"] == "Follow planner"
        w.send("click id:save-settings")
        until(lambda: w.element("conflict"))
        lab.configure(seconds=120, reviewer="offline-planner")
        latest = file_state(lab)
        w.send("click id:reload")
        until(lambda: w.field("Executable"))
        w.send("click id:defaults")
        assert w.element("planner")["label"] == "offline-planner"
        assert w.element("reviewer")["label"] == "offline-reviewer"
        w.leave()
        assert file_state(lab) == latest and not lab.launches()
        assert "120 s" in w.element("budget")["label"]
        assert "offline-planner" in w.element("Reviewer")["label"]
        returned(w, before)
    print(f"{appearance}: conflict retained edits and disk, reload read the latest writer; no launch.")


def probe(w, mode):
    lab = w.lab
    (lab.login / "probe").write_text(mode)
    count = len(lab.launches())
    until(lambda: w.enabled("read-version"))
    w.send("click id:read-version")
    until(lambda: len(lab.probes()) == count + 1)
    return int(lab.probes()[-1].split()[-1])


def reaped(pid):
    def gone():
        try:
            os.kill(pid, 0)
        except ProcessLookupError:
            return True
    until(gone, timeout=4)


def installations():
    with offline(first_run=True) as lab:
        other = lab.tools.parent / "other" / "codex"
        lab.install(other)
        lab.env["PATH"] += os.pathsep + str(other.parent)
        with Window(lab) as w:
            w.type(QUESTION)
            w.ready()
            w.settings("click id:start")
            assert not w.field("Executable")["value"]
            assert not w.enabled("read-version") and not lab.launches()
            w.send("click id:detected-paths")
            assert w.element("path-option-0")["label"] == str(lab.tools / "codex")
            w.send("click id:path-option-1")
            assert w.field("Executable")["value"] == str(other)
            assert not lab.launches()
            w.replace("CLI version", "0.178.0")
            slow = probe(w, "slow")
            w.send("click id:claude")
            assert w.field("Executable")["value"] == str(lab.tools / "claude")
            assert not w.field("CLI version")["value"]
            reaped(slow)
            claude = probe(w, "ok")
            until(lambda: w.field("CLI version")["value"] == "2.1.353")
            reaped(claude)
            w.send("click id:codex")
            assert w.field("CLI version")["value"] == "0.178.0"
            for mode in ("fail", "large", "slow"):
                start = time.monotonic()
                pid = probe(w, mode)
                reason = until(lambda: w.element("version-error").get("label"))
                assert "PRIVATE" not in reason and ("timed out" in reason) == (mode == "slow")
                assert time.monotonic() - start < 7
                reaped(pid)
                assert w.field("CLI version")["value"] == "0.178.0"

            w.replace("Model ID", SOL)
            w.leave()
            assert settings(lab)["providers"] == {"codex": {
                "cli_version": "0.178.0", "executable": str(other), "sandbox": "read-only",
            }}
            w.ready()
            no_start(lab)
            assert [item.split()[1:3] for item in lab.probes()] == [
                ["other", "codex"], ["bin", "claude"], *(3 * [["other", "codex"]])
            ]
            w.close()

        other.unlink()
        with Window(lab) as w:
            w.ready()
            assert "Check your agent" in w.element("notice")["label"]
            w.settings("click id:start")
            assert w.field("Executable")["value"] == str(other)
            assert "missing" in w.element("detected")["label"]
            assert not w.enabled("save-settings")
            assert len(lab.probes()) == 5
            w.send("click id:detected-paths")
            w.send("click id:path-option-0")
            assert not w.field("CLI version")["value"]
            w.replace("CLI version", "0.179.0")
            w.leave()
            assert settings(lab)["providers"]["codex"]["executable"] == str(lab.tools / "codex")
            assert SOL in w.element("Planner")["label"]
            w.settings()
            pid = probe(w, "slow")
            w.leave("key secondary-w")
            reaped(pid)
            assert len(lab.probes()) == 6
            no_start(lab)
    print("Six explicit probes: switch, Claude, failure, overflow, timeout, close. "
          "All reaped; missing path required explicit repair. No other launches.")


def replaced_after_probe():
    with offline(first_run=True) as lab, Window(lab) as w:
        w.settings()
        reaped(probe(w, "ok"))
        until(lambda: w.field("CLI version")["value"] == "0.179.0")
        exe = lab.tools / "codex"
        exe.rename(lab.tools / "old")
        lab.install(exe)
        w.replace("Model ID", SOL)
        until(lambda: "executable changed" in w.element("version-error").get("label", ""))
        assert not w.enabled("save-settings") and not lab.config.exists()
        reaped(probe(w, "ok"))
        until(lambda: w.enabled("save-settings"))
        exe.rename(lab.tools / "other")
        lab.install(exe)
        w.send("click id:save-settings")
        until(lambda: w.element("settings-error"))
        assert not lab.config.exists()
        w.replace("CLI version", "0.178.0")
        w.leave()
        assert settings(lab)["providers"]["codex"]["cli_version"] == "0.178.0"
        assert len(lab.probes()) == 2 and not lab.db.exists()
        no_start(lab)
    print("Two probes stayed bound to their files through rechecks and Save. Manual entry recovered.")


def save_failure():
    with offline() as lab, Window(lab) as w:
        w.type(QUESTION)
        w.ready()
        before = draft(lab)
        select(w)
        w.settings()
        custom = lab.tools.parent / "custom path" / "offline codex"
        lab.install(custom)
        w.replace("Executable", str(custom))
        w.replace("CLI version", "0.179.0")
        until(lambda: w.enabled("save-settings"))
        original = lab.config.read_bytes()
        lab.config.write_text("version = false")
        malformed = file_state(lab)
        w.send("click id:save-settings")
        until(lambda: w.element("settings-error"))
        assert file_state(lab) == malformed
        assert w.field("Executable")["value"] == str(custom)
        assert w.field("CLI version")["value"] == "0.179.0"
        lab.config.write_bytes(original)
        w.leave()
        assert settings(lab)["providers"]["codex"]["executable"] == str(custom)
        returned(w, before)
        assert not lab.launches()
    print("Malformed replacement prevented save; custom path and selection survived recovery.")


def repair_reviewer():
    with offline(first_run=True) as lab:
        lab.config.write_text("version = 1\n[roles]\nmethodology_reviewer = 'retired' # pinned\n")
        with Window(lab) as w:
            w.type(QUESTION)
            w.ready()
            before = draft(lab)
            select(w)
            w.settings("click id:start")
            w.replace("CLI version", "0.179.0")
            w.replace("Model ID", SOL)
            until(lambda: "retired" in w.element("defaults-error")["label"])
            assert not w.enabled("save-settings")
            w.send("click id:defaults")
            assert w.element("planner")["label"] == "codex-sol"
            assert w.element("reviewer")["label"] == "retired"
            w.send("click id:reviewer")
            w.send("click id:review-option-1")
            w.leave()
            assert settings(lab)["roles"] == {
                "planner": "codex-sol", "methodology_reviewer": "codex-sol",
            }
            assert "# pinned" in lab.config.read_text() and not lab.launches()
            returned(w, before)
    print("The new profile could repair a missing pinned reviewer before the first save.")


def unchanged_program():
    with offline() as lab, Window(lab) as w:
        before = file_state(lab)
        w.settings()
        w.send("click id:detected-paths")
        w.send("click id:path-option-0")
        w.leave()
        assert file_state(lab) == before and not lab.launches()
        assert not lab.db.exists()
    print("Choosing the same installation kept the saved bare command and file identity.")


def newer_edit():
    with offline(first_run=True) as lab, Window(lab) as w:
        w.type("First")
        w.ready()
        w.settings()
        configure(w, probe=False)
        w.composer()
        with closing(sqlite3.connect(lab.db)) as db:
            db.execute("BEGIN IMMEDIATE")
            w.type(" second")
            w.type(" latest µs")
            assert w.element("save-status")["label"] == "Saving locally…"
            assert not w.enabled("start")
            w.send("target Settings")
            w.send("click id:save-settings")
            until(lambda: len(w.send("windows")["windows"]) == 1)
            w.composer()
            assert w.editor()["focused"] and not w.enabled("start")
            db.rollback()
        w.ready()
        latest = "First second latest µs"
        assert w.editor()["value"] == latest
        assert rows(lab.db, "SELECT question FROM drafts") == [(latest,)]
        w.send("click id:inspect")
        assert latest in w.field("Exact brief")["value"]
        no_start(lab)
    print("Settings returned during blocked autosave; only the newest saved text was offered.")


def scroll_and_focus():
    with offline() as lab, Window(lab) as w:
        w.type(QUESTION)
        w.ready()
        before = draft(lab)
        w.send("click id:inspect")
        select(w)
        w.send("resize 640 700")
        # The outer document moves first. Let that layout finish before
        # paging through the nested disclosure.
        w.send("key pagedown")
        until(lambda: w.element("request-scroll")["visible"] and not w.editor()["visible"])

        def offsets():
            return w.editor()["bounds"]["y"], w.field("Exact brief")["bounds"]["y"]

        outer = offsets()
        w.send("key pagedown pagedown pagedown")
        position = offsets()
        assert position[0] == outer[0] < 0 and position[1] < 0 < outer[1], (outer, position)
        for action in ("click id:cancel", "click id:save-settings"):
            w.settings("key secondary-,")
            w.leave(action)
            assert w.element("inspect")["expanded"] and offsets() == position
            assert w.editor()["focused"] and draft(lab) == before
            no_start(lab)
        w.send("key escape")
        returned(w, before)
    print("Composer and expanded request retained both scroll positions, focus and selection.")
