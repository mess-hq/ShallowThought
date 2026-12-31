# Ask a question in Shallow Thought

This experimental GPUI window follows one standalone question through a
proposed method and a fresh methodology review. It stops there. Starting
does not approve the plan, share a checkout or authorize an experiment.

## Try it without a provider

Run these commands from the repository root on a Mac with a graphical
session, Xcode and Python 3.11 or newer. Use the repository's pinned Rust
toolchain. The first build needs access to the locked crates.

```sh
cargo build --locked --release
cargo build --locked --release --manifest-path desktop/Cargo.toml
python3 -B desktop/tests/offline.py --reopen
```

Type this question exactly, including the micro signs.

> Can Sweep poll every 10 or 25 µs instead of 50 µs and use less CPU without slowing down scans?

**Review request** replaces the illustration. Scroll through the frozen
brief, recipients, instructions, actual planner input and response schemas.
For questions with invisible formatting, a separate escaped view identifies
those characters without changing the request.
At narrow widths the disclosure follows the editor. Escape closes it. Return
in the question adds a line. Tab and Shift-Tab move among the controls.

Choose **Start investigation** once. The offline planner answers this
question with a sample design. Other questions get a clarification. A valid
proposal permits a single conditional review within the same deadline.
The replies are synthetic and no scan takes place.

Close the window and the helper opens the same home once more. You can
also close it before starting and come back to the saved draft. Omit
`--reopen` for a single window. The helper creates a temporary private home,
a separate working directory and an isolated search path containing only the
[planning double](../examples/planning/double.py) with [these answers](tests/double.py).
It prints the observed call count, stops the temporary owner and removes the
fixture after the last window closes.

## Use an existing profile

The ordinary executable is `desktop/target/release/shallowthought-desktop`.
It uses `THO_HOME` or `~/.tho` and the existing
[agent settings](../docs/questions.md#choose-agents). With real settings, **Start can
incur charges**. The app does not configure accounts or check logins on open.
A missing or unusable profile leaves the editor available.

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

The window may still be waiting for the owner's decision when the deadline
passes. A review accepted just before expiry can appear in the journal
afterward. Checking for that record never extends the deadline or authorizes
another call.

There is one desktop bookmark per home in this version. Plan decisions,
corrections, profile editing, attachments and execution are outside this
window.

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
python3 -B desktop/tests/native.py --captures target/gpui-screens
```

Choose a new capture directory or omit `--captures`. The last command drives
a native window through the opt-in debug driver. Use `--show` for the primary
walkthrough in an unlocked, visible session. The ordinary run can exercise
the window in the background. A GPUI test separately exercises Paste with an
in-memory clipboard and checks the saved text after reopening.

The native exercise compares the expanded disclosure with both providers'
observed inputs and schema digests. It counts the grant, proposal, review,
calls and experiment rows. It checks focus, selection, scrolling, blocked
saves, stale settings, concurrent edits, owner handoff, reconnect, a blocking
critique, a failed review and owner loss. It also opens a second window
during submission and verifies that it recognizes a definitive refusal
without starting anything. All provider processes are doubles.
Only test setup and teardown use administrative commands from `tho`.

On Linux, build from the root with the platform development libraries
available, including fontconfig, FreeType, Wayland, XCB and xkbcommon with
X11 support. For example, on ARM64 or with a matching linker and sysroot,
run `cargo build --locked --manifest-path desktop/Cargo.toml --target aarch64-unknown-linux-gnu`.
The window needs a graphical session and supported graphics backend. On
Linux, a launch without Wayland or X11 exits with a diagnostic. The owner
still runs without a display.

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

## Native captures

These are GPUI-rendered window contents from the scripted macOS exercise
with the offline profiles. The debug build selects each palette locally.
Window-server controls are outside these frames.

| Stage | Light | Dark |
| --- | --- | --- |
| Question | [Composer](screens/light-01-question.png) | [Composer](screens/dark-01-question.png) |
| Review request | [Expanded](screens/light-02-request.png) | [Expanded](screens/dark-02-request.png) |
| Planning | [Waiting for review](screens/light-03-planning.png) | [Waiting for review](screens/dark-03-planning.png) |
| Proposed plan | [Method and critique](screens/light-04-plan.png) | [Method and critique](screens/dark-04-plan.png) |

[See the narrow layout at 640 points wide.](screens/light-narrow.png)
