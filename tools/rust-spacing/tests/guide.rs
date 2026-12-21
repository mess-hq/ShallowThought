//! The style guide's own examples. This suite reads `docs/rust-style.md`
//! from the repository, so a copy of the tool elsewhere would drop it.

mod common;

use common::{code, diff, findings, fixed};

const GUIDE: &str = include_str!("../../../docs/rust-style.md");

/// The first Rust block after `heading`.
fn example(heading: &str) -> &'static str {
    let section = &GUIDE[GUIDE.find(heading).unwrap()..];
    let start = section.find("```rust\n").unwrap() + "```rust\n".len();
    let end = section[start..].find("```").unwrap();
    &section[start..start + end]
}

#[test]
fn before_reports_every_gap_and_the_separated_type() {
    let before = example("### Before");

    assert_eq!(
        findings(before),
        code(
            r#"
2: S001 blank line needed above: separate `fn render` from `struct Report` ending on line 1
4: S002 blank line needed above: separate the standalone `if` on line 4 from the statement ending on line 3
7: S002 blank line needed above: separate the tail expression on line 7 from the standalone `if` ending on line 6
9: S001 blank line needed above: separate `impl Report` from `fn render` ending on line 8
9: A001 advisory: `impl Report` is separated from `struct Report` (line 1) by 1 unrelated item, `fn render` (line 2); keep the type beside its implementations during review
"#
        )
    );

    assert_eq!(
        diff(before),
        code(
            r#"
diff --git a/case.rs b/case.rs
--- a/case.rs
+++ b/case.rs
@@ -1,4 +1,6 @@
 struct Report(Vec<String>);
+
 fn render(report: &Report) -> String {
     let rows = report.rows();
+
     if rows.is_empty() {
@@ -6,4 +8,6 @@
     }
+
     rows.join("\n")
 }
+
 impl Report {
"#
        )
    );
}

#[test]
fn fixing_before_leaves_only_the_advisory_move() {
    let fixed = fixed(example("### Before"));
    let report = findings(&fixed);

    assert!(
        report.starts_with("13: A001 advisory: `impl Report` is separated"),
        "{report}"
    );
    assert_eq!(report.lines().count(), 1);
}

#[test]
fn after_is_clean() {
    common::clean(example("### After"));
}
