//! A receipt is a locator. Derive each next step afresh from one inspected
//! snapshot, without implicit watch, repair, disclosure or retry.

use rusqlite::Connection;
use serde_json::json;

use super::super::{
    desktop::Phase,
    head,
    review::Review,
    review::evaluator::qualification::experiment::{
        self, Next, Qualification, Readiness, Settlement,
    },
};
use super::*;
use crate::experiment::session::drafts;

struct Report {
    draft: String,
    revision: i64,
    state: &'static str,
    reason: String,
    next: String,
    experiment: Option<String>,
    evidence: Option<String>,
    unsettled: Option<String>,
    synthetic: bool,
}

impl Report {
    fn new(draft: &str, revision: i64) -> Self {
        Self {
            draft: draft.into(),
            revision,
            state: "preview",
            reason: "No admission recorded. This ID alone grants nothing.".into(),
            next: "Review the original disclosure and check for any outstanding submitter before deciding.".into(),
            experiment: None,
            evidence: None,
            unsettled: None,
            synthetic: false,
        }
    }

    fn set(&mut self, state: &'static str, reason: &str, next: impl Into<String>) {
        self.state = state;
        self.reason = reason.into();
        self.next = next.into();
    }

    fn render(&self, id: &str, json: bool) -> Result<String, Error> {
        file::render(
            &json!({
                "request_id": id, "draft_id": self.draft, "revision": self.revision,
                "state": self.state, "reason": self.reason, "next": self.next,
                "unsettled_id": self.unsettled, "experiment_id": self.experiment,
                "evidence_sha256": self.evidence, "synthetic": self.synthetic
            }),
            json,
        )
    }

    fn planning(
        &mut self,
        db: &Connection,
        home: &Path,
        saved: History,
    ) -> Result<Option<Review>, Error> {
        let id = &saved.record.inputs.id;
        let inspect = format!("tho history {id} request");
        let method = format!("tho history {id} method");

        // Current holds determine the next action independently of the
        // last comparison. Neither can be retired by editing the draft.
        let comparison = self.comparison(db, home, saved.review.as_ref());

        if self.pending(db, home, &saved)? {
            if comparison.is_err() {
                self.reason
                    .push_str(" Cannot verify experiment history. Preserve the journal.");
            }

            return Ok(None);
        }

        if let Some(state) = comparison? {
            self.recorded(id, state);
            return Ok(None);
        }

        if saved.position != head::Position::Current {
            self.set(
                "historical",
                "This request cannot establish a current design.",
                inspect,
            );
            return Ok(None);
        }

        match saved.reading()?.phase {
            Phase::Admitted
            | Phase::Planning
            | Phase::PlanSaved
            | Phase::Changing
            | Phase::Reviewing
            | Phase::Cancelling => self.awaiting_provider(id),
            Phase::Clarification => {
                let next = saved.review.as_ref().map_or(inspect, |_| method);
                self.set(
                    "clarification",
                    "Read the clarification and resolve it before further work.",
                    next,
                );
            }
            Phase::ChangesNeeded | Phase::ReviewMissing => {
                self.set(
                    "review_required",
                    "The design needs revision or a valid methodology review.",
                    method,
                );
            }
            Phase::Supported => {
                let review = saved.review.ok_or_else(|| invalid("no verified plan"))?;
                let readiness = review.experiment_readiness(db)?;
                let eligible = matches!(readiness, Readiness::Eligible);
                self.readiness(id, readiness);
                return Ok(eligible.then_some(review));
            }
            Phase::Uncertain | Phase::Unconfirmed => {
                self.set("unresolved", "Unconfirmed attempt. Do not retry.", inspect);
            }
            Phase::Refused | Phase::Stopped => {
                self.set(
                    "stopped",
                    "Planning stopped. Inspect the recorded attempts and charges.",
                    inspect,
                );
            }
        }

        Ok(None)
    }

    fn readiness(&mut self, id: &str, readiness: Readiness) {
        match readiness {
            Readiness::Unsupported => self.set(
                "unsupported",
                "No reviewed experiment matches this exact design. Do not substitute another plan.",
                format!("tho history {id} plan"),
            ),
            Readiness::Approval => self.set(
                "design_approval_required",
                "A human must accept the current reviewed design in a compatible client.",
                format!("tho history {id} review"),
            ),
            Readiness::Evaluator(reason) => self.set(
                "evaluator_unavailable",
                &reason,
                format!("tho history {id} checks"),
            ),
            Readiness::HumanReview => self.set(
                "evaluator_review_required",
                "A human must review and accept the exact qualified evaluator.",
                format!("tho history {id} source"),
            ),
            Readiness::Eligible => self.set(
                "experiment_grant_required",
                "Preview on the reviewed installation. Execution requires a separate grant.",
                format!("tho experiment {id} --json"),
            ),
        }
    }

    fn comparison(
        &mut self,
        db: &Connection,
        home: &Path,
        review: Option<&Review>,
    ) -> Result<Option<Settlement>, Error> {
        let Some(review) = review else {
            return Ok(None);
        };
        let Some(previous) = review.last_experiment(db, home)? else {
            return Ok(None);
        };
        self.experiment = Some(previous.id);
        self.synthetic = previous.synthetic;
        self.evidence = previous.sha256;
        Ok(Some(previous.state))
    }

    fn pending(&mut self, db: &Connection, home: &Path, saved: &History) -> Result<bool, Error> {
        let id = &saved.record.inputs.id;

        if let Some(held) = saved.unsettled() {
            self.unsettled = Some(held.into());
            self.set(
                "unresolved",
                "Possible disclosure or charge. Do not retry. Only a human can check and account for outstanding calls.",
                format!("tho history {}", self.draft),
            );
            return Ok(true);
        }

        if (saved.record.held() && !saved.offline)
            || saved.review.as_ref().is_some_and(Review::provider_pending)
        {
            self.awaiting_provider(id);
            return Ok(true);
        }

        let Some(review) = &saved.review else {
            return Ok(false);
        };
        let Some(hold) = review.qualification_hold(db, home)? else {
            return Ok(false);
        };

        match hold {
            Qualification::Running => self.set(
                "accepted",
                "Evaluator qualification is in progress. Wait for settlement.",
                format!("tho status {id} --json"),
            ),
            Qualification::Unresolved(held) => {
                self.unsettled = Some(held);
                self.set(
                    "unresolved",
                    "Qualification effects or cleanup are unresolved. Preserve the journal. Do not retry.",
                    format!("tho history {id} checks"),
                );
            }
        }

        Ok(true)
    }

    fn awaiting_provider(&mut self, id: &str) {
        self.set(
            "accepted",
            "Planning or review has not settled.",
            format!("tho status {id} --json"),
        );
    }

    fn recorded(&mut self, id: &str, state: Settlement) {
        let mut next = format!("tho history {id} evidence");

        if let Some(sha) = &self.evidence {
            next.push_str(&format!(" --sha256 {sha}"));
        }

        let (state, reason) = match state {
            Settlement::Unresolved => (
                "unresolved",
                "Experiment effects or cleanup are unresolved. Preserve the journal. Do not retry.",
            ),
            Settlement::Running => (
                "experiment_running",
                "Experiment admitted. Wait for settlement.",
            ),
            Settlement::Historical => (
                "historical",
                "This evidence belongs to an earlier approval or qualification.",
            ),
            Settlement::Complete if self.synthetic => {
                ("complete", "Simulation complete. No real measurements.")
            }
            Settlement::Complete => (
                "complete",
                "Experiment settled. Verify the saved evidence before interpreting it.",
            ),
            Settlement::Stopped => (
                "stopped",
                "Experiment stopped without a complete result. Inspect the recorded charges.",
            ),
        };

        self.set(state, reason, next);
    }
}

pub(super) fn accepted(
    id: &str,
    draft: &str,
    revision: i64,
    comparison: Option<&experiment::Confirmation>,
    json: bool,
) -> Result<String, Error> {
    let mut report = Report::new(draft, revision);

    if let Some(grant) = comparison {
        report.experiment = Some(grant.id().into());
        report.synthetic = grant.synthetic();
    }

    report.set(
        "accepted",
        "The owner recorded the request.",
        format!("tho status {id} --json"),
    );
    report.render(id, json)
}

fn lookup(home: &Path, id: &str) -> Result<(Report, Option<Review>), Error> {
    let mut db = Drafts::new(home.into())
        .inspection()?
        .ok_or_else(|| invalid("no saved questions in this private home"))?;
    let tx = db.transaction()?;

    if let Some(pending) = file::pending(&tx, id)? {
        let mut report = Report::new(&pending.draft, pending.revision);

        if !drafts::read(&tx, &pending.draft)?.is_some_and(|d| d.revision == pending.revision)
            || head::next(&tx, &pending.draft)? != 1
        {
            report.set("stale", "The draft changed.", "Request a fresh preview.");
        }

        return Ok((report, None));
    }

    let saved = History::for_proposal(&tx, home, id)?;
    let mut report = Report::new(saved.draft(), saved.record.inputs.revision);
    let eligible = report.planning(&tx, home, saved)?;
    Ok((report, eligible))
}

pub(crate) fn status(id: &str, json: bool) -> Result<String, Error> {
    lookup(&service::home_path()?, id)?.0.render(id, json)
}

pub(crate) fn experiment(
    id: &str,
    grant: Option<&str>,
    json: bool,
    cancel: &AtomicBool,
) -> Result<String, Error> {
    let home = service::home_path()?;
    let (report, eligible) = lookup(&home, id)?;
    let review = eligible.ok_or_else(|| invalid(&format!("{} {}", report.reason, report.next)))?;

    match experiment::advance(&home, &review, grant)? {
        Next::Disclosed(value) => file::render(&value, json),
        Next::Granted(confirmation) => {
            let receipt = accepted(
                id,
                &report.draft,
                report.revision,
                Some(&confirmation),
                json,
            )?;
            file::dispatch(Task::Experiment(confirmation), id, cancel)?;
            Ok(receipt)
        }
    }
}

#[cfg(test)]
pub(in crate::experiment::planning) fn check_blocked_status(
    home: &Path,
    id: &str,
    state: &str,
) -> serde_json::Value {
    let file = home.join("drafts.sqlite3");
    let before = std::fs::read(&file).unwrap();
    let (report, eligible) = lookup(home, id).unwrap();
    assert!(eligible.is_none());
    let output: serde_json::Value =
        serde_json::from_str(&report.render(id, true).unwrap()).unwrap();
    assert_eq!(output["request_id"], id);
    assert_eq!(output["state"], state);
    assert_eq!(std::fs::read(file).unwrap(), before);
    output
}
