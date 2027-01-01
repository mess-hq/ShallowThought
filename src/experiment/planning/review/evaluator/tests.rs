//! Prepare from an approved fixture with injected replies. No process
//! starts, and the source in these replies is never written to a file.

mod assignment;
mod binding;
pub(super) mod checks;
mod contract;
mod correction;
pub(super) mod qualification;
mod recovery;
mod retirement;

use std::fs;

use serde_json::{Value, json};

use super::{
    basis::Loss,
    contract::{Reply, SCHEMA, Validation},
    journal::Journal,
    record::Timing,
    *,
};
use crate::experiment::{
    investigation::research::FailureKind,
    planning::{
        digest, idle,
        record::Stop,
        review::{Choice, attempt::Exposure, tests::Lab},
    },
    process::Status,
    worker::{Observation, ReadOnlyReply},
};

/// Tabs, a multibyte letter and a final newline must all survive.
const SOURCE: &str = "package main\n\n// é keeps its bytes.\nfunc main() {\n\tcheck()\n}\n";

fn approved() -> Lab {
    let lab = Lab::reviewed();
    lab.decide(Choice::Approve);
    lab
}

fn preview(lab: &Lab) -> Result<Preview, Error> {
    Preview::freeze(
        &lab.read(),
        &lab.home,
        Launches::fixture(lab.launch(), NEED),
        lab.home.clone().into(),
    )
}

fn granted(lab: &Lab) -> Submission {
    preview(lab).unwrap().grant().unwrap()
}

fn admit(lab: &Lab, job: &Submission) -> Result<(Journal, Request), Error> {
    Journal::admit(&lab.home, job, "test-owner", "test-build")
}

fn begin(journal: &mut Journal) {
    let now = journal.record.accepted_ms;
    journal.update(|r, _, _| r.begin(now)).unwrap();
}

fn settle(journal: &mut Journal, request: &Request, reply: ReadOnlyReply) {
    let timing = Timing {
        elapsed_ms: 5,
        now: journal.record.accepted_ms + 5,
        expired: false,
    };
    journal
        .update(|r, _, loss| r.complete(request, reply, timing, loss))
        .unwrap();
}

/// Admit, start and settle one call. Return the preparation's ID.
fn run(lab: &Lab, reply: ReadOnlyReply) -> String {
    let (mut journal, request) = admit(lab, &granted(lab)).unwrap();
    begin(&mut journal);
    settle(&mut journal, &request, reply);
    assert!(!journal.record.held());
    journal.record.inputs.id
}

pub(super) fn reply(answer: &Value) -> ReadOnlyReply {
    ReadOnlyReply {
        preflight_confirmed: None,
        status: Status::Exit(0),
        observation: Observation::default(),
        message: Ok(wrapped(answer)),
    }
}

fn failed() -> ReadOnlyReply {
    ReadOnlyReply {
        preflight_confirmed: None,
        status: Status::Exit(3),
        observation: Observation::default(),
        message: Err(FailureKind::Process),
    }
}

fn wrapped(answer: &Value) -> String {
    json!({"version":1,"answer":answer}).to_string()
}

pub(super) fn draft() -> Value {
    json!({
        "kind":"evaluator", "source":SOURCE,
        "checks":"Compare the first item each reader saw.",
        "can_answer":"Whether order changes the first item seen.",
        "inputs":[{"name":"reader","unit":"none","description":"One reader."}],
        "missing_data":"A missing reader blocks the comparison.",
        "coverage":[
            {"plan":"plan.comparisons[1].hold_fixed","by":{"kind":"source","first":4,"last":6}},
            {"plan":"plan.comparisons[1].measure","by":{"kind":"owner","duty":"Record each reader's first item."}},
            {"plan":"plan.comparisons[1].correctness","by":{"kind":"source","first":5,"last":5}},
            {"plan":"plan.stop","by":{"kind":"source","first":1,"last":6}}
        ]
    })
}

fn inability() -> Value {
    json!({"kind":"inability","reason":"No record format was approved.",
        "missing":"How one reader's choice is written down."})
}

#[test]
fn one_grant_yields_one_inert_draft_bound_to_the_exact_approval() {
    let lab = Lab::reviewed();
    assert!(lab.read().check_prepare().is_err());
    let approval = lab.decide(Choice::Approve);
    let shown = preview(&lab).unwrap();
    let summary = shown.summary();
    let review = lab.read();
    let handoff = review.handoff().unwrap();

    for text in [
        "codex · Codex",
        "cost rating unknown",
        "1 selected excerpt",
        "no corrections",
        "Maximum       1 model call · 12 s · no experiments",
        &approval,
        handoff.decision_sha256,
        &handoff.revision.sha256,
        &handoff.assessment.review,
        &handoff.assessment.sha256,
        "Evaluator review was not requested",
    ] {
        assert!(summary.contains(text), "{text}\n{summary}");
    }

    let job = shown.grant().unwrap();
    let (mut journal, request) = admit(&lab, &job).unwrap();
    assert!(admit(&lab, &job).is_err(), "one grant, one admission");
    begin(&mut journal);
    // No owner serves this home, so an open call can only read as lost.
    let open = lab.read().evaluator(None, Part::Summary);
    assert!(open.contains("Its result and cost are unknown"), "{open}");
    settle(&mut journal, &request, reply(&draft()));
    assert!(admit(&lab, &job).is_err(), "a settled grant stays spent");

    // Reading needs neither settings nor an executable.
    fs::remove_file(lab.home.join("environment.toml")).unwrap();
    fs::remove_file(lab.home.join("offline")).unwrap();
    let review = lab.read();
    assert!(review.prepared());
    let digests = journal.record.draft.clone().unwrap();
    assert_eq!(digests.source_sha256, digest(SOURCE.as_bytes()));
    assert_eq!(
        review.preparations.list[0]
            .evaluator(&review)
            .unwrap()
            .source,
        SOURCE
    );

    let view = review.evaluator(None, Part::Summary);

    for text in [
        "Draft 1 · Behavior unchecked · Nothing has run against the project",
        "Proposed by the author",
        "Whether order changes the first item seen.",
        "General preference is unknown.",
        "Reader behavior.",
        "Ask participants.",
        "Evaluator review is optional because you did not request it",
        &digests.source_sha256,
    ] {
        assert!(view.contains(text), "{text}\n{view}");
    }

    let source = review.evaluator(Some(1), Part::Source);
    assert!(source.contains("  5 │ \tcheck()"), "{source}");
    let mapping = review.evaluator(Some(1), Part::References);
    assert!(mapping.contains("plan.comparisons[1].correctness · approved text\n  │ Same words"));
    assert!(mapping.contains("Author points to source lines 5–5\n    5 │ \tcheck()"));
    assert!(mapping.contains("Record each reader's first item."));
    let plan = review.open_plan();
    assert!(plan.contains("An evaluator draft exists as text. Its behavior is unchecked."));
    assert!(!plan.contains("No evaluator has been created"));
    assert!(review.history().contains("Potentially billed 1"));
}

#[test]
fn the_author_gets_the_approved_material_and_nothing_else() {
    let lab = Lab::reviewed();
    lab.send(
        Role::Ask,
        "A private aside?",
        json!({"kind":"unknown","reason":"Discussion stays out."}),
    );
    lab.decide(Choice::Approve);
    let operator = fs::read_to_string(lab.home.join("environment.toml")).unwrap()
        + "cost = \"high\"\ndescription = \"Private note.\"\n";
    fs::write(lab.home.join("environment.toml"), operator).unwrap();
    let shown = preview(&lab).unwrap();
    assert!(shown.summary().contains("cost rating high"));
    let sent = serde_json::to_string(&shown.request).unwrap();

    for text in [
        "Compare orders.",
        "Stop if either is missing.",
        "General preference is unknown.",
        "first\\nsecond\\n",
        "plan.comparisons[1].measure",
    ] {
        assert!(sent.contains(text), "{text}");
    }

    for private in [
        "Private note",
        "A private aside",
        "Discussion stays out",
        "Which item each reader chooses first",
        "Label it as a pilot",
        "Familiarity with the lists",
        "Reconsider if the order",
        "decision-",
        "prepare-",
        lab.home.to_str().unwrap(),
    ] {
        assert!(!sent.contains(private), "{private}");
    }
}

#[test]
fn an_unsuccessful_attempt_says_what_is_missing_and_needs_fresh_consent() {
    let mut incomplete = draft();
    incomplete["coverage"].as_array_mut().unwrap().pop();

    for (answer, missing, next) in [
        (
            reply(&inability()),
            "How one reader's choice is written down.",
            "requires withdrawal and a revised plan",
        ),
        (
            reply(&incomplete),
            "nothing accounts for plan.stop",
            "a new preparation requires fresh consent",
        ),
        (
            failed(),
            "worker process failed",
            "a new preparation requires fresh consent",
        ),
    ] {
        let lab = approved();
        let job = granted(&lab);
        run(&lab, answer);
        let review = lab.read();
        assert!(!review.prepared());
        let view = review.evaluator(None, Part::Summary);
        assert!(
            view.contains("Preparation 1 · No evaluator draft"),
            "{view}"
        );
        assert!(view.contains(missing), "{view}");
        assert!(view.contains(next), "{view}");
        assert!(review.open_plan().contains("No evaluator has been created"));

        // The first preview cannot replace the failed call. A new one can.
        assert!(admit(&lab, &job).is_err());
        assert!(preview(&lab).unwrap().summary().contains("Earlier"));
        run(&lab, reply(&draft()));
        let review = lab.read();
        assert!(review.prepared());
        assert!(review.evaluator(None, Part::Summary).contains("Draft 2"));
        assert!(review.evaluator(Some(1), Part::Summary).contains(missing));
        assert!(preview(&lab).is_err());
    }
}

#[test]
fn a_grant_covers_exactly_the_previewed_call() {
    type Change = fn(&mut Value);
    let changes: [Change; 7] = [
        |job| job["basis"]["evaluator_review_required"] = json!(true),
        |job| job["basis"]["decision_sha256"] = json!("0".repeat(64)),
        |job| job["basis"]["revision"] = json!(2),
        |job| job["inputs"]["number"] = json!(2),
        |job| job["inputs"]["stdin_sha256"] = json!("0".repeat(64)),
        |job| job["inputs"]["settings"]["seconds"] = json!(300),
        |job| job["grant"]["name"] = json!("review-ask-v1"),
    ];
    let lab = approved();

    for change in changes {
        let mut job = json!(granted(&lab));
        change(&mut job);
        let job: Submission = serde_json::from_value(job).unwrap();
        assert!(admit(&lab, &job).is_err());
    }

    // The same alias with another model or ceiling needs a new preview.
    let path = lab.home.join("environment.toml");
    let operator = fs::read_to_string(&path).unwrap();

    for (old, new) in [
        ("model = \"offline\"", "model = \"other\""),
        ("max_elapsed_seconds = 12", "max_elapsed_seconds = 11"),
    ] {
        let job = granted(&lab);
        fs::write(&path, operator.replace(old, new)).unwrap();
        assert!(admit(&lab, &job).is_err(), "{new}");
        fs::write(&path, &operator).unwrap();
    }

    assert!(idle(&lab.db()).unwrap());
    assert!(!lab.read().has_preparations());
}
