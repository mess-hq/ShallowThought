//! A cold read uses the saved bytes with no collector, installation or
//! service discovery. The digest covers the whole grant and its receipts.

use super::*;
use crate::experiment::escape::displayed;
use journal::Entry;

impl Run {
    fn describe(&self) -> Result<String> {
        let analysis = self.replay()?;
        let terms = &self.grant.terms;

        let synthetic = if self.tested().mode == Mode::Simulated {
            "SYNTHETIC · "
        } else {
            ""
        };

        let mut lines = vec![
            format!(
                "{synthetic}{} · grant SHA-256 {}\n{}",
                self.id(),
                self.grant.sha256,
                self.tested().describe()
            ),
            format!(
                "Setup SHA-256 {} · admitted {} · elapsed since preview {} ms · {} ms budget",
                hash(&terms.setup)?,
                self.admitted_ms,
                self.settled_ms.unwrap_or(analysis.latest) - terms.issued_ms,
                terms.setup.total_ms
            ),
        ];
        self.charges(&mut lines, &analysis.records);
        lines.push(format!(
            "Parsed observations in order · {}",
            serde_json::to_string(&analysis.observations)?
        ));

        self.outcome(&mut lines, analysis);

        lines.push("One pair per workload only. Collector attestations remain assumptions. Kernel attribution and generalization remain open. Hold tuning. Type experiment raw for private records.".into());
        Ok(displayed(&lines.join("\n")))
    }

    fn charges(&self, lines: &mut Vec<String>, records: &[Record]) {
        let mut scans = 0;
        let mut tools = 0;

        for attempt in &self.attempts {
            let receipt = attempt.receipt.as_ref();

            let state = match receipt {
                None => "pending · possible charge".into(),
                Some(r) => format!("{} ms", r.at_ms - attempt.at_ms),
            };

            lines.push(format!(
                "{} · {state} · input SHA-256 {}",
                attempt.id, attempt.payload_sha256
            ));

            if let Some(scan) = receipt.and_then(|r| r.scan.as_ref()) {
                scans += usize::from(scan.started);
                let capture = &scan.capture;
                lines.push(format!(
                    "  {} · stdout {} B · stderr {} B",
                    capture.status,
                    capture.stdout.len(),
                    capture.stderr.len()
                ));
            }

            if let Some(row) = &attempt.progress {
                tools += row
                    .steps
                    .iter()
                    .filter(|s| s.executed_sha256.is_some())
                    .count();

                if let Some(record) = records.iter().find(|r| r.attempt == attempt.id) {
                    lines.push(format!(
                        "  {:?} · {:?} · cleanup {:?} · stdout {} B · stderr {} B",
                        record.phase,
                        record.status,
                        record.cleanup,
                        record.stdout.len(),
                        record.stderr.len()
                    ));
                }

                for (step, cpu, handoff) in row.charges() {
                    let cost = cpu.map_or_else(|| "unknown".into(), |n| format!("{n} µs"));

                    let state = if step.executed_sha256.is_some() {
                        "execution observed"
                    } else if step.released.is_some() {
                        "released · execution uncertain"
                    } else {
                        "no confirmed execution"
                    };

                    lines.push(format!(
                        "  {} · {state} · CPU {cost} including {handoff} µs at handoff",
                        step.program
                    ));
                }

                if let Some(r) = row.latest_reading() {
                    lines.push(format!(
                        "  Guard · {} µs CPU · {} µs wall · {} B peak",
                        r.usage.cpu_us, r.usage.wall_us, r.usage.memory_peak
                    ));
                }
            }
        }

        lines.push(format!(
            "{scans}/4 confirmed collector starts · {tools}/3 confirmed tool starts · 0 model calls · no retry"
        ));
    }

    fn outcome(&self, lines: &mut Vec<String>, analysis: Analysis) {
        if let Some(stop) = &self.stop {
            let reason = match stop {
                Stop::Rejected { .. } => "Rejected guard evidence".into(),
                _ => format!("{stop:?}"),
            };

            lines.push(format!("Stopped · {reason}"));
        }

        if let Some(failure) = analysis.failure {
            lines.push(format!("Stopped · {failure}"));
        }

        if let Some(at) = self.settled_ms {
            lines.push(format!("Settled at {at} Unix ms · cleanup confirmed"));
        } else {
            lines.push(
                "HOLD · execution slot reserved. Effects or cleanup may be outstanding.".into(),
            );
        }

        if let Some(answers) = analysis
            .answers
            .filter(|_| !self.held() && self.stop.is_none() && analysis.failure.is_none())
        {
            lines.push("Verified observations and evaluator response · Sweep minus gdu".into());

            for (name, answer) in answers {
                let mut line = format!(
                    "  {name} · {} · {}",
                    answer.state,
                    answer
                        .observations
                        .into_iter()
                        .collect::<Vec<_>>()
                        .join(", ")
                );

                for (quantity, value) in answer.quantities {
                    line.push_str(&format!(" · {quantity} {} {}", value.value, value.unit));
                }

                lines.push(line);
            }
        } else {
            lines.push("No complete result. Preserve partial and late evidence.".into());
        }
    }
}

pub(in super::super) fn read(
    home: &Path,
    proposal: &str,
    raw: bool,
    pin: Option<&str>,
) -> Result<String> {
    let mut db = planning::open(home)?;
    let tx = db.transaction()?;
    let history = History::read(&tx)?;
    let mut lines = Vec::new();

    for (link, sha) in &history.links {
        let tested = link.entry.tested();

        if tested.basis.source.proposal != proposal || pin.is_some_and(|trusted| trusted != sha) {
            continue;
        }

        let status = if history.current(tested) {
            "Current binding"
        } else {
            "Historical"
        };

        lines.push(format!("{status} · evidence SHA-256 {sha}"));

        if raw {
            lines.push(displayed(&serde_json::to_string(link)?));
            continue;
        }

        match &link.entry {
            Entry::Reviewed { at_ms, .. } => {
                lines.push(format!(
                    "Human review accepted at {at_ms} Unix ms · no execution\n{}",
                    tested.describe()
                ));
            }
            Entry::Experiment(run) => lines.push(run.describe()?),
        }
    }

    ensure(
        pin.is_none() || !lines.is_empty(),
        "evidence SHA-256 does not match this proposal",
    )?;

    if lines.is_empty() {
        lines.push("No evaluator review or experiment recorded. No starts.".into());
    }

    Ok(lines.join("\n"))
}
