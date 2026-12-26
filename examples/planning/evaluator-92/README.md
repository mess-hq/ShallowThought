# What would check Sweep's feasibility plan?

The [corrected Sweep #92 plan](../methodology-92/) asks one narrow question.
Can user-space samples tell polling from construction? This rehearsal takes
that approved plan and asks its planner, once, for the program that would
check the collected observations. **Hold tuning.** The program is text. Nothing
here compiles or runs it, and its author's claims are unchecked.

## What changed for the author

At [the v1 baseline](https://github.com/mess-hq/ShallowThought/commit/18131ca336b694509566563c8d53e6c8ccadf29f),
the checks screen said “The v1 author request did not bind this draft to
the controls’ input and output contract.” The scripted author chose
`user_s` and `system_s` in seconds. The v2 request includes the exact
[declaration and guide](../../evaluator-controls/sweep/public/). Its
scripted reply now names all three times in microseconds.

| Same approved texts | v1 stdin | v2 stdin | Named checks | Withheld cases |
| --- | ---: | ---: | ---: | ---: |
| Sweep #92 | 12,055 B | 18,296 B | 13 | 17 |
| List reversal | 3,096 B | 6,184 B | 3 | 5 |

These are the only two exact plans with reviewed interfaces today. Each
public contract is version 1. The agent returns the same version 1 reply
schema in both workflows. A change to one permission leaves the reversal
example with the generic v1 request.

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
Interface     Sweep #92 v1 contract and guide · 13 required checks · quantities_v1
Not sent      Private notes, discussion, other agents' answers, the rest of the critique, unselected files, the checkout, control cases or answers
Maximum       1 model call · 300 s · no experiments
Returns       One Go source file as text. Nothing compiles or runs it.
[I] Inspect exact inputs   agents · change assignments   [Enter] Cancel
› i
Evaluator requested. You can close this terminal. Type L or evaluator to check.
```

Inspection shows the exact stdin and response schema. The researcher
confirms with the new code and closes the terminal during the call. The owner saves the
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
Expected inputs
  │ user_us (microseconds) · Process user CPU.
  │ system_us (microseconds) · Process system CPU.
  │ wall_us (microseconds) · Elapsed time.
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
distinguishes what the author received from the 17 synthetic cases kept
out of the request. A duplicate scan could invalidate a pair
even if the last scan succeeded. The collector still has to establish
matched sampling conditions. Whether the draft can read those inputs
and apply the rules remains unchecked. Execution is unavailable because
isolation after owner loss is unproven.

`evaluator source` prints the exact program with line numbers and its
SHA-256. `evaluator refs` puts each approved text beside the lines or the
duty that the author assigns to it.

```text
› evaluator refs
plan.comparisons[1].correctness · approved text
  │ Require equal allocated bytes and successful scans. Verify identity and automount checks remain enabled.
  Author points to source lines 63–64
A reference shows where the author claims to handle a text. It does not show that the lines do so.
› evaluator history
Author request v2 · Reply received · counted draft
Recorded interface · Sweep #92 v1 contract and guide · 13 required checks · quantities_v1
› evaluator 1 history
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
codex-sol` to give the author a login check of its own. `request.json` and
`response_schema.json` hold the exact bytes observed by the scripted CLI.
`preparation.json` is the saved record
with its basis, grant, raw reply and digests, and `approval.json` the local
decision it names. An [independent check](../evaluator_evidence.py)
compares the captured input with the preview, both public files, the
receipt and the numbered history. It recomputes the plan, schema, grant,
source and submission digests. The driver also rebuilds the program from
the numbered lines on screen and compares the bytes.

After approval a person types `prepare`, inspects with **I** and enters
the new code. Use `evaluator 1 history` to reopen both byte streams with
their SHA-256 digests. Reading and inspecting spend no calls.

## Reopening a real v1 preparation

The [frozen reversal example](reversal-v1.json) came from the baseline
release binary above, using the scripted Codex profile for both roles.
The disposable draft had its local directory fields cleared before
planning. It used the brief alone, the correction “Apply the suggested
correction.” and one approval. The fixture retains the captured author
input and the rows for that proposal, including the original checksums.
It omits unrelated session state. No new authoring code produced the v1
reply or its recorded identities.

The [terminal test](../test_evaluator.py) checks the original row bytes
before restoring them. It withdraws and approves again, then gives the
v2 request the original, incompatible reply on purpose. The source
digests agree. The submission digests and decisions differ. Two cold
reads with only a copied binary and database reproduce both requests
and the v1 warning, with no writes, service or provider starts.

## What the suite covers

- **List reversal** uses the corrected counterexample plan with no files.
  Inability, an invented, missing or out-of-range reference, an extra result field, an oversized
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

The [original scripted programs and results](../../evaluator-controls/)
remain available as negative examples. The separate
[qualification simulation](../../../docs/providers.md#simulate-qualification-offline)
uses fixed responses for two pinned reversal submissions. No saved draft
runs. Live draft quality, cost and time saved are unmeasured.
