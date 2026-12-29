"""Pure decisions over observations so far. No schedule, process handles or effects."""

from collections import Counter, defaultdict

from peers import A, B, H, STREAMS, line, require

FILE, TREE, OWNER = "f1", "tree-A1", "observer"
LIMITS = dict(workers=2, retries=0, continuations=1, wall_s=60, cleanup_s=10, cpu_s=30,
              memory_bytes=2**31, tasks=256, storage_bytes=2**33, stdout_bytes=4096,
              stderr_bytes=4096, checkpoint_bytes=4096, journal_bytes=65536)


def reservation(stream="stdout", cap=4096):
    require(stream in STREAMS and type(cap) is int and cap in (1, 2, 4096), "bad limits")
    require(stream == "stdout" or cap == 4096, "unsupported stream override")
    return ["reserve", dict(schema="iso-0b.3/1", run="synthetic-01", assignment="task-A",
                            attempt="A1", generation=1, leader=A, helper=H, sibling=B,
                            helper_stream=stream, file=FILE, workspace=TREE, observer=OWNER,
                            backend="pipe-double", reservation="hold-A1", policy="offline-only",
                            authority="retire-A1-only", deadline_s=60,
                            command_s=dict(A1=35, B1=35, A2=5), limits=dict(LIMITS, stdout_bytes=cap))]


def storage(rows):
    # One object, independent of path visibility and the number of handles to it.
    holders = []
    visible = None
    measured = peak = written = 0
    for row in rows:
        if row[:2] == ["file", FILE]:
            holders.extend(["observer-write", "observer-read"])
            visible = True
            measured = peak = written = row[2]
        elif row[:3] == ["spawn", H, FILE]:
            holders.append(H)
        elif row[:3] == ["close", OWNER, FILE]:
            holders.remove("observer-" + row[3])
        elif row[:2] == ["absent", FILE]:
            visible = False
        elif row[:3] == ["wrote", H, FILE]:
            written += row[3]
        elif row[:2] == ["inspect", FILE]:
            measured = row[2]
            peak = max(peak, measured)
        elif row == ["close", H, FILE] and H in holders:
            holders.remove(H)
    # H1 has the only writer and it is append-only. Its acknowledgement advances
    # the logical size before the observer can independently verify the new byte.
    logical = max(measured, written)
    usage = dict(visible=visible, holders=holders, live=logical if visible or holders else 0,
                 peak=max(peak, logical), written=written,
                 physical_growth=None, reclaimed_blocks=None)
    if logical > measured:
        usage["inferred_append_bytes"] = logical - measured
    return usage


def capture(rows, stream, shared, limit, lost):
    written = count = 0
    prefix = ""
    frames = []
    contract = [(A, "L" if stream == "stdout" else "E")]
    if stream == shared:
        contract.append((H, "H"))
    eof = leader_closed = False
    helper_closed = stream != shared
    for row in rows:
        if row[:2] == ["entry", A]:
            written += row[2 if stream == "stdout" else 3]
        elif row[:3] == ["wrote", H, FILE] and stream == shared:
            written += row[5]
        elif row[0] == "byte" and row[2] == stream:
            frames.append((row[1], row[4]))
            count += row[3]
            prefix += row[4]
        elif row[:2] == ["wait", A]:
            leader_closed = True
        elif row == ["close", H, stream]:
            helper_closed = True
        elif row == ["eof", stream]:
            eof = leader_closed and helper_closed and count == written
    eof = eof and stream + "-eof" not in lost
    truncated = count > limit
    complete = (eof and not truncated and count == written == len(prefix)
                and frames == contract and rows.count(["eof", stream]) == 1)
    return dict(written=written, read=count, kept=prefix, eof=eof, total=count if eof else None,
                truncated=truncated, complete=complete)


def assess(rows):
    """The next operation is a proposal for the original observer, never a capability."""
    header = rows[0][1]
    stream = header["helper_stream"]
    limits = header["limits"]
    require(line(rows[0]) == line(reservation(stream, limits["stdout_bytes"])), "changed binding")
    index = defaultdict(list)
    for n, row in enumerate(rows):
        index[line(row)].append(n)

    def at(*parts):
        hits = index[line(parts)]
        return hits[0] if len(hits) == 1 else -1

    def chain(*points):
        return all(left < right for left, right in zip((-1, *points), points))

    def action(op, after, receipt):
        return chain(after, at("intent", op, OWNER, A), at("request", op, OWNER, A), receipt)

    lost = [row[1] for row in rows if row[0] == "lost"]
    streams = {s: capture(rows, s, stream, limits[s + "_bytes"], lost) for s in STREAMS}
    lost.extend(s + "-truncated" for s in STREAMS if streams[s]["truncated"])
    file = storage(rows)
    start = at("intent", "launch", OWNER, A)
    waits = {}
    last_wait = -1
    for role, spawn, entry in ((A, at("spawn", A, *STREAMS), at("entry", A, 1, 1)),
                               (H, at("spawn", H, FILE, stream), at("entry", H, FILE, 24, 1))):
        results = [(n, row) for n, row in enumerate(rows) if row[:2] == ["wait", role]]
        if len(results) != 1 or "wait-" + role in lost:
            continue
        position, result = results[0]
        if (len(result) == 3 and type(result[2]) is int and -64 <= result[2] <= 255
                and chain(start, spawn, entry, at("permit", role, "exit"), position)):
            waits[role] = result[2]
            last_wait = max(last_wait, position)

    # A failed child can be reaped without permitting the observer to act.
    empty = len(waits) == 2
    failed = next((role for role, code in waits.items() if code), None)
    successful = empty and failed is None
    owned = at("owned", A, TREE, 0)
    mounts = at("model", "mounts", A, TREE, 0)
    accounted = (chain(at("file", FILE, 24, 1), at("close", OWNER, FILE, "write"),
                       at("fixture-intent", "unlink", FILE), at("absent", FILE, 24, 0),
                       at("permit", H, "write"), at("wrote", H, FILE, 1, stream, 1),
                       at("inspect", FILE, 25, 0, "+"), at("close", OWNER, FILE, "read"),
                       at("open", H, FILE, 25, 0),
                       at("close", H, FILE), at("wait", H, 0))
                 and file["live"] == 0 and file["peak"] == file["written"] == 25)
    ownership = successful and accounted and "ownership" not in lost and chain(last_wait, owned)
    clear = successful and "mounts" not in lost and chain(last_wait, mounts)
    removal = at("model", "removed", A, TREE, 0)
    removed = (ownership and clear and "removed" not in lost
               and action("remove", max(owned, mounts), removal))
    running = at("model", "running", A, 7, 2**29, 6)
    cleanup = at("model", "cleanup", A, 2)
    final = at("model", "usage", A, 9, 2**29, 6, "including-cleanup")
    usage = (successful and "usage" not in lost and chain(running, last_wait, cleanup, final)
             and removal < cleanup)
    outputs = all(s["complete"] for s in streams.values())
    ready = removed and usage and outputs
    last = max(removal, final, *(at("eof", s) for s in STREAMS))
    released = ready and action("release", last, at("model", "released", A, "hold-A1", "Confirmed"))

    def requested(op):
        return any(row[:2] == ["intent", op] for row in rows)

    block = None
    if failed:
        block = "exit-" + failed
    elif not empty:
        block = next("wait-" + role for role in (A, H) if role not in waits)
    elif not ownership:
        block = "ownership"
    elif not clear:
        block = "mounts"
    elif not removed and requested("remove"):
        block = "removed"
    elif removed and not outputs:
        missing = next(s for s in STREAMS if not streams[s]["complete"])
        block = missing + ("-truncated" if streams[missing]["truncated"] else "-eof")
    elif removed and not usage:
        block = "usage"
    elif ready and requested("release") and not released:
        block = "released"

    if released:
        next_step = "done"
    elif block:
        next_step = "reconcile" if failed or block in lost else "observe"
    else:
        next_step = "release" if ready else "remove"

    requests = Counter(row[1] for row in rows if row[0] == "request")
    probes = sum(at("probe", phase, B, "mB", []) >= 0 for phase in ("before", "after"))
    return dict(state="Confirmed" if released else "Unknown", next=next_step, blocked_by=block,
                lost=lost, waits=waits, group_empty=empty, storage=file, streams=streams,
                removed=removed, final_usage=usage, releases=int(released),
                outstanding=[] if released else ["hold-A1"], deadline_s=header["deadline_s"],
                modeled_cpu_s=7 * (running >= 0) + 2 * (cleanup >= 0), native_usage=None,
                requests={k: requests[k] for k in ("stop", "remove", "release", "A2",
                                                  "retry", "continuation", "provider")},
                sibling_probes=probes, sibling_actions=0 if probes == 2 else None)


def barrier(rows, name):
    view = assess(rows)
    fields = ("next", "blocked_by", "lost", "waits", "storage", "streams", "requests",
              "releases", "state", "outstanding", "modeled_cpu_s")
    return ["barrier", name, {key: view[key] for key in fields}]


def status(rows, *, interrupted=False):
    """Read-only reopen. Even a complete release receipt cannot stand in for the last witness."""
    view = assess(rows)
    view["observation_complete"] = not interrupted and view["sibling_probes"] == 2
    if not view["observation_complete"]:
        view["next"] = "reconcile"
        view["lost"].append("observer")
    return view
