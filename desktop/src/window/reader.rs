//! The document is read-only, including while a saved proposal is awaiting
//! its critique. A provider's prose cannot add actions to this view.

use gpui_kit::{
    Div, FontWeight, Role, TestSupportExt, base::Scrollbar, div, img, prelude::*, px, rgb,
};
use shallowthought::experiment::desktop::{Phase, Plan, Reading, Section};

use super::Investigation;
use crate::theme::{Palette, column, heading, label, row, stripe};

#[derive(Debug, PartialEq, Eq)]
enum Portrait {
    Investigating,
    Reviewing,
}

// A plan can remain readable after the review stops or its outcome becomes uncertain.
fn portrait(phase: Phase, has_plan: bool) -> Option<Portrait> {
    match (phase, has_plan) {
        (Phase::Planning, false) => Some(Portrait::Investigating),
        (Phase::PlanSaved | Phase::Reviewing | Phase::Supported | Phase::ChangesNeeded, true) => {
            Some(Portrait::Reviewing)
        }
        _ => None,
    }
}

impl Investigation {
    pub(super) fn reading(&self, record: &Reading, width: f32) -> Div {
        let c = self.color;
        let wide = width >= 940.;
        let margin = if wide { 52. } else { (width * 0.055).min(40.) };
        let page = column()
            .track_focus(&self.reader)
            .size_full()
            .min_w_0()
            .px(px(margin))
            .child(
                column()
                    .relative()
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .child(
                        column()
                            .id("reader")
                            .test_support()
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.document)
                            .child(
                                document(c, record)
                                    .w_full()
                                    .max_w(px(940.))
                                    .flex_none()
                                    .pr(px(14.)),
                            ),
                    )
                    .child(Scrollbar::vertical(&self.document)),
            )
            .child(
                div()
                    .w_full()
                    .border_t_1()
                    .border_color(rgb(c.rule))
                    .py(px(if wide { 27. } else { 16. }))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(c.accent))
                    .child("Planning only. The plan and any experiment require separate approval."),
            );

        row()
            .items_start()
            .w_full()
            .flex_1()
            .min_h_0()
            .when(wide, |d| d.child(self.sidebar(record)))
            .child(page)
    }

    fn sidebar(&self, r: &Reading) -> Div {
        let c = self.color;
        let image = portrait(r.phase, r.plan.is_some()).map(|pose| match pose {
            Portrait::Investigating => &self.art.working,
            Portrait::Reviewing => &self.art.review,
        });

        column()
            .h_full()
            .w(px(272.))
            .flex_none()
            .justify_between()
            .px(px(16.))
            .py(px(28.))
            .bg(rgb(c.sidebar))
            .border_r_1()
            .border_color(rgb(c.rule))
            .child(
                column()
                    .gap(px(17.))
                    .w_full()
                    .pt(px(25.))
                    .child(label(c.muted).pl(px(16.)).child("INVESTIGATION"))
                    .child(
                        div()
                            .bg(rgb(c.accent))
                            .text_color(rgb(c.canvas))
                            .rounded(px(8.))
                            .px(px(16.))
                            .py(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(short_question(&r.question)),
                    ),
            )
            .child(
                column()
                    .items_center()
                    .gap(px(12.))
                    .when_some(image, |d, image| d.child(img(image.clone()).size(px(146.))))
                    .child(
                        row()
                            .gap(px(10.))
                            .child(stripe(9.))
                            .child(label(c.muted).child("MESS")),
                    ),
            )
    }
}

fn short_question(question: &str) -> String {
    let text = question.split_whitespace().collect::<Vec<_>>().join(" ");

    if text.len() <= 40 {
        return text;
    }

    let prefix = &text[..text.floor_char_boundary(38)];
    format!(
        "{}…",
        prefix.rsplit_once(' ').map_or(prefix, |(words, _)| words)
    )
}

fn document(c: Palette, r: &Reading) -> Div {
    let (title, badge) = status(r.phase);
    let mut page = column()
        .pt(px(32.))
        .pb(px(38.))
        .gap(px(18.))
        .child(heading(36.).child(title))
        .child(
            div()
                .text_color(rgb(c.muted))
                .text_size(px(18.))
                .line_height(px(27.))
                .child(r.question.clone()),
        );

    let color = match r.phase {
        Phase::Supported
        | Phase::PlanSaved
        | Phase::Reviewing
        | Phase::Planning
        | Phase::Admitted => c.accent,
        _ => c.primary,
    };

    let chip = div()
        .id("phase")
        .test_support()
        .role(Role::Status)
        .aria_label(badge)
        .font_weight(FontWeight::SEMIBOLD)
        .rounded(px(7.))
        .text_color(rgb(color))
        .px(px(12.))
        .py(px(4.))
        .when(color == c.accent, |d| d.bg(rgb(c.wash)))
        .when(color != c.accent, |d| d.bg(rgb(c.field)))
        .child(badge);
    let mut summary = row().flex_wrap().gap(px(13.)).child(chip);

    if let Some(plan) = &r.plan {
        summary = summary.child(
            div()
                .text_color(rgb(c.muted))
                .child(format!("Revision {}", plan.revision)),
        );
    }

    summary = summary.child(
        div()
            .id("explanation")
            .test_support()
            .aria_label(r.detail.clone())
            .child(r.detail.clone()),
    );
    page = page.child(summary);

    if let Some(plan) = &r.plan {
        page = page.child(proposal(c, plan, r.phase));
    }

    page.child(
        label(c.muted)
            .mt(px(18.))
            .child(format!("Request {}", r.id)),
    )
}

fn status(phase: Phase) -> (&'static str, &'static str) {
    match phase {
        Phase::Admitted => ("Preparing to plan", "Request saved"),
        Phase::Planning => ("Planning the investigation", "Planning in progress"),
        Phase::PlanSaved => ("Proposed plan", "Plan saved"),
        Phase::Reviewing => ("Checking the proposed plan", "Review in progress"),
        Phase::Cancelling => ("Cancellation requested", "Cleanup pending"),
        Phase::Supported => ("Proposed plan", "Method reviewed"),
        Phase::ChangesNeeded => ("Proposed plan", "Changes needed"),
        Phase::Clarification => ("Clarification needed", "Question for you"),
        Phase::ReviewMissing => ("Proposed plan", "Review unavailable"),
        Phase::Refused => ("Request refused", "Not started"),
        Phase::Stopped => ("Planning stopped", "No plan saved"),
        Phase::Uncertain => ("Call outcome uncertain", "Do not retry"),
        Phase::Unconfirmed => ("Receipt unconfirmed", "Delivery unknown"),
    }
}

fn proposal(c: Palette, plan: &Plan, phase: Phase) -> Div {
    let mut content = column().gap(px(22.)).pt(px(12.));

    if phase == Phase::Reviewing {
        content = content.child(subhead(c, "Plan saved"));
    }

    for (i, item) in plan.method.iter().enumerate() {
        content = content.child(
            row()
                .id(("method", i))
                .test_support()
                .role(Role::Group)
                .aria_label(item.label.clone())
                .items_start()
                .gap(px(18.))
                .child(
                    row()
                        .flex_none()
                        .size(px(34.))
                        .justify_center()
                        .rounded_full()
                        .bg(rgb(c.wash))
                        .text_color(rgb(c.accent))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child((i + 1).to_string()),
                )
                .child(section(c, item).flex_1().min_w_0()),
        );
    }

    if !plan.critique.is_empty() {
        content = content
            .child(subhead(c, "Methodology review"))
            .children(plan.critique.iter().map(|s| section(c, s)));
    }

    content
        .child(subhead(c, "Plan details"))
        .children(plan.details.iter().map(|s| section(c, s)))
}

fn section(c: Palette, item: &Section) -> Div {
    column()
        .gap(px(6.))
        .child(
            div()
                .font_weight(FontWeight::BOLD)
                .text_size(px(18.))
                .child(item.label.clone()),
        )
        .child(
            div()
                .text_color(rgb(c.muted))
                .text_size(px(17.))
                .line_height(px(26.))
                .child(item.body.clone()),
        )
}

fn subhead(c: Palette, text: &'static str) -> Div {
    row()
        .mt(px(10.))
        .gap(px(18.))
        .child(heading(24.).child(text))
        .child(div().flex_1().h(px(1.)).bg(rgb(c.rule)))
}

#[cfg(test)]
mod tests {
    use super::{Phase, Portrait, portrait};

    #[test]
    fn reader_portrait_requires_a_matching_phase_and_plan_state() {
        use Portrait::{Investigating, Reviewing};

        for (phase, without_plan, with_plan) in [
            (Phase::Admitted, None, None),
            (Phase::Planning, Some(Investigating), None),
            (Phase::PlanSaved, None, Some(Reviewing)),
            (Phase::Reviewing, None, Some(Reviewing)),
            (Phase::Cancelling, None, None),
            (Phase::Supported, None, Some(Reviewing)),
            (Phase::ChangesNeeded, None, Some(Reviewing)),
            (Phase::Clarification, None, None),
            (Phase::ReviewMissing, None, None),
            (Phase::Refused, None, None),
            (Phase::Stopped, None, None),
            (Phase::Uncertain, None, None),
            (Phase::Unconfirmed, None, None),
        ] {
            assert_eq!(
                portrait(phase, false),
                without_plan,
                "{phase:?} without plan"
            );
            assert_eq!(portrait(phase, true), with_plan, "{phase:?} with plan");
        }
    }
}
