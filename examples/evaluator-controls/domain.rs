//! The only suites and programs that a rehearsal can reach. Everything is
//! embedded in tests. The reader and the fixtures share the public pins.

use serde::{Deserialize, Serialize};

use super::super::bundle::digest;
use super::super::controls::Suite;
use super::super::reviewed_controls as reviewed;
use super::{Error, Result};

pub(super) const DOMAINS: [Domain; 2] = [SWEEP, REVERSAL];

const SWEEP: Domain = Domain {
    name: "sweep",
    plan: Pinned {
        text: include_str!("sweep/plan.json"),
        sha256: reviewed::SWEEP.plan_sha256,
    },
    contract: Pinned {
        text: include_str!("sweep/public/contract.json"),
        sha256: reviewed::SWEEP.contract_sha256,
    },
    guide: Pinned {
        text: include_str!("sweep/public/contract.md"),
        sha256: reviewed::SWEEP.guide_sha256,
    },
    cases: Pinned {
        text: include_str!("sweep/withheld/cases.json"),
        sha256: "503d6eb43a9d9cab144923472ef28fc0bd1006d20fd5944aea7f87f613a469c0",
    },
    programs: Pinned {
        text: include_str!("sweep/programs.json"),
        sha256: "d0c80a78938aa23ee745847865cef07421bfc0d35a5530121277672ee947b4f9",
    },
    sources: &[
        ("corrected", include_str!("sweep/programs/corrected.go")),
        (
            "last_row_wins",
            include_str!("sweep/programs/last_row_wins.go"),
        ),
        (
            "uneven_counts",
            include_str!("sweep/programs/uneven_counts.go"),
        ),
        (
            "always_positive",
            include_str!("sweep/programs/always_positive.go"),
        ),
    ],
};

const REVERSAL: Domain = Domain {
    name: "reversal",
    plan: Pinned {
        text: include_str!("reversal/plan.json"),
        sha256: reviewed::REVERSAL.plan_sha256,
    },
    contract: Pinned {
        text: include_str!("reversal/public/contract.json"),
        sha256: reviewed::REVERSAL.contract_sha256,
    },
    guide: Pinned {
        text: include_str!("reversal/public/contract.md"),
        sha256: reviewed::REVERSAL.guide_sha256,
    },
    cases: Pinned {
        text: include_str!("reversal/withheld/cases.json"),
        sha256: "5b4a5af44b5a66f955b3d6368b535bd47637145717862ee7f4d5f0dff620266e",
    },
    programs: Pinned {
        text: include_str!("reversal/programs.json"),
        sha256: "bd942e26b357f67c0acbce7a06f1ac82f3547cc98926ab7e94e1825404608dc7",
    },
    sources: &[
        ("corrected", include_str!("reversal/programs/corrected.go")),
        (
            "endpoints_only",
            include_str!("reversal/programs/endpoints_only.go"),
        ),
        (
            "always_positive",
            include_str!("reversal/programs/always_positive.go"),
        ),
    ],
};

/// Text and controls for the consent simulation. The approved source
/// comes from the pinned roster, never from a preparation or an answer key.
pub(in crate::experiment) struct Fixture {
    pub reviewed: &'static reviewed::Reviewed,
    pub name: String,
    pub source_sha256: String,
    pub plan: &'static str,
    pub suite: Suite,
    pub source: &'static str,
    pub claim: String,
    pub coverage: serde_json::Value,
}

impl Fixture {
    pub fn reversal(name: &str) -> Self {
        Self::get(&REVERSAL, &reviewed::REVERSAL, name)
    }

    pub fn sweep(name: &str) -> Self {
        Self::get(&SWEEP, &reviewed::SWEEP, name)
    }

    fn get(domain: &Domain, reviewed: &'static reviewed::Reviewed, name: &str) -> Self {
        let program = domain
            .programs()
            .unwrap()
            .into_iter()
            .find(|p| p.entry.name == name)
            .unwrap();
        Self {
            reviewed,
            name: program.entry.name,
            plan: domain.plan.read().unwrap(),
            suite: domain.suite().unwrap(),
            source: program.source,
            source_sha256: program.entry.sha256,
            claim: program.entry.claim,
            coverage: serde_json::to_value(program.entry.coverage).unwrap(),
        }
    }
}

/// Data for one question. No code below or in the comparison names a domain.
pub(super) struct Domain {
    pub name: &'static str,
    pub plan: Pinned,
    pub contract: Pinned,
    guide: Pinned,
    pub cases: Pinned,
    programs: Pinned,
    sources: &'static [(&'static str, &'static str)],
}

impl Domain {
    pub fn suite(&self) -> Result<Suite> {
        Ok(Suite::new(
            self.plan.read()?,
            self.contract.read()?,
            self.guide.read()?,
            self.cases.read()?,
        )?)
    }

    /// Every reviewed program, or none if a single byte differs.
    pub fn programs(&self) -> Result<Vec<Program>> {
        let manifest: Manifest = serde_json::from_str(self.programs.read()?)?;

        if manifest.version != 1 || manifest.programs.len() != self.sources.len() {
            return Err(Error::Invalid("list of programs"));
        }

        manifest
            .programs
            .into_iter()
            .map(|entry| {
                let (_, text) = self
                    .sources
                    .iter()
                    .find(|(name, _)| *name == entry.name)
                    .ok_or(Error::Invalid("program name"))?;
                let source = checked(text, &entry.sha256)?;
                Ok(Program { source, entry })
            })
            .collect()
    }
}

/// Reviewed text and the digest it had at review.
pub(super) struct Pinned {
    pub text: &'static str,
    pub sha256: &'static str,
}

impl Pinned {
    pub fn read(&self) -> Result<&'static str> {
        checked(self.text, self.sha256)
    }
}

pub(super) struct Program {
    pub source: &'static str,
    pub entry: Entry,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    version: u32,
    programs: Vec<Entry>,
}

/// What a program's author says about it. The comparison never reads this.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Entry {
    pub name: String,
    pub sha256: String,
    pub claim: String,
    pub coverage: Vec<Coverage>,
}

/// The mapping that an evaluator draft declares, in the same form.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Coverage {
    pub plan: String,
    pub by: By,
}

#[derive(Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum By {
    Source { first: usize, last: usize },
    Owner { duty: String },
}

pub(super) fn checked<'a>(text: &'a str, sha256: &str) -> Result<&'a str> {
    if digest(text.as_bytes()) == sha256 {
        Ok(text)
    } else {
        Err(Error::Drift)
    }
}
