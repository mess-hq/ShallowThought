//! A private question can be edited without an owner. Only an explicit
//! planning grant hands a frozen copy to the service.
//!
//! A draft can still change and keeps only its latest revision. Planning
//! therefore starts from its own copy of the brief and never from the ID
//! alone. [`Origin`] says whether the first revision was typed here or read
//! from a file that someone else may have written.

mod agents;
mod brief;
pub(super) mod drafts;
mod entry;
mod evaluator;
mod greeting;
mod library;
mod perspectives;
mod proposals;
mod refine;
mod review;
mod runs;
pub(crate) mod setup;
mod share;
#[cfg(test)]
mod tests;
mod welcome;
#[cfg(test)]
pub(super) use tests::review::scripted_consent;

use std::ffi::OsString;
use std::hash::{BuildHasher, RandomState};
use std::io::{self, Write};
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use super::escape::{diagnostic, displayed};
use super::service::{
    self,
    input::{Event, Input, Source},
};
use super::{Error, planning::History, process};
pub(super) use brief::Brief;
use drafts::Local;
pub(super) use drafts::{Draft, Drafts, Origin};
use entry::{Entry, HELP, Place};
use library::Library;
use runs::{Managed, Runs};
use welcome::Welcome;

const CARET: &str = "› ";
const RECENT: u32 = 5;
// Observing the owner at this rate keeps it available to the open menu.
const REFRESH: Duration = Duration::from_millis(500);
const PASTED: &str = "Only the first line was used. The lines after it were ignored.\n\n";
const EARLY: &str = "What arrived before this question was ignored.\n";

/// Everything about the surroundings that a test needs to choose.
struct Setting {
    home: PathBuf,
    /// Where to look for provider CLIs. Nothing found there is executed.
    path: OsString,
    place: Place,
    draw: u64,
    code_draw: fn() -> u64,
}

impl Setting {
    fn new(place: Place) -> Result<Self, Error> {
        Ok(Self {
            home: service::home_path()?,
            path: process::search_path(),
            place,
            draw: draw(),
            code_draw: draw,
        })
    }
}

/// Why a conversation ended before its natural finish.
enum Leave {
    Quit,
    /// Nobody can see the output any more.
    Lost,
    Failed(Error),
}

impl From<Error> for Leave {
    fn from(error: Error) -> Self {
        Self::Failed(error)
    }
}

impl From<io::Error> for Leave {
    fn from(error: io::Error) -> Self {
        Self::Failed(error.into())
    }
}

type Step<T> = Result<T, Leave>;

struct Session<'a, S, W, R> {
    input: Input<S>,
    out: &'a mut W,
    cancel: &'a AtomicBool,
    runs: R,
    path: OsString,
    place: Place,
    drafts: Drafts,
    library: Library,
    greeting: &'static str,
    welcome: fn() -> Welcome,
    code_draw: fn() -> u64,
    project_previews: u64,
    review_flag: bool,
    /// Shown above the next prompt at the front of the session.
    notice: Option<String>,
    /// The draft to name when the session ends.
    current: Option<String>,
    /// Never claim a brief stayed local after a grant or if history is unreadable.
    disclosure_possible: bool,
    /// The lists are on screen and could be read, so keep their owner.
    watching: bool,
}

impl<'a, S: Source, W: Write, R: Runs> Session<'a, S, W, R> {
    fn new(
        input: Input<S>,
        out: &'a mut W,
        runs: R,
        setting: Setting,
        cancel: &'a AtomicBool,
    ) -> Self {
        let drafts = Drafts::new(setting.home.clone());
        // A damaged history must not cost anyone their greeting.
        let previous = drafts.greeting().ok().flatten();
        Self {
            input,
            out,
            cancel,
            runs,
            drafts,
            library: Library {
                project: setting.place.root(),
                home: setting.home,
            },
            path: setting.path,
            place: setting.place,
            greeting: greeting::choose(setting.draw, previous.as_deref()),
            welcome: || Welcome::Plain,
            code_draw: setting.code_draw,
            project_previews: 0,
            review_flag: false,
            notice: None,
            current: None,
            disclosure_possible: false,
            watching: false,
        }
    }

    fn run(mut self, question: Option<&str>) -> Result<(), Error> {
        let ended = self.converse(question);

        match ended {
            Ok(()) | Err(Leave::Quit) => {}
            Err(Leave::Lost) => return Ok(()),
            Err(Leave::Failed(error)) => return Err(error),
        }

        if let Some(id) = &self.current {
            let note = if self.disclosure_possible {
                "Draft ID"
            } else {
                "Draft kept private"
            };

            let farewell = format!("{note} · {id}\nTo continue, run tho and enter that ID.\n");
            service::emit(self.out, &farewell)?;
        }

        Ok(())
    }

    fn converse(&mut self, question: Option<&str>) -> Step<()> {
        self.masthead()?;

        if let Some(question) = question {
            if self.review_flag {
                match Entry::read(question) {
                    Entry::Proposal(id) => {
                        return self.review_history(History::by_id(&self.library.home, id)?);
                    }
                    Entry::Draft(id) => {
                        return self.refine(self.drafts.load(id)?, "Draft reopened");
                    }
                    Entry::Unclear(reason) => return Err(invalid(reason).into()),
                    _ => {}
                }
            }

            let opening = format!("{}\n\n{CARET}{}\n", self.greeting, displayed(question));
            self.show(&opening)?;

            if let Some(draft) = self.begin(Brief::new(question, None, false), &Origin::Typed, None)
            {
                return self.refine(draft, "Draft saved locally");
            }
        }

        loop {
            // After a problem, repeat only the question. Enter brings back
            // the lists.
            let text = match self.notice.take() {
                Some(notice) => {
                    format!("{notice}\n\n{}\n", (self.welcome)().question(self.greeting))
                }
                None => self.front(),
            };

            let line = self.ask(&text, CARET)?;

            match Entry::read(&line) {
                Entry::Refresh => self.masthead()?,
                Entry::Help => self.notice = Some(HELP.into()),
                Entry::Unclear(reason) => self.notice = Some(reason.into()),
                Entry::Run(id) => match self.runs.check(&id) {
                    Ok(()) => {
                        return Ok(self.runs.attach(
                            &id,
                            &mut self.input,
                            self.out,
                            self.cancel,
                        )?);
                    }
                    Err(error) => self.report("Cannot attach", &error),
                },
                Entry::Proposal(id) => match History::by_id(&self.library.home, id) {
                    Ok(history) => return self.review_history(history),
                    Err(error) => self.report("Cannot open proposal", &error),
                },
                Entry::Draft(id) => match self.drafts.load(id) {
                    Ok(draft) => return self.refine(draft, "Draft reopened"),
                    Err(error) => self.report("Cannot open", &error),
                },
                Entry::Open(argument) => {
                    if let Some(import) = self.reopen(argument)?
                        && let Some(draft) =
                            self.begin(Ok(import.brief), &import.origin, import.selected.as_ref())
                    {
                        return self.refine(draft, "New draft saved locally from that file");
                    }
                }
                Entry::Question(text) => {
                    if let Some(draft) =
                        self.begin(Brief::new(text, None, false), &Origin::Typed, None)
                    {
                        return self.refine(draft, "Draft saved locally");
                    }
                }
            }
        }
    }

    // Shown before the lists, which may have to wait for an owner.
    fn masthead(&mut self) -> Step<()> {
        self.show(&(self.welcome)().masthead(&self.place))
    }

    // Lists come first so that a long history cannot push the prompt away.
    fn front(&mut self) -> String {
        let mut parts = Vec::new();
        let runs = self.runs.recent();
        self.watching = runs.is_ok();

        match runs {
            Ok(None) => {}
            Ok(Some(runs)) => parts.push(runs),
            Err(error) => parts.push(unavailable("Recent experiments", &error)),
        }

        match self.drafts.recent(RECENT) {
            Ok(drafts) if drafts.is_empty() => {}
            Ok(drafts) => parts.push(
                std::iter::once("Recent drafts".to_owned())
                    .chain(drafts.iter().map(|draft| {
                        format!("{}  {}", draft.id, diagnostic(draft.brief.question(), 38))
                    }))
                    .collect::<Vec<_>>()
                    .join("\n"),
            ),
            Err(error) => parts.push(unavailable("Recent drafts", &error)),
        }

        parts.push((self.welcome)().prompt(self.greeting));
        parts.join("\n\n")
    }

    // The receipt follows the commit. Without one there is only a reason.
    fn begin(
        &mut self,
        brief: Result<Brief, Error>,
        origin: &Origin,
        selected: Option<&super::definition::agents::Selection>,
    ) -> Option<Draft> {
        let created = brief.and_then(|brief| {
            let brief = brief.reviewed(self.review_flag || brief.review_required());
            let local = Local {
                directory: self.place.directory.as_deref(),
                greeting: self.greeting,
            };
            match selected {
                Some(_) => self.drafts.create_with(&brief, origin, &local, selected),
                None => self.drafts.create(&brief, origin, &local),
            }
        });
        created
            .map_err(|error| self.report("Not saved", &error))
            .ok()
    }

    fn report(&mut self, what: &str, error: &Error) {
        self.notice = Some(problem(what, error));
    }

    /// Shows a prompt and waits for one complete line. Every prompt accepts
    /// `q`, so leaving never depends on where someone is.
    fn ask(&mut self, mut prompt: &str, caret: &str) -> Step<String> {
        loop {
            self.present(prompt, PASTED)?;
            self.show(caret)?;

            match self.line()? {
                Ok(line) => return Ok(line),
                Err(reason) => prompt = reason,
            }
        }
    }

    // A line can arrive while a long prompt is still being written. Flush
    // the body before clearing both queues, then invite the next reply.
    fn present(&mut self, prompt: &str, notice: &str) -> Step<()> {
        self.show(&format!("{prompt}\n"))?;

        if self.input.discard()? {
            self.show(notice)?;
        }

        Ok(())
    }

    fn line(&mut self) -> Step<Result<String, &'static str>> {
        loop {
            match self.input.next(REFRESH, self.cancel)? {
                Event::Line(line) if line.trim() == "q" => return Err(Leave::Quit),
                Event::Line(line) => return Ok(Ok(line)),
                Event::Refused(reason) => return Ok(Err(reason)),
                // Printing a changed list here would break up the question
                // being typed. Enter shows it. A failure ends the watch, so
                // an unresponsive owner cannot delay every keystroke.
                Event::Idle => self.watching = self.watching && self.runs.recent().is_ok(),
                Event::Closed => {
                    self.show("\n")?;
                    return Err(Leave::Quit);
                }
            }
        }
    }

    fn show(&mut self, text: &str) -> Step<()> {
        if !service::emit(self.out, text)? {
            return Err(Leave::Lost);
        }

        Ok(())
    }
}

/// Starts a session on the real terminal, optionally with its first question.
pub(crate) fn open(
    question: Option<&str>,
    review: bool,
    out: &mut impl Write,
    cancel: &AtomicBool,
) -> Result<(), Error> {
    let setting = Setting::new(Place::opening(review, question))?;
    let mut session = Session::new(Input::stdin(), out, Managed, setting, cancel);
    session.review_flag = review;

    // A supplied question or ID goes straight to its existing workflow.
    if question.is_none() {
        session.welcome = Welcome::terminal;
    }

    session.run(question)
}

// The greeting and each project prompt get independent draws.
fn draw() -> u64 {
    RandomState::new().hash_one(())
}

fn invalid(reason: impl Into<String>) -> Error {
    Error::Invalid(reason.into())
}

fn problem(what: &str, error: &Error) -> String {
    format!("{what}. {}.", displayed(&error.to_string()))
}

fn unavailable(what: &str, error: &Error) -> String {
    problem(&format!("{what} unavailable"), error)
}
