//! A fixed set of local verbs. Only the person at the terminal can pick
//! an action. Neither the message nor a worker's answer is parsed as one.

use std::io::Write;
use std::sync::atomic::Ordering;

use super::{CARET, Draft, EARLY, Leave, Runs, Session, Source, Step, problem, service};
use crate::experiment::planning::{
    History, Task,
    review::{Choice, Preview, Review, Role},
};

const MENU: &str = "\
Local · show   diff   sources   history   approve   withdraw   L reload   back   q
May be billed · ask   change   (one confirmation per call)   help";
const HELP: &str = "\
show [vN]  Full plan and identity, latest by default
diff [vN]  Compare with the parent locally, including constraints and removals
sources    Read the frozen excerpts and check the quoted lines
history    Read exchanges, decisions and call accounting
approve    Confirm one exact design locally. No code or execution
withdraw   Revoke an approval locally before requesting a correction
L          Reload this proposal and check for a reply
X / A      Cancel a pending call / account for a lost call
back       Return to the draft. Edit it for new sources or a different objective
q          Quit. A granted call stays with its owner
ask        Request a grounded answer. The plan and its approval stay unchanged
change     Request a complete replacement. Only a valid change creates a revision
Only ask and change can send text to Codex and incur a charge.";
const CANCELLED: &str = "Cancelled. No request sent or decision made.";

#[derive(PartialEq, Eq)]
enum Response {
    Confirm,
    Inspect,
    Cancel,
}

impl<S: Source, W: Write, R: Runs> Session<'_, S, W, R> {
    pub(super) fn optional_review(&mut self, review: Option<Review>) -> Step<String> {
        let Some(review) = review else {
            return Ok("No verified proposal to review. Use V to inspect the request".into());
        };
        self.review_plan(review)?;
        Ok("Back to draft".into())
    }

    pub(super) fn review_history(&mut self, history: History) -> Step<()> {
        let draft_id = history.draft().to_owned();
        self.current = Some(draft_id.clone());
        self.disclosure_possible = true;
        self.watching = false;

        if let Some(review) = history.review {
            self.review_plan(review)?;
        } else {
            let draft = self.drafts.load(&draft_id)?;
            self.show(&format!("{}\n", history.details(&draft)))?;
        }

        self.draft_menu(self.drafts.load(&draft_id)?, "Back to draft", false)
    }

    pub(super) fn review_plan(&mut self, mut review: Review) -> Step<()> {
        let mut screen = review.open_plan();
        let mut historical = false;

        loop {
            let prompt = menu(&screen, &review, historical);
            let key = self.ask(&prompt, CARET)?.trim().to_ascii_lowercase();

            let notice = match key.as_str() {
                "back" => return Ok(()),
                "l" | "reload" => String::new(),
                "x" => match review.cancellable() {
                    Some(id) => self.cancel_proposal(id),
                    None => "No active review request to cancel.".into(),
                },
                "a" => self.account_proposal(review.unsettled())?,
                "ask" if !historical => self.review_turn(&review, Role::Ask)?,
                "change" if !historical => self.review_turn(&review, Role::Change)?,
                "approve" if !historical => self.decision(&review, Choice::Approve)?,
                "withdraw" if !historical => self.decision(&review, Choice::Withdraw)?,
                _ => {
                    screen = inspect(&review, &key, &mut historical);
                    continue;
                }
            };

            match Review::load(&self.library.home, review.id()) {
                Ok(saved) => {
                    historical = false;
                    review = saved;
                    screen = format!("{notice}\n{}", review.open_plan());
                }
                Err(error) => {
                    self.show(&format!(
                        "{notice}\n{}\n",
                        problem("Cannot reload review", &error)
                    ))?;
                    return Ok(());
                }
            }
        }
    }

    fn review_turn(&mut self, review: &Review, role: Role) -> Step<String> {
        if let Err(error) = review.check_turn(role) {
            return Ok(problem("Review request unavailable", &error));
        }

        let prompt = match role {
            Role::Ask => "Ask one question about this plan. Enter alone cancels.",
            Role::Change => "Describe the correction in your own words. Enter alone cancels.",
        };

        let message = self.ask(prompt, CARET)?;

        if message.trim().is_empty() {
            return Ok(CANCELLED.into());
        }

        let preview = match Preview::prepare(review, &self.library.home, role, &message) {
            Ok(p) => p,
            Err(error) => return Ok(problem("Review request unavailable", &error)),
        };

        loop {
            match self.review_code(&preview.summary(), "allow this Codex call")? {
                Response::Confirm => break,
                Response::Inspect => self.show(&format!("{}\n", preview.inspect()?))?,
                Response::Cancel => return Ok(CANCELLED.into()),
            }
        }

        let request = Task::Review(Box::new(preview.grant()?));
        Ok(match service::plan(request, self.cancel) {
            Ok(()) => "Review call started. Type L to check the reply or reopen later.".into(),
            Err(error) => problem("Review request", &error),
        })
    }

    fn decision(&mut self, review: &Review, choice: Choice) -> Step<String> {
        let confirmation = match review.confirm(choice, self.review_flag) {
            Ok(c) => c,
            Err(error) => return Ok(problem("Decision unavailable", &error)),
        };

        let prompt = review.decision_prompt(&confirmation);

        if self.review_code(&prompt, "confirm")? != Response::Confirm {
            return Ok(CANCELLED.into());
        }

        Ok(match confirmation.commit(&self.library.home) {
            Ok(id) if choice == Choice::Withdraw => format!("Approval withdrawn · {id}"),
            Ok(id) => format!("Approval recorded · {id}"),
            Err(error) => problem("Decision not confirmed. Check the saved history", &error),
        })
    }

    /// The approval that saving this draft again, or planning from it,
    /// would retire. Read it now, because another terminal may have
    /// approved since the menu was drawn. This catches a slip and is no
    /// lock. A deliberate edit still retires an approval recorded later.
    pub(super) fn standing_approval(&self, draft: &Draft) -> Option<String> {
        History::load(&self.library.home, &draft.id, None)
            .ok()
            .flatten()?
            .review?
            .standing()
    }

    /// False keeps the approval and leaves the draft as it was saved.
    pub(super) fn retire(&mut self, approval: &str) -> Step<bool> {
        let prompt = format!(
            "Saving this edit retires {approval}\n\
            The plan stays readable. A new approval needs a new proposal."
        );
        let reply = self.review_code(&prompt, "save the edit and retire this approval")?;
        Ok(reply == Response::Confirm)
    }

    /// A consumed or refused line always ends this preview. Inspection
    /// returns to a new preview with a different code.
    fn review_code(&mut self, prompt: &str, purpose: &str) -> Step<Response> {
        self.present(prompt, EARLY)?;
        let code = format!("{:03}{}", (self.code_draw)() % 1000, self.fresh_code());
        self.show(&format!(
            "Type {code} to {purpose}, or press Enter to cancel.\n{CARET}"
        ))?;
        let line = self.line()?;

        if self.cancel.load(Ordering::Relaxed) {
            return Err(Leave::Quit);
        }

        Ok(match line {
            Ok(s) if s.trim() == code => Response::Confirm,
            Ok(s) if matches!(s.trim().to_ascii_lowercase().as_str(), "i" | "inspect") => {
                Response::Inspect
            }
            Ok(_) => Response::Cancel,
            Err(reason) => {
                self.show(&format!("{reason}\n"))?;
                Response::Cancel
            }
        })
    }
}

fn menu(screen: &str, review: &Review, historical: bool) -> String {
    let mut prompt = format!("\n{screen}\n\n{MENU}");

    if review.cancellable().is_some() {
        prompt.push_str("\n[X] Cancel call   [L] Check reply");
    }

    if review.unsettled().is_some() {
        prompt.push_str("\n[A] Record that you accounted for this call");
    }

    if historical {
        prompt.push_str("\nInspecting an earlier revision. Type L to return to the current plan.");
    }

    prompt
}

fn inspect(review: &Review, key: &str, historical: &mut bool) -> String {
    let (verb, argument) = key.split_once(' ').unwrap_or((key, ""));

    let number = if argument.is_empty() {
        None
    } else if let Ok(n @ 1..) = argument.trim().trim_start_matches('v').parse::<usize>() {
        Some(n)
    } else {
        return "Use show or diff with an optional revision such as v1.".into();
    };

    match verb {
        "show" | "diff" => {
            *historical = number.is_some_and(|n| n != review.number());

            if verb == "show" {
                review.show_plan(number)
            } else {
                review.diff(number)
            }
        }
        "sources" => review.sources(),
        "history" => review.history(),
        "help" | "?" => HELP.into(),
        _ => "Use a verb from the menu or type help.".into(),
    }
}
