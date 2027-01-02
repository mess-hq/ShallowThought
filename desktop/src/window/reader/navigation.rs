//! A focused action may be far below the fold. Reveal it on tab, and
//! require a fresh visible press if focus outlives the displayed terms.

use std::{
    cell::{Cell, RefCell},
    collections::HashMap,
    rc::Rc,
};

use gpui_kit::{
    App, Context, Div, FocusHandle, Focusable, ScrollHandle, Window, div, point, prelude::*, px,
};

use super::{Control, Investigation};

#[derive(Default)]
pub(super) struct Navigation {
    buttons: RefCell<HashMap<Control, Button>>,
    keyboard: Option<(u64, Control)>,
}

impl Navigation {
    pub(super) fn button(&self, action: Control, cx: &App) -> Button {
        self.buttons
            .borrow_mut()
            .entry(action)
            .or_insert_with(|| Button {
                focus: cx.focus_handle().tab_stop(true),
                visible: Default::default(),
                reveal: Default::default(),
            })
            .clone()
    }

    pub(super) fn ready(&mut self, drawn: (u64, Control), cx: &mut Context<Investigation>) -> bool {
        let button = self.button(drawn.1, cx);

        if !button.visible.get() {
            button.reveal.set(true);
            cx.notify();
            return false;
        }

        if self.keyboard != Some(drawn)
            && matches!(drawn.1, Control::Send | Control::Confirm | Control::Accept)
        {
            self.keyboard = Some(drawn);
            return false;
        }

        true
    }
}

impl Investigation {
    pub(in crate::window) fn reveal_control(&mut self, window: &Window, cx: &App) {
        let focus = window.focused(cx);

        if focus == self.last_focus {
            return;
        }

        self.last_focus = focus;

        if self
            .review
            .note()
            .is_some_and(|note| note.focus_handle(cx).is_focused(window))
            && window.last_input_was_keyboard()
        {
            self.review.scroll().set_offset(Default::default());
        }

        let nav = &mut self.review.navigation;
        nav.keyboard = None;

        for (id, button) in nav.buttons.get_mut() {
            if button.focus.is_focused(window) {
                nav.keyboard = Some((self.review.epoch, *id));
                button.reveal.set(window.last_input_was_keyboard());
                break;
            }
        }
    }
}

#[derive(Clone)]
pub(super) struct Button {
    pub focus: FocusHandle,
    visible: Rc<Cell<bool>>,
    reveal: Rc<Cell<bool>>,
}

impl Button {
    pub(super) fn wrap(self, element: impl IntoElement, scroll: ScrollHandle) -> Div {
        div()
            .flex_none()
            .child(element)
            .on_children_prepainted(move |children, window, _| {
                let Some(bounds) = children.first() else {
                    return;
                };
                let viewport = window.content_mask().bounds;
                let up = bounds.top() - viewport.top();
                let down = bounds.bottom() - viewport.bottom();
                let delta = up.min(px(0.)) + down.max(px(0.));
                self.visible.set(delta == px(0.));

                if self.reveal.replace(false)
                    && !self.visible.get()
                    && self.focus.is_focused(window)
                {
                    let offset = scroll.offset();
                    scroll.set_offset(point(offset.x, offset.y - delta));
                    window.refresh();
                }
            })
    }
}
