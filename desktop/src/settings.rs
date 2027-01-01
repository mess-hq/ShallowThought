//! One non-modal, native Settings window. Its background work has no
//! reference to the editor, a planning offer or the owner.

mod controls;
mod form;
mod layout;
mod providers;
mod tasks;

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use gpui_kit::{App, Context, FocusHandle, Focusable, KeyDownEvent, ScrollHandle, Task, Window};
use shallowthought::experiment::desktop::{Change, Difference, Field, Provider};

use crate::theme::{Art, Palette};
use form::Form;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Providers,
    Defaults,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Menu {
    Executables,
    Models,
    Planner,
    Reviewer,
}

enum Action {
    Page(Page),
    Provider(usize),
    Menu(Menu),
    Select(Menu, String),
    Browse,
    Version(Provider, String),
    Save(Arc<Change>),
    Close,
    Back,
    Reload,
}

pub(crate) struct Settings {
    color: Palette,
    art: Art,
    page: Page,
    form: Option<Form>,
    checking: Option<Task<()>>,
    probe: Option<Arc<AtomicBool>>,
    probe_error: Option<String>,
    conflict: Option<Vec<Difference>>,
    error: Option<String>,
    saving: bool,
    closing: bool,
    browsing: bool,
    scroll: ScrollHandle,
    rows: Vec<FocusHandle>,
    last_focus: Option<FocusHandle>,
    cancel: FocusHandle,
    planner: FocusHandle,
    reviewer: FocusHandle,
}

impl Settings {
    pub fn new(art: Art, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let view = cx.weak_entity();
        window.on_window_should_close(cx, move |_, cx| {
            view.update(cx, |this, cx| this.try_close(cx))
                .unwrap_or(true)
        });
        cx.observe_window_appearance(window, |this, window, cx| {
            this.color = Palette::apply(window, cx);
            cx.notify();
        })
        .detach();
        // Removing a transient control must not strand Escape or Cmd-W.
        cx.on_focus_lost(window, |this, window, cx| {
            window.focus(&this.cancel, cx);
        })
        .detach();
        cx.observe_window_bounds(window, |this, _, cx| {
            this.last_focus = None;
            cx.notify();
        })
        .detach();
        let mut this = Self {
            color: Palette::apply(window, cx),
            art,
            page: Page::Providers,
            form: None,
            checking: None,
            probe: None,
            probe_error: None,
            conflict: None,
            error: None,
            saving: false,
            closing: false,
            browsing: false,
            scroll: ScrollHandle::new(),
            rows: Vec::new(),
            last_focus: None,
            cancel: cx.focus_handle().tab_stop(true),
            planner: cx.focus_handle().tab_stop(true),
            reviewer: cx.focus_handle().tab_stop(true),
        };
        this.load(window, cx);
        this
    }

    fn accepts(&self, action: &Action) -> bool {
        if self.saving || self.closing || self.browsing {
            return false;
        }

        match action {
            Action::Close => true,
            Action::Back => self.conflict.is_some(),
            Action::Reload => {
                self.conflict.is_some() || self.form.is_none() && self.error.is_some()
            }
            _ => self.conflict.is_none() && self.form.is_some(),
        }
    }

    fn act(&mut self, action: &Action, window: &mut Window, cx: &mut Context<Self>) {
        if !self.accepts(action) {
            return;
        }

        match action {
            Action::Close if self.try_close(cx) => window.remove_window(),
            Action::Close => {}
            Action::Back => {
                self.conflict = None;
                self.top();
                cx.notify();
            }
            Action::Reload => self.load(window, cx),
            Action::Browse => self.browse(window, cx),
            Action::Version(provider, file) => self.read_version(*provider, file, window, cx),
            Action::Save(checked) => self.save(checked, window, cx),
            _ => self.choose(action, window, cx),
        }
    }

    fn choose(&mut self, action: &Action, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = &mut self.form else { return };

        match action {
            Action::Page(page) => {
                self.page = *page;
                form.menu = None;
                self.top();
            }
            Action::Menu(menu) => {
                form.menu = (form.menu != Some(*menu)).then_some(*menu);
            }
            Action::Provider(index) => {
                if *index != form.selected {
                    form.select(*index);
                    self.cancel_probe();
                    self.check(window, cx);
                }
            }
            Action::Select(menu, value) if form.menu == Some(*menu) => {
                form.menu = None;

                match menu {
                    Menu::Planner => {
                        form.defaults.planner = Some(value.clone());
                        window.focus(&self.planner, cx);
                    }
                    Menu::Reviewer => {
                        form.defaults.reviewer = (!value.is_empty()).then(|| value.clone());
                        window.focus(&self.reviewer, cx);
                    }
                    Menu::Executables => {
                        form.set_path(value.clone(), window, cx);
                        self.cancel_probe();
                    }
                    Menu::Models => {
                        let model = &form.fields().model;
                        model.update(cx, |input, cx| input.set_value(value.clone(), window, cx));
                        window.focus(&model.focus_handle(cx), cx);
                        form.model_changed();
                    }
                }

                self.check(window, cx);
            }
            _ => {}
        }

        cx.notify();
    }

    fn edited(
        &mut self,
        provider: Provider,
        field: Field,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(form) = &mut self.form else { return };

        if provider != form.cli().provider {
            return;
        }

        form.menu = None;

        match field {
            Field::Executable => {
                form.path_changed(window, cx);
                self.cancel_probe();
            }
            Field::Version => {
                form.manual_version();
                self.cancel_probe();
            }
            Field::Model => form.model_changed(),
            Field::Defaults => {}
        }

        self.check(window, cx);
    }

    fn cancel_probe(&mut self) {
        self.probe_error = None;
        if let Some(probe) = &self.probe {
            probe.store(true, Ordering::Relaxed);
        }
    }

    fn try_close(&mut self, cx: &mut Context<Self>) -> bool {
        if self.saving {
            return false;
        }

        if self.probe.is_some() {
            self.closing = true;
            self.cancel_probe();
            cx.notify();
            return false;
        }

        true
    }

    fn top(&self) {
        self.scroll.set_offset(Default::default());
    }

    fn composing(&self, cx: &App) -> bool {
        self.form.as_ref().is_some_and(|form| {
            let fields = form.fields();
            [&fields.path, &fields.version, &fields.model]
                .iter()
                .any(|f| f.read(cx).is_composing())
        })
    }

    fn keys(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        let command = event.keystroke.modifiers.secondary(cx);

        if (key == "escape" && !self.composing(cx)) || (command && matches!(key, "w" | "q")) {
            if !event.is_held {
                self.act(&Action::Close, window, cx);
            }

            cx.stop_propagation();
        } else if matches!(key, "pageup" | "pagedown") {
            self.page_scroll(key == "pagedown", cx);
        }
    }
}
