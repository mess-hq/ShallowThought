//! GPUI owns focus, in-flight UI state and scrolling. The client is moved
//! into a background task while saving, preparing or reading an offer.

mod composer;
mod keyboard;
mod reader;
#[cfg(all(test, feature = "native-test"))]
mod tests;
mod visit;

use gpui_kit::{
    App, Context, Entity, FocusHandle, Focusable, Role, ScrollHandle, Task, Window,
    base::input::{InputAccessibility, InputEvent, TextareaState},
    prelude::*,
    px, rgb,
};
use shallowthought::experiment::desktop::Disclosure;

use crate::{
    model::{Action, Activation, Client, Page, Work},
    theme::{Art, Palette},
};

pub struct Investigation {
    settings: Option<visit::Visit>,
    settings_failed: bool,
    refresh_needed: bool,
    observation: Option<Task<()>>,
    client: Option<Client>,
    page: Page,
    editor: Entity<TextareaState>,
    queued: Option<String>,
    starting: bool,
    closing: bool,
    discard_warning: bool,
    press: Activation,
    expanded: bool,
    details: ScrollHandle,
    document: ScrollHandle,
    open_button: FocusHandle,
    inspect_button: FocusHandle,
    start_button: FocusHandle,
    last_focus: Option<FocusHandle>,
    keyboard_offer: Option<Action>,
    reader: FocusHandle,
    review: reader::Reader,
    color: Palette,
    art: Art,
}

impl Investigation {
    pub fn new(
        client: Client,
        page: Page,
        art: Art,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let color = Palette::apply(window, cx);
        let editor = cx.new(|cx| {
            let mut editor = TextareaState::new(window, cx)
                .soft_wrap(true)
                .rows(3)
                .placeholder("Type your question here…")
                .default_value(page.text.clone());
            editor.set_accessibility(
                InputAccessibility::new(Some(Role::MultilineTextInput))
                    .with_label(Some("Research question".into())),
            );
            let end = page.text.len();
            editor.set_selected_range(end..end, cx);
            editor.set_readonly(page.read_only, cx);
            editor
        });
        let reader = cx.focus_handle().tab_stop(true);

        if page.reading.is_some() {
            window.focus(&reader, cx);
        } else {
            window.focus(&editor.focus_handle(cx), cx);
        }

        cx.subscribe_in(&editor, window, Self::editing).detach();
        cx.observe_window_appearance(window, |this, window, cx| {
            this.color = Palette::apply(window, cx);
            cx.notify();
        })
        .detach();
        cx.observe_window_activation(window, |this, _, cx| {
            this.press.clear();
            this.review.invalidate();
            cx.notify();
        })
        .detach();
        let view = cx.weak_entity();
        window.on_window_should_close(cx, move |_, cx| {
            view.update(cx, |this, cx| this.try_close(cx))
                .unwrap_or(true)
        });
        let mut this = Self {
            settings: None,
            settings_failed: false,
            refresh_needed: false,
            observation: None,
            client: Some(client),
            page,
            editor,
            queued: None,
            starting: false,
            closing: false,
            discard_warning: false,
            press: Activation::default(),
            expanded: false,
            details: ScrollHandle::new(),
            document: ScrollHandle::new(),
            open_button: cx.focus_handle().tab_stop(true),
            inspect_button: cx.focus_handle().tab_stop(true),
            start_button: cx.focus_handle().tab_stop(true),
            last_focus: None,
            keyboard_offer: None,
            reader,
            review: reader::Reader::default(),
            color,
            art,
        };

        this.observe(window, cx);
        this
    }

    fn editing(
        &mut self,
        editor: &Entity<TextareaState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(event, InputEvent::Change)
            && !self.starting
            && !self.page.read_only
            && self.page.reading.is_none()
        {
            self.discard_warning = false;
            self.reveal_editor();
            self.details.set_offset(Default::default());
            self.dispatch(Work::Save(editor.read(cx).value().to_string()), window, cx);
        }

        cx.notify();
    }

    fn offer(&self, cx: &App) -> Option<&Disclosure> {
        let editor = self.editor.read(cx);

        if self.starting || editor.is_composing() || editor.value().as_ref() != self.page.text {
            return None;
        }

        self.page.offer()
    }

    fn dispatch(&mut self, work: Work, window: &mut Window, cx: &mut Context<Self>) {
        self.press.clear();
        let Some(client) = self.client.take() else {
            // Never queue consent. Only newer text may replace a pending edit.
            if let Work::Save(text) = work {
                self.queued = Some(text);
            }

            return;
        };

        self.observation = None;
        self.review.invalidate();
        self.review.submitting = matches!(work, Work::Send(_) | Work::Decide(_));

        if matches!(work, Work::Start(_)) {
            self.starting = true;
            self.editor
                .update(cx, |editor, cx| editor.set_disabled(true, cx));
        }

        let job = cx.background_spawn(async move { client.run(work) });
        cx.spawn_in(window, async move |view, cx| {
            let (client, page) = job.await;
            let _ = view.update_in(cx, |this, window, cx| {
                this.complete(client, page, window, cx)
            });
        })
        .detach();
        cx.notify();
    }

    fn complete(
        &mut self,
        client: Client,
        page: Page,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.client = Some(client);

        if let Some(newest) = self.queued.take() {
            self.dispatch(Work::Save(newest), window, cx);
            return;
        }

        if self.page.reading.is_some() && self.finish_reader(&page, window, cx) {
            return;
        }

        self.page = page;

        if self.settings.is_some() {
            self.withdraw();
        }

        if self.page.read_only {
            self.expanded = false;
            self.editor
                .update(cx, |editor, cx| editor.set_readonly(true, cx));
        }

        if self.starting {
            self.after_start(window, cx);
        }

        if self.closing && self.try_close(cx) {
            window.remove_window();
            return;
        }

        if self.refresh_needed {
            self.refresh_needed = false;
            if !self.page.unsaved {
                self.dispatch(Work::Refresh, window, cx);
                return;
            }
        }

        self.observe(window, cx);
        cx.notify();
    }

    fn after_start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.starting = false;

        if self.page.reading.is_some() {
            self.expanded = false;
            self.document.set_offset(Default::default());
            window.focus(&self.reader, cx);
        } else {
            self.details.set_offset(Default::default());
            self.editor
                .update(cx, |editor, cx| editor.set_disabled(false, cx));
            window.focus(&self.editor.focus_handle(cx), cx);
        }
    }

    fn observe(&mut self, window: &Window, cx: &Context<Self>) {
        let Some(interval) = self.page.refresh_after() else {
            return;
        };

        let delay = cx.background_executor().timer(interval);
        // A newer read retires the old timer. It must never dismiss an
        // editor or replace the terms the researcher has started reading.
        self.observation = Some(cx.spawn_in(window, async move |view, cx| {
            delay.await;
            let _ = view.update_in(cx, |this, window, cx| {
                if this.settings.is_none() {
                    this.dispatch(Work::Refresh, window, cx);
                }
            });
        }));
    }

    fn try_close(&mut self, cx: &mut Context<Self>) -> bool {
        if self.raise_settings(cx) {
            return false;
        }

        if self.client.is_none() && (self.page.reading.is_none() || self.review.submitting) {
            self.closing = true;
            return false;
        }

        self.closing = false;

        if self.page.unsaved && !self.discard_warning {
            self.discard_warning = true;
            cx.notify();
            return false;
        }

        true
    }
}

impl Render for Investigation {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let width = f32::from(window.viewport_size().width);
        let height = f32::from(window.viewport_size().height);

        if self.page.reading.is_none() {
            self.reveal_focus(window, cx);
        } else {
            self.reveal_control(window, cx);
        }

        let content = match &self.page.reading {
            Some(record) => self.reading(record, width, window, cx).into_any_element(),
            None => self.composer(width, height, window, cx).into_any_element(),
        };

        self.keyboard(cx)
            .size_full()
            .bg(rgb(self.color.canvas))
            .text_color(rgb(self.color.ink))
            .text_size(px(16.))
            .line_height(px(24.))
            .child(self.header(width, cx))
            .when(self.settings_failed, |root| {
                root.child(self.settings_error())
            })
            .child(content)
    }
}
