# Would this evaluator have caught a bad observation?

**Not the one we drafted for Sweep #92.** Two Sweep scans claim the same tree
round and one of them failed. The [approved plan](sweep/plan.json) allows one
pair per workload and says to stop if checks fail, so the program has to block.
Its answer depends on which row comes first.

| Order of the two rows | Original program | Required | Corrected program |
| --- | --- | --- | --- |
| Failed, then successful | `holds` | `blocked` | `blocked` |
| Successful, then failed | `blocked` | `blocked` | `blocked` |

The cause is one assignment, `rounds[s.Round][s.Tool] = s`. A later scan
replaces an earlier one, so the failure can vanish. The program still names
every plan reference that [`prepare`](../../docs/questions.md#prepare-an-evaluator-draft)
asks for. Reading its coverage list would not have found this.

These are real program runs on **synthetic** records. Both programs got the
same facts, each in the format it reads. No scan, benchmark, provider or
project experiment took place. **Hold tuning.**

The recording keeps the original profiling sources. The current
`corrected` and `last_row_wins` programs also block a separation claim
when all samples are unrelated. Their source digests changed, so replay
reports a different checkout for Sweep. The original cases and results
remain intact. The [paired measurement evaluator](poll/public/contract.md)
has its own assignment and [operator procedure](../sweep-92/poll/).

## See it without Go

From the repository root, with the pinned Rust toolchain and cached
dependencies on Linux or macOS:

```sh
examples/evaluator-controls/run.sh check
```

The command replays the [committed recording](recorded/). It leads with each
result, then prints the smallest record that settles it. This excerpt leaves
out the five rows of the record.

```text
sweep · last_row_wins
FAILED A CONTROL
Controls        17 planned · 15 matched · 2 wrong · 0 unreadable · 0 unfinished
Decisive case   tree-failed-then-ok · 5 observations
Why it matters  Two Sweep scans claim the same tree round and one of them failed. Nothing says which one belongs to the pair.
Approved text   plan.resources · "one pair per workload"
                plan.stop · "Stop if totals differ or checks fail."
Required check  tree_frames_distinguishable
Expected        blocked · cites o1 o2 o5
Observed        holds · cites o1 o2
```

`last_row_wins` is the original mistake in a program that follows the new
[output contract](sweep/public/contract.md). It answers `blocked` for the
other order and still fails there. It cites `o2 o5` and leaves out `o1`.
The two orders require the same three citations.

## What each program did

| Program | Controls | What gave it away |
| --- | --- | --- |
| Sweep `corrected` | 17 of 17 | |
| Sweep `last_row_wins` | 15 of 17 | Both duplicate orders |
| Sweep `uneven_counts` | 14 of 17 | Equal counts, an absent label and mixed samples |
| Sweep `always_positive` | 0 of 17 | Every case |
| Reversal `corrected` | 5 of 5 | |
| Reversal `endpoints_only` | 4 of 5 | `[1, 2, 3, 4]` becoming `[4, 2, 3, 1]` |
| Reversal `always_positive` | 0 of 5 | Every case |

All seven wrote readable answers to every case. Each failure is a wrong
answer, never a parsing error.

The three programs from [ST.2j.1](../planning/evaluator_double.py) run
unchanged on eight small records of their own. They read an older format and
cite no scan, so the screen shows their raw output **outside** the contract and
compares states by name. Only a successful build and a successful run with a
readable answer allow that comparison. Otherwise the report says
`Not compared`, gives the reason and still shows the captured output. A line
break inside that output appears as `\n`, so it cannot add a row.
References remain unavailable. The Sweep original has a second flaw. It
answers `fails` when polling and construction have equal counts, although
separate labels already tell them apart. The reversal original agrees by
name on its three records.

## Check the shared execution records without launching an evaluator

```sh
cargo test --locked --lib -- experiment::controls:: experiment::evaluator_controls::
python3 -B examples/evaluator-controls/test_sources.py
```

The [conformance tests](../../src/experiment/controls/tests/shared.rs) use the
exact simulated [build](../../src/experiment/controls/tests/b1.json) and
[run](../../src/experiment/controls/tests/r1.json) bytes. Neither file ends
with a newline. The checker verifies the two hashes and the link from
`r1` to `b1`. It reads the answer twice, on arrival and from the saved bytes.
The [isolated runner](../isolated-runner/README.md#let-the-checker-judge-it)
writes these very bytes through the same [record type](../../src/experiment/execution/record.rs).

For input `{"n":0}`, the field `n` supports the check. The evaluator writes
`{"checks":[{"name":"positive","status":"fails","observations":["n"]}]}`.
**The control passes.** Zero is not positive. Reporting `holds` with the
same citation fails the control. A timeout with the original stdout leaves
the trial incomplete. A clean exit with stdout `[255]` fails for invalid
output and preserves that byte.

The host fixes the response format before dispatch. Shared v1 names input
fields and requires exactly `name`, `status` and `observations` in each check.
The two reviewed domains use their published observation IDs, `version`,
`state` and any required quantities and units. Both paths compare the full
set of checks by name and the distinct citations for each. A parse failure
ends that comparison. The historical programs above have a separate reader.

## Run the programs yourself

This needs a local Go and a directory that does not exist yet.

```sh
work=$(mktemp -d)
examples/evaluator-controls/run.sh rehearse "$work/recording"
```

It builds the ten programs offline, runs each on its records and prints the
command that replays the result. It takes an output directory and nothing
else. [domain.rs](domain.rs) and [originals.rs](originals.rs) check each
embedded source against its SHA-256 before building it. Saved drafts cannot
reach this runner.

[rehearse.rs](rehearse.rs) checks the build recipe before invoking Go.
Its SHA-256 covers the compact JSON array of build arguments and ordered
Go environment settings. The recording carries the digest for replay.
The local toolchain, search path and temporary directories can vary.

Keep the printed digest separately from the directory. To replay a copy
without Go or a provider, supply the directory and that trusted digest.

```sh
examples/evaluator-controls/run.sh replay DIR TRUSTED-SHA256
```

Only `rehearse` launches Go. The [committed recording](recorded/) used
Go 1.27.4 on macOS arm64. Its ten builds and 91 runs include eight
historical trials. It retains its original `evaluator-controls-v2` evidence.
It predates attempt IDs, artifact digests and cleanup records. Replay
reports those gaps and never fills them in.

Fresh rehearsals use comparison rule `evaluator-controls-v3`. The host
freezes the revision, plan, cases, answers, format, sources and assignments.
It checks each raw v1 record against its own SHA-256, the attempt, the
selected mode, runner, toolchain, policy and phase limits. A run must name
its exact input and the artifact of its successful build. The host checks
the executable again before each use. A recorded path or digest grants no
execution authority.

Replay checks the plan digest in each file against the approved plan for
that domain before printing any result. Swapping the files and rebuilding
the checksum index cannot turn a reversal result into a Sweep result.
Earlier controls for the same plan still replay with a checkout warning.

On a fixture I/O failure, the host saves the operation and a safe cause
beside the attempt, such as `prepare build: not found` or `launch: permission
denied`. Unrecognized messages become `other I/O error`. The diagnostic
leaves the v1 record and both captured streams unchanged. An older record
without this detail still reports its original status. The account of an
isolated runner is kept the same way. It names the SHA-256 of the record it
describes, and a contradiction between the two prevents a conclusion.

If the executable becomes unreadable between trials, the host records
the failed verification and keeps earlier results. Each later trial
checks the executable again. A digest mismatch still stops the rehearsal.

### If cleanup is uncertain

The rehearsal stops with status 1 and reports the retained workspace.
Keep the printed partial replay command. It carries the digest calculated
during recording. The attempted phase is `uncertain` with cleanup `unknown`.
The checker retains available prefixes, including non-text bytes. When the
private supervisor returns only an error, empty truncated streams indicate
that no bytes were available. Later cases and programs remain unstarted,
with the cause recorded separately from the execution records.

A mismatch already observed still fails a control. With only earlier matches
the result is incomplete. Missing records, missing stop reasons or broken
links prevent a conclusion. If writing or verifying the index fails, the
diagnostic says replay is unavailable. There is no automatic retry.

## How a result is reached

- **Plan content** identifies the compact JSON of the corrected plan sent
  to the evaluator author. [test_sources.py](test_sources.py) derives the
  fixtures from the scripted planner. The [release tests](../planning/test_evaluator.py)
  compare them with both captured requests at revision 2. The approval's revision digest
  also binds the source, parent revision and corrections. The earlier
  `review-92/after.json` lacks "checks fail" in its stop rule.
- **The controls** are literal records and answers. Each says why it exists
  and quotes the approved text it exercises. They were committed before any
  program. The [public contract](sweep/public/) and the
  [withheld cases](sweep/withheld/cases.json) are separate files.
- **A program** gets one record on stdin. It sees no case name, answer or other
  case, and its source is always called `program.go`.
- **The comparison** in [controls](../../src/experiment/controls/mod.rs)
  starts no process and names no domain. It compares every state, quantity
  and cited observation. A correct `blocked` is a match.

| Result | When |
| --- | --- |
| Failed a control | A clean run gives a wrong answer, wrong support or invalid output. A later interruption cannot hide it. |
| Incomplete | No failure was established and a build or trial lacked a confirmed, untruncated exit 0, or never started. |
| Passed the listed controls | Every planned case finished and matched. |

A wrong state settles more than a wrong quantity, and that more than a wrong
citation. Among equals the smallest record leads, then the case name. The
order of cases never matters.

## What a program cannot check

| Approved text | A program can check | The collector still owes |
| --- | --- | --- |
| Sweep · hold fixed | Nothing | Pin both builds, workers, host, permissions, filesystem, data, cache state and scope. Alternate the order. |
| Sweep · measure | One complete pair per workload and round, its CPU and wall differences, and the sampler that was recorded | Take those measurements, and sample user space only |
| Sweep · correctness | Equal bytes, successful exits and the recorded state of both safeguards | Record truthfully what each scan did |
| Sweep · stop | Block on bad evidence, tell labels apart, leave all residual CPU unattributed and hold tuning | Label samples in the first place. No profiler has been shown to do it. |
| Reversal · hold fixed, correctness | Every mirrored position | Take both lists from one reversal |
| Reversal · stop | One valid mismatch refutes the claim. Anything else leaves it open. | |

## What the second domain cost

The comparison was built with list reversal. Adding Sweep changed **no line**
of it or of the Go runner. It took 40 more lines to register the files.

| Written by hand | Reversal | Sweep |
| --- | ---: | ---: |
| Cases | 5 · 94 lines | 17 · 508 lines |
| Public contract | 60 lines | 122 lines |
| Correct program | 119 lines | 181 lines |
| Wrong programs | 2 · 150 lines | 3 · 451 lines |
| Declared plan mappings | 38 lines | 53 lines |

The report later learned to print the decisive record, for both domains. The
old-format programs needed their own reader. **A new question still needs this
custom work.** Someone has to choose observations, write a contract and decide
every answer. Active human time was not measured.

## Limits

- **Independence is a procedure here.** One author wrote the controls and the
  programs. The commit order and quoted plan text can be checked. Blindness
  cannot, and the withheld answers sit in a public repository.
- **A pass covers these cases and this contract version.** It says nothing
  about other records, live draft quality or the experiment. It changes no
  plan, review or approval.
- **Fresh Go runs use `reviewed_fixture`.** The supervisor allows 120 s per
  build, 5 s per run and 300 s in total. It limits each stream to 64 KiB
  and supervises the process group. CPU time equal to the wall limit,
  1 GiB each of memory and scratch, and 64 processes are **unenforced**
  policy targets. File and network access are unrestricted. Never use this
  path for a saved draft.
- **The macOS exchange passed both controls.** On macOS build
  `25G342` with Go 1.27.4 the isolated runner built `trial.go` once and ran it on
  `{"n":0}` and `{"n": 1}`. This checker passed both, live and from the
  [saved evidence](../isolated-runner/recorded/exchange.json), which replays
  on Linux and macOS. The [wrong answer, interruptions and invalid output](../isolated-runner/README.md#let-the-checker-judge-it)
  were simulated. The programs in this directory never ran in isolation.
  A passing exchange grants no authority. ST.2j.2c still owns the separate
  grant and draft qualification. Hidden memory, a hard bound on scratch, a
  lost owner and a backend for Linux [remain open](../isolated-runner/README.md#trusted-and-open).
- **The programs in this directory ran on macOS arm64 only.** Linux CI
  replays the macOS recording and tests the supervisor with `/bin/sh`. A
  [separate Linux ARM64 observation](../isolated-runner/go-fixture.md#arm64-go-observation)
  built the fixed `trial.go` once and matched both controls in fresh runs.
  Its raw evidence remains private.
- **Three readings of the plan are ours.** Samples that could belong to either
  label are called `mixed`, and any of them means the labels do not separate.
  An incomplete scan blocks its whole workload. A label that was never
  classified blocks, while a measured zero counts.
