# Contributing to Shallow Thought

Shallow Thought aims to give one engineer independently checkable evidence
for a bounded question. Use the [README](README.md) for what works today and
the [roadmap](ROADMAP.md) to identify the evidence your change should enable.

## Ownership and scope

- Humans set objectives and budgets, approve exceptions and decide whether
  to adopt a result. Stop and surface the decision when work would exceed
  that authority. Delegate agent execution to existing provider runtimes.
- Keep local operation possible without a hosted control plane. A client
  may detach, so keep authoritative state and ownership of running processes
  independent of the client's lifetime. Test that disconnecting a client
  does not lose work or leave processes unaccounted for.
- Introduce infrastructure or abstractions only for a demonstrated need in
  the active milestone. Explain why each new dependency is necessary and
  run `cargo deny check`. Leave domain model choices for design review.

## Evidence and recovery

- Apply deterministic decision rules to recorded inputs and events. Verify
  that replay reaches the same decision regardless of scheduling or thread
  count. For variable measurements and model outputs, retain raw observations
  and record their provenance, including the model and runtime used.
- Track a logical task separately from its attempts. Account for the effort
  and cost of every attempt, including failures and interruptions. If an
  effect is uncertain, reconcile what happened before retrying. Test that
  late results from superseded attempts cannot change accepted evidence.
- Keep agent claims, independent observations and decisions distinct.
  Freeze each submission before evaluating it against a versioned contract.
  Preserve failures, uncertainty and the inputs needed to replay the checks.
  Report unavailable isolation or resource controls and require human
  approval for exceptions.
- Protect private data when collecting evidence. Never put private paths,
  credentials or personal data in code, tests, docs or commit messages.

## Rust and CLI conventions

Follow the [Rust style guide](docs/rust-style.md) for module boundaries,
reading order and spacing. Before submission, read the changed code from a
caller's perspective, inspect the audit findings and explain justified
exceptions in the PR.

- Keep behaviour in the `shallowthought` library. The `cli` module parses
  arguments and dispatches commands. The thin `tho` binary in `src/main.rs`
  supplies build metadata, arguments and streams and returns the exit status.
- Pass dependencies and cancellation explicitly. Avoid global mutable state.
  Test behaviour in process with injected inputs and streams as in `cli::run`.
  Cover the executable in `tests/cli.rs`.
- Keep explicit help and `version` on stdout with status 0. Send diagnostics
  to stderr. Runtime failures return 1 and usage errors return 2. Keep the
  no-argument usage test. Commands never prompt or depend on terminal detection.
- Use typed error enums deriving `thiserror::Error`. Outside tests, never use
  `unwrap`, `expect` and `panic!` on paths reachable from user input.
- Use idiomatic Rust 2024 and `cargo fmt`. Explain why in comments. Use
  `unsafe` only when no safe API exists. Put one operation in each block
  and document its invariants with a `// SAFETY:` comment. Keep both
  `multiple_unsafe_ops_per_block` and `undocumented_unsafe_blocks` denied.

## Verification before submission

Add tests for changed behaviour. Keep ordinary tests hermetic with fixtures
and temporary directories. They must not depend on developer data, installed
external tools, network access or provider credentials. Real provider checks
require explicit opt-in and a declared budget. Report their results separately
from deterministic checks. Never fall back to a paid call automatically.

Use the toolchain pinned in [rust-toolchain.toml](rust-toolchain.toml).
Handle toolchain bumps and any resulting lint fixes in a dedicated change.
Run all checks locally before submission.

```sh
cargo fmt --all --check
cargo clippy --locked --all-targets --all-features -- -D warnings
./scripts/style-audit.sh
./scripts/style-spacing.sh check --base origin/main
cargo test --locked --all-targets
python3 -IB examples/isolated-runner/test_go_recovery.py
python3 -IB examples/isolated-runner/test_boundary_evidence.py
python3 -B examples/ferret/test_rehearsal.py
python3 -B examples/follow-up/test_demo.py
python3 -B examples/research-follow-up/test_double.py
python3 -B examples/cache-challenge/test_double.py
python3 -B examples/prov-5/test_trial.py
python3 -B examples/prov-7/test_transcripts.py
cargo build --locked --release
python3 -B examples/planning/test_workflow.py target/release/tho
python3 -B examples/planning/test_questions.py target/release/tho
python3 -B examples/planning/test_review.py target/release/tho
python3 -B examples/planning/test_methodology.py target/release/tho
python3 -B examples/planning/test_profiles.py target/release/tho
python3 -B examples/planning/test_perspectives.py target/release/tho
python3 -B examples/planning/test_setup.py target/release/tho
python3 -B examples/planning/test_evaluator.py target/release/tho
python3 -B examples/planning/test_poll.py target/release/tho
python3 -B examples/planning/test_generated.py target/release/tho
python3 -B examples/planning/test_validation.py target/release/tho
python3 -B examples/planning/test_history.py target/release/tho
python3 -B examples/planning/test_parity.py target/release/tho
cargo deny check
```

The [spacing script](scripts/style-spacing.sh) installs the pinned
[rust-spacing CLI](https://crates.io/crates/rust-spacing) under `target/`
on first use. Use the same script for local checks and CI.

The Ferret and planning checks need Python 3.11+ and its standard library.
Planning tests use the library test executable built by Cargo offline for
typed actions, real owner handoffs and provider doubles. They use the release
binary for independent reads. Only the CLI parity check needs a pseudo-terminal.

CI checks formatting, Clippy, tests, the Ferret rehearsal inputs, release
builds, the offline planning and review workflows and CLI smoke tests on Linux and macOS.
Linux also checks dependency policy, runs the style audit and a full
spacing scan. Style findings invite review. A failed audit command or a
missing blank line at a changed boundary in a pull request blocks CI.
