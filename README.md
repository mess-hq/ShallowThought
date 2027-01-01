# Shallow Thought

The second greatest computer of all time.

Run `tho`, type a question and close the terminal. Your exact words are there
when you [come back](#start-with-a-question). Recording a question needs no
project, evaluator or provider. With a separate grant, Codex or Claude Code can
select relevant project excerpts and [propose a first test](docs/questions.md#ask-for-a-proposal).
You can [question the plan, correct it and approve one exact revision](docs/questions.md#review-a-plan).
Try the [offline Sweep #92 methodology review](examples/planning/methodology-92/).
The same two scans can show whether profiling works while leaving the
cause of a repeatable CPU gap unresolved.

Try the [experimental GPUI desktop](desktop/README.md) with a disposable
offline profile. Type one standalone question, inspect the request if you
wish and read the proposed method and its critique in the same window.

Run a bounded local experiment, close the terminal and come back to evidence
you can check independently. The [deduplication example](examples/dedup)
tests whether a faster implementation preserves first-occurrence order.

In the [offline Sweep rehearsal](examples/sweep-92/README.md), start with
archived Linux measurements. Then follow a synthetic latency miss through
the next comparison without a new assignment. Check the decision from a
copy and see what each fixed order would cost.

The [Ferret rehearsal](examples/ferret/README.md) takes a real string
formatting question through two workflows. Run a direct Codex double or
recover a managed proposal after owner loss. Both use the same independent
Go checks. Neither makes a provider call.

In the [research walkthrough](examples/research-follow-up/README.md),
give `tho` a question, public rules, trusted code, permitted inputs and a
budget. Close the terminal after submission. A verified mismatch can
trigger one fresh worker to propose explanations. The owner chooses and
runs a test, then shows which predictions failed. The offline example
uses executable doubles. Choose one Codex or Claude Code profile for
the full run. Review the plan again when switching workers and approve
its matching `--allow-provider` grant. You can also
[supply fixed predictions](examples/follow-up/README.md) yourself.
Check the decisions with `tho verify BUNDLE` without executing saved code.

Try the [cache investigation](examples/cache-challenge/README.md) to
challenge the only surviving explanation. FIFO fits the first two
observations. A third trace matches the reference and rules FIFO out.
The owner reopens the question once, tests a new disagreement and stops.
Run `tho verify BUNDLE` to see what changed the answer and why research
stopped. Use `--details` to follow each prediction to its check.
Opt into a [final interpretation](docs/investigations.md#explain-the-finding)
to see how the observations could explain the miss and what to inspect
next. The worker's words are quoted. The cause stays open. The
[two-provider rehearsal](examples/cache-challenge/README.md#compare-both-providers)
checks the same decisions through both native protocols without a live call.

When two rules still fit, [let a director change course](examples/cache-challenge/adaptive.md).
Opt into `adaptive-v1` to test surviving predictions, request a fresh
rival or stop early. Review the limits once, detach and return to
`tho status`. Read the same decisions offline with `tho verify`. The
cache walkthrough compares five candidates against both the existing
challenge policy and a fixed schedule.

From a supported, approved plan you can [correct an evaluator, review
tested bytes and supervise one separately authorized comparison](docs/questions.md#review-and-correct-an-evaluator).
For [Sweep #92](examples/sweep-92/poll/), the owner can compare stock
50 µs with 10 and 25 µs on a fixed warm tree. It checks each result,
scores paired measurements and decides whether to release a second block.
A new release needs its own Linux ARM64 installation evidence, evaluator
qualification, human review and experiment grant. The tests inject
observations and run no scanner or saved program.

## Start with a question

Put a [release build](#build-and-run-from-source) of `tho` on your PATH. In
any directory, run `tho` and type what you want to know. A link is text and
is never fetched. The greeting changes between sessions. On a capable
terminal the [Ministry welcome](docs/questions.md#at-the-first-prompt)
appears automatically. For the plain version shown here, use `THO_UI=plain tho`.

```text
$ THO_UI=plain tho
Shallow Thought
Ministry of Extremely Serious Science
Working in sweep

What worked yesterday?

Type a question to save a private draft. Enter a run or draft ID to return.
Type /open for a saved question or q then Enter to quit.

› Investigate https://github.com/ziflex/sweep/issues/92

Draft saved locally · draft-728ff8f6b71286b87403da23a5ea57d5
Question  Investigate https://github.com/ziflex/sweep/issues/92

No research has started.
[Enter] Finish   [E] Edit   [C] Add context   [R] Request review
[G] Generate proposal   agents
```

Type **c** to add context in your own words, or **r** to ask for a review of
the plan and evaluator before anything runs. Every accepted change is saved
at once. Close the terminal whenever you like, then run `tho` anywhere and
enter the draft ID to continue. You can also start with the question.

```sh
tho "How can I improve memory consumption in Ferret scripts?"
tho --review "Why does Sweep use more CPU than gdu on Linux tree summaries?"
```

**G** previews a request using your [agent profiles](#set-your-operator-defaults-once).
The first time, it offers to set one up. Your question is already saved.
Choose **D** to inspect the original directory or **B** for the brief alone.
Use **I** to read every eligible excerpt. Names and ordinary source may
contain secrets. Type `agents` to [choose a planner and a methodology
reviewer](docs/questions.md#choose-agents). Check each profile, provider,
model, allowed material and deadline before typing the fresh code. Enter cancels.

Selection, proposal and a fresh review of a new plan share up to five
minutes and three potentially billed calls. Without an inventory the
maximum is two. Claude Code also checks the subscription before each
Claude call. Saving preferences spends no calls.

After `Planning started`, you can leave. Reopen the draft to see the first
test, why it matters and what is still unknown, or a question about a
missing fact. **V** shows the full proposal, selected sources and recorded
usage even without the checkout or provider. **V 1** opens the first
request. An edit makes earlier proposals historical. Nothing runs from a
proposal.

**Review a plan.** With **R** set or `--review` on the command line,
reopening a draft leads with its current plan. Otherwise type `review`
from the draft. You can also run `tho --review proposal-…` with the full
ID. Opening a saved draft leaves its review preference alone.

1. Read what the observations could establish and what could mislead you.
   `method` opens the complete critique locally. Both review preferences
   keep this check in place. A blocker or a missing researcher decision
   prevents approval. If the review failed, `request` previews a single
   new attempt on the same plan. Each operation needs its own code.
2. Use `ask` for one potentially billed question. Type `change` to narrow
   the decision or clarify the method. For example, “Make this a feasibility
   check only. Keep all filesystem checks.” The planner gets your words
   and the critique. Only a changed plan spends a second call on review.
3. Press **L** or reopen. Use `diff` to see what changed and `sources` to
   check the evidence. `show v1` and `method v1` open the original plan and
   critique. Press **L** to return.
4. When the review supports the stated decision, use `approve` to check
   the whole plan, limits, permissions and both SHA-256 digests. Confirm
   locally with the new code. Use `withdraw` before correcting approved
   work. You can reuse the critique for the identical revision.

The receipt settles the design only. Later evaluator review is required
if the frozen question requested it or you used `--review` to approve.
Experimental execution still needs separate permission. From an approved
plan, `prepare` previews [one more call](docs/questions.md#prepare-an-evaluator-draft)
that drafts an evaluator. Only the exact Sweep #92 and list reversal
plans include a reviewed public contract and guide. Use **I** to inspect
the request and `evaluator 1 history` to reopen it offline. Type
[`evaluator checks`](docs/questions.md#inspect-evaluator-checks) to see which
synthetic cases match the plan, what they would cost and what blocks use.
With the reviewed catalog installed, [`assign checks`](docs/questions.md#assign-reviewed-checks)
binds those cases locally to this submission. It grants no execution.
For the exact Sweep draft, [`evaluator qualify`](docs/questions.md#preview-one-qualification)
checks the local Linux ARM64 installation before offering a one-use grant.
Real admission is on hold for [four runner checks](examples/isolated-runner/qualification.md)
and fresh consent. A Mac can inspect the private journal offline.
For a new question, [`prepare checks`](docs/questions.md#design-checks-for-a-new-question)
previews a contract designer. Inspect the proposal before deciding whether
to ask two fresh agents for the program and private synthetic cases.
Then [`validate checks`](docs/questions.md#review-proposed-controls)
checks for contradictions locally and previews a separate call to derive
answers without seeing the proposals. The [page-order rehearsal](examples/planning/page-order/)
shows how to inspect a disagreement offline. Nothing runs the draft.

Use `back` to return to the draft, or `q` to leave. Editing that draft or
requesting a new proposal retires the approval for good. `tho` names the
decision first, and an edit needs its own code.

**Enter** finishes and offers a reusable copy. Keeping the question private
is the default. Choose **P** for a project copy or **M** for a personal
copy, then give it a name. Read the file and its destination. To save a
project copy, type the fresh code shown below the preview. For a personal
copy, answer `y`. Press Enter alone to cancel either copy.

```toml
version = 1
kind = "question"
question = "Investigate https://github.com/ziflex/sweep/issues/92"
context = "Preserve filesystem checks. Focus on Linux summary scans."
review_required = true
```

| Kept as | Where | Who can read it |
| --- | --- | --- |
| Private draft, always | `drafts.sqlite3` in `$THO_HOME` if set, otherwise in `~/.tho` | Only your account |
| Project copy, if you confirm | `research/<name>.toml` beside the nearest `tho.toml`, otherwise in the current directory | Anyone who can read the project |
| Personal copy, if you confirm | `investigations/<name>.toml` in the same private home | Only your account |

An existing file is never replaced. `/open` starts a new draft from a copy,
leaves the file alone and shows it as the draft's source. The
[question guide](docs/questions.md) covers the format, limits, edits from
two terminals and recovery.

**Who authorizes each step?**

| | What it is | What it allows |
| --- | --- | --- |
| Question | Your words, context and whether you want to review the plan | Nothing. Leaving out the review request approves nothing either. |
| Planning grant | The code for one preview of a saved draft | Share the brief, eligible filenames and selected excerpts for planning. A fresh reviewer gets the brief, selected excerpts and saved plan. |
| Proposal | An agent suggestion with a `proposal-` ID and frozen sources | Local review. It starts unapproved. |
| Question, correction or missing review | A code for the displayed operation, revision, context, recipients and deadline | One read-only call plus a conditional reviewer only for a correction that changes the plan. |
| Design approval | A local human receipt for the plan and methodology assessment digests | Identifies the agreed design. It cannot authorize work or satisfy `tho run --approve-plan`. |
| Evaluator draft | One Go program as text, written for one design approval under its own code | Reading and separate assignment. Only a reviewed Linux ARM64 installation can offer qualification for the exact Sweep plan. Withdrawal retires the draft. |
| Independent control review | A fresh code for one reviewer and one frozen suite | Derive synthetic answers in one call. Compare locally and keep disagreements. Qualification stays unavailable. |
| Campaign plan approval | One exact version of a campaign, identified by the plan ID that `tho plan` shows | The checks, tools and budget in that version. An investigation starts only with that ID in `--approve-plan`, and a provider needs its own grant. |
| Run | One accepted submission of a plan, with its own `run-` ID | Its recorded steps until its deadline |

For an executable investigation, write a campaign as shown next.
`tho plan NAME` still previews that campaign deterministically. The
[roadmap](ROADMAP.md) describes the next steps after design approval.

## Define and inspect a local investigation

Put a [release build](#build-and-run-from-source) of `tho` on your PATH.
In a disposable directory, create an editable project with two campaigns
and one shared evaluator. Repeating `init` preserves existing files.
Validation and previews need no Go installation or running service.

```sh
project=$(mktemp -d)
results=$(mktemp -d)
cd "$project" || exit 1
tho init
tho validate
tho plan ordered
tho plan ordered --json
```

Review the plan and code before running them. **Use only trusted local
code.** Execution needs Linux or macOS, `/bin/sh`, `mv` and Go 1.21 or
newer. It runs with your permissions without a sandbox or memory limit.
Let `attach` finish before submitting the second campaign.

```sh
id=$(tho run ordered --out "$results/ordered" --detach)
tho attach "$id"
tho status "$id" --json
tho run sorted --out "$results/sorted"
```

Ordered should pass six cases and record two timings. Sorted should
fail on first-occurrence order and skip timing. The accepted plan ID
in status and `report.txt` identifies the frozen definition and inputs.
After acceptance, editing `ordered.toml` or its candidate affects only a
new submission. See the [file format and recovery walkthrough](docs/investigations.md)
for operator limits, projects beside a checkout, and the repeatable pause,
edit and replay test. Existing JSON paths still work as shown below.

## Set your operator defaults once

Limits, CLI settings, named profiles and role defaults live in one private
file, `$THO_HOME/environment.toml` or `~/.tho/environment.toml`. Set up a
planning agent there with

```sh
tho setup
```

Setup finds `codex` and `claude` on your PATH without running them. It asks
for the CLI version and one exact model ID, shows what it would save and
writes only after **Y**. The same steps are offered from **G** when nobody
can plan yet, and end at the usual preview.

```text
Found Codex at /opt/example/bin/codex
Run it with --version in another terminal to check. Enter the number alone, such as 0.179.0.
CLI version › 0.179.0
Enter one exact model ID that your account offers. In codex, /model lists them.
Model ID › gpt-6.2-sol

Planner       codex-sol · Codex · gpt-6.2-sol · cost unknown
Reviewer      Follows planner in a fresh process
Limit         300 seconds shared
Save to       /home/you/.tho/environment.toml
Not checked   CLI version, sign-in, model access and billing
New Codex CLI · 0.179.0 at /opt/example/bin/codex
[A] More options   [Y] Save defaults   [Enter] Cancel
```

**Saving sends nothing and permits nothing.** Every request still needs its
own code. **A** covers other profiles, a pinned reviewer, a shorter limit,
private ratings and notes, research pools and the choice of CLI. Setup
leaves the campaign `worker` alone, so name one yourself if a campaign
needs it. See [what setup checks and keeps](docs/questions.md#set-up-an-agent).

You can also write the file by hand. The directory must be yours alone.

```sh
mkdir -p -m 700 ~/.tho
$EDITOR ~/.tho/environment.toml
```

```toml
version = 1
max_elapsed_seconds = 300
worker = "codex-sol"

[providers.codex]
executable = "codex"
cli_version = "0.179.0"
sandbox = "read-only"

[providers.claude]
executable = "claude"
cli_version = "2.1.353"

[agents]
codex-sol = { provider = "codex", model = "gpt-6.2-sol" }
codex-astra = { provider = "codex", model = "gpt-6.3-astra", options = { reasoning_effort = "high" } }
claude-opus = { provider = "claude", model = "claude-opus-4-6" }
claude-fable = { provider = "claude", model = "claude-fable-5" }

[roles]
planner = "codex-sol"
methodology_reviewer = "claude-fable"
```

These are [illustrative offline identifiers](examples/planning/agents.toml).
Use only installed CLIs, approved logins and models you have checked.
Give each profile its own lowercase name, even if models coincide.
Codex accepts optional `reasoning_effort` of `low`, `medium` or `high`.
Claude Code takes a full versioned model ID and, for three exact models,
an optional [`effort`](docs/questions.md#choose-a-model-option). Two profiles
can share a model and differ only in what they request:

```toml
[agents.quick]
provider = "claude"
model = "claude-sonnet-4-6"
options = { effort = "low" }

[agents.careful]
provider = "claude"
model = "claude-sonnet-4-6"
options = { effort = "high" }
```

Omit `methodology_reviewer` for a fresh process following the planner.
Omit `planner` to use the named `worker` or resolve it at the preview.
A saved question carries just its selected profiles and assignments.

To ask several agents [the same question separately](docs/questions.md#ask-for-separate-perspectives),
name a pool of profiles from `[agents]`. A profile can also carry a private `cost` rating of `low`,
`medium`, `high` or `unknown` and a short `description`. Every preview shows
the rating. An omitted one reads `unknown`, and none is a spending limit.

```toml
[agents]
codex-sol = { provider = "codex", model = "gpt-6.2-sol", cost = "low", description = "Quick checks." }

[pools.research]
agents = ["codex-sol", "codex-astra", "claude-fable"]
max_parallel = 2
```

**Development format change.** Version 1 now separates CLI settings under
`[providers.NAME]` from model choices under `[agents]`. Earlier `[codex]`
or `[claude]` tables are refused. Keep the original file and history intact.
See [which earlier decisions can be verified](docs/providers.md#development-history).

For campaigns, `tho` uses exactly one source and never merges them.

| Order | Source | Shown by `tho plan` |
| --- | --- | --- |
| 1 | `--environment FILE`, relative to the current directory | `explicit` and the file |
| 2 | `environment.toml` in `$THO_HOME` if set, otherwise in `~/.tho` | `home` and the file |
| 3 | A 300-second ceiling and no worker | `built-in` |

```sh
tho plan NAME
tho plan NAME --environment ./other.toml
```

Only a missing home directory or default file selects the built-in limits. If the
default file is unusable, fix it or pass `--environment FILE`. Managed
runs still need the original private home for their history. Use a
directory you own with mode 0700. A symlink at the home itself is refused,
even with a trailing `/` or `/.`.

`tho` never searches a project for operator defaults.
**A configured worker grants no permission.** Each run still
needs its provider grant and, for an investigation, the reviewed plan ID.
`THO_HOME` moves your run history and drafts as well as these defaults, so
a lab that sets it starts without any of them. See [the selection rules](docs/investigations.md#operator-settings).

## Ask for a candidate

You can also submit just a question, a pinned Git baseline, an evaluator
and a budget. The [scripted worker walkthrough](docs/investigations.md#ask-for-a-candidate)
creates a disposable checkout containing only `baseline.go`. You explicitly
enable one of two responses from the same local fixture. A real child
process writes the proposed Go file. No provider or credentials are used.

From the repository root with the release build and local Git installed,
run the trusted dedup example in its own service directory.

```sh
tho="$PWD/target/release/tho"
lab=$(TMPDIR=/tmp ./scripts/init-worker.sh)
export THO_HOME="$lab/state"
cd "$lab/research" || exit 1
"$tho" validate --environment ../ordered.toml
"$tho" plan propose --environment ../ordered.toml --json
id=$("$tho" run propose --environment ../ordered.toml --out "$lab/results/ordered" --detach)
"$tho" attach "$id"
"$tho" status "$id" --json
"$tho" replay --trust-local "$lab/results/ordered"
"$tho" daemon stop
```

The receipt accepts an **assignment**. The candidate starts pending.
Only after the writer settles and its response and file pass validation
does the run acquire a candidate digest. The evaluator then checks behavior.
See the [sorted control and sample report](docs/investigations.md#sample-report)
and [reproduce the crash after acceptance](docs/investigations.md#reproduce-worker-recovery).

To [switch between Claude Code and Codex](docs/investigations.md#switch-between-claude-code-and-codex),
change the operator file and preview the same pinned campaign offline.
For Claude Code, check the selected executable with
`tho preflight claude --environment ../claude.toml`. This runs only a
private login check. The owner repeats it before sending the assignment
and stops if Claude Code cannot confirm an active subscription login.
Generation needs the matching `--allow-provider claude` or
`--allow-provider codex` grant. `--allow-codex` is a generation-only alias.
An accepted proposal **pauses before any local evaluation**. Review the
exact file with `tho candidate RUN_ID` and approve its SHA-256 for that run.
The fixture's 240 seconds include review. Keep the build, PATH and tools
unchanged through resume.

Both adapters passed the [offline controls](docs/investigations.md#verify-the-adapter-offline)
with executable doubles and real Go. [Live Claude qualification](docs/investigations.md#use-one-claude-code-worker)
is pending. The [earlier live Codex run](docs/investigations.md#live-qualification)
passed all six cases and replayed after cleanup. See the
[provider guide](docs/providers.md) for the shared boundary and extension test.

## Start in one terminal and return in another

Use a [release build](#build-and-run-from-source) of `tho` on your PATH,
Linux or macOS, `/bin/sh`, `mv` and Go 1.21 or newer. **Only run trusted
code.** The launcher, evaluator and implementations run with your permissions,
without a sandbox or a memory limit.

**Terminal A** — From the repository root, use a fresh destination.

```sh
results=$(mktemp -d)
tho run examples/dedup/ordered.json --out "$results/ordered"
```

The view shows the accepted run ID, progress and original deadline.
Acceptance means the inputs have been saved. The result can still be pending.
Close the terminal, or press **q then Enter** or **Ctrl-C** to detach.
To stop the experiment itself, use `tho cancel RUN_ID`.

**Terminal B** — From any directory on the same host, use the ID from
`list`, including its `run-` prefix. No saved shell variables are needed.

```sh
tho list
tho attach RUN_ID
tho status RUN_ID --json
```

A finished run shows the result and bundle location immediately. Open
`report.txt` in that directory. The ordered example should pass all six
cases and record two timings. Bare `tho` in a terminal also shows the five
newest experiments above your drafts. Enter a run ID to attach or
**q then Enter** to quit. Enter alone refreshes the list.

To try a counterexample, return to the repository root and submit the
sorted implementation. Its receipt includes the ID and deadline. It should
be rejected for changing the order, with no timing calls.

```sh
results=$(mktemp -d)
tho run examples/dedup/sorted.json --out "$results/sorted" --detach --json
```

### Terminals and scripts

| Invocation | Behavior |
| --- | --- |
| `tho run` with terminal input and output | Submit once and watch. Closing the view leaves the run going. |
| `tho run` with redirected input or output | Run in the foreground and wait for the result. Interrupting requests cancellation. |
| `tho run --foreground` | Select foreground behavior even in a terminal. |
| `tho run --detach` | Return the durable run ID immediately after acceptance. Add `--json` for a machine-readable receipt. |
| Bare `tho` with terminal input and output | Ask for a question and show recent drafts and runs. Nothing starts. |
| `tho "SEVERAL WORDS"` with terminal input and output | Save that question as a draft and continue from there. A single word is read as a command. |
| `tho --review` with terminal input and output | Open the prompt, optionally with a quoted question, draft ID or proposal ID. New drafts request evaluator review. |
| Any of these three draft invocations with a stream redirected | Print an error or usage on stderr and exit 2. Nothing is saved. |

The question prompt uses the available space and falls back to plain text
on unknown or dumb terminals, or when it cannot fit. Set `NO_COLOR` to a
nonempty value for monochrome. `THO_UI=plain` only changes the welcome.
It has no effect on whether `tho run` watches a run.

When interactive `tho run` displays a final verdict, it exits 0 for a pass
or rejection and 1 for an unresolved result. Detaching after acceptance
exits 0. A successful `tho attach` also exits 0 for any verdict.

`--foreground` conflicts with `--detach` and `--json`. For `run`, JSON requires
`--detach`. Ordinary foreground runs with supplied candidates are inspected
and recovered by destination. Worker assignments and
[bounded investigations](docs/investigations.md#choose-one-follow-up)
always use the managed owner, including when a foreground client waits.
Use the run ID for controls.
Managed experiments use one execution slot across projects. Each submission
uses the calling shell's paths and tool search order. Both modes use the
same evaluator, process supervision and frozen inputs. JSON submissions
keep their five-minute budget and portable v1 record. Named campaigns
can request shorter budgets. Their records include the plan in v2 for
ordinary supplied candidates, v3 for scripted workers, v4 for Codex, v5 for
Claude Code and v6 for fixed predictions. Codex research uses v7 for
one proposal, v8 for the [optional challenge](docs/investigations.md#challenge-the-survivor)
and v9 when the challenge also enables `synthesis = "brief-v1"`.
Claude Code uses [v10 for those three modes](docs/providers.md#investigation-records-and-recovery).
Both runtimes use v11 for [adaptive direction](docs/investigations.md#let-a-director-change-course).
A waiting foreground client exits 1 with an unresolved result at a live
worker's review pause.

### Inspect and control an experiment

`tho list` shows the newest 25 submissions. Choose 1–100 with `--limit`.
Use `tho list --limit 10 --before RUN_ID` for the preceding page.
`list --json` returns an array. Pass the last entry's `run_id` as the next
boundary and stop at `[]`. New submissions leave that boundary in place.
Unavailable entries retain their IDs and diagnostics. Restart from the first
page if the boundary becomes unknown.

`list` and `status RUN_ID` use current snapshots when available. Otherwise
they read durable history without starting anything. Look for **last
recorded** or `service_health: "offline"` in a snapshot. An offline snapshot
cannot establish that an evaluator is running or has stopped. An empty list
is normal on first use. Inspection by destination also works offline.
Prefix a literal directory name shaped like a run ID with `./`.

`attach` refreshes about twice per second while work is active. Multiple
observers may come and go. A different build with the same protocol can
watch the run without replacing its owner. Losing a terminal or output pipe
disconnects only that observer. Check `outstanding`, `completed`, `cleanup`, `publication`
and `next_action` before making another decision.

| Command | Effect |
| --- | --- |
| `tho pause RUN_ID` | Persist the pause. The active attempt settles under `pause_pending`. A decisive result can still publish. |
| `tho candidate RUN_ID` | Write the exact accepted worker file to stdout. Redirect to a file for review. |
| `tho resume --trust-local RUN_ID` | Continue missing steps for a supplied or scripted candidate with the original build, tools and deadline. |
| `tho resume --trust-local --candidate-sha256 SHA RUN_ID` | Allow local evaluation of this run's reviewed CLI proposal only if its digest matches. |
| `tho resume --allow-provider NAME RUN_ID` | Authorize candidate generation only if no worker attempt was ever admitted. Your default must still match it, or add the original `--environment FILE`. |
| `tho resume --trust-local --allow-provider NAME RUN_ID` | Renew the original research grant for an unstarted turn or ready brief with matching settings. Local trust alone can finish a committed pair or skip a ready brief. |
| `tho retry --trust-local RUN_ID ATTEMPT_ID` | Authorize one more scripted attempt after a confirmed retryable failure. Use the ID shown by status. |
| `tho cancel RUN_ID` | Permanently close admission and ask the owner to stop the active group. Check `cleanup` for confirmation. |

A settled pause keeps the slot. The original budget includes pause and
downtime. Expiry with missing work leaves the result unresolved.
There is no queue or automatic retry. Foreground recovery cannot override
managed controls.

## Build and run from source

Install [rustup](https://rustup.rs/) and run these commands from the root of
[mess-hq/ShallowThought](https://github.com/mess-hq/ShallowThought).
Rustup selects the toolchain pinned in [rust-toolchain.toml](rust-toolchain.toml).
Install a C compiler too. For the walkthrough, put the resulting
`target/release/tho` executable in a directory already on your PATH.
The `rusqlite` dependency builds bundled SQLite so
Linux and macOS use the same database features without a server, SQLite CLI
or system SQLite development package.
The `toml` dependency reads and writes versioned definitions with Serde and
rejects duplicate keys. The CLI never executes a configuration script.

```sh
cargo build --locked --release
cargo test --locked --all-targets
./target/release/tho --help
./target/release/tho version
```

`tho version` prints the package version and, when available, the Git commit,
commit date and compiler version. To supply the commit and date when building
without Git, set `THO_GIT_COMMIT` and `THO_GIT_DATE` at build time.

## Check both examples in the foreground

Use Linux or macOS with `/bin/sh`, `mv` and Go 1.21 or newer on your `PATH`.
For `run` and for resuming unfinished checks, use only absolute directories
in `PATH`. Empty entries and relative paths depend on the step's scratch
directory. Some shells interpret `%` specially. The runner rejects all three
forms before launching a tool.
The [example](examples/dedup) uses only the Go standard library. The ordinary
Rust tests need no Go installation.

**Run only code you trust.** The launcher, evaluator, baseline and candidate
run with your local permissions. `tho` creates private working directories,
allows five minutes for the entire evaluation and captures up to 64 KiB per
output stream per step. It provides no sandbox, network isolation or memory
limit. Review source and diagnostics before sharing a bundle.

From the repository root after the release build, use a new output directory
for each submission. Its parent must exist.

```sh
tho=./target/release/tho
results=$(mktemp -d)
"$tho" run --foreground examples/dedup/ordered.json --out "$results/ordered"
"$tho" run --foreground examples/dedup/sorted.json --out "$results/sorted"
cat "$results/sorted/report.txt"
```

The [contract](examples/dedup/contract.json) requires first-occurrence order
and an unchanged input. Nil stays nil and an empty non-nil slice stays
non-nil. The evaluator also checks duplicates and already unique values.
The quadratic baseline must meet every explicit expectation before the
candidate runs.

The v1 evaluator returns a JSON array in contract order for each correctness
check. Each row must be an object with exactly one `name`, `actual` and
`after` field. Both samples distinguish `null` from `[]`. Each timing response
must be an object with a single `nanoseconds` field containing a nonnegative
integer. Positional rows and timing arrays leave the result unresolved.

The ordered set implementation passes all six cases. You get one elapsed
time per implementation for 16 calls on the same 4,096 integers with 1,024
distinct values. Timing excludes compilation and has no pass threshold.
The sorted submission claims to preserve order. Its first failure looks like
this.

```text
REJECTED
case      first occurrences
input     [3, 1, 3, 2]
expected  [3, 1, 2]
actual    [1, 2, 3]
timing    skipped
```

To try another implementation, copy the example directory. Put a single
Go file defining `func dedup([]int) []int` in `package main` beside
`ordered.json`. Change only its `candidate` filename and `claim`. The
submission cannot select checks, a workload or a command.

## Troubleshooting managed experiments

**Start with `tho list` and `tho status RUN_ID`.** If a view disconnected,
`tho attach RUN_ID` can reconcile the journal and finish publication from
established evidence. Starting or reconnecting never authorizes a worker
or evaluator call. An interruption between steps needs an explicit
trusted resume with the original executable and tools. Follow `next_action`
for the matching [resume command](#inspect-and-control-an-experiment).
Recorded pauses and cancellations survive restarts.

If an acceptance reply was lost, inspect the original destination and ID
first. Repeating the same named plan or the same six JSON submission
inputs at the same destination recovers the original ID and deadline.
Changed plans or inputs conflict. If a frozen journal
cannot reopen, restore access and keep the original mapping. The owner
must verify the ID and destination before dispatch or control.

The local daemon starts automatically in an independent session. Its idle
timer starts after work, including publication and worker cleanup, and
live observation have settled. It exits after ten minutes of inactivity.
Polling views have a 1.5-second grace period for missed refreshes. Health
probes and incomplete requests cannot keep it alive. Startup, negotiation
and reconnection share a ten-second client wait bound.

- `tho daemon status` checks readiness without starting or extending the
  service. `tho daemon start` explicitly ensures availability with the same
  idle policy. `tho daemon stop` stops an idle owner, including a settled
  pause. It refuses during execution.
- A new build can replace a verified idle owner cooperatively. A busy owner
  must finish first. If the existing version cannot negotiate a safe handoff
  (including ST.1c), use its original binary to inspect and stop it when
  idle. Preserve unknown endpoints. A timeout or a recorded PID cannot
  establish that the owner is gone.
- Use one account on one trusted host. The private `~/.tho/` directory
  contains `runs.sqlite3`, `daemon.sock`, an endpoint identity marker and
  your optional `environment.toml`. Your drafts, proposals and review history live in
  `drafts.sqlite3`, and personal copies live in `investigations/`. For isolated use, set `THO_HOME` to
  the same absolute, private directory in each shell. It replaces the run
  history, operator defaults and drafts. Its parent must exist. Use mode 0700
  and a short UTF-8 path that fits a Unix socket name. You can still inspect
  history with `list` and `status` at mode 0500. Restore mode 0700 on the
  original directory before resuming work.
- The index locates runs. Each recovery journal holds progress and evidence.
  Listing reads only the requested page. Startup and admission check the
  whole history. If a mapping is unavailable or mismatched, preserve the
  index, original recovery directory and output together.

**If cleanup is unconfirmed**, a writer or evaluator may have outlived the daemon.
Keep the slot blocked and preserve the scratch files. Account for the
process tree and any effects independently. Neither lock release, a PID,
nor deadline expiry establishes that it stopped. Never signal a remembered
PID. There is no force release. Only after accounting for all work and
preserving the evidence should you retire that environment and authorize
a new experiment in a fresh one. Lost planning and review calls have a separate procedure.
No later step uses its output, so you can [record your accounting](docs/questions.md#account-for-a-lost-call)
from its draft and keep the home.

For normal cleanup, check every mapped run and copy any bundles you want
to keep. Once all work is accounted for, stop the daemon. Copy
`environment.toml` elsewhere if you want to keep your defaults, then retire
the private directory and its mapped private siblings together. **This also
removes your drafts, proposals, sources, review receipts and personal questions.** To keep them, first copy
`drafts.sqlite3` and `investigations/` elsewhere with every `tho` closed.
Removing individual mapped journals leaves the service unable to account for
those runs. Portable replay needs none of this private state.

## Inspect and recover an interrupted foreground run

Use the original `--out` path, even if the bundle directory never appeared.
For example, after starting the ordered run above, these commands also work
in a new shell with the same `results` path and build.

```sh
tho=./target/release/tho
"$tho" status "$results/ordered"
"$tho" status "$results/ordered" --json
"$tho" resume --trust-local "$results/ordered"
"$tho" replay --trust-local "$results/ordered"
```

`status` runs no evaluator and leaves the run untouched. It shows the run ID,
original deadline in Unix milliseconds, completed steps, any outstanding
attempt, result, publication state and next action. JSON also includes attempt
IDs and the owner flag. A null result means no final decision yet. Inspect
the code you trust before granting `--trust-local` to `resume` or `replay`.

* **Interrupted between steps.** Resume uses only frozen bytes. After
  `version`, `baseline` and `candidate`, ordered needs just `baseline-time` and
  `candidate-time`. Sorted already has a counterexample and needs no more
  invocations. Keep the same `tho` executable, `PATH` and toolchain. The local
  check fingerprints the executable, shell and the paths and contents of
  executable `go` and `mv` files in search order, including possible fallbacks.
  If a tool changes, restore the original setup before resuming. Keep tools
  stable during execution and maintain any other custom launcher dependencies
  yourself.
* **Active owner or uncertain launch.** Wait for an active owner. If an
  intent remains without a completion after owner death, the evaluator may
  still be running. Even an elapsed deadline or absent PID cannot prove what
  ran. Recovery keeps the attempt blocked. Preserve the state and scratch,
  investigate the process tree and any effects independently, and never
  signal a process based on a recorded PID. Only after accounting for the
  work, use a new destination for a separately authorized experiment.
* **Cancellation or expiry.** The original budget includes downtime.
  Ctrl-C, termination and hangup request cancellation. A recorded stop closes
  admission. Resume can still publish an established result. A missing
  required measurement leaves the evaluation unresolved. A stop before
  launch appears in the record as a failed step with empty streams and is distinct
  from a completed invocation in local status.
* **Publication trouble.** Resume verifies every file before acknowledging
  a matching rename. Repeating it on a published result runs nothing.
  Preserve a conflicting output and move it aside before resuming an
  unpublished run. Restore a missing acknowledged bundle from a copy.
  If state is damaged or a write fails, keep the whole recovery directory,
  address the storage problem and inspect again. Do not edit the database,
  restore an older execution checkpoint or retry an uncertain attempt.

### Private state and cleanup

For `--out /path/ordered` the private sibling is `/path/.ordered.tho/`.
Keep it in place. Its `run.sqlite3` database holds the frozen inputs, hashes,
build, destination, deadline and up to five attempts. Short SQLite transactions
commit each intent before spawn and its bounded outputs and elapsed time
before another dispatch. An OS lock allows one execution owner. Concurrent
`status` calls share access while loading an idle run. If `resume` reports
that inspection is in progress, run it again after inspection finishes.
Only committed evidence drives assessment. If a crash left a rollback
journal, each inspector lets SQLite recover a private temporary copy
without modifying the originals.

Foreground state is retained until you remove it. It can contain code, diagnostics and
scratch caches left by a killed process. After checking a published bundle
and confirming there is no owner or outstanding work, you may delete just
its hidden sibling. This ends status and recovery for that run. Replay needs
only the portable bundle. Use a functioning local filesystem and a reliable
host clock. Power loss, isolation and automatic retries are outside this model.

## Inspect and replay a result

`tho` freezes the files before executing them. It publishes the completed
directory in one rename and refuses to replace an existing result. Start
with `report.txt`, then follow the case name in `candidate.stdout` and
`baseline.stdout` to the inputs and expectations in `contract.json`.
The bundle contains the exact `candidate`, `baseline`, `evaluator`,
`evaluate.sh` and `submission.json` bytes.
If the rendered report would exceed 1 MiB, it shows marked previews of
long fields. Read the full claim in `submission.json` and the full observations
in the raw output files.

The versioned `record.json` lists the build, commands, status, elapsed time,
SHA-256 digests and verdict. For named campaigns it also contains the
[effective plan and definition digests](docs/investigations.md#what-the-plan-id-covers).
For a generated candidate, inspect `worker.attempts` for ownership, elapsed
time and the terminal event. Live worker records contain the normalized
response, available usage and any observed model. A Claude cost estimate
does not establish billed charges. Provider transcripts are discarded.
Replay verifies this evidence
and uses the retained candidate without Git, the worker or service state.
Each attempted step has raw `.stdout` and
`.stderr` files, including the tool version in `version.stdout`. The report
is generated from this evidence. `record.sha256` checks the record itself.
These checks can detect damage. They cannot identify who supplied the code.

Use `tho verify BUNDLE` to check the record, captures, verdict and exact
saved report without launching tools. For investigations (v6–v11) the
default text now leads with the finding. A candidate can fail even when
research is complete and the evidence verifies. The
[guide to reading a result](docs/investigations.md#read-a-verified-result)
explains what each status means.

| Command | What you get |
| --- | --- |
| `tho verify BUNDLE` | The question, verdict, decisive checks, stop reason, uncertainty and attempt totals. |
| `tho verify BUNDLE --details` | The same conclusion followed by citations, claims, predictions, scores, observations and attempts. |
| `tho verify BUNDLE --verbose` | The previous text output, including the verification header and full audit report. |
| `tho verify BUNDLE --json` | The unchanged checked record. Use this for automation. |

Fixed experiments (v1–v5) keep the original report in all three text
views. Choose at most one option. Verification returns 0 for any valid
record, including a rejection or an unresolved result. Invalid evidence
returns 1 with only a diagnostic on stderr. Conflicting options return 2
before any file is opened. Replay refuses an unresolved run. Neither
verification nor replay calls a provider.

Copy just the binary and bundles to a fresh directory on the same host.
`--trust-local` explicitly permits execution of the retained code.

```sh
portable=$(mktemp -d)
cp "$tho" "$portable/tho"
cp -R "$results/ordered" "$results/sorted" "$portable/"
(
  cd "$portable" || exit 1
  ./tho verify ordered
  ./tho replay --trust-local ordered
  ./tho replay --trust-local sorted
)
```

Replay verifies the files and recomputes the original verdict from raw
observations before launching anything. It repeats the correctness checks
from the frozen bytes and compares every case, including the input after
each call. It skips fresh timing and leaves the bundle untouched. Recorded
command strings are never executed.

| Exit | Meaning |
| --- | --- |
| 0 | Help, version, inspection, accepted service operations, a completed pass or rejection, or an agreeing replay. Results go to stdout. |
| 1 | Runtime failure, invalid evidence or replay disagreement. A broken baseline, tool error, timeout or malformed output leaves the comparison unresolved. |
| 2 | Usage error, including a missing command in a script, missing or mismatched investigation approval, or missing resume or replay consent. |

Diagnostics go to stderr. An unresolved evaluation saves its available
observations and diagnostics. Replay refuses to retry it automatically.

Run `./scripts/check-dedup.sh` after the release build for the explicit Go
check. It swaps candidate bytes under one filename, checks failures, copies
both bundles, deletes the original fixture copy and scratch directories,
then tests replay and refuses damaged evidence.

### Repeat the interruption checks

The ordinary tests use subprocesses and controlled observations without Go.
For the real Go check, build release first. The opt-in test kills a foreground
CLI test process with SIGKILL at a committed checkpoint, removes the fixture
copy, and counts Go calls through a separate logging wrapper. It resumes in
a fresh process, then copies the bundle and release binary away, deletes the
originals and checks independent replay. The synchronization hooks compile
only into library tests.

```sh
cargo test --locked --lib interruptions
cargo build --locked --release
cargo test --locked --release --lib recover_go -- --ignored --nocapture
```

### Repeat the service checks

The ordinary suite uses isolated service directories, real pseudo-terminals,
controlled shell builtins and independent invocation logs. It covers lost
clients and replies, races, durable controls, daemon death during execution
and the gap between bundle rename and acknowledgement. The existing
`rustix` dependency supplies polling and the test-only pseudo-terminal APIs.

```sh
cargo test --locked --test managed -- --nocapture
cargo test --locked --lib interruptions::daemon -- --nocapture
```

The opt-in checks cover the five-minute deadline across downtime, trusted
Go resumption and the full two-terminal Go walkthrough. The last check
waits for the production ten-minute idle interval. The Go wrapper counts
calls separately from the journal. Ordered needs five, sorted needs three.
The tests remove the source and private state before replaying each
copied bundle with a copied release binary.

```sh
cargo test --locked --test managed paused_wall_clock_expiry -- --ignored --nocapture
cargo test --locked --release --test managed managed_go -- --ignored --nocapture
cargo test --locked --release --test managed transparent_go -- --ignored --nocapture
```

To check compatibility, build the ST.1b and ST.1c merge commits separately.
Run the following in a fresh checkout after building release. The test uses
the debug executable for a second, independently built lifecycle owner.

```sh
prior=$(mktemp -d)
git worktree add --detach "$prior/b" dcfd76639f7056cf4b785dcbe88390852b2efa45
git worktree add --detach "$prior/c" 9cb7d02e936b625b77be7a0a98f4e57cee7c355c
(cd "$prior/b" && cargo build --locked --release)
(cd "$prior/c" && cargo build --locked --release)
cargo build --locked
THO_ST1B="$prior/b/target/release/tho" THO_ST1C="$prior/c/target/release/tho" \
  THO_OTHER_BUILD="$PWD/target/debug/tho" \
  cargo test --locked --release --test managed cross_version -- --ignored --nocapture
git worktree remove "$prior/b"
git worktree remove "$prior/c"
```

See the [contributor guide](AGENTS.md) for engineering rules and checks, the
[roadmap](ROADMAP.md) for the evidence each milestone requires, and the
[Apache-2.0 license](LICENSE) for terms of use.

See the [Ministry artwork guide](assets/brand/) for portraits, terminal grids and MESS attribution.
