"""One continuous Sweep #92 rehearsal. Only the disposable test worker can simulate a host."""

import json
import shutil
import subprocess
from contextlib import closing, contextmanager
from pathlib import Path

import assignment
import evaluator
import methodology
import question_caller as caller
import review
from client import worker
from fixture import CONTEXT, QUESTION, Lab, sha


def example(reply, request, pin=None):
    """Every published excerpt must be a subset of the observed CLI JSON."""
    samples = Path(__file__).with_name("question_examples.json").read_text()
    expected = json.loads(samples.replace("$REQUEST_ID", request).replace("$EVIDENCE_SHA256", pin or ""))

    def compare(sample, actual):
        assert type(actual) is type(sample)
        if isinstance(sample, dict):
            for key, value in sample.items():
                compare(value, actual[key])
        else:
            assert sample == actual, (sample, actual)

    compare(expected[reply["kind"]], reply)


def sweep(lab):
    lab.mode("causal")
    evaluator.guard(lab)
    path = lab.project / "sweep.toml"
    sources = ("README.md", "issue.md", "src/coordinator.rs", "summary.tsv", "synthetic.md")
    path.write_text(
        f'version = 2\nkind = "question"\nquestion = "{QUESTION}"\n'
        f'context = "{CONTEXT} Only user-space sampling is available."\nreview_required = true\n'
        + "".join(f'\n[[attachments]]\npath = "{file}"\npurpose = "planning"\n' for file in sources)
    )
    return path


def revise(lab, proposal, record):
    lab.stop()
    shutil.rmtree(lab.project)
    first = lab.open(lab.empty, review=True, saved=proposal)
    assert "Methodology review blocks approval" in first.decision("approve", error=True)
    review.submit(first, review.preview(first, "change", methodology.CORRECTION))
    first.close()
    history = review.settled(lab, proposal, 6)
    assert len(history) == 6 and len(lab.calls()) == 5
    for index, call in [(0, 3), (2, 4), (4, 5)]:
        review.check_wire(lab, history[index], call, record)
    review.assessment(history, 0, record, "revision_needed")
    review.assessment(history, 4, history[2]["entry"]["intent"], "supported")


def assign(lab, client, proposal):
    lab.mode("ok")
    prep = evaluator.start(client, evaluator.ask(client, 2))
    record = evaluator.finished(lab, proposal)
    assert record["inputs"]["id"] == prep
    approval = review.events(lab, proposal)[-1]
    evaluator.check_draft(lab, record, 6, approval)
    client.reload()
    unassigned = read(lab, proposal)
    assert unassigned["reason_code"] == "assignment_required"
    assert unassigned["action"] == dict(kind="human_decision", actor="human", target="assignment")
    catalog = assignment.stage(lab)
    client.call("assign", assignment.ASSIGNED)
    assignment.verify(lab, catalog.read_bytes(), [record])
    catalog.unlink()
    client.close()
    lab.stop()
    evaluator.inert(lab)
    lab.config.unlink()
    shutil.rmtree(lab.bin)
    return prep


def step(lab, request, name):
    # Replaying both qualifications in a debug build can outlast the
    # simulated work. The fixture clock and the journal limits are fixed.
    function = "experiment::planning::review::evaluator::tests::qualification::released::supervision::questions::prepare"
    result = subprocess.run(
        [worker()[0], "--exact", function, "--nocapture"],
        env=dict(lab.env, THO_TEST_SWEEP=request, THO_TEST_SWEEP_STEP=name),
        cwd=lab.empty, capture_output=True, text=True, stdin=subprocess.DEVNULL, timeout=120,
    )
    assert result.returncode == 0 and "1 passed" in result.stdout, (result.stdout, result.stderr)


def experiment(lab, screen, preparation, committed=False):
    """Independent digest, parent and attempt accounting, even on an in-flight read."""
    with lab.connection() as db:
        [(identifier, saved, pinned, bundle)] = db.execute(
            "SELECT id,body,sha256,bundle FROM simulations WHERE preparation=? AND id=? AND held=0",
            (preparation, screen["qualification_id"]),
        )
        [(human, reviewed), (body, pin)] = db.execute(
            "SELECT body,sha256 FROM experiment_events WHERE id IN (?,?) ORDER BY seq",
            (identifier, screen["experiment_id"]),
        )
    assert sha(body) == pin and sha(human) == reviewed
    qualification = json.loads(saved)
    assert sha(saved) == pinned
    assert len(qualification["intents"]) == 18 and all(i["receipt"] for i in qualification["intents"])
    assert starts(qualification["intents"]) == 19
    assert sha(bundle) == qualification["end"]["published"]["bundle_sha256"]
    event = json.loads(body)
    assert event["previous"] == reviewed
    run = event["entry"]["experiment"]
    grant = run["grant"]
    terms = grant["terms"]
    assert sha(review.canonical(terms)) == grant["sha256"] == screen["terms_sha256"]
    assert terms["previous"] == terms["reviewed"] == reviewed
    assert terms["id"] == screen["experiment_id"]
    tested = terms["tested"]
    assert tested == json.loads(human)["entry"]["reviewed"]["tested"]
    assert tested["qualification"] == identifier and tested["qualification_sha256"] == pinned
    assert tested["preparation"] == preparation
    assert tested["basis"]["source"]["proposal"] == screen["request_id"]
    assert tested["basis"]["source"]["draft"] == screen["draft_id"]
    attempts = run["attempts"]
    if not committed:
        assert not attempts and run["settled_us"] is None
        return pin
    assert run["stop"] is None and run["settled_us"] < 90_000_000
    assert "confirmed" in run["disposal"]
    assert [a["id"] for a in attempts] == [terms["id"] + "-" + name
                                            for name in ("scan-1", "scan-2", "scan-3", "scan-4", "1", "2")]
    assert all(a["receipt"] and a["loss"] is None for a in attempts)
    assert starts(attempts[4:]) == 3
    observations = []
    for attempt in attempts[:4]:
        scan = attempt["receipt"]["outcome"]["scan"]
        assert scan["started"]
        observations.append(json.loads(bytes(scan["capture"]["stdout"]))["observation"])
    answers = attempts[-1]["progress"]["row"]["steps"][-1]["stdout"]
    checks = {item["name"]: item for item in json.loads(bytes(answers))["checks"]}
    return dict(pin=pin, qualification=identifier, experiment=terms["id"], grant=grant["sha256"],
                review=reviewed, observations=observations, checks=checks)


def starts(attempts):
    return sum(step.get("executed_sha256") is not None for attempt in attempts
               for step in attempt["progress"].get("row", attempt["progress"])["steps"])


@contextmanager
def copied_home(lab):
    """Only the journal goes to a second private home, with no project or configuration."""
    with closing(Lab(lab.binary)) as copy:
        shutil.rmtree(copy.project)
        shutil.rmtree(copy.bin)
        copy.config.unlink()
        with lab.connection() as source, copy.connection() as db:
            source.backup(db)
        copy.database.chmod(0o600)
        yield copy


def cold(lab, request, disclosure, first, last):
    pin = first["pin"]
    with copied_home(lab) as copy:
        before = copy.database.read_bytes()
        manifest = disclosure["manifest_sha256"]
        for _ in range(2):
            files = json.loads(copy.history(request, "attachments", "--sha256", manifest))
            assert files["attachments"] == disclosure["attachments"]
            text = copy.history(request, "evidence", "--sha256", pin)
            for marker in (pin, "SYNTHETIC", "Verified observations", "4/4", "3/3", "tuning_justified · blocked"):
                assert marker in text, (marker, text[:300])
        current = read(copy, request)
        example(current, request, last["pin"])
        assert current["evidence_sha256"] == last["pin"] and current["action"]["kind"] == "verify"
        assert current["providers"]["total"]["attempts"] == 6
        summaries = [verified(copy, request, receipt, receipt is first) for receipt in (last, first)]
        assert summaries[0]["tree_minus_gdu"]["unattributed_cpu"] == {"value": 2, "unit": "us"}
        assert summaries[1]["tree_minus_gdu"]["unattributed_cpu"] == {"value": -5, "unit": "us"}
        for wrong in (manifest, "0" * 64, first["review"], last["review"]):
            failed(copy, request, wrong, "pin_mismatch")
        failed(copy, "proposal-" + "0" * 32, pin, "verification_failed")
        copy.history(request, "evidence", "--sha256", manifest, error=True)
        copy.history(request, "attachments", "--sha256", pin, error=True)
        assert copy.database.read_bytes() == before
        with copy.connection() as db:
            assert db.execute("UPDATE experiment_events SET body=? WHERE seq=2", (b"{}",)).rowcount == 1
        damaged = copy.database.read_bytes()
        copy.history(request, "evidence", "--sha256", pin, error=True)
        for digest in (pin, last["pin"]):
            failed(copy, request, digest, "verification_failed")
        assert json.loads(copy.history(request, "attachments", "--sha256", manifest)) == files
        assert copy.database.read_bytes() == damaged

        # The manifest is also checked against every retained body, even
        # when the damaged proposal has a matching outer checksum.
        with copy.connection() as db:
            [(body,)] = db.execute("SELECT body FROM proposals WHERE id=?", (request,))
            record = json.loads(body)
            record["inputs"]["attachments"]["contents"][0] += "changed"
            changed = review.canonical(record)
            db.execute("UPDATE proposals SET body=?,sha256=? WHERE id=?", (changed, sha(changed), request))
        damaged = copy.database.read_bytes()
        copy.history(request, "attachments", "--sha256", manifest, error=True)
        assert copy.database.read_bytes() == damaged
        assert not copy.calls() and not (copy.home / "daemon.sock").exists()
    with copied_home(lab) as copy:
        # A matching outer digest cannot excuse a different observation.
        # Change a real scan while leaving the saved evaluator input intact.
        with copy.connection() as db:
            [(body,)] = db.execute("SELECT body FROM experiment_events WHERE id=?", (last["experiment"],))
            event = json.loads(body)
            assert review.canonical(event) == body
            scan = event["entry"]["experiment"]["attempts"][0]["receipt"]["outcome"]["scan"]
            data = json.loads(bytes(scan["capture"]["stdout"]))
            data["observation"]["user_us"] += 1
            scan["capture"]["stdout"] = list(review.canonical(data))
            changed = review.canonical(event)
            changed_pin = sha(changed)
            assert changed_pin != last["pin"]
            assert db.execute("UPDATE experiment_events SET body=?,sha256=? WHERE id=?",
                              (changed, changed_pin, last["experiment"])).rowcount == 1
            assert db.execute("UPDATE experiment_head SET sha256=? WHERE sha256=?",
                              (changed_pin, last["pin"])).rowcount == 1
        damaged = copy.database.read_bytes()
        for digest in (last["pin"], changed_pin, first["pin"]):
            failed(copy, request, digest, "verification_failed")
        error = read(copy, request)
        assert error["reason_code"] == "history_unverified" and error["action"]["kind"] == "inspect"
        assert "recommendation" not in error and "evidence_sha256" not in error
        assert copy.database.read_bytes() == damaged
        assert not copy.calls() and not (copy.home / "daemon.sock").exists()
    with copied_home(lab) as copy:
        with copy.connection() as db:
            assert db.execute("DELETE FROM experiment_events WHERE id=?", (last["experiment"],)).rowcount == 1
        missing = copy.database.read_bytes()
        failed(copy, request, last["pin"], "verification_failed")
        assert copy.database.read_bytes() == missing
        copy.database.unlink()
        failed(copy, request, pin, "evidence_not_found")
        assert not copy.database.exists() and not copy.calls() and not (copy.home / "daemon.sock").exists()
    return summaries


def read(lab, request, pin=None):
    response = caller.read(lab.binary, request, pin, cwd=lab.empty, env=lab.env)
    encoded = json.dumps(response)
    assert all(marker not in encoded for marker in (
        str(lab.base), "summary.tsv", "synthetic.md", "tree-failed-then-ok", "expected_sha256",
        "stderr", "stdout", "request_sha256", "private cleanup", "RAW_PROVIDER", "SECRET_PATH",
    ))
    return response


def verified(lab, request, receipt, historical):
    result = read(lab, request, receipt["pin"])
    if not historical:
        example(result, request, receipt["pin"])
    assert result["historical"] == historical and result["synthetic"]
    assert result["plan_revision"] == 2
    assert (result["execution"], result["verification"], result["outcome"], result["publication"]) == (
        "completed", "verified", "hold", "not_published")
    assert result["agent_interpretation"] is None and result["stop_reason"] == "tuning_blocked"
    assert result["experiment_id"] == receipt["experiment"]
    assert result["qualification_id"] == receipt["qualification"]
    assert result["grant_sha256"] == receipt["grant"]
    assert result["evaluator_review_sha256"] == receipt["review"]
    facts = result["evidence"]
    assert facts["observations"] == receipt["observations"]
    assert facts["thresholds"]["min_relevant_frames"] == 1
    assert facts["comparator"]["tool"] == "gdu" and facts["difference"] == "sweep_minus_gdu"
    assert facts["evaluator_judgments"].keys() == receipt["checks"].keys()
    for name, check in receipt["checks"].items():
        assert facts["evaluator_judgments"][name] == dict(
            state=check["state"], observations=sorted(check["observations"]),
            quantities={q["name"]: dict(unit=q["unit"], value=q["value"]) for q in check.get("quantities", [])},
        )
    charges = result["progress"]
    assert (charges["confirmed_scans"], charges["confirmed_tool_starts"], charges["receipts"]) == (4, 3, 6)
    assert charges["remaining_attempts"] == 0
    assert charges["elapsed_us"] + charges["remaining_us"] == charges["time_limit_us"] == 90_000_000
    summary = caller.explain(result)
    assert summary["recommendation"] == "keep_baseline" and summary["baseline"] == "sweep"
    assert summary["wide_frames"] == "fails" and summary["pairs"] == 1 and summary["limitations"]
    return summary


def failed(lab, request, pin, code):
    error = read(lab, request, pin)
    if code == "verification_failed":
        example(error, request)
    assert error["exit_code"] == 1 and error["reason_code"] == code, error
    assert error["verification"] == "failed" and "recommendation" not in error
    assert "recommendation" not in caller.explain(error)
