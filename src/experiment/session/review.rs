//! A fixed set of local verbs. Only the person at the terminal can pick
//! an action. Neither the message nor a worker's answer is parsed as one.

use std::io::Write;
use std::sync::atomic::Ordering;

use super::{CARET, EARLY, Leave, Runs, Session, Source, Step, evaluator, problem, service};
use crate::experiment::planning::{
    History, Task,
    review::{Choice, Preview, Receipt, Review, Role, evaluator::Action},
};

const MENU: &str = "Local · show   method   diff   sources   history   L reload   back   q   help";
const HELP: &str = "\
show [vN]  Full plan and identity, latest by default
method [vN] Read the saved methodology critique locally, including limits
diff [vN]  Compare with the parent locally, including constraints and removals
sources    Read the frozen excerpts and check the quoted lines
history    Read exchanges, decisions and call accounting
approve    Confirm one supported design and its exact critique locally
withdraw   Revoke an approval and its evaluator work locally. Records stay
L          Reload this proposal and check for a reply
X / A      Cancel a pending request / account for every lost attempt
back       Return to the draft. Edit it for new sources or a different objective
q          Quit. A granted call stays with its owner
ask        Request a grounded answer. The plan and its approval stay unchanged
change     Request a correction and review only a changed plan (up to two calls)
request    Request a missing methodology review without regenerating the plan
perspectives Ask several agents one question separately (one call each)
perspectives N  Read a saved round locally, including accounting
prepare    Ask the planner once for an evaluator draft of the approved plan
prepare checks   Preview a contract design, then two separate author assignments
prepare checks redesign   Preview a replacement design before any author result counts
evaluator [N] [checks|source|refs|history]  Read a saved draft locally. Nothing runs it
evaluator checks  See which controls match the plan, their cost and what blocks use
assign checks    Bind reviewed cases locally to this draft. No grant or call
evaluator review  Inspect and accept the tested source locally. No experiment grant
experiment run  Preview a separate one-use grant for the reviewed Sweep comparison
experiment evidence  Review saved observations and charges offline. experiment raw shows private records
experiment verify SHA256  Check one record against a separately saved digest
evaluator correct  Preview one new author call for the same design. Fresh checks required
evaluator qualify  Check the Linux ARM64 runner and preview a separate one-use grant
evaluator contract  Read the proposed public declaration and guide locally
evaluator controls  Private view of synthetic inputs and proposed answers
evaluator blind  Read the local blind projection. No call
validate checks  Check duplicate claims locally, then preview one independent review if needed
evaluator [N] validation  Private answers, discrepancies, support and coverage
Only ask, change, request, perspectives, prepare, evaluator correct and validate checks can send text to agents. Use agents at their previews. Each request needs consent.";
const CANCELLED: &str = "Cancelled. No request sent or decision made.";

#[derive(PartialEq, Eq)]
pub(super) enum Response {
    Confirm,
    Inspect,
    Agents,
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

            // The owner settles a preparation while this window waits, so
            // these commands read what is saved now.
            if matches!(
                key.split(' ').next(),
                Some("evaluator" | "prepare" | "validate" | "experiment")
            ) {
                match Review::load(&self.library.home, review.id()) {
                    Ok(saved) => review = saved,
                    Err(error) => {
                        screen = problem("Cannot reload review", &error);
                        continue;
                    }
                }
            }

            // Assignment targets the draft already on screen. Reloading
            // before capturing it could silently follow a replacement.
            if key == "assign checks" && !historical {
                screen = self.assign_checks(&mut review);
                continue;
            }

            if key == "evaluator qualify" && !historical {
                screen = self.qualify(&review)?;
                continue;
            }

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
                "request" if !historical => self.review_turn(&review, Role::Methodology)?,
                "perspectives" if !historical => self.perspectives(&review)?,
                "evaluator review" if !historical => self.inspect_tested(&review)?,
                "experiment run" if !historical => self.experiment(&review)?,
                key if key.starts_with("experiment verify ") => {
                    screen = review.verify_experiment(
                        &self.library.home,
                        key["experiment verify ".len()..].trim(),
                    );
                    continue;
                }
                "experiment evidence" | "experiment raw" => {
                    screen =
                        review.experiment_evidence(&self.library.home, key == "experiment raw");
                    continue;
                }
                "evaluator correct" if !historical => self.correct(&review)?,
                "prepare" if !historical && !review.prepared() => self.prepare(&review)?,
                "validate checks" if !historical => self.validate_checks(&review)?,
                "prepare checks" | "prepare checks redesign" if !historical => {
                    self.prepare_checks(&review, key.ends_with("redesign"))?
                }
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

        let message = match role {
            Role::Ask => self.ask(
                "Ask one question about this plan. Enter alone cancels.",
                CARET,
            )?,
            Role::Change => self.ask(
                "Describe the correction in your own words. Enter alone cancels.",
                CARET,
            )?,
            Role::Methodology => String::new(),
        };

        if role != Role::Methodology && message.trim().is_empty() {
            return Ok(CANCELLED.into());
        }

        let mut edit = false;

        let preview = 'settings: loop {
            if !self.agents(
                review.draft(),
                Some(role.need()),
                edit,
                "Review request unavailable",
            )? {
                return Ok(CANCELLED.into());
            }

            let preview = match Preview::prepare(review, &self.library.home, role, &message) {
                Ok(p) => p,
                Err(error) => return Ok(problem("Review request unavailable", &error)),
            };

            loop {
                match self.review_code(&preview.summary(), "allow this request")? {
                    Response::Confirm => break 'settings preview,
                    Response::Agents => {
                        edit = true;
                        break;
                    }
                    Response::Inspect => self.show(&format!("{}\n", preview.inspect()?))?,
                    Response::Cancel => return Ok(CANCELLED.into()),
                }
            }
        };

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
            Ok(id) if choice == Choice::Withdraw => self.withdrawn(review, &id),
            Ok(id) => format!("Approval recorded · {id}"),
            Err(error) => problem("Decision not confirmed. Check the saved history", &error),
        })
    }

    // A preparation can be admitted after the prompt was drawn. Read what
    // the saved withdrawal retired rather than repeat the prompt.
    fn withdrawn(&self, seen: &Review, id: &str) -> String {
        let mut lines = vec![format!("Approval withdrawn · {id}")];
        let approval = seen.handoff().map(|a| a.decision.id.clone());

        if let (Ok(approval), Ok(saved)) = (approval, Review::load(&self.library.home, seen.id())) {
            lines.extend(saved.retired_work(&approval));
        }

        lines.join("\n")
    }

    /// False keeps the approval and leaves the draft as it was saved.
    pub(super) fn retire(&mut self, approval: &Receipt) -> Step<bool> {
        let prompt = format!(
            "Saving this edit retires {approval}\n\
            The plan stays readable. A new approval needs a new proposal."
        );
        let reply = self.review_code(&prompt, "save the edit and retire this approval")?;
        Ok(reply == Response::Confirm)
    }

    /// Inspection keeps the frozen inputs but always rotates the code.
    pub(super) fn review_code(&mut self, prompt: &str, purpose: &str) -> Step<Response> {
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
            Ok(s) if s.trim().eq_ignore_ascii_case("agents") => Response::Agents,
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

    if review.has_preparations() {
        prompt.push_str("   evaluator");
    }

    if !historical {
        if let Some(number) = review.assignable_draft() {
            prompt.push_str(&format!("   assign checks (current draft {number})"));
        }

        if review.confirm(Choice::Approve, false).is_ok() {
            prompt.push_str("   approve");
        } else if review.confirm(Choice::Withdraw, false).is_ok() {
            prompt.push_str("   withdraw");
        }

        let mut actions = [
            (Role::Ask, "ask"),
            (Role::Change, "change"),
            (Role::Methodology, "request"),
        ]
        .into_iter()
        .filter_map(|(role, label)| review.check_turn(role).is_ok().then_some(label))
        .collect::<Vec<_>>();

        if review.check_round().is_ok() {
            actions.push("perspectives");
        }

        if review.check_prepare().is_ok() {
            actions.push("prepare");
        }

        if matches!(review.checks_action(false), Ok(Action::Preview(_))) {
            actions.push("prepare checks");
        }

        if matches!(review.validation_action(), Ok(Action::Preview(_))) {
            actions.push("validate checks");
        }

        if !actions.is_empty() {
            prompt.push_str(&format!(
                "\nMay be billed · {}   (one confirmation per request)",
                actions.join("   ")
            ));
        }
    }

    if review.cancellable().is_some() {
        prompt.push_str("\n[X] Cancel request   [L] Check reply");
    }

    if review.unsettled().is_some() {
        prompt.push_str("\n[A] Record that you accounted for every lost attempt");
    }

    if historical {
        prompt.push_str("\nInspecting an earlier revision. Type L to return to the current plan.");
    }

    prompt
}

fn inspect(review: &Review, key: &str, historical: &mut bool) -> String {
    let (verb, argument) = key.split_once(' ').unwrap_or((key, ""));

    if verb == "evaluator" {
        return evaluator::read(review, argument);
    }

    // The standing approval already has its draft. Open it and send nothing.
    if key == "prepare" && review.prepared() {
        if let Some(parent) = review.failed_correction_parent() {
            return format!(
                "The correction did not replace the program. No request sent. Type evaluator {parent} source to read its parent or evaluator correct for a fresh preview."
            );
        }

        return format!(
            "This approval already has a draft. No request sent.\n{}",
            evaluator::read(review, "")
        );
    }

    let number = if argument.is_empty() {
        None
    } else if let Ok(n @ 1..) = argument.trim().trim_start_matches('v').parse::<usize>() {
        Some(n)
    } else {
        return "Use show, method or diff with an optional revision such as v1, or perspectives with a round number.".into();
    };

    match verb {
        "show" | "diff" | "method" => {
            *historical = number.is_some_and(|n| n != review.number());

            match verb {
                "show" => review.show_plan(number),
                "method" => review.method(number),
                _ => review.diff(number),
            }
        }
        "perspectives" => match number {
            Some(n) => review.perspectives(n),
            None => "Type L to return to the current plan first.".into(),
        },
        "sources" => review.sources(),
        "history" => review.history(),
        "help" | "?" => HELP.into(),
        _ => "Use a verb from the menu or type help.".into(),
    }
}
