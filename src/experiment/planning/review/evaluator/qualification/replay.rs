//! Replay knows only a home and two IDs. It never asks the fixture
//! registry for today's program, contract, controls or execution policy.

#[cfg(test)]
use std::path::Path;

use rusqlite::Connection;

use super::{
    Failure, Result, go, hash, require,
    storage::{self, End, Intent, State},
    terms::Terms,
};
use crate::experiment::controls::{self, Evidence, Execution, Ledger, Replay, Request};

pub(in super::super) struct Reading {
    pub state: State,
    pub current: bool,
    pub result: Option<Replay>,
    pub partial: Vec<(usize, controls::Judgment)>,
}

impl Reading {
    pub(super) fn all_matched(&self) -> bool {
        self.result.as_ref().is_some_and(|result| {
            matches!(result.findings.as_slice(), [finding] if finding.judgments.len() == 17
                && finding.judgments.values().all(|j| *j == controls::Judgment::Matched))
        })
    }

    #[cfg(test)]
    pub fn report(&self) -> String {
        let terms = &self.state.consent.terms;
        let mut text = format!(
            "SIMULATION ONLY · {} · {}\nNo saved source ran. ",
            terms.preparation, terms.id
        );

        if let Some(replay) = &self.result
            && let [finding] = replay.findings.as_slice()
        {
            let matched = finding
                .judgments
                .values()
                .filter(|j| **j == controls::Judgment::Matched)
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
                "SIMULATION ONLY",
                replay,
                "offline by both IDs",
            ));

            if let Some(End::Published { bundle_sha256 }) = &self.state.end {
                text.push_str(&format!("Bundle v2       SHA-256 {bundle_sha256}\n"));
            }
        } else {
            let count = self
                .state
                .intents
                .iter()
                .filter(|i| i.receipt.is_some())
                .count();
            text.push_str(&format!("No verdict · {count} receipts retained\n"));

            if self.state.held() {
                let reason = match &self.state.end {
                    Some(End::Uncertain) => "Cleanup unknown",
                    Some(End::Rejected { .. }) => "Rejected reply retained. Effect unresolved",
                    _ if self.state.pending() => "Missing receipt. Effect unresolved",
                    _ => "Work unsettled",
                };

                text.push_str(&format!("{reason}. The execution slot remains held.\n"));
            }
        }

        let reserved = terms.assignment.attempts().count();
        let unused = reserved - self.state.intents.len();
        text.push_str(&format!(
            "Budget          {reserved} reservations · {unused} unused · no retries\n\
             Only the supplied replies were checked. No draft qualified or review waived.\n"
        ));
        text
    }
}

#[cfg(test)]
pub(in super::super) fn reopen(home: &Path, preparation: &str, id: &str) -> Result<Reading> {
    let mut db = super::planning::open(home)?;
    let tx = db.transaction()?;
    let state = State::load(&tx, preparation, id)?;
    let review = super::events::load(&tx, &state.consent.terms.basis.source.proposal)?;
    read(&tx, &review, state)
}

pub(super) fn read(tx: &Connection, review: &super::Review, state: State) -> Result<Reading> {
    let terms = &state.consent.terms;
    let preparation = &terms.preparation;
    let id = terms.id.as_str();
    let number = terms
        .number
        .try_into()
        .map_err(|_| Failure::Refused("invalid preparation number"))?;
    let record = review
        .preparation(Some(number))
        .ok_or(Failure::Refused("missing preparation"))?;
    let revision = review
        .revision(terms.basis.revision)
        .ok_or(Failure::Refused("plan"))?;
    let draft = record
        .evaluator(review)
        .ok_or(Failure::Refused("missing evaluator"))?;
    require(
        terms.matches(record, &draft.source)
            && hash(&revision.plan)? == terms.plan_content_sha256
            && revision.plan.constraints == terms.constraints
            && revision.plan.permissions == terms.permissions
            && storage::predecessor(tx, preparation, id)? == terms.previous,
        "different approval or submission",
    )?;
    let result = state.verified(tx)?;
    let current = result.is_some()
        && (terms.boundary.is_none() || terms.timed())
        && storage::latest(tx, preparation)?.as_deref() == Some(id)
        && review
            .applicability(Some(number))
            .assigned()
            .is_ok_and(|a| Some(&a.id) == terms.assignment_id.as_ref());
    let mut partial = Vec::new();

    if result.is_none() && state.intents.len() > 1 {
        let evidence = Evidence::from_frozen(&state.manifest)?;
        for (i, attempt) in state.intents.iter().enumerate().skip(1) {
            if let Some(receipt) = &attempt.receipt
                && !receipt.late
            {
                partial.push((i, evidence.retained(receipt.raw.as_bytes())?));
            }
        }
    }

    Ok(Reading {
        partial,
        state,
        current,
        result,
    })
}

impl State {
    /// Both cold reads and a subsequent preview must account for the
    /// original observations, even with a readable settlement checksum.
    pub(super) fn verified(&self, db: &Connection) -> Result<Option<Replay>> {
        let terms = &self.consent.terms;
        let bundle: Option<Vec<u8>> = db.query_row(
            "SELECT CASE WHEN length(bundle)<=4194304 THEN bundle END FROM simulations WHERE id=? AND (bundle IS NULL OR length(bundle)<=4194304)",
            [&terms.id],
            |row| row.get(0),
        )?;
        let rebuilt = rebuild(self)?;

        let result = match (&self.end, bundle) {
            (Some(End::Published { bundle_sha256 }), Some(bytes)) => {
                let replay = controls::replay(&bytes, bundle_sha256)?;
                require(
                    rebuilt.as_ref() == Some(&bytes)
                        && self
                            .intents
                            .iter()
                            .all(|i| i.receipt.as_ref().is_some_and(|r| !r.late))
                        && replay.accounts_for(&terms.draft.source_sha256, self.intents.len())
                        && replay.rule == terms.rule
                        && replay.suite_sha256 == terms.suite_sha256
                        && replay.plan_sha256 == terms.plan_content_sha256
                        && matches!(&replay.execution, Execution::Linked { revision, pins }
                        if *revision == terms.basis.revision as u64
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

        Ok(result)
    }
}

/// Re-submit *only* retained observations in the original assignment order.
/// The first missing receipt ends verification with no whole-suite verdict.
pub(super) fn rebuild(state: &State) -> Result<Option<Vec<u8>>> {
    verify(state, None)
}

/// Derive the *next* request from the verified prefix, including the
/// artifact returned by the recorded build. An ID alone is not authority.
pub(super) fn check_next(state: &State, request: Request<'_>) -> Result<()> {
    require(!state.pending(), "missing receipt")?;
    verify(state, Some(request))?;
    Ok(())
}

/// A lost receipt leaves this checkpoint as the only start and charge
/// evidence. Recheck it under the same frozen terms used for the live ACK.
pub(super) fn check_progress(
    terms: &Terms,
    earlier: &[Intent],
    request: Request<'_>,
    row: &go::Row,
) -> Result<()> {
    check_order(earlier, row)?;
    let boundary = terms
        .boundary
        .as_ref()
        .ok_or(Failure::Refused("unexpected guard progress"))?;
    row.verify_progress(
        &boundary.selection.candidate,
        &terms.assignment.pins,
        request,
        go::WINDOW_MS,
    )?;
    Ok(())
}

// A verified execution counts even if the receipt never arrives. Its scratch
// tree and time interval must therefore agree with the entire prefix first.
fn check_order(earlier: &[Intent], row: &go::Row) -> Result<()> {
    let tree = row
        .tree
        .as_deref()
        .ok_or(Failure::Refused("missing scratch identity"))?;
    require(
        tree.starts_with(".tho-") && !tree.contains('/'),
        "invalid scratch identity",
    )?;
    require(
        row.latest_reading()
            .is_none_or(|end| row.since_us.checked_add(end.usage.wall_us).is_some()),
        "invalid elapsed time",
    )?;

    for intent in earlier {
        let previous = intent
            .progress
            .as_deref()
            .ok_or(Failure::Refused("missing guard observations"))?;
        let after = previous
            .final_reading
            .as_ref()
            .ok_or(Failure::Refused("no final reading"))?;
        require(
            intent.receipt.is_some()
                && previous.tree != row.tree
                && previous
                    .since_us
                    .checked_add(after.usage.wall_us)
                    .is_some_and(|end| end <= row.since_us),
            "reused scratch or overlapping phases",
        )?;
    }

    Ok(())
}

fn verify(state: &State, mut proposed: Option<Request<'_>>) -> Result<Option<Vec<u8>>> {
    let evidence = Evidence::from_frozen(&state.manifest)?;
    let terms = &state.consent.terms;
    require(terms.covers(&evidence)?, "manifest does not match preview")?;
    let mut intents = state.intents.iter().enumerate();
    let submitted = evidence.submit(&mut Ledger::default(), |request, _| {
        let Some((index, intent)) = intents.next() else {
            if let Some(next) = proposed.take() {
                require(request == next, "wrong execution request")?;
            }

            return Err(Failure::Missing);
        };
        require(request.attempt == intent.attempt, "wrong dispatch")?;
        let earlier = &state.intents[..index];

        if intent.receipt.is_none()
            && let Some(row) = &intent.progress
        {
            check_progress(terms, earlier, request, row)?;
        }

        let receipt = intent.receipt.as_ref().ok_or(Failure::Missing)?;

        if let Some(boundary) = &terms.boundary {
            let progress = intent
                .progress
                .as_deref()
                .ok_or(Failure::Refused("missing guard observations"))?;
            let pins = &terms.assignment.pins;
            check_order(earlier, progress)?;
            let verified = progress.record(&boundary.selection.candidate, pins, request)?;
            require(
                verified == receipt.raw.as_bytes(),
                "different guard receipt",
            )?;
        }

        Ok::<_, Failure>(receipt.raw.as_bytes().to_vec())
    });
    require(intents.next().is_none(), "unexpected receipt")?;
    require(proposed.is_none(), "no assigned work left")?;

    match submitted {
        Ok((bytes, _)) => Ok(Some(bytes)),
        Err(Failure::Missing) => Ok(None),
        Err(error) => Err(error),
    }
}
