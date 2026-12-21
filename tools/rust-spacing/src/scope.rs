//! Limits a report to the boundaries a unified diff changes.
//!
//! The diff format is plain unified diff with Git's `a/` and `b/` prefixes.
//! Nothing here runs Git. A file without hunks, such as a pure rename, has no
//! changed boundaries, and a new file is changed everywhere. A binary
//! section is an error: its changed lines cannot be read, and leaving the
//! file out would hide them.

use std::collections::BTreeMap;

use crate::{Extent, Report};

/// What a diff changed in one file, on the new side.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileChange {
    /// Added or rewritten lines, as sorted inclusive ranges.
    added: Vec<(usize, usize)>,
    /// Lines after which old lines were removed. `0` is the start of the file.
    removed_after: Vec<usize>,
}

impl FileChange {
    /// Whether the change edits the lines `first..=last` or removes a line
    /// between two of them.
    pub fn touches(&self, first: usize, last: usize) -> bool {
        self.added.iter().any(|&(a, b)| a <= last && first <= b)
            || self
                .removed_after
                .iter()
                .any(|&at| first <= at && at < last)
    }

    /// Whether every line in `first..=last` is new.
    pub fn adds_all(&self, first: usize, last: usize) -> bool {
        self.added.iter().any(|&(a, b)| a <= first && last <= b)
    }

    /// Whether the change reaches a finding or skip with this extent.
    ///
    /// A boundary is reached through its gap or adjacent edge lines. An A001
    /// finding is reached through the type, the separated group or an
    /// interrupting item that is entirely new.
    pub fn reaches(&self, extent: &Extent) -> bool {
        match extent {
            Extent::Boundary { first, last } | Extent::Region { first, last } => {
                self.touches(*first, *last)
            }
            Extent::Proximity {
                anchors,
                interruptions,
            } => {
                anchors
                    .iter()
                    .any(|&(first, last)| self.touches(first, last))
                    || interruptions
                        .iter()
                        .any(|&(first, last)| self.adds_all(first, last))
            }
        }
    }

    fn add(&mut self, line: usize) {
        match self.added.last_mut() {
            Some((_, last)) if *last + 1 == line => *last = line,
            _ => self.added.push((line, line)),
        }
    }
}

#[derive(Debug, thiserror::Error)]
#[error("line {line} of the diff: {detail}")]
pub struct DiffError {
    pub line: usize,
    pub detail: String,
}

/// Keeps the findings and skips that `change` reaches.
pub fn select(report: Report, change: &FileChange) -> Report {
    Report {
        findings: report
            .findings
            .into_iter()
            .filter(|finding| change.reaches(&finding.extent))
            .collect(),
        skips: report
            .skips
            .into_iter()
            .filter(|skip| change.reaches(&skip.extent))
            .collect(),
    }
}

/// Reads the new-side changes of every file in a unified diff, keyed by the
/// path after the `b/` prefix. Deleted files are left out.
pub fn parse(diff: &str) -> Result<BTreeMap<String, FileChange>, DiffError> {
    let mut files: BTreeMap<String, FileChange> = BTreeMap::new();
    // `Some(None)` after `+++ /dev/null`: the hunks of a deleted file.
    let mut current: Option<Option<String>> = None;
    let mut deleted = FileChange::default();
    let mut lines = diff.lines().enumerate().map(|(at, line)| (at + 1, line));

    while let Some((at, line)) = lines.next() {
        let error = |detail: &str| DiffError {
            line: at,
            detail: detail.into(),
        };

        if line.starts_with("diff ") {
            current = None;
        } else if let Some(path) = line.strip_prefix("+++ ") {
            let path = target(path).map_err(|detail| error(&detail))?;

            if let Some(path) = &path {
                files.entry(path.clone()).or_default();
            }

            current = Some(path);
        } else if line.starts_with("@@") {
            let (old, start, new) = header(line).ok_or_else(|| error("malformed hunk header"))?;

            let change = match &current {
                Some(Some(path)) => files.get_mut(path),
                Some(None) => Some(&mut deleted),
                None => None,
            }
            .ok_or_else(|| error("hunk before a `+++` line"))?;

            hunk(&mut lines, change, old, start, new)?;
        } else if line.starts_with("Binary files ") || line == "GIT binary patch" {
            return Err(error(&format!(
                "git compared a file as binary, so its changed lines cannot be inspected: {line}"
            )));
        }
    }

    Ok(files)
}

/// Applies one hunk body, consuming exactly the lines its header declares.
fn hunk<'a>(
    lines: &mut impl Iterator<Item = (usize, &'a str)>,
    change: &mut FileChange,
    mut old: usize,
    start: usize,
    mut new: usize,
) -> Result<(), DiffError> {
    // An empty new side names the line after which the removal happened.
    let mut next = if new == 0 { start + 1 } else { start };

    while old > 0 || new > 0 {
        let (at, line) = lines.next().ok_or(DiffError {
            line: 0,
            detail: "diff ends inside a hunk".into(),
        })?;

        let underflow = || DiffError {
            line: at,
            detail: "hunk longer than its header".into(),
        };

        match line.as_bytes().first() {
            Some(b'+') => {
                change.add(next);
                next += 1;
                new = new.checked_sub(1).ok_or_else(underflow)?;
            }
            Some(b'-') => {
                change.removed_after.push(next - 1);
                old = old.checked_sub(1).ok_or_else(underflow)?;
            }
            Some(b'\\') => {}
            Some(b' ') | None => {
                next += 1;
                old = old.checked_sub(1).ok_or_else(underflow)?;
                new = new.checked_sub(1).ok_or_else(underflow)?;
            }
            Some(_) => {
                return Err(DiffError {
                    line: at,
                    detail: "unexpected line inside a hunk".into(),
                });
            }
        }
    }

    Ok(())
}

/// `@@ -a[,b] +c[,d] @@` as (b, c, d).
fn header(line: &str) -> Option<(usize, usize, usize)> {
    let mut parts = line.strip_prefix("@@ -")?.split(' ');
    let old = range(parts.next()?)?;
    let new = range(parts.next()?.strip_prefix('+')?)?;
    (parts.next()? == "@@").then_some((old.1, new.0, new.1))
}

fn range(text: &str) -> Option<(usize, usize)> {
    match text.split_once(',') {
        Some((start, len)) => Some((start.parse().ok()?, len.parse().ok()?)),
        None => Some((text.parse().ok()?, 1)),
    }
}

/// The repository path in a `+++` line, or `None` for a deleted file.
fn target(text: &str) -> Result<Option<String>, String> {
    if text == "/dev/null" {
        return Ok(None);
    }

    let path = if text.starts_with('"') {
        unquote(text).ok_or_else(|| format!("malformed quoted path {text}"))?
    } else {
        text.split('\t').next().unwrap_or(text).to_owned()
    };

    match path.strip_prefix("b/") {
        Some(path) => Ok(Some(path.to_owned())),
        None => Err(format!("expected a `b/` prefix in {text}")),
    }
}

/// Reverses Git's C-style path quoting.
fn unquote(text: &str) -> Option<String> {
    let inner = text.strip_prefix('"')?.strip_suffix('"')?;
    let mut bytes = Vec::with_capacity(inner.len());
    let mut chars = inner.bytes();

    while let Some(byte) = chars.next() {
        if byte != b'\\' {
            bytes.push(byte);
            continue;
        }

        let escaped = match chars.next()? {
            b'a' => 7,
            b'b' => 8,
            b't' => b'\t',
            b'n' => b'\n',
            b'v' => 11,
            b'f' => 12,
            b'r' => b'\r',
            digit @ b'0'..=b'3' => {
                let digits = [digit, chars.next()?, chars.next()?];
                let octal = std::str::from_utf8(&digits).ok()?;
                u8::from_str_radix(octal, 8).ok()?
            }
            other => other,
        };

        bytes.push(escaped);
    }

    String::from_utf8(bytes).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headers_and_quoted_paths() {
        assert_eq!(header("@@ -3,0 +4,2 @@ fn x()"), Some((0, 4, 2)));
        assert_eq!(header("@@ -7 +6,0 @@"), Some((1, 6, 0)));
        assert_eq!(header("@@ -7 +6,0"), None);
        assert_eq!(
            unquote("\"b/\\303\\274 \\\"q\\\".rs\""),
            Some("b/ü \"q\".rs".into())
        );
        assert_eq!(
            target("b/src/x.rs\t2024-01-01"),
            Ok(Some("src/x.rs".into()))
        );
        assert!(target("src/x.rs").is_err());
    }
}
