//! The only suites and programs that a rehearsal can reach. Everything is
//! embedded at build time and pinned here, apart from the files themselves.

use serde::Deserialize;

use super::super::bundle::digest;
use super::super::controls::Suite;
use super::{Error, Result};

pub(super) const DOMAINS: [Domain; 1] = [REVERSAL];

const REVERSAL: Domain = Domain {
    name: "reversal",
    plan: Pinned {
        text: include_str!("reversal/plan.json"),
        sha256: "dea51d47566950cd9874ee1b1cb916bfaa5a5eff3e2b7e2a1ece76434df559c0",
    },
    contract: Pinned {
        text: include_str!("reversal/public/contract.json"),
        sha256: "ccea1ba1343d295978e309093e6f4e238b468c0838d04afef3f3a22c54bbf1b0",
    },
    guide: Pinned {
        text: include_str!("reversal/public/contract.md"),
        sha256: "5d21676f0594ce9c27911b2dcbc88df86ed4e75970791b90a52b12d024fc2d65",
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
    sha256: String,
    pub claim: String,
    pub coverage: Vec<Coverage>,
}

/// The mapping that an evaluator draft declares, in the same form.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Coverage {
    pub plan: String,
    pub by: By,
}

#[derive(Deserialize)]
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
