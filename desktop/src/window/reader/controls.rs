//! A click can finish on a different frame. Bind both edges to the same
//! control and display generation, including across visits to Settings.

use gpui_kit::{
    App, ClickEvent, Context, Div, FontWeight, KeyDownEvent, MouseButton, MouseDownEvent, Role,
    TestSupportExt, Window, base::A11yDisabledExt, div, prelude::*, px, rgb,
};

use super::Investigation;
use crate::theme::row;

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub(super) enum Control {
    Earlier,
    Next,
    Latest,
    Reload,
    Comparison,
    Critique,
    Details,
    Calls,
    Receipts,
    Change,
    Retry,
    Withdraw,
    Accept,
    Confirm,
    Cancel,
    Send,
    Terms,
    Recheck,
}

impl Control {
    // Repeated disclosure toggles are safe. Other actions must never
    // inherit the next click in a double click, including after a redraw.
    fn click(self, count: usize) -> bool {
        count == 1
            || matches!(
                self,
                Self::Comparison
                    | Self::Critique
                    | Self::Details
                    | Self::Calls
                    | Self::Receipts
                    | Self::Terms
            )
    }

    fn id(self) -> &'static str {
        match self {
            Self::Earlier => "earlier",
            Self::Next => "next",
            Self::Latest => "latest",
            Self::Reload => "reload-plan",
            Self::Comparison => "comparison",
            Self::Critique => "critique",
            Self::Details => "details",
            Self::Calls => "calls",
            Self::Receipts => "receipts",
            Self::Change => "change",
            Self::Retry => "retry",
            Self::Withdraw => "withdraw",
            Self::Accept => "accept",
            Self::Confirm => "confirm-withdraw",
            Self::Cancel => "cancel-review",
            Self::Send => "send-review",
            Self::Terms => "terms",
            Self::Recheck => "refresh-review",
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum Style {
    Primary,
    Secondary,
    Link,
    Expand(bool),
}

impl Investigation {
    pub(super) fn control(
        &self,
        action: Control,
        title: &'static str,
        style: Style,
        cx: &Context<Self>,
    ) -> Div {
        let c = self.color;
        let primary = matches!(style, Style::Primary);
        let link = matches!(style, Style::Link | Style::Expand(_));
        let focus = self.review.navigation.button(action, cx);
        let drawn = (self.review.epoch, action);
        let enabled = self.available(drawn, cx);

        let mut button = row()
            .id(action.id())
            .test_support()
            .role(Role::Button)
            .aria_label(title)
            .justify_center()
            .rounded(px(7.))
            .border_1()
            .border_color(rgb(if link || primary { c.canvas } else { c.rule }))
            .text_size(px(16.))
            .line_height(px(21.))
            .gap(px(9.))
            .font_weight(FontWeight::SEMIBOLD)
            .when(link, |d| {
                d.text_color(rgb(c.accent)).px(px(5.)).min_h(px(32.))
            })
            .when(!link, |d| {
                d.min_h(px(44.))
                    .min_w(px(142.))
                    .px(px(18.))
                    .py(px(8.))
                    .bg(rgb(c.field))
            })
            .when(primary, |d| {
                d.bg(rgb(c.primary)).text_color(rgb(c.on_primary))
            })
            .when(!enabled, |d| d.opacity(0.52));

        if let Style::Expand(open) = style {
            button = button
                .aria_expanded(open)
                .child(if open { "⌄" } else { "›" });
        }

        let button = button
            .when(enabled, |d| {
                d.track_focus(&focus.focus)
                    .cursor_pointer()
                    .hover(|s| {
                        if primary {
                            s.opacity(0.88)
                        } else {
                            s.bg(rgb(c.wash))
                        }
                    })
                    .focus_visible(|s| s.border_2().border_color(rgb(c.accent)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                            let skip = e.first_mouse
                                || !action.click(e.click_count)
                                || e.modifiers.modified();
                            this.press_control(drawn, false, skip, cx);
                        }),
                    )
                    .on_key_down(cx.listener(move |this, e: &KeyDownEvent, _, cx| {
                        let key = &e.keystroke;
                        let clean = matches!(key.key.as_str(), "enter" | "space")
                            && !key.modifiers.modified();
                        this.press_control(drawn, true, !clean || e.is_held, cx);
                    }))
                    .on_click(cx.listener(move |this, e, window, cx| {
                        this.release_control(drawn, e, window, cx)
                    }))
            })
            .child(div().min_w_0().child(title))
            .a11y_disabled(!enabled);

        focus.wrap(button, self.review.scroll().clone())
    }

    fn available(&self, (epoch, control): (u64, Control), cx: &App) -> bool {
        if epoch != self.review.epoch
            || self.settings.is_some()
            || self.closing
            || self.review.submitting
            || self.refresh_needed
        {
            return false;
        }

        if control == Control::Cancel {
            return self.review.form.is_some();
        }

        if self.client.is_none() {
            return false;
        }

        control != Control::Send || self.review.send_id(cx).is_some()
    }

    fn press_control(
        &mut self,
        drawn: (u64, Control),
        keyboard: bool,
        skip: bool,
        cx: &mut Context<Self>,
    ) {
        let skip = skip || (keyboard && !self.review.navigation.ready(drawn, cx));
        let current = self.available(drawn, cx).then_some(&drawn);
        self.review.press.press(current, keyboard, skip);
    }

    fn release_control(
        &mut self,
        drawn: (u64, Control),
        event: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let current = self.available(drawn, cx).then_some(&drawn);

        if self
            .review
            .press
            .release(current, event.is_keyboard())
            .is_some()
            && event.standard_click()
            && drawn.1.click(event.click_count())
            && !event.first_focus()
        {
            self.control_clicked(drawn.1, window, cx);
        }
    }
}
