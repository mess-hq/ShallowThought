# ISO.0c.1 · Who can account for both commands?

**Two HOLD, three BLOCKED, zero candidate or workload starts.** If the
owner disappears during the second command, none of these five paths has
shown that an independent party can supply the final bill and prove cleanup.
No candidate host was inspected. Costs, enforcement and active backends remain
unknown. This is the resource feasibility part of [#102][issue].

| Configuration and target | Strongest evidence | First decisive gap | Remaining host work | Smallest next check |
| --- | --- | --- | --- | --- |
| [msb-mac](lifecycle.md#msb-mac) · Apple silicon → Linux arm64 | HVF process model and CLI source | HOLD · no independent machine and helper account | Bind the signed pair, offline image, guest observer and bounded writes | Trace an orphaned machine through the last wait and VM release |
| [tokimo-mac](lifecycle.md#tokimo-mac) · Apple silicon → Linux arm64 | VZ API and prior caller link | HOLD · no independent VM stop receipt after helper loss | Attribute service costs, verify entitlement, guest and private copy | Identify a surviving source for the original VM's terminal state |
| [msb-linux](lifecycle.md#msb-linux) · x86_64 → Linux x86_64 | CLI graph, KVM and v2 source | BLOCKED · no authorized delegated host | Bind KVM references, agent, CLI pair and cache to one account | Review the delegation and device record |
| [tokimo-ch](lifecycle.md#tokimo-ch) · x86_64 → Linux x86_64 | CH launch and early virtiofsd source | BLOCKED · same host prerequisite | Prove early helper coverage, guest, socket and shared memory charges | Match both lookup paths and prerequisite devices |
| [tokimo-bwrap](lifecycle.md#tokimo-bwrap) · Linux x86_64 → same kernel | Fork inheritance and namespace source | BLOCKED · same host prerequisite | Cover namespace tasks, FUSE, temporary mounts and stream queues | Map every writable mount to a finite allowance |

## Read or replay

- [Phase boundary and five lifecycles](lifecycle.md) describe what survives loss.
  [Apple silicon](macos.md) and [Linux x86_64](linux.md) give primary sources
  and read-only preflight procedures. No installation or live probe is part of replay.
- [Matrix](matrix.json) joins each row's `runtime` entry to the same control
  in `controls` and its host's `platforms` entry. Read the named source sections
  together. Each row covers seven limits and a separate teardown check.
  Runtime contributions are partial operations. External controls describe
  required host or trusted guest work. Unsupported means the named interface
  cannot supply that property. All whole-phase guarantees are unmeasured.
- Copy just this directory, enter it and use Python 3.11+ with its standard
  library. No Git, host discovery, candidate, network or account is needed.

```sh
python3 -IB check.py && python3 -B test_check.py
```

Use `python3 -IB check.py --details` for the expanded matrix. The trusted
checker validates the frozen matrix and derives each resource result
in [handoff order][rules]. An unresolved guarantee gives **HOLD**, a missing
prerequisite gives **BLOCKED**. A possible effect takes priority and requires
reconciliation. Version 1 rejects any live claim. Digests bind canonical
JSON for the header, row identities and claims by scope and control. For
multiple edits replay lists changed scopes and controls independently.
Keep the original input and compare it with the pinned matrix before
replaying a clean copy. The ISO.0a hashes identify upstream inputs. Replay
checks consistency without fetching those files or authenticating the
documents or a host.

The [synthetic checks](test_check.py) exercise the [integer model](simulation.py)
separately. Every charged interval must supply all seven counters, including
explicit zeros. Elapsed time, CPU and output are increments. The others
are simultaneous peaks. Each gap identifies the row, affected control or
command, reason and next check. A missing terminal account leaves partial
charges and the reservation outstanding. Coverage, independent
waits, stream continuity and guest reconciliation are fixture assumptions.
The model tests the decisions made from those facts. It cannot establish
the facts, enforce a limit or authorize a trial.

## Scope and next decision

The actual branch base [a136d07][base] matches the brief and merged
[ISO.0a handoff][handoff]. Its [matrix][prior], [pins][pins] and
[build observations][record] used `d184ea1` before #104. The phase contract,
backend and [fixed ARM64 Rust observation][arm] did not change across that
merge. The latter asks whether work can precede a start receipt. It supplies
no measurements here. Keep Go, native Mac execution, lifecycle recovery
(#101), performance comparisons and the later selection decision separate.

Start with the [read-only Linux checklist](linux.md#read-only-preflight) only
after separate host authorization. The smallest later [guard check](lifecycle.md#one-future-guard-check)
uses the same-kernel path to avoid reliance on guest attestation. A missing
mount budget or incomplete writer inventory stops it before dispatch. This
ordering selects a question, without ranking runtimes. No trial is approved.

[issue]: https://github.com/mess-hq/ShallowThought/issues/102
[base]: https://github.com/mess-hq/ShallowThought/commit/a136d0756f5c6034369a3d3a5e007f476c0b1104
[handoff]: https://github.com/mess-hq/ShallowThought/blob/a136d0756f5c6034369a3d3a5e007f476c0b1104/examples/iso-0a/iso-0c.md
[prior]: https://github.com/mess-hq/ShallowThought/blob/a136d0756f5c6034369a3d3a5e007f476c0b1104/examples/iso-0a/matrix.json
[pins]: https://github.com/mess-hq/ShallowThought/blob/a136d0756f5c6034369a3d3a5e007f476c0b1104/examples/iso-0a/evidence/pins.json
[record]: https://github.com/mess-hq/ShallowThought/blob/a136d0756f5c6034369a3d3a5e007f476c0b1104/examples/iso-0a/evidence/record.json
[rules]: https://github.com/mess-hq/ShallowThought/blob/a136d0756f5c6034369a3d3a5e007f476c0b1104/examples/iso-0a/check.py#L48-L75
[arm]: https://github.com/mess-hq/ShallowThought/blob/a136d0756f5c6034369a3d3a5e007f476c0b1104/examples/isolated-runner/owner-loss.md#arm64-v3-observation
