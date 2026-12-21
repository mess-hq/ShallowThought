# Rust style for Shallow Thought

A reader following a run should be able to tell who can start work, which
facts have been recorded and what happens after an interruption. Use these
rules for new and substantially changed Rust, including tests and build code.
Keep unrelated cleanup out of feature patches. [AGENTS.md](AGENTS.md) covers
behaviour, safety and the required checks.

## Give each module one job

- Put behaviour in the library. Keep `main` to process setup, streams and exit
  status, and `cli` to parsing, dispatch and presentation. A second caller
  should be able to use the same operation without constructing CLI arguments.
- Name modules after the responsibility they own. For example,
  [events.rs](src/experiment/worker/codex/events.rs) decodes provider events.
  The worker decides whether an observation can become a submission. Keep
  provider details out of recovery. Avoid catch-all `utils` and `common` files.
- Start private. Widen to `pub(super)`, then `pub(crate)`, only as callers
  require. Reserve externally reachable `pub` for a supported library contract.
  Re-export the small interface siblings need from their common parent.
  Keep construction and validation with the type whose invariants they protect.
- Use a sibling `name.rs` for a new leaf. Put children under `name/`. Follow
  an existing parent's layout and keep its entry point short. Extract a child
  when a second responsibility has its own vocabulary, dependencies or tests.
  Crossing **500 physical lines** calls for a split or a reason to keep the file
  together. Move a coherent operation with its private helpers and tests.

## Make a file easy to scan

1. Open with `//!` explaining the responsibility and any surprising boundary.
   Put child declarations and intentional re-exports near the top.
2. Separate standard library, external crate and local imports with blank
   lines, in that order. Import named items. A local enum glob in an exhaustive
   match and `use super::*` in a unit test are reasonable exceptions.
3. Put shared constants and domain types before the operations that use them.
   Keep a type and its implementations together. Lead with the constructor or
   main operation, then helpers in reading order. Leave trait methods in trait
   order. Preserve order wherever it affects macros, layout or serialized data.
4. Put a blank line between functions and between distinct phases inside a
   function. Keep attributes, rationale and the item together. Let Rust 2024
   rustfmt wrap expressions. Aim for 100 columns even where it leaves strings
   and comments alone. Preserve exact fixture bytes and protocol text.
5. Put short unit tests last in `#[cfg(test)] mod tests`. Move a large suite to
   a test module split by scenario. Keep executable contracts in `tests/`.

## Write the decision so it can be checked

- Name the effect. Use verbs like `inspect`, `persist` and `dispatch` and
  predicates like `is_active`. Distinguish a run ID from an attempt ID, and
  elapsed milliseconds from a deadline. Use short names only for short scopes.
- Prefer an enum for exclusive states. A call such as `resume(id, true, false)`
  hides which permission was granted. Pass a named decision such as
  `resume(id, Approval::Candidate(digest))` when approval binds particular
  bytes. Keep independent facts separate. Review even two adjacent flags.
- Give each function one question to answer or one effect to perform. Keep
  orchestration readable top to bottom. Pass dependencies and cancellation
  explicitly. At **more than five arguments**, look for a concept with a real
  invariant before introducing a parameter object. Avoid a bag of dependencies.
- Use guard clauses and `let ... else` for early exits, `?` for propagation and
  an exhaustive `match` for state transitions. Prefer a loop when a chain hides
  mutation, short-circuiting or failure. At a fifth nested block, name the
  inner decision or return early. Keep lock lifetimes and write order visible.
- At **more than 100 Clippy lines** or **cognitive complexity above 25**,
  separate input gathering, pure decisions and effects. For example, a status
  reader can collect journal facts, derive the next action and render a reply
  separately. Keep the point where time is sampled explicit. Avoid extracting
  arbitrary chunks merely to meet a number.
- Document public contracts with `///`, including effects, units and a
  `# Errors` section for fallible operations. Preserve causes in typed errors.
  Explain *why* in local comments, particularly around recovery and ownership.
  For unsafe code follow the [safety rules](AGENTS.md#rust-and-cli-conventions).
- Name tests after observable outcomes. Separate setup, action and assertions
  with blank lines. Share fixture construction, keep the triggering event and
  expected result in the test, and make any required ordering explicit.
  A long interruption scenario can stay linear when splitting it would hide
  the sequence of durable writes and restarts.

## Enforce and review

Run the [submission checks](AGENTS.md#verification-before-submission).
Formatting and enabled lints block CI. In particular Clippy rejects ordinary
wildcard imports, more than three direct boolean parameters or fields in
covered signatures or structs, and lint allowances without reasons.

The remaining rules require review. For each changed operation, check its
owner, visibility, failure path and test. If it crosses a review threshold,
explain in the PR which invariant or sequence is easier to verify intact.
Do not expand existing debt silently. Keep independent cleanup in focused,
behaviour-preserving changes.

Get human approval for exceptions. For an approved lint exception use a
narrow `#[expect(..., reason = "...")]` on the affected item and explain the
constraint and when it can be removed. Keep the safety denies and strict
warning policy intact. [Measurements and tool limits](docs/style-audit.md)
show which rules can become blocking after cleanup.
