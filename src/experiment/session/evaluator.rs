//! Prepare one evaluator draft from the approved plan. The preview and
//! every later reading stay local. One fresh code authorizes one call.

use std::io::Write;

use super::{Runs, Session, Source, Step, problem, review::Response, service};
use crate::experiment::{
    definition::agents::Need,
    planning::{
        Task,
        review::{
            Review,
            evaluator::{Part, Preview},
        },
    },
};

const CANCELLED: &str = "Cancelled. No request sent.";
const UNAVAILABLE: &str = "Evaluator preparation unavailable";
const USAGE: &str =
    "Use evaluator, optionally with a number and one of checks, source, refs or history.";

impl<S: Source, W: Write, R: Runs> Session<'_, S, W, R> {
    pub(super) fn prepare(&mut self, review: &Review) -> Step<String> {
        if let Err(error) = review.check_prepare() {
            return Ok(problem(UNAVAILABLE, &error));
        }

        let mut edit = false;

        loop {
            if !self.agents(review.draft(), Some(Need::Planner), edit, UNAVAILABLE)? {
                return Ok(CANCELLED.into());
            }

            let preview = match Preview::prepare(review, &self.library.home) {
                Ok(preview) => preview,
                Err(error) => return Ok(problem(UNAVAILABLE, &error)),
            };

            match self.permit(&preview)? {
                Response::Confirm => return self.hand_over(preview),
                Response::Agents => edit = true,
                _ => return Ok(CANCELLED.into()),
            }
        }
    }

    fn permit(&mut self, preview: &Preview) -> Step<Response> {
        loop {
            match self.review_code(&preview.summary(), "allow this one call")? {
                Response::Inspect => self.show(&format!("{}\n", preview.inspect()?))?,
                answer => return Ok(answer),
            }
        }
    }

    fn hand_over(&mut self, preview: Preview) -> Step<String> {
        let request = Task::Prepare(Box::new(preview.grant()?));
        Ok(match service::plan(request, self.cancel) {
            Ok(()) => {
                "Evaluator requested. You can close this terminal. Type L or evaluator to check."
                    .into()
            }
            Err(error) => problem("Evaluator request", &error),
        })
    }
}

/// Reads `evaluator [N] [checks|source|refs|history]` in either order.
pub(super) fn read(review: &Review, argument: &str) -> String {
    let mut number = None;
    let mut part = None;

    for word in argument.split_whitespace() {
        let wanted = match word {
            "checks" => Part::Checks,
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
