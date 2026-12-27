# ST.2j.2d · What survives the owner on Linux?

**Unverified on Linux 6.18.64 x86_64.** The [recording](recorded/owner-loss.json)
shows cgroup v2 mounted read-only. The guard stopped before creating a
group, entering namespaces or mounting scratch. Zero pressure workloads
started. There are no memory, scratch, CPU, wall or cleanup results for
either checkpoint on this host. **Keep saved evaluator execution on hold.**

A separate [pipe test][guard] killed a disposable parent with `SIGKILL`
and received a byte from its child after the parent lost its pipe. It
used the [existing SQLite journal][journal] and no resource boundary.

| When the owner died | Child witnessed | Durable facts on both reopens |
| --- | --- | --- |
| After spawn, before committing `Started` | Yes | Reservation and dispatch intent only |
| Immediately after committing `Started` | Yes | Same prefix and the witnessed process group |

Both histories lack a receipt. A late start and a new claim are refused.
An empty group list in an intact journal cannot establish that nothing
started. The test guard reaped the child in both cases. The [earlier
recovery rehearsal](README.md#after-the-owner-dies) killed its owner
after reaping the workload.

## Check the evidence offline

From the repository root with the pinned Rust toolchain and cached crates,
run the ordinary tests and replay the refusal. No Linux privileges, Go,
provider, saved source or project data are needed.

```sh
cargo test --locked --lib exchange::recovery::probe
examples/isolated-runner/owner-loss.sh check
examples/isolated-runner/owner-loss.sh replay \
  examples/isolated-runner/recorded/owner-loss.json \
  0d740e55bbec8e596de38c2bf5c9d6e6ed3add0c7d98fe83126b78ec4ec535db
```

`check` uses the pinned copy. `replay FILE TRUSTED-SHA256` needs only
the copied bytes and an independently kept digest. Status 0 means the
reader reproduced a decision, including a refusal. Neither mode launches
a workload, signals a process or follows a recorded path. The [reader][reader]
checks the policy, fixture digest, case order, observations and final
counters. It cannot authenticate the observer. Successful readings used
by the regression tests are synthetic and stay in memory.

## Opt in on a provisioned host

Use an ordinary user in a dedicated cgroup v2 leaf on a trusted, disposable
Linux host. The parent must already delegate sibling creation and migration
and enable the memory, CPU and pids controllers. The probe expects a
unified mount at `/sys/fs/cgroup`, unprivileged user and mount namespaces,
a child subreaper and util-linux `unshare`, `mount` and `umount` in
`/usr/bin`. It changes no parent settings. Use a new directory on private
local storage.

```sh
work=$(mktemp -d)
examples/isolated-runner/owner-loss.sh observe "$work/result"
```

This is the only entry point for a resource observation. Keep the printed
SHA-256 separately from `result/owner-loss.json`. A refusal, incomplete
measurement or exceeded bound exits 1. Stop at the first problem. Preserve
the directory if the guard or cleanup fails. No automatic retry or fallback
to doubles. Never signal a process from a number in the evidence.

### What the guard measures

The [guard][guard] attempts four fresh boundaries in order. First a busy
child, then a sleeping child, each with the owner killed before and after
the durable checkpoint. [Only this fixture][fixture] is compiled into the
test executable for pressure. The command accepts no program or budget.
Each child touches 8 MiB and writes 512 KiB, then tells the guard it is
ready. Losing its parent's pipe prompts it to touch another 8 MiB, fill
scratch, check that one extra byte fails with `ENOSPC` and report that it
survived. It then spins or sleeps for at most four seconds of requested
work if the guard misses its stop.

| Per attempt | Applied before release | External observation |
| --- | --- | --- |
| Memory | 64 MiB, no swap | `memory.peak` |
| Scratch | Private 1 MiB tmpfs with 8 inodes | Capacity and allocated blocks from `statvfs` |
| Processes | One child, at most four kernel tasks in the leaf | `cgroup.procs`, process group and `cgroup.events` |
| CPU | 50 ms per 100 ms, request stop at 200 ms cumulative | Final `cpu.stat` usage at most 400 ms |
| Wall | Request stop at 1.5 s | Monotonic time from before owner setup through reaping and final sample at most 2.5 s |

The [boundary][boundary] reads back the controls and opens its own
`cgroup.kill` before dispatch. An independent thread arms before launch
and samples at 5 ms intervals. The [owner][owner] commits dispatch, moves
the child into the new leaf before exec and waits for the guard to verify
membership before releasing the fixture. The child is already live at both
barriers. The guard kills only its own owner handle. It records readings
on both sides of death, at the stop request and after reaping. It requires
the expected stop, the witnessed child reaped by signal, no children left,
an empty and removed leaf, successful unmount and removal of the private
tree. The retained report contains no working paths.

The CPU rate and sampled timer can overshoot. The final totals decide
whether this run stayed within budget. Even four successful rows would
cover only these loads and this host, assuming the guard survives. They
would leave hostile programs, process visibility, network and filesystem
isolation, other kernels and macOS open. No production backend, qualification
grant, evaluator verdict or permission to run saved code follows.

[guard]: ../../src/experiment/process/isolated/tests/exchange/recovery/probe/linux.rs
[journal]: ../../src/experiment/process/isolated/tests/exchange/recovery/journal.rs
[owner]: ../../src/experiment/process/isolated/tests/exchange/recovery/probe/linux/process.rs
[boundary]: ../../src/experiment/process/isolated/tests/exchange/recovery/probe/linux/boundary.rs
[reader]: ../../src/experiment/process/isolated/tests/exchange/recovery/probe/evidence.rs
[fixture]: ../../src/experiment/process/isolated/tests/exchange/recovery/probe/fixture.rs
