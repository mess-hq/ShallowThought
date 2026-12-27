# Does joining pages preserve order?

> When a complete export is split across pages, does joining those pages
> preserve every ID in the original order, including duplicates?

This question has no registered controls. The researcher approves a plan
and leaves the interface, program and synthetic examples to three separate
assignments. One matching export cannot establish the universal claim.
The collector must record completion and capture both sequences in
delivery order from one immutable snapshot.

## Reproduce the release session

From the repository root on macOS or Linux, with Python 3.11+, the pinned
toolchain and cached dependencies, choose a new output directory.

```sh
cargo build --locked --release --offline
python3 -B examples/planning/generated.py target/release/tho --output target/page-order
python3 -B examples/planning/test_generated.py target/release/tho
python3 -B examples/planning/validation.py target/release/tho --output target/page-review
python3 -B examples/planning/test_validation.py target/release/tho
```

The [driver](../generated.py) gives the real binary a controlling terminal,
a disposable private home and a PATH containing only scripted clients and
guards. The clients capture the actual stdin, schema, recipient, process and
working directory. The guards flag any attempt to start Go, formatters or
a shell. The test inspects the source as text. It never builds or runs it.

Read `target/page-order/transcript.txt` for the post-approval session
through the combined status and `evidence.json` for the binary, submission,
declaration, guide, stdin and schema SHA-256s and counts. Session IDs, codes,
receipts, timing and binary digests can vary. The private answer view and
source are intentionally outside this transcript.

## What the researcher does

Before approval the brief alone led to a proposal, a methodology review,
one correction and another methodology review. The correction was
“Leave the universal claim open when the comparison finds no mismatch.”
That took **four scripted calls and two prompt-free login checks**.
Approval itself took zero calls.

After approval the driver entered `prepare checks`, `i` and the first
fresh code, then `evaluator contract`, `prepare checks`, `i` and the second
fresh code, then `evaluator checks`. Only the two codes authorize work.
Here are excerpts checked against the release transcript.

```text
Prepare checks · Contract designer · approved plan v2
Contract designer · codex-sol · Codex · gpt-6.2-sol · cost rating low
Maximum       1 model call · parallelism 1 · 300 s total · no retries
```

The first call produced the declaration and guide. Reading the proposal
spent nothing. The second preview showed the files together with each
assignment before accepting them for drafting.

```text
Prepare checks · Evaluator and control authors · approved plan v2
Separate sessions and workspaces. Neither author receives peer work or the designer's exchange.
Evaluator author · codex-sol · Codex · gpt-6.2-sol · cost rating low
Control author · claude-fable · Claude Code · claude-fable-5 · cost rating high
Before each Claude Code call, a private subscription check runs without the prompt. No API key or fallback model is allowed.
Maximum       2 model calls · parallelism 2 · 300 s total · no retries
Per call      192 KiB input · 64 KiB per output stream · 32 KiB accepted reply
```

```text
Draft 1 · Behavior unchecked
Public contract   Generated from approved plan v2
Evaluator         Saved as text · preparation 2
Controls          4 proposed · independent validation pending
Collector         1 open duty · type evaluator contract for details
Work              3 authoring calls · 0 builds · 0 trials
Counts possible deliveries for this approval. Billed amount unknown.
Qualification unavailable. No experiment authorized.
Before use        Independent checks and your requested evaluator review
Next              Type validate checks to preview one independent review call.
```

**Through authoring** there were three scripted calls, one prompt-free login
check, zero validation calls, zero generated builds and zero trials. Reads
after restart added no calls. The researcher supplied no field definitions,
cases, expected answers or Go source. Preparing the offline demonstration
itself required writing the [plan, design and evaluator replies](../page_order_double.py)
and the [private control-author reply](../page_controls_double.py).
The run demonstrates orchestration. It measures neither live author
quality nor human time saved. All model names and costs are illustrative.

## Review the answers

The [review driver](../validation.py) starts three fresh investigations.
Read `target/page-review/ok.txt`, `wrong.txt` and `contradiction.txt` for
the terminal sessions. These contain **private synthetic data**.
`evidence.json` records the binary, private database, wire, proposal and
reply digests alongside the counts and replayed views.

After authoring, inspect `evaluator blind` locally, then type
`validate checks`, `i` and the fresh code. That third confirmation adds
one scripted Codex review call and zero login checks. In the contradictory
case `validate checks` stops locally, without a third confirmation.
The driver supplies every input. A person would decide on the question,
correction, approval and grants, with no manual answer key or transcript
handoff. No intervention was needed during these three rehearsals.

Creating the fixtures took separate work. The [reviewer](../page_review_double.py)
derives each answer from the public declaration and the rows. It runs with
its own [client](../review_client.py) after replacing the author scripts
and separating their capture directories. Only the [test harness](../test_validation.py)
compares its output with this table for original IDs `[7, 7, 9]`.

| Pages in delivery order | Completion | Delivery | Sequence | Delivered IDs |
| --- | --- | --- | --- | --- |
| `[7]` then `[7, 9]` | Confirmed | holds | holds | 3 |
| `[7]` then `[9]` | Confirmed | holds | fails | 2 |
| `[7, 9]` then `[7]` | Confirmed | holds | fails | 3 |
| `[7]` | Unknown | blocked | blocked | No quantity |

The accurate proposal gives **Corroborated for these cases · 4 of 4 cases
agree**. The `wrong` author changes only the third sequence answer.
The reviewer sees the same bytes and returns the same derivation. Reopen
with `tho --review proposal-…` and type `evaluator checks`.

```console
Controls on hold · 3 of 4 cases agree · 1 disputed
The answers disagree on sequence · state.
Evaluator behavior unchecked · Qualification unavailable
Work              3 authoring calls · 1 review call · 0 builds · 0 trials
Counts possible deliveries for this approval. Billed amount unknown.
Next              Type evaluator validation to inspect the evidence privately.
```

`evaluator validation` starts with the decisive private evidence.

```console
Private · Synthetic case · sequence
Author           holds · 3 IDs (delivered)
Reviewer         fails · 3 IDs (delivered)
Reviewer interpretation · plan.comparisons[1].measure, plan.comparisons[1].correctness, plan.stop
  │ First difference at position 2 after joining in delivery order. Length and multiplicities agree.
Host-checked values · list positions start at 1 within each field
  │ original.ids[2] = 7
  │ p1.ids[2] = 9
```

The reviewer interprets page order. The host resolves both positions
in the saved input. A contradictory duplicate instead shows both author
claims and **zero review calls**. No case is discarded and neither hold
allows another vote. The driver reopens each result twice with only
the binary and private database and verifies unchanged database bytes.
No real export has been tested. Collection from one snapshot remains
open even when every answer matches. Live review quality, provider
cost and human time saved remain unmeasured.

## What the regressions establish

The [authoring](../test_generated.py) and [independent review](../test_validation.py)
release tests use fresh investigations with the same binary.
The [Rust tests](../../../src/experiment/planning/review/evaluator/tests/checks.rs)
exercise malformed inputs, bounded dictionaries and recovery under the
same transaction rules.

| Exercise | What to check |
| --- | --- |
| Disclosure | Compare the actual stdin and schemas with each inspection and the approved material. Cancel, send EOF or use a stale code at either gate. |
| Independence | Reverse completion order, serialize delivery and use one profile twice. Changing only source or a private answer leaves the opposite input byte-identical. A renamed field reaches both authors in stdin and stays out of command arguments and schemas. |
| Blind review | Changing only an answer, ID, reason, target, case order or evaluator source preserves the reviewer input. Changing the pages within the same handle changes the independent derivation. Test both clients and renamed fields and checks. |
| Shared mistake | Pair the wrong author with a reviewer that compares only ID multiplicities. Both miss the reorder. Reopening shows corroboration for these cases, a shared-error warning and no qualification. |
| Reply size | Before consent, account for required quantities and cite a field on the same row as its observation ID. Refuse a suite whose shortest complete reply exceeds 32 KiB. Keep a fitting proposal eligible. |
| Partial work | An invalid design spends one call. A refused control reply leaves a draft. Only a fresh one-call confirmation sends a missing assignment. Selecting the successful author's model as a replacement warns about correlated mistakes. |
| Races | Race confirmations and a perspectives round. Redesign or withdraw under a pending code. Withdraw before dispatch, during login and after delivery. Detach, lose the owner, account and reopen twice. |
| [Prompt delivery](../../../src/experiment/planning/review/evaluator/dispatch/tests/staging.rs) | Lose peer cleanup during commit or after the direct prompt is staged. Check process starts separately from stdin. A saved launch failure means unsent. A missing receipt leaves the possible charge visible. An author already given its input can finish. |
| Authoring total | Start with a generic `prepare` that returns inability, then approve the design and both authors. Reopen twice with only the binary and database. The same approval shows four possible calls instead of the usual three, still with zero builds and trials. |
| Settlement | Hold the journal writer across the deadline. The late receipt stays historical. Refuse one receipt during the other author's login and verify that the prompt stays unsent until accounting and fresh consent. |
| Replay | Recompute identities with changed settings, then reopen using a copied binary and private database without either CLI. Break the link or newest row and verify that only numbered history remains. |

For the command reference see [Design checks for a new question](../../../docs/questions.md#design-checks-for-a-new-question).
The [provider protocol](../../../docs/providers.md#generate-a-contract-and-propose-controls)
explains the disclosure boundary and receipt rules.
