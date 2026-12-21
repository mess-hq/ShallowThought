//! Syntax-aware blank-line checks for the spacing rules in
//! `docs/rust-style.md`.
//!
//! [`check`] parses one file and reports missing blank lines between
//! definitions (S001) and around standalone control flow (S002), plus types
//! separated from their implementations (A001, advisory). [`patch`] turns
//! the gaps into a reviewable unified diff that only inserts line breaks.
//! [`scope`] limits a report to the boundaries a unified diff touches.
//!
//! The checks never read files, run Git or know repository paths. Those live
//! in [`git`] and [`cli`], which a different host can replace.

pub mod cli;
pub mod git;
mod node;
pub mod patch;
mod proximity;
pub mod scope;
mod source;
mod spacing;
mod trivia;

use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Rule {
    /// A blank line between consecutive definitions.
    S001,
    /// A blank line around a standalone `if`, `match`, `for`, `while` or `loop`.
    S002,
    /// A type separated from its implementation group. Advisory, never fixed.
    A001,
}

impl Rule {
    pub const ALL: [Rule; 3] = [Rule::S001, Rule::S002, Rule::A001];

    /// Whether a finding is a missing gap that a patch can insert and a
    /// changed-code check can require.
    pub fn is_gap(self) -> bool {
        !matches!(self, Rule::A001)
    }
}

impl fmt::Display for Rule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self, f)
    }
}

/// Why a candidate was left to review instead of reported.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SkipReason {
    /// Both nodes, or a comment and the later node, share a line.
    SameLine,
    /// A block comment or differently indented comment sits in the gap.
    AmbiguousComment,
    /// `#[rustfmt::skip]` keeps the region as written.
    FormatSkip,
    /// `cfg` alternatives or a conditional implementation group.
    Conditional,
    /// A macro between the type and its implementation mentions the type.
    MacroMention,
    /// An implementation names the type through a qualified path.
    AmbiguousPath,
}

impl fmt::Display for SkipReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            SkipReason::SameLine => "same-line layout",
            SkipReason::AmbiguousComment => "ambiguous comment attachment",
            SkipReason::FormatSkip => "rustfmt::skip region",
            SkipReason::Conditional => "conditional alternative",
            SkipReason::MacroMention => "macro mentions the type",
            SkipReason::AmbiguousPath => "qualified implementation path",
        })
    }
}

/// The lines that decide whether a change touches a finding or skip.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Extent {
    /// From the earlier node's last line to the later node's head line,
    /// including the gap and the later node's comments and attributes.
    Boundary { first: usize, last: usize },
    /// The type and the separated implementation group, and the items
    /// between them.
    Proximity {
        anchors: Vec<(usize, usize)>,
        interruptions: Vec<(usize, usize)>,
    },
    /// A region kept as written.
    Region { first: usize, last: usize },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    pub rule: Rule,
    /// For a gap, the line that needs a blank line above it.
    pub line: usize,
    pub message: String,
    pub extent: Extent,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Skip {
    /// `None` for a region that every rule leaves alone.
    pub rule: Option<Rule>,
    pub reason: SkipReason,
    pub line: usize,
    pub extent: Extent,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub findings: Vec<Finding>,
    pub skips: Vec<Skip>,
}

impl Report {
    /// Lines that need a blank line above them, in order.
    pub fn gaps(&self) -> Vec<usize> {
        self.findings
            .iter()
            .filter(|finding| finding.rule.is_gap())
            .map(|finding| finding.line)
            .collect()
    }

    fn sort(&mut self) {
        self.findings
            .sort_by(|a, b| (a.line, a.rule, &a.message).cmp(&(b.line, b.rule, &b.message)));
        self.skips
            .sort_by_key(|skip| (skip.line, skip.rule, skip.reason));
    }
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("line {line}, column {column}: cannot parse Rust: {message}")]
    Parse {
        line: usize,
        column: usize,
        message: String,
    },
    #[error("line {line}: internal check failed: {detail}")]
    Invariant { line: usize, detail: String },
}

/// Checks one Rust source file.
pub fn check(text: &str) -> Result<Report, Error> {
    let report = inspect(text);
    // The parser keeps every source in a thread-local map. The report holds
    // plain numbers, so release the spans before the next file.
    proc_macro2::extra::invalidate_current_thread_spans();
    report
}

fn inspect(text: &str) -> Result<Report, Error> {
    let file = parse(text)?;
    let source = source::Source::new(text);
    let mut report = spacing::walk(&source, &file)?;
    report.sort();
    Ok(report)
}

/// Parses `text`, keeping byte offsets equal to the original's.
pub(crate) fn parse(text: &str) -> Result<syn::File, Error> {
    syn::parse_file(&source::parse_copy(text)).map_err(|error| {
        let at = error.span().start();

        Error::Parse {
            line: at.line,
            column: at.column + 1,
            message: error.to_string(),
        }
    })
}
