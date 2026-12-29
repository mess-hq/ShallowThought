"""Schedule only. The observer and both readers make decisions without a case name."""

import os
import tempfile
from pathlib import Path

from observer import CEILING, SEED, Observer, matches, read
from peers import A, B, H, line, require
from settlement import FILE, OWNER, TREE, barrier, status

CASES = ("clean", "survives", "stderr", "queued", "exact", "overflow")


def mark(trial, name):
    trial.record(*barrier(trial.rows(), name))


def leader_first(trial):
    trial.finish(A)
    other = "stderr" if trial.stream == "stdout" else "stdout"
    trial.read_output(other, b"")
    # Nothing queued is weaker than EOF. Check once with a nonblocking reader.
    try:
        unexpected = os.read(trial.readers[trial.stream].fileno(), 1)
    except BlockingIOError:
        trial.record("would-block", trial.stream)
    else:
        raise ValueError(f"unexpected {trial.stream} before helper permission: {unexpected!r}")
    trial.tell(H, "probe")
    trial.report_file("open", 24, 0)
    mark(trial, "leader-wait")


def helper(trial, clean, queued):
    trial.record("permit", H, "write")
    trial.tell(H, "write")
    trial.expect(H, "wrote", H, 1, 1)
    trial.record("wrote", H, FILE, 1, trial.stream, 1)
    trial.inspect("inspect", SEED + b"+", 0)
    trial.reader.close()
    trial.record("close", OWNER, FILE, "read")
    trial.tell(H, "close-writer")
    trial.expect(H, "writer-closed", H)
    trial.record("close", H, trial.stream)
    if not queued:
        trial.read_output(trial.stream, b"H", H)
        if not clean:
            trial.read_output(trial.stream, b"")

    trial.tell(H, "probe")
    trial.report_file("open", 25, 0)
    mark(trial, "helper-holds")
    trial.tell(H, "close-file")
    trial.expect(H, "file-closed", H)
    trial.record("close", H, FILE)
    trial.tell(H, "probe")
    trial.expect(H, "alive", H)
    trial.record("alive", H)
    mark(trial, "file-closed")
    trial.finish(H)


def execute(trial, name):
    trial.start()
    trial.read_output("stdout", b"L", A)
    trial.read_output("stderr", b"E", A)
    trial.unlink()
    mark(trial, "unlinked")

    if name != "clean":
        leader_first(trial)
    helper(trial, name == "clean", name == "queued")
    if name == "clean":
        trial.finish(A)
        trial.read_output("stdout", b"")
        trial.read_output("stderr", b"")
    mark(trial, "termination")

    require(trial.inventory(), "missing workspace proof")
    trial.record("owned", A, TREE, 0)
    trial.record("model", "mounts", A, TREE, 0)
    mark(trial, "inventory")
    trial.settle()
    trial.record("model", "cleanup", A, 2)
    trial.record("model", "usage", A, 9, 2**29, 6, "including-cleanup")
    mark(trial, "accounted")
    if name == "queued":
        trial.read_output(trial.stream, b"H", H)
        trial.read_output(trial.stream, b"")
        mark(trial, "drained")
    trial.settle()
    mark(trial, "decision")
    trial.probe("after")


def discard(trial):
    # Only the named fixture objects, after freeze. Never walk a replacement tree.
    if hasattr(trial, "workspace") and matches(trial.workspace, trial.work):
        scratch = trial.work / "scratch"
        if (hasattr(trial, "file") and not trial.unlinked
                and matches(trial.file, scratch) and scratch.lstat().st_nlink == 1):
            scratch.unlink()
        trial.work.rmdir()
    if hasattr(trial, "binding") and matches(trial.binding, trial.book):
        trial.book.unlink()
    trial.root.rmdir()


def _collect(trial, name):
    try:
        with trial:
            execute(trial, name)
            trial.handle.close()
            frozen = trial.synced
            report = status(trial.rows())
            for _ in range(2):
                reopened = read(trial.book)
                require(status(reopened) == report and b"".join(map(line, reopened)) == frozen,
                        "status changed on reopen")
            trial.finish(B)
        require(not trial.forced and set(trial.waits) == {A, H, B}, "incomplete teardown")
        exported = frozen + line(["status", report]) + line(
            ["disposal", B, "mB", [], trial.waits[B], trial.forced])
        require(len(exported) <= CEILING, "export full")
        return exported
    finally:
        discard(trial)


def run(name):
    require(name in CASES, "unknown fixture")
    stream = "stderr" if name == "stderr" else "stdout"
    cap = {"exact": 2, "overflow": 1}.get(name, 4096)
    trial = Observer(Path(tempfile.mkdtemp()), stream, cap)
    try:
        return _collect(trial, name)
    except BaseException as error:
        # Disposal can interrupt the return after deleting the only on-disk copy.
        error.frozen_journal = trial.synced
        if trial.synced:
            error.add_note(f"Interrupted observation: {status(trial.rows(), interrupted=True)}")
        error.add_note(f"Fixture waits {trial.waits}, forced {trial.forced}")
        raise
