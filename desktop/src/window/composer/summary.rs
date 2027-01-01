//! Only the frozen offer can be started. Empty composers can still show
//! the configured recipients, or explain why Settings will open.

use gpui_kit::{
    Context, Div, FontWeight, MouseButton, Role, TestSupportExt, div, prelude::*, px, rgb,
};
use shallowthought::experiment::desktop::{Agent, Disclosure, Request, SetupNeed};

use super::Investigation;
use crate::theme::{Palette, column, row, sliders};

impl Investigation {
    pub(super) fn summary(
        &self,
        offer: Option<&Disclosure>,
        width: f32,
        cx: &Context<Self>,
    ) -> Div {
        let c = self.color;
        let mut lines = column().mt(px(22.)).gap(px(6.)).w_full();

        lines = match offer {
            Some(request) => lines.child(summary(
                c,
                &request.planner,
                &request.reviewer,
                request.calls,
                request.seconds,
                request.escaped_question.is_some(),
            )),
            None if self.starting => {
                lines.child("Checking the saved revision and waiting for the owner…")
            }
            None if self.client.is_none() => lines.child("Preparing a local preview…"),
            None => match &self.page.request {
                Request::Setup(reason) => lines.child(self.setup(reason, width, cx)),
                Request::Empty(ready) => lines.child(summary(
                    c,
                    &ready.planner,
                    &ready.reviewer,
                    ready.calls,
                    ready.seconds,
                    false,
                )),
                _ => lines,
            },
        };

        if let Some(note) = &self.page.notice
            && self.client.is_some()
        {
            lines = lines.child(
                div()
                    .id(if matches!(self.page.request, Request::Setup(_)) {
                        "start-error"
                    } else {
                        "notice"
                    })
                    .test_support()
                    .role(Role::Status)
                    .aria_label(note.clone())
                    .text_color(rgb(c.primary))
                    .child(note.clone()),
            );
        }

        if self.discard_warning {
            lines = lines
                .child("Copy your edit before leaving. Close again to discard the unsaved text.");
        }

        lines
    }

    fn setup(&self, reason: &SetupNeed, width: f32, cx: &Context<Self>) -> Div {
        let c = self.color;

        let (title, help) = match reason {
            SetupNeed::FirstAgent => (
                "No AI agents configured",
                "You can write and save your question here.",
            ),
            SetupNeed::Repair(why) => ("Check your agent settings", why.as_str()),
        };

        let open = row()
            .id("open-settings")
            .test_support()
            .role(Role::Button)
            .aria_label("Open Settings")
            .track_focus(&self.open_button)
            .cursor_pointer()
            .h(px(38.))
            .px(px(6.))
            .gap(px(10.))
            .rounded(px(6.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(rgb(c.accent))
            .hover(|s| s.bg(rgb(c.wash)))
            .focus_visible(|s| s.bg(rgb(c.wash)))
            .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default())
            .on_click(cx.listener(Self::settings_clicked))
            .child("Open Settings")
            .child("›");

        column()
            .w_full()
            .gap(px(5.))
            .child(
                row()
                    .justify_between()
                    .when(width < 440., |d| d.flex_col().items_start())
                    .child(
                        row()
                            .gap(px(10.))
                            .font_weight(FontWeight::BOLD)
                            .text_size(px(18.))
                            .child(sliders(c.primary))
                            .child(
                                div()
                                    .id("notice")
                                    .test_support()
                                    .role(Role::Status)
                                    .aria_label(title)
                                    .child(title),
                            ),
                    )
                    .child(open),
            )
            .child(help.to_owned())
            .child(
                div()
                    .text_color(rgb(c.muted))
                    .child("Start investigation opens Settings first. Nothing is sent."),
            )
    }
}

fn summary(
    c: Palette,
    planner: &Agent,
    reviewer: &Agent,
    calls: usize,
    seconds: u64,
    escaped: bool,
) -> Div {
    let budget = format!(
        "Up to {} calls  ·  {} s shared deadline  ·  Charges may apply",
        calls, seconds
    );
    let mut block = column().gap(px(5.)).w_full()
        .child(recipient("Planner", planner, c))
        .child(recipient("Reviewer", reviewer, c))
        .child(div().id("budget").test_support().aria_label(budget.clone())
            .mt(px(4.)).font_weight(FontWeight::SEMIBOLD).child(budget))
        .child("The planner gets your question. A fresh reviewer also gets the plan if one is saved.")
        .child(div().text_color(rgb(c.muted)).child("Cost unknown. No files, tools or experiments authorized. Read-only controls cannot guarantee isolation."));

    if escaped {
        block = block.child(div().text_color(rgb(c.primary)).child(
            "The question contains special formatting. Review request shows those characters as escapes.",
        ));
    }

    for warning in [
        planner.warning,
        reviewer.warning.filter(|w| Some(*w) != planner.warning),
    ]
    .into_iter()
    .flatten()
    {
        block = block.child(div().text_color(rgb(c.primary)).child(warning));
    }

    block
}

fn recipient(role: &'static str, agent: &Agent, c: Palette) -> Div {
    let mut text = format!("{}  ·  {}", agent.profile, agent.assignment);

    if agent.cost_rating != "unknown" {
        text.push_str(&format!("  ·  {} cost", agent.cost_rating));
    }

    row()
        .items_start()
        .gap(px(10.))
        .child(
            div()
                .w(px(85.))
                .flex_none()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(c.accent))
                .child(role),
        )
        .child(
            div()
                .id(role)
                .test_support()
                .aria_label(text.clone())
                .flex_1()
                .min_w_0()
                .child(text),
        )
}
