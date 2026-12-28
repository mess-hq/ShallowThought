# ISO.0c · Resource handoff

[Issue #102](https://github.com/mess-hq/ShallowThought/issues/102) · **No
eligible rows. Zero starts.** HOLD `msb-mac` and `tokimo-mac` pending a
surviving observer for the VM and helpers. BLOCKED `msb-linux`, `tokimo-ch`
and `tokimo-bwrap` pending an authorized disposable Linux x86_64 host with
delegation. See the [matrix](matrix.json) for row-specific prerequisites.
Use a separate `examples/iso-0c/` and draft PR. This does not depend on #101.

**Next check without a workload.** On a separately authorized Linux host
record `uname -m` and inspect the delegated [cgroup v2][cg] subtree as the
trial user. Require enabled cpu, memory and pids controllers, independent
read access to usage, events and population, kill authority, protection
against leaving the subtree and quota coverage for all private writes.
Verify the selected row's devices and assets. On Mac first document an
equivalent enforceable boundary, including helpers and VM exit. No such
boundary was verified here.

## What the observer must cover

| Whole-phase control | Runtime contribution and required host work |
| --- | --- |
| Wall | Use an independent monotonic deadline, including staging, all commands and teardown. A command timeout can miss boot, stalled pipes or a surviving child. |
| CPU | Sum cumulative CPU across descendants and both steps. Compare live and final `cpu.stat` deltas. `cpu.max` and vCPU count limit rate or parallelism. CLI guest vCPU time omits helper cost. Report sampling delay and any overshoot. |
| Memory | Require enforced limits and a peak including short-lived tasks. Record swap policy and local OOM events. VM RAM and sampled resident bytes omit parts of the host cost. |
| Processes | Enforce a task ceiling and record peaks and limit hits. Count guest processes inside each VM separately from host threads. A per-user rlimit is inadequate. |
| Scratch | Constrain total private writable space, including copies, upper, caches, logs, tmpfs and external scratch. Track aggregate writes separately from live allocation. A file or volume cap misses other paths. |
| Stdout and stderr | Independently count, drain and bound both pipes across descendants and steps. Apply the [retention cap](README.md#comparison-baseline), preserve truncation, and treat stream loss or overflow as failure. Bound queues too. |

For [msb](microsandbox.md) include the original machine, agent, CLI and all
helpers. For [Tokimo](tokimo.md) include the caller, boot shell, mount and
network services, plus CH and virtiofsd where used. A host cgroup cannot
enumerate VM guest tasks. Require a trusted guest observer and an independent
outer stop for VMs. For Bubblewrap verify actual subtree membership through
namespace creation. Keep host and guest values distinct to avoid double
counting. Never infer an unmeasured value from a configured limit.

## Proposed matched series after clearance

Freeze row, native build, host, target, [assets](evidence/pins.json), effective
backend, observer, workload hash, clocks and [outer envelope](README.md#before-any-start).
For either trace, replace the final argv element with the decoded `phase`
string below. Never join or reparse the arguments on the host. Use a fresh
read-only `/input/seed` containing `x\n`. Expect `x\nx\n` on stdout,
`done\n` on stderr and exit 0. Both child commands consume one unchanged
phase budget. Stop for missing or different evidence.

```json
{"phase": "/bin/sh -c 'cat /input/seed' && /bin/sh -c 'cat /input/seed && printf \"done\\n\" >&2'"}
```

For each separately approved row propose three repetitions of cold one,
warm one, cold two, warm two, in that order. At most 18 worker starts,
two concurrent, zero retries. Use identical per-worker envelopes, with
aggregate capacity reserved before each pair. Cold means an unused private
copy of the prepared cache. Warm reuses only verified immutable assets
immediately after cold. Keep OS caching explicit. Never reuse writable
worker state. No other timed work on that host. Record admission to ready,
workload entry to terminal event and stop to confirmed cleanup separately.
If a boundary is invisible, mark it unavailable.

Keep raw samples and provenance. Report count, median and range by matched
cell for wall, CPU and peak memory, including pair totals. Separate installed
bytes, shared image, per-attempt scratch, cache, peak physical growth and
post-cleanup residue. Count shared extents once or report uncertainty.

Reserve separate approvals and finite budgets for enforcement, cancellation
and owner-loss cases. Use [#99](README.md#comparison-baseline) only for
comparable read-only inputs and observation questions. Require an armed
outside guard before any launch, independent stop, final usage, positive
empty-boundary and cleanup checks. Stop the series on lost custody,
missing counters, breached bounds, unexplained disk growth or ambiguous
delivery. Hold unknown effects without retry. Preserve failures, distinguish
simulation from measurements and replay a copy before comparing rows.

[cg]: https://docs.kernel.org/admin-guide/cgroup-v2.html
