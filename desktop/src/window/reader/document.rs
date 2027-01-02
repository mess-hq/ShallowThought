//! Lead with the comparison, pass and stop conditions, and the reviewer's
//! conclusion. Only verified fields can supply text, never controls.

use gpui_kit::{
    Context, Div, FontWeight, Role, TestSupportExt, base::SelectableText, div, prelude::*, px, rgb,
};
use shallowthought::experiment::desktop::{Concern, Phase, Plan, Reading, Section};

use super::{Control, Investigation, controls::Style};
use crate::theme::{Palette, column, heading, label, row};

impl Investigation {
    pub(super) fn document(&self, r: &Reading, cx: &Context<Self>) -> Div {
        let c = self.color;
        let (title, badge) = status(r.phase);
        let plan = r.plan.as_ref();
        let accepted = plan.is_some_and(|p| p.accepted.is_some());
        let title = if accepted { "Plan accepted" } else { title };
        let mut page = column()
            .pt(px(26.))
            .pb(px(40.))
            .gap(px(15.))
            .child(heading(36.).child(title))
            .child(
                div()
                    .text_color(rgb(c.muted))
                    .text_size(px(18.))
                    .line_height(px(27.))
                    .child(SelectableText::new("question-text", r.question.clone())),
            )
            .when_some(self.page.notice.as_ref(), |d, notice| {
                d.child(message(c.primary, "decision-notice", notice))
            })
            .child(self.byline(r, badge, cx))
            .when_some(self.review.held_note.as_ref(), |d, note| {
                d.child(section(c, "held-note", note))
            });

        if let Some(plan) = plan {
            page = page.child(self.proposal(plan, cx));
        }

        page.child(label(c.muted).mt(px(14.)).child(SelectableText::new(
            "source-id",
            format!("Request {}", r.id),
        )))
    }

    fn byline(&self, r: &Reading, badge: &'static str, cx: &Context<Self>) -> Div {
        let c = self.color;
        let normal = matches!(
            r.phase,
            Phase::Supported
                | Phase::PlanSaved
                | Phase::Reviewing
                | Phase::Planning
                | Phase::Changing
                | Phase::Admitted
        );
        let color = if normal { c.accent } else { c.primary };
        let chip = div()
            .id("phase")
            .test_support()
            .role(Role::Status)
            .aria_label(badge)
            .font_weight(FontWeight::SEMIBOLD)
            .rounded(px(6.))
            .text_color(rgb(color))
            .bg(rgb(if normal { c.wash } else { c.field }))
            .px(px(12.))
            .py(px(4.))
            .child(badge);
        let mut summary = row().w_full().flex_wrap().gap(px(11.)).child(chip);

        if let Some(p) = &r.plan {
            let revision = revision_label(p);

            summary = summary.child(
                div()
                    .id("revision")
                    .test_support()
                    .aria_label(revision.clone())
                    .text_color(rgb(c.muted))
                    .child(revision),
            );
        }

        let explanation = div()
            .id("explanation")
            .test_support()
            .aria_label(r.detail.clone())
            .text_color(rgb(if normal { c.muted } else { c.ink }))
            .child(SelectableText::new("status-detail", r.detail.clone()));
        let mut header = column().gap(px(7.));

        if normal && r.detail.len() < 48 {
            summary = summary.child(explanation);
        } else {
            header = header.child(explanation);
        }

        if let Some(p) = &r.plan {
            summary = summary.child(div().flex_1());

            if p.revision > 1 {
                summary = summary.child(self.control(
                    Control::Earlier,
                    "Earlier revision",
                    Style::Link,
                    cx,
                ));
            }

            if p.revision + 1 < p.latest {
                summary =
                    summary.child(self.control(Control::Next, "Next revision", Style::Link, cx));
            }

            if p.revision == p.latest
                && (p.actions.change.is_some()
                    || p.actions.retry.is_some()
                    || p.actions.decision.is_some())
            {
                summary = summary.child(self.control(Control::Reload, "Reload", Style::Link, cx));
            }
        }

        if let Some(reason) = r.plan.as_ref().and_then(|p| p.actions.change_limit) {
            header = header.child(message(c.primary, "change-limit", reason));
        }

        column().gap(px(6.)).child(summary).child(header)
    }

    fn proposal(&self, p: &Plan, cx: &Context<Self>) -> Div {
        let c = self.color;
        let open = &self.review.position;
        let mut page = column().gap(px(18.));

        if p.accepted.is_some() {
            let effect = if p.experiment_history {
                "This decision starts nothing. Earlier work is preserved."
            } else {
                "No experiment has started."
            };

            page = page.child(
                row()
                    .flex_wrap()
                    .gap(px(12.))
                    .child(message(c.accent, "accepted", effect))
                    .child(self.control(
                        Control::Receipts,
                        "Decision receipt",
                        Style::Expand(open.receipts),
                        cx,
                    )),
            );

            if open.receipts {
                page = page.child(self.receipts(p));
            }
        }

        if let Some(reply) = &p.reply {
            page = page.child(section(c, "planner-reply", reply));
        }

        if let Some(change) = &p.change {
            page = page.child(self.comparison(change, cx));
        }

        if let Some(a) = &p.assessment {
            for (index, concern) in a.concerns.iter().enumerate() {
                page = page.child(finding(c, index, concern));
            }
        }

        page = page.child(method(c, p));

        if let Some(a) = &p.assessment {
            page = page.child(
                column()
                    .gap(px(7.))
                    .child(subhead(c, "What this can tell you"))
                    .child(SelectableText::new("conclusion", a.conclusion.clone()))
                    .child(
                        div()
                            .text_color(rgb(c.muted))
                            .child(SelectableText::new("limits", a.limits.clone())),
                    ),
            );
        }

        page.child(self.more(p, cx))
    }
}

fn revision_label(p: &Plan) -> String {
    if p.latest == 1 {
        "Revision 1".to_owned()
    } else if p.revision == p.latest {
        format!("Revision {} of {}", p.revision, p.latest)
    } else {
        format!("Revision {} of {} · Earlier version", p.revision, p.latest)
    }
}

fn method(c: Palette, p: &Plan) -> Div {
    let mut steps = column().gap(px(19.)).pt(px(3.));

    // Keep the existing projection order for callers, but put the
    // measurements and pass thresholds together before the stopping rule.
    for (index, s) in [0, 2, 1]
        .into_iter()
        .filter_map(|i| p.method.get(i))
        .enumerate()
    {
        let mut text = column().flex_1().min_w_0().gap(px(3.)).child(
            div()
                .font_weight(FontWeight::BOLD)
                .text_size(px(18.))
                .child(s.label.clone()),
        );

        if index == 1 {
            for (i, m) in p.measurements.iter().enumerate() {
                text = text.child(SelectableText::new(("measure", i), m.body.clone()));
            }
        }

        steps = steps.child(
            row()
                .id(("method", index))
                .test_support()
                .role(Role::Group)
                .aria_label(s.label.clone())
                .aria_value(s.body.clone())
                .items_start()
                .gap(px(17.))
                .child(
                    row()
                        .flex_none()
                        .size(px(34.))
                        .justify_center()
                        .rounded_full()
                        .bg(rgb(c.wash))
                        .text_color(rgb(c.accent))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child((index + 1).to_string()),
                )
                .child(
                    text.child(
                        div()
                            .text_color(rgb(c.muted))
                            .child(SelectableText::new("method-text", s.body.clone())),
                    ),
                ),
        );
    }

    steps
}

fn finding(c: Palette, index: usize, f: &Concern) -> impl IntoElement + use<> {
    column()
        .id(("finding", index))
        .test_support()
        .aria_label(format!("{} · {}", f.severity, f.target))
        .aria_value(format!("{}\n{}", f.consequence, f.repair))
        .border_l_2()
        .border_color(rgb(c.primary))
        .pl(px(17.))
        .gap(px(4.))
        .child(
            div()
                .text_color(rgb(c.primary))
                .font_weight(FontWeight::BOLD)
                .child(format!("{} · {}", f.severity, f.target)),
        )
        .child(SelectableText::new(
            "affected",
            format!("Proposed · {}", f.proposal),
        ))
        .child(SelectableText::new(
            "concern",
            format!("Reviewer · {}", f.consequence),
        ))
        .when(!f.constraint.is_empty(), |d| {
            d.child(SelectableText::new(
                "constraint",
                format!("Your constraint · {}", f.constraint),
            ))
        })
        .child(SelectableText::new(
            "repair",
            format!("Smallest repair · {}", f.repair),
        ))
}

pub(super) fn section<Id: Into<gpui_kit::ElementId>>(
    c: Palette,
    id: Id,
    item: &Section,
) -> impl IntoElement + use<Id> {
    column()
        .gap(px(4.))
        .id(id)
        .test_support()
        .role(Role::Group)
        .aria_label(item.label.clone())
        .aria_value(item.body.clone())
        .child(
            div()
                .font_weight(FontWeight::BOLD)
                .child(item.label.clone()),
        )
        .child(
            div()
                .text_color(rgb(c.muted))
                .child(SelectableText::new("value", item.body.clone())),
        )
}

pub(super) fn message(color: u32, id: &'static str, text: &str) -> impl IntoElement + use<> {
    div()
        .id(id)
        .test_support()
        .role(Role::Status)
        .aria_label(text.to_owned())
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(color))
        .child(SelectableText::new("message", text.to_owned()))
}

pub(super) fn subhead(c: Palette, text: &'static str) -> Div {
    row()
        .gap(px(18.))
        .child(heading(23.).child(text))
        .child(div().flex_1().h(px(1.)).bg(rgb(c.rule)))
}

fn status(phase: Phase) -> (&'static str, &'static str) {
    match phase {
        Phase::Admitted => ("Preparing to plan", "Request saved"),
        Phase::Planning => ("Planning the investigation", "Planning in progress"),
        Phase::PlanSaved => ("Proposed plan", "Plan saved"),
        Phase::Reviewing => ("Checking the proposed plan", "Review in progress"),
        Phase::Changing => ("Proposed plan", "Change in progress"),
        Phase::Cancelling => ("Cancellation requested", "Cleanup pending"),
        Phase::Supported => ("Proposed plan", "Method reviewed"),
        Phase::ChangesNeeded => ("Proposed plan", "Changes needed"),
        Phase::Clarification => ("Clarification needed", "Question for you"),
        Phase::ReviewMissing => ("Proposed plan", "Review incomplete"),
        Phase::Refused => ("Request refused", "Not started"),
        Phase::Stopped => ("Planning stopped", "No plan saved"),
        Phase::Uncertain => ("Call outcome uncertain", "Do not retry"),
        Phase::Unconfirmed => ("Receipt unconfirmed", "Delivery unknown"),
    }
}
