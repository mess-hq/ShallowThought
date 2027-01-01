//! Preview the counted draft. Inspection has no authority and reveals
//! neither case labels nor the withheld mapping.

use std::path::Path;

use super::super::render::grouped;
use super::{
    Association, Confirmation, Failure, Obstacle, POLL, Policy, Result, Review, Signals, go, hash,
    require, terms::Terms,
};
use crate::experiment::{
    escape::{diagnostic, displayed},
    execution::{Limits, Mode},
    session::Drafts,
};

pub(in crate::experiment) struct Preview {
    pub summary: String,
    pub inspection: String,
    confirmed: Confirmation,
}

impl Preview {
    pub fn open(home: &Path, review: &Review) -> std::result::Result<Self, String> {
        #[cfg(test)]
        crate::experiment::tests::checkpoint("qualification-discovery");
        Self::check(home, review, go::reviewed)
            .map_err(|why| super::experiment::with_hold(home, why))
    }

    pub(in super::super) fn check(
        home: &Path,
        review: &Review,
        available: super::Installation,
    ) -> std::result::Result<Self, String> {
        let assessment = review.applicability(None);

        let refused = |why: Obstacle| {
            let next = match why {
                Obstacle::Unassigned => "A local assignment is required to bind this draft.",
                _ => "The checks view shows the saved decision.",
            };

            format!("Blocked · {why}. {next}\nNo grant · 0 starts")
        };

        let saved = assessment.assigned().map_err(refused)?;
        let record = assessment
            .record
            .ok_or_else(|| refused(Obstacle::Missing))?;

        if !saved.entry.identity.executable() {
            return Err(refused(Obstacle::Unsupported));
        }

        let policy = go::Policy::proposed();
        let count = saved.entry.checks.cases.len();
        let bytes = saved
            .entry
            .reply_bytes
            .ok_or_else(|| refused(Obstacle::Sizing))?;
        let summary = work(
            &saved.entry.identity.name,
            record.inputs.number,
            review.qualification_status(record.inputs.number),
            count,
            saved.entry.identity.checks,
            bytes,
            policy.run.stdout_bytes.get(),
        );
        let blocked = |why: &str| format!("Blocked · {why}\n{summary}\nNo grant · 0 starts");
        let selection = available(home).map_err(|why| {
            let mut reason = blocked(why);

            if !home.join("go-boundary-v1/report.json").is_file() {
                reason.push_str(
                    "\nNo reviewed boundary report in this private home. Keep execution on hold.",
                );
            }

            reason
        })?;
        crate::experiment::service::qualification_ready(home, &selection.report_sha256)
            .map_err(blocked)?;
        let signals = Signals::system().map_err(|_| blocked("Clock unavailable"))?;
        let policy = Policy::installed(home, signals.now(), go::tick_us(), selection, available)
            .map_err(|_| blocked("Cannot verify the selected Linux ARM64 boundary"))?;
        Self::prepare(home, review, policy, &signals).map_err(|err| {
            match err {
                Failure::Blocked(why) => refused(why),
                Failure::ReadOnlyJournal => blocked(&err.to_string()),
                _ => blocked("Cannot confirm current authority, free slot or earlier settlement. See the checks view"),
            }
        })
    }

    pub(in super::super) fn prepare(
        home: &Path,
        review: &Review,
        policy: Policy,
        signals: &Signals,
    ) -> Result<Self> {
        let assigned = review.applicability(None).assigned()?;
        let record = review.preparation(None).ok_or(Obstacle::Missing)?;
        let host = Association::bound(review.id(), &record.inputs.id, policy);
        let drafts = Drafts::new(home.into());
        let mut db = drafts.inspection()?.ok_or(Failure::Missing)?;

        if !drafts.can_update()? {
            return Err(Failure::ReadOnlyJournal);
        }

        let (terms, current) = host.snapshot(&mut db, signals)?;
        require(
            terms.assignment_id.as_ref() == Some(&assigned.id),
            "assignment changed",
        )?;
        let source = host.source(&current, &terms.draft.source_sha256)?;
        let sha = hash(&terms)?;
        let summary = describe(&terms, assigned.entry.identity.checks, &current)?;
        let inspection = inspect(&terms, &source, &sha)?;
        Ok(Self {
            summary,
            inspection,
            confirmed: Confirmation::confirmed(terms, sha),
        })
    }

    /// Inspection by the scripted client can never issue a grant.
    pub fn discard(self) -> String {
        drop(self.confirmed);
        format!(
            "{}\n{}\nPreview discarded · No grant · 0 starts",
            self.summary, self.inspection
        )
    }

    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "Only a consenting client can submit a qualification"
        )
    )]
    pub fn confirm(self) -> Confirmation {
        self.confirmed
    }
}

fn work(
    name: &str,
    number: i64,
    previous: Option<&str>,
    cases: usize,
    checks: usize,
    bytes: u64,
    available: u64,
) -> String {
    let status = previous.unwrap_or("Behavior unchecked");
    format!(
        "Draft {number} · {name} · {status}\n\
         Assigned    {cases} synthetic cases · {checks} public checks · quantities_v1\n\
         Work        1 build, up to {cases} fresh trials · up to {} workload starts\n\
         Output      {} B required · {} B available per trial\n\
         Scope       0 model calls · 0 project operations · 0 retries",
        cases + 2,
        grouped(bytes),
        grouped(available)
    )
}

fn describe(terms: &Terms, checks: usize, review: &Review) -> Result<String> {
    let output = terms.budget.stdout.as_ref().ok_or(Obstacle::Sizing)?;
    let pins = &terms.assignment.pins;
    let budget = &terms.budget;
    let details = work(
        if terms.plan_content_sha256 == POLL.plan_sha256 {
            POLL.name
        } else {
            super::SWEEP.name
        },
        terms.number,
        review.qualification_status(terms.number),
        budget.trials,
        checks,
        output.required,
        output.effective,
    );

    let review = if terms.needs_review() {
        "required before use"
    } else {
        "optional"
    };

    let label = if pins.mode == Mode::Simulated {
        "SYNTHETIC · no workload starts\n"
    } else {
        ""
    };

    Ok(format!(
        "{label}{details}\n\
        Submission  {} · SHA-256 {}\nSource      SHA-256 {}\n\
        Target      {} · {}\n\
        Approval    plan v{} · {} · evaluator review {review}\n\
        Constraints {}\nPermissions still required  {}\n\
        Build       {}\nEach trial  {}\n\
        Isolation   1 process at a time · up to 32 tasks including threads · no network or project files\n\
        Stdout      {} B maximum across trials · {} B spare per trial · no borrowing\n\
        Deadline    {} Unix ms · 12 minutes from preview, including confirmation\n\
        Preview ID  {}",
        terms.preparation,
        terms.draft.submission_sha256,
        terms.draft.source_sha256,
        terms.target,
        pins.runner,
        terms.basis.revision,
        terms.basis.decision,
        diagnostic(&terms.constraints, usize::MAX),
        diagnostic(&terms.permissions, usize::MAX),
        limits(pins.build),
        limits(pins.run),
        grouped(output.maximum),
        grouped(output.effective - output.required),
        budget.deadline_ms,
        terms.id
    ))
}

fn limits(p: Limits) -> String {
    format!(
        "{} ms CPU · {} s wall · {} MiB RAM · {} KiB scratch · {} B stdout · {} B stderr",
        grouped(p.cpu_ms.get()),
        p.wall_ms.get() / 1000,
        p.memory_bytes.get() >> 20,
        p.scratch_bytes.get() >> 10,
        grouped(p.stdout_bytes.get()),
        grouped(p.stderr_bytes.get())
    )
}

fn inspect(terms: &Terms, source: &str, sha: &str) -> Result<String> {
    // The commitment includes the private mapping. Show the attempts
    // without attaching any case name, expected digest or answer to them.
    let mut view = serde_json::to_value(terms)?;
    view["assignment"] = serde_json::json!({
        "pins":terms.assignment.pins,
        "attempts":terms.assignment.attempts().collect::<Vec<_>>()
    });
    let source = serde_json::to_string(source)?;
    Ok(displayed(&format!(
        "Frozen terms · SHA-256 {sha} · private mapping committed by manifest SHA-256\n{}\nExact Go source (JSON string, including final newline if present)\n{source}\n",
        serde_json::to_string_pretty(&view)?
    )))
}
