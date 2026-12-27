# PROV.7 · Google Antigravity as a native worker

**HOLD `agy` 1.6.4.** Do not run the smoke trial yet. Nothing here was
installed, run or signed in to. Every command below is a proposal.

**The smallest counterexample.** Our supervisor makes the prompt readable
when the process starts, so tools must be known to be off before that. The
only documented tool report is `init.tools`. It arrives after the prompt is
readable. Users also report the same 60 names on 1.6.3 and 1.6.4
whether an agent declares no tools, `run_command` or `write_file`
([#1015][i1015]). A strict check would reject every answer. A check that
ignores the field has no evidence about tools. Several users have asked for
a report of the effective list before the first prompt. No Google
collaborator had answered in that thread at review.

A collaborator did say in September that `tools: []` removes every built-in
tool and subagent declaration ([#1080][i1080]). Later captures by users still
show one tool, `manage_task`, on releases from 1.4.7 to 1.5.27. The changelog
gives that tool to agents that "have not opted out of fundamental components"
(1.1.13), and 1.6.4 mentions the same opt-out. We found no name for the setting
and no capture for 1.6.4, so the statement is unconfirmed for this release.
On 1.2.16, one user saw an agent with `tools: []` attempt `run_command`, which
permissions then denied ([#1015][c1015]). That agent did not set
`excludeDefaultComponents`. Ours does.

**What would change the verdict**

1. **Tools.** One of these three. Each also needs a change on our side, in the
   trial and in PROV.8:
   - **A startup report** of the selected agent's effective tools, before the
     CLI accepts a prompt. We hand the prompt over at spawn, so this needs the
     [startup handshake](#the-decisive-check).
   - **A report command** that gives the same answer without a prompt. The
     agent file would have to sit in the dedicated `HOME`, and a launch would
     need [room for a second check](#the-decisive-check).
   - **A confirmed configuration.** Google names the setting that opts out of
     fundamental components and confirms, for a named release, that it leaves
     a headless primary agent no tools at all. It also documents what
     `init.tools` means. We require an empty `init.tools`. A fixed catalog
     would keep failing that rule, so the rule needs a reviewed change.
2. **Turns.** The trial below sends no schema. For that route, the
   [local capture](#cheaper-evidence-not-authorized) has to show one user turn.
   The schema route needs more: a documented way to turn repair off, or a
   reviewed change to our one-turn rule. A documented repair limit is not
   enough.
3. **Billing.** A machine-readable command confirms the signed-in plan and
   that overages are off.

Google could settle most of this in its documentation, without a paid call.

**The strongest case against this hold.** Google permits headless use from
another harness. The custom agent seems to work: on 1.6.1 a user found shell,
file, web and subagent tools, global MCP servers and ambient rules all
excluded ([#2690][i2690]). Captures on 1.5.14 and 1.5.27 show that `tools: []`
left the model only `manage_task`, which lists and stops the agent's own
background tasks. On 1.6.4 itself, an agent with `tools: []` made no tool call
when asked to write a file, while one with `write_file` did
([#1015][i1015]). A public synthetic prompt has almost nothing to leak. And
our Claude adapter also trusts a documented flag that it cannot verify first.

**Why the hold stands.** The two 1.6 reports carry caveats. On 1.6.1 the MCP
and task primitives remained, in an agent that had an MCP server. The 1.6.4
author says that an agent making no attempt does not show what it was offered.
The difference from Claude is that captures contradict the claim of zero tools,
and that the startup report does not describe the chosen agent. If the startup
reports hold, a live run stops at `init.tools` and teaches little. A
[local capture](#cheaper-evidence-not-authorized) would teach more, with no
account and no charge.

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
- The [settings page][settings] says startup rewrites `settings.json` and drops
  keys set to their defaults. The changelog says that was fixed (1.5.32). The
  page also says that saving a setting keeps only non-default keys.
- The [CLI reference][reference] marks `--no-server` as 1.6.0 or later. The
  1.6.0 entry adds it, so 1.6.4 has it. Earlier builds may not.

## One proposed launch, boundary by boundary

The launch would use a named agent with no tools, one explicit Gemini model
and one `user` event on private stdin. The [trial](#first-trial-not-authorized)
gives the exact command. "Before" means enforced by us before the prompt is
readable. "After" can only reject a returned answer.

| Boundary | Before disclosure | After disclosure | Unknown |
| --- | --- | --- | --- |
| Account | A signed-in exit code | Nothing | Which account, keyring entry, plan or payment route |
| Environment | [`env_clear`][binding] drops API keys, ADC and endpoint variables | Nothing | Other sources the CLI may read |
| Agent and settings | The bytes we stage and pass | `init` repeats agent, model and mode | Whether the runtime applied them |
| Tools | Nothing verifiable | Tool steps, `denied_actions`, stderr | The declarations sent to the model |
| Prompt | Exact bytes, private file, no argv | Nothing | Copies the CLI keeps or uploads |
| Model | One explicit slug | A mismatched report is rejected | The model that answered |
| Process | One start, only inside the deadline | Running deadline, [64 KiB per stream][process], exit and cleanup rules | Work already accepted by the service |

### Account and billing

`agy login --status` (1.5.28) is documented to exit 0 when signed in and 1
otherwise. Its output is not described. It proves that a login exists. It does
not name the account, plan or payment route. Compare Claude's
[subscription check][claudeauth], which reads the method, provider, plan, key
source and expiry.

- **Where the login lives.** Documented: the CLI first tries the operating
  system's [keyring][keyring] and signs in silently if it finds a token. A
  saved billing project is restored from there too (1.1.15). Without a D-Bus
  session it skips the keyring (1.1.3) and uses a file. A separate `HOME` is
  only stated to separate logins ([#1080][i1080]), and one Mac user reports
  that it did on 1.5.27 ([#2472][i2472]). On Windows, a collaborator says all
  profiles share one stored login ([#1261][i1261]). On a normal OS account a
  separate `HOME` might still reach the personal login. Only a disposable VM or
  a separate OS user is a boundary we would rely on.
- **API keys, cloud billing and endpoints.** The [install page][install]
  documents three switches. A key needs `modelProvider: "gemini"` and
  `GEMINI_API_KEY`. Cloud credentials need `AGY_ADC_AUTH` or saved settings.
  Another endpoint needs `GOOGLE_GEMINI_BASE_URL`. An empty environment, a
  dedicated `HOME` and `modelProvider: ""` remove these before launch.
- **Overages.** `useG1Credits` defaults to false. The [plans page][plans] says
  CLI sessions inherit the desktop App's setting. [#1352][i1352] reports, for
  1.4.8, that the shared file overrides the CLI at every start. A collaborator
  says to set both files in a separate `HOME` ([#1080][i1080]). Users asked
  there for a field that confirms the effective setting. None is documented.
- **Other prompt-free reports.** Documented: `agy usage --json` (1.5.22),
  `-p "/credits"` (1.1.11) and `-p "/config"` (1.1.12) answer without an agent
  turn or quota use. Two interactive panels come closest. The
  [usage panel][usage] shows the plan and, with credits available, the overage
  status. The [credits panel][credits] says `AI Credits not enabled` when
  overages are off. Whether the scripted forms report either is undocumented.
  Quota left is not the same as a payment route. `-p "/hooks"` (1.1.12) lists
  hooks in the same way, and a collaborator suggests it as a check before the
  first prompt ([#1261][i1261]).
- **Fallback.** Documented: headless runs exit on an unknown `--model`, and on
  an unknown `--agent` since 1.3.4. No other fallback control was found.

### Launch policy: `Checked`, with a gap

Use [`Checked`][policy]. `Direct` would release the prompt with no login
evidence at all. A checked launch already gives the check its own empty
workspace and null stdin, requires exit 0, blank stderr and a confirming
stdout, and rechecks authority before release. A failed check refuses the
launch and [never becomes a direct one][prepare].

The gap is `confirmed`, which must judge stdout. Google documents no stdout
for `agy login --status`, so an honest function has nothing to read. Accepting
any output would turn "signed in" into "correct plan". A check can name another
command, so the prompt-free reports above are candidates. None has a documented
schema with the plan and overage state. That is the third condition for lifting
the hold.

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
| `manage_task` | An opt-out with no documented name | The changelog mentions opting out of "fundamental components" (1.1.13, 1.6.4). We found no setting for it. Reported as still declared on 1.4.7, 1.5.10, 1.5.14 and 1.5.27, and run once on 1.5.9 ([#1015][i1015]). On 1.6.1 a user reports that task primitives remained, without naming the tool ([#2690][i2690]). Unknown on 1.6.4. |
| Skills, rules, plugins, subagents, MCP | `inheritCustomizations: false` | Documented in the changelog only. Whether it also drops skills that ship with the CLI is not stated (1.1.14). A 1.6.1 user reports that a custom agent excluded global MCP and rules ([#2690][i2690]). |
| Hooks | `inheritCustomizations: false` | Stated to exclude inherited hooks, for 1.3.6 on Windows ([#1261][i1261]). The changelog entry does not name hooks, and `excludeDefaultComponents` keeps post-invocation hooks (1.2.1). Documented: [every hook][hooks] receives the latest user prompt. Headless runs are reported to execute workspace hooks without a trust prompt on 1.4.12 and 1.5.21 ([#1400][i1400]). Unknown on 1.6.4. |
| Parent folders | Empty workspace outside any repository | Documented: [discovery][discovery] walks up to the repository root. |
| Slash commands and skills in the prompt | `--disable-slash-commands` | Documented. |
| Shared server | `--no-server` | Documented. |
| Personal settings | Dedicated `HOME` with its own sign-in | Stated as a workaround. Not in the docs, and the keyring caveat above applies. |
| Saved conversations | None that prevents saving | Reported on 1.5.27: every run is saved and can be resumed ([#2472][i2472]). `agy conversations clean` deletes local copies afterwards (documented). |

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

What the trial fixes before launch: the binary, the agent file, the settings,
the environment, the workspace and the stdin bytes. What it cannot: whether the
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
while `init.tools` ignores the selected agent.

**Would a report command help?** It would avoid the handshake. A check shares
its `HOME` with the model process, so it could see an agent file in the
documented personal folder, `~/.gemini/config/agents/`. It could not see one
staged in the turn's own folder. A `Checked` policy also holds
[one command and one judge][check], so checking tools and billing separately
needs a second check. No such report is documented today.

**What each route changes.** One route is enough. Each changes the
[trial](#first-trial-not-authorized) and adds to the
[PROV.8 list](#prov8-and-prov9).

| Route | Trial steps | PROV.8 |
| --- | --- | --- |
| Startup report | 6 holds the prompt back until the report is checked. 7 expects the report, and 8 has to accept it. | The handshake. Recovery has to tell "started, not disclosed" from "disclosed", so generation may need a new evidence version. |
| Report command | 2 saves the agent file in `home/.gemini/config/agents/` and nowhere else. 4 expects it there and runs the report as a second prompt-free check. | A second check. The agent file moves from the turn's folder to `HOME`, and both processes must use the same recorded bytes. |
| Confirmed configuration | 2 adds the named setting to the agent file. | The same setting. |

On any route, if `init.tools` still lists a fixed catalog, steps 7 and 8 and
PROV.8 also need the reviewed rule for it. Otherwise the judge rejects every
answer.

Hold the current design. Build the handshake or the second check only if the
first condition is met that way.

### Private input

One line carries the prompt, followed by end of file:

```json
{"event":"user","message":{"content":"<the exact frozen prompt>"}}
```

JSON escapes quotes, newlines and control characters, so decoding returns the
same bytes. Invalid UTF-8 has to fail before launch. Simulated: the fixtures
round-trip the [live prompt][prompt] and awkward text through one event.

Planning and review records keep their existing input digests unchanged.
Generation saves no prompt digest today. It can rebuild the prompt from the
frozen assignment, so a named framing version is enough to rebuild the framed
bytes as well. The [PROV.8 section](#prov8-and-prov9) says where that belongs.

Plain stdin is weaker. The changelog mentions piped prompts, but the headless
page does not describe how that text is trimmed or combined. It is also the
input used in the 1.6.4 report of two turns. `-p` puts the prompt in argv, and
streaming mode drops it. Neither is acceptable.

The CLI's log and saved conversations may hold the prompt. Treat both as
private. We have not confirmed that they stay inside a dedicated `HOME`.

### Identity and evidence

- **Requested:** one slug such as `gemini-4-hydrogen-medium`. The slug already
  carries the effort, so the proposal omits the optional `--effort`. Reject
  `gemini-pro-orchestrator*` and an empty model.
- **Reported:** `init.model` is documented as the model in use when
  overridden. It is the CLI's own statement and can only reject. The CLI log
  also records when a name resolves to a different model (1.1.28).
- **Independent:** nothing. No output identifies the serving model.
- **Usage:** keep reported counts, and partial counts from complete lines.
  Google's error sample prints zeros for a run that never started, so zeros
  and missing fields mean unknown. Cost stays unknown. One of its samples also
  shows more cached than input tokens, and Google does not define the relation.
  The worker's [`Usage`][usagecheck] refuses such counts, so they cannot be
  copied across without a decision.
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
  second `user_input` step, two JSON documents in `response` and a last step
  called `finish`. Our rules reject `finish` too, so the schema route also
  needs a reviewed rule for it.
- **Auxiliary calls.** `checkpoint` reports its own tokens and has no
  documented purpose. The changelog links checkpoints to context compaction
  (1.2.9, 1.5.21), without naming this step. It also says print mode stopped
  asking the model for a conversation title (1.1.28, 1.5.2). Whether that
  covers `--input-format stream-json` is unknown.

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

## Cheaper evidence, not authorized

Users have set `GOOGLE_GEMINI_BASE_URL` to a server on their own machine, with
a dummy key, and read the tool list from the request itself. They did this on
1.5.14 and 1.5.27 ([#1015][i1015]). The same capture on 1.6.4, inside the
offline container [PROV.5](../examples/prov-5/README.md) used for Pi, would show:

- which tools the agent really declares, `manage_task` included
- how many requests one turn makes, including any for `checkpoint` or a title
- whether a run without a schema stays at one user turn
- what retries, a tool call and schema repair do to that count

It needs no Google account and costs nothing. It does mean downloading and
running the CLI, which this task excludes, so it needs its own approval.

It has two limits. It covers the API-key route, and the subscription route
might behave differently. It also shows what happened afterwards, so it cannot
replace a report before the prompt. It can settle the second condition for the
route without a schema. It cannot lift the hold alone.

**Recommended next step:** this capture, before any paid or signed-in trial.
If Google names the opt-out for fundamental components first, the capture can
test that setting too.

## First trial, not authorized

**Do not run this.** It needs the hold lifted, or a person who accepts the
open questions in writing. Either way it also needs a separate approval that
names the release, account, plan, model and machine.

The steps fit what the CLI documents today. If new evidence lifts the hold,
rewrite them to use it before asking for that approval. The
[route table](#the-decisive-check) names the steps for tools. New billing
evidence changes step 4, and another release changes step 1 and its digests.
Count any added check in the budget.

**Budget.** One account check, one model process, one handoff of a public
synthetic prompt, zero paid overage, no project data, no retry. Stop at the
first discrepancy and report it. A second attempt needs a new approval.

1. **Release.** Use a disposable Linux VM, or a dedicated user on a Linux
   machine. Check that `env -i PATH=/usr/bin:/bin timeout --version` works.
   macOS does not ship that command. Download the 1.6.4 archive for the
   machine and compare its SHA-256 with the table above. Extract it to
   `$TRIAL/bin` and confirm that this gives `$TRIAL/bin/agy`. Record the
   binary's digest and make that folder read-only so the CLI cannot update
   itself. Stop on any difference.
2. **Isolation.** Under `$TRIAL`, outside any repository, create empty `home`,
   `check` and `work` folders. Save the agent file above as
   `work/.agents/agents/text-only.md`, with nothing else in `work`. Set
   `"useG1Credits": false` in `home/.gemini/antigravity-cli/settings.json` and
   `"userSettings": {"useAiCredits": false}` in
   `home/.gemini/config/config.json`. Add no hooks, plugins, skills, rules or
   MCP servers.
3. **Account.** The operator signs in by hand, in the same environment that
   the later commands use:

   ```sh
   cd "$TRIAL/check" && env -i HOME="$TRIAL/home" PATH=/usr/bin:/bin AGY_CLI_DISABLE_AUTO_UPDATE=1 "$TRIAL/bin/agy" login --no-browser
   ```

   In Google's own account pages they confirm the account, the plan, that
   overages are off and that the plan covers the model. Stop if any answer is
   unclear, or if the CLI signs in without asking. That would mean it found
   another login.
4. **Prompt-free check.** Signing in may have changed files. Compare the
   binary's digest, both settings files and the agent file with what steps 1
   and 2 left, and confirm that `work` holds nothing else. Stop on any
   difference, even a dropped `useG1Credits` key.

   Stop too if a customization appeared anywhere the
   [discovery page][discovery] lists for personal ones: `home/.agents`, a
   `skills` folder in `home/.gemini` or `home/.gemini/antigravity-cli`, an
   `AGENTS.md` or `GEMINI.md` in `home/.gemini` or its `config` folder, or
   hooks, plugins, skills, rules, agents, workflows, their JSON manifests or an
   MCP file in that `config` folder. Skills that ship with the CLI do not count.
   Users report them under `home/.gemini/antigravity-cli/builtin` on 1.5.19 and
   1.6.1 ([#2006][i2006], [#2720][i2720]). Record that folder and go on.

   Then run this once. Expect exit 0, empty stderr and a `check` folder that is
   still empty.

   ```sh
   cd "$TRIAL/check" && env -i HOME="$TRIAL/home" PATH=/usr/bin:/bin AGY_CLI_DISABLE_AUTO_UPDATE=1 "$TRIAL/bin/agy" login --status </dev/null
   ```

5. **Input.** From a checkout, write the public deduplication prompt as one
   event. Its SHA-256 must be
   `36a52006bba99160ad55b38c6f150d16fc65c39813253e782f09af7b0b8bc51f`.

   ```sh
   python3 -B examples/prov-7/transcripts.py > "$TRIAL/stdin.ndjson"
   ```

6. **One launch.** First repeat every comparison and stop rule from step 4, but
   not its command. The deadline is 120 seconds, then five more to stop. The
   last line saves the exit code, because there is no second launch to recover
   it from.

   ```sh
   cd "$TRIAL/work" && env -i HOME="$TRIAL/home" PATH=/usr/bin:/bin AGY_CLI_DISABLE_AUTO_UPDATE=1 \
     timeout --kill-after=5 120 "$TRIAL/bin/agy" --no-server --agent text-only \
     --model gemini-4-hydrogen-medium --input-format stream-json \
     --output-format stream-json --disable-slash-commands --sandbox \
     --settings '{"agentMode":"","allowNonWorkspaceAccess":false,"modelProvider":"","toolPermission":"strict","useG1Credits":false}' \
     < "$TRIAL/stdin.ndjson" > "$TRIAL/stdout.ndjson" 2> "$TRIAL/stderr.txt"
   echo "$?" > "$TRIAL/exit_code"
   ```

7. **Expected events.** One `init` with the requested agent, model, folder,
   `strict` mode and no tools. One `user_input` step, one `agent_response`
   step, possibly a `checkpoint`. One `result` with `SUCCESS` and
   `num_turns: 1`. Exit 0, empty stderr and no remaining process. Users report
   `strict` in `init` on 1.5.9 and 1.5.16 ([#1015][i1015]), while the headless
   page names only two other modes. On current reports this stops at
   `init.tools`.
8. **Judge.** Look for remaining processes from that user. Set `CLEANUP` to
   `cleaned` only if none remains. Any other value, or none, gives
   `unresolved`. From the checkout again, and before moving `$TRIAL`, print the
   public result. This reads the three saved files and starts nothing.

   ```sh
   python3 -B examples/prov-7/transcripts.py "$TRIAL" "$CLEANUP"
   ```

9. **Record.** That result, the release and binary digests, exit code, stream
   sizes, event and step counts, number of listed tools and `num_turns`. Look
   in the CLI's private log for a model name that resolved to another model.
   Write "unknown" for requests and cost. Keep raw streams, logs, IDs, paths
   and account details private.
10. **Clean up.** Sign out, then destroy the VM or user. Check the account's
    usage page for any charge.

There is no `--json-schema` in this trial. The schema route has a reported
second turn, and one launch cannot test both.

## PROV.8 and PROV.9

Neither follow-up is authorized by this note.

**PROV.8 entry.** All of these come first:

- a separately approved, successful real trial on a named release
- the three conditions at the top, resolved with evidence
- proof of which login a dedicated `HOME` reaches on each supported system
- a list, for that release, of every place hooks can load from, so that item 5
  below can refuse them all. The trial cannot show this, because its `HOME` is
  empty.
- a human decision, or an answer from Google, on the terms. They permit
  calling the unmodified CLI as a subagent and forbid using it as a "raw model
  proxy" for an external loop. A tool-free call sits close to that line.

**Smallest change.** It is more than one adapter file:

1. **Adapter.** Strict operator settings, a `Checked` policy, the command, two
   bounded decoders and the agent file. That file is staged in the turn's own
   folder, unless the [report-command route](#the-decisive-check) moves it. The
   operator chooses the `HOME`. The adapter passes it on and never puts a
   credential there. It also turns off the CLI's own updates. Our checks
   [do not attest to a binary's contents](providers.md), so an update could
   silently outdate evidence tied to one release.
2. **Shared framing hook.** An [adapter never receives the prompt][policy]. The
   owner writes it and sets stdin itself, for [generation][start] and for
   [replies][replies]. PROV.8 needs one method that encodes the frozen prompt
   and by default leaves it alone.
3. **Framing version.** A name in the new runtime's settings, as Claude does
   with its [`policy`][claudepolicy]. Replay can then rebuild the framed bytes.
   Saving a digest for each attempt would change a saved format instead.
4. **Decoder context.** Decoders see two streams and the exit state. To check
   the reported folder or repeated schema they need those values passed in.
   Otherwise those two rules have to go.
5. **Workspace and `HOME` refusal.** Run state sits
   [beside the user's output][rundir], so it can be inside a repository. `agy`
   would then find that repository's rules and hooks. Hooks that the chosen
   `HOME` loads could receive the prompt as well. Those are global hooks and the
   hooks of any plugin, even one stored elsewhere that its
   [`plugins.json`][discovery] names. Refuse all of these before the login check
   and again before the model process. The second refusal needs new owner code,
   because an adapter is last asked [before the check starts][prepare].
6. **Registration.** One provider tag, using v5 evidence and its `provider`
   field. The tag also travels between client and owner, so the
   [service protocol][protocol] version has to go up.
7. **Role gate.** [`Recipient::bind`][recipient] accepts any runtime that has a
   launch policy. Code has to refuse this one for planning roles.
8. **Usage mapping.** [`Usage`][usagecheck] refuses more cached than input
   tokens, and a record is verified before it is saved. Copying Google's counts
   across could lose a finished answer, so decide how to store them first.

The route that meets the first condition [adds to this
list](#the-decisive-check). Saved formats and the bytes sent to Codex and Claude
Code stay as they are, with one possible exception. The handshake changes the
supervisor and may need a new evidence version. Existing records must still
replay unchanged.

**PROV.8 acceptance**, for generation only:

- owner tests for cancellation, expiry, lost supervisor and paused recovery
- replay of copied evidence without the CLI, and of existing records unchanged
- tests that missing, malformed or negative evidence on the plan or overages
  releases no prompt, and the same for tools on the two report routes
- a test that a mismatched `init.tools` rejects the answer
- a test that Codex and Claude Code stdin is byte for byte the same
- tests that a marker hook starts no process, whether it is in the output's
  repository, in `HOME/.gemini/config/hooks.json`, in a plugin there, or in a
  plugin elsewhere that `HOME/.gemini/config/plugins.json` names. One that
  appears during the login check must still stop the model process.
- a test that a turn with more cached than input tokens keeps its answer
- a test that an older client reports a version mismatch, not a decoding error
- tests that planning recipients, defaults and pools refuse this runtime.
  [Research][research] already excludes unknown runtimes, and a test should
  keep it that way.

**PROV.9** covers planning, review, evaluator preparation, research, synthesis
and worker pools. Each needs its own evidence. Planning and review records save
the hash of the unframed request as `stdin_sha256`. Framing would make that name
untrue, so settle it first. Codex and Claude Code stay the
preferred routes for their own models. Pi and OpenCode stay on HOLD, and
[PROV.6](provider-architecture.md#prov6--entry-and-exit-criteria) stays closed.

[base]: https://github.com/mess-hq/ShallowThought/commit/87c9c27fbe3a5d430ae37b7bd1980e85fd2c38a1
[policy]: https://github.com/mess-hq/ShallowThought/blob/87c9c27fbe3a5d430ae37b7bd1980e85fd2c38a1/src/experiment/worker/provider/contract.rs#L22-L102
[binding]: https://github.com/mess-hq/ShallowThought/blob/87c9c27fbe3a5d430ae37b7bd1980e85fd2c38a1/src/experiment/worker/provider/contract.rs#L149-L158
[prepare]: https://github.com/mess-hq/ShallowThought/blob/87c9c27fbe3a5d430ae37b7bd1980e85fd2c38a1/src/experiment/worker/provider/contract.rs#L167-L195
[process]: https://github.com/mess-hq/ShallowThought/blob/87c9c27fbe3a5d430ae37b7bd1980e85fd2c38a1/src/experiment/process.rs#L33-L55
[start]: https://github.com/mess-hq/ShallowThought/blob/87c9c27fbe3a5d430ae37b7bd1980e85fd2c38a1/src/experiment/worker.rs#L472-L492
[replies]: https://github.com/mess-hq/ShallowThought/blob/87c9c27fbe3a5d430ae37b7bd1980e85fd2c38a1/src/experiment/worker/research.rs#L62-L112
[rundir]: https://github.com/mess-hq/ShallowThought/blob/87c9c27fbe3a5d430ae37b7bd1980e85fd2c38a1/src/experiment/store.rs#L234-L243
[claudepolicy]: https://github.com/mess-hq/ShallowThought/blob/87c9c27fbe3a5d430ae37b7bd1980e85fd2c38a1/src/experiment/worker/claude.rs#L53
[protocol]: https://github.com/mess-hq/ShallowThought/blob/87c9c27fbe3a5d430ae37b7bd1980e85fd2c38a1/src/experiment/service/mod.rs#L54-L65
[check]: https://github.com/mess-hq/ShallowThought/blob/87c9c27fbe3a5d430ae37b7bd1980e85fd2c38a1/src/experiment/worker/provider/contract.rs#L45-L58
[usagecheck]: https://github.com/mess-hq/ShallowThought/blob/87c9c27fbe3a5d430ae37b7bd1980e85fd2c38a1/src/experiment/worker/live.rs#L66-L123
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
[settings]: https://antigravity.google/docs/settings/?tab=cli
[hooks]: https://antigravity.google/docs/hooks/?tab=cli
[keyring]: https://antigravity.google/docs/install/#local-silent-keyring-sign-in
[usage]: https://antigravity.google/docs/cli/commands/usage/
[credits]: https://antigravity.google/docs/cli/commands/credits/
[plans]: https://antigravity.google/docs/plans/
[terms]: https://antigravity.google/terms/
[i1015]: https://github.com/google-antigravity/antigravity-cli/issues/1015
[c1015]: https://github.com/google-antigravity/antigravity-cli/issues/1015#issuecomment-5975646600
[i1080]: https://github.com/google-antigravity/antigravity-cli/issues/1080#issuecomment-5787222210
[i1261]: https://github.com/google-antigravity/antigravity-cli/issues/1261
[i1352]: https://github.com/google-antigravity/antigravity-cli/issues/1352
[i1400]: https://github.com/google-antigravity/antigravity-cli/issues/1400
[i2006]: https://github.com/google-antigravity/antigravity-cli/issues/2006
[i2472]: https://github.com/google-antigravity/antigravity-cli/issues/2472
[i2690]: https://github.com/google-antigravity/antigravity-cli/issues/2690
[i2720]: https://github.com/google-antigravity/antigravity-cli/issues/2720
[i2859]: https://github.com/google-antigravity/antigravity-cli/issues/2859
