# Linux x86_64 · no host available

All three rows are **BLOCKED**. This is a procedure for a separately
authorized, disposable host. No inventory was taken. The reference profile
uses exactly upstream [Linux v6.12][tag] (`adc2186`), the [6.12 cgroup v2
guide][cg] and matching source. Use the [current guide][current] for drift
only. No installation is proposed. Rebind every
claim to the operator's actual build, configuration and backports before
using it. The host kernel is distinct from any bundled Linux guest.

## Read-only preflight

1. **Authority.** Verify the written grant, disposable machine and boot
   identity. As the proposed ordinary observer, record `uname -m` (require
   `x86_64`), `uname -r`, build ID, matching source/config, effective and
   filesystem IDs, groups, capabilities, user namespace and policy restrictions
   from approved metadata and `/proc/self/status`. Check the proposed
   worker separately. Keep only pseudonymous roles and relative identities
   in exported evidence. No alternate machine, elevation or probing by launch.
2. **Delegation.** Map `/proc/self/cgroup` and `/proc/self/mountinfo` to a
   cgroup2 mount, its view root, mount options and operator-supplied delegation.
   Require a complete ancestor view or trusted upstream evidence. At each
   level record `cgroup.type`, `cgroup.controllers` (available), parent
   `cgroup.subtree_control` (enabled for children), effective files and
   inherited limits. Require cpu, memory and pids active down to a fresh
   non-root domain leaf, empty internal distributors, no threaded subtree.
   Inspect tighter parent quotas, CPU sets, sibling load, memory/swap and
   task headroom. A leaf's own subtree setting can be empty.
3. **Placement and rights.** Match a stable mount and directory identity,
   exclusive leaf lifetime, supervisor in a separate sibling with independent
   headroom, initial `cgroup.events`, `cgroup.procs` and `cgroup.threads`.
   Read ownership, ACLs, mount flags and effective access reports for observation,
   placement and whole-subtree stop. Record namespace visibility and who else
   can move tasks, change controls or remove the leaf. Require a separate
   worker authority with no inherited control descriptors or ability to change
   these boundaries. Same-UID write delegation to an unrestricted worker
   cannot establish that separation.
4. **Counters and storage.** Read the interfaces below and map *all* writable
   destinations, including proposed namespaces, against existing quotas.
   For each input record source, units, time, scope and status. A successful
   zero, `ENOENT` (absent in this view), `EACCES`/`EPERM` (denied), unreadable
   format, never collected and a previously available counter now lost are
   different results. A lost source on a possible run puts reconciliation
   ahead of readiness.
5. **Row prerequisites.** Review the selected [asset and device list](#row-prerequisites).
   Keep source selection, local availability and demonstrated behavior
   separate. Permissions and empty baselines suggest feasibility only.
   Never test write access by writing. No control changes, device opens,
   signals, mounts, installations, runtime invocations or experiments.

An illustrative sanitized subset follows. These invented values are never
inputs to the real matrix. A missing expected interface requires investigation
even on a machine claiming this revision.

```json
{
  "kind": "simulation", "row": "tokimo-bwrap", "host": "linux/x86_64",
  "kernel": "v6.12", "boot": "B", "sample_ms": 0,
  "observer": "ordinary-A", "worker": "ordinary-B", "delegation": "D",
  "observer_group": "D/watch", "workload_group": "D/leaf", "type": "domain",
  "parent_controllers": ["cpu", "memory", "pids"],
  "parent_subtree_control": ["cpu", "memory", "pids"],
  "ancestor_headroom": "unknown", "migration_exclusion": "unverified",
  "cpu.stat": {"usage_usec": 0}, "cpu.max": "50000 100000",
  "memory.max": 1073741824, "memory.peak": 0, "memory.swap.max": 0,
  "memory.events.local": {"max": 0, "oom": 0, "oom_kill": 0},
  "pids.max": 128, "pids.peak": {"absent": "ENOENT"},
  "cgroup.events": {"populated": 0}, "cgroup.kill": "would-be-writable",
  "project_limit": {"denied": "EPERM"}, "tmpfs_coverage": "unknown",
  "fuse": "unverified", "assets": "not-checked", "starts": 0
}
```

## Membership

[Top-down activation and delegation][delegation] constrain resources and
migration. Use an external launcher/reaper already inside the delegated
parent's subtree, outside the target. A future trial must prove
[`clone3(CLONE_INTO_CGROUP)`][clone] into the exact pinned leaf **before**
any private staging or helper code. Check [destination and common ancestor
permissions][attach] and [namespace visibility][move]. A post-spawn move
misses early charges and descendants already created. Require trusted
denial of migration and new admissions by other actors throughout. No
controller handles, alternate service launcher or shared daemon outside
the account. Check live host TIDs, birth identities and recursive membership
against launch and exit records. Snapshots alone miss short-lived tasks.

For [Bubblewrap][bwargs], the keeper is a thread of the caller already in
the leaf. Its child runs the monitor. A non-root user gets [a user namespace][user]
and the [clone flags][flags] request new mount, PID, IPC, UTS and network
views here. [PID 1 forks][init] and reaps within the namespace. The
init helper, FUSE and other services, boot shell and both commands must
inherit that same host account. Namespace PID changes do not themselves
move cgroups. Use host identities and check all holders of mounts and
namespace references. No KVM or separate guest counters on this row.

## Counters

Use a new leaf held through final collection. Record pre-use, live, step
boundary, stop and post-reap values without resetting counters. Preserve
raw evidence for [budget reconciliation](lifecycle.md#budget-rules).

- **Wall and output.** Use the outside observer's suspend-aware monotonic
  [`CLOCK_BOOTTIME`][clock] on one boot and time namespace. A separate
  deadline path must run even when output stalls. [Pipe capacity and EOF][pipe]
  concern a single pipe. Require byte bounds from original writer through
  each relay, including helper logs, plus two separate drains. There is no
  corresponding v2 whole-phase output cap.
- **CPU.** [`cpu.stat`][cpu] exists even without controller activation.
  Use [flushed][flush] hierarchical [`usage_usec`][stat] minus the fresh
  baseline, compared directly to `1,000 × held cpu_ms`. Do not add user
  and system to the total. Retain throttle counters separately. `cpu.max`
  is bandwidth in µs per period, with `max` unlimited. Check scheduler
  class, [burst and slice behavior][cfs] and parent limits. Exclude RT
  work outside the bandwidth model. Sampling and eventual stop can exceed
  the cumulative allowance. Validate worst-case margin including any
  helper, kernel or service work charged elsewhere.
- **Memory.** [`memory.current`, `memory.max` and `memory.peak`][mem] are
  bytes. Require a finite hard limit with headroom for temporary overshoot,
  fresh [peak without per-FD resets][peak], `memory.swap.max` zero with
  verified zero current and peak swap, plus zswap and huge-page policy.
  Record [`memory.events.local`][local] deltas for `max`, `oom` and
  `oom_kill` at the charging and limiting nodes. Also inspect hierarchical
  events and mount options. A max event need not be an OOM kill. Account for
  page cache, shared mappings, first-charge ownership and uncharged kernel
  work. The [page watermark][water] can race. It can preserve spikes missed
  by sampling but cannot certify an exact synchronized peak.
- **Tasks.** [`pids.max`][pid] gates fork/clone by TID, including threads.
  Capture `pids.current`, `pids.peak` where present and `pids.events` max
  deltas including [local/ancestor semantics][hits] and `pids_localevents`.
  [Attachment][charge] can exceed the limit. [Peak updates][ppeak] can
  race or include a charge rejected higher up. No peak interface means a
  gap, never a substitute final count. Include both sides of VM task splits.

## Storage

One possibility is a pre-existing dedicated XFS project with nonzero ID,
inheritance and enforced hard block and inode quotas. Match [directory tree
membership][xfs] including existing files and the [actual enforcement path][enforce].
Record accounting versus enforcement, block units converted to bytes,
reservation headroom and other mounts. A quota status query may be allowed
while [project limit reads require authority][qperm] the ordinary observer
lacks. Require independently supplied, current limits and usage evidence
or stop. Do not seek elevated access.

Inventory separate [tmpfs size and inode limits][tmp] and memory charges.
The [Bubblewrap base tmpfs][basefs], [additional tmpfs mounts][tmps]
(`/dev`, `/tmp`, `/run`, `/dev/shm`), temporary config files and writable
binds cannot all be certified by a quota on `vm_dir`. The caller supplies
no per-mount `--size` here. A default derived from host RAM can exceed the
allowance. Prove an aggregate bound including additional mounts, remount
authority, FUSE backing, host logs and pending disposal. Apply the same
coverage test to guest tmpfs, shared roots and disk images on the VM paths.

## Termination

[`cgroup.kill`][cg] is a write-only control on a non-root group. For a
future authorized stop, value 1 requests SIGKILL across descendants, with
fork and migration coordination. [The implementation][kill] rejects a
threaded target, skips kernel threads and does not wait for release. The
[fork path][fork] checks a kill in progress. This is no lasting admission
barrier. Require actual authority for the outside guard and exclusion of
later entries. Check the [recursive `populated` flag][pop] returns to 0
on the original boundary after known occupancy, verify member inventories
and account for every known launch. Empty before entry cannot prove no
work occurred. [Zombies][zombie] need separate accounting.

Require an independent parent [subreaper][reap] armed before launch.
Track original children with birth-bound handles such as [pidfds][pidfd].
Collect terminal waits for direct and adopted children, verify no remaining
waitable or running children and reconcile nested reapers. [Adoption][adopt]
depends on ancestry and PID namespace. A guard cannot wait arbitrary
processes. Verify mounts, open files, namespace references, service threads
and storage separately. For both VMs [KVM API section 2][kvm] ties release to the
last VM file reference, including inherited copies. Check all reference
holders and [related kernel references][put], plus the [guest account](lifecycle.md#reconciling-the-four-vms).
One vanished VMM or leader, a stop write or an empty cgroup alone is insufficient.

## Row prerequisites

Check [exact hashes and release revisions][pins], final executable, helper,
firmware and expanded tree digests, ownership, ordinary executable policy
and actual backend separately. Read metadata only. Device presence,
apparent access and a selected wrapper do not prove usability.

- **msb-linux.** [Local CLI only][msb], x86_64 glibc 2.28+, matching
  v0.8.7 pair, embedded agent, libkrunfw 5.6.1 and private materialized
  Alpine amd64 cache. Require usable `/dev/kvm` read/write access later.
  [Agent console][console] and [virtio-vsock support][vsock] do not
  establish a CH-style vhost device requirement. Exclude extra routes.
- **tokimo-ch.** [Force CH][select]. The [probe][probe] checks metadata for
  `/dev/kvm` and `/dev/vhost-vsock` and a CH path. Require an authorized
  KVM host, that probe prerequisite and working [hybrid vsock][ch]. The
  probe cannot prove actual vhost use. Verify [lookup][search] against [boot
  paths][boot], v51.1 static CH, virtiofsd v1.13.3, its [mount namespace][daemon],
  socket space, shared mappings, guest FUSE and TUN policy.
- **tokimo-bwrap.** [Force Bwrap][select]. Verify the ordinary executable
  built from 0.13.1 with libcap and the [musl host helpers][helpers]. Check
  namespace policy, user mappings, requested namespace capabilities,
  `/dev/fuse`, FUSE helper and permitted TUN route. Reject fallback or
  unapproved setup. No KVM or vsock device prerequisite.
- **Both Tokimo rows.** Require a native build, [kernel, initrd and Debian
  rootfs][tok] at their own release revisions, even for Bubblewrap's input
  validation. Verify helper compatibility, protocol, blocked networking,
  rejected host-exec and actual read-only input later. The prior fuser
  cross-build result says nothing about native Linux enforcement.

[tag]: https://github.com/torvalds/linux/commit/adc218676eef25575469234709c2d87185ca223a
[cg]: https://docs.kernel.org/6.12/admin-guide/cgroup-v2.html
[current]: https://docs.kernel.org/admin-guide/cgroup-v2.html
[delegation]: https://docs.kernel.org/6.12/admin-guide/cgroup-v2.html#delegation-containment
[clone]: https://man7.org/linux/man-pages/man2/clone.2.html
[attach]: https://github.com/torvalds/linux/blob/adc218676eef25575469234709c2d87185ca223a/kernel/cgroup/cgroup.c#L6515-L6542
[move]: https://github.com/torvalds/linux/blob/adc218676eef25575469234709c2d87185ca223a/kernel/cgroup/cgroup.c#L5138-L5165
[bwargs]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/src/backends/linux/bwrap/sandbox.rs#L355-L495
[user]: https://github.com/containers/bubblewrap/blob/362936aea0d5c6e70f7af75d2d44b5a914cb4ba2/bubblewrap.c#L2971-L2973
[flags]: https://github.com/containers/bubblewrap/blob/362936aea0d5c6e70f7af75d2d44b5a914cb4ba2/bubblewrap.c#L3057-L3116
[init]: https://github.com/containers/bubblewrap/blob/362936aea0d5c6e70f7af75d2d44b5a914cb4ba2/bubblewrap.c#L3479-L3524
[clock]: https://man7.org/linux/man-pages/man2/clock_gettime.2.html
[pipe]: https://man7.org/linux/man-pages/man7/pipe.7.html
[cpu]: https://docs.kernel.org/6.12/admin-guide/cgroup-v2.html#cpu
[flush]: https://github.com/torvalds/linux/blob/adc218676eef25575469234709c2d87185ca223a/kernel/cgroup/rstat.c#L460-L496
[stat]: https://github.com/torvalds/linux/blob/adc218676eef25575469234709c2d87185ca223a/kernel/cgroup/rstat.c#L608-L636
[cfs]: https://docs.kernel.org/6.12/scheduler/sched-bwc.html
[mem]: https://docs.kernel.org/6.12/admin-guide/cgroup-v2.html#memory-interface-files
[peak]: https://github.com/torvalds/linux/blob/adc218676eef25575469234709c2d87185ca223a/mm/memcontrol.c#L3926-L4005
[local]: https://github.com/torvalds/linux/blob/adc218676eef25575469234709c2d87185ca223a/mm/memcontrol.c#L4161-L4187
[water]: https://github.com/torvalds/linux/blob/adc218676eef25575469234709c2d87185ca223a/mm/page_counter.c#L87-L161
[pid]: https://docs.kernel.org/6.12/admin-guide/cgroup-v2.html#pid
[hits]: https://github.com/torvalds/linux/blob/adc218676eef25575469234709c2d87185ca223a/kernel/cgroup/pids.c#L244-L267
[charge]: https://github.com/torvalds/linux/blob/adc218676eef25575469234709c2d87185ca223a/kernel/cgroup/pids.c#L166-L223
[ppeak]: https://github.com/torvalds/linux/blob/adc218676eef25575469234709c2d87185ca223a/kernel/cgroup/pids.c#L96-L104
[xfs]: https://man7.org/linux/man-pages/man8/xfs_quota.8.html
[enforce]: https://github.com/torvalds/linux/blob/adc218676eef25575469234709c2d87185ca223a/fs/xfs/xfs_trans_dquot.c#L750-L837
[qperm]: https://github.com/torvalds/linux/blob/adc218676eef25575469234709c2d87185ca223a/fs/quota/quota.c#L27-L51
[tmp]: https://docs.kernel.org/6.12/filesystems/tmpfs.html
[basefs]: https://github.com/containers/bubblewrap/blob/362936aea0d5c6e70f7af75d2d44b5a914cb4ba2/bubblewrap.c#L3284-L3297
[tmps]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/src/backends/linux/bwrap/sandbox.rs#L369-L426
[kill]: https://github.com/torvalds/linux/blob/adc218676eef25575469234709c2d87185ca223a/kernel/cgroup/cgroup.c#L4008-L4080
[fork]: https://github.com/torvalds/linux/blob/adc218676eef25575469234709c2d87185ca223a/kernel/cgroup/cgroup.c#L6718-L6756
[pop]: https://docs.kernel.org/6.12/admin-guide/cgroup-v2.html#un-populated-notification
[zombie]: https://github.com/torvalds/linux/blob/adc218676eef25575469234709c2d87185ca223a/kernel/cgroup/cgroup.c#L6367-L6375
[reap]: https://man7.org/linux/man-pages/man2/PR_SET_CHILD_SUBREAPER.2const.html
[pidfd]: https://man7.org/linux/man-pages/man2/pidfd_open.2.html
[adopt]: https://github.com/torvalds/linux/blob/adc218676eef25575469234709c2d87185ca223a/kernel/exit.c#L620-L658
[kvm]: https://docs.kernel.org/6.12/virt/kvm/api.html#file-descriptors
[put]: https://github.com/torvalds/linux/blob/adc218676eef25575469234709c2d87185ca223a/virt/kvm/kvm_main.c#L1383-L1411
[pins]: https://github.com/mess-hq/ShallowThought/blob/a136d0756f5c6034369a3d3a5e007f476c0b1104/examples/iso-0a/evidence/pins.json
[msb]: https://github.com/mess-hq/ShallowThought/blob/a136d0756f5c6034369a3d3a5e007f476c0b1104/examples/iso-0a/microsandbox.md#what-would-have-to-be-present
[console]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/crates/runtime/lib/runner/vm.rs#L2984-L3004
[vsock]: https://github.com/superradcompany/libkrun/blob/6ef82d24963646c5f25d7d29b89dc546a7bfdec3/src/devices/src/virtio/vsock/mod.rs#L8-L43
[select]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/src/api/platform.rs#L51-L101
[probe]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/src/backends/linux/ch/probe.rs#L24-L43
[ch]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/src/backends/linux/ch/vmm.rs#L210-L335
[search]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/src/backends/linux/ch/probe.rs#L94-L146
[boot]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/src/backends/linux/ch/vmm.rs#L160-L207
[daemon]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/src/backends/linux/ch/vmm.rs#L351-L378
[helpers]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/src/backends/linux/bwrap/sandbox.rs#L1559-L1589
[tok]: https://github.com/mess-hq/ShallowThought/blob/a136d0756f5c6034369a3d3a5e007f476c0b1104/examples/iso-0a/tokimo.md#common-admission-and-evidence
