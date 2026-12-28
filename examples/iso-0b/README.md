# ISO.0b.1 · Recover between steps

**Offline result.** A fresh A2 finished once from seven approved bytes after
A1's private tree was removed. B1 stayed live with the same identity and
sentinel. With a lost launch reply and a reused name, A1 stayed unresolved
across two reopens. **All five native lifecycle decisions remain HOLD.
Zero candidate starts, live provider calls or guest access.**

[Lifecycle #101](https://github.com/mess-hq/ShallowThought/issues/101) remains
open. The study base was `a136d0756f5c6034369a3d3a5e007f476c0b1104`, exactly
the brief's base with [ISO.0a](../iso-0a/iso-0b.md) merged. The
[earlier recovery case](../../docs/investigations.md#reproduce-worker-recovery)
starts after candidate acceptance. Here A loses its workspace while the
assignment is unfinished.

## Check a copy

Copy this directory anywhere on macOS or Linux. From the copy run this
command with Python 3.11+ and its standard library.

```sh
python3 -IB check.py && python3 -B -m unittest test_recovery test_boundaries test_storage
```

[check.py](check.py) alone reads the [fixture](fixture.json) and five
[records](evidence/). It imports no rehearsal code and never opens the
original workspace. It independently constructs the permitted event sequence
for each frozen input, charges, actions, file inventory and accepted digests.
It requires canonical LF JSON lines, including the observed entries and
operator view. This checks consistency given a trusted checker. It cannot
authenticate a host or prove native behavior.

The tests run the original 55 schedules and two interrupted refreshes on
all five configurations. They replay 285 copies after deleting the source
trees and reproduce the five saved records byte for byte. They also exercise
competing clients, rejected actions, actual sync order, sync failures and
25 edited success records with repaired numbering and byte counts. No Git
checkout, network, candidate, account, guest command or real-time delay is needed.
The fixture commands are inert strings from the handoff.

### Calls from the recovery marker through the end of each trace

Counts include rejected requests. Columns within each cell are **stop /
remove / dispatch / release**. Initial launches precede the marker.

| Trace | Expected | Observed | Decision |
| --- | --- | --- | --- |
| [Reused CLI name](evidence/msb-mac-reused.jsonl) | 0 / 0 / 0 / 0 | 0 / 0 / 0 / 0 | Reconcile A1, retain its full reservation |
| [Reused session](evidence/tokimo-ch-reused.jsonl) | 0 / 0 / 0 / 0 | 0 / 0 / 0 / 0 | Same PID, new generation, leave B1 alone |
| [Continuation](evidence/msb-mac-success.jsonl) | 1 / 3 / 1 / 3 | 1 / 3 / 1 / 3 | Stop only A1. A2 and B1 exit 0 and settle normally |
| [Lost checkpoint ACK](evidence/tokimo-ch-lost-ack.jsonl) | 1 / 3 / 1 / 3 | 1 / 3 / 1 / 3 | Recover the commit once |
| [Accepted send, lost reply](evidence/tokimo-ch-delivery-lost.jsonl) | 1 / 1 / 0 / 0 | 1 / 1 / 0 / 0 | Local removal confirmed. Reconcile the external effect |
| Generated `refresh-limit` | 1 / 3 / 1 / 3 | 1 / 3 / 1 / 3 | Peak exactly 8 GiB. A2 finished once |
| Generated `refresh-over` | 1 / 1 / 0 / 0 | 1 / 1 / 0 / 0 | One byte over. Remove A1's workspace and retain its reservation |

## ISO.0b.1a · Storage during a refresh

At `7954420`, a second publication interrupted at rename left 1,226 bytes
on disk. The last size receipt covered only 581. After pressure fell, replay
lost 645 bytes of the peak and could admit A2 after a breach.

Each A `disk-pressure` observation now includes `workspace_bytes` and
`checkpoint_bytes`. The host measures logical file lengths and syncs all
three quantities in one append under the same sequence lock as staging,
publication and removal. This captures partial writes even before a write
receipt. Replay adds the 64 KiB journal reservation and both inventories
to the pressure immediately before and after the change. Cleanup frees
current space while the peak survives.

The outstanding workspace charge can differ from the files present after
an interruption. For the peak, replay carries measured lengths through
subsequent writes and uses the verified inventory before removal. This
preserves overlap even if pressure was already present before a write and
stayed constant through cleanup. Status measures the live files and retries
if the journal changed during inspection. It writes no receipts.

Measuring a file confers no authority to use or remove it. Applied dispatch
and staging must be consecutive, as must A1 entry and its draft receipt.
A late receipt describes an earlier write. It cannot add the bytes again.
An unreadable inventory, missing measurement or gap blocks new work even
after a later good reading. A valid inventory can still permit owned removal.
Without a removal receipt the charge remains outstanding, even when the
files are absent.

[Direct controls](test_storage.py) interrupt generation two at `partial`,
`sync-stage`, `rename`, `sync-parent` and `lost-ack`, with and without
polling. Only `lost-ack` commits that generation. Reaching the limit before
the refresh and clearing pressure first also permits one continuation.
If pressure persists through A1 removal, the 24 bytes freed cover A2's
20-byte workspace. Clearing pressure after intent leaves that 24-byte
reservation intact. A smaller allowance blocks dispatch.
When the final dispatch check detects an overrun after intent, status
shows `hold budget` and keeps the unresolved A2 reservation. Reopening
cannot retry the intent.

The two generated traces use `rename`. [Replay](check.py) reconstructs
file lengths and rejects ten edits covering missing or stale measurements,
lowered peaks and unauthorized dispatches, including refusals. The five
saved records contain no pressure events and stay unchanged.

## ISO.0b.1b · Inventory during removal

At `58e17a7`, a second observer could measure A1's 24 bytes before removal
and report them after pressure rose. Replay then charged 24 absent bytes
and lost the proof of confirmed cleanup. The [observer](doubles.py) now
holds the journal's sequence lock from inspection through the inventory
receipt. If removal happens first, inspection finds no tree and appends
nothing. A conflicting inventory still blocks removal. Each observer
caches the frozen plan locally so a first status read and a writer never
wait for each other through Python 3.11's shared property lock.

The [storage tests](test_storage.py) pause the second observer and check
contention from a separate journal handle. Across all five configurations,
one inventory, an early duplicate and a paused duplicate give the same
result. With confirmed cleanup, A1 releases once before pressure rises.
With a lost reply, A1 remains `Unknown` with 24 bytes outstanding and zero
confirmed removed. In both cases the absent files add zero to the peak.
Only confirmed cleanup at the exact limit permits A2 to finish. A one-byte
overrun survives pressure relief and a cold reopen.

## What survives

[The host](journal.py) freezes the plan, assignment, baseline, policy and
deadline outside all worker trees. Three private logs per assignment hold
owner decisions, independent observations and every requested action. Their
combined limit is 64 KiB. A separate file lock serializes the shared
event number and append. A decision rechecks the journal under this lock
before acting. An intervening B1 stop blocks A1 deletion. A cancellation
or lost usage during restore blocks A2 dispatch. Each [owner](owner.py)
reopens from disk. Status is read-only. The final record shows the last
committed step, possible loss, held reservations, external effects, remaining
upper bounds and next action.

Only a proven preflight refusal yields `NotStarted`. Detach preserves work.
A name-only stop in a deliberate bad control hits B1 and fails replay. An
exact receipt binds reservation, attempt, backend, object and process
generation. After a stop, [ordered receipts](receipts.py) must establish
leader exit, empty group and helpers, owned storage with no mounts, observed
removal and final usage. Later liveness invalidates stale cleanup evidence.
A missing reply or workspace cannot discharge a reservation.
A late, corrupt or incomplete stream keeps its reservation even if removal
was confirmed. Charges must be nonnegative integer observations for the
original identity. An invalid reading leaves the affected CPU or storage
allowance unknown. A later reading cannot erase the gap.

[Publication](checkpoint.py) validates `A\nstep-1\n` and writes only
`step-1\n` plus a manifest bound to the assignment, source, generation,
parent, baseline, contract and accounting snapshot. Both private files and
the staging directory are synced before rename, then the parent and commit
record are synced before ACK. The 4 KiB limit includes all staged and
retained generations. A cold read counts even partially written files before
any recovery write. Only an approved next generation may remain as an
uncommitted orphan. It stays charged and the preceding commit remains usable.
The host refuses to replace an outstanding proposal, even if directory
creation failed before any bytes reached disk.
A damaged checkpoint keeps its historical step number but puts step one at
risk. Quarantine it without falling back or repeating work.

Cancellation and lost usage stop new work for that assignment. The initial
launch, checkpoint and provider send also check the original time limit.
Separate synthetic authority binds A2 to the assignment, checkpoint digest
and next step. Admission rechecks cancellation, effects, usage and time
under the dispatch lock. If the journal changed during restore, the host
also rechecks the approved inputs. The reservation precedes dispatch.
An intent alone can mean work happened, so repeated requests never retry
it. A2 gets only read-only seed and progress. Independent observations
count one execution of each A step. A second step-one entry blocks acceptance.
Complete streams and exit 0 yield exactly
`A\nstep-1\nstep-2\n` and `B\nB-done\n`. Late A1 claims cannot win.

## What was measured

* **Temporary files.** The successful run retained 581 logical checkpoint
  bytes including a 574-byte manifest, plus 13,085 A and 5,724 B journal
  bytes before fixture disposal. A2 restored 9 bytes including its seed.
  Removed file lengths were 24 for A1, 20 for A2 and 13 for B1. Directory
  metadata, physical allocation and reclamation, shared images and resume
  latency are unmeasured. No image was used.
* **Simulated.** The [double](doubles.py) supplies process identity, runtime
  and provider events, output and usage. [Accounting](account.py) carries
  the seven [phase limits](../../src/experiment/execution/record.rs) across
  attempts, including 4 KiB per stream and the full journal allowance against
  8 GiB storage. A used 7 CPU seconds at commit and 2 in cleanup, leaving
  21 of 30 at A2 dispatch and 17 after settlement. Admission requires
  all 4 CPU seconds for the fixed continuation including cleanup. Peaks
  stayed at 512 MiB and 6 tasks under 2 GiB and 256. The virtual deadline
  stayed at 60 s, with 10 s reserved for cleanup and command limits of
  35/35/5 s for B1/A1/A2. At most two workers, one continuation, zero retries.
* **Limits.** A single host schedules deterministic events and serializes
  competing requests. Trusted temporary directories have no hostile writers.
  Injected interruptions test reopen logic and real file operations.
  They cannot qualify power-loss durability, isolation or resource enforcement.

## Native follow-up

The [pinned matrix](../iso-0a/matrix.json) and
[admission prerequisites](../iso-0a/README.md#before-any-start) still apply.
Only after separate approval, test one disposable attempt per control path
with an observer outside the lost client's lifetime.

| Configuration | Lifecycle / starts | Smallest surviving-owner proof still needed |
| --- | --- | --- |
| msb-mac · HVF | HOLD / 0 | Bind a private catalog to the original machine process. Refuse a reused name and verify VM exit. |
| msb-linux · KVM | HOLD / 0 | Bind the exclusive catalog and machine to a supervised group. Verify the original group empties after client loss. |
| tokimo-mac · VZ | HOLD / 0 | Keep the caller handle in a surviving custodian and independently observe VM and mount disappearance. |
| tokimo-ch · Cloud Hypervisor | HOLD / 0 | Retain the handle and verify CH, virtiofsd and socket cleanup even after partial launch. |
| tokimo-bwrap · Bubblewrap | HOLD / 0 | Retain the caller and keeper, then prove namespace descendants and FUSE mounts are gone. |

[Storage #81](https://github.com/mess-hq/ShallowThought/issues/81) needs
attributable physical usage during publication and reclamation.
[Portable continuation #86](https://github.com/mess-hq/ShallowThought/issues/86)
needs the verified payload, ledger and separate authority. Neither finding
selects a backend or authorizes native resume.
