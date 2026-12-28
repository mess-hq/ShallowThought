"""Private host files. One deterministic writer, with serialized continuation requests."""

import fcntl
import hashlib
import json
import os
import stat
from contextlib import contextmanager
from pathlib import Path
from threading import local


def digest(data):
    return hashlib.sha256(data).hexdigest()


def encode(value):
    return json.dumps(value, sort_keys=True, allow_nan=False, separators=(",", ":")).encode()


def require(ok, message):
    if not ok:
        raise ValueError(message)


FIXTURE_BYTES = Path(__file__).with_name("fixture.json").read_bytes()
FIXTURE_SHA = digest(FIXTURE_BYTES)
require(FIXTURE_SHA == "2f40603d305ead57f8194ea5bcca92ba37b8d202679aca4d9bdbc224a05a47b9",
        "fixture changed")
FIXTURE = json.loads(FIXTURE_BYTES)
LIMIT = FIXTURE["limits"]
SOURCES = ("owner", "observer", "action")
ATTEMPTS = ("A1", "B1", "A2")


class Changed(Exception):
    """A decision lost its journal prefix before taking effect."""


class Full(Exception):
    """No room for a complete operation."""


def sync_dir(path):
    fd = os.open(path, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW)
    try:
        os.fsync(fd)
    finally:
        os.close(fd)


def create_file(path, data, mode=0o600):
    with path.open("xb") as handle:
        os.fchmod(handle.fileno(), mode)
        handle.write(data)
        handle.flush()
        os.fsync(handle.fileno())


def private_dir(path):
    require(path.lstat().st_mode == stat.S_IFDIR | 0o700, "private directory required")


def private_file(path, mode):
    info = path.lstat()
    require(info.st_mode == stat.S_IFREG | mode and info.st_nlink == 1, "unexpected file")
    return info


def read_file(path, limit, mode=0o600):
    private_file(path, mode)
    with path.open("rb") as handle:
        data = handle.read(limit + 1)
    require(len(data) <= limit, "oversized file")
    return data


def checkpoint_size(store):
    private_dir(store)
    total = 0
    for folder in store.iterdir():
        private_dir(folder)
        for path in folder.iterdir():
            total += len(read_file(path, LIMIT["checkpoint_bytes"] - total))
    return total


def observed_checkpoint_size(store):
    # An unreadable inventory is a gap in the ledger, never a zero-byte receipt.
    try:
        return checkpoint_size(store)
    except (OSError, ValueError):
        return None


def observed_workspace_size(work, agent):
    # Count lengths only. Even an interrupted launch can leave input and scratch
    # files before staging is confirmed. A size never supplies proof of ownership.
    try:
        private_dir(work)
        total = 0
        for tree in work.iterdir():
            if tree.name not in ATTEMPTS or tree.name[0] != agent:
                continue
            private_dir(tree)
            for folder in tree.iterdir():
                private_dir(folder)
                require(folder.name in ("input", "scratch"), "unexpected workspace")
                mode = 0o400 if folder.name == "input" else 0o600
                for path in folder.iterdir():
                    total += private_file(path, mode).st_size
        return total
    except (OSError, ValueError):
        return None


def frozen(agent, row):
    return dict(fixture=FIXTURE_SHA, configuration=row, plan=FIXTURE["plan"], run=FIXTURE["run"],
                role=FIXTURE["role"], agent=agent, assignment=f"task-{agent}",
                baseline=digest(FIXTURE["seeds"][agent].encode()), policy=FIXTURE["policy"],
                approval=FIXTURE["approval"], deadline=LIMIT["wall_s"])


class Journal:
    def __init__(self, root):
        self._writer = local()
        self.root = root
        self.host = root / "host"
        self.work = root / "work"
        self.store = self.host / "checkpoints"

    @classmethod
    def create(cls, root, row, case):
        private_dir(root)
        require(not any(root.iterdir()) and row in FIXTURE["configurations"], "fresh root required")
        book = cls(root)
        for directory in (book.host, book.work, book.store):
            directory.mkdir(mode=0o700)
        create_file(book.host / "sequence.lock", b"")
        for agent in "AB":
            for source in SOURCES:
                create_file(book.path(agent, source), b"")
        sync_dir(book.host)
        sync_dir(root)
        for agent in "AB":
            book.record("owner", agent + "1", "freeze", case=case, **frozen(agent, row))
        return book

    def path(self, agent, source):
        require(agent in ("A", "B") and source in SOURCES, "unknown log")
        return self.host / f"{agent}.{source}"

    @contextmanager
    def exclusive(self, agent="A"):
        # A single surviving host serializes competing clients, even across reopens.
        with self.path(agent, "owner").open("rb") as handle:
            fcntl.flock(handle, fcntl.LOCK_EX)
            yield

    @contextmanager
    def sequence(self, mode):
        # A and B can each have an owner. Number allocation and publication
        # span all six logs. Readers must also see one coherent prefix.
        # Nested reads and records by a guarded action share its exclusive lock.
        if getattr(self._writer, "active", False):
            yield
            return
        private_dir(self.root)
        private_dir(self.host)
        with (self.host / "sequence.lock").open("rb") as handle:
            fcntl.flock(handle, mode)
            yield

    @contextmanager
    def writing(self):
        """Serialize a fresh observation or decision with all of its file effects."""
        with self.sequence(fcntl.LOCK_EX):
            previous = getattr(self._writer, "active", False)
            self._writer.active = True
            try:
                yield
            finally:
                self._writer.active = previous

    @contextmanager
    def guard(self, rows, agent=None):
        """Validate the read prefix and hold the sequence through the simulated effect."""
        with self.writing():
            current = self._read()
            # Only independent writes at the same virtual time can commute.
            if (current[:len(rows)] != rows or current[-1]["t"] != rows[-1]["t"]
                    or any(not agent or e["attempt"][0] == agent for e in current[len(rows):])):
                raise Changed
            yield

    def events(self):
        with self.sequence(fcntl.LOCK_SH):
            return self._read()

    def _read(self):
        rows = []
        for agent in "AB":
            total = 0
            for source in SOURCES:
                data = read_file(self.path(agent, source), LIMIT["journal_bytes"] - total)
                total += len(data)
                for line in data.splitlines(keepends=True):
                    event = json.loads(line)
                    require(encode(event) + b"\n" == line and event["source"] == source
                            and event["attempt"] in ATTEMPTS and event["attempt"][0] == agent,
                            "damaged journal")
                    rows.append(event)
        rows.sort(key=lambda e: e["n"])
        previous = 0
        for n, event in enumerate(rows):
            require(type(event["n"]) is int and type(event["t"]) is int
                    and event["n"] == n and previous <= event["t"], "broken event order")
            previous = event["t"]
        return rows

    def plan(self, agent):
        return next(row["data"] for row in self.events() if row["source"] == "owner"
                    and row["attempt"] == agent + "1" and row["event"] == "freeze")

    def last(self, attempt, kind, source="owner"):
        return next((e["data"] for e in reversed(self.events()) if e["attempt"] == attempt
                     and e["event"] == kind and e["source"] == source), None)

    def has(self, attempt, event, source="owner"):
        # An empty payload is still an event, including cancellation or stop intent.
        return self.last(attempt, event, source) is not None

    def size(self, agent):
        return sum(self.path(agent, s).stat().st_size for s in SOURCES)

    def record(self, source, attempt, event, *, at=None, prior=None, **data):
        lock = self.sequence(fcntl.LOCK_EX) if prior is None else self.guard(prior, attempt[0])
        with lock:
            return self._append(source, attempt, event, at, data)

    def _append(self, source, attempt, event, at, data):
        require(attempt in ATTEMPTS, "unexpected attempt")
        rows = self._read()
        now = rows[-1]["t"] if rows else 0
        if at is not None:
            require(type(at) is int and at >= now, "clock moved backwards")
            now = at
        if source == "observer" and event == "disk-pressure":
            # Staging, publication and removal hold this same sequence lock.
            data["workspace_bytes"] = observed_workspace_size(self.work, attempt[0])
            if attempt[0] == "A":
                data["checkpoint_bytes"] = observed_checkpoint_size(self.store)
        line = encode(dict(n=len(rows), t=now, source=source, attempt=attempt,
                           event=event, data=data)) + b"\n"
        if self.size(attempt[0]) + len(line) > LIMIT["journal_bytes"]:
            raise Full("journal")
        path = self.path(attempt[0], source)
        with path.open("ab", buffering=0) as handle:
            end = handle.tell()
            try:
                if handle.write(line) != len(line):
                    raise OSError("short journal write")
                os.fsync(handle.fileno())
            except OSError:
                # No acknowledgement on error. If rollback fails, abort the study.
                handle.truncate(end)
                os.fsync(handle.fileno())
                raise
        return data
