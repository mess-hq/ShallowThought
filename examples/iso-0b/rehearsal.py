"""Deterministic schedules for simulated workers on real, disposable host files."""

import json
import tempfile
from pathlib import Path

import checkpoint
from doubles import Double
from journal import (
    FIXTURE_SHA, LIMIT, Full, Journal, create_file, digest, encode, read_file, require,
)
from owner import Owner


START = ("reused", "refused", "detached", "owner-before", "owner-after", "disappeared")
CUTS = ("mkdir", "partial", "write-progress", "sync-progress", "write-manifest", "sync-error",
        "sync-manifest", "sync-stage", "rename", "sync-parent", "lost-ack")
PROOF = ("exact-receipt", "stop-only", "leader-only", "group-only", "foreign-storage",
         "removal-lost", "usage-lost", "delivery-lost")
PROGRESS = ("bad-prefix", "journal-full", "disk-full", "interrupted-update", "changed-bytes",
            "wrong-baseline", "stale-generation", "foreign-checkpoint", "extra-file")
ADMISSION = ("no-authority", "wrong-authority", "expired", "cancelled", "cpu-spent", "intent-only",
             "cancel-at-dispatch", "expire-at-dispatch", "usage-at-dispatch", "dispatch-lost")
RESULT = ("success", "competing-ab", "competing-ba", "late-first", "late-last", "exit-first",
          "missing-exit", "truncated", "bad-exit", "corrupt-output", "late-output")
REFRESH = ("refresh-limit", "refresh-over")
CASES = START + CUTS + PROOF + PROGRESS + ADMISSION + RESULT + REFRESH
SAMPLES = (("reused", "msb-mac"), ("reused", "tokimo-ch"), ("success", "msb-mac"),
           ("delivery-lost", "tokimo-ch"), ("lost-ack", "tokimo-ch"))


def startup(book, case):
    root, runtime = book.root, Double(book)
    if case == "reused":
        Owner(root).start("A1", reply="lost")
        Owner(root).start("B1")
        runtime.lookup()
    else:
        Owner(root).start("B1")
        reply = {"refused": "refused", "owner-before": "pending", "exact-receipt": "lost"}
        Owner(root).start("A1", reply=reply.get(case, "received"))
    if case not in START:
        if case == "exact-receipt":
            runtime.receipt("A1")
        return
    if case == "disappeared":
        runtime.disappear()
    runtime.witness("before")
    runtime.observe("A1", "recovery", cause=case)
    for _ in range(2):
        # Reconstruct even the read-only view. A detach doesn't request a stop.
        if case in ("detached", "owner-after"):
            state = Owner(root).status()["A"]["state"]
            runtime.observe("A1", "inspection", state=state)
        else:
            Owner(root).retire("A1")
    runtime.witness("after")


def save(book, case):
    runtime = Double(book)
    runtime.enter("A1")
    runtime.capture("A1", 7, corrupt=case == "bad-prefix")
    runtime.usage("A1", 7)
    if case == "delivery-lost":
        Owner(book.root).provider()
    if case == "journal-full":
        # Use the actual byte limit, leaving room only to report the refusal.
        runtime.observe("A1", "occupied", padding="x" * (62000 - book.size("A")))
    if case == "disk-full":
        runtime.observe("A1", "disk-pressure",
                        bytes=LIMIT["storage_bytes"] - LIMIT["journal_bytes"] - 24)
    cut = case if case in CUTS else None
    if case in ("interrupted-update", "stale-generation", *REFRESH):
        Owner(book.root).checkpoint()
        if case != "stale-generation":
            cut = "rename"
    try:
        Owner(book.root).checkpoint(cut)
    except (checkpoint.Interrupted, OSError, Full, ValueError) as error:
        # Unexpected exceptions must fail the rehearsal, including real I/O errors.
        expected = {"sync-error": "injected file sync failure", "journal-full": "journal",
                    "disk-full": "storage", "bad-prefix": "unapproved prefix"}
        if str(error) != expected.get(case, cut):
            raise
        # The first owner sees only the durable prefix, before any post-cut writes.
        view = Owner(book.root).status()["A"]
        runtime.observe("A1", "interrupted", boundary=str(error))
        runtime.observe("A1", "inspection", step=view["last_step"],
                        retained=view["account"]["checkpoint_bytes"])
    if case in REFRESH:
        runtime = Double(Journal(book.root))
        room = (LIMIT["storage_bytes"] - LIMIT["journal_bytes"]
                - runtime.owned_bytes("A1") - checkpoint.size(book.store))
        runtime.observe("A1", "disk-pressure", bytes=room + int(case == "refresh-over"))
        runtime.observe("A1", "disk-pressure", bytes=0)


def retire_first(book, case):
    root, runtime = book.root, Double(book)
    runtime.witness("before")
    runtime.observe("A1", "recovery", cause="owner-loss")
    require(Owner(root).retire("A1") == "stop", "expected exact stop")
    if case in ("exact-receipt", "stop-only"):
        Owner(root).retire("A1")
    if case == "stop-only":
        return
    runtime.exit("A1", None, 8)
    if case in ("exact-receipt", "leader-only"):
        Owner(root).retire("A1")
    if case == "leader-only":
        return
    runtime.empty("A1")
    if case in ("exact-receipt", "group-only"):
        Owner(root).retire("A1")
    if case == "group-only":
        return
    if case == "usage-lost":
        runtime.observe("A1", "usage-lost", at=9)
    else:
        runtime.usage("A1", 23 if case == "cpu-spent" else 2, final=True, at=9)
    runtime.storage("A1", foreign=case == "foreign-storage")
    Owner(root).retire("A1", lose_reply=case == "removal-lost")
    runtime.witness("after")


def damage(book, case):
    directory = book.store / "1"
    path = directory / "manifest"
    if case == "changed-bytes":
        (directory / "progress").write_bytes(b"step-9\n")
    elif case == "extra-file":
        create_file(directory / "extra", b"x")
    elif case == "stale-generation":
        (book.store / "2" / "manifest").write_bytes(path.read_bytes())
    elif case in ("wrong-baseline", "foreign-checkpoint"):
        info = json.loads(path.read_bytes())
        if case == "wrong-baseline":
            info["baseline"] = digest(b"B\n")
        else:
            info.update(assignment="task-B", source="B1")
        path.write_bytes(encode(info))
    else:
        return
    Double(book).observe("A1", "checkpoint-size", bytes=checkpoint.size(book.store))


def requests(book, case):
    root, runtime = book.root, Double(book)
    damage(book, case)
    if case == "cancelled":
        runtime.observe("A1", "cancel")
    if case == "expired":
        finish(book, "B1", "success")
        runtime.observe("A1", "clock", at=60)

    def interrupt():
        if case == "intent-only":
            raise checkpoint.Interrupted("intent")
        if case == "cancel-at-dispatch":
            runtime.observe("A1", "cancel")
        if case == "expire-at-dispatch":
            finish(book, "B1", "success")
            runtime.observe("A1", "clock", at=50)
        if case == "usage-at-dispatch":
            runtime.observe("A1", "usage-lost")

    commit = book.last("A1", "commit")
    grant = dict(assignment="task-A", checkpoint=commit["digest"] if commit else None,
                 next_step=2, authority="synthetic-continuation")
    if case == "no-authority":
        grant = None
    elif case == "wrong-authority":
        grant["assignment"] = "task-B"
    first = "b" if case == "competing-ba" else "a"
    runtime.observe("A2", "authority", client=first, grant=grant)
    try:
        result = Owner(root).resume(grant, after_intent=interrupt,
                                    reply="lost" if case == "dispatch-lost" else "received")
    except checkpoint.Interrupted as error:
        runtime.observe("A2", "interrupted", boundary=str(error))
        result = "unknown"
    if case in ("competing-ab", "competing-ba", "intent-only", "dispatch-lost"):
        second = "a" if first == "b" else "b"
        runtime.observe("A2", "authority", client=second, grant=grant)
        require(Owner(root).resume(grant) == "duplicate", "duplicate admission")
    return grant, result == "dispatched" and case != "dispatch-lost"


def finish(book, attempt, case):
    runtime = Double(book)
    when = 12 if attempt == "A2" else 30
    if case == "late-output":
        when = book.last(attempt, "intent")["budget"]["command_end"] + 1
    runtime.enter(attempt)
    if case == "exit-first":
        runtime.exit(attempt, 0, when)
    runtime.capture(attempt, when, complete=case != "truncated", corrupt=case == "corrupt-output")
    runtime.usage(attempt, 3)
    if case not in ("exit-first", "missing-exit"):
        runtime.exit(attempt, 1 if case == "bad-exit" else 0, when)
    if case != "missing-exit":
        runtime.empty(attempt)
        runtime.storage(attempt)
        runtime.usage(attempt, 1, final=True, at=when + 1)
        Owner(book.root).retire(attempt)
    runtime.observe(attempt, "terminal-delivery")
    Owner(book.root).terminal(attempt)


def run(root, case, row="msb-mac"):
    require(case in CASES, "unknown schedule")
    book = Journal.create(root, row, case)
    startup(book, case)
    if case in START:
        return book
    save(book, case)
    if case in ("bad-prefix", "journal-full", "disk-full"):
        return book
    retire_first(book, case)
    grant, dispatched = requests(book, case)
    if dispatched:
        runtime = Double(book)
        if case == "late-first":
            runtime.observe("A1", "late-result", claim="complete")
            Owner(root).terminal("A1")
        finish(book, "A2", case)
        if case != "late-first":
            runtime.observe("A1", "late-result", claim="complete")
            Owner(root).terminal("A1")
        finish(book, "B1", "success")
        if book.last("A2", "accepted"):
            for _ in range(2):
                runtime.observe("A2", "terminal-delivery")
                require(Owner(root).terminal("A2") == "duplicate", "duplicate acceptance")
                runtime.observe("A2", "authority", client="a", grant=grant)
                require(Owner(root).resume(grant) == "duplicate", "duplicate dispatch")
    return book


def snapshot(book):
    # Export digests and sizes only, never arbitrary scratch, filesystem paths or metadata.
    result = {}
    for folder in book.store.iterdir():
        require(folder.name in ("1", "2", "stage-1", "stage-2"), "unexpected generation")
        result[folder.name] = {}
        for path in folder.iterdir():
            require(path.name in ("progress", "manifest", "extra"), "unexpected file")
            data = read_file(path, LIMIT["checkpoint_bytes"])
            result[folder.name][path.name] = dict(sha256=digest(data), bytes=len(data))
    return result


def export(book):
    start = book.plan("A")
    header = dict(schema="iso-0b/record/1", fixture=FIXTURE_SHA, case=start["case"],
                  configuration=start["configuration"], files="temporary", runtime="simulated",
                  provider="simulated", starts=0, physical_bytes=None, latency_ms=None)
    footer = dict(files=snapshot(book), status=Owner(book.root).status())
    return b"".join(encode(item) + b"\n" for item in (header, *book.events(), footer))


def sample(case, row):
    with tempfile.TemporaryDirectory() as temp:
        return export(run(Path(temp), case, row))
