//! Choices most people never need. Each returns to the list, and only the
//! summary can save them.

use std::io::Write;

use super::{
    CARET, Error, Pinned, Role, Runs, Session, Setup, Source, Step, numbered, pick, problem,
};
use crate::experiment::{
    definition::agents::{Cost, Pool},
    worker::Setting,
};

const COSTS: [Cost; 4] = [Cost::Low, Cost::Medium, Cost::High, Cost::Unknown];

impl<S: Source, W: Write, R: Runs> Session<'_, S, W, R> {
    pub(super) fn options(&mut self, setup: &mut Setup, pinned: &Pinned) -> Step<()> {
        loop {
            let prompt = format!(
                "\nMore options\n\
                 [1] Planner           {}\n\
                 [2] Reviewer          {}\n\
                 [3] Add a profile     {} in the catalog\n\
                 [4] Edit a profile    name, model, effort, cost rating or note\n\
                 [5] Shared limit      {} seconds\n\
                 [6] Research pool     {}\n\
                 [7] CLI installation\n\
                 [Enter] Back to the summary",
                setup.planner().unwrap_or("not chosen"),
                setup.reviewer().unwrap_or("follows planner"),
                setup.names().len(),
                setup.seconds(),
                setup.describe_pool(),
            );

            match self.ask(&prompt, CARET)?.trim() {
                "1" => self.assign(setup, Role::Planner)?,
                "2" => self.assign(setup, Role::Reviewer)?,
                "3" => {
                    if let Some(name) = self.add_profile(setup, pinned)? {
                        self.show(&format!("{name} is in the catalog. No role uses it yet.\n"))?;
                    }
                }
                "4" => self.edit_profile(setup)?,
                "5" => self.shorten(setup)?,
                "6" => self.edit_pool(setup)?,
                "7" => {
                    self.choose_cli(setup, true)?;
                }
                _ => return Ok(()),
            }
        }
    }

    /// Following and naming the same profile look alike today. They differ
    /// as soon as the planner changes, so the menu says which is which.
    fn assign(&mut self, setup: &mut Setup, role: Role) -> Step<()> {
        let names = setup.names();
        let mut prompt = numbered(&format!("Choose the {}", noun(role)), &names, setup);

        if role == Role::Reviewer {
            prompt.push_str("\n[F] Follow the planner\nA named reviewer stays when the planner changes. Either way it gets a fresh process.");
        }

        prompt.push_str("\n[Enter] Keep the current choice");
        let answer = self.ask(&prompt, CARET)?;

        if role == Role::Reviewer && answer.trim().eq_ignore_ascii_case("f") {
            return self.apply(setup.choose(role, None));
        }

        match pick(&answer, &names) {
            Some(name) => self.apply(setup.choose(role, Some(name))),
            None => Ok(()),
        }
    }

    fn edit_profile(&mut self, setup: &mut Setup) -> Step<()> {
        let names = setup.names();
        let prompt = format!(
            "{}\n[Enter] Back",
            numbered("Edit which profile?", &names, setup)
        );
        let answer = self.ask(&prompt, CARET)?;
        let Some(name) = pick(&answer, &names).cloned() else {
            return Ok(());
        };
        let mut prompt = setup.describe(&name);

        if setup.renamable(&name) {
            prompt.push_str("\n[N] Name");
        }

        prompt.push_str("\n[M] Model ID");
        let settings = setup.settings(&name);

        for setting in &settings {
            let letter = setting.letter.to_ascii_uppercase();
            prompt.push_str(&format!("\n[{letter}] {}", setting.label));
        }

        prompt.push_str("\n[C] Cost rating\n[T] Private note\n[Enter] Back");

        match self
            .ask(&prompt, CARET)?
            .trim()
            .to_ascii_lowercase()
            .as_str()
        {
            "n" if setup.renamable(&name) => self.rename(setup, &name),
            "m" => self.change_model(setup, &name),
            "c" => self.rate(setup, &name),
            "t" => self.annotate(setup, &name),
            letter => match settings.iter().find(|setting| setting.letter == letter) {
                Some(setting) => self.change_option(setup, &name, setting),
                None => Ok(()),
            },
        }
    }

    fn rename(&mut self, setup: &mut Setup, name: &str) -> Step<()> {
        let answer = self.ask("Lowercase letters, digits, - and _.", "Name › ")?;

        match answer.trim() {
            "" => Ok(()),
            new => self.apply(setup.rename(name, new)),
        }
    }

    fn change_model(&mut self, setup: &mut Setup, name: &str) -> Step<()> {
        let Some(mut profile) = setup.profile(name).cloned() else {
            return Ok(());
        };
        let prompt = format!(
            "{} A new model starts without a rating or note.",
            profile.provider.info().model_help
        );
        let answer = self.ask(&prompt, "Model ID › ")?;

        if answer.trim().is_empty() {
            return Ok(());
        }

        profile.model = answer.trim().into();
        self.apply(setup.reassign(name, profile))
    }

    fn change_option(&mut self, setup: &mut Setup, name: &str, setting: &Setting) -> Step<()> {
        let Some(profile) = setup.profile(name).cloned() else {
            return Ok(());
        };
        let choices = (setting.choices)(&profile.model).join(", ");
        let answer = self.ask(
            &format!("Type {choices} or default. A change starts without a rating or note."),
            &format!("{} › ", setting.label),
        )?;

        let value = match answer.trim() {
            "" => return Ok(()),
            "default" => None,
            word => Some(word),
        };

        match profile.with(setting, value) {
            Some(profile) => self.apply(setup.reassign(name, profile)),
            None => self.show("Not changed. That is not one of the choices.\n"),
        }
    }

    fn rate(&mut self, setup: &mut Setup, name: &str) -> Step<()> {
        let answer = self.ask(
            "Type low, medium, high or unknown. The rating is yours alone and limits no spending.",
            "Cost rating › ",
        )?;

        match COSTS.into_iter().find(|cost| cost.name() == answer.trim()) {
            Some(cost) => self.apply(setup.rate(name, cost)),
            None if answer.trim().is_empty() => Ok(()),
            None => self.show("Not changed. That is not one of the choices.\n"),
        }
    }

    fn annotate(&mut self, setup: &mut Setup, name: &str) -> Step<()> {
        let answer = self.ask(
            "One line of up to 160 bytes. It stays in your private file. Type /clear to remove it.",
            "Note › ",
        )?;

        match answer.trim() {
            "" => Ok(()),
            "/clear" => self.apply(setup.note(name, None)),
            text => self.apply(setup.note(name, Some(text))),
        }
    }

    fn shorten(&mut self, setup: &mut Setup) -> Step<()> {
        let answer = self.ask(
            "Planning and its review share this time, 1–300 seconds. Campaigns with these defaults use the same limit.",
            "Seconds › ",
        )?;

        match answer.trim().parse() {
            Ok(seconds) => self.apply(setup.limit(seconds)),
            Err(_) if answer.trim().is_empty() => Ok(()),
            Err(_) => self.show("Not changed. Type a whole number of seconds.\n"),
        }
    }

    fn edit_pool(&mut self, setup: &mut Setup) -> Step<()> {
        let mut prompt = format!("Active pool · {}", setup.describe_pool());

        for (name, pool) in setup.pools() {
            prompt.push_str(&format!("\n  {name} · {}", pool.describe()));
        }

        prompt.push_str("\nType a pool name to add, edit or activate it. Only an explicit perspectives request asks its members.");
        let answer = self.ask(&prompt, "Pool › ")?;
        let name = answer.trim();

        if name.is_empty() {
            return Ok(());
        }

        let current = setup.pools().get(name).cloned();
        let mut prompt = format!(
            "Type the members in order, separated by spaces.\nIn the catalog · {}",
            setup.names().join(", ")
        );

        if let Some(pool) = &current {
            prompt.push_str(&format!(
                "\n[K] Keep {} and make this pool active",
                pool.describe()
            ));
        }

        let answer = self.ask(&prompt, "Members › ")?;

        if let Some(pool) = current
            && answer.trim().eq_ignore_ascii_case("k")
        {
            return self.apply(setup.activate(name, pool));
        }

        let agents: Vec<_> = answer.split_whitespace().map(str::to_owned).collect();

        if agents.is_empty() {
            return Ok(());
        }

        let answer = self.ask("How many may run at the same time?", "At once › ")?;

        match answer.trim().parse() {
            Ok(max_parallel) => self.apply(setup.activate(
                name,
                Pool {
                    agents,
                    max_parallel,
                },
            )),
            Err(_) if answer.trim().is_empty() => Ok(()),
            Err(_) => self.show("Not changed. Type a whole number.\n"),
        }
    }

    fn apply(&mut self, edit: Result<(), Error>) -> Step<()> {
        match edit {
            Ok(()) => Ok(()),
            Err(error) => self.show(&format!("{}\n", problem("Not changed", &error))),
        }
    }
}

fn noun(role: Role) -> &'static str {
    match role {
        Role::Planner => "planner",
        Role::Reviewer => "reviewer",
    }
}
