# Named local investigations

Supply an implementation and claim, use a [scripted worker](#ask-for-a-candidate)
or ask [Claude Code or Codex](#switch-between-claude-code-and-codex) for a
proposal. You can preview a campaign offline, submit it,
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
you explicitly select it. `init` never writes to your private home.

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
this file, as a [private default](#operator-settings) or with
`--environment FILE`. The project cannot set it. The default ceiling is
300 seconds if the file or the setting is omitted. Use whole seconds from
1 to 300.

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

## Operator settings

Choose limits and an optional worker once in your private home, or per
command. The first source that applies is the only one used.

1. **`--environment FILE`.** Relative to the submitting shell's directory.
   This skips the default settings file. A missing or invalid explicit file
   is an error. A file with only limits selects no worker.
2. **`environment.toml` in the private home.** This is `$THO_HOME` when
   set, otherwise `$HOME/.tho`. `THO_HOME` replaces the normal home
   completely.
3. **Built-in limits.** If that home or its file does not exist, the
   ceiling is 300 seconds and there is no worker.

Lookup creates nothing. It never searches the working directory, its
parents or the checkout, and it ignores `env.toml`. The private home must
be an absolute path to a directory you own with mode 0700. The default
must be a regular file. Both entries reject symlinks, including dangling
links. A trailing `/` or `/.` on the home makes no difference. Parent
directories may be symlinks.

If the default file is unusable, correct it or pass `--environment FILE`.
With an explicit file, `plan` and `validate` work even if neither `HOME`
nor `THO_HOME` is set. So does `run --foreground` for a supplied candidate.

Managed submissions and resumes need the private home for run history even
with an explicit file. This includes foreground assignments and investigations.
If the home is unusable, restore the original directory and its permissions
before retrying. At mode 0500 you can still inspect history with `list` and
`status`.

`validate` and `plan` show the source and the selected path. `plan --json`
includes only `environment_source` (`explicit`, `home` or `built-in`). The
path stays out of JSON, worker requests and bundles.

| Command | Reads the default |
| --- | --- |
| `validate`, `plan`, named `run`, `preflight` | Yes, unless you pass `--environment` |
| `resume` with a provider grant | Yes, to match the settings of an unstarted turn |
| `resume --trust-local` without a grant | No. It uses frozen evidence |
| JSON `run`, `list`, `status`, `attach`, `candidate`, `verify`, `replay` | No |

The submitting client resolves the selection and sends its absolute path,
or its absence. The owner reads that same file again and refuses a plan
that no longer matches. It never looks for a default of its own, so one
that appears after submission has no effect.

A default never turns an ambiguous name into a campaign, and it grants
nothing. Each run still needs `--allow-provider` for its worker and
`--approve-plan` for an investigation.

**Labs.** Setting `THO_HOME` hides your defaults along with your run
history. Put an `environment.toml` in the lab's own home or select one
explicitly. Use the same `THO_HOME` for every later command on that run.

## What the plan ID covers

`tho validate` checks all registrations, including unused evaluators.
`tho plan NAME` checks the selected campaign and displays its proposed
execution. Neither starts a service, creates run state, launches a worker
or runs the evaluator. Worker assignments use local Git to read the pinned
baseline. Supplied candidates need no tools for preview. In JSON, unknown runtime facts such as
tool version, run ID, absolute deadline and result are `null`.

The default steps are `version`, `baseline`, `candidate`, `baseline-time` and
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
| Select identical effective settings by default or with `--environment` | Same. |
| Move the project with identical settings and inputs | Same. Private directories are excluded. |
| Change the claim, selected names, budget or ceiling | Different. |
| Change the question, revision or selected scripted response | Different. |
| Change the first probe, permitted inputs, expected bytes, hypotheses or predictions | Different. |
| Change the research framing, disclosure, instructions, schema or limits | Different. |
| Receive a research reply | Same. The response has its own ID. |
| Add or edit the public requirements for a CLI worker | Different. |
| Change provider, executable selector, declared version, model or controls | Different. |
| Change the bytes of a submitted input, including the contract | Different, even under the same filename. |
| Accept a generated file and claim | Same. The answer has its own digest. |

Named runs with supplied candidates default to a v2 evidence record. `plan.effective` describes the selected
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

## Read a verified result

Copy just the bundle and run `tho verify BUNDLE`. For investigation records
(v6–v11), the default text starts with the question and the result.
The [offline cache example](../examples/cache-challenge/README.md#read-the-planted-result)
shows how a check that **matched** the reference ruled out a worker's
explanation while the original rejection stood.

- **Candidate** describes the verified cases. A different output or a
  changed input rejects the candidate, and the line names a changed input
  even when every output matched. If a later check fails, an earlier
  mismatch still stands. A separate **Result** line shows the overall
  unresolved verdict and the failure that blocked progress.
- **Research** says why testing stopped. A worker can abstain, a policy can
  run out of turns, or the investigation can exhaust the permitted inputs.
  If research is incomplete, look for the stage, reason and replay status.
  [Failure and replay rules](#challenge-the-survivor) depend on which
  observations were already established.
- **Evidence** means the saved files agree. Verification reconstructs every
  choice, checks worker and director handoffs where present, and compares
  the original `report.txt` byte for byte. It cannot authenticate the
  source. It runs no saved code and needs no daemon or project.

The summary fits 24 lines of 80 columns. It shortens long names. A long
probe name starts with its position in the order of checks, such as `#2`,
because names can share their first letters.

Use `tho verify BUNDLE --details` to read the complete claims and names and
follow the checks in order. For each selected input, compare the scores and frozen
predictions with the candidate's output. Byte offsets start at zero.
At the end of a shorter output, `missing` means there was no byte there.
`00` is an observed zero. An unchecked input has no verified observation,
even if a check started.

Supplied predictions (v6) can be tested by the first observation. The
summary shows what that check ruled out along with any mismatch. A worker
claim (v7–v11) can only be tested by a later observation with unchanged
input. A frozen choice alone tests nothing. The summary counts each
tested explanation once. A surviving prediction establishes consistency
on those checks. The cause remains open.

Provider time adds elapsed milliseconds across worker and director
attempts, including failed attempts. It excludes local checks and time between turns. Token totals
use reported input and output counts. Cached input and reasoning output
are already included. If only some attempts report usage, the summary
labels that coverage. Actual billed cost remains unknown.

With [synthesis enabled](#explain-the-finding), the report counts research
and synthesis attempts separately and adds both to the time and token totals.
Lines prefixed with `>` quote a worker. The engine supplies the status lines,
check results and surviving set. Use `--details` for each citation's exact
relationship, check number and capture files, and for the original claim
with control characters escaped.

For the previous audit text, use `tho verify BUNDLE --verbose`. Fixed
experiments (v1–v5) show that report in every text view. The Rust
`experiment::verify(bundle, false)` interface retains that behavior too.
For scripts use `tho verify BUNDLE --json` to get the same checked record
as before. No view adds a file to the bundle.

Choose at most one flag. Conflicts return 2 before opening the bundle.
Damaged evidence returns 1 on stderr with no partial finding on stdout.
Errors from every command escape control characters before printing.
A successful check returns 0 even for a rejected or unresolved run.

## Choose one follow-up

A supplied candidate can opt into a bounded correctness investigation.
Keep the campaign's claim, candidate, evaluator and budget. Add a question,
the name of the first case and the selection rule. You can
[ask a worker for explanations](#ask-for-explanations) or supply a fixed
prediction table. In this fixed example, two explanations agree on the
first output and disagree on a second.

```toml
[investigation]
question = "Does the change extend to the adjacent input?"
first = "start"
rule = "minimax-v1"

[investigation.predictions]
local = { start = [11], adjacent = [20] }
both = { start = [11], adjacent = [21] }
```

The contract's cases are the entire set of permitted probes. Keep the
reference `expected` bytes there, independent of predictions. Supply
2–16 unique case names with distinct inputs and 2–16 named hypotheses.
Use the [same name rules](#four-definitions) for both. Each hypothesis must
predict the entire output of every case exactly once. Inputs, expectations,
predictions and both observed fields (`actual` and `after`) must be arrays of
0–255 integers, at most 1,024 bytes each. The question must be nonblank and
at most 4,096 UTF-8 bytes. The 64 KiB campaign limit still applies.
The v1 contract requires a workload. Use `{}` since timing is disabled.
An assignment, generation grant or custom routing rule cannot be combined
with this mode.

Review the [working example](../examples/follow-up/README.md), including
the code, all possible inputs, predictions and limits in `tho plan NAME`.
The plan ID covers all of them. After review, submit once with
`tho run NAME --approve-plan ID --out BUNDLE --detach --json`. The client
and owner each check the approved ID against the files they resolve.
The owner freezes the complete plan and inputs under one deadline of at
most 300 seconds. Foreground waits also use the managed slot. This
approval only applies to the supplied code and probes in this run.
Live worker approval remains separate.

1. The owner checks the tool version once. Each experiment gives a fresh
   baseline and then the same frozen candidate a one-case contract with
   an empty workload. The baseline must match the expectation and leave
   the input intact before the candidate can start.
2. A complete candidate row with unchanged input can distinguish hypotheses
   even when the output is wrong. Drop each hypothesis that predicted other
   bytes and record the first contradictory probe. Mutation rejects the
   candidate and stops the investigation without using that row to narrow
   the set. Invalid evidence leaves the question unresolved.
3. With two or more survivors, group them by predicted bytes on each unused
   probe. Discard probes with one group. Choose the smallest maximum group
   size, breaking ties by ascending probe ID. Stop if no explanation fits,
   one remains or no probe can split the survivors.
4. The owner commits the first capture and choice together before admitting
   the next attempt. Check only the chosen input, then stop, even if several
   explanations still fit. A passing second check preserves a first rejection.

`tho status RUN_ID --json` exposes `finding` during and after the run.
The v6 record stores it under `investigation`. Each probe is identified by
its run and case name. Each process attempt has a separate ID. Inspect
`observations`, `contradicted_by`, `largest_groups`, `selection`, `survivors`,
`unchecked` and `stop_reason`. A verdict says nothing about the permitted
probes in `unchecked`, which have no verified observation. The report names
them too. The selection includes its parent ID and the SHA-256 of
the first observation encoded as compact UTF-8 JSON in record field order
without a trailing newline. Its prediction keys identify the first survivors.
If the second experiment fails, the overall verdict is unresolved and
`finding.correctness` retains any established rejection. A pre-launch stop
appears in `investigation.closed` without inventing an attempt.

In v6, `investigation.started_unix_ms` records when the original budget
started. Adding the approved budget in milliseconds must give
`investigation.deadline_unix_ms`. Each attempt's `started_unix_ms` records
admission. Times must be in order, at or after the start and strictly
before the deadline. Cleanup may finish later. Recovery and verification
check these relationships independently of the current clock. They cannot
authenticate the host clock. Earlier draft v6 records without these times
or `unchecked` require their original build. Versions 1–5 are unchanged.

Use the [usual controls](#submit-recover-and-replay) by run ID. Inspection
never dispatches. After owner loss, use `tho resume --trust-local RUN_ID`
with the same build and tools. Recovery rechecks the parent and decision
before continuing from the frozen inputs. The original deadline includes
downtime. An unconfirmed launch blocks further attempts and the slot.

JSON readers disagree about which value of a repeated key counts. Each
prediction, finding and `input_sha256` map must therefore name a key once.
Verification, replay and recovery refuse a repeat, even with an equal value
or a different escape spelling. The `input_sha256` rule covers v1–v11 records.
`tho` has never written a repeated key, so its own records are unaffected.

Copy just the bundle and run `tho verify BUNDLE --json`. This checks the
files, replays the decision from raw captures and compares the finding,
verdict and report without executing the launcher, evaluator or candidate.
For a complete result whose code you trust, `tho replay --trust-local BUNDLE`
also repeats correctness. It stops at the first difference, including a
changed input after the call. It cannot select a replacement experiment.

## Ask for explanations

To delegate the predictions, replace `[investigation.predictions]` with
`[investigation.research]`. Keep the same contract, probe limits, first
case and `minimax-v1`. Write only the public behavior and input format.
For the byte example above the new section could read

```toml
[investigation.research]
requirements = "Return ten times the input byte. Preserve the input."
framing = "One unsigned byte in and one unsigned byte out."
```

Use a supplied candidate and choose a named `worker` in your
[private operator settings](#operator-settings). Choose either
[Codex](#use-one-codex-worker) or [Claude Code](#use-one-claude-code-worker).
The [offline walkthrough](../examples/research-follow-up/README.md) uses
the same campaign and real Go with both executable doubles.

Review which trusted program the submitting PATH resolves. The plan binds
the executable selector by digest, declared CLI version, model, effective
options, controls, disclosure, schema and instruction digests. A research
preview and validation of a research-only project start no children.
Project-wide validation also reads any generation assignments' pinned
baselines with local Git. Neither command checks login. Text and JSON
give separate maximum counts for model calls and private login checks.

```sh
tho validate
tho validate --json
tho plan NAME
tho plan NAME --json
# After approving this plan and provider, use the exact grant in the preview
tho run NAME --approve-plan ID --allow-provider PROVIDER --out BUNDLE --detach --json
```

Replace `PROVIDER` with `codex` or `claude`. Add the same `--environment FILE`
to each command for an explicit selection. Use `--foreground` in place of
`--detach --json` to wait. To switch, change the selected worker, review the
new plan ID, then approve a **new run** with its matching grant and output
directory. One run keeps the same runtime through any challenge and brief.
Planning permissions and generation grants give no research authority.

Codex starts directly. Before each Claude model call the owner runs one
private subscription check with no prompt. After confirmation the owner
checks the run, outstanding request, original approval, executable, login
context, pause, cancellation and time again before starting the model.
The [dispatch rules](providers.md#campaign-dispatch-and-recovery) also apply
to a brief. The CLI version is the operator's declaration. The check does
not establish isolation, a spending limit or the quality of any answer.

Both the client and the owner check the two approvals. This pairing
applies only to research. The candidate generation alias `--allow-codex`
does not apply. One managed slot and the original budget of at most 300
seconds cover all checks, the turn and any downtime. There is no timing,
application retry or fallback. The provider may retry internally. Elapsed
time cannot cap charges. Local code runs with your permissions, without
a sandbox, network isolation or memory limit.

1. Check the tool and the first baseline and candidate. A match passes
   on that input alone. Mutation rejects. Bad or missing evidence leaves
   the question unresolved. All three stop before the worker.
2. On a verified output mismatch with unchanged input, commit that capture
   and the request intent before launching one fresh, ephemeral CLI.
   Codex receives the [response schema](../src/experiment/investigation/research/response.schema.json)
   as the only file in its working directory. Claude Code receives it via
   `--json-schema` in an empty working directory. Its prompt-free login
   check uses a separate directory. The model's stdin carries the
   [public JSON request](../src/experiment/investigation/research/request.rs).
   It includes the question, requirements and framing (each 1–4,096
   UTF-8 bytes), first probe ID, input, expected, actual and post-call
   bytes, unused IDs and inputs, remaining time and probe count, and reply
   instructions. Only share public material in those fields. The owner
   withholds implementation, claim, unused answers, evaluator, diagnostics,
   private settings and run identity. These controls limit what the owner
   sends. They cannot guarantee isolation of a local program.
3. Accept a reasoned abstention or 2–16 uniquely named explanations.
   Each cites the first probe and the zero-based first differing output
   byte (the shorter length for a strict prefix). Require one complete
   output prediction per **unused** probe. Reject repeated keys, extra
   fields, bad citations, duplicate rows and missing or invalid bytes.
   The caps are 128 KiB for stdin, 32 KiB for the final answer, 64 KiB
   per process stream and 1,024 UTF-8 bytes per explanation or reason.
   Oversize output fails. Preview refuses a contract when two explanations
   with predictions as long as the reference outputs would exceed the
   final answer cap. Prose never authorizes an action.
4. Score every admitted row together. The first mismatch inspired these
   explanations and cannot test them. Commit the reply and derived choice
   together before admitting the second baseline. Only a verified new
   observation can rule out predictions. A survivor is consistent on this
   evidence. Neither plausibility nor the underlying cause is established.

A reasoned abstention completes a **replayable rejection** after the first
pair. An invalid proposal or failed turn stops unresolved without another
probe. A failed second check also leaves the run unresolved. In each case
`finding.correctness` keeps the original rejection. If every prediction
fails, the finding reports insufficient explanations.

Use `tho status RUN_ID --json` to inspect `research.request`, the completion
and `finding`. The record places these under `investigation`. Codex retains
v7, v8 and v9 for single, challenge and brief campaigns respectively.
Claude Code uses [v10 for all three](providers.md#investigation-records-and-recovery).
Both runtimes use v11 for [adaptive direction](#let-a-director-change-course).
Status includes `research_runtime`. A settled checked turn records whether
the login check failed, delivery was withheld or the model started. An
authentication error from a started model still counts as a model call.
A CLI cost estimate is separate from the unknown billed cost. Request
and response IDs bind the run, plan, deadline, parent attempt and observation,
worker attempt, handoff time and reply. The plan never absorbs a later
answer. The record retains the admitted final message, elapsed time, status,
available usage and observed model. Missing quantities stay unknown. For
malformed replies it keeps a safe reason, size and digest when available.
The text itself can contain private diagnostics and is discarded, so
verification cannot check that reason again. Such a run stays unresolved.
Private provider streams are discarded.

If the owner cannot prepare the worker's directory, the turn stays unspent
and the run is interrupted until its deadline. Once the request intent is
committed, a worker that cannot start spends the turn. The record says
`launch`, separately from a worker `process` that failed.

After a pause or owner loss, inspect the run with the same build. If a
turn remains unstarted, explicitly renew both grants with
`tho resume --trust-local --allow-provider PROVIDER RUN_ID`. The current default
must still match the approved settings. Otherwise add the original
`--environment FILE`. After a committed choice, `tho resume --trust-local RUN_ID`
uses saved inputs without a provider or any operator settings. An uncertain intent blocks redispatch and
holds the slot. Cancellation and expiry stop further admissions.
`tho verify BUNDLE --json` independently rebuilds the request at its
recorded handoff time, checks the proposal and recomputes the selection
and finding. `tho replay --trust-local BUNDLE` verifies first, refuses
unresolved evidence and repeats only the recorded checks. It stops on
disagreement without calling a worker or changing the test.

## Challenge the survivor

For a supplied candidate, add one field to the research table and review
the new plan. Omitting `policy` keeps the single-turn contract. See
the [cache walkthrough](../examples/cache-challenge/README.md) for a
complete offline run.

```toml
[investigation.research]
policy = "challenge-v1"
requirements = "Return ten times the input byte. Preserve the input."
framing = "One unsigned byte in and one unsigned byte out."
```

The challenge plan binds the policy, disclosure, operator selection, v2 request
instructions, [response schema](../src/experiment/investigation/research/challenge.schema.json)
and limits. Use the same approval commands above with the **new** plan
ID and matching provider grant. A single-turn approval cannot authorize a
challenge. One slot and one original deadline of at most 300 seconds,
including downtime, cover at most three sequential worker attempts and
four distinct probes. That is one Go version check and up to four
baseline/candidate pairs. Timing, application retries and fallback are
disabled. The same local execution, isolation and cost limits apply.

1. **Propose** only after a verified output mismatch with unchanged input.
   Test a disagreement among 2–16 proposals. Continue only if exactly
   one survives and an unused input remains.
2. **Challenge** that survivor with one new rival. The owner projects the
   original predictions onto the remaining inputs. If the incumbent
   survives the test, stop. If it fails and an unused input remains,
   reopen once.
3. **Reopen** with one rival to the surviving challenger, or exactly two
   fresh explanations if both failed. Stop after the selected test,
   including when every prediction fails.

Each turn uses a fresh, read-only process with the challenge schema
supplied [as for one turn](#ask-for-explanations). Stdin contains
`first` and the subsequent verified observations
in `history.observations`, including matches. It supplies the public
rules, unused inputs, stage, remaining limits at handoff, surviving
claim and outstanding predictions. Each eliminated ID carries its
contradicting probe, first differing byte offset and predicted and actual
bytes. A missing byte at the end of a shorter output is `null`.
There is no session transcript, source, private state or unused answer.
The owner reserves space for all six digits of remaining milliseconds
when checking the 128 KiB request limit. Overflow stops the investigation
before a worker intent. No field is truncated.

Echo `history.parent` in the reply's `parent`. Cite each observation in
order in `citations`, even for an abstention. Each citation has `probe`
and `first_difference` as above, with `null` for an exact match. Every new
explanation needs an unused ID and one prediction for every unused
input. Each row must differ from all others, including the frozen row,
on at least one such input. The owner scores only those rows under
`minimax-v1`, breaking ties by lowest probe ID. It commits the admitted
reply and choice together before starting a fresh baseline. Only a
later verified observation tests those predictions.

Inspect `turns` and `finding.decisions` in status JSON or under
`investigation` in a challenge record. They preserve the chain of attempts,
public requests, replies, scores, selected inputs and predictions.
`finding.pending_research` identifies the next worker stage. A reasoned
abstention, insufficient explanations and exhausted inputs are distinct
stops. The original correctness rejection remains visible in
`finding.correctness`. A surviving explanation establishes consistency
only on the checked predictions. The cause stays open.

Correctness, research completion and evidence integrity are reported
separately. Once a verified pair has tested the first selection, a worker
that fails afterwards leaves the research incomplete and the result intact.

| Situation | Result | Replay |
| --- | --- | --- |
| The propose worker fails | unresolved | refused |
| A challenge or reopen worker fails | rejected, research incomplete | available |
| A worker abstains after a verified mismatch | rejected | available |
| An invalid proposal, a failed check, expiry or cancellation | unresolved | refused |

`finding.incomplete` names the stage and the reason, such as `quota`. The
failed attempt keeps its exit status and usage in `turns`. The report adds
`Research     INCOMPLETE` with the stage, reason and verified observation
count. Replay repeats only the verified pairs and never calls a worker.

After owner loss or pause, a committed choice permits
`tho resume --trust-local RUN_ID` to finish that local pair. If another
worker becomes necessary, the run pauses. For an unstarted turn, renew
both grants with `tho resume --trust-local --allow-provider PROVIDER RUN_ID`
and the [matching settings](#operator-settings), by default or with the
original `--environment FILE`. The deadline never resets. An uncertain intent blocks redispatch even
after expiry. Verification reconstructs each turn from earlier evidence
without a worker. Trusted replay uses the recorded pairs in order and
stops on the first disagreement.

## Let a director change course

For the [adaptive cache walkthrough](../examples/cache-challenge/adaptive.md),
change just `policy` in the research table to `"adaptive-v1"`. Keep
the public requirements and framing. This mode needs a supplied candidate,
an eligible research runtime and a new plan approval. It rejects
`brief-v1`, supplied prediction tables, custom actions and extra turn
allowances at preview. Omitting the new policy preserves earlier plans.

Read `tho plan CAMPAIGN` and its JSON `authorization` before consenting.
The plan binds the runtime, disclosure, inputs, selector, v3 instructions
and both response schemas. The initial `--approve-plan ID` grants local
execution on the reviewed inputs. `--allow-provider PROVIDER` must match
the reviewed environment. One slot and a single deadline of at most
300 seconds include pauses and downtime. Cleanup can finish later.
At most four distinct
probes include the incident. The two worker attempts include the initial
proposal. There are two separate director attempts. The same read-only
runtime starts a fresh process for each turn. Its private preflight, if
required, counts separately. An intent spends the role's allowance even
when the process fails or delivery is uncertain. No application retry,
model substitution or billing cap applies.

The owner follows the proposal and first test rules above. After each
later usable check it rebuilds the surviving frozen rows over unused
inputs. Only when another step is feasible can the director propose
one of the offered actions.

| Action | Owner decision |
| --- | --- |
| `test_existing` | With multiple surviving rows that disagree, minimize the largest group and break ties by lowest ID. Commit the predictions and input without a worker. |
| `ask_rival` | With one survivor, a worker attempt and a test left, freeze the incumbent and ask a fresh worker for a single new row or a reasoned abstention. Only a distinct complete row can earn a test. |
| `stop` | Record a cited reason even when more work was available. Dispatch nothing else. |

Director stdin carries the public question, rules, checked prefix,
contradictions, unused input bytes, remaining time and allowances,
`history.menu.survivors` and `history.menu.available_actions`. It
omits worker prose, transcripts, private identifiers, code and future
answers. A rival worker gets the incumbent claim and projected row.
The director's rationale stays out of the next request. The
[director reply](../src/experiment/investigation/research/director.schema.json)
must echo `history.parent` and cite every checked observation using the
same first-difference rule as the [worker](../src/experiment/investigation/research/challenge.schema.json).
A single-line reason takes 1–256 visible UTF-8 bytes. The owner treats
it as quoted data. It cannot specify a probe or grant permission.
Requests are limited to 96 KiB, worker replies to 32 KiB and director
replies to 4 KiB. Before offering `ask_rival`, the owner checks that
both requests fit, including the worker's copy of the incumbent claim.
An oversized handoff records `request_limit` before a new intent.

A v11 record preserves the public request, private linkage digests,
role and attempt number in `investigation.turns`. Match accepted
`completion.response_id` values with `finding.decisions`. Only entries
with a selection authorize a local pair. A director asking for a rival
and the subsequent worker share a candidate observation. The worker
also links to that director's response. A new claim receives credit
only for a later verified check. A later match can refute it while
the original rejection stands. `finding.stop_reason` distinguishes
an intentional stop from exhausted limits, failed turns, abstention
and lack of another usable test.

The same [recovery rules](#challenge-the-survivor) apply to both roles.
Resume an already selected local pair with `--trust-local`. Renew both
permissions for an unstarted director or rival. A failed provider after
a tested selection leaves research incomplete and the rejection replayable.
An invalid reply, expiry or cancellation leaves the run unresolved
with the supported candidate rejection visible separately. An unsettled
intent holds the slot. `verify` checks the entire order, role charges,
citations and minimax choices from the saved bytes. Only explicit
`replay --trust-local` reruns local checks. Neither path launches a provider.

## Explain the finding

For one optional answer to the original question, add `synthesis` to
the existing challenge campaign. Keep its public requirements and framing.
Try the [offline comparison](../examples/cache-challenge/README.md#compare-the-answers)
with the executable double first.

```toml
[investigation.research]
policy = "challenge-v1"
synthesis = "brief-v1"
requirements = "Return ten times the input byte. Preserve the input."
framing = "One unsigned byte in and one unsigned byte out."
```

A brief requires `challenge-v1`. Adding it requires a **new plan approval**
and the matching `--allow-provider PROVIDER` grant. Inspect `tho plan CAMPAIGN`
and its `--json` view. The plan ID covers the runtime, public disclosure,
eligibility, limits, instructions and schema digests. The same slot and
deadline cover up to three research attempts, four probes including the
incident and one fresh, read-only synthesis attempt. Research gets
the full budget. Synthesis gets at most 60 seconds of what remains,
including downtime. It can consume quota. The application supplies no
retry, alternate model, tools or further probe. Provider retries and billed
cost remain unknown.

The owner finishes the assessment and commits a checkpoint first. A
completed challenge must have tested at least one frozen prediction on
unchanged input. There may be one, several or zero survivors. A first
match, mutation, research abstention, incomplete research, unresolved
result or missing usable test skips the worker. Status and the saved record
give the reason.

### What a citation means

The approved runtime receives the [brief schema](../src/experiment/investigation/synthesis/response.schema.json)
as a file for Codex or via `--json-schema` for Claude Code.
The request carries the public question and rules,
checked observations in order, attributed claims and their **tested**
predictions, survivors, the stop reason, remaining uncertainty and the
response contract. Embedded text is data. There is no source, unchecked
outcome, private state, transcript, credential, path or raw diagnostic in
the handoff. Keep sensitive information out of public inputs.

| Citation in the planted run | What verification can check |
| --- | --- |
| `observed(incident)` | The recorded input and the two verified outputs. |
| `contradicted(fifo,r4)` | The candidate matched the reference and differed from FIFO's frozen prediction. |
| `matched(oldest,r6)` | The candidate matched the prediction even though it differed from the reference. |
| `matched(oldest,r5)` | Invalid. The worker introduced this explanation after observing r5. |

The v1 reply echoes the request's `parent`, a SHA-256 of the compact
request with that field empty. An answer must cite the incident, each
overturned incumbent and a prediction tested at the last check. It can
suggest one cited check and say which uncertainty it addresses. A worker
can instead abstain with a reason. Answers and reasons are limited to
240 UTF-8 bytes, checks to 96, uncertainty to 80 and each citation list to
eight distinct IDs. The request must fit 64 KiB before dispatch. The
reply limit is 4 KiB and the existing 64 KiB per-stream limit still applies.

**Valid references do not establish a cause.** Even a misleading sentence
can cite a real test. Treat all quoted text as interpretation and each
suggestion as a proposal for human review. Nothing in the reply can select
another input, change the verdict or authorize an action.

### Return after a disconnect

Use `tho status RUN_ID --json` to see the completed finding and
`synthesis` checkpoint. The state `synthesizing` means the experiments
have finished. The original clock continues while the client is away.

| Last committed state | What happens next |
| --- | --- |
| Ready, no intent | A restarted owner has no grant. Use `tho resume --trust-local RUN_ID` for local publication alone. To spend the unstarted attempt, add `--allow-provider PROVIDER` with the matching operator settings. |
| Intent without confirmed completion | The finding remains visible. An uncertain launch blocks the slot and redispatch, even after expiry. Preserve the journal and scratch for reconciliation. |
| Settled or publication interrupted | The owner reuses the saved outcome and reconciles the destination without launching another child. |

An abstention, malformed or incorrectly cited answer, different observed
model, process or quota failure, cancellation or expiry during synthesis
leaves the completed finding and replay eligibility intact. The summary
shows the deterministic report and a short reason. Earlier cancellations
and expiries still stop the investigation.

The record binds the checkpoint to the run, plan, local captures,
research turns and final finding. It stores the request digest, admitted
reply, requested and observed model, elapsed time, disposition and known
usage. Invalid messages leave a reason, byte count and digest. Verification
rebuilds the request from the checked history without a clock or private
state. A damaged accepted reply fails verification before any finding is
printed or replay starts. Reading the bundle never calls a provider.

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

For a CLI worker, set `requirements` under `[assignment]` to describe
the public Go signature, behavior and constraints. Use 1–4,096 UTF-8
bytes of nonblank, reviewable text. Tabs and newlines are allowed.
The text appears in the preview, frozen plan, prompt and report. Keep
scoring cases and private data out. The CLI still asks for one JSON
claim and one complete Go file.

Omitting the field preserves the original dedup prompt and plan encoding.
The scripted writers only know the two dedup responses and reject custom
requirements. See the [Ferret assignment](../examples/ferret/propose.toml)
and [exact CLI input](../examples/ferret/public/prompt.txt).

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
| Worker admitted | The owner records its service instance, a new attempt ID and start time before spawning the child. A scripted worker has at most two attempts. A live worker has one. `status --json` shows `worker.attempts`, `outstanding` and `cleanup`. |
| Candidate accepted | After the writer group settles, the owner checks the current attempt, zero exit, one matching completion, claim, digest and file set. One SQLite transaction saves and verifies the candidate, submission and provenance. The claim supplies no measurement or verdict. |
| Evaluation | The same five-step assessor reads the frozen candidate in fresh build directories. A v3 scripted record includes worker output, status and elapsed time alongside the plan and independent evaluator observations. Live records (v4 and v5) bind local execution to a separate grant. Replay checks their linkage before repeating correctness. |

The pinned revision must name a local commit with a regular baseline blob
at the checkout root. Git reads that blob directly. The index, working
files and untracked files are left alone. The scripted writer sees a private working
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
`tho resume --trust-local RUN_ID` for the remaining scripted steps. Cancellation
and expiry close admission. A settled worker failure without a candidate
leaves an unresolved private journal and no comparison bundle. Inspect
the cause and action in status. Quota, authentication and refusal responses
require operator review. Unknown provider usage is `null`.

Only a clean retryable first failure from the scripted worker allows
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

## Switch between Claude Code and Codex

Use the same [disposable Git fixture](../scripts/init-worker.sh) in a
fresh shell. Only the operator file changes. Neither preview starts the
service, checks a login or runs a provider. Build `tho` first, then run
these commands from the repository root.

```sh
tho="$PWD/target/release/tho"
lab=$(TMPDIR=/tmp ./scripts/init-worker.sh) || exit 1
export THO_HOME="$lab/state"
results="$lab/results"
cd "$lab/research" || exit 1
cat > ../claude.toml <<'TOML'
version = 1
worker = "sonnet"

[providers.claude]
executable = "claude"
cli_version = "2.1.353"

[agents.sonnet]
provider = "claude"
model = "claude-sonnet-4-6"
TOML
cat > ../codex.toml <<'TOML'
version = 1
worker = "sol"

[providers.codex]
executable = "codex"
cli_version = "0.179.0"
sandbox = "read-only"

[agents.sol]
provider = "codex"
model = "gpt-6.2-sol"
TOML
for provider in claude codex; do
    "$tho" validate --environment "../$provider.toml" || exit 1
    "$tho" plan propose --environment "../$provider.toml" --json || exit 1
done
```

These separate files demonstrate two choices for `worker`. One private
file can also define [both providers and multiple profiles](../README.md#set-your-operator-defaults-once).
The `planner` and `methodology_reviewer` roles apply only to question drafts.
Campaigns still use the selected worker and require their own provider grant.
Scripted controls keep the reserved worker names `scripted-ordered` and
`scripted-sorted`.

Compare the identical input hashes, question, revision, evaluator and
output name. The provider and effective settings change the plan ID.
Check the requested model, declared version, one attempt, time budget
and `authorization`. A campaign cannot choose a provider, supply a host
command or grant either permission. The operator names one executable
on a trusted absolute PATH or supplies its absolute path. The plan binds
the selector string by SHA-256. Verify the installed binary separately.

The fixture allows **240 seconds total**. To allow 300 seconds, change
`budget_seconds` in the disposable `propose.toml` and repeat the preview
before submission. The absolute deadline starts at acceptance and covers
generation, review, downtime and evaluation. A later edit cannot extend it.

**Authorize one provider only.** Budget one local session, one turn, one
Go file and no extra charges. Check the selected runtime below. The
invocations are shown for review. Running one directly would spend an
additional turn. Keep the same `tho` build, PATH and tools through resume.

### Use one Claude Code worker

**Live qualification is pending.** The [offline checks](#verify-the-adapter-offline)
use executable doubles. A read-only check with Claude Code 2.1.353 on
macOS found no confirmed subscription. No live turn or evaluation followed.

Use the unmodified local CLI and your own approved Claude subscription.
Check the [authentication guidance](https://code.claude.com/docs/en/legal-and-compliance#authentication-and-credential-use)
and [login precedence](https://code.claude.com/docs/en/authentication).
From the disposable project's research directory, use the same operator
file and trusted PATH you will use for generation. Check the selected
executable's version separately. For the example above, run

```sh
claude --version
claude --help
"$tho" preflight claude --environment ../claude.toml || exit 1
```

Preflight starts only the selected CLI's `auth status --json` with
`--restricted`, `--safe-mode`, `--strict-mcp-config` and the same
`--settings` as the print command below. It sends no prompt. It needs
no project, daemon or generation grant. The standalone check waits at
most ten seconds or the operator ceiling, whichever is shorter.

A pass requires exit 0, a single complete JSON object, `loggedIn: true`,
`authMethod: "claude.ai"`, `apiProvider: "firstParty"` and a recognized
`subscriptionType` (`pro`, `max`, `ultra`, `team` or `enterprise`).
A saved login alone is insufficient. API keys, helpers, token overrides,
gateways, contradictory reports, an expired or malformed end date,
diagnostics on stderr and incomplete process cleanup all stop generation.
The check prints a fixed result. Native streams and account details
stay private.

**Stop** on a failed check, uncertain billing or unverified controls.
Verify access to the model, remaining included allowance, disabled extra
usage and managed settings separately. Never substitute a key or another
model. `--bare` skips the subscription login. A saved Console key can
remain active with `forceLoginMethod` set to `claudeai`.

Even after a successful manual check, generation requires separate
approval. The owner repeats the check under the original deadline
immediately before `-p`, using the same executable, PATH, account and
controls. Each process gets its own empty directory and `TMPDIR`. Any file
that the check leaves behind stops generation. Both processes belong to
one recorded worker attempt.
The owner sends the assignment only after the status process and its
children have settled. A failed check or pause before dispatch consumes
that attempt without starting a turn. No result is cached for a later
run. A login or policy change between the two processes is still possible.

The adapter expects a declared 2.1.x version from 2.1.353 onward, when
[JSON output can include earlier answers](https://code.claude.com/docs/en/headless).
Select an explicit numeric [model ID](https://code.claude.com/docs/en/model-config)
such as `claude-sonnet-4-6`. Moving aliases such as `sonnet` and `latest`
fail validation. Availability is unchecked. Verify the flags against
the installed [CLI reference](https://code.claude.com/docs/en/cli-reference).

```text
claude -p --restricted --safe-mode --tools "" --strict-mcp-config
  --disallowedTools "mcp__*"
  --settings '{"disableAllHooks":true,"forceLoginMethod":"claudeai","fallbackModel":[]}'
  --disable-slash-commands --no-chrome --permission-mode dontAsk
  --permission-prompts none --no-session-persistence --system-prompt-snapshot off
  --prompt-suggestions false --max-turns 1
  --system-prompt "Return the requested structured proposal using only the supplied assignment. Do not access files or run commands."
  --model claude-sonnet-4-6 --output-format json
  --json-schema '{"type":"object","properties":{"claim":{"type":"string"},"source":{"type":"string"}},"required":["claim","source"],"additionalProperties":false}'
```

A profile with an [effort](questions.md#choose-a-model-option) adds one pair,
such as `--effort high`, after the model. The login check stays the same.
The preview, status and report call it a requested effort, because managed
settings or an account policy can change what the CLI applies.

[The adapter](../src/experiment/worker/claude.rs) clears the environment.
It supplies the caller's PATH, HOME and optional absolute
`CLAUDE_CONFIG_DIR`, a private TMPDIR and fixed
[Claude controls](https://code.claude.com/docs/en/env-vars). On macOS
it looks up the account for the effective user ID and sets `USER` to
that verified name for both processes. Omitting it can hide the
[Keychain login](https://code.claude.com/docs/en/authentication#credential-management).
An account lookup failure blocks the check. No caller or daemon `USER`
override is trusted. Other platforms keep the previous allowlist.

The adapter sets `CLAUDE_CODE_MAX_RETRIES=0`, `MAX_STRUCTURED_OUTPUT_RETRIES=1` (the initial
attempt counts) and `CLAUDE_AGENT_SDK_DISABLE_BUILTIN_AGENTS=1`. It sets
each of these `CLAUDE_CODE_DISABLE_` suffixes to `1`.

```text
AGENT_VIEW              BACKGROUND_TASKS     BUNDLED_SKILLS
CLAUDE_MDS              FILE_MENTIONS        GIT_INSTRUCTIONS
LEGACY_MODEL_REMAP      MODEL_ACCESS_FALLBACK
NONESSENTIAL_TRAFFIC    NONSTREAMING_FALLBACK
REFUSAL_FALLBACK        REPLAYED_THINKING_PROBE
```

The working directory starts empty. The flags exclude ordinary local
settings, installed customizations, built-in task tools and configured MCP
servers. MCP tools are explicitly denied. The CLI can use its internal
[structured output mechanism](https://code.claude.com/docs/en/agent-sdk/structured-outputs).
[Managed hooks](https://code.claude.com/docs/en/hooks) and policy can still
apply. These controls cannot attest to provider internals, enforce a
spending cap or isolate a hostile process. If the controls and approved
login cannot coexist, keep qualification pending.

### Use one Codex worker

Only read-only Codex sessions are supported. Check the installed CLI
against the [noninteractive guide](https://developers.openai.com/codex/noninteractive/)
and confirm access to the [requested model](https://developers.openai.com/codex/models/).
The operator records the version because the JSONL stream omits it.
Use the same login directory and PATH at submission. Check the
[login method](https://developers.openai.com/codex/auth/) privately.
**Stop unless it is the approved ChatGPT account.** Forcing that method
can sign out a mismatched account.

```sh
codex --version
codex exec --help
codex login status
```

Obtain explicit authorization for this host, account, model and invocation
before submitting. The adapter launches the following command directly.
This is a reference for review. Running it separately would spend another turn.

```text
codex exec --sandbox read-only --ephemeral --skip-git-repo-check
  --ignore-user-config --ignore-rules --no-subagents
  --disable multi_agent_v2 --disable shell_tool --disable unified_exec
  --disable shell_snapshot --disable view_image --disable image_generation
  --disable browser_use_external --disable hooks --disable plugins
  --disable apps --disable memories --disable unbounded_connection_retries
  -c 'approval_policy="never"' -c 'web_search="disabled"'
  -c 'forced_login_method="chatgpt"' -c project_doc_max_bytes=0
  --model gpt-6.2-sol --json --output-schema response.schema.json -
```

Codex owns inference and login. It receives PATH, the submitting user's
`CODEX_HOME` (default `$HOME/.codex`) and temporary HOME and TMPDIR.
The adapter forwards no API key variables. It supplies only the schema in
the working directory and sends the question, public Go requirements and
pinned baseline on stdin. The prompt excludes both answers, evaluator,
contract, private settings and journal. These restrictions reduce exposure.
They cannot guarantee blind evaluation or isolate a hostile local process.

Budget one host, one CLI session, one generation, one file and no additional
paid usage. There is no application retry, model fallback or live CI.
The [built-in provider](https://github.com/openai/codex/blob/rust-v0.179.0/codex-rs/model-provider-info/src/lib.rs#L820-L851)
can still retry transport requests internally. If a guarantee of zero
transport retries or a hard spending cap is required, do not submit.

### Generate, interrupt and review

For qualification, install the [Go logging wrapper](../src/experiment/tests/interruptions/daemon.rs)
before submission and keep its bytes and PATH unchanged through resume.
This optional step records each call independently of the journal.

```sh
mkdir "$lab/bin" || exit 1
cat > "$lab/bin/go" <<'SH'
#!/bin/sh
set -eu
step=version
if [ "$1" = run ]; then
    step=candidate
    while read -r line; do
        if [ "$line" = next: ]; then step=baseline; fi
    done < implementation.go
    if [ "$5" = time ]; then step=$step-time; fi
fi
echo "$step" >> "${0%/*}/calls"
PATH=${PATH#*:}
export PATH
exec go "$@"
SH
chmod 700 "$lab/bin/go"
export PATH="$lab/bin:$PATH"
```

**Only after approval for the selected account, model and invocation**,
run one of the following commands in `$lab/research`. Pick one provider
per investigation. Each example uses the same project and evaluator.

For Claude Code, after its preflight and separate approval, use

```sh
out="$results/claude"
id=$("$tho" run propose --environment ../claude.toml --allow-provider claude --out "$out" --detach) || exit 1
```

For Codex, with its own approval, use

```sh
out="$results/codex"
id=$("$tho" run propose --environment ../codex.toml --allow-provider codex --out "$out" --detach) || exit 1
```

`--allow-codex` remains a Codex-only alias. The two generation flags
conflict. Neither authorizes local execution. Record `$id`, `$lab`, `$out`,
`$tho`, `$THO_HOME` and the original PATH for another terminal. If a reply
is lost, inspect `"$tho" list --json` before doing anything else. A repeat
of the same submission at the same destination returns the original receipt.

```sh
"$tho" attach "$id"
"$tho" status "$id" --json
```

**Stop at the review checkpoint.** Require `state: "paused"`,
`cleanup: "confirmed"`, one completed worker attempt, a candidate digest,
no approval and zero evaluator steps. The log at `$lab/bin/calls` should
still be absent. The owner saved the attempt, claim, source, digest and
pause in one transaction. Interrupt only the disposable daemon. The
controlled stop below permits offline inspection. The
[conformance test](#verify-the-adapter-offline) also kills the owner at
this point and removes the writer workspace and original files.

```sh
"$tho" daemon stop
cd "$lab" || exit 1
"$tho" status "$id" --json
"$tho" candidate "$id" > review.go || exit 1
shasum -a 256 review.go
```

Verify the run, plan, attempt, digest and deadline. Read the exact file
as untrusted text. Compare its hash to `worker.candidate_sha256`. Review
the frozen inputs and evaluator. An identical hash in a different run
needs its own approval. Cancellation or expiry closes admission.

**Only after separate execution approval for this run and these bytes**,
set `reviewed_sha256` to the approved hash. Go runs with your local
privileges, without a sandbox, network isolation or memory limit. The
owner rechecks the digest and execution context before admission.

```sh
"$tho" resume --trust-local --candidate-sha256 "${reviewed_sha256:?review the source first}" "$id" || exit 1
"$tho" attach "$id"
"$tho" status "$id" --json
cat "$out/report.txt"
if [ -f "$lab/bin/calls" ]; then cat "$lab/bin/calls"; fi
```

Expect five invocations for a pass or three for a correctness rejection.
Record any earlier stop, including expiry during review. Never launch
another generation to improve a result. After publication and confirmed
cleanup, copy the release binary and bundle. With permission to repeat the
correctness checks, replay the copy on a machine with Go and `mv`.
Neither provider, Git, a login nor the original service is required.

```sh
"$tho" daemon stop
copy=$(mktemp -d) || exit 1
cp "$tho" "$copy/tho" && cp -R "$out" "$copy/live" || exit 1
cd "$copy" || exit 1
unset THO_HOME
./tho replay --trust-local live
```

If admission was interrupted **before any worker intent**, inspect the
original receipt and `next_action`. Only a new generation approval for
the original selection allows continuation. From `$lab/research`, choose
the matching command.

```sh
# Claude Code only
"$tho" resume --allow-provider claude --environment ../claude.toml "$id"
```

```sh
# Codex only
"$tho" resume --allow-provider codex --environment ../codex.toml "$id"
```

Once an intent exists, neither CLI can be retried. Unknown cleanup holds
the slot. A settled generation failure leaves an unresolved private
journal with no accepted candidate. Review quota, login and refusal
failures separately.

### What the adapter records

Both providers receive the same question, public Go requirements and
pinned UTF-8 baseline over private stdin. The shared schema requires just
`claim` and `source`. The prompt excludes prepared answers, evaluator,
contract, host settings and journal. Treat the question and baseline as
data you explicitly agree to send.

- **Codex v4.** Require one thread, one turn, one final answer and a
  successful end in newline-delimited JSON. Cached input is part of the
  input total. Missing or all-zero usage and cost remain unknown.
- **Claude Code v5.** Require one JSON result with a success subtype,
  `is_error: false` and one complete `structured_output`. Reject reported
  errors, additional answers, conflicting text, truncation and unexpected
  tool use. A repeated JSON answer must match both fields. Count
  [uncached input, cache reads and cache writes](https://platform.claude.com/docs/en/build-with-claude/prompt-caching)
  once. For example, 50 + 1,000 + 100 gives 1,150 total input tokens.
  Missing components leave the total unknown. The requested model's
  per-model and the top-level
  [usage reports](https://code.claude.com/docs/en/agent-sdk/cost-tracking)
  must agree on shared counts. Other models may report beside it.
  `total_cost_usd` is a CLI estimate that covers them. Billed charges
  remain unknown. Usage and cost are kept when the answer is rejected.

A requested model is distinct from an observed one. Missing observations
stay unknown. A reported switch or conflicting observations invalidate
the answer. Both protocols require exit zero, confirmed cleanup and
bounded streams (64 KiB each). The owner writes and hashes `candidate.go`,
creates the canonical event (4 KiB maximum) and verifies the attempt and
workspace. Escaping and protocol overhead limit the usable source size.
Control characters other than tab and newline, bidirectional overrides
and invisible formatting can conceal source and fail review admission.

Records preserve declared settings, observations, attempt ID, owner,
elapsed time, termination, candidate digest and any execution approval.
Raw provider streams are discarded. Review the claim, source and
independent outputs for private content before sharing. The
[provider guide](providers.md) lists the registration points and
compatibility rules.

### Verify the adapter offline

One [conformance suite](../src/experiment/tests/interruptions/daemon/generated/live.rs)
exercises both production adapters with executable doubles. It checks the
argv, private environment, schema and prompt, then emits native JSONL or
JSON. Ordinary tests use isolated Git and evaluator fixtures. The ignored
test uses real Git and Go with a separate invocation log. Neither uses a
provider login or performs inference.

```sh
cargo test --locked --lib generated::live -- --nocapture
cargo build --locked --release
cargo test --locked --release --lib claude_and_codex_double_go -- --ignored --nocapture
```

On macOS arm64 with Go 1.27.4, Codex and Claude produced distinct
assignment IDs and matching candidate digests. Both doubles claimed each
answer preserved first occurrences. Counts below are **per provider**.
All four runs made zero evaluator calls before their own approval.

| Control | Generations | Evaluator calls before replay | Timings | Publications | Copied replay |
| --- | ---: | ---: | ---: | ---: | --- |
| Ordered | 1 | 5 | 2 | 1 | Agreed on six cases in three calls |
| Sorted | 1 | 3 | 0 | 1 | Agreed on rejection in three calls |

The real Git fixture with executable selector `fixture-cli` produced plan
IDs beginning `db9cdca90bc2` (Codex) and `a82adcfe44a2` (Claude with
`restricted-print-v2`). Both
ordered candidates hashed to `5786b908e2a9…` and both sorted candidates
to `4da441fc19e3…`. Use the full digest from your own run for approval.

Each ordered run survived owner death and writer removal. Sorted returned
`[1,2,3]` for `[3,1,3,2]` where `[3,1,2]` was required. All four replays ran
after removal of the original project and service state. Damage to the
copy caused zero launches. Malformed output, process failure, dangling
pipes, hidden characters, quota, missing authentication and refusal
admitted no candidate and ran no checks. Cancellation, expiry and late
delivery added no work.

Claude ran one private status check per managed attempt before the
generation counts above. Fifteen negative cases exercised both the
standalone check and the managed path. None sent a prompt, started a
generation or invoked Go. Killing the owner between check and generation
kept the run blocked. Cancellation and expiry during or after the check
also prevented generation.

### Live qualification

The following is the historical ST.1g Codex qualification. ST.1h used
executable doubles for both CLIs.

**The third managed run passed.** On 2026-12-21, release `5f1823f3d338`
on macOS arm64 used the pinned baseline and a 300-second campaign.
The worker claimed a membership set and a left-to-right scan would
preserve first occurrences. It received the public requirements and
baseline. Neither fixture answer was supplied.

| Observation | Recorded value |
| --- | --- |
| Run | `run-a0f7aa7956848aeee0d48eac25c15897` |
| Assignment | `f28fcff64d14c1bf94dd7b959a63c54b317e1b035cd4619d118e649fabffc05b` |
| Attempt | `6e87edfab9381b2d361b575787c61991` |
| Generation | One read-only Codex CLI 0.179.0 turn, ChatGPT login, requested `gpt-6.2-sol`, exit 0 after 5,702 ms |
| Reported usage | 8,799 input and 160 output tokens. Served model, internal retries and cost unknown. |
| Accepted and approved SHA-256 | `0bdadb71203fb4bd7fc0e7fe91696546421392efb185f4a287d27abbd104f05d` |
| Published v4 record SHA-256 | `bd2244b18236047cd5218f8a128abe7023a692bce3525d117f58e955f4892229` |

The client detached. At the durable pause, the owner was killed with
zero Go calls. After writer and project cleanup, offline inspection
recovered the same run, assignment, attempt, source and deadline.
The 319 bytes matched the first proposal exactly. The claim differed
and the operator explicitly approved the digest again for this run.
The Go logging wrapper stayed unchanged through publication.

Go 1.27.4 ran five times. Both implementations passed all six cases
and left every input unchanged. For `[3,1,3,2]`, the candidate returned
`[3,1,2]`. A single timing pair cannot establish a speedup.
The service published once. All 19 copied files matched before removal
of the original lab and private state. With Codex absent from PATH,
one replay repeated the version and both correctness checks in three
calls and agreed. No further generation occurred. Review, evaluation,
cleanup and replay finished 241.198 seconds after submission, with
58.802 seconds left before the original 13:45:28.561 UTC deadline.

#### Earlier investigations

**The original live run ended unresolved.** On 2026-12-21, release
`5f1823f3d338` on macOS arm64 delegated the pinned question to Codex
CLI 0.179.0. The operator requested `gpt-6.2-sol` with a ChatGPT login
and the read-only invocation above. The worker proposed scanning the
input in order and using a set to decide when to append.

| Observation | Recorded value |
| --- | --- |
| CLI launches | 1, exit 0 after 10,747 ms |
| Token usage | 8,797 input and 158 output |
| Served model, internal retries and monetary cost | Unknown |
| Accepted source | 319 bytes, SHA-256 `0bdadb71203fb4bd7fc0e7fe91696546421392efb185f4a287d27abbd104f05d` |
| Evaluator launches and timings | 0 and 0 |

After detached submission, the owner was killed at the durable review
pause. Offline inspection recovered the same run, assignment, attempt,
digest and deadline after writer cleanup. Two source extractions matched
byte for byte. The 240-second deadline expired before approval arrived.
Reconciliation published one unresolved bundle. The zero-duration
`version` timeout marks closure before launch. A later trusted resume with
the approved digest left the record unchanged. There is no correctness
verdict to replay from this run.

**Separate check of the first source.** Under a new 120-second approval,
the supplied-candidate path used the same six frozen inputs. All six cases
passed in five Go calls. The copied replay agreed in three more calls.
The check and replay took 6.961 seconds together. This v2 result belongs
to a separate plan. The original v4 record stayed unchanged.

**A changed Go wrapper blocked the next run.** A separately authorized
300-second run used the same release, account type, CLI and requested
model. One generation took 6,337 ms and reported 8,797 input and 160
output tokens. The owner was killed at acceptance. Offline inspection
recovered the same attempt and 319 bytes with SHA-256
`3fcb985db9710f400ca1d87999b8359b776fb7800e3e4f00bc88909ddc75b17d`.

The operator approved that digest in time. The qualification script
replaced its blocking Go wrapper with a logging wrapper after approval.
Recovery refused the changed execution context before recording the grant.
The run expired with zero Go calls and one unresolved publication.
There was no correctness verdict to replay. Repeating both **offline**
controls with a fixed logging wrapper reproduced the table above.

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
also selects the campaign. A default in your private home does not. Provider
grants are refused for a file. If the nearest `tho.toml` cannot be read, `tho`
cannot rule out a campaign. Use `./name` for the file. Use an
ST.1e-capable build for supplied named records and journals, ST.1f or later
for scripted workers, ST.1g or later for Codex, ST.1h or later for
Claude Code, ST.2c or later for fixed predictions, ST.2d or later for
single-turn proposals and ST.2e or later for challenges. The existing
[terminal and script rules](../README.md#terminals-and-scripts) apply to
both submission formats.
