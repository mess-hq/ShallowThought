"""A recording runtime and independent observations. No shell or process operations."""

import shutil

from journal import FIXTURE, create_file, digest, encode, private_dir, read_file, require, sync_dir


def sentinel(attempt):
    return f"private-{attempt}\n".encode()


def inventory(directory, modes):
    private_dir(directory)
    require(sorted(p.name for p in directory.iterdir()) == sorted(modes), "unexpected files")
    result = {}
    for name, mode in modes.items():
        data = read_file(directory / name, 4096, mode)
        result[name] = dict(bytes=len(data), sha256=digest(data), mode=oct(mode))
    return result


class Double:
    def __init__(self, book):
        self.book = book
        self._plan = None

    @property
    def plan(self):
        # Load the frozen plan lazily so a client can take its own lock first.
        # Python 3.11's cached_property holds a shared lock while waiting on
        # the journal, but a journal writer may also need this plan.
        if self._plan is None:
            self._plan = self.book.plan("A")
        return self._plan

    @property
    def row(self):
        return self.plan["configuration"]

    def identity(self, attempt):
        visible = "A1" if self.plan["case"] == "reused" and attempt == "B1" else attempt
        return dict(attempt=attempt, reservation=f"hold-{attempt}",
                    backend=FIXTURE["configurations"][self.row]["backend"],
                    object=f"object-{attempt}", workspace=f"tree-{attempt}",
                    session=f"session-{visible}", display=f"worker-{visible}",
                    pid={"A1": 41, "B1": 42, "A2": 43}[visible],
                    generation={"A1": 1, "B1": 2, "A2": 3}[attempt])

    def observe(self, attempt, event, **data):
        return self.book.record("observer", attempt, event, **data)

    def request(self, attempt, operation, target, *, refuse=False, **details):
        applied = not refuse and encode(target) == encode(self.identity(attempt))
        self.book.record("action", attempt, operation, target=target, applied=applied, **details)
        return applied

    def launch(self, attempt, target, budget, inputs, reply):
        if not self.request(attempt, "dispatch", target, budget=budget, refuse=reply == "refused"):
            self.observe(attempt, "preflight-refusal", identity=self.identity(attempt))
            return
        root = self.book.work / attempt
        root.mkdir(mode=0o700)
        for name in ("input", "scratch"):
            (root / name).mkdir(mode=0o700)
        for name, data in inputs.items():
            require(name in ("seed", "progress"), "outside input allowlist")
            create_file(root / "input" / name, data, 0o400)
        create_file(root / "scratch" / "sentinel", sentinel(attempt))
        staged = inventory(root / "input", {name: 0o400 for name in inputs})
        scratch = inventory(root / "scratch", {"sentinel": 0o600})
        self.observe(attempt, "staged", inputs=staged, scratch=scratch)
        self.observe(attempt, "reply", result=reply)
        if reply == "received":
            self.receipt(attempt)

    def receipt(self, attempt):
        self.observe(attempt, "live", identity=self.identity(attempt))

    def lookup(self):
        # A CLI label resolves again. A session label cannot restore a lost handle.
        method = "name" if self.row.startswith("msb-") else "session"
        observed = self.book.last("B1", "live", "observer")["identity"]
        self.observe("A1", "live", method=method, identity=observed)

    def running(self, attempt):
        receipt = self.book.last(attempt, "live", "observer")
        return (receipt is not None and receipt["identity"] == self.identity(attempt)
                and not any(e["source"] == "action" and e["event"] in ("stop", "remove")
                            and e["data"]["applied"] and e["data"]["target"] == self.identity(attempt)
                            for e in self.book.events())
                and self.book.last(attempt, "leader-exit", "observer") is None)

    def witness(self, phase):
        scratch = self.book.work / "B1" / "scratch"
        receipt = self.book.last("B1", "live", "observer")
        facts = dict(identity=receipt["identity"], running=self.running("B1"),
                     sentinel=inventory(scratch, {"sentinel": 0o600})["sentinel"])
        self.observe("B1", "witness-" + phase, **facts)
        return facts

    def enter(self, attempt):
        # A pressure change must see the workspace entirely before or after the write.
        with self.book.writing():
            require(self.running(attempt), "no live worker")
            step = {"A1": "step-1", "A2": "step-2", "B1": "B-done"}[attempt]
            self.observe(attempt, "entry", step=step)
            if attempt == "A1":
                draft = b"unapproved\n"
                create_file(self.book.work / attempt / "scratch" / "draft", draft)
                self.observe(attempt, "scratch-write", bytes=len(draft))

    def capture(self, attempt, at, *, corrupt=False, complete=True):
        # Derive the simulated stream from actual staged files. Entry is independent.
        inputs = self.book.work / attempt / "input"
        output = read_file(inputs / "seed", 2, 0o400)
        if attempt == "A2":
            output += read_file(inputs / "progress", 7, 0o400)
        output += {"A1": b"step-1\n", "B1": b"B-done\n", "A2": b"step-2\n"}[attempt]
        if corrupt:
            output = output[:-1] + b"!"
        self.observe(attempt, "capture", at=at, stdout=output.decode(), stderr="", complete=complete)

    def usage(self, attempt, cpu, *, final=False, at=None):
        self.observe(attempt, "usage", at=at, cpu_s=cpu, peak_bytes=2**28 if final else 2**29,
                     tasks=3 if final else 6, final=final, identity=self.identity(attempt))

    def deliver(self):
        self.request("A1", "send", self.identity("A1"), request="external-1")
        self.observe("A1", "delivery", request="external-1", reply="lost")

    def exit(self, attempt, code, at):
        self.observe(attempt, "leader-exit", at=at, identity=self.identity(attempt), code=code)

    def empty(self, attempt):
        self.observe(attempt, "group-empty", identity=self.identity(attempt), descendants=0, helpers=0)

    def storage(self, attempt, *, foreign=False):
        # Publishing a pre-removal count after deletion would charge absent files.
        with self.book.writing():
            identity = self.identity("B1" if foreign else attempt)
            self.observe(attempt, "reclaimable", identity=identity,
                         mounts=0, owned=self.owned_bytes(attempt))

    def owned_bytes(self, attempt):
        require(attempt in ("A1", "A2", "B1"), "unknown workspace")
        root = self.book.work / attempt
        private_dir(self.book.work)
        private_dir(root)
        require(sorted(p.name for p in root.iterdir()) == ["input", "scratch"], "unexpected tree")
        inputs = {"seed": 0o400}
        if attempt == "A2":
            inputs["progress"] = 0o400
        scratch = {"sentinel": 0o600}
        if self.book.last(attempt, "scratch-write", "observer"):
            scratch["draft"] = 0o600
        files = inventory(root / "input", inputs) | inventory(root / "scratch", scratch)
        require(files["sentinel"]["sha256"] == digest(sentinel(attempt)), "wrong private tree")
        return sum(info["bytes"] for info in files.values())

    def remove(self, attempt, target, *, lose_reply=False):
        size = self.owned_bytes(attempt)
        if not self.request(attempt, "remove", target):
            return
        root = self.book.work / attempt
        shutil.rmtree(root)
        sync_dir(self.book.work)
        require(not root.exists(), "removal incomplete")
        if not lose_reply:
            self.observe(attempt, "removed", identity=target, bytes=size)

    def disappear(self):
        # An injected independent disappearance, never a host cleanup decision.
        self.owned_bytes("A1")
        (self.book.work / "A1").rename(self.book.work / "missing")
        self.observe("A1", "vanished", workspace_absent=not (self.book.work / "A1").exists())
