"""A real owner crash with a single outstanding, offline selection call."""

import fcntl
import json
import signal
import subprocess
from contextlib import contextmanager

from fixture import MODEL, QUESTION, sha, until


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
