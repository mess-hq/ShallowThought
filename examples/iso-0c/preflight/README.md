# ISO.0c.2 · Can an outside observer account for the whole phase?

**BLOCKED. No Linux host was assessed.** The [actual record](result.json)
has no written grant or operator-approved snapshot. There were **0 direct
inspections, 0 operator reports and 0 candidate, guest or workload starts**.
No launch is authorized. Delegation, observer independence, counters,
preventive margin, writable mounts, writer coverage, assets and cleanup
after caller loss remain unknown. **Next** — ask the responsible operator
privately for one approved, sanitized snapshot using the request below.

Only [Tokimo Bubblewrap](../lifecycle.md#tokimo-bwrap) is in scope. The base
`0d51d7923815fa2ef0f38f73ee100a8d9e1a573c` matches the planning revision.
The [Linux checklist](../linux.md#read-only-preflight), [resource handoff](../../iso-0a/iso-0c.md)
and [pins](../../iso-0a/evidence/pins.json) are unchanged since #105. The
[original matrix](../matrix.json) retains two HOLD and three BLOCKED rows.

## Replay one record

Copy this directory alone. With Python 3.11+ and its standard library, run

```sh
python3 -IB check.py < result.json
```

Substitute [fixtures/missing.json](fixtures/missing.json) for a synthetic
BLOCKED or [fixtures/complete.json](fixtures/complete.json) for the most
complete synthetic HOLD. Both count zero hosts. Run `python3 -B test_check.py`
for the fixture tests. Replay reads only stdin and uses no clock, Git,
network, candidate, host discovery or sibling file. Exit 0 means consistent,
1 rejects the record, 2 rejects command arguments. Compare the report from
a clean copy with the original and retain the original privately.

## Private operator request

> ISO.0c.2 read-only preflight for **one disposable Linux x86_64 host**.
> Please supply its private alias and approved window, ordinary observer,
> separate proposed worker and delegated scope. Specify the approved
> inputs or sanitized snapshot, capture time and boot reference, permitted
> metadata sources, collection method, exclusions, private retention
> location and fields approved for publication. No changes, installations,
> device opens or trial execution.

Verify the operator's written grant privately before any direct read.
Snapshot approval covers that copy alone. A template, fixture, shell, CI
runner or another machine conveys no authority. Stop for expiry, ambiguity
or any identity, boot or scope change. Never probe by writing, resetting,
opening devices, launching, signaling, downloading or testing connectivity.
Keep grants, identifiers, paths, raw output, access records and credentials
out of the export, logs and PR. Keep originals under operator custody.

## Record one capture

Use the fixture for field names only. Produce a fresh UTF-8 JSON object
(up to 64 KiB) under `iso-0c.2/tokimo-bwrap/1`. Do not fill unknowns from
the example. With no usable input set `source` to `none`, leave `evidence`
null and use `missing`, `expired`, `ambiguous`, `mismatched` or `unavailable`
as `authority`. The missing fixture has a separate synthetic authority marker.

- For a capture, set `authority.kind` to `written-read-only` for source
  `direct` or `snapshot-only` for `snapshot`. Only a snapshot includes
  `authority.snapshot_sha256`. The operator binds both the prior-work
  assessment and the readings. Hash an object
  containing exactly `prior_work` and `evidence` with their supplied values
  using SHA-256 over compact, key-sorted JSON (`canonical` in [check.py](check.py)).
  Count one direct inspection **or** one operator report. A synthetic capture
  uses the reserved F prefix.
- Each group is one indivisible source. Copy its own `at` binding from its
  private source. It must equal `authority.binding` in this order —
  capture C, host H, boot B, start and end seconds within `authority.window_s`, observer
  R, distinct worker R and delegation D. Times share a private relative
  origin. Each alias uses its letter and a number from 1 to 9999. Never
  splice readings or relabel a fixture. Checks detect mixed bindings and
  the known synthetic observations. They cannot authenticate evidence.
- Each field inherits that binding and the source, role and scope below.
  Use nonnegative integers in named units, explicit zeros, `yes` or `no`
  for documented comparisons, or `absent`, `denied`, `malformed`,
  `uncollected` or `lost` for missing readings. Keep every field. Use
  `max` only for an unlimited hard limit or CPU quota. A partial total
  stays unknown even if known charges alone already exceed a bound.
  The report retains both gaps.

| Source group | What to project from the [checklist](../linux.md) |
| --- | --- |
| `operator` | Operator statements about this host, delegation, root path, visibility and exclusive custody. |
| `host`, `access` | Observer metadata and rights compared with the worker. Match the actual build, configuration and backports even for reference Linux v6.12. Use `other` for a different build. Identify the controller of each action from access evidence. Apparent writability is insufficient. |
| `ancestors` | Ordered non-root distributors down to the common parent. Count hidden and visible levels separately. Supply independent records for hidden levels first, then visible observer readings. Record direct occupancy, controller lists projected to cpu, memory and pids, and free headroom after sibling load. |
| `workload`, `observer` | Observer readings at the proposed fresh leaf and its sibling. Empty child enablement is valid here. Use [counter semantics](../linux.md#counters). CPU usage is cumulative µs, quota is µs per period, free CPU is millicores. PIDs and threads count tasks, procs count processes, events count occurrences and population is 0 or 1. |
| `assets` | Observer review of [row metadata](../linux.md#row-prerequisites) against full pins for native Tokimo `cd088a1`, forced Bubblewrap 0.13.1 with libcap, musl helpers, kernel, initrd and Debian tree. Compare approved FUSE device metadata, FUSE policy and the helper separately. Never open the device. No fallback or KVM prerequisite. |
| `quotas` | Current enforcement, usage and membership records for private work and the outside observer. |
| `budget`, `storage`, `stdout`, `stderr` | Operator proposals for the entire phase. No planned process, mount, queue or counter is a live observation. |

## Check the reservation on paper

Apply the tighter [phase limits](../lifecycle.md#budget-rules). Wall time
includes staging, one 5 s deadline for both commands and 10 s reserved for
cleanup within 60 s. Split 30 s cumulative CPU, 2 GiB peak memory including
margin and 256 tasks across both accounts. Compare their bandwidth and
headroom at every parent. Check adjacent occupancy and reconcile direct
observer thread counts with tasks before subtracting existing charges
from the required headroom. Reserve worker CPU for the task cap times worst
accounting, sampling, scheduling and stop delay combined, plus cleanup,
burst and precision. Unknown latency leaves the margin unknown.

The [pinned process tree](../linux.md#membership) needs at least six
simultaneous task slots for caller, keeper, monitor, namespace PID 1, init
and one job. This floor only rules out smaller caps. Helpers, service
threads and descendants can require more.

Charge each shared project once, including metadata, deleted-open files
and pending disposal. Check free bytes and inodes against total needs.
Add each planned tmpfs separately, also against workload memory. The
fixture's 7 GiB private project, 512 MiB outside project and 512 MiB across
five mounts exactly exhaust 8 GiB. The pinned caller supplies no per-mount
size. Require independent bounds including remount policy. Trace 4 KiB
**per stream** at original writers including observer diagnostics, before
discard, inheritance or decoding. The [fixed job](../lifecycle.md#one-future-guard-check)
alone needs 4 stdout and 5 stderr bytes from the worker shares. Bound queues
and both drains separately.

Preserve the operator's warning or any independent evidence of existing work
even without a capture. A `prior_work` of `possible-effect` or `accounting-lost`
takes precedence. Use `none` only when there is no such indication.
A nonzero fresh workload baseline also requires **HOLD for reconciliation**.
Preserve uncertainty without retry, stop, deletion or release. Otherwise
missing authority, host controls or row prerequisites give **BLOCKED**.
Even a complete paper inventory gives **HOLD**. Actual placement, continuous
accounting, independent termination, terminal waits, both EOFs, namespace
and mount release and final charges remain unproved. No runtime selection.
