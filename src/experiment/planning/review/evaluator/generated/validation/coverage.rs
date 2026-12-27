//! Categories are reviewer interpretations of whole cases. Host evidence
//! is narrower: cited observations exist, and the guide links a check to
//! an approved path. A prerequisite can hold even in a counterexample.

use std::collections::{BTreeMap, BTreeSet};

use super::{Blind, Category, Derivation, Error, Guide, damaged};
use crate::experiment::evaluate::Object;

pub const CATEGORIES: [Category; 3] = [
    Category::Ordinary,
    Category::PlausibleCounterexample,
    Category::Missing,
];

#[derive(Debug, Default)]
pub struct Support {
    pub by_category: BTreeMap<Category, BTreeSet<String>>,
    pub links: BTreeSet<String>,
}

impl Support {
    pub fn gaps(&self) -> impl Iterator<Item = Category> + '_ {
        CATEGORIES
            .into_iter()
            .filter(|category| !self.by_category.contains_key(category))
    }

    fn cite(&mut self, category: Category, handle: &str) {
        self.by_category
            .entry(category)
            .or_default()
            .insert(handle.into());
    }
}

#[derive(Debug, Default)]
pub struct Coverage {
    pub checks: BTreeMap<String, Support>,
    pub references: BTreeMap<String, Support>,
    pub duties: Vec<(String, Vec<String>)>,
    pub limits: String,
    pub inconsistent: BTreeSet<String>,
}

impl Coverage {
    pub fn of(blind: &Blind, records: &BTreeMap<String, Derivation>) -> Result<Self, Error> {
        let guide: Guide = serde_json::from_str(&blind.public_contract.guide)?;
        let mut coverage = Self {
            limits: guide.interface.limits,
            ..Self::default()
        };

        for path in blind.requirements.keys() {
            coverage.references.insert(path.clone(), Support::default());
        }

        for Object(duty) in guide.interface.collector {
            coverage.duties.push((duty.duty, duty.covers));
        }

        for Object(check) in guide.interface.checks {
            let links = &mut coverage.checks.entry(check.name.clone()).or_default().links;

            for path in check.covers {
                links.insert(path.clone());
                coverage
                    .references
                    .get_mut(&path)
                    .ok_or_else(damaged)?
                    .links
                    .insert(check.name.clone());
            }
        }

        let mut unique = BTreeMap::new();
        let mut cited = BTreeSet::new();

        for (handle, input) in &blind.records {
            let derived = records.get(handle).ok_or_else(damaged)?;
            let (canonical, category) = *unique
                .entry(serde_json::to_vec(input)?)
                .or_insert((handle, derived.category));

            if category != derived.category {
                coverage.inconsistent.insert(handle.clone());
                continue;
            }

            for (check, support) in &derived.support {
                coverage
                    .checks
                    .get_mut(check)
                    .ok_or_else(damaged)?
                    .cite(category, canonical);

                for path in &support.references {
                    // Equal inputs may cite different links. Credit each link
                    // once per input, to the first handle that cited it.
                    if !cited.insert((canonical, path)) {
                        continue;
                    }

                    coverage
                        .references
                        .get_mut(path)
                        .ok_or_else(damaged)?
                        .cite(category, handle);
                }
            }
        }

        Ok(coverage)
    }

    // Collector-only obligations have no synthetic answer. Keep them open
    // even after all applicable categories have independent support.
    pub fn complete(&self) -> bool {
        self.inconsistent.is_empty()
            && self
                .checks
                .values()
                .chain(self.references.values())
                .all(|s| s.links.is_empty() || s.gaps().next().is_none())
    }

    pub fn first_gap(&self) -> Option<String> {
        if !self.inconsistent.is_empty() {
            return Some("Duplicate inputs received different coverage categories.".into());
        }

        self.checks
            .iter()
            .chain(&self.references)
            .find_map(|(key, support)| {
                if support.links.is_empty() {
                    return None;
                }

                Some(format!(
                    "Coverage gap · {key} lacks support for {}.",
                    support.gaps().next()?.name()
                ))
            })
    }
}
