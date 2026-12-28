"""A durable commit names exactly one already published private generation."""

import os

from account import checked, storage_left, totals
from journal import FIXTURE, LIMIT, Full, digest, encode, private_dir, read_file, require, sync_dir


class Interrupted(Exception):
    """Injected cut at a specific completed operation."""


def commits(events):
    return [e["data"] for e in events if e["source"] == "owner"
            and e["attempt"] == "A1" and e["event"] == "commit"]


def proposals(events):
    return [(i, e["data"]["manifest"]) for i, e in enumerate(events)
            if e["source"] == "owner" and e["attempt"] == "A1" and e["event"] == "approve"]


def manifest(events):
    frozen = events[0]["data"]
    history = commits(events)
    progress = FIXTURE["progress"].encode()
    return dict(contract=FIXTURE["schema"], assignment=frozen["assignment"], source="A1",
                frozen=digest(encode(frozen)), baseline=frozen["baseline"], step=1,
                generation=len(history) + 1, parent=history[-1]["digest"] if history else None,
                length=len(progress), sha256=digest(progress), account=totals(events, "A"))


def size(store):
    private_dir(store)
    total = 0
    for folder in store.iterdir():
        private_dir(folder)
        for path in folder.iterdir():
            total += len(read_file(path, LIMIT["checkpoint_bytes"] - total))
    return total


def charged(book, rows):
    # Account for bytes left by a cut even when no observer had time to journal them.
    used = totals(rows, "A")
    used["checkpoint_bytes"] = size(book.store)
    used["storage_peak"] = max(used["storage_peak"], LIMIT["storage_bytes"] - storage_left(used))
    return used


def reconcile(book):
    """Capture current retention before cleanup can lower the observed peak."""
    recorded = totals(book.events(), "A")["checkpoint_bytes"]
    measured = size(book.store)
    if recorded != measured:
        book.record("observer", "A1", "checkpoint-size", bytes=measured)


def check_inventory(book, rows, generation):
    # Only the next approved publication can be left over. Never restore its files.
    size(book.store)
    committed = {str(i) for i in range(1, generation + 1)}
    names = {folder.name for folder in book.store.iterdir()}
    require(committed <= names, "missing generation")
    for name in committed:
        paths = {p.name for p in (book.store / name).iterdir()}
        require(paths == {"manifest", "progress"}, "unexpected checkpoint files")
    if names == committed:
        return

    orphan = generation + 1
    extra = names - committed
    require(extra in ({str(orphan)}, {f"stage-{orphan}"}), "unknown generation")
    proposal = book.last("A1", "approve")["manifest"]
    require(proposal["generation"] == orphan and proposal["parent"] == commits(rows)[-1]["digest"],
            "unapproved generation")
    folder = book.store / next(iter(extra))
    partial = folder.name.startswith("stage-")
    inputs = {"progress": FIXTURE["progress"].encode(), "manifest": encode(proposal)}
    present = {p.name for p in folder.iterdir()}
    require(present <= inputs.keys() and (partial or present == inputs.keys()), "orphan files")
    for name in present:
        data = read_file(folder / name, LIMIT["checkpoint_bytes"])
        require(inputs[name].startswith(data) if partial else data == inputs[name], "orphan drift")


def publish(book, cut=None):
    rows = book.events()
    # Approval precedes mkdir. Even an empty store can have an outstanding proposal.
    count = len(commits(rows))
    require(len(proposals(rows)) == count, "outstanding proposal")
    private_dir(book.store)
    require({p.name for p in book.store.iterdir()} == {str(i) for i in range(1, count + 1)},
            "unexpected inventory")
    info = manifest(rows)
    used = info["account"]
    checked(used)
    progress = FIXTURE["progress"].encode()
    metadata = encode(info)
    needed = len(progress) + len(metadata)
    if size(book.store) + needed > LIMIT["checkpoint_bytes"] or needed > storage_left(used):
        raise Full("storage")
    # Reserve all remaining publication records before the first private write.
    if book.size("A") + 4096 > LIMIT["journal_bytes"]:
        raise Full("journal")

    generation = info["generation"]
    staging = book.store / f"stage-{generation}"
    final = book.store / str(generation)
    require(not os.path.lexists(final), "generation already published")
    book.record("owner", "A1", "approve", manifest=info)

    def boundary(operation):
        book.record("observer", "A1", "filesystem", operation=operation)
        if cut == operation:
            raise Interrupted(cut)

    def write(name, data):
        with (staging / name).open("xb") as handle:
            os.fchmod(handle.fileno(), 0o600)
            if cut == "partial" and name == "progress":
                handle.write(data[:3])
                raise Interrupted(cut)
            handle.write(data)
            handle.flush()
            boundary("write-" + name)
            if cut == "sync-error" and name == "manifest":
                raise OSError("injected file sync failure")
            os.fsync(handle.fileno())
            boundary("sync-" + name)

    staging.mkdir(mode=0o700)
    boundary("mkdir")
    write("progress", progress)
    write("manifest", metadata)
    sync_dir(staging)
    boundary("sync-stage")
    staging.rename(final)
    boundary("rename")
    sync_dir(book.store)
    boundary("sync-parent")
    book.record("observer", "A1", "checkpoint-size", bytes=size(book.store))
    book.record("owner", "A1", "commit", generation=generation, digest=digest(metadata))
    if cut == "lost-ack":
        raise Interrupted(cut)
    book.record("owner", "A1", "ack", generation=generation)


def restore(book):
    # Ignore staged and published orphans. Never walk back from a damaged commit.
    rows = book.events()
    history = commits(rows)
    require(history, "no committed step")
    current = history[-1]
    generation = len(history)
    require(current["generation"] == generation, "stale commit")
    matches = [(i, item) for i, item in proposals(rows) if item["generation"] == generation]
    require(len(matches) == 1, "ambiguous approval")
    index, approved = matches[0]
    expected = manifest(rows[:index])
    require(encode(approved) == encode(expected), "approval drift")
    check_inventory(book, rows, generation)
    directory = book.store / str(generation)
    metadata = read_file(directory / "manifest", LIMIT["checkpoint_bytes"])
    require(digest(metadata) == current["digest"] and metadata == encode(expected), "manifest drift")
    progress = read_file(directory / "progress", LIMIT["checkpoint_bytes"] - len(metadata))
    require(len(progress) == expected["length"] and digest(progress) == expected["sha256"]
            and progress == FIXTURE["progress"].encode(), "bad progress")
    return progress
