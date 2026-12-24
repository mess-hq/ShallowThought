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
other order and still fails there, because it never cites the scan it lost.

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
`Not compared`, gives the reason and still shows the captured output.
References remain unavailable. The Sweep original has a second flaw. It answers `fails` when polling
and construction have equal counts, although separate labels already tell them
apart. The reversal original agrees by name on its three records.

## Run the programs yourself

This needs a local Go and a directory that does not exist yet.

```sh
examples/evaluator-controls/run.sh rehearse target/evaluator-controls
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
If the supervisor cannot confirm process cleanup, the rehearsal stops,
retains its private workspace and reports the location.

```sh
examples/evaluator-controls/run.sh replay DIR TRUSTED-SHA256
```

Only `rehearse` launches Go. Replay takes the digest separately because
one stored beside a changed record proves nothing. A changed input, answer,
output or rule, or a missing case, is refused before any conclusion appears.
The current comparison rule (`evaluator-controls-v2`) requires literal JSON
strings for states on both sides of the comparison. The public contract
remains v1. Use the corresponding earlier checkout to replay a recording
from before this rule and the build recipe pin.

The committed run used Go 1.27.4 on macOS arm64. Its 91 runs and ten builds
took about six seconds.

## How a result is reached

- **Plan content** identifies the compact JSON of the corrected plan sent
  to the evaluator author. [test_sources.py](test_sources.py) derives the
  fixtures from the scripted planner. The [release tests](../planning/test_evaluator.py)
  compare them with both captured requests. The approval's revision digest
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
| Failed a control | Any answer is wrong or breaks the contract. A later timeout does not hide it. |
| Incomplete | Nothing was wrong, but a run did not finish. |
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
- **The Go runs are trusted code.** Time, output and descendants are bounded.
  Memory, CPU share, network and file access are not. Never use this path for
  a program that a model wrote. ST.2j.2b owns the isolated runner.
  ST.2j.2c connects it to the checker and owns the separate grant and
  draft qualification.
- **Real runs happened on macOS arm64 only.** Linux CI replays that recording
  and tests the supervisor with `/bin/sh`. A Go run on Linux is still open.
- **Three readings of the plan are ours.** Samples that could belong to either
  label are called `mixed`, and any of them means the labels do not separate.
  An incomplete scan blocks its whole workload. A label that was never
  classified blocks, while a measured zero counts.
