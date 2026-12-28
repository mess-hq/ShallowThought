# Apple silicon · read-only feasibility

Scope is an ordinary user on **macOS Tahoe 26**, running an arm64 Linux
guest. Apple's public API descriptions below were read on 2026-12-28.
Implementation examples are from [XNU 12377.121.6][xnu] at `ac9718f`.
This is a source reference, without a claim that it matches the exact build
of ISO.0a's macOS 26.7.3 build machine. No local observations, native Mac
workloads or conclusions about other OS versions or private services.

## VM authority

- **msb-mac.** [Hypervisor, Virtual Resource Mapping and Example VM Life
  Cycle][hv] map one VM to its process, vCPUs to threads and guest pages to
  host mappings. The [machine][msb] needs `com.apple.security.hypervisor`.
  Inspect the final signature, including the pinned [library validation
  exception][ent], and the loaded firmware pair. The [execution-time API][time]
  returns cumulative ns per vCPU on its owning thread. It omits other
  work and is not a transferable counter. [Destroy][destroy] targets the
  current process's VM. A confirmed machine death is strong evidence that
  those vCPU threads ended. The reviewed APIs supply no independent final
  resource bill or postmortem destroy acknowledgement for that instance.
- **tokimo-mac.** [VZVirtualMachine][vz] is a live control object in the
  [Rust caller][tok]. Its executable needs [`com.apple.security.virtualization`][vent].
  [Configuration][config] validates devices, CPU count and guest-visible
  memory size. It does not cap host services. [Request][request] asks the
  guest to exit. [Stop with completion][stop] can forcibly stop a running or
  paused VM and report success or error. [Delegate callbacks][delegate]
  distinguish guest stop from an error. These are stronger than a delay
  while the object and its queue survive. The pinned caller's [stop path][drop]
  doesn't await that completion. No way to reattach to the same live object,
  retrieve its final counters or independently verify teardown after caller
  death was established from these interfaces. Do not infer that a VM lives
  on, or that all services are gone.

## Observation and limits

| Mechanism and holder | What can survive the owner | Gap for both rows |
| --- | --- | --- |
| Outside watchdog with Swift [ContinuousClock][clock] (macOS 13+) | Runs a monotonic deadline including sleep independently of the caller and drains | Instants are local. Persist elapsed intervals. Loss or descheduling of the watchdog can lose the deadline or delay stop |
| Outside same-user sampler using [`proc_pid_rusage`][usage] and [task info][thread] | A permitted query can cover a known live or still-available zombie process for rusage. [XNU][foot] exposes CPU and child fields, start time, footprint peak and logical writes. Task info gives a thread snapshot | [Policy][policy] may deny access. After reap the process can disappear. No continuous membership, synchronized aggregate high-water mark, swap bound or attempt-local OOM log follows from a set of snapshots |
| Parent observer using [`wait4`][wait] and [`getrusage`][rusage] | A child wait can retain CPU. [Child usage][roll] may already include collected grandchildren. `ruadd` sums CPU and takes the larger RSS maximum | Do not add overlapping waits and samples. [Orphans can go to init][orphan]. Their final waits need not reach this parent. A largest single RSS peak can miss concurrent memory |
| Outside kqueue subscriber, [`EVFILT_PROC`][event] | An attached knote can signal exit. Exit status requires parent or appropriate signal authority. Check [birth identifiers][birth] where available | Registration can miss early exits. [XNU rejects recursive tracking][watch]. Status supplies neither final usage nor a wait for unrelated children. Losing the subscriber loses this evidence |
| Outside signal authority over a [process group][kill] | May reach current authorized members while the observer survives | [Session changes][session] can separate descendants. A prior PID check cannot bind a later group signal to a generation. No independent VM service inventory |
| Process [rlimits][limits] held by each restricted process | CPU seconds per process, single-file size and UID-wide process count can restrict individual operations | [Address space][as] is per map. These scopes cannot pool CPU across commands, limit all live thread and guest tasks to 256, hold host peak bytes or cap total private writes |
| OS [resource coalition accounting][recount] or Endpoint Security subscriber | A coalition is a possible aggregate. Process notifications could corroborate the inventory | [Management][coal] checks privileged coalition membership. No ordinary-user private attempt coalition is established. [Endpoint Security][es] requires an Apple-granted entitlement and notifications alone cannot enforce a budget |
| Observer holding a pre-existing dedicated [APFS volume quota][quota] | The volume limit bounds allocation independently of process exit. Reserve size only earmarks capacity | A volume can miss external caches, helper logs, temp roots or guest tmpfs. Require mapping and positive reclamation including [snapshots][snap]. Quota is neither cumulative writes nor a physical-growth measurement |

Normal waits, clocks, pipes and file metadata rely on ordinary access and
process relationships. No substitute entitlement for global inspection or
permission to change storage is assumed. Require a drain outside each caller
for both raw streams with [upstream writer coverage](lifecycle.md#budget-rules).
A pipe cannot recover bytes never delivered to it.

## Two-process proposal

Give a dedicated custodian the per-attempt state. An independent parent
owns the reservation, wall timer, watcher, drains, waits and final journal.
In the CLI case the custodian supervises the original CLI and machine.
Only the machine has the HVF instance. In the VZ case the custodian must
itself host the signed caller and hold the object on the correct queue.
Both would need an independently verifiable guest channel.

| Failure | What remains | First unanswered check |
| --- | --- | --- |
| Requesting owner dies during step two | Both processes could continue custody | Can the parent verify complete host and guest charges and close admission without relying on an owner event? |
| CLI custodian dies before its receipt | Parent may observe the custodian exit. Original machine, helpers or relay can be unaccounted for | **msb-mac HOLD.** Show independent membership and final waits for the original machine and all helpers from preparation onward, even after reparenting |
| VZ custodian dies during shutdown | Parent may retain caller status, partial bytes and counters. Completion could be lost with the object | **tokimo-mac HOLD.** Identify a surviving source binding VM termination and host service costs to this instance |
| Observer dies or loses a counter | Custodian might still have control. Only previously committed records are assured by the proposal | Who independently owns the deadline, stop authority and last charge now? Keep effects unknown. Do not replace a lost observation with a custodian assertion |

## Read-only preflight

For a separately authorized disposable system only, review its OS build,
arm64 identity, effective ordinary-user policy, reported hardware support,
final signing data, asset digests, read-only baseline and pre-existing
quota and mount inventory. Match [CLI][msb] or [VZ][tok] prerequisites
separately. Record missing, inaccessible and unverified fields distinctly.
Require a written account of who retains each wait, guest receipt, queue,
cap and disposal proof if either process disappears. The smallest Mac
check is to reconcile a synthetic orphan or lost callback against that
account. Stop there until the respective gap above is closed. No entitlement
changes, VM API calls, process actions or volume setup.

[xnu]: https://github.com/apple-oss-distributions/xnu/releases/tag/xnu-12377.121.6
[hv]: https://developer.apple.com/documentation/hypervisor
[time]: https://developer.apple.com/documentation/hypervisor/hv_vcpu_get_exec_time(_:_:)
[destroy]: https://developer.apple.com/documentation/hypervisor/hv_vm_destroy()
[msb]: https://github.com/mess-hq/ShallowThought/blob/a136d0756f5c6034369a3d3a5e007f476c0b1104/examples/iso-0a/microsandbox.md#what-would-have-to-be-present
[ent]: https://github.com/superradcompany/microsandbox/blob/0d33a45a4f2aaea690da2aeef0d5b8a81317dbd0/msb-entitlements.plist
[vz]: https://developer.apple.com/documentation/virtualization/vzvirtualmachine
[tok]: https://github.com/mess-hq/ShallowThought/blob/a136d0756f5c6034369a3d3a5e007f476c0b1104/examples/iso-0a/tokimo.md#common-admission-and-evidence
[vent]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/packaging/macos/vz.entitlements
[config]: https://developer.apple.com/documentation/virtualization/vzvirtualmachineconfiguration
[request]: https://developer.apple.com/documentation/virtualization/vzvirtualmachine/requeststop()
[stop]: https://developer.apple.com/documentation/virtualization/vzvirtualmachine/stop(completionhandler:)
[delegate]: https://developer.apple.com/documentation/virtualization/vzvirtualmachinedelegate
[drop]: https://github.com/tokimo-lab/tokimo-package-sandbox/blob/cd088a117a5c62e66fefcceb5915bd81280a250d/src/backends/macos/sandbox.rs#L326-L355
[clock]: https://developer.apple.com/documentation/swift/continuousclock
[usage]: https://github.com/apple-oss-distributions/xnu/blob/ac9718fb1af618d5ce8678d0dc6e8a58f252216f/bsd/kern/proc_info.c#L3852-L3880
[thread]: https://github.com/apple-oss-distributions/xnu/blob/ac9718fb1af618d5ce8678d0dc6e8a58f252216f/bsd/sys/proc_info.h#L127-L145
[foot]: https://github.com/apple-oss-distributions/xnu/blob/ac9718fb1af618d5ce8678d0dc6e8a58f252216f/bsd/kern/kern_resource.c#L3384-L3421
[policy]: https://github.com/apple-oss-distributions/xnu/blob/ac9718fb1af618d5ce8678d0dc6e8a58f252216f/bsd/kern/proc_info.c#L3193-L3235
[wait]: https://github.com/apple-oss-distributions/xnu/blob/ac9718fb1af618d5ce8678d0dc6e8a58f252216f/bsd/kern/kern_exit.c#L3036-L3168
[rusage]: https://github.com/apple-oss-distributions/xnu/blob/ac9718fb1af618d5ce8678d0dc6e8a58f252216f/bsd/kern/kern_resource.c#L1788-L1861
[roll]: https://github.com/apple-oss-distributions/xnu/blob/ac9718fb1af618d5ce8678d0dc6e8a58f252216f/bsd/kern/kern_exit.c#L2645-L2658
[orphan]: https://github.com/apple-oss-distributions/xnu/blob/ac9718fb1af618d5ce8678d0dc6e8a58f252216f/bsd/kern/kern_exit.c#L2580-L2619
[event]: https://github.com/apple-oss-distributions/xnu/blob/ac9718fb1af618d5ce8678d0dc6e8a58f252216f/bsd/sys/event.h#L255-L278
[birth]: https://github.com/apple-oss-distributions/xnu/blob/ac9718fb1af618d5ce8678d0dc6e8a58f252216f/bsd/kern/proc_info.c#L1539-L1548
[watch]: https://github.com/apple-oss-distributions/xnu/blob/ac9718fb1af618d5ce8678d0dc6e8a58f252216f/bsd/kern/kern_event.c#L1095-L1150
[kill]: https://github.com/apple-oss-distributions/xnu/blob/ac9718fb1af618d5ce8678d0dc6e8a58f252216f/bsd/man/man2/kill.2#L62-L124
[session]: https://github.com/apple-oss-distributions/xnu/blob/ac9718fb1af618d5ce8678d0dc6e8a58f252216f/bsd/man/man2/setsid.2#L49-L65
[limits]: https://github.com/apple-oss-distributions/xnu/blob/ac9718fb1af618d5ce8678d0dc6e8a58f252216f/bsd/man/man2/getrlimit.2#L73-L104
[as]: https://github.com/apple-oss-distributions/xnu/blob/ac9718fb1af618d5ce8678d0dc6e8a58f252216f/bsd/kern/kern_resource.c#L1647-L1667
[recount]: https://github.com/apple-oss-distributions/xnu/blob/ac9718fb1af618d5ce8678d0dc6e8a58f252216f/doc/observability/recount.md#high-level-interfaces
[coal]: https://github.com/apple-oss-distributions/xnu/blob/ac9718fb1af618d5ce8678d0dc6e8a58f252216f/bsd/kern/sys_coalition.c#L220-L246
[es]: https://developer.apple.com/documentation/bundleresources/entitlements/com.apple.developer.endpoint-security.client
[quota]: https://support.apple.com/guide/disk-utility/add-delete-or-erase-apfs-volumes-dskua9e6a110/mac
[snap]: https://support.apple.com/guide/disk-utility/dskuf82354dc/mac
