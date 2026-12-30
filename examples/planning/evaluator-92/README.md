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
› evaluator checks
Draft 1 · Approved plan v2 · Behavior unchecked · Qualification on hold
Author       Included the Sweep #92 v1 contract and guide · 13 required checks · quantities_v1
Controls     17 synthetic cases match this plan.
Blocked      No trusted private assignment for this submission.
Runner       No reviewed execution path for this saved draft.
Earlier      1 possible authoring call under this approval · billed amount unknown
This read    No grant issued · 0 builds · 0 trials · 0 model calls
Next         Type assign checks to bind the reviewed cases locally. Type evaluator 1 history for the recorded request and schema.
```

[`evaluator checks`](../../../docs/questions.md#inspect-evaluator-checks)
distinguishes what the author received from the 17 synthetic cases kept
out of the request. A duplicate scan could invalidate a pair
even if the last scan succeeded. The collector still has to establish
matched sampling conditions. Whether the draft can read those inputs
and apply the rules remains unchecked. The released binary can now
assign the cases. There is still no reviewed execution path.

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

## Assign the cases

Maintainers review the two suites and the [catalog checksum](../../../src/experiment/reviewed_controls/catalog-v1.sha256)
together. The [packager](../../evaluator-controls/catalog.py) copies the
plan, declaration, guide and case files byte for byte. To prepare a
disposable private home **once**, set `THO_HOME` to its existing mode 0700
directory and run this command from the repository root.

```sh
python3 -IB examples/evaluator-controls/catalog.py "$THO_HOME"
```

This creates a new private `checks-v1.json` (76,243 bytes). It contains
both reviewed suites and no evaluator source, replies or verdicts.
Maintainers can independently check the package against the original pins
with `cargo test --locked --offline --lib catalog_v1_matches_the_reviewed_file_and_suite_pins`.

**If setup fails because an unusable external `checks-v1.json` already
exists**, the installer refuses to overwrite it. Preserve it under a
different unused name in the same private home, leave `drafts.sqlite3`
untouched and rerun the command there. This stages the reviewed file
for assignment. It cannot repair damaged evidence inside the database.

In the same proposal review, type **`assign checks`**. This one local
action needs no answer writing, case selection, digest comparison or
second approval. The [full screen](../../../docs/questions.md#assign-reviewed-checks)
also shows the earlier possible author charge and requested review.

```console
› assign checks
Draft 1 · Approved plan v2 · Behavior unchecked · Qualification on hold
Assigned     17 synthetic cases · reviewed catalog v1 · this submission
Reply size   Allow 1,983 bytes of stdout per trial for compact JSON with a final newline.
Runner       Requires a reviewed Linux ARM64 installation and fresh consent.
This read    No grant issued · 0 builds · 0 trials · 0 model calls
Cold read 1 · 1 assignment · 17 cases · database unchanged · no new work
Cold read 2 · 1 assignment · 17 cases · database unchanged · no new work
```

The [release demonstration](../assignment.py) does its own setup. It
checks the ordinary draft is outside the simulator's roster, reconstructs
the decision from the original evidence and removes the catalog. Two
fresh `tho --review` processes see the same assignment using only the
binary and a read-only database copy. Repeating the action leaves those
bytes unchanged. The database now contains private cases and answers.
Protect it like the original catalog.

| Action | `evaluator 1 history` | `evaluator 2 history` |
| --- | --- | --- |
| Assign A | Current, policy v1 | No draft |
| Withdraw | Historical, approval withdrawn | No draft |
| Reapprove, prepare identical source | Historical, replaced decision | New submission, unassigned |
| Retry from the old window | Target changed, no write | Still unassigned |
| Assign B in the current review | A stays historical | Current, policy v1, distinct assignment ID |

Both numbered histories identify the approval, preparation, policy and
catalog. Reapproval preserves the plan, author request and source bytes.
Only the new preparation spends another scripted author call, bringing the
total to seven scripted calls and two scripted login checks. Each assignment
uses **zero** grants, reservations, builds, trials or model calls. A wrong
draft is eligible too. Assignment says nothing about behavior. Generated
cases remain proposals even with full agreement.

## Reproduce it offline

Use the pinned Rust toolchain and Python 3.11+ on Linux or macOS. Start in
the repository root with dependencies cached and a new output directory.
No Go installation is needed.

```sh
cargo build --locked --release --offline
python3 -B examples/planning/assignment.py target/release/tho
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

## Preview the walkthrough draft

Run the following offline from the repository root. The first command
above builds the release. The script creates its own temporary project,
uses scripted CLIs for the plan, correction and author, stops their owner
and installs **one new** private journal. It refuses an existing journal.
Keep this disposable home private. It has no credentials or project.

```sh
umask 077
tmp=$(mktemp -d)
export THO_HOME="$(cd "$tmp" && pwd -P)"
proposal=$(python3 -B examples/planning/qualification.py target/release/tho seed)
python3 -B examples/planning/qualification.py target/release/tho blocked "$proposal"
target/release/tho --review "$proposal"
```

Use `evaluator checks`, `evaluator source`, `evaluator qualify` and
`evaluator 1 history`. The [blocked screen](../../../docs/questions.md#preview-one-qualification)
shows 1,983 B required and 4,096 B available. There is no code prompt.
The [approved installation procedure](../../isolated-runner/qualification.md)
uses this same rehearsal to inspect and cancel after independent review.

**SYNTHETIC · zero Go starts.** The [terminal test](../test_evaluator.py)
checks the [current scripted reply](sweep-observed.json). Its source SHA-256
is `528066adeef5f89c07cc288bd0b6ea5c9310544a4250ce0959ae7a17a4efd7eb`.
It blocks a claim of distinguishability when there are no polling,
construction or mixed samples. The [original reply](sweep-v2.json) with
source SHA-256 `c2fd0175e453e9acbbb0c5ce51f4ddbaa157dee51a90a02bf863066ac7645e7e`
remains historical. A match for that source covers only its assigned
cases. The [shorter-poll comparison](../../sweep-92/poll/) uses a
different plan, program and assignment.
Neither pinned calibration program has that identity. The
[injected runner test](../../../src/experiment/planning/review/evaluator/tests/qualification/released.rs)
receives those actual source bytes and the 17 exact input strings.
It models one build, one sealed artifact and 17 fresh trials.
The two response scripts exercise the same reader and yield 17/17 and
15/17 respectively. These are judgments of supplied replies only.
They predict nothing about how the saved source behaves.

```sh
cargo test --locked --offline --lib qualification::released
cargo test --locked --offline --lib evaluator::tests::qualification -- --test-threads 1
```

Each complete synthetic grant records 18 reservations, 18 intents,
18 receipts and 19 simulated workload starts. Two offline reads of
the copied database verify the same digest and add no work. The tests
also interrupt a final dispatch after an earlier mismatch. The reader
reports the known failure, a possible charge and the held slot without
publishing a complete verdict. Authoring effort in the driver is six
scripted calls. No model, guest or Sweep was measured. Active human
minutes remain unmeasured.

## The lost scan

**SIMULATION ONLY.** A separate [library test](../../../src/experiment/planning/review/evaluator/tests/qualification/sweep.rs)
recreates the corrected feasibility plan, including the four selected
excerpts and the initial methodology objection. It uses a new approval
for each [pinned program](../../evaluator-controls/sweep/programs.json)
and order. The v2 author request has the same 18,296 bytes as the release
example. The scripted replies preserve each fixture's source and full
coverage. The ordinary scripted draft above is a different program.

The approved plan allows “one pair per workload” and says “Stop if totals
differ or checks fail.” In the [withheld cases](../../evaluator-controls/sweep/withheld/cases.json),
both a successful Sweep scan (`o1`) and a failed one (`o5`) claim the same
tree round opposite gdu (`o2`). Nothing picks one of those scans. The
`tree_frames_distinguishable` check must block and cite all three.

| Row order | Required | Simulated `last_row_wins` reply | What went wrong |
| --- | --- | --- | --- |
| Failed then successful | `blocked` · o1 o2 o5 | `holds` · o1 o2 | The failed scan disappeared. |
| Successful then failed | `blocked` · o1 o2 o5 | `blocked` · o2 o5 | The state agrees but the evidence omits o1. |

The [double](../../../src/experiment/planning/review/evaluator/tests/qualification/double/sweep.rs)
uses hand-written replies keyed by input bytes. It receives no case
labels, answer key or verdict. The checker compares all states,
quantities, units and citation sets. Correctly supported `blocked`
answers count as matches. **SIMULATION ONLY.** The corrected script
matches 17/17, the last-row-wins script 15/17. Reversing dispatch order
preserves both findings. Each preview and admission requires the same
verified local assignment as the release. No evaluator was built or run.

With locked crates cached, run from the repository root.

```sh
cargo test --offline --locked --lib simulated_sweep -- --nocapture --test-threads 1
cargo test --offline --locked --lib controls::tests::sizing -- --nocapture
cargo test --offline --locked --lib qualification::stdout -- --nocapture --test-threads 1
cargo test --offline --locked --lib sweep_stdout -- --nocapture
```

Each complete grant records 18 logical dispatches. Both cold reads
recover the same result and bundle digest with zero new dispatches.
With the owner interrupted during delivery of the second trial, three
dispatches have occurred, two receipts survive and one intent remains
unresolved. Both restarts preserve 15 unused reservations and hold the
slot. Loss just before publication leaves 18 receipts and no verdict.

**Output budget.** The [fixed ARM64 example](../../isolated-runner/go-fixture.md#what-the-reviewer-selects)
allowed 256 bytes on each run stream. Compact JSON containing only the
version, checks array and 13 required names already takes **434 bytes**.
The 17 [archived corrected replies](../../evaluator-controls/recorded/sweep.json)
span 1,223–1,491 bytes including their final newlines, one byte more
than the compact matching examples without LF.

The [complete reply calculation](../../../docs/providers.md#size-a-complete-reply)
also allows every check to cite every observation in its trial, even when
doing so would be wrong. It includes the larger legal state and quantity
representation for each check. Two independently serialized replies reach
**1,983 bytes** including LF. Both parse and fail on their answers.

**SIMULATION ONLY.** A cap of 1,982 bytes stops before confirmation with
zero grants or dispatches. At 4,096 bytes each trial has 2,113 bytes to
spare. A matching reply padded to the cap passes. Retaining one extra
space invalidates the receipt and holds the slot. Reporting truncation
at the cap instead leaves that trial incomplete, even with the very same
matching prefix. The 256-byte historical limit and 4,096-byte simulation
remain separate from any live policy.

Each preparation uses five scripted planning and correction calls and
one scripted author call. Qualification uses zero model calls, retries
and project operations. The [hand-written fixtures](../../evaluator-controls/#what-the-second-domain-cost)
cost 508 lines for 17 Sweep cases, 122 for the public contract and 53
for plan mappings, before the programs and reply scripts. One author
wrote both controls and programs. Separating their inputs demonstrates
withholding in this workflow. It cannot establish historical blindness.
Active human time was unmeasured. The [remaining decisions](../../../docs/providers.md#what-blocks-the-first-real-qualification)
cover real qualification. No observation here settles Sweep performance.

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
also checks two pinned reversal submissions. No saved draft
runs. Live draft quality, cost and time saved are unmeasured.
