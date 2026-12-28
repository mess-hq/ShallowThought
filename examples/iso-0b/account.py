"""Charge observations over the entire assignment, including staging and teardown."""

from journal import FIXTURE, LIMIT, require
from receipts import Receipts


def totals(events, agent):
    cpu = memory = tasks = stdout = stderr = work = removed = restored = retained = other = 0
    # Keep the entire journal allowance available, including space for cleanup.
    peak = LIMIT["journal_bytes"]
    # Only the original owner freeze establishes the clock for this assignment.
    deadline = next(e["data"]["deadline"] for e in events if e["source"] == "owner"
                    and e["attempt"] == agent + "1" and e["event"] == "freeze")
    require(deadline == LIMIT["wall_s"], "changed deadline")
    invalid = {}

    def byte_count(value):
        if type(value) is int and value >= 0:
            return value
        # Keep known charges, but withhold any allowance even if the next reading is valid.
        invalid["invalid_storage"] = True
        return 0

    def retention(value):
        count = byte_count(value)
        if count > LIMIT["checkpoint_bytes"]:
            invalid["invalid_storage"] = True
        return count

    for attempt in (("A1", "A2") if agent == "A" else ("B1",)):
        receipts = Receipts(events, attempt)
        if not receipts.valid_usage:
            invalid["invalid_usage"] = True
        # Entry and the draft receipt share one writer. A torn pair leaves the
        # workspace charge unknown even when a later pressure reading succeeds.
        if (attempt == "A1" and "entry" in receipts.observer
                and receipts.when("scratch-write") != receipts.when("entry") + 1):
            invalid["invalid_storage"] = True
        for charge in receipts.charges:
            cpu += charge["cpu_s"]
            memory = max(memory, charge["peak_bytes"])
            tasks = max(tasks, charge["tasks"])
    for index, e in enumerate(events):
        if e["attempt"][0] != agent:
            continue
        kind, data = e["event"], e["data"]
        if e["source"] != "observer":
            continue
        if kind == "capture":
            stdout += len(data["stdout"].encode())
            stderr += len(data["stderr"].encode())
        elif kind == "staged":
            inputs = sum(byte_count(f.get("bytes")) for f in data["inputs"].values())
            work += inputs + byte_count(data["scratch"]["sentinel"].get("bytes"))
            if e["attempt"] == "A2":
                restored += inputs
        elif kind == "scratch-write":
            work += byte_count(data.get("bytes"))
        elif kind == "removed":
            # Only a matching removal can discharge the one active workspace.
            count = byte_count(data.get("bytes"))
            if count != work or not Receipts(events[:index + 1], e["attempt"]).removed():
                invalid["invalid_storage"] = True
                continue
            work -= count
            removed += count
        elif kind == "checkpoint-size":
            retained = retention(data.get("bytes"))
        elif kind == "disk-pressure":
            if agent == "A":
                # An interrupted write can precede a decrease. Charge its bytes
                # against the outgoing level before installing the new reading.
                retained = retention(data.get("checkpoint_bytes"))
                peak = max(peak, LIMIT["journal_bytes"] + work + retained + other)
            other = byte_count(data.get("bytes"))
        peak = max(peak, LIMIT["journal_bytes"] + work + retained + other)
    return dict(deadline=deadline, at=events[-1]["t"], cpu_s=cpu, memory_bytes=memory,
                tasks=tasks, stdout_bytes=stdout, stderr_bytes=stderr, workspace_bytes=work,
                removed_bytes=removed, restored_bytes=restored, checkpoint_bytes=retained,
                other_bytes=other, storage_peak=peak, **invalid)


def storage_left(used):
    return (LIMIT["storage_bytes"] - LIMIT["journal_bytes"] - used["checkpoint_bytes"]
            - used["workspace_bytes"] - used["other_bytes"])


def storage_blocked(used):
    return used.get("invalid_storage", False) or used["storage_peak"] > LIMIT["storage_bytes"]


def allowance(used, attempt):
    # Memory and task caps are simultaneous peaks, unlike CPU and stream totals.
    result = {k: LIMIT[k] - used[k] for k in ("cpu_s", "stdout_bytes", "stderr_bytes")}
    deadline = used["deadline"]
    end = min(used["at"] + FIXTURE["command_s"][attempt], deadline - LIMIT["cleanup_s"])
    result.update(deadline=deadline, command_end=end, memory_bytes=LIMIT["memory_bytes"],
                  tasks=LIMIT["tasks"],
                  storage_bytes=None if used.get("invalid_storage") else storage_left(used))
    return result


def fits(used, attempt):
    left = allowance(used, attempt)
    # Fresh files, output, observed CPU including teardown, and command duration.
    need = {"A1": (24, 9, 9, 7), "A2": (20, 16, 4, 3), "B1": (13, 9, 4, 30)}
    storage, output, cpu, duration = need[attempt]
    return (not used.get("invalid_usage") and not storage_blocked(used)
            and left["command_end"] >= used["at"] + duration and left["cpu_s"] >= cpu
            and left["stderr_bytes"] > 0
            and left["stdout_bytes"] >= output and left["storage_bytes"] >= storage
            and used["memory_bytes"] <= LIMIT["memory_bytes"] and used["tasks"] <= LIMIT["tasks"]
            and used["checkpoint_bytes"] <= LIMIT["checkpoint_bytes"])


def checked(used):
    require(not used.get("invalid_usage"), "invalid usage")
    require(not storage_blocked(used), "invalid storage")
    for field in ("cpu_s", "memory_bytes", "tasks", "stdout_bytes", "stderr_bytes",
                  "checkpoint_bytes"):
        require(0 <= used[field] <= LIMIT[field], "charge out of bounds")
    require(used["workspace_bytes"] >= 0 and used["at"] <= used["deadline"], "outside phase")
