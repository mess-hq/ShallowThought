# What would check Sweep's feasibility plan?

The [corrected Sweep #92 plan](../methodology-92/) asks one narrow question.
Can user-space samples tell polling from construction? This rehearsal takes
that approved plan and asks its planner, once, for the program that would
check the collected observations. **Hold tuning.** The program is text. Nothing
here compiles or runs it, and its author's claims are unchecked.

## Short terminal transcript

These excerpts follow the release binary in a disposable home. The
researcher, planner, reviewer and author are scripted. Fresh codes,
identifiers and digests are left out here.

```text
› prepare
Evaluator preparation 1 for approved plan v2
Decision · Check only whether user-space samples distinguish polling from construction.
Author        codex-sol · Codex · gpt-6.2-sol · cost rating unknown
Will send     Brief, 4 selected excerpts, approved plan v2 and 1 correction, methodology limits, the fixed authoring contract
Not sent      Private notes, discussion, other agents' answers, the rest of the critique, unselected files, the checkout
Maximum       1 model call · 300 s · no experiments
Returns       One Go source file as text. Nothing compiles or runs it.
Evaluator requested. You can close this terminal. Type L or evaluator to check.
```

The terminal closes while the author is still working. The owner saves the
reply, then stops. The driver removes the settings and both executables.
The checkout was already gone. Reopening by proposal ID needs none of them.

```text
› evaluator
Draft 1 · Behavior unchecked · Nothing has run against the project
Proposed by the author · nobody has checked these claims
Checks
  │ Per workload: equal totals, both filesystem checks kept, and user-space samples that separate polling from construction.
Can answer
  │ Whether user-space samples can tell polling from construction on tree and wide. Not what causes the gap.
From approved plan v2 · the author cannot change these
Still open · methodology limits
  │ Repeatability, kernel attribution and the value of tuning.
Still open · unknowns
  │ Kernel attribution, any unexplained CPU and transfer beyond this VM remain open.
Before use    Independent checks and your requested evaluator review
Before run    A separate grant, a budget and these permissions
  │ Obtain separate approval and a budget before collecting user-space profiles.
```

[`evaluator checks`](../../../docs/questions.md#inspect-evaluator-checks)
finds 17 synthetic cases for this plan. The request never established that
the draft can read those inputs. A duplicate scan could invalidate a pair
even if the last scan succeeded. The collector still has to establish
matched sampling conditions.

`evaluator source` prints the exact program with line numbers and its
SHA-256. `evaluator refs` puts each approved text beside the lines or the
duty that the author assigns to it.

```text
› evaluator refs
plan.comparisons[1].correctness · approved text
  │ Require equal allocated bytes and successful scans. Verify identity and automount checks remain enabled.
  Author points to source lines 88–89
A reference shows where the author claims to handle a text. It does not show that the lines do so.
```

## Reproduce it offline

Use the pinned Rust toolchain and Python 3.11+ on Linux or macOS. Start in
the repository root with dependencies cached and a new output directory.
No Go installation is needed.

```sh
cargo build --locked --release --offline
python3 -B examples/planning/evaluator.py target/release/tho target/evaluator-92
(cd target/evaluator-92 && shasum -a 256 -c SHA256SUMS)
python3 -B examples/planning/test_evaluator.py target/release/tho
```

| Operation | Calls | Prompt-free login checks |
| --- | ---: | ---: |
| Plan and review the method | 3 | 1 |
| Correct and review again | 2 | 1 |
| Approve | 0 | 0 |
| Prepare the evaluator | 1 | 0 |
| Reopen, read and check | 0 | 0 |

`counts.json` holds the same numbers. Add `--planner claude-opus --reviewer
codex-sol` to give the author a login check of its own. `request.json` is
exactly what the author received. `preparation.json` is the saved record
with its basis, grant, raw reply and digests, and `approval.json` the local
decision it names. The [driver](../evaluator.py) recomputes each digest from
the captured stdin, the receipt and the raw reply. It also rebuilds the
program from the numbered lines on screen and compares the bytes.

After approval a person types `prepare` and one code. Reading the draft
takes `evaluator` and up to four detailed views. These counts measure
prompts only.

## What the suite covers

- **List reversal** uses the corrected counterexample plan with no files.
  The same author contract serves both examples. Inability, an invented,
  missing or out-of-range reference, an extra result field, an oversized
  reply and a failed process each leave no draft and say what is missing.
  A program that always prints "pass" has the right shape. It stays
  unchecked too.
- **Two terminals** stop one at its code while the other withdraws, approves
  again, edits the draft, requests a new plan that fails or points the same
  profile at another model. None starts a process. Two confirmations at
  once, or a rival plan in the slot, admit one call.
- **Withdrawal** during a login check sends no prompt. After sending it asks
  the call to stop and keeps the possible charge. A late reply is history.
  Approving the same plan again never brings an old draft back.
- **Recovery** separates a closed terminal from a lost owner. Only the
  second needs an account, and neither repeats a call.
- **Offline reading** starts nothing and leaves the database unchanged.
  Changed source bytes, a missing latest attempt and a missing latest
  request are reported, and an older draft never stands in.

The disposable `PATH` also holds stand-ins for `go`, `gofmt` and common
shells that record any use. None ran, and only the private database holds
the program.

The scripted author wrote a plausible program. A separate
[rehearsal on fixed controls](../../evaluator-controls/) shows where it goes
wrong. No saved draft was run for that. Live draft quality, cost and time
saved are unmeasured.
