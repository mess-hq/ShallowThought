# Supervised evidence for one comparison

The [evidence reader](questions.md#supervise-one-comparison) supports two
Sweep #92 comparisons. Starting a new comparison awaits a desktop path. The assignment, evaluator, reviewed installation,
collector and grant must all match the same plan.

* **Does a shorter poll help?** The [paired workflow](../examples/sweep-92/poll/)
  uses the built-in collector, private setup version 2, three pinned Linux
  builds and one warm tree. A fresh qualification and human review precede
  a grant for at most two blocks. The owner independently checks the
  measurements, evaluator answers and stopping rule on every replay.
* **Can user stacks separate two activities?** The [profiling plan](../examples/evaluator-controls/sweep/plan.json)
  uses the external adapter described below. It leaves tuning open.

**Keep real work on hold.** The [installation observation](../examples/isolated-runner/qualification.md)
belongs to one exact executable. No private inputs, scanner, profiler or
execution authority ship with the release. The deterministic
[walkthrough tests](../src/experiment/planning/review/evaluator/tests/qualification/released/supervision.rs)
inject observations into the grant, service job, journal and reader.

## Who supplies each input

| Input | Source and scope |
| --- | --- |
| Question and design | The current approval names the exact proposal, plan revision, methodology review, constraints and permissions. |
| Program | One counted public-contract draft with the maintainer assignment, complete isolated qualification and any required human review. |
| Execution boundary | The administrator-reviewed report pins this host installation, release, compiler, linker, import map and policy. A changed identity needs a new decision. |
| Project measurements | The operator pins the private setup and builds. Only the profiling plan takes an external collector. |
| Start permission | A fresh code for this experiment only. It covers one comparison on the displayed terms. |

## Profiling with collector protocol v1

The adapter is trusted local code running with the operator's permissions.
Review it and every project input before use. It must verify the requested
builds and setup, limit itself to the specified single summary scan,
observe only user-space stacks, respect the budget and wait for all of
its children. It must stay in its process group. The service enforces
the outer time and stream limits, supervises the group and records
its status. There is no project sandbox, CPU or memory containment.
A lost service cannot guarantee termination of a trusted collector.
Its outstanding intent holds the slot until ownership can be reconciled.
Do not use this interface for untrusted commands or provider-written code.

### Files and records

The private home contains two ordinary, single-link files owned by the
operator with no group, other or special mode bits. `collector` is a
reviewed Linux ARM64 ELF image up to 64 MiB. `collection.json` is a
UTF-8 object up to 16 KiB. These are illustrative values only.

```json
{
  "version": 1,
  "collector_sha256": "1111111111111111111111111111111111111111111111111111111111111111",
  "sweep_revision": "2222222222222222222222222222222222222222",
  "sweep_sha256": "3333333333333333333333333333333333333333333333333333333333333333",
  "gdu_revision": "4444444444444444444444444444444444444444",
  "gdu_sha256": "5555555555555555555555555555555555555555555555555555555555555555",
  "sampler_sha256": "6666666666666666666666666666666666666666666666666666666666666666",
  "tree_sha256": "7777777777777777777777777777777777777777777777777777777777777777",
  "wide_sha256": "8888888888888888888888888888888888888888888888888888888888888888",
  "host": "one reviewed ARM64 guest",
  "permissions": "ordinary user",
  "filesystem": "ext4",
  "cache_state": "warm",
  "summary_scope": "one filesystem",
  "workers": 4,
  "samples_per_scan": 1000,
  "scan_ms": 10000,
  "total_ms": 240000
}
```

Use lowercase commit IDs for both revisions and SHA-256 for each
executable and fixture definition. Use short, visible ASCII descriptions
up to 128 bytes for the common conditions. Set 1–256 workers, at most
1,000,000 samples per scan, 1–120,000 ms per scan and at most 720,000 ms
overall, including the confirmation wait. A shorter overall remainder
limits the next operation. Cleanup still has to finish.

The owner takes a fresh snapshot of the pinned image. Each invocation
gets an empty environment, private working directory, no arguments and
one compact UTF-8 JSON request on stdin through EOF. The keys in byte
order are `version` (1), `attempt` (the grant ID followed by `-scan-N`),
`id`, `workload`, `tool`, `round` (1), `stacks` (`user`) and `setup`
(the complete object above). Compute the request digest from the
received bytes. Each scan has independent 65,536-byte stdout and stderr
caps. Neither the brief nor the program nor a private answer key is sent.

| N | id | workload | tool |
| --- | --- | --- | --- |
| 1 | o1 | tree | sweep |
| 2 | o2 | tree | gdu |
| 3 | o3 | wide | gdu |
| 4 | o4 | wide | sweep |

Exit successfully with one JSON object on stdout.

| Key | Required value |
| --- | --- |
| `request_sha256` | Digest of the exact request for this attempt |
| `observed` | A complete setup object derived from the checked local conditions, matching the approved setup |
| `observation` | One [public scan object](../examples/evaluator-controls/sweep/public/contract.md#input) with the exact ID, workload, round and tool |

Require successful scans, nonnegative CPU times, positive wall time
within budget, allocated bytes, user stacks and positive total samples
within budget. Sweep must report both filesystem checks enabled and
all four label counts. gdu reports only `other`. A missing label is
different from a measured zero. Stop at a failed scan, mismatched setup,
lost safeguard, malformed output or unequal paired totals. Keep the
failure bytes and issue no further request. A mixed sample is a measured
negative answer to distinguishability. With zero mixed samples, require at
least one polling or construction sample for a positive answer. With only
unrelated samples the check is blocked. Historical v1 grants retain their
original interpretation on replay. Fresh grants use `user-space-pairs-v2`.

The owner constructs only the public version 1 observation input for the
evaluator. A fresh isolated build and a single run share the reviewed
[phase limits](../examples/isolated-runner/qualification.md#what-the-selection-covers).
Compilation and linking share a counter. The trial consumes the sealed
artifact from this build. There are at most four collector invocations,
three evaluator tool starts, zero model calls and zero retries.

## Verification and recovery

Inspection cannot grant authority. Admission rechecks the selected
installation, setup, tested bytes, decision and review in the private
owner. The confirmation includes the previous journal digest. A competing
confirmation, even for the same bytes, cannot spend a used reservation.
The first human acceptance installs the experiment journal in format 10
or later. A shorter-poll review or fresh comparison advances the format
to 11 in the same transaction. An older owner cannot take over that slot.

Before each effect the owner commits an intent. Disconnecting the client
leaves the owner in charge. A cancellation can still leave a committed
phase running. The owner distinguishes three cases.

* A refusal before sending consumes the attempt with zero starts for that
  phase. This includes a failed exclusive directory creation, reservation
  or guard spawn. Existing files and partial reservations stay intact.
  After a guard exists, the owner must confirm its disposal even when
  the trial is refused.
* A known collector launch with uncertain cleanup counts as a start. The
  owner keeps any bounded partial output privately and leaves the receipt
  open. A lost intent acknowledgment with no launch witness leaves a
  possible charge. Both hold the slot through restart.
* A guard checkpoint can survive a rejected reply. The owner preserves
  the last checkpoint, the rejection digest and bounded rejected bytes
  separately from any withdrawal, cancellation and guard disposal failure.

The owner and guard read the same UTC and boot clocks. They use the
larger elapsed time in microseconds since preview. For a scan or guarded
phase, the offset is read before the local timer starts so a pause
between samples counts once. Staging counts toward the scan deadline.
Before launch and on every poll, the owner checks both that deadline
and the whole grant.

Each phase must start at or after its intent. The owner checks the start
and latest reading before acknowledging each checkpoint. Replay checks
that interval against the saved observation time even when no final
receipt arrived. The reader allows less than one millisecond at the end
for UTC clock resolution.

Only a witnessed execution of the expected image counts. The owner and
reader check the attempt, tool, staged image, live child at release,
remaining budget and any archive or sealed artifact handed on. Losing the
later start acknowledgment leaves that charge intact. The qualification
reader also verifies a pending checkpoint against the frozen assignment
before counting starts. Each phase needs a distinct scratch directory and
must start after the preceding phase has finished, even if delivery fails.
A rejected checkpoint contributes no confirmed starts.

If a phase exhausts its budget while a truncated capture awaits
acknowledgment, the final counters determine the stop reason. The capture
and any earlier output stop request must still match exactly. If the
watchdog reaches the wall limit between polling the counters and checking
the deadline, it records the elapsed time at that check. A later final
reading cannot justify an early stop. A late receipt counts toward effort
and cannot support a completed finding.

Missing delivery, uncertain cleanup or an unconfirmed guard exit holds
the slot through restart. Recovery dispatches nothing. If another draft
holds the slot, a blocked preview names the draft when the journal verifies
it. Find the proposal ID with `tho history DRAFT_ID` and read its evidence. After
cancellation the owner can still owe receipts and cleanup. A recovered
hold has no worker to cancel. Preserve the private evidence and never
delete records to free the slot.

`tho history PROPOSAL_ID evidence` checks the ordered journal and independently
replays qualification, scan order, inputs, statuses, artifact handoff,
limits, citations, units and amounts. Sweep minus gdu is reported for
user CPU, system CPU and wall time. The entire CPU difference remains
unattributed. Label counts alone do not apportion CPU. Tuning stays
blocked. Neither the reader nor the evaluator can independently prove
how faithfully a trusted sampler classified its stacks.

For transfer, privately pin the settled experiment digest before taking
a consistent SQLite backup. Use the [offline reader](questions.md#supervise-one-comparison)
on the copy. The pin is the SHA-256 of the exact canonical event bytes in
`experiment_events.body`, including its predecessor. The database alone
cannot detect an adversary replacing all bytes and their hashes. A private
copy can contain sensitive project output and provider material. Never
commit it. The operator owns the separate decision to adopt any result.
