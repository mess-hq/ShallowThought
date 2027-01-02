//! The plan and its per-revision reading position survive a trip to the
//! change editor. The journal, never a button label, determines eligibility.

mod controls;
mod document;
mod footer;
mod form;
mod history;
mod navigation;
mod workflow;

use std::collections::BTreeMap;

use gpui_kit::{
    App, Context, Div, FontWeight, ScrollHandle, TestSupportExt, Window, base::Scrollbar, div, img,
    prelude::*, px, rgb,
};
use shallowthought::experiment::desktop::{Phase, Reading, Section};

use super::Investigation;
use crate::{
    model::Activation,
    theme::{column, label, row, stripe},
};
use controls::Control;
use workflow::Form;

#[derive(Default)]
struct Position {
    scroll: ScrollHandle,
    comparison: bool,
    details: bool,
    critique: bool,
    receipts: bool,
    calls: bool,
}

#[derive(Default)]
pub(super) struct Reader {
    position: Position,
    history: BTreeMap<usize, Position>,
    form: Option<Form>,
    held_note: Option<Section>,
    epoch: u64,
    navigation: navigation::Navigation,
    press: Activation<(u64, Control)>,
    pub(super) submitting: bool,
}

impl Reader {
    pub(super) fn invalidate(&mut self) {
        self.press.clear();
        self.epoch = self.epoch.wrapping_add(1);
    }

    pub(super) fn scroll(&self) -> &ScrollHandle {
        self.form
            .as_ref()
            .map_or(&self.position.scroll, |f| &f.scroll)
    }

    fn begin_send(&mut self, cx: &mut App) -> Option<String> {
        let id = self.send_id(cx)?;

        if let Some(note) = self.note() {
            note.update(cx, |n, cx| n.set_disabled(true, cx));
            // The reservation stores only the ID. Keep a copy in this
            // window in case neither admission nor release can be verified.
            self.held_note = Some(Section {
                label: format!("Correction for {id} · Copy before closing"),
                body: note.read(cx).value().to_string(),
            });
        }

        Some(id)
    }

    fn select(&mut self, before: usize, after: usize) {
        if before != after {
            let next = self.history.remove(&after).unwrap_or_default();
            self.history
                .insert(before, std::mem::replace(&mut self.position, next));
        }
    }
}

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
    pub(super) fn reading(
        &self,
        record: &Reading,
        width: f32,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let wide = width >= 940.;
        let margin = if wide { 52. } else { (width * 0.055).min(40.) };
        let available = width - 2. * margin - if wide { 272. } else { 0. };
        let scroll = self.review.scroll();

        let body = match &self.review.form {
            Some(form) => self.form(form, record, available, window, cx),
            None => self.document(record, cx),
        };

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
                            .track_scroll(scroll)
                            .child(body.w_full().max_w(px(940.)).flex_none().pr(px(14.))),
                    )
                    .child(Scrollbar::vertical(scroll)),
            )
            .when(self.review.form.is_none(), |page| {
                page.child(self.reader_footer(record, available, cx))
            });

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
            (Phase::Changing, None, None),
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
