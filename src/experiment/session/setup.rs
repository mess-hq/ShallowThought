//! Guided private settings, the same at a draft and in `tho setup`. Every
//! change stays in memory until one explicit save, which grants nothing.

mod cli;
mod offer;
mod options;

use std::collections::BTreeMap;
use std::io::Write;
use std::sync::atomic::{AtomicBool, Ordering};

use super::{
    CARET, Error, Input, Leave, Managed, Place, Runs, Session, Setting, Source, Step, diagnostic,
    invalid, problem,
};
use crate::experiment::{
    definition::agents::{Role, Setup, Status},
    worker::{Options, Profile, Provider},
};

pub(super) use offer::Offered;

const CANCELLED: &str = "Setup cancelled. No settings saved.";
const REPAIR: &str = "Setup never replaces settings it cannot use. Correct them, or move environment.toml aside and run tho setup again.";
const PATH_LIMIT: usize = 4096;

/// Names a draft already uses, with the models they mean there.
type Pinned = BTreeMap<String, Profile>;

enum Finish {
    /// The settings on disk are the ones that were shown.
    Settled(&'static str),
    Cancelled,
    Refused(String),
}

/// Edits private defaults on the real terminal, without a question.
pub(crate) fn run(out: &mut impl Write, cancel: &AtomicBool) -> Result<(), Error> {
    let setting = Setting::new(Place::at(None))?;
    Session::new(Input::stdin(), out, Managed, setting, cancel).run_setup()
}

impl<S: Source, W: Write, R: Runs> Session<'_, S, W, R> {
    /// `tho setup`. It ends after the save.
    pub(super) fn run_setup(mut self) -> Result<(), Error> {
        let finish = self
            .show("Set up a planning agent. Nothing is sent.\n\n")
            .and_then(|()| self.configure(&Pinned::new()));

        let text = match finish {
            Ok(Finish::Settled(text)) => text,
            Ok(Finish::Cancelled) | Err(Leave::Quit) => CANCELLED,
            Ok(Finish::Refused(reason)) => return Err(invalid(reason)),
            Err(Leave::Lost) => return Ok(()),
            Err(Leave::Failed(error)) => return Err(error),
        };

        super::service::emit(self.out, &format!("{text}\n"))?;
        Ok(())
    }

    fn configure(&mut self, pinned: &Pinned) -> Step<Finish> {
        let mut setup = match Setup::open(&self.library.home) {
            Ok(setup) => setup,
            Err(error) => {
                let reason = problem("Cannot use the private settings", &error);
                return Ok(Finish::Refused(format!("{reason} {REPAIR}")));
            }
        };

        if !self.equip(&mut setup, pinned)? {
            return Ok(Finish::Cancelled);
        }

        loop {
            let (text, ready) = self.summary(&setup);
            let save = if ready { "[Y] Save defaults   " } else { "" };
            let prompt = format!("\n{text}\n[A] More options   {save}[Enter] Cancel");
            let answer = self.ask(&prompt, CARET)?.trim().to_ascii_lowercase();

            match answer.as_str() {
                "a" => self.options(&mut setup, pinned)?,
                "y" if ready => break,
                _ => return Ok(Finish::Cancelled),
            }
        }

        if self.cancel.load(Ordering::Relaxed) {
            return Err(Leave::Quit);
        }

        Ok(match setup.save() {
            Ok(true) => Finish::Settled("Defaults saved. Nothing sent."),
            Ok(false) => Finish::Settled("Nothing changed. Nothing written or sent."),
            Err(error) => Finish::Refused(problem("Not saved", &error)),
        })
    }

    /// Ask only for what a planner still lacks.
    fn equip(&mut self, setup: &mut Setup, pinned: &Pinned) -> Step<bool> {
        if let Some(name) = setup.planner().map(str::to_owned) {
            if let Some(profile) = setup.profile(&name) {
                let provider = profile.provider;

                if matches!(setup.status(provider, &self.path), Status::Found { .. }) {
                    return Ok(true);
                }

                return self.restore_planner(setup, provider, pinned);
            }

            self.show(&format!("Planner {name} is not in [agents].\n"))?;
        }

        let usable = setup.usable(&self.path);

        if !usable.is_empty() {
            let mut prompt = numbered("Choose a planner", &usable, setup);
            prompt.push_str("\n[N] Add another agent\n[Enter] Cancel");
            let answer = self.ask(&prompt, CARET)?;

            if let Some(name) = pick(&answer, &usable) {
                setup.choose(Role::Planner, Some(name))?;
                return Ok(true);
            }

            if !answer.trim().eq_ignore_ascii_case("n") {
                return Ok(false);
            }
        }

        let Some(name) = self.add_profile(setup, pinned)? else {
            return Ok(false);
        };
        setup.choose(Role::Planner, Some(&name))?;
        Ok(true)
    }

    // The planner keeps its model if its own CLI comes back. Another CLI
    // needs another model, which makes it a different agent.
    fn restore_planner(
        &mut self,
        setup: &mut Setup,
        provider: Provider,
        pinned: &Pinned,
    ) -> Step<bool> {
        let Some(chosen) = self.choose_cli(setup, false)? else {
            return Ok(false);
        };

        if chosen != provider {
            let Some(name) = self.ask_model(setup, chosen, pinned)? else {
                return Ok(false);
            };
            setup.choose(Role::Planner, Some(&name))?;
        }

        Ok(true)
    }

    fn add_profile(&mut self, setup: &mut Setup, pinned: &Pinned) -> Step<Option<String>> {
        // A CLI is shared by every profile for its provider. Abandoning the
        // new model must also discard any replacement chosen on the way.
        let mut pending = setup.clone();
        let Some(provider) = self.choose_cli(&mut pending, false)? else {
            return Ok(None);
        };
        let Some(name) = self.ask_model(&mut pending, provider, pinned)? else {
            return Ok(None);
        };
        *setup = pending;
        Ok(Some(name))
    }

    fn ask_model(
        &mut self,
        setup: &mut Setup,
        provider: Provider,
        pinned: &Pinned,
    ) -> Step<Option<String>> {
        loop {
            let answer = self.ask(provider.info().model_help, "Model ID › ")?;

            if answer.trim().is_empty() {
                return Ok(None);
            }

            let profile = Profile {
                provider,
                model: answer.trim().into(),
                options: Options::default(),
            };

            match setup.add(profile, pinned) {
                Ok(name) => return Ok(Some(name)),
                Err(error) => self.show(&format!("{}\n", problem("Cannot add profile", &error)))?,
            }
        }
    }

    /// Everything a save would keep, what it could disturb and what nobody
    /// has checked. The flag says whether these bytes can be saved.
    fn summary(&self, setup: &Setup) -> (String, bool) {
        let mut rows = Vec::new();
        let mut row = |label: &str, text: &str| rows.push(format!("{label:<14}{text}"));
        let describe = |name: Option<&str>| name.map_or("not chosen".into(), |n| setup.describe(n));

        row("Planner", &describe(setup.planner()));
        row(
            "Reviewer",
            &setup
                .reviewer()
                .map_or("Follows planner in a fresh process".to_owned(), |name| {
                    format!("{} · fresh process", setup.describe(name))
                }),
        );

        if !setup.pools().is_empty() {
            row("Research pool", &setup.describe_pool());
        }

        row("Limit", &format!("{} seconds shared", setup.seconds()));
        row(
            "Save to",
            &diagnostic(&setup.file().to_string_lossy(), PATH_LIMIT),
        );
        row(
            "Not checked",
            "CLI version, sign-in, model access and billing",
        );

        if setup.exists() {
            let changes = setup.changes();

            if !changes.is_empty() {
                rows.push(format!("Changes\n  {}", changes.join("\n  ")));
                rows.push("Open previews may expire and pending calls may stop. Nothing is retried or redirected.".into());
            }
        } else {
            rows.extend(setup.cli_changes());
            rows.extend(
                setup
                    .spares()
                    .iter()
                    .map(|spare| format!("{:<14}{spare}", "Also saved")),
            );
        }

        if let Some(reason) = setup.blocker(&self.path) {
            rows.push(format!("A proposal would still stop here. {reason}."));
        }

        let text = setup.text();

        if let Err(error) = &text {
            rows.push(problem("Cannot save", error));
        }

        (rows.join("\n"), text.is_ok())
    }
}

fn numbered(title: &str, names: &[String], setup: &Setup) -> String {
    let mut prompt = title.to_owned();

    for (index, name) in names.iter().enumerate() {
        prompt.push_str(&format!("\n[{}] {}", index + 1, setup.describe(name)));
    }

    prompt
}

/// An answer names an entry or gives its number.
fn pick<'a>(answer: &str, names: &'a [String]) -> Option<&'a String> {
    position(answer, names.len())
        .and_then(|index| names.get(index))
        .or_else(|| names.iter().find(|name| *name == answer.trim()))
}

fn position(answer: &str, count: usize) -> Option<usize> {
    let index = answer.trim().parse::<usize>().ok()?.checked_sub(1)?;
    (index < count).then_some(index)
}
