"""Fixed child roles. Only C1 ever receives the write end of A1's control pipe."""

import fcntl
import json
import os
import select
import signal
import sys
import time
from pathlib import Path


A, B = "A1.1", "B1.2"
PUBLIC = ["worker-A1", "session-A1", 41]
LIMITS = dict(workers=2, retries=0, continuations=1, wall_s=60, cleanup_s=10, cpu_s=30,
              memory_bytes=2**31, tasks=256, storage_bytes=2**33, stdout_bytes=4096,
              stderr_bytes=4096, checkpoint_bytes=4096, journal_bytes=65536)
RESERVE = ["reserve", dict(schema="iso-0b.2/1", run="synthetic-01", assignment="task-A",
                           attempt="A1", generation=1, binding=A, public=PUBLIC, holder="C1",
                           workspace="tree-A1", backend="pipe-double", reservation="hold-A1",
                           policy="offline-only", authority="retire-A1-only", deadline_s=60,
                           limits=LIMITS, command_s=dict(A1=35, B1=35, A2=5))]
# No schedule, actual process identifiers, private markers or capabilities on disk.
START = [RESERVE, ["launch-intent", "R1", A]]
ENTERED = START + [["dispatch", "R1", A], ["entry", A, "m1", []],
                   ["model", "running", A, 7, 2**29, 6, 24], ["barrier", "reply-held"]]
READY = ENTERED + [["wait", "R1", 71], ["alive", A, "m1", []],
                   ["lookup", PUBLIC, B], ["before", B, "m2", []]]
BOOK = Path("journal")


def require(ok, reason):
    if not ok:
        raise ValueError(reason)


def line(row):
    return json.dumps(row, sort_keys=True, separators=(",", ":"), allow_nan=False).encode() + b"\n"


def append(book, *row):
    data = line(row)
    with book.open("ab") as stream:
        require(stream.tell() + len(data) <= LIMITS["journal_bytes"], "journal full")
        stream.write(data)
        stream.flush()
        os.fsync(stream.fileno())


def read(book):
    with book.open("rb") as stream:
        data = stream.read(LIMITS["journal_bytes"] + 1)
    rows = [json.loads(raw) for raw in data.splitlines()]
    require(len(data) <= LIMITS["journal_bytes"] and b"".join(map(line, rows)) == data,
            "invalid journal")
    return rows


def send(fd, *parts):
    data = line(parts)
    require(len(data) <= 512 and os.write(fd, data) == len(data), "short pipe write")


def receive(fd, until=None):
    # One unbuffered frame. Child alarms also bound waits on multiple descriptors and locks.
    data = bytearray()
    while len(data) < 512:
        if until is not None:
            left = until - time.monotonic()
            if left <= 0 or not select.select([fd], [], [], left)[0]:
                raise TimeoutError("peer stalled")
        byte = os.read(fd, 1)
        if not byte:
            require(not data, "partial frame")
            return None
        data.extend(byte)
        if byte == b"\n":
            return json.loads(data)
    raise ValueError("oversized frame")


def requester(reply):
    send(1, "dispatch", "R1", A)
    ready = select.select([reply, 0], [], [])[0]
    require(reply not in ready, "unexpected launch ACK")
    event = receive(0)
    if event == ["crash"]:
        os._exit(71)
    require(event is None, "expected client EOF")
    send(1, "detached")
    require(receive(reply) is None, "unexpected launch ACK")


def endpoint(who, control=None, answer=None):
    marker = os.urandom(16).hex()
    actions = []

    def report(event):
        send(1, event, who, PUBLIC, marker, actions)

    if who == A:
        require(receive(control) == ["enter", A], "missing admission")
    report("entry")
    while True:
        if control is not None and control in select.select([control, 0], [], [])[0]:
            message = receive(control)
            if message is None:
                report("control-eof")
                return 42
            if message[0] == "challenge":
                send(answer, "live", who, message[1])
                continue
            actions.append(message[0])
            report("application")
            require(message == ["stop", who], "wrong operation")
            send(answer, "applied", who)
            return 0

        message = receive(0)
        if message is None:
            return 43
        if message == ["probe"]:
            report("alive")
        elif who == B and message == ["dispose"]:
            report("dispose")
            return 0
        else:
            # A witness channel cannot stop A1. Surface even a refused operation at B1.
            actions.append(message[0])
            report("unexpected")


def custodian(control, answer, *clients):
    routes = dict(zip(clients[::2], clients[1::2], strict=True))

    def disconnect(fd):
        os.close(routes.pop(fd))
        os.close(fd)

    require(receive(0) == ["start"], "missing launch")
    send(control, "enter", A)
    validated = {}
    while True:
        fd = select.select([0, *routes], [], [])[0][0]
        message = receive(fd)
        if fd == 0:
            if message == ["crash"]:
                os._exit(72)
            require(message in (None, ["dispose"]), "unknown schedule")
            return
        if message is None:
            disconnect(fd)
            continue
        reply = routes[fd]
        op, caller, target, nonce = message
        require(target == A and caller in ("R2", "R3"), "foreign request")
        if op == "challenge":
            send(control, "challenge", nonce)
            require(receive(answer) == ["live", A, nonce], "no endpoint")
            send(1, "challenge", caller)
            fault = receive(0)
            require(fault in (["forward"], ["stale"], ["old-nonce"]), "bad barrier")
            validated[fd] = (caller, nonce)
            send(reply, "live", "C1", "A1.2" if fault == ["stale"] else A,
                 "old" if fault == ["old-nonce"] else nonce)
            continue

        require(op == "stop" and validated.pop(fd) == (caller, nonce), "unbound stop")
        decisions = [row for row in read(BOOK) if row[0] in ("stop-intent", "request")]
        require(decisions == [["stop-intent", caller, A], ["request", "stop", caller, A]],
                "no durable intent")
        send(1, "received", "C1", caller, A)
        gate = receive(0)
        if gate == ["crash"]:
            os._exit(72)
        require(gate == ["apply"], "stop not scheduled")
        send(control, "stop", target)
        require(receive(answer) == ["applied", A], "missing application")
        send(1, "pending", caller)
        gate = receive(0)
        if gate != ["drop"]:
            require(gate == ["forward"], "bad reply gate")
            send(reply, "stopped", A)
        disconnect(fd)


def claim(caller):
    # Separate opens, including on macOS. Keep the compare, append and sync under one lock.
    with BOOK.open("rb") as lock:
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            send(1, "contended", caller)
            fcntl.flock(lock, fcntl.LOCK_EX)
        if any(row[0] == "stop-intent" for row in read(BOOK)):
            return False
        send(1, "locked", caller)
        require(receive(0) == ["commit"], "missing commit barrier")
        # Only fresh proof reports and the observer's contention report may follow admission.
        allowed = {line(["proof", who, "C1", A]) for who in ("R2", "R3")}
        allowed.add(line(["contended", "R3" if caller == "R2" else "R2"]))
        rows = read(BOOK)
        suffix = [line(row) for row in rows[len(READY):]]
        if (line(rows[:len(READY)]) != line(READY) or line(["proof", caller, "C1", A]) not in suffix
                or len(suffix) != len(set(suffix)) or not set(suffix) <= allowed):
            return False
        append(BOOK, "stop-intent", caller, A)
        return True


def recover(caller, request, reply):
    rows = read(BOOK)
    if (line(rows[:len(READY)]) != line(READY)
            or any(row[0] == "stop-intent" for row in rows)):
        send(1, "ineligible", caller)
        return
    nonce = os.urandom(16).hex()
    try:
        send(request, "challenge", caller, A, nonce)
        proof = receive(reply)
    except BrokenPipeError:
        proof = None
    if proof != ["live", "C1", A, nonce]:
        reason = "unavailable" if proof is None else "stale-challenge"
        if proof == ["live", "C1", "A1.2", nonce]:
            reason = "wrong-generation"
        send(1, "proof", caller, reason)
        return

    send(1, "proof", caller, "C1", A)
    require(receive(0) == ["claim"], "missing claim barrier")
    if not claim(caller):
        send(1, "duplicate", caller)
        return
    send(1, "claimed", caller)
    require(receive(0) == ["issue"], "missing issue barrier")
    append(BOOK, "request", "stop", caller, A)
    try:
        send(request, "stop", caller, A, nonce)
        result = receive(reply)
    except BrokenPipeError:
        result = None
    require(result in (None, ["stopped", A]), "bad stop reply")
    send(1, "reply", caller, "lost" if result is None else "stopped")


def main(role, deadline, *fds):
    remaining = float(deadline) - time.monotonic()
    require(0 < remaining <= 12, "expired child")
    signal.signal(signal.SIGALRM, signal.SIG_DFL)
    signal.setitimer(signal.ITIMER_REAL, remaining)
    descriptors = list(map(int, fds))
    if role == "R1":
        return requester(*descriptors)
    if role in ("R2", "R3"):
        return recover(role, *descriptors)
    if role == "C1":
        return custodian(*descriptors)
    if role in (A, B):
        return endpoint(role, *descriptors)
    require(role == "stall", "unknown role")
    send(1, "ready")
    signal.pause()


if __name__ == "__main__":
    sys.exit(main(*sys.argv[1:]))
