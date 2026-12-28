"""Current stop, cleanup and settlement evidence for one immutable attempt."""

from journal import FIXTURE, encode


class Receipts:
    def __init__(self, rows, attempt):
        self.owner = {}
        self.observer = {}
        self.execution = []
        self.charges = []
        self.valid_usage = True
        for row in rows:
            if row["attempt"] != attempt:
                continue
            key = row["event"]
            if row["source"] == "owner":
                self.owner[key] = row
            elif row["source"] == "observer":
                self.observer[key] = row
                if key == "usage":
                    self.add_usage(row["data"])
                if key in ("entry", "capture", "leader-exit"):
                    self.execution.append(row)
        self.intent = self.owner.get("intent", {}).get("data")
        self.attempt = attempt

    def add_usage(self, data):
        # A later good reading cannot repair an earlier gap or refund spent CPU.
        target = self.owner.get("intent", {}).get("data", {}).get("target")
        fields = ("cpu_s", "peak_bytes", "tasks")
        if (target and encode(data.get("identity")) == encode(target)
                and type(data.get("final")) is bool
                and all(type(data.get(k)) is int and data[k] >= 0 for k in fields)):
            self.charges.append(data)
        else:
            self.valid_usage = False

    def when(self, kind):
        return self.observer[kind]["n"] if kind in self.observer else -1

    def decision(self, kind):
        return self.owner[kind]["n"] if kind in self.owner else -1

    def seen(self, kind):
        return self.observer.get(kind, {}).get("data")

    def matches(self, kind, **fields):
        if not self.intent or self.when(kind) <= self.decision("intent"):
            return False
        data = self.seen(kind)
        fields["identity"] = self.intent["target"]
        return all(k in data and encode(data[k]) == encode(v) for k, v in fields.items())

    def bound(self):
        return (self.matches("live") and "method" not in self.seen("live")
                and "vanished" not in self.observer)

    def live(self):
        return (self.bound() and "stop-intent" not in self.owner
                and "leader-exit" not in self.observer and "terminal-delivery" not in self.observer)

    def terminated(self):
        # The same identity may be observed again. Older proofs cannot settle new activity.
        last_live = max(self.when("live"), self.decision("stop-intent"))
        return (self.bound() and self.matches("leader-exit")
                and self.matches("group-empty", descendants=0, helpers=0)
                and last_live < self.when("leader-exit") < self.when("group-empty"))

    def reclaimable(self):
        owned = (self.seen("reclaimable") or {}).get("owned")
        return (self.terminated() and self.matches("reclaimable", mounts=0)
                and type(owned) is int and owned >= 0
                and self.when("group-empty") < self.when("reclaimable"))

    def removed(self):
        return (self.reclaimable() and self.matches("removed", bytes=self.seen("reclaimable")["owned"])
                and self.when("reclaimable") < self.decision("remove-intent") < self.when("removed"))

    def final_usage(self):
        return (self.valid_usage and self.terminated() and "usage-lost" not in self.observer
                and self.matches("usage", final=True) and self.when("group-empty") < self.when("usage"))

    def confirmed(self):
        return (self.removed() and self.final_usage() and self.output_proven()
                and "send-intent" not in self.owner
                and max(self.when("removed"), self.when("usage")) < self.decision("release-intent")
                < self.decision("released") and self.owner["released"]["data"]["cleanup"] == "Confirmed")

    def output_proven(self):
        expected = FIXTURE["seeds"][self.attempt[0]]
        expected += "B-done\n" if self.attempt == "B1" else FIXTURE["progress"]
        if self.attempt == "A2":
            expected += "step-2\n"
        capture = dict(stdout=expected, stderr="", complete=True)
        return self.step_proven() and encode(self.seen("capture")) == encode(capture)

    def step_proven(self):
        # Exit may arrive before the last stream bytes. Neither can stand in for entry.
        step = {"A1": "step-1", "A2": "step-2", "B1": "B-done"}[self.attempt]
        kinds = [e["event"] for e in self.execution]
        return (self.bound() and kinds[:1] == ["entry"]
                and kinds.count("entry") == kinds.count("capture") == 1
                and (self.attempt == "A1" or kinds.count("leader-exit") == 1)
                and self.when("entry") > self.decision("intent")
                and self.seen("entry") == {"step": step}
                and self.execution[-1]["t"] <= self.intent["budget"]["command_end"])
