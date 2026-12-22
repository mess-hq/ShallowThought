//! A conversation that ends with a question worth investigating, saved so it
//! can be found again. Nothing here plans, runs or approves research. The
//! [`Brief`] of a loaded [`Draft`] is the input for whatever does.
//!
//! A draft can still change and keeps only its latest revision. Planning
//! therefore starts from its own copy of the brief and never from the ID
//! alone. [`Origin`] says whether the first revision was typed here or read
//! from a file that someone else may have written.

mod brief;
mod drafts;
mod entry;
mod greeting;
mod library;
mod refine;
mod runs;
mod share;
#[cfg(test)]
mod tests;

use std::io::{self, Write};
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use super::escape::{diagnostic, displayed};
use super::service::{
    self,
    input::{Event, Input, Source},
};
use super::{Error, definition};
use brief::Brief;
use drafts::{Draft, Drafts, Local, Origin};
use entry::{Entry, HELP, HINTS};
use library::Library;
use runs::{Managed, Runs};

const CARET: &str = "› ";
const RECENT: u32 = 5;
// Observing the owner at this rate keeps it available to the open menu.
const REFRESH: Duration = Duration::from_millis(500);
const PASTED: &str = "Only the first line was used. The lines after it were ignored.\n\n";
const EARLY: &str = "What arrived before this question was ignored.\n";
/// Starts a session on the real terminal, optionally with its first question.
pub(crate) fn open(
    question: Option<&str>,
    out: &mut impl Write,
    cancel: &AtomicBool,
) -> Result<(), Error> {
    let setting = Setting {
        home: service::home_path()?,
        place: Place::here(),
        draw: greeting::draw(),
    };
    Session::new(Input::stdin(), out, Managed, setting, cancel).run(question)
}

fn invalid(reason: impl Into<String>) -> Error {
    Error::Invalid(reason.into())
}

/// Everything about the surroundings that a test needs to choose.
struct Setting {
    home: PathBuf,
    place: Place,
    draw: u64,
}

/// The working directory as local context. It is named and never searched.
struct Place {
    directory: Option<PathBuf>,
    project: Option<(String, PathBuf)>,
}

impl Place {
    fn here() -> Self {
        Self::at(std::env::current_dir().ok())
    }

    fn at(directory: Option<PathBuf>) -> Self {
        Self {
            project: directory.as_deref().and_then(definition::nearest),
            directory,
        }
    }

    // A project copy goes beside its tho.toml, or here if there is none.
    fn root(&self) -> Option<PathBuf> {
        self.project
            .as_ref()
            .map(|(_, root)| root.clone())
            .or_else(|| self.directory.clone())
    }

    fn label(&self) -> Option<String> {
        let directory = self.directory.as_ref()?;
        let name = directory.file_name().unwrap_or(directory.as_os_str());
        let mut label = format!("Working in {}", diagnostic(&name.to_string_lossy(), 48));

        if let Some((project, _)) = &self.project {
            label.push_str(&format!(" · project {project}"));
        }

        Some(label)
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

/// What the next line means. Only [`Expect::Confirmation`] can lead to a
/// write outside the private home, so it accepts only input that arrives
/// after its preview has been written.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Expect {
    Text,
    Name,
    Choice,
    Confirmation,
}

struct Session<'a, S, W, R> {
    input: Input<S>,
    out: &'a mut W,
    cancel: &'a AtomicBool,
    runs: R,
    place: Place,
    drafts: Drafts,
    library: Library,
    greeting: &'static str,
    /// Shown above the next prompt at the front of the session.
    notice: Option<String>,
    /// The draft to name when the session ends.
    current: Option<String>,
    /// The lists are on screen and could be read, so keep their owner.
    watching: bool,
    /// The last line was free text. More of it may still be arriving.
    unsettled: bool,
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
            place: setting.place,
            greeting: greeting::choose(setting.draw, previous.as_deref()),
            notice: None,
            current: None,
            watching: false,
            unsettled: false,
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
            let farewell =
                format!("Draft kept private · {id}\nTo continue, run tho and enter that ID.\n");
            service::emit(self.out, &farewell)?;
        }

        Ok(())
    }

    fn converse(&mut self, question: Option<&str>) -> Step<()> {
        self.masthead()?;

        if let Some(question) = question {
            let opening = format!("{}\n\n{CARET}{}\n", self.greeting, displayed(question));
            self.show(&opening)?;

            if let Some(draft) = self.begin(Brief::new(question, None, false), &Origin::Typed) {
                return self.refine(draft, "Draft saved locally");
            }
        }

        loop {
            // After a problem, repeat only the question. Enter brings back
            // the lists.
            let text = match self.notice.take() {
                Some(notice) => format!("{notice}\n\n{}\n", self.greeting),
                None => self.front(),
            };

            let line = self.ask(&text, Expect::Text)?;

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
                Entry::Draft(id) => match self.drafts.load(id) {
                    Ok(draft) => return self.refine(draft, "Draft reopened"),
                    Err(error) => self.report("Cannot open", &error),
                },
                Entry::Open(argument) => {
                    if let Some((brief, origin)) = self.reopen(argument)?
                        && let Some(draft) = self.begin(Ok(brief), &origin)
                    {
                        return self.refine(draft, "New draft saved locally from that file");
                    }
                }
                Entry::Question(text) => {
                    if let Some(draft) = self.begin(Brief::new(text, None, false), &Origin::Typed) {
                        return self.refine(draft, "Draft saved locally");
                    }
                }
            }
        }
    }

    // Shown before the lists, which may have to wait for an owner.
    fn masthead(&mut self) -> Step<()> {
        let mut text = greeting::BANNER.to_owned();

        if let Some(label) = self.place.label() {
            text.push_str(&format!("\n{label}"));
        }

        text.push_str("\n\n");
        self.show(&text)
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

        parts.push(self.greeting.to_owned());
        parts.push(format!("{HINTS}\n"));
        parts.join("\n\n")
    }

    // The receipt follows the commit. Without one there is only a reason.
    fn begin(&mut self, brief: Result<Brief, Error>, origin: &Origin) -> Option<Draft> {
        let created = brief.and_then(|brief| {
            self.drafts.create(
                &brief,
                origin,
                &Local {
                    directory: self.place.directory.as_deref(),
                    greeting: self.greeting,
                },
            )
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
    fn ask(&mut self, prompt: &str, expect: Expect) -> Step<String> {
        let caret = if expect == Expect::Name {
            format!("Name {CARET}")
        } else {
            CARET.to_owned()
        };

        let mut prompt = prompt.to_owned();

        loop {
            self.present(&prompt, &caret, expect == Expect::Confirmation)?;

            match self.line()? {
                Ok(line) if line.trim() == "q" => return Err(Leave::Quit),
                Ok(line) => {
                    self.unsettled =
                        matches!(expect, Expect::Text | Expect::Name) && !line.trim().is_empty();
                    return Ok(line);
                }
                Err(reason) => {
                    self.unsettled = true;
                    prompt = reason.to_owned();
                }
            }
        }
    }

    // The caret says that input is now accepted. A confirmation writes its
    // preview first and then drops whatever arrived before that, so a line
    // sent ahead cannot approve a file nobody has seen. Dropping before the
    // preview would let through anything that arrived while it was written.
    // Elsewhere the rest of a paste must not act on a menu it never saw.
    fn present(&mut self, prompt: &str, caret: &str, confirming: bool) -> Step<()> {
        let unsettled = std::mem::take(&mut self.unsettled);

        if confirming {
            self.show(&format!("{prompt}\n"))?;

            if self.input.discard()? {
                self.show(EARLY)?;
            }

            return self.show(caret);
        }

        let notice = if unsettled && self.input.discard()? {
            PASTED
        } else {
            ""
        };

        self.show(&format!("{notice}{prompt}\n{caret}"))
    }

    fn line(&mut self) -> Step<Result<String, &'static str>> {
        loop {
            match self.input.next(REFRESH, self.cancel)? {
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

fn problem(what: &str, error: &Error) -> String {
    format!("{what}. {}.", displayed(&error.to_string()))
}

fn unavailable(what: &str, error: &Error) -> String {
    problem(&format!("{what} unavailable"), error)
}
