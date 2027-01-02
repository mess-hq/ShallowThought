"""One continuous Sweep #92 rehearsal. Only the disposable test worker can simulate a host."""

import json
import shutil
import subprocess
from contextlib import closing, contextmanager

import assignment
import evaluator
import methodology
import review
from client import worker
from fixture import CONTEXT, QUESTION, Lab, sha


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
    function = "experiment::planning::review::evaluator::tests::qualification::released::supervision::questions::prepare"
    result = subprocess.run(
        [worker()[0], "--exact", function, "--nocapture"],
        env=dict(lab.env, THO_TEST_SWEEP=request, THO_TEST_SWEEP_STEP=name),
        cwd=lab.empty, capture_output=True, text=True, stdin=subprocess.DEVNULL, timeout=30,
    )
    assert result.returncode == 0 and "1 passed" in result.stdout, (result.stdout, result.stderr)


def experiment(lab, screen, preparation, committed=False):
    """Independent digest, parent and attempt accounting, even on an in-flight read."""
    with lab.connection() as db:
        [(identifier, saved, pinned, bundle)] = db.execute(
            "SELECT id,body,sha256,bundle FROM simulations WHERE preparation=? AND held=0", (preparation,)
        )
        [(human, reviewed), (body, pin)] = db.execute(
            "SELECT body,sha256 FROM experiment_events ORDER BY seq"
        )
    assert sha(body) == pin and sha(human) == reviewed
    qualification = json.loads(saved)
    assert sha(saved) == pinned
    assert len(qualification["intents"]) == 18 and all(i["receipt"] for i in qualification["intents"])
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
        return
    assert run["stop"] is None and run["settled_us"] < 90_000_000
    assert "confirmed" in run["disposal"]
    assert [a["id"] for a in attempts] == [terms["id"] + "-" + name
                                            for name in ("scan-1", "scan-2", "scan-3", "scan-4", "1", "2")]
    assert all(a["receipt"] and a["loss"] is None for a in attempts)
    return pin, identifier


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


def cold(lab, request, disclosure, pin):
    with copied_home(lab) as copy:
        before = copy.database.read_bytes()
        manifest = disclosure["manifest_sha256"]
        for _ in range(2):
            files = json.loads(copy.history(request, "attachments", "--sha256", manifest))
            assert files["attachments"] == disclosure["attachments"]
            text = copy.history(request, "evidence", "--sha256", pin)
            for marker in (pin, "SYNTHETIC", "Verified observations", "4/4", "3/3", "tuning_justified · blocked"):
                assert marker in text, (marker, text[:300])
        copy.history(request, "evidence", "--sha256", manifest, error=True)
        copy.history(request, "attachments", "--sha256", pin, error=True)
        assert copy.database.read_bytes() == before
        with copy.connection() as db:
            assert db.execute("UPDATE experiment_events SET body=? WHERE seq=2", (b"{}",)).rowcount == 1
        damaged = copy.database.read_bytes()
        copy.history(request, "evidence", "--sha256", pin, error=True)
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
