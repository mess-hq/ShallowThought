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
    stdout_bytes: int = 0
    stderr_bytes: int = 0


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


def simulate(matrix, name, prepare, first, second, cleanup, final, *,
             loss=None, exit_code=0, extra_member=False, external_cache=False):
    """Replay one possible dispatch. All dimensions are synthetic, including final."""
    held = check.policy(matrix["policy"])
    check.require(name in check.ROWS, "unknown row")
    check.require(loss in (None, "before-receipt", "between", "during-second"), "unknown cut")
    check.require(type(exit_code) is int and 0 <= exit_code <= 255, "bad exit")
    check.require(final is None or (type(final) is Final and final.kind == "simulation"),
                  "simulation only")
    if final is not None:
        check.require(type(final.usage) is dict, "missing final usage")
        for items, keys in ((final.retained_peaks, PEAKS),
                            (final.bounded_queues, STREAMS), (final.complete_streams, STREAMS)):
            check.require(type(items) is tuple and all(key in keys for key in items)
                          and len(set(items)) == len(items), "bad coverage list")
    gaps = []

    def fail(control, reason):
        entry = check.expand(matrix, name, control)
        finding = (name, control, reason, entry["next"])
        if finding not in gaps:
            gaps.append(finding)

    # Continue accounting through closure even on overrun. Equality exhausts
    # CPU but an exactly full, closed stream is still complete.
    usage = {key: 0 for key in ("wall_ms", "cpu_us", *PEAKS, *STREAMS)}
    command_ms = 0
    steps = 0
    cutoff = held["wall_ms"] - check.RESERVE_MS

    def charge(interval, *, retiring=False):
        for key, value in asdict(interval).items():
            check.require(type(value) is int and 0 <= value < 2**63, f"invalid {key}")
            if key in PEAKS:
                usage[key] = max(usage[key], value)
            else:
                usage[key] += value

        if usage["cpu_us"] >= 1000 * held["cpu_ms"]:
            fail("cpu_ms", "cumulative CPU exhausted")
        if usage["wall_ms"] > held["wall_ms"] or (not retiring and usage["wall_ms"] >= cutoff):
            fail("wall_ms", "phase deadline or cleanup reserve reached")
        for key in (*PEAKS, *STREAMS):
            if usage[key] > held[key]:
                fail(key, f"observed {usage[key]} exceeds {held[key]}")

    charge(prepare)
    if loss == "before-receipt":
        fail("teardown", "possible dispatch before start receipt")
    for step in (first, second):
        if gaps:
            break
        steps += 1
        charge(step)
        command_ms += step.wall_ms
        if command_ms >= matrix["policy"]["command_ms"]:
            fail("wall_ms", "shared command deadline reached")
        if (steps == 1 and loss == "between") or (steps == 2 and loss == "during-second"):
            fail("teardown", "lost owner with work outstanding")

    command = "unknown" if gaps else f"exit {exit_code}"
    if not gaps and exit_code:
        fail("teardown", "unexpected command exit")
    # A stop request occurs after every exit, refusal of further work or loss.
    # It provides no evidence about which tasks are still alive.
    stop_at_ms = usage["wall_ms"]
    charge(cleanup, retiring=True)

    # A bad command can still have fully witnessed cleanup. Only evidence
    # collected independently of the owner can settle the reservation.
    prior = len(gaps)
    wanted = subject(matrix, name)
    bound = (final is not None and final.subject == wanted and final.witness == "outside")
    if not bound:
        fail("teardown", "missing or mismatched independent receipt")
    else:
        if wanted["backend"] != "bwrap":
            if final.guest != {"subject": wanted, "boot": "G/1", "state": "reconciled"}:
                fail("teardown", "missing or stale guest account")
        elif final.guest is not None:
            fail("teardown", "unexpected guest for same-kernel row")

        expected = ("launcher", "worker", "helper") + (("early",) if extra_member else ())
        if final.members != expected:
            fail("processes", "unaccounted helper or descendant")
        paths = ("staging", "private", "logs", "tmp") + (("cache",) if external_cache else ())
        if final.writable != paths:
            fail("scratch_bytes", "unbounded private path")

        for key in PEAKS:
            if key not in final.retained_peaks:
                fail(key, "lost high-water evidence")
        for key, observed in usage.items():
            counter = final.usage.get(key)
            if type(counter) is not int or counter != observed:
                fail("cpu_ms" if key == "cpu_us" else key, "lost or contradictory final counter")
        check.require(final.usage.keys() <= usage.keys(), "unexpected counter")
        for key in ("reaped", "empty", "mounts_released", "storage_clear"):
            if getattr(final, key) is not True:
                fail("teardown", f"no independent proof of {key}")

    streams = {}
    for key in STREAMS:
        complete = (bound and key in final.complete_streams
                    and type(final.usage.get(key)) is int and final.usage[key] == usage[key])
        if not complete:
            fail(key, "missing writer closure")
        if not bound or key not in final.bounded_queues:
            fail(key, "no queue bound")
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
