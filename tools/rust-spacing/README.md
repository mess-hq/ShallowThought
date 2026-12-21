# rust-spacing

A development tool for the blank-line rules in
[logical paragraphs](../../docs/rust-style.md#logical-paragraphs--review).
Run it through [`scripts/style-spacing.sh`](../../scripts/style-spacing.sh);
the [style guide](../../docs/rust-style.md#check-a-change) explains when.

It is a separate Cargo workspace with its own lockfile and `target/`, so the
product's dependency graph and build stay unchanged. It parses with `syn`
and reads positions from `proc-macro2` spans as byte offsets. It never
derives offsets from visual columns.

## Layers

| Module | Role | Depends on |
|---|---|---|
| `check` in `lib.rs` | One source text in, findings and skips out | parser only |
| `patch` | Inserts line breaks for reported gaps, verifies the result and writes a unified diff | `check` |
| `scope` | Parses a unified diff and keeps findings at changed boundaries | `check` types |
| `git` | The only Git adapter: tracked files, merge base and working-tree diff | `git` executable |
| `cli` | Arguments, output and exit status | all of the above |

`check`, `patch` and `scope` know nothing about Git, repository paths or the
`tho` runtime. Another repository can reuse them unchanged with its own file
list and diff. `tests/guide.rs` is the only test tied to this repository.

## Rules

- **S001** blank line between sibling functions, methods with bodies,
  structs, enums, traits and implementations.
- **S002** blank line around a standalone `if`, `match`, `for`, `while` or
  `loop` statement and either neighbour, including a following tail.
- **A001** advisory: a local type separated from an implementation group by
  unrelated items. It is never fixed.

A gap whose comments could belong to either side, a same-line layout and a
`#[rustfmt::skip]` region are reported as skips, not findings. Macro bodies
and literals are single tokens and are never inspected.

A region is any node rustfmt keeps as written under the attribute: an item,
an associated item, a statement, any expression including a call or method
call, a match arm, a variant, a field or a struct literal field. Nothing
inside is checked or fixed. As in rustfmt, the attribute on an assignment
or binary operation covers only its left operand, and foreign items stay
checked.

## Checks

```sh
M=tools/rust-spacing/Cargo.toml
cargo fmt --all --check --manifest-path $M
cargo clippy --locked --all-targets --all-features --manifest-path $M -- -D warnings
cargo test --locked --all-targets --manifest-path $M -- --include-ignored
cargo deny --manifest-path $M check
```

The ignored tests build disposable Git repositories and need `git`. They
drop every inherited `GIT_*` variable, so a hook's index or repository is
never touched.
