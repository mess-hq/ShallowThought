"""Exercise only the real window and the isolated owner's public planning path."""

import json
import subprocess

from double import MEASURE, NOTE, proposal
from first_run import SOL, configure, configured, fresh
from ledger import (audit, bookmark, journal, no_execution, review_bookmark, sha, verify, verify_disclosure,
                    verify_withheld)
from offline import CLI, QUESTION, offline, until
from window import Window

INITIAL = ("propose", "methodology")
REVISED = (*INITIAL, "change", "methodology")


def start(w, phase="Method reviewed"):
    w.type(QUESTION)
    w.ready()
    w.send("click id:start")
    w.phase(phase)


def read_only(w):
    for action in ("accept", "withdraw", "change", "retry", "start", "send-review"):
        assert not w.element(action), action


def revision(w, title):
    until(lambda: w.element("revision").get("label") == title)


def note(w, message=NOTE):
    w.send("click id:change")
    field = w.field("Requested changes")
    assert field["focused"] and not field["value"] and not w.enabled("send-review")
    w.type(message)
    until(lambda: w.enabled("send-review"))
    assert w.field("Requested changes")["value"] == message


def inspect(w, *, retry=False, reviewer=SOL, planner="offline-planner", seconds=300):
    until(lambda: w.enabled("send-review"))
    assert reviewer in w.element("Reviewer")["label"]
    budget = w.element("review-budget")["label"]
    assert f"{seconds} s" in budget and "Charges may apply" in budget
    titles = ["Request ID", "Grant", "Plan SHA-256", "Reviewer instructions",
              "Reviewer response schema", "Reviewer settings"]
    if retry:
        assert "1 call" in budget and not w.element("Planner")
        assert "charges" in w.element("prior-cost")["label"]
        titles.append("Exact reviewer input")
    else:
        assert "2 calls" in budget and planner in w.element("Planner")["label"]
        titles.extend(("Exact planner input", "Planner response schema", "Planner settings"))
    w.send("click id:terms")
    assert w.element("terms")["expanded"]
    shown = {k: w.field(k)["value"] for k in titles}
    for value in shown.values():
        assert value and not any(str(p) in value for p in (w.lab.home, w.lab.checkout, w.lab.tools))
    w.send("click id:terms")
    until(lambda: w.element("send-review").get("visible"))
    return shown


def accept(w, n):
    assert f"revision {n}" in w.element("decision-effect")["label"]
    w.send("click id:accept count=2")
    until(lambda: w.enabled("withdraw"))
    accepted(w, n)


def accepted(w, n):
    assert w.element("accepted")["label"] == "No experiment has started."
    assert w.element("decision-effect")["label"] == f"Plan accepted · Revision {n}"
    assert not any(w.element(a) for a in ("accept", "retry", "change", "start"))
    assert w.enabled("withdraw") and w.enabled("receipts")


def offline_only(lab):
    lab.stop()
    lab.config.unlink()
    for path in lab.tools.iterdir():
        path.unlink()
    return lab.launches()


def pending_status(lab, proposal_id, shown):
    """Read the admitted change by the original proposal ID while its reply is held."""
    before, launches = journal(lab), lab.launches()
    assert len(before) == 3 and lab.launched() == 3
    change = json.loads(before[-1][2])["entry"]["intent"]
    assert change["inputs"]["id"] == shown["Request ID"] == review_bookmark(lab)
    assert change["inputs"]["role"] == "change" and change["grant"]["name"] == shown["Grant"]
    saved = sha(lab.db.read_bytes())
    result = subprocess.run([CLI, "status", proposal_id, "--json"], cwd=lab.checkout, env=lab.env,
                            stdin=subprocess.DEVNULL, capture_output=True, check=True, timeout=10)
    assert not result.stderr
    status = json.loads(result.stdout)
    assert status["request_id"] == proposal_id == bookmark(lab)
    assert status["state"] == "accepted" and status["reason"] == "Planning or review has not settled."
    assert status["next"] == f"tho status {proposal_id} --json"
    assert status["unsettled_id"] is status["experiment_id"] is status["evidence_sha256"] is None
    assert sha(lab.db.read_bytes()) == saved and journal(lab) == before
    assert lab.launches() == launches and lab.launched() == 3
    no_execution(lab)


def correction(captures, theme, show):
    with offline(first_run=True) as lab:
        with Window(lab, theme, foreground=show) as w:
            fresh(w)
            w.type(QUESTION)
            w.ready()
            w.settings("click id:start")
            configure(w, probe=True)
            w.leave()
            w.ready()
            configured(w)
            w.send("click id:inspect")
            initial = w.disclosure()
            w.send("click id:start count=2")
            w.phase("Method reviewed")
            proposal_id = verify(lab, 2, planner=SOL, profiles=("codex-sol", "codex-sol"))
            verify_disclosure(lab, initial)
            revision(w, "Revision 1")
            w.capture(captures, "04-plan")
            w.send("click id:details")
            w.send("key end")
            assert w.field("Permissions needed")["visible"]
            position = w.field("Assumptions")["bounds"]
            before = journal(lab)
            note(w)
            abandoned = inspect(w, planner=SOL)
            w.send("click id:cancel-review")
            assert w.element("details")["expanded"] and w.field("Assumptions")["bounds"] == position
            assert lab.launched() == 2 and journal(lab) == before and not review_bookmark(lab)
            w.send("key home")
            w.send("click id:details")
            note(w)
            w.capture(captures, "correction")
            shown = inspect(w, planner=SOL)
            assert shown["Request ID"] != abandoned["Request ID"]
            lab.hold("change")
            lab.hold("methodology")
            w.send("click id:send-review count=2")
            w.phase("Change in progress")
            lab.ready("change")
            pending_status(lab, proposal_id, shown)
            assert w.field("First test")["visible"] and w.enabled("critique")
            read_only(w)
            w.close()
        with Window(lab, theme, foreground=show) as w:
            w.phase("Change in progress")
            revision(w, "Revision 1")
            read_only(w)
            assert lab.launched() == 3
            lab.release("change")
            lab.ready("methodology")
            revision(w, "Revision 2 of 2")
            w.phase("Review in progress")
            read_only(w)
            assert not w.element("critique") and lab.launched() == 4
            lab.release("methodology")
            w.phase("Method reviewed")
            w.send("click id:comparison")
            diff = w.element("saved-diff")["value"]
            assert NOTE == w.field("Your correction")["value"]
            assert proposal()["comparisons"][0]["measure"] in diff
            assert MEASURE in diff and "comparisons[1].measure" in diff
            w.capture(captures, "revised")
            w.send("click id:earlier")
            revision(w, "Revision 1 of 2 · Earlier version")
            read_only(w)
            assert not w.element("comparison") and w.enabled("critique")
            w.send("click id:latest")
            revision(w, "Revision 2 of 2")
            assert w.element("comparison")["expanded"]
            w.send("click id:comparison")
            accept(w, 2)
            w.capture(captures, "accepted")
            w.close()
        launches = offline_only(lab)
        with Window(lab, theme, foreground=show) as w:
            w.phase("Method reviewed")
            accepted(w, 2)
            w.send("click id:receipts")
            receipt = w.field("Accepted")["value"]
            w.send("click id:earlier")
            revision(w, "Revision 1 of 2 · Earlier version")
            read_only(w)
            assert not w.element("receipts") and not w.element("accepted")
            w.send("click id:latest")
            revision(w, "Revision 2 of 2")
            accepted(w, 2)
            assert w.field("Accepted")["value"] == receipt
        assert bookmark(lab) == proposal_id and not lab.socket.exists() and launches == lab.launches()
        [decision], results = audit(lab, REVISED, offers=[shown], decisions=["approve"], setup=True)
        assert results == [{"assessment": "supported"}, "revision", {"assessment": "supported"}]
        assert decision["revision"] == 2 and decision["id"] in receipt and decision["plan_sha256"] in receipt
        assert decision["action"]["approve"]["assessment"]["sha256"] in receipt
    print(f"{theme}: clean Settings → two independent reviews → accepted v2 → offline receipt. "
          "Cancel unchanged. 1 proposal, 2 grants, 4 calls, 0 evaluator jobs or experiments.")


def retry(captures, theme, show):
    with offline() as lab:
        fail = lab.login / "mode-gpt-6.2-sol"
        fail.write_text("fail-methodology")
        with Window(lab, theme, foreground=show) as w:
            start(w, "Review incomplete")
            assert not w.element("accept") and w.enabled("retry")
            explanation = w.element("explanation")["label"]
            assert "failed" in explanation and "charges" in explanation
            assert "charges" in w.element("decision-effect")["label"]
            before = journal(lab)
            w.capture(captures, "failed-review")
            if theme == "light":
                w.send("resize 390 730")
                until(lambda: w.send("windows")["windows"][0]["width"] == 390)
                assert w.element("retry")["visible"] and w.element("explanation")["visible"]
                assert w.element("retry")["bounds"]["y"] > w.element("change")["bounds"]["y"]
                w.capture(captures, "narrow-review")
            w.close()
        fail.unlink()
        with Window(lab, theme, foreground=show) as w:
            w.phase("Review incomplete")
            w.send("click id:retry")
            cancelled = inspect(w, retry=True)
            w.send("key escape")
            assert w.enabled("retry") and journal(lab) == before and lab.launched() == 2
            w.send("click id:retry")
            shown = inspect(w, retry=True)
            assert cancelled["Request ID"] != shown["Request ID"]
            w.send("click id:send-review count=2")
            until(lambda: w.enabled("accept"))
            assert not w.element("retry")
            w.send("key end")
            w.send("click id:calls")
            prior = w.field("Methodology review about v1 · provider attempt failed")
            assert "unknown" in prior["value"] and "PRIVATE" not in prior["value"]
            assert journal(lab)[:len(before)] == before
        _, results = audit(lab, (*INITIAL, "methodology"), offers=[shown])
        assert results == ["failed", {"assessment": "supported"}]
    print(f"{theme}: failed review retained. One new reviewer grant, 3 calls total, no second planner.")


def withheld_review():
    model = "claude-fable-5"
    with offline(first_run=True) as lab, Window(lab) as w:
        fresh(w)
        w.settings()
        w.send("click id:claude")
        w.replace("CLI version", "2.1.353")
        w.replace("Model ID", model)
        w.leave()
        (lab.login / "mode-claude").write_text("deny-check-2")
        start(w, "Review incomplete")
        assert "No prompt was sent" in w.element("explanation")["label"]
        assert not w.element("accept") and w.enabled("retry")
        assert [s.split()[0] for s in lab.launches()] == ["login", "call", "login"]
        assert not (lab.login / "2.stdin").exists()
        before = journal(lab)
        w.send("click id:retry")
        assert "No reviewer prompt was sent" in w.element("prior-cost")["label"]
        shown = inspect(w, retry=True, reviewer=model)
        w.send("click id:send-review")
        until(lambda: w.enabled("accept"))
        w.send("key end")
        w.send("click id:calls")
        failed = w.field("Methodology review about v1 · provider attempt failed")["value"]
        assert "No prompt was sent" in failed and "cost unknown" not in failed
        successful = w.field("Methodology review about v1 · assessment saved")["value"]
        assert "estimate USD 0.017" in successful and "billed cost unknown" in successful
        assert journal(lab)[:2] == before
        verify_withheld(lab, model, shown)
    print("Denied reviewer login sent no prompt. Retry used a fresh grant. 3 checks, 2 prompts total.")


def failed_replacement():
    with offline() as lab, Window(lab) as w:
        start(w)
        note(w)
        change = inspect(w)
        fail = lab.login / "mode-gpt-6.2-sol"
        fail.write_text("fail-methodology")
        w.send("click id:send-review")
        revision(w, "Revision 2 of 2")
        w.phase("Review incomplete")
        assert not w.element("accept") and not w.element("critique") and w.enabled("retry")
        w.send("click id:earlier")
        revision(w, "Revision 1 of 2 · Earlier version")
        assert w.enabled("critique") and w.element("phase")["label"] == "Method reviewed"
        read_only(w)
        w.send("click id:latest")
        revision(w, "Revision 2 of 2")
        w.send("click id:comparison")
        assert MEASURE in w.element("saved-diff")["value"] and w.enabled("retry")
        assert not w.element("accept")
        fail.unlink()
        w.send("click id:retry")
        assert w.element("prior-cost"), w.element("review-error")
        review = inspect(w, retry=True)
        request = json.loads(review["Exact reviewer input"])
        assert request["revision"] == 2 and request["corrections"] == [NOTE]
        w.send("click id:send-review")
        until(lambda: w.enabled("accept"))
        accept(w, 2)
        [receipt], results = audit(lab, (*REVISED, "methodology"), offers=[change, review],
                                   decisions=["approve"])
        assert results[-2:] == ["failed", {"assessment": "supported"}]
        assert receipt["action"]["approve"]["assessment"]["review"] == review["Request ID"]
    print("Failed v2 review kept v1 readable. Only the fresh v2 reviewer qualified acceptance. 5 calls.")


def skipped_review():
    with offline() as lab, Window(lab) as w:
        lab.hold("propose")
        start(w, "Planning in progress")
        lab.ready("propose")
        lab.configure(seconds=65)
        lab.release("propose")
        w.phase("Review incomplete")
        assert "did not start" in w.element("explanation")["label"]
        verify(lab, 1, skipped="settings")
        w.send("click id:retry")
        shown = inspect(w, retry=True, seconds=65)
        w.send("click id:send-review")
        until(lambda: w.enabled("accept"))
        audit(lab, INITIAL, offers=[shown], seconds=65, skipped="settings")
    print("Review skipped after a settings change. New 65 s reviewer grant, 2 calls total.")


def unchanged():
    for mode, reason in (("clarify", "Which intervals need separate medians?"),
                         ("decline", "This sample supports"),
                         ("identical", "same plan")):
        with offline() as lab, Window(lab) as w:
            (lab.login / mode).touch()
            start(w)
            note(w)
            shown = inspect(w)
            w.send("click id:send-review")
            reply = until(lambda: w.element("planner-reply"))
            assert reason in reply["value"], reply
            revision(w, "Revision 1")
            assert not w.element("earlier") and not w.element("retry") and w.enabled("change")
            assert w.enabled("accept") and not w.element("comparison")
            audit(lab, (*INITIAL, "change"), offers=[shown])
            if mode == "clarify":
                note(w)
                follow_up = inspect(w)
                prompt = json.loads(follow_up["Exact planner input"])
                assert prompt["previous"]["message"] == NOTE
                assert reason in prompt["previous"]["reply"]
                assert prompt["awaiting_clarification"] == [NOTE]
                w.send("key escape")
                assert lab.launched() == 3
    print("Clarification, decline and identical replacement each kept v1 and its review. 3 calls each.")


def critique():
    for mode, phase, severity in (("blocker", "Changes needed", "Blocker"),
                                  ("missing-decision", "Question for you", "Missing decision")):
        with offline() as lab, Window(lab) as w:
            marker = lab.login / mode
            marker.touch()
            start(w, phase)
            issue = w.field(f"{severity} · plan.resources")
            assert "host is unavailable" in issue["value"] and "Choose a test host" in issue["value"]
            assert not w.element("accept") and not w.element("retry") and w.enabled("change")
            if mode == "missing-decision":
                assert "Which host" in w.element("explanation")["label"]
            marker.unlink()
            note(w)
            shown = inspect(w)
            w.send("click id:send-review")
            revision(w, "Revision 2 of 2")
            w.phase("Method reviewed")
            assert w.enabled("accept") and not w.element("retry")
            w.send("click id:earlier")
            revision(w, "Revision 1 of 2 · Earlier version")
            assert w.element("phase")["label"] == phase
            assert w.field(f"{severity} · plan.resources")["value"] == issue["value"]
            read_only(w)
            audit(lab, REVISED, offers=[shown])
    print("Blocker and missing decision each stood until replacement. Only v2 was eligible.")


def decision_history():
    with offline() as lab, Window(lab) as w:
        start(w)
        accept(w, 1)
        w.send("click id:withdraw")
        w.send("click id:confirm-withdraw")
        until(lambda: w.enabled("change"))
        note(w)
        shown = inspect(w)
        w.send("click id:send-review")
        revision(w, "Revision 2 of 2")
        w.phase("Method reviewed")
        assert not w.element("receipts") and not w.element("accepted")
        w.send("click id:earlier")
        revision(w, "Revision 1 of 2 · Earlier version")
        read_only(w)
        w.send("key end")
        w.send("click id:receipts")
        first = w.field("Accepted")["value"]
        withdrawn = w.field("Withdrawn")["value"]
        w.send("click id:latest count=2")
        revision(w, "Revision 2 of 2")
        assert w.enabled("accept") and not w.element("accepted")
        audit(lab, REVISED, offers=[shown], decisions=["approve", "withdraw"])
        w.send("click id:comparison")
        assert NOTE in w.element("saved-diff")["value"]
        accept(w, 2)
        w.send("click id:receipts")
        current = w.field("Accepted")["value"]
        assert not w.field("Withdrawn")
        receipts, _ = audit(lab, REVISED, offers=[shown], decisions=["approve", "withdraw", "approve"])
        assert [item["revision"] for item in receipts] == [1, 1, 2]
        for receipt, text in zip(receipts, (first, withdrawn, current), strict=True):
            assert receipt["id"] in text and receipt["plan_sha256"] in text
        assert receipts[0]["id"] in withdrawn and receipts[0]["id"] not in current
    print("Withdrawn approval stayed on v1. The current decision named only v2 and its reviewer.")


def narrow_keyboard():
    with offline() as lab, Window(lab) as w:
        start(w)
        w.send("resize 360 440")
        until(lambda: w.send("windows")["windows"][0]["width"] == 360)
        effect = w.element("decision-effect")["bounds"]
        assert effect["x"] + effect["width"] <= 360
        note(w)

        def focus(name, key="tab"):
            w.send(f"key {key}")
            until(lambda: w.element(name).get("focused") and w.element(name)["visible"])

        focus("terms")
        w.send("key enter")
        assert w.element("terms")["expanded"]
        titles = ("Request ID", "Grant", "Plan SHA-256", "Exact planner input",
                  "Planner response schema", "Reviewer instructions", "Reviewer response schema")
        shown = {title: w.field(title)["value"] for title in titles}
        w.send("key end")
        assert w.field("Reviewer response schema")["visible"]
        w.send("key home")
        # An activation off screen may reveal a button. It cannot submit.
        focus("cancel-review")
        focus("send-review")
        w.send("key home")
        assert not w.element("send-review")["visible"]
        w.send("key enter")
        until(lambda: w.element("send-review")["visible"])
        assert lab.launched() == 2 and not review_bookmark(lab)
        focus("cancel-review", "shift-tab")
        focus("terms", "shift-tab")
        w.send("key shift-tab")
        until(lambda: w.field("Requested changes")["visible"] and w.field("Requested changes")["focused"])
        for name in ("terms", "cancel-review", "send-review"):
            focus(name)
        w.send("key enter enter")
        revision(w, "Revision 2 of 2")
        w.phase("Method reviewed")
        audit(lab, REVISED, offers=[shown])
    print("360 × 440: keyboard access to full terms and editor, off-screen activation refused, 4 calls.")
