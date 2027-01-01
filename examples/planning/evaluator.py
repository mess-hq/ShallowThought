"""Rehearse one Sweep #92 evaluator draft. Its source is only ever read here."""

import argparse
import json
import re
import sys
from pathlib import Path

import methodology
from evaluator_evidence import check_draft, check_history, check_inspection, generic
from review import canonical, events, save
from fixture import Lab, sha, until

# None of these may start because of a draft. Each stand-in records its use.
FORBIDDEN = ("go", "gofmt", "goimports", "sh", "bash", "zsh")
UNCHECKED = "Behavior unchecked · Nothing has run against the project"
FREE_READ = "This read    No grant issued · 0 builds · 0 trials · 0 model calls"


def guard(lab):
    for name in FORBIDDEN:
        path = lab.bin / name
        path.write_text(
            f"#!{sys.executable} -I\n"
            f"open({str(lab.login / 'forbidden')!r}, 'a').write({name!r} + '\\n')\n"
            "raise SystemExit(1)\n"
        )
        path.chmod(0o700)


def inert(lab, correction=None):
    """A correction double may also keep one specifically granted stdin."""
    ran = lab.login / "forbidden"
    assert not ran.exists(), ran.read_text()
    for path in lab.base.rglob("*"):
        if lab.bin in path.parents or path.name.startswith("drafts.sqlite3") or not path.is_file():
            continue
        if correction and path == correction[0]:
            assert sha(path.read_bytes()) == correction[1]
            continue
        assert b"func main()" not in path.read_bytes(), path.relative_to(lab.base)


def ask(client, version=None):
    """The preview names every identity that the grant will bind."""
    prompt = client.call("prepare")
    for marker in (
        "Author        ", "Will send     ", "Not sent      ", "Maximum       1 model call · ",
        "no experiments", "Design        Plan SHA-256 ", "Assessment    review-",
        "Approval      decision-", "Interface     ", "control cases or answers",
    ):
        assert marker in prompt, (marker, prompt)
    if version is None:
        version = 1 if "Generic v1" in prompt else 2
    assert f"evaluator-author-v{version} · input SHA-256 " in prompt
    if version == 1:
        assert "No reviewed contract matches this exact plan" in prompt
    else:
        assert "contract and guide" in prompt and "required checks · quantities_v1" in prompt
    return prompt


def start(client, prompt):
    receipt = client.commit(prompt)
    assert receipt.startswith("prepare-"), receipt
    return receipt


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
    client = lab.open(lab.empty, review=True, saved=proposal)
    prompt = ask(client, 2)
    decision = approval["entry"]["decision"]
    for marker in (
        "Sweep #92 v1 contract and guide · 13 required checks",
        "approved plan v2 and 1 correction", "4 selected excerpts", "300 s",
        decision["id"], decision["plan_sha256"], sha(canonical(approval)),
        decision["action"]["approve"]["assessment"]["sha256"],
    ):
        assert marker in prompt, marker
    exact = client.inspect("Response schema · SHA-256")
    assert "Duration::from_micros(50)" in exact and exact.handle != prompt.handle
    assert (len(lab.calls()), len(lab.checks())) == (planned, checks)

    # Disconnect the client while the author is still working.
    lab.mode("block-evaluator")
    start(client, exact)
    until(lambda: (lab.login / f"{planned + 1}.process").exists())
    client.close()
    assert preparations(lab, proposal)[0][0]
    (lab.login / "release").touch()
    record = finished(lab, proposal)
    request, answer = check_draft(lab, record, planned + 1, approval, exact)
    assert sha(generic(request)) == "4381f17b2d420e9f7fd98ca2fd324762f6be4b3829ccac357a1870896b432788"
    units = {item["name"]: item["unit"] for item in answer["inputs"]}
    guide = request["public_contract"]["guide"]
    assert "`user_us`, `system_us`, `wall_us` | µs" in guide
    for name in ("user_us", "system_us", "wall_us"):
        assert units[name] == "microseconds" and f'json:"{name}"' in answer["source"]
    assert "user_s" not in units and "system_s" not in units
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
    back = lab.open(lab.empty, review=True, saved=proposal)
    assert "An evaluator draft exists as text. Its behavior is unchecked." in back.transcript
    view = back.view("evaluator", f"Draft 1 · {UNCHECKED}")
    assert "Related views · checks, source, references and preparations" in view
    checks_view = back.view("checks", "17 synthetic cases match this plan")
    for marker in (
        "Draft 1 · Approved plan v2 · Behavior unchecked · Qualification on hold",
        "1 build and up to 17 trials · fresh processes · separate grant",
        "Duplicate scans", "matched sampling conditions", "Keep tuning on hold",
        "Included the Sweep #92 v1 contract and guide · 13 required checks",
        "No trusted private assignment for this submission",
        "No reviewed execution path for this saved draft",
        "1 possible authoring call under this approval · billed amount unknown", FREE_READ,
        "Independent checks and your requested evaluator review",
    ):
        assert marker in checks_view, marker
    for hidden in ("256", "did not bind", "package main", "tree-failed-then-ok",
                   "last_row_wins", "plan.comparisons", answer["checks"], answer["can_answer"]):
        assert hidden not in checks_view, hidden
    blocked = back.view("qualification", "No grant · 0 starts", error=True)
    assert "A local assignment is required" in blocked and "Preview ID" not in blocked
    for marker in (
        "nobody has checked these claims", "Whether user-space samples can tell polling from construction",
        "Repeatability, kernel attribution", "Independent checks and your requested evaluator review",
        "A separate grant, a budget and these permissions", "Obtain separate approval and a budget",
    ):
        assert marker in view, marker
    source = back.view("source", record["draft"]["source_sha256"])
    assert shown_source(source) == answer["source"]
    references = back.view("references", "Author points to source lines")
    assert "It does not show that the lines do so." in references
    history = back.view("preparations", record["draft"]["submission_sha256"])
    assert "Potentially billed 1" in history
    check_history(history, record)
    details = back.view("preparations", "Response schema · SHA-256", number=1)
    check_inspection(details, (lab.login / "6.stdin").read_bytes(), (lab.login / "6.schema-bytes").read_bytes())
    back.call("prepare", "already has an evaluator draft", error=True)
    assert back.pending is None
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
        record = evidence["preparation"]
        raw = (lab.login / "6.stdin").read_bytes()
        schema = (lab.login / "6.schema-bytes").read_bytes()
        before = generic(evidence["request"])
        save(args.output, lab, dict(evidence, request=raw, response_schema=schema,
                                    preparation=canonical(record), approval=canonical(evidence["approval"])))
        print(f"Author stdin {len(before)} B v1 → {len(raw)} B v2 · 13 checks · 17 cases")
        print("Binding", record["inputs"]["binding"])
        print("Stdin", sha(raw))
        print("Schema", sha(schema))
        print("Grant inputs", record["grant"]["inputs_sha256"])
        print("Submission", record["draft"]["submission_sha256"])
        print("Scripted Sweep #92. One evaluator draft. Nothing compiled or ran it.")
        print("Plan", record["basis"]["plan_sha256"])
        print("Decision", record["basis"]["decision"])
        print("Source", record["draft"]["source_sha256"])
        print(evidence["counts"])
    finally:
        lab.close()


if __name__ == "__main__":
    main()
