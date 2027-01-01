//! GPUI owns focus, in-flight UI state and scrolling. The client is moved
//! into a background task while saving, preparing or reading an offer.

mod composer;
mod reader;
#[cfg(all(test, feature = "native-test"))]
mod tests;

use gpui_kit::{
    App, Context, Entity, FocusHandle, Focusable, FontWeight, KeyDownEvent, Role, ScrollHandle,
    Window, WindowControlArea,
    base::input::{
        Escape, IndentInline, InputAccessibility, InputEvent, MovePageDown, MovePageUp,
        OutdentInline, TextareaState,
    },
    div, img, point,
    prelude::*,
    px, rgb,
};
use shallowthought::experiment::desktop::Disclosure;

use crate::{
    model::{Activation, Client, Page, Work},
    theme::{Art, Palette, column, heading, row},
};

pub struct Investigation {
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
    inspect_button: FocusHandle,
    start_button: FocusHandle,
    last_focus: Option<FocusHandle>,
    keyboard_offer: Option<String>,
    reader: FocusHandle,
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
                .placeholder("Type a question…")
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
        cx.observe_window_activation(window, |this, _, _| this.press.clear())
            .detach();
        let view = cx.weak_entity();
        window.on_window_should_close(cx, move |_, cx| {
            view.update(cx, |this, cx| this.try_close(cx))
                .unwrap_or(true)
        });
        let this = Self {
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
            inspect_button: cx.focus_handle().tab_stop(true),
            start_button: cx.focus_handle().tab_stop(true),
            last_focus: None,
            keyboard_offer: None,
            reader,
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

        if self.client.is_none()
            || editor.is_composing()
            || editor.value().as_ref() != self.page.text
        {
            return None;
        }

        self.page.offer.as_ref()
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

        self.page = page;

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

    fn observe(&self, window: &Window, cx: &Context<Self>) {
        let Some(interval) = self.page.refresh_after() else {
            return;
        };

        let delay = cx.background_executor().timer(interval);
        cx.spawn_in(window, async move |view, cx| {
            delay.await;
            let _ = view.update_in(cx, |this, window, cx| {
                this.dispatch(Work::Refresh, window, cx)
            });
        })
        .detach();
    }

    fn try_close(&mut self, cx: &mut Context<Self>) -> bool {
        if self.client.is_none() && self.page.reading.is_none() {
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

    fn keys(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        let modifiers = event.keystroke.modifiers;

        if modifiers.secondary(cx) && matches!(key, "w" | "q") {
            if !event.is_held && self.try_close(cx) {
                window.remove_window();
            }

            cx.stop_propagation();
            return;
        }

        if key == "escape" && self.expanded && !self.editor.read(cx).is_composing() {
            self.toggle(window, cx);
            cx.stop_propagation();
            return;
        }

        if self.expanded && matches!(key, "pageup" | "pagedown") {
            self.page_request(key, cx);
        } else if self.page.reading.is_some() {
            Self::scroll(&self.document, key, cx);
        }
    }

    fn scroll(scroll: &ScrollHandle, key: &str, cx: &mut Context<Self>) {
        let page = scroll.bounds().size.height * 0.85;
        let y = scroll.offset().y;

        let next = match key {
            "up" => y + px(48.),
            "down" => y - px(48.),
            "pageup" => y + page,
            "pagedown" => y - page,
            "home" => px(0.),
            "end" => -scroll.max_offset().y,
            _ => return,
        };

        scroll.set_offset(point(px(0.), next.clamp(-scroll.max_offset().y, px(0.))));
        cx.stop_propagation();
        cx.notify();
    }

    fn header(&self, width: f32) -> impl IntoElement {
        let mac = cfg!(target_os = "macos");
        column()
            .flex_none()
            .w_full()
            .child(
                row()
                    .bg(rgb(self.color.header))
                    .w_full()
                    .h(px(58.))
                    .pl(px(if mac { 102. } else { 24. }))
                    .gap(px(11.))
                    .window_control_area(WindowControlArea::Drag)
                    .child(img(self.art.seal.clone()).size(px(34.)))
                    .child(
                        heading(if width < 500. { 19. } else { 24. })
                            .text_color(rgb(0xfff4dd))
                            .child("Shallow Thought"),
                    )
                    .when(self.page.reading.is_some() && width >= 740., |bar| {
                        bar.child(
                            div()
                                .ml(px(12.))
                                .pl(px(22.))
                                .border_l_1()
                                .border_color(rgb(0x92705a))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(0xefdabe))
                                .child("Investigation"),
                        )
                    }),
            )
            .children(
                [(0xbf4215, 2.), (0xffb74d, 3.), (0x205a4b, 3.)]
                    .map(|(c, h)| div().h(px(h)).w_full().bg(rgb(c))),
            )
    }
}

impl Render for Investigation {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let width = f32::from(window.viewport_size().width);
        let height = f32::from(window.viewport_size().height);

        if self.page.reading.is_none() {
            self.reveal_focus(window, cx);
        }

        let content = match &self.page.reading {
            Some(record) => self.reading(record, width).into_any_element(),
            None => self.composer(width, height, window, cx).into_any_element(),
        };

        column()
            .size_full()
            .bg(rgb(self.color.canvas))
            .text_color(rgb(self.color.ink))
            .text_size(px(16.))
            .line_height(px(24.))
            .capture_action(|_: &IndentInline, window, cx| {
                window.focus_next(cx);
                cx.stop_propagation();
            })
            .capture_action(|_: &OutdentInline, window, cx| {
                window.focus_prev(cx);
                cx.stop_propagation();
            })
            // Textarea translates keys into actions before raw key dispatch.
            .when(
                self.expanded && !self.editor.read(cx).is_composing(),
                |root| {
                    root.capture_action(cx.listener(|this, _: &MovePageDown, _, cx| {
                        this.page_request("pagedown", cx)
                    }))
                    .capture_action(
                        cx.listener(|this, _: &MovePageUp, _, cx| this.page_request("pageup", cx)),
                    )
                    .capture_action(cx.listener(
                        |this, _: &Escape, window, cx| {
                            this.toggle(window, cx);
                            cx.stop_propagation();
                        },
                    ))
                },
            )
            .capture_key_down(cx.listener(Self::keys))
            .child(self.header(width))
            .child(content)
    }
}
