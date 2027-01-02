//! Hold the evidence fixed while varying what the reviewer claims.

use super::*;
use crate::experiment::planning::{Settings, review::contract::Validation};

pub(super) fn supported(view: &Review) -> Value {
    json!({
        "kind":"assessment", "outcome":"supported", "decision":view.latest().plan.decision,
        "conclusion":"Which item each reader chooses first.",
        "limits":"General preference is unknown.",
        "alternative":"Familiarity with the lists could affect the result.",
        "decision_test":"Reconsider if the order makes no difference.",
        "question":"",
        "findings":[{"severity":"limitation","target":"plan.comparisons[1].measure",
            "constraint":"Why?", "consequence":"The result is local to these readers.",
            "repair":"Label it as a pilot.", "basis":"design", "citations":[]}]
    })
}

/// Install a checked assessment for client tests without changing the
/// fixture's operator file or relying on a provider executable.
pub(in crate::experiment) fn seed(home: &Path, proposal: &str) {
    let original: Record = serde_json::from_str(ORIGINAL).unwrap();
    let i = original.inputs;
    let settings = Settings {
        runtime: i.runtime,
        profile: "fixture".into(),
        reviewer: None,
        seconds: 30,
        environment_sha256: i.environment_sha256,
        launch_sha256: i.launch_sha256,
    };
    let job = journal::append(home, proposal, |review, db| {
        let request = calls::bounded(review, Role::Methodology, "")?;
        let inputs = calls::Inputs::new(db, &request, "", settings)?;
        let intent = Intent {
            grant: inputs.grant(&review.stamp())?,
            inputs,
            owner: "test-owner".into(),
            build: "test-build".into(),
            accepted_ms: 1_700_000_000_000,
            deadline_ms: 1_700_000_030_000,
            parent: None,
            reviewer_stdin: calls::reviewer_stdin(&request)?,
        };
        let job = Job::new(home, review, &intent, request);
        Ok((journal::Entry::Intent(Box::new(intent)), job))
    })
    .unwrap();
    let plan = Review::load(home, proposal).unwrap();
    finish(&job, supported(&plan)).unwrap();
}

fn blocked(view: &Review) -> Value {
    let mut reply = supported(view);
    reply["outcome"] = json!("revision_needed");
    reply["findings"][0]["severity"] = json!("blocker");
    reply
}

#[test]
fn an_unsupported_design_has_no_approval_route_or_fresh_vote() {
    let lab = Lab::new();
    let before = lab.read();
    let reply = blocked(&before);
    let after = lab.send(Role::Methodology, "", reply.clone());
    assert_eq!(before.latest().sha256, after.latest().sha256);
    assert!(after.method(None).contains("Blocker"));
    assert!(after.check_turn(Role::Methodology).is_err());
    assert!(after.confirm(Choice::Approve, false).is_err());
    let saved = lab.saved();

    for assessment in [None, Some(after.assessment(1).unwrap().id)] {
        let forged = decision::Confirmation {
            desktop: false,
            stamp: after.stamp(),
            action: decision::Action::Approve {
                evaluator_review_required: true,
                review_flag: true,
                assessment,
            },
        };
        assert!(forged.commit(&lab.home).is_err());
    }

    assert_eq!(lab.saved(), saved);
    let question = lab.preview(Role::Ask, "Why?").unwrap();
    let request = json!(question.request);
    assert!(request.get("methodology").is_none());
    assert!(request["previous"].is_null());
    let correction = lab
        .preview(Role::Change, "Apply the suggested correction.")
        .unwrap();
    let request = json!(correction.request);
    assert_eq!(request["methodology"]["findings"], reply["findings"]);
    assert_eq!(request["message"], "Apply the suggested correction.");
    let changed = lab.admit(correction).unwrap();
    finish(&changed, replacement(&after)).unwrap();
    let new = lab.read();
    assert_eq!(new.number(), 2);
    assert!(new.confirm(Choice::Approve, true).is_err());
    assert!(new.method(Some(1)).contains("Blocker"));
    let request = json!(lab.preview(Role::Methodology, "").unwrap().request);
    assert_eq!(
        request["corrections"],
        json!(["Apply the suggested correction."])
    );
    assert_eq!(request["plan"], json!(new.latest().plan));

    for key in [
        "previous",
        "methodology",
        "message",
        "inventory",
        "awaiting_clarification",
    ] {
        assert!(request.get(key).is_none(), "{key}");
    }

    let ready = lab.assess();
    let checked = ready.eligible().unwrap();
    let confirmation = ready.confirm(Choice::Approve, false).unwrap();
    let prompt = ready.decision_prompt(&confirmation);
    assert!(prompt.contains(&checked.review) && prompt.contains(&checked.sha256));
    confirmation.commit(&lab.home).unwrap();
    assert_eq!(lab.read().handoff().unwrap().assessment, &checked);
    lab.decide(Choice::Withdraw);
    assert!(lab.preview(Role::Methodology, "").is_err());
    lab.decide(Choice::Approve);
    assert_eq!(lab.read().handoff().unwrap().assessment, &checked);
}

#[test]
fn references_are_checked_and_findings_determine_eligibility() {
    let lab = Lab::new();
    let review = lab.read();

    let check = |value: &Value| {
        let wire = json!({"version":1, "answer":value}).to_string();
        contract::validate(&review, Role::Methodology, &wire).0
    };

    let reply = supported(&review);
    assert_eq!(
        check(&reply),
        Validation::Assessment(method::Outcome::Supported)
    );

    for (path, value) in [
        ("/decision", json!("Which order is feasible?")),
        ("/outcome", json!("revision_needed")),
        ("/question", json!("Why?")),
        ("/alternative", json!("")),
        ("/decision_test", json!("hidden\u{202e}")),
        ("/conclusion", json!("x".repeat(1025))),
        ("/findings/0/severity", json!("blocker")),
        ("/findings/0/target", json!("plan.comparisons[0]")),
        ("/findings/0/target", json!("plan.comparisons[2].vary")),
        ("/findings/0/target", json!("plan.comparisons[1].missing")),
        ("/findings/0/target", json!("plan")),
        ("/findings/0/constraint", json!("a fabricated requirement")),
        ("/findings/0/repair", json!("")),
        ("/findings/0/basis", json!("source")),
        ("/findings/0/citations", answer()["citations"].clone()),
        ("/findings", json!(vec![reply["findings"][0].clone(); 7])),
    ] {
        let mut changed = reply.clone();
        *changed.pointer_mut(path).unwrap() = value;
        assert_eq!(check(&changed), Validation::InvalidReply, "{path}");
    }

    let mut source = blocked(&review);
    source["findings"][0]["basis"] = json!("source");
    source["findings"][0]["citations"] = answer()["citations"].clone();
    assert_eq!(
        check(&source),
        Validation::Assessment(method::Outcome::RevisionNeeded)
    );
    source["findings"][0]["citations"][0]["quote"] = json!("first");
    assert_eq!(check(&source), Validation::InvalidReply);

    let mut missing = reply;
    missing["outcome"] = json!("clarification");
    missing["findings"][0]["severity"] = json!("missing_decision");
    assert_eq!(check(&missing), Validation::InvalidReply);
    missing["question"] = json!("Which reader should decide?");
    let view = lab.send(Role::Methodology, "", missing.clone());
    assert!(view.summary().contains("Which reader should decide?"));
    assert!(view.confirm(Choice::Approve, true).is_err());
    assert!(view.check_turn(Role::Methodology).is_err());
    missing["findings"]
        .as_array_mut()
        .unwrap()
        .push(blocked(&review)["findings"][0].clone());
    assert_eq!(check(&missing), Validation::InvalidReply);
}

#[test]
fn a_late_cancelled_or_superseded_critique_cannot_change_the_plan() {
    for case in [
        "cancel",
        "timeout",
        "elapsed",
        "supersede",
        "clock",
        "monotonic",
    ] {
        let lab = Lab::new();
        let review = lab.read();
        let job = lab
            .admit(lab.preview(Role::Methodology, "").unwrap())
            .unwrap();
        let pending = lab.read();
        assert!(pending.confirm(Choice::Approve, true).is_err());
        assert!(pending.check_turn(Role::Methodology).is_err());
        let mut settled = job.deadline_ms - 1;
        let mut elapsed = 3;

        match case {
            "cancel" => job.cancel().unwrap(),
            "timeout" => settled += 1,
            "elapsed" => elapsed = 12_000,
            "supersede" => lab.edit_preference(),
            "clock" => settled = 0,
            _ => {}
        }

        job.finish(
            response(supported(&review)),
            elapsed,
            settled,
            case == "monotonic",
        )
        .unwrap();
        let after = lab.read();
        assert!(after.assessment(1).is_none(), "{case}");
        assert!(after.confirm(Choice::Approve, false).is_err());
        assert!(
            after.turns[0]
                .completion
                .as_ref()
                .unwrap()
                .result
                .message
                .is_ok()
        );
        assert!(finish(&job, supported(&review)).is_err());
        assert_eq!(after.latest().sha256, review.latest().sha256);

        if case != "supersede" {
            assert!(lab.assess().eligible().is_some());
        }
    }
}

#[test]
fn charge_uncertainty_applies_only_to_possibly_delivered_reviewer_prompts() {
    use crate::experiment::{desktop::Selection, investigation::research::FailureKind};

    let lab = Lab::new();

    for (failure, status, may_cost) in [
        (
            FailureKind::Launch,
            Status::Io("worker I/O failed".into()),
            false,
        ),
        (FailureKind::Unauthenticated, Status::Exit(1), true),
        // Failing to launch a retry cannot erase a previous possible charge.
        (
            FailureKind::Launch,
            Status::Io("worker I/O failed".into()),
            true,
        ),
    ] {
        let job = lab
            .admit(lab.preview(Role::Methodology, "").unwrap())
            .unwrap();
        let reply = ReadOnlyReply {
            preflight_confirmed: None,
            status,
            observation: Observation::default(),
            message: Err(failure),
        };
        job.finish(reply, 2, job.deadline_ms - 1, false).unwrap();
        let (_, detail, plan) = lab.read().reading(Selection::Latest, None, true).unwrap();

        assert_eq!(plan.prior_review_may_cost, may_cost);
        assert!(plan.actions.retry.is_some());
        let withheld = failure == FailureKind::Launch;
        let call = &plan.calls.last().unwrap().body;
        assert_eq!(call.contains("No prompt was sent"), withheld);
        assert_eq!(call.contains("billed cost unknown"), !withheld);
        assert_eq!(detail.contains("No prompt was sent"), withheld);
        assert_eq!(detail.contains("charges"), !withheld);
    }
}

fn large_replacement(clarifications: usize) -> (Lab, Review) {
    let lab = Lab::new();
    let question = json!({
        "kind":"clarification", "question":"Which order?", "why":"Two choices."
    });

    // Each clarification is valid and retained. Escaping makes the accumulated
    // input large while leaving room for a final short correction.
    for _ in 0..clarifications {
        lab.send(Role::Change, &"\\".repeat(4096), question.clone());
    }

    let mut answer = replacement(&lab.read());

    for key in [
        "decision",
        "rationale",
        "constraints",
        "user_statements",
        "first_test",
        "suggested_thresholds",
        "stop",
        "assumptions",
        "unknowns",
        "permissions",
    ] {
        answer["plan"][key] = json!("\\".repeat(1024));
    }

    let saved = lab.send(Role::Change, "Keep both.", answer);
    assert_eq!(saved.number(), 2);
    assert_eq!(saved.latest().corrections.len(), clarifications + 1);
    (lab, saved)
}

#[test]
fn a_verified_replacement_can_outgrow_its_reviewer_request() {
    use crate::experiment::desktop::{Phase, Selection};

    let (lab, saved) = large_replacement(22);
    assert!(matches!(
        calls::bounded(&saved, Role::Methodology, ""),
        Err(Error::ReviewInputTooLarge)
    ));
    let tip = saved.stamp();
    let (phase, _, plan) = saved.reading(Selection::Latest, None, true).unwrap();
    assert_eq!(phase, Phase::ReviewMissing);
    assert_eq!(plan.revision, 2);
    assert!(plan.actions.decision.is_none());
    assert!(plan.actions.retry.is_none());
    assert!(plan.actions.change.is_none());
    assert!(plan.actions.reason.contains("limits"));
    assert_eq!(lab.read().stamp(), tip);
}

#[test]
fn a_long_discussion_can_rule_out_changes_while_review_and_approval_still_fit() {
    use crate::experiment::desktop::{Phase, Selection};

    let (lab, saved) = large_replacement(20);
    calls::bounded(&saved, Role::Methodology, "").unwrap();
    assert!(matches!(
        calls::bounded(&saved, Role::Change, "x"),
        Err(Error::ReviewInputTooLarge)
    ));
    let tip = saved.stamp();
    let (phase, _, plan) = saved.reading(Selection::Latest, None, true).unwrap();
    assert_eq!(phase, Phase::ReviewMissing);
    assert!(plan.actions.retry.is_some());
    assert!(plan.actions.decision.is_none());
    assert!(plan.actions.change.is_none());
    let reason = plan.actions.change_limit.unwrap();
    assert!(reason.contains("limit for changes") && reason.contains("fresh proposal"));
    assert_eq!(lab.read().stamp(), tip);

    let assessed = lab.send(Role::Methodology, "", supported(&saved));
    let tip = assessed.stamp();
    let (phase, _, plan) = assessed.reading(Selection::Latest, None, true).unwrap();
    assert_eq!(phase, Phase::Supported);
    assert!(plan.actions.decision.is_some());
    assert!(plan.actions.retry.is_none() && plan.actions.change.is_none());
    assert_eq!(plan.actions.change_limit, Some(reason));
    assert_eq!(lab.read().stamp(), tip);
}
