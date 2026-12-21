# Rust readability baseline

Measured on Linux at `f220b6a` with Rust 1.100.1, Clippy 0.1.100 and
rustfmt 1.11.0 stable. This snapshot helps prioritise cleanup under the
[style guide](../STYLE.md). It grants no exemptions for new work.

## What the checks cover

The existing format and strict Clippy commands passed before and after
enabling four denies in [Cargo.toml](../Cargo.toml). Each had zero findings
across all targets and features. In a separate Rust 2024 crate with the same
lint settings, the pinned Clippy rejected each of these probes.

| Denied lint | Failing input | Limit of the check |
| --- | --- | --- |
| `allow_attributes_without_reason` | `#[allow(dead_code)]` on an unused helper | Review the substance of the reason and the scope of any exception. |
| `wildcard_imports` | `use flags::*;` using two constants from a module | Test imports such as `use super::*;` and enum variant globs can pass. |
| `fn_params_excessive_bools` | Four direct `bool` parameters | Three passed. Review ambiguous calls even with fewer flags. |
| `struct_excessive_bools` | Four direct `bool` fields | Three passed. Only the domain tells us which combinations are valid. |

Stable rustfmt sorted adjacent imports in a sample but left adjacent
functions in their original order without a separating blank line. It
warned and ignored `group_imports`, `imports_granularity`, `reorder_impl_items`,
`blank_lines_lower_bound` and `wrap_comments` in a temporary config. Keep
grouping, vertical spacing, reading order and comment quality in review.
A clean format check still leaves 62 lines over 100 characters, including
diagnostics, macros and embedded fixtures.

## Findings for review

All 36 tracked Rust files have module docs. Count every physical line,
including comments, blank lines and embedded fixtures, when reviewing file
size. Inline tests count towards the file a reader opens.

| Files | Count | Lines | Over 500 lines | Largest |
| --- | ---: | ---: | ---: | --- |
| Build and source, including inline tests | 26 | 8,678 | 9 | `src/experiment/store.rs` (729) |
| `src/experiment/tests.rs` and its children | 8 | 5,273 | 6 | `daemon/generated/codex.rs` (1,093) |
| Integration tests | 2 | 2,488 | 2 | `tests/managed.rs` (1,804) |

Clippy counts function lines differently from physical file lines. Count
each diagnostic once per lint, file, line and column. Run the library and
binaries first. Additional diagnostics under `src/` with all targets are
unit test findings, including inline tests. A single function can trigger several rules.

| Diagnostic | Production | Unit tests | Integration tests |
| --- | ---: | ---: | ---: |
| `too_many_lines` above 100 | 9 | 4 | 1 |
| `cognitive_complexity` above 25 | 1 | 4 | 0 |
| `too_many_arguments` above 5 | 8 | 1 | 0 |
| `excessive_nesting` at threshold 4 | 21 | 6 | 0 |
| `missing_errors_doc` | 4 | 0 | 0 |
| rustc `unreachable_pub` | 96 | 0 | 0 |

For example, [Snapshot::read](../src/experiment/service/view.rs#L151)
scores 197 lines and complexity 31. Start there by reviewing which decisions
can be tested independently of journal access. In tests, group the managed
scenarios by lifecycle and keep shared setup local to the narrowest suite.
Review visibility one module at a time. A `pub` inside a private module can
be unreachable from other crates without being unused.

## Reproduce the audit

Run from the repository root with the pinned toolchain. The temporary
configuration tightens argument count from seven to five and activates
nesting diagnostics. These commands are for measurement only. Always run
the [strict submission checks](../AGENTS.md#verification-before-submission)
separately.

```sh
git ls-files -z '*.rs' | xargs -0 wc -l | sort -nr
git grep -l '^//!' -- '*.rs' | wc -l
git grep -E '^.{101}' -- '*.rs' | wc -l

audit=$(mktemp -d)
printf '%s\n' 'too-many-arguments-threshold = 5' \
    'excessive-nesting-threshold = 4' > "$audit/clippy.toml"
for targets in "--lib --bins" "--all-targets"; do
    CLIPPY_CONF_DIR="$audit" cargo clippy --locked --all-features $targets \
        --message-format=short -- -W clippy::too_many_lines \
        -W clippy::cognitive_complexity -W clippy::missing_errors_doc \
        -W unreachable_pub -W clippy::excessive_nesting -W clippy::too_many_arguments
done
```

Keep the normal seven-argument check and all existing safety lints active.
Promote a review lint or tighten a threshold only after a focused cleanup
and a clean all-target run on both CI platforms. With `-D warnings`, even
a warning would break the build. File cohesion, effect ordering and the
value of a proposed abstraction still need human review.
