//! Present the brief and role instructions without trying to predict what
//! the proposed method, if any, will contain.

use gpui_kit::{
    Context, Div, FontWeight, MouseButton, Role, SharedString, TestSupportExt, base::Scrollbar,
    div, prelude::*, px, rgb,
};
use shallowthought::experiment::desktop::{Agent, Disclosure};

use super::Investigation;
use crate::theme::{MONO, Palette, column, heading, label, row};

impl Investigation {
    pub(super) fn request(
        &self,
        offer: Option<&Disclosure>,
        width: f32,
        height: f32,
        cx: &Context<Self>,
    ) -> Div {
        let c = self.color;
        let close = row()
            .id("close-request")
            .test_support()
            .role(Role::Button)
            .aria_label("Hide request")
            .justify_center()
            .size(px(30.))
            .rounded_full()
            .cursor_pointer()
            .text_color(rgb(c.muted))
            .text_size(px(23.))
            .hover(|s| s.bg(rgb(c.wash)))
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .on_click(cx.listener(Self::inspect))
            .child("⊗");

        let body = match offer {
            Some(d) => details(c, d),
            None => div().child(
                "Details will appear here when your question is saved and the profiles are ready.",
            ),
        };

        column()
            .flex_none()
            .w(px(width))
            .h(px(height))
            .bg(rgb(c.field))
            .border_1()
            .border_color(rgb(c.rule))
            .rounded(px(11.))
            .child(
                row()
                    .flex_none()
                    .px(px(24.))
                    .py(px(19.))
                    .justify_between()
                    .child(heading(if width < 360. { 22. } else { 27. }).child("Request details"))
                    .child(close),
            )
            .child(
                column()
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .child(
                        column()
                            .id("request-scroll")
                            .test_support()
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.details)
                            .px(px(24.))
                            .pb(px(26.))
                            .child(body.flex_none().w_full()),
                    )
                    .child(Scrollbar::vertical(&self.details)),
            )
    }
}

fn details(c: Palette, d: &Disclosure) -> Div {
    column().gap(px(16.))
        .child(label(c.muted).child(format!("Draft revision {}  ·  {} calls max  ·  {} s total", d.revision, d.calls, d.seconds)))
        .child(recipient(c, "1    Planner", &d.planner))
        .child(div().child(format!("“{}”", d.question)))
        .when_some(d.escaped_question.as_deref(), |view, text| {
            view.child(raw(c, "Formatting shown as escapes", text))
        })
        .child(div().text_color(rgb(c.muted))
            .child("Question only. No project path, file inventory, excerpts or attachments."))
        .child(recipient(c, "2    Methodology reviewer", &d.reviewer))
        .child("A fresh session receives the question and a valid proposal if one is saved, within the same deadline.")
        .child(div().text_color(rgb(c.accent)).font_weight(FontWeight::SEMIBOLD)
            .child("No tools or experiments authorized."))
        .child(raw(c, "Exact brief", &d.brief))
        .child(block(c, "Planner instructions", &d.planner_instructions))
        .child(block(c, "Reviewer instructions", d.review_instructions))
        .child(block(c, "Grant", d.grant))
        .child(block(c, "Request ID", &d.id))
        .child(raw(c, "Exact planner input", &d.planner_input))
        .child(raw(c, "Planner response schema", d.planner_schema))
        .child(raw(c, "Reviewer response schema", d.review_schema))
}

fn recipient(c: Palette, title: &'static str, agent: &Agent) -> Div {
    column()
        .border_t_1()
        .border_color(rgb(c.rule))
        .pt(px(15.))
        .gap(px(5.))
        .child(
            div()
                .font_weight(FontWeight::BOLD)
                .text_color(rgb(c.accent))
                .child(title),
        )
        .child(format!("{}  ·  {}", agent.profile, agent.assignment))
        .child(label(c.muted).child(format!(
            "Configured CLI {}  ·  Cost rating {}",
            agent.cli_version, agent.cost_rating
        )))
        .when_some(agent.warning, |d, w| {
            d.child(div().text_color(rgb(c.primary)).child(w))
        })
}

fn block(c: Palette, title: &'static str, text: &str) -> Div {
    let body = SharedString::from(text.to_owned());
    column()
        .gap(px(4.))
        .child(
            div()
                .text_color(rgb(c.muted))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title),
        )
        .child(
            div()
                .id(title)
                .test_support()
                .role(Role::Label)
                .aria_label(title)
                .aria_value(body.clone())
                .w_full()
                .child(body),
        )
}

fn raw(c: Palette, title: &'static str, text: &str) -> Div {
    block(c, title, text)
        .font_family(MONO)
        .text_size(px(13.))
        .line_height(px(20.))
}
