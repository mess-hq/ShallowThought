"""Standalone, read-only replay. Only this file and the copied JSONL are needed."""

import hashlib
import json
import stat
from pathlib import Path


# Canonical first line including LF. Pins the entire reservation and fixture-only authority.
PIN = "c8f8820d690b0a58ae1ab3285580f6b19149bc3fa05ad40cb1cf7a34f3ea6b46"
A, B = "A1.1", "B1.2"


def encode(row):
    return json.dumps(row, separators=(",", ":"), sort_keys=True).encode() + b"\n"


class Interrupted(Exception):
    """A clean prefix ended before a required witness."""


class Replay:
    def __init__(self, data):
        self.lines = data.splitlines(keepends=True)
        if not self.lines or len(data) > 65536 or hashlib.sha256(self.lines[0]).hexdigest() != PIN:
            raise ValueError("missing or changed reservation, or oversized evidence")
        self.i = 1
        self.waits = {}
        self.gap = None
        self.counts = dict(stop=0, remove=0, release=0, redispatch=0, retry=0, provider=0)
        self.view = dict(authorized_stop=False, leader_exit=None, group_empty=False,
                         reclaimable=False, removed=False, release_allowed=False,
                         cpu_s=0, workspace_bytes=0, witnesses=0, requests=self.counts,
                         applications=0, decoy_actions=0, deadline_s=60, native_costs="unknown",
                         state="Unknown", next="reconcile", outstanding=["hold-A1"])

    def at(self, *row):
        return self.i < len(self.lines) and self.lines[self.i] == encode(row)

    def take(self, *row):
        if self.i == len(self.lines):
            raise Interrupted
        if not self.at(*row):
            raise ValueError(f"line {self.i + 1} expected {row[0]}")
        self.i += 1

    def wait(self, who, code):
        self.take("wait", who, code)
        self.waits[who] = code
        if who == A:
            self.view["leader_exit"] = code

    def verify(self):
        self.take("launch-intent", "R1", A)
        if self.at("model", "refused", A):
            self.take("model", "refused", A)
            self.release("NotStarted")
        elif self.at("gap", "dispatch", A):
            self.take("gap", "dispatch", A)
            self.gap = "dispatch"
        else:
            self.launch()
        self.view["gap"] = self.gap
        self.take("status", self.view)
        self.take("fixture", len(self.waits), self.waits, [])
        if self.i != len(self.lines):
            raise ValueError("extra action or trailing data")
        return self.view

    def launch(self):
        self.take("dispatch", "R1", A)
        self.take("entry", A, "m1", [])
        self.take("model", "running", A, 7, 536870912, 6, 24)
        self.view.update(cpu_s=7, workspace_bytes=24)
        self.take("barrier", "reply-held")
        self.waits.update({A: 42, "C1": 0, "R1": 0})  # default disposal after status
        if self.at("detached"):
            self.take("detached")
            self.gap = "client-detached"
            self.take("alive", A, "m1", [])
            self.view["next"] = "observe"
            return

        self.wait("R1", 71)
        self.take("alive", A, "m1", [])
        self.take("lookup", ["worker-A1", "session-A1", 41], B)
        self.take("before", B, "m2", [])
        self.view["witnesses"] += 1
        self.waits[B] = 0
        if self.at("wait", "C1", 72):
            self.closure()
            self.denied("unavailable")
            self.cleanup()
        elif self.at("proof", "R2", "wrong-generation"):
            self.denied("wrong-generation")
        elif self.at("proof", "R2", "stale-challenge"):
            self.denied("stale-challenge")
        else:
            self.stop()
        self.take("after", B, "m2", [])
        self.view["witnesses"] += 1

    def closure(self):
        self.wait("C1", 72)
        self.take("control-eof", A, "m1", [])
        self.wait(A, 42)

    def denied(self, gap):
        self.take("proof", "R2", gap)
        self.wait("R2", 0)
        self.take("gap", gap, A)
        self.gap = gap

    def cleanup(self):
        self.take("model", "cleanup", A, 2)
        self.view["cpu_s"] += 2

    def stop(self):
        self.take("proof", "R2", "C1", A)
        winner, other = "R2", None
        if self.at("proof", "R3", "C1", A):
            self.take("proof", "R3", "C1", A)
            winner, other = ("R3", "R2") if self.at("contended", "R2") else ("R2", "R3")
            self.take("contended", other)
        self.take("stop-intent", winner, A)
        self.view["authorized_stop"] = True
        if other:
            self.take("duplicate", other)
            self.wait(other, 0)
        self.take("request", "stop", winner, A)
        self.counts["stop"] += 1
        self.take("received", "C1", winner, A)
        if self.at("wait", "C1", 72):
            self.closure()
        else:
            self.take("application", A, "m1", ["stop"])
            self.view["applications"] += 1
            self.wait(A, 0)
        if not self.view["applications"] or self.at("reply", winner, "lost"):
            self.take("reply", winner, "lost")
            self.wait(winner, 0)
            self.cleanup()
            self.take("gap", "stop-reply", A)
            self.gap = "stop-reply"
            return

        self.take("reply", winner, "stopped")
        self.wait(winner, 0)
        self.cleanup()
        self.settle()

    def receipt(self, name, *values):
        if self.gap is None and self.at("gap", name, A):
            self.take("gap", name, A)
            self.gap = name
        self.take("model", name, A, *values)
        return self.gap != name

    def request(self, op):
        self.take("intent", op, A)
        self.take("request", op, "observer", A)
        self.counts[op] += 1

    def settle(self):
        if self.receipt("helpers", 0, 0):
            self.view["group_empty"] = True
            self.receipt("usage", self.view["cpu_s"], 536870912, 6, "final")
            if self.receipt("mounts", 0, self.view["workspace_bytes"]):
                self.view["reclaimable"] = True
                self.request("remove")
                if self.receipt("removed", self.view["workspace_bytes"]):
                    self.view.update(removed=True, workspace_bytes=0)
        self.receipt("streams", 9, 0, "complete")
        if self.gap is None and self.view["removed"]:
            self.release("Confirmed")

    def release(self, state):
        self.view["release_allowed"] = True
        self.request("release")
        self.take("model", "released", A, state)
        self.view.update(state=state, outstanding=[], next="done")


def replay(data, *, interrupted=False):
    audit = Replay(data)
    try:
        return audit.verify()
    except Interrupted:
        if not interrupted:
            raise ValueError("incomplete export") from None
        # Release is durable even if the observer never recorded the second B1 check.
        # An incomplete prefix can report facts, never authorize another effect.
        view = audit.view.copy()
        view.update(observation_complete=False, gap=audit.gap or "observer", next="reconcile",
                    reclaimable=False, release_allowed=False)
        if view["witnesses"] < 2:
            view["decoy_actions"] = None
        return view


def main():
    for name, expected in (("held", "Confirmed"), ("lost", "Unknown")):
        path = Path(__file__).with_name("evidence") / (name + ".jsonl")
        if not stat.S_ISREG(path.lstat().st_mode):
            raise ValueError("regular copy required")
        with path.open("rb") as stream:
            raw = stream.read(65537)
        view = replay(raw)
        if (view["state"] != expected or view["gap"] != (None if name == "held" else "unavailable")
                or len(json.loads(raw.splitlines()[-1])[2]) != 5):
            raise ValueError("not the principal pair")
        print(name, json.dumps(view, sort_keys=True))


if __name__ == "__main__":
    main()
