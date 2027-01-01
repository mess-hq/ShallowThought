//! Edits live in the window, not in the investigation or a second store.
//! Each provider keeps its own inputs when switching back and forth.

use std::sync::Arc;

use gpui_kit::{
    App, Context, Entity, Focusable, Role, Window,
    base::input::{InputAccessibility, InputEvent, InputState},
    prelude::*,
};
use shallowthought::experiment::desktop::{
    AgentSettings, Change, Cli, Defaults, Edit, Field, InstallationEdit, Problem, Program,
    Provider, VersionRead,
};

use super::{Menu, Settings};

pub(super) struct Form {
    pub source: Arc<AgentSettings>,
    shared: Defaults,
    fields: [Inputs; 2],
    pub selected: usize,
    pub menu: Option<Menu>,
    pub checked: Option<Result<Arc<Change>, Problem>>,
}

impl Form {
    pub fn new(source: AgentSettings, window: &mut Window, cx: &mut Context<Settings>) -> Self {
        let [codex, claude] = &source.providers;
        let selected = usize::from(
            claude.missing
                || (!codex.missing
                    && codex.saved.is_none()
                    && (claude.saved.is_some()
                        || codex.detected.is_empty() && !claude.detected.is_empty())),
        );
        let fields = source
            .providers
            .each_ref()
            .map(|cli| Inputs::new(cli, window, cx));
        Self {
            selected,
            fields,
            shared: source.defaults.clone(),
            source: Arc::new(source),
            menu: None,
            checked: None,
        }
    }

    pub fn cli(&self) -> &Cli {
        &self.source.providers[self.selected]
    }

    pub fn fields(&self) -> &Inputs {
        &self.fields[self.selected]
    }

    pub fn edit(&self, cx: &App) -> Edit {
        let model = self.fields().model.read(cx).value().to_string();
        let installations = self
            .source
            .providers
            .iter()
            .zip(&self.fields)
            .filter_map(|(cli, fields)| {
                let active = cli.provider == self.cli().provider;

                // An existing profile may need a CLI that was never declared.
                // Only an unused, unconfigured alternative is exploratory.
                if !active && cli.saved.is_none() && cli.affected.is_empty() {
                    return None;
                }

                let adopting = active && !model.is_empty();
                let required = active && self.source.profiles.is_empty() && cli.saved.is_none();
                Some((
                    cli.provider,
                    fields.installation(cli, adopting || required, cx),
                ))
            })
            .collect();
        Edit {
            provider: self.cli().provider,
            installations,
            model,
            defaults: self.defaults(),
        }
    }

    pub fn change(&self) -> Option<&Arc<Change>> {
        self.preview().filter(|c| c.blocker().is_none())
    }

    fn preview(&self) -> Option<&Arc<Change>> {
        self.checked.as_ref()?.as_ref().ok()
    }

    pub fn profiles(&self) -> &[(String, String)] {
        self.preview()
            .map_or(&self.source.profiles, |c| &c.profiles)
    }

    pub fn assignments(&self) -> Defaults {
        self.preview()
            .map_or_else(|| self.defaults(), |c| c.defaults.clone())
    }

    fn defaults(&self) -> Defaults {
        let fields = self.fields();
        // A model asks Setup to resolve a planner for this provider only.
        // Clearing it reveals the last choice made across the whole visit.
        Defaults {
            planner: if fields.planner_from_model {
                None
            } else {
                self.shared.planner.clone()
            },
            reviewer: fields
                .pending_reviewer
                .clone()
                .or_else(|| self.shared.reviewer.clone()),
        }
    }

    pub fn problem(&self, field: Field) -> Option<String> {
        match self.checked.as_ref()? {
            Err(problem) if problem.field == field => Some(problem.to_string()),
            Ok(change) if field == Field::Defaults => change.blocker().map(str::to_owned),
            _ => None,
        }
    }

    pub fn select(&mut self, index: usize) {
        self.selected = index;
        self.menu = None;
    }

    pub fn set_path(&mut self, path: String, window: &mut Window, cx: &mut App) {
        self.fields[self.selected].chosen = true;
        let fields = self.fields();

        if fields.path.read(cx).value().as_ref() != path {
            fields
                .path
                .update(cx, |input, cx| input.set_value(path, window, cx));
            self.path_changed(window, cx);
        }

        window.focus(&self.fields().path.focus_handle(cx), cx);
    }

    pub fn path_changed(&mut self, window: &mut Window, cx: &mut App) {
        let fields = &mut self.fields[self.selected];
        fields.chosen = true;
        fields.probe = None;
        // Returning to the same path does not identify the file that answered a probe.
        fields
            .version
            .update(cx, |input, cx| input.set_value("", window, cx));
    }

    pub fn manual_version(&mut self) {
        self.fields[self.selected].probe = None;
    }

    pub fn probed(&mut self, result: VersionRead, window: &mut Window, cx: &mut App) {
        let fields = &mut self.fields[self.selected];
        fields.version.update(cx, |input, cx| {
            input.set_value(result.number.clone(), window, cx)
        });
        fields.probe = Some(result);
    }

    pub fn choose_role(&mut self, menu: Menu, value: &str) {
        // Saved profiles are available on both tabs. A pending name belongs
        // only to the provider that will create it.
        let shared = value.is_empty() || self.source.profiles.iter().any(|(n, _)| n == value);

        if shared {
            let name = (!value.is_empty()).then(|| value.to_owned());
            match menu {
                Menu::Planner => self.shared.planner = name,
                Menu::Reviewer => self.shared.reviewer = name,
                _ => return,
            }
        }

        for (index, fields) in self.fields.iter_mut().enumerate() {
            if shared || index == self.selected {
                match menu {
                    Menu::Planner => fields.planner_from_model = !shared,
                    Menu::Reviewer => fields.pending_reviewer = (!shared).then(|| value.to_owned()),
                    _ => {}
                }
            }
        }
    }

    pub fn model_changed(&mut self, cx: &App) {
        let fields = &mut self.fields[self.selected];
        let model = fields.model.read(cx).value().to_string();

        if fields.last_model == model {
            return;
        }

        fields.planner_from_model = !model.is_empty();
        fields.last_model = model;
        fields.pending_reviewer = None;
    }
}

pub(super) struct Inputs {
    pub path: Entity<InputState>,
    pub version: Entity<InputState>,
    probe: Option<VersionRead>,
    pub model: Entity<InputState>,
    chosen: bool,
    planner_from_model: bool,
    pending_reviewer: Option<String>,
    last_model: String,
}

impl Inputs {
    fn initial(cli: &Cli) -> Program {
        let program = cli.initial();

        // A single-line editor would strip separators from a saved path,
        // potentially showing a different program. Compare edits against
        // the same blank fields so an untouched declaration stays on disk.
        if program.executable.chars().any(char::is_control) {
            return Program::default();
        }

        program
    }

    fn new(cli: &Cli, window: &mut Window, cx: &mut Context<Settings>) -> Self {
        let program = Self::initial(cli);

        let mut field = |kind, label: &'static str, hint: &'static str, value: String| {
            let input = cx.new(|cx| {
                let mut input = InputState::new(window, cx)
                    .placeholder(hint)
                    .default_value(value);
                input.set_accessibility(
                    InputAccessibility::new(Some(Role::TextInput)).with_label(Some(label.into())),
                );
                input
            });
            let provider = cli.provider;
            cx.subscribe_in(&input, window, move |this, _, event, window, cx| {
                if matches!(event, InputEvent::Change) {
                    this.edited(provider, kind, window, cx);
                }

                cx.notify();
            })
            .detach();
            input
        };

        Self {
            path: field(
                Field::Executable,
                "Executable",
                "Absolute path to the CLI",
                program.executable,
            ),
            version: field(
                Field::Version,
                "CLI version",
                match cli.provider {
                    Provider::Codex => "0.179.0",
                    Provider::Claude => "2.1.353",
                },
                program.version,
            ),
            model: field(
                Field::Model,
                "Model ID",
                if cli.affected.is_empty() {
                    "Enter an exact model ID"
                } else {
                    "Keep existing profiles"
                },
                String::new(),
            ),
            chosen: false,
            probe: None,
            planner_from_model: false,
            pending_reviewer: None,
            last_model: String::new(),
        }
    }

    fn installation(&self, cli: &Cli, adopt: bool, cx: &App) -> InstallationEdit {
        let program = Program {
            executable: self.path.read(cx).value().to_string(),
            version: self.version.read(cx).value().to_string(),
        };
        // The displayed absolute path can stand for a saved bare command.
        // Choosing that exact file deliberately pins it. Opening does not.
        let changed = self.chosen || adopt || program != Self::initial(cli);
        InstallationEdit {
            program: changed.then_some(program),
            probe: self.probe.clone(),
        }
    }
}
