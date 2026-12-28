"""Decisions reconstructed from the host journal. Actions are never receipts."""

import checkpoint
from account import allowance, checked, fits, totals
from doubles import Double, sentinel
from journal import FIXTURE, LIMIT, Full, Journal, digest, encode, frozen, require


class Owner:
    def __init__(self, root):
        self.book = Journal(root)
        self.runtime = Double(self.book)

    def decide(self, attempt, event, **data):
        return self.book.record("owner", attempt, event, **data)

    def seen(self, attempt, event):
        return self.book.last(attempt, event, "observer")

    def matches(self, attempt, kind, **fields):
        receipt = self.seen(attempt, kind)
        intent = self.book.last(attempt, "intent")
        return bool(receipt and intent and encode(receipt["identity"]) == encode(intent["target"])
                    and all(encode(receipt[key]) == encode(value) for key, value in fields.items()))

    def outstanding(self, agent):
        return [a for a in (agent + "1", agent + "2")
                if self.book.has(a, "intent") and not self.book.last(a, "released")]

    def baseline(self, agent):
        plan = self.book.last(agent + "1", "freeze")
        expected = frozen(agent, self.runtime.row) | {"case": plan["case"]}
        require(encode(plan) == encode(expected), "frozen assignment changed")
        return FIXTURE["seeds"][agent].encode()

    def start(self, attempt, reply="received"):
        require(attempt in ("A1", "B1") and not self.book.has(attempt, "intent"), "no retry")
        if self.book.size(attempt[0]) + 8192 > LIMIT["journal_bytes"]:
            raise Full("journal")
        seed = self.baseline(attempt[0])
        used = totals(self.book.events(), attempt[0])
        require(fits(used, attempt), "outside envelope")
        target = self.runtime.identity(attempt)
        budget = allowance(used, attempt)
        self.decide(attempt, "intent", target=target, budget=budget)
        self.runtime.launch(attempt, target, budget, {"seed": seed}, reply)

    def live(self, attempt):
        return (self.matches(attempt, "live") and "method" not in self.seen(attempt, "live")
                and not self.seen(attempt, "vanished") and not self.seen(attempt, "leader-exit"))

    def step_proven(self, attempt):
        # Exit may arrive before the last stream bytes. Neither can stand in for entry.
        intent = self.book.last(attempt, "intent")
        if not intent:
            return False
        step = {"A1": "step-1", "A2": "step-2", "B1": "B-done"}[attempt]
        events = [e for e in self.book.events() if e["source"] == "observer"
                  and e["attempt"] == attempt and e["event"] in ("entry", "capture", "leader-exit")]
        kinds = [e["event"] for e in events]
        return (kinds[:1] == ["entry"] and kinds.count("entry") == kinds.count("capture") == 1
                and (attempt == "A1" or kinds.count("leader-exit") == 1)
                and events[0]["data"] == {"step": step}
                and events[-1]["t"] <= intent["budget"]["command_end"])

    def checkpoint(self, cut=None):
        prefix = (self.baseline("A") + FIXTURE["progress"].encode()).decode()
        capture = self.seen("A1", "capture")
        require(self.live("A1") and not self.book.has("A1", "stop-intent")
                and self.matches("A1", "usage") and self.step_proven("A1")
                and capture == dict(stdout=prefix, stderr="", complete=True), "unapproved prefix")
        if self.book.has("A1", "commit"):
            checkpoint.restore(self.book)
        checkpoint.publish(self.book, cut)

    def hold(self, attempt, reason):
        self.decide(attempt, "hold", reason=reason)
        return reason

    def retire(self, attempt, *, lose_reply=False):
        intent = self.book.last(attempt, "intent")
        if not intent:
            return self.hold(attempt, "Unknown")
        if released := self.book.last(attempt, "released"):
            return released["cleanup"]
        target = intent["target"]
        if self.matches(attempt, "preflight-refusal"):
            if self.seen(attempt, "staged") or self.seen(attempt, "live"):
                return self.hold(attempt, "Unknown")
            return self._release(attempt, target, "NotStarted")
        if not self.matches(attempt, "live") or self.seen(attempt, "vanished"):
            return self.hold(attempt, "Unknown")

        if self.live(attempt) and not self.book.has(attempt, "stop-intent"):
            self.decide(attempt, "stop-intent")
            self.runtime.request(attempt, "stop", target)
            return "stop"
        if not (self.matches(attempt, "leader-exit")
                and self.matches(attempt, "group-empty", descendants=0, helpers=0)):
            return self.hold(attempt, "termination")
        if not self.matches(attempt, "reclaimable", mounts=0):
            return self.hold(attempt, "storage")
        owned = self.seen(attempt, "reclaimable")["owned"]
        if not self.book.has(attempt, "remove-intent"):
            if attempt == "A1" and not (self.live("B1") and self.sibling("before")):
                return self.hold(attempt, "sibling")
            if self.runtime.owned_bytes(attempt) != owned:
                return self.hold(attempt, "storage")
            self.decide(attempt, "remove-intent")
            self.runtime.remove(attempt, target, lose_reply=lose_reply)
        if not self.matches(attempt, "removed", bytes=owned):
            return self.hold(attempt, "removal")
        if not self.matches(attempt, "usage", final=True):
            return self.hold(attempt, "usage")
        if self.book.has(attempt, "send-intent"):
            return self.hold(attempt, "delivery")
        return self._release(attempt, target, "Confirmed")

    def _release(self, attempt, target, cleanup):
        if self.book.has(attempt, "release-intent"):
            return self.hold(attempt, "release")
        self.decide(attempt, "release-intent")
        if self.runtime.request(attempt, "release", target):
            self.decide(attempt, "released", cleanup=cleanup)
            return cleanup
        return self.hold(attempt, "release")

    def sibling(self, phase):
        seen = self.seen("B1", "witness-" + phase)
        return (self.matches("B1", "witness-" + phase, running=True)
                and seen["sentinel"]["sha256"] == digest(sentinel("B1")))

    def provider(self):
        require(self.live("A1") and not self.book.has("A1", "send-intent"), "no retry")
        self.decide("A1", "send-intent", request="external-1")
        self.runtime.deliver()

    def blocker(self):
        if self.book.has("A1", "cancel", "observer"):
            return "cancelled"
        if self.book.has("A1", "send-intent"):
            return "delivery"
        if self.book.has("A1", "usage-lost", "observer") or not self.matches("A1", "usage", final=True):
            return "usage"
        if self.book.last("A1", "released") != {"cleanup": "Confirmed"}:
            return "cleanup"
        before = self.seen("B1", "witness-before")
        if not self.sibling("after") or before != self.seen("B1", "witness-after"):
            return "sibling"
        # Leave room for the full bounded A2 trace through settlement.
        if (self.book.size("A") + 8192 > LIMIT["journal_bytes"]
                or not fits(totals(self.book.events(), "A"), "A2")):
            return "budget"
        if not self.book.has("A1", "commit") or not self.step_proven("A1"):
            return "missing"
        return None

    def resume(self, grant, *, after_intent=None, reply="received"):
        with self.book.exclusive():
            if self.book.has("A2", "intent"):
                return "duplicate"
            self.decide("A2", "request", grant=grant)
            if reason := self.blocker():
                return self.hold("A2", reason)
            commit = self.book.last("A1", "commit")
            expected = dict(assignment="task-A", checkpoint=commit["digest"], next_step=2,
                            authority="synthetic-continuation")
            if encode(grant) != encode(expected):
                return self.hold("A2", "authority")
            try:
                seed = self.baseline("A")
                progress = checkpoint.restore(self.book)
            except (OSError, ValueError):
                return self.hold("A2", "invalid")
            target = self.runtime.identity("A2")
            budget = allowance(totals(self.book.events(), "A"), "A2")
            self.decide("A2", "intent", target=target, budget=budget)
            if after_intent is not None:
                after_intent()
            if reason := self.blocker():
                return self.hold("A2", reason)
            if budget != allowance(totals(self.book.events(), "A"), "A2"):
                return self.hold("A2", "budget")
            self.runtime.launch("A2", target, budget, {"seed": seed, "progress": progress}, reply)
            return "dispatched"

    def terminal(self, attempt):
        with self.book.exclusive(attempt[0]):
            return self._terminal(attempt)

    def _terminal(self, attempt):
        if attempt == "A1":
            return self.hold(attempt, "superseded")
        if self.book.has(attempt, "accepted"):
            return "duplicate"
        expected = {"A2": "A\nstep-1\nstep-2\n", "B1": "B\nB-done\n"}[attempt]
        capture = self.seen(attempt, "capture")
        if (not self.matches(attempt, "leader-exit", code=0) or not self.step_proven(attempt)
                or capture != dict(stdout=expected, stderr="", complete=True)
                or self.book.last(attempt, "released") != {"cleanup": "Confirmed"}
                or self.book.has(attempt[0] + "1", "cancel", "observer")):
            return self.hold(attempt, "incomplete")
        checked(totals(self.book.events(), attempt[0]))
        self.decide(attempt, "accepted", sha256=digest(capture["stdout"].encode()))
        return "accepted"

    def status(self):
        """Read-only. Remaining CPU is an upper bound when a reservation is outstanding."""
        events = self.book.events()
        report = {}
        for agent, terminal in (("A", "A2"), ("B", "B1")):
            used = totals(events, agent)
            pending = self.outstanding(agent)
            effects = []
            if agent == "A" and self.book.has("A1", "send-intent"):
                effects.append("external-1")
            attempt = terminal if self.book.has(terminal, "intent") else agent + "1"
            settled = self.book.last(attempt, "released")
            if settled:
                state = settled["cleanup"]
            elif (self.live(attempt) and not self.book.has(attempt, "stop-intent")
                  and not self.book.has(attempt, "terminal-delivery", "observer")):
                state = "Live"
            else:
                state = "Unknown"
            accepted = self.book.last(terminal, "accepted")
            step = int(self.book.has(agent + "1", "commit"))
            lost = None
            if not accepted and state != "NotStarted":
                if attempt == "A1":
                    lost = "scratch" if step else "step-1"
                else:
                    lost = "step-2" if agent == "A" else "B-done"
            if accepted:
                action = "done"
            elif pending:
                action = "observe" if state == "Live" else "reconcile " + attempt
            elif state == "NotStarted":
                action = "review refusal"
            elif agent == "B" or attempt == "A2":
                action = "review result"
            elif reason := self.blocker():
                action = "hold " + reason
            else:
                try:
                    self.baseline("A")
                    checkpoint.restore(self.book)
                    action = "request authority"
                except (OSError, ValueError):
                    action = "quarantine"
            left = allowance(used, terminal)
            report[agent] = dict(state=state, last_step=step, possible_loss=lost, next=action,
                                 reservations=pending, external=effects, account=used,
                                 journal_bytes=self.book.size(agent), accepted=accepted,
                                 remaining=dict(wall_s=used["deadline"] - used["at"],
                                                cpu_s=left["cpu_s"],
                                                storage_bytes=left["storage_bytes"],
                                                stdout_bytes=left["stdout_bytes"],
                                                stderr_bytes=left["stderr_bytes"]))
        return report
