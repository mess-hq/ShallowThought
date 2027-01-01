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
                "Setup SHA-256 {} · admitted at +{} µs · elapsed since preview {} µs · {} ms budget",
                hash(&terms.setup)?,
                self.admitted_us,
                self.settled_us.unwrap_or(analysis.latest),
                terms.setup.total_ms()
            ),
        ];
        self.charges(&mut lines, &analysis.records);

        if let Plan::Poll(setup) = &terms.setup {
            analysis.poll.describe(setup, &mut lines)?;
        } else {
            lines.push(format!(
                "Parsed observations in order · {}",
                serde_json::to_string(&analysis.observations)?
            ));
        }

        self.outcome(&mut lines, analysis);

        if matches!(&terms.setup, Plan::Poll(_)) {
            lines.push("One warm tree on one host. Repeatability, other workloads and the wider CPU gap remain open. See the raw view for private records.".into());
        } else {
            lines.push("One pair per workload only. Collector attestations remain assumptions. Kernel attribution and generalization remain open. Hold tuning. See the raw view for private records.".into());
        }

        Ok(displayed(&lines.join("\n")))
    }

    fn charges(&self, lines: &mut Vec<String>, records: &[Record]) {
        let mut scans = 0;
        let mut tools = 0;

        for attempt in &self.attempts {
            scans += attempt.observation(lines);

            if let Some(progress) = &attempt.progress {
                let row = &progress.row;
                tools += row
                    .steps
                    .iter()
                    .filter(|s| s.executed_sha256.is_some())
                    .count();

                if let Some(record) = records.iter().find(|r| r.attempt == attempt.id) {
                    lines.push(format!(
                        "  {:?} · {:?} · cleanup {:?} · stdout {} B · stderr {} B{}",
                        record.phase,
                        record.status,
                        record.cleanup,
                        record.stdout.len(),
                        record.stderr.len(),
                        if record.truncated {
                            " · truncated"
                        } else {
                            ""
                        }
                    ));
                }

                if let (Some(trip), Some(last), Some(stop)) =
                    (&row.intervention, &row.final_reading, row.stop)
                    && let Ok(budget) = self.tested().selection.candidate.policy.budget_until(
                        row.input_sha256.is_none(),
                        row.since_us,
                        self.grant.terms.setup.total_ms(),
                    )
                    && let Err(reason) = budget.check(None, Some(trip), false, false)
                {
                    lines.push(format!(
                        "  watchdog {reason:?} at {} µs · final {stop:?} at {} µs",
                        trip.usage.wall_us, last.usage.wall_us,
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

        let max_scans = self.grant.terms.order.len();

        let max_tools = if self.tested().poll_plan.is_some() {
            4
        } else {
            3
        };

        lines.push(format!(
            "{scans}/{max_scans} confirmed collector starts · {tools}/{max_tools} confirmed tool starts · 0 model calls · no retry"
        ));
    }

    fn outcome(&self, lines: &mut Vec<String>, analysis: Analysis) {
        if let Some(stop) = &self.stop {
            lines.push(format!("Stopped · {stop:?}"));
        }

        if let Some(failure) = analysis.failure {
            lines.push(format!("Stopped · {failure}"));
        }

        if analysis.late {
            lines.push("Stopped · late receipt".into());
        }

        if matches!(self.disposal, Some(Disposal::Lost(_))) {
            lines.push("LostDisposal · guard exit or disposal unconfirmed".into());
        }

        if let Some(at) = self.settled_us {
            lines.push(format!("Settled at +{at} µs · cleanup confirmed"));
        } else {
            lines.push(
                "HOLD · execution slot reserved. Effects or cleanup may be outstanding.".into(),
            );
        }

        if let Some(answers) = analysis.answers.filter(|_| {
            !self.held() && self.stop.is_none() && !analysis.late && analysis.failure.is_none()
        }) {
            if let Plan::Poll(setup) = &self.grant.terms.setup {
                analysis.poll.conclusions(setup, lines);
                return;
            }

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

impl Intent {
    fn observation(&self, lines: &mut Vec<String>) -> usize {
        let state = match (&self.receipt, &self.loss) {
            (Some(r), _) => format!("{} µs", r.at_us - self.at_us),
            (_, Some(loss)) => format!("pending after {} µs", loss.at_us - self.at_us),
            _ => "pending · possible charge".into(),
        };

        lines.push(format!(
            "{} · {state} · input SHA-256 {}",
            self.id, self.payload_sha256
        ));

        let (started, capture) = match self.receipt.as_ref().map(|r| &r.outcome) {
            Some(Outcome::Scan(scan)) => {
                if let Some(check) = &scan.recheck {
                    let result = if check.matched { "matched" } else { "failed" };
                    lines.push(format!(
                        "  After scan +{} µs · fixture recheck {result}",
                        check.scan_end_us
                    ));
                }

                if let Some(m) = &scan.measurement {
                    let u = &m.usage;
                    lines.push(format!("  {} µs poll · child {} · user {} µs · system {} µs · wall {} µs · peak {} B",m.poll,u.pid,u.user_us,u.system_us,u.wall_us,u.max_rss_bytes));
                }

                (scan.started, &scan.capture)
            }
            _ => match self.loss.as_ref().map(|loss| &loss.cause) {
                Some(Cause::LostCollector(partial)) => {
                    lines.push(
                        "  LostCollector · start confirmed · partial output · cleanup unknown"
                            .into(),
                    );
                    (true, partial)
                }
                Some(Cause::Rejected { sha256, .. }) => {
                    lines.push(format!(
                        "  Rejected guard evidence · possible charge · SHA-256 {sha256}"
                    ));
                    return 0;
                }
                Some(Cause::LostGuard) => {
                    lines.push("  LostGuard · possible charge".into());
                    return 0;
                }
                None => return 0,
            },
        };

        let status = match &capture.status {
            crate::experiment::process::Status::Io(_) => {
                "I/O error · details in private record".into()
            }
            other => other.to_string(),
        };

        lines.push(format!(
            "  {status} · stdout {} B · stderr {} B",
            capture.stdout.len(),
            capture.stderr.len()
        ));
        usize::from(started)
    }
}

#[cfg(test)]
pub(in super::super) fn read(
    home: &Path,
    proposal: &str,
    raw: bool,
    pin: Option<&str>,
) -> Result<String> {
    let mut db = planning::open(home)?;
    let tx = db.transaction()?;
    inspect(&tx, proposal, raw, pin)
}

pub(in super::super) fn inspect(
    db: &Connection,
    proposal: &str,
    raw: bool,
    pin: Option<&str>,
) -> Result<String> {
    let history = History::read(db)?;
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
