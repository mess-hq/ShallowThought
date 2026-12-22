//! The digest belongs to the reviewer. The derived decision is disposable.

use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::{Block, Cap, Choice, Error, Finding, Plan, Result, Turn, digest, investigate};

#[derive(Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct Record {
    pub plan: Plan,
    pub public: serde_json::Value,
    pub proposal: Option<String>,
    pub choice: Choice,
    pub challenge: Option<Turn>,
    pub steps: Vec<Step>,
}

#[derive(Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct Step {
    pub cap: Cap,
    pub block: Block,
}

pub(super) fn save(dir: &Path, record: &Record, finding: &Finding) -> Result<String> {
    let bytes = serde_json::to_vec_pretty(record)?;
    fs::create_dir(dir)?;
    fs::write(dir.join("record.json"), &bytes)?;
    fs::write(
        dir.join("decision.json"),
        serde_json::to_vec_pretty(finding)?,
    )?;
    Ok(digest(&bytes))
}

pub(super) fn verify(dir: &Path, trusted: &str) -> Result<(Record, Finding)> {
    let bytes = fs::read(dir.join("record.json"))?;

    if digest(&bytes) != trusted {
        return Err(Error::Integrity);
    }

    let saved: Record = serde_json::from_slice(&bytes)?;
    let mut replies = saved
        .proposal
        .iter()
        .chain(saved.challenge.iter().map(|turn| &turn.response));
    let mut blocks = saved.steps.iter();

    // Replay chooses the order. A recorded choice is only an assertion.
    let (record, finding) = investigate(
        saved.plan.clone(),
        |_| replies.next().cloned().ok_or(Error::Mismatch),
        |cap| {
            blocks
                .next()
                .filter(|step| step.cap == cap)
                .map(|step| step.block.clone())
                .ok_or(Error::Mismatch)
        },
    )?;

    if saved != record {
        return Err(Error::Mismatch);
    }

    let decision = dir.join("decision.json");

    if decision.try_exists()? && fs::read(decision)? != serde_json::to_vec_pretty(&finding)? {
        return Err(Error::Mismatch);
    }

    Ok((record, finding))
}
