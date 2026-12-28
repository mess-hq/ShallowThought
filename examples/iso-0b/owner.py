"""Decisions reconstructed from the host journal. Actions are never receipts."""

import checkpoint
from account import allowance, checked, fits, include_workspace_peak, storage_blocked, totals
from doubles import Double, sentinel
from journal import FIXTURE, LIMIT, Changed, Full, Journal, digest, encode, frozen, require
from receipts import Receipts


def stopped(rows, agent):
    observations = {row["event"] for row in rows if row["source"] == "observer"
                    and row["attempt"][0] == agent}
    if "cancel" in observations:
        return "cancelled"
    if "usage-lost" in observations:
        return "usage"
    return None


class Owner:
    def __init__(self, root):
        self.book = Journal(root)
        self.runtime = Double(self.book)

    def decide(self, attempt, event, **data):
        return self.book.record("owner", attempt, event, **data)

    def hold(self, attempt, reason):
        self.decide(attempt, "hold", reason=reason)
        return reason

    def outstanding(self, agent, events=None):
        events = self.book.events() if events is None else events
        attempts = [Receipts(events, a) for a in (agent + "1", agent + "2")]
        return [a.attempt for a in attempts if a.intent and "released" not in a.owner]

    def baseline(self, agent):
        plan = self.book.plan(agent)
        expected = frozen(agent, self.runtime.row) | {"case": plan["case"]}
        require(encode(plan) == encode(expected), "frozen assignment changed")
        return FIXTURE["seeds"][agent].encode()

    def start(self, attempt, reply="received"):
        with self.book.exclusive(attempt[0]):
            require(attempt in ("A1", "B1") and not self.book.has(attempt, "intent"), "no retry")
            if self.book.size(attempt[0]) + 8192 > LIMIT["journal_bytes"]:
                raise Full("journal")
            rows = self.book.events()
            require(not stopped(rows, attempt[0]), "assignment stopped")
            seed = self.baseline(attempt[0])
            used = totals(rows, attempt[0])
            require(fits(used, attempt), "outside envelope")
            target = self.runtime.identity(attempt)
            budget = allowance(used, attempt)
            with self.book.guard(rows, attempt[0]):
                self.decide(attempt, "intent", target=target, budget=budget)
                self.runtime.launch(attempt, target, budget, {"seed": seed}, reply)

    def active_first(self, rows):
        first = Receipts(rows, "A1")
        require(first.live() and not stopped(rows, "A"), "assignment stopped")
        require(rows[-1]["t"] < first.intent["budget"]["command_end"], "command expired")
        require(first.matches("usage", final=False) and first.output_proven(), "unapproved prefix")
        checked(totals(rows, "A"))
        return first

    def checkpoint(self, cut=None):
        with self.book.exclusive():
            rows = self.book.events()
            self.baseline("A")
            a = self.active_first(rows)
            if "commit" in a.owner:
                checkpoint.restore(self.book)
            with self.book.guard(rows, "A"):
                checkpoint.publish(self.book, cut)

    def provider(self):
        with self.book.exclusive():
            rows = self.book.events()
            a = self.active_first(rows)
            require("send-intent" not in a.owner, "no retry")
            with self.book.guard(rows, "A"):
                self.decide("A1", "send-intent", request="external-1")
                self.runtime.deliver()

    def retire(self, attempt, *, lose_reply=False):
        with self.book.exclusive(attempt[0]):
            try:
                return self._retire(attempt, lose_reply)
            except Changed:
                return self.hold(attempt, "changed")

    def _retire(self, attempt, lose_reply):
        if attempt == "A1":
            checkpoint.reconcile(self.book)
        rows = self.book.events()
        proof = Receipts(rows, attempt)
        if not proof.intent:
            return self.hold(attempt, "Unknown")
        if "released" in proof.owner:
            cleanup = proof.owner["released"]["data"]["cleanup"]
            return cleanup if cleanup == "NotStarted" or proof.confirmed() else "Unknown"
        target = proof.intent["target"]
        if proof.matches("preflight-refusal"):
            if "staged" in proof.observer or "live" in proof.observer:
                return self.hold(attempt, "Unknown")
            with self.book.guard(rows, attempt[0]):
                return self._release(attempt, target, "NotStarted")
        if not proof.bound():
            return self.hold(attempt, "Unknown")

        if proof.live():
            with self.book.guard(rows, attempt[0]):
                self.decide(attempt, "stop-intent")
                self.runtime.request(attempt, "stop", target)
            return "stop"
        if not proof.terminated():
            return self.hold(attempt, "termination")
        if not proof.reclaimable():
            return self.hold(attempt, "storage")
        if "remove-intent" not in proof.owner:
            if attempt == "A1" and not self.sibling_ready(rows):
                return self.hold(attempt, "sibling")
            if self.runtime.owned_bytes(attempt) != proof.seen("reclaimable")["owned"]:
                return self.hold(attempt, "storage")
            # A1 deletion depends on B1 remaining live throughout the inventory read.
            with self.book.guard(rows, None if attempt == "A1" else attempt[0]):
                self.decide(attempt, "remove-intent")
                self.runtime.remove(attempt, target, lose_reply=lose_reply)
            rows = self.book.events()
            proof = Receipts(rows, attempt)
        if not proof.removed():
            return self.hold(attempt, "removal")
        if not proof.final_usage():
            return self.hold(attempt, "usage")
        if "send-intent" in proof.owner:
            return self.hold(attempt, "delivery")
        if not proof.output_proven():
            return self.hold(attempt, "incomplete")
        if attempt == "A2" and not Receipts(rows, "A1").confirmed():
            return self.hold(attempt, "cleanup")
        try:
            checked(totals(rows, attempt[0]))
        except ValueError:
            return self.hold(attempt, "budget")
        with self.book.guard(rows, attempt[0]):
            return self._release(attempt, target, "Confirmed")

    def _release(self, attempt, target, cleanup):
        if self.book.has(attempt, "release-intent"):
            return self.hold(attempt, "release")
        self.decide(attempt, "release-intent")
        if self.runtime.request(attempt, "release", target):
            self.decide(attempt, "released", cleanup=cleanup)
            return cleanup
        return self.hold(attempt, "release")

    def sibling_ready(self, rows):
        b = Receipts(rows, "B1")
        return (b.live() and b.matches("witness-before", running=True)
                and b.when("live") < b.when("witness-before")
                and b.seen("witness-before")["sentinel"]["sha256"] == digest(sentinel("B1")))

    def blocker(self, rows=None):
        rows = self.book.events() if rows is None else rows
        a, b = Receipts(rows, "A1"), Receipts(rows, "B1")
        pending = Receipts(rows, "A2")
        if reason := stopped(rows, "A"):
            return reason
        if "send-intent" in a.owner:
            return "delivery"
        if not a.final_usage() or not pending.valid_usage:
            return "usage"
        if not a.confirmed():
            if a.removed() and storage_blocked(totals(rows, "A")):
                return "budget"
            return "cleanup"
        # B may finish later, but must still be the same live worker across deletion.
        if not (b.matches("witness-after", running=True)
                and b.seen("witness-before") == b.seen("witness-after")
                and b.when("live") < b.when("witness-before") < a.decision("remove-intent")
                < a.when("removed") < b.when("witness-after")):
            return "sibling"
        # Leave room for the full bounded A2 trace through settlement.
        try:
            used = checkpoint.charged(self.book, rows)
        except (ValueError, OSError):
            return "invalid"
        if self.book.size("A") + 8192 > LIMIT["journal_bytes"] or not fits(used, "A2"):
            return "budget"
        if "commit" not in a.owner:
            return "missing"
        return None

    def resume(self, grant, *, after_intent=None, reply="received"):
        with self.book.exclusive():
            if self.book.has("A2", "intent"):
                return "duplicate"
            self.decide("A2", "request", grant=grant)
            rows = self.book.events()
            if reason := self.blocker(rows):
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
            budget = allowance(checkpoint.charged(self.book, rows), "A2")
            try:
                with self.book.guard(rows):
                    self.decide("A2", "intent", target=target, budget=budget)
            except Changed:
                return self.hold("A2", "changed")
            if after_intent is not None:
                after_intent()
            inputs = {"seed": seed, "progress": progress}
            return self._dispatch(commit, target, budget, inputs, reply)

    def _dispatch(self, commit, target, budget, inputs, reply):
        def inputs_current():
            return (commit == self.book.last("A1", "commit")
                    and inputs["seed"] == self.baseline("A")
                    and inputs["progress"] == checkpoint.restore(self.book))

        try:
            prior = self.book.events()
            if not inputs_current():
                return self.hold("A2", "invalid")
        except (OSError, ValueError):
            return self.hold("A2", "invalid")

        # Validate the latest observations inside the dispatch lock. A completed
        # pressure pulse can change the peak without changing the current budget.
        with self.book.writing():
            try:
                rows = self.book.events()
                if rows != prior and not inputs_current():
                    return self.hold("A2", "invalid")
                if reason := self.blocker(rows):
                    return self.hold("A2", reason)
                updated = allowance(checkpoint.charged(self.book, rows), "A2")
            except (OSError, ValueError):
                return self.hold("A2", "invalid")
            # Freeing space cannot revoke or enlarge the frozen reservation.
            # A smaller allowance or any other budget change still vetoes launch.
            if updated["storage_bytes"] is not None:
                updated["storage_bytes"] = min(updated["storage_bytes"], budget["storage_bytes"])
            if budget != updated:
                return self.hold("A2", "budget")
            self.runtime.launch("A2", target, budget, inputs, reply)
        return "dispatched"

    def terminal(self, attempt):
        with self.book.exclusive(attempt[0]):
            if attempt == "A1":
                return self.hold(attempt, "superseded")
            rows = self.book.events()
            proof = Receipts(rows, attempt)
            if "accepted" in proof.owner:
                return "duplicate"
            first = Receipts(rows, attempt[0] + "1")
            # An independent duplicate entry contradicts execution even after cleanup.
            if (not proof.matches("leader-exit", code=0)
                    or not proof.confirmed() or not first.confirmed()
                    or "cancel" in first.observer or "cancel" in proof.observer):
                return self.hold(attempt, "incomplete")
            try:
                checked(totals(rows, attempt[0]))
                output = proof.seen("capture")["stdout"].encode()
                self.decide(attempt, "accepted", prior=rows, sha256=digest(output))
            except ValueError:
                return self.hold(attempt, "budget")
            except Changed:
                return self.hold(attempt, "changed")
            return "accepted"

    def status(self):
        """Read-only. Remaining CPU is an upper bound when a reservation is outstanding."""
        events = self.book.events()
        # Publication and pressure changes both extend the bounded journal. Retry
        # if the file reads could have crossed one of those transitions.
        while True:
            report = self._status(events)
            current = self.book.events()
            if current == events:
                return report
            events = current

    def _status(self, events):
        report = {}
        for agent, terminal in (("A", "A2"), ("B", "B1")):
            first = Receipts(events, agent + "1")
            last = Receipts(events, terminal)
            current = last if last.intent else first
            pending = self.outstanding(agent, events)
            used = totals(events, agent)
            measured = agent != "A"
            step = int("commit" in first.owner)
            available = False
            if agent == "A":
                try:
                    used = checkpoint.charged(self.book, events)
                    measured = True
                    if step:
                        self.baseline("A")
                        checkpoint.restore(self.book)
                        available = True
                except (OSError, ValueError):
                    pass
            else:
                include_workspace_peak(used, self.book, agent)
            released = current.owner.get("released")
            if current.confirmed():
                state = "Confirmed"
            elif released and released["data"]["cleanup"] == "NotStarted":
                state = "NotStarted"
            else:
                state = "Live" if current.live() else "Unknown"
            accepted = last.owner.get("accepted", {}).get("data")
            lost = None
            if not accepted and state != "NotStarted":
                if current.attempt == "A1" or (step and not available):
                    lost = "scratch" if available else "step-1"
                else:
                    lost = "step-2" if agent == "A" else "B-done"
            hold = current.owner.get("hold", {}).get("data", {}).get("reason")
            if accepted:
                action = "done"
            elif storage_blocked(used) and (current.removed() or hold == "budget"):
                action = "hold budget"
            elif pending or state == "Unknown":
                action = "observe" if state == "Live" else "reconcile " + current.attempt
            elif state == "NotStarted":
                action = "review refusal"
            elif agent == "B" or current.attempt == "A2":
                action = "review result"
            elif step and not available:
                action = "quarantine"
            elif reason := self.blocker(events):
                action = "hold " + reason
            else:
                action = "request authority"
            left = allowance(used, terminal)
            effects = ["external-1"] if "send-intent" in first.owner else []
            journal_bytes = sum(len(encode(e)) + 1 for e in events if e["attempt"][0] == agent)
            storage = left["storage_bytes"] if measured else None
            if storage is not None:
                storage = max(0, storage)
            if not measured:
                used["checkpoint_bytes"] = None
            cpu = None if used.get("invalid_usage") else max(0, left["cpu_s"])
            report[agent] = dict(state=state, last_step=step, possible_loss=lost, next=action,
                                 reservations=pending, external=effects, account=used,
                                 journal_bytes=journal_bytes, accepted=accepted,
                                 remaining=dict(wall_s=max(0, used["deadline"] - used["at"]),
                                                cpu_s=cpu,
                                                storage_bytes=storage,
                                                stdout_bytes=max(0, left["stdout_bytes"]),
                                                stderr_bytes=max(0, left["stderr_bytes"])))
        return report
