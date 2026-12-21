//! S002: a blank line around a complete standalone `if`, `match`, `for`,
//! `while` or `loop`.

mod common;

use common::{clean, code, diff, findings, lines};

fn at(found: &[(usize, String)]) -> Vec<usize> {
    found.iter().map(|(line, _)| *line).collect()
}

#[test]
fn every_kind_of_standalone_control_needs_gaps_on_both_sides() {
    let text = code(
        r#"
fn run(items: &[u8]) -> u8 {
    let mut total = 0;
    for item in items {
        total += item;
    }
    while total > 10 {
        total -= 10;
    }
    loop {
        break;
    }
    match total {
        0 => {}
        _ => {}
    };
    if let Some(first) = items.first() {
        total += first;
    } else if items.is_empty() {
        total = 1;
    } else {
        total = 2;
    }
    total
}
"#,
    );

    assert_eq!(
        findings(text),
        code(
            r#"
3: S002 blank line needed above: separate the standalone `for` on line 3 from the statement ending on line 2
6: S002 blank line needed above: separate the standalone `while` on line 6 from the standalone `for` ending on line 5
9: S002 blank line needed above: separate the standalone `loop` on line 9 from the standalone `while` ending on line 8
12: S002 blank line needed above: separate the standalone `match` on line 12 from the standalone `loop` ending on line 11
16: S002 blank line needed above: separate the standalone `if` on line 16 from the standalone `match` ending on line 15
23: S002 blank line needed above: separate the tail expression on line 23 from the standalone `if` ending on line 22
"#
        )
    );
}

#[test]
fn two_adjacent_guards_share_one_gap() {
    let text = code(
        r#"
fn check(a: bool, b: bool) -> Result<(), ()> {
    let ready = a && b;
    if !a {
        return Err(());
    }
    if !b {
        return Err(());
    }
    Ok(())
}
"#,
    );

    assert_eq!(at(&lines(text)), [3, 6, 9]);

    clean(code(
        r#"
fn check(a: bool, b: bool) -> Result<(), ()> {
    let ready = a && b;

    if !a {
        return Err(());
    }

    if !b {
        return Err(());
    }

    Ok(())
}
"#,
    ));
}

#[test]
fn control_flow_used_as_a_value_is_an_expression() {
    clean(code(
        r#"
fn values(x: Option<u8>) -> u8 {
    let a = match x {
        Some(v) => v,
        None => 0,
    };
    let b = if a > 1 { 1 } else { 2 }.max(3);
    let c = foo(if a > 1 { a } else { b });
    let d = || if a > 1 { a } else { b };
    total = match x {
        _ => 4,
    };
    let e = match x {
        Some(v) => if v > 1 { v } else { 0 },
        None => 0,
    }?;
    match x {
        _ => {}
    }
    .then(|| ());
    return if a > b { a } else { b };
}

fn tail(x: bool) {
    let y = 1;
    if x {
        drop(y);
    }
}

fn tail_loop(items: &[u8]) {
    let n = items.len();
    for item in items {
        drop((item, n));
    }
}
"#,
    ));
}

#[test]
fn blocks_nested_in_expressions_are_checked() {
    let text = code(
        r#"
fn nested(x: Option<u8>) -> u8 {
    let value = match x {
        Some(v) => {
            let doubled = v * 2;
            if doubled > 10 {
                return 10;
            }
            doubled
        }
        None => 0,
    };
    let run = || {
        let n = value;
        while n > 0 {}
        n
    };
    let fallback = if value > 1 {
        let inner = value;
        for _ in 0..inner {}
        inner
    } else {
        0
    };
    run() + fallback
}
"#,
    );

    assert_eq!(at(&lines(text)), [5, 8, 14, 15, 19, 20]);
}

#[test]
fn block_edges_are_never_padded() {
    clean(code(
        r#"
fn edges(x: bool) {
    if x {
        return;
    }
}

fn single(x: bool) -> u8 {
    match x {
        true => 1,
        false => 0,
    }
}

fn first(x: bool) {
    if x {
        drop(x);
    }

    drop(x);
}
"#,
    ));
}

#[test]
fn excess_blank_lines_are_left_to_rustfmt() {
    clean(code(
        r#"
fn spaced(x: bool) {
    let y = x;


    if y {
        drop(y);
    }



    drop(x);
}
"#,
    ));
}

#[test]
fn a_patch_separates_a_guard_and_its_tail() {
    let text = code(
        r#"
fn render(rows: &[String]) -> String {
    if rows.is_empty() {
        return "No runs".into();
    }
    rows.join("\n")
}
"#,
    );

    assert_eq!(
        diff(text),
        code(
            r#"
diff --git a/case.rs b/case.rs
--- a/case.rs
+++ b/case.rs
@@ -4,2 +4,3 @@
     }
+
     rows.join("\n")
"#
        )
    );
}
