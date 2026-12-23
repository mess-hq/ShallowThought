//! Ask a chosen group one question. Browsing the pool, choosing agents and
//! reading the preview stay local. One fresh code authorizes one round.

use std::io::Write;

use super::{CARET, Runs, Session, Source, Step, problem, review::Response, service};
use crate::experiment::planning::{
    Task,
    review::{
        Review,
        perspectives::{Preview, Roster},
    },
};

const CANCELLED: &str = "Cancelled. No request sent.";
const UNAVAILABLE: &str = "Perspectives unavailable";
const NO_POOL: &str = "No research pool chosen. Add [pools.NAME] to private environment.toml, add a pool in tho setup, or type agents to choose one. The plan is unchanged.";

enum Choice {
    Agents(Vec<String>),
    /// The pool moved. Show the current one and wait for a new answer.
    Again,
    Nobody(String),
}

impl<S: Source, W: Write, R: Runs> Session<'_, S, W, R> {
    pub(super) fn perspectives(&mut self, review: &Review) -> Step<String> {
        if let Err(error) = review.check_round() {
            return Ok(problem(UNAVAILABLE, &error));
        }

        let question = self.ask(
            "Ask one question for each chosen agent to answer separately. Enter alone cancels.",
            CARET,
        )?;

        if question.trim().is_empty() {
            return Ok(CANCELLED.into());
        }

        loop {
            let roster = match Roster::load(&self.library.home, review.draft()) {
                Ok(Some(roster)) => roster,
                Ok(None) if self.agents(review.draft(), None, false, UNAVAILABLE)? => continue,
                Ok(None) => return Ok(NO_POOL.into()),
                Err(error) => return Ok(problem(UNAVAILABLE, &error)),
            };

            let names = match self.recipients(&roster)? {
                Choice::Agents(names) => names,
                Choice::Again => continue,
                Choice::Nobody(reason) => return Ok(reason),
            };

            let preview =
                match Preview::prepare(review, &self.library.home, &question, roster, &names) {
                    Ok(preview) => preview,
                    Err(error) => return Ok(problem(UNAVAILABLE, &error)),
                };

            match self.authorize(&preview)? {
                Response::Confirm => return self.start(preview),
                Response::Agents => {
                    self.agents(review.draft(), None, true, UNAVAILABLE)?;
                }
                _ => return Ok(CANCELLED.into()),
            }
        }
    }

    /// An answer refers to the pool on screen. Check that it still holds
    /// before reading a name or number, and never carry one into another
    /// pool. Then meet the whole answer or ask again.
    fn recipients(&mut self, roster: &Roster) -> Step<Choice> {
        loop {
            let answer = self.ask(&roster.prompt(), CARET)?;

            if answer.trim().is_empty() {
                return Ok(Choice::Nobody(CANCELLED.into()));
            }

            match roster.moved(&self.library.home) {
                Ok(None) => {}
                Ok(Some(changes)) => {
                    self.show(&format!("{changes}\n"))?;
                    return Ok(Choice::Again);
                }
                Err(error) => return Ok(Choice::Nobody(problem(UNAVAILABLE, &error))),
            }

            match roster.choose(&answer) {
                Ok(names) => return Ok(Choice::Agents(names)),
                Err(error) => self.show(&format!("{}\n", problem("Not chosen", &error)))?,
            }
        }
    }

    fn authorize(&mut self, preview: &Preview) -> Step<Response> {
        loop {
            match self.review_code(&preview.summary(), "authorize this round")? {
                Response::Inspect => self.show(&format!("{}\n", preview.inspect()?))?,
                answer => return Ok(answer),
            }
        }
    }

    fn start(&mut self, preview: Preview) -> Step<String> {
        let request = Task::Perspectives(Box::new(preview.grant()?));
        Ok(match service::plan(request, self.cancel) {
            Ok(()) => "Perspectives started. Type L to check the replies or reopen later.".into(),
            Err(error) => problem("Perspectives request", &error),
        })
    }
}
