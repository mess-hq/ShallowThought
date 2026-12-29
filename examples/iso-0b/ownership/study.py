"""The test parent owns the pipes, direct waits, durable ordering and fault barriers."""

import os
import subprocess
import sys
import tempfile
import time
from pathlib import Path

import peers
from peers import A, B, PUBLIC, RESERVE, append, line, read, receive, require, send
from settlement import RECEIPTS, REFUSED, proposal, status


class Trial:
    def __init__(self, root):
        self.root = root
        self.book = root / "journal"
        self.reservation = None
        self.children = {}
        self.pipes = []
        self.markers = {}
        self.waits = {}
        self.forced = []
        self.until = time.monotonic() + 8  # Four additional seconds reserved for cleanup.

    def __enter__(self):
        # Only the exclusive creator keeps this handle, until freeze or interruption.
        self.reservation = open(self.book, "xb", opener=private, buffering=0)
        try:
            data = line(RESERVE)
            require(self.reservation.write(data) == len(data), "short reservation")
            os.fsync(self.reservation.fileno())
            directory = os.open(self.root, os.O_RDONLY | os.O_DIRECTORY)
            try:
                os.fsync(directory)
            finally:
                os.close(directory)
        except BaseException:
            self.reservation.close()
            raise
        return self

    def pipe(self):
        r, w = os.pipe()
        pair = os.fdopen(r, "rb", 0), os.fdopen(w, "wb", 0)
        self.pipes.extend(pair)
        return pair

    def spawn(self, role, *ends):
        require(self.owns_journal(), "no live reservation")
        require(role not in self.children and time.monotonic() < self.until, "duplicate or late")
        fds = tuple(end.fileno() for end in ends)
        args = [sys.executable, "-IB", str(Path(peers.__file__).resolve()),
                role, str(self.until + 2), *map(str, fds)]
        proc = subprocess.Popen(args, cwd=self.root, env={}, pass_fds=fds, close_fds=True,
                                stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                stderr=subprocess.DEVNULL, bufsize=0)
        self.children[role] = proc
        for end in ends:
            end.close()
        os.set_blocking(proc.stdin.fileno(), False)

    def tell(self, role, *message):
        send(self.children[role].stdin.fileno(), *message)

    def hear(self, role):
        return receive(self.children[role].stdout.fileno(), self.until)

    def expect(self, role, *expected):
        actual = self.hear(role)
        require(line(actual) == line(expected), f"{role} expected {expected[0]}")
        return actual

    def owns_journal(self):
        owner = self.reservation
        return (owner is not None and not owner.closed
                and os.path.samestat(os.fstat(owner.fileno()), self.book.stat()))

    def record(self, *row):
        require(self.owns_journal(), "no live reservation")
        append(self.book, *row)

    def wait(self, role, code=0, *, fixture=False):
        proc = self.children[role]
        observed = proc.wait(timeout=max(0, self.until - time.monotonic()))
        self.waits[role] = observed
        require(observed == code and self.hear(role) is None, f"unexpected exit or action at {role}")
        if not fixture:
            self.record("wait", role, observed)

    def __exit__(self, *exc):
        # Unwind even a partially constructed graph. Signal only our own unreaped children.
        self.reservation.close()
        for stream in self.pipes:
            stream.close()
        for proc in self.children.values():
            proc.stdin.close()
        grace = min(self.until + 3, time.monotonic() + 0.5)
        for role, proc in self.children.items():
            try:
                proc.wait(timeout=max(0, grace - time.monotonic()))
            except subprocess.TimeoutExpired:
                self.forced.append(role)
                proc.kill()
        for role, proc in self.children.items():
            self.waits[role] = proc.wait(timeout=max(0, self.until + 4 - time.monotonic()))
            proc.stdout.close()

    def report(self, role, expected):
        event, who, public, marker, actions = self.hear(role)
        require(event == expected and who == role and public == PUBLIC, "wrong endpoint")
        if event == "entry":
            require(marker not in self.markers.values(), "reused private marker")
            self.markers[role] = marker
        require(marker == self.markers[role], "marker changed")
        return [who, "m1" if who == A else "m2", actions]

    def probe(self, role, phase):
        self.tell(role, "probe")
        observed = self.report(role, "alive")
        self.record(phase, *observed)
        require(not observed[-1], "unexpected action")

    def launch(self, count, detach=False):
        reply, self.reply = self.pipe()
        self.record("launch-intent", "R1", A)
        self.spawn("R1", reply)
        self.record(*self.expect("R1", "dispatch", "R1", A))

        control, writer = self.pipe()
        answer, ack = self.pipe()
        self.routes = {}
        service = []
        for caller in ("R2", "R3")[:count]:
            requests, outgoing = self.pipe()
            incoming, replies = self.pipe()
            self.routes[caller] = outgoing, incoming
            service.extend([requests, replies])
        self.spawn(A, control, ack)
        self.spawn("C1", writer, answer, *service)
        self.tell("C1", "start")
        self.record("entry", *self.report(A, "entry"))
        self.record("model", "running", A, 7, 2**29, 6, 24)
        self.record("barrier", "reply-held")

        if detach:
            self.children["R1"].stdin.close()
            self.record(*self.expect("R1", "detached"))
            self.probe(A, "alive")
            require(self.children["R1"].poll() is None, "detach lost the requester")
            return

        self.tell("R1", "crash")
        self.wait("R1", 71)
        try:
            send(self.reply.fileno(), "started")
        except BrokenPipeError:
            self.reply.close()
        else:
            raise ValueError("launch reply still had a reader")
        self.probe(A, "alive")

        catalog = {tuple(PUBLIC): A}
        self.spawn(B)
        decoy = self.report(B, "entry")
        catalog[tuple(PUBLIC)] = decoy[0]
        lookup = catalog[tuple(RESERVE[1]["public"])]
        self.record("lookup", PUBLIC, lookup)
        self.probe(lookup, "before")

    def lose_holder(self):
        self.tell("C1", "crash")
        self.wait("C1", 72)
        self.record("control-eof", *self.report(A, "control-eof"))
        self.wait(A, 42)

    def validate(self, caller, fault):
        self.spawn(caller, *self.routes[caller])
        if fault != "lost":
            self.expect("C1", "challenge", caller)
            self.tell("C1", fault if fault in ("stale", "old-nonce") else "forward")
        proof = self.hear(caller)
        require(proof[:2] == ["proof", caller], "missing channel decision")
        self.record(*proof)
        if proof[2:] != ["C1", A]:
            self.wait(caller)
            self.record("gap", proof[2], A)
            return False
        return True

    def compete(self, winner):
        self.tell(winner, "claim")
        self.expect(winner, "locked", winner)
        if len(self.routes) == 2:
            other = "R3" if winner == "R2" else "R2"
            self.tell(other, "claim")
            self.record(*self.expect(other, "contended", other))
        self.tell(winner, "commit")
        self.expect(winner, "claimed", winner)
        if len(self.routes) == 2:
            self.record(*self.expect(other, "duplicate", other))
            self.wait(other)

    def stop(self, winner, fault):
        self.tell(winner, "issue")
        self.record(*self.expect("C1", "received", "C1", winner, A))
        if fault == "cut":
            self.lose_holder()
        else:
            self.tell("C1", "apply")
            self.record("application", *self.report(A, "application"))
            self.wait(A)
            self.expect("C1", "pending", winner)
            self.tell("C1", "drop" if fault == "lost-reply" else "forward")

        reply = self.hear(winner)
        require(reply[:2] == ["reply", winner], "missing stop observation")
        self.record(*reply)
        self.wait(winner)
        self.record("model", "cleanup", A, 2)
        if reply[2] == "stopped":
            self.model_cleanup(fault)
        else:
            self.record("gap", "stop-reply", A)

    def settle(self):
        # A copied prefix may contain every receipt, but it cannot supply the original
        # observer's open reservation or a direct child wait.
        if not self.owns_journal():
            return
        rows = read(self.book)
        refusal = rows == REFUSED and not self.children
        if not refusal and self.waits.get(A) != 0:
            return
        if operation := proposal(rows):
            self.record("intent", operation, A)
            self.record("request", operation, "observer", A)
            if operation == "release":
                self.record("model", "released", A, "NotStarted" if refusal else "Confirmed")
            return operation

    def model_cleanup(self, missing):
        def observe(kind):
            if missing == kind:
                self.record("gap", kind, A)
            # An otherwise identical success after the gap is stale.
            self.record("model", kind, A, *RECEIPTS[kind])

        observe("helpers")
        if status(read(self.book))["group_empty"]:
            observe("usage")
            observe("mounts")
        if self.settle() == "remove":
            observe("removed")
        observe("streams")
        self.settle()

    def execute(self, fault):
        if fault in ("refused", "silent"):
            self.record("launch-intent", "R1", A)
            if fault == "refused":
                self.record("model", "refused", A)
                self.settle()
            else:
                self.record("gap", "dispatch", A)
            return

        self.launch(2 if fault in ("race-R2", "race-R3") else 1, fault == "detach")
        if fault == "detach":
            return
        if fault == "lost":
            self.lose_holder()
        if all(self.validate(caller, fault) for caller in self.routes):
            winner = "R3" if fault == "race-R3" else "R2"
            self.compete(winner)
            self.stop(winner, fault)
        elif A in self.waits:
            self.record("model", "cleanup", A, 2)
        self.probe(B, "after")

    def dispose(self):
        # This entire suffix is outside the decision and cannot serve as a runtime receipt.
        if B in self.children:
            self.tell(B, "dispose")
            require(self.report(B, "dispose") == [B, "m2", []], "decoy touched")
            self.wait(B, fixture=True)
        if "C1" in self.children and "C1" not in self.waits:
            self.tell("C1", "dispose")
            self.wait("C1", fixture=True)
            if A not in self.waits:
                require(self.report(A, "control-eof") == [A, "m1", []], "unexpected stop")
                self.wait(A, 42, fixture=True)
        if "R1" in self.children and "R1" not in self.waits:
            self.reply.close()
            self.wait("R1", fixture=True)


def private(path, flags):
    return os.open(path, flags, 0o600)


def run(fault):
    require(fault in ("held", "lost", "refused", "silent", "detach", "stale", "old-nonce",
                      "race-R2", "race-R3", "cut", "lost-reply", *RECEIPTS), "unknown fixture")
    with tempfile.TemporaryDirectory() as temp:
        with Trial(Path(temp)) as trial:
            trial.execute(fault)
            trial.reservation.close()
            frozen = trial.book.read_bytes()
            report = status(read(trial.book))
            for _ in range(2):
                require(status(read(trial.book)) == report and trial.book.read_bytes() == frozen,
                        "status changed on reopen")
            trial.dispose()
        require(not trial.forced and len(trial.waits) == len(trial.children), "unclean teardown")
        record = frozen + line(["status", report]) + line(
            ["fixture", len(trial.children), trial.waits, trial.forced])
        require(len(record) <= 65536, "oversized export")
    return record
