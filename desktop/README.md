# Ask a question in Shallow Thought

Use the experimental GPUI window to ask a standalone question, inspect the
proposed test and its review, request a correction and accept an exact
revision. Acceptance is a local design decision. It grants no evaluator work,
file access, experiment or publication.

Use the [CLI](../docs/questions.md#submit-a-question-file) to submit a
TOML question with attachments. Read either journey with
`tho status PROPOSAL_ID --json` in the same private home. The proposal ID
stays the same during a correction. A [separate execution grant](../docs/questions.md#supervise-one-comparison)
is required for an eligible experiment.

## Try it without a provider

Run these commands from the repository root on a Mac with a graphical
session, Xcode and Python 3.11 or newer. Use the repository's pinned Rust
toolchain. The first build needs access to the locked crates.

```sh
cargo build --locked --release
cargo build --locked --release --manifest-path desktop/Cargo.toml
python3 -B desktop/tests/offline.py --first-run --reopen
```

Each invocation starts with a fresh, empty private home. For the sample
proposal use this exact question, including the micro signs.

> Can Sweep poll every 10 or 25 µs instead of 50 µs and use less CPU without slowing down scans?

1. **Write first.** Type the question and select “10 or 25 µs”. Wait for
   **Saved locally**. With no agent, **Start investigation** opens a separate
   Settings window. Nothing is queued. Try Cancel, Escape or closing that
   window. The selection stays in place. Open Settings again.
2. **Configure one agent.** Choose **Codex CLI**, keep the supplied temporary
   executable and click **Read version** or type `0.179.0`. Choose
   `gpt-6.2-sol` under **Models**. You can also use the **Claude Code**
   double with `2.1.353` and `claude-fable-5`. Use only these temporary
   executables in the tryout. Keep **Follow planner** and save.
3. Check that the editor still has focus, the same text and selection, and
   that you can see both recipients and the shared limit. Saving never
   sends the question. Only a **new Start investigation** on the current
   request can grant permission to plan.

**Configure first.** Run the same command again and choose **Open Settings**
before typing. Follow step 2. The editor returns empty and focused. Close
the composer to reopen the same home once. The provider is ready and there
is still no investigation. Type the question when you are ready.

**Review request** replaces the illustration. Scroll through the frozen
brief, recipients, instructions, actual planner input and response schemas.
For questions with invisible formatting, a separate escaped view identifies
those characters without changing the request.
At narrow widths the disclosure follows the editor. Escape closes it. Return
in the question adds a line. Tab and Shift-Tab move among the controls.

Choose **Start investigation** once. The offline planner answers this
question with a sample design. Other questions get a clarification. You can
copy the original question, but you cannot edit it or reply in this window.
A valid proposal permits a single conditional review within the same deadline.
If the planner asks for detail during a correction, **Request changes**
remains available on the saved plan.
The replies are synthetic and no scan takes place.

## Decide on the plan

Read **Revision 1**. In this example, 10 of 12 pairs must save at least
20 ms of CPU without taking longer. Check the stopping rule, then open
**Full critique** to see what would change the decision. **Plan details
and assumptions** includes correctness checks, resources and permissions.
The reviewer is assessing a proposed method. No measurements exist.

Choose **Request changes** and use this exact note.

> Please report the median CPU savings and the change in wall time separately, even if neither candidate meets both targets.

1. Check the planner and reviewer, shared deadline and possible charges.
   Open **Exact request** to inspect the input and schemas. Try **Cancel**.
   You return to the same reading position. The total remains two calls.
2. Reopen **Request changes**, enter the note and choose **Send changes**.
   The planner receives the note and current design. Only a valid replacement
   gets an independent review. That costs up to two additional calls within
   the new shared deadline. Check **Compare revisions** for the actual change
   to the measurement instructions. Visit **Earlier revision**, then **Back
   to latest**. The earlier plan and its critique remain available.
3. On the reviewed replacement, choose **Accept plan**. Look for **Plan
   accepted · Revision 2** and **No experiment has started.** Open **Decision
   receipt** to inspect the local decision and its assessment. The total is
   still four calls. Accepting the first design directly takes two calls total.
4. Close and reopen to check the same receipt. **Withdraw acceptance** shows
   which decision and dependent evaluator drafts will retire. Cancel keeps
   the acceptance. Confirming preserves their history, enables corrections
   and allows a distinct new acceptance. Neither action contacts an agent.

With `--reopen`, closing the window opens the same home once more. You can
also close it before starting and come back to the saved draft. Omit
`--reopen` for a single launch. Omit `--first-run` to use the original
preconfigured fixture. The helper supplies a separate working directory,
private login directories and a search path containing only the
[Codex](../examples/planning/double.py) and
[Claude Code](../examples/planning/claude_double.py) doubles with
[these answers](tests/double.py). It counts explicit version checks
separately from planning calls, stops the temporary owner and removes the
fixture after the final window closes.

## Use your own agent

The ordinary executable is `desktop/target/release/shallowthought-desktop`.
It uses `THO_HOME` or `~/.tho` and the existing
[agent settings](../docs/questions.md#choose-agents). With real settings, **Start can
incur charges**. The app does not configure accounts or check logins on open.
A missing or unusable profile leaves the editor available.

Use **Settings** in the title bar or press Command-comma on macOS. Reopening
it brings the same window and unsaved edits forward. You can continue
editing the question in the original window. Closing Settings returns to
that editor. Autosaves finish in order before Start becomes available.

- Under **Providers**, choose an installation found on the local search path,
  use **Choose…**, or enter an absolute path. Choosing a specific file or
  adding a model pins the displayed path, even if the previous setting was
  a command name. If that file disappears, pick a replacement explicitly.
  Opening Settings alone leaves command names unchanged.
- You can repair both tools in one save, even when existing profiles have
  no installations yet. Check the affected profiles and assignments before
  saving. A new model uses the selected provider. Looking at an unused,
  unconfigured alternative or reading its version does not add it when
  you switch back.
- Discovery inspects local files. The model list uses saved IDs and local
  examples. Neither confirms login, model access or price. Enter the CLI
  version yourself or use **Read version** for an executable you trust.
  This runs that file directly with `--version`, closed input, a temporary
  working directory and home, bounded output and a three-second timeout.
  Changing the executable path clears the version, even when you return
  to a previously selected path.
  If the file changes after a version check, read or enter the version again.
  This is still a local program running with your permissions.
- Entering a model ID chooses a matching profile or creates one. Clearing
  it restores the last saved profile you chose as planner during this
  visit, or the original default if you made no choice. That choice is
  shared across providers. Choosing a planner under **Defaults** takes
  precedence over a model already entered.
- Under **Defaults**, set the methodology reviewer to **Follow planner**
  to use the planner in a fresh session. Choosing its name instead pins
  that reviewer even when the planner changes. If you pin a new model as
  reviewer and then clear the model, the tab returns to your last shared
  reviewer choice. Draft-specific choices take precedence over the defaults.
- Saving uses the same private `environment.toml` as the CLI. An unchanged
  save leaves the file alone. If another writer changes it, **Go back**
  keeps your values for comparison. **Discard edits and reload** reads
  the latest file. A malformed file must be repaired before saving.
  Settings checks the file again after validating the installations.
  Finish manual file edits before saving in Settings. An external editor
  that ignores the lock can still write between the last check and replacement.
- If another writer holds the file lock, the desktop waits up to one
  second to acquire it. A busy message means the attempt has ended.
  Your edits are still available. Save again to retry or Cancel to leave.
  Releasing the lock alone cannot publish the edit.

The first nonblank edit creates a typed question in the private drafts
database. The desktop bookmark there preserves the editor text separately
when the canonical brief trims whitespace or the editor has been cleared.
A cleared editor cannot submit the previous nonempty brief. Changes to the
same draft by another client block stale writes and starts. Copy unsaved
text before discarding it. If another client added context, requested review
or started planning, the saved question reopens read-only here. Use the
existing `tho` history to inspect that client's work.

The library freezes the planning request with inspection off. A deliberate
activation consumes that offer and the owner checks admission again. The
desktop records the request ID and original editor text before sending.
Closing the window after admission leaves the owner running. Reopening reads
the same journal even without the profile or provider executable. An
unconfirmed delivery never triggers a retry.

Saving settings cannot redirect a call already in progress. The owner
checks the settings again before admitting the conditional review. If they
have changed, the plan stays readable and **Review incomplete** explains
the skipped call. A review already under way keeps its original recipient.

The window may still be waiting for the owner's decision when the deadline
passes. A review accepted just before expiry can appear in the journal
afterward. Checking for that record never extends the deadline or authorizes
another call.

The bookmark stays on the same proposal. A change or retry records its
own request ID before dispatch. While delivery or cleanup is uncertain,
**Check again** only reads local history. Inspect the attempt and possible
charges before any [human accounting](../docs/questions.md#account-for-a-lost-call).
A missing receipt alone cannot establish that nothing ran.
If the owner cannot be reached and the reservation cannot be cleared,
the sending window keeps a selectable copy of your correction beside its
request ID. Copy it before closing. The bookmark holds the ID alone.
Checking again or reopening never resubmits the note.

If the window confirms that your correction was never sent, your note
stays in the editor even when local history is unavailable. **Check terms
again** prepares a fresh request for that same revision. Only **Send
changes** submits it. If another window changed the plan or reserved a
request, copy your note before cancelling to see the current record.
If a requested revision can no longer be verified, the reader identifies
it and keeps the last verifiable revision on screen, read-only.

**Retry review** appears only for an eligible missing, skipped or failed
assessment. Check the reviewer, cost warning and fresh limit before **Send
review**. That authorizes one reviewer call. **Requests and possible
charges** distinguishes a prompt withheld before launch from a call that
may have incurred charges. A provider estimate is separate from billed
cost. If the discussion is too long for another correction, the reader
explains why. A review that still fits and an eligible local decision remain
available. Keep the history and request a fresh proposal if the design
needs to change. A valid critique, including a blocker or request for a
decision, stands until the plan changes. See
[Review a plan](../docs/questions.md#review-a-plan) for details.

There is one bookmark per home. Advanced profile and pool management,
attachments, evaluator work and execution remain outside this window.

## Verify the desktop

Run the [headless checks](../AGENTS.md#verification-before-submission)
separately. They include the library and owner regressions. The desktop is
an independent Cargo workspace with its own lockfile. After the two release
builds above, run these additional commands from the repository root.

```sh
cargo fmt --manifest-path desktop/Cargo.toml --all --check
cargo clippy --locked --manifest-path desktop/Cargo.toml --all-targets --all-features -- -D warnings
cargo test --locked --manifest-path desktop/Cargo.toml --all-targets
cargo test --locked --manifest-path desktop/Cargo.toml --all-targets --all-features
cargo build --locked --manifest-path desktop/Cargo.toml --features native-test
python3 -B desktop/tests/native.py --show --captures target/gpui-screens
```

Choose a new capture directory or omit `--captures`. The last command drives
native windows through the opt-in debug driver. With `--show` it requires
the walkthrough windows to be visible in an unlocked session. Omit
`--show` for a background exercise. A GPUI test separately exercises Paste
with an in-memory clipboard and checks the saved text after reopening.

The first-run cases check the saved draft identity and revision before
replacing the selected text and restoring it. They compare the window
count, scroll positions, saved file bytes, process launches and grant
records across setup, cancellation, explicit probes and conflicts.
They also replace the executable between reading its version, editing the
model and saving, including while publication waits for a lock. They check
the planner on both provider tabs after clearing a model, and verify that
a timed-out save leaves no staged file or delayed write after Cancel,
retry or a concurrent edit. They repair one automatic planner, two moved
or undeclared installations for pinned roles and a missing reviewer.
The Claude fixture checks login with empty input only after Start.

The native exercise compares the expanded disclosure with both providers'
observed inputs and schema digests. It counts the grant, proposal, review,
calls and experiment rows. It checks focus, selection, scrolling, blocked
saves, stale settings, concurrent edits, owner handoff, reconnect, a blocking
critique, a failed review and owner loss. It changes the reviewer while
each call is in progress and reopens the resulting history offline.
It also opens a second window during submission and verifies that it
recognizes a definitive refusal without starting anything. All provider
processes are doubles.

The plan cases in [plans.py](tests/plans.py) and
[plan_races.py](tests/plan_races.py) include cancelled edits, replacement,
unchanged replies, a failed login check, recovery after a launched review
failed, unavailable history during Send and the next read, a changed target
during recheck, competing decisions and retries, a failed reservation
release, a crash between reservation and admission, a damaged draft,
a missing review index or journal, an unavailable middle revision and
loss of the owner.
The [independent ledger](tests/ledger.py) recomputes event
links, grant inputs, plan identities and assessment digests from saved
bytes. It checks the recipients, schemas, deadlines,
withdrawal targets and absence of execution independently of the window.
These checks cover campaign runs, evaluator preparations, qualification
reservations and the experiment journal, including tables created on demand.
Only the test harness uses administrative commands from `tho`.

On Linux, build from the root with the platform development libraries
available, including fontconfig, FreeType, Wayland, XCB and xkbcommon with
X11 support. For example, on ARM64 or with a matching linker and sysroot,
run `cargo build --locked --manifest-path desktop/Cargo.toml --target aarch64-unknown-linux-gnu`.
The window needs a graphical session and supported graphics backend. On
Linux, a launch without Wayland or X11 exits with a diagnostic. The owner
still runs without a display. The tested Linux X11 backend does not support
GPUI screenshot export. Run the walkthrough without `--captures`. In a
container, use an init process that reaps orphaned children so the owner-loss
case can verify that the double exited.

```sh
xvfb-run -a -s "-screen 0 1600x1080x24" env -u WAYLAND_DISPLAY \
  python3 -B desktop/tests/native.py --show
```

To test Copy and Paste after a local refusal, use a **private display**
with its own clipboard. This extra check replaces the clipboard contents.

```sh
xvfb-run -a -s "-screen 0 1600x1080x24" env -u WAYLAND_DISPLAY PYTHONPATH=desktop/tests \
  python3 -B -c 'import plan_races as p; p.local_refusal(private_clipboard=True)'
```

### Uncoached milestone check

Separately on macOS and Linux, give a participant the question in an
unrelated checkout with the offline app ready. Keep the walkthrough out of
view. Ask them to explain the recipients and cost, reach a reviewed design,
describe what would change their decision and say whether anything ran.
Record the first hesitation and any assistance. Scripted runs leave that
observation pending.

## Dependency decision before merge

`gpui-kit = 1.2.0` supplies GPUI 0.3.0 through its `gpui-pre` feature, the
native multiline editor, platform window support and an opt-in input and
capture driver. The lock pins the same GPUI for the app and widget.
The macOS backend uses Metal. Linux includes Wayland and X11. The default
desktop build omits the driver. `tempfile` gives the paste test a disposable
home in a separate process. The headless crate has no GUI dependency.

```sh
cargo deny check
cargo deny --manifest-path desktop/Cargo.toml --config deny.toml --locked \
  -t aarch64-apple-darwin -t x86_64-apple-darwin \
  -t x86_64-unknown-linux-gnu -t aarch64-unknown-linux-gnu check
```

The desktop graph fails the repository license allowlist. The macOS and
Linux targets above have these transitive requirements outside the policy.
No exception has been applied. The dependency decision remains with the
maintainer before merge.

| Requirement | Crates |
| --- | --- |
| MPL-2.0 | cbindgen, option-ext |
| BSD-2-Clause | arrayref |
| BSD-3-Clause | encoding_rs, exr, lebe, sha1_smol, subtle, tiny-skia, tiny-skia-path |
| Zlib | foldhash, slotmap |
| ISC | libloading |
| CC0-1.0 | tiny-keccak |

Running the desktop command without target filters adds one Windows-only
dependency, `dwrote` (MPL-2.0). The headless policy check passes separately.

The filtered desktop check reports the same three advisory errors on
GPUI.1, GPUI.2 and GPUI.3. RUSTSEC-2026-0751 applies to `zgvariant 2.0.0`
and RUSTSEC-2026-0752 appears for `zbus 5.19.2` and `zbus 6.11.0`. The
desktop lockfile and repository policy are unchanged.

## Desktop portraits

The question page keeps the [full scene](assets/shallow-thought-hero.png)
and motto. Settings shows Idle. The reader shows the magnifier only during
confirmed planning. The question slip accompanies a saved proposal while
it awaits review, during review and when inspecting the reviewed method.
Even a supported method is still a proposal.

During a correction, when delivery is uncertain, when work stops or when
review is unavailable, the status explains why the plan can remain visible
without a portrait. Accepting a design leaves the question slip in place.
The stamp is for a determinate research decision, including rejection.
The receipt is for completed research that leaves the question open.
This window reaches neither outcome.

This **asset proof** shows all five [installed PNGs](assets/portraits/)
on the light and dark sidebar colors. It uses 148 points for Idle and 146
for the other poses. See the [rear mounting study](../assets/brand/DESIGN.md#draw-the-arms-behind-the-drive)
for the two hidden shoulder tracks.

![Desktop asset proof on cream and charcoal. Idle leans on a glove, Investigating magnifies one eye, Reviewing holds a question slip, Concluded stamps an empty outline and Inconclusive prints IT DEPENDS.](screens/portrait-proof.png)

## Native captures

These are GPUI-rendered window contents from the scripted macOS exercise
with the offline profiles. The debug build selects each palette locally.
Window-server controls are outside these frames.

| First visit | Light | Dark |
| --- | --- | --- |
| Empty home | [First launch](screens/light-first-launch.png) | [First launch](screens/dark-first-launch.png) |
| Configure an agent | [Settings](screens/light-settings.png) | [Settings](screens/dark-settings.png) |
| Return to the question | [Saved](screens/light-return.png) | [Saved](screens/dark-return.png) |
| Concurrent change | [Compare](screens/light-conflict.png) | [Compare](screens/dark-conflict.png) |

Also see [configure before typing](screens/light-ready-to-write.png)
and [narrow Settings](screens/dark-narrow-settings.png).

The walkthrough holds the planner and reviewer separately to capture each step.

| Stage | Light | Dark |
| --- | --- | --- |
| Question | [Composer](screens/light-01-question.png) | [Composer](screens/dark-01-question.png) |
| Review request | [Expanded](screens/light-02-request.png) | [Expanded](screens/dark-02-request.png) |
| Planning | [Planner active](screens/light-active-planning.png) | [Planner active](screens/dark-active-planning.png) |
| Checking the proposal | [Review in progress](screens/light-03-planning.png) | [Review in progress](screens/dark-03-planning.png) |
| Proposed plan | [Revision 1](screens/light-04-plan.png) | [Revision 1](screens/dark-04-plan.png) |
| Request changes | [Correction](screens/light-correction.png) | [Correction](screens/dark-correction.png) |
| Compare revisions | [Revision 2](screens/light-revised.png) | [Revision 2](screens/dark-revised.png) |
| Review incomplete | [Retry available](screens/light-failed-review.png) | [Retry available](screens/dark-failed-review.png) |
| Plan accepted | [Local decision](screens/light-accepted.png) | [Local decision](screens/dark-accepted.png) |
| Owner lost during review | [Uncertain call](screens/light-uncertain.png) | [After recovery](screens/dark-uncertain.png) |

At 640 points wide, inspect the [request](screens/light-narrow.png)
and [plan](screens/light-narrow-reader.png) without sidebar artwork.
See [review recovery at 390 points](screens/light-narrow-review.png).
