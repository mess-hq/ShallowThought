//! Reconstruct evaluator inputs from the raw journal. A block counts only
//! after agreement on every citation, state, unit and pair count.

use super::*;
use crate::experiment::{
    controls::{Answers, State},
    investigation::paired,
};

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(Deserialize))]
struct Row {
    id: String,
    poll: u8,
    valid: bool,
    bytes: u64,
    user: u32,
    system: u32,
    wall: u32,
}

impl Row {
    fn observation(&self, index: usize) -> serde_json::Value {
        serde_json::json!({
            "id": self.id, "warm_up": index < 2, "poll_us": self.poll,
            "allocated_bytes": self.bytes, "user_us": self.user,
            "system_us": self.system, "wall_us": self.wall,
        })
    }
}

#[derive(Serialize)]
struct Input<'a> {
    version: u8,
    cap: u8,
    expected: u64,
    observations: &'a [Row],
}

pub(in super::super) enum Decision {
    Confirm(u8),
    Hold,
    Reject,
}

#[derive(Default)]
pub(in super::super) struct Progress {
    rows: Vec<Row>,
    accepted: Vec<(u8, paired::Scores, Answers)>,
}

impl Progress {
    pub(in super::super) fn action(
        &self,
        setup: &Setup,
        grant: &str,
        index: usize,
        artifact: Option<&String>,
    ) -> Result<evidence::Action> {
        use evidence::Action;
        let ordinal = self.rows.len();
        let accepted = self.accepted.len();
        ensure(
            accepted < 2 && index == ordinal + accepted + usize::from(artifact.is_some()),
            "bad block position",
        )?;

        if ordinal < SCANS * (accepted + 1) {
            let request = Request::new(setup, grant, ordinal)?;
            return Ok(Action::Collect(serde_json::to_vec(&request)?));
        }

        let Some(artifact) = artifact else {
            return Ok(Action::Build);
        };
        let input = serde_json::to_string(&Input {
            version: 1,
            cap: setup.caps()?[accepted],
            expected: setup.expected_bytes,
            observations: self.block()?,
        })?;
        ensure(input.len() <= 4096, "oversized block")?;
        Ok(Action::Evaluate {
            input,
            artifact: artifact.clone(),
        })
    }

    fn block(&self) -> Result<&[Row]> {
        self.rows
            .get(self.accepted.len() * SCANS..)
            .filter(|rows| rows.len() == SCANS)
            .ok_or(Failure::Missing)
    }

    pub(in super::super) fn ends_block(&self) -> bool {
        self.rows.len() % SCANS == SCANS - 1
    }

    pub(in super::super) fn push(
        &mut self,
        setup: &Setup,
        payload: &str,
        elapsed_us: u64,
        scan: &evidence::Collection,
    ) -> std::result::Result<(), &'static str> {
        let m = scan
            .measurement
            .as_ref()
            .ok_or("missing wait4 observation")?;
        let u = &m.usage;
        let position = self.rows.len() % SCANS;
        let cap = setup.caps().map_err(|_| "no selected cap")?[self.accepted.len()];

        if m.request_sha256 != payload
            || m.tree_sha256 != setup.tree_sha256
            || m.poll != ceiling(cap, position)
            || Some(m.executable_sha256.as_str()) != setup.image(m.poll)
            || u.pid <= 1
            || u.wall_us == 0
            || u.wall_us > SCAN_MS * 1000
            || u.wall_us > elapsed_us.saturating_add(999)
            || u.max_rss_bytes == 0
        {
            return Err("wrong scan identity, order or child statistics");
        }

        let output = &scan.capture.stdout;

        if output.len() > 8192
            || !scan.capture.stderr.is_empty()
            || !summary::valid(output, setup, u.wall_us)
        {
            return Err("incorrect, incomplete or noisy Sweep summary");
        }

        self.rows.push(Row {
            id: (position + 1).to_string(),
            poll: m.poll,
            valid: true,
            bytes: setup.expected_bytes,
            user: u.user_us.try_into().map_err(|_| "user CPU overflow")?,
            system: u.system_us.try_into().map_err(|_| "system CPU overflow")?,
            wall: u.wall_us as u32,
        });
        Ok(())
    }

    pub(in super::super) fn accept(
        &mut self,
        setup: &Setup,
        output: &[u8],
    ) -> std::result::Result<Option<Answers>, &'static str> {
        let mismatch = "evaluator disagrees with the paired measurements or contract";
        let rows = self.block().map_err(|_| mismatch)?;
        let scans: Vec<_> = rows
            .iter()
            .map(|r| paired::Scan {
                stock: r.poll == 50,
                cpu: i64::from(r.user) + i64::from(r.system),
                wall: r.wall,
            })
            .collect();
        let score = paired::block(&scans).ok_or(mismatch)?;
        let cap = setup.caps().map_err(|_| mismatch)?[self.accepted.len()];
        let answers = corroborate(&score, output).ok_or(mismatch)?;
        let finished = !self.accepted.is_empty() || matches!(score.category, "P" | "inconclusive");
        let result = finished.then(|| answers.clone());
        self.accepted.push((cap, score, answers));
        Ok(result)
    }

    pub(in super::super) fn describe(&self, setup: &Setup, lines: &mut Vec<String>) -> Result<()> {
        let predictions = setup.predictions();
        let first = selection::choose(&predictions);
        lines.push(format!(
            "Largest prediction groups {:?} · selected {} · ties by cap ID",
            first.largest_groups,
            first.selected.ok_or(Failure::Missing)?
        ));
        lines.push(format!(
            "Parsed scans in order · {}",
            serde_json::to_string(&self.rows)?
        ));
        Ok(())
    }

    pub(in super::super) fn conclusions(&self, setup: &Setup, lines: &mut Vec<String>) {
        let predictions = setup.predictions();
        let mut checked = Vec::new();

        for (index, (cap, score, _)) in self.accepted.iter().enumerate() {
            lines.push(format!(
                "cap-{cap} · {} · P/L/B {:?} · median CPU saved (µs), wall ratio · all {}, {} · stock first {}, {} · cap first {}, {}",
                score.category,score.counts,score.all.saved_us[1],score.all.wall_ratio[1],
                score.stock_first.saved_us[1],score.stock_first.wall_ratio[1],
                score.variant_first.saved_us[1],score.variant_first.wall_ratio[1],
            ));

            if score.category != "inconclusive" {
                checked.push((
                    if *cap == 10 { "cap-10" } else { "cap-25" },
                    score.category.as_bytes(),
                ));
                let (survivors, contradictions) = selection::classify(&predictions, &checked);
                lines.push(format!(
                    "Survivors {survivors:?} · first contradictions {contradictions:?}"
                ));
            }

            if index == 0 && matches!(score.category, "L" | "B") {
                lines.push("Decisive miss · the first block selected the other cap within the same grant, regardless of survivors.".into());
            }
        }
    }

    pub(in super::super) fn decision(&self) -> Option<Decision> {
        match self.accepted.last() {
            Some((cap, score, _)) if score.category == "P" => Some(Decision::Confirm(*cap)),
            Some((_, score, _)) if score.category == "inconclusive" => Some(Decision::Hold),
            Some(_) if self.accepted.len() == 2 => Some(Decision::Reject),
            _ => None,
        }
    }

    pub(in super::super) fn blocks(&self) -> Vec<serde_json::Value> {
        use serde_json::json;
        self.accepted
            .iter()
            .zip(self.rows.as_chunks::<SCANS>().0)
            .map(|((cap, score, answers), rows)| {
                let observations = rows
                    .iter()
                    .enumerate()
                    .map(|(i, row)| row.observation(i))
                    .collect::<Vec<_>>();
                json!({
                    "cap_us": cap, "observations": observations,
                    "pairs": score.counts.iter().sum::<usize>(), "category": score.category,
                    "medians": {
                        "all": median(&score.all),
                        "stock_first": median(&score.stock_first),
                        "cap_first": median(&score.variant_first),
                    },
                    "evaluator_judgments": answers,
                })
            })
            .collect()
    }
}

fn median(summary: &paired::Summary) -> serde_json::Value {
    serde_json::json!({
        "cpu_saved_us": summary.saved_us[1],
        "wall_ratio": summary.wall_ratio[1],
        "category": summary.label,
    })
}

fn corroborate(score: &paired::Scores, output: &[u8]) -> Option<Answers> {
    let ids = (1..=SCANS).map(|i| i.to_string()).collect();
    let answers = controls::quantities(
        crate::experiment::reviewed_controls::POLL
            .public
            .declaration,
        output,
        &ids,
    )
    .ok()?;

    if answers.values().any(|answer| answer.observations != ids) {
        return None;
    }

    let block = answers.get("block")?;

    if block.state != State::Holds {
        return None;
    }

    for (name, count) in ["P", "L", "B"].into_iter().zip(score.counts) {
        let q = block.quantities.get(name)?;
        if q.unit != "pairs" || q.value != count as i64 {
            return None;
        }
    }

    for (name, category) in [
        ("pass", "P"),
        ("latency_miss", "L"),
        ("insufficient", "B"),
        ("inconclusive", "inconclusive"),
    ] {
        let state = if score.category == category {
            State::Holds
        } else {
            State::Fails
        };

        if answers.get(name)?.state != state {
            return None;
        }
    }

    Some(answers)
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    #[test]
    fn controls_cross_check_host_scoring_decisions_and_citations() {
        let suite: Value = serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/examples/evaluator-controls/poll/withheld/cases.json"
        )))
        .unwrap();
        let mut totals = BTreeMap::new();

        for case in suite["cases"].as_array().unwrap() {
            let input = &case["input"];
            let cap = input["cap"].as_u64().unwrap() as u8;
            let rows: Vec<Row> = serde_json::from_value(input["observations"].clone()).unwrap();
            let checked = rows.len() == SCANS
                && rows.iter().enumerate().all(|(i, row)| {
                    row.id == (i + 1).to_string()
                        && row.poll == ceiling(cap, i)
                        && row.valid
                        && row.bytes == input["expected"]
                        && row.wall > 0
                });
            let expected = &case["expected"];

            if !checked {
                assert!(
                    expected
                        .as_array()
                        .unwrap()
                        .iter()
                        .all(|e| e["state"] == "blocked")
                );
                *totals.entry("blocked").or_insert(0) += 1;
                continue;
            }

            // Feed a checked block in either position. Use no evaluator and
            // take all answers and citations from the independent controls.
            let mut setup = super::super::tests::setup();
            let mut progress = Progress::default();

            if cap == 25 {
                setup.predictions.get_mut("short").unwrap().swap(0, 1);
            }

            progress.rows = rows;
            let mut output = json!({"version":1,"checks":expected});
            let verdict = progress
                .accept(&setup, &serde_json::to_vec(&output).unwrap())
                .unwrap();
            let [(selected, scores, _)] = progress.accepted.as_slice() else {
                panic!()
            };
            assert_eq!(*selected, cap);
            *totals.entry(scores.category).or_insert(0) += 1;
            assert_eq!(
                verdict.is_some(),
                matches!(scores.category, "P" | "inconclusive")
            );
            output["checks"][1]["observations"]
                .as_array_mut()
                .unwrap()
                .pop();
            assert!(corroborate(scores, &serde_json::to_vec(&output).unwrap()).is_none());
            output["checks"] = expected.clone();
            output["checks"][0]["quantities"][0]["value"] = json!(13);
            assert!(corroborate(scores, &serde_json::to_vec(&output).unwrap()).is_none());
        }

        assert_eq!(
            totals,
            BTreeMap::from([
                ("P", 4),
                ("L", 3),
                ("B", 3),
                ("inconclusive", 2),
                ("blocked", 5),
            ])
        );
    }
}
