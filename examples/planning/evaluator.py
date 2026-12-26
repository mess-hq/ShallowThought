"""Rehearse one Sweep #92 evaluator draft. Its source is only ever read here."""

import argparse
import json
import re
import sys
from pathlib import Path

import methodology
from review import canonical, events, save
from terminal import Lab, code, sha, until

# None of these may start because of a draft. Each stand-in records its use.
FORBIDDEN = ("go", "gofmt", "goimports", "sh", "bash", "zsh")
UNCHECKED = "Behavior unchecked · Nothing has run against the project"


def guard(lab):
    for name in FORBIDDEN:
        path = lab.bin / name
        path.write_text(
            f"#!{sys.executable} -I\n"
            f"open({str(lab.login / 'forbidden')!r}, 'a').write({name!r} + '\\n')\n"
            "raise SystemExit(1)\n"
        )
        path.chmod(0o700)


def inert(lab):
    """No tool ran, and only the private database ever held the program."""
    ran = lab.login / "forbidden"
    assert not ran.exists(), ran.read_text()
    for path in lab.base.rglob("*"):
        if lab.bin in path.parents or path.name.startswith("drafts.sqlite3") or not path.is_file():
            continue
        assert b"func main()" not in path.read_bytes(), path.relative_to(lab.base)


def ask(window):
    """The preview names every identity that the grant will bind."""
    prompt = window.enter("prepare", "to allow this one call")
    for marker in (
        "Author        ", "Will send     ", "Not sent      ", "Maximum       1 model call · ",
        "no experiments", "Design        Plan SHA-256 ", "Assessment    review-",
        "Approval      decision-", "evaluator-author-v1 · input SHA-256 ",
    ):
        assert marker in prompt, (marker, prompt)
    return prompt


def start(window, prompt):
    return window.enter(code(prompt), "Evaluator requested")


def preparations(lab, proposal):
    with lab.connection() as db:
        rows = db.execute(
            "SELECT number,held,sha256,body FROM preparations WHERE proposal=? ORDER BY number",
            (proposal,),
        ).fetchall()
    for index, (number, _, digest, body) in enumerate(rows, 1):
        assert number == index and sha(body) == digest
    return [(bool(held), json.loads(body)) for _, held, _, body in rows]


def finished(lab, proposal, number=1):
    def check():
        found = preparations(lab, proposal)
        return len(found) >= number and not found[number - 1][0] and found[number - 1][1]
    return until(check)


def check_draft(lab, record, call, approval):
    """Recompute every digest from the wire, the receipt and the raw reply."""
    basis, inputs = record["basis"], record["inputs"]
    raw = (lab.login / f"{call}.stdin").read_bytes()
    assert sha(raw) == inputs["stdin_sha256"]
    assert (lab.login / f"{call}.schema").read_text() == inputs["schema_sha256"]
    decision = approval["entry"]["decision"]
    assert basis["source"] == approval["stamp"]["source"]
    assert basis["plan_sha256"] == approval["stamp"]["plan_sha256"] == decision["plan_sha256"]
    assert basis["decision"] == decision["id"]
    assert basis["decision_sha256"] == sha(canonical(approval))
    assert basis["assessment"] == decision["action"]["approve"]["assessment"]
    assert record["grant"] == {
        "name": "evaluator-author-v1", "inputs_sha256": sha(canonical([basis, inputs])),
    }
    answer = json.loads(record["attempt"]["completion"]["message"]["Ok"])["answer"]
    assert record["draft"] == {
        "version": 1,
        "source_sha256": sha(answer["source"].encode()),
        "submission_sha256": sha(canonical([1, basis, inputs, record["grant"], record["attempt"]])),
    }
    return json.loads(raw), answer


def shown_source(text):
    """Rebuild the program from the numbered lines a person sees."""
    rows = re.findall(r"^ +(\d+) │ (.*)$", text, re.M)
    assert [int(n) for n, _ in rows] == list(range(1, len(rows) + 1))
    source = "\n".join(line for _, line in rows)
    return source if "\n      [no final newline]" in text else source + "\n"


def exercise(lab, planner="codex-sol", reviewer="claude-fable"):
    guard(lab)
    lab.profiles(planner, reviewer)
    evidence = methodology.exercise(lab)
    approval = evidence["approval"]
    proposal = approval["stamp"]["source"]["proposal"]
    planned, checks = len(lab.calls()), len(lab.checks())
    assert planned == 5 and not lab.project.exists()

    # Approval was free and local. Only a separate grant reaches the author.
    lab.install()
    lab.profiles(planner, reviewer)
    window = lab.open(lab.empty, ("--review", proposal))
    prompt = ask(window)
    decision = approval["entry"]["decision"]
    for marker in (
        "approved plan v2 and 1 correction", "4 selected excerpts", "300 s",
        decision["id"], decision["plan_sha256"], sha(canonical(approval)),
        decision["action"]["approve"]["assessment"]["sha256"],
    ):
        assert marker in prompt, marker
    exact = window.enter("i", "Response schema · SHA-256")
    assert "Duration::from_micros(50)" in exact and code(exact) != code(prompt)
    assert (len(lab.calls()), len(lab.checks())) == (planned, checks)

    # Close the terminal while the author is still working.
    lab.mode("block-evaluator")
    start(window, exact)
    until(lambda: (lab.login / f"{planned + 1}.process").exists())
    window.close()
    assert preparations(lab, proposal)[0][0]
    (lab.login / "release").touch()
    record = finished(lab, proposal)
    request, answer = check_draft(lab, record, planned + 1, approval)
    assert request["plan"] == evidence["after"]["plan"] and request["revision"] == 2
    assert request["corrections"] == evidence["after"]["corrections"] == [methodology.CORRECTION]
    assert "user-space stacks only" in request["plan"]["comparisons"][0]["measure"]
    assert "tree" in request["plan"]["comparisons"][0]["vary"]
    assert "wide" in request["plan"]["comparisons"][0]["vary"]
    assert "Hold tuning." in request["plan"]["stop"]
    for private in ("Author-only", "UNSELECTED", "findings", "Construction or unobserved", str(lab.base)):
        assert private not in json.dumps(request), private
    login = int(lab.recipients()[planned][0] == "claude")
    assert (len(lab.calls()), len(lab.checks())) == (planned + 1, checks + login)

    # Nothing below needs a service, settings, a provider or the checkout.
    lab.stop()
    lab.config.unlink()
    for cli in ("codex", "claude"):
        (lab.bin / cli).unlink()
    before = lab.database.read_bytes()
    back = lab.open(lab.empty, ("--review", proposal))
    assert "An evaluator draft exists as text. Its behavior is unchecked." in back.transcript
    view = back.enter("evaluator", f"Draft 1 · {UNCHECKED}")
    assert "evaluator checks" in view
    checks_view = back.enter("evaluator checks", "17 synthetic cases match this plan")
    for marker in (
        "Draft 1 · Approved plan v2 · Behavior unchecked", "1 build and up to 17 trials",
        "Duplicate scans", "matched sampling conditions", "Keep tuning on hold",
        "did not bind this draft", "Isolation after owner loss is unproven",
        "No grant issued · 0 builds · 0 trials · 0 model calls",
        "Independent checks and your requested evaluator review",
    ):
        assert marker in checks_view, marker
    back.enter("qualify", "Use a verb from the menu")
    back.enter("evaluator qualify", "Use evaluator, optionally")
    for marker in (
        "nobody has checked these claims", "Whether user-space samples can tell polling from construction",
        "Repeatability, kernel attribution", "Independent checks and your requested evaluator review",
        "A separate grant, a budget and these permissions", "Obtain separate approval and a budget",
    ):
        assert marker in view, marker
    source = back.enter("evaluator source", record["draft"]["source_sha256"])
    assert shown_source(source) == answer["source"]
    references = back.enter("evaluator refs", "Author points to source lines")
    assert "It does not show that the lines do so." in references
    history = back.enter("evaluator history", record["draft"]["submission_sha256"])
    assert "Potentially billed 1" in history
    assert "No request sent" in back.enter("prepare", "already has a draft")
    back.close()
    assert lab.database.read_bytes() == before
    assert not (lab.home / "daemon.sock").exists()
    assert (len(lab.calls()), len(lab.checks())) == (planned + 1, checks + login)
    assert events(lab, proposal)[-1] == approval
    inert(lab)
    return {
        "approval": approval, "request": request, "preparation": record,
        "counts": {"planning": 3, "correction": 2, "approval": 0, "evaluator_author": 1,
                   "login_checks_before": checks, "login_checks_for_the_author": login},
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--planner", default="codex-sol")
    parser.add_argument("--reviewer", default="claude-fable", help="profile or same")
    args = parser.parse_args()
    lab = Lab(args.binary)
    try:
        evidence = exercise(lab, args.planner, args.reviewer)
        save(args.output, lab, evidence)
        record = evidence["preparation"]
        print("Scripted Sweep #92. One evaluator draft. Nothing compiled or ran it.")
        print("Plan", record["basis"]["plan_sha256"])
        print("Decision", record["basis"]["decision"])
        print("Source", record["draft"]["source_sha256"])
        print(evidence["counts"])
    finally:
        lab.close()


if __name__ == "__main__":
    main()
