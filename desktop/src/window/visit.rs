//! Only a weak route back to the live composer crosses the window boundary.
//! All exits, including the native close control, follow the same refresh.

use gpui_kit::{
    AnyWindowHandle, ClickEvent, Context, Div, Focusable, FontWeight, MouseButton, Role,
    Subscription, TestSupportExt, Window, div, prelude::*, px, rgb,
};

use super::Investigation;
use crate::{
    model::Work,
    settings::Settings,
    theme::{header, row, sliders},
};

pub(super) enum Visit {
    Opening,
    Open {
        handle: AnyWindowHandle,
        _closed: Subscription,
    },
}

impl Investigation {
    pub(super) fn header(&self, width: f32, cx: &Context<Self>) -> Div {
        let button = row()
            .id("settings")
            .test_support()
            .role(Role::Button)
            .aria_label("Settings")
            .focusable()
            .tab_stop(true)
            .cursor_pointer()
            .mr(px(if width < 460. { 8. } else { 26. }))
            .h(px(38.))
            .px(px(10.))
            .gap(px(9.))
            .rounded(px(6.))
            .hover(|s| s.bg(rgb(0x553f33)))
            .focus_visible(|s| s.border_1().border_color(rgb(0xffbf5a)))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(rgb(0xfff4dd))
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .on_click(cx.listener(Self::settings_clicked))
            .when(width >= 460., |d| d.child(sliders(0xfff4dd)))
            .child("Settings");
        let section = (self.page.reading.is_some() && width >= 740.).then_some("Investigation");
        header(&self.art, self.color, width, section, div().child(button))
    }

    pub(super) fn settings_clicked(
        &mut self,
        event: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.standard_click() {
            self.open_settings(window, cx);
        }
    }

    pub(super) fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.closing {
            return;
        }

        self.withdraw();

        if self.raise_settings(cx) {
            return;
        }

        self.settings = Some(Visit::Opening);
        self.settings_failed = false;
        cx.notify();
        let art = self.art.clone();
        let opened = gpui_kit::open_window(crate::options(cx, true), cx, move |window, cx| {
            cx.new(|cx| Settings::new(art, window, cx))
        });
        let parent = window.window_handle();
        cx.spawn_in(window, async move |view, cx| {
            let result = opened.await;
            let _ = view.update_in(cx, |this, window, cx| {
                let Ok((handle, _)) = result else {
                    this.open_failed(window, cx);
                    return;
                };

                if !cx.windows().contains(&handle) {
                    this.returned(window, cx);
                    return;
                }

                let weak = cx.weak_entity();
                let closed = cx.on_window_closed(move |cx, id| {
                    if id == handle.window_id() {
                        let _ = parent.update(cx, |_, window, cx| {
                            let _ = weak.update(cx, |this, cx| this.returned(window, cx));
                        });
                    }
                });
                this.settings = Some(Visit::Open {
                    handle,
                    _closed: closed,
                });
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn raise_settings(&self, cx: &mut Context<Self>) -> bool {
        if let Some(Visit::Open { handle, .. }) = &self.settings {
            let _ = handle.update(cx, |_, child, _| child.activate_window());
        }

        self.settings.is_some()
    }

    pub(super) fn withdraw(&mut self) {
        self.withdraw_review();
        self.keyboard_offer = None;
        self.press.clear();

        if let Some(client) = &mut self.client {
            client.withdraw();
        }
    }

    pub(super) fn open_failed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // This belongs to the window and must survive a draft or history refresh.
        self.settings_failed = true;
        self.returned(window, cx);
    }

    pub(super) fn settings_error(&self) -> Div {
        let message = "Could not open Settings. Try again.";
        div()
            .px(px(20.))
            .py(px(8.))
            .text_color(rgb(self.color.primary))
            .child(
                div()
                    .id("settings-unavailable")
                    .test_support()
                    .role(Role::Status)
                    .aria_label(message)
                    .child(message),
            )
    }

    fn returned(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.withdraw();
        self.settings = None;
        window.activate_window();

        if self.starting {
            // Admission can still be refused while the window is away.
            self.refresh_needed = true;
        } else if self.page.reading.is_some() {
            self.return_to_reader(window, cx);
        } else {
            let editor = self.editor.focus_handle(cx);
            window.focus(&editor, cx);
            // Preserve the live scroll position, even after keyboard navigation.
            self.last_focus = Some(editor);

            if self.client.is_none() {
                self.refresh_needed = true;
            } else if !self.page.unsaved {
                self.dispatch(Work::Refresh, window, cx);
            }
        }

        cx.notify();
    }
}
