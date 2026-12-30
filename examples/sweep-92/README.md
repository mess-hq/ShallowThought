# Should Sweep try a shorter listing poll?

**HOLD.** Neither shorter cap has been measured. On a warm Linux arm64 VM,
Sweep used 102.30 ms more process CPU than gdu at the paired median on
`tree` and 31.55 ms less on `wide`. Both tools agreed on allocated bytes.
The workloads differ in several ways. [Sweep #92](https://github.com/ziflex/sweep/issues/92)
still needs cost attribution.

For the released comparison, see [the operator procedure](poll/).
It uses the same [paired arithmetic](../../src/experiment/investigation/paired.rs)
and selector as this rehearsal. Project launches require separate approval.

## Run offline

From the Shallow Thought root, use the pinned Rust toolchain, cached
locked dependencies and a new output directory on Linux or macOS.

```sh
examples/sweep-92/run.sh target/sweep-92
```

The first section reconstructs the archive. Everything about changing a
cap is **synthetic**. The command calls a library test so it can use the
[private selector](../../src/experiment/investigation/selection.rs)
without adding a production API. It runs no scanner, worker executable,
provider check, daemon or timed comparison.

The question is whether either cap saves at least 20 ms of process CPU
per Linux `tree` summary with at most 5% more wall time than a 50 µs build
from the same revision. A pass earns independent confirmation. The
engineer owns the limits, budget and adoption.

## What changes the next action

In synthetic case `w04`, proposal A predicts three different outcomes
at 10 µs. At 25 µs two explanations predict the same outcome. The
selector minimizes the largest group and breaks ties by probe ID.
It picks 10 µs. Only that block is released.

| Synthetic step | Median CPU saved | Median wall change | What happens next |
| --- | ---: | ---: | --- |
| 10 µs · `t05` | 26.55 ms | +7.61% | All 12 pairs miss latency. Check 25 µs automatically. |
| 25 µs · `t04` | 27.70 ms | +2.02% | All 12 pass both limits. Stop and recommend independent confirmation. |

The first block contradicts `both` and `little`. Only `short` predicted this
split. It could have failed on the next block. **The budget rule** sends
the remaining cap for evaluation even with one or zero survivors. There
is one scripted proposal, no second assignment and no retry. Two blocks
use 52 simulated launch equivalents including warm-ups.

Open `comparison.tsv` for the nine cases under A, B and both fixed orders.
Each uses 15 blocks (390 simulated launches), recommends confirmation five
times and keeps 50 µs four times. A and B each need nine scripted replies.
The fixed orders need zero. In `w04`, B and the fixed 25 µs order need
just one block. In `w02` the advantage reverses. In `w01` either first
cap qualifies and the other stays unknown. These cases have no assigned
probabilities. A fixed order avoids proposal overhead with the same
aggregate results here.

Two extra controls stay out of those totals. In `surprise/` the first cap
qualifies despite contradicting every forecast. In `rival/` a fresh
scripted challenger enters after the latency miss, predicts insufficient
savings at 25 µs and fails there. It gets no credit for the first block.
The extra reply falls outside the direct path's one-proposal budget.

## Check a copy

Retain the printed `w04/A` SHA-256 separately before copying. For the other
paths, keep the original `SHA256SUMS` separately. A checksum travelling
with a modified record cannot establish which inputs were approved.

```sh
copy=$(mktemp -d)
cp target/sweep-92/w04/A/record.json "$copy/"
chmod 400 "$copy/record.json"
examples/sweep-92/run.sh verify "$copy" 27ba390b702e27b279d08cd893a6a9031af3d4794861e1d16af1a11a014a1d69
```

That digest identifies the shipped `w04/A` inputs. The [example verifier](record.rs)
checks the raw bytes, regenerates the request, reselects from frozen
forecasts, validates each admitted block and reconstructs the decision.
If `decision.json` is present, its bytes must match the regenerated file.
A recorded process failure yields an invalid comparison. A damaged record
fails verification and gets no recommendation. This is an example check
outside `tho verify`.

## Audit the inputs

- [Archive](archive/sources.json) and [Sweep license](archive/Sweep-LICENSE.txt).
  The files come from the ST.2f kit at Sweep snapshot `35aa04b`. The
  measured build is `442d473`, paired with gdu v6.0.0. The [reader](archive.rs)
  checks the pinned identities, metadata and ten alternating summary trial
  pairs per workload. It subtracts gdu from Sweep within a round, then
  takes the median. Original binaries, filesystems and scan reports are
  unavailable. The archive can establish internal agreement only.
- [Public question](question.json). Checked archive facts complete the
  request. The injected double receives that projection and returns a
  [scripted reply](controls/proposals.json). The rehearsal freezes the
  response and selector choice in memory before the reader sees a cap.
  These in-process boundaries provide no sandbox, crash recovery or live
  worker qualification.
- [Scheduled rows](controls/schedule.csv). The [evaluator](measure.rs)
  validates both warm-ups and all 12 trial pairs. Add user and system CPU
  for each process, then subtract variant from stock. Compare each
  variant/stock wall ratio exactly. Saving less than 20,000 µs gives B.
  Otherwise a ratio above 21/20 gives L and the rest give P.
  Require at least 10 of 12 pairs in the
  same category and agreement from both order medians. For each order,
  take the median saving and median of the six wall ratios. The order checks
  reuse the same pairs. These tolerances imply no statistical confidence.
- [Stopping rule](mod.rs). Stop at P. After L or B spend at most one more
  full block. Two misses keep stock. Abstention, no split, inconclusive results
  or too little budget mean hold. Invalid input stops evaluation. Only
  decisive categories can contradict earlier forecasts. The kit simulates
  block and launch limits. No elapsed time or actual usage is inferred.
- [Tests](tests.rs) compare the generated request with the [public example](public/worker-request.json)
  and check all 26 fixtures, choices, paths and damaged copies against
  independent assertions. Only tests read [review material](review/).
  Run `cargo test --offline --locked --lib sweep_92` for these checks.

## Starting from a valid measurement

The [worker path](../../src/experiment/investigation/evidence.rs)
still stops at `FirstMatch` when the first correctness check passes.
The [released comparison](poll/) starts from an approved measurement
plan. A correct scan counts toward the block and the paired measurements
decide whether to continue.

Freeze a versioned measurement rule, permitted inputs, order, budget and
provenance with the plan. Keep record integrity, correctness, measurement
validity and forecast survival separate. A verifier must derive the
category from saved raw observations under that rule. Repeating a
measurement creates a new observation identity. Replaying one consumes no
measurement budget.

A real trial still needs separate approval of host and fixture controls,
identified builds, an independent evaluator, isolation and resources.
The archive and scripted paths establish neither a polling mechanism nor
savings in human time.
