//! Comments, attributes, opaque regions and byte-level layout.

mod common;

use common::{clean, code, diff, findings, fixed, lines, skips, unskipped};
use rust_spacing::check;

/// Nested control flow in containers that rustfmt keeps as written under
/// `#[rustfmt::skip]`. The attribute on an assignment belongs to its left
/// operand, so rustfmt and the checker still format and check the right.
const SKIPPED_EXPRESSIONS: &str = r#"
fn skipped(items: &[u8], mut total: u8) -> u8 {
    #[rustfmt::skip]
    run(|| {
        let a = 1;
        for _ in 0..a {
            let b = a;
            if b > 0 {}
            drop(b);
        }
        a
    });
    #[rustfmt::skip]
    items.iter().for_each(|item| {
        let c = *item;
        match c { _ => {} }
        drop(c);
    });
    let point = Point {
        #[rustfmt::skip]
        x: {
            let d = 1;
            while d > 2 {}
            d
        },
        y: 0,
    };
    #[rustfmt::skip]
    (point.x, {
        let e = 2;
        loop { break; }
        e
    });
    if items.is_empty() {}
    #[rustfmt::skip]
    total = {
        let f = 3;
        if f > 0 {}
        f
    };
    #[rustfmt::skip]
    assert!(total > 0);
    total
}
"#;

/// S002 findings on `at`, as `lines` lists them.
fn s002(at: &[usize]) -> Vec<(usize, String)> {
    at.iter().map(|&line| (line, "S002".into())).collect()
}

#[test]
fn attributes_documentation_and_leading_comments_move_with_the_next_node() {
    let text = code(
        r#"
fn generate(launch: Option<u8>) -> u8 {
    let guard = 1;
    // A control can arrive between admission and start.
    match guard {
        _ => {}
    }
    let mut capture = 2;
    #[cfg(test)]
    if launch.is_none() {
        capture = 3;
    }
    capture
}
/// Documented.
#[inline]
fn documented() {}
"#,
    );

    assert_eq!(
        findings(text),
        code(
            r#"
3: S002 blank line needed above: separate the standalone `match` on line 4 from the statement ending on line 2
7: S002 blank line needed above: separate the statement on line 7 from the standalone `match` ending on line 6
8: S002 blank line needed above: separate the standalone `if` on line 9 from the statement ending on line 7
12: S002 blank line needed above: separate the tail expression on line 12 from the standalone `if` ending on line 11
14: S001 blank line needed above: separate `fn documented` from `fn generate` ending on line 13
"#
        )
    );

    assert_eq!(
        diff(text),
        code(
            r#"
diff --git a/case.rs b/case.rs
--- a/case.rs
+++ b/case.rs
@@ -2,2 +2,3 @@
     let guard = 1;
+
     // A control can arrive between admission and start.
@@ -6,3 +7,5 @@
     }
+
     let mut capture = 2;
+
     #[cfg(test)]
@@ -11,4 +14,6 @@
     }
+
     capture
 }
+
 /// Documented.
"#
        )
    );
}

#[test]
fn trailing_comments_stay_with_the_previous_node() {
    let text = code(
        r#"
fn f(x: bool) {
    let y = x; // the input
    if y {
        drop(y);
    } // done
    drop(x);
}
"#,
    );

    assert_eq!(lines(text), [(3, "S002".into()), (6, "S002".into())]);
    assert_eq!(
        fixed(text),
        text.replace("input\n", "input\n\n")
            .replace("done\n", "done\n\n")
    );
}

#[test]
fn unclear_comment_attachment_and_same_line_layouts_are_skipped() {
    let text = code(
        r#"
fn f(x: bool) {
    let y = x;
        // indented differently
    if y {}

    let z = y;
    /* block */
    if z {}

    let w = z; if w {}

    drop(w);
    /* note */ if w {}

    drop(x);
}

fn a() {} fn b() {}
"#,
    );

    assert_eq!(findings(text), "");

    assert_eq!(
        skips(text),
        [
            "4 S002 ambiguous comment attachment",
            "8 S002 ambiguous comment attachment",
            "10 S002 same-line layout",
            "13 S002 same-line layout",
            "18 S001 same-line layout",
        ]
    );
}

#[test]
fn rustfmt_skip_regions_are_left_as_written() {
    let text = code(
        r#"
#[rustfmt::skip]
fn table() {
    let a = 1;
    if a > 0 {}
    let b = 2;
}

fn normal() {
    #[rustfmt::skip]
    let grid = {
        let x = 1;
        loop {}
        x
    };

    drop(grid);
}
"#,
    );

    assert_eq!(findings(text), "");
    assert_eq!(
        skips(text),
        ["2 - rustfmt::skip region", "10 - rustfmt::skip region"]
    );
    assert_eq!(
        skips("#![rustfmt::skip]\nfn a() {}\nfn b() {}\n"),
        ["1 - rustfmt::skip region"]
    );
}

#[test]
fn rustfmt_skip_covers_calls_method_calls_and_other_expression_containers() {
    let text = code(SKIPPED_EXPRESSIONS);

    assert_eq!(
        findings(text),
        code(
            r#"
33: S002 blank line needed above: separate the standalone `if` on line 33 from the statement ending on line 32
34: S002 blank line needed above: separate the statement on line 35 from the standalone `if` ending on line 33
37: S002 blank line needed above: separate the standalone `if` on line 37 from the statement ending on line 36
38: S002 blank line needed above: separate the tail expression on line 38 from the standalone `if` ending on line 37
"#
        )
    );

    let regions = [3, 13, 20, 28, 35, 41].map(|line| format!("{line} - rustfmt::skip region"));
    assert_eq!(skips(text), regions);
    assert_eq!(check(text).unwrap().gaps(), [33, 34, 37, 38]);
    fixed(text);
}

#[test]
fn the_same_expressions_without_rustfmt_skip_are_checked() {
    let plain = unskipped(code(SKIPPED_EXPRESSIONS));

    assert_eq!(
        lines(&plain),
        s002(&[4, 6, 7, 9, 13, 14, 19, 20, 26, 27, 29, 30, 32, 33])
    );
    assert!(skips(&plain).is_empty());
    fixed(&plain);
}

#[test]
fn literal_contents_are_opaque() {
    clean(code(
        r###"
fn fixture() -> (&'static str, &'static str) {
    let raw = r##"
fn a() {}
fn b() {
    let x = 1;
    if x > 0 {}
    x
}
"##;

    (raw, "fn c() {}\nfn d() {}\n    if x {}\n    y")
}
"###,
    ));
}

#[test]
fn unicode_before_a_boundary_keeps_byte_offsets() {
    let text = code(
        r#"
fn unicode() {
    let s = "ünï 😀 ç"; // ✓ 日本
    if s.is_empty() {}
    drop("ß");
}
"#,
    );

    assert_eq!(lines(text), [(3, "S002".into()), (4, "S002".into())]);

    assert_eq!(
        fixed(text),
        "fn unicode() {\n    let s = \"ünï 😀 ç\"; // ✓ 日本\n\n    if s.is_empty() {}\n\n    drop(\"ß\");\n}\n"
    );
}

#[test]
fn crlf_lines_keep_their_terminators() {
    let lf = "fn a() {\n    let x = 1;\n    if x > 0 {}\n    x\n}\nfn b() {}\n";
    let text = lf.replace('\n', "\r\n");

    assert_eq!(lines(&text), lines(lf));
    assert_eq!(fixed(&text), fixed(lf).replace('\n', "\r\n"));

    assert_eq!(
        diff(&text),
        "diff --git a/case.rs b/case.rs\n--- a/case.rs\n+++ b/case.rs\n\
         @@ -2,5 +2,8 @@\n     let x = 1;\r\n+\r\n     if x > 0 {}\r\n+\r\n     x\r\n }\r\n+\r\n fn b() {}\r\n"
    );

    // A mixed file inserts the terminator of the line above.
    assert_eq!(
        fixed("fn a() {}\r\nfn b() {}\n"),
        "fn a() {}\r\n\r\nfn b() {}\n"
    );
}

#[test]
fn a_missing_final_newline_stays_missing() {
    let text = "fn a() {}\nfn b() {}";
    assert_eq!(fixed(text), "fn a() {}\n\nfn b() {}");

    assert_eq!(
        diff(text),
        code(
            r#"
diff --git a/case.rs b/case.rs
--- a/case.rs
+++ b/case.rs
@@ -1,2 +1,3 @@
 fn a() {}
+
 fn b() {}
\ No newline at end of file
"#
        )
    );
}

#[test]
fn byte_order_marks_and_shebangs_keep_offsets() {
    let bom = "\u{feff}fn a() {}\nfn b() {}\n";
    assert_eq!(fixed(bom), "\u{feff}fn a() {}\n\nfn b() {}\n");

    let shebang = "#!/usr/bin/env run-cargo-script\nfn a() {}\nfn b() {}\n";
    assert_eq!(lines(shebang), [(3, "S001".into())]);
    assert_eq!(fixed(shebang), shebang.replace("{}\nfn b", "{}\n\nfn b"));
}

#[test]
fn unparsable_input_is_an_error() {
    let error = rust_spacing::check("fn a( {}\n").unwrap_err();
    assert!(error.to_string().starts_with("line 1, column "), "{error}");
}
