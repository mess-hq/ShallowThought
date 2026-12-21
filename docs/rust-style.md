# Reading and organising Rust

Start where a caller would look for the operation. For example, decode a
new Codex event in [events.rs](../src/experiment/worker/codex/events.rs).
Keep the decision to accept a candidate in [worker.rs](../src/experiment/worker.rs).

## Check a change

Run `./scripts/style-audit.sh` from the repository root. Linux CI runs the
[same script](../scripts/style-audit.sh). It lists tracked Rust files over
400 physical lines, including tests, then checks all targets and features.
Inspect findings in the code you touched.

- **Required check.** Run the [submission checks](../AGENTS.md#verification-before-submission).
  [Rustfmt](../rustfmt.toml) uses Rust 2024, four spaces and a 100-column
  target. Strict Clippy denies warnings, including more than seven arguments
  and items after a test module where detected. Our [lint policy](../Cargo.toml)
  requires a `reason` for `#[allow]` and `#[expect]`. A failed command,
  including a broken audit, blocks CI.
- **Required spacing check.** After `git fetch origin main`, run
  `./scripts/style-spacing.sh check --base origin/main`. It compares the
  merge base with your working tree, including staged and unstaged edits to
  tracked files, so run `git add -N` on a new file first. The
  [script](../scripts/style-spacing.sh) installs the pinned
  [rust-spacing CLI](https://crates.io/crates/rust-spacing) from crates.io
  with its locked dependencies on first use. It reuses the binary under
  `target/rust-spacing/` and leaves global tools alone. A missing blank
  line from [logical paragraphs](#logical-paragraphs--review) blocks only at
  a boundary you touched: the gap between two siblings plus their edge lines,
  attached comments and attributes. A deleted blank line counts. A new file
  is checked in full, and a pure rename keeps its inherited gaps. Status 1
  means blocking gaps and status 2 means the check could not run. Review the
  opt-in patch, which only inserts line breaks, then apply it:

  ```sh
  ./scripts/style-spacing.sh fix --base origin/main > spacing.patch
  git apply --check spacing.patch && git apply spacing.patch
  ```

  Pull request CI compares the merge revision GitHub tests with the base tip
  it merged onto. It needs both parents of that revision, so a single-commit
  shallow clone fails visibly.
- **Advisory diagnostic.** The [audit settings](../scripts/style/clippy.toml)
  apply only to the script. Its warnings prompt inspection and leave CI
  green. Look for a late type or constant, a second inherent implementation
  in the same file, or a local item declared after statements.
  `./scripts/style-spacing.sh check --all` lists every spacing finding in
  tracked Rust files, including tests, without blocking. Add `--show-skips`
  to list comment placements and same-line layouts it leaves to you.
- **Review.** A clean run cannot tell whether a file is cohesive, a caller
  can find the API or a blank line separates two ideas.

Prefer 150–300 lines for a production file and 20–40 for a function where
natural. There is no minimum. The audit flags files over 400 physical lines,
functions over 80 Clippy lines, nesting above 3, more than 6 arguments and
cognitive complexity above 25. Clippy can count the function body as a
nesting level and skip comments and blank lines in length checks. Keep
useful space and coherent operations intact.

## Where things go · review

1. Give a file one responsibility you can name. Keep small supporting types
   close. Split a concern into a named child module when it gains its own
   state, invariants or reasons to change. Keep the module root easy to scan.
   Avoid catch-all utilities and automatic one-type-per-file splits.
2. Prefer module docs, submodules, imports and re-exports, constants, related
   types with their implementations, entry points, private helpers, then
   tests. Within a group, follow the author's call flow. Preserve macro
   scope, conditional compilation and any order that affects behaviour.
3. Keep each type beside its inherent and trait implementations. Lead with
   constructors, public operations and accessors, then internal operations
   and helpers. Keep related methods together and follow trait order.
   Separate implementations can clarify distinct bounds, concrete
   specialisations or platform conditions.
4. Keep short unit tests close. When fixtures obscure the production path,
   end the module with `#[cfg(test)] mod tests;` and put the suite in the
   corresponding `tests.rs` child so it retains private access. Leave
   integration tests in `tests/` exercising the public contract.

## Logical paragraphs · review

Use one blank line between functions, methods, types and implementation
blocks. Separate a complete standalone `if`, `match` or loop from neighbouring
statements. Group setup, validation, processing and output into paragraphs.
Keep comments and attributes attached. Keep a chain, related bindings or
match arms together. Avoid empty lines just inside braces.

The [spacing rules](https://github.com/ziflex/rust-spacing#rules) cover
three kinds of boundary. S001 asks for a blank line between sibling functions,
methods with bodies, types, traits and implementation blocks. S002 asks for
one around a complete standalone `if`,
`match` or loop and the statement or tail expression beside it. S003
separates a local `let` from its neighbours when its initializer is a
multiline `if`, `match`, `loop`, `async` block or closure with a block body.
Single-line bindings, arguments, return values, match arms, imports,
constants, fields, variants and trait signatures can stay compact.
The advisory A001 names a type separated from its
implementations by unrelated items and never moves code.

### Before

`render` separates the type from its methods. The empty case runs into the
normal path. Stable rustfmt accepts this layout.

```rust
struct Report(Vec<String>);
fn render(report: &Report) -> String {
    let rows = report.rows();
    if rows.is_empty() {
        return "No runs".into();
    }
    rows.join("\n")
}
impl Report {
    fn rows(&self) -> &[String] {
        &self.0
    }
}
```

### After

The type and its methods form one group. The blank lines make the early
return easy to spot.

```rust
struct Report(Vec<String>);

impl Report {
    fn rows(&self) -> &[String] {
        &self.0
    }
}

fn render(report: &Report) -> String {
    let rows = report.rows();

    if rows.is_empty() {
        return "No runs".into();
    }

    rows.join("\n")
}
```

Before submitting, read the diff as a caller. Where would you look for the
new behaviour? Is the entry point obvious? Does each extraction have a
meaningful name? Explain any deliberate exceptions in the PR.
