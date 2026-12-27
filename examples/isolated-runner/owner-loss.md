# ST.2j.2d.1 · What survives the owner on Linux?

**Host verdict — BLOCKED on Linux 6.18.64 x86_64.** Cgroup v2 is
read-only here. There is no verified delegated parent for a sibling
workload group. Zero guarded workloads started and zero were released.
No memory, scratch, task, output, CPU, wall or cleanup bound was measured.
**Keep saved evaluator execution on hold.** The next decision about a
separately reviewed Go fixture trial still needs measurements.

The [original v1 refusal](recorded/owner-loss.json) records the same
blocker. The [Linux pipe regressions][tests] answer a different question.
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
cargo test --locked --lib exchange::recovery::probe
cargo test --locked --lib experiment::process::isolated
examples/isolated-runner/owner-loss.sh check
examples/isolated-runner/owner-loss.sh replay \
  examples/isolated-runner/recorded/owner-loss.json \
  0d740e55bbec8e596de38c2bf5c9d6e6ed3add0c7d98fe83126b78ec4ec535db
examples/isolated-runner/owner-loss.sh preflight
```

`check` and `replay` stay offline. Status 0 means the reader reproduced
a decision, including a refusal. Only the exact pinned v1 bytes have a
historical interpretation. They cannot meet v2. Replay neither consults
the current host nor acts on any recorded identity.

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
the build, setup and disposal. Provisioning effort and actual elapsed time
on a delegated host are unknown. There is no automatic retry or fallback.

## How to read a v2 result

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
[counters]: ../../src/experiment/process/isolated/tests/exchange/recovery/probe/evidence/counters.rs
[fixture]: ../../src/experiment/process/isolated/tests/exchange/recovery/probe/fixture.rs
[receipt]: ../../src/experiment/process/isolated/tests/exchange/recovery/probe/receipt.rs
[history]: ../../src/experiment/process/isolated/tests/exchange/recovery/history.rs
