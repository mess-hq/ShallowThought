# Can one pair explain Sweep's CPU gap?

One matched pair per workload can show whether a profiler distinguishes
polling from construction. Ordinary variation could also produce a gap.
User-space samples leave kernel work unattributed. **Hold tuning.**

The [archived Sweep #92 evidence](../README.md) shows paired median
process CPU differences of +102.30 ms on `tree` and −31.55 ms on `wide`
(Sweep minus gdu). The 10 and 25 µs cap comparisons are synthetic.
The scripted reviewer draws no causal conclusion from either.

## Short terminal transcript

These excerpts follow the release binary in a disposable home. The
researcher, author and reviewer are scripted. The driver enters fresh
codes and omits them here, along with identifiers and plan details.

```text
› g
› d
Codex · offline-planner · up to 3 calls · 300 seconds total
› l
Plan v1 · Methodology review · Revision needed
Claim at risk · Decide whether polling explains the repeatable CPU gap.
Why · One pair per workload leaves run variation unresolved. User-space samples cannot identify kernel costs.
Smallest change · Check whether profiles separate polling from construction. Keep tuning on hold.
› approve
Decision unavailable. Methodology review blocks approval. Use method to inspect or change to correct the plan.
› change
› Make this a feasibility check only. Keep all filesystem checks.
Codex · offline-planner · one correction to v1 · up to 2 read-only calls · 300 seconds maximum in total
```

The client closes after consent. The owner finishes, then stops. The
driver removes the checkout, provider and operator file before reopening
by proposal ID. A second assessment supports the narrower decision.

```text
Plan v2 · Methodology reviewed · Ready for your decision
Can establish · Whether samples distinguish polling from construction.
Still unknown · Repeatability, kernel attribution and the value of tuning.
Limitation · A single host limits generalization.
Before running · Obtain separate approval and a budget before collecting user-space profiles.
› method
› diff
› approve
Approve plan v2 as written? Approval spends nothing.
Plan v2 · approved
Design only. No evaluator has been created. No experiment has run.
```

## Check the evidence offline

Use the pinned Rust toolchain and Python 3.11+ on Linux or macOS. Start
in the repository root with dependencies cached and a new output directory.

```sh
cargo build --locked --release --offline
python3 -B examples/planning/methodology.py target/release/tho target/methodology-92
(cd target/methodology-92 && shasum -a 256 -c SHA256SUMS)
python3 -B examples/planning/test_methodology.py target/release/tho
```

The [driver](../methodology.py) checks five fresh processes and separate
working directories. `wire.json` captures exactly what the double receives
in order, including each request and its stdin and schema digests.

| Operation | Processes | Calls |
| --- | --- | ---: |
| Plan | Selection, proposal, methodology review | 3 |
| Change | Correction, new methodology review | 2 |
| Inspect, reopen and approve | Local replay and decision | 0 |

Compare `before.json` and `after.json` with the
[frozen comparison](../review-92/after.json). Only `decision` and `stop`
change within the plan. Both variants retain user and system CPU counters,
one pair per workload, equal allocated totals, identity and automount
checks. The correction is stored separately and the new plan names its
parent. The reviewer sees the corrected design and the researcher's words.
The first verdict and the author's summary stay out of that request.

`assessments.json` contains the two bounded results and their verified
identities. `approval.json` records the local human action on the second
plan and assessment. `terminal.txt` contains the full redacted session.
Private launch settings stay in the disposable home. These public files
document the rehearsal. The driver verifies the private journal before
removing it. IDs, timings and digests vary between runs.

The [acceptance suite](../test_methodology.py) also checks a counterexample
with no project files, broken and missing assessments, owner loss, stale
confirmations, withdrawal and old receipts. The [earlier review](../review-92/)
adds a separate question and an offline decision on an unchanged design.
No live reviewer, benchmark or evaluator ran. Live judgment quality, cost
and the actual source of Sweep's CPU usage remain unknown.
