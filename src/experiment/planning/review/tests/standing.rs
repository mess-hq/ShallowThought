//! Capture what one terminal shows, let another decide, then try the write.
//! Compare every saved byte, because a refusal has to change none of them.

use super::*;
use crate::experiment::planning;

const CHANGED: &str = "The approval changed in another terminal.\n\
Nothing was saved or started. Press L to reload and try again";

/// What one terminal holds while it waits for a code.
struct Shown {
    draft: Draft,
    standing: Standing,
    request: planning::Submission,
}

impl Lab {
    fn shown(&self) -> Shown {
        Shown {
            draft: self.draft(),
            standing: Standing::load(&self.home, &self.draft).unwrap(),
            request: self.request(&self.draft()).unwrap(),
        }
    }

    fn edit(&self, shown: &Shown) -> Result<Option<Draft>, Error> {
        let brief = &shown.draft.brief;
        let local = Local {
            directory: None,
            greeting: "another greeting",
        };
        Drafts::new(self.home.clone()).save(
            &shown.draft,
            &brief.reviewed(!brief.review_required()),
            &shown.standing,
            &local,
        )
    }

    /// Neither write passes and neither leaves a trace.
    fn assert_refused(&self, shown: &Shown, reason: &str) {
        let before = self.saved();

        for refused in [
            self.edit(shown).err().unwrap(),
            self.propose(&shown.request).err().unwrap(),
        ] {
            assert!(refused.to_string().contains(reason), "{refused}");
            assert_eq!(self.saved(), before);
        }
    }
}

#[test]
fn a_write_retires_only_the_decision_its_preview_named() {
    for change in ["replaced", "withdrawn", "approved"] {
        let lab = Lab::reviewed();

        if change != "approved" {
            lab.decide(Choice::Approve);
        }

        let shown = lab.shown();

        if change != "approved" {
            lab.decide(Choice::Withdraw);
        }

        if change != "withdrawn" {
            lab.decide(Choice::Approve);
        }

        let now = lab.shown();
        assert_eq!(shown.draft, now.draft);
        assert_eq!(json!(shown.request)["inputs"]["number"], 2);
        assert_eq!(json!(now.request)["inputs"]["number"], 2);

        // The plan and proposal match. Only the decision tells them apart.
        if change == "replaced" {
            let mut old = json!(shown.standing);
            let new = json!(now.standing);
            assert_ne!(old, new);

            for field in ["decision", "decision_sha256"] {
                old["approved"][field] = new["approved"][field].clone();
            }

            assert_eq!(old, new);
        }

        lab.assert_refused(&shown, CHANGED);
        let kept = lab.read();
        assert_eq!(kept.handoff().is_ok(), change != "withdrawn");
        assert_eq!(Standing::load(&lab.home, &lab.draft).unwrap(), now.standing);

        // The same writes pass with what is on record now.
        if change == "withdrawn" {
            lab.propose(&now.request).unwrap();
        } else {
            lab.edit(&now).unwrap().unwrap();
        }

        assert!(matches!(
            lab.read().handoff(),
            Err(decision::Unavailable::Historical)
        ));
        assert_eq!(lab.read().decisions.len(), kept.decisions.len());
    }
}

#[test]
fn an_approval_that_cannot_be_verified_is_not_an_absent_one() {
    for (damage, reason) in [
        ("UPDATE review_heads SET sha256='x'", "damaged review"),
        ("UPDATE review_events SET body=x'00'", "damaged review"),
        ("UPDATE proposals SET sha256='x'", "damaged planning"),
        ("DROP TABLE review_events", "no such table"),
        ("DELETE FROM proposal_heads", "nothing on record confirms"),
    ] {
        for approved in [true, false] {
            let lab = Lab::reviewed();
            lab.decide(Choice::Approve);

            if !approved {
                lab.decide(Choice::Withdraw);
            }

            let shown = lab.shown();
            assert_eq!(shown.standing != Standing::Absent, approved);
            lab.db().execute_batch(damage).unwrap();
            lab.assert_refused(&shown, reason);
            let unknown = Standing::load(&lab.home, &lab.draft).unwrap_err();
            assert!(unknown.to_string().contains("cannot verify the approval"));
            assert!(lab.request(&lab.draft()).is_err(), "{damage}");
        }
    }
}

#[test]
fn a_newer_draft_or_request_is_reported_before_its_approval() {
    let lab = Lab::reviewed();
    lab.decide(Choice::Approve);
    let shown = lab.shown();
    let other = lab.shown();
    lab.edit(&other).unwrap().unwrap();
    let before = lab.saved();
    assert!(lab.edit(&shown).unwrap().is_none());
    let refused = lab.propose(&shown.request).err().unwrap().to_string();
    assert!(refused.contains("draft changed"), "{refused}");
    assert_eq!(lab.saved(), before);
}

#[test]
fn a_question_asked_meanwhile_leaves_the_named_approval_standing() {
    let lab = Lab::reviewed();
    lab.decide(Choice::Approve);
    let shown = lab.shown();
    lab.send(Role::Ask, "Why?", answer());
    assert_eq!(
        Standing::load(&lab.home, &lab.draft).unwrap(),
        shown.standing
    );
    assert!(lab.edit(&shown).unwrap().is_some());
}

#[test]
fn an_altered_expectation_cannot_pass_for_the_one_on_record() {
    let lab = Lab::reviewed();
    lab.decide(Choice::Approve);
    let shown = lab.shown();
    let raw = json!(shown.request);
    let before = lab.saved();
    assert!(raw["inputs"].get("standing").is_none());
    assert!(raw["grant"].get("standing").is_none());

    for (path, value) in [
        ("/standing", json!("absent")),
        ("/standing/approved/proposal", json!("proposal-other")),
        ("/standing/approved/revision", json!(2)),
        ("/standing/approved/plan_sha256", json!("0".repeat(64))),
        ("/standing/approved/decision", json!("decision-other")),
        ("/standing/approved/decision_sha256", json!("0".repeat(64))),
    ] {
        let mut changed = raw.clone();
        *changed.pointer_mut(path).unwrap() = value;
        let submission = serde_json::from_value(changed).unwrap();
        let refused = lab.propose(&submission).err().unwrap().to_string();
        assert!(refused.contains(CHANGED), "{path}: {refused}");
    }

    // A request without the field, as protocol 9 sent it, does not decode.
    let mut older = raw.clone();
    older.as_object_mut().unwrap().remove("standing");
    assert!(serde_json::from_value::<planning::Submission>(older).is_err());
    assert_eq!(lab.saved(), before);
    lab.propose(&serde_json::from_value(raw).unwrap()).unwrap();
}

#[test]
fn a_withdrawal_and_an_edit_of_the_same_approval_cannot_both_land() {
    for _ in 0..16 {
        let lab = Lab::reviewed();
        lab.decide(Choice::Approve);
        let shown = lab.shown();
        let withdrawal = lab.read().confirm(Choice::Withdraw, false).unwrap();
        let (edited, withdrawn) = std::thread::scope(|scope| {
            let edit = scope.spawn(|| lab.edit(&shown));
            let withdraw = scope.spawn(|| withdrawal.commit(&lab.home));
            (edit.join().unwrap(), withdraw.join().unwrap())
        });
        assert_ne!(edited.is_ok(), withdrawn.is_ok());
        let saved = lab.read();
        assert_eq!(lab.draft().revision == 2, edited.is_ok());
        assert_eq!(saved.decisions.len() == 2, withdrawn.is_ok());
        assert!(saved.handoff().is_err());
    }
}
