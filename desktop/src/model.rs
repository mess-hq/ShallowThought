//! Blocking operations for the window. Consent never comes from a refresh.
//! Moving this client to one background task at a time preserves edit order.

#[cfg(all(test, feature = "native-test"))]
mod paste;

use std::sync::atomic::AtomicBool;
use std::time::Duration;

use shallowthought::experiment::{
    Error,
    desktop::{
        Decision, Desktop, Disclosure, FollowUp, Phase, Reading, Request, ReviewDisclosure,
        Selection, Target,
    },
};

pub enum Work {
    Save(String),
    Start(String),
    Refresh,
    Select(Selection),
    Send(String),
    Decide(Box<Decision>),
}

#[derive(Default)]
pub struct Client {
    desktop: Option<Desktop>,
    start_error: Option<Error>,
    selection: Selection,
}

impl Client {
    pub fn open() -> (Self, Page) {
        match Desktop::open() {
            Ok(mut desktop) => {
                let page = Page::current(&mut desktop, None, Selection::Latest);
                let client = Self {
                    desktop: Some(desktop),
                    start_error: None,
                    selection: Selection::Latest,
                };
                (client, page)
            }
            Err(error) => (
                Self::default(),
                Page {
                    notice: Some(format!("Could not open the private home. {error}")),
                    ..Page::default()
                },
            ),
        }
    }

    pub fn withdraw(&mut self) {
        if let Some(desktop) = &mut self.desktop {
            desktop.withdraw();
        }
    }

    pub fn run(mut self, work: Work) -> (Self, Page) {
        let page = self.apply(work);
        (self, page)
    }

    pub fn preview(
        mut self,
        target: Target,
        request: FollowUp,
    ) -> (Self, Result<ReviewDisclosure, &'static str>) {
        let Some(desktop) = self.desktop.as_mut() else {
            return (self, Err("Reopen the saved proposal."));
        };

        let retry = matches!(request, FollowUp::Retry);
        let result = desktop.preview_review(&target, request).map_err(|error| match error {
            Error::InvalidReviewMessage => "Use at most 4,096 UTF-8 bytes without hidden controls.",
            Error::ReviewInputTooLarge if retry => "This review exceeds 192 KiB. Keep this history and request a fresh proposal.",
            Error::ReviewInputTooLarge => "This request exceeds 192 KiB. Nothing was dropped. Shorten the note or start with a new question.",
            _ => "Cannot prepare this request. Check both assignments in Settings or copy your note and reload the saved plan.",
        });

        (self, result)
    }

    fn apply(&mut self, work: Work) -> Page {
        let Some(desktop) = &mut self.desktop else {
            let text = match work {
                Work::Save(text) => text,
                _ => String::new(),
            };

            return Page::unsaved(
                text,
                Error::Invalid(
                    "Could not open the private home. Check its permissions and reopen the window."
                        .into(),
                ),
            );
        };

        match work {
            Work::Save(text) => {
                self.start_error = None;
                if let Err(error) = desktop.edit(&text) {
                    return Page::unsaved(text, error);
                }
            }
            Work::Start(id) => self.start_error = desktop.start(&id, &AtomicBool::new(false)).err(),
            // Returning from Settings may refresh immediately after a refusal.
            // Keep its explanation until the next edit or deliberate Start.
            Work::Refresh => {}
            Work::Select(selection) => self.selection = selection,
            Work::Decide(decision) => {
                let result = desktop.decide(*decision);
                let mut page = Page::current(desktop, None, Selection::Latest);

                if result.is_err() {
                    page.notice = Some("The decision could not be confirmed. Check the latest plan and its receipts before deciding again.".into());
                }

                return page;
            }
            Work::Send(id) => {
                let result = desktop.send_review(&id, &AtomicBool::new(false));
                let mut page = Page::current(desktop, None, Selection::Latest);

                if let Err(error) = result
                    && !matches!(error, Error::PlanningReceiptUnconfirmed(_))
                    && let Some(r) = &page.reading
                    && r.follow_up.as_deref() != Some(&id)
                {
                    // A competing reservation leaves this note unsent. An
                    // unreadable bookmark cannot establish whose send it was.
                    page.notice = match r.phase {
                        Phase::Unconfirmed if r.follow_up.is_some() => {
                            Some(format!("Another request is on hold. {}", r.detail))
                        }
                        Phase::Unconfirmed => None,
                        _ => Some("Request refused or changed. Check the terms again or cancel to reload.".into()),
                    };
                }

                return page;
            }
        }

        Page::current(desktop, self.start_error.as_ref(), self.selection)
    }
}

#[derive(Default)]
pub struct Page {
    pub text: String,
    pub request: Request,
    pub notice: Option<String>,
    pub unsaved: bool,
    pub read_only: bool,
    pub reading: Option<Reading>,
}

impl Page {
    pub fn offer(&self) -> Option<&Disclosure> {
        match &self.request {
            Request::Offer(offer) => Some(offer),
            _ => None,
        }
    }

    pub fn action(&self) -> Option<Action> {
        if self.text.trim().is_empty() || self.unsaved || self.read_only || self.reading.is_some() {
            return None;
        }

        match &self.request {
            Request::Setup(_) => Some(Action::Settings),
            Request::Offer(offer) => Some(Action::Start(offer.id.clone())),
            Request::Blocked | Request::Empty(_) => None,
        }
    }

    pub fn refresh_after(&self) -> Option<Duration> {
        match self.reading.as_ref()?.phase {
            Phase::Admitted
            | Phase::Planning
            | Phase::Changing
            | Phase::Reviewing
            | Phase::Cancelling => Some(Duration::from_millis(350)),
            // The journal may still be waiting for the owner's decision.
            // Check less often without inferring a call or timing it out here.
            Phase::PlanSaved => Some(Duration::from_secs(1)),
            // A delayed receipt can appear even after the exchange has
            // failed. Re-read the same identity without contacting the owner.
            Phase::Unconfirmed => Some(Duration::from_secs(3)),
            _ => None,
        }
    }

    fn current(desktop: &mut Desktop, notice: Option<&Error>, selection: Selection) -> Self {
        let text = desktop.text().to_owned();

        if let Some(reading) = desktop.revision(selection) {
            return Self {
                text,
                reading: Some(reading),
                ..Self::default()
            };
        }

        if matches!(notice, Some(Error::DraftConflict)) {
            return Self::unsaved(text, Error::DraftConflict);
        }

        let (request, notice) = match desktop.request() {
            Ok(offer) => (offer, notice.map(|e| format!("Request not started. {e}"))),
            Err(Error::DraftConflict) => return Self::unsaved(text, Error::DraftConflict),
            Err(error @ (Error::DraftScopeChanged | Error::DraftAlreadyPlanned(_))) => {
                return Self {
                    text,
                    notice: Some(error.to_string()),
                    read_only: true,
                    ..Self::default()
                };
            }
            Err(error) => (
                Request::Blocked,
                Some(format!("Planning unavailable. {error}")),
            ),
        };

        Self {
            text,
            request,
            notice,
            ..Self::default()
        }
    }

    fn unsaved(text: String, error: Error) -> Self {
        Self {
            text,
            notice: Some(error.to_string()),
            unsaved: true,
            ..Self::default()
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Settings,
    Start(String),
}

/// A press belongs to the particular disclosure visible on key or mouse
/// down. Repeats, redisplay and a stale release must not start a newer one.
pub struct Activation<T = Action>(Option<(T, bool)>);

impl<T> Default for Activation<T> {
    fn default() -> Self {
        Self(None)
    }
}

impl<T: Clone + PartialEq> Activation<T> {
    pub fn press(&mut self, id: Option<&T>, keyboard: bool, repeated: bool) {
        self.0 = id.filter(|_| !repeated).map(|id| (id.clone(), keyboard));
    }

    pub fn release(&mut self, current: Option<&T>, keyboard: bool) -> Option<T> {
        let (id, from_key) = self.0.take()?;
        (current == Some(&id) && keyboard == from_key).then_some(id)
    }

    pub fn clear(&mut self) {
        self.0 = None;
    }
}

#[cfg(test)]
mod tests {
    use super::{Action, Activation, Page, Request};
    use shallowthought::experiment::desktop::SetupNeed;

    #[test]
    fn no_offer_is_not_a_setup_action() {
        let mut page = Page {
            text: "Question".into(),
            ..Page::default()
        };
        assert_eq!(page.action(), None);
        page.request = Request::Setup(SetupNeed::FirstAgent);
        assert_eq!(page.action(), Some(Action::Settings));
        page.unsaved = true;
        assert_eq!(page.action(), None);
        page.unsaved = false;
        page.read_only = true;
        assert_eq!(page.action(), None);
        page.read_only = false;
        page.text = "  \n".into();
        assert_eq!(page.action(), None);
    }

    #[test]
    fn only_one_complete_press_on_the_displayed_offer_counts() {
        let mut action = Activation::default();
        let a = Some(&Action::Start("first".into()));
        let b = Some(&Action::Start("second".into()));
        action.press(Some(&Action::Settings), false, false);
        assert_eq!(action.release(a, false), None);
        assert_eq!(action.release(a, true), None);
        action.press(a, false, false);
        assert_eq!(action.release(b, false), None);
        action.press(None, false, false);
        assert_eq!(action.release(a, false), None);
        action.press(a, true, false);
        action.press(a, true, true);
        assert_eq!(action.release(a, true), None);
        action.press(a, true, false);
        action.clear();
        assert_eq!(action.release(a, true), None);
        action.press(a, false, false);
        assert_eq!(action.release(a, true), None);

        for keyboard in [false, true] {
            action.press(a, keyboard, false);
            assert_eq!(action.release(a, keyboard).as_ref(), a);
            assert_eq!(action.release(a, keyboard), None);
        }
    }
}
