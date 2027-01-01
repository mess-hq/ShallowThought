//! The same labeled controls handle keyboard and pointer activation.
//! Option lists open in the scrolling form so long paths have room to wrap.

use gpui_kit::{
    ClickEvent, Context, Div, Entity, Focusable, FontWeight, Role, SharedString, TestSupportExt,
    Window,
    base::{
        A11yDisabledExt,
        input::{Input, InputState},
    },
    div,
    prelude::*,
    px, rgb,
};

use super::{Action, Menu, Page, Settings};
use crate::theme::{MONO, Palette, column, heading, row, sliders};

impl Settings {
    pub(super) fn button(
        &self,
        id: impl Into<SharedString>,
        text: impl Into<SharedString>,
        action: Option<Action>,
        cx: &Context<Self>,
    ) -> Div {
        let c = self.color;
        let id = id.into();
        let text = text.into();
        let enabled = action.as_ref().is_some_and(|action| self.accepts(action));
        let primary = matches!(id.as_ref(), "save-settings" | "reload");

        let focus = match id.as_ref() {
            "cancel" | "back" => Some(&self.cancel),
            "planner" if enabled => Some(&self.planner),
            "reviewer" if enabled => Some(&self.reviewer),
            _ => None,
        };

        let selected = match &action {
            Some(Action::Page(page)) => *page == self.page,
            Some(Action::Provider(index)) => {
                self.form.as_ref().is_some_and(|f| f.selected == *index)
            }
            _ => false,
        };

        let page = match action {
            Some(Action::Page(page)) => Some(page),
            _ => None,
        };

        let tab = page.is_some();
        let option = matches!(action, Some(Action::Select(..)));

        let menu = match &action {
            Some(Action::Menu(menu)) => {
                Some(self.form.as_ref().and_then(|f| f.menu) == Some(*menu))
            }
            _ => None,
        };

        let (bg, fg) = if primary && !enabled {
            (c.disabled, c.muted)
        } else if selected {
            (c.accent, c.canvas)
        } else if primary {
            (c.primary, c.on_primary)
        } else if tab {
            (c.sidebar, c.ink)
        } else {
            (c.field, c.ink)
        };

        let button = row()
            .id(id)
            .test_support()
            .role(Role::Button)
            .aria_label(text.clone())
            .min_h(px(if tab || primary || focus == Some(&self.cancel) {
                45.
            } else {
                42.
            }))
            .when(primary, |d| d.min_w(px(145.)))
            .w_full()
            .justify_center()
            .rounded(px(7.))
            .px(px(14.))
            .py(px(8.))
            .gap(px(10.))
            .text_size(px(15.))
            .line_height(px(22.))
            .font_weight(FontWeight::SEMIBOLD)
            .bg(rgb(bg))
            .text_color(rgb(fg))
            .border_1()
            .border_color(rgb(if primary || selected || tab {
                bg
            } else {
                c.rule
            }))
            .when(tab || option, |d| d.justify_start())
            .when_some(page, |d, page| {
                d.gap(px(13.))
                    .text_size(px(16.))
                    .when(!selected, |d| d.font_weight(FontWeight::NORMAL))
                    .child(page.icon(fg))
            })
            .when(option, |d| {
                d.font_family(MONO)
                    .font_weight(FontWeight::NORMAL)
                    .text_size(px(14.))
            })
            .when_some(focus, |d, handle| d.track_focus(handle))
            .when(!enabled && !primary, |d| d.opacity(0.55))
            .when_some(action.filter(|_| enabled), |d, action| {
                d.when(focus.is_none(), |d| d.focusable().tab_stop(true))
                    .cursor_pointer()
                    .hover(|s| {
                        if primary || selected {
                            s.opacity(0.88)
                        } else {
                            s.bg(rgb(c.wash))
                        }
                    })
                    .focus_visible(|s| {
                        s.border_2()
                            .border_color(rgb(if selected { c.primary } else { c.accent }))
                    })
                    .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                        this.clicked(&action, event, window, cx);
                    }))
            })
            .child(div().min_w_0().child(text))
            .when(tab && selected, |d| {
                d.child(div().flex_1()).child(
                    div()
                        .flex_none()
                        .size(px(7.))
                        .rounded_full()
                        .bg(rgb(0xffb342)),
                )
            })
            .when_some(menu, |d, open| {
                d.aria_expanded(open)
                    .justify_between()
                    .child(if open { "⌃" } else { "⌄" })
            })
            .a11y_disabled(!enabled);

        div().flex_none().child(button)
    }

    fn clicked(
        &mut self,
        action: &Action,
        event: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // An immediate retry is valid after failure. A double-click should
        // never repeat a successful probe.
        let duplicate = matches!(action, Action::Version(..))
            && event.click_count() > 1
            && self.probe_error.is_none();

        if event.standard_click() && !duplicate {
            self.act(action, window, cx);
        }
    }

    pub(super) fn input(
        &self,
        field: &Entity<InputState>,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let c = self.color;
        let focus = field.focus_handle(cx).is_focused(window);

        column()
            .flex_1()
            .min_w_0()
            .h(px(42.))
            .justify_center()
            .px(px(13.))
            .bg(rgb(c.field))
            .rounded(px(7.))
            .border_1()
            .border_color(rgb(c.rule))
            .when(focus, |d| d.border_2().border_color(rgb(c.accent)))
            .font_family(MONO)
            .text_size(px(14.))
            .line_height(px(22.))
            .child(Input::new(field))
    }

    pub(super) fn options(&self, menu: Menu, choices: &[String], cx: &Context<Self>) -> Vec<Div> {
        let key = match menu {
            Menu::Executables => "path",
            Menu::Models => "model",
            Menu::Planner => "plan",
            Menu::Reviewer => "review",
        };

        choices
            .iter()
            .enumerate()
            .map(|(index, choice)| {
                let title = if choice.is_empty() {
                    "Follow planner".to_owned()
                } else {
                    choice.clone()
                };

                self.button(
                    format!("{key}-option-{index}"),
                    title,
                    Some(Action::Select(menu, choice.clone())),
                    cx,
                )
            })
            .collect()
    }

    pub(super) fn page_scroll(&self, down: bool, cx: &mut Context<Self>) {
        let y = self.scroll.offset().y;
        let delta = self.scroll.bounds().size.height * 0.8;
        let next = if down { y - delta } else { y + delta };
        self.scroll.set_offset(gpui_kit::point(
            px(0.),
            next.clamp(-self.scroll.max_offset().y, px(0.)),
        ));
        cx.stop_propagation();
        cx.notify();
    }
}

impl Page {
    fn icon(self, ink: u32) -> Div {
        match self {
            Page::Defaults => sliders(ink),
            Page::Providers => row()
                .w(px(20.))
                .h(px(17.))
                .rounded(px(3.))
                .border(px(1.5))
                .border_color(rgb(ink))
                .justify_center()
                .text_size(px(12.))
                .line_height(px(13.))
                .child("❯_"),
        }
    }
}

pub(super) fn title(c: Palette, text: &'static str, subtitle: &'static str) -> Div {
    column()
        .gap(px(10.))
        .mb(px(10.))
        .child(heading(33.).child(text))
        .child(div().text_color(rgb(c.muted)).child(subtitle))
}

pub(super) fn line(c: Palette, name: &'static str) -> Div {
    row()
        .gap(px(18.))
        .mt(px(6.))
        .mb(px(3.))
        .child(heading(22.).child(name))
        .child(div().flex_1().h(px(1.)).bg(rgb(c.rule)))
}

pub(super) fn label(text: &'static str) -> Div {
    div().font_weight(FontWeight::SEMIBOLD).child(text)
}

pub(super) fn note(color: u32, text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(14.))
        .line_height(px(20.))
        .text_color(rgb(color))
        .child(text.into())
}

pub(super) fn status(id: &'static str, color: u32, text: impl Into<SharedString>) -> Div {
    let text = text.into();
    div().child(
        div()
            .id(id)
            .test_support()
            .role(Role::Status)
            .aria_label(text.clone())
            .text_color(rgb(color))
            .child(text),
    )
}
