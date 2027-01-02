//! Route keys to the active document. Keep the multiline editor in charge
//! of text input, including unfinished composition.

use gpui_kit::{
    Context, Div, KeyDownEvent, ScrollHandle, Window,
    base::input::{Escape, IndentInline, MovePageDown, MovePageUp, OutdentInline},
    point,
    prelude::*,
    px,
};

use super::Investigation;
use crate::theme::column;

impl Investigation {
    pub(super) fn keyboard(&self, cx: &Context<Self>) -> Div {
        column()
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
            .when(self.review.editing(cx), |root| {
                root.capture_action(cx.listener(|this, _: &Escape, window, cx| {
                    this.cancel_form(window, cx);
                    cx.stop_propagation();
                }))
                .capture_action(cx.listener(|this, _: &MovePageDown, _, cx| {
                    Self::scroll(this.review.scroll(), "pagedown", cx)
                }))
                .capture_action(cx.listener(|this, _: &MovePageUp, _, cx| {
                    Self::scroll(this.review.scroll(), "pageup", cx)
                }))
            })
            .capture_key_down(cx.listener(Self::keys))
    }

    fn keys(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        let modifiers = event.keystroke.modifiers;

        if modifiers.secondary(cx) && key == "," {
            if !event.is_held {
                self.open_settings(window, cx);
            }

            cx.stop_propagation();
            return;
        }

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
            self.reader_key(event, window, cx);
        }
    }

    pub(super) fn scroll(scroll: &ScrollHandle, key: &str, cx: &mut Context<Self>) {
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
}
