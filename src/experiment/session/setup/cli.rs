//! Choose which installed CLI to use. Discovery reads file metadata only, so
//! the version stays what the person declares.

use std::io::Write;
use std::path::Path;

use super::{CARET, PATH_LIMIT, Runs, Session, Setup, Source, Step, diagnostic, position, problem};
use crate::experiment::{definition::agents::Status, worker::Provider};

/// One installation a person can settle on.
struct Offer {
    provider: Provider,
    executable: String,
    /// Declared earlier, so there is no need to ask again.
    version: Option<String>,
}

impl<S: Source, W: Write, R: Runs> Session<'_, S, W, R> {
    /// Settle on one installation and its declared version. A lost one is
    /// explained, and even a sole replacement for it takes a choice.
    pub(super) fn choose_cli(
        &mut self,
        setup: &mut Setup,
        replace: bool,
    ) -> Step<Option<Provider>> {
        let found = match Setup::discover(&self.path) {
            Ok(found) => found,
            Err(error) => {
                self.show(&format!("{}\n", problem("Cannot search PATH", &error)))?;
                Vec::new()
            }
        };

        let mut offers = Vec::new();
        let mut explicit = replace;

        for &provider in Setup::providers() {
            match setup.status(provider, &self.path) {
                Status::Found {
                    executable,
                    version,
                } if !replace => {
                    offers.push(Offer {
                        provider,
                        executable,
                        version: Some(version),
                    });
                    continue;
                }
                Status::Missing { executable } => {
                    explicit = true;
                    self.show(&format!(
                        "{} is configured at {}, which is missing or cannot run.\n",
                        provider.info().label,
                        diagnostic(&executable, PATH_LIMIT)
                    ))?;
                }
                _ => {}
            }

            offers.extend(
                found
                    .iter()
                    .filter(|(p, _)| *p == provider)
                    .map(|(_, file)| Offer {
                        provider,
                        executable: file.clone(),
                        version: None,
                    }),
            );
        }

        let offer = if offers.len() == 1 && !explicit {
            offers.pop()
        } else {
            self.choose_offer(offers)?
        };

        let Some(offer) = offer else { return Ok(None) };
        let located = format!(
            "Found {} at {}",
            offer.provider.info().label,
            diagnostic(&offer.executable, PATH_LIMIT)
        );

        if let Some(version) = &offer.version {
            self.show(&format!("{located} · {version}\n"))?;
            // An existing command name can resolve to another copy later.
            // Adopt the absolute path displayed for this selection.
            setup.install(offer.provider, &offer.executable, version)?;
            return Ok(Some(offer.provider));
        }

        self.show(&format!("{located}\n"))?;
        self.ask_version(setup, &offer)
    }

    fn choose_offer(&mut self, mut offers: Vec<Offer>) -> Step<Option<Offer>> {
        let mut prompt = if offers.is_empty() {
            let names: Vec<_> = Setup::providers().iter().map(|p| p.info().name).collect();
            format!("No supported CLI on PATH ({})", names.join(", "))
        } else {
            "Choose a CLI".to_owned()
        };

        for (index, offer) in offers.iter().enumerate() {
            prompt.push_str(&format!(
                "\n[{}] {} at {}",
                index + 1,
                offer.provider.info().label,
                diagnostic(&offer.executable, PATH_LIMIT)
            ));
        }

        prompt.push_str("\n[P] Enter an absolute path\n[Enter] Cancel");
        let answer = self.ask(&prompt, CARET)?;

        if answer.trim().eq_ignore_ascii_case("p") {
            return self.locate();
        }

        Ok(position(&answer, offers.len()).map(|index| offers.swap_remove(index)))
    }

    fn locate(&mut self) -> Step<Option<Offer>> {
        let executable = loop {
            let answer = self.ask("Enter the absolute path of the CLI.", "Path › ")?;
            let file = answer.trim();

            if file.is_empty() {
                return Ok(None);
            }

            if Setup::runnable(file) {
                break file.to_owned();
            }

            self.show("That is not an absolute path to a file you can run.\n")?;
        };

        let named = Path::new(&executable).file_name();
        let providers = Setup::providers();

        if let Some(&provider) = providers
            .iter()
            .find(|p| named == Some(p.info().name.as_ref()))
        {
            return Ok(Some(Offer {
                provider,
                executable,
                version: None,
            }));
        }

        let labels: Vec<_> = providers
            .iter()
            .enumerate()
            .map(|(index, p)| format!("[{}] {}", index + 1, p.info().label))
            .collect();
        let prompt = format!("Which CLI is it?\n{}\n[Enter] Cancel", labels.join("\n"));
        let answer = self.ask(&prompt, CARET)?;
        Ok(position(&answer, providers.len()).map(|index| Offer {
            provider: providers[index],
            executable,
            version: None,
        }))
    }

    fn ask_version(&mut self, setup: &mut Setup, offer: &Offer) -> Step<Option<Provider>> {
        let prompt = format!(
            "Run it with --version in another terminal to check. {}",
            offer.provider.info().version_help
        );

        loop {
            let answer = self.ask(&prompt, "CLI version › ")?;

            if answer.trim().is_empty() {
                return Ok(None);
            }

            match setup.install(offer.provider, &offer.executable, answer.trim()) {
                Ok(()) => return Ok(Some(offer.provider)),
                Err(_) => self.show("That version is not supported.\n")?,
            }
        }
    }
}
