# Named local investigations

A campaign asks one question about one supplied implementation. You can
preview it offline, submit it, edit your working files, and still recover
the original investigation. Use a new output directory to try the edits.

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
project. The source directory contains candidate files. Both maps register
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
cases, expectations and timing workload. Its directory supplies both
implementations and the fixed `evaluate.sh` launcher. Each execution input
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
execution. Neither command starts a service, creates run state, searches
for tools or executes project code. In JSON, unknown runtime facts such as
tool version, run ID, absolute deadline and result are `null`.

The steps are `version`, `baseline`, `candidate`, `baseline-time` and
`candidate-time`. Baseline correctness must pass before the candidate is
checked. Timing requires both implementations to pass. Output is limited
to 64 KiB per stream per step. The example requests 240 seconds, below
both the default 300-second ceiling and the optional 270-second ceiling.

A preview reserves nothing. `run` resolves the files again. For managed
work the owner checks that its resolution matches the client's plan before
accepting it. The journal commits the plan and the exact six execution
inputs together. Read the accepted `plan_id` in `run --detach --json`,
`status --json` or `record.json` under `plan`. Plain `--detach` prints only
the run ID so scripts can capture it.

| Change before a fresh submission | Plan ID |
| --- | --- |
| Edit TOML comments, spacing or key order | Same. The source digest changes. |
| Move the project with identical settings and inputs | Same. Private directories are excluded. |
| Change the claim, selected names, budget or ceiling | Different. |
| Change the bytes of any execution input, including the contract | Different, even under the same filename. |

Named runs use a v2 evidence record. `plan.effective` describes the selected
project, campaign, evaluator, candidate, claim, ordered steps and limits.
`plan.sources` records the original requested settings and SHA-256 digests
of the selected TOML files. The input map covers `submission.json`,
`contract.json`, `evaluate.sh`, `baseline`, `evaluator` and `candidate`.
The generated submission contains only the candidate filename and claim.

For an independent check, SHA-256 the compact UTF-8 JSON array
`["tho.plan.v1", effective, input_sha256]`. Keep the field order in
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
data = json.dumps(["tho.plan.v1", plan["effective"], inputs],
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
ST.1e-capable build for named records and journals. The existing
[terminal and script rules](../README.md#terminals-and-scripts) apply to
both submission formats.
