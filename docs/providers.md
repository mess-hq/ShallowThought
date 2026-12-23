# Adding a CLI worker

A provider answers one frozen assignment. It has no authority to approve
a candidate, choose a retry or determine the verdict. For operator commands
see [the walkthrough](investigations.md#switch-between-claude-code-and-codex).

The [research path](investigations.md#ask-for-explanations) shares the
Codex command, event decoder and process supervisor. Its
[request and response contract](../src/experiment/investigation/research/)
are specific to a supplied implementation. The worker receives public
observations and returns data. The [owner](../src/experiment/store/research.rs)
commits the reply and derived test together. An opt-in
[challenge](investigations.md#challenge-the-survivor) uses a fresh process
and the [v2 response schema](../src/experiment/investigation/research/challenge.schema.json)
for each turn. The owner rebuilds the public history and retains the
previous predictions. A provider cannot choose a probe or initiate more
work. The generation rules below still apply to assignments that ask for code.

## Planning from a draft

[Planning](questions.md#ask-for-a-proposal) uses the same read-only Codex
command, fresh workspace, JSONL decoder, bounded streams and process
supervisor as research. The CLI receives the caller's private login
directory, an isolated working directory, a restricted environment and
an explicit model. It runs ephemeral, ignores user config, rules and
project instructions, and disables shell, hooks, subagents, plugins, apps
and web search. These are CLI controls on a trusted host. They depend on
the selected executable and operator-declared version.

A `codex-planning-v2` grant binds exactly one preview, including the draft
revision, brief, snapshot, settings, transient launch context, maximum
call count and total deadline. With an inventory it covers selection,
proposal and one conditional methodology review. From the brief alone
it covers the last two. No reviewer runs for a failed proposal, a request
for clarification or an already superseded plan. The grant never
authorizes generation or evaluation. The [owner](../src/experiment/planning/dispatch.rs) records
acceptance and each dispatch intent in the private draft database. It
shares the service's execution slot and holds it across client disconnects.
An unsettled intent after owner loss blocks further work until a person
[records that they accounted for it](questions.md#account-for-a-lost-call).
That record keeps the call without a result and with unknown cost. It
never resumes the grant.

The v1 [selection](../src/experiment/planning/select.schema.json) and
[proposal](../src/experiment/planning/propose.schema.json) schemas have
[separate requests and validation](../src/experiment/planning/contract.rs).
Each stream is capped at 64 KiB and the decoded final message at 32 KiB for
acceptance. The journal saves a bounded decoded reply or a classified
failure, the requested model, any observed model and usage, and hashes of
the stdin and schema. It keeps native diagnostics out of the record.
[Offline verification](../src/experiment/planning/record.rs) reconstructs
the exact v1 requests and rechecks the retained reply against the original
excerpts. Keep those bytes stable when adding a new contract version.

The file filters, size limits, brief rules and time ceiling apply once,
when the owner admits a request. Reading a saved record checks only its
structure, hashes and order, so a later change of those rules leaves
earlier requests readable. The reply rules are part of the v1 contract and
do apply on every read. [Two pinned v1 records](../src/experiment/planning/tests/v1)
guard both. A record with another version reads as unsupported. Use the
build that wrote it. A planning call cannot approve its proposal.

## Review a frozen proposal

[Plan review](questions.md#review-a-plan) starts at a verified, settled
proposal. The private planning record is immutable. The owner saves a
candidate **before** starting the conditional reviewer. Each operation
has one confirmation and shares the operator's lower limit or 300 seconds,
whichever is shorter. Every call is read-only and may be billed.

| Grant | Maximum calls | Material and result |
| --- | ---: | --- |
| `codex-planning-v2` | 3 with inventory, 2 otherwise | Select if applicable, propose, then review a new current plan. Selection and proposal stdin and responses stay v1. |
| [`codex-review-ask-v1`](../src/experiment/planning/review/ask.schema.json) | 1 | Answer a question with one to eight checked citations or an explicit unknown. No design or assessment change. |
| [`codex-review-change-v2`](../src/experiment/planning/review/change.schema.json) | 2 | Correct the design, then review only a different validated replacement. The correction response stays v1. |
| [`codex-methodology-v1`](../src/experiment/planning/review/methodology.schema.json) | 1 | Explicitly request a missing assessment without revising the plan. |
| Local inspection and decisions | 0 | Reopen, inspect, compare, approve or withdraw without a provider. |

**Disclosure.** [Question and correction requests](../src/experiment/planning/review/contract.rs)
include the frozen brief, current structured plan, selected excerpts,
verbatim corrections, unresolved clarification requests and the new
message. They include at most the last usable discussion exchange with
its message, response, role, turn number and revision. Failed, late or
cancelled replies supply no context. A v2 correction additionally shares
the current valid assessment, if any, as advice separate from the
researcher's words. A clarification, refusal or identical plan leaves
the revision and critique alone. Only an explicit correction can replace
a plan. It must satisfy the original proposal and citation rules.

The [methodology reviewer](../src/experiment/planning/review/method.rs)
runs in a fresh process and workspace, using the same configured model
and a dedicated schema. Its v1 input contains only version, role,
instructions, frozen brief, revision number, plan, selected excerpts and
applied corrections. It sees no discussion, previous assessment, planner
session, unselected inventory or expected answer. Tools, new checkout
reads, fetching, edits, decisions and execution are outside the grant.
Separate contexts can still share model biases.

**Assessment v1.** The reviewer must preserve the stated decision exactly
and give the strongest conclusion, limitations, a competing explanation
or distinguishing evidence, and a result that would change the decision.
The prompt asks about relevant controls, comparison fairness, measurement
validity, confounding, independence, adequacy, uncertainty, stopping rules
and feasibility. No universal sample count applies. The response allows
up to six findings, with at most 1,024 UTF-8 bytes per text field.
Each names an existing plan path (one-based indices as in `diff`),
consequence and smallest repair. A nonempty constraint quotes the question,
context or an applied correction. Design findings use plan references
alone. Source claims require one to four checked citations to retained
IDs, line ranges and exact quotes. Matching text cannot establish a
scientific inference or detect every source claim disguised as design advice.

`tho` derives the outcome from the findings. A blocker requires revision.
One missing researcher decision requires a focused question and no blocker.
Otherwise the plan is eligible, with any advisory limitations visible.
Conflicting outcomes, changed decisions, missing or fabricated references
and malformed replies fail validation. A valid verdict cannot be sampled
again. Neither the frozen review preference nor `--review` disables this
check. Permission and budget for execution can still be open.

**Admission and recovery.** The [owner](../src/experiment/planning/review/calls.rs)
reconstructs the exact input and verifies the displayed revision,
one-use grant, schema, model and launch settings before committing intent.
Each new disclosure rechecks current filters. A message may use 4,096
bytes and review stdin up to 192 KiB. Excess input is refused in full.
Each call retains the 64 KiB stream and 32 KiB accepted reply bounds,
requested runtime, build, owner, deadline, elapsed time, validation
and available model and usage observations. Billed cost stays unknown.

A [conditional review](../src/experiment/planning/review/continuation.rs)
uses the live owner's original execution slot, cancellation path and
remaining wall-clock and monotonic deadline. Its intent names the parent
operation and inherits the grant. Replay checks that it immediately follows
the matching saved plan or correction. No client must stay connected.
A stop before intent leaves a provisional plan. After intent a lost
settlement requires [human accounting](questions.md#account-for-a-lost-call).
A failed, late, cancelled or superseded response never supplies a decision.
A current plan with no usable assessment can receive a separately
confirmed review-only grant. Neither recovery nor inspection retries a call.

**Storage and handoff.** Service protocol 11 and draft format 5 keep
older writers from bypassing the review requirement. Run formats are
unchanged. New proposals use planning record v2 and new review events
use v2. Original planning and review v1 bytes and identities still replay.
Old `codex-planning-v1` and `codex-review-change-v1` grants have no reviewer
allowance. Protocol 10 introduced the displayed approval guard and format
4 the latest-request reference. Upgrades wait for an idle write, so busy
protocol 8, 9 and 10 owners can settle in formats 2, 3 and 4 respectively.
A legacy approval still guards edits and can be withdrawn. Its lack of an
assessment disqualifies it for handoff. Withdrawal, review and a fresh
decision are required. Reading alone spends nothing and leaves it intact.

The [review journal](../src/experiment/planning/review/journal.rs) links
events per proposal by sequence number and SHA-256 of the previous event.
A separate head checks the tail and outstanding slot. Replay reconstructs
the requests, validates replies against retained lines and derives
revisions, assessments and decisions again. A damaged or unsupported suffix
blocks handoff and further writes to the review. Hashes detect damage on
a trusted host. They cannot authenticate the database writer.

The [latest request](../src/experiment/planning/head.rs) is recorded apart
from the requests, by proposal ID and number, in the transaction that
admits it. A proposal is current only while that reference, the newest
saved request and the draft revision agree. If the reference and the
requests disagree, `handoff()` reports the latest proposal as unknown.
Nothing falls back to the largest number that remains, reuses a missing
number or plans again from that draft. A review call already running can
still settle, and its reply stays an observation. The upgrade to format 4
takes the newest saved request as the latest. It leaves a draft unverified
if a review names a missing request. The loss of a request without a
review before that upgrade leaves no trace to detect.

[Plan identity v1](../src/experiment/planning/review/mod.rs) hashes
compact UTF-8 JSON in declared field order. It contains the version,
source reference, parent SHA-256 (null on v1), applicable corrections in
order and complete structured plan. The source names the proposal and
record digest, draft and revision, canonical brief digest, frozen review
preference, inventory and selection digests. Review discussion, agent
summaries, timing and local decisions stay outside the plan identity.

The [assessment digest](../src/experiment/planning/review/turns.rs)
is a separate SHA-256 of compact UTF-8 JSON in declared order,
`[1, source, revision, plan_sha256, intent, result]`. The intent includes
the exact reviewer stdin, input and schema digests, model, grant, owner,
build, deadline and parent operation if conditional. The result includes
the bounded raw response, status, validation, timing and observations.
Only an effective assessment has an identity. A question or withdrawal
preserves it. A replacement must earn its own.

The [local decision](../src/experiment/planning/review/decision.rs)
rechecks the displayed draft, proposal, review head, revision, plan digest,
assessment call ID and digest, eligibility and decision state in one write
transaction.
`Review::load(home, proposal_id)` followed by `handoff()` is a status
lookup, as the terminal uses it. It returns the exact plan with
constraints and outstanding permissions, source, assessment, decision and evaluator
review requirement, or why it is unavailable. Approval settles only the
design. There is no evaluator generation, campaign approval or
execution in this path.

**A consumer such as ST.2j must not act on that lookup alone.** A
withdrawal, a draft edit or a newer request can land between the lookup
and the consumer's own commit. Whatever admits later work must:

1. Derive the review again inside the immediate transaction on
   `drafts.sqlite3` that records its own intent.
2. Refuse unless `handoff()` still returns the same source, revision,
   plan SHA-256, assessment call ID and SHA-256, and decision ID and
   SHA-256 that the person saw in the preview.
3. Record all those identities in the intent. Carry the exact constraints,
   open permissions and evaluator review requirement into the check that
   the evaluator implements the approved design.

Question, correction and decision admission already work this way in
[`Submission::check`](../src/experiment/planning/review/calls.rs) and
`Confirmation::commit`. Draft edits and planning requests do so through
[`Standing`](../src/experiment/planning/review/standing.rs). It holds the
proposal, plan revision and SHA-256, decision ID and decision SHA-256 on
display, or a verified absence. The write that would retire the approval
derives it again in its own immediate transaction and refuses a mismatch
or a failed check. A planning request carries it beside the versioned inputs and
grant. The recorded link is evidence as well as
a guard. An approval stops being current when the draft changes or a newer
request is admitted. No review event marks that moment, so only the
consumer's intent can show that the approval stood at admission. A
consumer that cannot share that transaction needs a consumption event in
the review journal under a new event version. Never cache a receipt as
authorization.

## Where decisions live

| Decision | Owner |
| --- | --- |
| What the worker receives | [Definition resolution](../src/experiment/definition.rs) pins the question, revision, inputs and limits. The [shared prompt and schema](../src/experiment/worker/live.rs) give both CLIs the same task. |
| Which CLI may start | [Registration and authorization](../src/experiment/worker/provider.rs) separate the portable `Runtime` from the operator table, named grant and private login context. The client [selects one operator file](../src/experiment/definition/environment.rs) and the owner rechecks that selection. The owner checks the grant, effective settings and ceiling again before intent. |
| How to propose | [Codex](../src/experiment/worker/codex.rs) and [Claude Code](../src/experiment/worker/claude.rs) supply typed settings, commands and native decoders. Claude also supplies a [subscription check](../src/experiment/worker/claude/auth.rs). Its private result cannot grant execution. A decoder fills observations even on a failed turn where possible. It returns a `Proposal` or a non-retryable `ProtocolError` with a fixed diagnostic. |
| Whether an answer is admissible | The [worker owner](../src/experiment/worker.rs) records intent. The [supervisor](../src/experiment/process.rs) enforces the deadline, stream bounds, cancellation and cleanup. The shared live path consumes private streams, checks termination and model agreement, writes the file and hashes it. The owner verifies the canonical event, attempt and workspace. |
| Whether local code can run | The [store](../src/experiment/store.rs) derives review from the live assignment. It commits the proposal, evidence and pause together. A [control](../src/experiment/service/owner.rs) names the run and reviewed digest. Recovery validates the saved grant and evaluator admission rechecks it before each step. |
| What was proved | The existing [assessor](../src/experiment/evaluate.rs) checks frozen inputs. [Bundle verification](../src/experiment/bundle.rs) checks linkage and approval before offline replay. A claim never supplies an observation. |

## Add one more built-in

[Echo](../src/experiment/worker/provider/echo.rs) is a test-only third
protocol. Its fixed fixture executable returns a bare JSON object. It
has no login, model observation or usage report. The test goes through
real grant parsing, owner death, paused recovery, independent evaluation,
v5 publication and replay after removing the executable.

1. Add `src/experiment/worker/<name>.rs` and declare it in
   [worker.rs](../src/experiment/worker.rs). Define a strict operator
   table, portable settings and validation. Bind the executable selector
   by digest and version the effective policy. Keep login paths transient.
   Describe the controls and required grant in `Info`. Build a command
   directly in the private directory and decode bounded streams. Never
   spawn, persist a transcript or supply a verdict from the adapter.
2. In [worker/provider.rs](../src/experiment/worker/provider.rs) register
   the name and metadata in `Provider`, the v5 `provider` settings in
   `Runtime` (`live`, `valid`, `name`) and the typed table in `Operator`
   (`runtime`). Route login capture, command creation and decoding through
   `Launch`. The CLI value list and operator table follow the enum tags.
   The compiler checks the explicit matches. Echo lives under `provider/`
   to keep its module declaration and registrations behind `cfg(test)`.
3. Extend the [conformance suite](../src/experiment/tests/interruptions/daemon/generated/live.rs)
   and [executable double](../src/experiment/tests/interruptions/daemon/generated/provider.sh).
   Add native success and failure cases under `generated/live/`, including
   partial observations, private markers and contradictory reports. Run
   [the offline checks](investigations.md#verify-the-adapter-offline)
   before requesting any live qualification. Update the operator example
   and the qualification status in the roadmap.

One worker attempt admits at most one generation process, a private
stdin prompt, one bounded result and one Go file. Claude's `Invocation`
also provides a `Preflight` command and a predicate over its private
stdout. The manual check and the managed owner use that same code. The
owner records one intent before starting either child, supervises each
group separately and rechecks controls before dispatching the prompt.
No login result is cached or copied into evidence. Codex and Echo have
no preflight. Tool sessions and multiple files need a separate design.

## Compatibility

The optional `assignment.requirements` field is part of the effective
assignment and reaches both CLIs through the shared prompt. Older plans
omit the key entirely. Preserve their exact stdin, serialized bytes and
report when changing the common response instructions. The
[Ferret rehearsal](../examples/ferret/README.md) compares the direct and
managed Codex inputs byte for byte.

The effective plan's serialized field names and order participate in its
ID. Keep the v1 JSON and v2 supplied-input records, v3 scripted runtime tags
and v4 `runtime: "codex"` with `codex` settings intact. New Codex writes
still use v4, including the historical report and limitations. New live
workers use v5 with a runtime tag and `provider` settings. New readers
still need to know that tag and policy. Unknown tags and schemas fail
before execution. Never infer approval from a format number.

New Claude assignments bind `restricted-print-v2` to the plan ID. The
earlier `restricted-print-v1` remains readable for inspection and replay.
An operator file cannot select the old policy or use a new generation
grant to launch that earlier assignment.

[ST.1g fixtures](../src/experiment/tests/st1g.rs) pin preview identities,
a paused journal and exact publication bytes from `f220b6a`. The daemon
[protocol](../src/experiment/service/mod.rs) is now 8 for planning and
cancellation messages. Planning submissions have a 256 KiB frame limit.
Other requests keep their 64 KiB bound. A busy incompatible owner keeps
its slot. Use its original client until idle. Cross-build inspection of
supported offline evidence is possible. Resumption still requires the
original build, PATH, shell and evaluator tools.

To exercise busy handover in both directions, build the ST.1g merge commit
separately and set `THO_ST1G` to its absolute release binary path.

```sh
cargo test --locked --lib st1g
THO_ST1G="${THO_ST1G:?supply the ST.1g binary}" \
  cargo test --locked --release --test managed st1g_busy -- --ignored --nocapture
cargo test --locked --lib a_third_protocol
```
