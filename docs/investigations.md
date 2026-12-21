# Named local investigations

Supply an implementation and claim, or [ask a scripted worker for
one](#ask-for-a-candidate). You can preview a campaign offline, submit it,
edit your working files, and still recover the original investigation.
Use a new output directory to try the edits.

## Start with the dedup example

Run these commands from the repository root after
[building `tho`](../README.md#build-and-run-from-source). The examples use a
research directory beside the source checkout. Work in a disposable copy.

```sh
tho="$PWD/target/release/tho"
lab=$(mktemp -d)
results=$(mktemp -d)
cp -R examples/research examples/dedup examples/operator.toml "$lab/"
cd "$lab/research" || exit 1
"$tho" validate
"$tho" plan ordered
"$tho" plan ordered --json
"$tho" plan ordered --environment ../operator.toml
```

For a self-contained starter, run `tho init` in an empty directory
instead. It installs the same two campaigns with a local `source/` tree and
an optional `operator.toml`. It creates only missing files. Inspect any
existing files before using them. The operator file has no effect unless
you explicitly select it.

## Four definitions

All four use `version = 1`. Files must be UTF-8 TOML up to 64 KiB. Unknown
fields, duplicate keys and unsupported versions are errors. Names start
with a lowercase ASCII letter and contain at most 64 lowercase ASCII
letters, digits, underscores or hyphens.

```text
operator.toml
research/
  tho.toml
  ordered.toml
  sorted.toml
  dedup.toml
dedup/
  contract.json   evaluate.sh   baseline.go   evaluator.go
  ordered.go      sorted.go     ordered.json  sorted.json
```

**[Environment](../examples/operator.toml).** Only the operator selects
this file with `--environment FILE`. The project cannot set it. The
default ceiling is 300 seconds if the file or the setting is omitted.
Use whole seconds from 1 to 300.

```toml
version = 1
max_elapsed_seconds = 270
```

**[Project](../examples/research/tho.toml).** The name identifies the
project. The source directory holds supplied candidates or a Git checkout
for worker assignments. Both maps register
names and locate definitions. All three kinds of paths are relative to
the project file.

```toml
version = 1
name = "dedup"
source = "../dedup"

[campaigns]
ordered = "ordered.toml"
sorted = "sorted.toml"

[evaluators]
dedup = "dedup.toml"
```

**Campaign.** The [ordered campaign](../examples/research/ordered.toml)
records the author's claim. Its candidate is a single filename under
the project source directory. It must select a registered evaluator.
`budget_seconds` defaults to the effective ceiling. A request outside
1 through that ceiling fails before acceptance.

```toml
version = 1
claim = "Using a set preserves the order of first occurrences."
candidate = "ordered.go"
evaluator = "dedup"
budget_seconds = 240
```

The [sorted campaign](../examples/research/sorted.toml) uses the same
checks on a candidate that returns unique values in sorted order.

```toml
version = 1
claim = "Sorting the unique values preserves the order of first occurrences."
candidate = "sorted.go"
evaluator = "dedup"
budget_seconds = 240
```

**[Evaluator](../examples/research/dedup.toml).** Locate the trusted
[contract](../examples/dedup/contract.json) relative to the evaluator
definition. Contract v1 owns the baseline and evaluator filenames, ordered
cases, expectations and timing workload. Its directory supplies the evaluator,
the fixed `evaluate.sh` launcher and, for supplied candidates, the baseline.
Each execution input
must be a regular file of at most 1 MiB. Input files may not be symlinks.

```toml
version = 1
contract = "../dedup/contract.json"
```

`tho` finds the nearest `tho.toml` from the current directory up through
its parents. Use `--project FILE` to choose another file. All CLI paths,
including `--project`, `--environment` and `--out`, start in the submitting
shell's directory. TOML paths are relative to their owners as described
above. There is no shell expansion. To inspect from the source directory
in this example, use `tho plan ordered --project ../research/tho.toml`.

## What the plan ID covers

`tho validate` checks all registrations, including unused evaluators.
`tho plan NAME` checks the selected campaign and displays its proposed
execution. Neither starts a service, creates run state, launches a worker
or runs the evaluator. Worker assignments use local Git to read the pinned
baseline. Supplied candidates need no tools for preview. In JSON, unknown runtime facts such as
tool version, run ID, absolute deadline and result are `null`.

The steps are `version`, `baseline`, `candidate`, `baseline-time` and
`candidate-time`. Baseline correctness must pass before the candidate is
checked. Timing requires both implementations to pass. Output is limited
to 64 KiB per stream per step. The example requests 240 seconds, below
both the default 300-second ceiling and the optional 270-second ceiling.

A preview reserves nothing. `run` resolves the files again. For managed
work the owner checks that its resolution matches the client's plan before
accepting it. The journal commits the plan and all inputs known at submission
together. Read the accepted `plan_id` in `run --detach --json`,
`status --json` or `record.json` under `plan`. Plain `--detach` prints only
the run ID so scripts can capture it.

| Change before a fresh submission | Plan ID |
| --- | --- |
| Edit TOML comments, spacing or key order | Same. The source digest changes. |
| Move the project with identical settings and inputs | Same. Private directories are excluded. |
| Change the claim, selected names, budget or ceiling | Different. |
| Change the question, revision or selected scripted response | Different. |
| Change the bytes of a submitted input, including the contract | Different, even under the same filename. |
| Accept a generated file and claim | Same. The answer has its own digest. |

Named runs with supplied candidates use a v2 evidence record. `plan.effective` describes the selected
project, campaign, evaluator, candidate, claim, ordered steps and limits.
`plan.sources` records the original requested settings and SHA-256 digests
of the selected TOML files. The input map covers `submission.json`,
`contract.json`, `evaluate.sh`, `baseline`, `evaluator` and `candidate`.
The generated submission contains only the candidate filename and claim.

For supplied candidates, SHA-256 the compact UTF-8 JSON array
`["tho.plan.v1", effective, input_sha256]`. For a worker assignment use
`["tho.assignment.v1", effective, submitted_inputs]` with only the four
roles known at submission. Keep the field order in
`tho plan --json` or `record.json` and sort the input map by role. Include no trailing
newline. The following optional Python check recomputes all six hashes
from a bundle in the current directory.

```python
import hashlib
import json
from pathlib import Path

record = json.loads(Path("record.json").read_bytes())
plan = record["plan"]
roles = ["baseline", "candidate", "contract.json", "evaluate.sh",
         "evaluator", "submission.json"]
inputs = {role: hashlib.sha256(Path(role).read_bytes()).hexdigest()
          for role in roles}
assert inputs == record["input_sha256"]
domain = "tho.plan.v1"
if "assignment" in plan["effective"]:
    domain = "tho.assignment.v1"
    del inputs["candidate"], inputs["submission.json"]
data = json.dumps([domain, plan["effective"], inputs],
                  ensure_ascii=False, separators=(",", ":")).encode()
assert hashlib.sha256(data).hexdigest() == plan["plan_id"]
```

The source digests let you compare available authoring files to the ones
used at acceptance. The portable record omits raw TOML, configuration
paths, the host tool search path and unrelated environment settings.
Review the claim, source, evaluator output and diagnostics for private data
before sharing. Checksums detect damage and cannot establish authorship.

## Submit, recover and replay

**Run only trusted code.** The launcher, evaluator and implementations run
with your permissions. There is no sandbox, network isolation or memory
limit. Use the same build, absolute tool search path, shell and toolchain
for recovery. The Go example uses `/bin/sh`, `mv` and Go 1.21 or newer.

From the disposable `research/` directory above, run the ordered campaign
and wait for it to finish. In a terminal `attach` lets you detach with
**q then Enter**. To watch again, use the same ID.

```sh
id=$("$tho" run ordered --environment ../operator.toml --out "$results/ordered" --detach)
"$tho" attach "$id"
"$tho" status "$id" --json
"$tho" run sorted --out "$results/sorted" --foreground
"$tho" replay --trust-local "$results/ordered"
"$tho" replay --trust-local "$results/sorted"
```

To pause an active run, use `tho pause RUN_ID` and check `tho status RUN_ID`
until the pause settles. You can now edit the files. From any directory on
the same host, `tho resume --trust-local RUN_ID` authorizes only the
remaining steps. The deadline includes pause and downtime. Uncertain
attempts stay blocked. Cancellation is permanent. See
[daemon recovery](../README.md#troubleshooting-managed-experiments) for
lost replies and unavailable state.

A matching managed submission to the same destination returns the existing
receipt. A different plan conflicts. After the original finishes, change
`ordered.toml` to select `sorted.go` and submit `ordered` to a fresh output
directory. The edited campaign should fail the first-occurrence case.
Replay verifies the saved evidence and repeats correctness under a fresh
budget of the recorded duration. It never repeats the timings.

## Reproduce the interruption at exactly three calls

The CLI can finish too quickly for a manual pause at a specific step.
These tests use a checkpoint compiled only into the library test executable.
Run from the repository root. The first command uses controlled observations.
The other two build the release binary and opt in to real Go execution.

```sh
cargo test --locked --lib paused_named_investigation -- --nocapture
cargo build --locked --release
cargo test --locked --release --lib named_go -- --ignored --nocapture
```

The test pauses after candidate correctness commits, edits all four
definitions, moves the authoring tree out of reach and kills the paused
test owner. A client in another directory recovers the same ID, plan and
deadline. The independent log must show three calls before the pause and
only the two timings afterward. A fresh submission of `ordered` sees the
sorted candidate, rejects it after three calls and skips both timings.

The test copies both bundles away, removes the original project and private
state, and repeats three correctness calls for each replay. Damaging the
retained candidate must cause verification to fail with zero new calls.

## Ask for a candidate

Use a fresh shell in the repository root after building release. This
trusted local example needs Git with `--object-format=sha1`, Go 1.21 or
newer, `/bin/sh` and `mv`. The [setup script](../scripts/init-worker.sh)
creates a disposable Git checkout, separate checks and two operator files.
Only `baseline.go` is committed. There is no candidate in the source.
The two scripted responses are built into the worker executable.

```sh
tho="$PWD/target/release/tho"
lab=$(TMPDIR=/tmp ./scripts/init-worker.sh)
export THO_HOME="$lab/state"
results="$lab/results"
cd "$lab/research" || exit 1
git -C ../source ls-files
cat propose.toml ../ordered.toml
"$tho" validate --environment ../ordered.toml
"$tho" plan propose --environment ../ordered.toml --json
```

The script writes this campaign with the full local commit ID. A campaign
must choose exactly one form. Omit both `claim` and `candidate` when using
`[assignment]`. The question must be nonblank and at most 4,096 UTF-8 bytes.

```toml
version = 1
evaluator = "dedup"
budget_seconds = 240

[assignment]
question = "Can a set preserve first-occurrence order?"
revision = "09feee4acbdc6de65247d11e1d50f78c728f6527"
output = "candidate.go"
```

The operator explicitly selects a fixture with `--environment`. The file
contains `version = 1`, `max_elapsed_seconds = 270` and either
`worker = "scripted-ordered"` or `worker = "scripted-sorted"`. The project
cannot select a runtime, set a host command or widen permissions. Both
settings exercise one deterministic child process implementation. There is
no model call, authentication, model switch or paid fallback.

Check for `candidate: "pending"` and four input hashes in the preview.
Let each `attach` finish before submitting another run. To watch from a
different directory, use the same absolute `THO_HOME` and `tho` paths.

```sh
id=$("$tho" run propose --environment ../ordered.toml --out "$results/ordered" --detach)
"$tho" attach "$id"
"$tho" status "$id" --json
control=$("$tho" run propose --environment ../sorted.toml --out "$results/sorted" --detach)
"$tho" attach "$control"
"$tho" status "$control" --json
cat "$results/sorted/report.txt"
"$tho" daemon stop
"$tho" replay --trust-local "$results/ordered"
"$tho" replay --trust-local "$results/sorted"
```

After reviewing both results, keep any portable copies you need. Once
cleanup is confirmed and the daemon has stopped, leave the lab and remove
the entire disposable directory, including its private state. Exit the
shell to restore your usual service selection.

### What survives interruption

| Boundary | Evidence and authority |
| --- | --- |
| Assignment accepted | The receipt identifies the run, original deadline and `plan_id`. That ID is the assignment ID. The journal already contains the effective settings and exact baseline, contract, launcher and evaluator. A matching resubmission to this destination returns the same receipt even after a file arrives. |
| Worker admitted | The owner records its service instance, a new attempt ID and start time before spawning the child. Each entry consumes one of two attempts. `status --json` shows `worker.attempts`, `outstanding` and `cleanup`. |
| Candidate accepted | After the writer group settles, the owner checks the current attempt, zero exit, one matching completion, claim, digest and file set. One SQLite transaction saves and verifies the candidate, submission and provenance. The claim supplies no measurement or verdict. |
| Evaluation | The same five-step assessor reads the frozen candidate in fresh build directories. A v3 record includes worker output, status and elapsed time alongside the plan and independent evaluator observations. Replay checks their linkage before repeating correctness. |

The pinned revision must name a local commit with a regular baseline blob
at the checkout root. Git reads that blob directly. The index, working
files and untracked files are left alone. The writer sees a private working
directory with only `assignment.json` and `baseline.go` (up to 64 KiB each).
The only new file allowed is `candidate.go` (up to 1 MiB). The fixture
requires UTF-8 source beginning with a `package main` line and a nonempty
body. Links, other files, changed inputs and malformed events fail the
handoff. The event is limited to 4 KiB, with 64 KiB captured per stream.
These are admission and capture bounds. Separate directories and process
groups provide no hostile-code containment, network isolation, memory
limit or disk quota. Only use trusted local inputs and tools.

The same deadline covers writing, waiting, downtime and evaluation. A
pause allows the admitted writer to settle, then holds the slot. Use
`tho resume --trust-local RUN_ID` for the remaining steps. Cancellation
and expiry close admission. A settled worker failure without a candidate
leaves an unresolved private journal and no comparison bundle. Inspect
the cause and action in status. Quota, authentication and refusal responses
require operator review. Unknown provider usage is `null`.

Only a clean retryable first failure allows
`tho retry --trust-local RUN_ID ATTEMPT_ID`. Clear any pause with trusted
resume first. Ordinary resume never spends the retry. Both attempts stay
in the evidence. A duplicate or superseded completion cannot replace an
accepted file. If the owner disappears with an outstanding writer intent,
the run stays blocked even if a file exists or the deadline passes. Follow
the [unconfirmed cleanup guidance](../README.md#troubleshooting-managed-experiments).

### Sample report

Both workers claim “This set implementation preserves first-occurrence
order.” The same evaluator checks the claim independently.

| Evidence | Ordered | Sorted |
| --- | --- | --- |
| Candidate handoff | Accepted | Accepted |
| Observation for `[3,1,3,2]` | `[3,1,2]` as expected | Expected `[3,1,2]`, got `[1,2,3]` |
| Disposition | Passed all six cases | Rejected on first occurrences |
| Timing | One baseline and one candidate measurement | Skipped |

Read the actual measurements in `report.txt` and the raw observations in
the step streams. Six examples do not prove general correctness. One
timing pair cannot establish a reliable speedup. Scripted output provides
no evidence of model capability.

### Reproduce worker recovery

From the repository root, run the ordinary controlled checks first.
The last command separately opts into real Git and Go. Fault controls and
the independent launch logs exist only in the test harness.

```sh
cargo test --locked --lib daemon::generated -- --nocapture
cargo build --locked --release
cargo test --locked --release --lib generated_go -- --ignored --nocapture
```

The test closes a controlling terminal during writing, reattaches from
elsewhere, then kills the owner after candidate acceptance and before
the first evaluator call. It deletes the writer workspace and moves
the authoring files away. List, status and attach recover the same IDs,
deadline and digest without executing anything. Trusted resume must bring
the ordered total to one worker, five calls and one publication. Repeated
resume and redelivery add zero. Sorted takes one worker and three calls.
The real Git check also compares staged, unstaged and untracked edits.

The test copies both bundles out, deletes the original state and replays
each with three additional correctness calls. A changed candidate must
fail before any tool runs. Separate tests interrupt acceptance, reject
invalid responses, account for descendants and exercise pause, cancellation,
expiry, explicit retry and late results.

## Keep using JSON

Existing `tho run path/to/proposal.json --out DIRECTORY` commands require no
migration. JSON retains its original bytes, adjacent contract, 300-second
budget, journal and v1 record. To adopt named runs, register an evaluator
that points at the same contract, set `source` to the candidate directory
and copy the candidate filename and claim into a campaign. Keep old bundles
as they are.

An existing extensionless JSON file still works. If its name matches a
campaign in the nearest `tho.toml`, `tho run` refuses to guess and exits 2.
Choose `./name` for the literal path or `--project FILE` for the campaign.
Project and operator options apply only to named runs, so `--environment`
also selects the campaign. If the nearest `tho.toml` cannot be read, `tho`
cannot rule out a campaign. Use `./name` for the file. Use an
ST.1e-capable build for supplied named records and journals and ST.1f
or later for worker assignments. The existing
[terminal and script rules](../README.md#terminals-and-scripts) apply to
both submission formats.
