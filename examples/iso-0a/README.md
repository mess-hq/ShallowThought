# ISO.0a · Local isolation feasibility

**No row qualifies for a trial. Zero runtime starts.** The host still needs
to identify a workload after a lost reply, enforce a whole phase and verify
that cleanup finished. This study makes no runtime choice.

| Configuration | Execution target | Best local evidence | [Lifecycle #101](iso-0b.md) | [Resources #102](iso-0c.md) |
| --- | --- | --- | --- | --- |
| msb-mac · HVF | Mac arm64 → Linux arm64 | CLI build stopped at missing guest agent | HOLD · name reuse | HOLD · phase observer |
| msb-linux · KVM | Linux x86_64 → Linux x86_64 | Tagged dependency graph | HOLD · name reuse | BLOCKED · Linux host |
| tokimo-mac · VZ | Mac arm64 → Linux arm64 | Rust caller linked, never run | HOLD · process-local handle | HOLD · phase observer |
| tokimo-ch · Cloud Hypervisor | Linux x86_64 → Linux x86_64 | Explicit cross-check stopped at fuser | HOLD · process-local handle | BLOCKED · Linux host |
| tokimo-bwrap · Bubblewrap | Linux x86_64 → same kernel | Explicit cross-check stopped at fuser | HOLD · process-local handle | BLOCKED · Linux host |

[CLI trace](microsandbox.md) · [Tokimo trace](tokimo.md) ·
[Disposable Cargo controls](probes/README.md) · [Capability matrix](matrix.json)

The planning and actual base were both
[`d184ea1`](https://github.com/mess-hq/ShallowThought/commit/d184ea12086e57b2bd5c103bceb36e718b002603).
The build host was Apple silicon macOS 26.7.3 with Rust 1.100.1.
No verified runtime home, authorized disposable Linux x86_64 host or
surviving guard was available. Hypervisor support on a build host cannot
prove admission. Linux execution would say nothing about native Mac workloads.
The local Rust SDK and product SQLite graphs conflict. The external CLI
has a separate dependency graph.

## Check a copy

Copy this directory anywhere, enter it and run this one command with Python
3.11+ and its standard library. No Git checkout, network, account, candidate,
image, installation or guest is used.

```sh
python3 -IB check.py && python3 -B test_check.py
```

The [record](evidence/record.json) separates host observations and gaps from
the [source and release pins](evidence/pins.json) and [Cargo excerpts](evidence/cargo.txt).
Asset hashes and sizes are upstream metadata. `selected_asset_bytes` sums
the listed release files plus the Alpine layer where applicable. It counts
the CLI bundle once, includes Bubblewrap source for that row and excludes
registry metadata, toolchains, Rust builds and expanded storage. No runtime
artifact or image was downloaded or redistributed.

The checker pins the record, verifies its inputs
byte for byte, checks control assignments and reconstructs all five rows and
both verdicts. Keep LF endings. This checks consistency given a trusted checker.
It cannot authenticate a host or prove that a run took place.
[Simulation](fixtures/asymmetric.json) exercises the rules in tests only.

For each row combine `controls.all` with its `profile`. Runtime-provided
means the pinned implementation offers the named operation. Host-provided
means the proposed trial needs an external control. Shared requires both.
Unsupported refers to this interface. Unknown needs evidence. These labels
describe responsibility. No enforcement was measured.

## How to read the decisions

Uncertain effects always **HOLD** new work. Then evaluate each track's
first prerequisite independently. Lifecycle first requires stop authority
bound to the original attempt. Resources first requires a surviving Mac
phase observer or access to the proposed delegated Linux host. Check Linux
availability for lifecycle too, then row assets, common admission and the
track's recovery or accounting controls. **HOLD** identifies the first
unresolved control. **BLOCKED** identifies a missing prerequisite. Later
gaps still apply. **READY FOR TRIAL** would require all those gates to be
met for that track and separate human review. Version 1 contains only
non-launch evidence. New observations need a separate reviewed record.

## Before any start

The smallest next check is offline. Give an independent observer an intent
for A, a lost reply, and a different attempt B with A's display name. It
must hold A's charge, decline both deletion and redispatch, and leave B
alone. For resources first show that the observer can account for and stop
the exact phase independently of the caller. See the two handoffs.

Only after separate approval and verified admission, the traces specify one
possible guard check per row. Freeze one fresh identity and a synthetic
empty read-only baseline, zero retries, no network, no siblings, provider
homes, credentials or evaluator keys. Require the exact two stream markers
and nonzero workload exit. Propose an outer envelope per attempt including
preparation of private writable state, launcher, machine, helpers and teardown.
Allow 60 s wall, 30 s cumulative CPU, 2 GiB peak memory, 256 tasks, 8 GiB
total private storage and 4 KiB per output stream. Include a five-second
workload deadline and reserve ten seconds inside the outer bound for cleanup.
Reject before launch if these bounds or attribution cannot be supported.

Persist the reservation before dispatch. Require an independent observer
outside the kill boundary to bind immutable process and workload identities,
retain the streams and final usage, stop the group, reap and verify empty
process, mount and storage inventories. A definite pre-dispatch refusal is
`NotStarted`. A missing receipt, lost reply, client detach, dead owner or
disappeared container cannot establish it. Only positive whole-attempt
verification permits `Confirmed`. Otherwise preserve `Unknown`, charges,
private state and evidence for reconciliation. No automatic retry.

## Comparison baseline

The [phase contract][limits] has seven positive limits across descendants.
Held limits may only tighten. Retain at most the smaller of 65,536 bytes
and each stream limit. The [test backend][backend] separates launch from
workload entry, missing measurements from lost ones, and leader exit from
group cleanup. It refuses incomplete confinement.

The committed [ARM64 v3 observation][v3] covered one fixed Rust fixture
on a Debian 13.8 Linux aarch64 guest. Seven launches, seven releases and
zero retries included live CPU and wall stops, memory kills and a bounded
scratch filesystem. All 14 reopens held new work, even with intent alone
after a real start. These are comparison questions for the guard. They
supply no Go, candidate or cross-platform evidence.

[limits]: https://github.com/mess-hq/ShallowThought/blob/d184ea12086e57b2bd5c103bceb36e718b002603/src/experiment/execution/record.rs#L60-L110
[backend]: https://github.com/mess-hq/ShallowThought/blob/d184ea12086e57b2bd5c103bceb36e718b002603/src/experiment/process/isolated/backend.rs
[v3]: https://github.com/mess-hq/ShallowThought/blob/d184ea12086e57b2bd5c103bceb36e718b002603/examples/isolated-runner/owner-loss.md#arm64-v3-observation
