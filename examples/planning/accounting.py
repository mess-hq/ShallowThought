"""Offline owner loss, process witnesses and independent ledger checks."""

import fcntl
import json
import re
import signal
import subprocess
from contextlib import closing, contextmanager

from client import account
from fixture import Lab, MODEL, QUESTION, sha, until


@contextmanager
def selecting(lab):
    # The double alone holds this descriptor for its entire lifetime. Its
    # last write, a PID and the owner's exit cannot establish that it stopped.
    lab.install("""import fcntl, os
life = os.open(os.path.join(os.environ['CODEX_HOME'], 'life'), os.O_CREAT | os.O_WRONLY, 0o600)
fcntl.flock(life, fcntl.LOCK_SH)""")
    for marker in ("release", f"ready-{MODEL}"):
        (lab.login / marker).unlink(missing_ok=True)
    lab.mode("block-select")
    owner = lab.serve(stderr=subprocess.DEVNULL)
    try:
        until(lambda: (lab.home / "daemon.identity").exists())
        client = lab.open()
        draft = client.create(QUESTION)
        request = client.grant(client.preview())
        lab.ready(MODEL)
        assert owner.poll() is None
        yield client, draft, request
    finally:
        owner.kill()
        assert owner.wait(timeout=10) == -signal.SIGKILL


def finish_orphan(lab):
    with (lab.login / "life").open("rb") as witness:
        def exited():
            try:
                fcntl.flock(witness, fcntl.LOCK_EX | fcntl.LOCK_NB)
            except BlockingIOError:
                return False
            return True

        assert not exited()
        (lab.login / "release").touch()
        until(exited)
    failure = lab.login / "double-error"
    assert "BrokenPipeError" in failure.read_text()
    failure.unlink()


def held_call(lab, draft):
    with lab.connection() as db:
        [(key, saved, digest)] = db.execute(
            "SELECT id,body,sha256 FROM proposals WHERE held=1 AND draft=?", (draft,)
        )
    assert sha(saved) == digest
    record = json.loads(saved)
    assert record["inputs"]["id"] == key and record["stop"] == "uncertain"
    assert len(record["attempts"]) == 1 and record["attempts"][0]["completion"] is None
    return record


def check_without_parent(lab, draft, proposal, expected):
    """Losing a plan cannot hide a separately checkable child or its receipt."""
    table, kind, recipients = {
        "round": ("rounds", "perspectives", ("codex-astra",)),
        "prepare": ("preparations", "evaluator", ("codex-sol", "claude-fable")),
    }[expected.split("-")[0]]

    def record(home, held):
        with home.connection() as db:
            [(slot, body, digest)] = db.execute(
                f"SELECT held,body,sha256 FROM {table} WHERE id=?", (expected,)
            )
        assert slot == held and sha(body) == digest
        return json.loads(body)

    for fault in ("parent", "missing", "journal", "both"):
        with closing(Lab(lab.binary)) as copy:
            with lab.connection() as source, copy.connection() as db:
                source.backup(db)
                parents = "proposals"
                if fault == "missing":
                    db.execute("DELETE FROM proposals WHERE id=?", (proposal,))
                elif fault == "journal":
                    db.execute("ALTER TABLE proposals RENAME TO lost_proposals")
                    parents = "lost_proposals"
                else:
                    db.execute("UPDATE proposals SET sha256='damaged' WHERE id=?", (proposal,))
                if fault == "both":
                    db.execute(f"UPDATE {table} SET sha256='damaged' WHERE id=?", (expected,))
                parent = db.execute(f"SELECT * FROM {parents}").fetchall()
            copy.database.chmod(0o600)
            assert copy.daemon("start").returncode == 0
            before = copy.database.read_bytes()
            summary = copy.history(draft)
            assert "Cannot verify planning history" in summary
            assert copy.database.read_bytes() == before
            args = copy.binary, copy.env, copy.empty
            if fault == "both":
                assert expected not in summary
                assert account(*args, expected).returncode == 1
                assert copy.database.read_bytes() == before
                assert not copy.calls()
                continue

            [request] = re.findall(rf"^Unsettled {kind} request (\S+)$", summary, re.M)
            assert request == expected and "Call accounting only" in summary
            assert all(name in summary for name in recipients)
            assert summary.count("owner lost or cleanup uncertain") == len(recipients)
            assert "Potentially billed 2" in summary and "No per-thread samples" not in summary
            assert copy.history(proposal, error=True)
            held = record(copy, 1)
            assert held["stop"] == "uncertain"
            assert account(*args, request).returncode == 0
            copy.stop()
            saved = copy.database.read_bytes()
            receipt = copy.history(draft)
            assert f"Accounted {kind} request {request}" in receipt and "Unsettled" not in receipt
            assert receipt.count("accounted for") == len(recipients)
            assert receipt.count("observed model and usage unknown") == len(recipients)
            assert copy.database.read_bytes() == saved
            assert record(copy, 0) == dict(held, stop="accounted")
            assert not copy.calls()
            with copy.connection() as db:
                assert db.execute(f"SELECT * FROM {parents}").fetchall() == parent
                if kind == "evaluator":
                    db.execute("UPDATE preparation_outcomes SET sha256='damaged' WHERE id=?", (request,))
                    assert request not in copy.history(draft)
