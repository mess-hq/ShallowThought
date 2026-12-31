//! Interpret exactly one provider response. A worker freezes new rows.
//! A director can request a worker, stop, or spend an existing prediction.
//! Only a choice with a selection grants the next local pair.

use super::super::research::{Action, Direction, Disposition, Reply, Request};
use super::{
    Choice, Error, Failure, Finding, Incomplete, Proposal, Spec, Stage, Stop, Turn, missing_choice,
    selection,
};
use crate::experiment::evaluate::Contract;

impl Finding {
    pub(in crate::experiment::investigation) fn admit(
        &mut self,
        spec: &Spec,
        contract: &Contract,
        (context, attempt): Turn<'_>,
    ) -> Result<Option<Failure>, Error> {
        let stage = self.pending_research.ok_or_else(missing_choice)?;
        let reply = attempt.verify(context, spec, contract, self)?;

        let Some(done) = &attempt.completion else {
            return Ok(None);
        };
        self.pending_research = None;

        let Some(reply) = reply else {
            return Ok(self.interrupted(stage, &done.disposition));
        };

        let response_id = done.response_id.clone();

        match reply {
            Reply::Worker(proposal) => {
                self.freeze(spec, contract, &attempt.request, response_id, proposal)?;
            }
            Reply::Director(direction) => {
                self.direct(contract, &attempt.request, response_id, direction)?;
            }
        }

        Ok(None)
    }

    fn direct(
        &mut self,
        contract: &Contract,
        request: &Request,
        response_id: String,
        direction: Direction,
    ) -> Result<(), Error> {
        let menu = request.menu().ok_or_else(missing_choice)?;
        let action = direction.action;
        let mut choice = Choice {
            stage: Stage::Direct,
            response_id: response_id.clone(),
            incumbent: None,
            proposal: None,
            direction: Some(direction),
            largest_groups: Default::default(),
            selection: None,
        };

        match action {
            Action::Stop => self.stop_reason = Some(Stop::DirectorStopped),
            Action::AskRival => {
                choice.incumbent = self.survivors.first().cloned();
                self.pending_research = Some(Stage::Rival);
            }
            Action::TestExisting => {
                let decision = selection::choose(&menu.survivors);
                let selected =
                    self.select(contract, &menu.survivors, &decision, Some(response_id))?;
                choice.selection = Some(selected.ok_or_else(missing_choice)?);
                choice.largest_groups = decision.largest_groups;
            }
        }

        self.decisions.push(choice);
        Ok(())
    }

    fn freeze(
        &mut self,
        spec: &Spec,
        contract: &Contract,
        request: &Request,
        response_id: String,
        proposal: Proposal,
    ) -> Result<(), Error> {
        let mut rows = proposal.predictions();

        if rows.is_empty() {
            self.stop_reason = Some(Stop::Abstained);
        } else if let Some((id, row)) = request.frozen_row() {
            // Rebuilt from the incumbent, never supplied by the challenger.
            rows.insert(id, row);
        }

        let decision = selection::choose(&rows);
        let selection = self.select(contract, &rows, &decision, Some(response_id.clone()))?;

        if spec.challenges() {
            // A proposed rival is untested until the next observation.
            // Keep the last tested survivors separate from the new rows.
            self.decisions.push(Choice {
                stage: request.stage(),
                response_id,
                incumbent: self.survivors.first().cloned(),
                proposal: Some(proposal),
                direction: None,
                largest_groups: decision.largest_groups,
                selection,
            });
        } else {
            self.survivors = decision.survivors;
            self.largest_groups = decision.largest_groups;
            self.selection = selection;
            self.proposal = Some(proposal);
        }

        Ok(())
    }

    fn interrupted(&mut self, stage: Stage, disposition: &Disposition) -> Option<Failure> {
        self.stop_reason = Some(match disposition {
            Disposition::Cancelled => Stop::Cancelled,
            Disposition::Expired => Stop::DeadlineExpired,
            Disposition::Invalid { .. } if stage == Stage::Direct => Stop::InvalidDirection,
            Disposition::Invalid { .. } => Stop::InvalidProposal,
            _ if stage == Stage::Direct => Stop::DirectorFailed,
            _ => Stop::WorkerFailed,
        });

        // A verified pair has already tested a selection. A provider that
        // fails afterwards leaves research incomplete, not the result.
        if stage != Stage::Propose
            && let Disposition::Failed(reason) = disposition
        {
            self.incomplete = Some(Incomplete {
                stage,
                reason: *reason,
            });
            return None;
        }

        Some(Failure::Research(disposition.describe()))
    }
}
