# One phase, one reservation

These are designs and readings of pinned implementations. The
[contract][contract] counts descendants across the phase. The [backend][backend]
distinguishes a launcher from workload entry, a lost measurement from an
unavailable one and a reaped leader from an empty group. Neither supplies a
candidate observer. [Matrix](matrix.json) entries refer to these boundaries.

## Common sequence

`owner → outside observer + private journal → attempt boundary → [guest] → step 1 → step 2`

1. **Reserve before any effect.** The observer must outlive the requesting
   owner, own launch and waits, and sit outside the workload's stop and OOM
   domain. Persist intent and the full charge to its bounded private store
   before staging. Bind attempt and generation, boot/clock domain, boundary
   object, row, expected backend, verified executable and asset digests,
   immutable input and argv, observer identity, policy and held limits.
   Open the empty boundary, counters and output sinks before the first helper.
   Require exclusive control of admission, migration and boundary lifetime.
2. **Prepare inside the account.** Include copies, catalogs, temporary files,
   config, sockets, launcher and any failed startup. Record launch, actual
   backend, process birth identities, VM instance or namespace, mounts,
   guest ready and workload entry separately. On ambiguity close admission.
   A PID, name, session or selected wrapper cannot replace these bindings.
3. **Run both commands under one budget.** No reset between them. The
   [fixture][series] is one shell invocation containing two commands. An
   outer sampler cannot interpose at `&&`. Require trusted in-boundary
   admission before the second child or a demonstrated continuous hard
   control. A simulated refusal between steps shows the rule only.
4. **Stop and settle.** On cancellation, owner loss, stalled drains, limit
   or missing evidence, close admission including second-step entry. Request
   graceful stop only with known identity and time left. The outside guard
   must be able to stop the entire bound workload without a reply. Preserve
   partial output, cause, last live usage, stop time, waits and final counters.
   Drain to verified ends, reap, verify no members or VM references, then
   release mounts and dispose of only the matched private state. Recheck
   empty inventories and read counters before retiring their source. Include
   failed cleanup, open files and deferred work.
5. **Commit outside the disposable tree.** Store the identity-bound final
   receipt with monotonic sequence, independent observations, raw counts,
   retained prefixes, exit or failure and separate cleanup disposition.
   Only a proven pre-dispatch refusal is `NotStarted`. Require positive
   termination, reap, complete accounting and storage reconciliation for
   `Confirmed`. A failed command can be cleaned up. Success cannot prove
   cleanup. Otherwise preserve `Unknown`, charge and evidence, quarantine
   unresolved state and never retry automatically. Loss of the observer
   itself leaves at least the reservation outstanding. Reconcile from an
   independent durable source, never a stale receipt or a new name lookup.

## Budget rules

Use the [proposed ceiling][bounds]. All seven held limits must be positive
and may only tighten. Use a fresh account with pre-use baselines. Include
attempt-specific observer, drain, finalization and janitor work via separate
bounded accounts outside the kill boundary. Reserve their worst-case shares
inside each ceiling up front, reconcile actual use separately and retain the
reservation through the final write. If this split or its final accounting
cannot be verified, hold. Never hide work in a shared service.

- **60,000 ms wall** from before preparation through verified cleanup.
  A surviving monotonic watchdog independent of I/O and runtime locks must
  begin cleanup by 50,000 ms, earlier on any fault. Apply one 5,000 ms
  deadline to the entire command invocation, including both children.
  Shorten it to preserve the 10,000 ms reserve even under tighter limits.
  A clock running through suspend cannot make a suspended guard run.
- **30,000 ms CPU** in aggregate. Keep raw charge deltas at native precision
  including both steps and teardown. At exhaustion stop and admit no further
  step. Never round down before comparing. Record last below, first crossing,
  stop request, actual cessation and final charge. Overshoot is positive
  excess of final charge over held CPU. For a preventive trigger reserve at
  least the maximum parallel CPU rate times worst accounting lag, sampling
  gap, scheduling and stop delay combined, plus cleanup CPU, quantization
  and any burst allowance. Unknown latency means no hard guarantee.
- **2,147,483,648 bytes peak memory and 256 simultaneous tasks.** Enforce
  from first charge. Require retained peaks, task limit hits, swap policy
  and local OOM evidence. A last sample misses transient work. Keep disjoint
  caps within the total. Adding individual maxima gives at best a conservative
  bound when peaks occur at different times.
- **8,589,934,592 bytes private scratch.** Sum non-overlapping allocation
  ceilings across staging, writable copies, upper layers, caches, logs,
  temp files, in-memory filesystems, evidence and pending cleanup. Include
  deleted-open files and metadata. Track logical sizes, live allocated
  high-water mark, underlying physical growth and cumulative bytes written
  separately. Rewriting one block can spend many bytes. Sparse holes,
  clones, snapshots and delayed frees break a direct mapping to disk use.
- **4,096 raw bytes each on stdout and stderr.** Count at each original
  writer before decoding, merging, filtering or dropping. Include boot,
  helpers, descendants and teardown, tag job versus diagnostics, and count
  each byte once across relays. Keep separate bounded queues and drains
  supervised from outside. Require per-writer closure, sequence continuity
  and independent EOF or equivalent final counts. Retain at most
  `min(held stream limit, 65,536)` bytes per stream across the phase.
  Exactly full can be complete. On excess mark truncation, stop and keep
  counting with bounded discard buffers through cleanup. A gap or stalled
  reader fails the stream and leaves the total unknown. No borrowing.

## Reconciling the four VMs

The host charges the machine, vCPU threads, mappings, host helpers and
services. Require a trusted observer inside each exact guest from first
boot work through shutdown, including init, agent, mounts, shell, both
children and survivors. Bind a fresh boot nonce, guest identity, event
sequence and final counters to the same attempt outside. A guest report
from the workload is insufficient. Reconcile windows and units with the
host. Guest CPU and resident pages overlap host charges. Never add them
again. Reconcile shared files and stream relays once by backing object or
writer. Independently cap guest-only temporary storage. Split the task
allowance between host threads and guest tasks, including both observers.
A forced stop may lose the final guest account even with certain host death.
Require both views and independent VM release or keep the gap. No such
guest chain has been established.

## msb-mac

`owner → observer/journal → attached CLI → machine (HVF, vCPU and log threads) → Linux arm64 agentd → shell → 1 + 2`

[Local CLI][msb] only, with an exclusive catalog, verified executable,
firmware, embedded agent and prepopulated digest cache. Count the [managed
upper][upper], preparation and [machine spawn][spawn] before the first
command. [libkrun][krun] selects HVF here. The machine holds the VM. A
watcher of the CLI cannot destroy that VM by calling a process-local API.
See [Mac custody](macos.md#two-process-proposal) for the missing terminal
proof. Require the machine wait, guest evidence and removal of logs, upper,
volumes and private cache after the common stop sequence.

## msb-linux

`owner → outside Linux reaper/journal → leaf [CLI → KVM machine + helpers → Linux x86_64 agentd → shell → 1 + 2]`

Same [attached run][run], staging and exclusive home, different executable,
firmware pair and Alpine manifest. [KVM setup][krbuild] and [virtio
vsock][vsock] are in the runtime. Keep every descriptor holder inside the
[Linux boundary](linux.md#termination). Require guest reconciliation and
final reference release as well as process and private-home cleanup.

**Both CLI rows.** Attached mode [creates a parent pipe][parent] with
the [write end in the process handle][handle]. Once armed, a [machine
watchdog][watchdog] reacts to EOF by attempting guest shutdown where
applicable and triggering exit. A detach byte has different semantics.
Loss of the requesting owner need not close the last writer. This thread
cannot witness its own machine's release or cover earlier preparation.
[Samples][metrics] can show vCPU nanoseconds, guest memory, optional resident
and upper allocation, and disk writes. [Exit handling][slot] can preserve
the last sample until slot reuse. A [report][report] may have no slot.
Even a matched terminal sample lacks the CLI and independent helper totals.

The [stream loop][exec] times a receive,
then awaits the host write and can return zero after write failure. The
[machine][logs] can redirect stdout to null and stderr to a rotating file
with optional forwarding. Include [kernel logs][klog] in scratch. Require
original writer counts including any redirected bytes. A [stop error][warn]
can be a warning. A new [stop][stop] or [remove][remove] resolves a name.
Neither supplies independent cleanup authority.

## tokimo-mac

`owner → observer/journal → Rust caller + VZ object, mount and network services → Linux arm64 init → boot shell + job (1 + 2)`

Include [private copy][copy], [VZ configuration and virtiofs][vz],
vsock, FUSE, gateway and rejected host-exec bridge, [boot shell and event
pump][macboot]. [Serial drain][serial] can return without a destination or
append to a separate file. [Teardown][vzstop] asks init to stop, requests
VM stop, sleeps 300 ms and drops the handle. Require [independent VM
termination](macos.md#two-process-proposal), helper exits, unmounts and
private tree cleanup even after a partial boot.

## tokimo-ch

`owner → outside Linux reaper/journal → leaf [caller → virtiofsd + CH/KVM → Linux x86_64 init → boot shell + job (1 + 2)]`

Bind the [copy, hybrid vsock sidecars, short temporary socket directory,
virtiofsd and shared memory VM][ch] from the first helper. The daemon
starts before its socket wait and before the CH pair has a drop guard.
Include [host services and boot shell][chboot]. [Helper log threads][chlog]
read lines from both pipes into tagged stderr. Newline, decoding and a
long line defeat byte attribution or buffering guarantees downstream.
[Drop][chstop] tries TERM, waits up to five then three seconds on the
respective children before escalation, and can block in a final wait or
ignore cleanup errors. Verify both original processes, [KVM release](linux.md#termination),
guest, daemon mounts, sockets, logs and copy independently.

## tokimo-bwrap

`owner → outside Linux reaper/journal → leaf [caller + keeper → bwrap monitor → namespace PID 1 → init → boot shell + job (1 + 2)]`

Same host kernel. Count the [copy and temporary configs][bwcopy] before
[keeper spawn][keeper], then [namespace creation][bw], init, [mount,
gateway and shell work][bwboot], FUSE, TUN, host-exec bridge and helper
threads. No guest counters. Follow the [actual namespace tree](linux.md#membership)
from the host. [Child stdout goes to null and stderr is inherited][keeper].
Job bytes go via the [pump][bwpump]. Require proof of every original writer.
[Shutdown][bwstop] can ignore errors even after a five-second wait and
kill attempt. Parent-death handling cannot verify waits, empty namespaces,
released FUSE connections, tmpfs disposal or copy removal.

**All Tokimo rows.** Require [explicit selection and offline assets][tok],
fresh process and session, blocked network with independent denial, no host
commands, read-only input and matching protocol. The [registry][registry]
can reuse a running session and discards a binding even on failed stop.
The [init client][events] appends decoded output to vectors and can omit a
failed decode. [Mac][macpump] and [CH][chpump] fetch stdout, stderr and exit
separately. A later chunk may follow the observed exit. The [Mac][msub],
[CH][chsub] and [Bubblewrap][bwsub] subscriptions use [channels][channel] without a byte cap. Require upstream bounds and
per-writer completion independently of an exit event or job signal.

## One future guard check

**Proposal only.** After separate authorization and all admission checks,
freeze one dedicated x86_64 host and kernel build, native compiler and
binary digests, forced `Bwrap`, [pinned helper and base versions][tok],
empty private state and one immutable fixture hash. First review a read-only
mount and writer map. **Stop before any start** for an unbounded tmpfs,
unverified namespace membership, discarded writer, missing counter or
unproved preventive margin. Current evidence fails this gate.

Only if cleared, one fresh worker, one attempt, zero retries or siblings,
no network, secrets, providers or evaluator. Use the [two-command argv and
seed][series] literally under the [envelope](#budget-rules), no host shell.
Collect baseline, in-flight, inter-step, stop and terminal receipts with
the outside observer. Require exact job stdout `x\nx\n`, stderr `done\n`,
exit 0, all other writers accounted for and independently empty state.
On the first mismatch, deadline or uncertainty close admission, stop within
the reserved budget and reconcile. Never repeat to improve a sample.

This checks ordinary attribution and retirement only. Cancellation, owner
loss, pressure, cold/warm timing, concurrency and physical disk measurements
need separate permission and budgets. Keep the [later matched series][series]
unchanged and unrun. No installed size, overhead, median or performance claim.

[contract]: https://github.com/mess-hq/ShallowThought/blob/a136d0756f5c6034369a3d3a5e007f476c0b1104/src/experiment/execution/record.rs#L60-L139
[backend]: https://github.com/mess-hq/ShallowThought/blob/a136d0756f5c6034369a3d3a5e007f476c0b1104/src/experiment/process/isolated/backend.rs#L34-L127
[bounds]: https://github.com/mess-hq/ShallowThought/blob/a136d0756f5c6034369a3d3a5e007f476c0b1104/examples/iso-0a/README.md#before-any-start
[series]: https://github.com/mess-hq/ShallowThought/blob/a136d0756f5c6034369a3d3a5e007f476c0b1104/examples/iso-0a/iso-0c.md#proposed-matched-series-after-clearance
[msb]: https://github.com/mess-hq/ShallowThought/blob/a136d0756f5c6034369a3d3a5e007f476c0b1104/examples/iso-0a/microsandbox.md
[tok]: https://github.com/mess-hq/ShallowThought/blob/a136d0756f5c6034369a3d3a5e007f476c0b1104/examples/iso-0a/tokimo.md
[run]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/crates/cli/lib/commands/run.rs#L215-L249
[upper]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/sdk/rust/lib/context/local/sandbox/create.rs#L1117-L1135
[spawn]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/sdk/rust/lib/runtime/spawn.rs#L281-L325
[krun]: https://github.com/superradcompany/libkrun/blob/6ef82d24963646c5f25d7d29b89dc546a7bfdec3/src/vmm/src/lib.rs#L402-L425
[krbuild]: https://github.com/superradcompany/libkrun/blob/6ef82d24963646c5f25d7d29b89dc546a7bfdec3/src/vmm/src/builder.rs#L3552-L3602
[vsock]: https://github.com/superradcompany/libkrun/blob/6ef82d24963646c5f25d7d29b89dc546a7bfdec3/src/vmm/src/builder.rs#L4602-L4619
[metrics]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/sdk/rust/lib/sandbox/metrics.rs#L39-L73
[exec]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/crates/cli/lib/commands/exec.rs#L433-L509
[logs]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/crates/runtime/lib/runner/vm.rs#L3546-L3579
[klog]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/crates/runtime/lib/runner/vm.rs#L2984-L3004
[warn]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/crates/cli/lib/commands/run.rs#L334-L344
[stop]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/crates/cli/lib/commands/stop.rs#L77-L91
[remove]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/crates/cli/lib/commands/remove.rs#L40-L68
[copy]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/src/util/rootfs_init.rs#L10-L96
[vz]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/src/backends/macos/vm.rs#L155-L220
[macboot]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/src/backends/macos/sandbox.rs#L194-L304
[serial]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/src/backends/macos/vm.rs#L268-L354
[vzstop]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/src/backends/macos/sandbox.rs#L326-L366
[ch]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/src/backends/linux/ch/vmm.rs#L210-L336
[chboot]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/src/backends/linux/ch/backend.rs#L196-L288
[chlog]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/src/backends/linux/ch/vmm.rs#L395-L415
[chstop]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/src/backends/linux/ch/vmm.rs#L99-L149
[bwcopy]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/src/backends/linux/bwrap/sandbox.rs#L255-L353
[keeper]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/src/backends/linux/bwrap/sandbox.rs#L538-L600
[bw]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/src/backends/linux/bwrap/sandbox.rs#L355-L495
[bwboot]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/src/backends/linux/bwrap/sandbox.rs#L619-L815
[bwpump]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/src/backends/linux/bwrap/sandbox.rs#L1462-L1518
[bwstop]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/src/backends/linux/bwrap/sandbox.rs#L836-L928
[registry]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/src/backends/shared.rs#L179-L218
[events]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/src/init/client/mod.rs#L794-L821
[macpump]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/src/backends/macos/sandbox.rs#L813-L857
[chpump]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/src/backends/linux/ch/backend.rs#L826-L875
[channel]: https://doc.rust-lang.org/std/sync/mpsc/fn.channel.html
[parent]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/sdk/rust/lib/runtime/spawn.rs#L500-L510
[handle]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/sdk/rust/lib/runtime/spawn.rs#L881-L890
[watchdog]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/crates/runtime/lib/runner/vm.rs#L3793-L3854
[slot]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/crates/runtime/lib/runner/vm.rs#L1216-L1226
[report]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/sdk/rust/lib/sandbox/metrics.rs#L377-L404
[msub]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/src/backends/macos/sandbox.rs#L502-L510
[chsub]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/src/backends/linux/ch/backend.rs#L484-L493
[bwsub]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/src/backends/linux/bwrap/sandbox.rs#L1134-L1146
