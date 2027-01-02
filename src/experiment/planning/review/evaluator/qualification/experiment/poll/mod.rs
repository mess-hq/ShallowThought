//! Shorter listing polls on the approved warm tree. The operator supplies
//! three audited builds. The owner chooses the order and measures each child.
//! Only the complete, validated input for one block crosses into the guard.

mod collect;
mod fixture;
mod score;
mod summary;
#[cfg(test)]
pub(in crate::experiment::planning::review::evaluator) mod tests;

use std::collections::BTreeMap;

use super::*;
use crate::experiment::{execution::valid_hash, investigation::selection, process::ChildUsage};

pub(super) use collect::Images;
pub(super) use score::{Decision, Progress};

pub(super) const PURPOSE: &str = "sweep-poll-blocks-v1";
pub(super) const PREFIX: &str = "experiment-poll-";
pub(super) const SCANS: usize = 26;
const SECOND_BLOCK: usize = SCANS + 2; // The first build and evaluation intervene.
pub(super) const WINDOW_MS: u64 = 300_000;
pub(super) const SCAN_MS: u64 = 3_000;
const REVISION: &str = "3f4740abca420f8d84268cccf4087c33c7a10287";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment::planning::review::evaluator) struct Setup {
    pub version: u32,
    pub sweep_revision: String,
    pub rustc: String,
    pub build_manifest_sha256: String,
    pub stock_sha256: String,
    pub ten_sha256: String,
    pub twenty_five_sha256: String,
    pub host_sha256: String,
    pub tree_sha256: String,
    pub root_sha256: String,
    pub expected_bytes: u64,
    pub fixture: String,
    pub workers: u32,
    pub scan_ms: u64,
    pub total_ms: u64,
    pub predictions: BTreeMap<String, [String; 2]>,
}

impl Setup {
    pub(super) fn validate(&self) -> Result<()> {
        let hashes = [
            &self.stock_sha256,
            &self.ten_sha256,
            &self.twenty_five_sha256,
            &self.build_manifest_sha256,
            &self.host_sha256,
            &self.tree_sha256,
            &self.root_sha256,
        ];
        // This reviewed plan makes exactly these three predictions. An
        // operator cannot silently revise them after observing the first cap.
        let expected = BTreeMap::from([
            ("both".into(), ["P".into(), "P".into()]),
            ("short".into(), ["L".into(), "P".into()]),
            ("little".into(), ["B".into(), "B".into()]),
        ]);
        ensure(
            self.version == 2
                && self.sweep_revision == REVISION
                && self.rustc == "1.100.1"
                && hashes.iter().all(|s| valid_hash(s))
                && digest(&self.manifest()?) == self.build_manifest_sha256
                && self.stock_sha256 != self.ten_sha256
                && self.stock_sha256 != self.twenty_five_sha256
                && self.ten_sha256 != self.twenty_five_sha256
                && self.expected_bytes > 0
                && self.expected_bytes.is_multiple_of(512)
                && self.fixture == "tree-8-5-5-warm-ext4"
                && self.workers == 4
                && self.scan_ms == SCAN_MS
                && self.total_ms == WINDOW_MS
                && self.predictions == expected,
            "invalid shorter-poll builds, fixture, predictions or budget",
        )
    }

    fn predictions(&self) -> selection::Predictions {
        self.predictions
            .iter()
            .map(|(id, [ten, twenty_five])| {
                (
                    id.clone(),
                    BTreeMap::from([
                        ("cap-10".into(), ten.as_bytes().to_vec()),
                        ("cap-25".into(), twenty_five.as_bytes().to_vec()),
                    ]),
                )
            })
            .collect()
    }

    fn caps(&self) -> Result<[u8; 2]> {
        match selection::choose(&self.predictions()).selected.as_deref() {
            Some("cap-10") => Ok([10, 25]),
            Some("cap-25") => Ok([25, 10]),
            _ => Err(Failure::Experiment("no separating comparison")),
        }
    }

    pub(super) fn order(&self) -> Result<Vec<(String, String)>> {
        let mut order = Vec::new();

        for cap in self.caps()? {
            for i in 0..SCANS {
                order.push((format!("cap-{cap}/{}", i + 1), ceiling(cap, i).to_string()));
            }
        }

        Ok(order)
    }

    fn image(&self, poll: u8) -> Option<&str> {
        match poll {
            50 => Some(&self.stock_sha256),
            10 => Some(&self.ten_sha256),
            25 => Some(&self.twenty_five_sha256),
            _ => None,
        }
    }

    pub(super) fn describe(&self) -> Result<String> {
        let [first, second] = self.caps()?;
        Ok(format!(
            "Stock 50 µs vs {first} µs first · minimize largest prediction group, tie by cap ID\n\
             Only after L or B try {second} µs once, even with no survivors. P stops for independent confirmation.\n\
             Per block warm stock then cap, then 12 fresh pairs alternating stock first and cap first.\n\
             B saves <20000 µs process CPU. Otherwise L exceeds 21/20 wall, P meets it.\n\
             Require 10/12 and both order medians. Hold on invalid, inconclusive, drift or insufficient budget.\n\
             Trusted native scans with local permissions, no project sandbox or CPU/memory cap. No model calls or retries.\n\
             At most 52 sequential starts · 3000 ms each · 65536 B per stream · 8192 B valid summary\n\
             One isolated evaluator build, up to two evaluations (4 tool starts) · no automatic adoption."
        ))
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    attempt: String,
    setup_sha256: String,
    cap: u8,
    index: usize,
    poll: u8,
}

impl Request {
    fn new(setup: &Setup, grant: &str, ordinal: usize) -> Result<Self> {
        let cap = *setup.caps()?.get(ordinal / SCANS).ok_or(Failure::Missing)?;
        let index = ordinal % SCANS;
        Ok(Self {
            attempt: format!("{grant}-scan-{}", ordinal + 1),
            setup_sha256: hash(setup)?,
            cap,
            index,
            poll: ceiling(cap, index),
        })
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::experiment::planning::review::evaluator) struct Measurement {
    pub request_sha256: String,
    pub executable_sha256: String,
    pub tree_sha256: String,
    pub poll: u8,
    pub usage: ChildUsage,
}

// Charge a whole block, including the still-needed guarded phases, before
// its first warm-up. The absolute clock also runs throughout journal I/O.
pub(super) fn reservation_us(index: usize) -> u64 {
    match index {
        0 => (SCANS as u64 * SCAN_MS + 60_000 + 30_000) * 1000,
        SECOND_BLOCK => (SCANS as u64 * SCAN_MS + 30_000) * 1000,
        _ => 0,
    }
}

fn ceiling(cap: u8, position: usize) -> u8 {
    let stock_first = position < 2 || (position / 2) % 2 == 1;
    if position.is_multiple_of(2) == stock_first {
        50
    } else {
        cap
    }
}

pub(super) fn completes_block(bytes: &[u8]) -> Result<bool> {
    let request: Request = serde_json::from_slice(bytes)?;
    Ok(request.index == SCANS - 1)
}
