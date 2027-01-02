//! Exercise the projections with injected operator settings, a real grant
//! and the journal, without starting any provider or reading the user's PATH.

use super::*;
use crate::experiment::{
    desktop::{Phase, Reading, ReceiptAction, Selection, Verdict},
    session::drafts::Cursor,
};

fn standalone() -> Lab {
    let mut lab = Lab::new();
    lab.draft = Cursor::save(&Drafts::new(lab.home.clone()), None, "Why?")
        .unwrap()
        .unwrap()
        .draft()
        .unwrap()
        .clone();
    lab
}

fn reading(lab: &Lab) -> Reading {
    lab.history().unwrap().unwrap().reading().unwrap()
}

#[test]
fn a_failure_after_admission_cannot_release_the_saved_identity() {
    let lab = standalone();
    let drafts = Drafts::new(lab.home.clone());
    let mut cursor = Cursor::load(&drafts).unwrap().unwrap();
    let job = lab.preview(false).grant().unwrap();
    cursor.reserve(&drafts, &job.inputs.id).unwrap();
    lab.admit(&job).unwrap();
    assert!(cursor.refused(&drafts).is_err());
    assert_eq!(
        Cursor::load(&drafts).unwrap().unwrap().request,
        Some(job.inputs.id)
    );
}

#[test]
fn a_different_admitted_request_does_not_keep_a_refused_reservation() {
    let lab = standalone();
    let drafts = Drafts::new(lab.home.clone());
    let mut cursor = Cursor::load(&drafts).unwrap().unwrap();
    let desktop = lab.preview(false).grant().unwrap();
    let terminal = lab.preview(false).grant().unwrap();
    assert_ne!(desktop.inputs.id, terminal.inputs.id);
    cursor.reserve(&drafts, &desktop.inputs.id).unwrap();
    let observer = Cursor::load(&drafts).unwrap().unwrap();
    lab.admit(&terminal).unwrap();
    assert!(lab.admit(&desktop).is_err());
    let before = lab.history().unwrap().unwrap().sha256;
    assert!(!observer.release_confirmed(&drafts).unwrap());
    cursor.refused(&drafts).unwrap();
    assert!(observer.release_confirmed(&drafts).unwrap());
    assert_eq!(
        observer.request.as_deref(),
        Some(desktop.inputs.id.as_str())
    );
    let restored = Cursor::load(&drafts).unwrap().unwrap();
    assert!(restored.request.is_none());
    assert!(
        matches!(restored.verify(&drafts), Err(Error::DraftAlreadyPlanned(id)) if id == terminal.inputs.id)
    );
    assert!(Cursor::save(&drafts, Some(&restored), "Overwrite").is_err());
    assert_eq!(lab.history().unwrap().unwrap().sha256, before);
    assert!(!lab.home.join("daemon.sock").exists());

    journal::open(&lab.home)
        .unwrap()
        .execute("UPDATE proposals SET body=X'00'", [])
        .unwrap();
    assert!(observer.release_confirmed(&drafts).is_err());
}

#[test]
fn observers_require_a_verified_replacement_and_never_relabel_an_admission() {
    let lab = standalone();
    let drafts = Drafts::new(lab.home.clone());
    let mut sender = Cursor::load(&drafts).unwrap().unwrap();
    let first = lab.preview(false).inputs.id;
    sender.reserve(&drafts, &first).unwrap();
    let observer = Cursor::load(&drafts).unwrap().unwrap();
    sender.refused(&drafts).unwrap();

    let replacement = lab.preview(false).grant().unwrap();
    sender.reserve(&drafts, &replacement.inputs.id).unwrap();
    assert!(!observer.release_confirmed(&drafts).unwrap());
    lab.admit(&replacement).unwrap();
    assert!(observer.release_confirmed(&drafts).unwrap());
    assert_eq!(observer.request, Some(first));

    // An inconsistent bookmark cannot override the actual admission.
    journal::open(&lab.home)
        .unwrap()
        .execute("UPDATE desktop_session SET request=NULL", [])
        .unwrap();
    assert!(!sender.release_confirmed(&drafts).unwrap());
}

#[test]
fn a_damaged_competing_record_does_not_clear_a_reservation() {
    let lab = standalone();
    let drafts = Drafts::new(lab.home.clone());
    let mut cursor = Cursor::load(&drafts).unwrap().unwrap();
    let id = lab.preview(false).inputs.id;
    cursor.reserve(&drafts, &id).unwrap();
    lab.admit(&lab.preview(false).grant().unwrap()).unwrap();
    journal::open(&lab.home)
        .unwrap()
        .execute("UPDATE proposals SET body=X'00'", [])
        .unwrap();
    assert!(cursor.refused(&drafts).is_err());
    assert_eq!(Cursor::load(&drafts).unwrap().unwrap().request, Some(id));
}

#[test]
fn only_the_exact_standalone_offer_can_be_consumed() {
    let project = Lab::new();
    assert!(project.preview(false).disclosure().is_err());
    assert!(project.preview(true).disclosure().is_err());

    let lab = standalone();
    let offer = lab.preview(false);
    let d = offer.disclosure().unwrap();
    assert_eq!(d.question, "Why?");
    assert_eq!(d.calls, 2);
    assert_eq!(d.seconds, 12);
    assert_eq!(d.planner.profile, "codex");
    assert_eq!(d.planner.profile, d.reviewer.profile);
    assert!(d.planner.assignment.contains("offline"));
    assert!(offer.still_current(&d.id, lab.preview(false)).unwrap());
    assert!(
        !offer
            .still_current("different", lab.preview(false))
            .unwrap()
    );

    for change in [
        |p: &mut Preview| p.inputs.revision += 1,
        |p: &mut Preview| p.inputs.seconds -= 1,
        |p: &mut Preview| p.inputs.calls -= 1,
        |p: &mut Preview| p.inputs.profile.push('2'),
        |p: &mut Preview| p.inputs.reviewer.as_mut().unwrap().profile.push('2'),
        |p: &mut Preview| p.inputs.inventory.inspected = true,
        |p: &mut Preview| p.inputs.launch_sha256.clear(),
        |p: &mut Preview| p.inputs.brief.push('!'),
        |p: &mut Preview| {
            p.costs.insert("codex".into(), Cost::High);
        },
    ] {
        let mut fresh = lab.preview(false);
        change(&mut fresh);
        assert!(!offer.still_current(&d.id, fresh).unwrap());
    }

    let job = offer.grant().unwrap();
    let mut journal = lab.admit(&job).unwrap();
    let r = &mut journal.record;
    r.begin(Role::Propose, r.accepted_ms).unwrap();
    let attempt = &r.attempts[0];
    assert_eq!(attempt.stdin_sha256, digest(d.planner_input.as_bytes()));
    assert_eq!(attempt.schema_sha256, digest(d.planner_schema.as_bytes()));
    assert_eq!(d.grant, r.grant.name);
    assert_eq!(d.id, r.inputs.id);
    assert_eq!(d.brief, r.inputs.brief);
    let input: serde_json::Value = serde_json::from_str(&d.planner_input).unwrap();
    assert_eq!(input["instructions"], d.planner_instructions);
    assert_eq!(input["brief"], d.brief);
    assert!(input.get("inventory").is_none());
    assert!(input.get("excerpts").is_none());
    assert!(!d.planner_input.contains("never retain this"));
    assert!(!d.planner_input.contains("offline"));
}

fn saved_plan() -> (Lab, String) {
    let lab = standalone();
    let request = lab.preview(false).grant().unwrap();
    let drafts = Drafts::new(lab.home.clone());
    let mut cursor = Cursor::load(&drafts).unwrap().unwrap();
    cursor.reserve(&drafts, &request.inputs.id).unwrap();
    let mut journal = lab.admit(&request).unwrap();
    let mut plan = responses::proposal();
    plan["answer"]["observations"] = json!([]);
    let r = &mut journal.record;
    let id = r.inputs.id.clone();
    r.begin(Role::Propose, r.accepted_ms).unwrap();
    let attempt = r.attempts[0].id.clone();
    r.complete(
        &attempt,
        reply(&plan.to_string()),
        1,
        r.accepted_ms + 1,
        &mut vec![],
    )
    .unwrap();
    journal.save().unwrap();
    (lab, id)
}

#[test]
fn a_correction_target_and_a_review_target_are_distinct_even_at_the_same_tip() {
    let (lab, id) = saved_plan();
    let actions = reading(&lab).plan.unwrap().actions;
    let saved = review::Review::load(&lab.home, &id).unwrap();
    let change = actions.change.unwrap();
    let retry = actions.retry.unwrap();

    change.check(&saved, review::Role::Change).unwrap();
    retry.check(&saved, review::Role::Methodology).unwrap();
    assert!(change.check(&saved, review::Role::Methodology).is_err());
    assert!(retry.check(&saved, review::Role::Change).is_err());

    review::seed(&lab.home, &id);
    let updated = review::Review::load(&lab.home, &id).unwrap();
    assert!(change.check(&updated, review::Role::Change).is_err());
    assert!(retry.check(&updated, review::Role::Methodology).is_err());
    assert!(!lab.home.join("daemon.sock").exists());
}

#[test]
fn an_unreviewed_plan_stays_readable_and_a_damaged_review_cannot_endorse_it() {
    let (lab, id) = saved_plan();
    let saved = reading(&lab);
    assert_eq!(saved.phase, Phase::ReviewMissing);
    let plan = saved.plan.unwrap();
    assert_eq!(plan.method[0].body, "Compare orders.");
    assert!(plan.actions.retry.is_some());
    assert!(plan.actions.decision.is_none());
    review::seed(&lab.home, &id);
    let checked = reading(&lab);
    assert_eq!(checked.phase, Phase::Supported);
    let supported = checked.plan.unwrap();
    assert!(!supported.critique.is_empty());
    let assessment = supported.assessment.unwrap();
    assert_eq!(assessment.verdict, Verdict::Supported);
    let issue = &assessment.concerns[0];
    assert_eq!(issue.severity, "Limitation");
    assert_eq!(issue.target, "plan.comparisons[1].measure");
    assert_eq!(issue.proposal, supported.measurements[0].body);
    assert!(supported.actions.retry.is_none());
    let old = supported.actions.decision.unwrap();

    journal::open(&lab.home)
        .unwrap()
        .execute("UPDATE review_events SET body=X'00' WHERE number=2", [])
        .unwrap();
    let damaged = reading(&lab);
    assert_eq!(damaged.phase, Phase::ReviewMissing);
    let proposal = damaged.plan.unwrap();
    assert!(proposal.critique.is_empty());
    assert!(proposal.actions.decision.is_none());
    assert!(proposal.actions.change.is_none());
    assert!(proposal.actions.retry.is_none());
    assert!(old.commit(&lab.home, &id).is_err());
    assert_eq!(proposal.method[1].body, "Stop if either is missing.");
}

#[test]
fn an_outstanding_follow_up_holds_an_earlier_decision_inside_its_write_transaction() {
    let (lab, id) = saved_plan();
    review::seed(&lab.home, &id);
    let confirm = reading(&lab).plan.unwrap().actions.decision.unwrap();
    let db = journal::open(&lab.home).unwrap();
    let draft = &lab.draft.id;
    assert_eq!(Cursor::follow_up(&db, draft, &id).unwrap(), None);
    let pending = format!("review-{}", "b".repeat(32));
    Cursor::track(&db, draft, &id, Some(&pending)).unwrap();
    assert!(Cursor::follow_up(&db, "different", &id).is_err());
    assert!(Cursor::track(&db, draft, "different", None).is_err());
    assert!(confirm.commit(&lab.home, &id).is_err());
    let history = lab.history().unwrap().unwrap();
    let page = history
        .reading_at(Selection::Latest, Some(&pending))
        .unwrap();
    assert_eq!(page.phase, Phase::Unconfirmed);
    assert!(page.detail.contains(&pending));
    let plan = page.plan.unwrap();
    assert!(plan.assessment.is_some() && plan.decisions.is_empty());
    assert!(plan.actions.decision.is_none() && plan.actions.change.is_none());
    assert!(plan.actions.retry.is_none());
    let damaged = history
        .reading_at(Selection::Latest, Some("untrusted cell"))
        .unwrap();
    assert_eq!(damaged.phase, Phase::Unconfirmed);
    assert!(damaged.follow_up.is_none());
    assert!(!damaged.detail.contains("untrusted cell"));
    assert!(history.reading_at(Selection::Earlier(0), None).is_err());
    for tracked in [None, Some(pending.as_str())] {
        let held = history.reading_at(Selection::Earlier(2), tracked).unwrap();
        assert_eq!(held.follow_up.as_deref(), tracked);
        assert!(held.detail.contains("Revision 2 is unavailable"));

        if let Some(id) = tracked {
            assert_eq!(held.phase, Phase::Unconfirmed);
            assert!(held.detail.contains(id));
        } else {
            assert_eq!(held.phase, Phase::Supported);
        }

        let verified = held.plan.unwrap();
        assert_eq!(verified.revision, 1);
        assert!(verified.assessment.is_some());
        assert!(verified.actions.decision.is_none());
        assert!(verified.actions.change.is_none());
        assert!(verified.actions.retry.is_none());
    }
}

#[test]
fn reapproval_retains_the_original_stricter_evaluator_review_choice() {
    let (lab, id) = saved_plan();
    review::seed(&lab.home, &id);
    let first = review::Review::load(&lab.home, &id)
        .unwrap()
        .confirm(review::Choice::Approve, true)
        .unwrap()
        .commit(&lab.home)
        .unwrap();
    let plan = reading(&lab).plan.unwrap();
    assert_eq!(plan.accepted.as_ref(), Some(&first));
    assert!(plan.actions.change.is_none() && plan.actions.retry.is_none());
    let withdraw = plan.actions.decision.unwrap();
    assert_eq!(withdraw.withdrawal(), Some(first.as_str()));
    withdraw.commit(&lab.home, &id).unwrap();
    let plan = reading(&lab).plan.unwrap();
    assert!(plan.accepted.is_none() && plan.actions.change.is_some());
    let next = plan
        .actions
        .decision
        .unwrap()
        .commit(&lab.home, &id)
        .unwrap();
    assert_ne!(first, next);
    let plan = reading(&lab).plan.unwrap();
    assert_eq!(plan.decisions.len(), 3);
    assert!(matches!(
        plan.decisions[2].action,
        ReceiptAction::Accepted {
            review_required: true,
            requested: true,
            ..
        }
    ));
    let review = review::Review::load(&lab.home, &id).unwrap();
    assert!(review.handoff().unwrap().evaluator_review_required);
}

#[test]
fn a_damaged_draft_cannot_hide_or_reopen_a_submitted_plan_for_editing() {
    let (lab, proposal) = saved_plan();
    let drafts = Drafts::new(lab.home.clone());
    let plan = reading(&lab).plan.unwrap();
    journal::open(&lab.home)
        .unwrap()
        .execute("UPDATE drafts SET question=''", [])
        .unwrap();

    let saved = Cursor::load(&drafts).unwrap().unwrap();
    assert_eq!(saved.draft_id(), lab.draft.id);
    assert_eq!(saved.request.as_ref(), Some(&proposal));
    assert!(saved.draft().is_err());
    assert!(saved.verify(&drafts).is_err());
    assert!(Cursor::save(&drafts, Some(&saved), "Replacement?").is_err());

    let recovered = reading(&lab).plan.unwrap();
    assert_eq!(recovered.sha256, plan.sha256);
    assert!(recovered.actions.decision.is_none());
    assert!(recovered.actions.change.is_none());
    assert!(recovered.actions.retry.is_none());
    assert!(recovered.actions.reason.contains("Cannot verify"));
}

#[test]
fn a_bookmark_can_read_a_verified_prefix_without_the_draft_review_index() {
    let (lab, id) = saved_plan();
    review::seed(&lab.home, &id);
    let plan = reading(&lab).plan.unwrap();
    let db = journal::open(&lab.home).unwrap();
    db.execute("ALTER TABLE review_heads RENAME TO missing", [])
        .unwrap();
    assert!(History::for_proposal(&db, &lab.home, &id).is_err());
    assert!(lab.history().is_err());

    let history = History::for_bookmark(&db, &lab.home, &id).unwrap();
    assert!(history.has_reviews.is_none());
    let saved = history.reading().unwrap().plan.unwrap();
    assert_eq!(saved.sha256, plan.sha256);
    assert!(saved.assessment.is_some());
    assert!(saved.actions.decision.is_none() && saved.actions.change.is_none());
    assert!(saved.actions.retry.is_none() && saved.accepted.is_none());
    let decision = plan.actions.decision.unwrap();
    assert!(decision.commit(&lab.home, &id).is_err());
}
