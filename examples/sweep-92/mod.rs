//! Offline Sweep #92 rehearsal. Compiled only inside the library tests so
//! the real selector stays private and the production contract stays intact.

mod archive;
mod controls;
mod forecast;
mod measure;
mod record;
mod screen;
mod tests;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::super::bundle::digest;
use archive::Archive;
use forecast::{Choice, Forecasts, Turn};
use measure::{Block, LAUNCHES, Measurement};
use record::{Record, Step};

const SCHEDULE: &str = "9bc413b96f1a5c5b1fa3e4e7260913768be4000ff699b8e6e07b1d78948ee5c7";
const RULE: &str = "sweep-92-offline-v1";

type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, thiserror::Error)]
enum Error {
    #[error("{0}")]
    Invalid(&'static str),
    #[error("record integrity failed")]
    Integrity,
    #[error("recorded choices or decision disagree with replay")]
    Mismatch,
    #[error(transparent)]
    Data(#[from] serde_json::Error),
    #[error(transparent)]
    File(#[from] std::io::Error),
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
enum Cap {
    #[serde(rename = "cap-10")]
    Ten,
    #[serde(rename = "cap-25")]
    TwentyFive,
}

impl Cap {
    fn id(self) -> &'static str {
        match self {
            Self::Ten => "cap-10",
            Self::TwentyFive => "cap-25",
        }
    }

    fn parse(id: &str) -> Result<Self> {
        match id {
            "cap-10" => Ok(Self::Ten),
            "cap-25" => Ok(Self::TwentyFive),
            _ => Err(Error::Invalid("unknown cap")),
        }
    }

    fn other(self) -> Self {
        match self {
            Self::Ten => Self::TwentyFive,
            Self::TwentyFive => Self::Ten,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
enum Policy {
    Select,
    Fixed(Cap),
    Challenge,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Plan {
    rule: String,
    archive: Archive,
    columns: String,
    schedule: String,
    policy: Policy,
    launches: usize,
}

#[derive(Debug, Serialize, PartialEq)]
struct Finding {
    decision: String,
    reason: &'static str,
    observations: Vec<Observation>,
    contradicted_by: BTreeMap<String, String>,
    scripted_replies: usize,
    launch_equivalents: usize,
}

#[derive(Debug, Serialize, PartialEq)]
struct Observation {
    cap: Cap,
    measurement: Measurement,
    survivors: Vec<String>,
}

fn investigate(
    plan: Plan,
    mut propose: impl FnMut(&Value) -> Result<String>,
    mut observe: impl FnMut(Cap) -> Result<Block>,
) -> Result<(Record, Finding)> {
    if plan.rule != RULE
        || plan.launches > 2 * LAUNCHES
        || plan.columns != measure::HEADER
        || digest(plan.schedule.as_bytes()) != SCHEDULE
    {
        return Err(Error::Invalid("rule, launch ceiling or schedule"));
    }

    let mut request = plan.archive.request()?;
    request["remaining_if_approved"]["scanner_launches_including_warmups"] = plan.launches.into();
    let mut forecasts = Forecasts::default();

    let (proposal, choice) = match plan.policy {
        Policy::Fixed(cap) => (
            None,
            Choice {
                selected: Some(cap),
                ..Choice::default()
            },
        ),
        _ => {
            let response = propose(&request)?;
            let choice = forecasts.propose(&response)?;
            (Some(response), choice)
        }
    };

    // The response and selector result are owned before the observation
    // reader receives even a probe ID. It never sees the worker's claims.
    let mut record = Record {
        plan,
        public: request,
        proposal,
        choice,
        challenge: None,
        steps: Vec::new(),
    };
    let mut observations = Vec::new();

    let (decision, reason) = match record.choice.selected {
        None => ("HOLD".into(), "abstained or no distinct forecasts"),
        Some(first) => follow(
            first,
            &mut record,
            &mut forecasts,
            &mut observations,
            &mut propose,
            &mut observe,
        )?,
    };

    let finding = Finding {
        decision,
        reason,
        observations,
        contradicted_by: forecasts.contradicted_by,
        scripted_replies: usize::from(record.proposal.is_some())
            + usize::from(record.challenge.is_some()),
        launch_equivalents: record.steps.len() * LAUNCHES,
    };

    Ok((record, finding))
}

fn follow(
    first: Cap,
    record: &mut Record,
    forecasts: &mut Forecasts,
    observations: &mut Vec<Observation>,
    propose: &mut impl FnMut(&Value) -> Result<String>,
    observe: &mut impl FnMut(Cap) -> Result<Block>,
) -> Result<(String, &'static str)> {
    for cap in [first, first.other()] {
        if (record.steps.len() + 1) * LAUNCHES > record.plan.launches {
            return Ok(("HOLD".into(), "insufficient budget for a full block"));
        }

        if record.plan.policy == Policy::Challenge
            && let [prior] = observations.as_slice()
            && prior.cap == Cap::Ten
            && prior.measurement.label() == "L"
        {
            record.challenge = Some(forecasts.challenge(propose)?);
        }

        let block = observe(cap)?;
        let measurement = measure::evaluate(cap, &block, &record.plan.schedule);
        let label = measurement.label();
        record.steps.push(Step { cap, block });

        if matches!(label, "P" | "L" | "B") {
            forecasts.observe(cap, label);
        }

        observations.push(Observation {
            cap,
            measurement,
            survivors: forecasts.survivors(),
        });

        match label {
            "P" => return Ok((format!("CONFIRM {}", cap.id()), "both limits met")),
            "inconclusive" => return Ok(("HOLD".into(), "joint evidence inconclusive")),
            "invalid" => return Ok(("INVALID comparison".into(), "validation failed")),
            // The remaining cap can still qualify, even with no survivors.
            "L" | "B" => {}
            _ => return Err(Error::Invalid("unrecognized measurement")),
        }
    }

    Ok(("KEEP 50".into(), "both caps missed a limit"))
}

// The shell wrapper supplies only these paths. Ordinary tests never
// inspect the developer's environment or create persistent evidence.
#[test]
#[ignore = "use examples/sweep-92/run.sh to retain or check a record"]
fn offline() -> Result<()> {
    let path = |key| {
        std::env::var_os(key)
            .map(std::path::PathBuf::from)
            .ok_or(Error::Invalid("use the rehearsal wrapper"))
    };

    let dir = path("ST2F_DIR")?;

    let output = match std::env::var("ST2F_SHA") {
        Ok(trusted) => {
            let (record, finding) = record::verify(&dir, &trusted)?;
            screen::report(&record, &finding)?
        }
        Err(std::env::VarError::NotPresent) => controls::rehearse(&dir)?,
        Err(_) => return Err(Error::Integrity),
    };

    std::fs::write(path("ST2F_SCREEN")?, output)?;
    Ok(())
}
