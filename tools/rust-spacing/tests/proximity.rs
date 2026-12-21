//! A001: a type separated from its implementation group. Advisory only.

mod common;

use common::{clean, code, findings, skips};

#[test]
fn an_adjacent_group_is_clean() {
    clean(code(
        r#"
struct Stream(Vec<u8>);

impl From<Vec<u8>> for Stream {
    fn from(bytes: Vec<u8>) -> Self {
        Stream(bytes)
    }
}

impl Stream {
    fn len(&self) -> usize {
        self.0.len()
    }
}

fn helper() {}
"#,
    ));
}

#[test]
fn unrelated_items_separating_a_generic_type_are_reported_once() {
    let text = code(
        r#"
struct Wrapper<T>(T);

const LIMIT: usize = 3;

fn helper() {}

impl<T> Wrapper<T> {
    fn get(&self) -> &T {
        &self.0
    }
}

impl Clone for Wrapper<u8> {
    fn clone(&self) -> Self {
        Wrapper(self.0)
    }
}
"#,
    );

    assert_eq!(
        findings(text),
        code(
            r#"
7: A001 advisory: `impl Wrapper` is separated from `struct Wrapper` (line 1) by 2 unrelated items, starting with `const LIMIT` (line 3); keep the type beside its implementations during review
"#
        )
    );
}

#[test]
fn a_second_group_names_the_first_and_the_interruption() {
    let text = code(
        r#"
pub struct Store;

impl Store {
    fn open() {}
}

fn load_material() {}

impl Store {
    fn close() {}
}

impl Drop for Store {
    fn drop(&mut self) {}
}
"#,
    );

    assert_eq!(
        findings(text),
        code(
            r#"
9: A001 advisory: `impl Store` is separated from `struct Store` (line 1) and its implementation on line 3 by 1 unrelated item, `fn load_material` (line 7); keep the type beside its implementations during review
"#
        )
    );
}

#[test]
fn an_implementation_before_its_type_is_reported() {
    let text = code(
        r#"
impl Early {}

fn helper() {}

struct Early;
"#,
    );

    assert_eq!(
        findings(text),
        code(
            r#"
1: A001 advisory: `impl Early` is placed before and separated from `struct Early` (line 5) by 1 unrelated item, `fn helper` (line 3); keep the type beside its implementations during review
"#
        )
    );
}

#[test]
fn unclear_matches_are_ignored_or_skipped() {
    let text = code(
        r#"
struct Local;

fn a() {}

impl self::Local {}

impl Trait for &Local {}

impl<Local> Blanket for Local {}

impl From<Local> for String {}

type Alias = Local;

impl Alias {}

#[cfg(unix)]
struct Platform;

#[cfg(not(unix))]
struct Platform;

fn b() {}

impl Platform {}

struct Gated;

fn c() {}

#[cfg(test)]
impl Gated {}

struct Generated;

fn d() {}

derive_more!(Generated);

impl Generated {}

mod inner {
    impl super::Local {}
}
"#,
    );

    assert_eq!(findings(text), "");

    assert_eq!(
        skips(text),
        [
            "5 A001 qualified implementation path",
            "25 A001 conditional alternative",
            "32 A001 conditional alternative",
            "40 A001 macro mentions the type",
        ]
    );
}

#[test]
fn nested_modules_are_separate_scopes() {
    let text = code(
        r#"
struct Outer;

mod inner {
    pub struct Outer;

    impl Outer {}
}

impl Outer {}
"#,
    );

    assert_eq!(
        findings(text),
        code(
            r#"
9: A001 advisory: `impl Outer` is separated from `struct Outer` (line 1) by 1 unrelated item, `mod inner` (line 3); keep the type beside its implementations during review
"#
        )
    );
}
