# PROV.7 · Google Antigravity as a native worker

**HOLD `agy` 1.6.4.** Do not run the smoke trial yet. Nothing here was
installed, run or signed in to. Every command below is a proposal.

**The smallest counterexample.** Our supervisor makes the prompt readable
when the process starts, so tools must be known to be off before that. The
only machine-readable tool report is `init.tools`. It arrives after the
prompt is readable. Users also report the same 60 names on 1.6.3 and 1.6.4
whether an agent declares no tools, `run_command` or `write_file`
([#1015][i1015]). A strict check would reject every answer. A check that
ignores the field has no evidence about tools. Several users have asked for
a report of the effective list before the first prompt. No Google
collaborator had answered in that thread at review.

A collaborator did say in September that `tools: []` removes every built-in
tool and subagent declaration ([#1080][i1080]). Later captures by users still
show one tool, `manage_task`, on releases from 1.4.7 to 1.5.27. We found no
capture for 1.6.x, so the statement is unconfirmed for this release.

**What would change the verdict**

1. **Tools.** Google confirms, for a named release, a configuration that
   gives a headless primary agent no tools at all, `manage_task` included. Or
   the CLI reports the effective list before it accepts a prompt.
2. **Turns.** A limit on schema repair is documented, or a route without
   `--json-schema` is shown to stay at one user turn.
3. **Billing.** A machine-readable command confirms the signed-in plan and
   that overages are off.

A Google statement could settle the first and third without a paid call.

**The strongest case against this hold.** Google permits headless use from
another harness. A separate `HOME` removes ambient settings. One user tested
a custom agent on 1.6.1 and found shell, file, web and subagent tools, global
MCP servers and ambient rules all excluded ([#2690][i2690]). A public
synthetic prompt has almost nothing to leak, so a smoke run could be the
cheapest way to learn more. That is a fair argument about risk. It fails on
information. If the reports hold, the run stops at `init.tools`. If we
ignored that field, a clean answer would still not show which tools were
offered or what was charged.

## Release and evidence

| Item | Value |
| --- | --- |
| Shallow Thought base | [`87c9c27f`][base] |
| Review date | 2026-12-26 |
| Release | [Antigravity CLI 1.6.4][release], published 2026-12-24, latest at review |
| Linux x64 archive SHA-256 | `67034c90fbd89a50bf474a1031c2aef8a4af9233ee9bab085a103636cd417ff0` |
| Linux arm64 archive SHA-256 | `eeade1b2b4f13bb950c1eceea202ba3ed3476ddc09a356ee442c711293361564` |
| macOS arm64 archive SHA-256 | `3efb2d78bd8f0d22fa8114b04c915b242511fe7c857ebba16ab70a7126fa5ad8` |
| macOS x64 archive SHA-256 | `9429e0cc40d6c7cca1318101afb1896cfd5ac841b27ae7100b5293fa034ef5d7` |
| [Changelog at the tag][changelog] SHA-256 | `e418ad142fbc557c358abf56d947977f5ce82f5aff8623cdf716b5a581647ae3` |

The archive digests come from GitHub's release listing. We downloaded no
archive. GitHub does not mark the release as immutable.

Claims below use five labels. **Documented** means Google's pages or tagged
changelog. **Stated** means a Google collaborator in a public issue.
**Reported** means a user in a public issue, which we did not reproduce.
**Simulated** means our own offline fixtures. **Unknown** means none of these
settles it.

The rolling pages and the release disagree in places:

- The [website changelog][webchangelog] stops at 1.5.30 for the CLI. The
  tagged file continues to 1.6.4, so it is the reference here.
- The [headless page][headless] says `--json-schema` accepts type names such
  as `string`. Since 1.2.14 the CLI rejects them and any non-object root.
- That page omits exit code 3 and `AGY_ERROR` (1.2.6), `denied_actions`
  (1.1.27) and `finished_reason` (1.4.11).
- The [custom agent page][agents] omits `inheritCustomizations` (1.1.14) and
  `inheritMcp` (1.1.6). Only the changelog describes them.
- The [CLI reference][reference] marks `--no-server` as 1.6.0 or later. The
  1.6.0 entry adds it, so 1.6.4 has it. Earlier builds may not.

## One proposed launch, boundary by boundary

The launch would use a named agent with no tools, one explicit Gemini model
and one `user` event on private stdin. The [trial](#first-trial-not-authorized)
gives the exact command. "Before" means enforced by us before the prompt is
readable. "After" can only reject a returned answer.

| Boundary | Before disclosure | After disclosure | Unknown |
| --- | --- | --- | --- |
| Account | A signed-in exit code | Nothing | Which account, plan or payment route |
| Environment | [`env_clear`][binding] drops API keys, ADC and endpoint variables | Nothing | Other sources the CLI may read |
| Agent and settings | The bytes we stage and pass | `init` repeats agent, model and mode | Whether the runtime applied them |
| Tools | Nothing verifiable | Tool steps, `denied_actions`, stderr | The declarations sent to the model |
| Prompt | Exact bytes and digest, private file, no argv | Nothing | Copies the CLI keeps or uploads |
| Model | One explicit slug | A mismatched report is rejected | The model that answered |
| Process | One start, deadline, [64 KiB per stream][process] | Exit, overflow and cleanup rules | Work already accepted by the service |

### Account and billing

`agy login --status` (1.5.28) is documented to exit 0 when signed in and 1
otherwise. Its output is not described. It proves that a login exists. It does
not name the account, plan or payment route. Compare Claude's
[subscription check][claudeauth], which reads the method, provider, plan, key
source and expiry.

- **API keys, cloud billing and endpoints.** The [install page][install]
  documents three switches. A key needs `modelProvider: "gemini"` and
  `GEMINI_API_KEY`. Cloud credentials need `AGY_ADC_AUTH` or saved settings.
  Another endpoint needs `GOOGLE_GEMINI_BASE_URL`. An empty environment, a
  dedicated `HOME` and `modelProvider: ""` remove these before launch.
- **Overages.** `useG1Credits` defaults to false. The [plans page][plans] says
  CLI sessions inherit the desktop App's setting. [#1352][i1352] reports that
  the shared file overrides the CLI at every start. A collaborator says to
  set both files in a separate `HOME` ([#1080][i1080]). Users asked there for
  a field that confirms the effective setting. None is documented.
- **Quota.** `agy usage --json` (1.5.22) reports quota, but its schema is
  undocumented. Quota left is not the same as a payment route.
- **Fallback.** Documented: headless runs exit on an unknown `--model`, and on
  an unknown `--agent` since 1.3.4. No other fallback control was found.

### Launch policy: `Checked`, with a gap

Use [`Checked`][policy]. `Direct` would release the prompt with no login
evidence at all. A checked launch already gives the check its own empty
workspace and null stdin, requires exit 0, blank stderr and a confirming
stdout, and rechecks authority before release. A failed check refuses the
launch and [never becomes a direct one][prepare].

The gap is `confirmed`, which must judge stdout. Google documents no stdout
for this command, so an honest function has nothing to read. Accepting any
output would turn "signed in" into "correct plan". That is the third
condition for lifting the hold.

### Tools and context

The proposed agent file is staged and hashed before launch:

```markdown
---
name: text-only
description: Answer from the supplied text alone.
tools: []
excludeDefaultComponents: true
inheritCustomizations: false
inheritMcp: false
mainAgent: true
subagent: false
commandExecutionPolicy: "off"
---

Answer the request from its own text. Return only what it asks for.
```

| Source | Control on 1.6.4 | Status |
| --- | --- | --- |
| Built-in tools | `tools: []`, `excludeDefaultComponents: true` | Documented to omit default tools. Stated to remove every declaration ([#1080][i1080]). |
| `manage_task` | None found | Reported as still declared on 1.4.7, 1.5.14 and 1.5.27, and run once on 1.5.9 ([#1015][i1015]). Unknown on 1.6.x. |
| Skills, rules, plugins, subagents, MCP | `inheritCustomizations: false` | Documented in the changelog only. A 1.6.1 user reports that a custom agent excluded global MCP and rules ([#2690][i2690]). |
| Hooks | None found | The switch does not name hooks, and `excludeDefaultComponents` keeps post-invocation hooks (1.2.1). Headless runs are reported to execute workspace hooks without a trust prompt ([#1400][i1400]). |
| Parent folders | Empty workspace outside any repository | Documented: [discovery][discovery] walks up to the repository root. |
| Slash commands and skills in the prompt | `--disable-slash-commands` | Documented. |
| Shared server | `--no-server` | Documented. |
| Personal settings | Dedicated `HOME` with its own sign-in | Stated as a workaround. Not in the docs. |
| Saved conversations | None found | Reported: every run is saved and can be resumed ([#2472][i2472]). |

A collaborator confirmed on 2026-12-19 that `agy -p` has no flags to strip built-in
tools or disable plugins, hooks and rules, and named a custom agent as a
partial workaround ([#2690][i2690]).

A dedicated `HOME` separates the login from personal settings only if the
operator signs in again there. Copying a credential is not acceptable.
`showHeadlessSessions` hides a run from lists. Hiding is not deletion, and
deleting local files says nothing about Google's copy. The [terms][terms]
allow Google to review interactions and use them for improvement unless the
account setting is changed. A preview for real work has to say so.

### The decisive check

What is fixed before launch: the binary, the agent file, the settings, the
environment, the workspace and the stdin bytes. What is not: whether the
runtime resolved that agent to an empty tool list. `init` is a statement made
after release, and it reportedly lists a catalog rather than the selection.

**Would a startup handshake help?** The headless page shows a client holding
stdin open, and users report reading `init` before sending anything. To use
this, the owner would need to:

1. replace the seekable file with a pipe and own its writer
2. read one bounded `init` line under a separate startup deadline
3. record "started, not disclosed" and "disclosed" as different states
4. handle a partial write, a blocked reader and a crash between the two
5. recheck authority, then release the prompt once

That changes the supervisor, recovery and possibly the evidence version. It
would confirm the agent name, model and mode. It would **not** settle tools
while `init.tools` ignores the selected agent. Hold the current design. Do not
build this before the first condition is met.

### Private input

One line carries the prompt, followed by end of file:

```json
{"event":"user","message":{"content":"<the exact frozen prompt>"}}
```

JSON escapes quotes, newlines and control characters, so decoding returns the
same bytes. Invalid UTF-8 has to fail before launch. The existing prompt
digest stays as it is for every provider. The adapter would bind a framing
name and the digest of the framed bytes beside it. Simulated: the fixtures
round-trip the [live prompt][prompt] and awkward text through one event.

Plain stdin is weaker. The changelog mentions piped prompts, but the headless
page does not describe how that text is trimmed or combined. It is also the
input used in the 1.6.4 report of two turns. `-p` puts the prompt in argv, and
streaming mode drops it. Neither is acceptable.

`--log-file` and the CLI's saved conversations may hold the prompt. Both are
private files and stay inside the dedicated `HOME`.

### Identity and evidence

- **Requested:** one slug such as `gemini-4-hydrogen-medium`. The effort is
  part of the slug, so there is no separate effort option. Reject
  `gemini-pro-orchestrator*` and an empty model.
- **Reported:** `init.model` is documented as the model in use when
  overridden. It is the CLI's own statement and can only reject.
- **Independent:** nothing. No output identifies the serving model.
- **Usage:** keep reported counts, and partial counts from complete lines.
  Google's error sample prints zeros for a run that never started, so zeros
  and missing fields mean unknown. Cost stays unknown.
- **Private:** raw streams, conversation ID, paths, error text and account.
- **Portable:** requested and reported model, counts, digests and one fixed
  reason. Replay reads those bytes and never needs the CLI.

## Count the right thing

| Unit | Count | Who can say |
| --- | --- | --- |
| Grant | 1 | The owner, before launch |
| Model process | 1 | The owner. Live work has [one attempt][attempts]. |
| Stdin handoff | 1 | The owner, one file |
| User turn | Must be 1 | The transcript, afterwards |
| Accepted answer | At most 1 | The checker, afterwards |
| Requests to Google | **Unknown** | Nobody on our side |

`num_turns: 1` is not one request. Google's own one-turn sample has an
`agent_response` step and a `checkpoint` step, each with its own token usage.
Their sum is the total for the run. The sample's step numbers also jump from 0
to 3, so the stream is not shown to be a full list.

- **Retries.** Automatic, with waits up to four minutes (1.5.10). A status
  line example shows "attempt 2/10" (1.4.6). A run that recovers reports
  `SUCCESS` (1.5.13). We found no documented way to turn this off.
- **Continuations.** A long answer can resume with another request (1.5.17).
  Output retries exist too (1.5.23).
- **Tool continuations.** A tool result needs another model call. This
  depends on the tool list, which we cannot verify.
- **Schema repair.** Each message gets reminders "up to the usual limit"
  (1.5.8), and the limit is not given. [#2859][i2859] reports two turns for
  one input on 1.6.4 with `--json-schema`. On 1.6.2 the same reporter saw a
  second `user_input` step and two JSON documents in `response`.
- **Auxiliary calls.** The purpose of `checkpoint` is undocumented.

An unknown request count would not hold `agy` by itself. The
[native preview][preview] already warns that Codex and Claude Code may retry
internally. [Pi's stricter rule](../examples/prov-5/README.md) covered a local
route where one request was the thing being approved, and it stands.
Shallow Thought adds no retry, fallback or second turn here.

## What the fixtures show

[`examples/prov-7`](../examples/prov-7/README.md) makes the acceptance rules
executable against synthetic transcripts. A clean stream passes. A hidden tool
denial, a reported tool catalog, a repair turn and conflicting answers all get
past a check of the exit code and last result, and the strict rules reject
each for its own reason. The fixtures show how our proposed consumer behaves.
They cannot show how Google configures tools, sends requests, stores prompts
or enforces a schema.

Two results matter for a later adapter:

- `--json-schema` is a request. The CLI repeating the schema is a report. Only
  local validation decides. An invented source ID satisfies the schema and
  still fails the [role rules][roles].
- The stream repeats each answer in its deltas and `response`, and again in
  `structured_output` when a schema is set. A 32 KiB selection reply is valid
  alone, but a full one cannot fit in a 64 KiB stream.

## First trial, not authorized

**Do not run this.** It needs the hold lifted, or a person who accepts the
open questions in writing, and a separate approval that names the release,
account, plan, model and machine.

**Budget.** One account check, one model process, one handoff of a public
synthetic prompt, zero paid overage, no project data, no retry. Stop at the
first discrepancy and report it. A second attempt needs a new approval.

1. **Release.** On a disposable Linux VM or a dedicated OS user, download the
   1.6.4 archive. Compare its SHA-256 with the table above. Record the digest
   of the extracted binary. Stop on any difference.
2. **Isolation.** Under `$TRIAL`, outside any repository, create empty `home`,
   `check` and `work` folders. Save the agent file above as
   `work/.agents/agents/text-only.md`, with nothing else in `work`. Set
   `"useG1Credits": false` in `home/.gemini/antigravity-cli/settings.json` and
   `"userSettings": {"useAiCredits": false}` in
   `home/.gemini/config/config.json`. Add no hooks, plugins, skills, rules or
   MCP servers.
3. **Account.** The operator signs in there by hand. In Google's own account
   pages they confirm the account, the plan, that overages are off and that
   the plan covers the model. Stop if any answer is unclear.
4. **Prompt-free check.** Run this once. Expect exit 0, empty stderr and a
   `check` folder that is still empty.

   ```sh
   cd "$TRIAL/check" && env -i HOME="$TRIAL/home" PATH=/usr/bin:/bin AGY_CLI_DISABLE_AUTO_UPDATE=1 "$TRIAL/bin/agy" login --status </dev/null
   ```

5. **Input.** From a checkout, write the public deduplication prompt as one
   event. Its SHA-256 must be
   `36a52006bba99160ad55b38c6f150d16fc65c39813253e782f09af7b0b8bc51f`.

   ```sh
   python3 -B examples/prov-7/transcripts.py > "$TRIAL/stdin.ndjson"
   ```

6. **One launch.** The deadline is 120 seconds, then five more to stop.

   ```sh
   cd "$TRIAL/work" && env -i HOME="$TRIAL/home" PATH=/usr/bin:/bin AGY_CLI_DISABLE_AUTO_UPDATE=1 \
     timeout --kill-after=5 120 "$TRIAL/bin/agy" --no-server --agent text-only \
     --model gemini-4-hydrogen-medium --input-format stream-json \
     --output-format stream-json --disable-slash-commands --sandbox \
     --settings '{"agentMode":"","allowNonWorkspaceAccess":false,"modelProvider":"","toolPermission":"strict","useG1Credits":false}' \
     < "$TRIAL/stdin.ndjson" > "$TRIAL/stdout.ndjson" 2> "$TRIAL/stderr.txt"
   ```

7. **Expected events.** One `init` with the requested agent, model, folder,
   `strict` mode and no tools. One `user_input` step, one `agent_response`
   step, possibly a `checkpoint`. One `result` with `SUCCESS` and
   `num_turns: 1`. Exit 0, empty stderr and no remaining process. On current
   reports this stops at `init.tools`.
8. **Record.** Release and binary digests, exit code, stream sizes, event and
   step counts, number of listed tools, `num_turns`, reported tokens, and the
   checker's one-word reason. Write "unknown" for requests and cost. Keep raw
   streams, IDs, paths and account details private.
9. **Clean up.** Confirm no process from that user remains. Sign out, then
   destroy the VM or user. Check the account's usage page for any charge.

There is no `--json-schema` in this trial. The schema route has a reported
second turn, and one launch cannot test both.

## PROV.8 and PROV.9

Neither follow-up is authorized by this note.

**PROV.8 entry.** All of these come first:

- a separately approved, successful real trial on a named release
- the three conditions at the top, resolved with evidence
- a human decision, or an answer from Google, on the terms. They permit
  calling the unmodified CLI as a subagent and forbid using it as a "raw model
  proxy" for an external loop. A tool-free call sits close to that line.

**Smallest change.** One adapter file with strict operator settings, a
`Checked` policy, the framed stdin, the agent file staged in the turn's own
workspace and two bounded decoders. One new provider
tag, using the existing v5 evidence and its `provider` field. A framing digest
bound only for this runtime. A dedicated `HOME` chosen by the operator, which
the adapter passes and never fills with credentials. No change to saved
formats, the supervisor or other providers.

**PROV.8 acceptance**, for generation only:

- owner tests for cancellation, expiry, lost supervisor and paused recovery
- replay of copied evidence without the CLI
- explicit exclusion from planning recipients, defaults and pools.
  [`Recipient::bind`][recipient] accepts any runtime that has a launch policy,
  so a new one becomes eligible unless code refuses it. [Research][research]
  already excludes unknown runtimes, and a test should keep it that way.

**PROV.9** covers planning, review, evaluator preparation, research, synthesis
and worker pools. Each needs its own evidence. Codex and Claude Code stay the
preferred routes for their own models. Pi and OpenCode stay on HOLD, and
[PROV.6](provider-architecture.md#prov6--entry-and-exit-criteria) stays closed.

[base]: https://github.com/mess-hq/ShallowThought/commit/87c9c27fbe3a5d430ae37b7bd1980e85fd2c38a1
[policy]: https://github.com/mess-hq/ShallowThought/blob/87c9c27fbe3a5d430ae37b7bd1980e85fd2c38a1/src/experiment/worker/provider/contract.rs#L22-L58
[binding]: https://github.com/mess-hq/ShallowThought/blob/87c9c27fbe3a5d430ae37b7bd1980e85fd2c38a1/src/experiment/worker/provider/contract.rs#L149-L158
[prepare]: https://github.com/mess-hq/ShallowThought/blob/87c9c27fbe3a5d430ae37b7bd1980e85fd2c38a1/src/experiment/worker/provider/contract.rs#L167-L195
[process]: https://github.com/mess-hq/ShallowThought/blob/87c9c27fbe3a5d430ae37b7bd1980e85fd2c38a1/src/experiment/process.rs#L33-L55
[prompt]: https://github.com/mess-hq/ShallowThought/blob/87c9c27fbe3a5d430ae37b7bd1980e85fd2c38a1/src/experiment/worker/live.rs#L13-L36
[claudeauth]: https://github.com/mess-hq/ShallowThought/blob/87c9c27fbe3a5d430ae37b7bd1980e85fd2c38a1/src/experiment/worker/claude/auth.rs#L69-L98
[attempts]: https://github.com/mess-hq/ShallowThought/blob/87c9c27fbe3a5d430ae37b7bd1980e85fd2c38a1/src/experiment/worker/provider/runtime.rs
[preview]: https://github.com/mess-hq/ShallowThought/blob/87c9c27fbe3a5d430ae37b7bd1980e85fd2c38a1/src/experiment/definition.rs#L735-L747
[roles]: https://github.com/mess-hq/ShallowThought/blob/87c9c27fbe3a5d430ae37b7bd1980e85fd2c38a1/src/experiment/planning/contract.rs#L88-L123
[recipient]: https://github.com/mess-hq/ShallowThought/blob/87c9c27fbe3a5d430ae37b7bd1980e85fd2c38a1/src/experiment/planning/settings.rs#L64-L104
[research]: https://github.com/mess-hq/ShallowThought/blob/87c9c27fbe3a5d430ae37b7bd1980e85fd2c38a1/src/experiment/worker/provider/runtime.rs#L120-L130
[release]: https://github.com/google-antigravity/antigravity-cli/releases/tag/1.6.4
[changelog]: https://github.com/google-antigravity/antigravity-cli/blob/1.6.4/CHANGELOG.md
[webchangelog]: https://antigravity.google/docs/changelog/?tab=cli
[headless]: https://antigravity.google/docs/cli/headless/
[reference]: https://antigravity.google/docs/cli/reference/
[agents]: https://antigravity.google/docs/subagents/?tab=cli
[discovery]: https://antigravity.google/docs/customization-discovery/?tab=cli
[install]: https://antigravity.google/docs/install/#using-a-gemini-api-key
[plans]: https://antigravity.google/docs/plans/
[terms]: https://antigravity.google/terms/
[i1015]: https://github.com/google-antigravity/antigravity-cli/issues/1015
[i1080]: https://github.com/google-antigravity/antigravity-cli/issues/1080#issuecomment-5787222210
[i1352]: https://github.com/google-antigravity/antigravity-cli/issues/1352
[i1400]: https://github.com/google-antigravity/antigravity-cli/issues/1400
[i2472]: https://github.com/google-antigravity/antigravity-cli/issues/2472
[i2690]: https://github.com/google-antigravity/antigravity-cli/issues/2690
[i2859]: https://github.com/google-antigravity/antigravity-cli/issues/2859
