# Adding a CLI worker

A provider answers one frozen assignment. It has no authority to approve
a candidate, choose a retry or determine the verdict. For operator commands
see [the walkthrough](investigations.md#switch-between-claude-code-and-codex).

The [research path](investigations.md#ask-for-explanations) uses one approved
Codex or Claude Code runtime for the entire campaign, including an optional
brief. Both use the same typed read-only operation and process supervisor.
The [request and reply contracts](../src/experiment/investigation/research/)
are specific to a supplied implementation. The worker receives public
observations and returns data. The [owner](../src/experiment/store/research.rs)
commits the reply and derived test together. An opt-in
[challenge](investigations.md#challenge-the-survivor) uses a fresh process
and the [v2 response schema](../src/experiment/investigation/research/challenge.schema.json)
for each turn. The owner rebuilds the public history and retains the
previous predictions. A provider cannot choose a probe or initiate more
work. The generation rules below still apply to assignments that ask for code.

## Campaign dispatch and recovery

The [owner](../src/experiment/worker/research/campaign.rs) commits one
intent for each research or synthesis request. Codex starts directly under
the run lock. Claude Code starts a private subscription check in a separate
empty workspace with no prompt. The lock is free while that check runs.
After confirmation the owner reacquires it, checks its home, database and
exact outstanding request against the current journal, and requires the
approved plan, grant and an open run. It re-reads the selected settings,
checks the executable and login context and enforces both the original
deadline and the brief's shorter limit. It holds the lock through model
spawn and releases it before waiting. Neither phase adds a second attempt.

The [private grant](../src/experiment/definition/research.rs) resolves the
selector on the submitting PATH and pins the absolute command. The
checked journal retains a digest covering the profile, grant, resolved
installation and login context. It excludes the private values themselves.
A renewed grant must match. Directory identities and launch variables
identify the selected context. They cannot prove which human owns the
subscription or prevent an external change after the check. The operator
must trust the host, executable, settings and account.

Only a settled checked completion records `delivery`. A check can fail to
start or leave login unconfirmed. After confirmation the owner may withhold
the prompt for a pause, cancellation, expiry or changed authority. A model
launch failure is separate from a started process, including one that then
reports authentication failure. The record keeps bounded dispositions,
reported counts, observed model and any CLI estimate. Billed cost stays
unknown. Raw login output and native diagnostics never enter the bundle.
An outstanding intent blocks reuse, including after a crash between check
and spawn. See [record compatibility](#investigation-records-and-recovery)
and the [offline comparison](../examples/cache-challenge/README.md#compare-both-providers).

## Planning from a draft

These sections describe the shared library, owner and recorded formats.
Use the [question guide](questions.md#where-the-old-actions-went) for
available desktop actions, read-only history commands and pending work.
The [offline tests](../examples/planning/) exercise the other decisions
through the library test executable.

[Planning](questions.md#choose-agents) and review use the same
[read-only workspace](../src/experiment/worker/research.rs). Each role
supplies a request and schema. The registered adapter constructs a native
invocation and decodes the bounded final message. The role validates that
message independently. Each turn starts fresh, even for identical profiles.

- **Codex** uses ephemeral read-only exec and JSONL. It ignores user
  config, rules and project instructions, and disables shell, hooks,
  subagents, plugins, apps and web search. A profile may specify
  `options.reasoning_effort` as `low`, `medium` or `high`.
- **Claude Code** uses restricted print mode, disabled tools and hooks,
  a full model ID, a structured JSON result and no session persistence.
  A profile may specify `options.effort` for a
  [confirmed model](questions.md#choose-a-model-option). It adds one
  `--effort` pair to the model command and nothing to the login check.
  Its [subscription check](../src/experiment/worker/claude/auth.rs) runs
  before each Claude model call, with no prompt. The owner waits outside
  the cancellation lock and checks the grant again before sending stdin.
  Only the outcome of the check enters planning history. No login output
  is retained. Checks consume the same deadline and count separately
  from model calls. A failed check, timeout or cancellation ends the attempt.

Both adapters use a fresh working directory, restricted environment and
private input stream. The CLI controls depend on the executable, declared
version and trusted host. They provide no independent host or network
isolation. The offline rehearsals use doubles for both CLIs.

The [settings editor](../src/experiment/definition/agents.rs) reads one
strict operator file, resolves names, checks options and previews changes
without a terminal or database. [Private updates](../src/experiment/definition/agents/edit.rs)
preserve unrelated tables and comments. They are [published](../src/experiment/definition/agents/file.rs)
by comparing the previewed file under a lock on that file, then replacing
it atomically. A missing file is created without replacing one that
appeared meanwhile. Identical bytes are never written, because running
work is bound to them. [Draft settings](../src/experiment/definition/agents/storage.rs)
have their own revision and a short write transaction. A draft can pin
profiles independently of defaults. Saving preferences never changes a
plan, assessment or receipt. If a crash interrupts an update to both
stores, inspect each before repeating it. The file and SQLite transaction
have separate commit points.

A draft's selection keeps only the profiles it uses. The [shared setup editor](../src/experiment/definition/agents/setup.rs)
therefore edits the complete catalog, checks it as a whole and lists each
change with everything that shares the entry. Discovery reads file metadata
and starts no process. For a new adapter, supply its CLI name, the version
and model help and their checks in its [`Info`](../src/experiment/worker/provider.rs).
Setup then offers it without further changes.

[Pools, ratings and descriptions](../src/experiment/definition/agents/pools.rs)
extend that same editor. A profile stays
portable. Its rating and description are a private note beside it, matched
by name, provider, model and options on every read. Replacing a profile
drops its old note. Neither field reaches a provider or decides eligibility.

A `planning-v2` grant binds exactly one preview, including the draft
revision, brief, snapshot, each [recipient](../src/experiment/planning/settings.rs),
operator file digest, transient launch context, maximum call count and
total deadline. The owner checks the submitted launches against the
exact selected names, providers, models, options and draft settings at
admission and again before dispatch. The preview resolves the configured
executable against the client's PATH. Both the subscription check and
model command use that absolute path. The owner checks the file's device,
inode, size and change time again before sending the prompt. A changed
installation needs a fresh preview. These checks rely on a trusted host
and do not attest to the binary's contents or its interpreter.

With an inventory the grant covers selection,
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
failure, the requested profile, provider, model, any observed model,
usage and cost estimate, and hashes of stdin and schema. It keeps native diagnostics out of the record.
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
| `planning-v2` | 3 with inventory, 2 otherwise | Select if applicable, propose, then review a new current plan. Selection and proposal stdin and responses stay v1. |
| [`review-ask-v1`](../src/experiment/planning/review/ask.schema.json) | 1 | Answer a question with one to eight checked citations or an explicit unknown. No design or assessment change. |
| [`review-change-v2`](../src/experiment/planning/review/change.schema.json) | 2 | Correct the design, then review only a different validated replacement. The correction response stays v1. |
| [`methodology-v1`](../src/experiment/planning/review/methodology.schema.json) | 1 | Explicitly request a missing assessment without revising the plan. |
| [`perspectives-v1`](../src/experiment/planning/review/perspectives/answer.schema.json) ([without excerpts](../src/experiment/planning/review/perspectives/brief.schema.json)) | One per selected agent, at most 8 | Ask a [research pool](#ask-independent-agents) one question concurrently. No plan, assessment or approval change. |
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
runs in a fresh process and workspace with the selected reviewer profile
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
again. The check applies regardless of the frozen review preference. Permission and budget for execution can still be open.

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
operation and inherits only the review portion of the grant. Replay
checks that the profile, runtime, launch binding, owner, build and deadline
match and that it immediately follows the saved plan or correction. No client must stay connected.
A stop before intent leaves a provisional plan. After intent a lost
settlement requires [human accounting](questions.md#account-for-a-lost-call).
A failed, late, cancelled or superseded response never supplies a decision.
A current plan with no usable assessment can receive a separately
confirmed review-only grant. Neither recovery nor inspection retries a call.

**Storage and handoff.** Service protocol 11 and draft format 5 kept
older writers from bypassing the review requirement. Protocol 12 and
format 6 added perspectives rounds. Protocol 13 and format 7 introduced
evaluator preparations. Format 8 tracks the active preparation separately
so losing its row cannot free the slot. A busy format 7 home can still
settle its attempt before upgrading. Format 9 keeps a qualification hold
visible to a successor after service loss. Protocol 18 and older owners
refuse a format 9 home. Protocol 20 adds correction requests and experiment
confirmations. The first evaluator acceptance or experiment reservation
advances the journal to format 10, which protocol 19 owners refuse.
Protocol 21 adds the shorter-poll setup and the revised sample test.
The first shorter-poll review or new measurement grant writes format 11
atomically. Protocol 20 owners refuse that home. Reading a historical
qualification or cancelling a preview keeps its format. Run formats are
unchanged.
New proposals use planning record v2 and new review events
use v2. Original planning and review v1 bytes and identities still replay.
Old `codex-planning-v1` and `codex-review-change-v1` grants have no reviewer
allowance. Protocol 10 introduced the displayed approval guard and format
4 the latest-request reference. Upgrades wait for an idle write, so busy
protocol 8, 9, 10, 11 and 12 owners can settle in formats 2, 3, 4, 5 and 6
respectively.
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
lookup. It returns the exact plan with
constraints and outstanding permissions, source, assessment, decision and evaluator
review requirement, or why it is unavailable. Approval settles only the
design. There is no campaign approval or execution in this path.
Evaluator generation has [its own grant](#prepare-an-evaluator).

**A consumer must not act on that lookup alone.** A
withdrawal, a draft edit or a newer request can land between the lookup
and the consumer's own commit. Whatever admits later work must:

1. Derive the review again inside the immediate transaction on
   `drafts.sqlite3` that records its own intent.
2. Refuse unless `handoff()` still returns the same source, revision,
   plan SHA-256, assessment call ID and SHA-256, and decision ID and
   SHA-256 that the person saw in the preview.
3. Record all those identities in the intent. Carry the exact constraints,
   open permissions and evaluator review requirement forward unchanged.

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

## Prepare an evaluator

[Evaluator preparation](questions.md#prepare-an-evaluator-draft) is the first consumer of
that handoff. One grant covers one call to the draft's planner in a fresh
process. It covers no reviewer, retry or fallback. Inspection shows the
exact serialized stdin and response schema with their SHA-256 digests.
A recipient change invalidates the preview.

**Selection.** Authoring and [the checks view](questions.md#inspect-evaluator-checks)
share [one lookup](../src/experiment/reviewed_controls.rs) by SHA-256 of
the compact approved plan content. The revision digest separately covers
its proposal, parent and corrections. Only two exact plans match today.

| Approved content | Grant | Named checks | Independently held cases |
| --- | --- | ---: | ---: |
| [Sweep #92](../examples/evaluator-controls/sweep/public/) | `evaluator-author-v2` | 13 | 17 |
| [List reversal](../examples/evaluator-controls/reversal/public/) | `evaluator-author-v2` | 3 | 5 |
| Anything else | `evaluator-author-v1` | No reviewed interface | None selected |

**Input.** The [request](../src/experiment/planning/review/evaluator/contract.rs)
holds the frozen brief, selected excerpts, approved plan and revision with
its applied corrections, the critique's `limits` text, a list of plan
references to account for and fixed instructions. The verdict, findings,
discussion, profile settings and approval decision have no field in it.
Private notes, other agents' answers, unselected files and the checkout
stay out. The host supplies no case IDs, records, answers, explanations,
fixture programs, suite digests or simulator data. The guides include
public examples. These limits describe disclosure by the host. The
repository itself is public.

For a match, request v2 adds `public_contract`. Its `declaration` and
`guide` decode to the original UTF-8 bytes of `contract.json` and
`contract.md`, including whitespace. Both declarations are version 1.
The binary embeds both pairs and checks their SHA-256 pins. Missing,
inconsistent or unsupported material for a recognized plan stops
preparation before consent or login. It cannot select generic v1.

The `format` is `quantities_v1`. The proposed program reads one version 1
observation record on stdin and writes a version 1 checks object on
stdout. Every named check reports `holds`, `fails` or `blocked` and cites
each observation in scope once. For Sweep, a check that holds or fails
reports each declared quantity in a per-check array of
`{name, value, unit}` objects with integer values. Blocked checks report
no quantities. The guide specifies missing data and collector duties.

The full serialized request including JSON escapes must fit 192 KiB.
Overflow stops before consent and nothing is shortened. Limits remain
64 KiB per output stream, 32 KiB per accepted reply and the lower of
300 seconds or the operator ceiling.

**Reply.** Strict version 1 JSON is either an `evaluator` or an `inability`.
An evaluator carries one Go source as text, its proposed checks and claims,
expected inputs with units, missing-data handling and a coverage list. Each
comparison's `hold_fixed`, `measure` and `correctness`, plus `plan.stop`,
must map to existing source lines or a named duty of the experiment owner.
Several coverage entries can name the same reference. For example, a
measurement may need both an owner duty and a source check. Unknown,
duplicate or missing JSON fields, unknown or missing plan references,
impossible line ranges and hidden control characters are refused. A
verdict, compatibility flag or digest has no place in the
[response schema](../src/experiment/planning/review/evaluator/evaluator.schema.json).
This establishes shape only. No type here converts a draft into something
a launcher, compiler or project accepts.

**Admission.** One immediate transaction on `drafts.sqlite3` loads the
review, derives `handoff()` and compares it with the preview. It checks the
preparation history, the shared slot, current disclosure rules, the profile,
limits and every digest, then saves the held intent. The
[basis](../src/experiment/planning/review/evaluator/basis.rs) records the
full source, revision and plan SHA-256, assessment and decision IDs and
digests, and the effective evaluator review requirement.

The owner independently selects the public material and rebuilds the
request, settings and next preparation number. The v2 binding records
the name, contract version, check count, plan content, declaration and
guide digests, and format. For new v1 and v2 requests, the preparation ID is
`prepare-` followed by the first 32 hex digits of SHA-256 over compact
JSON `[basis, number, stdin_sha256, schema_sha256, settings, binding]`
with `null` here for an unmatched plan. The grant hashes `[basis, inputs]`.
The owner compares all terms including the ID, version and grant before
claiming the slot. It never changes a confirmed preview to another version.
Preparation alone leaves format 8 unchanged. The first separately admitted
isolated qualification needs format 9.

**Where delivery becomes uncertain.** The
[owner's last act](../src/experiment/planning/review/evaluator/dispatch.rs)
before a prompt can leave is another immediate transaction. It derives
`handoff()` and rechecks the preparation history, frozen request and schema,
settings, cancellation and deadline, then saves `sent_ms`. SQLite orders
it against a withdrawal, draft edit or newer request, which use the same
database.

| The approval ends | Result |
| --- | --- |
| Before that transaction | Nothing is sent. Codex has not started. A Claude Code login check may have run without the prompt. The attempt is not billed. |
| After it | The prompt may have been delivered. The owner requests cancellation within about a second and records a possible charge. |

Codex receives the prompt when it launches, so for Codex this transaction
comes before launch. For Claude Code it follows the login check. Settlement
checks the frozen request and history and derives `handoff()` once more.
The owner signals cancellation as soon as it sees a lost approval or
damaged history, even if it cannot save that observation. A late reply stays in history and never
becomes current.

**Status is derived on every read.** A draft is current only while
`handoff()` returns the decision ID and SHA-256 in its basis. A new decision
on identical plan bytes has another ID, so an old draft can never match
again. Questions and perspective rounds leave the decision intact.

**Replay.** `source_sha256` covers the decoded source bytes alone.
`submission_sha256` covers compact UTF-8 JSON in declared order. Version 2
uses `[2, basis, inputs, grant, attempt]`, including the public binding
in `inputs` and the raw reply in the attempt. Version 1 keeps
`[1, basis, inputs, grant, attempt]`, its original ID, instructions,
field order, schema and grant, with no binding field.

Reading uses the saved version and retrieves the original immutable
public files by verified identity, independently of today's selection.
It reconstructs the serialized request, validates the retained reply
and compares the digests. `tho history PROPOSAL_ID preparations` lists the attempts and
distinguishes unsent requests, possible delivery, replies and counted
drafts. `preparations N` includes the exact input and schema.
Inconsistent versions and missing originals stop verification. No other
decoder is tried. A separate head names the newest preparation.
If a row, link or head disagrees, preparation stops for that
plan and nothing older stands in. The plan and its approval stay readable.

**Recovery.** The [slot record](../src/experiment/planning/review/evaluator/journal/slot.rs)
binds the active preparation ID, draft ID and digest in the same transaction
as each checkpoint. A missing or inconsistent active record blocks the
slot. A damaged history head alone still permits [accounting](questions.md#account-for-a-lost-call)
for an independently verified attempt. Accounting leaves the damaged
history untouched. A lost owner before the first attempt owes nothing.
A client that disconnects changes nothing.

### Generate a contract and propose controls

[Check design](questions.md#design-checks-for-a-new-question) uses
the same lookup and transaction boundaries. A reviewed match takes the
one-call route above. A broken match stops there. Without a match,
the following grant purposes use request and preparation version 3.
The legacy encodings remain unchanged. No grant here authorizes a
subsequent stage, independent validation or execution.

| Purpose | Recipient | Authorized disclosure and return |
| --- | --- | --- |
| `evaluation-design-v1` | Planner | Approved basis only. Propose a data-only interface or identify a missing fact. |
| `evaluation-authors-v1` | Planner and methodology reviewer | Two fresh processes receive that basis and the same checked public bytes. One proposes Go source. The other proposes private cases and expected answers. |
| `evaluation-evaluator-retry-v1` | Selected planner | Only the missing evaluator assignment, with its original public inputs. |
| `evaluation-controls-retry-v1` | Selected reviewer | Only the missing control assignment, with its original public inputs. |

**Disclosure.** The approved basis sent to each agent consists of the
brief, selected excerpts, approved plan and revision, applied corrections,
methodology limits and exact references. Each assignment adds its own
instructions and schema. Only the authors get `public_contract`.
Neither receives raw designer messages, any earlier attempts, peer
replies, verdicts or private comparison data. The evaluator author
receives no hidden observations, expectations or reasons. The control
author receives no source, mapping or claims from the evaluator author.
The reviewer profile here **authors** controls. Nobody validates their
answers in this step.

The host starts separate sessions in fresh read-only workspaces even
for a shared profile, and warns when models coincide. A one-call retry
compares the new recipient with the recorded model of the successful
sibling, even if its old profile is no longer available. This limits what
the host shares. It cannot prevent correlated mistakes or guarantee
provider isolation. The operator sees the profile, model, options, cost
rating and any prompt-free login check for each recipient. A rating is
no monetary cap. Inspection shows the exact stdin and schema for each
call. Changing the recipient requires a fresh preview.

**Contract.** The [designer schema](../src/experiment/planning/review/evaluator/generated/design.schema.json)
accepts a version 1 response. The [host](../src/experiment/planning/review/evaluator/generated/design.rs)
checks 1–32 unique fields beside `id`, with signed integer, boolean,
text or homogeneous list types. Required fields occur on every row.
Missing optional values remain absent. Each field has a unit and a
missing-data rule. Field and quantity units use at most 64 UTF-8 bytes
on one line, without tabs. The 1–32 checks describe dependencies, all three
states, citations and up to 16 integer quantities with units. Dependencies
must resolve without cycles. Each comparison's `hold_fixed`, `measure`
and `correctness` and the plan's `stop` need at least one check or
collector duty. The guide includes limits on inference. These checks
cannot establish that the prose is true or adequate.

The host renders the version 1 declaration and guide as deterministic
JSON strings, chooses `quantities_v1` and verifies the declaration with
the existing parser. The investigation-local binding records
`origin = generated`, its own version, the designer preparation ID and
submission SHA-256, plan content SHA-256, declaration and guide SHA-256s
and format. This never adds to the reviewed registry. The second preview
shows the public files before the two-call decision.

**Admission and recovery.** The owner rederives the approval, review head,
prior preparation digest, settings and selection revision, ratings, ceilings,
parallelism, contract binding and each role's stdin and schema digests.
The generated preparation ID uses the same prefix and truncation as v2
over `[3, basis, number, stdin_sha256, schema_sha256, settings, generated]`.
The second request and schema digests are in `generated.second`. The
grant covers `[basis, inputs]`. A single immediate transaction admits all
assignments or none and claims the shared slot. The owner freezes both
requests before either launch. It uses the lower of the selected pool's
saved and local parallelism, up to two. Without a pool the calls run
serially. Both share one deadline, the lower of 300 seconds and the
operator ceiling. Each has 192 KiB of serialized stdin, 64 KiB per
output stream and 32 KiB per accepted reply. Overflow refuses the
request or reply in full.

The owner checks authority, history, assignments and time again before
disclosure, including after a private login check, and at settlement.
Waiting to acquire the journal writer and verify the approval consumes
the same deadline. No transaction spans a provider wait. Cancellation,
expiry or owner loss stops queued work.

A collection failure signals uncertain cleanup without waiting for the
dispatch lock. The owner checks this signal before recording possible
delivery and again after commit. A direct prompt stays local while the
worker serializes it, writes the private input file and rewinds it. The
worker checks cleanup once more under the lock immediately before handing
the command to the launcher. A checked provider has a separate gate after
its prompt-free login. From either handoff the prompt may have left.
A sibling that already received its prompt can still finish.

If the gate refuses launch, a saved launch-failure receipt establishes
that the prompt was unsent even with a delivery marker. If saving the
receipt fails, the owner closes both gates before releasing the lock.
The marker alone still counts as a possible charge on replay.
The owner reconciles unsent reservations after a failed send or
cancellation checkpoint. An unaccounted attempt keeps the slot.
A late reply or possible charge stays visible. A refused sibling leaves a
counted result intact. After settlement and any accounting, one missing
role can receive a fresh grant. Changing its recipient requires a separate
decision. Nothing automatically retries or switches providers.
Withdrawal, a newer proposal, edits and replacement approval retire
dependent work even when the plan text matches.

The `Work` line in `tho history PROPOSAL_ID checks` counts possible deliveries in the
verified preparation history for that approval, through the selected
preparation. A generic author request that returned an inability still counts.
Unsent prompts, login checks and other approvals do not. The billed amount
remains unknown.

**Private replay.** The [journal](../src/experiment/planning/review/evaluator/journal.rs)
retains each raw reply, observation, validation and receipt. Its
independent head and active-slot checks still apply. The preparation ID
binds admission, before any result is known. When the slot is released,
the same transaction also records the final body digest separately in
`preparation_outcomes`, created on the first v3 settlement. Replacing
a terminal row with a self-consistent cancellation cannot reopen a
counted assignment. These local integrity checks assume a trusted private
home. They cannot detect a coordinated rewrite of all copies. The first attempt,
including its role-specific inputs, uses the submission hash above with
version 3. Each completed attempt also has a digest over
`[grant, owner, build, index, attempt]`. Offline replay checks the
verified prefix, re-renders the public files, reconstructs both requests
and schemas and repeats structural validation. It never consults current
provider settings to reconstruct evidence. A missing newest record or
broken link leaves only numbered reads of verified history.

**Proposed controls · independent validation pending.** Claude Code
receives the [fixed control schema](../src/experiment/planning/review/evaluator/generated/controls.schema.json)
in its arguments. The field dictionary travels only in private stdin.
The control author puts the complete v1 cases document in the `suite`
string. The 32 KiB ceiling includes JSON escaping. The
[control reader](../src/experiment/planning/review/evaluator/generated/cases.rs)
passes that original case JSON through `Suite` and the existing expected
answer parser, then checks 3–16 cases against the frozen field dictionary
and exact approved quotes. The 1–128 observations per case have unique IDs.
Lists hold at most 1,024 values. Each observation text value uses at
most 1,024 UTF-8 bytes, including values within lists. Invalid cases are
never dropped or repaired. A wrong claim can still fit the contract. Neither the registry
nor the test-only simulation accepts generated proposals.

`tho history PROPOSAL_ID controls` displays the private reply explicitly.
`tho history PROPOSAL_ID blind` reconstructs only the approved requirements, exact
public files and synthetic records. Sorting by serialized input alone
assigns neutral handles. The private handle-to-case mapping and digest
of the blind bytes stay in the journal. Labels, targets, reasons,
expectations, source, transcripts and answer-dependent digests stay
outside that input. Reading the projection costs nothing before or after
a review.

### Derive answers from blind observations

**Local gate.** [Independent validation](questions.md#review-proposed-controls)
uses the current approval, frozen design and successful control attempt
in verified history. It works after a control-only replacement. Missing,
withdrawn, superseded, damaged or unsettled work cannot authorize a call.
The [decision function](../src/experiment/planning/review/evaluator/generated/validation/compare.rs)
compares exact canonical inputs under that contract, preserving row and list
order, types, IDs and missing fields. It checks for contradictory answers
first and holds the entire suite if it finds any. Equivalent duplicates
keep every handle and count once for coverage. Each distinct input can
support only one of the
[required categories](../src/experiment/planning/review/evaluator/generated/validation/coverage.rs).
Fewer than three distinct inputs cause a local hold before profile selection,
confirmation or login. Three distinct inputs alone do not establish
coverage. Only the reviewer assigns categories.

The owner checks this minimum again before admitting a new grant. Replay
verifies earlier v4 grants under their original rules, keeping each result,
receipt and possible charge. An incomplete review of an undersized suite
stays in the history and cannot authorize another attempt.

**One disclosure.** `evaluation-control-review-v1` grants one independent
reviewer call, in a fresh read-only workspace and session, with the same
delivery guards as the authors. The preview expires after five minutes.
The budget runs from admission for at most 300 seconds or the shorter
operator ceiling. A Claude Code subscription check receives no prompt.
The owner rechecks settings, authority, history and deadline before
launch, after prompt staging, after login and at settlement. No provider
wait holds a transaction. Unavailable recipients never trigger a fallback.

The v4 request contains only its version, `control_reviewer` role, fixed
instructions and the v1 blind projection. The
[fixed reply schema](../src/experiment/planning/review/evaluator/generated/validation/reply.schema.json)
and arguments contain no dynamic field names or cases. The 192 KiB stdin,
64 KiB per output stream and 32 KiB escaped reply limits apply to the whole
suite. Even a minimal complete answer must fit. The preview checks an
optimistic lower bound using short legal spellings and one location per
check. A preview cannot guarantee a full explanation will fit. Oversize
input or output is refused in full. Nothing splits or trims the suite.

**Private identity.** The preparation ID uses the v3 formula with version
4. The generated terms bind the verified predecessor and review head,
frozen interface, agent settings, budget and a
[private association](../src/experiment/planning/review/evaluator/generated/validation/authority.rs)
with the control preparation, attempt index, receipt, raw suite, mapping,
blind digest, model overlap, issue time and comparison rule version.
Changing one proposed answer can preserve the entire disclosure. Its
original grant and comparison cannot transfer to the changed proposal.

**Receipt first.** The [admission reader](../src/experiment/planning/review/evaluator/generated/validation/admission.rs)
sees the blind data alone. A v1 reply gives every handle and every check
once. It cites observations, reports `holds`, `fails` or `blocked` and
supplies all declared signed integer quantities in their exact units,
or none when blocked. Each check needs a concise reason, approved paths
from its `covers` list and locations in cited rows. Position zero means
the whole field. Positive positions index list elements starting at one.
An explicit `hint`, `clarification` or `inability` instead names an approved
path and gives a reason. The owner commits the bounded raw reply when
available, admitted answers or refusal, runtime, model, usage, timing
and receipt. No partial answers count. No reviewer sees the comparison.

**Offline decision.** After settlement the host joins the verified
mapping locally. It keeps all differences, including those on non-target
checks. Rule v1 orders them by state, quantity map, then citation set.
Within each kind it uses canonical byte length, handle, check and peer.
The reviewer classifies the whole input as ordinary, a counterexample
or ambiguous or missing evidence. A prerequisite can hold in a
counterexample. [Coverage](../src/experiment/planning/review/evaluator/generated/validation/coverage.rs)
requires support across distinct inputs for each category on each
check and each check-linked reference. The host verifies guide links and
cited values. Collector-only duties stay open. It cannot establish that
the reviewer understood the domain or that a guide contains no hints.

Owner loss after the receipt leaves a local calculation. Before receipt a
delivery marker keeps a possible charge until accounted for, and the
charge remains in the recorded total afterward. `Work` counts reviews
separately from authoring under the same approval. Numbered reads stop
at their selected preparation. Replay requires only the binary and private
database. The [release regression](../examples/planning/test_validation.py)
exercises both receipt boundaries and reopens damaged copies as well.

### Assign a reviewed suite locally

Maintainers review each plan, public interface and independently fixed
case set together. Separate pins cover [catalog v1](../src/experiment/reviewed_controls/catalog-v1.sha256)
for Sweep profiling and reversal and [catalog v2](../src/experiment/reviewed_controls/catalog-v2.sha256)
for shorter polls. The [offline packager](../examples/evaluator-controls/catalog.py)
copies only plan, declaration, guide and withheld case bytes, plus format,
version and rule. A [separate test](../src/experiment/reviewed_controls/catalog.rs)
reconstructs those bytes from the original reviewed file and suite pins.
Changing an answer requires a reviewed policy change. The build never
generates its own trust anchor.

Only the [assignment step](questions.md#assign-reviewed-checks) reads
`checks-v1.json` or `checks-v2.json` from the private home. The interface
selects exactly one catalog. It takes a single bounded snapshot
of a regular file (128 KiB maximum) before opening a write transaction.
The whole checksum must match before parsing. Every included plan,
declaration, guide, version and response format must match the
[registry](../src/experiment/reviewed_controls.rs). The [suite reader](../src/experiment/controls/suite.rs)
checks the plan references, records, answers, units and citations. The
host binds each case ID to its input and answer digests. The agent's claims,
program identity and potential scores play no part in selection.

1. The [local decision](../src/experiment/planning/review/evaluator/assignment.rs)
   starts from the reviewed screen. Under `BEGIN IMMEDIATE`, reload the
   proposal and preparation history, rederive `handoff()` and require the
   identical latest, settled, timely v2 submission and original interface.
   A replacement in another window stops the action. Assignment takes no
   execution slot and changes no existing grant, attempt or charge.
2. The ID is `assignment-` plus SHA-256 of compact JSON in declared order.
   Policy v1 binds the complete approval basis, constraints, open permissions,
   preparation ID, number and digest, author grant, request, schema, recorded
   interface and both draft digests. The plan-content digest in the interface
   differs from the revision digest in the basis. The submission digest
   includes the attempt and full reply. The selected catalog entry, suite,
   mapping, comparison rule and catalog version and checksum complete the
   decision. Order, budget, runner and future attempts belong to a later grant.
3. One [SQLite transaction](../src/experiment/planning/review/evaluator/assignment/storage.rs)
   saves each verified catalog version once, the decision and an independent
   link. The published v1 assignment keeps its identity alongside v2.
   These additive tables appear only on a successful first assignment.
   A new proposal reuses that copy only after the same bounded read and
   an exact comparison with the verified external snapshot. Assignment
   preserves the existing format and all original rows. Concurrent identical requests
   converge. A lost acknowledgment can be retried without the external file.
4. Reads reconstruct the decision from the retained bytes and verified
   records. Decisions share the preparation journal's 1 MiB record limit.
   A withdrawn or replaced approval stays historical. An incompatible
   policy blocks new assignments and current use of older ones. A broken
   binding blocks current use. Reopening cannot issue a decision or restore
   missing evidence. The private database and release are trusted locally.
   Checks detect inconsistent evidence, but cannot authenticate a coordinated
   rewrite or detect rollback of the whole store.

The release and author inputs exclude private cases, answers, individual
file and suite digests, program rosters and simulation receipts. Treat the
database as private. The [example data](../examples/evaluator-controls/)
is in the repository, so this disclosure boundary cannot establish a
model's prior ignorance. Other plans keep their generated proposals,
including disagreements and corroboration. They receive no assignment.

### Size a complete reply

The [checks view](questions.md#assign-reviewed-checks) shows the largest
reply required by **one trial** of the current verified assignment. The
[compact-json-lf-v1 rule](../src/experiment/controls/contract/sizing.rs)
counts compact UTF-8 JSON with `serde_json` escaping and one final LF.
It takes the validated `quantities_v1` declaration and each input's distinct
observation IDs. It needs no program, case names, replies or answer key.
The derived aggregate stays outside the catalog and assignment v1 bytes.

Count the version, array, every check once, field names and punctuation.
For each check reserve all IDs from that input, even if citing all of them
would be wrong. Compare `blocked` with an explicit empty `quantities` array
against `holds` or `fails` with every declared name, exact unit and a
20-byte signed integer (`i64::MIN`). Take the wider legal choice. Without
observations only `blocked` with empty citations is possible. The counter
measures the citation list once per input and adds its contents to each
check with checked arithmetic. It takes the largest complete reply across
inputs. An unsupported format or unavailable size blocks a new preview.

| Reviewed assignment | Checks / trials | Names only | Compact matching examples without LF | Largest complete reply with LF | Spare at 4,096 B |
| --- | ---: | ---: | ---: | ---: | ---: |
| Sweep #92 | 13 / 17 | 434 B | 1,222–1,490 B | **1,983 B** | 2,113 B |
| List reversal | 3 / 5 | 109 B | 229–244 B | **293 B** | 3,803 B |

The [independent test](../src/experiment/controls/tests/sizing.rs) writes a
full reply for each of the 22 inputs and passes its bytes to the ordinary
reader. Two Sweep replies reach 1,983 B. Four reversal replies reach 293 B.
Matching examples are measured separately. Every matching reversal example
fits 256 B, yet that allowance can hide a structurally valid wrong answer.
Other whitespace or escape spellings can cost more. Actual stdout counts
before parsing. Build output, stderr, scratch and the encoded receipt have
separate limits.

### Simulate qualification offline

**SIMULATION ONLY.** Script selection, source rosters and simulated
capability live in tests. The [shared host](../src/experiment/planning/review/evaluator/qualification.rs)
must obtain the same [verified assignment](../src/experiment/planning/review/evaluator/assignment/eligibility.rs)
as the released reader. It can match a script to a known source, choose
dispatch order and supply a simulation capability. It cannot supply a suite
or approve the binding. Removing or substituting the decision blocks both
preview and admission. Earlier spent grants, including v1 and v2, retain their
recorded evidence and cannot be spent again. Even 4/4 generated agreement
remains a proposal.

With the locked crates cached, run from the repository root. These check
the independently serialized replies, simulated grants and recovery, and
the separate historical Sweep observations.

```sh
cargo test --locked --offline --lib controls::tests::sizing -- --nocapture
cargo test --locked --offline --lib evaluator::tests::qualification -- --nocapture --test-threads 1
cargo test --locked --offline --lib sweep_stdout -- --nocapture
```

| SIMULATION ONLY · one grant per row and order | Matched | Logical dispatches | After two cold reads |
| --- | ---: | ---: | ---: |
| Sweep `corrected` | 17/17 | 1 build + 17 trials | 18 total |
| Sweep `last_row_wins` | 15/17 | 1 build + 17 trials | 18 total |
| Reversal `corrected` | 5/5 | 1 build + 5 trials | 6 total |
| Reversal `endpoints_only` | 4/5 | 1 build + 5 trials | 6 total |

The two dispatch orders use separate approvals and fresh attempt IDs.
Together the eight simulated grants record 96 logical dispatches.
Two cold reads add zero.
[The Sweep example](../examples/planning/evaluator-92/#the-lost-scan)
shows both wrong replies. In reversal, `[1,2,3,4]` became `[4,2,3,1]`.
The middle stayed put. The endpoints-only reply says `reversal_valid`
holds where it must fail. A full match covers only the supplied replies
on those inputs. Nothing here qualifies a program, waives review or
authorizes an experiment.

**SIMULATION ONLY · stdout boundaries.** The [preflight](../src/experiment/planning/review/evaluator/tests/qualification/stdout.rs)
refuses Sweep at 256, 433, 434, 1,490 and 1,982 B, and reversal at 256
and 292 B. Each refusal reports the requirement, effective cap and shortfall.
There are zero offers, grants, reservations, intents or dispatches. The
database and slot stay unchanged. The effective cap is the smaller of run
stdout and the [65,536-byte stream ceiling](../src/experiment/execution/record.rs).
The 4,096 B simulation allows at most 69,632 B across 17 Sweep trials
or 20,480 B across five reversal trials. No trial can borrow unused bytes.

The [boundary exercises](../src/experiment/planning/review/evaluator/tests/qualification/stdout/boundary.rs)
use five separate grants per suite. Their **10 grants and 120 logical
dispatches** are additional to the baseline above. Each outcome survives
two cold reads with no new work.

| SIMULATION ONLY · final stream or witness | Reopened evidence |
| --- | --- |
| Largest compact replies at exactly 1,983 or 293 B | All parse. Both suites fail on content. |
| Matching reply padded with spaces to 4,096 B | Complete and matched. |
| Same reply with a further space retained | 4,097 B fails record validation. Rejected receipt retained, effect unresolved, slot held. |
| Same extra byte, output limit reported with 4,096 B retained | The matching prefix is truncated. The trial and otherwise matching suite are incomplete. |
| Same truncation after a decisive mismatch | Trial incomplete. The earlier failure still decides the suite. |

1. **Preview.** The person sees the constraints, open permissions, review
   requirement, whole-phase limits, sizing rule, required and effective
   bytes per trial and maximum work. Inspection shows
   all [terms](../src/experiment/planning/review/evaluator/qualification/terms.rs)
   without spending a grant. The test client can discard the preview or
   confirm it once. Confirmation binds the `simulated-qualification-v3`
   terms including the assignment ID. The original preview digest stays
   separate from the saved record.
   The 10,000 ms simulation deadline includes waiting for consent. No
   transaction spans a decision or dispatch.
2. **Admit.** In one immediate transaction on the disposable
   `drafts.sqlite3`, the [owner](../src/experiment/planning/review/evaluator/qualification/owner.rs)
   reloads the journal and rederives `handoff()`. It compares proposal,
   revision, plan content, assessment, decision, preparation, author grant,
   request, schema, complete submission and source identities. It rebuilds
   the assignment ID, suite, comparison rule and manifest, including the
   attempt IDs and runner pins. The owner recomputes the bound from the
   verified assignment. A changed limit invalidates consent even if
   both limits fit. Each earlier grant for this preparation
   must still link to its predecessor and verify against its own receipts.
   Target, capability, shared slot, clock and cancellation must still agree.
   Consumption, owner, slot, budget, manifest and every reservation commit together.
   The grant allows zero retries, model calls and project operations.
3. **Dispatch.** Each intent commits before the double sees its execution
   metadata and assigned input. The host derives the next request from
   the recorded prefix. Every trial uses the same simulated build artifact.
   For a clean exit, the host compares elapsed time and any reported CPU
   time and peak memory with the phase limits. Missing counters stay unknown.
   Only the host knows the cases, expected answers and verdict. Withdrawal
   before intent prevents dispatch. After intent the host retains the
   receipt and charge, stops and withholds the verdict. It rechecks
   authority again before publishing. A timeout leaves incomplete evidence
   unless a clean mismatch already established failure.
4. **Recover.** A disconnected client or lost acknowledgment cannot renew
   the grant. A successor with the home lock verifies the recorded attempts
   before marking unfinished ownership lost. A missing, rejected or foreign
   receipt, unknown cleanup or an unexpected bundle keeps the slot held.
   The [reader](../src/experiment/planning/review/evaluator/qualification/replay.rs)
   needs the private copy and both IDs. It checks the frozen manifest and
   settlement digest, rebuilds bundle v2 from execution records v1 and
   recomputes `evaluator-controls-v3`. It verifies v3 sizing against the
   frozen inputs and preserves the original unsized v1 and v2 terms.
   It needs neither today's suite nor
   a running owner. A later withdrawal leaves verified results historical.
   The private journal is the trusted record. Its checks do not authenticate
   a writer able to replace the entire history.

### What blocks the first real qualification

The [Rust owner-loss series](../examples/isolated-runner/owner-loss.md#arm64-v3-observation)
covered a healthy run and six losses with fixed children. Two separate
Linux ARM64 observations used reviewed Go fixtures with the owner alive.
[`trial.go`](../examples/isolated-runner/go-fixture.md#arm64-go-observation)
matched both controls under its 256 B run stdout limit.
[`stdout.go`](../examples/isolated-runner/stdout.md#arm64-stdout-observation)
tested the 4,096 B boundary. Each observation built one artifact, ran
it twice and confirmed cleanup. Both reservations are spent.

[PR #116](https://github.com/mess-hq/ShallowThought/pull/116) recorded
ST.2j.2h.1 at `5d15970`. **Experiment DEMONSTRATED · Checker INCOMPLETE.**
Both runs exited 0. Final drain found the extra byte on the second run.
No stop was requested. This result and the earlier 256 B policy remain
historical. Neither approval transfers to another executable.

**ST.2j.2i · Check each installation.** The released
[preview](questions.md#preview-one-qualification) and
[owner](../src/experiment/planning/review/evaluator/qualification/job.rs)
share the assignment, terms, slot, reservations, checker and reader with
the offline path. Only a current counted v2 submission bound under
assignment policy v1 for an exact Sweep plan can proceed. The
[shorter-poll plan](../examples/sweep-92/poll/) has a separate catalog,
public contract, purpose and independent case set. Reversal and generated
work cannot select this runner. The [synthetic release rehearsal](../examples/planning/evaluator-92/#preview-the-walkthrough-draft)
uses a draft outside the simulator roster. A double supplies measurements,
including deliberate errors. No evaluator was built or started.

| Decision | Required fact | Current boundary |
| --- | --- | --- |
| Trusted assignment | Plan, approval, preparation, public request, schema and complete submission bind the 17 input and expected digests | Recomputed locally from the retained catalog and decision. No execution grant. |
| Allowed view | Build inputs usable, one trial input, positive controls outside and denials inside | Needs the reviewed guest, same binary, mounts, filter and file, process, descriptor and network evidence. |
| Shared build limit | Linker starts with the compiler charge and crosses the same ceiling | Needs a witnessed live cumulative CPU stop with neither accepted artifact nor trials. |
| Owner loss | An active Go program loses its owner | Needs independent adoption, wait, charge, cleanup and two cold guest reads. |
| Live overflow | Stop requested while the writer is alive, signal, EOFs, bounded truncation, cleanup | The earlier final drain alone cannot establish this. |
| Fresh consent | Check all four results and the actual installation, inspect the draft and discard the preview, then make a separate decision | Closed pending review. A report or a preflight cannot open it. |

### From preview to historical evidence

1. **Select.** [The policy](../src/experiment/process/isolated/go/policy.rs)
   pins the release and guard executable, build revision, Linux ARM64
   installation, kernel, helper digests, Go distribution, compiler, linker,
   archives and import map, fixed arguments, environment and effective limits.
   [Installation verification](../src/experiment/process/isolated/go/linux/install.rs)
   checks a separately administered report pin outside the private home,
   replays the report, rehashes the installation and checks the delegation.
   Both `THO_HOME` and `go-boundary-v1` must be private, owned, writable
   0700 directories. Copied evidence needs neither directory to replay.
   The operator must follow [the reviewed procedure](../examples/isolated-runner/qualification.md).
   No user flag, configuration entry or simulator selects this capability.
2. **Preview.** The host derives `isolated-sweep-qualification-v2` terms
   for profiling or `isolated-sweep-poll-qualification-v1` for the paired
   comparison in execution mode `isolated`. It commits to the ordered assignment,
   attempt IDs, source, target, approval, prior settlements and scope.
   The previous verdict and the predecessor in the grant come from one
   read transaction. The host checks that SQLite opened the draft journal
   for writing before offering consent. Read-only copies still support
   inspection and replay. [Discovery](../src/experiment/service/client.rs) also
   checks for managed work. An idle home permits a read-only snapshot.
   A live owner must confirm the same reviewed boundary and a free slot.
   Discovery never starts an owner or repairs an interrupted run.
   The host recomputes `compact-json-lf-v1` before offering consent and at admission.
   The largest profiling reply needs 1,983 of 4,096 B, leaving 2,113 B.
   The paired poll reply needs at most 1,158 B, leaving 2,938 B per trial.
   For either contract, retained trial stdout
   totals at most 69,632 B. One source allows 18 logical dispatches and
   at most 19 workload starts. The 720 s deadline starts at preview
   and includes consent, setup and settlement. The 60 s build and
   17 × 30 s trials can take 570 s, leaving 150 s for the other steps.
   The earlier 180 s selection covered four starts. Phase gates shorten
   the wall allowance to the remaining time. Expiry stops new work and
   publication. Cleanup still has to be confirmed.
3. **Consume once.** The private service on the target rechecks the
   [handoff](#review-a-frozen-proposal) and all preview inputs under one
   immediate transaction. The existing `drafts.sqlite3` stores owner,
   slot, consumption, scope, manifest and all reservations together.
   Its original `simulations` table also stores the distinct isolated
   terms. The first isolated grant moves format 8 to 9 in this transaction.
   A declined preview or refused admission cannot upgrade the journal.
   If a later owner cannot verify all three tables, earlier settlements or
   guard disposal, the shared slot stays blocked. No transaction spans
   a decision or workload. Each logical
   intent commits before dispatch. Authority is checked at the next
   intent, receipt and publication. A disconnected client cannot
   repeat the grant.
4. **Account.** The guard receives the phase payload, never the suite.
   It compiles the frozen source directly and links that archive, with
   one clock, cgroup and pair of stream allowances. One sealed artifact
   gives each input a fresh image, process and scratch area. The host
   checks actual exec witnesses, waits, counters, output stops, both
   EOFs and disposal before accepting a record. The owner records each
   intent, checkpoint and receipt against the guard's preview clock and
   verifies the start and duration before acknowledging progress. A
   watchdog intervention and the final resource limit can differ when
   cleanup consumes more time. Replay verifies both from the readings.
   The host judges state, amounts,
   units and citation sets. A semantic mismatch leaves the remaining
   authorized trials independent. A failed build leaves trials unstarted.
   Neither a matching prefix nor a real exit 0 repairs lost output.
5. **Reopen.** Checkpoints and receipts survive lost acknowledgments.
   Earlier isolated v1 records remain readable as history. They lack
   the owner timing needed for a fresh review or experiment.
   A committed intent can still cost work after withdrawal. Retain late
   observations as history. A phase refused before dispatch keeps its
   reservation and adds zero starts. A refused build has no guard. A
   refused trial still requires confirmed disposal of the build guard.
   A lost delivery, rejected guard witness and
   missing guard exit are distinct from owner loss. Keep a bounded rejection
   privately, or only its digest if retaining it would exceed the limits.
   Show the latest known cumulative CPU and wall charges as a minimum
   while a receipt is outstanding. An unknown charge, invalid or missing
   receipt or missing guard disposition holds the slot. There is no automatic
   retry. The ordinary reader rechecks the saved chain, reconstructs
   each receipt from the guard record and recomputes the result from
   the private frozen inputs. An earlier failure remains visible on
   interruption. No current catalog file, service, provider or guest
   is needed. A full match is evidence on those inputs only.

The [four-check procedure](../examples/isolated-runner/qualification.md)
requires separate approval first for trusted preparation, then for one
fixed observation. Later reviewed installation and evaluator consent
are independent. [Human review and correction](questions.md#review-and-correct-an-evaluator)
and [project supervision](collection.md) have distinct decisions. The
[first Sweep investigation](https://github.com/mess-hq/ShallowThought/issues/76)
still requires its own approved installation, collector and budget. [ISO #77](https://github.com/mess-hq/ShallowThought/issues/77)
covers broader isolation research.

## Ask independent agents

[Separate perspectives](questions.md#ask-for-separate-perspectives) put one
question about a settled plan to several agents of a
[research pool](questions.md#rate-describe-and-pool-profiles). The owner coordinates the round.
No agent directs another, and no call combines the answers.

**One input.** The [request](../src/experiment/planning/review/perspectives/contract.rs)
holds the version, role, instructions, question, frozen brief and selected
excerpts. Every agent reads the same bytes and answers the same schema, so
one stdin digest and one schema digest cover the round. Model, options and
launch settings stay in the grant. The plan, corrections, critique, earlier
exchanges and other agents have no field in it.

**One citation rule.** The frozen input settles it before consent. With one
or more excerpts, a hypothesis needs 1–8 checked source quotes. Without any,
it needs 1–8 quotes from the brief's `question` or `context`, checked against
the decoded value and never its TOML spelling. The two kinds never mix. The
instructions, schema, validation, replay and labels all follow that choice.
If the material holds nothing visible to quote, no round starts.

Rounds with excerpts kept the same request and schema bytes, so earlier ones
still replay. A round without excerpts saved by the first development build
of this feature cannot be rebuilt. `tho` refuses to interpret it and starts
no new round on that plan. The stored bytes, plan, assessment and approval
stay as they were, and an outstanding call can still be accounted for.

**One grant.** `perspectives-v1` binds the plan revision and digest, the
question, both digests, the ordered [recipients](../src/experiment/planning/review/perspectives/terms.rs)
with their models, options and displayed ratings, the call count, the
concurrency, the deadline and the operator file digest. The
[pool preview](../src/experiment/planning/review/perspectives/roster.rs)
keeps the draft settings revision and file digest it was read from. The rows,
inspection, totals and grant all come from that one reading. A changed
pool invalidates the selection before confirmation. No lock or
transaction is held while a person decides. The owner derives all of it
again inside the admission transaction and before each launch. The roster is
the hard limit on model calls started by `tho`.

**One attempt each.** The [scheduler](../src/experiment/planning/review/perspectives/dispatch.rs)
runs at most `max_parallel` agents, each in its own process and read-only
workspace. A queued agent keeps the original input and deadline. Its intent
is saved before anything starts. A second mark is saved before the prompt
can leave, so a stopped login check is never reported as a possible charge.
A failure stops neither its siblings nor the queue. An uncertain launch,
cancellation or expiry stops the queue and lets running agents settle.

**Replay.** The [record](../src/experiment/planning/review/perspectives/record.rs)
keeps the logical question, each assignment and each attempt apart. Reading
it rebuilds the input from the saved plan and validates each reply against
the retained excerpts. Display order comes from the grant, so finishing
order changes nothing. A reply that settles after cancellation or expiry is
kept and never counted. Damage to a round blocks new rounds and leaves the
plan, its assessment and its approval alone.

Rounds share the execution slot, cancellation path and
[human accounting](questions.md#account-for-a-lost-call) of the other calls.
A lost owner's queued agents never start.

## Where decisions live

| Decision | Owner |
| --- | --- |
| What the worker receives | [Definition resolution](../src/experiment/definition.rs) pins the question, revision, inputs and limits. The [shared prompt and schema](../src/experiment/worker/live.rs) give both CLIs the same task. |
| When a prompt can leave | The recorded `Runtime` names one launch [policy](../src/experiment/worker/provider/contract.rs). `Direct` hands over the prompt when the process starts. `Checked` carries a mandatory login check. Previews, launches, saved attempts and replay all read that policy. |
| Which CLI may start | [Registration and authorization](../src/experiment/worker/provider.rs) separate the portable `Runtime` from the operator table, named grant and private login context. The client [selects one operator file](../src/experiment/definition/environment.rs) and the owner rechecks that selection. The owner checks the grant, effective settings and ceiling again before intent. |
| How to propose | [Codex](../src/experiment/worker/codex.rs) and [Claude Code](../src/experiment/worker/claude.rs) implement one `Adapter` with typed settings, commands and native decoders. Claude's policy adds a [subscription check](../src/experiment/worker/claude/auth.rs). Its private result cannot grant execution. A decoder fills observations even on a failed turn where possible. It returns a `Proposal` or a non-retryable `ProtocolError` with a fixed diagnostic. |
| Whether an answer is admissible | The [worker owner](../src/experiment/worker.rs) records intent. The [supervisor](../src/experiment/process.rs) enforces the deadline, stream bounds, cancellation and cleanup. The shared live path consumes private streams, checks termination and model agreement, writes the file and hashes it. The owner verifies the canonical event, attempt and workspace. |
| Whether local code can run | The [store](../src/experiment/store.rs) derives review from the live assignment. It commits the proposal, evidence and pause together. A [control](../src/experiment/service/owner.rs) names the run and reviewed digest. Recovery validates the saved grant and evaluator admission rechecks it before each step. |
| What was proved | The existing [assessor](../src/experiment/evaluate.rs) checks frozen inputs. [Bundle verification](../src/experiment/bundle.rs) checks linkage and approval before offline replay. A claim never supplies an observation. |

## Add one more built-in

For local models and API-only services, see the [PROV.4 architecture
decision](provider-architecture.md). It proposes an offline test of Pi.
Neither Pi nor OpenCode is available in `tho`.

For Google's Antigravity CLI, see the [PROV.7 decision](provider-antigravity.md).
It is on HOLD at 1.6.4 and is not available in `tho` either.

[Echo](../src/experiment/worker/provider/echo.rs) is a test-only third
protocol. Its fixed fixture executable returns a bare JSON object. It
has no login, model observation or usage report. The test goes through
real grant parsing, owner death, paused recovery, independent evaluation,
v5 publication and replay after removing the executable. A separate
[planning test](../src/experiment/tests/interruptions/daemon/planning/methodology.rs)
pairs a Codex planner with Echo as reviewer through the ordinary owner,
review grant and approval checks. A [perspectives test](../src/experiment/tests/interruptions/daemon/planning/perspectives.rs)
asks a checked Claude double with a refused login and a direct Echo double
the same question, then replays the round without either executable.

1. **Native protocol.** Add `src/experiment/worker/<name>.rs` and declare
   it in [worker.rs](../src/experiment/worker.rs). Define `INFO`, a strict
   operator type, portable settings and one launch `Policy`. Bind the
   executable selector by digest and version the effective settings. Then
   implement [`Adapter`](../src/experiment/worker/provider/contract.rs) for
   the operator type: login context, private directories, program,
   variables, one turn and the two native decoders. Return the account and
   fixed controls from `environment`. Name the variables that must hold the
   current directory, such as `TMPDIR`, in `workspace`. Stage files for a
   turn only in the directory passed to `turn`. Never spawn, persist a
   transcript or supply a verdict from the adapter. Echo lives under
   `provider/` to keep its declaration behind `cfg(test)`.
2. **Typed variants.** Add the CLI to these matches. The compiler reports
   each one that is missing.

   | Match | Why it stays explicit |
   | --- | --- |
   | [`Provider`](../src/experiment/worker/provider.rs) and `info` | The tag names the grant, operator table and saved identity. `info` leads to the metadata and to the checks on installation, model and options. |
   | `Operator` and `adapter` | The enum is the private wire format of a launch. `adapter` is the only choice of native behavior. |
   | [`Runtime`](../src/experiment/worker/provider/runtime.rs), `live`, `valid` and `name` | Tags and field order take part in assignment IDs and saved evidence. `live` also names the launch policy. A new CLI uses the shared `provider` field. |
   | [`Profile::bind`](../src/experiment/worker/provider/profile.rs) | Converts an operator table and profile to the typed operator settings. |

   Three more questions about a `Runtime` have a default that suits a new
   CLI. `evidence_version` keeps v4 for Codex and gives v5 to other live
   workers. `legacy_planner` recognizes pinned v1 planning records, which
   exist only for Codex. `description` shows whichever
   [options](#add-an-option-to-a-cli) the runtime carries.

3. **Fixture.** Add the CLI to `fixture` in the
   [contract tests](../src/experiment/worker/provider/contract/tests.rs).
   They do not compile without it. They check its identity, policy, own
   installation rules, account and workspace variables, both tasks and both
   decoders. Two CLIs may accept the same installation. Only the grant and
   the typed runtime decide which one may start. Extend the [conformance suite](../src/experiment/tests/interruptions/daemon/generated/live.rs)
   and [executable double](../src/experiment/tests/interruptions/daemon/generated/provider.sh).
   Add native success and failure cases under `generated/live/`, including
   partial observations, private markers and contradictory reports. Run
   [the offline checks](investigations.md#verify-the-adapter-offline)
   before requesting any live qualification. Update the operator example,
   the `preflight` help if the policy is checked and the qualification
   status in the roadmap.

4. **Campaign eligibility.** A fourth registration starts with no research
   authority, like Echo. To opt in, support a fresh tool-free `Task::Reply`
   under the exact current launch policy, with a bounded native decoder
   and independently checkable model, usage and cost fields. Declare the
   eligible runtime explicitly in [`Runtime::research`](../src/experiment/worker/provider/runtime.rs).
   Review the [format mapping](../src/experiment/investigation/research/format.rs),
   delivery and observation checks for that policy. Preserve v7–v9 as
   Codex-only. Show that the same named grant covers every turn and that
   the owner can withhold a prompt across the new adapter's launch boundary.
   Exercise all three modes, refusal, owner loss and copied-bundle replay
   with a native double before any separate live qualification.

**One launch policy.** `Invocation` is either direct or checked, and only
the runtime's policy chooses which. A checked launch keeps its model command
private until its own check succeeds. If the check or any other part cannot
be prepared, the launch fails before a process starts. It never falls back
to a direct one. The manual `tho preflight` prepares the same check without
a model command and is refused for a direct CLI. Replay reads the policy
from the recorded runtime, so it needs neither the executable nor today's
settings.

**Two workspaces, one account.** A login check runs in a fresh, empty
directory of its own, never above or below the model's. Files staged for a
turn therefore cannot fail it. The program, PATH, account and controls are
resolved once and shared. Only the working directory and the variables in
`workspace` differ. Once the check's process group has settled, any entry
left in its directory refuses the launch, whatever its name. So does a
directory that cannot be read. Never exempt a file or remove one to make a
check pass.

A saved perspectives or evaluator attempt under a direct policy counts as
possibly delivered from its intent. Under a checked policy it counts only
from its `sent_ms` mark, which is saved after the check and before the
prompt. Planning, review and candidate attempts keep no such mark. If their
owner is lost, even during a login check, account for the call as possibly
sent and billed.

One worker attempt admits at most one generation process, a private
stdin prompt, one bounded result and one Go file. The owner records one
intent before starting either child, supervises each group separately and
rechecks controls before dispatching the prompt. It never holds the dispatch
lock while it waits for a login. No native login response is cached or
copied into evidence. Tool sessions and multiple files need a separate design.

## Add an option to a CLI

An option is one typed key that a profile may set. [Claude effort](../src/experiment/worker/claude/effort.rs)
and [Codex reasoning effort](../src/experiment/worker/codex/effort.rs) are the
two examples. Setup, the file editor, previews and grants read the same
declaration, so none of them needs a change.

1. **Values.** Beside the adapter, define an enum and one
   [`Setting`](../src/experiment/worker/provider/options.rs) with a unique key,
   label, display phrase and values confirmed for an exact model ID. Match whole
   IDs from the CLI's published table. A prefix says nothing about a new
   version. Saved evidence is checked against the same rows, so add to them
   but never remove one. To retire a level, refuse it for new launches.
   List the setting in `INFO.options`.
2. **Profile.** Add an optional field to `Options` with the same key. Skip it
   when absent. Saved drafts and plan IDs compare exact bytes, so a null
   would make old ones unreadable. `Profile::valid` refuses an option that
   the CLI does not declare or a value not confirmed for the model.
3. **Request.** Add the field to the private operator and the portable
   settings, again skipped when absent. The compiler asks for it in
   `Runtime::live`, which feeds previews and reports. Saved evidence has no
   profile, so check the pair again in the settings' `valid`. Accept only
   the value's name when reading it back, as Claude's `Effort` does, and
   refuse a null, as `effort::present` does. A policy kept for replay must refuse an option
   that it could never have sent. The grant compares the whole typed
   runtime, so it covers the value without new code. These types travel to
   the local service, so bump its [protocol](../src/experiment/service/mod.rs).
4. **Command.** Add the native arguments in the adapter's `turn` only. A
   login check never receives an option.
5. **Reports.** Set `reported` before any evidence with the option exists.
   Then never change it, or the display phrase of a reported option. Replay
   compares saved reports byte for byte. Claude
   reports name the effort. Codex reports have always left it out, although
   the record, previews and status include it.
6. **Tests.** Add the key and its values to each exact model in the
   [option contract](../src/experiment/worker/provider/contract/tests/options.rs)
   and state its native arguments. Every registered option needs at least one
   model with values there, stated for its own provider. Until then the suite
   fails and names it. The contract tries every value. It also fails
   if a layer drops the option, a preview omits it, a login check receives it
   or any other argument changes. Pin a saved record from before the change
   and never regenerate it.

## Development history

ST.2i.3 changes the pre-release operator and planning formats in place.
Version 1 operator files now use `[providers]` and `[agents]`. A bare
`[codex]` or `[claude]` table is invalid. New v2 planning and review grants
require named recipients. Earlier development v2 grants without those
bindings and decisions depending on them cannot be verified by this build.
It does not infer missing authority from today's settings. Original pinned
v1 history still uses the v1 rules described above.

Preserve the original private home. Use the build that wrote it to inspect
or settle outstanding work before switching builds. Keep owners separate
and use a fresh `THO_HOME` for a new rehearsal. Stop the earlier idle
daemon first if reusing its home. There is no automatic conversion or
deletion of stored decisions.

## Compatibility

### Investigation records and recovery

The frozen research policy determines the fields and the record version.
SQLite uses the same number for the recovery journal. The campaign's
public request and reply versions stay independent of that number.

| Campaign | Approved runtime | Record and recovery | Permitted attempt fields | Reader |
| --- | --- | --- | --- | --- |
| Supplied predictions | None | 6 | Local attempts only | Recompute the selection |
| One turn | Codex | 7 | Optional `research` | Check the v1 reply |
| `challenge-v1` | Codex | 8 | `turns` and decisions | Rebuild the v2 chain |
| Challenge with `brief-v1` | Codex | 9 | Chain and `synthesis` | Also check the v1 brief or skip |
| One turn | Claude Code `restricted-print-v2` | 10 | Optional `research` | Check the v1 reply and delivery |
| `challenge-v1` | Same Claude policy | 10 | `turns` and decisions | Check the v2 chain and deliveries |
| Challenge with `brief-v1` | Same Claude policy | 10 | Chain and `synthesis` | Also check the v1 brief or skip and any delivery |
| `adaptive-v1` | Codex or the same Claude policy | 11 | `turns` with role charges and decisions | Rebuild the v3 handoffs, selections and any checked deliveries |

Both runtimes use v11 for [adaptive direction](investigations.md#let-a-director-change-course).
The owner binds each role charge to its v3 request. The same candidate
attempt can parent a director reply and a subsequent rival request. Each
turn also binds the preceding response. The private journal pins the
approved installation across restarts for both roles. Service protocol 24
adds the reviewed disclosure digest for a [file submission](questions.md#submit-a-question-file).
It retains the explicit question snapshots from protocol 23 and adaptive
turns and decisions in status snapshots from protocol 22. Earlier observers
refuse the handshake before requesting a snapshot. A new client can replace
an idle owner through the existing handoff. Let active work settle first.

Single attempts and chains are mutually exclusive. Only a brief policy
permits a synthesis checkpoint and publication requires it to be settled.
Codex keeps the original bytes and response identities. Each completed
checked attempt adds a bounded `delivery` outcome to its response identity.
An outstanding intent has no completion. Treat it as possibly delivered
and billed until reconciled, even when the owner disappeared during login.
No reader infers a grant from a version, consults today's operator file
or retries an attempt. Unknown or inconsistent combinations fail closed.

The [pre-change fixtures](../src/experiment/tests/portable.rs) retain v7–v9
records and reports from `670a82196fcb` and a v10 pair from `f760058cfcb5`,
before Claude Code had an effort. The tests restore inputs and raw
streams, check the original hashes and bytes, read all four views and
exercise the trusted replay schedule without an installed CLI.

### Candidate generation and protocol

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
[protocol](../src/experiment/service/mod.rs) moved to 8 for planning and
cancellation messages. Protocol 14 carries a managed research renewal's
selected settings file and reports the frozen runtime in status. Protocol
15 lets a Claude launch and that runtime carry a requested effort. An older
build refuses a record or settings file with one, so read it with the build
that wrote it or a later one. While a home holds a managed run with an
effort, even a finished one, an older build reports `busy` and starts no new
managed run or planning request there. It calls a planning record with an
effort damaged. Nothing is lost. Return to the newer build or use a fresh
`THO_HOME`.

Protocol 16 adds the evaluator request version and public binding to the
transient preparation submission. A v1 draft remains readable with the
new build. Use this build or a later compatible one for v2 history.
Protocol 17 adds the generated terms and both author assignments to
that submission. Use a protocol 17 build or a later compatible one for
v3 history. The v1 and v2 journal encodings are unchanged.
Protocol 18 adds the independent control review grant. Use this build or
a later compatible one for v4 preparations. The v1–v3 encodings and
hashes are unchanged.
Protocol 19 carries the read-only availability query and the single-use
confirmation for a Sweep qualification.
After its first isolated grant the home requires this protocol or a
compatible successor, even if no service is running.
Planning submissions have a 256 KiB frame limit.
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
