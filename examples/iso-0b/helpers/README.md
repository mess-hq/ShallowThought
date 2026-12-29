# ISO.0b.3 · When may A1's reservation be released?

**Only at the final usage receipt in both principal runs.** By then the
original observer had reaped A1 and H1, drained both streams, checked
ownership and modeled mount release, and obtained a matching modeled
removal receipt. It could request release once. The charge actually settled
when the observer published the synced modeled release receipt.

**The strongest counterexample came after both EOFs.** A1 had exited 0.
The path was gone. The observer had read all of `LH` and `E` and closed
its own file handle. H1 answered on its private channel while holding the
only open descriptor for the **25-byte unlinked file**. Even after closing
that descriptor H1 answered another probe. At both barriers the observer
recorded zero removal requests and zero releases. It still needed H1's
direct wait.

This is an offline [#101](https://github.com/mess-hq/ShallowThought/issues/101)
experiment based on `416cd0612201504fd3ac16307c68c866c721f1a1`, the planning
revision. It replaces the modeled helper exit and stream completion in
[ISO.0b.2](../ownership/README.md) for **two registered members only**.
All five native paths remain **HOLD** with zero candidate starts across
`msb-mac`, `msb-linux`, `tokimo-mac`, `tokimo-ch` and `tokimo-bwrap`.

## Reproduce in a copy

Copy this directory to a private location on macOS or Linux with Python
3.11+ and its standard library. Run the focused suite from the copy.

```sh
python3 -B test_helpers.py
```

For standalone replay copy just [replay.py](replay.py) and [evidence/](evidence/)
to a fresh directory and run this command there.

```sh
python3 -IB replay.py
```

## What the observer measured

| Observation | Expected | [Clean](evidence/clean.jsonl) | [Surviving H1](evidence/survives.jsonl) |
| --- | --- | --- | --- |
| Wait order, both exit codes | H1 first in control only, both 0 | H1 0, A1 0 | A1 0, H1 0 |
| After A1 wait and available drain | Only a surviving writer delays EOF | Both EOFs | stderr EOF, stdout `L` then would block |
| H1's write relative to A1 wait | Before / after | Before | After |
| Original file before / after append | 24 / 25 bytes, zero links | 24 / 25, zero links | 24 / 25, zero links |
| H1 still responds after both EOFs | No / yes | Already reaped | Yes, 25 bytes, zero links |
| Final stdout / stderr | `LH` / `E`, no newlines | `LH` / `E` | `LH` / `E` |
| Live / peak / written after last close | 0 / 25 / 25 bytes | 0 / 25 / 25 | 0 / 25 / 25 |
| Modeled removals / releases | 1 / 1 | 1 / 1 | 1 / 1 |
| B1 probes / workload actions / fixture disposals | 2 / 0 / 1 | 2 / 0 / 1 | 2 / 0 / 1 |

1. The [observer](observer.py) exclusively creates and syncs a private
   journal outside scratch. The reservation binds the assignment, roles,
   generation, file, workspace, policy, original deadline and limits. A
   synced launch intent precedes staging. All [three children](peers.py)
   are direct children of the observer. H1 belongs to A1 before entry.
   B1 gets only its private control channels. Its two replies and disposal
   must match its private entry marker and show an empty action history.
2. A1 writes one byte to each workload pipe. The observer reads both before
   permitting H1 to write. It compares the single-link regular file with
   its separately opened read-only handle and H1's descriptor locally.
   Only H1 keeps a scratch writer. The observer checks identity again before the
   scheduled unlink and verifies an empty directory and zero links.
   This fixture event consumes no cleanup request.
3. The [driver](study.py) changes the exit order. In the surviving case a
   rule using only path absence and leader exit would first release at
   A1's wait, before H1 wrote either byte. H1 then appends `+` and emits
   `H`. The observer reads all 25 bytes through its original handle and closes
   its reader. H1 closes its output writer. After both EOFs H1 reports
   the size and link count from its own descriptor. Its close acknowledgement
   and subsequent liveness reply precede separate permission to exit.
   Neither report can substitute for the parent's wait.
4. The [decision](settlement.py) follows the [receipt order](../receipts.py).
   Once both waits and matched inventory and mount evidence exist, the
   observer can request modeled removal of the remaining workspace. A
   confirmed removal, complete output and final usage including cleanup
   permit release. Each modeled request follows its own synced intent.
   A closed or rebound journal, copied waits or a later reader cannot act.
   Fixture disposal and any forced waits follow the frozen decision.

## Controls and interruptions

| Control | Expected | Observed |
| --- | --- | --- |
| H1 inherits stderr instead | stdout EOF leaves stderr pending | `L` / `EH`, one release |
| Delay the last read until after H1's wait | Removal possible, release pending | Two waits, one stdout byte read of two written, removal confirmed. Release only after reading `H` and EOF |
| Predeclare stdout cap of 2 bytes | Exact fit complete | `LH` retained, two counted, one release |
| Predeclare stdout cap of 1 byte | Stop, truncate and hold | `L` retained, two counted, independent stderr `E`, both exit 0, removal confirmed, zero releases |
| Withhold H1 wait, ownership or mounts | Block removal | Zero removal requests in all three copies |
| Withhold either EOF or final usage | Permit removal, hold charge | Three confirmed removals, zero releases |
| Withhold removal receipt | A request cannot prove removal | One request, zero releases |
| Stall H1 after leader exit | Freeze uncertainty and reap | `Unknown`, charge held, only H1 forced during disposal |
| Interrupt on a failed direct wait | Retain the code and reconcile | Four signal exits and one positive exit, zero removals or releases |
| Interrupt after the append acknowledgement | Count the append once, pending inspection | All six schedules showed 25 live, peak and written bytes, one byte inferred |

The [tests](test_helpers.py) make six process records and seven explicit
loss copies. A missing read can be pending. A recorded loss survives even a
matching later success. The exports distinguish writer counts, observer
reads, retained prefixes and EOF. A lost EOF leaves the final total unknown.
No case authorizes A2, continuation, retry or a provider call.

After source disposal the independent checker consumes canonical JSON lines
in order. It derives the permitted actions and checks each barrier and final
status against its own state. It receives no schedule name or expected
disposition. Only after verification does the standalone command identify
the principal pair. Strict replay requires both the status and disposal
suffix. Invalid tails, altered identities, early EOF or release, omitted
waits, changed bytes, double-counted storage and repaired claims fail even
in interrupted replay.

### Two observations at interruption

When A1 or H1 exits unsuccessfully, its direct wait ends the journal.
Interrupted replay accepts a wait only for the member just permitted to
exit. It keeps the signed code in `waits` and identifies the failed member
in `blocked_by`.
The portable record accepts signal numbers encoded as −64 through −1
and exit codes 0 through 255. Both members can be reaped while cleanup
remains `Unknown` and the charge stays held. A nonzero wait always
requires reconciliation. Strict replay rejects this partial record, and
either mode rejects any later row.

After H1 acknowledges its one-byte append, the sole writer's append-only
handle implies a logical size of 25 bytes. Until the independent inspection,
`storage.inferred_append_bytes` is 1. The observer's last measurement was
24 bytes. The inspection verifies the original file, its 25 bytes and the
appended `+`, clearing the inference without counting it again. In all six
interruptions a separate test read confirmed 25 bytes on the unlinked file.
Neither reader received that test read. Inference cannot satisfy the
inspection required for removal.

### Reopened journals

| Durable journal prefixes reopened twice | Count | Reservation | B1 actions |
| --- | ---: | --- | --- |
| Before a release receipt, including a request alone | 625 | Held, `Unknown` | Unknown until both probes |
| Receipt through decision, before the second probe | 10 | Settled, `Confirmed` | Unknown |
| Receipt and final probe | 5 | Settled, `Confirmed` | Zero |

All **640** prefixes (310 process, 330 copied) returned incomplete observation
and required reconciliation without new authority. These include the six
append cuts. Five additional abnormal endings reopened twice after disposal.
All five retained the charge with B1 actions unknown. The preceding rows
matched the corresponding process prefixes byte for byte.

The suite also interrupted the live driver at all 15 post-release boundaries,
at a release request and with H1 holding scratch. Two further interruptions
through `run()` retained the committed bytes on the exception as
`frozen_journal`. They replayed twice after root disposal, before release
intent and after the receipt.
Both required reconciliation with B1's final actions still unknown.

Two failures at the end of disposal interrupted the return after the journal
and root were gone. Both exceptions retained the committed prefix. Replaying
each twice preserved one release for the surviving helper case and a held
charge for the truncated case. Both required reconciliation. In these cuts
the two probes already established zero B1 actions.

Three more runs delivered SIGINT to the test interpreter just after a real
journal sync, before the observer could update its in-memory copy. The
observer now defers SIGINT across append, sync and that update. After
disposal the frozen bytes matched the synced journal for the append
acknowledgement, H1's failed wait and the final B1 probe. The first two
kept the charge. The last preserved one release and zero B1 actions.

A failed release-intent sync issued no request. For the receipt itself,
the observer syncs a private copy of the journal with the receipt added.
Only an atomic replacement of the original journal publishes it. A failed
file sync or replacement leaves the request visible, with the charge held.
An error after publication, including a directory sync failure, preserves
the settled receipt under this process-interruption model.

On macOS with Python 3.12.16, 3.14.11 and 3.15.3 all 28 tests passed without
skips. Each run reaped 139 fixture children. The failure controls killed
one owned child at a time through its live handle. A1 and H1 in both
principal schedules gave four waits of −9. The SIGINT control repeated
the surviving H1 failure once. Closing H1's control input in the queued
case gave exit 1. Separately, only stalled H1 required forced teardown.
Three separate checker invocations tested two clean replays and a wrong
principal record. The real per-trial budget is 12 seconds including four
for cleanup. Children have independent alarms.

## What stays open

The [assignment limits](../fixture.json) remain in force in the model.
Each principal run retains the original 60 s deadline, 10 s cleanup reserve
and 30 CPU seconds. Modeled CPU is 7 + 2 seconds, with 512 MiB peak memory
and six tasks. Final journals used 6,063 / 6,732 bytes. Both generations
together at publication used 10,842 / 12,180 bytes of the 65,536 reserved
within 8 GiB. The model supplies mounts, removal, usage and release. The trusted
fixture has a single private directory mutator and a single journal writer.
Replay checks consistency. It cannot authenticate the host, prove power-loss
durability or turn cooperative barriers into native containment.

Untracked descendants, actual mount release, final native usage, allocated
or physical growth and reclaimed blocks remain unmeasured. Neither unlink
nor last close provides a disk refund. Pause offline variations here. The
[next measurement](../ownership/README.md#smallest-remaining-proof-for-101)
needs separate approval and admission for one disposable attempt, no sibling
and no retry. Bind the original group before entry and retain an outside
observer through caller loss, all exits, drains, mount release and final
accounting. The [Linux preflight](../../iso-0c/preflight/README.md) remains
**BLOCKED**. Sweep #76 stays independent and runtime selection #78 follows it.
