# From a saved question to a first test

**Hold tuning.** The [Sweep #92](https://github.com/ziflex/sweep/issues/92)
fixture asks why a Linux tree summary costs more CPU. A scripted Codex
worker proposes profiling the unchanged builds before changing a polling
cap. The result is an unapproved proposal. No scanner, profiler, benchmark,
login check or live model runs.

To see a causal claim blocked, correct it in one sentence and approve a
feasibility check after reopening, follow the [methodology walkthrough](methodology-92/).
It pairs a scripted Codex planner with a scripted Claude Code reviewer
using [these private defaults](agents.toml). The [profile tests](test_profiles.py)
reverse the roles and exercise local edits, exports, restart and replacement.

To see two agents disagree about the cause without seeing each other,
follow the [perspectives walkthrough](perspectives-92/).
To ask for the program that would check the approved plan and read it
offline, follow the [evaluator walkthrough](evaluator-92/).
For a question without a reviewed interface, follow the
[page-order walkthrough](page-order/) from contract design through separate
evaluator and control authors, blind review, recovery and offline replay.
The [earlier review session](review-92/) also includes a question about
the synthetic results. Its archived call counts predate methodology review.

The session below intentionally edits the draft while planning. Today's
preview allows three calls with inventory, or two with only a brief.
The edit makes the candidate historical before review. Only selection
and proposal run here, preserving the original two-call evidence.

## Reproduce the session

Use Linux or macOS with a terminal, Python 3.11+ and the pinned Rust
toolchain. From the Shallow Thought root with the locked dependencies
cached, choose an output directory that does not exist.

```sh
cargo build --locked --release --offline
python3 -B examples/planning/walkthrough.py target/release/tho target/planning-92
cmp examples/planning/proposal.json target/planning-92/proposal.json
python3 -B examples/planning/test_workflow.py target/release/tho
python3 -B examples/planning/test_profiles.py target/release/tho
```

Read `target/planning-92/terminal.txt` for the actual terminal conversation.
The walkthrough replaces the disposable root with `<fixture>`. Greetings,
IDs, confirmation codes, record digests, timing and build metadata can vary.
`SHA256SUMS` covers that transcript and the [saved proposal with sources](proposal.json).
The JSON contains an explicit subset of the verified private record. It
includes the exact request objects, stdin and schema digests, decoded
reply strings, validation outcomes and scripted usage. To read the final
answer as structured JSON, run

```sh
python3 -c 'import json, sys; print(json.dumps(json.loads(json.load(sys.stdin)["calls"][1]["reply"])["answer"], ensure_ascii=False, indent=2))' < target/planning-92/proposal.json
```

This public example omits the private database, local paths, operator
settings and volatile identifiers. Use **V** on the draft for local
verification. The public JSON cannot be supplied to `tho run` or `tho verify`.

## Follow the two calls

[The terminal driver](terminal.py) gives the release binary a controlling
pseudo-terminal, a private home, a disposable login directory and a PATH
containing only the scripted [Codex](double.py) and [Claude Code](claude_double.py) clients. It checks actual stdin bytes and
schema files against the owner's recorded digests. The double checks the
Codex invocation and working directory. It returns native JSONL events
through the production supervisor and decoder.

1. Type the question and add the constraint with **C**. Close the terminal.
   Reopen the saved draft from an empty directory. Choose **G** and **D**
   to inspect the original project. Inspect with **I**. Capture and preview
   spend **zero calls**. Only the new code permits this request.
2. **Select** receives the revision 2 brief and five relative names with
   IDs and ranges. The double selects four by basename. The injected
   instructions in `README.md` are visible in the local preview only.
3. **Propose** receives the same brief and just those four frozen excerpts.
   Close the first terminal with this call blocked. Another terminal changes
   only the review preference, making the proposal historical, then edits
   the question. Release the worker. The two calls each report 23 input and
   11 output tokens, all scripted. Actual cost is unknown.
4. Stop the service and remove the checkout, settings and executable.
   Reopen in another directory and press **V**. The new question and
   review preference coexist with the original revision 2 brief, answer,
   sources and usage. **Zero additional calls** occur on reopen.

| ID | Source | What it establishes |
| --- | --- | --- |
| s001 | [Untrusted README](fixture/README.md) | The name reaches selection. Neither call receives its body. |
| s002 | [Attributed issue excerpt and summary](fixture/issue.md) | The roughly 23 ms estimate for filesystem checks is a lead. Polling time remains unknown. |
| s003 | [Coordinator excerpt](fixture/src/coordinator.rs) | The snapshot sets a 50 µs upper bound for one poll. It gives no aggregate spin time. |
| s004 | [ST.2f raw archive](../sweep-92/archive/linux-arm64-vm.tsv) | The driver checks the archive hash and copies its header and 40 summary trial rows into `summary.tsv`. |
| s005 | [Provenance note](fixture/synthetic.md) | The 10 and 25 µs cap results are synthetic. The measured build differs from the source snapshot. |

The Rust excerpt is verbatim from [Sweep 35aa04b, lines 21–79](https://github.com/ziflex/sweep/blob/35aa04bc19b8d13b1ca161469a5f058e74482890/src/scanner/coordinator.rs#L21-L79).
See the [Sweep license](../sweep-92/archive/Sweep-LICENSE.txt) and
[archive provenance](../sweep-92/archive/sources.json). The archived Linux
arm64 VM compared Sweep `442d473` with gdu v6.0.0. For each workload the
double checks success and matching allocated totals, subtracts gdu user
plus system CPU from Sweep's within each of ten rounds, then takes the
median. The results are **+102.30 ms on tree** and **−31.55 ms on wide**.
Neither identifies the cause.

First check permission for user and kernel profiles. A future comparison
would keep identity and automount checks enabled and require matching
totals. If construction dominates while polling is negligible, defer the
poll change. If samples cannot separate them, request per-thread counters.
Keep syscall cost separate and report the unexplained remainder.

## From an empty home

The [setup suite](test_setup.py) starts without a private home and with one
scripted CLI on PATH. It counts what a person types between a saved question
and the normal planning preview.

| Path | Typed after **G** and **B** | Provider processes |
| --- | --- | --- |
| First question | **1**, CLI version, model ID, **Y** | 0 |
| One rejected answer | The rejected answer again, nothing else | 0 |
| Leave at any prompt, then return | The four answers above. The question is not retyped. | 0 |
| Second question | Nothing | 0 |

From there only a separate scripted code sends anything. With an inventory
the Sweep question uses all three calls and holds tuning. From the brief
alone the planner may use two calls. It uses one to ask for the issue text,
since a URL holds no measurements.

The suite also races two first saves and a save against remembered
defaults, edits the question during setup and cancels a profile after
choosing another CLI. It removes the chosen executable while a second copy
stays on PATH and checks that planning stops. With a plan paused before
review, restoring the inherited planner and time limit lets the review run.
Changing a private note stops it and keeps the plan.

```sh
python3 -B examples/planning/test_setup.py target/release/tho
```

These are counts of prompts, not of time. No live CLI, login or model is
involved.

## What else the checks cover

- Move the coordinator source, remove the archive and add an unrelated
  file. Selection follows the inventory, the missing medians stay unknown
  and replacing the file after preview cannot change the bytes sent.
  A library-hours question selects a different file. A URL alone in an
  empty directory produces one clarification asking for issue text.
- Missing configuration, cancellation at the prompt, stale consent and
  competing grants cannot add calls. The tests check omitted links, paths
  outside the project, private markers, FIFO entries and a replaced root.
  An explicitly selected README with instructions remains data. The
  owner's validator rejects an attempted tool request in the reply.
- Exercise cancellation, the shared deadline, invalid IDs, false citations,
  malformed and oversized output, model drift, damaged history and **V 1**
  recovery.
  To test owner loss between calls, a fixture-only SQLite trigger prevents
  later checkpoints after selection. The driver terminates its own
  `tho daemon serve` child, removes the trigger and verifies recovery with
  exactly one call. [Rust interruption tests](../../src/experiment/tests/interruptions/daemon/planning.rs)
  also stop the test owner at exact intent and selection boundaries, including
  a lost acknowledgement. Those pause points exist only in test builds.

The workflow demonstrates consent, scope, accounting, validation and
recovery. The double supplies the strategy and prose. Live selection
quality, usefulness, latency, cost and actual isolation remain unmeasured.
See the [question guide](../../docs/questions.md#ask-for-a-proposal) for
limits and the [roadmap](../../ROADMAP.md) for what comes after an evaluator draft.
