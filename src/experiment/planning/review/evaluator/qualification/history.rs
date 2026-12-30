//! Derive the operator's view on the same read snapshot as plan review.
//! No dispatch, current external catalog, guard or provider is needed.

use rusqlite::Connection;

use super::{
    Result, Review,
    controls::{Judgment, Kind},
    go,
    replay::{self, Reading},
    storage::{self, End, Receipt, State},
};
use crate::experiment::execution::{Mode, Record};

impl Review {
    pub(in super::super) fn qualification_status(&self, number: i64) -> Option<&str> {
        self.preparations
            .qualifications
            .get(&number)?
            .last()?
            .lines()
            .next()
    }

    pub(in crate::experiment::planning) fn read_qualifications(&mut self, db: &Connection) {
        for record in &self.preparations.list {
            if record.draft.is_none() {
                continue;
            }

            let (lines, active) = history(db, self, &record.inputs.id).unwrap_or_else(|_| {
                (vec!["HOLD · Cannot verify qualification history. Starts and cleanup unknown. Preserve the private journal.".to_owned()], None)
            });

            if active.is_some() {
                self.preparations.active_qualification = active;
            }

            if !lines.is_empty() {
                self.preparations
                    .qualifications
                    .insert(record.inputs.number, lines);
            }
        }
    }
}

fn history(
    db: &Connection,
    review: &Review,
    preparation: &str,
) -> Result<(Vec<String>, Option<String>)> {
    let Some(latest) = storage::latest(db, preparation)? else {
        return Ok((Vec::new(), None));
    };
    let mut active = None;

    let mut query = db.prepare("SELECT id FROM simulations WHERE preparation=? ORDER BY rowid")?;
    let mut entries = Vec::new();

    for id in query.query_map([preparation], |r| r.get::<_, String>(0))? {
        let id = id?;
        let state = State::load(db, preparation, &id)?;
        let reading = replay::read(db, review, state)?;

        if id == latest
            && reading.state.end.is_none()
            && reading.state.consent.terms.boundary.is_some()
        {
            active = Some(id);
        }

        entries.push(reading.summary());
    }

    Ok((entries, active))
}

impl Reading {
    fn summary(&self) -> String {
        let state = &self.state;
        let terms = &state.consent.terms;
        let synthetic = terms.assignment.pins.mode == Mode::Simulated;

        let prefix = if synthetic {
            "SYNTHETIC · no real starts · "
        } else {
            ""
        };

        let mut lines = vec![];

        if let Some(result) = &self.result
            && let [finding] = result.findings.as_slice()
        {
            let status = if self.current {
                "Current"
            } else {
                "Historical"
            };

            let matched = finding
                .judgments
                .values()
                .filter(|j| **j == Judgment::Matched)
                .count();
            lines.push(format!(
                "{prefix}{status} · {} · {matched}/{} on these synthetic inputs only",
                finding.outcome(),
                terms.budget.trials
            ));
            let mut unstarted = 0;

            for (i, trial) in terms.assignment.programs[0].runs.iter().enumerate() {
                let judgment = finding.judgments.get(&trial.case);

                if matches!(judgment, Some(Judgment::Unstarted(_))) {
                    unstarted += 1;
                    continue;
                }

                let Some(reason) = judgment.and_then(explain) else {
                    continue;
                };

                let priority = if finding.decisive.as_deref() == Some(&trial.case) {
                    "Decisive · "
                } else {
                    ""
                };

                lines.push(format!("{priority}Trial {} · {reason}", i + 1));
            }

            if unstarted > 0 {
                lines.push(format!(
                    "Build did not succeed · {unstarted} trials unstarted"
                ));
            }
        } else {
            self.unpublished(&mut lines, prefix);
        }

        lines.push(format!(
            "Qualification {} · draft {} · source SHA-256 {}",
            terms.id, terms.number, terms.draft.source_sha256
        ));
        lines.push(accounting(state));

        if let Some(boundary) = &terms.boundary {
            let candidate = &boundary.selection.candidate;
            lines.push(format!(
                "{} · guard SHA-256 {} · {}\n1 source · 0 model calls · 0 project operations · 0 retries",
                terms.target, candidate.executable_sha256, candidate.toolchain
            ));
        }

        if let Some(End::Published { bundle_sha256 }) = &state.end {
            lines.push(format!("Replay · bundle v2 SHA-256 {bundle_sha256}"));
        }

        lines.push(self.next_step().into());
        lines.join("\n")
    }

    fn next_step(&self) -> &'static str {
        let state = &self.state;
        if state.end.is_none() {
            "Slot held · reload evaluator checks for progress. If the owner was lost, preserve the evidence and reconcile before any further work."
        } else if state.held() {
            "Slot held · preserve the private evidence and reconcile ownership. No retry."
        } else if !self.current {
            "No current result. Inspect the current approval and assignment before a new decision."
        } else if !self.all_matched() {
            "Not all checks matched. Type evaluator correct to revise the program, or withdraw before changing the design."
        } else if state.consent.terms.needs_review() {
            "The plan requires evaluator review. Type evaluator review to inspect the tested bytes, then experiment run for a separate preview."
        } else {
            "Evaluator review optional. Type evaluator review to inspect the tested bytes or experiment run for a separate preview."
        }
    }

    fn unpublished(&self, lines: &mut Vec<String>, prefix: &str) {
        let why = match self.state.end {
            Some(End::Retired) => "authority changed",
            Some(End::Expired) => "deadline expired",
            Some(End::Cancelled) => "cancelled",
            Some(End::Lost) => "owner lost",
            Some(End::Rejected { .. }) => "receipt rejected",
            Some(End::InvalidGuard { .. }) => "guard evidence rejected",
            Some(End::Unsent { .. }) => {
                "phase refused before dispatch · zero starts for this phase"
            }
            Some(End::DeliveryLost) => "delivery unconfirmed",
            Some(End::DisposalLost) => "guard exit or disposal unconfirmed",
            Some(End::Uncertain) => "cleanup unknown",
            _ => "unfinished",
        };

        let when = if self.state.end.is_some() {
            "before interruption"
        } else {
            "so far"
        };

        lines.push(format!("{prefix}No published verdict · {why}"));
        for (i, judgment) in &self.partial {
            if let Some(reason) = explain(judgment) {
                let label = if judgment.failed() {
                    "Failed a control"
                } else {
                    "Incomplete"
                };

                lines.push(format!("{label} {when} · trial {i} · {reason}"));
            }
        }
    }
}

fn accounting(state: &State) -> String {
    let count = state.intents.iter().filter(|i| i.receipt.is_some()).count();
    let starts = state
        .intents
        .iter()
        .filter_map(|i| i.progress.as_ref())
        .flat_map(|r| &r.steps)
        .filter(|s| s.executed_sha256.is_some())
        .count();
    let reserved = state.consent.terms.assignment.attempts().count();
    let cleanup = if state.held() { "unsettled" } else { "settled" };

    let risk = if state.pending() && state.end.is_none() {
        " · awaiting receipt, possible additional charge"
    } else if state.pending() {
        " · missing receipt, possible additional charge"
    } else {
        ""
    };

    let mut text = format!(
        "{reserved} reservations · {} intents · {count} receipts · {starts} confirmed starts{risk} · cleanup {cleanup}",
        state.intents.len()
    );

    let mut charged = 0u64;
    let mut wall = 0u64;
    let mut retained = 0usize;
    let mut readings = 0;

    for (i, intent) in state.intents.iter().enumerate() {
        let Some(row) = intent.progress.as_ref() else {
            continue;
        };

        if let Some(last) = row.latest_reading() {
            readings += 1;
            charged = charged.saturating_add(last.usage.cpu_us);
            wall = wall.saturating_add(last.usage.wall_us);
        }

        if i > 0 {
            retained += row.steps.iter().map(|s| s.stdout.len()).sum::<usize>();
        }

        if row.stop.is_some()
            || !row.complete()
            || intent.receipt.is_none()
            || intent.receipt.as_ref().is_some_and(|r| r.late)
        {
            text.push_str(&phase_summary(i, row, intent.receipt.as_ref()));
        }
    }

    if readings > 0 {
        let bound = if state.pending() { " minimum" } else { "" };
        text.push_str(&format!(
            "\nRecorded charges{bound} · CPU {charged} µs · phase wall {wall} µs · {retained} B trial stdout retained"
        ));
    }

    text
}

fn phase_summary(i: usize, row: &go::Row, receipt: Option<&Receipt>) -> String {
    let phase = if i == 0 {
        "Build".into()
    } else {
        format!("Trial {i}")
    };

    let wait = match row.last_exit() {
        Some(go::Exit::Code(n)) => format!("exit {n}"),
        Some(go::Exit::Signal(n)) => format!("signal {n}"),
        None => "wait unconfirmed".into(),
    };

    let stop = row.stop.map_or_else(|| "none".into(), |s| format!("{s:?}"));
    let request = row.output_request.as_ref().is_some_and(|r| r.sent);
    let truncated = row.steps.iter().any(|s| s.truncated);

    let kill = match row.kill_sent {
        Some(true) => "sent",
        Some(false) => "failed",
        None => "none",
    };

    let late = if receipt.is_some_and(|r| r.late) {
        " · late, history only"
    } else {
        ""
    };

    let status = receipt
        .and_then(|r| Record::decode(r.raw.as_bytes()).ok())
        .and_then(|r| serde_json::to_value(r.status).ok())
        .and_then(|s| s.as_str().map(str::to_owned))
        .unwrap_or_else(|| "unconfirmed".into());
    format!(
        "\n{phase} · {wait} · limit or fault {stop} · watchdog stop {kill} · output stop requested {request} · truncated {truncated} · receipt {status}{late}"
    )
}

fn explain(judgment: &Judgment) -> Option<String> {
    Some(match judgment {
        Judgment::Matched | Judgment::Unstarted(_) => return None,
        Judgment::Mismatch(differences) => {
            let first = differences.first()?;

            let label = match first.kind {
                Kind::State => "state mismatch",
                Kind::Quantity => "quantity or unit mismatch",
                Kind::Citation => "state matched, citations differ",
            };

            let missing = first
                .expected
                .observations
                .difference(&first.observed.observations)
                .count();
            let extra = first
                .observed
                .observations
                .difference(&first.expected.observations)
                .count();

            let citations = if missing + extra > 0 {
                format!(" · citations missing {missing}, extra {extra}")
            } else {
                String::new()
            };

            format!("{} · {label}{citations}", first.check)
        }
        Judgment::Rejected(_) => "reply violated the declared format".into(),
        Judgment::Incomplete(_) => "capture incomplete or process unsuccessful".into(),
    })
}
