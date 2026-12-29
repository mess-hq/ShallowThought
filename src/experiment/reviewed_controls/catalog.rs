//! One reviewed checksum covers the exact versioned package, including
//! the comparison rule. Only explicit assignment opens the external file.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use super::{Identity, V1, digest};
use crate::experiment::{
    bundle,
    controls::{Format, Suite},
};

pub(in crate::experiment) const FILE: &str = "checks-v1.json";
pub(in crate::experiment) const LIMIT: usize = 128 * 1024;
const PIN: &str = include_str!("catalog-v1.sha256");

/// The only way to obtain a suite for a saved submission. Keep the bytes
/// that passed verification so a later file replacement has no effect.
pub(in crate::experiment) struct Catalog {
    pub bytes: Vec<u8>,
    entries: Vec<Arc<Entry>>,
}

impl Catalog {
    pub fn read(home: &Path) -> Option<Self> {
        Self::verify(bundle::read(&home.join(FILE), LIMIT).ok()?)
    }

    /// Never forward parser errors from withheld material to the terminal.
    pub fn verify(bytes: Vec<u8>) -> Option<Self> {
        if bytes.len() > LIMIT || digest(&bytes) != PIN.trim_end() {
            return None;
        }

        let package: Package = serde_json::from_slice(&bytes).ok()?;
        let entries = package.validate()?;
        Some(Self { bytes, entries })
    }

    pub fn select(&self, binding: &Identity) -> Option<&Arc<Entry>> {
        self.entries.iter().find(|entry| entry.identity == *binding)
    }
}

#[cfg_attr(test, derive(Serialize))]
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Package {
    version: u32,
    rule: String,
    entries: Vec<Files>,
}

impl Package {
    fn validate(self) -> Option<Vec<Arc<Entry>>> {
        if self.version != 1 || self.entries.len() != V1.len() || self.rule.is_empty() {
            return None;
        }

        let mut entries = Vec::new();

        for (index, files) in self.entries.into_iter().enumerate() {
            let entry = files.verify(index + 1, self.version, &self.rule)?;
            entries.push(Arc::new(entry));
        }

        // Equal lengths plus coverage excludes duplicate and missing entries.
        if !V1.iter().all(|item| {
            entries
                .iter()
                .any(|e| e.identity.plan_content_sha256 == item.plan_sha256)
        }) {
            return None;
        }

        Some(entries)
    }
}

#[cfg_attr(test, derive(Clone, Serialize))]
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Files {
    format: Format,
    plan: String,
    declaration: String,
    guide: String,
    cases: String,
}

impl Files {
    fn verify(self, entry: usize, version: u32, rule: &str) -> Option<Entry> {
        let plan = digest(self.plan.as_bytes());
        let reviewed = V1.iter().find(|r| r.plan_sha256 == plan)?;
        let identity = reviewed.verified().ok()?;

        if self.declaration != reviewed.public.declaration
            || self.guide != reviewed.public.guide
            || self.format != identity.format
        {
            return None;
        }

        let suite = Suite::new(&self.plan, &self.declaration, &self.guide, &self.cases).ok()?;
        let controls = suite.controls().ok()?;

        if suite.plan_sha256() != plan
            || !suite.uses(reviewed.public.declaration, reviewed.guide_sha256)
            || controls.len() != reviewed.count
        {
            return None;
        }

        let checks = Checks {
            catalog_version: version,
            catalog_sha256: PIN.trim_end(),
            entry,
            suite_sha256: suite.sha256().ok()?,
            rule: rule.to_owned(),
            cases: controls.mapping().ok()?,
        };
        Some(Entry {
            identity,
            #[cfg(test)]
            suite,
            checks,
            reply_bytes: controls.reply_bytes(),
        })
    }
}

pub(in crate::experiment) struct Entry {
    pub identity: Identity,
    #[cfg(test)]
    pub suite: Suite,
    pub checks: Checks,
    /// Derived on verification. Outside the serialized v1 decision so a
    /// sizing rule cannot change an assignment or erase its history.
    pub reply_bytes: Option<u64>,
}

#[derive(Serialize)]
pub(in crate::experiment) struct Checks {
    pub catalog_version: u32,
    pub catalog_sha256: &'static str,
    entry: usize,
    pub suite_sha256: String,
    pub rule: String,
    /// Case ID to (input digest, expected answer digest), independent of order.
    pub cases: BTreeMap<String, (String, String)>,
}

#[cfg(test)]
pub(in crate::experiment) fn fixture() -> Vec<u8> {
    let entries = crate::experiment::evaluator_controls::catalog_inputs()
        .map(|(plan, cases)| {
            let reviewed = super::matching(&digest(plan.as_bytes())).unwrap();
            Files {
                format: reviewed.public.format.clone(),
                plan: plan.into(),
                declaration: reviewed.public.declaration.into(),
                guide: reviewed.public.guide.into(),
                cases: cases.into(),
            }
        })
        .collect();
    serde_json::to_vec(&Package {
        version: 1,
        rule: "evaluator-controls-v3".into(),
        entries,
    })
    .unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_v1_matches_the_reviewed_file_and_suite_pins() {
        let bytes = fixture();
        let catalog = Catalog::verify(bytes).unwrap();

        for item in V1 {
            let identity = item.verified().unwrap();
            let entry = catalog.select(&identity).unwrap();
            assert_eq!(entry.checks.suite_sha256, item.suite_sha256);
            assert_eq!(entry.checks.cases.len(), item.count);
            assert_eq!(entry.checks.rule, "evaluator-controls-v3");
        }
    }

    #[test]
    fn every_entry_must_have_one_plan_and_the_exact_published_interface() {
        type Change = fn(&mut Package);
        let changes: &[Change] = &[
            |p| p.version += 1,
            |p| p.entries.clear(),
            |p| {
                p.entries.pop();
            },
            |p| p.entries.push(p.entries[0].clone()),
            |p| p.entries[1] = p.entries[0].clone(),
            |p| p.entries[1].plan = p.entries[0].plan.clone(),
            |p| p.entries[0].plan.push(' '),
            |p| p.entries[1].guide.push(' '),
            |p| p.entries[1].declaration.push(' '),
            |p| p.entries[0].format = Format::SharedV1 { fields: vec![] },
            |p| p.entries[0].cases = p.entries[1].cases.clone(),
            |p| p.entries[0].cases.clear(),
        ];
        let bytes = fixture();

        for change in changes {
            let mut package: Package = serde_json::from_slice(&bytes).unwrap();
            change(&mut package);
            assert!(Catalog::verify(serde_json::to_vec(&package).unwrap()).is_none());
            assert!(package.validate().is_none());
        }
    }
}
