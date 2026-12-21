//! S001: a blank line between consecutive definitions.

mod common;

use common::{clean, code, diff, findings, fixed, lines, skips, unskipped};

/// Variants and fields keep a skip. rustfmt formats a foreign item despite
/// one, so the checker does too.
const SKIPPED_DEFINITIONS: &str = r#"
#[repr(u8)]
enum Code {
    #[rustfmt::skip]
    A = {
        let n = 1;
        if n > 0 {}
        n
    },
}
struct Table {
    #[rustfmt::skip]
    cells: [u8; {
        let n = 2;
        if n > 0 {}
        n
    }],
}
unsafe extern "C" {
    #[rustfmt::skip]
    static TABLE: [u8; {
        let n = 3;
        if n > 0 {}
        n
    }];
}
"#;

#[test]
fn functions_types_traits_and_implementations_need_a_gap() {
    let text = code(
        r#"
struct Point;
impl Draw for Point {}
enum Shape {}
trait Draw {}
fn draw() {}
"#,
    );

    assert_eq!(
        findings(text),
        code(
            r#"
2: S001 blank line needed above: separate `impl Draw for Point` from `struct Point` ending on line 1
3: S001 blank line needed above: separate `enum Shape` from `impl Draw for Point` ending on line 2
4: S001 blank line needed above: separate `trait Draw` from `enum Shape` ending on line 3
5: S001 blank line needed above: separate `fn draw` from `trait Draw` ending on line 4
"#
        )
    );

    clean(code(
        r#"
struct Point;

impl Draw for Point {}

enum Shape {}

trait Draw {}

fn draw() {}
"#,
    ));
}

#[test]
fn methods_with_bodies_need_a_gap_and_signatures_stay_compact() {
    let text = code(
        r#"
trait Store {
    const LIMIT: usize;
    type Key;
    fn get(&self) -> u8;
    fn put(&mut self);
    fn len(&self) -> usize {
        0
    }
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl Memory {
    const SIZE: usize = 4;
    fn new() -> Self {
        Memory
    }
    fn size(&self) -> usize {
        Self::SIZE
    }
}
"#,
    );

    assert_eq!(
        lines(text),
        [(9, "S001".into()), (19, "S001".into())],
        "{}",
        findings(text)
    );

    assert_eq!(
        diff(text),
        code(
            r#"
diff --git a/case.rs b/case.rs
--- a/case.rs
+++ b/case.rs
@@ -8,2 +8,3 @@
     }
+
     fn is_empty(&self) -> bool {
@@ -18,2 +19,3 @@
     }
+
     fn size(&self) -> usize {
"#
        )
    );
}

#[test]
fn imports_constants_modules_fields_and_variants_stay_compact() {
    clean(code(
        r#"
//! Module docs.
use std::fmt;
use std::io;
mod parse;
mod render;
pub use parse::Parser;
const A: u8 = 1;
const B: u8 = 2;
static C: u8 = 3;
type Id = u64;

struct Pair {
    left: u8,
    right: u8,
}

enum Side {
    Left,
    Right,
}
"#,
    ));
}

#[test]
fn nested_modules_and_local_items_are_checked() {
    let text = code(
        r#"
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn first() {}
    #[test]
    fn second() {
        struct Local;
        impl Local {}
        let _ = Local;
    }
}
"#,
    );

    assert_eq!(
        findings(text),
        code(
            r#"
6: S001 blank line needed above: separate `fn second` from `fn first` ending on line 5
9: S001 blank line needed above: separate `impl Local` from `struct Local` ending on line 8
"#
        )
    );
}

#[test]
fn macro_bodies_are_opaque() {
    clean(code(
        r#"
macro_rules! pair {
    () => {
        fn a() {}
        fn b() {}
    };
}
quote! {
    struct A;
    struct B;
}
fn uses() {
    let v = vec![{ fn x() {} 1 }];
}
"#,
    ));
}

#[test]
fn rustfmt_skip_covers_variants_and_fields_but_not_foreign_items() {
    let text = code(SKIPPED_DEFINITIONS);

    assert_eq!(
        findings(text),
        code(
            r#"
10: S001 blank line needed above: separate `struct Table` from `enum Code` ending on line 9
22: S002 blank line needed above: separate the standalone `if` on line 22 from the statement ending on line 21
23: S002 blank line needed above: separate the tail expression on line 23 from the standalone `if` ending on line 22
"#
        )
    );

    assert_eq!(
        skips(text),
        ["4 - rustfmt::skip region", "12 - rustfmt::skip region"]
    );

    let plain = unskipped(text);
    let found: Vec<String> = lines(&plain)
        .iter()
        .map(|(at, rule)| format!("{at} {rule}"))
        .collect();
    assert_eq!(
        found,
        [
            "5 S002", "6 S002", "9 S001", "12 S002", "13 S002", "19 S002", "20 S002"
        ]
    );
    assert!(skips(&plain).is_empty());
    fixed(&plain);
}
