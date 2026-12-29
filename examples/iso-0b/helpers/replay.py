"""Read-only wire checker. No imports from the experiment or access to its workspace."""

import json
import stat
from pathlib import Path

A, H, B = "A1.1", "H1.1", "B1.2"


def encode(*parts):
    return json.dumps(parts, sort_keys=True, separators=(",", ":")).encode() + b"\n"


def contract(stream, cap):
    limits = dict(workers=2, retries=0, continuations=1, wall_s=60, cleanup_s=10,
                  cpu_s=30, memory_bytes=2147483648, tasks=256, storage_bytes=8589934592,
                  stdout_bytes=cap, stderr_bytes=4096, checkpoint_bytes=4096, journal_bytes=65536)
    return dict(schema="iso-0b.3/1", run="synthetic-01", assignment="task-A", attempt="A1",
                generation=1, leader=A, helper=H, sibling=B, observer="observer",
                helper_stream=stream, file="f1", workspace="tree-A1", backend="pipe-double",
                reservation="hold-A1", policy="offline-only", authority="retire-A1-only",
                deadline_s=60, limits=limits, command_s=dict(A1=35, B1=35, A2=5))


class Cut(Exception):
    """Only the absence of a whole next row can interrupt a valid prefix."""


class Replay:
    def __init__(self, data):
        if not data or len(data) > 65536:
            raise ValueError("missing or oversized evidence")
        self.lines = data.splitlines(keepends=True)
        self.i = 0
        for stream, cap in (("stdout", 4096), ("stderr", 4096), ("stdout", 2), ("stdout", 1)):
            if self.at("reserve", contract(stream, cap)):
                self.i += 1
                self.shared, self.cap = stream, cap
                break
        else:
            raise ValueError("unrecognized reservation")

        self.waits = {}
        self.probes = self.cpu = 0
        self.lost = []
        self.file = dict(visible=None, holders=[], live=0, peak=0, written=0,
                         physical_growth=None, reclaimed_blocks=None)
        self.streams = {s: dict(written=0, read=0, kept="", eof=False, total=None,
                                truncated=False, complete=False) for s in ("stdout", "stderr")}
        self.requests = dict(stop=0, remove=0, release=0, retry=0, continuation=0, A2=0, provider=0)
        self.intents = set()
        self.owned = self.clear = self.removed = self.usage = self.released = False

    def at(self, *parts):
        return self.i < len(self.lines) and self.lines[self.i] == encode(*parts)

    def take(self, *parts):
        if self.i == len(self.lines):
            raise Cut
        if not self.at(*parts):
            raise ValueError(f"line {self.i + 1} expected {parts[0]}")
        self.i += 1

    def omitted(self, fact):
        # A copied omission has an explicit loss witness. Silence inside a record is invalid.
        if not self.lost and self.at("lost", fact, A):
            self.take("lost", fact, A)
            self.lost.append(fact)
            return True
        return False

    def observe(self, fact, *parts):
        if self.omitted(fact):
            return False
        self.take(*parts)
        return True

    def decision(self):
        for role, code in self.waits.items():
            if code:
                return "reconcile", "exit-" + role
        for role in (A, H):
            if role not in self.waits:
                return self.blocked("wait-" + role)
        if not self.owned:
            return self.blocked("ownership")
        if not self.clear:
            return self.blocked("mounts")
        if "remove" not in self.intents:
            return "remove", None
        if not self.removed:
            return self.blocked("removed")
        for name, counts in self.streams.items():
            if counts["truncated"]:
                return self.blocked(name + "-truncated")
            if not counts["complete"]:
                return self.blocked(name + "-eof")
        if not self.usage:
            return self.blocked("usage")
        if "release" not in self.intents:
            return "release", None
        if not self.released:
            return self.blocked("released")
        return "done", None

    def blocked(self, fact):
        return ("reconcile" if fact in self.lost else "observe"), fact

    def snapshot(self):
        step, gap = self.decision()
        return dict(next=step, blocked_by=gap, lost=self.lost, waits=self.waits, storage=self.file,
                    state="Confirmed" if self.released else "Unknown", modeled_cpu_s=self.cpu,
                    outstanding=[] if self.released else ["hold-A1"],
                    streams=self.streams, requests=self.requests, releases=int(self.released))

    def barrier(self, name):
        self.take("barrier", name, self.snapshot())

    def status(self, complete):
        view = self.snapshot()
        if not complete:
            view.update(next="reconcile", lost=self.lost + ["observer"])
        view.update(observation_complete=complete, sibling_probes=self.probes,
                    sibling_actions=0 if self.probes == 2 else None, deadline_s=60,
                    group_empty=len(self.waits) == 2, native_usage=None,
                    removed=self.removed, final_usage=self.usage)
        return view

    def request(self, operation, target=A):
        self.take("intent", operation, "observer", target)
        self.intents.add(operation)
        self.take("request", operation, "observer", target)
        self.requests[operation] += 1

    def capture(self, writer, name, byte):
        stream = self.streams[name]
        discard = stream["read"] >= (self.cap if name == "stdout" else 4096)
        self.take("byte", writer, name, 1, "" if discard else byte)
        stream["read"] += 1
        if discard:
            stream["truncated"] = True
            self.lost.append(name + "-truncated")
            self.request("stop", H)
            self.take("stopped", H)
        else:
            stream["kept"] += byte

    def eof(self, name):
        stream = self.streams[name]
        if stream["read"] != stream["written"]:
            raise ValueError("pending output")
        if self.observe(name + "-eof", "eof", name):
            stream.update(eof=True, total=stream["read"], complete=not stream["truncated"])

    def exit(self, role):
        self.take("permit", role, "exit")
        if role == H and self.omitted("wait-" + H):
            return
        if self.i == len(self.lines):
            raise Cut
        # Bound decoding to a single wait. The longest status is three bytes
        # for either a negative signal number or an unsigned exit code.
        raw = self.lines[self.i]
        if len(raw) > len(encode("wait", role, 255)):
            raise ValueError("oversized wait")
        row = json.loads(raw)
        if (not isinstance(row, list) or len(row) != 3 or type(row[2]) is not int
                or not -64 <= row[2] <= 255):
            raise ValueError("invalid wait")
        code = row[2]
        self.take("wait", role, code)
        self.waits[role] = code
        if code:
            # The live observer stops at this wait. No subsequent row is valid.
            if self.i != len(self.lines):
                raise ValueError("evidence after unsuccessful wait")
            raise Cut

    def launch(self):
        self.take("intent", "launch", "observer", A)
        self.take("file", "f1", 24, 1)
        self.file.update(visible=True, live=24, peak=24, written=24,
                         holders=["observer-write", "observer-read"])
        self.take("spawn", A, "stdout", "stderr")
        self.take("spawn", H, "f1", self.shared)
        self.file["holders"].append(H)
        self.take("close", "observer", "f1", "write")
        self.file["holders"].remove("observer-write")
        self.take("spawn", B)
        self.take("entry", A, 1, 1)
        for stream in self.streams.values():
            stream["written"] = 1
        self.take("entry", H, "f1", 24, 1)
        self.take("entry", B, "mB", [])
        self.take("probe", "before", B, "mB", [])
        self.probes += 1
        self.take("model", "running", A, 7, 536870912, 6)
        self.cpu += 7
        self.capture(A, "stdout", "L")
        self.capture(A, "stderr", "E")
        self.take("fixture-intent", "unlink", "f1")
        self.take("absent", "f1", 24, 0)
        self.file["visible"] = False
        self.barrier("unlinked")

    def observe_children(self):
        if self.at("permit", A, "exit"):
            self.exit(A)
            self.eof("stderr" if self.shared == "stdout" else "stdout")
            self.take("would-block", self.shared)
            self.take("open", H, "f1", 24, 0)
            self.barrier("leader-wait")

        self.take("permit", H, "write")
        self.take("wrote", H, "f1", 1, self.shared, 1)
        self.file["written"] += 1
        self.file["live"] += 1
        self.file.update(peak=self.file["live"], inferred_append_bytes=1)
        self.streams[self.shared]["written"] += 1
        self.take("inspect", "f1", self.file["live"], 0, "+")
        del self.file["inferred_append_bytes"]
        self.take("close", "observer", "f1", "read")
        self.file["holders"].remove("observer-read")
        self.take("close", H, self.shared)
        if not (A in self.waits and self.cap == 4096 and self.at("open", H, "f1", 25, 0)):
            self.capture(H, self.shared, "H")
            if A in self.waits:
                self.eof(self.shared)

        self.take("open", H, "f1", 25, 0)
        self.drained_while_held = all(s["complete"] for s in self.streams.values())
        self.barrier("helper-holds")
        self.take("close", H, "f1")
        self.file.update(holders=[], live=0)
        self.take("alive", H)
        self.barrier("file-closed")
        self.exit(H)
        if A not in self.waits:
            self.exit(A)
            self.eof("stdout")
            self.eof("stderr")
        self.barrier("termination")

    def reconcile(self):
        if len(self.waits) == 2:
            self.owned = self.observe("ownership", "owned", A, "tree-A1", 0)
            self.clear = self.observe("mounts", "model", "mounts", A, "tree-A1", 0)
            self.barrier("inventory")
            if self.decision()[0] == "remove":
                self.request("remove")
                self.removed = self.observe("removed", "model", "removed", A, "tree-A1", 0)
        self.take("model", "cleanup", A, 2)
        self.cpu += 2
        if len(self.waits) == 2:
            self.usage = self.observe("usage", "model", "usage", A, self.cpu, 536870912, 6,
                                      "including-cleanup")
        self.barrier("accounted")
        shared = self.streams[self.shared]
        if shared["written"] > shared["read"]:
            self.capture(H, self.shared, "H")
            self.eof(self.shared)
            self.barrier("drained")
        if self.decision()[0] == "release":
            self.request("release")
            self.take("model", "released", A, "hold-A1", "Confirmed")
            self.released = True
        self.barrier("decision")
        self.take("probe", "after", B, "mB", [])
        self.probes += 1

    def verify(self, interrupted=False):
        try:
            self.launch()
            self.observe_children()
            self.reconcile()
            report = self.status(True)
            self.take("status", report)
            self.take("disposal", B, "mB", [], 0, [])
        except Cut:
            if interrupted:
                return self.status(False)
            raise ValueError("incomplete export") from None
        if self.i != len(self.lines):
            raise ValueError("trailing evidence")
        return report


def replay(data, *, interrupted=False):
    return Replay(data).verify(interrupted)


def main():
    directory = Path(__file__).with_name("evidence")
    if not stat.S_ISDIR(directory.lstat().st_mode):
        raise ValueError("expected a copied directory")
    for name, first in (("clean", H), ("survives", A)):
        path = directory / (name + ".jsonl")
        if not stat.S_ISREG(path.lstat().st_mode):
            raise ValueError("expected a regular copy")
        with path.open("rb") as handle:
            audit = Replay(handle.read(65537))
        report = audit.verify()
        # Only now check which of the two records was supplied under each name.
        if (next(iter(report["waits"]), None) != first or report["state"] != "Confirmed"
                or audit.drained_while_held != (first == A)
                or (audit.shared, audit.cap) != ("stdout", 4096)):
            raise ValueError("not the principal pair")
        print(name, json.dumps(report, sort_keys=True))


if __name__ == "__main__":
    main()
