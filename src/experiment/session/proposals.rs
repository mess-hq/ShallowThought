//! Consent is per displayed request. Viewing a result uses only local bytes.

use std::io::Write;
use std::sync::atomic::Ordering;

use super::super::{
    definition::agents::Need,
    planning::{History, Preview, Task, review::Review},
    service,
};
use super::{
    CARET, Draft, EARLY, Leave, Runs, Session, Source, Step, diagnostic, problem, refine::Outcome,
    setup::Offered,
};

const CANCELLED: &str = "Planning cancelled. No request sent";
const UNRECORDED: &str = "Nothing recorded. The request stays unsettled";
const ACCOUNT: &str = "\
One or more attempts have no recorded result. Each may have reached a provider and been billed.
Record this only after you have checked every outstanding process and accepted
any unknown disclosure and cost. Nothing is retried. This releases the execution
slot and leaves each missing result unknown in the draft's history.";

/// What the draft view shows and can act on for its latest request.
pub(super) struct Planning {
    pub text: String,
    pub review: Option<Review>,
    pub empty: bool,
    pub cancel: Option<String>,
    pub unsettled: Option<String>,
}

impl<S: Source, W: Write, R: Runs> Session<'_, S, W, R> {
    pub(super) fn history(&mut self, draft: &Draft) -> Planning {
        let history = History::load(&self.library.home, &draft.id, None);
        let empty = matches!(history, Ok(None));
        self.disclosure_possible |= !empty;

        let (text, cancel, unsettled, review) = match history {
            Ok(Some(history)) => (
                history.summary(draft),
                history.cancellable().map(str::to_owned),
                history.unsettled().map(str::to_owned),
                history.review,
            ),
            Ok(None) => ("No research has started.".into(), None, None, None),
            Err(e) => (
                format!(
                    "{}\n[V N] Inspect an earlier request by number",
                    problem("Cannot verify proposal", &e)
                ),
                None,
                None,
                None,
            ),
        };

        Planning {
            text,
            review,
            empty,
            cancel,
            unsettled,
        }
    }

    pub(super) fn view_proposal(&self, draft: &Draft, number: &str) -> String {
        let number = if number.is_empty() {
            None
        } else if let Ok(n @ 1..) = number.parse::<i64>() {
            Some(n)
        } else {
            return "Type V or V followed by a request number".into();
        };

        match History::load(&self.library.home, &draft.id, number) {
            Ok(Some(history)) => history.details(draft),
            Ok(None) => "No such proposal for this draft".into(),
            Err(e) => problem("Cannot verify proposal", &e),
        }
    }

    pub(super) fn cancel_proposal(&self, id: &str) -> String {
        match service::cancel_planning(id) {
            Ok(()) if id.starts_with("experiment-") => {
                "Cancellation requested. A committed operation may finish. Reopen experiment evidence for settlement.".into()
            }
            Ok(()) if id.starts_with("qualification-") => {
                "Cancellation requested. A committed phase may finish. Reopen evaluator checks for settlement.".into()
            }
            Ok(()) => "Cancellation recorded. Reopen to check settlement".into(),
            Err(e) => problem("Cannot confirm cancellation", &e),
        }
    }

    /// A person closes a lost call. The code is for this one record and
    /// grants nothing: no retry, no new request and no approval.
    pub(super) fn account_proposal(&mut self, id: Option<&str>) -> Step<String> {
        let Some(id) = id else {
            return Ok("No unsettled planning call to account for".into());
        };

        self.present(ACCOUNT, EARLY)?;
        let code = self.fresh_code();
        self.show(&format!(
            "Type {code} to record it, or press Enter to leave it unsettled.\n{CARET}"
        ))?;

        match self.line()? {
            Ok(line) if line.trim() == code => {}
            Ok(_) => return Ok(UNRECORDED.into()),
            Err(reason) => {
                self.show(&format!("{reason}\n"))?;
                return Ok(UNRECORDED.into());
            }
        }

        if self.cancel.load(Ordering::Relaxed) {
            return Err(Leave::Quit);
        }

        Ok(match service::settle_planning(id) {
            Ok(()) => "Accounting recorded. Missing results and their costs stay unknown".into(),
            Err(e) => problem("Cannot confirm the record", &e),
        })
    }

    pub(super) fn generate(&mut self, draft: &Draft) -> Step<Outcome> {
        let directory = draft.directory.as_deref().map(|d| diagnostic(d, 4096));

        let caution = if draft.directory_id.is_none() {
            "Only the original path is known. Check that this is still the same checkout."
        } else {
            "Choose B if the checkout has changed."
        };

        let prompt = match &directory {
            Some(path) => format!(
                "Original directory · {path}\n[D] Inspect local text here   [B] Brief only   [Enter] Cancel\n{caution} Preview stays local."
            ),
            None => "Original directory unavailable.\n[B] Brief only   [Enter] Cancel".into(),
        };

        let inspect = match self
            .ask(&prompt, CARET)?
            .trim()
            .to_ascii_lowercase()
            .as_str()
        {
            "d" if directory.is_some() => true,
            "b" => false,
            _ => return Ok(Outcome::new(CANCELLED)),
        };

        let Some(preview) = self.allow(draft, inspect)? else {
            return Ok(Outcome::new(CANCELLED));
        };

        if self.cancel.load(Ordering::Relaxed) {
            return Err(Leave::Quit);
        }

        let standing = preview.standing().clone();
        let job = preview.grant()?;
        self.disclosure_possible = true;

        Ok(
            match service::plan(Task::Propose(Box::new(job)), self.cancel) {
                Ok(()) => Outcome::new(&format!(
                    "Planning started · revision {}\nYou can close the terminal and reopen this draft",
                    draft.revision
                )),
                Err(e) => Outcome {
                    headline: problem("Planning request", &e),
                    stale: self.outdated(draft, &standing),
                },
            },
        )
    }

    fn allow(&mut self, draft: &Draft, inspect: bool) -> Step<Option<Preview>> {
        let mut edit = match self.offer_setup(draft)? {
            Offered::Continue => false,
            Offered::Recheck => true,
            Offered::Back => return Ok(None),
        };

        loop {
            if !self.agents(&draft.id, Some(Need::Both), edit, "Planning unavailable")? {
                return Ok(None);
            }

            let preview = match Preview::prepare(draft, &self.library.home, inspect) {
                Ok(preview) => preview,
                Err(e) => {
                    self.show(&format!("{}\n", problem("Planning unavailable", &e)))?;
                    return Ok(None);
                }
            };

            loop {
                self.present(&preview.summary(), EARLY)?;
                let code = self.fresh_code();
                self.show(&format!(
                    "Type {code} to allow this planning request.\n{CARET}"
                ))?;

                match self.line()? {
                    Ok(line) if line.trim().eq_ignore_ascii_case("i") => {
                        self.show(&format!("{}\n", preview.inspect()))?
                    }
                    Ok(line) if line.trim().eq_ignore_ascii_case("agents") => {
                        edit = true;
                        break;
                    }
                    Ok(line) => return Ok((line.trim() == code).then_some(preview)),
                    Err(reason) => {
                        self.show(&format!("{reason}\n"))?;
                        return Ok(None);
                    }
                }
            }
        }
    }
}
