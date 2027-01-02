//! A receipt is a locator. Derive each next step afresh from one inspected
//! snapshot, without implicit watch, repair, disclosure or retry.

mod steps;

use rusqlite::Connection;
use serde_json::json;

use super::super::{
    desktop::Phase,
    head,
    review::{
        Review,
        evaluator::qualification::experiment::{
            self, Comparison, Next, Qualification, Readiness, Settlement,
        },
        progress::Providers,
    },
};
use super::*;
use crate::experiment::session::drafts;
use steps::Status;

struct Report {
    draft: String,
    revision: i64,
    plan_revision: Option<usize>,
    status: Status,
    job: Option<String>,
    unsettled: Option<String>,
    history_problem: Option<&'static str>,
    providers: Option<Providers>,
    qualification: Option<Qualification>,
    comparison: Option<Comparison>,
}

impl Report {
    fn new(draft: &str, revision: i64) -> Self {
        Self {
            draft: draft.into(),
            revision,
            plan_revision: None,
            status: Status::preview(),
            job: None,
            unsettled: None,
            history_problem: None,
            providers: None,
            qualification: None,
            comparison: None,
        }
    }

    fn render(&self, id: &str, json: bool) -> Result<String, Error> {
        let previous = self.comparison.as_ref();
        self.status.step.render(
            "status",
            json!({
                "request_id": id, "draft_id": self.draft, "revision": self.revision,
                "plan_revision": self.plan_revision, "job_id": self.job,
                "state": self.status.state, "reason": self.status.reason, "next": self.status.next,
                "unsettled_id": self.unsettled, "history_problem": self.history_problem,
                "qualification_id": self.qualification.as_ref().map(|q| &q.id),
                "experiment_id": previous.map(|c| &c.id),
                "evidence_sha256": previous.and_then(|c| c.sha256.as_ref()),
                "synthetic": previous.is_some_and(|c| c.synthetic),
                "providers": self.providers, "qualification": self.qualification,
                "comparison": previous,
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
        self.providers = saved.providers();
        self.plan_revision = saved.review.as_ref().map(Review::number);

        // A damaged experiment must not suppress a verified outstanding
        // provider call. Conversely, a hold never discards an intact pin.
        let comparison = saved
            .review
            .as_ref()
            .map_or(Ok(None), |r| r.last_experiment(db, home));
        let qualification = saved
            .review
            .as_ref()
            .map_or(Ok(None), |r| r.last_qualification(db, home));
        let damaged = comparison.is_err()
            || qualification.is_err()
            || self.providers.is_none()
            || matches!(&qualification, Ok(Some(q)) if q.details.is_none());
        self.comparison = comparison.ok().flatten();
        self.qualification = qualification.ok().flatten();

        let pending = self.pending(&saved);

        if pending && damaged {
            self.history_problem = Some("history_unverified");
            self.status
                .reason
                .push_str(" Cannot verify all history. Preserve the journal.");
        }

        if pending {
            return Ok(None);
        }

        if damaged {
            return Err(Problem::refusal(
                "history_unverified",
                "journal",
                "Cannot verify the request history. Preserve the journal.",
            ));
        }

        // A superseded binding remains verifiable. It cannot hide a newer
        // qualification, satisfy its review, or invite another run under Q1.
        if let Some(last) = &self.comparison
            && (!last.historical || saved.position != head::Position::Current)
        {
            self.job = Some(last.id.clone());
            self.status = Status::recorded(id, last);
            return Ok(None);
        }

        if saved.position != head::Position::Current {
            self.status = Status::historical(id);
            return Ok(None);
        }

        let phase = saved.reading()?.phase;

        if phase == Phase::Supported {
            let review = saved.review.ok_or_else(|| invalid("no verified plan"))?;
            let readiness = review.experiment_readiness(db, home)?;
            let eligible = matches!(readiness, Readiness::Eligible);

            self.job = match readiness {
                Readiness::PreparationStopped(_) => self
                    .providers
                    .as_ref()
                    .and_then(|p| p.preparation_id.clone()),
                Readiness::Evaluator(_) | Readiness::HumanReview | Readiness::Eligible => {
                    self.qualification.as_ref().map(|q| q.id.clone())
                }
                _ => None,
            };

            self.status = Status::readiness(id, readiness, self.qualification.as_ref());
            return Ok(eligible.then_some(review));
        }

        self.status = Status::planning(&saved, phase);
        Ok(None)
    }

    fn pending(&mut self, saved: &History) -> bool {
        let id = &saved.record.inputs.id;

        if let Some(held) = saved.unsettled() {
            self.job = Some(held.into());
            self.unsettled = self.job.clone();
            self.status = Status::lost_provider(&self.draft);
            return true;
        }

        if (saved.record.held() && !saved.offline)
            || saved.review.as_ref().is_some_and(Review::provider_pending)
        {
            self.job = self
                .providers
                .as_ref()
                .and_then(|p| p.held.as_ref().map(|job| job.id.clone()))
                .or_else(|| saved.cancellable().map(str::to_owned))
                .or_else(|| saved.record.held().then(|| id.clone()));
            let admitted = saved.record.held() && saved.record.attempts.is_empty();
            self.status = Status::provider(id, admitted);
            return true;
        }

        if let Some(q) = &self.qualification
            && matches!(q.execution, Settlement::Running | Settlement::Unresolved)
        {
            self.job = Some(q.id.clone());
            let lost = q.execution == Settlement::Unresolved;
            self.unsettled = lost.then(|| q.id.clone());
            self.status = Status::qualifying(id, lost);
            return true;
        }

        if let Some(last) = &self.comparison
            && matches!(last.execution, Settlement::Running | Settlement::Unresolved)
        {
            self.job = Some(last.id.clone());
            self.unsettled = (last.execution == Settlement::Unresolved).then(|| last.id.clone());
            self.status = Status::recorded(id, last);
            return true;
        }

        false
    }
}

pub(super) fn accepted(
    id: &str,
    draft: &str,
    revision: i64,
    comparison: Option<&experiment::Confirmation>,
    json: bool,
) -> Result<String, Error> {
    let experiment = comparison.map(|grant| grant.id());
    Step::new("accepted", "owner_accepted", Action::Wait).render(
        "receipt",
        json!({
            "request_id": id, "draft_id": draft, "revision": revision,
            "state": "accepted", "reason": "The owner recorded the request.",
            "next": format!("tho status {id} --json"),
            "job_id": experiment.unwrap_or(id),
            "plan_revision": comparison.map(|grant| grant.plan_revision()),
            "qualification_id": comparison.map(|grant| grant.qualification_id()),
            "experiment_id": experiment, "unsettled_id": null, "history_problem": null,
            "providers": null, "qualification": null, "comparison": null,
            "evidence_sha256": null, "synthetic": comparison.is_some_and(|grant| grant.synthetic()),
        }),
        json,
    )
}

fn lookup(home: &Path, id: &str) -> Result<(Report, Option<Review>), Error> {
    let mut db = Drafts::new(home.into())
        .inspection()?
        .ok_or_else(Problem::missing)?;
    let tx = db.transaction()?;

    if let Some(pending) = file::pending(&tx, id)? {
        let mut report = Report::new(&pending.draft, pending.revision);

        if !drafts::read(&tx, &pending.draft)?.is_some_and(|d| d.revision == pending.revision)
            || head::next(&tx, &pending.draft)? != 1
        {
            report.status = Status::stale();
        }

        return Ok((report, None));
    }

    if !file::admitted(&tx, id)? {
        return Err(Problem::missing());
    }

    let saved = History::for_question(&tx, home, id)?;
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
    let review = eligible.ok_or_else(|| {
        let status = report.status;

        // Only status carries a complete snapshot. Preserve a verified
        // competing draft locator when that is the recovery target.
        let action = match status.step.action {
            Action::Reconcile("draft") if status.step.blocking_draft_id.is_some() => {
                status.step.action
            }
            Action::Reconcile(_) => Action::Reconcile("status"),
            _ => Action::Inspect("status"),
        };

        let step = Step {
            action,
            ..status.step
        };
        Problem::report(step, format!("{} {}", status.reason, status.next))
    })?;

    match experiment::advance(&home, &review, grant)? {
        Next::Disclosed(value) => {
            Step::awaiting_approval("experiment_grant_required", "experiment_grant")
                .render("preview", value, json)
        }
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
pub(in crate::experiment::planning) fn check_provider_successor(home: &Path, id: &str, job: &str) {
    service::before_recovery(home, |_| {
        let held = check_blocked_status(home, id, "unresolved");
        assert_eq!(held["phase"], "delivery_unknown");
        assert_eq!(held["reason_code"], "provider_unsettled");
        assert_eq!(held["job_id"], job);
        assert_eq!(held["unsettled_id"], job);
        assert_eq!(held["action"]["kind"], "reconcile");
        assert_eq!(held["action"]["actor"], "human");
        assert_eq!(held["providers"]["held"]["id"], job);
        let total = &held["providers"]["total"];
        assert_eq!(total["attempts"], total["receipts"].as_u64().unwrap() + 1);
        assert!(total["estimated_cost_usd"].is_null());
    });
}

#[cfg(test)]
pub(in crate::experiment::planning) fn check_blocked_status(
    home: &Path,
    id: &str,
    state: &str,
) -> serde_json::Value {
    check_status(home, id, state, false)
}

#[cfg(test)]
pub(in crate::experiment::planning) fn check_status(
    home: &Path,
    id: &str,
    state: &str,
    ready: bool,
) -> serde_json::Value {
    let file = home.join("drafts.sqlite3");
    let before = std::fs::read(&file).unwrap();
    let (report, eligible) = lookup(home, id).unwrap();
    assert_eq!(eligible.is_some(), ready);
    let output: serde_json::Value =
        serde_json::from_str(&report.render(id, true).unwrap()).unwrap();
    assert_eq!(output["request_id"], id);
    assert_eq!(output["state"], state);
    assert_eq!(std::fs::read(file).unwrap(), before);
    output
}
