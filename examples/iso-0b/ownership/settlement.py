"""The observer owns the charge. Model only the evidence a pipe cannot supply."""

from collections import Counter, defaultdict

from peers import A, B, READY, START, append, line, read


REFUSED = START + [["model", "refused", A]]
RECEIPTS = {
    "helpers": [0, 0],                 # descendants, helpers
    "usage": [9, 2**29, 6, "final"],   # cumulative CPU including cleanup, memory peak, tasks
    "mounts": [0, 24],                 # mounts, owned bytes
    "removed": [24],
    "streams": [9, 0, "complete"],     # stdout, stderr
}


def status(rows):
    """Read only. A later claim cannot fill an observation gap."""
    positions = defaultdict(list)
    for i, row in enumerate(rows):
        positions[line(row)].append(i)

    def index(*event):
        hits = positions[line(event)]
        return hits[0] if len(hits) == 1 else -1

    def receipt(kind):
        if ["gap", kind, A] in rows:
            return -1
        return index("model", kind, A, *RECEIPTS[kind])

    def ordered(*indices):
        return all(a < b for a, b in zip((-1, *indices), indices))

    def action(op):
        return index("intent", op, A), index("request", op, "observer", A)

    def single(kind):
        return next((row for row in rows if row[0] == kind), [kind, None])

    refusal = line(rows[:len(REFUSED)]) == line(REFUSED) and not any(
        row[0] in ("dispatch", "entry") for row in rows)
    caller = single("stop-intent")[1]
    bound = (line(rows[:len(READY)]) == line(READY) and caller in ("R2", "R3")
             and ordered(index("proof", caller, "C1", A), index("stop-intent", caller, A)))
    exit_code = next((row[2] for row in rows if row[:2] == ["wait", A]), None)
    stopped = bound and ordered(index("stop-intent", caller, A),
                                index("request", "stop", caller, A),
                                index("received", "C1", caller, A),
                                index("application", A, "m1", ["stop"]), index("wait", A, 0),
                                index("reply", caller, "stopped"), index("wait", caller, 0),
                                index("model", "cleanup", A, 2))
    empty = stopped and ordered(index("model", "cleanup", A, 2), receipt("helpers"))
    reclaim = empty and ordered(receipt("helpers"), receipt("mounts"))
    removed = reclaim and ordered(receipt("mounts"), *action("remove"), receipt("removed"))
    complete = removed and ordered(receipt("helpers"), receipt("usage"), receipt("mounts"),
                                   receipt("removed"), receipt("streams"))
    release = refusal or complete
    state = "NotStarted" if refusal else "Confirmed"
    last = index("model", "refused", A) if refusal else receipt("streams")
    released = release and ordered(last, *action("release"), index("model", "released", A, state))

    gap = single("gap")[1]
    if not released and gap is None:
        gap = "client-detached" if ["detached"] in rows else "observer"
    requests = Counter(row[1] for row in rows if row[0] == "request")
    checks = [row for row in rows if row[0] in ("before", "after") and row[1] == B]
    running = any(row[:2] == ["model", "running"] for row in rows)
    spent = sum(row[3] for row in rows if row[:2] in (["model", "running"], ["model", "cleanup"]))
    return dict(state=state if released else "Unknown", gap=gap,
                next="done" if released else "observe" if gap == "client-detached" else "reconcile",
                authorized_stop=bound, leader_exit=exit_code, group_empty=empty,
                reclaimable=reclaim, removed=removed, release_allowed=release,
                outstanding=[] if released else ["hold-A1"], deadline_s=rows[0][1]["deadline_s"],
                cpu_s=spent, workspace_bytes=24 if running and not removed else 0,
                native_costs="unknown", witnesses=len(checks),
                requests={op: requests[op] for op in ("stop", "remove", "release", "redispatch",
                                                       "retry", "provider")},
                applications=sum(row[0] == "application" for row in rows),
                decoy_actions=sum(len(row[3]) for row in checks))


def settle(book):
    """Only the observer writes here. Never repeat an intent, including one missing a reply."""
    rows = read(book)
    view = status(rows)
    if view["release_allowed"]:
        operation = "release"
    elif view["reclaimable"]:
        operation = "remove"
    else:
        return
    if any(row[:2] == ["intent", operation] for row in rows):
        return
    append(book, "intent", operation, A)
    append(book, "request", operation, "observer", A)
    if operation == "release":
        state = "NotStarted" if rows == REFUSED else "Confirmed"
        append(book, "model", "released", A, state)
    return operation


def model_cleanup(book, missing):
    """Only the live fixture supplies these synthetic observations, never cold recovery."""
    def observe(kind):
        if missing == kind:
            append(book, "gap", kind, A)
        # Even an otherwise identical success arriving after the gap is stale.
        append(book, "model", kind, A, *RECEIPTS[kind])

    observe("helpers")
    if status(read(book))["group_empty"]:
        observe("usage")
        observe("mounts")
    if settle(book) == "remove":
        observe("removed")
    observe("streams")
    settle(book)
