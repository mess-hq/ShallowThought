//! Only note edits may queue behind a preview. A decision, send or retry
//! always needs a fresh activation on the displayed terms.

use gpui_kit::{
    App, Context, Entity, Focusable, KeyDownEvent, Role, ScrollHandle, Window,
    base::input::{InputAccessibility, InputEvent, TextareaState},
    prelude::*,
};
use shallowthought::experiment::desktop::{
    FollowUp, Phase, ReviewDisclosure, ReviewSendError, Selection, Target,
};

use super::{Control, Investigation, Reader};
use crate::model::{Page, Work};

pub(super) enum Intent {
    Change(Target, Entity<TextareaState>),
    Retry(Target),
    Withdraw(String),
}

pub(super) struct Form {
    pub intent: Intent,
    pub scroll: ScrollHandle,
    pub offer: Option<ReviewDisclosure>,
    pub error: Option<String>,
    pub expanded: bool,
    dirty: bool,
}

impl Form {
    fn request(&self, cx: &App) -> Option<(Target, FollowUp)> {
        match &self.intent {
            Intent::Change(target, note) => {
                let value = note.read(cx).value();
                (!value.trim().is_empty())
                    .then(|| (target.clone(), FollowUp::Change(value.to_string())))
            }
            Intent::Retry(target) => Some((target.clone(), FollowUp::Retry)),
            Intent::Withdraw(_) => None,
        }
    }
}

impl Reader {
    pub(super) fn note(&self) -> Option<&Entity<TextareaState>> {
        match &self.form.as_ref()?.intent {
            Intent::Change(_, note) => Some(note),
            _ => None,
        }
    }

    pub(in crate::window) fn editing(&self, cx: &App) -> bool {
        self.note().is_some_and(|n| !n.read(cx).is_composing())
    }

    pub(super) fn send_id(&self, cx: &App) -> Option<String> {
        let f = self.form.as_ref()?;
        let offer = f.offer.as_ref()?;

        if f.dirty || self.note().is_some_and(|n| n.read(cx).is_composing()) {
            return None;
        }

        (offer.request == f.request(cx)?.1).then(|| offer.id.clone())
    }
}

impl Investigation {
    pub(super) fn control_clicked(
        &mut self,
        action: Control,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.review.invalidate();
        let position = &mut self.review.position;

        match action {
            Control::Cancel => self.cancel_form(window, cx),
            Control::Reload | Control::Latest => {
                self.dispatch(Work::Select(Selection::Latest), window, cx)
            }
            Control::Comparison => position.comparison = !position.comparison,
            Control::Details => position.details = !position.details,
            Control::Critique => position.critique = !position.critique,
            Control::Calls => position.calls = !position.calls,
            Control::Receipts => position.receipts = !position.receipts,
            Control::Terms => {
                if let Some(f) = &mut self.review.form {
                    f.expanded = !f.expanded;
                }
            }
            Control::Recheck => self.prepare_form(window, cx),
            Control::Send => {
                if let Some(id) = self.review.begin_send(cx) {
                    self.dispatch(Work::Send(id), window, cx);
                }
            }
            _ => self.plan_action(action, window, cx),
        }

        cx.notify();
    }

    fn plan_action(&mut self, action: Control, window: &mut Window, cx: &mut Context<Self>) {
        let Some(plan) = self.page.reading.as_mut().and_then(|r| r.plan.as_mut()) else {
            return;
        };

        let intent = match action {
            Control::Earlier | Control::Next => {
                let n = if action == Control::Earlier {
                    plan.revision.saturating_sub(1)
                } else {
                    plan.revision + 1
                };

                self.dispatch(Work::Select(Selection::Earlier(n)), window, cx);
                return;
            }
            Control::Accept | Control::Confirm => {
                if let Some(decision) = plan.actions.decision.take() {
                    let confirmed = match &self.review.form {
                        Some(Form {
                            intent: Intent::Withdraw(id),
                            ..
                        }) => action == Control::Confirm && decision.withdrawal() == Some(id),
                        None => action == Control::Accept && decision.withdrawal().is_none(),
                        _ => false,
                    };

                    if confirmed {
                        self.dispatch(Work::Decide(Box::new(decision)), window, cx);
                    }
                }

                return;
            }
            Control::Change => plan
                .actions
                .change
                .clone()
                .map(|target| Intent::Change(target, self.new_note(window, cx))),
            Control::Retry => plan.actions.retry.clone().map(Intent::Retry),
            Control::Withdraw => plan
                .actions
                .decision
                .as_ref()
                .and_then(|d| d.withdrawal())
                .map(|id| Intent::Withdraw(id.into())),
            _ => None,
        };

        if let Some(intent) = intent {
            self.review.form = Some(Form {
                intent,
                scroll: ScrollHandle::new(),
                offer: None,
                error: None,
                expanded: false,
                dirty: false,
            });
            self.focus_reader(window, cx);
            self.prepare_form(window, cx);
        }
    }

    fn new_note(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<TextareaState> {
        let note = cx.new(|cx| {
            let mut note = TextareaState::new(window, cx)
                .soft_wrap(true)
                .rows(4)
                .placeholder("Describe the correction you need…");
            note.set_accessibility(
                InputAccessibility::new(Some(Role::MultilineTextInput))
                    .with_label(Some("Requested changes".into())),
            );
            note
        });

        cx.subscribe_in(&note, window, |this, note, e: &InputEvent, window, cx| {
            if matches!(e, InputEvent::Change)
                && this.review.note() == Some(note)
                && !this.review.submitting
            {
                this.prepare_form(window, cx);
            }

            cx.notify();
        })
        .detach();

        note
    }

    fn focus_reader(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(note) = self.review.note() {
            window.focus(&note.focus_handle(cx), cx);
        } else {
            window.focus(&self.reader, cx);
        }
    }

    fn prepare_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.withdraw();
        let Some(form) = &mut self.review.form else {
            return;
        };
        form.error = None;
        form.dirty = true;

        if self.settings.is_some() || self.client.is_none() {
            return;
        }

        form.dirty = false;
        let Some((target, request)) = form.request(cx) else {
            return;
        };
        let Some(client) = self.client.take() else {
            return;
        };
        let job = cx.background_spawn(async move { client.preview(target, request) });
        cx.spawn_in(window, async move |view, cx| {
            let (mut client, result) = job.await;
            let _ = view.update_in(cx, |this, window, cx| {
                let form = this.review.form.as_mut();

                if this.settings.is_some() || form.as_ref().is_none_or(|f| f.dirty) {
                    client.withdraw();
                } else if let Some(form) = form {
                    match result {
                        Ok(offer) => form.offer = Some(offer),
                        Err(reason) => form.error = Some(reason.into()),
                    }
                }

                this.client = Some(client);
                this.review.invalidate();

                if this.settings.is_none() && this.review.form.as_ref().is_some_and(|f| f.dirty) {
                    this.prepare_form(window, cx);
                } else if this.refresh_needed {
                    this.refresh_needed = false;
                    this.dispatch(Work::Refresh, window, cx);
                }

                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(in crate::window) fn cancel_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.review.submitting || self.settings.is_some() {
            return;
        }

        if let Some(form) = self.review.form.take() {
            self.withdraw();
            self.focus_reader(window, cx);

            // A refusal can mean another window changed the journal.
            if form.error.is_some() {
                self.dispatch(Work::Refresh, window, cx);
            }

            cx.notify();
        }
    }

    pub(in crate::window) fn withdraw_review(&mut self) {
        self.review.invalidate();

        if let Some(f) = &mut self.review.form {
            f.offer = None;
            f.dirty = true;
        }
    }

    pub(in crate::window) fn return_to_reader(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.review.submitting {
            return;
        }

        if matches!(
            self.review.form.as_ref().map(|f| &f.intent),
            Some(Intent::Withdraw(_))
        ) {
            self.review.form = None;
        }

        self.focus_reader(window, cx);

        if self.review.form.is_some() {
            self.prepare_form(window, cx);
        } else if self.client.is_some() {
            self.dispatch(Work::Refresh, window, cx);
        } else {
            self.refresh_needed = true;
        }
    }

    pub(in crate::window) fn reader_key(
        &mut self,
        e: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let note = self.review.note();
        let key = e.keystroke.key.as_str();

        if key == "escape" && note.is_none_or(|n| !n.read(cx).is_composing()) {
            self.cancel_form(window, cx);
            cx.stop_propagation();
        } else if note.is_none_or(|n| !n.focus_handle(cx).is_focused(window)) {
            Self::scroll(self.review.scroll(), key, cx);
        }
    }

    pub(in crate::window) fn finish_reader(
        &mut self,
        page: &Page,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.review.invalidate();
        let submitted = std::mem::take(&mut self.review.submitting);
        let refused = matches!(page.review_error, Some(ReviewSendError::NotSent(_)));
        let reading = page.reading.as_ref();

        if refused || reading.is_none_or(|r| r.phase != Phase::Unconfirmed) {
            self.review.held_note = None;
        } else if self.review.held_note.is_some() {
            self.closing = false;
        }

        if refused && let Some(form) = &mut self.review.form {
            // Keep the exact target and editor even if the reread failed.
            // A competing reservation only adds context to the refusal.
            let guidance = match reading {
                Some(r) if r.phase == Phase::Unconfirmed && r.follow_up.is_some() => {
                    format!("Another request is on hold. {}", r.detail)
                }
                _ => "Check the terms again for this revision or cancel to reload.".into(),
            };

            form.offer = None;
            form.expanded = false;
            form.scroll.set_offset(Default::default());
            form.error = Some(match &form.intent {
                Intent::Change(_, note) => {
                    note.update(cx, |n, cx| n.set_disabled(false, cx));
                    format!(
                        "This correction was not sent. {guidance} Copy your note before cancelling."
                    )
                }
                _ => format!("This review request was not sent. {guidance}"),
            });

            self.closing = false;
            self.focus_reader(window, cx);
            cx.notify();
            return true;
        }

        let before = self
            .page
            .reading
            .as_ref()
            .and_then(|r| r.plan.as_ref())
            .map_or(0, |p| p.revision);
        let after = reading
            .and_then(|r| r.plan.as_ref())
            .map_or(0, |p| p.revision);
        self.review.select(before, after);

        if submitted || page.notice.is_some() {
            self.review.position.scroll.set_offset(Default::default());
        }

        if self.review.form.take().is_some()
            || submitted
            || before != after
            || page.notice.is_some()
        {
            self.focus_reader(window, cx);
        }

        false
    }
}
