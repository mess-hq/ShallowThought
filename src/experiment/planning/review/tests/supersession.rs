//! A replacement admitted by the real journal retires the plan before it for
//! good. Lose one record at a time and look the old approval up again.

use rusqlite::types::Value as Cell;

use super::*;
use crate::experiment::planning::{
    self as proposals,
    contract::Role as Step,
    journal::Journal,
    reconcile,
    record::{Attempt, Stop},
    settle,
};

const INVALID: &str = r#"{"version":1,"answer":{"kind":"approve"}}"#;

impl Lab {
    pub fn request(&self, draft: &Draft) -> Result<proposals::Submission, Error> {
        proposals::Preview::freeze(
            draft,
            &self.home,
            false,
            proposals::Launches::fixture(self.launch(), proposals::Need::Both),
            self.home.clone().into(),
        )?
        .grant()
    }

    pub fn propose(&self, submission: &proposals::Submission) -> Result<Journal, Error> {
        Journal::admit(&self.home, submission, "test-owner", "test-build")
    }

    /// Admit a replacement on the unchanged draft. Return its ID.
    fn replace(&self) -> (String, Journal) {
        let submission = self.request(&self.draft()).unwrap();
        (
            submission.id().to_owned(),
            self.propose(&submission).unwrap(),
        )
    }

    /// Every table and the storage format, in a fixed order.
    pub fn saved(&self) -> Vec<(String, Vec<Vec<Cell>>)> {
        let db = self.db();
        let names: Vec<String> = db
            .prepare("SELECT name FROM sqlite_schema WHERE type='table' ORDER BY name")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        let mut tables = vec![(format!("format {}", self.version()), Vec::new())];

        for name in names {
            let mut query = db
                .prepare(&format!("SELECT * FROM {name} ORDER BY rowid"))
                .unwrap();
            let width = query.column_count();
            let rows = query
                .query_map([], |r| (0..width).map(|i| r.get(i)).collect())
                .unwrap()
                .map(Result::unwrap)
                .collect();
            tables.push((name, rows));
        }

        tables
    }

    /// The old plan is readable by ID and through its draft. Nothing can
    /// approve it, build on it or take the missing request's number.
    fn assert_retired(&self, decision: &str, reason: &str) {
        let before = self.saved();
        let review = self.read();
        let Err(decision::Unavailable::Unknown(shown)) = review.handoff() else {
            panic!("{}", review.summary());
        };
        assert!(shown.contains(reason), "{shown}");
        assert!(!review.current());
        assert!(
            review
                .summary()
                .contains("Plan v1 · latest proposal unknown")
        );
        assert!(review.summary().contains(reason), "{}", review.summary());
        assert!(review.show_plan(None).contains("Compare orders."));
        assert!(review.history().contains(decision));

        for choice in [Choice::Approve, Choice::Withdraw] {
            assert!(review.confirm(choice, false).is_err());
        }

        for role in [Role::Ask, Role::Change] {
            assert!(self.preview(role, CORRECTION).is_err());
        }

        let draft = self.draft();
        let history = History::load(&self.home, &self.draft, None)
            .unwrap()
            .unwrap();
        assert!(history.details(&draft).contains(reason));
        assert!(history.review.unwrap().handoff().is_err());
        let refused = self.request(&draft).unwrap_err().to_string();
        assert!(refused.contains(reason), "{refused}");
        assert_eq!(self.saved(), before);
    }
}

fn settled(journal: &mut Journal, outcome: &str) {
    let at = journal.record.accepted_ms;
    journal.record.begin(Step::Propose, at).unwrap();
    journal.save().unwrap();

    if outcome == "cancelled" {
        journal.record.stop = Some(Stop::Cancelled);
        journal.save().unwrap();
    }

    let original: Record = serde_json::from_str(ORIGINAL).unwrap();
    let last: &Attempt = original.attempts.last().unwrap();
    let mut answer: Value =
        serde_json::from_str(last.completion.as_ref().unwrap().message.as_ref().unwrap()).unwrap();
    // This request shared no excerpts, so its plan cannot cite one.
    answer["answer"]["observations"] = json!([]);

    let reply = ReadOnlyReply {
        preflight_confirmed: None,
        status: Status::Exit(0),
        observation: Observation::default(),
        message: Ok(match outcome {
            "proposal" => answer.to_string(),
            _ => INVALID.into(),
        }),
    };

    let id = journal.record.attempts[0].id.clone();
    journal
        .record
        .complete(&id, reply, 1, at + 1, &mut Vec::new())
        .unwrap();
    journal.save().unwrap();
}

fn lose(lab: &Lab, id: &str) {
    let lost = lab.db().execute("DELETE FROM proposals WHERE id=?", [id]);
    assert_eq!(lost.unwrap(), 1);
}

#[test]
fn losing_a_replacement_cannot_restore_the_approval_it_retired() {
    for outcome in [
        "proposal",
        "failed",
        "cancelled",
        "interrupted",
        "accounted",
    ] {
        let lab = Lab::reviewed();
        let decision = lab.decide(Choice::Approve);
        let body = lab.saved();
        let (id, mut journal) = lab.replace();
        assert!(matches!(
            lab.read().handoff(),
            Err(decision::Unavailable::Historical)
        ));

        match outcome {
            "interrupted" => assert_eq!(reconcile(&HomeLock::held(&lab.home)), None),
            "accounted" => {
                let at = journal.record.accepted_ms;
                journal.record.begin(Step::Propose, at).unwrap();
                journal.save().unwrap();
                let owner = HomeLock::held(&lab.home);
                assert!(reconcile(&owner).is_some());
                settle(&owner, &id).unwrap();
            }
            _ => settled(&mut journal, outcome),
        }

        // Settlement never moves the reference in either direction.
        let history = History::load(&lab.home, &lab.draft, None).unwrap().unwrap();
        assert!(history.summary(&lab.draft()).contains("Proposal 2"));
        assert_eq!(history.review.is_some(), outcome == "proposal");
        assert!(lab.read().handoff().is_err());
        lose(&lab, &id);
        lab.assert_retired(&decision, "request 2 was the latest");
        let missing = History::load(&lab.home, &lab.draft, Some(2));
        assert!(missing.err().unwrap().to_string().contains("request 2"));

        // Losing it changed nothing about the first proposal's own records.
        for table in ["review_events", "review_heads"] {
            let rows = |saved: &[(String, Vec<Vec<Cell>>)]| {
                saved.iter().find(|(n, _)| n == table).unwrap().1.clone()
            };

            assert_eq!(rows(&lab.saved()), rows(&body), "{outcome}");
        }

        // Another draft in the same home plans as usual.
        let other = lab.elsewhere();
        settled(
            &mut lab.propose(&lab.request(&other).unwrap()).unwrap(),
            "proposal",
        );
        let plan = History::load(&lab.home, &other.id, None).unwrap().unwrap();
        assert!(plan.review.unwrap().current());
        lab.assert_retired(&decision, "request 2 was the latest");
    }
}

#[test]
fn a_reference_that_disagrees_is_reported_and_never_rebuilt() {
    let newer = format!(
        "DROP TABLE proposal_heads; PRAGMA user_version={}",
        crate::experiment::session::drafts::EXPERIMENT_FORMAT + 1
    );
    for (damage, reason) in [
        ("DELETE FROM proposal_heads", "nothing on record confirms"),
        ("DROP TABLE proposal_heads", "no such table"),
        (newer.as_str(), "newer tho"),
        (
            "UPDATE proposal_heads SET number=7",
            "request 7 was the latest",
        ),
        (
            "UPDATE proposal_heads SET proposal='proposal-other'",
            "request 1 was the latest",
        ),
    ] {
        let lab = Lab::reviewed();
        let decision = lab.decide(Choice::Approve);
        assert!(lab.read().handoff().is_ok());
        let db = lab.db();
        db.execute_batch(damage).unwrap();

        if reason == "newer tho" {
            let refused = Review::load(&lab.home, &lab.proposal).err().unwrap();
            assert!(refused.to_string().contains(reason));
            continue;
        }

        lab.assert_retired(&decision, reason);
    }
}

#[test]
fn a_draft_that_lost_its_only_request_is_not_a_draft_without_one() {
    let lab = Lab::reviewed();
    let id = lab.proposal.clone();
    lab.decide(Choice::Approve);
    lose(&lab, &id);

    // The same holds where nothing but the review names the lost request.
    for reference in ["kept", "lost"] {
        if reference == "lost" {
            lab.db()
                .execute_batch("DELETE FROM proposal_heads")
                .unwrap();
        }

        assert!(History::load(&lab.home, &lab.draft, None).is_err());
        assert!(lab.request(&lab.draft()).is_err(), "{reference}");
    }
}

#[test]
fn an_aborted_admission_leaves_the_previous_approval_current() {
    for table in ["proposals", "proposal_heads"] {
        let lab = Lab::reviewed();
        let decision = lab.decide(Choice::Approve);
        let submission = lab.request(&lab.draft()).unwrap();
        // Fail the first write, then the second. Neither may survive alone.
        lab.db()
            .execute_batch(&format!(
                "CREATE TRIGGER stop AFTER {} ON {table} BEGIN SELECT RAISE(ABORT,'stopped'); END",
                if table == "proposals" {
                    "INSERT"
                } else {
                    "UPDATE"
                }
            ))
            .unwrap();
        let before = lab.saved();
        let refused = lab.propose(&submission).err().unwrap().to_string();
        assert!(refused.contains("stopped"), "{refused}");
        assert_eq!(lab.saved(), before);
        assert_eq!(lab.read().handoff().unwrap().decision.id, decision);
        lab.db().execute_batch("DROP TRIGGER stop").unwrap();
        lab.propose(&submission).unwrap();
        assert!(lab.read().handoff().is_err());
    }
}

#[test]
fn a_lost_reference_cannot_strand_a_review_call_that_is_already_running() {
    for end in ["reply", "cancel", "account"] {
        let lab = Lab::new();
        let plan = lab.read();
        let job = lab
            .admit(lab.preview(Role::Change, CORRECTION).unwrap())
            .unwrap();
        lab.db()
            .execute_batch("DELETE FROM proposal_heads")
            .unwrap();
        let owner = HomeLock::held(&lab.home);

        match end {
            "account" => {
                assert!(reconcile(&owner).is_some());
                settle(&owner, &job.id).unwrap();
            }
            "cancel" => {
                job.cancel().unwrap();
                finish(&job, replacement(&plan)).unwrap();
            }
            _ => finish(&job, replacement(&plan)).unwrap(),
        }

        // The call is accounted for and frees the slot. Its answer stays an
        // observation, because nothing shows that this plan was the latest.
        assert_eq!(reconcile(&owner), None);
        let saved = lab.read();
        assert!(saved.intact().is_ok() && saved.pending().is_none());
        assert_eq!(saved.number(), 1);
        assert!(saved.handoff().is_err());
    }
}
