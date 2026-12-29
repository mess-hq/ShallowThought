"""One private reservation and a bounded set of direct children owned by its creator."""

import json
import os
import signal
import stat
import subprocess
import sys
import threading
import time
from contextlib import ExitStack, contextmanager
from pathlib import Path

import peers
from peers import A, B, H, STREAMS, line, read_byte, receive, require, send
from settlement import FILE, LIMITS, OWNER, TREE, assess, reservation

SEED = b"0123456789abcdefghijklmn"
CEILING = LIMITS["journal_bytes"]


def read(book):
    fd = os.open(book, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
    with os.fdopen(fd, "rb") as handle:
        require(stat.S_ISREG(os.fstat(fd).st_mode), "regular journal required")
        data = handle.read(CEILING + 1)
    rows = [json.loads(raw) for raw in data.splitlines()]
    require(len(data) <= CEILING and b"".join(map(line, rows)) == data, "invalid journal")
    return rows


def matches(info, path):
    try:
        return os.path.samestat(info, path.lstat())
    except FileNotFoundError:
        return False


def create_book(path):
    return open(path, "x+b", buffering=0,
                opener=lambda p, f: os.open(p, f | os.O_APPEND, 0o600))


@contextmanager
def defer_interrupt():
    # Keep the observer's record of an effect together with the effect itself.
    mask = signal.pthread_sigmask(signal.SIG_BLOCK, {signal.SIGINT})
    try:
        yield
    finally:
        signal.pthread_sigmask(signal.SIG_SETMASK, mask)


class Observer:
    def __init__(self, root, stream="stdout", cap=4096):
        self.until = time.monotonic() + 8
        self.end = self.until + 4
        self.root = root
        self.book = root / "journal"
        self.work = root / "work"
        self.plan = reservation(stream, cap)
        self.stream = stream
        self.handle = None
        self.unlinked = False
        self.synced = b""
        self.resources = ExitStack()
        self.children = {}
        self.waits = {}
        self.forced = []
        self.readers = {}
        self.counts = dict.fromkeys(STREAMS, 0)

    def __enter__(self):
        self.creator = os.getpid(), threading.current_thread()
        self.handle = create_book(self.book)
        try:
            self.binding = os.fstat(self.handle.fileno())
            self.record(*self.plan)
            self.sync_directory()
            self.record("intent", "launch", OWNER, A)
        except BaseException:
            self.handle.close()
            raise
        return self

    def sync_directory(self):
        directory = os.open(self.root, os.O_RDONLY | os.O_DIRECTORY)
        try:
            os.fsync(directory)
        finally:
            os.close(directory)

    def owns(self):
        if (not self.handle or self.handle.closed
                or (os.getpid(), threading.current_thread()) != self.creator):
            return False
        fd = self.handle.fileno()
        current = os.fstat(fd)
        return (current.st_nlink == 1 and os.path.samestat(current, self.binding)
                and matches(current, self.book) and os.pread(fd, CEILING + 1, 0) == self.synced)

    def record(self, *row):
        require(self.owns() and time.monotonic() < self.until, "lost or expired reservation")
        data = line(row)
        require(len(self.synced) + len(data) <= CEILING, "journal full")
        if row[:2] == ("model", "released"):
            return self._publish_release(self.synced + data)
        # An interrupted run retains only this prefix after disposing of the journal.
        with defer_interrupt():
            require(self.handle.write(data) == len(data), "short append")
            os.fsync(self.handle.fileno())
            self.synced += data

    def _publish_release(self, updated):
        # A plain append would let cold readers settle a visible but unsynced receipt.
        # Keep the request authoritative until the synced copy takes its place.
        require(len(self.synced) + len(updated) <= CEILING, "no room to publish receipt")
        pending = self.root / "pending"
        staged = create_book(pending)
        try:
            require(staged.write(updated) == len(updated), "short receipt")
            os.fsync(staged.fileno())
            with defer_interrupt():
                binding = os.fstat(staged.fileno())
                require(self.owns() and binding.st_nlink == 1 and matches(binding, pending)
                        and os.pread(staged.fileno(), CEILING + 1, 0) == updated
                        and time.monotonic() < self.until,
                        "lost publication authority")
                os.replace(pending, self.book)
                prior = self.handle
                self.handle, self.binding, self.synced = staged, binding, updated
                prior.close()
            # A later failure cannot retract a published, file-synced receipt.
            self.sync_directory()
        finally:
            if self.handle is not staged:
                with staged:
                    if matches(os.fstat(staged.fileno()), pending):
                        pending.unlink()

    def rows(self):
        return [json.loads(raw) for raw in self.synced.splitlines()]

    def spawn(self, role, *ends):
        require(role in (A, H, B) and role not in self.children, "unknown or duplicate child")
        require(self.owns() and time.monotonic() < self.until, "no launch authority")
        fds = tuple(end.fileno() for end in ends)
        args = [sys.executable, "-IBS", str(Path(peers.__file__).resolve()), role,
                str(self.until + 2), *map(str, fds)]
        with defer_interrupt():
            self.children[role] = subprocess.Popen(
                args, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                env={}, cwd=self.root, close_fds=True, pass_fds=fds, bufsize=0)
        os.set_blocking(self.children[role].stdin.fileno(), False)

    def tell(self, role, command):
        require(time.monotonic() < self.until, "command deadline")
        require((role == B and command == "dispose") or self.owns(), "lost binding")
        send(self.children[role].stdin.fileno(), command)

    def hear(self, role):
        return receive(self.children[role].stdout.fileno(), self.until)

    def expect(self, role, *parts):
        require(line(self.hear(role)) == line(parts), f"unexpected {role} response to {parts[0]}")

    def finish(self, role):
        if role != B:
            self.record("permit", role, "exit")
        self.tell(role, "dispose" if role == B else "exit")
        if role == B:
            self.expect(B, "disposed", B, self.marker, [])
        code = self.children[role].wait(timeout=max(0, self.until - time.monotonic()))
        self.waits[role] = code
        if role != B:
            self.record("wait", role, code)
        require(code == 0 and self.hear(role) is None, f"{role} exit {code} or extra response")

    def __exit__(self, *exc):
        # No wait obtained here is evidence for a workload decision.
        try:
            with self.resources:
                self.handle.close()
        finally:
            with ExitStack() as cleanup:
                for role, child in self.children.items():
                    cleanup.callback(self.reap, role, child)
                for child in self.children.values():
                    child.stdin.close()

    def reap(self, role, child):
        try:
            grace = min(self.end - 1, time.monotonic() + 0.5)
            try:
                self.waits[role] = child.wait(timeout=max(0, grace - time.monotonic()))
            except subprocess.TimeoutExpired:
                self.forced.append(role)
                child.kill()
                self.waits[role] = child.wait(timeout=max(0, self.end - time.monotonic()))
        finally:
            child.stdout.close()

    def descriptor(self, fd, mode):
        return self.resources.enter_context(os.fdopen(fd, mode, buffering=0))

    def prepare(self):
        self.work.mkdir(mode=0o700)
        self.directory = os.open(self.work, os.O_DIRECTORY | os.O_RDONLY | os.O_NOFOLLOW)
        self.resources.callback(os.close, self.directory)
        self.workspace = os.fstat(self.directory)
        flags = os.O_WRONLY | os.O_APPEND | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW
        writer = self.descriptor(os.open("scratch", flags, 0o600, dir_fd=self.directory), "wb")
        self.file = os.fstat(writer.fileno())
        require(stat.S_ISREG(self.file.st_mode) and self.file.st_nlink == 1, "invalid scratch")
        require(writer.write(SEED) == 24, "short seed")
        fd = os.open("scratch", os.O_RDONLY | os.O_NOFOLLOW, dir_fd=self.directory)
        self.reader = self.descriptor(fd, "rb")
        self.inspect("file", SEED, 1)
        return writer

    def inspect(self, event, expected, links):
        fd = self.reader.fileno()
        info = os.fstat(fd)
        require(os.path.samestat(info, self.file) and info.st_nlink == links
                and info.st_size == len(expected) and os.pread(fd, 26, 0) == expected,
                f"{event} mismatch, size {info.st_size}, links {info.st_nlink}")
        suffix = ["+"] if event == "inspect" else []
        self.record(event, FILE, info.st_size, info.st_nlink, *suffix)

    def unlink(self):
        # This private fixture is the only directory mutator. Check even a same-size rebind.
        self.record("fixture-intent", "unlink", FILE)
        named = os.stat("scratch", dir_fd=self.directory, follow_symlinks=False)
        require(matches(self.workspace, self.work) and os.path.samestat(named, self.file)
                and named.st_nlink == 1, "scratch rebound")
        os.unlink("scratch", dir_fd=self.directory)
        self.unlinked = True
        require(not os.listdir(self.directory), "path still visible")
        self.inspect("absent", SEED, 0)

    def report_file(self, event, size, links):
        tag, role, dev, ino, length, count = self.hear(H)
        require((tag, role, dev, ino) == (event, H, self.file.st_dev, self.file.st_ino)
                and (length, count) == (size, links),
                f"H1 descriptor mismatch, size {length}, links {count}")
        self.record(event, H, FILE, length, count)

    def start(self):
        require(self.owns() and time.monotonic() < self.until
                and self.synced == line(self.plan) + line(["intent", "launch", OWNER, A]),
                "missing launch intent")
        scratch = self.prepare()
        writers = {}
        for stream in STREAMS:
            r, w = os.pipe()
            self.readers[stream] = self.descriptor(r, "rb")
            writers[stream] = self.descriptor(w, "wb")
            os.set_blocking(r, False)
        self.spawn(A, *writers.values())
        self.record("spawn", A, *STREAMS)
        for stream, writer in writers.items():
            if stream != self.stream:
                writer.close()
        self.spawn(H, writers[self.stream], scratch)
        writers[self.stream].close()
        self.record("spawn", H, FILE, self.stream)
        scratch.close()
        self.record("close", OWNER, FILE, "write")
        self.spawn(B)
        self.record("spawn", B)
        self.expect(A, "entry", A, 1, 1)
        self.record("entry", A, 1, 1)
        self.report_file("entry", 24, 1)
        tag, role, self.marker, actions = self.hear(B)
        require((tag, role, actions) == ("entry", B, []) and len(self.marker) == 32, "B1 entry")
        self.record("entry", B, "mB", actions)
        self.probe("before")
        self.record("model", "running", A, 7, 2**29, 6)

    def probe(self, phase):
        self.tell(B, "probe")
        self.expect(B, "alive", B, self.marker, [])
        self.record("probe", phase, B, "mB", [])

    def read_output(self, stream, expected, writer=None):
        byte = read_byte(self.readers[stream].fileno(), self.until)
        require(byte == expected, f"{stream} at offset {self.counts[stream]} got {byte!r}")
        if not byte:
            self.record("eof", stream)
            return
        self.counts[stream] += len(byte)
        overflow = self.counts[stream] > self.plan[1]["limits"][stream + "_bytes"]
        self.record("byte", writer, stream, len(byte), "" if overflow else byte.decode("ascii"))
        if overflow:
            self.record("intent", "stop", OWNER, H)
            self.record("request", "stop", OWNER, H)
            self.tell(H, "stop")
            self.expect(H, "stopped", H)
            self.record("stopped", H)

    def inventory(self):
        return (matches(self.workspace, self.work) and not os.listdir(self.directory)
                and self.reader.closed)

    def settle(self):
        if not self.owns() or time.monotonic() >= self.until:
            return
        if not all(role in self.children and self.waits.get(role) == 0
                   and self.children[role].returncode == 0 for role in (A, H)):
            return
        operation = assess(self.rows())["next"]
        if operation not in ("remove", "release") or not self.inventory():
            return
        self.record("intent", operation, OWNER, A)
        self.record("request", operation, OWNER, A)
        if operation == "remove":
            self.record("model", "removed", A, TREE, 0)
        else:
            self.record("model", "released", A, "hold-A1", "Confirmed")
        return operation
