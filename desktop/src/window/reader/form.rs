//! Same-window correction, reviewer-only retry and local withdrawal.
//! The send button follows the recipients and cost on every layout.

use gpui_kit::{
    Context, Div, Focusable, FontWeight, Role, TestSupportExt, Window,
    base::{SelectableText, input::Textarea},
    div,
    prelude::*,
    px, rgb,
};
use shallowthought::experiment::desktop::{Agent, Reading, ReviewDisclosure};

use super::{
    Control, Form, Investigation,
    controls::Style,
    document::{message, subhead},
    workflow::Intent,
};
use crate::theme::{MONO, Palette, column, heading, row};

impl Investigation {
    pub(super) fn form(
        &self,
        form: &Form,
        record: &Reading,
        width: f32,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let Some(plan) = &record.plan else {
            return div();
        };
        let c = self.color;
        let n = plan.revision;
        let mut body = column().pt(px(30.)).gap(px(18.)).w_full();

        match &form.intent {
            Intent::Change(_, note) => {
                let focused = note.focus_handle(cx).is_focused(window);
                body = body
                    .child(heading(if width < 440. { 28. } else { 36. }).child("Request changes"))
                    .child(div().text_color(rgb(c.muted)).text_size(px(if width < 440. { 16. } else { 18. }))
                        .child("The original plan stays in your history. A revised plan needs a fresh review."))
                    .child(subhead(c, "What should change?"))
                    .child(div().id("note").test_support().w_full().h(px(132.))
                        .rounded(px(9.)).px(px(18.)).py(px(14.))
                        .text_size(px(18.)).line_height(px(26.)).bg(rgb(c.field))
                        .border_2().border_color(rgb(if focused {c.accent} else {c.rule}))
                        .child(Textarea::new(note)))
                    .child(title(c, format!("Changes to revision {n}")));
            }
            Intent::Retry(_) => {
                let cost = if plan.prior_review_may_cost {
                    "Any earlier attempt may have incurred charges. This sends only a fresh review request."
                } else {
                    "No reviewer prompt was sent for this revision. A fresh review may incur charges."
                };

                body = body
                    .child(heading(34.).child("Retry review"))
                    .child(title(c, format!("Review of revision {n}")))
                    .child(message(c.primary, "prior-cost", cost))
                    .child(SelectableText::new("reason", record.detail.clone()));
            }
            Intent::Withdraw(id) => {
                body = body.child(heading(34.).child("Withdraw acceptance?"))
                    .child(title(c, format!("Revision {n}")))
                    .child("This retires your current decision and any evaluator drafts that depend on it. The original receipt and all earlier work stay in history.")
                    .child("Changing your mind later requires a new acceptance, even for the same plan. No provider will be contacted.")
                    .child(raw("Acceptance to withdraw", id))
                    .child(raw("Plan SHA-256", &plan.sha256));

                if let Some(d) = plan.decisions.iter().find(|d| d.id == *id) {
                    body = body.child(raw("Decision SHA-256", &d.sha256));
                }
            }
        }

        if !matches!(form.intent, Intent::Withdraw(_)) {
            body = body.child(self.terms(form, cx));
        }

        column()
            .w_full()
            .min_h((window.viewport_size().height - px(66.)).max(px(0.)))
            .justify_between()
            .gap(px(24.))
            .child(body.flex_none())
            .child(self.form_footer(&form.intent, width, cx))
    }

    fn terms(&self, form: &Form, cx: &Context<Self>) -> Div {
        let c = self.color;

        if let Some(error) = &form.error {
            return column()
                .items_start()
                .gap(px(12.))
                .child(message(c.primary, "review-error", error))
                .child(self.control(Control::Recheck, "Check terms again", Style::Link, cx));
        }

        let Some(offer) = &form.offer else {
            let prompt = if self.settings.is_some() {
                "Return from Settings to review the recipients and limits."
            } else if self.client.is_none() {
                "Checking the request…"
            } else {
                "Enter your correction to check the exact recipients, shared limit and possible charges before sending."
            };

            return div().text_color(rgb(c.muted)).child(prompt);
        };
        let mut terms = column().w_full().gap(px(9.));

        if let Some(planner) = &offer.planner {
            let mut scope =
                "Receives this note, the brief, the current plan and applicable corrections."
                    .to_owned();

            if offer.includes_discussion {
                scope.push_str(" Includes the last exchange and any unanswered requests.");
            }

            if offer.includes_critique {
                scope.push_str(" Includes the current critique.");
            }

            terms = terms.child(recipient(c, "Planner", planner, scope));
        }

        let scope = if offer.planner.is_some() {
            "Only for a replacement. Receives the brief, new plan and applicable corrections, including this note, in a fresh session."
        } else {
            "Receives the brief, this exact plan and applicable corrections in a fresh session. No planner call."
        };

        let calls = if offer.calls == 1 {
            format!("{} call", offer.calls)
        } else {
            format!("Up to {} calls", offer.calls)
        };

        let cost = format!(
            "{calls} · {} s total from admission · Charges may apply · Price unknown",
            offer.seconds
        );
        terms = terms
            .child(recipient(c, "Reviewer", &offer.reviewer, scope.into()))
            .child(message(c.accent, "review-budget", &cost))
            .child(
                row()
                    .flex_wrap()
                    .gap(px(14.))
                    .child(self.control(
                        Control::Terms,
                        "Exact request",
                        Style::Expand(form.expanded),
                        cx,
                    ))
                    .child(
                        div()
                            .text_color(rgb(c.muted))
                            .text_size(px(14.))
                            .child("No project files or tools authorized."),
                    ),
            );

        if form.expanded {
            terms = terms.child(exact(offer));
        }

        terms
    }
}

fn title(c: Palette, text: String) -> Div {
    row()
        .gap(px(16.))
        .child(heading(23.).child(text))
        .child(div().h(px(1.)).flex_1().bg(rgb(c.rule)))
}

fn recipient(c: Palette, name: &'static str, agent: &Agent, scope: String) -> Div {
    let text = format!("{name} · {} · {}", agent.profile, agent.assignment);
    column()
        .gap(px(2.))
        .child(
            div()
                .id(name)
                .test_support()
                .role(Role::Label)
                .aria_label(text.clone())
                .font_weight(FontWeight::SEMIBOLD)
                .child(SelectableText::new("agent", text)),
        )
        .child(
            div()
                .text_color(rgb(c.muted))
                .id(gpui_kit::SharedString::from(format!("scope-{name}")))
                .child(SelectableText::new("scope", scope)),
        )
        .when_some(agent.warning, |d, warning| {
            d.child(div().text_color(rgb(c.primary)).child(warning))
        })
}

fn exact(d: &ReviewDisclosure) -> Div {
    let mut details = column()
        .gap(px(12.))
        .child(raw("Request ID", &d.id))
        .child(raw("Grant", d.grant))
        .child(raw("Plan SHA-256", &d.plan_sha256));

    let config = |agent: &Agent| {
        format!(
            "CLI {} · Cost rating {}",
            agent.cli_version, agent.cost_rating
        )
    };

    if let Some(planner) = &d.planner {
        details = details.child(raw("Planner settings", &config(planner)))
            .child(raw("Exact planner input", &d.input))
            .child(raw("Planner response schema", d.schema))
            .child("The replacement does not exist yet. A fresh reviewer gets the new plan, brief and applicable corrections without the prior discussion or critique.");
    } else {
        details = details.child(raw("Exact reviewer input", &d.input));
    }

    details
        .when_some(d.escaped_input.as_deref(), |body, escaped| {
            body.child(raw("Formatting shown as escapes", escaped))
        })
        .child(raw("Reviewer settings", &config(&d.reviewer)))
        .child(raw("Reviewer instructions", d.reviewer_instructions))
        .child(raw("Reviewer response schema", d.reviewer_schema))
}

fn raw(title: &'static str, text: &str) -> Div {
    column()
        .w_full()
        .gap(px(5.))
        .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
        .child(
            div()
                .id(title)
                .test_support()
                .role(Role::Label)
                .aria_label(title)
                .aria_value(text.to_owned())
                .w_full()
                .font_family(MONO)
                .text_size(px(13.))
                .line_height(px(20.))
                .child(SelectableText::new("raw", text.to_owned())),
        )
}
