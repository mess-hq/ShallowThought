"""Charge observations over the entire assignment, including staging and teardown."""

from journal import FIXTURE, LIMIT, observed_workspace_size, require
from receipts import Receipts


def totals(events, agent):
    cpu = memory = tasks = stdout = stderr = work = removed = restored = retained = other = 0
    # A receipt gap can leave more or fewer files than the outstanding charge.
    # Count their overlap with pressure without granting any cleanup credit.
    present = 0
    # Keep the entire journal allowance available, including space for cleanup.
    peak = LIMIT["journal_bytes"]
    # Only the original owner freeze establishes the clock for this assignment.
    deadline = next(e["data"]["deadline"] for e in events if e["source"] == "owner"
                    and e["attempt"] == agent + "1" and e["event"] == "freeze")
    require(deadline == LIMIT["wall_s"], "changed deadline")
    invalid = {}

    def byte_count(value, known=0):
        if type(value) is int and value >= 0:
            return value
        # Keep known charges, but withhold any allowance even if the next reading is valid.
        invalid["invalid_storage"] = True
        return known

    def inventory_bytes(files, names):
        if not isinstance(files, dict):
            invalid["invalid_storage"] = True
            return 0
        if files.keys() != names:
            invalid["invalid_storage"] = True
        return sum(byte_count(f.get("bytes") if isinstance(f, dict) else None)
                   for f in files.values())

    def retention(value):
        count = byte_count(value, retained)
        if count > LIMIT["checkpoint_bytes"]:
            invalid["invalid_storage"] = True
        return count

    def adjacent(index, offset, source, kind):
        # A launch or draft write holds the sequence through its receipt. A
        # delayed receipt cannot prove the workspace size during the gap.
        if not 0 <= index + offset < len(events):
            return False
        row = events[index + offset]
        return (row["source"] == source and row["event"] == kind
                and row["attempt"] == events[index]["attempt"])

    for attempt in (("A1", "A2") if agent == "A" else ("B1",)):
        receipts = Receipts(events, attempt)
        if not receipts.valid_usage:
            invalid["invalid_usage"] = True
        for charge in receipts.charges:
            cpu += charge["cpu_s"]
            memory = max(memory, charge["peak_bytes"])
            tasks = max(tasks, charge["tasks"])
    for index, e in enumerate(events):
        if e["attempt"][0] != agent:
            continue
        kind, data = e["event"], e["data"]
        if e["source"] == "action" and kind == "dispatch":
            applied = data.get("applied")
            if (type(applied) is not bool
                    or (applied and not adjacent(index, 1, "observer", "staged"))):
                invalid["invalid_storage"] = True
        if e["source"] != "observer":
            continue
        if (kind == "entry" and e["attempt"] == "A1"
                and not adjacent(index, 1, "observer", "scratch-write")):
            invalid["invalid_storage"] = True
        if kind == "capture":
            stdout += len(data["stdout"].encode())
            stderr += len(data["stderr"].encode())
            continue
        if kind in ("staged", "scratch-write"):
            if kind == "staged":
                names = {"seed", "progress"} if e["attempt"] == "A2" else {"seed"}
                inputs = inventory_bytes(data.get("inputs"), names)
                count = inputs + inventory_bytes(data.get("scratch"), {"sentinel"})
                if e["attempt"] == "A2":
                    restored += inputs
                fresh = (adjacent(index, -1, "action", "dispatch")
                         and events[index - 1]["data"].get("applied") is True)
            else:
                count = byte_count(data.get("bytes"))
                fresh = adjacent(index, -1, "observer", "entry") and e["attempt"] == "A1"
            work += count
            if not fresh:
                # Delivery of an old receipt does not create more files.
                invalid["invalid_storage"] = True
                continue
            present += count
        elif kind == "reclaimable":
            # This inventory precedes removal even when pressure never changed
            # between an interrupted write and the end of the attempt.
            measured = byte_count(data.get("owned"), present)
            if not Receipts(events[:index + 1], e["attempt"]).reclaimable():
                continue
            present = measured
            if present != work:
                invalid["invalid_storage"] = True
        elif kind == "removed":
            # Only a matching removal can discharge the one active workspace.
            count = byte_count(data.get("bytes"))
            if not Receipts(events[:index + 1], e["attempt"]).removed():
                invalid["invalid_storage"] = True
                continue
            present = 0
            if count != work:
                invalid["invalid_storage"] = True
                continue
            work -= count
            removed += count
        elif kind == "checkpoint-size":
            retained = retention(data.get("bytes"))
        elif kind == "disk-pressure":
            # Keep measured overlap distinct from the receipts that authorize
            # removal. Both pressure levels shared this inventory at the change.
            present = byte_count(data.get("workspace_bytes"), present)
            if present != work:
                invalid["invalid_storage"] = True
            if agent == "A":
                retained = retention(data.get("checkpoint_bytes"))
            peak = max(peak, LIMIT["journal_bytes"] + present + retained + other)
            other = byte_count(data.get("bytes"), other)
        else:
            continue
        peak = max(peak, LIMIT["journal_bytes"] + present + retained + other)
    return dict(deadline=deadline, at=events[-1]["t"], cpu_s=cpu, memory_bytes=memory,
                tasks=tasks, stdout_bytes=stdout, stderr_bytes=stderr, workspace_bytes=work,
                removed_bytes=removed, restored_bytes=restored, checkpoint_bytes=retained,
                other_bytes=other, storage_peak=peak, **invalid)


def include_workspace_peak(used, book, agent):
    # Live inspection can see an interrupted write or a removal before its
    # receipt. The outstanding workspace charge still requires proof to clear.
    present = observed_workspace_size(book.work, agent)
    if present is None:
        used["invalid_storage"] = True
        return
    occupied = LIMIT["journal_bytes"] + present + used["checkpoint_bytes"] + used["other_bytes"]
    used["storage_peak"] = max(used["storage_peak"], occupied)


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
