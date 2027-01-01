use gpui_kit::{Context, Div, FontWeight, Window, div, prelude::*, px};
use shallowthought::experiment::desktop::{Field, Provider};

use super::{
    Action, Form, Menu, Settings,
    controls::{label, line, note, status, title},
};
use crate::theme::{MONO, column, row};

impl Settings {
    pub(super) fn providers(
        &self,
        form: &Form,
        width: f32,
        window: &Window,
        cx: &Context<Self>,
    ) -> Vec<Div> {
        let c = self.color;
        let first = form.source.profiles.is_empty();
        let cli = form.cli();
        let mut rows = vec![
            if first {
                title(
                    c,
                    "Configure an agent",
                    "Choose a local CLI and model for planning.",
                )
            } else {
                title(
                    c,
                    "Providers",
                    "Save installation edits together. A new model uses the selected provider.",
                )
            },
            line(c, "Provider"),
            self.provider(form, width, cx),
            self.executable(form, width, window, cx),
        ];

        if form.menu == Some(Menu::Executables) {
            rows.extend(self.options(Menu::Executables, &cli.detected, cx));
        }

        let version = self.version(form, window, cx);
        let model = self.model(form, window, cx);

        if width >= 620. {
            rows.push(row().items_start().gap(px(24.)).child(version).child(model));
        } else {
            rows.push(version);
            rows.push(model);
        }

        if form.menu == Some(Menu::Models) {
            rows.extend(self.options(Menu::Models, &cli.models, cx));
        }

        rows.push(note(
            c.muted,
            "Detection is local. Sign-in, model access and cost are unknown.",
        ));

        if !cli.affected.is_empty() {
            rows.push(
                status(
                    "affected",
                    c.accent,
                    format!("Shared by {}", cli.affected.join(", ")),
                )
                .font_weight(FontWeight::SEMIBOLD),
            );
        }

        rows.push(line(c, "Planning defaults"));
        rows.push(self.assignments(form));

        if let Some(change) = form.change()
            && (!first || form.source.providers.iter().any(|cli| cli.saved.is_some()))
            && !change.changes.is_empty()
        {
            rows.push(
                status("pending-changes", c.muted, change.changes.join("\n"))
                    .text_size(px(14.))
                    .line_height(px(20.)),
            );
        }

        rows
    }

    fn provider(&self, form: &Form, width: f32, cx: &Context<Self>) -> Div {
        let c = self.color;
        let cli = form.cli();
        let path = form.fields().path.read(cx).value();
        let missing = cli.missing
            && cli
                .saved
                .as_ref()
                .is_some_and(|p| p.executable == path.as_ref());

        let (color, message) = if missing {
            (c.primary, "Saved executable missing")
        } else if !path.is_empty() && form.problem(Field::Executable).is_some() {
            (c.primary, "Check the executable")
        } else if cli.detected.iter().any(|s| s == path.as_ref())
            || cli
                .saved
                .as_ref()
                .is_some_and(|p| p.executable == path.as_ref())
        {
            (
                c.accent,
                if cfg!(target_os = "macos") {
                    "✓  Found on this Mac"
                } else {
                    "✓  Found locally"
                },
            )
        } else if !path.is_empty() {
            (c.muted, "Custom path")
        } else if cli.detected.is_empty() {
            (c.muted, "No match on PATH")
        } else {
            (c.accent, "Choose an installation")
        };

        let providers = row()
            .gap(px(6.))
            .child(self.button("codex", "Codex CLI", Some(Action::Provider(0)), cx))
            .child(self.button("claude", "Claude Code", Some(Action::Provider(1)), cx));
        row()
            .gap(px(14.))
            .when(width < 540., |d| d.flex_col().items_start().gap(px(6.)))
            .child(providers)
            .child(status("detected", color, message).font_weight(FontWeight::SEMIBOLD))
    }

    fn executable(&self, form: &Form, width: f32, window: &Window, cx: &Context<Self>) -> Div {
        let c = self.color;
        let cli = form.cli();
        let controls = row()
            .gap(px(8.))
            .when(!cli.detected.is_empty(), |d| {
                d.child(self.button(
                    "detected-paths",
                    format!("Found ({})", cli.detected.len()),
                    Some(Action::Menu(Menu::Executables)),
                    cx,
                ))
            })
            .child(self.button("browse", "Choose…", Some(Action::Browse), cx));
        let input = self.input(&form.fields().path, window, cx);
        let mut block = column().gap(px(6.));

        if width < 540. {
            block = block.child(input.flex_none().w_full()).child(controls);
        } else {
            block = block.child(row().gap(px(10.)).child(input).child(controls));
        }

        let path = form.fields().path.read(cx).value();
        let available = if width < 540. { width } else { width - 240. };

        if path.len() as f32 * 9. + 30. > available {
            block = block.child(
                status("selected-file", c.muted, path.clone())
                    .font_family(MONO)
                    .text_size(px(13.))
                    .line_height(px(19.)),
            );
        }

        let hint = if cli.missing && cli.initial().executable == path.as_ref() {
            Some(
                "Select a replacement explicitly. Other installations will not be substituted."
                    .into(),
            )
        } else {
            form.problem(Field::Executable)
        };

        block.when_some(hint, |d, text| d.child(note(c.primary, text)))
    }

    fn version(&self, form: &Form, window: &Window, cx: &Context<Self>) -> Div {
        let c = self.color;
        let fields = form.fields();
        let path = fields.path.read(cx).value();
        let enabled = self.probe.is_none() && !path.is_empty();

        let read = if self.probe.is_some() {
            "Reading…"
        } else {
            "Read version"
        };

        let problem = self.probe_error.clone().or_else(|| {
            (!fields.version.read(cx).value().is_empty())
                .then(|| form.problem(Field::Version))
                .flatten()
        });

        column()
            .flex_1()
            .min_w_0()
            .gap(px(6.))
            .child(label("CLI version"))
            .child(
                row()
                    .gap(px(9.))
                    .child(self.input(&fields.version, window, cx))
                    .child(self.button(
                        "read-version",
                        read,
                        enabled.then(|| Action::Version(form.cli().provider, path.to_string())),
                        cx,
                    )),
            )
            .child(match problem {
                Some(text) => status("version-error", c.primary, text),
                None => note(c.muted, "Runs only the selected CLI with --version."),
            })
    }

    fn model(&self, form: &Form, window: &Window, cx: &Context<Self>) -> Div {
        let c = self.color;
        let fields = form.fields();

        let hint = if !form.source.profiles.is_empty() {
            "An ID here selects a planner. See Defaults."
        } else if form.cli().provider == Provider::Claude {
            "Use the full versioned ID."
        } else {
            "Choose a local suggestion or type an ID."
        };

        column()
            .flex_1()
            .min_w_0()
            .gap(px(6.))
            .child(label("Model ID"))
            .child(
                row()
                    .gap(px(9.))
                    .child(self.input(&fields.model, window, cx))
                    .child(self.button("models", "Models", Some(Action::Menu(Menu::Models)), cx)),
            )
            .child(match form.problem(Field::Model) {
                Some(problem) if !fields.model.read(cx).value().is_empty() => {
                    note(c.primary, problem)
                }
                _ => note(c.muted, hint),
            })
    }

    pub(super) fn assignments(&self, form: &Form) -> Div {
        let c = self.color;
        let defaults = form.assignments();
        let planner = defaults.planner.as_deref().unwrap_or("Choose a model");
        let reviewer = defaults.reviewer.as_deref().unwrap_or("Follow planner");
        let summary = format!("Planner   {planner}     ·     Methodology reviewer   {reviewer}");

        column()
            .gap(px(5.))
            .child(status("assignments", c.ink, summary))
            .child(note(
                c.muted,
                "Review uses a fresh session. Change either assignment under Defaults.",
            ))
            .when_some(form.problem(Field::Defaults), |d, why| {
                d.child(status("defaults-error", c.primary, why))
            })
    }

    pub(super) fn defaults(&self, form: &Form, width: f32, cx: &Context<Self>) -> Vec<Div> {
        let c = self.color;
        let defaults = form.assignments();
        let mut rows = vec![
            title(
                c,
                "Defaults",
                "Choose who receives new requests. Saved draft assignments stay as they are.",
            ),
            line(c, "Planning"),
        ];

        for (name, id, menu, selected, hint) in [
            (
                "Planner",
                "planner",
                Menu::Planner,
                defaults.planner.as_deref().unwrap_or("Choose a profile"),
                "Drafts the proposed investigation.",
            ),
            (
                "Methodology reviewer",
                "reviewer",
                Menu::Reviewer,
                defaults.reviewer.as_deref().unwrap_or("Follow planner"),
                "Checks the plan in a fresh session.",
            ),
        ] {
            let action = (!form.profiles().is_empty()).then_some(Action::Menu(menu));
            let button = self.button(id, selected, action, cx);
            let details = column()
                .gap(px(3.))
                .child(label(name))
                .child(note(c.muted, hint));
            let pick = row()
                .justify_between()
                .gap(px(8.))
                .when(width < 620., |d| d.flex_col().items_start())
                .child(details)
                .child(button.w(px((width * 0.48).max(250.))));
            rows.push(pick.py(px(8.)));

            if form.menu == Some(menu) {
                let mut choices = Vec::new();

                if menu == Menu::Reviewer {
                    choices.push(String::new());
                }

                choices.extend(form.profiles().iter().map(|(name, _)| name.clone()));
                rows.extend(self.options(menu, &choices, cx));
            }
        }

        rows.push(line(c, "Agent profiles"));

        if form.profiles().is_empty() {
            rows.push(div().child("Choose a provider, CLI version and model under Providers."));
        }

        for (name, assignment) in form.profiles() {
            rows.push(div().child(format!("{name}   ·   {assignment}")));
        }

        rows.push(note(
            c.muted,
            format!("Shared time limit   ·   {} seconds", form.source.seconds()),
        ));

        if let Some(change) = form.change() {
            rows.extend(
                change
                    .changes
                    .iter()
                    .map(|text| note(c.accent, text.clone())),
            );
        } else if let Some(problem) = form.problem(Field::Defaults) {
            rows.push(note(c.primary, problem));
        } else {
            rows.push(note(
                c.primary,
                "Finish configuring the agent under Providers.",
            ));
        }

        rows
    }
}
