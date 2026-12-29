//! Prepare a draft alone or design an interface and request separate
//! authors. Each preview names the exact calls one fresh code authorizes.

use std::io::Write;

use super::{CARET, Runs, Session, Source, Step, problem, review::Response, service};
use crate::experiment::{
    definition::agents::Need,
    planning::{
        Task,
        review::{
            Review,
            evaluator::{Action, Part, Preview, Stage, qualification},
        },
    },
};

const CANCELLED: &str = "Cancelled. No request sent.";
const UNAVAILABLE: &str = "Evaluator preparation unavailable";
const USAGE: &str = "Use evaluator, optionally with a number and one of checks, contract, controls, blind, validation, source, refs or history.";

impl<S: Source, W: Write, R: Runs> Session<'_, S, W, R> {
    pub(super) fn qualify(&mut self, review: &Review) -> Step<String> {
        let preview = match qualification::Preview::open(&self.library.home, review) {
            Ok(preview) => preview,
            Err(reason) => return Ok(reason),
        };

        let Some(confirmed) = self.confirm_qualification(preview)? else {
            return Ok("Cancelled. No grant or starts.".into());
        };
        let request = Task::Qualify(Box::new(confirmed));
        Ok(match service::plan(request, self.cancel) {
            Ok(()) => "Qualification admitted. You can close this terminal. Type evaluator checks for progress or reopen later.".into(),
            Err(_) => "Admission unconfirmed. Reopen evaluator checks for charges and cleanup before any further decision. No automatic retry.".into(),
        })
    }

    pub(super) fn confirm_qualification(
        &mut self,
        preview: qualification::Preview,
    ) -> Step<Option<qualification::Confirmation>> {
        loop {
            match self.review_code(&preview.summary, "allow this one qualification")? {
                Response::Confirm => return Ok(Some(preview.confirm())),
                Response::Inspect => self.show(&preview.inspection)?,
                _ => return Ok(None),
            }
        }
    }

    pub(super) fn prepare(&mut self, review: &Review) -> Step<String> {
        if let Err(error) = review.check_prepare() {
            return Ok(problem(UNAVAILABLE, &error));
        }

        self.prepare_stage(review, None)
    }

    pub(super) fn prepare_checks(&mut self, review: &Review, redesign: bool) -> Step<String> {
        match review.checks_action(redesign) {
            Ok(Action::Read) => Ok(review.evaluator(None, Part::Checks)),
            Ok(Action::Ordinary) => self.prepare(review),
            Ok(Action::Preview(stage)) => self.prepare_stage(review, Some(stage)),
            Err(error) => Ok(problem(UNAVAILABLE, &error)),
        }
    }

    pub(super) fn assign_checks(&self, review: &mut Review) -> String {
        let assigned = review.assign_checks(&self.library.home);

        match Review::load(&self.library.home, review.id()) {
            Ok(saved) => *review = saved,
            Err(error) => return problem("Check the assignment in saved history", &error),
        }

        match assigned {
            Ok(n) => review.evaluator(Some(n), Part::Checks),
            Err(error) => format!(
                "{}\n{}",
                problem("Assignment unavailable", &error),
                review.evaluator(None, Part::Checks)
            ),
        }
    }

    pub(super) fn validate_checks(&mut self, review: &Review) -> Step<String> {
        let mut choice = None;

        loop {
            let preview = match Preview::validation(review, &self.library.home, choice.as_deref()) {
                Ok(Some(preview)) => preview,
                Ok(None) => return Ok(review.evaluator(None, Part::Checks)),
                Err(error) => return Ok(problem("Control review unavailable", &error)),
            };

            match self.permit(&preview, Some(Stage::Validate))? {
                Response::Confirm => return self.hand_over(preview, Some(Stage::Validate)),
                Response::Agents => {
                    let mut prompt =
                        "Choose one independent reviewer for this call only.".to_owned();
                    let reviewers = preview.reviewers();

                    for (i, (name, description)) in reviewers.iter().enumerate() {
                        prompt.push_str(&format!("\n[{}] {name} · {description}", i + 1));
                    }

                    prompt.push_str("\n[Enter] Cancel");
                    let answer = self.ask(&prompt, CARET)?;
                    let name = answer.trim();
                    let selected = name
                        .parse::<usize>()
                        .ok()
                        .and_then(|n| reviewers.get(n.checked_sub(1)?))
                        .or_else(|| reviewers.iter().find(|(p, _)| p == name));
                    let Some((selected, _)) = selected else {
                        return Ok(CANCELLED.into());
                    };
                    choice = Some(selected.clone());
                }
                _ => return Ok(CANCELLED.into()),
            }
        }
    }

    fn prepare_stage(&mut self, review: &Review, stage: Option<Stage>) -> Step<String> {
        let mut edit = false;
        let need = stage.map_or(Need::Planner, Stage::need);

        loop {
            if !self.agents(review.draft(), Some(need), edit, UNAVAILABLE)? {
                return Ok(CANCELLED.into());
            }

            let home = &self.library.home;

            let preview = match stage {
                Some(stage) => Preview::checks(review, home, stage),
                None => Preview::prepare(review, home),
            };

            let preview = match preview {
                Ok(preview) => preview,
                Err(error) => return Ok(problem(UNAVAILABLE, &error)),
            };

            match self.permit(&preview, stage)? {
                Response::Confirm => return self.hand_over(preview, stage),
                Response::Agents => edit = true,
                _ => return Ok(CANCELLED.into()),
            }
        }
    }

    fn permit(&mut self, preview: &Preview, stage: Option<Stage>) -> Step<Response> {
        let purpose = match stage {
            Some(Stage::Validate) => "allow one independent review call",
            Some(Stage::Both) => "accept this contract for drafting and allow these two calls",
            Some(Stage::Design) => "allow one contract design call",
            Some(_) => "allow only this one replacement call",
            None => "allow this one call",
        };

        loop {
            match self.review_code(&preview.summary(), purpose)? {
                Response::Inspect => self.show(&format!("{}\n", preview.inspect()?))?,
                answer => return Ok(answer),
            }
        }
    }

    fn hand_over(&mut self, preview: Preview, stage: Option<Stage>) -> Step<String> {
        let request = Task::Prepare(Box::new(preview.grant()?));
        Ok(match service::plan(request, self.cancel) {
            Ok(()) if stage.is_some() => {
                "Checks requested. You can close this terminal. Type evaluator checks to return."
                    .into()
            }
            Ok(()) => {
                "Evaluator requested. You can close this terminal. Type L or evaluator to check."
                    .into()
            }
            Err(error) => problem("Evaluator request", &error),
        })
    }
}

/// Reads `evaluator [N] [part]` in either order.
pub(super) fn read(review: &Review, argument: &str) -> String {
    let mut number = None;
    let mut part = None;

    for word in argument.split_whitespace() {
        let wanted = match word {
            "checks" => Part::Checks,
            "contract" => Part::Contract,
            "controls" => Part::Controls,
            "blind" => Part::Blind,
            "validation" => Part::Validation,
            "source" => Part::Source,
            "refs" => Part::References,
            "history" => Part::History,
            _ => match word.parse::<usize>() {
                Ok(n @ 1..) if number.is_none() => {
                    number = Some(n);
                    continue;
                }
                _ => return USAGE.into(),
            },
        };

        if part.replace(wanted).is_some() {
            return USAGE.into();
        }
    }

    review.evaluator(number, part.unwrap_or(Part::Summary))
}
