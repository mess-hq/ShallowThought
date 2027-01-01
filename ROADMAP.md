# Shallow Thought roadmap

[PR #1](https://github.com/mess-hq/ShallowThought/pull/1) established the
Rust library, thin CLI and CI checks. **ST.0** establishes the `tho` command,
project identity and engineering principles. The stages below describe the
evidence needed to decide what to build next.

**Current product focus** — [Reach a reviewed plan on the desktop](#gpui--investigate-on-the-desktop).
Build on [GPUI.1](https://github.com/mess-hq/ShallowThought/pull/135)
with agent setup and plan decisions. Retire the TUI and keep
[`tho` non-interactive](#cli--develop-and-test-the-core) for development,
automation and testing. Next, let [coding agents submit research](#delegate-research-from-a-coding-agent)
with the same [file permissions](#input--choose-files-for-an-investigation)
as the desktop. Use [`thod`](#runtime--one-daemon-for-both-clients) as
the shared local daemon so either client can follow the same work.

The [README](README.md) describes the current build. Terminal prompts in
the ST milestones below record earlier workflows. The desktop, CLI and
runtime sections describe the transition.

## ST.1 · Trust one result

Run one local investigation with a fixed plan. Detach, interrupt it and
recover the work. Show that independent checks reject a wrong candidate and
that the evidence can be replayed after cleanup. Report deterministic checks
and live adapter qualification separately.

**Local lifecycle evidence (ST.1b–ST.1d).** Use the
[two-terminal walkthrough](README.md#start-in-one-terminal-and-return-in-another)
and [repeatable process checks](README.md#repeat-the-service-checks) to
trace one accepted ID, attempt and deadline through terminal loss, idle
exit and offline discovery. Independent logs must show five calls for
ordered and three for sorted, with no timings for the rejection. Check
both portable replays. Race startup and retirement, then interrupt the
owner before dispatch, between steps, during an attempt and around
publication. Only trusted resume may add the two missing timings. Unknown
cleanup must retain the slot. Keep these local checks separate from live
provider qualification.

**Named investigations (ST.1e).** [Preview a local campaign](docs/investigations.md)
offline. Pause after the third committed call, edit the four definitions
and move the source away. Recover under the original ID, plan and deadline.
Verify that only the two timings run. Submit the same name again to a new
destination and show the changed plan and rejection. Check both portable
replays and refuse a damaged input before launching a tool.

**Worker-generated candidates (ST.1f).** [Submit a question and pinned
baseline](docs/investigations.md#ask-for-a-candidate) without an answer.
Disconnect while the scripted child writes. [Kill the owner](docs/investigations.md#reproduce-worker-recovery)
after candidate acceptance and remove the workspace. Recover the same
assignment, attempt, digest and deadline. Verify one worker launch, five
evaluator calls and one publication. Reject the sorted worker's claim in
three calls without timing. Replay both copies independently. Exercise
stale completions, explicit retry and unknown cleanup. This is deterministic
harness evidence.

**One Codex worker (ST.1g).** [Preview and authorize one CLI turn](docs/investigations.md#use-one-codex-worker)
for the pinned question. Acceptance pauses before local execution. Review
the frozen source and bind trusted continuation to its SHA-256. Manual
review is temporary. Unattended evaluation will need an explicitly approved
execution policy.

- **Deterministic evidence.** The [executable double](docs/investigations.md#verify-the-adapter-offline)
  passed through the production adapter, owner interruption and recovery.
  One generation per control yielded five checks for ordered and three for
  sorted. Both published once and replayed after cleanup. Failure cases
  admitted no candidate. Unknown ownership kept the slot.
- **Live qualification passed.** [One managed run](docs/investigations.md#live-qualification)
  recovered the accepted proposal after owner loss. The evaluator checked
  the approved bytes in five Go calls. All six cases passed and the service
  published once. After cleanup, the copy replayed in three calls without
  Codex. The whole check took 241.198 of 300 seconds, including review.
  Two earlier runs remain unresolved after a review timeout and a changed
  Go wrapper. Each of the three runs had separate authorization and one
  generation.

**Shared CLI workers (ST.1h).** [Switch between Claude Code and Codex](docs/investigations.md#switch-between-claude-code-and-codex)
on the same pinned assignment. A named grant authorizes one generation.
Execution requires the reviewed digest on that run, even if another run
produced identical bytes.

- **Deterministic evidence.** [Both executable doubles](docs/investigations.md#verify-the-adapter-offline)
  produced distinct plan IDs and identical candidate digests per control.
  Each ordered run recovered from owner loss, passed six cases in five Go
  calls and published once. Each sorted run failed in three calls without
  timing and published once. All four copies replayed without either CLI.
  New Codex writes stay on v4. Claude and the [test-only third adapter](docs/providers.md)
  share v5. [Claude preflight](docs/investigations.md#use-one-claude-code-worker)
  and the managed worker use the same subscription check. On macOS both
  derive `USER` from the effective user ID. Fifteen denial cases made
  zero generation and evaluator calls in both paths.
- **Live Claude qualification pending.** Verify a subscription login,
  controls and no extra charges before a separately approved turn.
  Keep review and execution approval inside the original deadline.

**Decision** — Is the result trustworthy enough for a comparison on a real
engineering question?

## ST.2 · Conduct a bounded investigation

Take one question from a first observation to a finding the evidence
supports, within an approved budget. Delegate one decision at a time and
make each checkable from the saved bundle.

**Sweep first (ST.2f).** [Rehearse Sweep #92 offline](examples/sweep-92/README.md).
The archived CPU gap motivates a question. Neither shorter poll has been
measured. In a synthetic case the first cap saves enough CPU but costs too
much wall time. The owner checks the remaining cap without a second
assignment. Compare both fixed orders, check a copied record and
[review the trigger for a valid measurement](examples/sweep-92/README.md#starting-from-a-valid-measurement)
before considering a separately approved comparison.

**Choose one follow-up (ST.2c).** A person supplies the question, trusted
code, hypotheses, exact predictions, allowed inputs and budget. Delegate
one decision to the owner. After an independent check it runs the unused
input that best separates the surviving explanations, or explains why it
stopped. In the [offline controls](examples/follow-up/README.md), one
rejection leads to line feed and another to the euro sign. The choice
survives owner loss and can be checked from the bundle alone. These known
examples leave model reasoning, performance and human savings unmeasured.

**Propose explanations from a mismatch (ST.2d).** Approve the question,
public rules, trusted code, allowed inputs and budget. One fresh Codex
worker can propose competing explanations and exact predictions. The
owner checks the proposal and reuses the selector. Only a later observation
can contradict a prediction. The [offline demonstration](examples/research-follow-up/README.md)
uses a separate executable double. Two controls share the same first
observation and select line feed, then rule out opposite explanations.
A third selects the euro sign. A committed choice survives owner loss,
and a copied bundle verifies and replays without the worker.

**Challenge the survivor (ST.2e).** With explicit approval, ask a fresh
worker to challenge one surviving explanation. Keep its predictions
frozen. If the next observation rules it out, reopen once. At most three
sequential turns and four probes share the original deadline. In the
[offline cache controls](examples/cache-challenge/README.md) a reference
match rules out FIFO. The final check separates two rules for refreshing
the oldest key. The rejection stands and the cause stays open. The owner
can recover the last choice without the worker. A copied v8 bundle
reconstructs the full sequence without executing code.

**Configure once (ST.2e.1).** Keep limits and a preferred worker in one
[private default](docs/investigations.md#operator-settings) across projects.
Previews name the source. A flag overrides it for one command and `THO_HOME`
isolates a lab. Provider grants and plan approvals stay explicit.

**Read the finding (ST.2e.2).** Start with the question, checked facts,
stop reason and limits on [one screen](docs/investigations.md#read-a-verified-result).
Trace a claim to the prediction that was actually tested. Keep the audit
report and checked record available offline.

**Explain the finding (ST.2e.3).** An approved challenge can ask one
final worker how the evidence bears on the original question and what
to check next. The owner commits the assessment first. A copied v9 bundle
checks citations against that history and quotes the saved interpretation.
If no answer is admitted, the deterministic finding remains available.
The [scripted cache runs](examples/cache-challenge/README.md#compare-the-answers)
exercise attribution, failure and recovery. Live prose quality is unmeasured.
Performance decision rules remain separate work for ST.2f. Adaptive
direction belongs to ST.3.

**Portable research (PROV.2).** Approve one Codex or Claude Code worker
for the whole run. The owner checks authority again after every private
login check. The [two-provider rehearsal](examples/cache-challenge/README.md#compare-both-providers)
checks the same decisions and citations with both native CLI doubles.
These Claude research modes use v10. Existing Codex records keep their original
identities and reports. Mixed-provider turns, live Claude qualification
and comparisons of model quality remain separate work.

**Requested effort (PROV.3).** Give one Claude model two named profiles that
[request different effort](docs/questions.md#choose-a-model-option) and see
each value before you approve it. A changed level needs a new planning, review
or research approval, even during a login check. Records without an option keep
their identities. A generation grant still accepts the settings at submission.
The level that a CLI applies and any effect on quality or cost are unmeasured.

**Universal coding CLI (PROV.4–5).** [HOLD Pi v1.12.0](examples/prov-5/README.md).
The valid answer and post-receipt 503 each used one inference request.
An unsolicited tool call sent the prompt twice on the same connection.
The independent owner doubles passed. OpenCode remains on HOLD.
Keep PROV.6 closed until the [entry criteria](docs/provider-architecture.md#prov6--entry-and-exit-criteria)
are met, including enforcement of the request ceiling before acceptance.

**Google Antigravity (PROV.7).** [HOLD `agy` 1.6.4](docs/provider-antigravity.md).
The CLI cannot show that tools are off before it can read the prompt, and
its login check does not name a plan or payment route. The
[offline fixtures](examples/prov-7/README.md) fix the acceptance rules for a
later trial. A [local capture](docs/provider-antigravity.md#cheaper-evidence-not-authorized)
without an account is the suggested next step. It and any real trial need
separate approval. PROV.8 and PROV.9 are not authorized.

**Open question.** Can a live worker invent a useful rival? The double
supplies the alternatives. A [one-turn check](examples/cache-challenge/README.md#open-question)
needs separate approval. These development controls remain outside any
future comparison.

**Start with a question (ST.2g).** [Run `tho`](README.md#start-with-a-question)
in any directory and type what you want to know. Add context or request a
review, close the terminal and return to the same private draft. Save a
[reusable copy](docs/questions.md) for a project or yourself only after
seeing the file. Tests drive the real program on a pseudo-terminal with an
empty `PATH`. They cover terminal loss, two terminals on one draft and refused
overwrites, and find no service, provider or evaluator activity. The result is
a saved question. It is not a plan and approves nothing. Whether capturing
questions this way saves anyone time is unmeasured.

**Propose an investigation (ST.2h).** From a [saved question](docs/questions.md#ask-for-a-proposal),
let a Codex worker choose from frozen local filenames and ranges, then
propose the cheapest useful comparison or ask for one missing fact.
The original grant covered at most two author calls in five minutes
or less. Current grants also cover a conditional review (ST.2i.2). A private owner preserves the original brief, selected
excerpts, replies and accounting across disconnects and later edits. A
proposal starts unapproved.

The [offline Sweep #92 walkthrough](examples/planning/README.md) exercises
the release binary with a scripted worker. Archived paired median CPU
differences are +102.30 ms on tree and −31.55 ms on wide. The 10 and 25 µs
caps are synthetic. Hold tuning. First attribute CPU to polling, tree
construction and filesystem calls while preserving identity and automount
checks and reporting unexplained cost. The walkthrough collects no new
measurements. Live proposal quality and billed cost remain unknown.

**Review one design (ST.2i).** [Open a current proposal](docs/questions.md#review-a-plan)
with `--review`, ask why, request a correction in your own words and check
the local diff. Approve the original or one exact replacement. A local
receipt binds the design, evidence and evaluator review requirement.
Withdrawal is required before further corrections. A newer proposal or
draft edit retires that approval. Questions leave it intact.

In the [archived ST.2i Sweep #92 review](examples/planning/review-92/) the
researcher can collect user-space profiles only. The revised design keeps
both workloads and filesystem checks and leaves kernel attribution open.
Two initial calls, one question and one correction lead to a locally
verified approval. No evaluator was prepared. Live conversational
quality, cost and research value remain unmeasured.

**Check what the design can establish (ST.2i.2).** A fresh read-only
reviewer challenges each saved proposal and changed revision.
`method` shows the critique locally. Approval requires a supported
decision and binds the plan and the exact assessment. A missing review
needs its own grant. A valid blocker calls for a design change.

In the [offline Sweep #92 comparison](examples/planning/methodology-92/),
one pair per workload cannot show a repeatable cause. The same observations
can check whether user-space profiles distinguish polling from construction.
The rehearsal spends three scripted calls to plan and review, two to narrow
the claim and review again, and zero to reopen and approve. Kernel attribution
remains unresolved. Hold tuning. Live reviewer quality remains unmeasured.

**Choose who plans and reviews (ST.2i.3).** [Name profiles](README.md#set-your-operator-defaults-once)
for Codex or Claude Code and assign either to each role. `agents` can
remember defaults, keep this investigation local or copy defaults once.
An explicit save carries the referenced profiles independently of later
edits. A new assignment cannot replace a verdict or a decision.

The [mixed-provider rehearsal](examples/planning/methodology-92/) checks
the actual inputs and fresh processes for Sol planning and Fable reviewing.
Five scripted model calls and two separate login checks precede offline
approval. Reversing the roles, using two Codex models and repeating one
profile preserve the same decision rule. The third adapter is test-only.
These checks measure neither live model quality nor billing.

**Ask for separate explanations (ST.2i.3.1).** [Name a research pool](docs/questions.md#rate-describe-and-pool-profiles)
and type `perspectives` to put one frozen question to several agents at the
same time. The preview counts the calls by your own cost ratings, including
unknown ones. Answers stay separate hypotheses and change neither the plan
nor its approval.

In the [offline Sweep #92 session](examples/planning/perspectives-92/) one
scripted agent suspects polling and another tree construction. Two calls
return both explanations and what would weaken each. No call summarizes
them, the cause stays unresolved and tuning stays on hold. Checks cover
overlap, isolation, partial results and owner loss. Live answer quality
and real cost remain unmeasured.

**Trust what the screen says (ST.2i.3.2).** The confirmation now authorizes
exactly the models and ratings it shows, even if another terminal edits them
first. A plan without sources can support hypotheses that
[quote your own account](docs/questions.md#ask-for-separate-perspectives),
labelled as yours. A reusable copy is offered only if `/open` can read it
back. Each correction has an offline regression test.

**Set up an agent without losing the question (ST.2i.4).** [`tho setup`](docs/questions.md#set-up-an-agent)
adds a planning agent to the private settings, and **G** offers the same
steps when none is ready. It finds installed CLIs without running them and
asks for a version and one model. The saved question then continues to its
usual disclosure. Saving defaults never authorizes a call.

The [offline rehearsal](examples/planning/README.md#from-an-empty-home)
starts from an empty home, cancels midway, resumes the same draft and races
two terminals. The next question needs no setup. Whether this saves active
human time is unmeasured, and no live login or model was checked.

**Prepare an evaluator from an approved plan (ST.2j.1).** From review of a
current approved plan, [`prepare`](docs/questions.md#prepare-an-evaluator-draft)
asks the planner once, under its own grant, for one Go program that would
check the collected observations. Close the terminal, then read the exact
source, proposed checks, limits and open permissions offline with
`evaluator`. The draft is inert text. Nothing compiles, runs or exports it,
and its behavior stays unchecked. Withdrawing retires future use and keeps
the record. Approving the same plan again never revives an old draft.

The [offline Sweep #92 rehearsal](examples/planning/evaluator-92/) adds
exactly one author call to the five planning and correction calls. List
reversal needs no project files. Live draft quality, cost and time saved
are unmeasured.

**Inspect evaluator checks (ST.2j.2c.3).** [`evaluator checks`](docs/questions.md#inspect-evaluator-checks)
matches the exact approved plan. For Sweep #92 it explains why a duplicate
scan could invalidate a pair and why 17 synthetic cases still leave the
sampling conditions to the collector.

**Bind the author request (ST.2j.2c.4).** Only the exact Sweep #92 and
list reversal plans have [reviewed public contracts](docs/providers.md#prepare-an-evaluator)
today. Inspect the v2 request before one call and reopen the exact
declaration, guide and response schema in `evaluator 1 history` offline.
The scripted Sweep author went from seconds to the required microseconds.
The program's behavior remains unchecked. Other plans keep generic v1
requests. Earlier drafts retain their original evidence.

The first [test-only simulation](docs/providers.md#simulate-qualification-offline)
bound one confirmation to one approval and preparation. Cold replay
distinguished 5/5 from 4/5 on reversal (**SIMULATION ONLY**) with no saved code execution.

**Generate a public contract and private controls (ST.2j.2c.5).**
From an approved plan without a registered match,
[`prepare checks`](docs/questions.md#design-checks-for-a-new-question)
asks one designer to propose the observation dictionary, checks, coverage
and collector duties. A second confirmation accepts the exact interface
for drafting by separate evaluator and control authors. The
[offline page-order rehearsal](examples/planning/page-order/) takes
three scripted calls after approval. It preserves a plausible wrong
answer as a proposal and reopens the same blind input without a provider.
No generated program runs. Live quality, cost and time saved are unmeasured.

**Review proposed controls independently (ST.2j.2c.6).**
[`validate checks`](docs/questions.md#review-proposed-controls) holds
contradictory answers to identical inputs locally. A separate grant allows
one fresh reviewer to derive answers from the blind observations. The host
saves the reply before comparing every check and showing coverage gaps.
The [offline example](examples/planning/page-order/#review-the-answers)
corroborates four cases in one suite and holds another on one disagreement.
Both replay without a provider. Shared errors remain possible. No proposal
becomes a trusted answer key. Live review quality and time saved are open.

**Measure owner loss on Linux (ST.2j.2d.1).** Read-only cgroup v2
blocked the x86_64 host before launch. Pipe doubles survived owner death
on both sides of the group checkpoint.

**HOLD on ARM64 with v2 (ST.2j.2d.2).** The [delegated observation](examples/isolated-runner/owner-loss.md#arm64-observation)
reached two of seven cases. The healthy control passed. Before `Started`,
the busy child survived owner death and the guard stopped it. Both
reopens held new work. CPU read 2,140 µs on both sides of owner death.
The v2 reader requires an increase between those samples. Five cases
remain unmeasured. The
[offline replay](examples/isolated-runner/owner-loss.md#replay-the-arm64-result-offline)
launches no workload.

**Prove CPU progress offline (ST.2j.2d.3).** The [v3 probe](examples/isolated-runner/owner-loss.md#cpu-progress-in-v3)
checks survival independently of CPU accounting. Equal adjacent readings
require progress by normal completion, at the live CPU or wall stop,
or from the clean memory baseline to the final reading, as appropriate.
An idle child with growth only at teardown remains inconclusive.
Synthetic checks leave v1 **BLOCKED** and v2 **HOLD** unchanged.

**DEMONSTRATED on one ARM64 guest with v3 (ST.2j.2d.4).** The
[fixed Rust fixture](examples/isolated-runner/owner-loss.md#arm64-v3-observation)
passed Healthy and all six losses in one series. Busy before `Started`
read 3,835 µs CPU on both sides of owner death. The same live child
reached 202,335 µs CPU before the guard stopped it. Both idle cases
reached the live wall stop and each memory case recorded one local
OOM kill. Cleanup and guard exit were confirmed. Three
[offline replays](examples/isolated-runner/owner-loss.md#replay-v3-offline)
agreed. The guest is stopped with its disk retained.

**Simulated Go exchange (ST.2j.2d.5).** The [fixed trial](examples/isolated-runner/go-fixture.md)
reuses one build for two fresh runs. The double records four starts,
three receipts and two matches. With 70 ms of a 100 ms CPU allowance
spent on compilation, the linker has 30 ms left. The guard stops at
100 ms cumulative.

**DEMONSTRATED for one Linux ARM64 Go fixture.** After trusted
preparation (ST.2j.2d.6), a [separately authorized observation](examples/isolated-runner/go-fixture.md#arm64-go-observation)
built `trial.go` once and ran the same artifact twice. Independent
review confirmed four executions, three receipts, both controls and
cleanup. Both runs used the full 4 KiB of scratch. The reservation is
spent and the guest remains stopped with its disk retained.

**Integrate evaluator qualification (ST.2j.2e) · SIMULATION ONLY.**
[`evaluator checks`](docs/questions.md#inspect-evaluator-checks) distinguishes
the recorded public interface, a plan match, a trusted private assignment
and a usable runner. The released reader spends nothing and offers no
qualification grant. The [disposable exercise](docs/providers.md#simulate-qualification-offline)
reuses the same selection and the real journal. One confirmation consumes
one grant and reserves the whole budget in one transaction. Two cold
reads verify the same result without a current suite or redispatch.

The [lost scan](examples/planning/evaluator-92/#the-lost-scan) separates
17/17 from 15/17 simulated matches on Sweep. The second failure omits a
citation even though the state agrees. Reversal still separates 5/5
from 4/5. The fixed Go run limit of 256 stdout bytes fails before
confirmation. Sweep's bare response envelope and names take 434 bytes.

**Assign reviewed evaluator checks (ST.2j.2f).** The release can
[`assign checks`](docs/questions.md#assign-reviewed-checks) for one current
v2 draft under the exact approval. Maintainers pin the catalog for Sweep
and reversal. The [ordinary Sweep rehearsal](examples/planning/evaluator-92/#assign-the-cases)
binds 17 cases, verifies two offline reopens, then withdraws and reapproves
the same plan. Identical source needs a distinct local decision. The
simulation consumes that same binding. Assignment grants no execution.
Generated control proposals keep their independent review and retry rules.

**Size a complete evaluator reply (ST.2j.2g).** For a current verified
assignment, [`evaluator checks`](docs/questions.md#assign-reviewed-checks)
shows the stdout needed per trial for compact JSON with a final newline.
Sweep needs 1,983 bytes and reversal needs 293. The [offline calculation](docs/providers.md#size-a-complete-reply)
uses the declaration and each input's observation IDs. **SIMULATION ONLY.**
Preview and admission require enough room. The [boundary checks](docs/providers.md#simulate-qualification-offline)
distinguish a wrong answer at exact fit from an incomplete capture of a
matching reply. A one-byte shortfall spends nothing. The 4,096-byte
example leaves the earlier `trial.go` observation and its limits unchanged.

**Check identical prefixes (ST.2j.2h) · SIMULATION ONLY.** The
[offline exchange](examples/isolated-runner/stdout.md#offline-check)
sends 4,096 and 4,097 stdout bytes through bounded pipes. On cold replay
the checker matches the first answer and reports the second incomplete.

**ST.2j.2h.1 · Experiment DEMONSTRATED** for one
[Linux ARM64 stdout observation](examples/isolated-runner/stdout.md#arm64-stdout-observation).
**Checker INCOMPLETE · 1 matched · 1 incomplete.** Both runs exited 0
and left identical 4,096 B prefixes. The final drain found one excess
byte on the second run. Its `output_limit` receipt survived cold replay.
The reservation is spent and the guest is stopped with its disk retained.

**ST.2j.2i · Offline path.** [`evaluator qualify`](docs/questions.md#preview-one-qualification)
connects the actual counted draft and reviewed assignment to a single-use
grant, the private service, the shared Linux ARM64 guard, independent
judgment and cold replay. The [synthetic rehearsal](examples/planning/evaluator-92/#preview-the-walkthrough-draft)
uses the walkthrough submission, 18 receipts and 19 simulated starts.
No saved source runs. Assignment, inspection and reopening spend nothing.

**For each new release.** [One fixed observation](examples/isolated-runner/qualification.md)
must establish the permitted view, a cumulative compiler-to-linker stop,
a live stdout stop and cleanup after Go owner loss on that exact installation.
The earlier stdout observation detected excess after exit and sent no stop.
Its approval is spent. Trusted preparation and observation each need their
own decision. Independent review and a cancelled preview precede any
fresh request for [real qualification](docs/providers.md#what-blocks-the-first-real-qualification).
Repeatability and pressure remain separate. [ISO.0b](https://github.com/mess-hq/ShallowThought/issues/101)
and [ISO.0c](https://github.com/mess-hq/ShallowThought/issues/102) stay
separate from [the first Sweep investigation](https://github.com/mess-hq/ShallowThought/issues/76).
Qualification of other saved or generated programs needs its own evidence.

**ST.2k · Supervision and evidence.** The [review menu](docs/questions.md#review-and-correct-an-evaluator)
binds human review to a current complete qualification. A program correction
makes a new submission and leaves the previous one readable. The
[private owner](docs/collection.md) admits one separately funded comparison,
records each intent and receipt and verifies a copied journal without
dispatch. The [shorter-poll path](examples/sweep-92/poll/) compares
stock 50 µs with 10 and 25 µs in adaptive paired blocks on one warm
Linux ARM64 tree. The owner checks a separate measurement evaluator
against the raw observations. Offline doubles cover both successful and
interrupted work. Prior profiling evidence cannot authorize another
release.

**ST.2l · Hold stock at 50 µs.** [Sweep #92's first investigation](https://github.com/mess-hq/ShallowThought/issues/76)
checked all 52 summaries on one warm Linux ARM64 ext4 tree with four
workers. Four warm-ups were excluded. A pair needed at least 20 ms
of CPU savings and no more than 5% wall growth. Only 2 of 12 pairs
passed at 10 µs, a decisive miss that released the 25 µs block. There,
3 of 12 passed and 9 missed, inconclusive under the ten-pair rule.
Both order groups also had to agree. Neither setting earned adoption. The cause of the gap remains open.
One approval covered detached execution, 55 receipts and 27.285 s
of a 300 s budget. No intervention or repeat was needed. The saved
copy verified. Active human minutes were unmeasured.

**Runner decision.** [Keep the current split for this workload](https://github.com/mess-hq/ShallowThought/issues/78).
The trusted scanner ran natively and the reviewed generated evaluator
ran under isolation. The owner accounted for 57 processes and three
scratch directories. No interference or lost work justified another
backend. Defer broader agent workspace and recovery work and further
evaluator changes until a workload demonstrates the need.

The next steps start from the [verified design lookup](src/experiment/planning/review/decision.rs).
That lookup is a snapshot. The [handoff rule](docs/providers.md#review-a-frozen-proposal)
says what a consumer must recheck and record when it commits work.

| Milestone | Adds |
| --- | --- |
| ST.2j.2 | Challenge the draft. Under a separate qualification grant and reviewed isolation, run the frozen program on synthetic inputs whose expected results were fixed independently and withheld from its author. Include plausible wrong programs that keep every declared reference. Make the cost of writing those controls visible. |

**Final validation.** Reserve Ferret and Forge for final validation.
On an unresolved, portable Ferret question compare the fixed plan with
ordinary Codex under matched conditions. Measure result quality,
reproducibility and active human minutes. Forge also needs the separate
execution and containment checks below.

**Offline rehearsal (ST.2a).** The [Ferret walkthrough](examples/ferret/README.md)
uses a direct Codex double and a managed double with the same public
assignment. Both passed the unchanged builder and rejected a different
escape spelling, a corrupted U+FFFD and a changed input before timing.
The [matched trial](examples/ferret/PROTOCOL.md) requires separate approval.
Human savings and solution quality are unknown.

**Matched trial on hold (ST.2b).** During the [only v3 calibration](examples/ferret/ST.2b-offline.md)
the host switched from battery to AC. All six groups met the numerical
limits, but equal sampling conditions remain unverified. Both live turns
are unused. The [v4 proposal](examples/ferret/PROTOCOL.md) adds power
checks and requires separate approval before a new calibration and a
separately approved live budget. The v3 samples stay out of future series.

**Decision** — Does the measured value justify expanding the approach, or
should we simplify it?

## ST.3 · Adapt to evidence

**ST.3a · [Let the director change course](examples/cache-challenge/adaptive.md).**
The opt-in `adaptive-v1` policy gives a fresh director one decision at a
time. The owner checks the proposal, freezes each choice and selects
tests by minimax. One deadline covers four probes, two workers and two
director attempts. The offline cache controls change the next action by
changing one observed byte. A new owner can finish a committed pair and
rebuild the next request without a session transcript. A copied bundle
explains the path without launching a process.

On four ambiguous fixtures the original policy stopped after five Go
calls. Adaptive spent nine and four provider turns, testing the surviving
rows before requesting a rival. On newest eviction it stopped after five
calls and two turns. A fixed schedule supplied with all five rules up
front reached the same final distinctions in nine calls and zero turns
per candidate. Prefer fixed when those rules are available. Keep adaptive
optional where an explanation needs to be introduced later. The double
establishes the feedback and recovery paths. Live reasoning quality,
active human savings and billed cost remain open.

**Decision** — Does adaptive direction earn its extra complexity?

## ST.4 · Test diversity

Does choosing a model and reasoning effort for each assignment yield
more independently verified findings within the same budget? Keep manual
assignments as the default while testing automatic selection.

**[ST.4a · Preview the choices](https://github.com/mess-hq/ShallowThought/issues/130).**
Choose Economical, Balanced or Thorough once per investigation. The
engine checks declared capabilities, pins, independence and limits.
A local rule can choose the first planner without history or a model
call. An authorized director can recommend a profile and effort for
later work. The engine validates the proposal and explains its choice.
Avoid maintaining a table of model strengths. Keep deterministic checks
free of model calls.

**[ST.4b · Run and replay approved choices](https://github.com/mess-hq/ShallowThought/issues/131).**
Bind each choice to its authorization. Hold if a change exceeds the
grant. Preserve the recommendation, decision, model version, requested
and confirmed effort, and every attempt in the private journal. Link
each assignment to the checks that can assess it. A sound experiment
can reject a hypothesis. Replay the decision offline after a restart.

**[ST.4c · Measure the benefit](https://github.com/mess-hq/ShallowThought/issues/132).**
Compare the best single agent, fixed assignments, the local rule and
director recommendations on fresh cases under equal limits. Disable
history for these baselines. Vary model and effort separately, then
together. Measure the second runtime from ST.1h and optional pools
separately. Preserve the same-model comparison in MATH.2. Count
unsupported claims, reproducible findings, time and cost across all
attempts. Report unknown costs. Rehearse offline before any separately
approved, budgeted live trial.

**[ST.4d · Learn from my local results](https://github.com/mess-hq/ShallowThought/issues/134).**
Derive per-user recommendations from local journals and verified
evidence. Compare similar assignments by project, model version and
effort. Show sample sizes and uncertainty. Use the rule from ST.4a
when evidence is weak. Let users limit history to one project, disable
it, set retention or reset it. Keep history on device with no telemetry
or provider disclosure by default.

Test a transparent rule against the same selector without history.
Later, if enough comparable evidence accumulates, evaluate a local
machine learning model against that rule on fresh cases. Keep the same
approval limits and require a measurable gain before adoption.

**Decision** — Which combinations, if any, improve verified results
enough to justify their cost? Decide separately whether to change defaults.

## MATH · Experimental mathematics with CayleyPy

The [MATH workstream](https://github.com/mess-hq/ShallowThought/issues/36)
starts with a small puzzle from the
[CayleyPy Rapaport M2 room](https://dlgt.io/rooms/cayley/).
The first end-to-end investigation was Sweep in ST.2l.

**During ST.2j and ST.2k ([MATH.0](https://github.com/mess-hq/ShallowThought/issues/37)).**
Check that the report and offline verification preserve what each claim
covers. One valid counterexample refutes a universal claim. Agreement on a
sample leaves it open. Exhaustive checks settle only the stated finite case.
Record why work stopped separately from what the evidence established.

**Rehearse offline in ST.3 ([MATH.1](https://github.com/mess-hq/ShallowThought/issues/38)).**
Can every four-symbol position be sorted in at most three moves? A
four-move solution alone cannot rule out a shorter one. Have an independent
checker verify a counterexample, then let the director decide whether to
test a four-move bound across all 24 positions. Recover the decision
after an interruption and compare the effort with a fixed plan.

**Compare in ST.4 ([MATH.2](https://github.com/mess-hq/ShallowThought/issues/39)).**
On fresh cases, compare the director, a fixed plan and a standalone agent
under equal limits. Score correct conclusions, unsupported claims and
reproducibility. Count human preparation and every attempt. Keep the
four-symbol rehearsal out of the comparison.

**After ST.4, if justified.** [MATH.3](https://github.com/mess-hq/ShallowThought/issues/40)
imports one question as a frozen draft. Use MCP only if reading leaves the
task unclaimed. Keep room access outside agent providers and replay from
saved inputs. [MATH.4](https://github.com/mess-hq/ShallowThought/issues/41)
requires separate human approval for the exact submission and destination.
Reconcile uncertain delivery before any retry.

**Decision** — Does adaptive investigation produce enough additional
checkable findings to justify its cost and a live pilot?

## BRAND · Give Shallow Thought a Ministry identity

Reuse the [five native portraits and compact mark](assets/brand/README.md)
on desktop. The [BRAND workstream](https://github.com/mess-hq/ShallowThought/issues/66)
keeps the Ministry seal distinct from the orange computer.
[BRAND.1](https://github.com/mess-hq/ShallowThought/issues/68) checks the
existing artwork in light and dark layouts. Keep the magnifier for live
work and the receipt for genuine research uncertainty. A person must
understand every action and outcome with the artwork hidden.
[Website adoption](https://github.com/mess-hq/mess-hq.github.io/issues/3)
remains independent.

## INPUT · Choose files for an investigation

[INPUT.1](https://github.com/mess-hq/ShallowThought/issues/137) gives
the desktop and CLI one way to attach files in the Rust library. Keep
standalone questions and existing v1 files usable. A v2 question can
list individual files relative to the document. Preview only the
selected material, with each file’s purpose, digest and recipients.

Separate planning context, experiment inputs and private evaluator
checks. Importing a file grants no access. Freeze the reviewed bytes
and require fresh approval for a changed selection or recipient.
Rehearse with a note, a CSV, a private check and an unselected file.
Verify what each role receives and reopen the accepted snapshot after
the original files disappear.

## GPUI · Investigate on the desktop

The [desktop workstream](https://github.com/mess-hq/ShallowThought/issues/121)
owns the interactive experience on macOS and Linux. Build one increment
at a time and try it in the desktop app before widening scope. Share the
Rust library and private home with the CLI. Both clients will use
[`thod`](#runtime--one-daemon-for-both-clients) for managed work.
Keep workflows and permissions out of the rendering layer.

### First milestone · From question to reviewed plan

**1. [Ask a question](https://github.com/mess-hq/ShallowThought/issues/122).**
With an agent configured, the path is **Question → Planning → Proposed
plan**. Save edits locally as the user types. A standalone question needs
no project or inspection of the current directory. Show the recipients,
scope, limits, possible charges and material warnings before Start.
**Review request** expands in place to show the exact disclosure.

One deliberate **Start investigation** authorizes the current planning
request and its conditional method review. Reject a stale request.
Follow real progress and open the saved proposal, clarification or hold.
Explain uncertainty without repeating a possibly billed call. Demonstrate
the first increment offline with provider doubles.

**2. [Set up an agent](https://github.com/mess-hq/ShallowThought/issues/124).**
On a clean home, keep the question editable and show **Open Settings**.
Without an agent, Start opens the same separate Settings window. Save or
cancel returns to the question and any selected files. Saving a setting
never sends a question. Require a fresh Start after setup.

**3. [Decide on the plan](https://github.com/mess-hq/ShallowThought/issues/125).**
Show the proposed test, criteria, critique and limits. Keep the history
when the user requests a change. Accept only the exact eligible revision.
An accepted plan is a useful stopping point. It grants no experiment.

**Exit test.** Give someone a question in an unrelated checkout. Can they
tell what Start will share and spend, reach a checked plan without a
terminal and explain what it would establish? Record the first hesitation.
Distinguish uncoached use from scripted checks.

### Next · Projects, execution and results

- [Projects and storage](https://github.com/mess-hq/ShallowThought/issues/126).
  Build GPUI.4 on [INPUT.1](#input--choose-files-for-an-investigation).
  Use the shared preview in the composer. Project selection and cleanup
  can ship independently of CLI.2. Keep durable project files under the
  private home, separate from disposable attempt workspaces. Protect
  evidence, originals and unresolved work during cleanup.
- [Authorize one run](https://github.com/mess-hq/ShallowThought/issues/127).
  Explain missing prerequisites. Review inputs, evaluator, permissions
  and limits separately. Closing the window detaches observation. Show
  progress from the owner, return to the same work and confirm a stop.
- [Read the finding](https://github.com/mess-hq/ShallowThought/issues/128).
  Lead with the recommendation and its limits. Let the reader inspect
  evidence and decision history offline. Keep verification, outcome and
  publication distinct. Offer a read-only example and a linked follow-up
  with fresh permissions. Test a supported case through to its finding.

### Later · Dev Panel

Open the optional [Dev Panel](https://github.com/mess-hq/ShallowThought/issues/129)
to see how many agents are running and investigate a failure. Separate
active agents from queued work, retries and stale observations. Show
attempt history, last activity, limits and redacted failure details.
Read live counts from the owner and saved history from the journal.
Lost contact means the count is unknown. Opening the panel must never
start the daemon or change a run.

## CLI · Develop and test the core

[CLI.1](https://github.com/mess-hq/ShallowThought/issues/123) retires
both terminal interfaces. The [original welcome](https://github.com/mess-hq/ShallowThought/issues/69)
shipped. The [remaining TUI work](https://github.com/mess-hq/ShallowThought/issues/67)
is retired. Remove prompts, automatic terminal watching and
`THO_UI=plain` in a separate migration. Keep GPUI out of headless builds.

Use explicit arguments, files and grants. Bare `tho` prints usage and
exits 2. Never launch a window, wait for a key or infer permission from
the terminal. Keep scripts, JSON, diagnostics, exit codes, foreground
and detached ownership predictable. Port the core checks behind the
terminal tests before removing the old presentation. Test the same
commands with a TTY, closed stdin and redirected streams on both systems.

### Delegate research from a coding agent

A developer can ask Codex or Claude Code to investigate a question.
The agent writes a research document, calls `tho` and reports what the
saved evidence supports. Keep CLI.1 focused on terminal migration.

1. **[CLI.2](https://github.com/mess-hq/ShallowThought/issues/138) · Submit a question.**
   After CLI.1 and [INPUT.1](#input--choose-files-for-an-investigation),
   preview a TOML question locally. Show the files, recipients, limits
   and missing permissions. Submit authorized work, detach and return
   by ID. Keep planning, design acceptance and experiment grants
   separate. Prove one eligible case through to saved evidence.
2. **[CLI.3](https://github.com/mess-hq/ShallowThought/issues/139) · Read the result.**
   Extend the existing JSON commands with progress, actionable errors
   and next steps. Distinguish execution, verification, outcome and
   publication. Let a caller inspect the decisive measurements and
   limitations offline without parsing terminal text.
3. **[AGENT.1](https://github.com/mess-hq/ShallowThought/issues/140) · Ship both skills.**
   Ship Codex and Claude Code skills with one shared workflow. Retain
   the receipt across interruptions, surface missing approvals and
   verify evidence before recommending a change.

**Exit test.** Rehearse the Sweep polling question with offline doubles.
Stop for a missing grant. Resume the same investigation after the caller
exits, with no duplicate submission. Both skills should explain why the
verified result supports keeping the baseline and cite the evidence.
Alter the evidence and confirm both report the verification failure.

## Runtime · One daemon for both clients

**DAEMON.1 · Give managed work a dedicated `thod` executable.** Today
each client can start a headless copy of itself with `daemon serve`.
Move that entry point into a small binary backed by the existing Rust
service. A user should be able to start work on the desktop, quit the
app, check progress with `tho` and reopen the same investigation.

Schedule this separately after [CLI.1](https://github.com/mess-hq/ShallowThought/issues/123).
Aim to prove the handoff before [GPUI.5](https://github.com/mess-hq/ShallowThought/issues/127).
Settings and plan review can proceed with the current service.

- **Start on demand.** Ship a compatible `thod` with each client on
  macOS and Linux. Both connect over the existing Unix socket to one
  owner per `THO_HOME` (default `~/.tho`). Keep `tho daemon start`,
  `tho daemon status` and `tho daemon stop`. The owner exits after ten
  idle minutes. No display or login service is required.
- **Work offline.** Let people edit drafts, save settings and read saved
  evidence with the daemon stopped. Preserve CLI foreground
  behavior. The daemon owns admitted planning and managed experiments,
  including agent lifetimes, grant checks, deadlines and recovery.
- **Protect active work.** Verify the daemon's identity and protocol.
  Hand off from an older owner only when idle. A missing or incompatible
  helper must leave existing work intact and explain how to recover.
  Reuse the private journals, configuration and evidence in place.

**Exit test.** With offline doubles on macOS and Linux, request startup
from both clients simultaneously. Verify one owner. Submit one managed
job, close both clients and reconnect while it runs. A busy owner must
survive an attempted upgrade. Confirm the same ID, attempts, deadline
and charges, with no extra grant or provider call on reconnect. After
completion and idle exit, read the evidence without starting `thod`.
Start it again and verify that both clients see the same result.

## Later · Choose another research agent

[AGENT.2](https://github.com/mess-hq/ShallowThought/issues/144) lets me
assign work to another installed agent after the desktop investigation
works end to end. In [AGENT.1](https://github.com/mess-hq/ShallowThought/issues/140)
an agent submits a question through `tho`. Here Shallow Thought chooses
the worker, discloses the approved inputs and checks the result.

Compare OpenCode, Pi and Gemini CLI on one bounded assignment. Evaluate
Agent Client Protocol (ACP) alongside native CLI support and compatible
wrappers. Qualify one additional worker for one role first. Preserve the
[existing holds and entry criteria](docs/provider-architecture.md#prov6--entry-and-exit-criteria).
An unknown required capability stops dispatch. Keep approval, budgets,
recovery and replay in Shallow Thought.

**Exit test.** Show the selected route before launch. With offline doubles,
cancel an attempt, restart the owner and verify the recorded outcome
without another start. Report live compatibility separately.

### Liaison · Department of Inter-Agent Affairs

Keep the first integrations in each product. Once AGENT.2 and
[Second Look’s review workflow](https://github.com/mess-hq/SecondLook/issues/39)
both work, use the [Liaison investigation](https://github.com/mess-hq/SecondLook/issues/8)
to compare sanitized fixtures and repeated fixes. Extract only proven
common agent communication into a shared Rust library. Try one adapter
in both products and verify independent upgrades and rollback. Leave
authentication and agent execution to the installed tools. Neither
product needs the library to ship.

## Later · Forge

Qualify native execution and containment separately. Demonstrate that work
runs correctly and that its effects stay within the agreed limits.

**Decision** — Is it safe and worthwhile to commit scarce machine time?
