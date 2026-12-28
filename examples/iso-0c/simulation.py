"""Small integer model for synthetic counterexamples. No host evidence reader."""

from dataclasses import asdict, dataclass

import check


STREAMS = ("stdout_bytes", "stderr_bytes")
PEAKS = ("memory_bytes", "processes", "scratch_bytes")


@dataclass(frozen=True)
class Interval:
    """Disjoint intervals, each with aggregate simultaneous peaks and raw increments."""

    wall_ms: int
    cpu_us: int
    memory_bytes: int
    processes: int
    scratch_bytes: int
    stdout_bytes: int
    stderr_bytes: int


@dataclass(frozen=True)
class Final:
    kind: str
    subject: dict
    witness: str
    usage: dict
    guest: dict | None
    members: tuple
    writable: tuple
    retained_peaks: tuple
    bounded_queues: tuple
    complete_streams: tuple
    reaped: bool
    empty: bool
    mounts_released: bool
    storage_clear: bool


def subject(matrix, name):
    """Single fixed synthetic intent. Its identity is independent of the receipt."""
    row = matrix["rows"][name]
    return {"attempt": "A/1", "boundary": "leaf/1", "row": name,
            "backend": row["expected_backend"], "policy": check.digest(matrix["policy"]),
            "configuration": check.digest(row)}


def capture(seen, held, complete):
    kept = min(seen, held, check.STREAM_CAP)
    return {"produced": seen if complete else None, "seen": seen,
            "kept": kept, "truncated": seen > kept or not complete}


def same_inventory(items, required):
    # The fixed inventory has unique entries. Delivery order can vary.
    return (type(items) is tuple and len(items) == len(required)
            and all(item in items for item in required))


def simulate(matrix, name, prepare, first, second, cleanup, final, *,
             loss=None, exit_code=0, extra_member=False, external_cache=False):
    """Replay one possible dispatch. All dimensions are synthetic, including final."""
    held = check.validate(matrix)["policy"]["held"]
    check.require(name in check.ROWS, "unknown row")
    check.require(loss in (None, "before-receipt", "between", "during-second"),
                  f"{name} unknown cut. Check when the owner disappeared.")
    check.require(type(exit_code) is int and 0 <= exit_code <= 255,
                  f"{name} bad exit. Check the command status.")
    check.require(final is None or (type(final) is Final and final.kind == "simulation"),
                  f"{name} simulation only. Check final receipt provenance.")
    if final is not None:
        check.require(type(final.usage) is dict,
                      f"{name} missing final usage. Check all seven terminal counters.")
        for field, keys in (("retained_peaks", PEAKS), ("bounded_queues", STREAMS),
                            ("complete_streams", STREAMS)):
            items = getattr(final, field)
            check.require(type(items) is tuple and all(key in keys for key in items)
                          and len(set(items)) == len(items),
                          f"{name} invalid {field}. Check unique entries against {keys}.")
    gaps = []

    def fail(control, reason, follow):
        finding = (name, control, reason, follow)
        if finding not in gaps:
            gaps.append(finding)

    # Continue accounting through closure even on overrun. Equality exhausts
    # CPU but an exactly full, closed stream is still complete.
    usage = {key: 0 for key in ("wall_ms", "cpu_us", *PEAKS, *STREAMS)}
    command_ms = 0
    steps = 0
    cutoff = held["wall_ms"] - check.RESERVE_MS

    def charge(phase, interval):
        check.require(type(interval) is Interval,
                      f"{name} {phase} needs a complete Interval. Check all seven counters.")
        for key, value in asdict(interval).items():
            check.require(type(value) is int and 0 <= value < 2**63,
                          f"{name} {phase} invalid {key}. Check the raw interval counter.")
            if key in PEAKS:
                usage[key] = max(usage[key], value)
            else:
                usage[key] += value

        if usage["cpu_us"] >= 1000 * held["cpu_ms"]:
            fail("cpu_ms", "cumulative CPU exhausted",
                 "Reconcile the first crossing, stop latency and final cumulative CPU.")
        if usage["wall_ms"] > held["wall_ms"] or (phase != "cleanup" and usage["wall_ms"] >= cutoff):
            fail("wall_ms", "phase deadline or cleanup reserve reached",
                 "Compare stop and disposal times with the original phase deadline.")
        for key in (*PEAKS, *STREAMS):
            if usage[key] > held[key]:
                follow = ("Compare the peak and any limit hits with the held cap." if key in PEAKS
                          else "Reconcile raw writer counts, retained bytes and truncation.")
                fail(key, f"observed {usage[key]} exceeds {held[key]}", follow)

    charge("prepare", prepare)
    if loss == "before-receipt":
        fail("teardown", "possible dispatch before start receipt",
             "Reconcile durable intent against independent launch and wait records.")
    for phase, step in (("first", first), ("second", second)):
        if gaps:
            break
        steps += 1
        charge(phase, step)
        command_ms += step.wall_ms
        if command_ms >= matrix["policy"]["command_ms"]:
            fail("wall_ms", "shared command deadline reached",
                 "Check elapsed time from the first command through the last admitted child.")
        if (steps == 1 and loss == "between") or (steps == 2 and loss == "during-second"):
            fail("teardown", "lost owner with work outstanding",
                 "Check independent closure of admission, last entry and final charges.")

    command = "unknown" if gaps else f"exit {exit_code}"
    if not gaps and exit_code:
        fail("command", f"unexpected command exit {exit_code}",
             "Compare the job exit and streams with the frozen fixture.")
    # A stop request occurs after every exit, refusal of further work or loss.
    # It provides no evidence about which tasks are still alive.
    stop_at_ms = usage["wall_ms"]
    charge("cleanup", cleanup)

    # A bad command can still have fully witnessed cleanup. Only evidence
    # collected independently of the owner can settle the reservation.
    prior = len(gaps)
    wanted = subject(matrix, name)
    bound = (final is not None and final.subject == wanted and final.witness == "outside")
    if not bound:
        fail("teardown", "missing or mismatched independent receipt",
             "Match the outside witness, attempt, boundary, backend and policy to the intent.")
    else:
        if wanted["backend"] != "bwrap":
            if final.guest != {"subject": wanted, "boot": "G/1", "state": "reconciled"}:
                fail("teardown", "missing or stale guest account",
                     "Reconcile the original guest boot and terminal counters with the host.")
        elif final.guest is not None:
            fail("teardown", "unexpected guest for same-kernel row",
                 "Verify the selected backend and same-kernel namespace identity.")

        expected = ("launcher", "worker", "helper") + (("early",) if extra_member else ())
        if not same_inventory(final.members, expected):
            fail("processes", "unaccounted helper or descendant",
                 "Match all member identities to launch and exit records from the first helper.")
        paths = ("staging", "private", "logs", "tmp") + (("cache",) if external_cache else ())
        if not same_inventory(final.writable, paths):
            fail("scratch_bytes", "unbounded private path",
                 "Map every writable path including caches to a covered quota.")

        for key in PEAKS:
            if key not in final.retained_peaks:
                fail(key, "lost high-water evidence",
                     "Recover the unreset peak for the same boundary and interval.")
        for key, observed in usage.items():
            counter = final.usage.get(key)
            if type(counter) is not int or counter != observed:
                fail("cpu_ms" if key == "cpu_us" else key, "lost or contradictory final counter",
                     f"Compare the original final {key} counter with the full interval ledger.")
        check.require(final.usage.keys() <= usage.keys(),
                      f"{name} unexpected counter. Check the terminal usage schema.")
        for key, follow in (
            ("reaped", "Collect terminal waits for direct and adopted children."),
            ("empty", "Reconcile surviving members and VM references on the original boundary."),
            ("mounts_released", "Verify mount, namespace and FUSE release."),
            ("storage_clear", "Recheck private storage, open files and deferred disposal."),
        ):
            if getattr(final, key) is not True:
                fail("teardown", f"no independent proof of {key}", follow)

    streams = {}
    for key in STREAMS:
        closed = bound and key in final.complete_streams
        complete = closed and type(final.usage.get(key)) is int and final.usage[key] == usage[key]
        if not closed:
            fail(key, "missing writer closure",
                 "Match each original writer's sequence and final byte count to EOF.")
        if not bound or key not in final.bounded_queues:
            fail(key, "no queue bound",
                 "Check the byte capacity and overflow policy of every relay queue.")
        streams[key] = capture(usage[key], held[key], complete)

    confirmed = len(gaps) == prior
    return {
        "result": "HOLD" if gaps else "SIMULATED_COMPLETE",
        "dispatch": "possible" if loss == "before-receipt" else "observed",
        "command": command, "steps": steps, "stop_request_ms": stop_at_ms,
        "usage": usage, "streams": streams,
        "cleanup": "Confirmed" if confirmed else "Unknown",
        "charge": "settled" if confirmed else "reserved", "retry": False, "gaps": gaps,
    }
