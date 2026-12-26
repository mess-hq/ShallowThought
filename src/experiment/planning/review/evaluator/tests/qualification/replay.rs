//! Replay knows only a home and two IDs. It never asks the fixture
//! registry for today's program, contract, controls or execution policy.

use super::*;
use crate::experiment::{
    controls::{Evidence, Execution, Judgment, Ledger, Replay},
    execution::Mode,
};

pub(super) struct Reading {
    pub state: State,
    pub current: bool,
    pub result: Option<Replay>,
}

impl Reading {
    pub fn report(&self) -> String {
        let terms = &self.state.consent.terms;
        let mut text = format!(
            "SIMULATION ONLY · {} · {}\nNo saved source ran. ",
            terms.preparation, terms.id
        );

        if let Some(replay) = &self.result {
            let finding = &replay.findings[0];
            let matched = finding
                .judgments
                .values()
                .filter(|j| **j == Judgment::Matched)
                .count();

            let status = if self.current {
                "Current simulation"
            } else {
                "Historical simulation"
            };

            text.push_str(&format!(
                "{status} · {matched}/{} · {}\n",
                finding.judgments.len(),
                finding.outcome()
            ));
            text.push_str(&controls::render(
                "Simulated reversal",
                replay,
                "offline by both IDs",
            ));
        } else {
            let count = self
                .state
                .intents
                .iter()
                .filter(|i| i.receipt.is_some())
                .count();
            text.push_str(&format!("No verdict · {count} receipts retained\n"));

            if self.state.end == Some(End::Uncertain) {
                text.push_str("Cleanup unknown. The execution slot remains held.\n");
            }
        }

        text
    }
}

pub(super) fn reopen(home: &Path, preparation: &str, id: &str) -> Result<Reading> {
    let mut db = planning::open(home)?;
    let tx = db.transaction()?;
    let state = State::load(&tx, preparation, id)?;
    let terms = &state.consent.terms;
    let review = events::load(&tx, &terms.basis.source.proposal)?;
    let record = review
        .preparation(Some(terms.number.try_into().unwrap_or_default()))
        .ok_or(Failure::Refused("missing preparation"))?;
    let revision = review
        .revision(terms.basis.revision)
        .ok_or(Failure::Refused("plan"))?;
    require(
        record.version == 2
            && record.inputs.binding.as_ref().is_some_and(|binding| {
                binding.plan_content_sha256 == terms.plan_content_sha256
                    && binding.contract_sha256 == terms.contract_sha256
                    && binding.guide_sha256 == terms.guide_sha256
                    && binding.format == terms.format
            }),
        "different author contract",
    )?;
    require(
        record.inputs.id == preparation
            && record.basis == terms.basis
            && record.counted()
            && record.draft.as_ref() == Some(&terms.draft)
            && hash(&revision.plan)? == terms.plan_content_sha256
            && revision.plan.constraints == terms.constraints
            && revision.plan.permissions == terms.permissions,
        "different approval or submission",
    )?;
    let bundle: Option<Vec<u8>> =
        tx.query_row("SELECT bundle FROM simulations WHERE id=?", [id], |row| {
            row.get(0)
        })?;
    let rebuilt = rebuild(&state)?;

    let result = match (&state.end, bundle) {
        (Some(End::Published { bundle_sha256 }), Some(bytes)) => {
            let replay = controls::replay(&bytes, bundle_sha256)?;
            require(
                rebuilt.as_ref() == Some(&bytes)
                    && state
                        .intents
                        .iter()
                        .all(|i| i.receipt.as_ref().is_some_and(|r| !r.late))
                    && replay.rule == terms.rule
                    && replay.suite_sha256 == terms.suite_sha256
                    && replay.plan_sha256 == terms.plan_content_sha256
                    && matches!(&replay.execution, Execution::Linked { revision, pins }
                        if *revision == terms.basis.revision as u64 && pins.mode == Mode::Simulated
                            && **pins == terms.assignment.pins),
                "capture or manifest does not belong to this grant",
            )?;
            Some(replay)
        }
        (Some(End::Published { .. }), None) | (_, Some(_)) => {
            return Err(Failure::Refused("missing or unsolicited bundle"));
        }
        (_, None) => None,
    };

    let current = result.is_some()
        && storage::latest(&tx, preparation)?.as_deref() == Some(id)
        && review.prepared()
        && record.basis.loss(&review).is_none()
        && review
            .preparation(None)
            .is_some_and(|r| r.inputs.id == preparation);
    Ok(Reading {
        state,
        current,
        result,
    })
}

/// Re-submit *only* retained observations in the original assignment order.
/// The first missing receipt ends verification with no whole-suite verdict.
pub(super) fn rebuild(state: &State) -> Result<Option<Vec<u8>>> {
    let evidence = Evidence::from_frozen(&state.manifest)?;
    let terms = &state.consent.terms;
    let (rule, index) = evidence.assignment();
    require(
        rule == terms.rule
            && *index == terms.assignment
            && index.pins.mode == Mode::Simulated
            && matches!(&index.programs[..], [p] if p.source_sha256 == terms.draft.source_sha256),
        "manifest does not match preview",
    )?;
    let mut intents = state.intents.iter();
    let submitted = evidence.submit(&mut Ledger::default(), |request, _| {
        let intent = intents.next().ok_or(Failure::Missing)?;
        require(request.attempt == intent.attempt, "wrong dispatch")?;
        let receipt = intent.receipt.as_ref().ok_or(Failure::Missing)?;
        Ok::<_, Failure>(receipt.raw.as_bytes().to_vec())
    });
    require(intents.next().is_none(), "unexpected receipt")?;

    match submitted {
        Ok((bytes, _)) => Ok(Some(bytes)),
        Err(Failure::Missing) => Ok(None),
        Err(error) => Err(error),
    }
}
