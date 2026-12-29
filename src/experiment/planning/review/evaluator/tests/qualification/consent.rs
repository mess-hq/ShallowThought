//! The person can inspect the exact terms without spending anything.
//! A vote for another decision, submission or runner never transfers.

use super::*;
use crate::experiment::{
    planning::review::Standing,
    session::{Brief, Drafts, drafts::Local},
};

fn edit_question(home: &Home) {
    let lab = &home.lab;
    let draft = lab.draft();
    let changed = Brief::new("Does reversing the list preserve its length?", None, false).unwrap();
    let standing = Standing::load(&lab.home, &lab.draft).unwrap();
    let local = Local {
        directory: None,
        greeting: "hi",
    };
    Drafts::new(lab.home.clone())
        .save(&draft, &changed, &standing, &local)
        .unwrap()
        .unwrap();
}

#[test]
fn blank_eof_wrong_pasted_earlier_and_interrupted_confirmations_spend_nothing() {
    let home = Home::new(CORRECTED);
    let before = home.lab.saved();

    for lines in [
        &[][..],
        &[""],
        &["yes"],
        &["4824820"],
        &["q"],
        &["i\n4824822", ""],
        &["inspect", "4824821"],
    ] {
        let (consent, screen) = home.preview().unwrap().confirm(&home, lines, || {});
        assert!(consent.is_none());
        assert!(screen.contains("Type 4824821"));

        if lines.first() == Some(&"inspect") {
            assert!(screen.contains("Type 4824822"));
            assert_eq!(screen.matches("SIMULATION ONLY").count(), 2);
        }
    }

    let (consent, _) = home
        .preview()
        .unwrap()
        .confirm(&home, &["4824821"], || home.signals.cancel());
    assert!(consent.is_none());
    assert_eq!(home.lab.saved(), before);
    assert_eq!(home.counts(), (0, 0, 0));
}

#[test]
fn a_matching_plan_does_not_establish_draft_compatibility() {
    type Change = fn(&mut Association);
    let different = Home::prepare(CORRECTED, |_, draft| {
        draft["source"] = json!(format!("{}\n", draft["source"].as_str().unwrap()));
    });
    assert!(
        different
            .lab
            .read()
            .evaluator(None, Part::Checks)
            .contains("5 synthetic cases")
    );
    assert!(different.lab.read().applicability(None).assigned().is_ok());
    assert!(matches!(
        different.preview(),
        Err(Failure::Blocked(Obstacle::Unscripted))
    ));

    let changed = Home::prepare(CORRECTED, |plan, _| {
        plan["resources"] = json!("Two examples.")
    });
    assert!(
        changed
            .lab
            .read()
            .evaluator(None, Part::Checks)
            .contains("No reviewed controls")
    );
    assert!(changed.preview().is_err());

    let ordinary = Home::new("always_positive");
    assert!(ordinary.lab.read().applicability(None).assigned().is_ok());
    assert!(matches!(
        ordinary.preview(),
        Err(Failure::Blocked(Obstacle::Unscripted))
    ));

    let changes: &[Change] = &[
        |a| {
            let other = Fixture::reversal(ENDPOINTS);
            a.program = Some(Program::pinned(other.name, other.source_sha256));
        },
        |a| a.policy = None,
        |a| a.policy.as_mut().unwrap().pins.mode = crate::experiment::execution::Mode::Isolated,
        |a| a.preparation.clear(),
    ];

    for change in changes {
        let mut home = Home::new(CORRECTED);
        let consent = home.consent();
        change(&mut home.trust);
        assert!(home.preview().is_err());
        assert!(home.owner().admit(&consent).is_err());
        assert_eq!(home.counts(), (0, 0, 0));
    }
}

#[test]
fn losing_capability_stops_admission_intent_receipt_and_publication() {
    let home = Home::new(CORRECTED);
    let confirmation = home.consent();
    home.trust.policy.as_ref().unwrap().revoke();
    let before = home.lab.saved();
    assert!(matches!(
        home.owner().admit(&confirmation),
        Err(Failure::Blocked(Obstacle::Unavailable))
    ));
    assert_eq!(home.lab.saved(), before);
    assert_eq!(home.counts(), (0, 0, 0));

    for (point, sent) in [
        (Point::BeforeIntent(0), 0),
        (Point::Intent(1), 2),
        (Point::Delivery(2), 3),
        (Point::Publication, 6),
    ] {
        let home = Home::new(CORRECTED);
        let owner = home.owner();
        let consent = home.consent();
        let ticket = owner.admit(&consent).unwrap();
        let mut double = simulated_runner();
        let stopped = interruption::pause_at(&owner, &ticket, &mut double, point, || {
            home.trust.policy.as_ref().unwrap().revoke();
        });
        assert!(matches!(stopped, Err(Failure::Refused("stopped"))));
        drop(owner);
        let read = reopen(&home.lab.home, &ticket.preparation, &ticket.id).unwrap();
        assert!(read.result.is_none() && !read.current);
        assert_eq!(read.state.end, Some(End::Retired));
        assert_eq!(read.state.intents.len(), sent);
        assert_eq!(home.counts(), (1, 6, 0));
        assert_eq!(double.calls.len(), sent);
        assert!(home.owner().admit(&consent).is_err());

        if matches!(point, Point::Intent(_) | Point::Delivery(_)) {
            let last = read.state.intents.last().unwrap().receipt.as_ref().unwrap();
            assert!(last.late);
            assert_eq!(last.raw.as_bytes(), double.last.as_deref().unwrap());
        }
    }
}

#[test]
fn rehashing_changed_terms_cannot_replace_the_owners_selection() {
    type Change = fn(&mut Terms);
    let changes: &[Change] = &[
        |t| t.purpose = "evaluator-author-v1".into(),
        |t| t.assignment_id = None,
        |t| t.assignment_id = Some(format!("assignment-{}", "f".repeat(64))),
        |t| t.id.push('0'),
        |t| t.previous = Some("other".into()),
        |t| t.basis.source.brief_sha256.clear(),
        |t| t.basis.revision = 1,
        |t| t.basis.plan_sha256.clear(),
        |t| t.basis.assessment.review.clear(),
        |t| t.basis.assessment.sha256.clear(),
        |t| t.basis.decision.clear(),
        |t| t.basis.decision_sha256.clear(),
        |t| t.basis.evaluator_review_required = false,
        |t| t.basis.review_flag = false,
        |t| t.preparation.clear(),
        |t| t.number += 1,
        |t| t.request_sha256.clear(),
        |t| t.schema_sha256.clear(),
        |t| t.author_grant.inputs_sha256.clear(),
        |t| t.target.clear(),
        |t| t.draft.source_sha256.clear(),
        |t| t.draft.submission_sha256.clear(),
        |t| t.constraints.clear(),
        |t| t.permissions = "Everything allowed".into(),
        |t| t.plan_content_sha256.clear(),
        |t| t.contract_sha256.clear(),
        |t| t.guide_sha256.clear(),
        |t| t.format = controls::Format::SharedV1 { fields: vec![] },
        |t| t.suite_sha256.clear(),
        |t| t.manifest_sha256.clear(),
        |t| t.rule.clear(),
        |t| t.assignment.pins.mode = crate::experiment::execution::Mode::Isolated,
        |t| t.assignment.pins.runner.clear(),
        |t| t.assignment.pins.toolchain.clear(),
        |t| t.assignment.pins.policy.clear(),
        |t| t.assignment.pins.build = t.assignment.pins.run,
        |t| t.assignment.pins.run = t.assignment.pins.build,
        |t| t.assignment.programs[0].build.push('a'),
        |t| t.assignment.programs[0].runs.reverse(),
        |t| t.assignment.programs[0].runs[2].attempt.clear(),
        |t| t.assignment.programs[0].runs[1].input_sha256.clear(),
        |t| t.assignment.programs[0].runs[0].expected_sha256.clear(),
        |t| t.budget.builds += 1,
        |t| t.budget.trials += 1,
        |t| t.budget.stdout = None,
        |t| t.budget.stdout.as_mut().unwrap().rule.clear(),
        |t| t.budget.stdout.as_mut().unwrap().required -= 1,
        |t| t.budget.stdout.as_mut().unwrap().effective -= 1,
        |t| t.budget.stdout.as_mut().unwrap().maximum -= 1,
        |t| t.budget.retries += 1,
        |t| t.budget.model_calls += 1,
        |t| t.budget.project_operations += 1,
        |t| t.budget.deadline_ms += 1,
    ];
    let home = Home::new(ENDPOINTS);
    let consent = home.consent();
    let owner = home.owner();
    let before = home.lab.saved();

    for (n, change) in changes.iter().enumerate() {
        let mut other = consent.clone();
        change(&mut other.record.terms);
        other.record.sha256 = hash(&other.record.terms).unwrap();
        assert!(owner.admit(&other).is_err(), "change {n}");
    }

    let mut broken = consent.clone();
    broken.record.sha256.clear();
    assert!(owner.admit(&broken).is_err());
    assert_eq!(home.lab.saved(), before);
    assert_eq!(home.counts(), (0, 0, 0));
    assert!(owner.admit(&consent).is_ok());
}

#[test]
fn stale_authority_never_spends_a_qualification() {
    type Change = fn(&Home);
    let changes: &[Change] = &[
        |h| {
            h.lab.decide(Choice::Withdraw);
        },
        |h| {
            h.lab.decide(Choice::Withdraw);
            h.lab.decide(Choice::Approve);
        },
        |h| h.lab.edit_preference(),
        edit_question,
        |h| {
            let job = h.lab.request(&h.lab.draft()).unwrap();
            let mut newer = h.lab.propose(&job).unwrap();
            newer.record.stop = Some(super::super::Stop::Cancelled);
            newer.save().unwrap();
        },
        |h| {
            h.lab
                .db()
                .execute("DELETE FROM preparation_heads", [])
                .unwrap();
        },
        |h| {
            h.lab.db().execute("DELETE FROM preparations", []).unwrap();
        },
        |h| h.signals.cancel(),
        |h| h.signals.ms.store(10_000, Ordering::SeqCst),
    ];

    for (n, change) in changes.iter().enumerate() {
        let home = Home::new(CORRECTED);
        let consent = home.consent();
        change(&home);
        let before = home.lab.saved();
        assert!(home.owner().admit(&consent).is_err(), "change {n}");
        assert_eq!(home.lab.saved(), before);
        assert_eq!(home.counts(), (0, 0, 0));
        assert!(idle(&home.lab.db()).unwrap());
    }
}

#[test]
fn identical_plan_and_source_under_a_new_decision_need_separate_consent() {
    let mut same = Value::Null;
    let mut home = Home::prepare(CORRECTED, |_, answer| same = answer.clone());
    let old = home.consent();
    let lab = &home.lab;
    lab.decide(Choice::Withdraw);
    lab.read()
        .confirm(Choice::Approve, true)
        .unwrap()
        .commit(&lab.home)
        .unwrap();
    run(lab, reply(&same));
    assert!(home.preview().is_err());
    let current = lab.read();
    home.trust = Association::register(CORRECTED, current.preparation(None).unwrap());
    assert!(matches!(
        home.preview(),
        Err(Failure::Blocked(Obstacle::Unassigned))
    ));
    std::fs::write(lab.home.join(catalog::FILE), catalog::fixture()).unwrap();
    current.assign_checks(&lab.home).unwrap();
    let fresh = home.consent();
    let before = &old.record.terms;
    let after = &fresh.record.terms;
    assert_eq!(before.basis.plan_sha256, after.basis.plan_sha256);
    assert_eq!(before.basis.assessment, after.basis.assessment);
    assert_eq!(before.draft.source_sha256, after.draft.source_sha256);
    assert_ne!(
        before.draft.submission_sha256,
        after.draft.submission_sha256
    );
    assert_ne!(before.basis.decision, after.basis.decision);
    assert_ne!(before.preparation, after.preparation);
    assert_ne!(before.assignment_id, after.assignment_id);
    assert_eq!((before.number, after.number), (1, 2));
    let owner = home.owner();
    assert!(owner.admit(&old).is_err());
    assert_eq!(home.counts(), (0, 0, 0));
    assert!(owner.admit(&fresh).is_ok());
    assert_eq!(home.counts(), (1, 6, 1));
}

#[test]
fn unrelated_questions_and_profile_changes_do_not_rewrite_the_submission() {
    let home = Home::new(CORRECTED);
    let consent = home.consent();
    let before = home.lab.read().evaluator(None, Part::Source);
    home.lab.send(
        Role::Ask,
        "Why?",
        json!({"kind":"unknown","reason":"No data yet."}),
    );
    std::fs::write(home.lab.home.join("environment.toml"), "unavailable").unwrap();
    assert_eq!(home.lab.read().evaluator(None, Part::Source), before);
    assert!(home.owner().admit(&consent).is_ok());
}

#[test]
fn a_registered_source_and_approval_cannot_qualify_a_v1_request() {
    use super::super::Request;

    let mut home = Home::new(CORRECTED);
    let saved = home.lab.read();
    let mut record = saved.preparation(None).unwrap().clone();
    let request = Request::new(&saved, record.basis.revision).unwrap();

    // Keep even the exact registered program and give the host a matching
    // registration for the old submission. Only the author binding is absent.
    record.version = 1;
    record.inputs.binding = None;
    record.inputs.stdin_sha256 = hash(&request).unwrap();
    record.grant = record.inputs.grant(&record.basis).unwrap();
    let draft = record.draft.as_mut().unwrap();
    draft.version = 1;
    draft.submission_sha256 = hash(&(
        1,
        &record.basis,
        &record.inputs,
        &record.grant,
        &record.attempt,
    ))
    .unwrap();
    let bytes = serde_json::to_vec(&record).unwrap();
    let db = home.lab.db();
    assert_eq!(
        db.execute(
            "UPDATE preparations SET body=?,sha256=? WHERE id=?",
            (&bytes, digest(&bytes), &record.inputs.id),
        )
        .unwrap(),
        1
    );
    home.trust = Association::register(CORRECTED, &record);
    let restored = home.lab.read();
    assert!(restored.prepared());
    assert!(
        restored
            .evaluator(None, Part::Checks)
            .contains("did not bind")
    );
    assert!(matches!(
        home.preview(),
        Err(Failure::Blocked(Obstacle::Generic))
    ));
    assert_eq!(home.counts(), (0, 0, 0));
}
