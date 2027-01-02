//! The first executable plan has a fixed public contract. The collector
//! attests to local conditions. The reader checks every pair, citation,
//! state and unit from primary observations, without a hidden answer key.

use std::collections::BTreeSet;

use super::*;
use crate::experiment::{
    controls::{Answers, State},
    evaluate::Object,
};

pub(super) const ORDER: [(&str, &str); 4] = [
    ("tree", "sweep"),
    ("tree", "gdu"),
    ("wide", "gdu"),
    ("wide", "sweep"),
];

#[derive(Serialize)]
struct Request<'a> {
    version: u32,
    attempt: String,
    id: String,
    workload: &'a str,
    tool: &'a str,
    round: u32,
    stacks: &'a str,
    setup: &'a Setup,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Collection {
    request_sha256: String,
    observed: Object<Setup>,
    observation: Object<Scan>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Scan {
    id: String,
    workload: String,
    round: u32,
    tool: String,
    exit: i32,
    allocated_bytes: u64,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    identity_check: Option<bool>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    automount_check: Option<bool>,
    user_us: i64,
    system_us: i64,
    wall_us: i64,
    stacks: String,
    samples: Object<Samples>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Samples {
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    polling: Option<u32>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    construction: Option<u32>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    mixed: Option<u32>,
    other: u32,
}

impl Samples {
    fn frames(&self, historical: bool) -> State {
        match (self.polling, self.construction, self.mixed) {
            // Only historical v1 grants used zero mixed as sufficient proof.
            (Some(0), Some(0), Some(0)) if !historical => State::Blocked,
            (Some(_), Some(_), Some(0)) => State::Holds,
            (Some(_), Some(_), Some(_)) => State::Fails,
            _ => State::Blocked,
        }
    }
}

#[derive(Serialize)]
pub(super) struct Observations {
    version: u32,
    observations: Vec<Scan>,
}

impl Observations {
    /// Only the checked, fixed-label observations may leave the journal.
    pub(super) fn rows(&self) -> impl Serialize + '_ {
        &self.observations
    }

    pub fn empty() -> Self {
        Self {
            version: 1,
            observations: Vec::new(),
        }
    }

    pub fn push(
        &mut self,
        setup: &Setup,
        request_sha256: &str,
        observed_ms: u64,
        bytes: &[u8],
    ) -> std::result::Result<(), &'static str> {
        let Object(reply) = serde_json::from_slice::<Object<Collection>>(bytes)
            .map_err(|_| "missing or malformed collector output")?;
        let index = self.observations.len();
        let &(workload, tool) = ORDER.get(index).ok_or("extra scan")?;
        let scan = reply.observation.0;

        if reply.request_sha256 != request_sha256
            || reply.observed.0 != *setup
            || scan.id != format!("o{}", index + 1)
            || scan.workload != workload
            || scan.tool != tool
            || scan.round != 1
        {
            return Err("wrong setup, scope, order or observation");
        }

        if scan.exit != 0
            || scan.stacks != "user"
            || scan.allocated_bytes > i64::MAX as u64
            || !(1..=setup.scan_ms as i64 * 1000).contains(&scan.wall_us)
            || scan.wall_us / 1000 > observed_ms as i64
            || [scan.user_us, scan.system_us]
                .iter()
                .any(|n| !(0..=i64::MAX / 2).contains(n))
        {
            return Err("unsuccessful scan, invalid times or unsupported sampling");
        }

        let samples = &scan.samples.0;
        let counts = [samples.polling, samples.construction, samples.mixed];
        let total: u64 =
            counts.iter().copied().flatten().map(u64::from).sum::<u64>() + u64::from(samples.other);
        let sweep = tool == "sweep";

        if sweep && (scan.identity_check != Some(true) || scan.automount_check != Some(true)) {
            return Err("identity or automount checks lost");
        }

        if !sweep && (scan.identity_check.is_some() || scan.automount_check.is_some()) {
            return Err("filesystem checks belong to Sweep only");
        }

        if !counts.iter().all(|n| n.is_some() == sweep)
            || !(1..=u64::from(setup.samples_per_scan)).contains(&total)
        {
            return Err("incomplete labels or sample budget exceeded");
        }

        if index % 2 == 1
            && self
                .observations
                .last()
                .is_none_or(|s| s.workload != workload || s.allocated_bytes != scan.allocated_bytes)
        {
            return Err("paired allocated totals differ");
        }

        self.observations.push(scan);
        Ok(())
    }

    pub fn input(&self) -> Result<String> {
        let text = serde_json::to_string(self)?;
        ensure(
            self.observations.len() == ORDER.len() && text.len() <= 4096,
            "incomplete or oversized input",
        )?;
        Ok(text)
    }

    pub fn corroborate_for(&self, output: &[u8], historical: bool) -> Option<Answers> {
        let ids = self.observations.iter().map(|s| s.id.clone()).collect();
        let answers = controls::quantities(SWEEP.public.declaration, output, &ids).ok()?;
        let [tree, tree_control, wide_control, wide] = self.observations.as_slice() else {
            return None;
        };
        let tuning = answers.get("tuning_justified")?;

        (tuning.state == State::Blocked
            && tuning.observations == ids
            && consistent(tree, tree_control, &answers, historical)
            && consistent(wide, wide_control, &answers, historical))
        .then_some(answers)
    }
}

pub(super) fn request(grant: &str, setup: &Setup, index: usize) -> Result<Vec<u8>> {
    let &(workload, tool) = ORDER.get(index).ok_or(Failure::Missing)?;
    Ok(serde_json::to_vec(&Request {
        version: 1,
        attempt: format!("{grant}-scan-{}", index + 1),
        id: format!("o{}", index + 1),
        workload,
        tool,
        round: 1,
        stacks: "user",
        setup,
    })?)
}

fn present<'de, D, T>(input: D) -> std::result::Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(input).map(Some)
}

fn consistent(sweep: &Scan, gdu: &Scan, answers: &Answers, historical: bool) -> bool {
    let pair = BTreeSet::from([sweep.id.clone(), gdu.id.clone()]);

    let lookup = |name: &str| {
        answers
            .get(&format!("{}_{name}", sweep.workload))
            .filter(|answer| answer.observations == pair)
    };

    let Some(times) = lookup("times_paired") else {
        return false;
    };

    let frames = sweep.samples.0.frames(historical);

    let user = sweep.user_us - gdu.user_us;
    let system = sweep.system_us - gdu.system_us;
    times.state == State::Holds
        && [
            "pair_complete",
            "totals_equal",
            "safeguards_kept",
            "user_space_only",
        ]
        .iter()
        .all(|name| lookup(name).is_some_and(|a| a.state == State::Holds))
        && lookup("frames_distinguishable").is_some_and(|a| a.state == frames)
        && [
            ("user_cpu_difference", user),
            ("system_cpu_difference", system),
            ("wall_difference", sweep.wall_us - gdu.wall_us),
            ("unattributed_cpu", user + system),
        ]
        .iter()
        .all(|(name, value)| {
            times
                .quantities
                .get(*name)
                .is_some_and(|q| q.value == *value && q.unit == "us")
        })
}

#[test]
fn no_relevant_frames_is_not_a_positive_separation() {
    let labels = |polling, construction, mixed| Samples {
        polling: Some(polling),
        construction: Some(construction),
        mixed: Some(mixed),
        other: 9,
    };
    assert_eq!(labels(0, 0, 0).frames(false), State::Blocked);
    assert_eq!(labels(0, 0, 0).frames(true), State::Holds);
    assert_eq!(labels(0, 0, 1).frames(false), State::Fails);
    assert_eq!(labels(0, 2, 0).frames(false), State::Holds);
    assert_eq!(labels(2, 2, 0).frames(false), State::Holds);
    assert_eq!(labels(5, 2, 1).frames(false), State::Fails);
    let mut missing = labels(2, 2, 0);
    missing.construction = None;
    assert_eq!(missing.frames(false), State::Blocked);
}
