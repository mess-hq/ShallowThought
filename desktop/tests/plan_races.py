"""Competing readers, versioned terms, and a crash just before owner admission."""

from contextlib import closing
import fcntl
import json
import os
import sqlite3

from double import NOTE, STOP_NOTE
from ledger import audit, bookmark, journal, no_execution, review_bookmark, sha, verify
from offline import offline, until
from plans import (INITIAL, REVISED, accept, accepted, inspect, note, offline_only, read_only,
                   revision, start)
from window import Window


def reaccept():
    with offline() as lab:
        with Window(lab) as w:
            start(w)
            accept(w, 1)
            w.send("click id:receipts")
            first = w.field("Accepted")["value"]
            w.close()
        launches = offline_only(lab)
        with Window(lab) as w, Window(lab) as stale:
            for reader in (w, stale):
                reader.phase("Method reviewed")
                accepted(reader, 1)
                reader.send("click id:withdraw")
                assert reader.field("Acceptance to withdraw")["value"] in first
                assert reader.field("Decision SHA-256")["value"] in first
            before = journal(lab)
            w.send("click id:cancel-review")
            accepted(w, 1)
            assert before == journal(lab)
            w.send("click id:withdraw")
            w.send("click id:confirm-withdraw count=2")
            until(lambda: w.enabled("accept"))
            assert w.enabled("change") and w.enabled("receipts") and not w.element("withdraw")
            accept(w, 1)
            before = journal(lab)
            stale.send("click id:confirm-withdraw count=2")
            until(lambda: stale.element("decision-notice"))
            accepted(stale, 1)
            assert before == journal(lab)
        with Window(lab) as w:
            w.phase("Method reviewed")
            accepted(w, 1)
            w.send("click id:receipts")
            history = w.send('find label:"Accepted"')["elements"]
            assert len(history) == 2
            assert w.field("Withdrawn")
        receipts, _ = audit(lab, INITIAL, decisions=["approve", "withdraw", "approve"])
        assert receipts[0]["id"] in first and receipts[0]["plan_sha256"] == receipts[2]["plan_sha256"]
        assert {r["id"] for r in receipts[::2]} == {
            r["id"] for r in receipts if any(r["id"] in e["value"] for e in history)}
        assert not lab.socket.exists() and launches == lab.launches()
    print("Offline accept, reopen, withdraw, reaccept. Stale withdrawal rejected. 3 receipts, 2 calls.")


def superseded():
    with offline() as lab, Window(lab) as w:
        start(w)
        with Window(lab) as prior, Window(lab) as old:
            prior.phase("Method reviewed")
            old.phase("Method reviewed")
            note(w)
            shown = inspect(w)
            lab.hold("change")
            w.send("click id:send-review")
            lab.ready("change")
            before = journal(lab)
            prior.send("click id:accept")
            until(lambda: prior.element("decision-notice"))
            read_only(prior)
            assert before == journal(lab)
            lab.release("change")
            revision(w, "Revision 2 of 2")
            w.phase("Method reviewed")
            old.send("click id:accept")
            until(lambda: old.element("decision-notice"))
            revision(old, "Revision 2 of 2")
            assert old.enabled("accept") and not old.element("accepted")
            audit(lab, REVISED, offers=[shown])
            # Read the saved replacement before a deliberate new decision.
            old.send("click id:comparison")
            assert NOTE in old.element("saved-diff")["value"]
            accept(old, 2)
        [decision], _ = audit(lab, REVISED, offers=[shown], decisions=["approve"])
        assert decision["revision"] == 2
    print("A pending correction and a new revision each invalidated an older acceptance.")


def changed_terms():
    with offline() as lab, Window(lab) as w:
        start(w)
        before = journal(lab)
        note(w)
        for invalid in ("µ" * 2049, "hide\u202econtrol"):
            w.replace("Requested changes", invalid)
            until(lambda: "4,096 UTF-8 bytes" in w.element("review-error").get("label", ""))
            assert not w.enabled("send-review") and not w.element("terms")
            assert journal(lab) == before and not review_bookmark(lab) and lab.launched() == 2
            w.replace("Requested changes", NOTE)
            until(lambda: w.enabled("send-review"))
        original = inspect(w)
        w.send("down id:send-review")
        w.settings("key secondary-,")
        w.leave("key escape")
        until(lambda: w.enabled("send-review"))
        w.send("up id:send-review")
        assert w.field("Requested changes")["value"] == NOTE
        fresh = inspect(w)
        assert original["Request ID"] != fresh["Request ID"]
        w.send("down id:send-review")
        w.send('click label:"Requested changes"')
        w.send("key secondary-a")
        w.type("Changed while held")
        until(lambda: w.enabled("send-review"))
        w.send("up id:send-review")
        assert journal(lab) == before and lab.launched() == 2
        w.replace("Requested changes", NOTE)
        stale = inspect(w)
        lab.configure(seconds=65, reviewer="offline-planner")
        w.send("click id:send-review count=2")
        until(lambda: w.element("review-error"))
        assert w.field("Requested changes")["value"] == NOTE
        assert not w.enabled("send-review") and not review_bookmark(lab)
        assert journal(lab) == before and lab.launched() == 2
        w.send("click id:refresh-review")
        # Admission pinned these profiles. A new global default changes the
        # budget, but cannot silently redirect the draft's copy of the reviewer.
        pinned = inspect(w, seconds=65)
        assert pinned["Request ID"] != stale["Request ID"]
        with closing(sqlite3.connect(lab.db)) as db:
            # Reproduce a second client's change to only the draft recipient.
            [(raw,)] = db.execute("SELECT settings FROM draft_agents")
            agents = json.loads(raw)
            agents["agents"]["offline-reviewer"]["model"] = "offline-planner"
            db.execute("UPDATE draft_agents SET revision=revision+1, settings=?",
                       (json.dumps(agents, separators=(",", ":")),))
            db.commit()
        w.send("click id:send-review")
        until(lambda: w.element("review-error"))
        assert not review_bookmark(lab) and journal(lab) == before and lab.launched() == 2
        w.send("click id:refresh-review")
        shown = inspect(w, reviewer="offline-planner", seconds=65)
        assert shown["Request ID"] != pinned["Request ID"]
        assert shown["Request ID"] != stale["Request ID"]
        w.send("click id:send-review")
        revision(w, "Revision 2 of 2")
        w.phase("Method reviewed")
        audit(lab, REVISED, offers=[shown], reviewer="offline-planner", seconds=65)
    print("Held releases, edits and changed recipients spent nothing until a new activation.")


def stale_retry():
    with offline() as lab, Window(lab) as w:
        fail = lab.login / "mode-gpt-6.2-sol"
        fail.write_text("fail-methodology")
        start(w, "Review incomplete")
        fail.unlink()
        w.send("click id:retry")
        stale = inspect(w, retry=True)
        with Window(lab) as second:
            second.phase("Review incomplete")
            second.send("click id:retry")
            fresh = inspect(second, retry=True)
            assert stale["Request ID"] != fresh["Request ID"]
            second.send("click id:send-review")
            until(lambda: second.enabled("accept"))
        before = journal(lab)
        w.send("click id:send-review")
        until(lambda: w.element("review-error"))
        assert not w.enabled("send-review") and journal(lab) == before
        w.send("key escape")
        until(lambda: w.enabled("accept"))
        assert not w.element("retry")
        _, results = audit(lab, (*INITIAL, "methodology"), offers=[fresh])
        assert results == ["failed", {"assessment": "supported"}]
    print("Two review previews and one successful retry. The stale send spent nothing.")


def stale_correction():
    with offline() as lab, Window(lab) as w:
        start(w)
        note(w)
        inspect(w)
        with Window(lab) as second:
            second.phase("Method reviewed")
            accept(second, 1)
        w.send("click id:send-review")
        until(lambda: w.element("review-error"))
        assert w.field("Requested changes")["value"] == NOTE
        w.send("key escape")
        until(lambda: w.enabled("withdraw"))
        accepted(w, 1)
        audit(lab, INITIAL, decisions=["approve"])
    print("An intervening acceptance invalidated a correction. Cancel returned to the actual plan.")


def local_refusal(*, supersede=False, private_clipboard=False):
    with offline() as lab, Window(lab) as w:
        start(w)
        revision(w, "Revision 1")
        note(w)
        original = inspect(w)
        proposal = bookmark(lab)
        before, launches = journal(lab), lab.launches()
        audit(lab, INITIAL)
        lab.stop()
        until(lambda: not lab.socket.exists())
        saved = lab.db.with_suffix(".saved")
        lab.db.rename(saved)
        try:
            w.send("click id:send-review count=2")
            until(lambda: w.element("review-error") or w.element("phase"))
            field = w.field("Requested changes")
            assert field.get("value") == NOTE, (field, w.element("phase"), w.element("explanation"))
            assert field["focused"] and not field["disabled"]
            assert "correction was not sent" in w.element("review-error")["label"]
            assert w.element("send-review")["disabled"] and not w.element("terms")
            assert not w.field("Request ID") and not lab.db.exists()
            if not supersede:
                # Only exercise Copy on an explicitly isolated test display.
                w.send("key secondary-a secondary-c" if private_clipboard else "key secondary-a")
                w.type("Edited")
                assert w.field("Requested changes")["value"] == "Edited"
                if private_clipboard:
                    w.send("key secondary-a secondary-v")
                else:
                    w.replace("Requested changes", NOTE)
                until(lambda: w.enabled("refresh-review"))
                assert w.field("Requested changes")["value"] == NOTE
                assert not w.enabled("send-review") and not lab.db.exists()
        finally:
            saved.rename(lab.db)
        assert bookmark(lab) == proposal and not review_bookmark(lab)
        assert before == journal(lab) and lab.launches() == launches and not lab.socket.exists()
        audit(lab, INITIAL)
        if supersede:
            return changed_target(lab, w, original)
        w.send("click id:refresh-review")
        fresh = inspect(w)
        assert original["Request ID"] != fresh["Request ID"]
        assert original["Plan SHA-256"] == fresh["Plan SHA-256"]
        assert w.field("Requested changes")["value"] == NOTE
        assert bookmark(lab) == proposal and not review_bookmark(lab)
        assert before == journal(lab) and lab.launches() == launches and not lab.socket.exists()
        w.send("click id:send-review count=2")
        revision(w, "Revision 2 of 2")
        w.phase("Method reviewed")
        _, results = audit(lab, REVISED, offers=[fresh])
        assert results == [{"assessment": "supported"}, "revision", {"assessment": "supported"}]
    print("Local refusal kept the note through a failed read. Only the fresh Send made v2, 4 calls total.")


def changed_target(lab, stale, original):
    with Window(lab) as second:
        second.phase("Method reviewed")
        note(second)
        shown = inspect(second)
        assert shown["Request ID"] != original["Request ID"]
        second.send("click id:send-review")
        revision(second, "Revision 2 of 2")
        second.phase("Method reviewed")
        assert second.enabled("change")
    before, launches = journal(lab), lab.launches()
    stale.send("click id:refresh-review")
    until(lambda: stale.enabled("refresh-review"))
    assert "Cannot prepare" in stale.element("review-error")["label"]
    assert not stale.enabled("send-review") and not stale.element("terms")
    field = stale.field("Requested changes")
    assert field["value"] == NOTE and not field["disabled"]
    stale.send("key escape")
    revision(stale, "Revision 2 of 2")
    assert before == journal(lab) and lab.launches() == launches
    audit(lab, REVISED, offers=[shown])
    print("Recheck kept the unsent note and refused to retarget it to the other window’s v2.")


def blocked_release():
    with offline() as lab, Window(lab) as w:
        start(w)
        note(w)
        shown = inspect(w)
        before, launches, proposal = journal(lab), lab.launches(), bookmark(lab)
        lab.stop()
        until(lambda: not lab.socket.exists())
        # Refuse owner startup before sending a frame, then fail only the
        # cleanup write. The earlier ID reservation must still be durable.
        with closing(sqlite3.connect(lab.db)) as db:
            db.executescript("""
                ALTER TABLE desktop_session ADD COLUMN follow_up TEXT;
                CREATE TRIGGER retain BEFORE UPDATE OF follow_up ON desktop_session
                WHEN OLD.follow_up IS NOT NULL AND NEW.follow_up IS NULL
                BEGIN SELECT RAISE(ABORT, 'cleanup unavailable'); END;
            """)
            db.commit()
        lab.socket.touch(exist_ok=False)
        try:
            w.send("click id:send-review count=2")
            w.phase("Delivery unknown")
            assert review_bookmark(lab) == shown["Request ID"]
        finally:
            lab.socket.unlink()
        with closing(sqlite3.connect(lab.db)) as db:
            db.execute("DROP TRIGGER retain")
            db.commit()
        # Even after both fixture faults are gone, a missing receipt alone
        # cannot authorize another request or release this reservation.
        for _ in range(2):
            read_only(w)
            assert shown["Request ID"] in w.element("explanation")["label"]
            held = w.element("held-note")
            assert held.get("value") == NOTE and shown["Request ID"] in held["label"]
            assert not w.element("terms") and not w.element("refresh-review")
            w.send("click id:reload-plan")
            until(lambda: w.enabled("reload-plan"))
        with Window(lab) as other:
            other.phase("Delivery unknown")
            read_only(other)
            assert shown["Request ID"] in other.element("explanation")["label"]
            assert not other.element("held-note")
        assert proposal == bookmark(lab) == verify(lab, 2)
        assert review_bookmark(lab) == shown["Request ID"]
        assert before == journal(lab) and launches == lab.launches()
        assert not lab.socket.exists()
    print("Failed reservation cleanup kept a selectable note and the exact hold. Reload and reopen spent nothing.")


def unconfirmed():
    with offline() as lab, Window(lab) as stale:
        start(stale)
        with Window(lab) as sender, Window(lab) as contender:
            sender.phase("Method reviewed")
            note(sender)
            shown = inspect(sender)
            contender.phase("Method reviewed")
            note(contender, STOP_NOTE)
            assert inspect(contender)["Request ID"] != shown["Request ID"]
            lab.stop()
            before = journal(lab)
            launches = lab.launches()
            home = os.open(lab.home, os.O_RDONLY | os.O_DIRECTORY)
            try:
                fcntl.flock(home, fcntl.LOCK_EX | fcntl.LOCK_NB)
                sender.send("click id:send-review")
                until(lambda: review_bookmark(lab) == shown["Request ID"])
                sender.crash()
            finally:
                os.close(home)
            contender.send("click id:send-review")
            until(lambda: contender.element("review-error"))
            refusal = contender.element("review-error")["label"]
            assert "Another request" in refusal and shown["Request ID"] in refusal
            field = contender.field("Requested changes")
            assert field["value"] == STOP_NOTE and field["focused"] and not field["disabled"]
            assert not contender.enabled("send-review") and not contender.element("terms")
            contender.send("key escape")
            contender.phase("Delivery unknown")
            read_only(contender)
            assert shown["Request ID"] in contender.element("explanation")["label"]
        stale.send("click id:accept")
        until(lambda: stale.element("decision-notice"))
        read_only(stale)
        with Window(lab) as observer:
            observer.phase("Delivery unknown")
            assert shown["Request ID"] in observer.element("explanation")["label"]
            assert observer.field("First test") and observer.enabled("reload-plan")
            observer.send("click id:reload-plan")
            until(lambda: observer.enabled("reload-plan"))
            read_only(observer)
            assert shown["Request ID"] in observer.element("explanation")["label"]
        assert journal(lab) == before and lab.launched() == 2 and not lab.socket.exists()
        assert lab.launches() == launches
        assert review_bookmark(lab) == shown["Request ID"]
        no_execution(lab)
    print("Crash before admission held the exact ID, preserved a competing note and blocked an old decision.")


def historical():
    for conflict in ("newer draft", "unverified review"):
        with offline() as lab, Window(lab) as stale:
            start(stale)
            audit(lab, INITIAL)
            lab.stop()
            with closing(sqlite3.connect(lab.db)) as db:
                if conflict == "newer draft":
                    db.execute("UPDATE drafts SET revision=revision+1, question='Changed elsewhere'")
                else:
                    db.execute("UPDATE review_events SET body=X'00' WHERE number=2")
                db.commit()
            before = journal(lab)
            stale.send("click id:accept")
            until(lambda: stale.element("decision-notice"))
            read_only(stale)
            with Window(lab) as w:
                until(lambda: w.element("phase"))
                read_only(w)
                assert w.field("First test") and w.enabled("reload-plan")
                if conflict == "newer draft":
                    assert "Historical" in w.element("explanation")["label"]
                    assert w.element("critique")
                else:
                    assert "cannot be verified" in w.element("explanation")["label"]
                    assert not w.element("critique")
            assert journal(lab) == before and lab.launched() == 2 and not lab.socket.exists()
            no_execution(lab)
    print("Superseded and damaged records retained verified prose and refused stale decisions.")


def damaged_draft():
    with offline() as lab, Window(lab) as stale:
        start(stale)
        accept(stale, 1)
        stale.send("click id:receipts")
        receipt = stale.field("Accepted")["value"]
        stale.send("click id:withdraw")
        launches = offline_only(lab)
        with closing(sqlite3.connect(lab.db)) as db:
            db.execute("UPDATE drafts SET question=''")
            db.commit()
        before = journal(lab)
        contents = sha(lab.db.read_bytes())
        stale.send("click id:confirm-withdraw")
        until(lambda: stale.element("decision-notice"))
        read_only(stale)
        with Window(lab) as w:
            until(lambda: w.element("phase"))
            read_only(w)
            assert w.field("First test") and w.enabled("reload-plan")
            assert "cannot be verified" in w.element("explanation")["label"]
            assert not w.element("accepted") and w.element("critique")
            w.send("key end")
            w.send("click id:receipts")
            assert w.field("Accepted")["value"] == receipt
        [decision], _ = audit(lab, INITIAL, decisions=["approve"])
        assert decision["id"] in receipt and journal(lab) == before
        assert sha(lab.db.read_bytes()) == contents
        assert lab.launches() == launches and not lab.socket.exists()
    print("Unreadable draft blocked withdrawal. Offline reopen preserved the plan, critique and receipt.")


def missing_review_table():
    for table in ("review_heads", "review_events"):
        with offline() as lab, Window(lab) as stale:
            start(stale)
            note(stale)
            shown = inspect(stale)
            stale.send("click id:send-review")
            revision(stale, "Revision 2 of 2")
            stale.phase("Method reviewed")
            accept(stale, 2)
            stale.send("click id:receipts")
            receipt = stale.field("Accepted")["value"]
            stale.send("click id:withdraw")
            launches = offline_only(lab)
            [decision], _ = audit(lab, REVISED, offers=[shown], decisions=["approve"])
            assert decision["id"] in receipt
            with closing(sqlite3.connect(lab.db)) as db:
                db.execute(f"ALTER TABLE {table} RENAME TO missing")
                db.commit()
            contents = sha(lab.db.read_bytes())
            stale.send("click id:confirm-withdraw")
            until(lambda: stale.element("decision-notice"))
            with Window(lab) as fresh:
                for w in (stale, fresh):
                    until(lambda: w.element("phase"))
                    read_only(w)
                    assert w.field("First test") and w.enabled("reload-plan")
                    assert not w.element("accepted")
                    detail = w.element("explanation")["label"]
                    if table == "review_heads":
                        revision(w, "Revision 2 of 2")
                        assert "cannot be verified" in detail and w.element("critique")
                        if not w.element("receipts")["expanded"]:
                            w.send("key end")
                            w.send("click id:receipts")
                        assert w.field("Accepted")["value"] == receipt
                    else:
                        w.phase("Delivery unknown")
                        revision(w, "Revision 1")
                        assert shown["Request ID"] in detail
                        assert not w.element("critique") and not w.element("receipts")
            assert review_bookmark(lab) == shown["Request ID"]
            assert sha(lab.db.read_bytes()) == contents
            assert lab.launches() == launches and not lab.socket.exists()
            no_execution(lab)
    print("Lost review index retained the v2 receipt. Lost events retained v1 and the exact request on hold.")


def unavailable_revision():
    with offline() as lab, Window(lab) as w:
        start(w)
        offers = []
        for n, message in ((2, NOTE), (3, STOP_NOTE)):
            note(w, message)
            offers.append(inspect(w))
            w.send("click id:send-review")
            revision(w, f"Revision {n} of {n}")
            w.phase("Method reviewed")
        audit(lab, (*REVISED, "change", "methodology"), offers=offers)
        latest = offers[-1]["Request ID"]
        launches = offline_only(lab)

        # The first replacement is lost while v3 is on screen. An old click
        # for v2 must retain v1 and the actual unresolved follow-up identity.
        with closing(sqlite3.connect(lab.db)) as db:
            db.execute("UPDATE review_events SET body=X'00' WHERE number=4")
            db.commit()
        before = journal(lab)
        w.send("click id:earlier")
        w.phase("Delivery unknown")
        detail = w.element("explanation")["label"]
        assert "Revision 2" in detail and latest in detail, detail
        revision(w, "Revision 1")
        read_only(w)
        assert w.field("First test") and w.element("critique") and w.enabled("reload-plan")
        w.send("click id:reload-plan")
        until(lambda: w.enabled("reload-plan"))
        assert latest in w.element("explanation")["label"]
        read_only(w)
        assert journal(lab) == before and review_bookmark(lab) == latest
        assert lab.launches() == launches and not lab.socket.exists()
        no_execution(lab)
    print("Lost middle revision kept verified v1 and the exact later request on hold. 6 calls total.")
