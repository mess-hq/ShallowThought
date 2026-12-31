//! One stable editor. Inspection swaps the illustration for a scrollable
//! panel without moving the action or rebuilding the input entity.

mod actions;
mod request;

use gpui_kit::{
    App, Context, Div, Focusable, FontWeight, Role, TestSupportExt, Window, base::input::Textarea,
    div, img, prelude::*, px, rgb,
};
use shallowthought::experiment::desktop::{Agent, Disclosure};

use super::Investigation;
use crate::theme::{Palette, SERIF, column, heading, label, row, stripe};

// Immediate children of the scrollable column below. GPUI reveals just
// enough of a child to keep its controls on screen during keyboard use.
const EDITOR: usize = 1;
const ACTIONS: usize = 3;
const REQUEST: usize = 4;

impl Investigation {
    pub(super) fn composer(
        &self,
        width: f32,
        height: f32,
        window: &Window,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let wide = width >= 985.;

        let margin = if wide {
            (width * 0.057).round()
        } else {
            (width * 0.055).min(44.)
        };

        let body = (width - 2. * margin).min(if wide { 1260. } else { 710. });
        let gap = if wide { (body * 0.045).round() } else { 24. };
        let left = if wide { (body * 0.55).round() } else { body };
        let right = if wide { body - left - gap } else { body };

        let top = if wide {
            ((height - 650.) * 0.36).clamp(28., 110.)
        } else {
            32.
        };

        let offer = self.offer(cx);
        let request_height = (height - 208.).clamp(328., 740.);
        let panel = column()
            .id("composer")
            .flex_none()
            .h_full()
            .min_w_0()
            .w(px(left))
            .overflow_y_scroll()
            .track_scroll(&self.document)
            .pt(px(top))
            .pb(px(40.))
            .child(title(self.color, left, self.page.read_only).flex_none())
            .child(self.field(window, cx).flex_none())
            .child(self.summary(offer).flex_none())
            .child(
                self.actions(offer.map(|o| o.id.as_str()), left, cx)
                    .flex_none(),
            )
            .when(!wide && self.expanded, |d| {
                d.child(self.request(offer, right, request_height, cx).mt(px(gap)))
            });

        row()
            .flex_1()
            .min_h_0()
            .w_full()
            .justify_center()
            .items_start()
            .gap(px(gap))
            .child(panel)
            .when(wide && self.expanded, |d| {
                d.child(self.request(offer, right, request_height, cx).mt(px(top)))
            })
            .when(wide && !self.expanded, |d| {
                d.child(self.hero(right).mt(px(top)))
            })
    }

    pub(super) fn reveal_focus(&mut self, window: &Window, cx: &App) {
        let focus = window.focused(cx);

        if focus == self.last_focus {
            return;
        }

        self.last_focus = focus;
        let start = self.start_button.is_focused(window);
        // GPUI may redraw a dirty window inside key dispatch. Remember the
        // offer that received keyboard focus before that redraw.
        self.keyboard_offer = if start {
            self.offer(cx).map(|o| o.id.clone())
        } else {
            None
        };

        if start || self.inspect_button.is_focused(window) {
            self.document.scroll_to_item(ACTIONS);
        } else if !self.expanded && self.editor.focus_handle(cx).is_focused(window) {
            self.reveal_editor();
        }
    }

    pub(super) fn reveal_editor(&self) {
        self.document.scroll_to_item(EDITOR);
    }

    fn visible(&self, item: usize) -> bool {
        let viewport = self.document.bounds();
        let y = self.document.offset().y;
        self.document
            .bounds_for_item(item)
            .is_some_and(|b| b.top() + y >= viewport.top() && b.bottom() + y <= viewport.bottom())
    }

    pub(super) fn page_request(&self, key: &str, cx: &mut Context<Self>) {
        if self.document.bounds_for_item(REQUEST).is_some() && !self.visible(REQUEST) {
            self.document.scroll_to_item(REQUEST);
            cx.stop_propagation();
            cx.notify();
        } else {
            Self::scroll(&self.details, key, cx);
        }
    }

    fn field(&self, window: &Window, cx: &App) -> Div {
        let c = self.color;
        let focused = self.editor.focus_handle(cx).is_focused(window);

        let border = if self.page.unsaved {
            c.primary
        } else if focused {
            c.accent
        } else {
            c.rule
        };

        let status = if self.starting {
            "Checking request…"
        } else if self.client.is_none() {
            "Saving locally…"
        } else if self.page.unsaved {
            "Not saved"
        } else if self.page.read_only {
            "Read only"
        } else if self.page.text.is_empty() {
            "Private draft"
        } else {
            "✓  Saved locally"
        };

        column()
            .w_full()
            .mt(px(24.))
            .h(px(170.))
            .rounded(px(11.))
            .border_2()
            .border_color(rgb(border))
            .bg(rgb(c.field))
            .px(px(20.))
            .py(px(17.))
            .justify_between()
            .child(
                div()
                    .id("question")
                    .test_support()
                    .w_full()
                    .h(px(100.))
                    .text_size(px(20.))
                    .line_height(px(30.))
                    .child(Textarea::new(&self.editor)),
            )
            .child(
                row()
                    .justify_between()
                    .text_size(px(14.))
                    .text_color(rgb(c.muted))
                    .child(
                        div()
                            .text_color(rgb(c.accent))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(if self.page.read_only {
                                "Saved locally"
                            } else {
                                "Question only"
                            }),
                    )
                    .child(
                        div()
                            .id("save-status")
                            .test_support()
                            .role(Role::Status)
                            .aria_label(status)
                            .child(status),
                    ),
            )
    }

    fn summary(&self, offer: Option<&Disclosure>) -> Div {
        let c = self.color;
        let mut lines = column().mt(px(22.)).gap(px(6.)).w_full();

        lines = match offer {
            Some(request) => lines.child(summary(c, request)),
            None if self.starting => {
                lines.child("Checking the saved revision and waiting for the owner…")
            }
            None if self.client.is_none() => lines.child("Preparing a local preview…"),
            None if self.page.notice.is_none() => lines
                .child("Type a question to see who will receive it and the limits on planning."),
            None => lines,
        };

        if let Some(note) = &self.page.notice
            && self.client.is_some()
        {
            lines = lines.child(
                div()
                    .id("notice")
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

    fn hero(&self, width: f32) -> Div {
        column()
            .w(px(width))
            .pt(px(41.))
            .flex_none()
            .items_center()
            .gap(px(16.))
            .child(
                img(self.art.hero.clone())
                    .w(px(width + 12.))
                    .h(px((width + 12.) * 0.88)),
            )
            .child(
                div()
                    .font_family(SERIF)
                    .italic()
                    .text_color(rgb(self.color.muted))
                    .text_size(px(if width < 400. { 16. } else { 18. }))
                    .child("The second greatest computer of all time."),
            )
    }
}

fn title(c: Palette, width: f32, read_only: bool) -> Div {
    let font = (width / 12.5).clamp(32., 52.);

    let text = if read_only {
        "Saved question"
    } else {
        "What would you like to investigate?"
    };

    column()
        .w_full()
        .gap(px(14.))
        .child(
            row()
                .gap(px(14.))
                .when(width > 400., |d| d.child(stripe(13.)))
                .child(label(c.muted).child("MINISTRY OF EXTREMELY SERIOUS SCIENCE")),
        )
        .child(heading(font).child(text))
}

fn summary(c: Palette, req: &Disclosure) -> Div {
    let budget = format!(
        "Up to {} calls  ·  {} s shared deadline  ·  Charges may apply",
        req.calls, req.seconds
    );
    let mut block = column().gap(px(5.)).w_full()
        .child(recipient("Planner", &req.planner, c))
        .child(recipient("Reviewer", &req.reviewer, c))
        .child(div().id("budget").test_support().aria_label(budget.clone())
            .mt(px(4.)).font_weight(FontWeight::SEMIBOLD).child(budget))
        .child("The planner gets your question. A fresh reviewer also gets the plan if one is saved.")
        .child(div().text_color(rgb(c.muted)).child("Cost unknown. No files, tools or experiments authorized. Read-only controls cannot guarantee isolation."));

    if req.escaped_question.is_some() {
        block = block.child(div().text_color(rgb(c.primary)).child(
            "The question contains special formatting. Review request shows those characters as escapes.",
        ));
    }

    for warning in [
        req.planner.warning,
        req.reviewer
            .warning
            .filter(|w| Some(*w) != req.planner.warning),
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
