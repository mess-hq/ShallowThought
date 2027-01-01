# Questions, drafts and plan review

Running `tho` in a terminal records what you want to know. Start with the
[one-minute walkthrough](../README.md#start-with-a-question). This guide has
the details. Capturing, editing, copying, reopening or inspecting a question
works locally without a provider or a running service. The same is true
of inspecting a plan, comparing revisions, approving and withdrawing.
Provider work requires a separate [planning grant](#ask-for-a-proposal)
or a grant for **one** question, correction or round of
[separate perspectives](#ask-for-separate-perspectives).
A link stays text. Nothing in this workflow runs the project.

## At the first prompt

Run `tho` for quick capture. Use `tho --review` or
`tho --review "Why does Sweep use more CPU than gdu on Linux tree summaries?"`
to set `review_required = true` on new drafts, including drafts created
with `/open`. The imported file stays untouched. Either command requires
terminal input and output. You can quit as soon as the draft is saved.

Bare `tho` and `tho --review` open the Ministry welcome on a clean terminal
pane. The header spans the top, recent work appears below it and the
question and `› ` prompt sit at the bottom. Long lists scroll normally.
After resizing, press Enter on an empty line to clear the visible pane
and redraw at the new size. The welcome stays still while you type.
Saved scrollback is left alone.

![An 80-column welcome with the employee at top left, the sunburst above MESS at top right and the question prompt on the last row.](welcome.png)

*Rendered from an 80 × 24 terminal capture with simulated iTerm2 capabilities.*

On a direct kitty or iTerm2 terminal, `tho` can show the portrait and the
Ministry sunburst centered above MESS. If the seal would cover text,
MESS stays on the title line. Inside a multiplexer, over SSH or when
image support is unclear, `tho` uses Unicode blocks. Kitty also needs the
terminal to report its pixel size so the portrait stays square. Smaller
windows get a compact mark or just the words. A nonempty `NO_COLOR` keeps
the layout in monochrome without images.

Use `THO_UI=plain tho` for the plain line interface. This choice lasts for
that invocation. An empty or unrecognized value leaves selection automatic.
An unknown or dumb terminal, missing dimensions or too little room for the
prompt also selects plain output. The same commands work in every layout.

| You type | What happens |
| --- | --- |
| A question | It is saved as a new private draft. |
| A complete `draft-…` ID | That draft reopens as it was last saved. |
| A complete `proposal-…` ID | Verify the local record digest and open the exact proposal. |
| A complete `run-…` ID | You [attach](../README.md#start-in-one-terminal-and-return-in-another) to that run. |
| `/open`, `/open NAME` or `/open FILE` | A new draft starts from a [reusable copy](#open-a-copy). |
| Enter alone | The lists refresh. They do not change while you type. |
| `/help` | The commands are listed. |
| `q`, Ctrl-C or Ctrl-D | The session ends. |

A malformed ID or an unknown command is an error and is never saved as a
question. To ask about text that looks like one, start the line with a space.
`q` leaves from every later prompt too, so it cannot be a whole answer.

The five most recently changed drafts are listed. Older drafts still open by
ID. If the runs cannot be listed, the session says so and you can still write.

## Refine a draft

| Key | Effect |
| --- | --- |
| **E** | Replace the question. |
| **C** | Add a line of context. |
| **W** | Replace the context. `/clear` removes it. Shown once there is some. |
| **R** | Request a review of the plan and evaluator before anything runs, or withdraw the request. |
| **G** | Preview an optional request for a proposal. |
| **V** or **V N** | Read the latest request or request number N and its sources. |
| `review` | Open the latest proposal for review. |
| **L** | Reload the saved draft and planning status. |
| **X** | Ask the owner to cancel the active request shown on this draft. |
| **A** | Record that you accounted for a call whose result was lost. Shown only for such a call. |
| **Enter** | Finish and choose whether to make a reusable copy. |

**R** edits the draft preference. An edit with **E**, **C**, **W** or
**R** retires any earlier approval for good, even if you undo the edit.
When the current plan is approved, the edit first names that decision
and waits for a new code. Enter keeps the approval and discards the
edit. Neither setting approves anything. To revoke a decision while
keeping the same brief and sources, use `withdraw` in
[plan review](#review-a-plan).

`tho` confirms a change only after it is on disk. If the terminal
closes or the machine stops, the last confirmed version reopens. In normal
terminal editing mode, one Ctrl-D ends the session and discards any text
you had not finished with Enter.

**Text limits.** The question and the context can each hold 4,096 bytes. A
terminal keeps less in one typed line, about 1,000 bytes on macOS and 4,000
on Linux. A line that reaches the limit is refused whole, never shortened.
Add context in several steps, or put long text in a TOML file and open that.
Line breaks and tabs are kept. Other control characters are refused, such as
those an arrow key can type.

**Pasting.** Wait for `›` before answering. After showing each question,
menu or file preview, `tho` clears queued input and then prints `›`. This
also applies after a menu choice, a blank reply or a rejected line. It
reports any complete lines it dropped. Text that arrives later can count as
a new reply.

## Two terminals on one draft

If another terminal has saved a newer version, your change is not saved and
the newer version stays. Type **L** to load it, then make your change again.
Copy your text from the screen first if you want to keep it.

Both kinds of copy require the saved revision you see. `tho` checks it at
Finish and again after you confirm, before writing the copy. If the revision
has changed, press **L** to load it, then finish and confirm a fresh preview.
This also applies if only the review request changed. Enter keeps the draft
private. If the draft cannot be checked, no copy is made.

## Choose agents

Start with your question. You can capture, inspect and save it with no
providers configured. A real request needs [an agent](#set-up-an-agent).
The offline [Sweep #92 rehearsal](../examples/planning/methodology-92/)
uses disposable homes and scripted CLIs.

| Request | Planner | Methodology reviewer |
| --- | --- | --- |
| **G** | Select sources if present, then propose | Review a new plan |
| `ask` | Answer one question | No call |
| `change` | See your correction and any saved critique, then respond | Review only a changed plan |
| `request` | No call | Supply a missing assessment |

The planner defaults to `roles.planner`, then to the named `worker`.
A single eligible choice needs no menu. The preview and export use the
same rules. Eligibility checks the configured executable and login
directory settings locally. It spends no calls and cannot establish
whether the CLI is signed in. If several profiles qualify without a
default, choose one by name or number. An explicit unavailable choice
requires a replacement or cancellation. There is no automatic fallback.
Omitting `methodology_reviewer` means **Same as planner**. Naming a profile
pins it even when both agents currently use that profile. A review always
gets a fresh process.

Type `agents` in the draft or at the confirmation prompt for any of the
four requests. Pick a role and a replacement. Check both assignments,
including any model options. On a new investigation choose **1** to apply
and remember them as defaults, **2** to keep them with this draft only,
or **3** to cancel. The worker and unrelated profiles stay as they were.
Draft choices survive a restart. A settings change alone cannot replace
an assessment, retire an approval or authorize any work. At a request
preview, read the revised disclosure and use only its new code.

### Set up an agent

Run `tho setup`, or press **G** and choose **1** when no agent is configured.
Both edit your [private settings](../README.md#set-your-operator-defaults-once)
and neither needs a running service. Enter alone cancels at any point.

- **Setup runs nothing.** It looks for `codex` and `claude` in the absolute
  directories on your PATH and shows the file it found. With several you
  choose. With none you can enter an absolute path. When you choose a CLI,
  the summary shows the absolute path and version to save, even if your
  file previously named just `codex` or `claude`. If that file disappears,
  setup waits for your choice, even if another copy is on your PATH.
  Opening setup alone leaves existing command names unchanged.
- **You declare the version and model.** `tho` checks only their form.
  Sign-in, model access and billing stay unknown until a request runs.
- **One profile is enough.** The reviewer follows the planner in a fresh
  process. Naming that same profile as reviewer keeps it there when you
  change the planner.
- **More options** hold the rest. Cancelling a new profile at the model
  prompt also discards the CLI change you made for it. A profile you add
  stays in the catalog without a role. You can rename a profile until you
  save it, because drafts and copies may use saved names. A new model
  drops the old rating and note.
- **Shared entries name what they reach.** Changing a profile or CLI lists
  the other roles, the campaign worker and the pools that use it. The time
  limit also applies to campaigns that use these defaults.

**Editing while work is pending.** A preview is bound to the exact settings
file, including your private notes. After a real edit, open previews expire
and a call that has not started yet is not sent. The saved plan stays. Type
`request` in its review to ask for a missing assessment. Saving without a
change leaves the file untouched and stops nothing. This includes switching
back to a planner inherited from `worker` or restoring the default time limit.

**Conflicts.** If another terminal changed the settings after you opened
them, your save is refused and theirs stays. If the question changed during
setup, you return to the draft and **L** loads the newer version. A draft
that already names an agent keeps it, whatever you save as defaults.

Setup never replaces a file it cannot read, one in an earlier format or a
symlink. Correct the named line, or move the file aside and start again.

### Choose a model option

A profile can request one option from its CLI. Under **More options**, choose
**4** and the profile. **E** sets the effort for Claude Code and **R** the
reasoning effort for Codex. Setup offers it only where the exact model has
confirmed values.

| Provider | Exact model ID | Option | Values |
| --- | --- | --- | --- |
| Codex | Any accepted ID | `reasoning_effort` | `low`, `medium`, `high` |
| Claude Code | `claude-sonnet-4-6`, `claude-opus-4-6` | `effort` | `low`, `medium`, `high`, `max` |
| Claude Code | `claude-fable-5` | `effort` | `low`, `medium`, `high`, `xhigh`, `max` |

Any other Claude model runs without an effort. A newer version may support
one, but `tho` refuses the pair until its row is confirmed. Claude Code
itself [lowers a level that a model lacks](https://code.claude.com/docs/en/model-config#adjust-effort-level)
without failing, so a wrong pair is refused before it is saved or sent.

- **Enter keeps the current value. `default` clears it.** A cleared option
  is left out of the file and of the command. `tho` never writes the word
  `default` or guesses what the CLI does without an option.
- **Clearing one option leaves the rest.** Other keys and their comments
  stay as you wrote them. If the cleared key has its own line, comments
  directly above and beside it go too. One set apart by a blank line stays.
- **Clear the option before an incompatible model change.** Setup names the
  conflict and keeps the profile as it was until you do.
- **A change is a new configuration.** The old rating and note go, open
  previews expire, and a pool refuses two members that become identical.

Every preview shows the option before you approve. A planning, review or
research approval covers that exact value. Candidate generation works
differently: `--allow-provider` accepts the settings file as it stands when
you submit, so preview again after an edit. The accepted plan and status
name the level that was requested.

It is only a **request**. Managed settings or an account policy can apply
another level, and no observation confirms which one ran. A higher level
promises no better answer, speed or price.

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
runs one agent at a time. A single pool needs no further setting. With
several, name one as `research_pool` under `[roles]` or choose it under
`agents`, with the same choice between your defaults and this draft.

A plan or a saved copy keeps its pool, order and models. Later edits to
your defaults cannot redirect it. Your current ratings apply only while
the name, provider, model and options all match, and read `unknown`
otherwise. The lower of the saved limit and your limit for the same pool
applies. A saved pool you have not configured runs one agent at a time.

## Ask for a proposal

Try the [offline walkthrough](../examples/planning/README.md) first.
Both Codex and Claude Code can plan or review. No provider starts while
you browse, choose, inspect or save. Before each authorized Claude Code
call, a separate private subscription check receives no prompt. A failed
check stops that call.

1. Press **G** and check the original directory. Choose **D** to build a
   local inventory there, **B** to use only the brief or Enter to cancel.
   Reopening elsewhere never substitutes the new directory. A moved,
   inaccessible or replaced checkout can leave only the brief available.
2. Read each recipient, model, deadline, maximum calls and brief. **I** shows
   every eligible relative name, range, SHA-256 and excerpt before you
   share anything. Control characters are escaped for display. The preview
   reports omissions, shortened excerpts and limits. Check the text for
   secrets and untrusted instructions. You can always cancel and choose **B**.
3. Type the fresh code to allow `planning-v2` for this request.
   Inspecting the files generates a new code. Enter alone, a delayed `y`,
   a wrong code, a rejected line or an interruption at this prompt cancels
   the request. The code is separate from every export confirmation.
   The owner checks the displayed draft, frozen material, operator settings,
   budget and request number again. If another terminal edited the draft,
   press **L** and preview again. No call was spent on that stale request.
4. After `Planning started`, close the terminal if you like. The private
   service owns the work. Reopen by draft ID, or use **L** to refresh. **X**
   requests cancellation of the displayed job. Check its final status.
   Closing the terminal after granting permission does not cancel a job.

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

The summary names the decision, first test, rationale, remaining uncertainty
and permissions, or asks a focused question and explains why. **V** shows
the original brief, competing hypotheses, comparisons, predicted outcomes,
correctness checks, stopping rules, resource estimates and sources. A
checked citation links an exact quote to lines in the supplied excerpt.
You still need to assess the claim. Suggested thresholds have no authority.
For a clarification, edit the draft and explicitly request a new proposal.

**V 1** opens the first request even after a later failure. A proposal
belongs to the exact draft revision the owner accepted. Any subsequent
edit, including only changing **R**, makes that proposal historical. You can
keep editing while planning runs. The latest draft and the original reply
remain available side by side. No selection or proposal is retried on
reopen. A `proposal-` ID has no execution or approval authority.

The saved brief is the canonical version 1 TOML below, with trimmed
question and context, absent empty context and explicit review preference.
Its SHA-256 is separate from the imported file hash, directory, draft ID,
revision and inventory digest. Reopening checks the record digest, frozen
inputs, schema and request hashes, call order, deadline, reply validation
and citations locally. This detects damage, without authenticating who
created the record. Model and token observations can be missing. A billed
cost remains unknown even when the CLI reports usage.

## Review a plan

Reopen the draft or press **L** after planning. With **R** set or
`--review` on the command line, a current plan opens first. Otherwise
read the short summary and type `review`. To go straight to one record,
run `tho --review proposal-…` or `tho --review draft-…` with the complete
ID in the same private home. Existing drafts keep their original text,
preference and revision. Use **V N** to find an earlier proposal ID.

**Can the observations settle this decision?** Every new or changed
plan needs an independent methodology review before approval, with
either value of **R**. A fresh process using the configured model
considers the frozen design, question, selected evidence and applied
corrections. It receives no earlier verdicts or discussion. The two
processes can share biases. Check the reasoning yourself.

| What you see | What to do |
| --- | --- |
| Ready for your decision | Read the limits. You can approve the full design even if collecting evidence still needs permission or a budget. |
| Revision needed | Inspect the blocker and smallest proposed repair. Use `change` to alter the claim or method, or stop. |
| Clarification needed | Answer the focused question with `change`. Edit the draft for a new objective or different sources. |
| Pending or incomplete | Read `method` for the reason. Reload an outstanding call, account for a lost one, or use `request` when available. A failed assessment leaves the plan intact. |

The [offline Sweep #92 session](../examples/planning/methodology-92/)
holds the evidence fixed. One matched pair can tell you whether a
sampler distinguishes two activities. It cannot establish a repeatable
cause of excess CPU. Only a new or changed plan gets another verdict
once a valid assessment is saved.

| Type | Effect |
| --- | --- |
| `show` or `show v1` | Read the complete current plan or a specific version, including the frozen question, corrections, permissions, source IDs and digests. |
| `method` or `method v1` | Read the saved critique of this revision, its conclusions, limits, checked references and assessment digest. No call. |
| `request` | **Potentially billed.** Preview one read-only review of a current revision with no usable assessment. The planner stays out of this request. |
| `sources` | Read the archived lines. Check whether each cited passage supports the agent's inference. |
| `history` | Inspect revisions, prior decisions, questions, answers and attempt accounting. |
| `diff` or `diff v2` | Compare the selected plan with its parent locally. Minus lines are old values and plus lines are new. Array indices start at one. |
| `ask` | **Potentially billed.** Ask one question. A grounded answer or explicit unknown leaves both the plan and any approval unchanged. |
| `change` | **Potentially billed.** One correction and, only for changed plan content, one fresh review. The replacement starts unapproved. |
| `perspectives` | **Potentially billed.** Ask several agents one question [separately](#ask-for-separate-perspectives). One call each. The plan and any approval stay unchanged. |
| `perspectives 1` | Read a saved round with its predictions, checked quotes and accounting. No call. |
| `approve` or `withdraw` | Preview a local decision and confirm with its own code. |
| **L**, **X**, **A** | Reload this proposal, cancel a pending call or [account for a lost call](#account-for-a-lost-call). |
| `help`, `back`, `q` | List controls, return to the draft or quit. |

**Question the reasoning.** Type `ask`, then “Why not just try the 25 µs
poll first?” Read the recipient, requested model, time limit and material.
**I** shows the exact JSON and schema, then replaces the code. A question or correction
includes the frozen brief, plan, selected excerpts, applicable corrections
and your message. The preview identifies the latest usable exchange by
number, action and revision when one is included. Check `history` before
referring to an older answer. No new project files or URLs are read.

Only the current code grants the displayed operation. A question
takes one call and leaves the plan and critique unchanged. Calls may
be billed even on failure. All calls in one operation share 300 seconds
or the operator's lower limit. Cost is unknown. Stale inputs, settings or review state stop
admission. Press **L** to see the outcome, or quit and return. Queued
input is discarded before confirmation. A blank line, `y`, a wrong or
old code, Ctrl-D or interruption grants nothing. A grant for planning
never carries over. There is no automatic retry or fallback.

**Correct the design.** Type `change`, then “Make this a feasibility check
only. Keep all filesystem checks.” The planner receives the saved critique
when one exists, so “Apply the suggested correction” also works. Check the
actual changes. If the planner asks for clarification,
answer with another `change`. The unresolved requests travel with the
next turn. A clarification, refusal, identical plan or invalid reply
leaves the revision alone. A replacement retains the applicable researcher
messages verbatim. Those statements are distinct from measurements.
Check the local diff even if the summary looks right. Compare predictions,
correctness checks, costs, stop conditions and outstanding permissions.
Use `back` and edit the draft for a different objective or source set,
then request a fresh proposal. Oversized inputs are refused in full.

### Ask for separate perspectives

Type `perspectives` on a settled plan for a second explanation. The
[offline Sweep #92 session](../examples/planning/perspectives-92/) asks two
agents what could explain the CPU gap. One suspects polling, the other tree
construction, and the cause stays unresolved.

1. Type one question. The pool then appears with each model, cost rating
   and your notes. Nobody is selected for you. Type numbers, names or `all`.
   One agent is enough. If an agent you name cannot start, `tho` says why
   and asks again. It never drops or replaces one. If the pool, a model, a
   rating or your settings file changed while you were choosing, `tho` lists
   what changed, discards your answer and shows the current pool. Nothing is
   sent. Choose again, even if the name or number looks the same.
2. Read who receives the material, the maximum calls by rating, how many
   run at once and the shared deadline. **I** shows the exact input. The
   billed amount is unknown.
3. Type the fresh code. It authorizes exactly the agents marked `[x]`, as
   shown. A change to the plan, pool, models, ratings, limits or settings
   file first needs a new preview.

Every agent gets the same question, saved brief and any selected excerpts in a
fresh process and workspace. Nobody receives the plan, corrections, critique,
earlier replies, your ratings and notes or the other names. A third agent
waits for a free place under the original deadline.

Answers appear together once the round settles, in the order of the pool.
Each gives an explanation, checked quotes, a prediction and the smallest
observation that would weaken it, or says `unknown`. `tho` prints the replies
side by side and makes no call to summarize them.

**Ask about your own account.** You can share only the brief with **B**, or
the planner can select no sources. The agents then reason from what you
wrote. A hypothesis must quote your original question or context word for
word, and `tho` labels each quote `researcher-provided`. A quote shows what
you wrote. It does not show that it is true. With one or more excerpts, only
checked source quotes count and a quote from the brief is refused.

```text
› What could explain the difference?
3 independent responses requested · up to 3 model calls
Each agent gets the same question and saved brief in its own workspace.
Basis · researcher-provided brief. No excerpts were selected, so a hypothesis must quote your original question or context.
A checked quote shows what you wrote. It does not show that it is true.
› perspectives 1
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

These replies are scripted. The context was `The slowdown appears only on
the first scan.` Nobody has timed a scan, so the cause stays open.

**Weigh the answers yourself.** They are hypotheses. Agreement supplies no
independent measurement. A round cannot change the plan, clear a blocker,
approve or start anything, and no reply travels to another agent. Use
`change` to request a correction in your own words.

**Read an incomplete round.** Valid answers stay visible when another agent
fails. A missing or invalid reply never counts, and the round reads
`incomplete coverage`. **X** cancels the whole round, including agents still
waiting. Accounting separates calls that may have been billed from those
stopped before the prompt was sent and those never started. Nothing is
retried or handed to someone else. After a lost owner,
[account for it](#account-for-a-lost-call) once for the round. Answers that
had already arrived are kept.

### Recover, decide and withdraw

**Recover an incomplete review.** A plan is saved before the reviewer
starts. If the service stops between phases, reopening shows the plan
without spending the unused call. Invalid references, contradictory
findings, oversized replies, provider errors, cancellation and timeout
cannot authorize approval. For a lost call, [account for it first](#account-for-a-lost-call).
Use `request` and check the preview to spend one new call without
regenerating the plan. Current disclosure rules still apply. Approval
requires a usable assessment of the current revision.

**Approve one revision.** Return to the latest plan with **L**. Type
`approve` and check the full design, critique, plan and assessment SHA-256
digests and evaluator review choice.
Any still-unapplied request is excluded. Type the new code only if that
exact version is acceptable. A pending correction blocks approval. If
another terminal changes the draft, proposal, plan or decision, reload
and inspect again. A new proposal request retires the previous one, even
if the new attempt later fails. The **G** preview names an approval it
would retire directly above its code. A draft edit asks for a code of
its own. Older versions and decisions stay in history. A receipt never
transfers to a different draft or plan.

**Two terminals on one draft.** A code retires only the decision shown
with it. If another terminal withdraws that approval, or approves again
before you confirm, nothing is saved or started. The other terminal's
decision stays exactly as it was, even if it covers the same plan. Press
**L**, read the new prompt and confirm again if you still mean it. An edit
that asked for no code is held to the same check when it is saved, so it
cannot retire an approval recorded a moment earlier. If the approval
cannot be verified, `tho` refuses the edit or request and says why.

The receipt names the local human decision, time, reviewer call and
assessment, plan and proposal digests. Evaluator review is required if the frozen brief requested it
**or** you approved in a `--review` session. Reopening without the flag
keeps that decision. If the terminal closes before you see the receipt,
reopen by proposal ID and read `history` before acting. This works
without the checkout, operator file, provider or service.

**Withdraw before correcting an approved design.** Confirm `withdraw`
locally. The old receipt remains withdrawn even if the next request
fails or changes nothing. Fresh approval needs a new decision. A valid
critique stays with that exact plan. An older receipt without a critique
remains readable and protects against unconfirmed edits. Withdraw it,
use `request`, then approve again if supported before any later handoff.
Design approval spends nothing. It cannot authorize code generation,
experiments, adoption of a result or `tho run --approve-plan`. Withdrawing
also retires any [evaluator draft](#prepare-an-evaluator-draft) made for
that approval. The prompt names each one.

### Design checks for a new question

When no reviewed controls match your approved plan, type **`prepare checks`**
in `review` or `tho --review proposal-…`. The [page-order rehearsal](../examples/planning/page-order/)
starts with an ordinary question and an approved plan. The researcher
supplies no schema, examples, expected answers or code.

1. **Authorize the design.** Read the planner profile, cost rating and limits.
   **I** shows the exact approved material and reply schema. One fresh
   code allows one contract designer call. You can disconnect now.
2. **Inspect the proposal locally.** Reopen the same plan. Type
   `evaluator contract` to see what to record, what each check means, how
   missing evidence is handled, what the collector must establish and
   which conclusions remain open. The designer's words are untrusted.
   A complete list of references cannot establish that the checks answer
   your question.
3. **Decide whether to use this interface for drafting.** Type
   `prepare checks` again. Inspect the exact contract and both assignments.
   The planner writes the evaluator and the configured methodology reviewer
   proposes private controls. Each gets a fresh process and workspace.
   Use `agents` to change the planner or reviewer. **I** shows each
   recipient, stdin and schema. One fresh code accepts this interface for
   drafting and allows only those two calls. You can disconnect again.
4. **Read the result.** `evaluator checks` shows what arrived, possible
   charges, remaining work and one next action. Once both replies count,
   `prepare checks` opens that result without a call. Use `evaluator`,
   `evaluator source` or `evaluator refs` to inspect the author's claims,
   exact source and mapping. The program stays inert text.

At either preview, Enter, EOF or an old code spends nothing. Inspection
and agent changes replace the code. Declining the second preview leaves
the proposal readable. For a different design, use `prepare checks redesign`
and confirm a new design call before either author has a counted result.
If the designer needs a missing research decision, use `withdraw` and
`change` to clarify the plan, then review and approve it again.

**Proposed controls · independent validation pending.** An answer may
fit the contract and still be wrong. `evaluator controls` opens the private
cases, reasons and proposed answers. `evaluator blind` shows the local
projection for [independent review](#review-proposed-controls). Neither
read sends anything. Exporting a reusable question omits the contract,
drafts, controls and review.

**Partial work stays saved.** `evaluator history` accounts for every
preparation. Numbers select preparations, including design attempts.
In the usual two-step flow, `evaluator 1 history` shows the
designer's request and `evaluator 2 history` shows the pair. A draft has
its own ordinal. The `Work` total counts possible authoring calls for this
approval through the selected preparation. An earlier `prepare` that
reached the author but returned no draft brings the usual three calls
to four. Independent review calls have a separate total. Unsent prompts
and login checks add nothing.

After settlement and any [required accounting](#account-for-a-lost-call),
`prepare checks` previews only a missing author. Keep the original
recipient or explicitly choose a replacement with `agents`. The preview
warns if the two authors would now share a model. Each new
code covers one call on the same public inputs. Nothing resends a
successful sibling. If both are missing, request the evaluator first.
Reopening alone never spends or restores an old approval. Withdrawal,
edits and supersession [retire the work](#prepare-an-evaluator-draft).

On either exact reviewed plan, `prepare checks` offers the existing
one-call path below. A broken match blocks preparation. For other
plans, plain `prepare` still offers one generic draft before you start
the pair. A saved generic draft keeps its original interface.

### Review proposed controls

Start with **`evaluator checks`** in plan review or `tho --review proposal-…`.
If the author gave different answers to identical observations, the whole
suite is on hold. Type **`evaluator validation`** to see both claims
privately. This costs no call.

Coverage needs at least **three distinct inputs**. If two of three cases
repeat the same input, the suite cannot cover all three categories.
`validate checks` explains the shortfall locally, before any login check
or review offer. Use **`evaluator validation`** to inspect every case.
Earlier reviews and possible charges remain visible. An incomplete review
of a suite below this minimum cannot be retried.

For eligible controls, type **`validate checks`** to preview one fresh
reviewer for the entire proposal. You can do this once the control author
succeeded and the owner settled the work, even if the evaluator is missing.
Replacing only that evaluator later preserves the control review.

1. Check the proposed agent, model, options, cost rating and deadline.
   The preview prefers a different model from the successful control
   author and flags overlap with the designer or either author, including
   replacements. One model works, but the agents may share a mistake.
   `agents` changes just this recipient. **I** shows the exact stdin and
   reply schema. Both actions replace the code.
2. Confirm with the fresh code within five minutes, or press Enter to
   cancel. Only this confirmation allows the call. The reviewer gets
   approved references, the public declaration and guide, neutral handles
   and synthetic observations. The author’s answers stay private. Text in
   the guide or the observations could still give the answer away.
3. Close and reopen at will. `evaluator checks` leads with the result.
   `evaluator validation` shows the decisive case, all differences,
   original and independent answers, cited values, receipts and coverage.
   List positions start at one. The host checks the links and values.
   The reviewer supplies the interpretation. Keep both inputs private.
   Use `evaluator 3 validation` for the evidence through preparation 3.

| Result | What to do |
| --- | --- |
| Controls on hold | Inspect the contradiction, disagreement, reported hint or missing coverage. Preserve the whole suite. No repeat vote is offered. |
| Needs clarification | Check the reviewer’s question about the rule or intent. If requirements must change, withdraw, change the plan and review it again. |
| Incomplete | Inspect the cause and possible charge. Resolve [outstanding work](#account-for-a-lost-call) first. Only a settled, current proposal with enough distinct inputs can receive another call under a fresh code. |
| Corroborated for these cases | Keep the candidates. Check open collector duties and the limits on inference. Shared errors remain possible. |

A supported `blocked` check is an answer about missing observations.
It does not by itself require a plan change. Repeating `validate checks`
after a decision reads it locally. No command runs a generated evaluator,
qualifies it or waives a requested human review. The
[page-order example](../examples/planning/page-order/#review-the-answers)
shows how a plausible claim fails on the second ID.

### Prepare an evaluator draft

An approved plan says what to compare. `prepare` asks the planner, once, to
write the program that would check the collected observations. The result is
a **draft you can read**. Nothing compiles, runs, formats or exports it.

1. Open the approved plan with `review` or `tho --review proposal-…` and type
   `prepare`. Read who the author is, which interface goes with the plan,
   the one-call maximum and the exact plan, assessment and approval.
   **I** shows the serialized input and reply schema with both SHA-256
   digests. Inspecting rotates the code. Use `agents` to change the
   recipient and preview again, or press Enter to cancel at no cost.
2. Type the fresh code. It authorizes one call and no experiment. You can
   close the terminal. A change to the approval, plan, draft, profile or
   limits before you confirm needs a new preview.
3. Come back whenever you like and type `evaluator`. This works without the
   service, a login, your settings or the checkout.

| Type | To read |
| --- | --- |
| `evaluator` | What the author proposes to check and answer, then the limits, open permissions and review requirement from the approved record |
| `evaluator checks` | Which controls match the plan, whether they are assigned to this submission, their cost and what blocks use |
| `evaluator source` | The exact Go source with line numbers and its SHA-256 |
| `evaluator refs` | Each approved control, measurement, correctness check and the stop rule beside the lines, or the duty of the experiment owner, that the author assigns to it |
| `evaluator history` | Every attempt, its author request and grant versions, interface and digests, delivery status, observed model, timing, usage and possible charge |
| `evaluator 1 history` | The first preparation, its exact input and response schema, and any verified assignment with its policy and approval |

Add a number to read an earlier one, as in `evaluator 1 source`.

The author receives the saved brief, selected excerpts, approved plan with
its corrections, the methodology review's limits and fixed instructions.
For the Sweep #92 profiling and [shorter-poll](../examples/sweep-92/poll/)
plans and list reversal, the v2 request also includes the matching
public declaration and guide. You supply no schema. Other plans keep the generic v1 request.
A recognized plan with an invalid interface stops before confirmation.
Neither request includes private notes, discussion, other agents' answers,
unselected files, the checkout, withheld cases or their answers.

**A draft proves nothing yet.** `tho` checks that the reply has the right
shape, accounts for every approved text it was given and cites lines that
exist. It does not check that those lines do what the author says, or that
the file is valid Go. A program that always says "pass" would get this far.
The view keeps saying `Behavior unchecked`, and says whether you asked to
review the evaluator before later use.

**When there is no draft,** `evaluator` says what is missing and names one
next step. The author may answer that the plan cannot support an evaluator
and name the smallest missing fact. Nothing is retried. Another attempt
needs a new preview and code, and may be billed. Once an approval has a
draft, `prepare` opens it and sends nothing.

If the owner disappears before starting an attempt, type `prepare` to
preview a fresh request. Confirming it closes the abandoned preparation.
If an attempt had started, [account for the lost call](#account-for-a-lost-call)
first. A damaged preparation history still allows **A** when the active
attempt can be verified independently. If the attempt itself is missing
or cannot be verified, preserve the private home. The slot stays blocked.

**Withdrawing retires future use and keeps the record.**

| When you withdraw | What happens |
| --- | --- |
| Before you confirm `prepare` | The old code is refused. Nothing starts. |
| Before the prompt is sent | Nothing is sent. A login check that already ran carried no prompt. |
| After the prompt may have been sent | The call is asked to stop. It cannot be recalled and may be billed. A late reply is kept as history. |
| After a draft exists | The draft becomes historical and stays readable. |

Saving a draft edit or requesting a new plan has the same effect, even if
that request later fails. Approving the same plan again is a new decision.
It needs its own `prepare` and never brings an old draft back. Asking a
question, asking for perspectives or changing a profile leaves a settled
draft as it is.

### Inspect evaluator checks

Type `evaluator checks` in `review` or `tho --review proposal-…`. The
binary and the private database suffice. For example, the
[scripted Sweep #92 session](../examples/planning/evaluator-92/) shows
why the author’s references alone cannot settle the question.

```text
› evaluator checks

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
Next         Type assign checks to bind the reviewed cases locally. Type evaluator 1 history for the recorded request and schema.
```

The author received 13 checks describing what to report. The 17 cases
match the approved plan. Reading leaves the submission unassigned. List
reversal has three checks and five cases. Changing even one permission
can remove the match.

### Assign reviewed checks

In plan review or `tho --review proposal-…`, type **`assign checks`** once
for the current draft. Maintainers review the plan, public interface
and independent cases together. The [one-time local setup](../examples/planning/evaluator-92/#assign-the-cases)
uses catalog v1 for profiling and reversal. The [shorter-poll seed](../examples/sweep-92/poll/)
uses catalog v2. To stage that package manually for an existing approved
poll draft, use `python3 -IB examples/evaluator-controls/catalog.py "$THO_HOME" --version 2`.
The release selects the matching catalog and records exactly which suite
applies. You choose no cases and enter no confirmation code.

```text
› assign checks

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
Next         Type evaluator qualify to check Linux ARM64 availability. Type evaluator 1 history for the assignment, approval and author request.
```

**Reply size** appears only for a verified current assignment. It covers
one complete compact UTF-8 JSON response, including every check, all
permitted citations and amounts, and a final newline. List reversal needs
293 bytes per trial. Extra spaces or different escapes can take more.
This number describes the [room needed](providers.md#size-a-complete-reply).
Assignment leaves the execution grant unspent. Only a separately reviewed installation can offer it.

If the catalog is missing or unusable, follow the [setup note](../examples/planning/evaluator-92/#assign-the-cases)
in the same private home and repeat the action. The draft stays unchanged. If another
terminal changed the target, inspect the latest draft first. Repeating a
saved assignment needs only the private database and the same release.
`evaluator 1 history` identifies the preparation, approval, assignment and
policy. Only a current, counted v2 reply can receive this decision. A
plausible but wrong draft is eligible too.

The original scripted Sweep author chose `user_s` and `system_s` in
seconds. With the guide it describes `user_us`, `system_us` and `wall_us`
in microseconds. The recorded input establishes what the author was given.
Whether the program follows it still needs independent checks.

An older v1 request keeps its missing-contract warning even if a v2
author later returns identical source. If the public interface changes,
the screen distinguishes the original from today's selection and does
not assign today's cases to the draft. History distinguishes an unsent
request, possible delivery, a reply and a counted draft. Reading never
converts a draft or asks for a replacement.

Use `evaluator 1 checks` or `evaluator checks 1` for an earlier preparation.
Earlier calls count possible deliveries for that approval through the
selected record. Later attempts and validation results stay out of it.
Use `evaluator 1` for the author's own explanation and `evaluator 1 refs`
for mappings. For generated cases, `evaluator 1 validation` opens the
private evidence at that preparation. Even complete agreement on those
cases leaves a proposal. A dispute or gap stays visible in the summary.

Withdrawal leaves the assignment historical. Approving identical plan
bytes and receiving identical source still require a fresh assignment.
If the latest preparation cannot be verified, unnumbered reads stop and
identify the readable prefix. A damaged assignment blocks use while the
verified author record and its possible charge stay readable. Preserve
the private history. There is no automatic repair or fallback.

### Preview one qualification

Type **`evaluator qualify`** in `tho --review proposal-…` for the current
assigned Sweep #92 draft. It checks the saved submission and the local
runner first. A Mac with a private copy of the journal shows this result
without starting the owner or asking for a code.

```console
› evaluator qualify

Blocked · Unsupported target. Use the reviewed Linux ARM64 installation with its private THO_HOME. This host can inspect copied evidence offline
Draft 1 · Sweep #92 · Behavior unchecked
Assigned    17 synthetic cases · 13 public checks · quantities_v1
Work        1 build, up to 17 fresh trials · up to 19 workload starts
Output      1,983 B required · 4,096 B available per trial
Scope       0 model calls · 0 project operations · 0 retries
No grant · 0 starts
No reviewed boundary report in this private home. Keep execution on hold.
```

For the [paired comparison](../examples/sweep-92/poll/), the assignment
instead names catalog v2, five public checks and 17 separate cases.
Its declared output needs 1,158 B. Profiling evidence cannot satisfy it.

**Admission is specific to the executable.** Each [Linux ARM64 installation](../examples/isolated-runner/qualification.md)
needs independent evidence for four checks. The private `THO_HOME`
on that target owns the only working journal. A copied database is for
offline inspection. Approval, assignment, a preflight and even a full
match in the [simulation](providers.md#simulate-qualification-offline)
each give zero permission to start an evaluator.

On a reviewed installation, read the exact source and submission identities,
runner, approved constraints, outstanding permissions, required review,
limits and deadline before deciding. **I** shows the source as a JSON
string and the frozen terms with the private mapping withheld. Inspection
changes the code. **Enter** cancels. Leaving, declining, using an earlier
code or waiting past the 12-minute deadline spends nothing. The clock
starts at preview. Any change of draft, approval, assignment, installation
or policy needs another preview. The only eligible interface is the exact
reviewed Sweep plan. Reversal keeps its local checks. Generated proposals
remain ineligible.

After a grant the owner continues if you detach. Reopen the same proposal
and type **`evaluator checks`** for the latest finding, trial numbers,
reason, costs, starts and cleanup. **`evaluator 1 history`** includes earlier
decisions and the replay digest. These reads spend nothing. While the
owner is active, reload with **L** and use **X** to request cancellation.
A phase already authorized may finish. A missing receipt leaves the
displayed charges as a minimum. The first isolated grant upgrades the
private journal to format 9. Keep this release for reopening it.

A cited scan can be missing even when the reported state is right. A cut-off matching
answer is incomplete. An earlier decisive failure survives an interruption.
If ownership or cleanup remains uncertain, preserve the private journal
and runner records. Reconcile ownership before considering new work. Reopening never retries.
Withdrawal makes a result historical. A match covers only the assigned
inputs and leaves any required evaluator review and project permission open.

### Review and correct an evaluator

Open the proposal with `tho --review proposal-…`. Read `evaluator checks`,
`evaluator source` and `evaluator refs`. You can inspect the stored material
even on a Mac without a runner.

**`evaluator correct`** asks for a change to the program only. Enter a
short instruction, up to 4,096 bytes. Keep private information, test
inputs and expected answers out of it. **I** shows the complete request.
The selected planner gets the approved authoring material, the parent
source and your instruction. The usual disclosure, time and output
limits still apply. A new code allows one call. Leaving before confirmation
keeps the current draft. Admission replaces its eligibility immediately.

`evaluator N history` preserves the parent submission digest, instruction,
request and accounting. Even an identical replacement needs fresh
assignment, qualification and any required human review. After a failed
correction, you can explicitly request another from the last counted
program under the same approval. Earlier work stays historical. This
command handles ordinary drafts from `prepare`. Generated control
proposals retain their separate review and replacement rules.

For a change to the question, comparisons, permissions or stop rule,
**withdraw** and use **change**. Review the revised method and plan before
approving it. Never send hidden controls to an author to repair a design.

**`evaluator review`** opens the full program and the binding to the
current decision, submission, assignment and latest qualification.
The supported runner requires all 17 independent synthetic cases to
match and cleanup to be settled. Read the plan and references with **I**.
**Enter** leaves the decision open. The code records local acceptance
of these tested bytes only. Human review is mandatory for shorter polls
and whenever the brief or approval requests it. Otherwise it is voluntary. A newer
qualification requires a new review even when the source stayed the same.

### Supervise one comparison

**Real work remains on hold.** The [fixed observation](../examples/isolated-runner/qualification.md),
its independent review, an approved installation and a separate successful
evaluator qualification must come first. A prepared release grants none
of them. The [collector protocols](collection.md) describe the two plans.
Use the [shorter-poll procedure](../examples/sweep-92/poll/) to compare
50 µs with 10 and 25 µs. Its trusted collector is part of the release.
User-space profiling answers a different question.

* **`experiment run`** previews the exact reviewed Sweep #92 comparison
  on its Linux ARM64 installation. Inspect the build and fixture digests,
  sampling conditions, budget and unresolved assumptions. **I** shows
  the source, plan and all grant terms and rotates the code. **Enter**
  cancels. A fresh code grants only that one comparison. An old prompt
  cannot follow a changed setup, approval, review, program or reservation.
* Close the terminal after admission. Reopen the same proposal to inspect
  progress. **X** requests cancellation. **withdraw** retires the approval.
  A committed operation can still cost work. Later evidence remains
  readable. A lost receipt or unknown cleanup holds the slot. Preserve
  the private home, including incomplete work. Never retry automatically.
* **`experiment evidence`** verifies the chain and reconstructs the inputs,
  charges, stops and supported findings. **`experiment raw`** includes
  private captures as byte arrays. Keep these private. Record the settled
  experiment's full SHA-256 separately. With the service stopped, copy
  the intact draft database using a consistent SQLite backup. Open the
  same proposal in the private copy and use **`experiment verify SHA256`**
  with the original digest. Verification runs no project or evaluator.
  A matching digest confirms the selected record. Human acceptance of
  a conclusion stays separate.

## Save a reusable copy

Choose **P** or **M** at the end and give the copy a name. Check the
contents and destination in the preview. Press Enter alone to cancel.

A copy can hold 65,536 bytes, the most that `/open` reads. A large research
pool or a longer context can exceed that, even if the file you opened was
smaller. `tho` then says how large the copy would be before it asks for a
name. Nothing is written and your private draft keeps everything. Shorten
the question or context, or choose a smaller pool under `agents`.

For a **project** copy, type the code shown below the preview and press
Enter. A delayed `y` cannot share the file. A wrong code or rejected line
cancels that attempt. Each new preview has a fresh code, even if you only
changed the name.

For a **personal** copy, answer `y` or `yes` at `[y/N]`. A pasted answer
that arrives after the input queue is cleared can confirm a personal copy.

- **Project** copies go in `research/` beside the nearest `tho.toml` in this
  directory or its parents. Without a usable one, `research/` is created in
  the current directory. `tho.toml` itself is not changed.
- **Personal** copies go in `investigations/` in your private home.

Names use 1–64 lowercase letters, digits, `_` or `-` and start with a letter.
If a name is taken, choose another. Both files stay as they were. `tho` will
not write through a `research` or `investigations` symlink.

**Read the preview before you share it.** A copy includes your question,
context, review preference and any resolved role names, referenced profiles,
model IDs and supported options, plus the chosen research pool. Your words
and profile names can be private. `tho` omits unreferenced profiles, cost ratings,
descriptions, CLI settings, login context, operator limits, draft IDs, proposals, critiques and decisions. A copy
with no profiles remains a usable question.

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
| `version` | Use `1` for terminal copies. The Rust library also reads [version 2](#explicit-attachments-in-version-2). |
| `kind` | Required. Use `"question"`. |
| `question` | Required. At most 4,096 bytes after trimming spaces at each end. |
| `context` | Optional. The same limit. Blank means none. |
| `review_required` | Optional. The default is `false`. |
| `agents` | Optional. Only referenced named profiles with a registered provider, requested model and supported options. |
| `roles` | Optional. Each named profile must be in this file. An omitted reviewer follows the saved planner. `research_pool` names the saved pool. |
| `pools` | Optional. Only the pool named by `research_pool`, with its `agents` in order and `max_parallel`. |

Unknown or repeated fields are errors. The file can be at most 64 KiB. It is
not a campaign, so `tho plan` and `tho run` do not accept it yet.

### Explicit attachments in version 2

The [portable example](../examples/question-attachments/question.toml)
uses the same question, context, review preference and agent rules as v1.
Set `version = 2` and add one `[[attachments]]` table per file. Each table
requires a relative `path` and a `purpose` from the table below. An optional
`description` is local, printable, nonblank text of at most 256 UTF-8 bytes.
Unknown fields, repeated keys and recipient overrides fail. Version 1
rejects even an empty attachment list. Both versions allow a file-free
question.

Only the shared [Rust library](../src/experiment/planning/questions/mod.rs)
supports v2 today. The terminal's `/open` and exports still use v1. Desktop
Start still accepts only standalone questions. This format adds no command,
project browser, access permission, evaluator or experiment.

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

**For GPUI.4 and CLI.2.** Use `shallowthought::experiment::questions`.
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

`/open` alone lists the questions in `research/` for this project and in your
private `investigations/`. Choose a number, a name or a file path. It looks
in those two directories only and lists up to 100 files from each.

- `/open linux-summary` looks up that exact name outside the browsing limit.
  If both directories have a copy, choose **1** for the project copy or
  **2** for the personal copy. If the chosen file cannot be read, `tho`
  reports the problem and leaves the other file alone.
- `/open notes/idea.toml` reads that file, relative to where you started
  `tho`. Write `./NAME` for a file without a directory. `~` is not expanded.

Each time, you get a **new draft**. Editing it never changes the file. The
draft shows the file as its **Source** with a SHA-256, which you can compare
with `shasum -a 256 FILE`.

Saved names resolve within the copy even if your global profiles disappear
or those names now refer to different models. Only your private file may
supply commands and limits. A missing role is resolved before a grant.
For example, a copy with only a reviewer uses the usual planner defaults.
If the default planner's name means a different profile in that copy,
choose the planner explicitly. Confirming the request saves the resolved
pair with the private draft. Cancelling the preview leaves it unchanged.

In `agents`, choose **1** after editing to keep changes local, **2** to
also update your defaults or **3** to cancel. If a name conflicts with
a global definition, compare both and type `replace` only if you want
to replace it for every user of that name. Enter cancels both edits.

From the role menu, **Restore from my defaults** copies the current pair
once after confirmation. It creates no ongoing link. Concurrent edits to
the draft settings or operator file require another preview. To share an
edit, save an explicit new copy.

## Where drafts live

Drafts are in `drafts.sqlite3` in your [private home](../README.md#set-your-operator-defaults-once),
apart from the run history. The home is created with mode 0700 when you save
your first question. Looking around and quitting creates nothing. Set
`THO_HOME` to keep a separate set of drafts, for example for a disposable try.

Each draft stores its text, review request, times and the directory where you
asked. That directory is shown if you reopen the draft from somewhere else.
A draft started with `/open` also stores the path of that file and the
SHA-256 of what was read. Both are shown as its **Source** however much you
edit it afterwards, because the first words may not have been yours. None of
this is written to a reusable copy.
The last opening line is stored too, so that the next session can differ.

Only the latest editable text is kept. The same private database stores
separate planning records, including the frozen briefs, selected source
bytes, exact requests, bounded replies or failure classifications and
accounting. Separate review events keep your messages, agent responses,
call records and local decisions. Perspectives rounds have records of
their own with one attempt per agent. So has each evaluator preparation,
including the exact program its author returned. A separate reference names the latest
request of each draft. Keep that database private. A write upgrades older
storage to version 8 in a transaction, preserving the original planning
and review bytes. While an earlier owner still has a call in the slot, you
can save drafts and the upgrade waits until that call settles or you
account for it. New review grants and decisions wait for that upgrade. Reading alone
requires no upgrade.

If the latest request of a draft disappears, the one before it stays
history and its approval stays retired. You can read what remains with
**V N** or by proposal ID. That draft accepts no approval, edit or new
request, and its missing request number is never used again. Start a new
draft to continue. Before version 4 only the saved requests themselves
showed which was latest. The upgrade takes the newest one it finds, unless
a review names a request that is gone. It cannot detect the loss of a
request without a review if that happened before the upgrade.

New drafts record the directory's
device and inode when available. Older drafts have only a path, so check
the checkout and preview carefully. Prefer **B** if unsure.

There is no individual delete command. Deleting `drafts.sqlite3` loses all
drafts, proposals, reviews and decisions. It is never needed to release the slot. A lost call
travels with the database and is [closed from its draft](#account-for-a-lost-call)
in any home. Before retiring a private home, account for every attempt,
stop the owner, close all clients and preserve the evidence. Follow the
[cleanup guidance](../README.md#troubleshooting-managed-experiments).

## Account for a lost call

If the owner dies while a call is running, or cannot save its result, the
request reads `Do not retry`. A lost perspectives round marks each such
agent `owner lost`, and a lost preparation says so under `evaluator`. The call may have reached the provider and may have
been billed, and its worker may still be running. Until someone accounts
for it, the execution slot refuses every new planning request, review call,
round, preparation and run, and each refusal names the draft.

1. Reopen that draft and read **V** for planning, `history` for review,
   `perspectives N` for a round or `evaluator history` for a preparation. The lost call shows no settlement,
   usage or observed model.
2. Check for a surviving worker yourself. Neither a PID, lock release nor
   an elapsed deadline proves it stopped. Never signal a remembered PID.
   Review what the request could disclose and check the provider's usage
   for that period.
3. Press **A**, read the statement and type the fresh code. Enter alone
   records nothing.

The record says only that you accounted for the call. The call keeps no
result, its usage and cost stay unknown, and nothing is retried. The slot
is released. A new proposal or review turn needs its own preview and grant.
A run with an [unconfirmed launch](../README.md#troubleshooting-managed-experiments)
still has no release.

## If something goes wrong

| Message | What to do |
| --- | --- |
| `No planning agent yet` | Choose **1** to [set one up](#set-up-an-agent). Enter returns to the saved draft. |
| `Planning unavailable` | Check the selected profiles, private provider settings, absolute PATH entries and original directory. `tho setup` can repair a missing CLI. Try **B** when project access is unavailable. |
| `receipt unconfirmed` | Reopen the draft and check the saved request before considering any further action. |
| `interrupted before dispatch` | Inspect the settled calls with **V**. A successor records the interruption and never launches the next call. A new request needs a fresh grant. |
| `Do not retry` | A call lacks confirmed settlement. Preserve the private home and account for any process, disclosure and cost independently. Never signal a remembered PID. The slot stays blocked until you [record that with **A**](#account-for-a-lost-call). |
| `holds the execution slot` | Reopen the draft the message names. Wait or cancel with **X** if planning is active, or account for a lost call with **A**. |
| `cannot check planning history` | The reason follows. Preserve `drafts.sqlite3`, fix the storage problem or use the build that wrote it, then restart the owner. Nothing runs while the history is unreadable. |
| `deadline expired`, `cancelled` or an invalid reply | Check **V** for accounting. Use **V N** for a previous proposal. A later attempt needs a new preview and grant. |
| `damaged planning record` | Preserve the database and try an intact request by number. |
| `used earlier citation rules` | An earlier development build saved this round about a brief without excerpts. Read it with that build. The plan and its approval still work. If its call was lost, **A** still records that you accounted for it. Request a fresh proposal to ask again. |
| `Perspectives unavailable` | Check the reason. Fix the pool or profile in your private settings, or type `agents`. The plan is unchanged. |
| `Review request unavailable` | Check the reason. The plan remains local. You can still inspect or approve a verified current revision without a provider. |
| `The approval changed in another terminal` | The decision you were shown is no longer the one on record. Nothing was saved or started. Press **L**, read the plan and decide again. |
| `cannot verify the approval of this draft` | The reason follows. An edit or new request could retire a decision that `tho` cannot show you, so neither is accepted. Preserve the database. Intact history stays readable. Continue in a new draft. |
| `review call already settled` or `cancellation already recorded` | **X** arrived after the reply was saved, or twice. Nothing was written and the history is intact. Press **L** to read the outcome. |
| `damaged review history` | Preserve the database. You can inspect the readable prefix. No decision or handoff is available for this record. |
| `latest proposal unknown` | The latest request of this draft is missing, or its saved reference is. Preserve the database. Intact requests stay readable with **V N** or by proposal ID. None of them can be approved or handed off. Continue in a new draft. |
| `unsupported review history version` | Use the build that wrote it. Earlier readable revisions remain available here. |
| `unsupported planning record version` | A different `tho` wrote that request. Read it with that build. Other requests still open here. |
| `Not saved` | The reason follows. Nothing changed on disk. Fix it and enter the text again. |
| `Recent drafts unavailable` | Check the private home. It must be your own directory with mode 0700, not a symlink. If the database is damaged, preserve it and account for active work before moving anything. |
| `a newer tho wrote these drafts` | Use that version. An older one leaves the file alone. |
| `Recent experiments unavailable` | Questions still work. Follow [run troubleshooting](../README.md#troubleshooting-managed-experiments). |
| `no draft … in this private home` | Compare `THO_HOME` with the terminal where you saved it. |
| `No copy was made` | The draft is intact. Check that the directory is writable, or choose the other place. |

`tho` needs a terminal for both input and output to start a session. In a
script it prints an error or usage on stderr, exits 2 and saves nothing.
