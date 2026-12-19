# AGENTS.md

Guidance for people and coding agents working on `shallowthought`.

## What this project is

ShallowThought — the second greatest computer of all time. A Rust library
with a thin command-line binary. (Replace this paragraph with the project's
purpose once it is settled.)

## Principles

1. **Logic lives in the library.** `src/lib.rs` and its modules hold all
   behaviour; `cli` only parses arguments and wires commands; `src/main.rs`
   only gathers real dependencies (build metadata, process arguments, standard
   streams) and turns the result into an exit status.
2. **Testable without a process.** Commands take their inputs and output
   streams explicitly (see `cli::run`), so behaviour is tested in-process;
   `tests/cli.rs` covers the binary end to end.
3. **Stable exit statuses.** `0` success, `1` runtime error, `2` usage error
   (`cli::EXIT_*`). Help goes to stdout, diagnostics to stderr.
4. **Typed errors.** Errors are enums deriving `thiserror::Error`. No
   `unwrap`/`expect`/`panic!` on paths reachable from user input outside
   tests.
5. **`unsafe` is exceptional.** Only where no safe API exists, one operation
   per block (`multiple_unsafe_ops_per_block`), each with a `// SAFETY:`
   comment (`undocumented_unsafe_blocks`); both lints are denied in
   `Cargo.toml`.
6. **Determinism.** Same input, same output, regardless of thread count or
   scheduling.
7. **No speculative machinery.** No async runtime, plugin framework, daemon,
   global mutable state or abstraction layers without a demonstrated need.
   New dependencies need a stated reason and must pass `cargo deny check`.

## Layout

```
src/main.rs        build metadata, process arguments, exit status (no logic)
src/lib.rs         crate root
src/cli/           clap commands, dispatch, exit statuses
tests/             end-to-end tests of the binary
build.rs           embeds git commit, commit date and rustc version
```

## Commands

The toolchain is pinned in `rust-toolchain.toml`.

| Task | Command |
|---|---|
| Build | `cargo build --locked --release` |
| Format | `cargo fmt` (verify: `cargo fmt --all --check`) |
| Lint | `cargo clippy --locked --all-targets --all-features -- -D warnings` |
| Tests | `cargo test --locked --all-targets` |
| Dependency policy | `cargo deny check` |

## Verification before a change is done

* fmt, clippy `-D warnings`, all tests and the release build pass locally
  (CI runs them on Linux and macOS).
* New behaviour has tests; tests never read the developer's real data or
  depend on installed tools (use `tempfile`-style fixtures when files are
  needed).
* Dependency changes keep `cargo deny check` green; toolchain bumps are a
  dedicated change that also fixes new lints.
* Never put private paths, credentials or personal data in code, tests, docs
  or commit messages.

## Style

Idiomatic Rust 2024, `rustfmt`, no global mutable state, explicit
cancellation and dependencies. Keep comments for the *why*.
