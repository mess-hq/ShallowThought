use gpui_kit::{
    Context, Div, FontWeight, Window,
    base::{
        Scrollbar,
        input::{Escape, IndentInline, MovePageDown, MovePageUp, OutdentInline},
    },
    div, img,
    prelude::*,
    px, rgb,
};
use shallowthought::experiment::desktop::Difference;

use super::{
    Action, Page, Settings,
    controls::{label, line, note, status, title},
};
use crate::theme::{column, header, lock, row, stripe};

impl Settings {
    fn navigation(&self, wide: bool, cx: &Context<Self>) -> Div {
        let c = self.color;
        let nav = row()
            .bg(rgb(c.sidebar))
            .border_color(rgb(c.rule))
            .gap(px(7.))
            .when(wide, |d| {
                d.flex_col()
                    .items_stretch()
                    .pt(px(28.))
                    .px(px(14.))
                    .w(px(250.))
                    .h_full()
                    .border_r_1()
            })
            .when(!wide, |d| d.w_full().py(px(9.)).px(px(14.)).border_b_1())
            .child(
                self.button(
                    "defaults",
                    "Defaults",
                    Some(Action::Page(Page::Defaults)),
                    cx,
                )
                .when(!wide, |d| d.flex_1()),
            )
            .child(
                self.button(
                    "providers",
                    "Providers",
                    Some(Action::Page(Page::Providers)),
                    cx,
                )
                .when(!wide, |d| d.flex_1()),
            );

        nav.when(wide, |d| {
            d.child(div().flex_1()).child(
                column()
                    .items_center()
                    .gap(px(6.))
                    .pb(px(26.))
                    .child(img(self.art.idle.clone()).size(px(148.)))
                    .child(
                        row()
                            .gap(px(10.))
                            .child(stripe(9.))
                            .child(note(c.muted, "MESS")),
                    ),
            )
        })
    }

    fn body(&mut self, width: f32, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let mut rows = match (&self.form, &self.conflict) {
            (_, Some(rows)) => self.differences(rows, width),
            _ if self.saving => vec![label("Saving settings…")],
            (Some(form), _) if self.page == Page::Providers => {
                self.providers(form, width, window, cx)
            }
            (Some(form), _) => self.defaults(form, width, cx),
            (None, _) if self.error.is_some() => vec![label(
                "Check the private settings file, then reload. Nothing was overwritten.",
            )],
            (None, _) => vec![label("Reading local settings…")],
        };

        if let Some(error) = &self.error {
            rows.insert(
                0,
                status("settings-error", self.color.primary, error.clone()),
            );
        }

        self.rows.resize_with(rows.len(), || cx.focus_handle());
        let focus = window.focused(cx);

        if focus != self.last_focus {
            self.last_focus = focus;
            // Wait for the new layout. A resize may put the two inputs on
            // separate rows, and loading the form creates all-new handles.
            cx.on_next_frame(window, |this, window, cx| {
                if let Some(index) = this
                    .rows
                    .iter()
                    .position(|f| f.contains_focused(window, cx))
                {
                    this.scroll.scroll_to_item(index);
                    cx.notify();
                }
            });
        }

        let content = column()
            .id("settings-scroll")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .pt(px(32.))
            .pb(px(26.))
            .gap(px(12.))
            .children(
                rows.into_iter()
                    .zip(&self.rows)
                    .map(|(d, focus)| d.w_full().flex_none().track_focus(focus)),
            );

        column()
            .flex_1()
            .min_h_0()
            .relative()
            .child(content)
            .child(Scrollbar::vertical(&self.scroll))
    }

    fn footer(&self, width: f32, cx: &Context<Self>) -> Div {
        let c = self.color;
        let conflict = self.conflict.is_some();
        let failed = self.form.is_none() && self.error.is_some();

        let back = if conflict {
            self.button("back", "Go back", Some(Action::Back), cx)
        } else {
            self.button("cancel", "Cancel", Some(Action::Close), cx)
        };

        let confirm = if conflict || failed {
            let text = if conflict {
                "Discard edits and reload"
            } else {
                "Reload"
            };

            self.button("reload", text, Some(Action::Reload), cx)
        } else {
            let save = self
                .form
                .as_ref()
                .and_then(|form| form.change())
                .filter(|_| self.probe.is_none() && !self.composing(cx))
                .map(|change| Action::Save(change.clone()));
            self.button("save-settings", "Save settings", save, cx)
        };

        row()
            .flex_none()
            .w_full()
            .gap(px(12.))
            .py(px(if width < 540. { 14. } else { 21. }))
            .border_t_1()
            .border_color(rgb(c.rule))
            .when(width < 350. && conflict, |d| d.flex_col().gap(px(6.)))
            .when(width >= 600., |d| {
                d.child(lock(c.muted)).child(note(
                    c.muted,
                    if conflict {
                        "Private environment.toml"
                    } else {
                        "Saving makes no AI requests."
                    },
                ))
            })
            .child(div().flex_1())
            .child(back)
            .child(confirm)
    }

    fn differences(&self, rows: &[Difference], width: f32) -> Vec<Div> {
        let c = self.color;
        let mut content = vec![
            title(
                c,
                "Settings changed on disk",
                "Another window or the CLI updated the file while you were editing.",
            ),
            line(c, "Review the difference"),
        ];
        let narrow = width < 540.;

        if !narrow {
            content.push(
                row()
                    .text_color(rgb(c.muted))
                    .child(label("Setting").flex_1())
                    .child(label("Your edit").flex_1())
                    .child(label("On disk").flex_1()),
            );
        }

        for change in rows {
            let setting = div()
                .font_weight(FontWeight::SEMIBOLD)
                .child(change.setting.clone());

            let value = |name: &'static str, s: &str| {
                div()
                    .min_w_0()
                    .when(!narrow, |d| d.flex_1())
                    .when(narrow, |d| d.child(note(c.muted, name)))
                    .child(s.to_owned())
            };

            content.push(
                row()
                    .items_start()
                    .gap(px(10.))
                    .border_t_1()
                    .border_color(rgb(c.rule))
                    .pt(px(16.))
                    .pb(px(12.))
                    .when(narrow, |d| d.flex_col())
                    .child(setting.when(!narrow, |d| d.flex_1()))
                    .child(value("Your edit", &change.edit))
                    .child(value("On disk", &change.disk).text_color(rgb(c.accent))),
            );
        }

        content.push(
            status("conflict", c.accent, "Nothing was overwritten.")
                .font_weight(FontWeight::SEMIBOLD),
        );
        content.push(note(
            c.muted,
            "Reload to use the file on disk, or go back to copy your edits.",
        ));
        content
    }
}

impl Render for Settings {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let width = f32::from(window.viewport_size().width);
        let wide = width >= 940.;
        let padding = if width < 600. { 18. } else { 40. };
        let inner = width - 2. * padding - if wide { 250. } else { 0. };
        let c = self.color;
        let main = column()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .px(px(padding))
            .child(self.body(inner, window, cx))
            .child(self.footer(inner, cx));
        column()
            .size_full()
            .text_size(px(16.))
            .line_height(px(23.))
            .bg(rgb(c.canvas))
            .text_color(rgb(c.ink))
            .capture_key_down(cx.listener(Self::keys))
            .capture_action(|_: &IndentInline, w, cx| {
                w.focus_next(cx);
                cx.stop_propagation();
            })
            .capture_action(|_: &OutdentInline, w, cx| {
                w.focus_prev(cx);
                cx.stop_propagation();
            })
            .capture_action(cx.listener(|this, _: &MovePageDown, _, cx| this.page_scroll(true, cx)))
            .capture_action(cx.listener(|this, _: &MovePageUp, _, cx| this.page_scroll(false, cx)))
            .when(!self.composing(cx), |d| {
                d.capture_action(cx.listener(|this, _: &Escape, window, cx| {
                    this.act(&Action::Close, window, cx);
                    cx.stop_propagation();
                }))
            })
            .child(header(&self.art, c, width, Some("Settings"), div()))
            .child(
                row()
                    .items_stretch()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .when(!wide, |d| d.flex_col())
                    .child(self.navigation(wide, cx).flex_none())
                    .child(main),
            )
    }
}
