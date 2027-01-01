//! Edits live in the window, not in the investigation or a second store.
//! Each provider keeps its own inputs when switching back and forth.

use std::sync::Arc;

use gpui_kit::{
    App, Context, Entity, Focusable, Role, Window,
    base::input::{InputAccessibility, InputEvent, InputState},
    prelude::*,
};
use shallowthought::experiment::desktop::{
    AgentSettings, Change, Cli, Defaults, Edit, Field, Problem, Program, Provider, VersionRead,
};

use super::{Menu, Settings};

pub(super) struct Form {
    pub source: Arc<AgentSettings>,
    fields: [Inputs; 2],
    pub selected: usize,
    pub defaults: Defaults,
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
            defaults: source.defaults.clone(),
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
        let cli = self.cli();
        let fields = self.fields();
        let model = fields.model.read(cx).value().to_string();
        let program = Program {
            executable: fields.path.read(cx).value().to_string(),
            version: fields.version.read(cx).value().to_string(),
        };
        let untouched = program == cli.initial()
            && !(fields.chosen && cli.missing)
            && (cli.saved.is_some() || !self.source.profiles.is_empty() && model.is_empty());
        let mut defaults = self.defaults.clone();

        if model.is_empty() && defaults.planner.is_none() {
            defaults.planner.clone_from(&self.source.defaults.planner);
        }

        Edit {
            provider: cli.provider,
            program: (!untouched).then_some(program),
            probe: fields.probe.clone(),
            model,
            defaults,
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

    pub fn assignments(&self) -> &Defaults {
        self.preview().map_or(&self.defaults, |c| &c.defaults)
    }

    pub fn problem(&self, field: Field) -> Option<String> {
        match self.checked.as_ref()? {
            Err(problem) if problem.field == field => Some(problem.to_string()),
            Ok(change) if field == Field::Defaults => change.blocker().map(str::to_owned),
            _ => None,
        }
    }

    pub fn select(&mut self, index: usize) {
        // A pending new model only exists for the currently selected provider.
        self.selected = index;
        self.menu = None;
        self.clear_new_names();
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
        self.manual_version();
        let fields = self.fields();
        let original = self.cli().initial();

        let version = if original.executable == fields.path.read(cx).value().as_ref() {
            original.version
        } else {
            String::new()
        };

        fields
            .version
            .update(cx, |input, cx| input.set_value(version, window, cx));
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

    pub fn model_changed(&mut self) {
        self.clear_new_names();
        self.defaults.planner = None;
    }

    fn clear_new_names(&mut self) {
        let saved = &self.source.profiles;

        for (name, before) in [
            (&mut self.defaults.planner, &self.source.defaults.planner),
            (&mut self.defaults.reviewer, &self.source.defaults.reviewer),
        ] {
            if name
                .as_ref()
                .is_some_and(|n| !saved.iter().any(|(other, _)| other == n))
            {
                name.clone_from(before);
            }
        }
    }
}

pub(super) struct Inputs {
    pub path: Entity<InputState>,
    pub version: Entity<InputState>,
    probe: Option<VersionRead>,
    pub model: Entity<InputState>,
    chosen: bool,
}

impl Inputs {
    fn new(cli: &Cli, window: &mut Window, cx: &mut Context<Settings>) -> Self {
        let mut program = cli.initial();

        // A single-line editor would strip separators from a saved path,
        // potentially showing (and later running) a different program.
        if program.executable.chars().any(char::is_control) {
            program = Program::default();
        }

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
        }
    }
}
