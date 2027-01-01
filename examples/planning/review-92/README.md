# Review the Sweep #92 investigation offline

**Decision in this fixture — hold tuning.** The archived paired median
CPU gap (Sweep minus gdu) is +102.30 ms on `tree` and −31.55 ms on
`wide`. Both the 10 µs and 25 µs polls are synthetic. These numbers
do not attribute CPU to polling. The [original fixture](../README.md)
documents the sources and the difference between builds.

The [historical terminal transcript](terminal.txt) used an earlier release with
a scripted Codex executable. The researcher corrects the available
profiling mode once. The terminal operator and all replies are scripted.
The receipt belongs to this disposable test home only.

| Step | Inspect | Codex double calls |
| --- | --- | ---: |
| Plan from draft revision 2 | [Original identity and plan](before.json) | 2 |
| Reopen and check sources after removing the checkout | [Plan v1 and archived excerpts](terminal.txt#L83-L302) | 0 |
| Ask why the 25 µs poll should wait | [Answer and checked quotes](terminal.txt#L303-L367) | 1 |
| Request user-space profiles only and keep all filesystem checks | [Correction and local diff](terminal.txt#L368-L452) | 1 |
| Inspect the exact changes and complete plan | [Plan v2](after.json) | 0 |
| Approve that revision and require later evaluator review | [Full preview](terminal.txt#L578-L669) and [receipt](approval.json) | 0 |
| Stop the owner, remove provider and operator settings and reopen by ID elsewhere | [Recovered decision](terminal.txt#L703-L724) | 0 |

The approved design preserves both workloads, matched allocated totals,
identity and automount checks. Kernel attribution stays unresolved. Report
unexplained CPU and hold tuning if the samples cannot separate polling
from construction. Collecting profiles still needs a budget and permission.

## Reproduce

The table and checksummed files preserve the original ST.2i session.
Its menu actions are historical. The current [typed test client](../client.py)
records previews and release history reads in `inspection.txt`.
The current driver uses **three** calls for planning and **two** for the
correction because each resulting plan gets a fresh methodology review.
The question still takes one call. Reopening and approving remain local.
See the [current blocked and corrected example](../methodology-92/).

Use Python 3.11+ and the pinned Rust toolchain on Linux or macOS. Start
at the repository root with the locked dependencies cached. Choose an
output directory that does not exist.

```sh
cargo build --locked --release --offline
python3 -B examples/planning/review.py target/release/tho target/review-92
python3 -B examples/planning/test_review.py target/release/tho
(cd examples/planning/review-92 && shasum -a 256 -c SHA256SUMS)
```

The [driver](../review.py) checks the actual stdin and response schemas,
compares the original record before and after review, verifies every
event link, independently reconstructs the identities and checks the
[original call counts](calls.json) against the two additional reviews. It never imports a public plan into the
database. The [suite](../test_review.py) checks the committed example
and a fresh run, including an approval of unchanged v1 with no provider.

`SHA256SUMS` covers the published files as written. The plan and decision
digests in the transcript use compact UTF-8 JSON in the saved field order.
For this session the plan v2 SHA-256 is
`9566353970b1d257f6b311aba787fb54534713cb71f867e8aac0a6f89472aebc`.
The receipt binds this digest to the source and its v1 parent through
the [plan identity](../../../docs/providers.md#review-a-frozen-proposal).
New private IDs, timestamps and build details change digests between
runs. The transcript replaces temporary paths and codes and trims
trailing whitespace. Never publish a real private draft database.

No live service account, Sweep scan, benchmark, evaluator or experimental
execution is involved. Live quality, cost and research value remain unknown.
