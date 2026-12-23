//! Change a saved draft one committed step at a time.

use std::io::Write;
use std::path::Path;

use super::{
    Brief, CARET, Draft, Error, Local, Origin, Runs, Session, Source, Step, displayed, problem,
};
use crate::experiment::planning::review::Standing;

const UNCHANGED: &str = "Nothing changed";
const SAVED: &str = "Draft saved locally";
const KEPT: &str = "Nothing changed. Approval kept";
const SUPERSEDED: &str = "\
Not saved. This draft was changed in another terminal, and that newer version is intact.
Type L to load it, then make your change again.";

impl<S: Source, W: Write, R: Runs> Session<'_, S, W, R> {
    /// Shows a draft until the person finishes with it.
    pub(super) fn refine(&mut self, draft: Draft, opening: &str) -> Step<()> {
        self.draft_menu(draft, opening, true)
    }

    pub(super) fn draft_menu(
        &mut self,
        mut draft: Draft,
        opening: &str,
        mut returning: bool,
    ) -> Step<()> {
        self.current = Some(draft.id.clone());
        self.watching = false;
        let mut outcome = Outcome::new(opening);

        loop {
            let mut planning = self.history(&draft);

            if returning
                && (self.review_flag || draft.brief.review_required())
                && let Some(review) = planning.review.take_if(|r| r.current())
            {
                self.review_plan(review)?;
                returning = false;
                outcome = Outcome::new("Back to draft");
                continue;
            }

            returning = false;
            let text = outcome.render(&draft, self.place.directory.as_deref(), &planning);
            let key = self.ask(&text, CARET)?;

            let edited = match key.trim().to_ascii_lowercase().as_str() {
                // The version on screen is not the saved one. Keep it out
                // of a reusable copy.
                "" if outcome.stale => return Ok(()),
                "" => {
                    let Some(reason) = self.finish(&draft)? else {
                        return Ok(());
                    };
                    outcome = Outcome::stale(reason);
                    continue;
                }
                "l" => {
                    outcome = match self.drafts.load(&draft.id) {
                        Ok(newer) => {
                            draft = newer;
                            returning = true;
                            Outcome::new("Newer version loaded")
                        }
                        Err(error) => Outcome::stale(problem("Cannot load", &error)),
                    };
                    continue;
                }
                "agents" if !outcome.stale => {
                    self.agents(
                        &draft.id,
                        Some(crate::experiment::definition::agents::Need::Both),
                        true,
                        "Settings unavailable",
                    )?;
                    outcome.headline = "Back to draft".into();
                    continue;
                }
                "g" if !outcome.stale => {
                    outcome = self.request(&draft)?;
                    continue;
                }
                "review" => {
                    outcome.headline = self.optional_review(planning.review)?;
                    continue;
                }
                "x" => {
                    outcome.headline = match &planning.cancel {
                        Some(id) => self.cancel_proposal(id),
                        None => "No active planning request to cancel".into(),
                    };
                    continue;
                }
                "a" => {
                    outcome.headline = self.account_proposal(planning.unsettled.as_deref())?;
                    continue;
                }
                key if key == "v" || key.starts_with("v ") => {
                    let details = self.view_proposal(&draft, key[1..].trim());
                    self.show(&format!("\n{details}\n"))?;
                    outcome.headline = "Draft".into();
                    continue;
                }
                "e" => self.reword(&draft.brief)?,
                "c" => self.add(&draft.brief)?,
                "w" if draft.brief.context().is_some() => self.rewrite(&draft.brief)?,
                "r" => Ok(draft.brief.reviewed(!draft.brief.review_required())),
                _ => Err(invalid_key()),
            };

            outcome = match edited {
                Ok(brief) if brief == draft.brief => Outcome {
                    headline: UNCHANGED.into(),
                    ..outcome
                },
                Ok(brief) => self.edit(&mut draft, &brief, outcome.stale)?,
                Err(error) => Outcome {
                    headline: problem(UNCHANGED, &error),
                    ..outcome
                },
            };
        }
    }

    // Every edit bumps the revision, which makes the current proposal
    // historical for good. Ask before an approval goes with it, then save
    // only if that is still the one, or if there is still none.
    fn edit(&mut self, draft: &mut Draft, brief: &Brief, stale: bool) -> Step<Outcome> {
        let standing = match Standing::load(&self.library.home, &draft.id) {
            Ok(standing) => standing,
            Err(error) => {
                return Ok(Outcome {
                    headline: problem("Not saved", &error),
                    stale,
                });
            }
        };

        if let Standing::Approved(approval) = &standing
            && !self.retire(approval)?
        {
            return Ok(Outcome {
                headline: KEPT.into(),
                stale,
            });
        }

        #[cfg(test)]
        crate::experiment::tests::checkpoint("edit-verified");
        Ok(self.commit(draft, brief, &standing, stale))
    }

    fn request(&mut self, draft: &Draft) -> Step<Outcome> {
        let outcome = self.generate(draft)?;

        if self.drafts.load(&draft.id).is_ok_and(|d| d == *draft) {
            return Ok(outcome);
        }

        Ok(Outcome::stale(format!(
            "{}\nDraft changed or unavailable. Type L to reload.",
            outcome.headline
        )))
    }

    /// After a refusal, offer a reload if the approval has changed. Another
    /// failure leaves the version on screen as usable as it was.
    pub(super) fn outdated(&self, draft: &Draft, seen: &Standing) -> bool {
        Standing::load(&self.library.home, &draft.id).is_ok_and(|now| now != *seen)
    }

    fn reword(&mut self, brief: &Brief) -> Step<Result<Brief, Error>> {
        let line = self.ask(
            "Type the new question. Enter alone keeps the current one.",
            CARET,
        )?;

        if line.trim().is_empty() {
            return Ok(Ok(brief.clone()));
        }

        Ok(brief.asking(&line))
    }

    fn add(&mut self, brief: &Brief) -> Step<Result<Brief, Error>> {
        let line = self.ask(
            "Add context in your own words. Enter alone adds nothing.",
            CARET,
        )?;

        if line.trim().is_empty() {
            return Ok(Ok(brief.clone()));
        }

        Ok(brief.adding(&line))
    }

    fn rewrite(&mut self, brief: &Brief) -> Step<Result<Brief, Error>> {
        let line = self.ask(
            "Type the replacement context. Enter alone keeps it. /clear removes it.",
            CARET,
        )?;

        Ok(match line.trim() {
            "" => Ok(brief.clone()),
            "/clear" => brief.within(None),
            text => brief.within(Some(text)),
        })
    }

    fn commit(
        &mut self,
        draft: &mut Draft,
        brief: &Brief,
        standing: &Standing,
        stale: bool,
    ) -> Outcome {
        let withdrawn = draft.brief.review_required() && !brief.review_required();
        let local = Local {
            directory: self.place.directory.as_deref(),
            greeting: self.greeting,
        };

        match self.drafts.save(draft, brief, standing, &local) {
            Ok(Some(saved)) => {
                *draft = saved;
                Outcome::new(if withdrawn {
                    "Review request withdrawn. That approves nothing. Draft saved locally"
                } else {
                    SAVED
                })
            }
            Ok(None) => Outcome::stale(SUPERSEDED.into()),
            Err(error) => Outcome {
                headline: problem("Not saved", &error),
                stale: stale || self.outdated(draft, standing),
            },
        }
    }
}

/// How the last step went, shown above the draft as it is now saved.
pub(super) struct Outcome {
    pub headline: String,
    /// The visible version is outdated or could not be checked.
    pub stale: bool,
}

impl Outcome {
    pub fn new(headline: &str) -> Self {
        Self {
            headline: headline.into(),
            stale: false,
        }
    }

    fn stale(headline: String) -> Self {
        Self {
            headline,
            stale: true,
        }
    }

    fn render(
        &self,
        draft: &Draft,
        here: Option<&Path>,
        planning: &super::proposals::Planning,
    ) -> String {
        let brief = &draft.brief;
        let mut text = format!(
            "\n{} · {}\n{}",
            self.headline,
            draft.id,
            field("Question", brief.question())
        );

        if let Some(context) = brief.context() {
            text.push_str(&field("Context", context));
        }

        // "This repository" in a question means the one it was asked in.
        if let Some(origin) = &draft.directory
            && here != Some(Path::new(origin))
        {
            text.push_str(&field("Asked in", origin));
        }

        // Words from a file may be someone else's, however they read now.
        if let Origin::File { path, sha256 } = &draft.origin {
            let file = path.as_deref().unwrap_or("a file");
            text.push_str(&field("Source", &format!("{file}\nSHA-256 {sha256}")));
        }

        if brief.review_required() {
            let status = if planning.empty {
                "Requested before experiments. Nothing has been approved."
            } else {
                "Requested before experiments."
            };

            text.push_str(&field("Review", status));
        }

        text.push_str(&format!("\n{}\n[Enter] ", planning.text));
        text.push_str(if self.stale { "Keep private" } else { "Finish" });
        text.push_str("   [E] Edit   [C] Add context   [R] ");
        text.push_str(if brief.review_required() {
            "Withdraw review request"
        } else {
            "Request review"
        });

        // These apply only sometimes. A second row keeps both within 80 columns.
        let more: Vec<_> = [
            (brief.context().is_some(), "[W] Rewrite context"),
            (self.stale, "[L] Load newer version"),
            (!self.stale, "[G] Generate proposal   agents"),
        ]
        .into_iter()
        .filter_map(|(applies, key)| applies.then_some(key))
        .collect();

        if !more.is_empty() {
            text.push_str(&format!("\n{}", more.join("   ")));
        }

        text.push('\n');
        text
    }
}

// Indent later lines so that text cannot pass for the session's own words.
fn field(label: &str, text: &str) -> String {
    format!(
        "{label:10}{}\n",
        displayed(text).replace('\n', "\n          ")
    )
}

fn invalid_key() -> Error {
    super::invalid("type one of the letters shown, or Enter to finish")
}
