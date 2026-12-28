# ST.2j.2d.4 · What survives the owner on Linux?

**DEMONSTRATED on this ARM64 guest for the fixed Rust fixture.** The
guard accounted for the healthy child and all six interrupted workloads.
The later [Linux ARM64 Go observation](go-fixture.md#arm64-go-observation)
shared one budget across compilation and linking. Its owner stayed alive
throughout, so owner loss with Go remains unmeasured.
Saved and generated evaluator execution, qualification and Sweep remain
on hold.

## ARM64 v3 observation

**Busy before `Started`** survived owner death with **3,835 µs CPU at
both `Before` and `After`**. The same child reached **202,335 µs CPU at
334,932 µs wall** while still the sole member. The guard sent the CPU
stop and reaped it after `SIGKILL`. That live crossing satisfied
[v3](#cpu-progress-in-v3). The [v2 HOLD](#arm64-observation) still stands
under its original rule. Neither observation explains the equal readings.

The [observer file](recorded/owner-loss-arm64-v3.json) records one fresh
series from Healthy, with seven launches, seven releases and no retries.
No case went unmeasured. In a **case name**, before or after refers to
the durable `Started` checkpoint. The **samples** `Before` and `After`
bracket owner separation. Each pair below is cumulative **CPU / elapsed
wall** in microseconds. A dash means the guard sent no stop.

| Case and attempt prefix | Armed | Before | After | Live stop | Final |
| --- | ---: | ---: | ---: | ---: | ---: |
| Healthy · `c3fc3a417ca2` | 0 / 40,745 | 5,099 / 147,981 | 6,267 / 149,668 | — | 7,242 / 172,127 |
| Busy before · `ba30c6fb0a6f` | 0 / 4,966 | 3,835 / 35,314 | 3,835 / 37,301 | 202,335 / 334,932 | 202,774 / 383,614 |
| Busy after · `fa00cd53867f` | 0 / 3,098 | 3,588 / 35,759 | 3,588 / 37,357 | 202,144 / 387,096 | 203,759 / 389,562 |
| Idle before · `d8989f4f93a0` | 0 / 4,190 | 3,616 / 34,154 | 4,605 / 36,014 | 4,605 / 1,500,955 | 5,385 / 1,502,494 |
| Idle after · `0a4eb0aa21a1` | 0 / 6,941 | 3,848 / 48,594 | 5,107 / 50,494 | 5,107 / 1,500,072 | 5,831 / 1,501,822 |
| Memory before · `d572ca85a25c` | 0 / 5,202 | 3,383 / 44,859 | 5,266 / 47,553 | — | 28,163 / 72,242 |
| Memory after · `651b6fe70e0e` | 0 / 4,543 | 3,478 / 38,722 | 4,871 / 40,926 | — | 25,274 / 62,630 |

Both busy children crossed 200 ms CPU live. Both idle children had
already gained CPU by `After` and held that reading to the live wall stop.
Each memory child was still live at the clean `After` sample below 32 MiB.
Only then did the guard allow 48 MiB total demand. Both memory leaves peaked at
exactly 32 MiB with one local OOM kill and no guard rescue.

Memory peaks below are bytes. All started at zero. At each live stop
the peak still matched `After`. Local events are final **max / oom /
oom_kill** counts, all zero through `After` and at every live stop.
**K** means `SIGKILL`. A group or receipt always matched the attempt.

| Case | Peak at Before / After / Final | Local events | Cause | Owner / child | Both journal reopens | Cleanup |
| --- | ---: | ---: | --- | --- | --- | --- |
| Healthy | 10,461,184 / 19,431,424 / 19,431,424 | 0 / 0 / 0 | Pipe closed, normal finish | 0 / 0 | Group, one receipt | Clear |
| Busy before | 10,551,296 / 19,222,528 / 19,222,528 | 0 / 0 / 0 | CPU stop sent | K / K | Intent only | Clear |
| Busy after | 10,514,432 / 19,447,808 / 19,447,808 | 0 / 0 / 0 | CPU stop sent | K / K | Group, no receipt | Clear |
| Idle before | 10,514,432 / 19,378,176 / 19,378,176 | 0 / 0 / 0 | Wall stop sent | K / K | Intent only | Clear |
| Idle after | 10,461,184 / 19,447,808 / 19,447,808 | 0 / 0 / 0 | Wall stop sent | K / K | Group, no receipt | Clear |
| Memory before | 10,469,376 / 19,456,000 / 33,554,432 | 36 / 1 / 1 | Local OOM | K / K | Intent only | Clear |
| Memory after | 10,289,152 / 19,443,712 / 33,554,432 | 36 / 1 / 1 | Local OOM | K / K | Group, no receipt | Clear |

All seven rows showed one intended member across separation. The
[observer][measure] and [fixture][fixture] bind the ordered `R` and `S`
replies to the samples. Scratch grew from 512 KiB to 1 MiB and the extra
byte failed with `ENOSPC`. The [shared controls](#shared-controls-in-v2-and-v3)
held in every row. Peak tasks were two. Stdout / stderr used 429 / 66
bytes for Healthy and 124 / 66 for each loss.

All 14 reopens held new work. Intent alone recorded no group or receipt
even though the child had run. **Clear** means no children, an empty and
removed leaf, scratch unmounted and the private tree removed. Separate
guest checks found no remaining probe processes, service cgroups, scratch
mounts or workload directories. The guest was stopped after backup with
its disk retained.

### V3 setup and effort

The clean [merge of #97][v3-build] ran offline on Debian 13.8, Linux
`6.12.122+deb13-cloud-arm64` (`aarch64`), ext4, systemd `257.13-1~deb13u1`
and Rust 1.100.1 (`20ddd0171`). Lima 2.3.2 used Apple Virtualization,
four vCPUs, 8 GiB RAM, a 48 GiB disk and no Mac directory mounts.
The overlapping offline probe and isolated suites passed 49 and 165
tests respectively, with 6 and 8 ignored. Both included the Linux
`After` limit and case-two stop checks. Historical v1 replayed as
**BLOCKED** and v2 as **HOLD**.

Preflight verified CPU, memory and pids delegation to the guest user.
Linux reported 7,795,340 KiB available just before dispatch. Both
observer and guard confirmed at least 128 MiB of headroom on the host
and in every visible bounded ancestor.

On 2026-12-28 UTC, setup from the Mac start marker through preflight took
about 99 s (01:27:10–01:28:49), including 52 s from lab preparation
through the tests and preflight. The observation command took about 5 s
(01:29:06–01:29:11). The seven measured windows totaled 4,084,491 µs wall
and 478,428 µs CPU. Automated setup and observation required **0 active
human minutes** after authorization. Brief preparation and review time
were outside this measurement.

### Replay v3 offline

The Mac retained the [printed SHA-256](recorded/owner-loss-arm64-v3.sha256)
before transfer. From the repository root with the pinned toolchain and
cached crates, run the reader against the exact observer bytes.

```sh
examples/isolated-runner/owner-loss.sh replay \
  examples/isolated-runner/recorded/owner-loss-arm64-v3.json \
  973a37f5f517fa1e0b7e5b81d5a5dd941a4e45bf5d1e210ca85bf5c743564cbb
```

Expect `Offline replay · no workload launched`, observation
`f670e4d28ac52773b128860ce3333e9e6f62f5f927fd6a0b1af3a741b8d8f411`,
seven rows within bounds and **DEMONSTRATED**. Two guest readers on a
read-only copy and a separate Mac build of the same revision produced
byte-identical output. The decision and all rows matched the original
console. A wrong digest returned 1 with no verdict or stdout.

The guest launcher and Mac transport both exited 0. All 23 transferred
files matched the private manifest. The test executable named by the
guest build had SHA-256
`11c7e2d062b6e685f809cf9281fb97f0fd43122c71ca19ae24099c7a241d6afe`,
matching the plan. The [fixture][fixture] matched its [pinned digest][plan].
An independent calculation reproduced all seven tickets, 134 event links
and the observer's confirmation of guard exit 0. The private guard file
still said `AwaitingGuardExit`. Only the final observer file and its
separately captured digest are published. Any further observation needs
new authorization.

## CPU progress in v3

Equal CPU readings around owner loss can coexist with independent
evidence of survival. The [observer][measure] checks the attempt ID,
sole membership, the child's `R` reply and the selected journal checkpoint
before recording `Before`. The healthy owner closes its pipe deliberately.
For a loss the guard must confirm the owner's `SIGKILL`.

Replay trusts the observer and the [fixed fixture][fixture]. After EOF
the child touches the second allocation, fills scratch and checks that
one extra byte fails with `ENOSPC`. The observer records `After` only
after receiving exactly `S` and taking the sample. That event attests to
both steps. The same child must be live, scratch must grow from 512 KiB
to 1 MiB, the two memory peaks must reach at least 8 and 16 MiB and local
memory events must stay clean. Later CPU charges cannot fill a gap.

The live guard and v3 replay require the `After` memory peak to stay
**strictly below** 64 MiB for healthy, busy and idle cases, or 32 MiB for
memory cases. Equality stops the live guard at `Survivor`. A completed row
with that reading fails at `Evidence`. The [final peak][counters] may reach
the limit but must never exceed it. Both memory cases must reach exactly
32 MiB after the gated 48 MiB demand and show fresh local OOM events.
Historical v2 replay applies the strict `After` check only to memory cases.

The [row decision][decision] checks a fresh empty baseline, positive
`Before` CPU, strictly increasing wall timestamps and nondecreasing CPU,
memory peak and peak tasks through every sample, including a live stop.
Both `Before` and `After` must stay below 200 ms CPU and 1.5 s wall.
Each row prints the CPU checkpoints and readings, including missing ones.

| Case | Where the guard must see additional accounted CPU |
| --- | --- |
| Healthy | `Final` exceeds `Before` at normal completion below both stop thresholds. |
| Busy | The same live child reaches 200 ms CPU before 1.5 s wall. A crossing first seen after reaping is too late. |
| Idle | At the live wall stop CPU exceeds `Before` and stays below 200 ms. Growth by `After` suffices even if the counter then stays flat during sleep. A charge first seen during teardown leaves the case on **HOLD**. |
| Memory | `Final` exceeds the clean `After` baseline and stays below both stop thresholds. The gated demand and fresh local OOM evidence remain mandatory. |

The [plan][plan] binds the version before deriving all seven tickets.
Only v3 can start a new series. The guard, report and offline reader
use the same decision. v2 still requires an increase from `Before` to
`After` in every case. The [synthetic regression][regression] gives
the busy readings below to fresh tickets. Only v2 rejects the flat
pair. Raising just `After` to 2,141 µs passes in both versions.
Even a complete synthetic series stays **HOLD** at host level.

## ARM64 observation

The [v2 observer result](recorded/owner-loss-arm64-v2.json) comes from
the unmodified [merge of #88][measured] at `d71d468`. The observer
exited 1 at `Evidence`. The seven tickets identify intended attempts.
Only the two rows below have measurements. Times are final cumulative
CPU and elapsed wall time in microseconds. Sizes are bytes.

| Case and attempt prefix | Final CPU | Final wall | Memory peak | Peak tasks | stdout / stderr | Both journal reopens |
| --- | ---: | ---: | ---: | ---: | ---: | --- |
| Healthy · `bdd562c0122d` | 3,244 | 41,249 | 19,447,808 | 2 | 429 / 66 | Witnessed group, one probe receipt |
| Busy before `Started` · `3fb8f4c7e531` | 203,234 | 437,822 | 19,345,408 | 2 | 124 / 66 | Intent only, no group or receipt |

The healthy child and owner both exited 0 without rescue. In the busy
case, the owner died by `SIGKILL`. The same child was the sole member
before and after that death. At 38,575 and 39,868 µs wall, the leaf
reported **2,140 µs CPU both times**. Scratch grew from 512 KiB to 1 MiB
and peak memory rose from 10,432,512 to 19,345,408 bytes. The [fixture][fixture]
reports survival only after the extra byte fails with `ENOSPC`.

The first rejection comes from `after.cpu_us == before.cpu_us` in
[`pressure`][pressure]. The later live sample reached 202,800 µs CPU at
398,215 µs wall. The guard sent the CPU stop and reaped the child after
`SIGKILL`. That later increase cannot satisfy the earlier comparison.
The [series][series] stops on a rejected row even when cleanup succeeds.
The recording cannot explain why the readings were equal. The [sampler][boundary]
reads CPU before several other fields and timestamps the sample at the
end. The 1,293 µs interval separates wall timestamps. The live stop shows
200,660 µs of additional accounted CPU but cannot locate individual cycles.

Both workloads stayed within the final ceilings and filled the 1 MiB
scratch mount. Swap was disabled for each leaf. Local `max`, `oom` and
`oom_kill` counts stayed at zero. Both reopens held new work in each
case. The guard confirmed no children and an empty leaf, removed the
group, unmounted scratch and removed the private tree. A separate check
found no remaining service cgroups, workload directories or mounts.

The observer recorded `Stopped(Evidence)` without a full-series exit
confirmation. Busy after `Started`, both idle cases and both memory cases
remain unmeasured. There was no retry.

### Host and effort

The existing Debian 13.8 guest ran Linux `6.12.122+deb13-cloud-arm64`
on `aarch64`, ext4, systemd `257.13-1~deb13u1` and Rust 1.100.1
(`20ddd0171`). Lima 2.3.2 used Apple Virtualization with four vCPUs,
8 GiB RAM, a 48 GiB disk and no host mounts. The refreshed cgroup v2
preflight found CPU, memory and pids delegated to the service. Linux
reported 7,738,964 KiB available just before launch. Both checks in
the result confirmed the 128 MiB host and bounded ancestor minimum.
The offline probe tests passed 30 with 6 ignored and the overlapping
isolated suite passed 146 with 8 ignored. These include pipe doubles.

The operator estimated **1–5 active minutes** for setup. About 96 seconds
elapsed from creation of the VM configuration to the initial preflight
marker, estimated from file timestamps. On resume, delegated preflight
and both suites took 2.68 s. The single observation command took 0.81 s,
including 479,071 µs across the two measured windows. No manual intervention
was needed during observation. After backup and cleanup checks the guest
was stopped with its disk retained.

### Replay the ARM64 result offline

The Mac retained the [printed SHA-256](recorded/owner-loss-arm64-v2.sha256)
before the result was copied. Two fresh guest readers used that value on
a read-only copy. Their outputs were byte-identical and matched the
observer's decision and attempt identities. The copy stayed unchanged
and the Mac backup matched the same digest. Only the final observer file
and digest are published. The guard prefix and logs remain private.

From the repository root with the pinned toolchain and cached crates,
expect `Offline replay · no workload launched`, both rows and **HOLD**.
Reader status 0 means it reproduced the decision.

```sh
examples/isolated-runner/owner-loss.sh replay \
  examples/isolated-runner/recorded/owner-loss-arm64-v2.json \
  32bba0ea66fd303b140174d9118b4b9e2bfb7143d50d93843c68b1d792a87489
```

## Earlier controls · ST.2j.2d.1

**BLOCKED on Linux 6.18.64 x86_64.** The [original v1 refusal](recorded/owner-loss.json)
records a read-only cgroup v2 mount. Zero guarded workloads started and
zero were released. No resource or cleanup bound was measured there.
The [Linux pipe regressions][tests] answer a different question.
They use a real writer, child, signals and SQLite journal with injected
counters. A child reported that it survived its parent's `SIGKILL` both
before and after the durable `Started` checkpoint. The dedicated subreaper
collected it. The table shows what the observer found on **both** reopens.

| Path | Durable history | What can be trusted |
| --- | --- | --- |
| Healthy control | Dispatch, witnessed group and one probe receipt | The intended child exited 0. There is no build or qualification result. |
| Death before `Started` | Dispatch intent only, no receipt | Work was live despite the empty group list. New work stays held. |
| Death after `Started` | Dispatch and witnessed group, no receipt | The group was recorded. Completion is unknown. New work stays held. |

All three slots refused a late checkpoint and another claim without
changing the journal. An unsuccessful control retained its exit status and
produced no receipt. A recorded group number never authorizes a signal.

## Reproduce without pressure

Use the repository root, pinned Rust toolchain and cached locked crates.
These checks need no saved source, provider credentials or Go tools.

```sh
cargo test --offline --locked --lib exchange::recovery::probe
cargo test --offline --locked --lib experiment::process::isolated
examples/isolated-runner/owner-loss.sh check
examples/isolated-runner/owner-loss.sh replay \
  examples/isolated-runner/recorded/owner-loss.json \
  0d740e55bbec8e596de38c2bf5c9d6e6ed3add0c7d98fe83126b78ec4ec535db
examples/isolated-runner/owner-loss.sh preflight
```

`check` and `replay` stay offline. Status 0 means the reader reproduced
a decision, including a refusal. Only the exact pinned v1 bytes have a
historical v1 interpretation. The [ARM64 replay](#replay-the-arm64-result-offline)
uses the full v2 reader. Replay neither consults the current host nor acts
on any recorded identity.

`preflight` inspects the current host. Status 1 names missing prerequisites.
Status 0 means setup appears possible. Neither result establishes a bound.
The wrapper uses the offline test build and temporary output. The probe
only reads host state and queries permissions. It creates no cgroup,
opens no controls for writing, changes no namespace or mount, starts no
owner or fixture and sends no signals.

## What changed since the first observation

| Finding | Earlier behavior | v2 check |
| --- | --- | --- |
| F1 | Delivering a buffered armed reply after the sampler had stopped an empty group allowed one spawn and one release in a pipe reproduction. | The [watchdog][watch] sends the dispatch and release bytes itself. A stopped sampler can grant neither. |
| F2 | Touching 16 MiB below 64 MiB could pass without enforcement. | A separate memory step must reach a lower limit and cause fresh local OOM events after owner death. |
| F3 | All owners died, so normal completion went untested. | The same path runs a healthy control first. The [probe receipt][receipt] has its own journal fact. The [ordinary receipt checks][history] still apply to evaluator records. |
| F4 | A matching PID and outer checksum could conceal a mix of runs. | The plan commits to the build and seven attempts before dispatch. Each event links to its predecessor within the attempt. |
| F5 | Checking the host required opting into observation. | [Read-only inspection][host] explains missing prerequisites. Observation repeats the checks and verifies the actual setup. |

The [fault tests][tests] use handshake barriers, an injected clock and a
child-side witness. The [late dispatch test][stale] delivers a buffered
armed observation only after the sampler has closed both gates. The child
and owner endpoints see EOF. In the three pipe tests below, the guards
replace the control filename after opening it. Every stop reached
the original descriptor and left the replacement untouched. The last two
cases reaped the actual child. All three confirmed cleanup and replayed
as **HOLD**. The stand-in performs no pressure work.

| Failed counter read | Actual spawns | Gate releases |
| --- | ---: | ---: |
| Armed, before dispatch | 0 | 0 |
| Membership verified, before release | 1 | 0 |
| Immediately after release | 1 | 1 |

[Four more tests][persistence] pause a valid sample while the evidence
writer reports a failed save. At `be0e60d` the guard still sent the
selected command in all four cases. A short lock now orders the failure
notification and the nonblocking gate write. If the failure wins before
dispatch or release, the first two rows above apply. After release, it
prevents the memory step or healthy finish. The healthy owner still
reports its child's unsuccessful exit. The tests verify the stop,
reaping, retained journal and **HOLD** on replay.

## One explicit observation on a prepared host

This procedure is reserved for a separately authorized v3 observation.

Use an authorized, disposable Linux host, a trusted private local directory
and an ordinary user in its own cgroup v2 leaf. The unified mount must be
at `/sys/fs/cgroup`. The parent must already delegate sibling creation
and migration and enable memory, CPU and pids for its children. The probe
does not change the parent. Allow at least 128 MiB of available memory on
the host and in each visible bounded ancestor. Keep the delegation idle.
A point-in-time headroom check cannot reserve memory.

The kernel must expose `cgroup.kill`, `memory.peak`, `memory.events.local`,
swap controls, `pids.current`, `pids.peak` and the CPU and membership
counters. It must allow private user and mount namespaces, tmpfs and a child
subreaper. Install util-linux `unshare`, `mount` and `umount` in `/usr/bin`.
Security policy, the actual namespace entry, mounting, subreaper setup,
leaf creation, controller writes, child migration, termination and disposal
can only be confirmed during setup and measurement.

Only after a suitable preflight and explicit authorization, choose a new
output directory. The command takes no program or budget argument.

```sh
work=$(mktemp -d)
examples/isolated-runner/owner-loss.sh observe "$work/result"
```

Record the printed SHA-256 separately from `result/owner-loss.json`.
Copy the file and replay twice in fresh processes. Supply the independently
kept value as `trusted`. Verify the copy is unchanged.

```sh
cp "$work/result/owner-loss.json" "$work/copy.json"
examples/isolated-runner/owner-loss.sh replay "$work/copy.json" "$trusted" > "$work/first"
examples/isolated-runner/owner-loss.sh replay "$work/copy.json" "$trusted" > "$work/second"
cmp "$work/first" "$work/second"
cmp "$work/result/owner-loss.json" "$work/copy.json"
```

The operator runs one preflight, at most one observation and two offline
replays. A full observation uses seven fresh boundaries in sequence.
The seven wall ceilings sum to 17.5 seconds of measured windows, excluding
the build, setup and disposal. There is no automatic retry or fallback.

## Shared controls in v2 and v3

The [guard][guard] stays outside each workload group. It opens that
leaf's kill control and reads back its [limits][boundary]. The [owner][owner]
commits intent and moves the child into the leaf before exec. The watchdog
can release work only after the child identifies its attempt and the guard
verifies its process group and sole membership. The sampler runs while
the writer is waiting or committing. A failed read closes both gates and
requests termination through the open control file. The guard records
the request's position before issuing the stop. If reaping races the
write, the result still belongs to that earlier request. The timer never
waits for a disk write.

The [fixed Rust fixture][fixture] touches 8 MiB and writes 512 KiB. The
healthy owner closes the pipe on request. In the six loss cases the guard
kills only its own owner handle, either before or after `Started`. EOF
prompts the child to touch another 8 MiB, fill scratch and confirm that
one extra byte fails with `ENOSPC`. The guard must witness it alive again.

| Case | Expected end |
| --- | --- |
| Healthy | The guard lets the child finish. The owner waits for exit 0, commits one receipt and exits 0. No emergency stop. |
| Busy, both windows | Cumulative CPU reaches 200 ms before 1.5 s wall. The guard stops the leaf. |
| Idle, both windows | Wall reaches 1.5 s below 200 ms CPU. The guard stops the leaf. |
| Memory, both windows | After confirmed owner death and a clean live baseline, a second gate permits another 32 MiB, for 48 MiB of finite demand against 32 MiB with swap off. The leaf must reach that peak, increment local `max` and `oom`, record exactly one new `oom_kill` and lose the child to `SIGKILL` before the watchdog thresholds. Any guard rescue fails the case. |

The other cases retain 64 MiB with swap off. Every case allows one child,
at most four tasks, 1 MiB of private tmpfs with eight inodes and 4,096 bytes
per output stream including harness traffic. CPU rate is 50 ms per 100 ms.
The 5 ms sampler can overshoot. The [final counters][counters] after reaping
must stay within 400 ms cumulative CPU and 2.5 s monotonic wall time from
before owner setup. The guard must also confirm no children, an empty leaf,
two consistent reopens, leaf removal, unmount and private tree removal.

An output read failure still triggers journal inspection and leaves the
attempt on hold. The [evidence writer][progress] must confirm that the
reopens are on disk before the worker can remove the SQLite journal.
If that save or inspection fails, the private tree stays in place.
The [recovery tests][durability] delay the save and inject both failures.

The [reader][reader] checks the observation nonce, executable SHA-256,
build revision, compiler, fixture digest, policy, platform, attempt order
and event links. Even seven complete rows in `guard.json` remain on hold.
After the guard exits successfully, the observer binds that exit to the
observation ID and the last linked event of every attempt. A missing or
copied confirmation, a copied row or a swapped reading cannot pass by
recomputing the file digest. The chain assumes a trusted observer and an
independently retained digest. Synthetic records always identify themselves
and cannot establish a host result.

- **DEMONSTRATED** requires the healthy control and all six measured loss
  attempts on the named host. Only this result exits 0 from `observe`.
- **BLOCKED** requires a named missing prerequisite and zero workload starts.
- **HOLD** covers failed or inconclusive observations. The first failure
  ends the series. Preserve the directory and any `guard.json` prefix
  after interruption. Known counts can be incomplete. Reconcile ownership
  independently before considering further work.

Even a complete observation assumes a surviving guard and this reviewed
fixture. It leaves hostile programs, filesystem and network isolation,
process visibility, other kernels and macOS open. There is no production
backend, qualification grant or permission to run saved evaluators.

[v3-build]: https://github.com/mess-hq/ShallowThought/commit/aa6bdfe88a1ec74591afcd843f25c51ddff2a2ab
[measured]: https://github.com/mess-hq/ShallowThought/commit/d71d468646758c0a4fc537060d208a6d03f1f713
[pressure]: https://github.com/mess-hq/ShallowThought/blob/d71d468646758c0a4fc537060d208a6d03f1f713/src/experiment/process/isolated/tests/exchange/recovery/probe/evidence/counters.rs#L86-L106
[series]: https://github.com/mess-hq/ShallowThought/blob/d71d468646758c0a4fc537060d208a6d03f1f713/src/experiment/process/isolated/tests/exchange/recovery/probe/linux/progress.rs#L147-L151
[persistence]: ../../src/experiment/process/isolated/tests/exchange/recovery/probe/linux/tests/persistence.rs
[progress]: ../../src/experiment/process/isolated/tests/exchange/recovery/probe/linux/progress.rs
[durability]: ../../src/experiment/process/isolated/tests/exchange/recovery/probe/linux/tests/durability.rs
[guard]: ../../src/experiment/process/isolated/tests/exchange/recovery/probe/linux.rs
[watch]: ../../src/experiment/process/isolated/tests/exchange/recovery/probe/linux/watchdog.rs
[stale]: ../../src/experiment/process/isolated/tests/exchange/recovery/probe/linux/process/tests.rs
[tests]: ../../src/experiment/process/isolated/tests/exchange/recovery/probe/linux/tests.rs
[host]: ../../src/experiment/process/isolated/tests/exchange/recovery/probe/linux/host.rs
[owner]: ../../src/experiment/process/isolated/tests/exchange/recovery/probe/linux/process/child.rs
[boundary]: ../../src/experiment/process/isolated/tests/exchange/recovery/probe/linux/boundary.rs
[reader]: ../../src/experiment/process/isolated/tests/exchange/recovery/probe/evidence.rs
[plan]: ../../src/experiment/process/isolated/tests/exchange/recovery/probe/evidence/plan.rs
[decision]: ../../src/experiment/process/isolated/tests/exchange/recovery/probe/evidence/decision.rs
[measure]: ../../src/experiment/process/isolated/tests/exchange/recovery/probe/linux/measure.rs
[regression]: ../../src/experiment/process/isolated/tests/exchange/recovery/probe/tests/progress.rs
[counters]: ../../src/experiment/process/isolated/tests/exchange/recovery/probe/evidence/counters.rs
[fixture]: ../../src/experiment/process/isolated/tests/exchange/recovery/probe/fixture.rs
[receipt]: ../../src/experiment/process/isolated/tests/exchange/recovery/probe/receipt.rs
[history]: ../../src/experiment/process/isolated/tests/exchange/recovery/history.rs
