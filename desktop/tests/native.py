"""Opt-in native window exercise. Every process uses the disposable environment."""

import argparse
import fcntl
import json
import os
import sqlite3
import subprocess
from contextlib import ExitStack, closing, contextmanager
from pathlib import Path

import plans
import plan_races
from first_run import configure_first, keyboard_setup, write_first
from ledger import (audit, bookmark, check_work_detector, journal, no_start, review_bookmark,
                    rows, verify, verify_disclosure)
from offline import CLI, QUESTION, offline, until
from repairs import (busy_settings, pending_reviewer, pin_bare_command, planner_after_clear,
                     planner_precedence, repair_installations, replacement_during_save,
                     reviewer_after_clear)
from settings import (admitted_call, conflict, installations, newer_edit, repair_reviewer,
                      replaced_after_probe, save_failure, scroll_and_focus, untouched_path,
                      version_after_reselection)
from window import BINARY, Window


def edit(lab):
    with Window(lab) as w:
        assert w.editor()["focused"] and w.editor()["value"] == ""
        assert w.element("start")["disabled"]
        assert not lab.db.exists()
        w.type("Check π")
        w.send("key enter")
        w.type("Δ時間 25 µs")
        w.ready()
        assert w.editor()["value"] == "Check π\nΔ時間 25 µs"
        w.send("key shift-left")
        w.send("click id:inspect")
        w.send("resize 600 820")
        assert w.editor()["focused"]
        w.send("key escape")
        assert not w.element("inspect")["expanded"]
        w.type("S")
        assert w.editor()["value"] == "Check π\nΔ時間 25 µS"
        w.ready()
        w.send("click id:inspect")
        w.send("key secondary-a")
        w.type(QUESTION)
        w.close()
    no_start(lab)
    assert rows(lab.db, "SELECT question, directory, context FROM drafts") == [(QUESTION, None, None)]


def inspect(w, captures, narrow=False):
    w.ready()
    editor = w.editor()
    assert editor["focused"] and editor["value"] == QUESTION
    start = w.element("start")["bounds"]
    w.capture(captures, "01-question")
    w.send("click id:inspect")
    assert w.element("inspect")["expanded"]
    assert w.editor() == editor and w.element("start")["bounds"] == start
    assert w.element("request-scroll")["bounds"]["x"] > start["x"] + start["width"]
    w.capture(captures, "02-request")
    shown = w.disclosure()
    if narrow:
        w.send("resize 640 940")
        until(lambda: w.send("windows")["windows"][0]["width"] == 640)
        assert w.element("request-scroll")["bounds"]["y"] > w.element("start")["bounds"]["y"]
        assert w.editor()["value"] == QUESTION
        w.capture(captures, "narrow")
        w.send("resize 1280 832")
        until(lambda: w.send("windows")["windows"][0]["width"] >= 985)
    w.send("click id:close-request")
    assert w.editor()["focused"] and not w.element("inspect")["expanded"]
    no_start(w.lab)
    return shown


def keyboard_scroll():
    with offline() as lab, Window(lab) as w:
        w.type(QUESTION)
        w.ready()
        w.send("resize 360 440")
        until(lambda: not w.element("start")["visible"])
        w.send("key tab tab")
        assert w.element("start")["visible"]
        w.send("key shift-tab enter")
        assert w.editor()["focused"] and w.element("inspect")["expanded"]
        w.send("key pagedown")
        assert w.element("request-scroll")["visible"]
        w.send("key escape")
        assert w.editor()["focused"] and w.editor()["visible"]
        assert w.editor()["value"] == QUESTION
        no_start(lab)
    print("Keyboard navigation revealed the actions, request and editor at minimum size.")


def journey(captures, show):
    with offline() as lab:
        edit(lab)
        with Window(lab, "dark", foreground=show) as w:
            inspect(w, captures)
        lab.hold("propose")
        lab.hold("methodology")
        with Window(lab, foreground=show) as w:
            shown = inspect(w, captures, narrow=True)
            w.send("click id:start count=2")
            w.phase("Planning in progress")
            lab.ready("propose")
            request = bookmark(lab)
            marker = lab.home / "daemon.identity"
            owner = marker.read_bytes()
            assert request and lab.launched() == 1
            if captures:
                w.capture(captures, "active-planning")
                with Window(lab, "dark", foreground=show) as observer:
                    observer.phase("Planning in progress")
                    observer.capture(captures, "active-planning")
                assert bookmark(lab) == request and lab.launched() == 1
            w.settings()
            w.leave("key escape")
            assert bookmark(lab) == request and lab.launched() == 1
            assert not w.element("start")
            lab.release("propose")
            w.phase("Review in progress")
            lab.ready("methodology")
            w.capture(captures, "03-planning")
            w.close()
        assert lab.socket.exists() and lab.launched() == 2
        busy = subprocess.run([CLI, "daemon", "start"], cwd=lab.checkout, env=lab.env,
                              timeout=15, capture_output=True)
        assert busy.returncode == 1 and marker.read_bytes() == owner
        with Window(lab, "dark", foreground=show) as w:
            w.phase("Review in progress")
            assert marker.read_bytes() == owner and bookmark(lab) == request
            w.capture(captures, "03-planning")
            lab.release("methodology")
            w.phase("Method reviewed")
            w.settings()
            w.send("click id:defaults")
            w.send("click id:reviewer")
            w.send("click id:review-option-0")
            w.leave()
            w.phase("Method reviewed")
            assert bookmark(lab) == request and lab.launched() == 2
        lab.stop()
        lab.config.unlink()
        (lab.home.parent / "bin" / "codex").unlink()
        with Window(lab, foreground=show) as w:
            w.phase("Method reviewed")
            assert w.find('label:"First test"')["visible"]
            assert w.find('label:"Decision rule"')["visible"]
            w.send("click id:details")
            w.send("key end")
            assert not w.find('label:"First test"').get("visible")
            w.send("key home")
            assert w.find('label:"First test"')["visible"]
            assert not w.element("start")
            if captures:
                w.send("resize 640 940")
                until(lambda: w.send("windows")["windows"][0]["width"] == 640)
                assert w.element("phase")["visible"] and w.element("settings")["visible"]
                w.capture(captures, "narrow-reader")
        assert not lab.socket.exists()
        assert verify(lab, 2) == request
        verify_disclosure(lab, shown)
        planned_elsewhere(lab, request)
    print("Cold start, double activation, close, busy owner, restore and offline read passed.")
    print("The inspected ID, grant, planner input, both briefs, instructions and schemas matched.")
    print("1 grant, 1 proposal, 1 conditional review, 2 offline calls, 0 experiments.")


def unavailable():
    with offline() as lab:
        lab.config.unlink()
        with Window(lab) as w:
            w.type(QUESTION)
            w.saved()
            assert w.element("notice")["label"] == "No AI agents configured"
            assert w.editor()["value"] == QUESTION and w.enabled("start")
            w.settings("click id:start")
            w.leave("click id:cancel")
            assert not lab.config.exists()
        lab.config.write_text("version = false")
        with Window(lab) as w:
            assert w.editor()["value"] == QUESTION
            assert w.element("notice") and w.element("start")["disabled"]
            w.settings()
            assert w.element("settings-error") and not w.element("save-settings")
            w.leave("key escape")
            assert lab.config.read_text() == "version = false"
        no_start(lab)
    print("Missing and unusable profiles retained the edit without starting.")


def planned_elsewhere(original, request):
    # A CLI admission has a proposal but no desktop reservation. Reproduce
    # that shape on a copy without changing the successful run.
    with offline() as lab:
        with closing(sqlite3.connect(original.db)) as db, closing(sqlite3.connect(lab.db)) as copy:
            db.backup(copy)
            copy.execute("UPDATE desktop_session SET request=NULL")
            copy.commit()
        with Window(lab) as w:
            assert request in w.element("notice")["label"]
            assert w.element("save-status")["label"] == "Read only"
            assert w.element("start")["disabled"] and not w.element("local-only")
            assert not lab.launches() and not lab.socket.exists()


def changed_scope():
    for context, review in (("Extra context", 0), (None, 1)):
        with offline() as lab:
            with Window(lab) as w:
                w.type(QUESTION)
                w.ready()
            with closing(sqlite3.connect(lab.db)) as db:
                db.execute("UPDATE drafts SET revision=revision+1, context=?, review_required=?",
                           (context, review))
                db.commit()
            with Window(lab) as w:
                assert w.element("save-status")["label"] == "Read only"
                assert "another client" in w.element("notice")["label"]
                assert not w.element("local-only")
                assert w.element("start")["disabled"]
                w.settings()
                w.leave()
                assert w.element("save-status")["label"] == "Read only"
                assert w.element("start")["disabled"]
                w.send("key backspace")
                assert w.editor()["value"] == QUESTION
                w.close()
            assert rows(lab.db, "SELECT question,context,review_required FROM drafts") == [
                (QUESTION, context, review)
            ]
            no_start(lab)
    print("Changes to context and review preference left the saved question visible and read-only.")


def invisible_formatting():
    with offline() as lab, Window(lab) as w:
        w.type("ab")
        w.ready()
        w.send("click id:inspect")
        label = 'label:"Formatting shown as escapes"'
        assert not w.find(label)
        w.send("key secondary-a")
        question = "a\u200bb"
        w.type(question)
        w.ready()
        assert w.find(label)["value"] == r"a\u{200b}b"
        shown = w.disclosure()
        w.send("click id:start")
        w.phase("Question for you")
        verify(lab, 1, question)
        assert shown["Exact planner input"].encode() == (lab.login / "1.stdin").read_bytes()
    print("Inspection exposed invisible formatting and preserved the original planner input.")


def stale():
    with offline() as lab, Window(lab) as w:
        w.type(QUESTION)
        w.ready()
        assert "300 s" in w.element("budget")["label"]
        assert "gpt-6.2-sol" in w.element("Reviewer")["label"]
        w.send("click id:inspect")
        original = w.find('label:"Request ID"')["value"]
        lab.configure(seconds=65, reviewer="offline-planner")
        w.send("click id:start count=2")
        until(lambda: w.element("notice"))
        assert "65 s" in w.element("budget")["label"]
        assert "offline-planner" in w.element("Reviewer")["label"]
        replacement = w.find('label:"Request ID"')["value"]
        assert replacement != original
        no_start(lab)
        w.send("click id:start")
        w.phase("Method reviewed")
        assert verify(lab, 2, seconds=65, reviewer="offline-planner") == replacement
    print("Changed terms required a fresh activation of the new request.")

    with offline() as lab, Window(lab) as w:
        w.type(QUESTION)
        w.ready()
        with Window(lab) as other:
            other.type(" More?")
            other.ready()
        w.send("click id:start")
        until(lambda: w.element("start")["disabled"])
        until(lambda: "elsewhere" in w.element("notice").get("label", ""))
        assert not w.element("local-only")
        w.settings()
        w.leave()
        assert w.element("start")["disabled"]
        assert w.editor()["value"] == QUESTION
        assert rows(lab.db, "SELECT question FROM drafts") == [(QUESTION + " More?",)]
        no_start(lab)
    print("A competing window blocked the old offer.")


def refused_observer(visit=False):
    with offline() as lab, Window(lab) as sender, ExitStack() as windows:
        sender.type(QUESTION)
        sender.ready()
        # Hold discovery between the durable reservation and owner admission.
        home = os.open(lab.home, os.O_RDONLY | os.O_DIRECTORY)
        try:
            fcntl.flock(home, fcntl.LOCK_EX | fcntl.LOCK_NB)
            sender.send("click id:start")
            until(lambda: bookmark(lab))
            assert sender.element("start")["disabled"] and not sender.element("local-only")
            observer = windows.enter_context(Window(lab))
            observer.phase("Delivery unknown")
            if visit:
                sender.settings()
                sender.leave("key escape")
                assert not sender.enabled("start") and bookmark(lab)
            lab.configure(seconds=65)
        finally:
            os.close(home)

        until(lambda: sender.enabled("start"))
        assert "Request not started" in sender.element("notice").get("label", "")
        assert "65 s" in sender.element("budget")["label"]
        assert bookmark(lab) is None
        until(lambda: observer.element("phase").get("label") == "Not started", timeout=10)
        assert "not admitted" in observer.element("explanation")["label"]
        assert not observer.element("start")
        assert not rows(lab.db, "SELECT id FROM proposals")
        assert lab.launched() == 0
        if visit:
            sender.type(" Revised")
            sender.ready()
            assert sender.editor()["value"] == QUESTION + " Revised"
            assert not sender.element("notice") and lab.launched() == 0
    print("A second window recognized the refused request without following a new offer.")


def pending_save():
    with offline() as lab, Window(lab) as w:
        w.type("First")
        w.ready()
        with closing(sqlite3.connect(lab.db)) as db:
            db.execute("BEGIN IMMEDIATE")
            w.type(" edit")
            w.type(" and the latest text")
            assert w.element("save-status")["label"] == "Saving locally…"
            button = w.element("start")
            assert button["disabled"]
            bounds = button["bounds"]
            w.send(f"click {bounds['x'] + 20} {bounds['y'] + 20}")
            no_start(lab)
            db.rollback()
        w.ready()
        assert w.editor()["value"] == "First edit and the latest text"
        assert rows(lab.db, "SELECT question FROM drafts") == [(w.editor()["value"],)]
        no_start(lab)
    print("Pending saves kept the editor responsive and queued only the newest edit.")


def write_failure():
    with offline() as lab, Window(lab) as w:
        w.type("First")
        w.ready()
        with closing(sqlite3.connect(lab.db)) as db:
            db.execute("CREATE TRIGGER fail BEFORE UPDATE ON drafts BEGIN SELECT RAISE(ABORT, 'write refused'); END")
            w.type(" edit")
            until(lambda: w.element("save-status").get("label") == "Not saved")
            assert w.editor()["value"] == "First edit"
            assert w.element("notice") and w.element("start")["disabled"]
            assert rows(lab.db, "SELECT question FROM drafts") == [("First",)]
            w.settings()
            w.leave()
            assert w.element("start")["disabled"]
            assert w.element("save-status")["label"] == "Not saved"
            w.send("key secondary-w")
            assert w.editor()["value"] == "First edit"
            bounds = w.element("start")["bounds"]
            w.send(f"click {bounds['x'] + 20} {bounds['y'] + 20}")
            no_start(lab)
            db.execute("DROP TRIGGER fail")
        w.send("click id:question")
        w.send("key secondary-a")
        w.type("Saved")
        w.ready()
        assert rows(lab.db, "SELECT question FROM drafts") == [("Saved",)]
        no_start(lab)
    print("An aborted save kept the new text, withdrew the offer and recovered on edit.")


@contextmanager
def owner(lab, binary):
    proc = subprocess.Popen([binary, "daemon", "serve"], cwd=lab.checkout, env=lab.env,
                            stdin=subprocess.DEVNULL)
    try:
        marker = lab.home / "daemon.identity"
        until(marker.exists)
        yield proc, marker.read_bytes()
    finally:
        lab.stop()
        assert proc.wait(timeout=15) == 0


def initial_clarification(w):
    w.phase("Question for you")
    assert w.element("explanation")["label"] == (
        "Which polling intervals do you want to compare?\n"
        "This offline fixture only proposes a method for the Sweep example.\n"
        "You can copy your question, but you can’t edit it or reply here. "
        "A new request would need the detail above. There is no plan to accept or review."
    )
    plans.read_only(w)
    assert not w.editor() and not w.element("revision") and not w.element("receipts")


def other_outcomes():
    with offline() as lab, owner(lab, BINARY) as (server, marker):
        with Window(lab) as w:
            w.type("Which intervals?")
            w.ready()
            w.send("key tab tab")
            assert not w.editor()["focused"]
            assert lab.launched() == 0
            w.send("key enter")
            initial_clarification(w)
            request = verify(lab, 1, "Which intervals?")
            launches = lab.launches()
        with Window(lab) as w:
            initial_clarification(w)
            assert request == bookmark(lab) == verify(lab, 1, "Which intervals?")
            assert not review_bookmark(lab) and lab.launches() == launches
            assert (lab.home / "daemon.identity").read_bytes() == marker
            assert server.poll() is None
    print("Keyboard Start reused the desktop owner. Reopened the same clarification, 1 call, 0 reviews or decisions.")

    with offline() as lab, owner(lab, CLI) as (server, marker):
        (lab.login / "mode-gpt-6.2-sol").write_text("fail-methodology")
        with Window(lab) as w:
            w.type(QUESTION)
            w.ready()
            w.send("click id:start")
            w.phase("Review incomplete")
            until(lambda: "failed" in w.element("explanation").get("label", ""))
            assert "PRIVATE" not in w.element("explanation")["label"]
            assert server.wait(timeout=15) == 0
            assert (lab.home / "daemon.identity").read_bytes() != marker
        with Window(lab) as w:
            w.phase("Review incomplete")
            assert w.find('label:"First test"')["visible"]
            assert not w.element("start")
        verify(lab, 2)
    print("The idle CLI owner retired. A failed review left its proposal readable across reopen.")

    with offline() as lab, Window(lab) as w:
        (lab.login / "blocker").touch()
        w.type(QUESTION)
        w.ready()
        w.send("click id:start")
        w.phase("Changes needed")
        assert "blocking concern" in w.element("explanation")["label"]
        verify(lab, 2)
    print("The recorded critique required changes.")


def owner_loss(role, captures=None, show=False):
    correction = role == "change"
    slot = 3 if correction else 2
    offers = []
    with offline() as lab:
        lab.hold(role)
        owner = subprocess.Popen([BINARY, "daemon", "serve"], cwd=lab.checkout, env=lab.env,
                                 stdin=subprocess.DEVNULL)
        try:
            until((lab.home / "daemon.identity").exists)
            with Window(lab, foreground=show) as w:
                w.type(QUESTION)
                w.ready()
                w.send("click id:inspect")
                request = w.field("Request ID")["value"]
                w.send("click id:start")
                if correction:
                    w.phase("Method reviewed")
                    plans.note(w)
                    offers.append(plans.inspect(w))
                    w.send("click id:send-review")
                    w.phase("Change in progress")
                else:
                    w.phase("Review in progress")
                lab.ready(role)
                pid, _ = json.loads((lab.login / f"{slot}.process").read_bytes())
                assert bookmark(lab) == request and lab.launched() == slot
                intent = json.loads(journal(lab)[-1][2])["entry"]["intent"]
                pending = intent["inputs"]["id"]
                assert intent["inputs"]["role"] == role
                if correction:
                    assert pending == offers[0]["Request ID"] == review_bookmark(lab)
                else:
                    assert intent["parent"] == request and not review_bookmark(lab)
                owner.kill()
                owner.wait(timeout=10)
                lab.release(role)
                w.phase("Do not retry")
                plans.read_only(w)
                assert "uncertain" in w.element("explanation")["label"]
                assert pending in w.element("explanation")["label"]
                assert w.find('label:"First test"')["visible"]
                w.capture(captures, "uncertain")

                def exited():
                    try:
                        os.kill(pid, 0)
                    except ProcessLookupError:
                        return True

                until(exited)
        finally:
            if owner.poll() is None:
                lab.release(role)
                owner.terminate()
                owner.wait(timeout=15)
            # Only the successor may reconcile the uncompleted intent.
            subprocess.run([CLI, "daemon", "start"], env=lab.env, cwd=lab.checkout,
                           capture_output=True, check=True, timeout=15)
        with Window(lab, "dark", foreground=show) as w:
            w.phase("Do not retry")
            plans.read_only(w)
            assert pending in w.element("explanation")["label"]
            assert w.find('label:"First test"')["visible"]
            w.capture(captures, "uncertain")
        assert bookmark(lab) == request
        audit(lab, plans.REVISED[:slot], offers=offers, lost=True)
    print(f"Owner death during {role} preserved the exact unsettled call across recovery. {slot} prompts.")


if __name__ == "__main__":
    args = argparse.ArgumentParser(description=__doc__)
    args.add_argument("--captures", type=Path, help="New directory for GPUI-rendered PNGs")
    args.add_argument("--show", action="store_true", help="Require visible walkthrough windows")
    options = args.parse_args()
    check_work_detector()
    folder = options.captures.resolve() if options.captures else None
    if folder:
        folder.mkdir(parents=True)
    for theme in ("light", "dark"):
        write_first(folder, theme, options.show)
        conflict(folder, theme, options.show)
    configure_first(folder, options.show)
    keyboard_setup(folder, options.show)
    installations()
    replaced_after_probe()
    version_after_reselection()
    untouched_path()
    repair_reviewer()
    save_failure()
    pin_bare_command()
    pending_reviewer()
    reviewer_after_clear()
    planner_after_clear(folder, options.show)
    planner_precedence()
    repair_installations()
    replacement_during_save()
    busy_settings(folder, options.show)
    admitted_call()
    newer_edit()
    scroll_and_focus()
    journey(folder, options.show)
    keyboard_scroll()
    unavailable()
    changed_scope()
    invisible_formatting()
    stale()
    refused_observer()
    refused_observer(visit=True)
    pending_save()
    write_failure()
    other_outcomes()
    for theme in ("light", "dark"):
        plans.correction(folder, theme, options.show)
        plans.retry(folder, theme, options.show)
    plans.narrow_keyboard()
    plans.decision_history()
    plans.withheld_review()
    plans.failed_replacement()
    plans.skipped_review()
    plans.unchanged()
    plans.critique()
    plan_races.reaccept()
    plan_races.superseded()
    plan_races.changed_terms()
    plan_races.stale_retry()
    plan_races.stale_correction()
    plan_races.local_refusal()
    plan_races.local_refusal(supersede=True)
    plan_races.blocked_release()
    plan_races.unconfirmed()
    plan_races.historical()
    plan_races.damaged_draft()
    plan_races.missing_review_table()
    plan_races.unavailable_revision()
    owner_loss("methodology", folder, options.show)
    owner_loss("change")
