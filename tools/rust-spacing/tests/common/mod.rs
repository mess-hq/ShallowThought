//! Helpers shared by the integration tests.
//!
//! Fixtures are string literals, so checking these files themselves sees
//! only opaque tokens.

#![allow(dead_code, reason = "each test binary uses a subset")]

use rust_spacing::{Report, check, patch};

/// Drops the line break after an opening `r#"`.
pub fn code(text: &str) -> &str {
    text.strip_prefix('\n').unwrap_or(text)
}

/// Every finding as `line: RULE message`.
pub fn findings(text: &str) -> String {
    render(&check(text).unwrap())
}

pub fn render(report: &Report) -> String {
    report
        .findings
        .iter()
        .map(|f| format!("{}: {} {}\n", f.line, f.rule, f.message))
        .collect()
}

/// Every finding as `line RULE`, for cases where the message is covered
/// elsewhere.
pub fn lines(text: &str) -> Vec<(usize, String)> {
    let report = check(text).unwrap();

    report
        .findings
        .iter()
        .map(|f| (f.line, f.rule.to_string()))
        .collect()
}

/// Every skip as `line RULE reason`.
pub fn skips(text: &str) -> Vec<String> {
    let report = check(text).unwrap();

    report
        .skips
        .iter()
        .map(|s| {
            let rule = s.rule.map_or("-".into(), |rule| rule.to_string());
            format!("{} {rule} {}", s.line, s.reason)
        })
        .collect()
}

/// The patch for every gap in `text`, as for a file named `case.rs`.
pub fn diff(text: &str) -> String {
    let gaps = check(text).unwrap().gaps();
    patch::unified_diff("case.rs", text, &gaps).unwrap()
}

/// `text` with every gap fixed. A second fix must find nothing.
pub fn fixed(text: &str) -> String {
    let gaps = check(text).unwrap().gaps();
    let fixed = patch::fix(text, &gaps).unwrap();
    assert_eq!(check(&fixed).unwrap().gaps(), Vec::<usize>::new());
    fixed
}

/// Asserts that `text` has no finding and no skip.
pub fn clean(text: &str) {
    let report = check(text).unwrap();
    assert_eq!(render(&report), "", "{text}");
    assert!(report.skips.is_empty(), "{:?}", report.skips);
}

/// `text` without its `#[rustfmt::skip]` lines, to compare with the same
/// code checked normally.
pub fn unskipped(text: &str) -> String {
    text.lines()
        .filter(|line| line.trim() != "#[rustfmt::skip]")
        .map(|line| format!("{line}\n"))
        .collect()
}
