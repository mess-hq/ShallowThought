//! Only a completed activation may consume the visible request. Inspecting
//! it never replaces the editor or supplies a planning grant.

use gpui_kit::{
    ClickEvent, Context, Div, Focusable, FontWeight, KeyDownEvent, MouseButton, MouseDownEvent,
    Role, TestSupportExt, Window, base::A11yDisabledExt, prelude::*, px, rgb,
};

use super::{ACTIONS, Investigation};
use crate::{model::Work, theme::row};

impl Investigation {
    pub(super) fn actions(&self, drawn: Option<&str>, width: f32, cx: &Context<Self>) -> Div {
        let c = self.color;
        let ready = drawn.is_some();

        let toggle = if self.expanded {
            "Hide request"
        } else {
            "Review request"
        };

        let stacked = width < 415.;
        let bar = row()
            .w_full()
            .mt(px(26.))
            .justify_between()
            .when(!ready && !self.expanded, |bar| bar.justify_end())
            .gap(px(12.))
            .when(stacked, |b| b.flex_col().items_start())
            .when(ready || self.expanded, |b| {
                b.child(
                    row()
                        .id("inspect")
                        .test_support()
                        .role(Role::Button)
                        .aria_label(toggle)
                        .aria_expanded(self.expanded)
                        .track_focus(&self.inspect_button)
                        .cursor_pointer()
                        .gap(px(10.))
                        .h(px(42.))
                        .px(px(5.))
                        .rounded(px(6.))
                        .text_color(rgb(c.accent))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(px(17.))
                        .hover(|s| s.bg(rgb(c.wash)))
                        .focus_visible(|s| s.bg(rgb(c.wash)))
                        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                        .on_click(cx.listener(Self::inspect))
                        .child(if self.expanded { "⌄" } else { "›" })
                        .child(toggle),
                )
            });

        let button = row()
            .id("start")
            .test_support()
            .role(Role::Button)
            .aria_label("Start investigation")
            .justify_center()
            .gap(px(10.))
            .h(px(52.))
            .w(px(if stacked { width } else { 227. }))
            .rounded(px(8.))
            .font_weight(FontWeight::SEMIBOLD)
            .bg(rgb(c.primary))
            .text_color(rgb(c.on_primary))
            .when_some(drawn, |b, id| {
                // Input can hit this frame after the model has changed.
                // Each listener must carry the terms its button displayed.
                let mouse = id.to_owned();
                let keyboard = mouse.clone();
                b.track_focus(&self.start_button)
                    .cursor_pointer()
                    .hover(|s| s.opacity(0.9))
                    .focus_visible(|s| s.border_2().border_color(rgb(c.accent)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event, _, cx| this.press_start(&mouse, event, cx)),
                    )
                    .on_key_down(
                        cx.listener(move |this, event, _, cx| this.key_start(&keyboard, event, cx)),
                    )
                    .on_click(cx.listener(Self::release_start))
            })
            .when(!ready, |b| b.opacity(0.55))
            .child("→")
            .child(if self.starting {
                "Submitting…"
            } else {
                "Start investigation"
            })
            .a11y_disabled(!ready);

        bar.child(button)
    }

    pub(in crate::window) fn toggle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.expanded = !self.expanded;
        self.press.clear();

        if !self.expanded {
            self.reveal_editor();
        }

        window.focus(&self.editor.focus_handle(cx), cx);
        cx.notify();
    }

    pub(super) fn inspect(
        &mut self,
        event: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.standard_click() {
            self.toggle(window, cx);
        }
    }

    fn press_start(&mut self, drawn: &str, event: &MouseDownEvent, cx: &Context<Self>) {
        let current = self.offer(cx).is_some_and(|o| o.id == drawn);
        self.press.press(
            current.then_some(drawn),
            false,
            event.click_count != 1 || event.first_mouse || event.modifiers.modified(),
        );
    }

    fn key_start(&mut self, drawn: &str, event: &KeyDownEvent, cx: &mut Context<Self>) {
        if self.keyboard_offer.as_deref() != Some(drawn) {
            // An intervening offer needs a fresh press on its own terms.
            self.press.clear();
            self.keyboard_offer = Some(drawn.to_owned());
            return;
        }

        if !self.visible(ACTIONS) {
            self.press.clear();
            self.document.scroll_to_item(ACTIONS);
            cx.notify();
            return;
        }

        let stroke = &event.keystroke;
        let clean =
            matches!(stroke.key.as_str(), "enter" | "space") && !stroke.modifiers.modified();
        let current = self.offer(cx).is_some_and(|o| o.id == drawn);
        self.press
            .press(current.then_some(drawn), true, event.is_held || !clean);
    }

    fn release_start(&mut self, event: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.offer(cx).map(|offer| offer.id.clone());
        if let Some(id) = self.press.release(current.as_deref(), event.is_keyboard())
            && event.standard_click()
            && event.click_count() == 1
            && !event.first_focus()
        {
            self.dispatch(Work::Start(id), window, cx);
        }
    }
}
