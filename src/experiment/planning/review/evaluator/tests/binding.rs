//! A reviewed plan selects only a public interface. Admission, delivery,
//! settlement and replay independently verify what that particular grant
//! covered. The injected replies are never compiled or run.

use std::time::Instant;

use super::super::assignment::PublicMatch;
use super::*;
use crate::experiment::{
    controls::{Format, Suite},
    evaluator_controls::Fixture,
    planning::review::calls::MAX_INPUT,
    reviewed_controls::{REVERSAL, SWEEP},
    service::HomeLock,
};

pub(super) fn reversal() -> Lab {
    let plan: Value = serde_json::from_str(Fixture::reversal("corrected").plan).unwrap();
    let lab = qualification::proposed(plan.clone());
    qualification::approve(&lab, &plan);
    lab
}

#[test]
fn an_invalid_match_never_reaches_consent() {
    let lab = reversal();
    let review = lab.read();
    let request = Request::new(&review, 2).unwrap();
    let before = lab.saved();
    assert_eq!(review.checks_action(false).unwrap(), Action::Ordinary);
    assert!(super::checks::show(&lab, Stage::Design).is_err());
    assert!(super::checks::show(&lab, Stage::Both).is_err());
    assert_eq!(
        reviewed_controls::matching(&hash(&request.authoring().unwrap().plan).unwrap()),
        Some(&REVERSAL)
    );

    for (mut files, reason) in [
        (REVERSAL.public, "declaration"),
        (REVERSAL.public, "guide"),
        (REVERSAL.public, "format"),
        (REVERSAL.public, "missing"),
    ] {
        match reason {
            "declaration" => files.declaration = SWEEP.public.declaration,
            "guide" => files.guide = SWEEP.public.guide,
            "format" => files.format = Format::SharedV1 { fields: vec![] },
            _ => files.guide = "",
        }

        let broken = reviewed_controls::Reviewed {
            public: files,
            ..REVERSAL
        };
        let error = request.clone().select(Some(&broken)).err().unwrap();
        assert!(error.to_string().contains(reason), "{error}");
    }

    // Even a valid JSON declaration fails if just the final newline is gone.
    let mut changed = REVERSAL;
    changed.public.declaration = changed.public.declaration.trim_end();
    assert!(request.select(Some(&changed)).is_err());
    assert_eq!(lab.saved(), before);
    assert!(idle(&lab.db()).unwrap());
    assert!(!lab.read().has_preparations());
}

#[test]
fn the_full_escaped_request_must_fit_before_consent() {
    let lab = reversal();
    let review = lab.read();
    let mut generic = Request::new(&review, 2).unwrap();
    let initial = serde_json::to_vec(&Request::admissible(&review).unwrap()).unwrap();
    let extra = MAX_INPUT - initial.len();
    generic
        .authoring_mut()
        .methodology_limits
        .push_str(&"\"".repeat(extra / 2));
    generic
        .authoring_mut()
        .methodology_limits
        .push_str(&"x".repeat(extra % 2));
    let exact = generic.clone().select(Some(&REVERSAL)).unwrap();
    assert_eq!(serde_json::to_vec(&exact).unwrap().len(), MAX_INPUT);
    generic.authoring_mut().methodology_limits.push('x');
    assert!(serde_json::to_vec(&generic).unwrap().len() < MAX_INPUT);
    let error = generic.select(Some(&REVERSAL)).err().unwrap();
    assert!(error.to_string().contains("192 KiB"));
    assert!(!lab.read().has_preparations());
}

#[test]
fn rehashing_a_substitution_does_not_change_what_the_owner_accepts() {
    type Change = fn(&mut Submission);
    let changes: &[Change] = &[
        |s| s.version = 1,
        |s| s.basis.revision = 1,
        |s| s.basis.source.record_sha256.clear(),
        |s| s.basis.plan_sha256.clear(),
        |s| s.basis.assessment.review.clear(),
        |s| s.basis.assessment.sha256.clear(),
        |s| s.basis.decision.clear(),
        |s| s.basis.decision_sha256.clear(),
        |s| s.basis.review_flag = false,
        |s| s.basis.evaluator_review_required = false,
        |s| s.inputs.id = format!("prepare-{}", "a".repeat(32)),
        |s| s.inputs.number += 1,
        |s| s.inputs.stdin_sha256.clear(),
        |s| s.inputs.schema_sha256.clear(),
        |s| s.inputs.settings.seconds -= 1,
        |s| s.inputs.settings.launch_sha256.clear(),
        |s| s.inputs.settings.environment_sha256.clear(),
        |s| s.inputs.settings.profile.clear(),
        |s| {
            s.inputs
                .binding
                .as_mut()
                .unwrap()
                .plan_content_sha256
                .clear()
        },
        |s| s.inputs.binding.as_mut().unwrap().contract_sha256.clear(),
        |s| s.inputs.binding.as_mut().unwrap().guide_sha256.clear(),
        |s| s.inputs.binding.as_mut().unwrap().format = Format::SharedV1 { fields: vec![] },
        |s| s.inputs.binding.as_mut().unwrap().version += 1,
        |s| s.inputs.binding.as_mut().unwrap().name.clear(),
        |s| s.inputs.binding.as_mut().unwrap().checks += 1,
        |s| s.inputs.binding = Some(SWEEP.verified().unwrap()),
        |s| s.inputs.binding = None,
    ];
    let lab = reversal();
    let before = lab.saved();
    let original = granted(&lab);

    for (case, change) in changes.iter().enumerate() {
        let mut submitted: Submission = serde_json::from_value(json!(original)).unwrap();
        change(&mut submitted);
        submitted.grant = submitted.inputs.grant(&submitted.basis).unwrap();
        assert!(admit(&lab, &submitted).is_err(), "change {case}");
    }

    let mut other = granted(&lab);
    other.grant.name = "evaluator-author-v1".into();
    assert!(admit(&lab, &other).is_err());
    assert_eq!(lab.saved(), before);
    assert!(idle(&lab.db()).unwrap());
    assert!(admit(&lab, &original).is_ok());
}

#[test]
fn admission_does_not_upgrade_or_downgrade_a_consistent_other_version() {
    let matched = reversal();
    let unmatched = approved();
    let old = Request::new(&matched.read(), 2).unwrap();
    let bound = Request::admissible(&matched.read()).unwrap();

    for (lab, request) in [(&matched, old), (&unmatched, bound)] {
        let mut job = granted(lab);
        job.version = request.version;
        job.inputs = Inputs::new(&job.basis, 1, &request, job.inputs.settings).unwrap();
        job.grant = job.inputs.grant(&job.basis).unwrap();
        assert!(admit(lab, &job).is_err());
        assert!(idle(&lab.db()).unwrap());
        assert!(!lab.read().has_preparations());
    }
}

#[test]
fn a_binding_is_absent_on_v1_and_required_on_v2() {
    let legacy = approved();
    let matched = reversal();

    for lab in [&legacy, &matched] {
        run(lab, reply(&draft()));
        let saved = lab.read();
        let record = saved.preparation(None).unwrap();
        let mut raw = json!(record);
        raw["inputs"]["binding"] = Value::Null;
        assert!(serde_json::from_value::<Record>(raw).is_err());
        let mut swapped = record.clone();
        swapped.version = 3 - record.version;
        assert!(swapped.check().is_err());
        assert!(swapped.belongs(&saved).is_err());
        let mut wrong = record.clone();
        wrong.draft.as_mut().unwrap().version = swapped.version;
        assert!(wrong.belongs(&saved).is_err());
        let mut changed = record.clone();
        changed.inputs.binding = if record.version == 1 {
            Some(REVERSAL.verified().unwrap())
        } else {
            None
        };
        changed.grant = changed.inputs.grant(&changed.basis).unwrap();
        assert!(changed.check().is_err());
        assert!(changed.belongs(&saved).is_err());
    }
}

#[test]
fn withdrawing_a_bound_request_before_direct_dispatch_never_starts_an_attempt() {
    let lab = reversal();
    let lock = HomeLock::held(&lab.home);
    let original = granted(&lab);
    let job = Job::admit(&lock, original, "owner", "build", Instant::now()).unwrap();
    lab.decide(Choice::Withdraw);
    lab.decide(Choice::Approve);
    job.run().unwrap();
    let review = lab.read();
    let record = review.preparation(None).unwrap();
    assert_eq!(record.version, 2);
    assert!(record.attempt.is_none());
    assert!(!record.held());
    let history = review.evaluator(None, Part::History);
    assert!(history.contains("Author request v2 · Unsent"));
    assert!(history.contains("Potentially billed 0"));
    assert!(!history.contains("Included the"));
    assert!(idle(&lab.db()).unwrap());
}

#[test]
fn settlement_rejects_a_different_frozen_request_and_retains_a_late_reply() {
    let lab = reversal();
    let first = granted(&lab);
    let (mut journal, request) = admit(&lab, &first).unwrap();
    begin(&mut journal);
    let mut wrong = request.clone();
    wrong.authoring_mut().methodology_limits.push(' ');
    let timing = Timing {
        now: journal.record.accepted_ms + 1,
        elapsed_ms: 1,
        expired: false,
    };
    let changed = journal.update(|r, _, loss| r.complete(&wrong, reply(&draft()), timing, loss));
    assert!(changed.is_err());
    assert!(journal.record.outstanding());
    lab.decide(Choice::Withdraw);
    lab.decide(Choice::Approve);
    settle(&mut journal, &request, reply(&draft()));
    let saved = lab.read();
    assert!(!saved.prepared());
    assert!(!journal.record.counted());
    assert!(journal.record.draft.is_some());
    let history = saved.evaluator(None, Part::History);
    assert!(history.contains("Reply received · not counted"));
    assert!(history.contains("Potentially billed 1"));
    assert!(admit(&lab, &first).is_err());
    run(&lab, reply(&draft()));
    assert!(lab.read().prepared());
}

#[test]
fn a_replacement_contract_cannot_change_the_recorded_request() {
    let lab = reversal();
    let exact = preview(&lab).unwrap().inspect().unwrap();
    run(&lab, reply(&draft()));
    let saved = lab.read();
    let record = saved.preparation(None).unwrap();
    // A later host could have an independently pinned replacement for this plan.
    let replacement = reviewed_controls::Reviewed {
        plan_sha256: REVERSAL.plan_sha256,
        ..SWEEP
    };
    let changed = PublicMatch::resolve(record, Some(&replacement))
        .lines(true)
        .join("\n");
    assert!(changed.contains("Sweep #92") && changed.contains("differs"));
    assert!(!changed.contains("synthetic cases") && !changed.contains("build"));
    assert!(PublicMatch::resolve(record, None).lines(true)[0].contains("No reviewed controls"));
    assert!(record.belongs(&saved).is_ok());
    let history = saved.evaluator(Some(1), Part::History);
    assert!(history.contains("List reversal v1 contract and guide"));
    assert!(history.contains(&exact));
}

#[test]
fn a_changed_withheld_answer_changes_only_the_suite() {
    let lab = reversal();
    let fixture = Fixture::reversal("corrected");
    let a = fixture.suite;
    // Changing through Value would reorder the approved plan, too.
    let original = serde_json::to_string(&a).unwrap();
    let changed = original.replacen(r#""state": "holds""#, r#""state": "fails""#, 1);
    let b: Suite = serde_json::from_str(&changed).unwrap();
    assert_eq!(a.plan_sha256(), b.plan_sha256());
    assert_eq!(serde_json::to_string(&b).unwrap(), changed);
    assert_eq!(a.controls().unwrap().len(), b.controls().unwrap().len());
    assert_ne!(a.sha256().unwrap(), b.sha256().unwrap());

    let request = |suite: &Suite| {
        let reviewed = reviewed_controls::matching(&suite.plan_sha256()).unwrap();
        let bound = Request::new(&lab.read(), 2)
            .unwrap()
            .select(Some(reviewed))
            .unwrap();
        serde_json::to_vec(&bound).unwrap()
    };

    assert_eq!(request(&a), request(&b));
    assert_eq!(
        request(&a),
        serde_json::to_vec(&preview(&lab).unwrap().request).unwrap()
    );
}
