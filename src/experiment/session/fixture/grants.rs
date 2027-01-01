//! Only an explicit commit consumes a preview. The owner checks each
//! submission against the then-current journal, approval and settings.

use std::sync::atomic::AtomicBool;

use super::super::library;
use super::{Client, Error, Role, Roster, invalid, service};
use super::{local, settings};
use crate::experiment::{
    definition::agents::{DraftSettings, Setup},
    planning::{
        self, Task,
        review::{
            self, Choice,
            decision::Confirmation,
            evaluator::{self, Action, Part, qualification},
            perspectives,
        },
    },
    process,
};

pub(super) enum Offer {
    Propose(Box<planning::Preview>),
    Discuss(Box<review::Preview>),
    Round(Box<perspectives::Preview>),
    Prepare(Box<evaluator::Preview>),
    Decision(Box<Confirmation>),
    Edit(Box<local::Change>),
    Copy(Box<library::Preview>),
    Preferences(Box<settings::Change>),
    Setup(Box<Setup>),
}

impl Offer {
    pub(super) fn inspect(&self) -> Result<String, Error> {
        match self {
            Self::Propose(p) => Ok(p.inspect()),
            Self::Discuss(p) => p.inspect(),
            Self::Round(p) => p.inspect(),
            Self::Prepare(p) => p.inspect(),
            _ => Err(invalid("no request payload")),
        }
    }

    pub(super) fn commit(self, client: &mut Client) -> Result<String, Error> {
        let task = match self {
            Self::Propose(p) => Task::Propose(Box::new(p.grant()?)),
            Self::Discuss(p) => Task::Review(Box::new(p.grant()?)),
            Self::Round(p) => Task::Perspectives(Box::new(p.grant()?)),
            Self::Prepare(p) => Task::Prepare(Box::new(p.grant()?)),
            Self::Decision(p) => {
                let prior = client
                    .review()
                    .handoff()
                    .ok()
                    .map(|a| a.decision.id.clone());
                let id = p.commit(&client.home)?;
                client.refresh()?;
                let saved = client.review();
                let retired = prior
                    .and_then(|d| saved.retired_work(&d))
                    .unwrap_or_default();
                return Ok(format!("{id}\n{retired}\n{}", saved.open_plan()));
            }
            Self::Edit(change) => return change.save(client),
            Self::Copy(copy) => return Ok(copy.save()?.display().to_string()),
            Self::Preferences(change) => return change.save(client),
            Self::Setup(setup) => return Ok(setup.save()?.to_string()),
        };
        let id = task.id().to_owned();
        service::plan(task, &AtomicBool::new(false))?;
        Ok(id)
    }
}

impl Client {
    pub(super) fn offer(&mut self, offer: Offer) -> Result<String, Error> {
        let text = match &offer {
            Offer::Propose(p) => p.summary(),
            Offer::Discuss(p) => p.summary(),
            Offer::Round(p) => p.summary(),
            Offer::Prepare(p) => p.summary(),
            Offer::Decision(p) => self.review().decision_prompt(p),
            Offer::Edit(change) => change.describe(),
            Offer::Copy(copy) => copy.definition.clone(),
            Offer::Preferences(change) => change.describe(),
            Offer::Setup(setup) => setup.changes().join("\n"),
        };
        self.offer = Some(offer);
        Ok(text)
    }

    pub(super) fn propose(&mut self, inventory: bool) -> Result<String, Error> {
        let draft = self.draft();
        let db = self.drafts.history()?.unwrap();

        if let Some(reason) =
            DraftSettings::unequipped(&self.home, &db, &draft.id, &process::search_path())
        {
            return Err(invalid(reason));
        }

        if self.drafts.load(&draft.id)? != *draft {
            return Err(invalid("draft revision changed"));
        }

        let preview = planning::Preview::prepare(draft, &self.home, inventory)?;
        self.offer(Offer::Propose(Box::new(preview)))
    }

    pub(super) fn discuss(&mut self, role: Role, message: &str) -> Result<String, Error> {
        self.review().check_turn(role)?;
        let p = review::Preview::prepare(self.review(), &self.home, role, message)?;
        self.offer(Offer::Discuss(Box::new(p)))
    }

    pub(super) fn decide(&mut self, withdraw: bool, flag: bool) -> Result<String, Error> {
        let choice = if withdraw {
            Choice::Withdraw
        } else {
            Choice::Approve
        };
        let confirmation = self.review().confirm(choice, flag)?;
        self.offer(Offer::Decision(Box::new(confirmation)))
    }

    pub(super) fn roster(&mut self) -> Result<String, Error> {
        self.review().check_round()?;
        self.roster = Roster::load(&self.home, self.review().draft())?;
        self.roster
            .as_ref()
            .map(Roster::prompt)
            .ok_or_else(|| invalid("no research pool"))
    }

    pub(super) fn perspectives(&mut self, question: &str, agents: &str) -> Result<String, Error> {
        let roster = self.roster.as_ref().unwrap();

        if let Some(changes) = roster.moved(&self.home)? {
            return Err(invalid(changes));
        }

        let names = roster.choose(agents)?;
        let roster = self.roster.take().unwrap();
        let p =
            perspectives::Preview::prepare(self.review(), &self.home, question, roster, &names)?;
        self.offer(Offer::Round(Box::new(p)))
    }

    pub(super) fn prepare(&mut self, correction: Option<&str>) -> Result<String, Error> {
        self.refresh()?;
        let review = self.review();

        let p = if let Some(text) = correction {
            review.correction_parent()?;
            evaluator::Preview::correct(review, &self.home, text)?
        } else {
            review.check_prepare()?;
            evaluator::Preview::prepare(review, &self.home)?
        };

        self.offer(Offer::Prepare(Box::new(p)))
    }

    pub(super) fn checks(&mut self, redesign: bool) -> Result<String, Error> {
        self.refresh()?;
        let review = self.review();

        match review.checks_action(redesign)? {
            Action::Read => Ok(review.evaluator(None, Part::Checks)),
            Action::Ordinary => self.prepare(None),
            Action::Preview(stage) => {
                let p = evaluator::Preview::checks(review, &self.home, stage)?;
                self.offer(Offer::Prepare(Box::new(p)))
            }
        }
    }

    pub(super) fn validate(&mut self, recipient: Option<&str>) -> Result<String, Error> {
        self.refresh()?;
        let review = self.review();
        let Some(p) = evaluator::Preview::validation(review, &self.home, recipient)? else {
            return Ok(review.evaluator(None, Part::Checks));
        };

        self.offer(Offer::Prepare(Box::new(p)))
    }

    pub(super) fn assign(&mut self) -> Result<String, Error> {
        // Capture the assignment target before the reload.
        let result = self.review().assign_checks(&self.home);
        self.refresh()?;
        Ok(self.review().evaluator(Some(result?), Part::Checks))
    }

    pub(super) fn experiment(&mut self, inspect: bool) -> Result<String, Error> {
        use qualification::experiment;
        self.refresh()?;

        if inspect {
            let view = experiment::Inspection::open(&self.home, self.review()).map_err(invalid)?;
            Ok(format!("{}\n{}", view.summary, view.details))
        } else {
            let view = experiment::Preview::open(&self.home, self.review()).map_err(invalid)?;
            Ok(format!("{}\n{}", view.summary, view.details))
        }
    }

    pub(super) fn qualification(&mut self) -> Result<String, Error> {
        self.refresh()?;
        let view = qualification::Preview::open(&self.home, self.review()).map_err(invalid)?;
        // These exercises can inspect but can never grant a qualification.
        Ok(format!("{}\n{}", view.summary, view.inspection))
    }
}
