"""Verify local applicability with a release binary and the ordinary scripted Sweep draft."""

import argparse
import json
import platform
import re
import shutil
import subprocess
import sys
from pathlib import Path
from types import SimpleNamespace

from evaluator import FREE_READ, ask, exercise, finished, inert, start
from evaluator_evidence import CONTROLS, check_draft, check_history
from review import canonical, events
from terminal import Lab, Window, sha
from test_methodology import confirm

ASSIGNED = "Assigned     17 synthetic cases · reviewed catalog v1 · this submission"
REPLY = "Reply size   Allow 1,983 bytes of stdout per trial for compact JSON with a final newline."
UNASSIGNED = "No trusted private assignment for this submission"
HISTORICAL = "Historical   17 synthetic cases · reviewed catalog v1 · this submission"
TABLES = {"check_catalogs", "evaluator_assignments", "assignment_links"}


def stage(lab, version=1):
    subprocess.run([sys.executable, "-IB", CONTROLS / "catalog.py", lab.home, "--version", str(version)],
                   check=True, stdout=subprocess.PIPE)
    catalog = lab.home / f"checks-v{version}.json"
    assert catalog.stat().st_mode & 0o077 == 0
    return catalog


def activity(lab):
    """Count launches as well as deliveries and prompt-free login checks."""
    return lab.calls(), lab.checks(), lab.logins(), sorted(lab.login.glob("*.launch"))


def existing(lab):
    """No author, review, grant, owner or reservation changes on assignment."""
    with lab.connection() as db:
        tables = {name for name, in db.execute("SELECT name FROM sqlite_schema WHERE type='table'")}
        assert not ({"simulations", "reservations", "simulation_slot"} & tables)
        return {name: db.execute(f"SELECT * FROM {name} ORDER BY rowid").fetchall()
                for name in tables - TABLES}


def mapping(text):
    """Independently bind each raw input and the reader's normalized answer."""
    cases = json.loads(text)["cases"]
    starts = re.finditer(r'"input":\s*', text)
    result = {}
    for case, match in zip(cases, starts, strict=True):
        value, end = json.JSONDecoder().raw_decode(text, match.end())
        assert value == case["input"]
        expected = {}
        for answer in sorted(case["expected"], key=lambda item: item["name"]):
            quantities = {q["name"]: dict(value=q["value"], unit=q["unit"])
                          for q in sorted(answer.get("quantities", []), key=lambda q: q["name"])}
            expected[answer["name"]] = dict(state=answer["state"],
                                            observations=sorted(answer["observations"]),
                                            quantities=quantities)
        result[case["id"]] = [sha(text[match.end():end].encode()), sha(canonical(expected))]
    return dict(sorted(result.items()))


def verify(lab, catalog, records, version=1):
    """Check all decision bytes against the frozen records and separate files."""
    with lab.connection() as db:
        assert db.execute("SELECT * FROM check_catalogs").fetchall() == [(version, catalog)]
        decisions = db.execute("SELECT * FROM evaluator_assignments ORDER BY number").fetchall()
        links = db.execute("SELECT * FROM assignment_links ORDER BY number").fetchall()
    package = json.loads(catalog)
    assert package["version"] == version
    entry = package["entries"][0]
    domains = {1: ("sweep", "reversal"), 2: ("poll",)}[version]
    for name, data in zip(domains, package["entries"], strict=True):
        for key, path in (("plan", "plan.json"), ("declaration", "public/contract.json"),
                          ("guide", "public/contract.md"), ("cases", "withheld/cases.json")):
            assert data[key].encode() == (CONTROLS / name / path).read_bytes()
    plan = json.loads(entry["plan"])
    cases = mapping(entry["cases"])
    assert len(cases) == 17
    suite = ('{"plan":' + entry["plan"].strip() + ',"contract":' + entry["declaration"].strip()
             + ',"guide_sha256":"' + sha(entry["guide"].encode()) + '","cases":'
             + entry["cases"].strip() + '}').encode()
    checks = dict(catalog_version=version, catalog_sha256=sha(catalog), entry=1,
                  suite_sha256=sha(suite), rule="evaluator-controls-v3", cases=cases)
    identities = []
    for record, row, link in zip(records, decisions, links, strict=True):
        basis, inputs = record["basis"], record["inputs"]
        assert basis["plan_sha256"] != inputs["binding"]["plan_content_sha256"] == sha(canonical(plan))
        assert record["version"] == 2 and basis["evaluator_review_required"]
        target = dict(basis=basis, constraints=plan["constraints"], permissions=plan["permissions"],
                      preparation=inputs["id"], number=inputs["number"],
                      preparation_sha256=sha(canonical(record)), author_grant=record["grant"],
                      request_sha256=inputs["stdin_sha256"], schema_sha256=inputs["schema_sha256"],
                      interface=inputs["binding"], draft=record["draft"])
        body = canonical(dict(policy=1, target=target, checks=checks))
        identity = "assignment-" + sha(body)
        assert link == (basis["source"]["proposal"], inputs["number"], identity)
        assert row == (inputs["id"], *link, body)
        identities.append(identity)
    assert len(set(identities)) == len(records)
    return identities


def screen(text):
    return text.split("\n\nLocal ·", 1)[0].split("\n", 1)[1].strip()


def cold(lab, proposal, displayed, record, identity, emit, cases=17):
    """Two fresh processes with just the executable and a read-only private copy."""
    home, only = lab.base / "cold", lab.bin / "only"
    home.mkdir(mode=0o700)
    only.mkdir(mode=0o700)
    database = Path(shutil.copy2(lab.database, home))
    binary = Path(shutil.copy2(lab.binary, only / "tho"))
    assert sha(binary.read_bytes()) == sha(lab.binary.read_bytes())
    database.chmod(0o400)
    before = database.read_bytes()
    offline = SimpleNamespace(binary=binary, env={"PATH": str(only), "HOME": str(lab.empty),
                                                 "THO_HOME": str(home)})
    assert not lab.project.exists() and not lab.config.exists()
    assert not (lab.home / "checks-v1.json").exists()
    for number in (1, 2):
        back = Window(offline, lab.empty, ("--review", proposal))
        try:
            for command in ("evaluator checks", "evaluator 1 checks", "evaluator checks 1",
                            "assign checks"):
                assert screen(back.enter(command, f"Assigned     {cases} synthetic cases")) == displayed
            check_history(back.enter("evaluator 1 history", identity), record)
            back.enter("qualify", "Use a verb from the menu")
            blocked = back.enter("evaluator qualify", "No grant · 0 starts")
            assert "allow this one qualification" not in blocked and "Frozen terms" not in blocked
            if cases == 17:
                assert "No reviewed boundary report in this private home" in blocked
                if sys.platform != "linux" or platform.machine() != "aarch64":
                    assert "Unsupported target" in blocked
                assert "13 public checks · quantities_v1" in blocked
                assert "1,983 B required · 4,096 B available" in blocked
                assert "up to 19 workload starts" in blocked
                assert "0 model calls · 0 project operations · 0 retries" in blocked
                if number == 1:
                    emit("› evaluator qualify\n\n" + screen(blocked))
            else:
                assert "Only the reviewed Sweep #92 plan" in blocked
        finally:
            back.close()
        assert list(home.iterdir()) == [database] and database.read_bytes() == before
        emit(f"Cold read {number} · 1 assignment · {cases} cases · database unchanged · no new work")


def refusals(lab, window, catalog, original):
    """A co-located substitute checksum has no authority, even for a valid answer."""
    altered = json.loads(original)
    first = altered["entries"][0]
    first["cases"] = first["cases"].replace('"value": 260000', '"value": 260001', 1)
    assert canonical(altered) != original
    swapped = json.loads(original)
    a, b = swapped["entries"]
    a["cases"], b["cases"] = b["cases"], a["cases"]
    guide = json.loads(original)
    guide["entries"][1]["guide"] += "private-marker"
    before = lab.database.read_bytes()
    diagnostics = []
    checksum = catalog.with_suffix(".sha256")
    for data in (altered, swapped, guide):
        catalog.write_bytes(canonical(data))
        checksum.write_text(sha(canonical(data)))
        view = window.enter("assign checks", "Reviewed catalog v1 missing or unusable")
        assert "private-marker" not in view and str(lab.base) not in view
        assert UNASSIGNED in view and "Reply size" not in view and lab.database.read_bytes() == before
        diagnostics.append(view)
    checksum.unlink()
    catalog.write_bytes(original)
    return diagnostics


def demonstrate(lab, emit=lambda _: None):
    evidence = exercise(lab)
    first = evidence["preparation"]
    proposal = first["basis"]["source"]["proposal"]
    roster = json.loads((CONTROLS / "sweep/programs.json").read_bytes())["programs"]
    assert first["draft"]["source_sha256"] not in {program["sha256"] for program in roster}
    window = lab.open(lab.empty, ("--review", proposal))
    before = screen(window.enter("evaluator checks", UNASSIGNED))
    assert "Type assign checks" in before and FREE_READ in before
    assert "Reply size" not in before
    emit("› evaluator checks\n\n" + before)
    initial = lab.database.read_bytes()
    spent, tables = activity(lab), existing(lab)
    window.enter("assign checks", "Install the reviewed checks-v1.json")
    assert lab.database.read_bytes() == initial
    catalog = stage(lab)
    data = catalog.read_bytes()
    emit(f"One-time setup · {len(data):,} bytes · 2 reviewed suites")
    diagnostics = refusals(lab, window, catalog, data)
    after = screen(window.enter("assign checks", ASSIGNED))
    assert UNASSIGNED not in after and FREE_READ in after
    assert after.count("Reply size") == 1 and REPLY in after
    assert "Type evaluator qualify to check Linux ARM64 availability" in after and "1 possible authoring call" in after
    assert "your requested evaluator review" in after and "matched sampling conditions" in after
    emit("› assign checks\n\n" + after)
    assert existing(lab) == tables and activity(lab) == spent
    (one,) = verify(lab, data, [first])
    catalog.unlink()
    window.close()
    cold(lab, proposal, after, first, one, emit)
    assert activity(lab) == spent
    assert not (lab.home / "daemon.sock").exists()

    # Only the second author request needs the scripted provider again.
    lab.install()
    lab.profiles()
    lab.mode("ok")
    stale = lab.open(lab.empty, ("--review", proposal))
    stale.enter("evaluator checks", ASSIGNED)
    interactive = lab.open(lab.empty)
    interactive.enter(proposal, "Plan v2 · approved")
    confirm(interactive, "withdraw")
    withdrawn = interactive.enter("evaluator 1 checks", HISTORICAL)
    assert "its approval was withdrawn" in withdrawn and "Reply size" not in withdrawn
    interactive.enter("assign checks", "Assignment unavailable")
    confirm(interactive)
    assert activity(lab) == spent
    approval = events(lab, proposal)[-1]
    start(interactive, ask(interactive, 2))
    second = finished(lab, proposal, 2)
    check_draft(lab, second, 7, approval)
    assert len(lab.calls()) == 7 and lab.checks() == spent[1]
    assert first["basis"]["decision"] != second["basis"]["decision"]
    assert first["basis"]["plan_sha256"] == second["basis"]["plan_sha256"]
    assert first["draft"]["source_sha256"] == second["draft"]["source_sha256"]
    assert first["draft"]["submission_sha256"] != second["draft"]["submission_sha256"]
    assert first["inputs"]["stdin_sha256"] == second["inputs"]["stdin_sha256"]
    new = interactive.enter("evaluator checks", UNASSIGNED)
    assert "Draft 2" in new and ASSIGNED not in new and "Reply size" not in new
    spent, tables = activity(lab), existing(lab)
    catalog.write_bytes(data)
    stale.enter("assign checks", "assignment target changed")
    stale.close()
    assert verify(lab, data, [first]) == [one]
    assigned = screen(interactive.enter("assign checks", ASSIGNED))
    assert REPLY in assigned
    for command in ("evaluator checks", "evaluator 2 checks", "evaluator checks 2"):
        assert screen(interactive.enter(command, ASSIGNED)) == assigned
    assert existing(lab) == tables and activity(lab) == spent
    ids = verify(lab, data, [first, second])
    assert ids[0] == one
    checks = [before, after, withdrawn, new, *diagnostics]
    for n, record, identity in zip((1, 2), (first, second), ids, strict=True):
        standing = "Historical" if n == 1 else "Current"
        details = interactive.enter(f"evaluator {n} history", identity)
        assert f"policy v1 · {standing}" in details and record["basis"]["decision"] in details
        assert sha(data) in details and "Maintainer-reviewed catalog v1" in details
        check_history(details, record)
        view = interactive.enter(f"evaluator checks {n}", HISTORICAL if n == 1 else ASSIGNED)
        assert FREE_READ in view and ("a later decision replaced it" in view) == (n == 1)
        assert view.count("Reply size") == int(n == 2)
        checks.extend([view, details])
        emit(f"Draft {n} · {standing} · {identity[:23]}… · {record['basis']['decision'][:21]}…")
    assert activity(lab) == spent
    interactive.close()
    inert(lab)
    emit("Same plan, request and source · stale request refused · 2 distinct assignments")
    emit("Each assignment · 0 grants · 0 reservations · 0 builds · 0 trials · 0 model calls")
    return checks


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    demo = Lab(parser.parse_args().binary)
    try:
        demonstrate(demo, print)
    finally:
        demo.close()
