//! Score one authorized block. The evaluator knows no forecasts or other blocks.

use serde::{Deserialize, Serialize};

use super::Cap;

pub(super) const LAUNCHES: usize = 26;
pub(super) const HEADER: &str = "origin,block,probe,seq,phase,pair,position,role,build,fixture,exit,complete,diagnostics,unique_bytes,wall_us,user_us,system_us,voluntary_switches,peak_rss_bytes";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct Block {
    pub id: String,
    pub rows: Vec<String>,
}

#[derive(Debug, Serialize, PartialEq)]
pub(super) enum Measurement {
    Invalid(&'static str),
    Valid(Box<Scores>),
}

impl Measurement {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Invalid(_) => "invalid",
            Self::Valid(scores) => scores.category,
        }
    }
}

pub(super) use super::super::paired::Scores;
use super::super::paired::{Scan as Launch, block as score};

pub(super) fn evaluate(cap: Cap, block: &Block, schedule: &str) -> Measurement {
    if block.rows.len() != LAUNCHES || block.id.is_empty() {
        return Measurement::Invalid("incomplete or extra launch");
    }

    // The caller pins the complete schedule, including the two warm-ups.
    let launches: Result<Vec<_>, _> = schedule
        .lines()
        .skip(1)
        .zip(&block.rows)
        .map(|(slot, line)| launch(cap, &block.id, slot, line))
        .collect();

    let launches = match launches {
        Ok(rows) if rows.len() == LAUNCHES => rows,
        Ok(_) => return Measurement::Invalid("incomplete schedule"),
        Err(why) => return Measurement::Invalid(why),
    };

    match score(&launches) {
        Some(scores) => Measurement::Valid(Box::new(scores)),
        None => Measurement::Invalid("invalid trial order"),
    }
}

fn launch(cap: Cap, id: &str, slot: &str, line: &str) -> Result<Launch, &'static str> {
    // The kit uses a fixed, unquoted CSV dialect with no embedded delimiters.
    let fields: Vec<_> = line.split(',').collect();

    if fields.len() != 19
        || fields[..3] != ["synthetic", id, cap.id()]
        || !fields[3..8].iter().copied().eq(slot.split(','))
    {
        return Err("wrong origin, block, probe or scheduled position");
    }

    let stock = fields[7] == "stock";

    let build = match (stock, cap) {
        (true, _) => "fake-stock-50",
        (false, Cap::Ten) => "fake-cap-10",
        (false, Cap::TwentyFive) => "fake-cap-25",
    };

    if fields[8..10] != [build, "fake-tree-a"] {
        return Err("wrong build or fixture");
    }

    if fields[10] != "0" {
        return Err("process failed");
    }

    if fields[11..14] != ["1", "0", "920346624"] {
        return Err("incomplete report, diagnostics or wrong allocated total");
    }

    let counter = |s: &str| s.parse::<u32>().map_err(|_| "invalid counter");

    let wall = counter(fields[14])?;
    let cpu = i64::from(counter(fields[15])?) + i64::from(counter(fields[16])?);
    counter(fields[17])?;
    counter(fields[18])?;

    if wall == 0 {
        return Err("nonpositive wall time");
    }

    Ok(Launch { stock, cpu, wall })
}
