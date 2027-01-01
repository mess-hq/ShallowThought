//! Only the explicitly chosen program may run. Never bind a result to a
//! selection that replaced it, even if the operator picked the same path again.

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use gpui_kit::{Context, Focusable, PathPromptOptions, Window, prelude::*};
use shallowthought::experiment::desktop::{AgentSettings, Change, Provider, SaveError};

use super::{Form, Page, Settings};

impl Settings {
    pub(super) fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.form = None;
        self.checking = None;
        self.probe_error = None;
        self.conflict = None;
        self.error = None;
        self.page = Page::Providers;
        self.top();
        window.focus(&self.cancel, cx);
        let load = cx.background_spawn(async { AgentSettings::open() });
        cx.spawn_in(window, async move |view, cx| {
            let result = load.await;
            let _ = view.update_in(cx, |this, window, cx| {
                match result {
                    Ok(source) => {
                        let form = Form::new(source, window, cx);
                        let fields = form.fields();

                        let focus = if fields.path.read(cx).value().is_empty() || form.cli().missing
                        {
                            &fields.path
                        } else if fields.version.read(cx).value().is_empty() {
                            &fields.version
                        } else {
                            &fields.model
                        };

                        window.focus(&focus.focus_handle(cx), cx);
                        this.form = Some(form);
                        this.check(window, cx);
                    }
                    Err(error) => {
                        this.error = Some(format!("Cannot read environment.toml. {error}"));
                    }
                }

                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn check(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(form) = &mut self.form else { return };
        self.error = None;
        form.checked = None;
        let source = Arc::clone(&form.source);
        let edit = form.edit(cx);
        let job = cx.background_spawn(async move { source.prepare(&edit).map(Arc::new) });
        // Dropping the previous task retires its result. Only this check
        // can re-enable Save for the inputs currently on screen.
        self.checking = Some(cx.spawn_in(window, async move |view, cx| {
            let checked = job.await;
            let _ = view.update(cx, |this, cx| {
                if let Some(form) = &mut this.form {
                    form.checked = Some(checked);
                }

                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(super) fn save(&mut self, change: &Arc<Change>, window: &Window, cx: &mut Context<Self>) {
        let current = self.form.as_ref().and_then(Form::change);

        if !current.is_some_and(|c| Arc::ptr_eq(c, change))
            || self.probe.is_some()
            || self.composing(cx)
        {
            return;
        }

        self.saving = true;
        self.error = None;
        let candidate = Arc::clone(change);
        let job = cx.background_spawn(async move { candidate.save() });
        cx.spawn_in(window, async move |view, cx| {
            let result = job.await;
            let _ = view.update_in(cx, |this, window, cx| {
                this.saving = false;

                match result {
                    Ok(_) => window.remove_window(),
                    Err(SaveError::Conflict(rows)) => {
                        this.conflict = Some(rows);
                        this.top();
                        window.focus(&this.cancel, cx);
                    }
                    Err(error) => {
                        this.error = Some(error.to_string());
                        this.top();
                    }
                }

                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn browse(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.cancel_probe();
        self.browsing = true;
        let selection = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Choose executable".into()),
        });
        cx.spawn_in(window, async move |view, cx| {
            let result = selection.await;
            let _ = view.update_in(cx, |this, window, cx| {
                this.browsing = false;
                let Some(form) = &mut this.form else { return };

                match result {
                    Ok(Ok(Some(paths))) => {
                        if let Some(file) = paths.first().and_then(|p| p.to_str())
                            && !file.chars().any(char::is_control)
                        {
                            form.set_path(file.into(), window, cx);
                            this.check(window, cx);
                        } else {
                            this.error = Some("Choose a file with a printable UTF-8 path.".into());
                        }
                    }
                    Ok(Ok(None)) => {}
                    _ => {
                        this.error =
                            Some("Cannot open the file chooser. Enter the path manually.".into())
                    }
                }

                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn read_version(
        &mut self,
        provider: Provider,
        file: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(form) = &self.form else { return };

        if self.probe.is_some()
            || self.composing(cx)
            || provider != form.cli().provider
            || file != form.fields().path.read(cx).value().as_ref()
        {
            return;
        }

        window.focus(&form.fields().version.focus_handle(cx), cx);
        let file = file.to_owned();
        self.probe_error = None;
        let cancel = Arc::new(AtomicBool::new(false));
        self.probe = Some(Arc::clone(&cancel));
        let job = cx.background_spawn(async move { provider.read_version(&file, &cancel) });
        cx.spawn_in(window, async move |view, cx| {
            let result = job.await;
            let _ = view.update_in(cx, |this, window, cx| {
                let stopped = this
                    .probe
                    .take()
                    .is_none_or(|flag| flag.load(Ordering::Relaxed));
                cx.notify();

                if this.closing {
                    window.remove_window();
                    return;
                }

                if stopped {
                    return;
                }

                let Some(form) = &mut this.form else { return };
                match result {
                    Ok(version) => {
                        form.probed(version, window, cx);
                        this.check(window, cx);
                    }
                    Err(error) => this.probe_error = Some(error.to_string()),
                }
            });
        })
        .detach();
        cx.notify();
    }
}
