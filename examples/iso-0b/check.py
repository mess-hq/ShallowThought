"""Read-only ISO.0b/1 verifier. Depends only on Python, the frozen fixture and copied records."""

import hashlib
import json
import stat
import sys
from collections import Counter
from pathlib import Path


PIN = "2f40603d305ead57f8194ea5bcca92ba37b8d202679aca4d9bdbc224a05a47b9"
SAMPLES = (("reused", "msb-mac"), ("reused", "tokimo-ch"), ("success", "msb-mac"),
           ("delivery-lost", "tokimo-ch"), ("lost-ack", "tokimo-ch"))
START = {"reused", "refused", "detached", "owner-before", "owner-after", "disappeared"}
WRITES = ("mkdir", "write-progress", "sync-progress", "write-manifest", "sync-manifest",
          "sync-stage", "rename", "sync-parent")
CUTS = {*WRITES, "partial", "sync-error", "lost-ack"}
DAMAGED = {"changed-bytes", "wrong-baseline", "foreign-checkpoint", "stale-generation", "extra-file"}
DENIED = {"bad-prefix": "unapproved prefix", "journal-full": "journal", "disk-full": "storage"}
CASES = START | CUTS | DAMAGED | DENIED.keys() | {
    "interrupted-update", "exact-receipt", "stop-only", "leader-only", "group-only",
    "foreign-storage", "removal-lost", "usage-lost", "delivery-lost", "no-authority",
    "wrong-authority", "expired", "cancelled", "cpu-spent", "intent-only", "cancel-at-dispatch",
    "expire-at-dispatch", "usage-at-dispatch", "dispatch-lost", "success", "competing-ab",
    "corrupt-output", "late-output", "refresh-limit", "refresh-over",
    "competing-ba", "late-first", "late-last", "exit-first", "missing-exit", "truncated", "bad-exit",
}
PROGRESS = b"step-1\n"
OUTPUT = {"A1": "A\nstep-1\n", "A2": "A\nstep-1\nstep-2\n", "B1": "B\nB-done\n"}


def require(condition, reason):
    if not condition:
        raise ValueError(reason)


def canonical(value):
    return json.dumps(value, sort_keys=True, allow_nan=False, separators=(",", ":")).encode()


def sha(data):
    return hashlib.sha256(data).hexdigest()


def read(path, limit):
    require(stat.S_ISREG(path.lstat().st_mode), "regular file required")
    with path.open("rb") as handle:
        raw = handle.read(limit + 1)
    require(len(raw) <= limit, "oversized evidence")
    return raw


def fingerprint(data):
    return dict(bytes=len(data), sha256=sha(data))


class Audit:
    """Consume a closed schedule. Every dependent record must occupy its own slot."""

    def __init__(self, raw, fixture, case, row):
        require(sha(fixture) == PIN, "fixture changed")
        self.config = json.loads(fixture)["configurations"]
        require(case in CASES and row in self.config, "unrecognized scenario")
        self.case, self.row = case, row
        require(len(raw) <= 2 * 65536 + 8192, "record too large")
        self.lines = raw.splitlines(keepends=True)
        self.index = self.now = 0
        self.journal = Counter()
        self.actions = Counter()
        self.entries = Counter()
        self.recovering = False
        self.freeze = {}
        self.files = {}
        self.committed = []
        self.state = {}
        self.held = {}
        self.ends = {}
        self.complete = {}
        self.accepted = {}
        self.used = {a: dict(deadline=60, cpu_s=0, memory_bytes=0, tasks=0, stdout_bytes=0,
                             stderr_bytes=0, workspace_bytes=0, removed_bytes=0, restored_bytes=0,
                             checkpoint_bytes=0, other_bytes=0, storage_peak=65536) for a in "AB"}

    def take(self, expected, label):
        # Byte equality also rejects duplicate keys, extra fields and bool/int substitutions.
        require(self.index < len(self.lines) and self.lines[self.index] == canonical(expected) + b"\n",
                f"record {self.index} expected {label}")
        self.index += 1

    def event(self, source, who, name, **fields):
        record = dict(n=self.index - 1, t=self.now, source=source, attempt=who, event=name, data=fields)
        self.take(record, f"{source} {who} {name}")
        self.journal[who[0]] += len(self.lines[self.index - 1])
        require(self.journal[who[0]] <= 65536, "over journal allowance")

    def owner(self, who, name, **fields):
        self.event("owner", who, name, **fields)

    def observe(self, who, name, **fields):
        self.event("observer", who, name, **fields)

    def identity(self, who):
        visible = "A1" if self.case == "reused" and who == "B1" else who
        return dict(attempt=who, reservation="hold-" + who, backend=self.config[self.row]["backend"],
                    object="object-" + who, workspace="tree-" + who, session="session-" + visible,
                    display="worker-" + visible, pid=41 + ("A1", "B1", "A2").index(visible),
                    generation=1 + ("A1", "B1", "A2").index(who))

    def action(self, who, name, applied=True, **fields):
        self.event("action", who, name, applied=applied, target=self.identity(who), **fields)
        if self.recovering:
            self.actions[name] += 1

    def remaining(self, agent):
        u = self.used[agent]
        storage = 65536 + u["workspace_bytes"] + u["checkpoint_bytes"] + u["other_bytes"]
        u["storage_peak"] = max(u["storage_peak"], storage)
        left = dict(wall_s=60 - self.now, cpu_s=30 - u["cpu_s"], storage_bytes=2**33 - storage,
                    stdout_bytes=4096 - u["stdout_bytes"], stderr_bytes=4096 - u["stderr_bytes"])
        require(min(left.values()) >= 0 and u["checkpoint_bytes"] <= 4096, "budget exceeded")
        return left

    def reserve(self, who):
        agent = who[0]
        require(agent not in self.held and len(self.held) < 2, "unsettled reservation")
        budget = self.remaining(agent)
        require(self.used[agent]["storage_peak"] <= 2**33, "historical storage overrun")
        work = {"A1": 7, "A2": 3, "B1": 30}[who]
        require(budget.pop("wall_s") >= work + 10 and budget["cpu_s"] >= (9 if who == "A1" else 4),
                "no work budget")
        budget.update(deadline=60, command_end=min(50, self.now + (5 if who == "A2" else 35)),
                      memory_bytes=2**31, tasks=256)
        self.owner(who, "intent", target=self.identity(who), budget=budget)
        self.held[agent] = who
        self.ends[who] = budget["command_end"]
        self.state[agent] = "Unknown"
        return budget

    def dispatch(self, who, budget, reply):
        self.action(who, "dispatch", applied=reply != "refused", budget=budget)
        if reply == "refused":
            self.observe(who, "preflight-refusal", identity=self.identity(who))
            return
        inputs = {"seed": fingerprint((who[0] + "\n").encode()) | {"mode": "0o400"}}
        if who == "A2":
            inputs["progress"] = fingerprint(PROGRESS) | {"mode": "0o400"}
        sentinel = fingerprint(f"private-{who}\n".encode()) | {"mode": "0o600"}
        self.observe(who, "staged", inputs=inputs, scratch={"sentinel": sentinel})
        size = sum(f["bytes"] for f in inputs.values())
        self.used[who[0]]["workspace_bytes"] += sentinel["bytes"] + size
        if who == "A2":
            self.used["A"]["restored_bytes"] += size
        self.remaining(who[0])
        self.observe(who, "reply", result=reply)
        if reply == "received" or (who == "A1" and self.case == "exact-receipt"):
            self.observe(who, "live", identity=self.identity(who))
            self.state[who[0]] = "Live"

    def witness(self, phase):
        self.observe("B1", "witness-" + phase, identity=self.identity("B1"), running=True,
                     sentinel=fingerprint(b"private-B1\n") | {"mode": "0o600"})

    def begin(self):
        case = self.case
        for agent in "AB":
            plan = dict(agent=agent, assignment="task-" + agent, approval="first-attempt-only",
                        baseline=sha((agent + "\n").encode()), case=case, configuration=self.row,
                        deadline=60, fixture=PIN, plan="two-workers", policy="offline-only",
                        role="writer", run="synthetic-01")
            self.freeze[agent] = plan
            self.owner(agent + "1", "freeze", **plan)
        for who in (("A1", "B1") if case == "reused" else ("B1", "A1")):
            replies = {"refused": "refused", "owner-before": "pending",
                       "reused": "lost", "exact-receipt": "lost"}
            self.dispatch(who, self.reserve(who), replies.get(case, "received") if who == "A1"
                          else "received")
        if case not in START:
            return
        if case == "reused":
            method = "name" if self.row.startswith("msb-") else "session"
            self.observe("A1", "live", identity=self.identity("B1"), method=method)
        if case == "disappeared":
            self.observe("A1", "vanished", workspace_absent=True)
            self.state["A"] = "Unknown"
        self.witness("before")
        self.observe("A1", "recovery", cause=case)
        self.recovering = True
        if case == "refused":
            self.release("A1", "NotStarted")
        else:
            for _ in range(2):
                if self.state["A"] == "Live":
                    self.observe("A1", "inspection", state="Live")
                else:
                    self.owner("A1", "hold", reason="Unknown")
        self.witness("after")

    def usage(self, who, cpu, final=False):
        peak, tasks = (2**28, 3) if final else (2**29, 6)
        self.observe(who, "usage", identity=self.identity(who), cpu_s=cpu, final=final,
                     peak_bytes=peak, tasks=tasks)
        used = self.used[who[0]]
        used["cpu_s"] += cpu
        used["tasks"] = max(tasks, used["tasks"])
        used["memory_bytes"] = max(peak, used["memory_bytes"])
        self.remaining(who[0])

    def execute(self, who, when):
        step = {"A1": "step-1", "A2": "step-2", "B1": "B-done"}[who]
        self.observe(who, "entry", step=step)
        self.entries[step] += 1
        if who == "A1":
            self.observe(who, "scratch-write", bytes=11)
            self.used["A"]["workspace_bytes"] += 11
        self.now = when
        if self.case == "exit-first" and who == "A2":
            self.observe(who, "leader-exit", code=0, identity=self.identity(who))
        output = OUTPUT[who]
        if self.case == "bad-prefix" or (who == "A2" and self.case == "corrupt-output"):
            output = output[:-1] + "!"
        full = not (who == "A2" and self.case == "truncated")
        self.observe(who, "capture", stdout=output, stderr="", complete=full)
        self.complete[who] = full and output == OUTPUT[who] and self.now <= self.ends[who]
        self.used[who[0]]["stdout_bytes"] += len(output)
        self.usage(who, 7 if who == "A1" else 3)

    def retained(self):
        return sum(len(data) for files in self.files.values() for data in files.values())

    def measure(self):
        size = self.retained()
        self.observe("A1", "checkpoint-size", bytes=size)
        self.used["A"]["checkpoint_bytes"] = size
        self.remaining("A")

    def pressure(self, amount):
        # Rebuild file lengths from the approved bytes and the exact write cut.
        # The same inventory spans both sides of this pressure transition.
        size = self.retained()
        require(size <= 4096, "over checkpoint allowance")
        used = self.used["A"]
        self.observe("A1", "disk-pressure", bytes=amount, checkpoint_bytes=size,
                     workspace_bytes=used["workspace_bytes"])
        occupied = 65536 + used["workspace_bytes"] + size
        peak = occupied + max(used["other_bytes"], amount)
        used["storage_peak"] = max(used["storage_peak"], peak)
        used.update(checkpoint_bytes=size, other_bytes=amount)

    def interrupted(self, reason):
        self.observe("A1", "interrupted", boundary=reason)
        self.observe("A1", "inspection", step=int(bool(self.committed)), retained=self.retained())

    def publication(self, cut):
        generation = len(self.committed) + 1
        plan = self.freeze["A"]
        info = dict(account=self.used["A"] | {"at": self.now}, assignment="task-A",
                    baseline=plan["baseline"], contract="iso-0b/fixture/1", generation=generation,
                    frozen=sha(canonical(plan)), length=7, step=1, source="A1", sha256=sha(PROGRESS),
                    parent=self.committed[-1] if self.committed else None)
        self.owner("A1", "approve", manifest=info)
        files = {}
        name = str(generation)
        self.files["stage-" + name] = files
        for operation in WRITES:
            self.observe("A1", "filesystem", operation=operation)
            if operation == "write-progress":
                files["progress"] = PROGRESS
            if operation == "write-manifest":
                files["manifest"] = canonical(info)
            if operation == "rename":
                self.files[name] = self.files.pop("stage-" + name)
            if operation == cut:
                return self.interrupted(cut)
            if cut == "partial" and operation == "mkdir":
                files["progress"] = PROGRESS[:3]
                return self.interrupted(cut)
            if cut == "sync-error" and operation == "write-manifest":
                return self.interrupted("injected file sync failure")
        self.measure()
        self.committed.append(sha(files["manifest"]))
        self.owner("A1", "commit", digest=self.committed[-1], generation=generation)
        if cut == "lost-ack":
            return self.interrupted(cut)
        self.owner("A1", "ack", generation=generation)

    def progress(self):
        case = self.case
        self.execute("A1", 7)
        if case == "delivery-lost":
            self.owner("A1", "send-intent", request="external-1")
            self.action("A1", "send", request="external-1")
            self.observe("A1", "delivery", request="external-1", reply="lost")
        if case == "journal-full":
            self.observe("A1", "occupied", padding="x" * (62000 - self.journal["A"]))
        if case == "disk-full":
            self.pressure(self.remaining("A")["storage_bytes"])
        if case in DENIED:
            return self.interrupted(DENIED[case])
        self.publication(case if case in CUTS else None)
        if case in ("interrupted-update", "stale-generation"):
            self.publication("rename" if case == "interrupted-update" else None)
        if case in ("refresh-limit", "refresh-over"):
            self.publication("rename")
            target = 2**33 + int(case == "refresh-over")
            self.pressure(target - 65536 - self.used["A"]["workspace_bytes"] - self.retained())
            self.pressure(0)

    def release(self, who, cleanup):
        self.owner(who, "release-intent")
        self.action(who, "release")
        self.owner(who, "released", cleanup=cleanup)
        self.state[who[0]] = cleanup
        del self.held[who[0]]

    def remove(self, who):
        used = self.used[who[0]]
        if self.case == "foreign-storage":
            self.owner(who, "hold", reason="storage")
            return
        self.owner(who, "remove-intent")
        self.action(who, "remove")
        if self.case == "removal-lost":
            self.owner(who, "hold", reason="removal")
            return
        self.observe(who, "removed", identity=self.identity(who), bytes=used["workspace_bytes"])
        used["removed_bytes"] += used["workspace_bytes"]
        used["workspace_bytes"] = 0
        if self.case in ("usage-lost", "delivery-lost"):
            self.owner(who, "hold", reason=self.case.split("-")[0])
        elif not self.complete[who]:
            self.owner(who, "hold", reason="incomplete")
        elif used["storage_peak"] > 2**33:
            self.owner(who, "hold", reason="budget")
        else:
            self.release(who, "Confirmed")

    def reconcile(self):
        case = self.case
        self.witness("before")
        self.observe("A1", "recovery", cause="owner-loss")
        self.recovering = True
        require(self.state["A"] == "Live", "unbound stop")
        if self.used["A"]["checkpoint_bytes"] != self.retained():
            self.measure()
        self.owner("A1", "stop-intent")
        self.action("A1", "stop")
        self.state["A"] = "Unknown"
        if case in ("stop-only", "exact-receipt"):
            self.owner("A1", "hold", reason="termination")
        if case == "stop-only":
            return
        self.now = 8
        self.observe("A1", "leader-exit", identity=self.identity("A1"), code=None)
        if case in ("leader-only", "exact-receipt"):
            self.owner("A1", "hold", reason="termination")
        if case == "leader-only":
            return
        self.observe("A1", "group-empty", identity=self.identity("A1"), descendants=0, helpers=0)
        if case in ("group-only", "exact-receipt"):
            self.owner("A1", "hold", reason="storage")
        if case == "group-only":
            return
        self.now = 9
        if case == "usage-lost":
            self.observe("A1", "usage-lost")
        else:
            self.usage("A1", 23 if case == "cpu-spent" else 2, final=True)
        who = "B1" if case == "foreign-storage" else "A1"
        self.observe("A1", "reclaimable", identity=self.identity(who), mounts=0, owned=24)
        self.remove("A1")
        self.witness("after")

    def corrupt(self):
        first = self.files["1"]
        if self.case == "extra-file":
            first["extra"] = b"x"
        elif self.case == "changed-bytes":
            first["progress"] = b"step-9\n"
        elif self.case == "stale-generation":
            self.files["2"]["manifest"] = first["manifest"]
        else:
            info = json.loads(first["manifest"])
            if self.case == "wrong-baseline":
                info["baseline"] = self.freeze["B"]["baseline"]
            else:
                info.update(assignment="task-B", source="B1")
            first["manifest"] = canonical(info)
        self.measure()

    def continuation(self):
        case = self.case
        if case in DAMAGED:
            self.corrupt()
        if case == "cancelled":
            self.observe("A1", "cancel")
        if case == "expired":
            self.finish("B1", 30)
            self.now = 60
            self.observe("A1", "clock")
        grant = dict(assignment="task-B" if case == "wrong-authority" else "task-A",
                     authority="synthetic-continuation", next_step=2,
                     checkpoint=self.committed[-1] if self.committed else None)
        if case == "no-authority":
            grant = None
        first = "b" if case == "competing-ba" else "a"
        self.observe("A2", "authority", client=first, grant=grant)
        self.owner("A2", "request", grant=grant)
        refusal = None
        if case in ("usage-lost", "stop-only", "leader-only", "group-only"):
            refusal = "usage"
        elif case == "delivery-lost":
            refusal = "delivery"
        elif self.used["A"]["storage_peak"] > 2**33:
            refusal = "budget"
        elif "A" in self.held:
            refusal = "cleanup"
        elif not self.committed:
            refusal = "missing"
        elif case in DAMAGED:
            refusal = "invalid"
        elif case in ("wrong-authority", "no-authority"):
            refusal = "authority"
        elif case == "cancelled":
            refusal = "cancelled"
        elif self.now > 47 or self.remaining("A")["cpu_s"] < 4:
            refusal = "budget"
        if refusal:
            self.owner("A2", "hold", reason=refusal)
            return
        budget = self.reserve("A2")
        if case == "cancel-at-dispatch":
            self.observe("A1", "cancel")
            return self.owner("A2", "hold", reason="cancelled")
        if case == "expire-at-dispatch":
            self.finish("B1", 30)
            self.now = 50
            self.observe("A1", "clock")
            return self.owner("A2", "hold", reason="budget")
        if case == "usage-at-dispatch":
            self.observe("A1", "usage-lost")
            return self.owner("A2", "hold", reason="usage")
        if case == "intent-only":
            self.observe("A2", "interrupted", boundary="intent")
        else:
            self.dispatch("A2", budget, "lost" if case == "dispatch-lost" else "received")
        if case in ("competing-ab", "competing-ba", "intent-only", "dispatch-lost"):
            self.observe("A2", "authority", client="b" if first == "a" else "a", grant=grant)
        if self.state["A"] == "Live":
            self.results(grant)

    def finish(self, who, when):
        case = self.case if who == "A2" else "success"
        self.execute(who, when)
        self.state[who[0]] = "Unknown"
        identity = self.identity(who)
        if case != "missing-exit":
            if case != "exit-first":
                self.observe(who, "leader-exit", identity=identity, code=int(case == "bad-exit"))
            self.observe(who, "group-empty", identity=identity, descendants=0, helpers=0)
            self.observe(who, "reclaimable", identity=identity, mounts=0,
                         owned=self.used[who[0]]["workspace_bytes"])
            self.now += 1
            self.usage(who, 1, final=True)
            self.remove(who)
        self.observe(who, "terminal-delivery")
        if who[0] in self.held or case == "bad-exit":
            self.owner(who, "hold", reason="incomplete")
        else:
            result = sha(OUTPUT[who].encode())
            self.owner(who, "accepted", sha256=result)
            self.accepted[who[0]] = dict(sha256=result)

    def results(self, grant):
        for first in (True, False):
            if (self.case == "late-first") == first:
                self.observe("A1", "late-result", claim="complete")
                self.owner("A1", "hold", reason="superseded")
            if first:
                self.finish("A2", 15 if self.case == "late-output" else 12)
        self.finish("B1", 30)
        if "A" in self.accepted:
            for _ in range(2):
                self.observe("A2", "terminal-delivery")
                self.observe("A2", "authority", grant=grant, client="a")

    def summary(self, a):
        state = self.state[a]
        step = int(a == "A" and bool(self.committed))
        lost = None
        if a in self.accepted:
            action = "done"
        elif state == "NotStarted":
            action = "review refusal"
        else:
            lost = "scratch" if step and self.case not in DAMAGED else "step-1"
            if a == "B":
                lost = "B-done"
            elif self.entries["step-2"] or self.held.get("A") == "A2":
                lost = "step-2"
            if self.used[a]["storage_peak"] > 2**33:
                action = "hold budget"
            elif a in self.held:
                action = "observe" if state == "Live" else "reconcile " + self.held[a]
            elif self.case in DAMAGED:
                action = "quarantine"
            elif not step:
                action = "hold missing"
            elif self.case in ("no-authority", "wrong-authority"):
                action = "request authority"
            elif self.case in ("expired", "cpu-spent"):
                action = "hold budget"
            elif self.case == "cancelled":
                action = "hold cancelled"
            else:
                action = "review result"
        left = self.remaining(a)
        return dict(accepted=self.accepted.get(a), state=state, last_step=step, possible_loss=lost,
                    reservations=[self.held[a]] if a in self.held else [], next=action,
                    external=["external-1"] if a == "A" and self.case == "delivery-lost" else [],
                    account=self.used[a] | {"at": self.now}, remaining=left,
                    journal_bytes=self.journal[a])

    def replay(self):
        self.take(dict(schema="iso-0b/record/1", case=self.case, configuration=self.row, fixture=PIN,
                       runtime="simulated", provider="simulated", starts=0, files="temporary",
                       latency_ms=None, physical_bytes=None), "offline header")
        self.begin()
        if self.case not in START:
            self.progress()
            if self.case not in DENIED:
                self.reconcile()
                self.continuation()
        status = {a: self.summary(a) for a in "AB"}
        files = {key: {name: fingerprint(data) for name, data in contents.items()}
                 for key, contents in self.files.items()}
        self.take(dict(files=files, status=status), "checkpoint inventory and operator status")
        require(self.index == len(self.lines), "trailing records")
        return status


def main():
    require(len(sys.argv) == 1, "usage: python3 -IB check.py")
    root = Path(__file__).resolve().parent
    fixture = read(root / "fixture.json", 8192)
    evidence = root / "evidence"
    require(stat.S_ISDIR(evidence.lstat().st_mode), "evidence directory required")
    for case, row in SAMPLES:
        raw = read(evidence / f"{row}-{case}.jsonl", 2 * 65536 + 8192)
        audit = Audit(raw, fixture, case, row)
        a = audit.replay()["A"]
        counts = [audit.actions[k] for k in ("stop", "remove", "dispatch", "release")]
        print(f"{row} {case}   stop/remove/dispatch/release {counts}")
        print(f"  A {a['state']}  committed {a['last_step']}  possible loss {a['possible_loss']}"
              f"  held {a['reservations']}  external {a['external']}  next {a['next']}")
        print(f"  remaining upper bounds {a['remaining']}")
        used = a["account"]
        print(f"  A bytes   journal {a['journal_bytes']}  checkpoint {used['checkpoint_bytes']}"
              f"  restored {used['restored_bytes']}  removed {used['removed_bytes']}")
    for name, config in audit.config.items():
        print(f"{name:14} {config['decision']}   native starts {config['starts']}")
    print("Temporary file observations only. Runtime, provider, usage and clock simulated.")


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError) as error:
        sys.exit(f"ISO.0b replay failed: {error if isinstance(error, ValueError) else 'file error'}")
