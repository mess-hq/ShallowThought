//! Keep a pre-dispatch identity in the existing bookmark. Every read checks
//! that ID against the same snapshot as the plan. An absent receipt alone
//! never proves a failed send, even after restarting the application.

use std::sync::atomic::AtomicBool;

use rusqlite::{Connection, TransactionBehavior};

use super::{
    Cursor, Decision, Desktop, Error, FollowUp, History, ReviewDisclosure, Target, Task, review,
    service, stale,
};

impl Desktop {
    /// Freeze one correction or review against the exact displayed target.
    /// Opening the editor, editing its note and cancelling all spend nothing.
    pub fn preview_review(
        &mut self,
        target: &Target,
        request: FollowUp,
    ) -> Result<ReviewDisclosure, Error> {
        self.withdraw();
        let mut db = self.drafts.inspection()?.ok_or_else(stale)?;
        let review = self.current_review(&*db.transaction()?)?;
        let (offer, disclosure) = review::Preview::follow_up(&self.home, &review, target, request)?;
        self.follow_up = Some(offer);
        Ok(disclosure)
    }

    /// Consume the displayed ID once. After any outcome the caller must
    /// read the journal. The owner can have committed even on a refusal.
    pub fn send_review(&mut self, id: &str, cancel: &AtomicBool) -> Result<(), Error> {
        let offer = self.follow_up.take().ok_or_else(stale)?;
        let mut db = self.drafts.history()?.ok_or_else(stale)?;
        let review = self.current_review(&*db.transaction()?)?;
        offer.verify(&self.home, &review, id)?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        offer.check_target(&self.current_review(&tx)?)?;
        let job = Task::Review(Box::new(offer.grant()?));
        Cursor::track(&tx, review.draft(), self.proposal()?, Some(id))?;
        tx.commit()?;

        let result = service::plan(job, cancel);

        if let Err(error) = &result
            && !matches!(error, Error::PlanningReceiptUnconfirmed(_))
        {
            self.release_refusal(&mut db, id)?;
        }

        result
    }

    pub fn decide(&mut self, decision: Decision) -> Result<String, Error> {
        self.withdraw();
        decision.commit(&self.home, self.proposal()?)
    }

    fn release_refusal(&self, db: &mut Connection, id: &str) -> Result<(), Error> {
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let proposal = self.proposal()?;
        let history = self.history(&tx)?;

        if Cursor::follow_up(&tx, history.draft(), proposal)?.as_deref() == Some(id)
            && history.review.as_ref().is_some_and(|r| r.absent(id))
        {
            Cursor::track(&tx, history.draft(), proposal, None)?;
            tx.commit()?;
        }

        Ok(())
    }

    pub(super) fn proposal(&self) -> Result<&str, Error> {
        self.cursor
            .as_ref()
            .and_then(|c| c.request.as_deref())
            .ok_or_else(stale)
    }

    pub(super) fn history(&self, db: &Connection) -> Result<History, Error> {
        let history = History::for_proposal(db, &self.home, self.proposal()?)?;

        if history.draft() != self.cursor.as_ref().ok_or_else(stale)?.draft_id() {
            return Err(stale());
        }

        Ok(history)
    }

    fn current_review(&self, db: &Connection) -> Result<review::Review, Error> {
        let history = self.history(db)?;

        if !history.standalone() {
            return Err(stale());
        }

        let review = history.review.ok_or_else(stale)?;
        review.check_desktop(db)?;
        Ok(review)
    }
}
