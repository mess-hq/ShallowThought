# Questions, drafts and plan review

Use a TOML file on Linux or macOS, or the [desktop](../desktop/README.md)
for a standalone question. The CLI never reads answers from stdin, opens
a window or watches automatically. `status` and `history` grant nothing.

## Submit a question file

Try an offline project from the repository root with Python 3.11+ and a
[release build](../README.md#build-and-run-from-source). This setup copies
the [attachment example](../examples/question-attachments/) and installs
the existing provider doubles in a temporary directory. Only those doubles
are on the command's search path. Keep the private home and login directory
outside the project.

```sh
demo=$(cd -P "$(mktemp -d)" && pwd)
binary="$PWD/target/release/tho"
python3 -B - "$demo" "$binary" <<'PY'
from contextlib import closing
from pathlib import Path
import shutil, sys
sys.path.insert(0, "examples/planning")
from fixture import HERE, Lab

demo = Path(sys.argv[1])
with closing(Lab(sys.argv[2])) as lab:
    lab.profiles("codex-sol", "codex-astra")
    for folder in (lab.home, lab.login, lab.bin):
        shutil.copytree(folder, demo / folder.name)
project = shutil.copytree(HERE.parent / "question-attachments", demo / "project")
(project / "question.toml").rename(project / "polling.toml")
PY
offline_tho() {
    env -i HOME="$demo" THO_HOME="$demo/state" CODEX_HOME="$demo/double" \
        PATH="$demo/bin" "$binary" "$@"
}
(cd "$demo/project" && offline_tho plan ./polling.toml --json)
```

This is a local disclosure. Keep its contents private and read the exact
eligible text. Each preview saves a new draft and issues a distinct
`request_id` before any launch. Copy the full `proposal-…` ID into
`REQUEST_ID` and the manifest digest into `MANIFEST_SHA256`. The example
allows one selection, one proposal and one conditional review. An ordinary
configured provider can charge for each call. Never pipe preview output
into approval.

**Only after explicit permission for these planning calls**, submit in a
new process. Use the same home, version, provider settings and search path.
The file can be named by an absolute or relative path.

```sh
offline_tho run "$demo/project/polling.toml" --request "$REQUEST_ID" --grant-planning --detach --json
```

Acceptance commits the proposal ID, frozen inputs and one grant before the
caller returns. The owner can finish after that client exits. Read from
another process, including after a lost reply or an owner restart.

```sh
offline_tho status "$REQUEST_ID" --json
offline_tho history "$REQUEST_ID" request
offline_tho history "$REQUEST_ID" attachments --sha256 "$MANIFEST_SHA256"
```

Once settled, the polling example reports `unsupported`. Its proposal has no
reviewed execution contract. Stop the disposable owner with
`offline_tho daemon stop` after settlement. The exercise leaves the
temporary directory for inspection. For an automated rehearsal including a
separate eligible Sweep design, use the [offline test](../examples/planning/test_questions.py)
from the repository root.

```sh
python3 -B examples/planning/test_questions.py target/release/tho
```

### File and grant rules

With a configured private home use `tho` in place of `offline_tho`. An
explicit `.toml` suffix, ignoring ASCII case, selects a question for both
`plan` and `run`. A malformed document fails there. Use the registered
campaign name for a campaign. JSON and extensionless submissions retain
their existing rules. If a bare name can mean a campaign or a file, specify
`--project` for the campaign or prefix the file with `./`. Campaign and
JSON runs require `--out` and wait by default. Question submissions require
the reviewed ID, `--grant-planning` and `--detach`. Omit `--out`, project
and environment overrides, campaign grants and `--foreground`.

Every submitting process rereads the [question](#file-format), all named
files and the assigned profiles. The owner rechecks the revision, exact
grant and settings and consumes the preview in the admission transaction.
Changing even a private check, a description, a role, the executable or
the deadline invalidates that disclosure. Preview and review again after
a **confirmed refusal**. After admission, the retained bytes suffice even
if the files disappear.

### JSON and recovery

Question `plan`, `run`, `status`, `experiment` and pinned `history … evidence`
use **research JSON v1** with `--json`. A successful command writes one
object to stdout and exits 0, including a status on hold or a verified
rejection. A runtime failure (1) or usage error (2) leaves stdout empty
and writes one `error` object to stderr. Explicit help still uses stdout.
Campaigns and `tho verify BUNDLE --json` keep their existing formats.

Read the integer `schema_version` (1), `kind` (`preview`, `receipt`, `status`,
`result` or `error`), `phase`, `reason_code` and `action` first. Use the codes
and identifiers for decisions. Treat `reason`, `next` and `message` as display
text. Never execute a returned string. Ignore additional fields. On a
missing or unknown version, unfamiliar action, actor, target or decision,
stop and keep the original receipt. An unversioned CLI.2 receipt still
supplies a locator for a **new status read**. It grants no action.

The [five redacted examples](../examples/planning/question_examples.json)
show excerpts from the [tested workflow](../examples/planning/test_questions.py).
It checks every shown field against output after substituting the request ID
and evidence pin. The [example caller](../examples/planning/question_caller.py)
uses only process status and JSON. It has no command for writing, granting,
accounting or retrying.

#### Preview and receipt

`tho plan FILE.toml --json` returns a private disclosure. For
`state = "preview"` the planning fields are as follows.

| Fields | Meaning |
| --- | --- |
| `request_id`, `draft_id`, `revision` | One prospective proposal and the private draft revision. No field authorizes a call. |
| `terms_sha256` | Comparable across equivalent previews. Binds the document bytes, full manifest and contents, recipients, launch identities, settings, limits and provider contracts. Excludes random draft and request IDs. |
| `brief` | Exact provider-facing v1 TOML text. |
| `manifest_sha256`, `attachments` | Digest and sorted entries. Each has `file` with `path`, `purpose`, `description`, plus `bytes`, `sha256` and `recipients`. No files gives null and an empty array. |
| `eligible`, `selection` | Every eligible `source` with `id`, `path`, `first`, `last` and its full `text`. The selector request contains `version`, `role`, `instructions`, `brief` and `inventory`, or is null when skipped. Actual selection happens only after admission. |
| `planner`, `methodology_reviewer` | Each has `profile`, `assignment`, `cli_version`, `cost_rating` and an optional warning in `warning`. Credentials and billing are unchecked. |
| `max_calls`, `planning_seconds`, `ceiling_seconds` | Call bound, total planning deadline in seconds from admission and operator ceiling. |
| `reason`, `next` | Disclosure scope and the separate decision required. |

An entry's `recipients` is `retained_only`, `local_evaluation_only` or a
`planning` object with `selector`, `planner_if_selected` and
`reviewer_if_selected_and_proposed` profile names. The local attachment
view rechecks the retained bytes and returns only `request_id`,
`manifest_sha256` and `attachments`. Check it separately from experiment
evidence.

If recipients or login locations cannot be resolved, `setup_required`
returns null `request_id`, `draft_id`, `revision`, `brief`, `declarations`,
requested `planning_seconds` or null, `reason` and `next`. Attachments stay
unopened until a new preview can exclude private directories.

Keep the pre-admission `request_id`, `draft_id` and draft `revision`. A
detached receipt has phase `accepted`, reason code `owner_accepted` and a
`wait` action. Its `job_id` is the proposal ID for planning or the
`experiment_id` for a comparison. It reports admission only. Read
`tho status REQUEST_ID --json` with the complete proposal ID in the same
home. Prefix a same-named campaign output directory with `./`.

#### One status snapshot

`state` keeps the CLI.2 labels. `phase` separates `accepted` from `active`,
`awaiting_clarification` from `awaiting_approval`, and `cancelled`, `failed`,
`stopped` and `completed` from `delivery_unknown`. Also handle `setup_required`,
`preview`, `stale`, `unsupported` and `historical`. Null means unavailable or
inapplicable. Never infer zero spend or a free slot from null.

| Field | What the journal establishes |
| --- | --- |
| `plan_revision`, `job_id`, `unsettled_id` | Current plan number, job being reported and held job, each nullable. The request ID stays fixed across jobs. |
| `blocking_draft_id` | Present on status and blocked preview errors only when a verified comparison holds the slot for another draft. Use this ID with `tho history` to locate that comparison. Keep the original request ID for your own status. |
| `providers.planning` | Original grant, including its conditional methodology review. `call_limit`, `attempts`, `receipts`, `remaining_calls`, `time_limit_ms`, `elapsed_ms`, `remaining_ms`, `deadline_unix_ms`. |
| `providers.total` | Attempts and receipts across this proposal, including separate review, perspective and evaluator grants. `input_tokens`, `output_tokens` and `estimated_cost_usd` are individually null if any contribution is unknown. `providers` links the current review and decision (`review_id`, `decision_id`) and the latest recorded `preparation_id` when available. |
| `providers.held` | Nullable reserved provider job with its `id`, deadline, call limit, attempts, receipts and remaining calls. Each review intent represents one call. Its deadline can be shared with a parent grant. |
| `qualification_id`, `qualification` | Latest qualification for this preparation. Includes its own `decision_id`, `preparation_id`, `execution`, `synthetic`, `trials`, `matched`, `passed`, attempt counts and time limits in ms. A match on synthetic controls cannot establish installation readiness. |
| `experiment_id`, `comparison` | Last comparison, with its own `id`, `qualification_id`, `execution`, `historical`, `synthetic`, `sha256` and `progress`. Execution can be `running`, `unresolved`, `completed`, `cancelled`, `failed` or `stopped`. |
| `evidence_sha256`, `synthetic` | Settled comparison pin or null, and simulation flag. Save the pair with the experiment ID. A status snapshot alone gives no recommendation. |

The three progress objects are null on admission receipts and absent work.
Qualification and comparison count `attempts` and `receipts` against
`attempt_limit`. Each durable intent reduces `remaining_attempts`, even
if the effect is unknown. Comparison progress includes `confirmed_scans`
and `confirmed_tool_starts` against `scan_limit` and `tool_start_limit`.
These are confirmed counts only. The build can start two tools.
`time_limit_us`, `elapsed_us` and `remaining_us` include comparison preview
time. Deadlines are Unix milliseconds. Remaining amounts are arithmetic
headroom at the last recorded event, never a live countdown or permission
to spend the balance. A missing receipt leaves remaining time unknown.
With receipts accounted for, recorded expiry means zero remaining time
even if the last timestamp precedes the deadline. Planning `elapsed_ms`
is null when the clock or the recorded events cannot establish elapsed
time. A subsequent review under a separate grant leaves this balance intact.
Comparison `elapsed_us` is also null if the owner lost its clock. A
verified deadline stop can still establish zero remaining time.

Changing the draft or withdrawing approval cannot clear a hold. An active
planner or reviewer stays visible until settlement. If a later call or
qualification holds the slot, `state`, `reason` and `next` describe that
work. The same lookup still gives the last verified comparison's
`experiment_id`, `synthetic` flag and settled `evidence_sha256`, even
when historical. A comparison with a missing receipt or uncertain cleanup
has no final digest and blocks new work. If another record is damaged,
the independently verified hold takes priority. A non-null
`history_problem` warns that part of the history could not be verified.
If the qualification slot verifies but its history does not, `qualification`
contains only the held `id` and `execution`. Preserve the journal and
resolve the hold before any further work.

If a replacement owner starts but cannot finish recovery, the original
provider call can still be unsettled. Use its `unsettled_id` and follow
the human reconciliation action. A replacement cannot deliver the old
worker's reply or cancel its comparison. Accounting for a missing reply
clears the call hold. The attempt still counts, the receipt stays absent
and its cost and usage remain unknown.

When qualification Q2 replaces Q1, comparison A can have
`comparison.historical = true` while `qualification_id` names Q2. Use
`comparison.qualification_id` for A. Review Q2 separately, then request a
fresh preview if permitted. A's grant cannot admit B. After B settles, its
pin becomes the latest. Both saved pins still select their own comparisons.
An unchanged qualification with a settled comparison offers no repeat.
After withdrawal and reapproval, the latest recorded preparation and
qualification can still belong to the old decision. In that case expect
`preparation_required` and a null `job_id`. Keep the prior comparison pin.

If the current evaluator author call stops before producing a usable
draft, `job_id` identifies the preparation. Inspect it with
`tho history REQUEST_ID preparations`.
Use `provider_cancelled` for cancellation, `deadline_expired`
for timeout, `owner_interrupted` for an interrupted job, `call_accounted`
after human accounting and `preparation_failed` for a failed submission.
Any outstanding call or uncertain delivery takes priority.

#### Acting on a response

`action` contains `kind`, `actor` and `target`. The following codes are
stable within v1. Check the actor as well as the action.

| Kind · actor | Target and examples of `reason_code` |
| --- | --- |
| `wait` · `caller` | Read `status` later by request ID on `owner_accepted`, `provider_pending`, `qualification_running` or `experiment_running`. |
| `human_decision` · `human` | Stop for `setup`, `planning_grant`, `clarification`, `revision`, `design`, `preparation`, `assignment`, `qualification`, `evaluator` or `experiment_grant`. Examples include `agents_unavailable`, `clarification_required`, `design_approval_required` and `evaluator_review_required`. Use the exact plan revision and qualification where given. |
| `preview` · `caller` | `experiment_preview_available` permits only `tho experiment REQUEST_ID --json`. This private disclosure has its own clock. |
| `verify` · `caller` | `evidence` requires the request ID and the saved settled pin. Examples include `comparison_complete`, `comparison_retired` and `experiment_cancelled`. |
| `inspect` · `caller` | Check the named `request`, `method`, `plan`, `preparations`, `checks`, `evidence`, `question`, `home`, `journal`, `output`, `help` or `status`. Examples include `unsupported_plan`, `deadline_expired`, `review_missing`, `qualification_failed` and `synthetic_qualification`. Keep private views local. |
| `reconcile` · `human` | Preserve the original ID and inspect `status`, `draft`, `checks`, `evidence` or `home`. Examples include `not_admitted`, `slot_unavailable`, `provider_unsettled`, `qualification_unsettled` and `experiment_unsettled`. No automatic retry or accounting. |

The `preparation_required`, `assignment_required` and `qualification_required`
steps need a compatible client and separate decisions. A receipt never
authorizes an evaluator call or qualification. For clients still displaying
`state`, the recovery steps are unchanged.

| State | Action |
| --- | --- |
| `preview`, `stale` | No admission recorded for this preview. Reconcile any outstanding submitter first. Review a new preview if stale. |
| `accepted`, `experiment_running` | The owner admitted work. Read another snapshot later. There is no implicit watch. |
| `clarification`, `review_required` | Read the request or method. Resolve missing information or request revision and review in a compatible client. |
| `unsupported`, `historical`, `stopped` | Inspect the saved record. No automatic substitution, resumption or retry. |
| `design_approval_required` | A human must accept the reviewed design. |
| `evaluator_unavailable`, `evaluator_review_required` | Inspect checks or source. Preparation, assignment, qualification and human review have separate requirements. |
| `experiment_grant_required` | [Preview the comparison](#supervise-one-comparison) on the reviewed installation. |
| `unresolved` | Preserve the evidence. Do not retry. Only a human can [account for a lost provider call](#account-for-a-lost-call). An uncertain execution or cleanup remains on hold. |
| `complete` | Check the saved evidence against its digest before drawing conclusions. |

#### Errors and delivery

An error includes `exit_code`, `message`, a validated `request_id` when
available and `verification` (`failed` for an evidence check that failed,
null for usage, transport and other errors). There is no evidence-backed
recommendation on an error.

- `usage`, `planning_grant_required` or `experiment_grant_required` on exit 2
  means stop. A missing grant requires an explicit human decision.
- `request_not_found`, `preview_failed`, `stale_preview`, `unknown_terms`,
  `stale_terms` and `expired_terms` require checking the original home,
  input or terms. `already_admitted` means read status. A refused
  continuation can repeat the current blocking reason or give
  `request_refused`. Inspect the original status before acting.
- For `receipt_output_failed` the owner accepted. For `receipt_unconfirmed`
  or `dispatch_failed` delivery is unknown. The owner may have committed
  admission before a worker failed to start. If output breaks entirely,
  including a partial object or `output_failed`, use the **original** ID
  and home first. Do not authorize a replacement to resolve uncertainty.
  Check the draft and attempts. Only a person can decide how to handle
  outstanding work.
- `history_unverified` means preserve the journal. See
  [verified results](#verify-a-saved-result) for evidence errors.

## Find a saved question

Use a [release build](../README.md#build-and-run-from-source) and the same
private home as the client that saved the question. Substitute complete IDs
including the `draft-` or `proposal-` prefix. Keep the output private.
It can include filenames, source, provider replies and withheld checks.

```sh
tho history
tho history --before DRAFT_ID
tho history DRAFT_ID
tho history DRAFT_ID request
tho history DRAFT_ID request 1
tho history PROPOSAL_ID
tho history PROPOSAL_ID request
```

The first command lists up to 25 drafts by last update, newest first. Use
the last ID on a page as an exclusive boundary. Another edit can move a
draft between reads. An empty home returns no rows and stays empty.

A draft shows the saved question, revision, context, origin and latest
planning status. `request` opens the frozen brief and recorded outcome.
Request numbers start at one and belong to a single draft. Use an earlier
number to inspect work superseded by an edit or a failed request. Copy the
proposal ID from that record to read a particular plan directly. A
clarification can have a proposal ID without a plan.

If the latest request is unreadable, `tho history DRAFT_ID` still shows
an intact draft with a warning. It cannot establish a current plan.
An explicit `request` read of the damaged record exits 1. Use a known
earlier request number to inspect its evidence separately.

`tho history --help` lists the views. Usage errors exit 2. An unreadable
database or an unknown ID exits 1. A readable report can itself describe
failure, incomplete evidence or a damaged suffix. Read the report before
relying on it. A successful read confers no approval.

## Where the old actions went

| Earlier interaction | Available now |
| --- | --- |
| Welcome screen and recent items | `tho history` for questions and `tho list` for runs. Bare `tho` prints usage and exits 2. |
| Quoted question, prompt or `--review` session | Type a standalone question in the desktop or [submit a TOML question](#submit-a-question-file). A plan gets a fresh methodology review. |
| Interactive `setup`, role and pool choices | Use the [private settings file](#choose-agents). The separate desktop Settings work is tracked in [GPUI.2](https://github.com/mess-hq/ShallowThought/pull/136). |
| Return to an earlier draft or review | Reopen the bookmarked question in the desktop or use the IDs above. History is read-only. |
| Copy, import, extra context, checkout selection and the evaluator review preference | A file preview creates a new draft with the supplied context and review preference. Specify individual attachments in v2. Copy writing and draft editing remain separate. |
| Ask, correct, request missing reviews, approve, withdraw and seek perspectives | Read the [versioned plan and decisions](#review-a-plan). New actions await a desktop path. |
| Author, assign or validate checks, qualify or review an evaluator | Read the [preparations](#inspect-evaluator-checks). These decisions still require a compatible client. Use `tho experiment` only for an already eligible comparison. |
| Cancel live planning | Wait for completion or use a compatible client. The CLI cannot cancel planning. |
| Account for a lost call | [Inspect every attempt](#account-for-a-lost-call) and record a human decision with `tho account REQUEST_ID --acknowledge-uncertainty`. |
| Run watch and keys | [Submit explicitly](../README.md#terminals-and-scripts) with `--detach`, then use `tho attach RUN_ID` or `tho status RUN_ID --json`. Run controls require a run ID. |

The [offline rehearsals](../examples/planning/) use typed library tests
with disposable homes to exercise the decisions behind retired actions.
Those fixtures are for development only. Keep them separate from personal
settings, providers and records.

## Refine a draft

The first nonblank desktop edit creates a private draft. A link is text.
A saved question and its optional context can each hold 4,096 bytes.
The desktop stores the editor text separately from the canonical brief.
Clearing the editor prevents the previous text from being submitted.
A concurrent change blocks stale edits and starts, even if the latest
text looks identical. Preserve any unsaved text and reopen before deciding.

The desktop has one bookmark per home. It can reopen another client's
work on that question read-only. A question with context, a review request
or an existing proposal can have more history than the window displays.
Inspect it by ID. Reading it leaves the bookmark alone.

## Choose agents

Recording a question needs no provider. Before sending anything, verify
the recipients, material and budget in the preview. The
[offline Sweep rehearsal](../examples/planning/methodology-92/) uses
scripted executables in an isolated search path.

### Set up an agent

Edit [environment.toml](../README.md#set-your-operator-defaults-once) in
your private home. It separates the executable and CLI version under
`[providers.NAME]` from model choices under `[agents]`. Use only a
trusted executable, approved login and exact model you have checked.
The [fixture settings](../examples/planning/agents.toml) are illustrative.
Saving settings does not check a subscription, verify model access or
authorize a call.

The planner defaults to `roles.planner`, then to the named `worker`.
Set an explicit planner when several profiles qualify. Omitting
`methodology_reviewer` follows the planner in a fresh process. Naming
a reviewer pins that profile, even when both roles use the same one.
An unavailable pinned profile cannot silently switch to another.
Settings changes invalidate stale previews. They cannot replace a saved
assessment, remove a decision or transfer a grant.

### Choose a model option

A profile can request one provider option through its `options` table.
These are the pairs accepted by this build.

| Provider | Exact model ID | Option | Values |
| --- | --- | --- | --- |
| Codex | Any accepted ID | `reasoning_effort` | `low`, `medium`, `high` |
| Claude Code | `claude-sonnet-4-6`, `claude-opus-4-6` | `effort` | `low`, `medium`, `high`, `max` |
| Claude Code | `claude-fable-5` | `effort` | `low`, `medium`, `high`, `xhigh`, `max` |

Omit an option to leave it to the CLI. Other Claude models must omit
`effort`. A different model or option is a new configuration. Check the
updated preview. For candidate generation `--allow-provider` accepts the
settings at submission time, so preview again after an edit. The recorded
level is a request. Account or managed policies may change what runs.

### Rate, describe and pool profiles

**Rate and describe your profiles.** A profile can carry an optional
`cost` of `low`, `medium`, `high` or `unknown` and a short `description`.
Every preview shows the rating beside the model. An omitted rating reads
`unknown`, which never means free. A rating is your own label. `tho` does
not derive it from a model name, and it sets no spending limit. Ratings
and descriptions stay in your private file. They change neither who can
run nor what a worker sees, and no copy of a question includes them.

**Name a research pool.** A pool lists agents you may ask for
[separate perspectives](#ask-for-separate-perspectives).

```toml
[pools.research]
agents = ["codex-sol", "codex-astra", "claude-fable"]
max_parallel = 2
```

Each member must be a different assignment under `[agents]`. Two names for
the same provider, model and options are refused. An omitted `max_parallel`
runs one agent at a time. A single pool needs no further setting. With several,
name one as `research_pool` under `[roles]`.

A plan or a saved copy keeps its pool, order and models. Later edits to
your defaults cannot redirect it. Your current ratings apply only while
the name, provider, model and options all match, and read `unknown`
otherwise. The lower of the saved limit and your limit for the same pool
applies. A saved pool you have not configured runs one agent at a time.

## Ask for a proposal

In the desktop, **Review request** lets you read the exact brief, recipients,
instructions and schemas. **Start investigation** consumes that preview.
One proposal and a conditional methodology review share one deadline. A
clarification or failed proposal ends the request without the reviewer.
The desktop uses the brief alone. A successful submission can outlive the
window. Reopening follows the same request. Uncertain delivery never
triggers another Start.

### Interpret a saved checkout selection

Older records and the [inventory rehearsal](../examples/planning/) can
also include a selection call. These limits matter when auditing the
material in such a request.

**Disclosure and cost.** Up to three calls may be billed. One deadline runs from
acceptance for at most 300 seconds, or the operator's lower
`max_elapsed_seconds`. This limits elapsed time, with cleanup still required.
It sets no dollar or token cap. When there are eligible files, the first
call sees the brief and a list of IDs, names and line ranges. It can choose
up to eight unique IDs. A fresh second call sees the same brief and exactly
those frozen excerpts. It receives no other bodies and cannot request a new
path. A valid current plan triggers one fresh methodology review of the
brief, saved plan and selected excerpts. A clarification or failed proposal
ends the request. With no inventory, selection is skipped and the maximum
is two calls. Each role has its own instructions and response schema. The private owner
receives the frozen inventory and text on the local socket. It discards
unselected bodies after selection. The journal keeps the manifest with
names, lengths and digests. Neither editing files nor replacing them with
links after preview changes what is sent.

**Scope.** The reader opens directories by handle and refuses symlinks. It
visits at most 1,200 entries down to six subdirectories, reads up to 2 MiB,
and admits at most 48 UTF-8 text files of at most 64 KiB each. Relative
names are limited to 240 bytes. It keeps whole initial lines, up to 160
lines and 6 KiB per file, 96 KiB in total. It looks for common source,
test, documentation, table and configuration formats. It skips hidden
entries, known credential and generated locations, private state, links
including hard links, special files and binary data. See the
[filters](../src/experiment/planning/inventory.rs) for the exact rules.
A missing item in the preview says nothing about its presence elsewhere.

These filters cannot find all secrets, including secrets in a brief,
ordinary source, filenames or measurements. Only inspect a trusted local
tree you may disclose. The worker starts in a fresh temporary directory
with the schema and a private input stream. The [provider controls](providers.md#planning-from-a-draft)
restrict tools, project instructions and hooks. Text from
imports, the project and replies is treated as data. CLI controls rely on
the selected executable and the local account. They cannot guarantee
host or network isolation or prevent a model from misreading the input.
Provider login and data handling policies still apply.

## Inspect a saved proposal

```sh
tho history PROPOSAL_ID request
tho history PROPOSAL_ID sources
tho history PROPOSAL_ID review
```

Read the recorded inputs, selected sources, call attempts, observations
and usage. A started call can be billable even after failure. Missing
usage leaves cost unknown. These three views need only the local journal. They work without a
checkout, settings file, installed agent or running owner. Each command
reads one snapshot. A later command can see new events.

## Review a plan

```sh
tho history PROPOSAL_ID plan
tho history PROPOSAL_ID method
tho history PROPOSAL_ID plan 1
tho history PROPOSAL_ID method 1
tho history PROPOSAL_ID diff 2
```

With no number these views use the latest readable revision. `diff 2`
compares revisions 1 and 2 locally, including researcher corrections.
A question about a plan can add a reply without a revision. A correction
can lead to a changed plan and a fresh critique. A missing review,
blocker or unresolved researcher decision prevents approval.
The [methodology example](../examples/planning/methodology-92/) shows
why a pair of scans can check feasibility while leaving the cause open.

### Ask for separate perspectives

Read `tho history PROPOSAL_ID perspectives 1` for the first saved round.
Use `review` for the history. Each selected agent receives the same
question, brief and any selected excerpts in a separate workspace.
Agents see neither the plan and its critiques nor each other's responses.
The pool order determines display order even when calls finish differently.
See the [two-agent rehearsal](../examples/planning/perspectives-92/).

A hypothesis with no excerpts must quote the researcher's question or
context. With sources, only checked excerpt quotes count. Here is part
of the offline test's disclosure and answers.

```text
3 independent responses requested · up to 3 model calls
Each agent gets the same question and saved brief in its own workspace.
Basis · researcher-provided brief. No excerpts were selected, so a hypothesis must quote your original question or context.
A checked quote shows what you wrote. It does not show that it is true.
codex-sol · unknown
  │ The brief gives no timing for a second scan.
codex-astra · proposed explanation
  │ The first scan may pay a one-time initialization cost.
codex-astra · prediction
  │ A second scan in the same process should be faster.
codex-astra · smallest observation that would weaken it
  │ The same slowdown recurs on every scan in that process.
codex-astra · claim from the brief's context
  │ The researcher ties the delay to the first scan.
Checked quote · researcher-provided context
  │ only on the first scan
3 of 3 replies · 1 answered unknown · cause unresolved · plan v1 unchanged
```

No scan took place. A verified quotation establishes what was written.
The explanation and prediction remain claims.

### Recover, decide and withdraw

The journal can contain a plan with no assessment if the reviewer never
started or its response failed. Inspect `method` and `review` before
interpreting an approval. A receipt identifies the human decision, time,
reviewer call, assessment, plan and proposal digests. Any requirement
for later evaluator review stays with that decision.

Changing a draft or submitting a replacement retires only the decision
named at confirmation. A conflicting edit or a new approval invalidates
that preview. Withdrawing an approval preserves its receipt and retires
its evaluator drafts. Approving identical bytes again would create a
new decision. No proposal ID, critique or design approval satisfies a
campaign's `--approve-plan`, `--allow-provider`, `--trust-local` or
`--candidate-sha256` requirement.

### Design checks for a new question

```sh
tho history PROPOSAL_ID preparations
tho history PROPOSAL_ID contract 1
tho history PROPOSAL_ID controls
```

The [page-order rehearsal](../examples/planning/page-order/) exercises
the designer and two independent authors. A contract describes the public
inputs, reporting rules and unanswered questions. The program author sees
the public contract. The controls author separately proposes synthetic
cases. Each attempt has its own receipt, validation and possible charge.
Read the preparations to distinguish drafts, missing roles, failures,
late replies and historical approvals. A partial set cannot qualify code.

### Review proposed controls

```sh
tho history PROPOSAL_ID blind
tho history PROPOSAL_ID validation
tho history PROPOSAL_ID validation 3
```

Keep these views private. Check the exact projection for the independent
reviewer, then read the original answers, independent derivations, cited
values and local comparison. A numbered read stops at that preparation.
Contradictions, disputed values, hints and coverage gaps keep controls on
hold. A `blocked` answer can correctly report missing observations.
Agreement on these cases still permits shared errors. It gives no
qualification or permission to run the proposed program.

### Prepare an evaluator draft

```sh
tho history PROPOSAL_ID evaluator
tho history PROPOSAL_ID source 1
tho history PROPOSAL_ID references 1
tho history PROPOSAL_ID preparations 1
```

A counted draft belongs to one exact design approval. Inspect the
author's explanation, program and mappings against the approved method.
The request and schema establish what the author received. The mappings
and compatibility claims are the author's own. A well-formed response can
still be wrong. An unsent request, possible delivery, reply and counted
draft have different effects on the budget and future work.

### Inspect evaluator checks

Use `tho history PROPOSAL_ID checks` or append a preparation number.
The [offline Sweep rehearsal](../examples/planning/evaluator-92/) illustrates
the difference between public reporting requirements and independent
cases. This excerpt is checked against the recorded output.

```text
Draft 1 · Approved plan v2 · Behavior unchecked · Qualification on hold
Author       Included the Sweep #92 v1 contract and guide · 13 required checks · quantities_v1
Controls     17 synthetic cases match this plan.
Challenge    Duplicate scans can invalidate a pair even when the last scan succeeded.
Needed       1 build and up to 17 trials · fresh processes · separate grant.
Still open   The collector must establish matched sampling conditions. Keep tuning on hold.
Blocked      No trusted private assignment for this submission.
Runner       No reviewed execution path for this saved draft.
Before use   Independent checks and your requested evaluator review
Earlier      1 possible authoring call under this approval · billed amount unknown
This read    No grant issued · 0 builds · 0 trials · 0 model calls
Next         A local assignment is required to bind the reviewed cases. See preparations 1 for the recorded request and schema.
```

The author received 13 checks describing what to report. The 17 cases
match the approved plan. Reading leaves the submission unassigned. List
reversal has three checks and five cases. Changing even one permission
can remove the match.

### Assign reviewed checks

An assignment binds one submission to one reviewed catalog. Catalog v1
covers profiling and reversal. Catalog v2 covers the
[shorter-poll example](../examples/sweep-92/poll/). Installation alone
does not bind a submission. The [assignment rehearsal](../examples/planning/evaluator-92/#assign-the-cases)
uses a disposable home. The same `checks` view after assignment reads as
follows.

```text
Draft 1 · Approved plan v2 · Behavior unchecked · Qualification on hold
Author       Included the Sweep #92 v1 contract and guide · 13 required checks · quantities_v1
Assigned     17 synthetic cases · reviewed catalog v1 · this submission
Reply size   Allow 1,983 bytes of stdout per trial for compact JSON with a final newline.
Challenge    Duplicate scans can invalidate a pair even when the last scan succeeded.
Needed       1 build and up to 17 trials · fresh processes · separate grant.
Still open   The collector must establish matched sampling conditions. Keep tuning on hold.
Runner       Requires a reviewed Linux ARM64 installation and fresh consent.
Before use   Independent checks and your requested evaluator review
Earlier      1 possible authoring call under this approval · billed amount unknown
This read    No grant issued · 0 builds · 0 trials · 0 model calls
Next         Qualification requires a separate Linux ARM64 availability check. See preparations 1 for the assignment, approval and author request.
```

**Reply size** appears only for a verified current assignment. It covers
one complete compact UTF-8 JSON response, including every check, all
permitted citations and amounts, and a final newline. List reversal needs
293 bytes per trial. Extra spaces or different escapes can take more.
This number describes the [room needed](providers.md#size-a-complete-reply).
Assignment leaves the execution grant unspent. Only a separately reviewed installation can offer it.

`preparations 1` identifies the first preparation, approval, assignment and
policy. A plausible but wrong draft can receive an assignment. An older
v1 request keeps its missing-contract warning even if a later author
returns identical source. A changed public interface cannot retroactively
supply today's cases to a saved draft.

Withdrawal leaves the assignment historical. Approving identical plan
bytes and receiving identical source still require a fresh assignment.
If the latest preparation cannot be verified, unnumbered reads stop and
identify the readable prefix. A damaged assignment blocks use while the
verified author record and its possible charge stay readable. Preserve
the private history. There is no automatic repair or fallback.

### Preview one qualification

Real work remains on hold. Inspect recorded decisions with `checks`
and `preparations`. To check local availability for a saved assignment,
use `tho history PROPOSAL_ID qualification` on the intended installation.
This view releases the history snapshot before checking the host,
executable and slot. It can query an existing owner. It never starts one.
It rechecks the assignment in a fresh snapshot before showing terms.
An unavailable preview reports why on stderr and exits 1. An available
one shows the exact source and terms and discards them. The one-use
preview ID and deadline vary on every successful check. No ID from this
read can authorize a start.

An actual qualification would also require an exact
reviewed [Linux ARM64 installation](../examples/isolated-runner/qualification.md),
an eligible current submission, a free slot and fresh consent. A different
executable needs fresh evidence. The [offline simulation](providers.md#simulate-qualification-offline)
does no real qualification. A matching answer on a synthetic case cannot
establish that the collector met the sampling conditions.

### Review and correct an evaluator

Compare the saved `source`, `references` and `checks` views at the
preparations in question. A program correction requires a fresh call
bound to its counted parent. A new program cannot inherit the parent's
assignment, tests or acceptance. Changing the method requires a separate
design decision. When requested, human review binds the exact tested
bytes to the qualification. It grants no experiment.

### Supervise one comparison

Only an exact supported Sweep #92 design can continue here. Its current
design approval, reviewed assignment, passing isolated qualification,
any required human evaluator review, reviewed installation and collector
must all match. Planning consent grants none of these. A synthetic journal
can be verified offline but cannot qualify a release experiment.

```sh
tho experiment "$REQUEST_ID" --json
```

This checks readiness and saves a private preview reference. It launches
no comparison. Read `summary` and `details` in private, including the exact
source, setup, order, permissions, limits and cleanup obligations. The
JSON also contains `state` (`experiment_preview`), `request_id`, `draft_id`,
`revision`, `plan_revision`, `qualification_id`, `experiment_id`,
`terms_sha256`, `budget_ms`, `expires_unix_ms`,
`synthetic`, `reason` and `next`. The budget runs from preview, including review time.

**Only with separate approval of that exact comparison**, pass its
`terms_sha256` as `EXPERIMENT_SHA256`. Keep the original proposal ID.

```sh
tho experiment "$REQUEST_ID" --grant-experiment "$EXPERIMENT_SHA256" --detach --json
tho status "$REQUEST_ID" --json
```

Confirmation rederives the request with the original ID and clocks. The
owner verifies the current authority, journal predecessor and setup again
when it reserves the slot. A changed or expired grant cannot start work.
Reconcile any missing reply by proposal ID. Use the accepted
`experiment_id` to identify the comparison. Save its settled
`evidence_sha256` independently and supply that digest as `SHA256` below.

```sh
tho history PROPOSAL_ID evidence
tho history PROPOSAL_ID evidence --sha256 SHA256
tho history PROPOSAL_ID raw
```

These commands inspect an existing supervised comparison. Read the
[collector protocols](collection.md) for the two Sweep designs. Each
needs matching inputs, setup, installation, evaluator and grant. The
evidence reader checks the chain and reconstructs the inputs, charges,
stops and supported findings. The raw view includes private captures as
byte arrays. Neither view runs the project or evaluator.

Record the full SHA-256 of the settled record separately. To check a
copy, close the clients and stop the owner after work has settled.
Use a consistent SQLite backup in a new private home. Set `THO_HOME`
to that directory and verify the evidence with the original digest.
A matching digest identifies the record. Adoption stays a human decision.

### Verify a saved result

Use the request ID and the **settled evidence digest** from the same
comparison. Run either the CLI or the example reader from the repository
root against the copied home.

```sh
tho history "$REQUEST_ID" evidence --sha256 "$EVIDENCE_SHA256" --json
python3 -B examples/planning/question_caller.py target/release/tho "$REQUEST_ID" "$EVIDENCE_SHA256"
```

Omit the digest from the Python command to read status only. The CLI
requires a pin for a JSON result. It verifies the journal chain, qualification,
approval where required, grant and replayed observations without launching
the owner, providers, collector, project or saved evaluator. A review digest,
manifest or newer run cannot replace the selected evidence. The response
links `request_id`, `draft_id`, `revision`, `plan_revision`, `decision_id`,
`preparation_id`, `qualification_id` and `experiment_id` with `plan_sha256`,
`qualification_sha256`, nullable `evaluator_review_sha256`, `grant_sha256` and
`evidence_sha256`. Check `historical` and `synthetic` before interpretation.

Read these four fields independently.

| Field | Meaning |
| --- | --- |
| `execution` | `completed`, `cancelled`, `failed` or `stopped`. `progress` accounts for attempts even on a stop. |
| `verification` | `verified` means the saved evidence replayed. A verified stop may lack a usable comparison. |
| `outcome` | `hold` or `rejected` means `recommendation: keep_baseline`. `confirmation_required` means `confirm_independently` for `candidate_poll_us`. `unavailable` leaves `recommendation` and `evidence` null. |
| `publication` | `not_published`. The evidence remains private. No action here adopts a candidate. |

`reason_code` equals `stop_reason` on results. The display `reason` and
`limitations` explain scope. `agent_interpretation` is null. Under `evidence`,
observations are measured inputs, or fixture inputs if synthetic. The
separate `evaluator_judgments` cite observation IDs and report states and
quantities with units. An evaluator's claim alone cannot establish a finding.

- **Sweep profiling** compares Sweep minus gdu once per workload. Check
  `baseline`, `comparator`, `pairs_per_workload`, `thresholds` and
  `observations`. CPU and wall times are microseconds. The sample labels
  are counts. In the second synthetic example the tree user difference is
  +18 µs, system −16 µs, wall −8 µs and unattributed CPU +2 µs. The wide
  frame check fails. One pair per workload cannot justify tuning
  (`tuning_blocked`). This is a verified HOLD on simulated inputs.
- **Polling** compares each cap with stock 50 µs. Each `blocks` entry
  identifies two warm-up scans and 12 measured pairs. Read the observations,
  judgments and exact medians (integer or fraction strings). CPU saved is
  stock minus candidate. Wall ratio is candidate over stock. The thresholds
  require at least 20,000 µs saved, wall ratio at most 21/20, at least 10
  agreeing pairs and agreement across order medians. Categories are pass
  (`P`), latency miss (`L`), insufficient savings (`B`) or `inconclusive`.
  A passing block needs independent confirmation (`passing_block`).
  `two_misses` rejects the candidates. `inconclusive_block` yields HOLD.
- **No complete result** can follow cancellation, retirement, owner loss,
  budget expiry, installation or collector failure, insufficient budget,
  a late receipt or an unsuccessful observation. Use `stop_reason`,
  `late_receipt` and nullable `observation_failure`. Preserve partial work.

On `evidence_not_found`, `pin_mismatch`, `evidence_unsettled` or
`verification_failed`, preserve the journal and compare the original locator
and digest with a trusted copy. Never fall back to the latest finding or
rerun work to fill a gap.

The offline [question rehearsal](../examples/planning/test_questions.py)
uses typed fixtures for design and evaluator decisions, assignment and
simulated qualification. Its test-only CLI uses the shared dispatcher and
owner admission with simulated clocks and collectors. It exercises two
separate grants, stops the owner, copies the journal alone and uses the
release reader on both pins and altered copies. The release client still
refuses simulated qualifications for execution.

## Save a reusable copy

Existing copies are in `research/NAME.toml` under a project or
`investigations/NAME.toml` in the private home. Keep project copies
private if the question, context or profile names are sensitive. A copy
contains no login context, CLI settings, private profile notes, operator
limits, draft IDs, proposals, critiques or approvals. Export checks the
reviewed draft revision, settings and destination again before saving.
An existing file wins. The desktop has no copy writer yet.

## File format

```toml
version = 1
kind = "question"
question = "How can I improve memory consumption in Ferret scripts?"
context = """
Keep the public API.
Focus on large result sets."""
review_required = true

[agents]
sol = { provider = "codex", model = "gpt-6.2-sol" }
fable = { provider = "claude", model = "claude-fable-5" }

[roles]
planner = "sol"
methodology_reviewer = "fable"
```

| Field | Rule |
| --- | --- |
| `version` | Required. Saved question exports use `1`. The CLI and Rust question reader also accept [version 2](#explicit-attachments-in-version-2). |
| `kind` | Required. Use `"question"`. |
| `question` | Required. At most 4,096 bytes after trimming spaces at each end. |
| `context` | Optional. The same limit. Blank means none. |
| `review_required` | Optional. The default is `false`. |
| `planning_seconds` | Optional in v2 only. A positive integer no greater than the operator's `max_elapsed_seconds` or the built-in 300-second maximum. Omission keeps the operator default. |
| `attachments` | Optional in v2 only. See the purposes and limits below. |
| `agents` | Optional. Only referenced named profiles with a registered provider, requested model and supported options. |
| `roles` | Optional. Each named profile must be in this file. An omitted reviewer follows the saved planner. `research_pool` names the saved pool. |
| `pools` | Optional. Only the pool named by `research_pool`, with its `agents` in order and `max_parallel`. |

Unknown or repeated fields are errors. The file can be at most 64 KiB.
Place `planning_seconds = 60`, for example, before the first table.
Selection, proposal and conditional methodology review share that total.
The file cannot grant access, choose an executable or change later budgets.

### Explicit attachments in version 2

The [portable example](../examples/question-attachments/question.toml)
uses the same question, context, review preference and agent rules as v1.
Set `version = 2` and add one `[[attachments]]` table per file. Each table
requires a relative `path` and a `purpose` from the table below. An optional
`description` is local, printable, nonblank text of at most 256 UTF-8 bytes.
Unknown fields, repeated keys and recipient overrides fail. Version 1
rejects even an empty attachment list. Both versions allow a file-free
question.

The CLI uses the shared [Rust library](../src/experiment/planning/questions/mod.rs).
Desktop Start accepts only standalone questions.

| Purpose | During this planning request |
| --- | --- |
| `planning` | The planner first sees the brief and just the eligible IDs, names and line ranges. It can select any subset, including none. A fresh planner call receives the brief and the full text of exactly those files. A valid proposal permits one methodology review of the brief, plan and same selection. |
| `experiment` | The private journal retains the file for a future, separately authorized use. No agent receives its name, description, digest or bytes. |
| `evaluation` | Trusted local inspection only. No agent receives even a label. Nothing installs or runs the check. |

With no planning files, the selector is skipped. None of the files are
placed in provider workspaces. These rules govern what Shallow Thought
supplies. A trusted local CLI and account are still required. Inspect the
brief and notes for information you do not want the named providers to see.

**Limits.** Select up to eight nonempty, regular UTF-8 text files, each at
most 6 KiB and together at most 16 KiB. Planning text must fit in 160 lines.
Tabs, CR and LF are preserved. Other control characters and private key
headers are refused. No excerpt is shortened. Use slash-separated paths
of at most 240 bytes and six subdirectories with ASCII letters, digits,
`_`, `-` and `.` in each component. No leading or trailing dots, empty
components, traversal, case-insensitive duplicates, patterns, URLs,
symbolic links or hard links. The existing [name and text format
filters](../src/experiment/planning/inventory.rs) and private directory
checks apply. The document cannot attach itself. Nothing walks the tree.
The preview budgets 128 KiB for the serialized submission including JSON
escaping, profiles and search path, within the 256 KiB service frame.
The owner checks the submission and the 1 MiB journal limit before committing.

**In-process clients.** Use `shallowthought::experiment::questions`.
`Question::open(path)` pins the document's parent. For an editor use
`Question::new(directory, question, context, review_required, attachments)`
with typed `Attachment` values. Both use `preview()` to save a new editable
brief in the private home, resolve the configured agents and freeze only
the declared files. A cancelled or failed preview can leave that draft.
It creates no accepted proposal and grants no call.

Show `offer.disclosure()` locally, including the canonical v1 brief, agents,
call and time limits, `snapshot.manifest()` and `eligible()` ranges and text.
The manifest sorts by path and binds each purpose, description, size,
SHA-256 and recipient profile. Relocation and declaration order do not
change its digest. The separate `planning-v3` grant covers the entire
snapshot, proposal ID, draft revision, source inventory, operator settings
and both launches. Discard an edited offer and preview again. Only after
consent call `offer.submit(reviewed_id, cancel)` from a client that hosts
the existing owner. A file replaced after preview cannot change those
frozen bytes. Never retry an unconfirmed submission automatically.

**Offline verification.** The accepted v3 proposal in `drafts.sqlite3`
contains every attachment, including notes the selector omitted.
`questions::verify(proposal_id)` checks the record, grant binding, manifest,
digests and planning selection locally. Use `snapshot.text(path)` to inspect
the retained bytes. A file-free record yields `None`. Missing or damaged
evidence fails without reopening a source. Checksums detect damage but
cannot authenticate a rewritten database.

Run the synthetic demonstration from the repository root with the pinned
toolchain and cached locked crates.

```sh
cargo test --offline --locked --lib planning::questions::tests::offline_attachments -- --nocapture
cargo test --offline --locked --lib planning::questions
```

The first command uses disposable homes and a scripted executable. It
compares the portable and typed previews, replaces the note, rejects stale
submissions, checks each captured request and workspace, and repeats with
an empty selection. After stopping the owner and removing the project,
operator settings and executable, a fresh process verifies all three files
and rejects damaged database copies. Each run uses three synthetic calls
and starts zero experiments. The second command also checks parsing, file
types, names, links and byte limits.

## Open a copy

Read the TOML file as data. A prior import created a separate draft
and recorded the path and SHA-256 of the original bytes. Use
`tho history DRAFT_ID` to check the provenance even after later edits or
removal of the original file. A new `tho plan FILE.toml` records the
document digest without retaining a host path or enabling project discovery.
Keep question files distinct from executable campaign definitions.

## Where drafts live

Drafts live in `drafts.sqlite3` in the private home, separate from run
history. Use `$THO_HOME` if set, otherwise `~/.tho`. The directory must
belong to you, have mode 0700 and be a real directory. A new home has
no previous settings or drafts. A history read creates neither.

Only the latest editable text is kept. The same private database stores
separate planning records, including the frozen briefs, selected source
bytes, exact requests, bounded replies or failure classifications and
accounting. Separate review events keep your messages, agent responses,
call records and local decisions. Perspectives rounds have records of
their own with one attempt per agent. So has each evaluator preparation,
including the exact program its author returned. A separate reference names the latest
request of each draft. Keep that database private. A draft write upgrades older
storage through version 8 in a transaction. Qualification and comparison
records use later formats through version 11. Upgrades preserve the
original planning and review bytes. While an earlier owner still has
a call in the slot, you can save drafts. The upgrade waits until that
call settles or the owner records your
[accounting decision](#account-for-a-lost-call). New review grants and
decisions wait for that upgrade. Reading alone requires no upgrade.

An interrupted write can leave a rollback journal beside the database.
History reads, including qualification checks, never repair that write.
If inspection fails, preserve the database and its companion files together.

If a latest request disappears, earlier approvals stay retired. Try a
known request number or proposal ID. Preserve the database. A missing
head prevents a new decision, edit or handoff. Before version 4 only
the requests showed which was latest. An upgrade cannot detect a lost
request without a review if the loss predates that reference.

There is no individual delete command. Deleting the database loses the
drafts, proposals, reviews, decisions and outstanding-call evidence.
Never delete it to release the slot. Account for every attempt and follow
the [cleanup guidance](../README.md#troubleshooting-managed-experiments)
before retiring a private home.

## Account for a lost call

If the owner dies during a call or cannot save the result, **do not
retry**. A worker may still be running and the provider may have billed
the attempt. New planning, review, preparation and run admission can
remain blocked. Preserve the private home and all receipts.

Run `tho history DRAFT_ID` with the draft ID from the refusal. A
**Pending** request still has an owner. Wait for it. For an **Unsettled**
request, save its full ID and the printed command for inspecting attempts.
The second command uses the parent proposal ID even for a child call.
Both reads work offline and leave the record unchanged.

| Unsettled request | ID to account for | Inspect before and after |
| --- | --- | --- |
| Planning | `proposal-…` | `tho history PROPOSAL_ID request` |
| Review, including methodology | `review-…` | `tho history PROPOSAL_ID review` |
| Perspectives | `round-…` | `tho history PROPOSAL_ID review` |
| Evaluator preparation | `prepare-…` | `tho history PROPOSAL_ID preparations` |

Match the ID to the affected record. If an earlier round or preparation is
missing, the reader can still show an intact call under **Call accounting
only**. That view cannot restore missing history or make the answers usable.
If the parent proposal is missing or damaged, use `tho history DRAFT_ID`
itself to inspect the round or preparation attempts and to confirm the
saved accounting decision. This also works when a newer proposal is
current. Only independently verified calls appear.
If the review index is unreadable, draft history also shows these calls
for earlier proposals whose review views cannot open. Use the draft or
proposal ID to inspect an incomplete planning attempt and its accounting
decision even if the editable draft is missing or damaged. These checks
cannot establish current approval.
If the affected call itself is unreadable, preserve the journal and keep
the slot blocked.

Check **every** outstanding attempt,
including parallel recipients. Independently verify that each process has
stopped. An absent owner, a released lock, a PID or a deadline cannot
establish that. Never signal a remembered PID. If you cannot verify this
independently, keep the slot blocked.

Only a person who has completed those checks and accepts the uncertainty
about disclosure, usage and possible billing should issue the following
command once. Never automate that decision or delegate it to an agent.

```sh
tho account REQUEST_ID --acknowledge-uncertainty
```

Use the exact unsettled ID printed by history, including its prefix and all
32 lowercase hexadecimal digits. The owner checks the current hold again.
Exit 0 confirms the decision. Exit 2 means invalid arguments or a missing
acknowledgment. Exit 1 can mean refusal or a lost receipt. **Do not repeat
the write to find out.** Reopen `tho history DRAFT_ID` and the saved
attempt view. Check the same ID for the recorded decision. If the evidence
is unclear, keep it intact and contact the maintainer.

Accounting leaves each missing result and its usage unknown. It cannot
stop a process, grant a provider call, approve a plan, retry work or start
an experiment. New work requires separate authorization. Qualification,
comparisons and runs with an
[unconfirmed launch](../README.md#troubleshooting-managed-experiments)
have separate recovery rules.

## If something goes wrong

| Observation | What to check |
| --- | --- |
| No drafts or unknown ID | Compare the private home with the one used at save time. Keep the full ID and prefix. |
| Missing or stale profile | Check the executable, exact model, role and private settings. Reopen the preview before deciding. |
| Receipt unconfirmed | Inspect the frozen request in the same home. Do not submit again to discover its state. |
| Interrupted, cancelled or expired | Inspect recorded attempts and charges. A later request needs a new grant. |
| Approval or draft changed | Reopen the saved revision. The conflicting action cannot retire another client's decision. |
| Unsupported version or older citation rules | Preserve the complete journal and use a compatible reader. An older build can refuse newer records. |
| Damaged record, assignment or review | Preserve the database and check the readable prefix by number. No read repairs it or grants work. |
| Outstanding planning call | [Check for lost work](#account-for-a-lost-call) before any new admission. |
| Run needs attention | Use `tho status RUN_ID --json` and the [run recovery guide](../README.md#troubleshooting-managed-experiments). |
