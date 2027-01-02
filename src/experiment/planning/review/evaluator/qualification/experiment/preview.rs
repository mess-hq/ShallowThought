//! The first code records the human's review. A second, independent
//! confirmation freezes the host, trial order, budget and exact predecessor.

use super::*;
use crate::experiment::planning::{
    render::quote,
    review::evaluator::{Part, render::numbered_program},
};
use collector::Collector;
use journal::Entry;

#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "The full disclosure remains available to clients before consent"
    )
)]
pub(in crate::experiment) struct Inspection {
    pub summary: String,
    pub details: String,
    tested: Tested,
}

#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "An independent review of tested bytes precedes any experiment grant"
    )
)]
impl Inspection {
    pub fn open(home: &Path, review: &Review) -> std::result::Result<Self, String> {
        Self::prepare(home, review).map_err(refusal)?.ok_or_else(|| {
            "Already reviewed. See the evidence view for the decision. Execution requires a separate preview.".into()
        })
    }

    fn prepare(home: &Path, review: &Review) -> Result<Option<Self>> {
        let mut db = planning::open(home)?;
        let tx = db.transaction()?;
        let tested = Tested::current(&tx, review)?;
        let current = events::load(&tx, review.id())?;
        ensure(
            Tested::current(&tx, &current)? == tested,
            "tested draft changed",
        )?;

        if History::read(&tx)?.approval(&tested).is_some() {
            return Ok(None);
        }

        let source = tested.source(review)?;

        let status = if tested.needs_review() {
            "Required"
        } else {
            "Voluntary"
        };

        let summary = format!(
            "{status} human review · inspect this complete program\n{}\n{}\n{}\n\
             Check scope, missing inputs, citations and stop behavior. Only the synthetic cases were tested.\n\
             Accept these bytes for this decision only. No experiment, call or start.\n\
             Review the plan, limits and references. A revised design needs a new approval.",
            tested.describe(),
            review.evaluator(None, Part::Summary),
            numbered_program(&source),
        );
        let details = format!(
            "{}\n{}",
            review.show_plan(None),
            review.evaluator(None, Part::References)
        );

        Ok(Some(Self {
            tested,
            summary,
            details,
        }))
    }

    pub fn accept(self, home: &Path) -> std::result::Result<String, String> {
        self.record(home)
            .map_err(|err| with_hold(home, refusal(err)))
    }

    fn record(self, home: &Path) -> Result<String> {
        let mut db = planning::open(home)?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        slot_free(&tx)?;
        let current = events::load(&tx, &self.tested.basis.source.proposal)?;
        let history = History::read(&tx)?;
        ensure(
            Tested::current(&tx, &current)? == self.tested
                && history.approval(&self.tested).is_none(),
            "decision or tested draft changed",
        )?;
        let entry = Entry::Reviewed {
            tested: Box::new(self.tested),
            at_ms: store::now_ms()?,
        };
        history.append(&tx, entry)?;
        tx.commit()?;
        Ok("Human review saved for this tested draft. No experiment authorized.".into())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in super::super::super) struct Terms {
    pub purpose: String,
    pub id: String,
    pub previous: Option<String>,
    pub tested: Tested,
    pub reviewed: Option<String>,
    pub setup: Plan,
    pub order: Vec<(String, String)>,
    pub issued_ms: u64,
    pub issued_tick: u64,
}

impl Terms {
    pub fn derive(
        db: &Connection,
        history: &History,
        review: &Review,
        setup: impl Into<Plan>,
        id: String,
        origin: go::Origin,
    ) -> Result<Self> {
        let tested = Tested::current(db, review)?;
        let reviewed = history.approval(&tested);
        let setup = setup.into();

        let (purpose, order) = match &setup {
            Plan::Profile(_) => ("user-space-pairs-v2", order()),
            Plan::Poll(plan) => (poll::PURPOSE, plan.order()?),
        };

        let terms = Self {
            purpose: purpose.into(),
            id,
            previous: history.tip(),
            tested,
            reviewed,
            setup,
            order,
            issued_ms: origin.issued_ms,
            issued_tick: origin.issued_tick,
        };
        terms.check()?;
        Ok(terms)
    }

    fn check(&self) -> Result<()> {
        ensure(
            !self.tested.needs_review() || self.reviewed.is_some(),
            "this approval requires evaluator review",
        )?;
        self.setup.validate()?;

        let consistent = match &self.setup {
            Plan::Profile(_) => {
                self.tested.poll_plan.is_none()
                    && matches!(
                        self.purpose.as_str(),
                        "user-space-pairs-v1" | "user-space-pairs-v2"
                    )
                    && self.order == order()
            }
            Plan::Poll(plan) => {
                self.tested.poll_plan.as_deref() == Some(super::super::POLL.plan_sha256)
                    && self.purpose == poll::PURPOSE
                    && plan.host_sha256 == self.tested.selection.candidate.instance_sha256
                    && self.order == plan.order()?
            }
        };

        ensure(
            consistent
                && self
                    .id
                    .strip_prefix(self.setup.prefix())
                    .is_some_and(|id| hex(id, 32))
                && self.issued_ms.checked_add(self.setup.total_ms()).is_some(),
            "invalid experiment terms",
        )
    }

    pub fn enough(&self, index: usize, at: u64) -> bool {
        match &self.setup {
            Plan::Profile(_) => true,
            Plan::Poll(_) => self.window_us().saturating_sub(at) >= poll::reservation_us(index),
        }
    }

    pub fn until(&self) -> u64 {
        self.issued_ms.saturating_add(self.setup.total_ms())
    }

    pub fn origin(&self) -> go::Origin {
        go::Origin {
            issued_ms: self.issued_ms,
            issued_tick: self.issued_tick,
        }
    }

    /// The owner and guard must sample the same UTC and boot clocks.
    /// A process-local estimate of UTC could put an intent ahead of exec.
    pub fn elapsed_us(&self, signals: &Signals) -> Option<u64> {
        signals.elapsed_us(self.tested.mode, self.origin())
    }

    pub fn window_us(&self) -> u64 {
        self.setup.total_ms() * 1000
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Confirmation {
    pub(super) terms: Terms,
    pub(super) sha256: String,
}

impl Confirmation {
    pub(in crate::experiment) fn id(&self) -> &str {
        &self.terms.id
    }

    pub(in crate::experiment::planning) fn synthetic(&self) -> bool {
        self.terms.tested.mode == Mode::Simulated
    }

    pub(in crate::experiment::planning) fn qualification_id(&self) -> &str {
        &self.terms.tested.qualification
    }

    pub(in crate::experiment::planning) fn plan_revision(&self) -> usize {
        self.terms.tested.basis.revision
    }

    #[cfg(test)]
    pub(in super::super::super) fn rehash(&mut self) {
        self.sha256 = hash(&self.terms).unwrap();
    }

    pub(super) fn verify(&self) -> Result<()> {
        self.terms.check()?;
        ensure(hash(&self.terms)? == self.sha256, "preview changed")
    }
}

pub(in crate::experiment) struct Preview {
    pub summary: String,
    pub details: String,
    pub(super) compared: bool,
    pub(super) confirmed: Confirmation,
}

impl Preview {
    pub fn open(home: &Path, review: &Review) -> std::result::Result<Self, String> {
        Self::prepare(home, review).map_err(|err| with_hold(home, refusal(err)))
    }

    fn prepare(home: &Path, review: &Review) -> Result<Self> {
        let mut db = planning::open(home)?;
        let tx = db.transaction()?;
        let tested = Tested::current(&tx, review)?;
        ensure(
            !tested.needs_review() || History::read(&tx)?.approval(&tested).is_some(),
            "human review is required for this qualification first",
        )?;
        tx.commit()?;
        let selected = go::reviewed(home).map_err(Failure::Experiment)?;
        ensure(
            selected == tested.selection,
            "the reviewed installation has changed",
        )?;
        crate::experiment::service::qualification_ready(home, &selected.report_sha256)
            .map_err(Failure::Experiment)?;
        let setup = Collector::open(home)?.setup;
        let screen = Self::freeze(home, review, setup, &Signals::system()?)?;
        ensure(
            screen.confirmed.terms.tested == tested,
            "qualification changed during preview",
        )?;
        Ok(screen)
    }

    pub(in super::super::super) fn freeze(
        home: &Path,
        review: &Review,
        setup: impl Into<Plan>,
        signals: &Signals,
    ) -> Result<Self> {
        let mut db = planning::open(home)?;

        if db.is_readonly(rusqlite::MAIN_DB)? {
            return Err(Failure::ReadOnlyJournal);
        }

        let tx = db.transaction()?;
        slot_free(&tx)?;
        let history = History::read(&tx)?;
        let current = events::load(&tx, review.id())?;
        let setup = setup.into();
        let id = format!("{}{}", setup.prefix(), store::random_id(&tx)?);
        let terms = Terms::derive(
            &tx,
            &history,
            &current,
            setup,
            id,
            go::Origin {
                issued_ms: signals.now(),
                issued_tick: go::tick_us(),
            },
        )?;
        ensure(
            Tested::current(&tx, review)? == terms.tested,
            "approval or assignment changed",
        )?;
        let sha256 = hash(&terms)?;
        let inspected = terms.tested.source(review)?;
        let details = format!(
            "{}\n{}\n{}\n",
            review.show_plan(None),
            numbered_program(&inspected),
            quote(&serde_json::to_string_pretty(&terms)?)
        );
        let summary = describe(&terms, &sha256)?;
        let compared = history
            .runs(current.id())
            .any(|(run, _)| run.tested() == &terms.tested);
        Ok(Self {
            summary,
            details,
            compared,
            confirmed: Confirmation { terms, sha256 },
        })
    }

    pub fn confirm(self) -> Confirmation {
        self.confirmed
    }
}

fn order() -> Vec<(String, String)> {
    protocol::ORDER.map(|(w, t)| (w.into(), t.into())).into()
}

fn describe(terms: &Terms, sha: &str) -> Result<String> {
    let candidate = &terms.tested.selection.candidate;
    let review = terms.reviewed.as_deref().unwrap_or("optional · none");

    let setup = match &terms.setup {
        Plan::Profile(setup) => setup,
        Plan::Poll(plan) => {
            return Ok(format!(
                "Experiment {} · shorter polls · SHA-256 {sha}\n{}\nHuman review {review}\n\
                 Owner executable {} · {}\n{}\n{}\n\
                 Whole budget {} ms from preview · expires at {} Unix ms. Cleanup may outlast it.\n\
                 Keep raw captures privately. Review the plan, source, limits and all terms.",
                terms.id,
                terms.tested.describe(),
                candidate.executable_sha256,
                candidate.kernel,
                plan.describe()?,
                quote(&serde_json::to_string_pretty(plan)?),
                plan.total_ms,
                terms.until(),
            ));
        }
    };

    Ok(format!(
        "Experiment {} · one comparison · SHA-256 {sha}\n{}\nHuman review {review}\n\
         Owner executable {} · {}\n\
         Trust this operator collector with your local permissions. No sandbox or CPU/memory limit on project work.\n{}\n\
         4 collector calls at most · tree Sweep then gdu · wide gdu then Sweep · one pair each\n\
         User stacks only · up to {} samples and {} ms per scan · 65536 B per stream\n\
         Stop on scan error, setup drift, missing safeguards or unequal totals. No tuning.\n\
         At most 1 isolated build and 1 evaluation (3 tool starts) · 0 model calls · 0 retries\n\
         Whole budget {} ms from preview · expires at {} Unix ms. Cleanup may outlast it.\n\
         Keep raw captures privately. Review the plan, source, limits and all terms.",
        terms.id,
        terms.tested.describe(),
        candidate.executable_sha256,
        candidate.kernel,
        quote(&serde_json::to_string_pretty(setup)?),
        setup.samples_per_scan,
        setup.scan_ms,
        setup.total_ms,
        terms.until(),
    ))
}
