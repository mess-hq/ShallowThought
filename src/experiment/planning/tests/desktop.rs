//! Exercise the projections with injected operator settings, a real grant
//! and the journal, without starting any provider or reading the user's PATH.

use super::*;
use crate::experiment::{
    desktop::{Phase, Reading},
    session::drafts::Cursor,
};

fn standalone() -> Lab {
    let mut lab = Lab::new();
    lab.draft = Cursor::save(&Drafts::new(lab.home.clone()), None, "Why?")
        .unwrap()
        .unwrap()
        .draft;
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

#[test]
fn an_unreviewed_plan_stays_readable_and_a_damaged_review_cannot_endorse_it() {
    let lab = standalone();
    let mut journal = lab.admit(&lab.preview(false).grant().unwrap()).unwrap();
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
    let saved = reading(&lab);
    assert_eq!(saved.phase, Phase::ReviewMissing);
    assert_eq!(saved.plan.unwrap().method[0].body, "Compare orders.");
    review::seed(&lab.home, &id);
    let checked = reading(&lab);
    assert_eq!(checked.phase, Phase::Supported);
    assert!(!checked.plan.unwrap().critique.is_empty());

    journal::open(&lab.home)
        .unwrap()
        .execute("UPDATE review_events SET body=X'00' WHERE number=2", [])
        .unwrap();
    let damaged = reading(&lab);
    assert_eq!(damaged.phase, Phase::ReviewMissing);
    let proposal = damaged.plan.unwrap();
    assert!(proposal.critique.is_empty());
    assert_eq!(proposal.method[1].body, "Stop if either is missing.");
}
