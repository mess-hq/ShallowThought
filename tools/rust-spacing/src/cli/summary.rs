//! Counts by rule and skip reason, written to stderr after the findings.

use std::collections::BTreeMap;
use std::io::{self, Write};

use super::Checked;
use crate::{Rule, SkipReason};

/// Counts by rule and skip reason.
#[derive(Debug, Default)]
pub(super) struct Summary {
    files: usize,
    findings: BTreeMap<Rule, usize>,
    affected: BTreeMap<Rule, usize>,
    skipped: BTreeMap<Option<Rule>, usize>,
    reasons: BTreeMap<SkipReason, usize>,
}

impl Summary {
    pub(super) fn new(checked: &[Checked]) -> Summary {
        let mut summary = Summary {
            files: checked.len(),
            ..Summary::default()
        };

        for file in checked {
            for rule in Rule::ALL {
                let count = file
                    .report
                    .findings
                    .iter()
                    .filter(|f| f.rule == rule)
                    .count();
                *summary.findings.entry(rule).or_default() += count;
                *summary.affected.entry(rule).or_default() += usize::from(count > 0);
            }

            for skip in &file.report.skips {
                *summary.skipped.entry(skip.rule).or_default() += 1;
                *summary.reasons.entry(skip.reason).or_default() += 1;
            }
        }

        summary
    }

    fn count(map: &BTreeMap<Rule, usize>, rule: Rule) -> usize {
        map.get(&rule).copied().unwrap_or(0)
    }

    pub(super) fn gaps(&self) -> usize {
        Self::count(&self.findings, Rule::S001) + Self::count(&self.findings, Rule::S002)
    }

    fn skips(&self) -> usize {
        self.skipped.values().sum()
    }

    pub(super) fn changed(
        &self,
        revision: &str,
        base: &str,
        err: &mut dyn Write,
    ) -> io::Result<()> {
        let short = &base[..base.len().min(12)];

        writeln!(
            err,
            "rust-spacing: {} blocking gap(s) at changed boundaries (S001 {}, S002 {}), \
             {} advisory A001, {} skipped, in {} changed file(s) since merge base {short}",
            self.gaps(),
            Self::count(&self.findings, Rule::S001),
            Self::count(&self.findings, Rule::S002),
            Self::count(&self.findings, Rule::A001),
            self.skips(),
            self.files,
        )?;

        if self.gaps() > 0 {
            writeln!(
                err,
                "rust-spacing: review the patch from `fix --base {revision}`, apply it, then rerun"
            )?;
        }

        Ok(())
    }

    pub(super) fn table(&self, err: &mut dyn Write) -> io::Result<()> {
        writeln!(err, "rust-spacing: advisory scan of {} file(s)", self.files)?;
        writeln!(err, "rule  findings  files  fixable  skipped")?;

        for rule in Rule::ALL {
            let findings = Self::count(&self.findings, rule);
            let fixable = if rule.is_gap() { findings } else { 0 };
            let skipped = self.skipped.get(&Some(rule)).copied().unwrap_or(0);

            writeln!(
                err,
                "{rule}  {findings:>8}  {:>5}  {fixable:>7}  {skipped:>7}",
                Self::count(&self.affected, rule)
            )?;
        }

        let regions = self.skipped.get(&None).copied().unwrap_or(0);
        writeln!(err, "rustfmt::skip regions left as written: {regions}")?;

        for (reason, count) in &self.reasons {
            writeln!(err, "skipped, {reason}: {count}")?;
        }

        Ok(())
    }
}
