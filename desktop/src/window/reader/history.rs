//! Local comparison and attribution stay with the selected revision.

use gpui_kit::{
    Context, Div, FontWeight, Role, TestSupportExt, base::SelectableText, div, prelude::*, px, rgb,
};
use shallowthought::experiment::desktop::{Plan, ReceiptAction, RevisionChange};

use super::{
    Control, Investigation,
    controls::Style,
    document::{section, subhead},
};
use crate::theme::{MONO, column, label, row};

impl Investigation {
    pub(super) fn comparison(&self, change: &RevisionChange, cx: &Context<Self>) -> Div {
        let c = self.color;
        let expanded = self.review.position.comparison;
        let mut header = column().gap(px(7.)).child(
            row()
                .w_full()
                .gap(px(9.))
                .flex_wrap()
                .child(
                    div()
                        .text_color(rgb(c.accent))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("Planner’s change"),
                )
                .child(SelectableText::new("summary", change.summary.clone()))
                .child(self.control(
                    Control::Comparison,
                    "Compare revisions",
                    Style::Expand(expanded),
                    cx,
                )),
        );

        if expanded {
            for (i, request) in change.corrections.iter().enumerate() {
                header = header.child(
                    div()
                        .id(("correction", i))
                        .test_support()
                        .aria_label("Your correction")
                        .aria_value(request.clone())
                        .child(SelectableText::new(
                            "note",
                            format!("Your correction · {request}"),
                        )),
                );
            }

            header = header.child(
                div()
                    .id("saved-diff")
                    .test_support()
                    .role(Role::Group)
                    .aria_label("Saved changes")
                    .aria_value(change.diff.clone())
                    .font_family(MONO)
                    .text_size(px(14.))
                    .line_height(px(22.))
                    .p(px(14.))
                    .rounded(px(6.))
                    .bg(rgb(c.field))
                    .child(SelectableText::new("changes", change.diff.clone())),
            );
        }

        header
    }

    pub(super) fn more(&self, p: &Plan, cx: &Context<Self>) -> Div {
        let c = self.color;
        let open = &self.review.position;
        let mut items = column()
            .items_start()
            .gap(px(11.))
            .border_t_1()
            .border_color(rgb(c.rule))
            .pt(px(11.));

        if let Some(a) = &p.assessment {
            items = items.child(self.control(
                Control::Critique,
                "Full critique",
                Style::Expand(open.critique),
                cx,
            ));

            if open.critique {
                items = items
                    .children(
                        p.critique
                            .iter()
                            .enumerate()
                            .map(|(i, s)| section(c, ("review", i), s)),
                    )
                    .child(label(c.muted).child(SelectableText::new(
                        "assessment-id",
                        format!("Reviewer {}\nAssessment SHA-256 {}", a.id, a.sha256),
                    )));
            }
        }

        items = items.child(self.control(
            Control::Details,
            "Plan details and assumptions",
            Style::Expand(open.details),
            cx,
        ));

        if open.details {
            items = items
                .children(
                    p.details
                        .iter()
                        .enumerate()
                        .map(|(i, s)| section(c, ("detail", i), s)),
                )
                .child(label(c.muted).child(SelectableText::new(
                    "plan-id",
                    format!("Plan SHA-256 {}", p.sha256),
                )));
        }

        if !p.decisions.is_empty() && p.accepted.is_none() {
            items = items.child(self.control(
                Control::Receipts,
                "Decision history",
                Style::Expand(open.receipts),
                cx,
            ));

            if open.receipts {
                items = items.child(self.receipts(p));
            }
        }

        items = items.child(self.control(
            Control::Calls,
            "Requests and possible charges",
            Style::Expand(open.calls),
            cx,
        ));

        if open.calls {
            items = items.children(
                p.calls
                    .iter()
                    .enumerate()
                    .map(|(i, s)| section(c, ("call", i), s)),
            );
        }

        let boundary = if p.experiment_history {
            "This decision cannot start or change earlier work."
        } else {
            "Proposed work only. No measurements have been made."
        };

        items.child(
            div().mt(px(12.)).text_color(rgb(c.muted))
                .child(SelectableText::new("authority",
                    format!("{boundary} Acceptance authorizes no evaluator work, file access, execution or publication. {}", p.evaluator_review))),
        )
    }

    pub(super) fn receipts(&self, p: &Plan) -> Div {
        let c = self.color;
        let mut body = column()
            .w_full()
            .gap(px(12.))
            .child(subhead(c, "Local decisions"));

        for (index, receipt) in p.decisions.iter().rev().enumerate() {
            let (action, basis) = match &receipt.action {
                ReceiptAction::Accepted {
                    reviewer,
                    assessment_sha256,
                    review_required,
                    requested,
                } => {
                    let reviewer = reviewer
                        .as_deref()
                        .unwrap_or("Legacy approval without review");
                    let assessment = assessment_sha256.as_deref().unwrap_or("Unavailable");
                    (
                        "Accepted",
                        format!(
                            "Reviewer {reviewer}\nAssessment SHA-256 {assessment}\nEvaluator review required by decision · {review_required}\nAdditional review requested · {requested}"
                        ),
                    )
                }
                ReceiptAction::Withdrawn {
                    approval,
                    approval_sha256,
                } => (
                    "Withdrawn",
                    format!("Retired {approval}\nRetired decision SHA-256 {approval_sha256}"),
                ),
            };

            let text = format!(
                "Local human · {} Unix ms\n{}\nDecision SHA-256 {}\nProposal SHA-256 {}\nPlan SHA-256 {}\n{basis}",
                receipt.decided_ms,
                receipt.id,
                receipt.sha256,
                p.source_sha256,
                receipt.plan_sha256
            );
            body = body.child(
                column()
                    .id(("decision", index))
                    .test_support()
                    .role(Role::Group)
                    .aria_label(action)
                    .aria_value(text.clone())
                    .gap(px(5.))
                    .w_full()
                    .p(px(14.))
                    .bg(rgb(c.field))
                    .rounded(px(7.))
                    .child(
                        div()
                            .font_weight(FontWeight::BOLD)
                            .child(format!("{action} · Revision {}", receipt.revision)),
                    )
                    .child(label(c.muted).child(SelectableText::new("decision-data", text))),
            );
        }

        body
    }
}
