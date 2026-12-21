//! Which findings a change owns, decided from unified diffs as Git prints
//! them with `--unified=0 --find-renames`.

mod common;

use common::code;
use rust_spacing::{Rule, check, scope};

/// An inherited S002 gap above line 3 and an inherited S001 gap above line 9.
const BASE: &str = r#"fn old(x: bool) {
    let y = x;
    if y {
        drop(y);
    }

    drop(x);
}
fn next() {}
"#;

/// The findings in `text` that `diff` reaches for `case.rs`.
fn gate(text: &str, diff: &str) -> Vec<(usize, Rule)> {
    let changes = scope::parse(diff).unwrap();

    let Some(change) = changes.get("case.rs") else {
        return Vec::new();
    };

    let report = scope::select(check(text).unwrap(), change);
    report.findings.iter().map(|f| (f.line, f.rule)).collect()
}

fn header() -> &'static str {
    "diff --git a/case.rs b/case.rs\nindex 1111111..2222222 100644\n--- a/case.rs\n+++ b/case.rs\n"
}

#[test]
fn the_base_has_inherited_findings() {
    let report = check(BASE).unwrap();
    assert_eq!(report.gaps(), [3, 9]);
}

#[test]
fn inherited_gaps_pass_when_a_change_stays_away_from_their_edges() {
    let body = BASE.replace("drop(y);", "drop((y, 1));");
    let diff = format!(
        "{}@@ -4 +4 @@\n-        drop(y);\n+        drop((y, 1));\n",
        header()
    );
    assert_eq!(gate(&body, &diff), []);

    let later = BASE.replace("    drop(x);", "    drop((x, 2));");
    let diff = format!(
        "{}@@ -7 +7 @@\n-    drop(x);\n+    drop((x, 2));\n",
        header()
    );
    assert_eq!(gate(&later, &diff), []);
}

#[test]
fn editing_an_edge_line_makes_its_gap_required() {
    let text = BASE.replace("let y = x;", "let y = !x;");
    let diff = format!(
        "{}@@ -2 +2 @@\n-    let y = x;\n+    let y = !x;\n",
        header()
    );
    assert_eq!(gate(&text, &diff), [(3, Rule::S002)]);
}

#[test]
fn a_deleted_separator_fails_although_nothing_is_added() {
    let text = BASE.replacen("    }\n\n", "    }\n", 1);
    let diff = format!("{}@@ -6 +5,0 @@\n-\n", header());
    assert_eq!(gate(&text, &diff), [(6, Rule::S002)]);
}

#[test]
fn a_new_file_is_checked_in_full() {
    let added: String = BASE.lines().map(|line| format!("+{line}\n")).collect();

    let diff = format!(
        "diff --git a/case.rs b/case.rs\nnew file mode 100644\n--- /dev/null\n+++ b/case.rs\n@@ -0,0 +1,9 @@\n{added}"
    );

    assert_eq!(gate(BASE, &diff), [(3, Rule::S002), (9, Rule::S001)]);
}

#[test]
fn renames_keep_unchanged_gaps() {
    let pure = "diff --git a/old.rs b/case.rs\nsimilarity index 100%\nrename from old.rs\nrename to case.rs\n";
    assert_eq!(gate(BASE, pure), []);

    let text = BASE.replace("    drop(x);", "    drop((x, 2));");

    let edited = "diff --git a/old.rs b/case.rs\nsimilarity index 88%\nrename from old.rs\nrename to case.rs\n\
                  --- a/old.rs\n+++ b/case.rs\n@@ -7 +7 @@\n-    drop(x);\n+    drop((x, 2));\n";

    assert_eq!(gate(&text, edited), []);
}

#[test]
fn a_corrected_change_passes_with_unrelated_findings_left() {
    let addition = code(
        r#"

fn added(x: bool) {
    let y = x;

    if y {}

    drop(y);
}
"#,
    );

    let corrected = format!("{BASE}{addition}");
    let lines: String = addition.lines().map(|line| format!("+{line}\n")).collect();
    let diff = format!("{}@@ -9,0 +10,8 @@\n{lines}", header());

    assert_eq!(gate(&corrected, &diff), []);
    assert_eq!(check(&corrected).unwrap().gaps(), [3, 9]);

    let compact =
        format!("{BASE}fn added(x: bool) {{\n    let y = x;\n    if y {{}}\n    drop(y);\n}}\n");
    let diff = format!(
        "{}@@ -9,0 +10,5 @@\n+fn added(x: bool) {{\n+    let y = x;\n+    if y {{}}\n+    drop(y);\n+}}\n",
        header()
    );

    assert_eq!(
        gate(&compact, &diff),
        [(10, Rule::S001), (12, Rule::S002), (13, Rule::S002)]
    );
}

#[test]
fn an_advisory_finding_alone_cannot_block() {
    let base = "struct Report;\n\nimpl Report {}\n";
    let text = "struct Report;\n\nfn render() {}\n\nimpl Report {}\n";
    let diff = format!("{}@@ -2,0 +3,2 @@\n+fn render() {{}}\n+\n", header());

    let changes = scope::parse(&diff).unwrap();
    let report = scope::select(check(text).unwrap(), &changes["case.rs"]);

    assert!(check(base).unwrap().findings.is_empty());
    assert_eq!(report.findings.len(), 1);
    assert_eq!(report.findings[0].rule, Rule::A001);
    assert!(report.gaps().is_empty());
}

#[test]
fn the_parser_reads_each_hunk_by_its_declared_length() {
    let diff = concat!(
        "diff --git a/one.rs b/one.rs\n",
        "--- a/one.rs\n",
        "+++ b/one.rs\n",
        "@@ -1 +1,2 @@\n",
        "-old\n",
        "++++ b/two.rs\n",
        "+@@ -9 +9 @@\n",
        "\\ No newline at end of file\n",
        "diff --git a/gone.rs b/gone.rs\n",
        "deleted file mode 100644\n",
        "--- a/gone.rs\n",
        "+++ /dev/null\n",
        "@@ -1 +0,0 @@\n",
        "-x\n",
        "diff --git \"a/sp\\303\\244ce.rs\" \"b/sp\\303\\244ce.rs\"\n",
        "--- \"a/sp\\303\\244ce.rs\"\n",
        "+++ \"b/sp\\303\\244ce.rs\"\n",
        "@@ -4,0 +5 @@\n",
        "+y\n",
    );

    let changes = scope::parse(diff).unwrap();
    let paths: Vec<&str> = changes.keys().map(String::as_str).collect();

    assert_eq!(paths, ["one.rs", "späce.rs"]);
    assert!(changes["one.rs"].touches(1, 2) && !changes["one.rs"].touches(3, 9));
    assert!(changes["späce.rs"].adds_all(5, 5));

    for bad in [
        "@@ -1 +1 @@\n-a\n+b\n",
        "+++ b/a.rs\n@@ -1 +1 @@\n-a\n",
        "+++ b/a.rs\n@@ -1 +1 @@\n*a\n+b\n",
        "+++ a.rs\n",
    ] {
        assert!(scope::parse(bad).is_err(), "{bad:?}");
    }
}

#[test]
fn a_binary_section_fails_instead_of_dropping_its_file() {
    for binary in [
        "Binary files /dev/null and b/case.rs differ\n",
        "GIT binary patch\nliteral 0\nHcmV?d00001\n\n",
    ] {
        let diff =
            format!("diff --git a/case.rs b/case.rs\nindex 1111111..2222222 100644\n{binary}");
        let error = scope::parse(&diff).unwrap_err();
        assert!(
            error.to_string().starts_with("line 3 of the diff: "),
            "{error}"
        );
        assert!(error.to_string().contains("binary"), "{error}");
    }

    // A NUL inside a textual hunk is ordinary content.
    let diff = format!("{}@@ -1,0 +2 @@\n+const NUL: &str = \"\0\";\n", header());
    assert!(scope::parse(&diff).unwrap()["case.rs"].adds_all(2, 2));
}
