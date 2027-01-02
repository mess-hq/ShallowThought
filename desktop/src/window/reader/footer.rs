//! The local decision always names the revision. The send controls live
//! after the disclosure, so the terms precede consent at small sizes too.

use gpui_kit::{Context, Div, FontWeight, Role, TestSupportExt, div, prelude::*, px, rgb};
use shallowthought::experiment::desktop::{Phase, Reading};

use super::{Control, Investigation, controls::Style, workflow::Intent};
use crate::theme::{column, lock, row};

impl Investigation {
    pub(super) fn reader_footer(&self, r: &Reading, width: f32, cx: &Context<Self>) -> Div {
        let Some(p) = r.plan.as_ref() else {
            let check = matches!(r.phase, Phase::Uncertain | Phase::Unconfirmed);
            let controls =
                check.then(|| self.control(Control::Reload, "Check again", Style::Secondary, cx));
            return self.bar("No experiment has been authorized.", width, controls, None);
        };
        let n = p.revision;

        if self.review.submitting {
            return self.bar("Checking the saved record…", width, None, None);
        }

        if n != p.latest {
            let latest = self.control(Control::Latest, "Back to latest", Style::Secondary, cx);
            return self.bar("Earlier version · Read only", width, Some(latest), None);
        }

        if let Some(decision) = &p.actions.decision
            && decision.withdrawal().is_some()
        {
            let withdraw = self.control(
                Control::Withdraw,
                "Withdraw acceptance",
                Style::Secondary,
                cx,
            );

            let text = if p.accepted.is_some() {
                format!("Plan accepted · Revision {n}")
            } else {
                "Legacy decision · Withdraw before review".into()
            };

            return self.bar(&text, width, Some(withdraw), None);
        }

        let change = p
            .actions
            .change
            .as_ref()
            .map(|_| self.control(Control::Change, "Request changes", Style::Secondary, cx));

        let (text, primary) = if p.actions.decision.is_some() {
            (
                format!("Accepting revision {n} is local. No experiment will start."),
                Some(self.control(Control::Accept, "Accept plan", Style::Primary, cx)),
            )
        } else if p.actions.retry.is_some() {
            (
                format!("Review required for revision {n}. A retry may incur charges."),
                Some(self.control(Control::Retry, "Retry review", Style::Primary, cx)),
            )
        } else if change.is_none() {
            (
                p.actions.reason.to_owned(),
                Some(self.control(Control::Reload, "Check again", Style::Secondary, cx)),
            )
        } else {
            (p.actions.reason.to_owned(), None)
        };

        self.bar(&text, width, change, primary)
    }

    pub(super) fn form_footer(&self, intent: &Intent, width: f32, cx: &Context<Self>) -> Div {
        let cancel = self.control(Control::Cancel, "Cancel", Style::Secondary, cx);

        let (action, text) = match intent {
            Intent::Change(..) => (Control::Send, "Send changes"),
            Intent::Retry(_) => (Control::Send, "Send review"),
            Intent::Withdraw(_) => (Control::Confirm, "Confirm withdrawal"),
        };

        let send = self.control(action, text, Style::Primary, cx);
        self.bar("No experiment will start.", width, Some(cancel), Some(send))
    }

    fn bar(&self, text: &str, width: f32, first: Option<Div>, second: Option<Div>) -> Div {
        let c = self.color;
        let narrow = width < 670.;
        let stack = width < 395.;
        let message = row()
            .id("decision-effect")
            .test_support()
            .role(Role::Status)
            .aria_label(text.to_owned())
            .min_w_0()
            .when(narrow, |d| d.w_full())
            .gap(px(11.))
            .text_color(rgb(c.accent))
            .text_size(px(15.))
            .line_height(px(21.))
            .font_weight(FontWeight::MEDIUM)
            .child(lock(c.accent))
            .child(
                div()
                    .min_w_0()
                    .when(narrow, |d| d.flex_1())
                    .child(text.to_owned()),
            );
        let buttons = row()
            .flex_none()
            .gap(px(if stack { 6. } else { 14. }))
            .when(stack, |r| r.flex_col().w_full().items_stretch())
            .children(first)
            .children(second);

        column()
            .flex_none()
            .w_full()
            .border_t_1()
            .border_color(rgb(c.rule))
            .py(px(if narrow { 11. } else { 22. }))
            .child(
                row()
                    .w_full()
                    .gap(px(if narrow { 9. } else { 16. }))
                    .justify_between()
                    .when(narrow, |r| r.flex_col().items_start())
                    .child(message)
                    .child(buttons),
            )
    }
}
