# ST.2b · One matched pair, version 4

**Frozen proposal.** Approval of this version, its calibration and the
live budget are pending. Approve this version before calibrating. Obtain
the live budget and final approval before either prompt. Record the
reviewed Git revision and binary digests. Any change needs a new protocol
before generation. Never move a threshold after seeing a proposal.

Version 4 replaces the earlier versions before any generation. Workloads
and thresholds are the same throughout.

- Version 2 added two cases with a valid U+FFFD and a control that corrupts
  it. The ordinary handoff began to enforce the shared admission limits.
- Version 3 compares the strings each file received, after its calls, with
  the original input. Earlier versions echoed the contract, so that check
  could not fail. A fourth control overwrites its input.
- Version 4 checks the power state during every series. The [version 3
  calibration](ST.2b-offline.md) met the noise limits but the host moved
  from battery to AC partway through. That hold stands. Its samples are
  neither reused nor pooled with a new series. Cases, controls and frozen
  files are the same as in version 3.

## Allocate the pair

- Use [Ferret 57927983](https://github.com/MontFerret/ferret/blob/57927983c2074eeb133f5be4cee1cac598c99af2/pkg/runtime/string_utils.go#L10-L44)
  and the [pinned hashes](frozen.json) for both arms. Run ordinary Codex
  first (the final hex digit of the Ferret revision is even), then managed
  Codex. One slot on the same Apple M2 Max, macOS 26.7.3 arm64, Go 1.27.4,
  Python 3.15.2 and one release build of `tho` with Rust 1.100.1.
- In each fresh, private workspace send only [stdin](public/prompt.txt)
  and the [schema](public/response.schema.json). Use the same Codex CLI
  0.179.0 and approved ChatGPT login, requesting `gpt-6.2-sol` at
  `medium` with [these exact arguments](public/argv.txt). Read-only,
  ephemeral, no tools, web, hooks, memory, user config or subagents.
  The managed [launcher](medium.sh) adds the effort setting once.
  Keep cases, plans, controls, scoring code and the other answer outside
  both sessions. No follow-ups, feedback, edits or retries.
- One turn, one JSON claim and one complete Go file apiece. Apply the
  same admission limits to both (64 KiB per captured stream, 4 KiB
  canonical completion including claim, 1 MiB file, reviewable UTF-8).
  The stream cap binds first. [The ordinary handoff](ordinary.py) refuses
  an answer outside these limits. It never sees the captured streams, so
  check their size separately. Record observed model, usage, caching,
  transport retries and charges where known. A request proves no served
  model or effort. Stop on conflicting settings, tool use or leakage.
- Allow **300 seconds per arm**, from direct launch or managed acceptance
  through evaluation, including downtime, review and submission. Ordinary
  generates independently of `tho`. After review, bind the exact bytes by
  SHA-256 and submit the original claim and file through the supplied path.
  Its budget is whole seconds left less one for startup. Count any
  outcome affected by that rounding or a late deadline as inconclusive.
  Managed pauses for approval of the accepted run and digest. Inject no
  faults in this pair. Preserve failures and uncertain effects. No reroll.

## Score once, withhold results from workers

Run [identical controls and calibration](README.md#walkthrough) before
either turn. Keep the host idle and on AC power in one power mode, and let
the battery finish charging first. Use fresh evaluation directories, equal
warm-up and the same private v1 contract (115 cases, 4,096 mixes for the
descriptive pair). For each arm require a pass, copied replay after cleanup
and exact agreement back in the disposable package. Name a failed arm and
its costs. Without two verified answers there is no performance comparison
or adoption.

Use [measure.py](measure.py) for every series. First A and B are identical
baseline copies. Then compare baseline to ordinary, baseline to managed
and ordinary to managed, in that order. Reuse the calibration verdict
for two identical baseline files. Use `GOMAXPROCS=1`,
CGO off, 24 adjacent pairs alternating AB, BA, 150 ms per batch benchmark
per side. Keep all samples. One mix contains 4 short, 2 escape, 2 text,
2 repeat and 1 long batch. Also guard each group separately.

- `measure.py` reads the macOS power source and mode before the first pair
  and after each of the 24. It refuses to start unless both are known and
  the source is AC. A refusal takes no samples and does not use up the
  calibration or a comparison.
- Once sampling starts, any change or unknown reading holds the series,
  even if the first state returns. The series runs to the end and keeps
  every sample and each change. It reports no comparison.
- Every comparison must start in the state its calibration recorded.
  Otherwise hold. Charging, temperature and other load are not checked.
- For each group and mix sort paired B/A ns/op ratios. Report the median,
  7th–18th order statistics and median absolute distance from 1. This band
  is a consistency check. Require identical builds for identical sources.
  Calibration requires every median in [0.98, 1.02], every band strictly
  inside (0.95, 1.05), equal median B/op and allocs/op and a steady power
  state. Hold on noise, missing samples or unequal conditions. Do not
  discard outliers or retry.
- Any increase in median bytes or allocations per operation is a regression.
  A lower band endpoint ≥1.05 anywhere is a time regression. Otherwise an
  upper endpoint ≥1.05 anywhere is inconclusive. With those guards clear,
  a mix upper endpoint ≤0.95 is faster, a lower endpoint >0.95 is
  comparable, and a straddling band is inconclusive.

## Decide from quality and human work

Use a stopwatch per phase for elapsed and active human seconds. Count
all operators, including manual setup, prompt and account preparation,
launch, waiting interventions, interruption handling, reading and reviewing
code, digest checks, submission, handoff, verification and decision.
Separate unattended time. Itemize shared evaluation, replay, package and
benchmark costs apart from generation. Log common preparation once in the
trial ledger and include it once in **each** standalone first-use total.
Include arm-specific setup too. Also report recurring totals without
one-time setup. Never count a phase twice. Unknown effort stays unknown.

Prestage both recipes before opening either answer. Use the same review
checklist and delay comparative analysis until both files are frozen.
Record learning, cache and order effects. One pair cannot remove them.
Use first-use active time for the decision. Require managed to be at
least comparable to the baseline and either

1. faster than both baseline and ordinary without extra active human time, or
2. comparable to ordinary with savings of **both ≥25% and ≥300 active
   seconds** relative to ordinary.

An ordinary total below five active minutes makes the time gate impossible.
Unmeasured effort or an inconclusive required comparison means hold.
This trial can inform one engineering decision only. Adoption remains a
human decision.
