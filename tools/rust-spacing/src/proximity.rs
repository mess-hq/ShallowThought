//! Types separated from their implementation group (A001, advisory).
//!
//! Matching is syntactic and deliberately narrow: a type declared once in a
//! module and implementations whose self type names it by a single-segment
//! path. Aliases, qualified paths, macros, conditional alternatives and
//! external types are left to review.

use std::collections::{BTreeMap, BTreeSet};

use proc_macro2::{TokenStream, TokenTree};
use syn::{Item, ItemImpl, Type};

use crate::node::{self, Bounds};
use crate::source::Source;
use crate::{Error, Extent, Finding, Report, Rule, Skip, SkipReason};

struct Module<'a> {
    source: &'a Source<'a>,
    items: &'a [Item],
}

impl Module<'_> {
    fn check_type(&self, name: &str, declared: &[usize], report: &mut Report) -> Result<(), Error> {
        let mut implemented = Vec::new();

        for (at, item) in self.items.iter().enumerate() {
            let Item::Impl(block) = item else { continue };

            match self_type(block, name) {
                Target::Local => implemented.push(at),
                Target::Qualified => self.skip(at, SkipReason::AmbiguousPath, report)?,
                Target::Other => {}
            }
        }

        let [decl] = declared else {
            if let Some(&first) = implemented.first() {
                self.skip(first, SkipReason::Conditional, report)?;
            }

            return Ok(());
        };

        let runs = runs(*decl, &implemented);
        let home = runs.iter().position(|run| run.contains(decl)).unwrap_or(0);

        for (at, run) in runs.iter().enumerate() {
            let toward = match at.cmp(&home) {
                std::cmp::Ordering::Less => &runs[at + 1],
                std::cmp::Ordering::Equal => continue,
                std::cmp::Ordering::Greater => &runs[at - 1],
            };

            self.separated(name, *decl, run, toward, report)?;
        }

        Ok(())
    }

    /// Reports `group` unless review must judge the separation.
    fn separated(
        &self,
        name: &str,
        decl: usize,
        group: &[usize],
        toward: &[usize],
        report: &mut Report,
    ) -> Result<(), Error> {
        let (first, last) = (group[0], group[group.len() - 1]);
        let between = if first > toward[toward.len() - 1] {
            toward[toward.len() - 1] + 1..first
        } else {
            last + 1..toward[0]
        };

        let conditional = group
            .iter()
            .any(|&at| node::conditional(node::item_attrs(&self.items[at])));

        if conditional {
            return self.skip(first, SkipReason::Conditional, report);
        }

        let macro_mention = self.items[between.clone()]
            .iter()
            .any(|item| matches!(item, Item::Macro(item) if mentions(&item.mac.tokens, name)));

        if macro_mention {
            return self.skip(first, SkipReason::MacroMention, report);
        }

        let type_at = self.bounds(decl)?;
        let impl_at = self.bounds(first)?;
        let interrupting = self.bounds(between.start)?;

        // Name the implementation nearest the type, if the neighbouring run has one.
        let neighbour = match toward.iter().find(|&&at| at != decl) {
            Some(&at) => format!(
                " and its implementation on line {}",
                self.bounds(at)?.head.line
            ),
            None => String::new(),
        };

        let placement = if first > decl {
            ""
        } else {
            "placed before and "
        };

        let relation = format!(
            "is {placement}separated from `{}` (line {})",
            self.label(decl),
            type_at.head.line
        );

        let interruption = match between.len() {
            1 => format!("1 unrelated item, `{}`", self.label(between.start)),
            count => format!(
                "{count} unrelated items, starting with `{}`",
                self.label(between.start)
            ),
        };

        let message = format!(
            "advisory: `{}` {relation}{neighbour} by {interruption} (line {}); \
             keep the type beside its implementations during review",
            self.label(first),
            interrupting.head.line,
        );

        let mut interruptions = Vec::new();

        for at in between {
            let bounds = self.bounds(at)?;
            interruptions.push((bounds.start.line, bounds.end.line));
        }

        let last_impl = self.bounds(last)?;

        report.findings.push(Finding {
            rule: Rule::A001,
            line: impl_at.head.line,
            message,
            extent: Extent::Proximity {
                anchors: vec![
                    (type_at.start.line, type_at.end.line),
                    (impl_at.start.line, last_impl.end.line),
                ],
                interruptions,
            },
        });

        Ok(())
    }

    fn skip(&self, at: usize, reason: SkipReason, report: &mut Report) -> Result<(), Error> {
        let bounds = self.bounds(at)?;

        report.skips.push(Skip {
            rule: Some(Rule::A001),
            reason,
            line: bounds.head.line,
            extent: Extent::Region {
                first: bounds.start.line,
                last: bounds.end.line,
            },
        });

        Ok(())
    }

    fn bounds(&self, at: usize) -> Result<Bounds, Error> {
        node::bounds(self.source, &self.items[at])?.ok_or_else(|| Error::Invariant {
            line: 0,
            detail: format!("item {at} has no tokens"),
        })
    }

    fn label(&self, at: usize) -> String {
        node::item_label(&self.items[at])
    }
}

enum Target {
    /// Names the type with a single-segment path.
    Local,
    /// Ends with the type's name behind a qualifier.
    Qualified,
    Other,
}

/// Reports each implementation group of a local type that unrelated items
/// separate from the type, within one module's `items`.
pub(crate) fn module(source: &Source, items: &[Item], report: &mut Report) -> Result<(), Error> {
    let mut declared: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    let mut aliases = BTreeSet::new();

    for (at, item) in items.iter().enumerate() {
        match item {
            Item::Struct(item) => declared.entry(item.ident.to_string()).or_default().push(at),
            Item::Enum(item) => declared.entry(item.ident.to_string()).or_default().push(at),
            Item::Union(item) => declared.entry(item.ident.to_string()).or_default().push(at),
            Item::Type(item) => {
                aliases.insert(item.ident.to_string());
            }
            _ => {}
        }
    }

    let module = Module { source, items };

    for (name, at) in &declared {
        if !aliases.contains(name) {
            module.check_type(name, at, report)?;
        }
    }

    Ok(())
}

fn self_type(block: &ItemImpl, name: &str) -> Target {
    let Type::Path(ty) = &*block.self_ty else {
        return Target::Other;
    };

    let segments = &ty.path.segments;

    let named = segments.last().is_some_and(|segment| segment.ident == name);

    // A generic parameter of the same name makes this a blanket implementation.
    let blanket = block
        .generics
        .type_params()
        .any(|param| param.ident == name);

    if !named || blanket || ty.qself.is_some() {
        Target::Other
    } else if segments.len() == 1 && ty.path.leading_colon.is_none() {
        Target::Local
    } else {
        Target::Qualified
    }
}

/// Splits the type and its implementations into runs of adjacent items.
fn runs(decl: usize, implemented: &[usize]) -> Vec<Vec<usize>> {
    let mut members: Vec<usize> = implemented.to_vec();
    members.push(decl);
    members.sort_unstable();

    let mut runs: Vec<Vec<usize>> = Vec::new();

    for at in members {
        match runs.last_mut() {
            Some(run) if run.last() == Some(&(at - 1)) => run.push(at),
            _ => runs.push(vec![at]),
        }
    }

    runs
}

fn mentions(tokens: &TokenStream, name: &str) -> bool {
    tokens.clone().into_iter().any(|token| match token {
        TokenTree::Ident(ident) => ident == name,
        TokenTree::Group(group) => mentions(&group.stream(), name),
        _ => false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_group_adjacent_items() {
        assert_eq!(
            runs(2, &[3, 4, 7, 8, 0]),
            [vec![0], vec![2, 3, 4], vec![7, 8]]
        );
    }

    #[test]
    fn macro_mentions_reach_nested_groups() {
        let tokens: TokenStream = "impl_display!((Report), [x])".parse().unwrap();
        assert!(mentions(&tokens, "Report"));
        assert!(!mentions(&tokens, "Store"));
    }
}
