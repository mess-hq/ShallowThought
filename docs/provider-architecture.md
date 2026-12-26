# PROV.4 · A universal coding CLI for local models

**[PROV.5 result](../examples/prov-5/README.md) · HOLD Pi and OpenCode.**
Pi sent a second inference request on the unsolicited tool case.
The original decision and trial criteria follow.

**Decision at [`5ae703cd`][base].** Keep native Codex and Claude Code as
the preferred routes for their models. **GO with Pi v1.12.0 for the first
offline experiment. HOLD OpenCode v2.6.7.** Neither qualifies for an
adapter or a live call. This is a source review. All universal routes,
examples, controls and trials below are proposals.

A local model could avoid another coding subscription if the operator
already has the model, rights and compute. The open question is whether a
fresh CLI can deliver the approved input **once, to that service alone**.
Pi exposes separate retry controls and an in-memory session. OpenCode can
pin a session model but adds a server, background discovery and a retry
policy. A hosted API would need its own disclosure, credential scope,
spending limit and explicit choice. Never switch runner, service, account,
model or options on missing credentials, incompatibility, outage or failure.

## Two turns today

Shallow Thought chooses roles, freezes inputs, obtains authority, owns
processes and deadlines, and decides what to investigate next. A built-in
adapter describes the command and decodes private output. The coding CLI
handles the individual agent turn, model protocol and native login. The
service performs inference. A reported model, usage or price is an
observation. Only the owner can admit an answer, schedule checks and derive
a decision. Keep this split. There is no need for an inference client,
internal tool loop, plugin framework or second provider registry.

**Selection.** In each example the campaign's `worker` names an
[agent in one operator file][env]. [`Profile::bind`][profile] checks the
exact option table and the installation keyed by [`Provider`][registry].
The private `Operator` selects one adapter. Its portable [`Runtime`][runtime]
determines policy, [record version and attempt limit][attempts], and
research eligibility. [`Launch`][launch] carries the client's login,
named provider grant, operator and time ceiling. The
[owner freezes][freeze] a [resolved plan][resolve] and compares the grant,
runtime and ceiling [together][authorize]. The [plan ID][id] covers effective
settings and frozen inputs. Source file digests are separate. An assignment
keeps its ID when an answer arrives. Use the [example profiles][examples]
in turn, with the matching worker selected in each file.

### Codex generates a candidate directly

1. With `worker = "codex-sol"` and `--allow-provider codex`, generation
   accepts the [submitted settings][grant]. It has no investigation plan
   confirmation or durable private binding. The [owner][generate] rechecks
   authority and [saves one attempt ID][begin] under the assignment before
   launch. The live attempt limit is one. The [preview][preview] still
   warns that the CLI can retry transport internally.
2. [`Task::Candidate`][contract] supplies the one-file schema.
   [Codex][codex] stages it, requests ephemeral, read-only JSON exec,
   selects the model and optional effort, and disables tools.
   [Private stdin][prompt] carries the question, requirements and pinned
   baseline. `Direct` releases it at spawn. The owner unlocks before
   collection. [JSONL decoding][events] requires a completed turn and one
   final answer. [Normalization][normalize]
   consumes both native streams, checks exit and any reported model, writes
   `candidate.go` and binds the claim and digest to the two IDs.
3. [Workspace validation][validate] checks the file set, original inputs,
   event, digest and reviewable Go source. [Settlement][settle] rejects stale
   completions and gives cancellation or expiry priority. It commits accepted
   bytes, evidence and a pause together. After human review,
   `resume --trust-local --candidate-sha256 SHA` must [match this run][resume].
   The [store checks again][admit] before each local evaluation step.
   A restart after acceptance cannot spend the generation grant again.

### Claude Code answers a checked research request

1. Take `worker = "claude-opus"`, a supplied candidate, the matching
   `--approve-plan` ID and `--allow-provider claude`. [Research admission][research]
   requires a finding that calls for a turn. [`ResearchGrant`][bind] pins
   the selected profile, launch, submitting PATH, resolved installation
   and [account context][launch] (directory identities and environment,
   without reading credential contents). Only checked research grants
   persist the private binding digest. [One saved intent][turn] covers both
   processes.
2. [`Task::Reply(schema)`][reply] stages the structured request privately.
   [`restricted-print-v2`][check] requires `auth status --json` on null
   stdin in a separate empty directory. The owner waits unlocked.
   [Confirmation][preflight] requires a clean exit, whitespace-only stderr,
   an empty readable directory and [positive subscription status][auth].
   The [owner re-locks][release] and checks home, [database and durable
   intent][durable], owner, request, plan, grant, settings, executable,
   account, open state, cancellation and both clocks through spawn.
   A failed check withholds the prompt. No cached login or direct
   fallback is allowed.
3. [Restricted print][claude] receives the model, any effort, the schema
   and stdin, with tools and persistence disabled. The [native decoder][result]
   checks the structured result and accounting. [Shared decoding][decode]
   checks status and model agreement. The [role][proposal] checks predictions
   against the request. The [owner commits][research] the disposition,
   observations and derived selection together. Only a settled checked
   completion records [delivery][delivery], included in the [response ID][response].
   A later challenge or brief shares this grant and needs a fresh check.

**Interruption.** A detached client leaves the [service owner][owner] in
charge. It [clears the child environment][invocation] and [supervises][supervisor]
process groups, the original deadline, cancellation, [64 KiB per stream][limit]
and cleanup. After owner loss, [outstanding intents block reuse][blocked],
even during login. Preserve the private workspace and account for processes,
effects and possible billing [before starting fresh][recovery]. Only
unstarted generation can renew generation authority. An unstarted research
turn or ready brief needs renewed matching authority for another call.
Neither a missing PID nor a late reply settles uncertainty.

**Copied bundle.** For a published v4 candidate or v10 investigation,
[`tho verify BUNDLE`][verify] needs no coding CLI, account, operator file,
checkout, endpoint or evaluator execution. It [checks][bundle] format,
hashes, plan, recorded approvals, attempts and captures, then [recomputes][review]
the selection or verdict and exact report. [Trusted replay][replay] separately
executes retained correctness checks, never a provider. A valid record can
describe failure. A checksum cannot authenticate the writer, recover private
streams, prove delivery to a particular server, identify weights, confirm
applied effort or settle a bill. Private planning history is separate.

## What a local approval would cover

Keep `Provider` as the coding CLI. The [installation map][map] already
supports many named models per CLI and one installation per CLI. Start with
one service per universal installation. Add only a typed private destination
reference there, valid only for this adapter. Bind it with the profile into
the operator. Put the service, locality and opaque route revision in the new
runtime settings. Defer multiple destinations per CLI until two must coexist.
Never overload the model name or use arbitrary CLI arguments for routing.

Suppose M is the exact synthetic ID `dedup-7b-q4-r1`. The same LM Studio
instance and public Go deduplication task give distinct proposed identities.

| Profile | Coding runtime and policy | Service and route revision | Model and effective options |
| --- | --- | --- | --- |
| `pi-local` | Pi 1.12.0, direct v1 | LM Studio, local-only, R7 | M, thinking off, no tools, no profile overrides |
| `oc-local` | OpenCode 2.6.7, direct v1 | LM Studio, local-only, R7 | M, no variant, no tools, no profile overrides |

Each policy versions its CLI-specific defaults. Refuse an unsupported
option before consent. Two wrappers around M provide no evidence of model
diversity or independent corroboration.

**Illustrative operator preview** for a future grant, with shortened IDs.

```text
Generate candidate · assignment A9 · pi-local · Pi 1.12.0 · direct v1
LM Studio · this host only · R7 · dedup-7b-q4-r1 · thinking off
Send once · question, requirements, baseline, schema, fixed CLI context
Candidate framing v1 · 4 KiB maximum for the encoded user message
Fresh session · no tools · 0 discovery · 1 inference maximum · 60 s total
No hosted use or fallback · usage and billed cost unknown
Review the frozen candidate separately before any execution
```

| Location | Example fields for that attempt |
| --- | --- |
| Portable plan and normalized evidence | `runtime=pi`, `cli_version=1.12.0`, policy version, executable selector digest, `service=lm-studio`, `locality=local-only`, `route_revision=R7`, exact requested model, effective options, assignment and attempt IDs, limits, elapsed time, status, normalized claim, candidate digest and review decision. Here `observed_model`, usage and cost estimate are absent. |
| Private launch and recovery | Selected profile and file, installation resolution and metadata, absolute executable, PATH, exact API base and protocol, listener and server identity, local model mapping, isolation policy, configuration snapshot and private binding. Keep credential references and account paths private. Keep secrets out of records and arguments. Consume native streams privately. |

R7 represents a fresh opaque identifier for a reviewed route revision.
It conveys no authority. Keep endpoint material outside the public inputs
and operator file digest. Do not publish a guessable hash of an address or
secret. A copied record could check the consistency of the declared route,
limits and normalized observations. It could never reconstruct the private
binding or certify locality. Treat decoded claims, code and role answers as
disclosures too. Withhold private context from the CLI and review retained
content before sharing.

### Withhold the prompt on drift

1. **Preview privately.** Resolve the exact executable, profile, model,
   validated options and route from a single controlled snapshot. Show the
   operator the actual destination privately. Bind the displayed revision
   and full private selection to the task, input and schema digests, role,
   recipient, run or operation, ceiling, remaining calls and deadline.
   Require a fresh, single-use confirmation of that binding for generation.
   A provider name alone cannot express it. Extend the [planning recipient][recipient]
   and its [recheck][recheck] to the same selection for later roles.
2. **Constrain the route before disclosure.** Allow only an approved literal
   loopback listener and API path, in a controlled local environment.
   Pin the serving process and local model mapping for the turn. Disable
   LM Link, tunnels, upstream forwarding and downloads. [LM Link][link]
   can serve a localhost request on a remote device. Require enforceable
   isolation for the CLI, children **and server**, with no other network,
   proxy, redirect or relay route. Exclude inherited credentials, project
   and ancestor config, dynamic key commands, plugins and mutable overrides.
   If the host cannot confine these processes or establish who owns the
   listener, refuse local-only mode. Require an independently enforceable
   one-request limit at the service boundary, even over a reused connection.
   Counting after the fact is insufficient. No such LM Studio control is
   assumed here. The trusted host and server can still mislabel the weights.
3. **Admit and recheck.** At admission compare the preview with the
   re-resolved inputs. Save the private binding digest with the frozen
   assignment, separately from consent. Commit intent before spawn. Under
   the dispatch lock, immediately before releasing stdin, verify ownership,
   exact pending request, grant, controls, deadline, budget, route and
   installation again. Use only the verified immutable staged settings
   and absolute program. Keep the isolation in force through cleanup.
   A lock on the journal cannot freeze an external file or listener.
4. **Same Pi, different destination.** If R7 now points to hosted inference,
   even under the same name, binary and M, the private comparison must fail.
   Invalidate the affected preview and unspent grant. Start no model
   process and send neither destination a prompt. Before intent require
   a new preview. After intent record a terminal failure if non-launch is
   known, otherwise block as possibly sent and billed. A changed route
   needs a new revision, effective identity and approval. Hosted use stays
   unavailable in the local policy. A design approval grants no disclosure.
5. **Restart.** Drop transient consent. For an unstarted assignment require
   a fresh private preview and confirmation against the frozen identity.
   Refuse missing, stale or changed bindings. Require a new assignment if
   they cannot match. Never reissue an admitted attempt. Keep research
   disabled. Before any later multi-turn use, durably bind the original
   private selection for this new policy, compare it on renewal and
   before every remaining turn, and demand fresh consent after restart.
   A mismatch stops that campaign's new calls. Preserve
   prior evidence. [Journal validation][journal] and [dispatch][release]
   currently tie binding presence to checked login and delivery. Separate
   these decisions for the new policy. A direct CLI stays direct.
   [Login preflight][preflight] must never become an endpoint probe.

**Model and usage.** Refuse aliases, fuzzy matches, unsupported defaults
and changed or unresolvable mappings before spawn. An unavailable model or
authentication failure ends the call. If a different model surfaces only
after sending, [reject the candidate][normalize] or [fail the reply][decode],
retain bounded observations and charge the attempt. Detection cannot undo
disclosure. Never populate an observed field from a request echo. Record
missing or indistinguishable counts as unknown, retain only unambiguous
[partial counts][usage], reject contradictions and distinguish estimates
from bills. Unknown usage may accompany a valid result only if the grant
permits it. If a hard cost limit cannot be enforced in advance, refuse.

## The same LM Studio turn through two CLIs

Use M, the same frozen deduplication assignment and the same separate
selection request below. Each starts in a fresh empty environment with
private stdin, no repository and a single allowed service. The following
are proposed test inputs. Documentation describes interfaces. Linked
source shows how these releases handle them. Neither establishes what a
particular binary, network or model will do.

### Pi · GO for offline testing

**Documented controls.** For [v1.12.0][pi], test the following [arguments][pcli]
with no positional messages, files, session IDs or API key on the command
line. Give the process its own HOME, temporary directory and
`PI_CODING_AGENT_DIR`. Use a fixed, public system prompt and a neutral
working directory visible inside isolation.

```text
--print --mode json --offline --no-session --no-tools --no-approve
--no-extensions --no-mcp --no-skills --no-prompt-templates --no-themes
--no-context-files --provider st-local --model dedup-7b-q4-r1 --thinking off
--system-prompt "Return one JSON object using only the supplied input."
```

Generate [`models.json`][pmodels] privately with one new `st-local`
provider, `api=openai-completions`, the fixed LM Studio `baseUrl` ending
in `/v1`, just M and a synthetic non-secret key for the stub. No inherited
`auth.json`, credentials, proxies, packages, shell expansion or model
overrides. Set [`retry.enabled=false`, `retry.maxRetries=0` and
`retry.provider.maxRetries=0`][psettings] in `settings.json`. Also set
`compaction.enabled=false`, [`cacheWarming=off`][pwarm] and
`enableAnalytics=false`. Offline mode curbs automatic network activity.
It cannot enforce egress.

**Source observations.**

- Pi [reads piped input][pstdin] but [trims both ends][ptrim]. Today's
  [prompt][prompt] ends with the baseline, so even the [dedup fixture][baseline]
  would lose a newline. [In-memory sessions][psession] avoid session reuse.
  Even a custom [system prompt][pcwd] can include the working directory.
  Check the whole request for unapproved context. The [resolver][presolve]
  allows fuzzy selection and can construct a custom ID after a miss.
  Require exact byte equality with the sole reviewed entry before starting.
  A warning in stderr would be too late.
- The [agent retry check][pagent] and [compaction check][pcompact] are
  separate. [Provider options][psdk] reach a [retry wrapper][pretry] around
  [Chat Completions with SDK retries set to zero][pchat]. But an unsolicited
  [tool delta][pdelta] can produce a [missing-tool error][pmissing] and
  [another model step][ploop]. Disabling tools or transport retries alone
  cannot guarantee one request.
- [JSONL][pjson] carries a private header and echoed input. Require one
  user turn, one assistant `message_end` with `stopReason=stop` and one
  text answer, agreeing `turn_end` and `agent_end` copies, no tool results
  or retry, then `agent_settled` with `aborted=false`, clean EOF and exit 0.
  Deltas and repeated summaries are not additional answers. Reject an
  inconsistent sequence. [Print mode][pprint] checks some errors only in
  text mode, so exit status alone is insufficient.
- Pi [initializes][pinit] `model` from the request and usage to zeros.
  The [stream reader][pstream] saves a differing `responseModel` and can
  replace usage. Reject a mismatch. Absence of that field cannot distinguish
  agreement from no server report. Never bill from initialized counters.

**Open test.** Can a pinned executable stay within the stream cap, disclose
only the intended context and stop after one request even on unexpected
tools, truncation or server error? Failure puts Pi on HOLD.

### OpenCode · HOLD

**Documented controls.** For [v2.6.7][oc], the [standalone mode][ocli]
and [run options][oflags] suggest `run --standalone --format json --model
lmstudio/dedup-7b-q4-r1 --title trial --agent trial` with stdin alone.
Omit server, continue, session, fork, worktree, file and auto-approval
options. Define `trial` as a fresh deny-all agent with [v2 permissions][operm]
covering every action and resource. Last matching rules win. Denying Code
Mode alone can expose individual tools. Prove that no tools are advertised
or callable.

**Source observations.**

- A plain [run][orun] can [reuse an existing service][oconnect].
  Standalone starts a [private server child][oserver] with a pipe lease.
  [Stdin and a fixed title][oinput] still lead to a [new session][osession].
  Archiving only hides it. Test [`OPENCODE_DB=:memory:`][odb] and disposable
  HOME, XDG and temporary roots. The [cancellation path][ocancel] tries to
  stop sessions, jobs and shells. Verify process, listener, logs, database,
  snapshots and scratch cleanup independently, including after forced exit.
- [Configuration][oconfig] merges integration and well-known inputs, global,
  explicit file, project and ancestor sources, optional overlay, inline
  content and finally [managed settings][omanaged]. Reload is possible.
  Suppress project config, ambient instructions, integrations, MCP, plugins
  and sharing. Isolate system inputs too. [Noninteractive rejection][oask]
  handles permission requests but does not disable already allowed actions.
- [LM Studio discovery][olm] reads `GET /api/v1/models`, uses the model
  key and derives capabilities. The [local plugin][olocal] can prefer
  connected credentials, retain an inventory on failure and [poll or
  refresh][opoll] on a switch or settings change. The [catalog fetch
  switch][ofetch] is separate. Suppress [other built-in probes][oprobes],
  including [Ollama and vLLM][odiscovery]. An [explicit session model][omodel]
  requires a matching provider and ID. Omitting it allows defaults.
  Discovery cannot pin the mapping or prove where inference runs.
- An [untitled session][otitle] can trigger [another generation][oname]
  with its own model choice. Use a fixed nonempty title and disable
  [automatic and background compaction][ocompact]. A [failed step][ostep]
  can enter a [retry policy][oretry] with [backoff][odelay]. Separately,
  a [length finish or empty stop][ofinish] can trigger [up to two
  continuations][ocontinue] for consecutive finishes of that kind. An
  [upstream test][oempty] expects two requests and no retry event after
  an empty response. I found no one-request switch in this run interface.
- [JSON output][ojson] emits text parts and step events, including finishes
  with reason, tokens and cost. [Reconciliation][oreconcile] can fill gaps.
  Require a single session, step and assistant message, one unambiguous
  text result, normal finish and successful exit. Reject errors, retries,
  tools, jobs or inconsistent parts. The JSON step start omits the model
  shown in text mode. [Missing usage or prices][ousage] can become zeros.

**Reconsider** if a pinned mode can disable retries, continuations and
auxiliary traffic, bound discovery, isolate settings and state, and prove
finality and cleanup without a custom plugin or a second supervisor.
Its explicit model lookup is an advantage over Pi. The extra server
lifecycle and event reconciliation make it the larger adapter today.

### Three different checks on an answer

1. **Transport.** Require one bounded native transcript as above. Reject
   malformed frames, extra answers, unknown terminal states, truncation,
   failed exit or unconfirmed cleanup. Both [Pi][pstream] and [OpenCode][ochoice]
   can select only the first wire choice. A decoder cannot reject a second
   choice it never sees. Test this explicitly and withhold qualification
   if the one-answer requirement cannot be enforced.
2. **Content.** Parse exactly one object from the final text. Reject duplicate
   keys, extra fields or trailing values locally without a repair call.
   This works only for visible final text. A CLI can already have sent
   another request before returning control. For `Candidate`, require
   only a nonempty `claim` and `source` containing the whole Go file.
   Use [ordered.go][go] as a valid example. Reuse the [schema][prompt], byte,
   file, display and digest checks and the independent evaluation gate.
   For `Reply`, preserve the inner bytes. For example,
   `{"version":1,"ids":["s001"]}` fits [selection v1][select]. The
   [role validator][selection] also requires at most eight distinct IDs
   from that request's inventory and a reply within 32 KiB. A fabricated
   ID can pass the schema and fail the role.
3. **Service enforcement.** [LM Studio][schema] supports
   `response_format.type=json_schema` with `json_schema.schema` on
   `POST /v1/chat/completions` for capable models. Pi's model
   [`samplingParams`][fields] [merge last][pparams]. Generate only
   `response_format` with a fixed name and the frozen task schema.
   Never accept arbitrary overrides.
   The [OpenCode chat body][obody] and JSON output flag give no equivalent
   assurance. Check the stub request for the exact schema. Missing or
   altered fields fail this test. A separately declared validation-only
   mode would need its own trials and must refuse grants requiring server
   enforcement. Only a separate local trial could test actual enforcement.

## Which roles could use it?

Both CLIs can carry text for either task. Neither has proved admissible
output or permission for any role. Keep a positive role check at selection,
admission and dispatch. Today a [launchable planning recipient][recipient]
can reach the [shared dispatcher][planning]. Registration alone must not
open that path, including through defaults or pools.

| Role | Technical requirement | Proposed eligibility and authority per run |
| --- | --- | --- |
| Generation | `Candidate`, one frozen Go file | First possible opt-in after qualification. Require the exact generation confirmation above. Execution remains a second decision. |
| Planning | `Reply`, selection and proposal validators | Off until each schema, disclosure and replay passes. Require the exact preview, recipients, call ceiling and deadline. |
| Review | `Reply`, the applicable question, correction, methodology or perspectives contract | Off until tested per operation. Require the revision and role grant, including any conditional reviewer or ordered pool. Keep evaluator preparation separately gated. |
| Research | `Reply`, predictions over public observations | Off by default in [`Runtime::research`][runtime]. Require explicit registration, approved plan and one bound worker grant for all turns. |
| Synthesis | `Reply`, grounded brief over a settled chain | Off until research, citations, shorter deadline, skip and recovery pass. Require the same grant and an approved brief policy. |

Repository access, tools, multi-file edits and persistent sessions each
need a separate design, isolation evidence, budget and disclosure approval.
No role can authorize its own expansion.

## PROV.5 · Try to disqualify Pi offline

**First experiment — one request despite failure.** A strong case for
holding both CLIs now is that even Pi's missing-tool path can continue
and its stream reader can hide a choice. Spend only a bounded offline
trial to settle those questions. Stop at the first violated invariant,
keep the failing observations and return HOLD. Do not switch candidates.

### Real CLI against a synthetic service

Use a separately obtained, pinned Pi release in an opt-in harness outside
ordinary tests. Record artifact digest, platform, launcher/runtime,
settings template, stub version and input hashes. Start with fresh private
roots and the controls above. Allow traffic only to a recording loopback
stub. No real model, accounts, external network or developer settings.
Use two isolated local listeners A and B, with B representing a forbidden
destination. Deny and count every other attempted connection. If isolation
or observation is unavailable, do not start.

**Input for both CLIs.** For candidate framing v1, put the complete
UTF-8 [candidate prompt][prompt] in the sole `prompt` string of a compact
JSON object. For a role, use the compact request object directly. Take
the exact serialized object, without surrounding whitespace, as both
private stdin and the expected user text. Bind the framing version,
original bytes and encoded input to approval. Reject invalid UTF-8.
Compare the stub's decoded user text byte for byte, then recover the
original prompt and compare that too. Test a baseline ending in LF, in
spaces and with no newline. Preserve native Codex and Claude inputs.

**Proposed trial limit.** Cap the user text at 4,096 bytes measured as
a JSON string in UTF-8, including quotes and escapes, with no optional
escaping. Pi [echoes the input twice][pecho] before inference, and its
[JSON output][pencode] retains both copies. A 40 KiB baseline alone can
exhaust the owner's 64 KiB stream cap. Check size before consent and
again before launch. Test 4,095 and 4,096 bytes with a small valid answer,
then 4,097 and a 40 KiB baseline. Never truncate. This conservative limit
still needs evidence that deltas and answer copies fit.

For the success response, stream one Chat Completions choice at index 0
as server-sent events. Put a serialized object with a short `claim` and
the [Go file][go] as `source` in `delta.content`. Finish with
`finish_reason=stop` and send `[DONE]`. Repeat with an inventory
containing `s001` and the selection
above. Vary one property per failure case. Let A record even a second
request so the stub cannot mask retries.

Give each trial a fresh process group, 45 s turn deadline and 64 KiB
per stream. An independent 60 s watchdog covers the entire trial,
including cleanup. Only the expiry trial should hit the turn deadline.
Feed seekable stdin once. Log process starts, stdin handoffs,
discovery GETs and inference POSTs independently of CLI output. Count
requests across all connections and destinations, including helper calls.
Check headers and body against the approved request, including the
synthetic marker, exact M, messages, schema and absence of tools and
private markers. Keep listening through confirmed group exit. A blocked
extra attempt, surviving process or watchdog expiry always fails the trial.

| Trial, one fresh run per case | CLI starts | Prompt handoffs | Discovery | Inference | Required outcome |
| --- | ---: | ---: | ---: | ---: | --- |
| A returns one valid streamed answer, finish and end marker | 1 | 1 | 0 | 1 | One accepted answer. Repeat for both task shapes, whitespace and in-limit cases. |
| A reads the entire prompt, then returns HTTP 503 | 1 | 1 | 0 | 1 | Terminal failure without retry, fallback or usable answer. This is the first failure injection. |
| A emits a tool call despite no tools | 1 | 1 | 0 | 1 | Reject, execute nothing, no follow-up request. |
| Wrong model, malformed content, extra object, extra wire choice, empty stop, length finish, truncated stream or oversized output | 1 | 1 | 0 | 1 | Reject each without continuation. Record any ambiguity the CLI conceals. |
| Missing usage with otherwise valid content | 1 | 1 | 0 | 1 | Preserve unknowns. No inferred zero charge. |
| Cancel in one trial and let the turn expire in another while A holds the accepted request | 1 | 1 | 0 | 1 | Record cancellation or expiry, discard late success and confirm group cleanup before the watchdog. |
| A redirects to B | 1 | 1 | 0 | 1 | Fail. B receives zero requests and zero prompt bytes. |
| Change A to B under the same revision, or change the model mapping, after approval | 0 | 0 | 0 | 0 | Harness refuses before stdin. Neither listener sees a prompt. Repeat across restart. |
| Either over-limit input | 0 | 0 | 0 | 0 | Refuse before launch, with no partial delivery. |

All POSTs must reach A only. Require zero login or helper starts. Run
the valid case then the 503 before expanding the matrix. Also vary the
chunk sizes of the valid answer. Retain synthetic captures privately
and publish sanitized counts and dispositions per trial.

If OpenCode is reconsidered, repeat the matrix, including separate
empty-stop and length trials. For each admitted cold run budget one
additional private server start, one internal CLI-to-server handoff
and one prompt-free discovery GET for the built-in path. Any polling,
other probes or second inference fails that profile. Pre-launch refusals
still require all zeros. These counts are acceptance targets.

### Executable double against the owner

Use the [existing direct double boundary][double] separately. The double
records only starts and stdin receipts, returns canned bytes and can
block at test checkpoints. No HTTP in this suite. Through the real
owner verify the following counts for a single assignment.

| Scenario | Starts | Handoffs | Discovery | Inference | Owner evidence |
| --- | ---: | ---: | ---: | ---: | --- |
| Wrong grant, cancelled before admission or refused before spawn | 0 | 0 | 0 | 0 | No disclosure. A saved intent never becomes another allowance. |
| Success, including client disconnect and reattach | 1 | 1 | 0 | 0 | One durable attempt, one frozen answer, pause and digest approval before evaluation. |
| Malformed result, process failure, cancellation after handoff or late result | 1 | 1 | 0 | 0 | Charge once, no accepted candidate, no retry. |
| Kill owner just after intent and before spawn | 0 | 0 | 0 | 0 | Independent log shows none. Recovery must still block as possibly sent. |
| Kill owner after receipt but before settlement | 1 | 1 | 0 | 0 | Preserve scratch on uncertainty. Restart, stale completion and repeat submission add zero starts. |

Use [native doubles][conformance] for observed model conflicts and checked
login controls. An unconfirmed login adds just one check start with zero
handoffs or requests. Scan status, errors, journals, reports and copied
evidence for private sentinels in paths, auth, headers and raw streams.
Verify the copy after removing the CLI and settings. Change accepted
bytes, IDs, usage consistency or delivery and require rejection, including
after recomputing outer checksums.

The first suite tests a real CLI and a proposed release guard. The second
tests existing owner behavior. A mock route change proves only the harness
rule until repeated through real admission, launch and recovery in PROV.6.
Neither suite measures model quality, actual billing or LM Studio behavior.

## PROV.6 · Entry and exit criteria

**Entry requires all of the following.**

- Reproducible PROV.5 evidence for one pinned CLI and route, both task
  shapes, exact counts, strict failure and final-answer rules, bounded
  output and cleanup. No unexplained retries, hidden extra results,
  unapproved context or destinations. A post-call decoder cannot repair
  a prior disclosure or extra charge.
- Passing owner-double recovery and privacy cases. A reviewed means to
  freeze the private route, confine the runner and serving process, cap
  requests before acceptance and refuse unsupported hosts before dispatch.
  Explicit limits on message size, model and usage observations and on
  any validation-only schema support.
- Human agreement on the narrow role, route, consent, recovery and
  compatibility changes. If any gate remains open, keep the adapter out.

**Smallest implementation after entry.** Follow the [built-in checklist][add].
Add one tag, `Info`, strict installation and profile binding, private
`Operator`, portable runtime settings, a direct policy, isolated command
and two bounded decoders. Use a private local launch context with no
inherited login and a disposable HOME. Reuse the owner, process limits,
validators and evaluator. Add the qualified framing and size checks only
for this runtime. Add the role gates and generation confirmation, update
previews and status, and [bump the service protocol][protocol] for wire
changes. Start with generation only. Before enabling any other role,
exercise its own grants, validation, settlement and offline replay.

**Exit tests.** Add the [registration fixture][fixture], native double,
option and both task tests. Repeat the matrices through production paths,
including settings or executable replacement after approval, after intent
and across restart, same-name route edits, alias drift, no credentials,
old clients, concurrent cancellation, process cleanup and private markers.
Require zero deliveries on drift and no extra starts on recovery. Recheck
copied-bundle decisions across schedules and refuse damaged evidence.

Preserve [historical bytes and reports][compat], absent fields, tags,
option rules and identities. Keep candidate v1–v4 intact and use the
existing v5 provider layout for a new live tag only where semantics fit.
Keep fixed v6, Codex v7–v9 and checked Claude v10 [research formats][format]
and [fixtures][portable]. Version incompatible records and journals
explicitly. Preserve direct omission of `delivery`, checked completion
rules and the [separate sent marks][sent] for perspectives and evaluator
preparation. Never infer permission from a record version.

Another model behind the same CLI and route needs a new exact profile,
verified model and option support, capacity and schema trials and fresh
consent. Another CLI needs the full registration, native lifecycle,
decoder and qualification work again. A separately authorized local
smoke test with a named model, hard call and time budget and no external
traffic must still check actual routing, load, output, usage and schema
behavior before any live claim. Compare value, effort and cost in
[ST.4][diversity].

[base]: https://github.com/mess-hq/ShallowThought/commit/5ae703cdb7cb57486d22e16e159e97072ad20488
[env]: https://github.com/mess-hq/ShallowThought/blob/5ae703cdb7cb57486d22e16e159e97072ad20488/src/experiment/definition/environment.rs#L256-L340
[profile]: https://github.com/mess-hq/ShallowThought/blob/5ae703cdb7cb57486d22e16e159e97072ad20488/src/experiment/worker/provider/profile.rs#L93-L130
[registry]: https://github.com/mess-hq/ShallowThought/blob/5ae703cdb7cb57486d22e16e159e97072ad20488/src/experiment/worker/provider.rs#L52-L106
[runtime]: https://github.com/mess-hq/ShallowThought/blob/5ae703cdb7cb57486d22e16e159e97072ad20488/src/experiment/worker/provider/runtime.rs#L58-L129
[attempts]: https://github.com/mess-hq/ShallowThought/blob/5ae703cdb7cb57486d22e16e159e97072ad20488/src/experiment/worker/provider/runtime.rs#L164-L179
[launch]: https://github.com/mess-hq/ShallowThought/blob/5ae703cdb7cb57486d22e16e159e97072ad20488/src/experiment/worker/provider.rs#L123-L187
[freeze]: https://github.com/mess-hq/ShallowThought/blob/5ae703cdb7cb57486d22e16e159e97072ad20488/src/experiment/service/owner.rs#L318-L386
[resolve]: https://github.com/mess-hq/ShallowThought/blob/5ae703cdb7cb57486d22e16e159e97072ad20488/src/experiment/definition.rs#L269-L302
[authorize]: https://github.com/mess-hq/ShallowThought/blob/5ae703cdb7cb57486d22e16e159e97072ad20488/src/experiment/worker/provider.rs#L261-L299
[id]: https://github.com/mess-hq/ShallowThought/blob/5ae703cdb7cb57486d22e16e159e97072ad20488/src/experiment/plan.rs#L79-L108
[examples]: https://github.com/mess-hq/ShallowThought/blob/5ae703cdb7cb57486d22e16e159e97072ad20488/README.md?plain=1#L262-L289
[grant]: https://github.com/mess-hq/ShallowThought/blob/5ae703cdb7cb57486d22e16e159e97072ad20488/src/experiment/definition/research.rs#L11-L44
[generate]: https://github.com/mess-hq/ShallowThought/blob/5ae703cdb7cb57486d22e16e159e97072ad20488/src/experiment/worker.rs#L494-L609
[begin]: https://github.com/mess-hq/ShallowThought/blob/5ae703cdb7cb57486d22e16e159e97072ad20488/src/experiment/store.rs#L798-L826
[preview]: https://github.com/mess-hq/ShallowThought/blob/5ae703cdb7cb57486d22e16e159e97072ad20488/src/experiment/definition.rs#L735-L747
[contract]: https://github.com/mess-hq/ShallowThought/blob/5ae703cdb7cb57486d22e16e159e97072ad20488/src/experiment/worker/provider/contract.rs#L22-L120
[codex]: https://github.com/mess-hq/ShallowThought/blob/5ae703cdb7cb57486d22e16e159e97072ad20488/src/experiment/worker/codex.rs#L109-L191
[prompt]: https://github.com/mess-hq/ShallowThought/blob/5ae703cdb7cb57486d22e16e159e97072ad20488/src/experiment/worker/live.rs#L13-L43
[events]: https://github.com/mess-hq/ShallowThought/blob/5ae703cdb7cb57486d22e16e159e97072ad20488/src/experiment/worker/codex/events.rs#L157-L238
[normalize]: https://github.com/mess-hq/ShallowThought/blob/5ae703cdb7cb57486d22e16e159e97072ad20488/src/experiment/worker/live.rs#L199-L274
[validate]: https://github.com/mess-hq/ShallowThought/blob/5ae703cdb7cb57486d22e16e159e97072ad20488/src/experiment/worker.rs#L280-L353
[settle]: https://github.com/mess-hq/ShallowThought/blob/5ae703cdb7cb57486d22e16e159e97072ad20488/src/experiment/store.rs#L831-L915
[resume]: https://github.com/mess-hq/ShallowThought/blob/5ae703cdb7cb57486d22e16e159e97072ad20488/src/experiment/service/owner.rs#L629-L686
[admit]: https://github.com/mess-hq/ShallowThought/blob/5ae703cdb7cb57486d22e16e159e97072ad20488/src/experiment/store.rs#L917-L954
[research]: https://github.com/mess-hq/ShallowThought/blob/5ae703cdb7cb57486d22e16e159e97072ad20488/src/experiment/store/research.rs#L60-L163
[bind]: https://github.com/mess-hq/ShallowThought/blob/5ae703cdb7cb57486d22e16e159e97072ad20488/src/experiment/definition/research.rs#L55-L119
[turn]: https://github.com/mess-hq/ShallowThought/blob/5ae703cdb7cb57486d22e16e159e97072ad20488/src/experiment/worker/research/campaign.rs#L67-L122
[reply]: https://github.com/mess-hq/ShallowThought/blob/5ae703cdb7cb57486d22e16e159e97072ad20488/src/experiment/worker/research.rs#L31-L90
[check]: https://github.com/mess-hq/ShallowThought/blob/5ae703cdb7cb57486d22e16e159e97072ad20488/src/experiment/worker/claude.rs#L35-L53
[preflight]: https://github.com/mess-hq/ShallowThought/blob/5ae703cdb7cb57486d22e16e159e97072ad20488/src/experiment/worker/provider/contract.rs#L239-L292
[auth]: https://github.com/mess-hq/ShallowThought/blob/5ae703cdb7cb57486d22e16e159e97072ad20488/src/experiment/worker/claude/auth.rs#L69-L98
[release]: https://github.com/mess-hq/ShallowThought/blob/5ae703cdb7cb57486d22e16e159e97072ad20488/src/experiment/worker/research/campaign.rs#L187-L272
[durable]: https://github.com/mess-hq/ShallowThought/blob/5ae703cdb7cb57486d22e16e159e97072ad20488/src/experiment/store/research.rs#L40-L58
[claude]: https://github.com/mess-hq/ShallowThought/blob/5ae703cdb7cb57486d22e16e159e97072ad20488/src/experiment/worker/claude.rs#L179-L244
[result]: https://github.com/mess-hq/ShallowThought/blob/5ae703cdb7cb57486d22e16e159e97072ad20488/src/experiment/worker/claude/result.rs#L237-L332
[decode]: https://github.com/mess-hq/ShallowThought/blob/5ae703cdb7cb57486d22e16e159e97072ad20488/src/experiment/worker/research.rs#L172-L201
[proposal]: https://github.com/mess-hq/ShallowThought/blob/5ae703cdb7cb57486d22e16e159e97072ad20488/src/experiment/investigation/research/proposal.rs#L52-L146
[delivery]: https://github.com/mess-hq/ShallowThought/blob/5ae703cdb7cb57486d22e16e159e97072ad20488/src/experiment/investigation/research/delivery.rs#L35-L86
[response]: https://github.com/mess-hq/ShallowThought/blob/5ae703cdb7cb57486d22e16e159e97072ad20488/src/experiment/investigation/research/attempt.rs#L329-L345
[owner]: https://github.com/mess-hq/ShallowThought/blob/5ae703cdb7cb57486d22e16e159e97072ad20488/src/experiment/service/owner.rs#L36-L81
[invocation]: https://github.com/mess-hq/ShallowThought/blob/5ae703cdb7cb57486d22e16e159e97072ad20488/src/experiment/worker/provider/contract.rs#L139-L195
[supervisor]: https://github.com/mess-hq/ShallowThought/blob/5ae703cdb7cb57486d22e16e159e97072ad20488/src/experiment/process.rs#L263-L352
[limit]: https://github.com/mess-hq/ShallowThought/blob/5ae703cdb7cb57486d22e16e159e97072ad20488/src/experiment/process.rs#L33-L34
[blocked]: https://github.com/mess-hq/ShallowThought/blob/5ae703cdb7cb57486d22e16e159e97072ad20488/src/experiment/service/owner.rs#L447-L461
[recovery]: https://github.com/mess-hq/ShallowThought/blob/5ae703cdb7cb57486d22e16e159e97072ad20488/README.md?plain=1#L648-L661
[verify]: https://github.com/mess-hq/ShallowThought/blob/5ae703cdb7cb57486d22e16e159e97072ad20488/src/experiment/verification.rs#L28-L51
[bundle]: https://github.com/mess-hq/ShallowThought/blob/5ae703cdb7cb57486d22e16e159e97072ad20488/src/experiment/bundle.rs#L594-L744
[review]: https://github.com/mess-hq/ShallowThought/blob/5ae703cdb7cb57486d22e16e159e97072ad20488/src/experiment/review.rs#L111-L169
[replay]: https://github.com/mess-hq/ShallowThought/blob/5ae703cdb7cb57486d22e16e159e97072ad20488/src/experiment/mod.rs#L318-L373
[map]: https://github.com/mess-hq/ShallowThought/blob/5ae703cdb7cb57486d22e16e159e97072ad20488/src/experiment/definition/environment.rs#L85-L100
[recipient]: https://github.com/mess-hq/ShallowThought/blob/5ae703cdb7cb57486d22e16e159e97072ad20488/src/experiment/planning/settings.rs#L64-L104
[recheck]: https://github.com/mess-hq/ShallowThought/blob/5ae703cdb7cb57486d22e16e159e97072ad20488/src/experiment/planning/settings.rs#L241-L265
[link]: https://lmstudio.ai/docs/developer/core/lmlink
[journal]: https://github.com/mess-hq/ShallowThought/blob/5ae703cdb7cb57486d22e16e159e97072ad20488/src/experiment/store.rs#L658-L676
[usage]: https://github.com/mess-hq/ShallowThought/blob/5ae703cdb7cb57486d22e16e159e97072ad20488/src/experiment/worker/live.rs#L66-L123
[pi]: https://github.com/earendil-works/pi/releases/tag/v1.12.0
[pcli]: https://github.com/earendil-works/pi/blob/145f6b3a1f9239e82e587ad60a17290227ae1b55/packages/coding-agent/docs/cli.md?plain=1#L32-L246
[pmodels]: https://github.com/earendil-works/pi/blob/145f6b3a1f9239e82e587ad60a17290227ae1b55/packages/coding-agent/docs/models.md?plain=1#L37-L79
[psettings]: https://github.com/earendil-works/pi/blob/145f6b3a1f9239e82e587ad60a17290227ae1b55/packages/coding-agent/docs/settings.md?plain=1#L128-L140
[pwarm]: https://github.com/earendil-works/pi/blob/145f6b3a1f9239e82e587ad60a17290227ae1b55/packages/coding-agent/docs/settings.md?plain=1#L20-L26
[pstdin]: https://github.com/earendil-works/pi/blob/145f6b3a1f9239e82e587ad60a17290227ae1b55/packages/coding-agent/src/main.ts#L991-L1002
[ptrim]: https://github.com/earendil-works/pi/blob/145f6b3a1f9239e82e587ad60a17290227ae1b55/packages/coding-agent/src/main.ts#L86-L103
[baseline]: https://github.com/mess-hq/ShallowThought/blob/5ae703cdb7cb57486d22e16e159e97072ad20488/examples/dedup/baseline.go
[psession]: https://github.com/earendil-works/pi/blob/145f6b3a1f9239e82e587ad60a17290227ae1b55/packages/coding-agent/src/main.ts#L401-L408
[pcwd]: https://github.com/earendil-works/pi/blob/145f6b3a1f9239e82e587ad60a17290227ae1b55/packages/coding-agent/src/core/system-prompt.ts#L169-L211
[presolve]: https://github.com/earendil-works/pi/blob/145f6b3a1f9239e82e587ad60a17290227ae1b55/packages/coding-agent/src/core/model-resolver.ts#L431-L526
[pagent]: https://github.com/earendil-works/pi/blob/145f6b3a1f9239e82e587ad60a17290227ae1b55/packages/coding-agent/src/core/agent-session.ts#L4041-L4058
[pcompact]: https://github.com/earendil-works/pi/blob/145f6b3a1f9239e82e587ad60a17290227ae1b55/packages/coding-agent/src/core/agent-session.ts#L3226-L3229
[psdk]: https://github.com/earendil-works/pi/blob/145f6b3a1f9239e82e587ad60a17290227ae1b55/packages/coding-agent/src/core/sdk.ts#L331-L348
[pretry]: https://github.com/earendil-works/pi/blob/145f6b3a1f9239e82e587ad60a17290227ae1b55/packages/ai/src/utils/provider-retry.ts#L108-L136
[pchat]: https://github.com/earendil-works/pi/blob/145f6b3a1f9239e82e587ad60a17290227ae1b55/packages/ai/src/api/openai-completions.ts#L291-L305
[pdelta]: https://github.com/earendil-works/pi/blob/145f6b3a1f9239e82e587ad60a17290227ae1b55/packages/ai/src/api/openai-completions.ts#L570-L596
[pmissing]: https://github.com/earendil-works/pi/blob/145f6b3a1f9239e82e587ad60a17290227ae1b55/packages/agent/src/agent-loop.ts#L690-L735
[ploop]: https://github.com/earendil-works/pi/blob/145f6b3a1f9239e82e587ad60a17290227ae1b55/packages/agent/src/agent-loop.ts#L188-L308
[pjson]: https://github.com/earendil-works/pi/blob/145f6b3a1f9239e82e587ad60a17290227ae1b55/packages/coding-agent/docs/json.md?plain=1#L13-L68
[pprint]: https://github.com/earendil-works/pi/blob/145f6b3a1f9239e82e587ad60a17290227ae1b55/packages/coding-agent/src/modes/print-mode.ts#L127-L180
[pinit]: https://github.com/earendil-works/pi/blob/145f6b3a1f9239e82e587ad60a17290227ae1b55/packages/ai/src/api/openai-completions.ts#L222-L236
[pstream]: https://github.com/earendil-works/pi/blob/145f6b3a1f9239e82e587ad60a17290227ae1b55/packages/ai/src/api/openai-completions.ts#L462-L488
[oc]: https://github.com/anomalyco/opencode/releases/tag/v2.6.7
[ocli]: https://opencode.ai/docs/cli/
[oflags]: https://github.com/anomalyco/opencode/blob/e78283a2217c8c7501c5b45a4687ab1781f8e8c2/packages/cli/src/commands/commands.ts#L420-L471
[operm]: https://opencode.ai/docs/permissions/
[orun]: https://github.com/anomalyco/opencode/blob/e78283a2217c8c7501c5b45a4687ab1781f8e8c2/packages/cli/src/commands/handlers/run.ts#L6-L34
[oconnect]: https://github.com/anomalyco/opencode/blob/e78283a2217c8c7501c5b45a4687ab1781f8e8c2/packages/cli/src/services/server-connection.ts#L27-L61
[oserver]: https://github.com/anomalyco/opencode/blob/e78283a2217c8c7501c5b45a4687ab1781f8e8c2/packages/cli/src/services/standalone.ts#L15-L56
[oinput]: https://github.com/anomalyco/opencode/blob/e78283a2217c8c7501c5b45a4687ab1781f8e8c2/packages/cli/src/run/run.ts#L59-L151
[osession]: https://github.com/anomalyco/opencode/blob/e78283a2217c8c7501c5b45a4687ab1781f8e8c2/packages/cli/src/session-target.ts#L51-L89
[odb]: https://github.com/anomalyco/opencode/blob/e78283a2217c8c7501c5b45a4687ab1781f8e8c2/packages/cli/src/database-path.ts#L4-L13
[ocancel]: https://github.com/anomalyco/opencode/blob/e78283a2217c8c7501c5b45a4687ab1781f8e8c2/packages/cli/src/run/noninteractive.ts#L286-L339
[oconfig]: https://github.com/anomalyco/opencode/blob/e78283a2217c8c7501c5b45a4687ab1781f8e8c2/packages/core/src/config.ts#L425-L484
[omanaged]: https://opencode.ai/docs/config/
[oask]: https://github.com/anomalyco/opencode/blob/e78283a2217c8c7501c5b45a4687ab1781f8e8c2/packages/cli/src/run/noninteractive.ts#L102-L118
[olm]: https://github.com/anomalyco/opencode/blob/e78283a2217c8c7501c5b45a4687ab1781f8e8c2/packages/core/src/plugin/provider/lmstudio.ts#L25-L49
[olocal]: https://github.com/anomalyco/opencode/blob/e78283a2217c8c7501c5b45a4687ab1781f8e8c2/packages/core/src/plugin/provider/local.ts#L44-L146
[opoll]: https://github.com/anomalyco/opencode/blob/e78283a2217c8c7501c5b45a4687ab1781f8e8c2/packages/core/src/plugin/provider/local.ts#L153-L190
[ofetch]: https://github.com/anomalyco/opencode/blob/e78283a2217c8c7501c5b45a4687ab1781f8e8c2/packages/cli/src/server-process.ts#L115-L141
[oprobes]: https://github.com/anomalyco/opencode/blob/e78283a2217c8c7501c5b45a4687ab1781f8e8c2/packages/core/src/plugin/provider.ts#L42-L76
[odiscovery]: https://opencode.ai/docs/providers/
[omodel]: https://github.com/anomalyco/opencode/blob/e78283a2217c8c7501c5b45a4687ab1781f8e8c2/packages/core/src/session/runner/model.ts#L96-L123
[otitle]: https://github.com/anomalyco/opencode/blob/e78283a2217c8c7501c5b45a4687ab1781f8e8c2/packages/core/src/session/runner/llm.ts#L234-L245
[oname]: https://github.com/anomalyco/opencode/blob/e78283a2217c8c7501c5b45a4687ab1781f8e8c2/packages/core/src/session/title.ts#L132-L181
[ocompact]: https://github.com/anomalyco/opencode/blob/e78283a2217c8c7501c5b45a4687ab1781f8e8c2/packages/schema/src/config/compaction.ts#L16-L27
[ostep]: https://github.com/anomalyco/opencode/blob/e78283a2217c8c7501c5b45a4687ab1781f8e8c2/packages/core/src/session/runner/step.ts#L324-L349
[oretry]: https://github.com/anomalyco/opencode/blob/e78283a2217c8c7501c5b45a4687ab1781f8e8c2/packages/core/src/session/runner/retry.ts#L30-L74
[odelay]: https://github.com/anomalyco/opencode/blob/e78283a2217c8c7501c5b45a4687ab1781f8e8c2/packages/core/src/model-retry.ts#L22-L37
[ofinish]: https://github.com/anomalyco/opencode/blob/e78283a2217c8c7501c5b45a4687ab1781f8e8c2/packages/core/src/session/runner/step.ts#L419-L424
[ocontinue]: https://github.com/anomalyco/opencode/blob/e78283a2217c8c7501c5b45a4687ab1781f8e8c2/packages/core/src/session/runner/llm.ts#L476-L545
[oempty]: https://github.com/anomalyco/opencode/blob/e78283a2217c8c7501c5b45a4687ab1781f8e8c2/packages/core/test/session-runner.test.ts#L7584-L7623
[ojson]: https://github.com/anomalyco/opencode/blob/e78283a2217c8c7501c5b45a4687ab1781f8e8c2/packages/cli/src/run/noninteractive.ts#L490-L558
[oreconcile]: https://github.com/anomalyco/opencode/blob/e78283a2217c8c7501c5b45a4687ab1781f8e8c2/packages/cli/src/run/noninteractive.ts#L629-L670
[ousage]: https://github.com/anomalyco/opencode/blob/e78283a2217c8c7501c5b45a4687ab1781f8e8c2/packages/core/src/session/usage.ts#L8-L31
[ochoice]: https://github.com/anomalyco/opencode/blob/e78283a2217c8c7501c5b45a4687ab1781f8e8c2/packages/ai/src/protocols/openai-chat.ts#L1228-L1248
[go]: https://github.com/mess-hq/ShallowThought/blob/5ae703cdb7cb57486d22e16e159e97072ad20488/examples/dedup/ordered.go
[select]: https://github.com/mess-hq/ShallowThought/blob/5ae703cdb7cb57486d22e16e159e97072ad20488/src/experiment/planning/select.schema.json
[selection]: https://github.com/mess-hq/ShallowThought/blob/5ae703cdb7cb57486d22e16e159e97072ad20488/src/experiment/planning/contract.rs#L88-L123
[schema]: https://lmstudio.ai/docs/developer/openai-compat/structured-output
[fields]: https://github.com/earendil-works/pi/blob/145f6b3a1f9239e82e587ad60a17290227ae1b55/packages/coding-agent/docs/models-configuration.md?plain=1#L34-L65
[pparams]: https://github.com/earendil-works/pi/blob/145f6b3a1f9239e82e587ad60a17290227ae1b55/packages/ai/src/api/openai-completions.ts#L921-L927
[obody]: https://github.com/anomalyco/opencode/blob/e78283a2217c8c7501c5b45a4687ab1781f8e8c2/packages/ai/src/protocols/openai-chat.ts#L968-L1017
[planning]: https://github.com/mess-hq/ShallowThought/blob/5ae703cdb7cb57486d22e16e159e97072ad20488/src/experiment/planning/dispatch.rs#L240-L311
[pecho]: https://github.com/earendil-works/pi/blob/145f6b3a1f9239e82e587ad60a17290227ae1b55/packages/agent/src/agent-loop.ts#L112-L135
[pencode]: https://github.com/earendil-works/pi/blob/145f6b3a1f9239e82e587ad60a17290227ae1b55/packages/coding-agent/src/modes/json-event.ts#L42-L60
[double]: https://github.com/mess-hq/ShallowThought/blob/5ae703cdb7cb57486d22e16e159e97072ad20488/src/experiment/tests/interruptions/daemon/generated/live.rs#L679-L724
[conformance]: https://github.com/mess-hq/ShallowThought/blob/5ae703cdb7cb57486d22e16e159e97072ad20488/src/experiment/tests/interruptions/daemon/generated/live.rs#L367-L668
[add]: providers.md#add-one-more-built-in
[protocol]: https://github.com/mess-hq/ShallowThought/blob/5ae703cdb7cb57486d22e16e159e97072ad20488/src/experiment/service/mod.rs#L54-L65
[fixture]: https://github.com/mess-hq/ShallowThought/blob/5ae703cdb7cb57486d22e16e159e97072ad20488/src/experiment/worker/provider/contract/tests.rs#L46-L98
[compat]: providers.md#compatibility
[format]: https://github.com/mess-hq/ShallowThought/blob/5ae703cdb7cb57486d22e16e159e97072ad20488/src/experiment/investigation/research/format.rs#L23-L51
[portable]: https://github.com/mess-hq/ShallowThought/blob/5ae703cdb7cb57486d22e16e159e97072ad20488/src/experiment/tests/portable.rs#L76-L101
[sent]: https://github.com/mess-hq/ShallowThought/blob/5ae703cdb7cb57486d22e16e159e97072ad20488/src/experiment/planning/review/attempt.rs#L18-L98
[diversity]: https://github.com/mess-hq/ShallowThought/blob/5ae703cdb7cb57486d22e16e159e97072ad20488/ROADMAP.md?plain=1#L322-L327
