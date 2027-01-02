//! Use the actual approved bytes and a synthetic owner. No compiler,
//! evaluator, project executable or real fixture is involved.
mod doubles;

use super::*;
use crate::experiment::planning::review::evaluator::qualification::experiment::poll::tests::setup;
use doubles::{Scenario, execute};

macro_rules! poll_file {
    ($name:literal) => {
        include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/examples/evaluator-controls/poll/",
            $name
        ))
    };
}

pub(in super::super) const SOURCE: &str =
    "a0690a0bbe808cec554e2ea77c215a31cf961a4edb900b8a7466e268fd356716";
pub(in super::super) const GO: &str = poll_file!("evaluator.go");

pub(in super::super) fn matching_case(payload: &str) -> Vec<u8> {
    let suite: Value = serde_json::from_str(poll_file!("withheld/cases.json")).unwrap();
    let input: Value = serde_json::from_str(payload).unwrap();
    let found = suite["cases"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["input"] == input)
        .unwrap();
    serde_json::to_vec(&json!({"version":1,"checks":found["expected"]})).unwrap()
}

fn prepare(earlier: Option<Lab>) -> Home {
    let plan = serde_json::from_str(poll_file!("plan.json")).unwrap();
    let mut answer: Value = serde_json::from_str(poll_file!("submission.json")).unwrap();
    answer["source"] = json!(GO);
    Home::author(
        sweep::approved_with_review(plan, false, earlier),
        &answer,
        |record| {
            assert_eq!(record.draft.as_ref().unwrap().source_sha256, SOURCE);
            Association {
                preparation: record.inputs.id.clone(),
                proposal: record.basis.source.proposal.clone(),
                program: None,
                reverse: false,
                policy: None,
            }
        },
    )
}

fn reviewed() -> (Home, Arc<HomeLock>) {
    let home = prepare(None);
    let lab = &home.lab;
    let lock = Arc::new(HomeLock::held(&lab.home));
    let screen = Preview::prepare(&lab.home, &lab.read(), policy(&home), &home.signals).unwrap();
    assert!(screen.summary.contains("19 workload starts"));
    assert!(screen.summary.contains("2,938 B spare"));
    assert!(screen.inspection.contains(SOURCE));
    assert!(!screen.inspection.contains("inclusive"));
    let consent = screen.confirm();
    let job = claim(&home, &lock, &consent).unwrap();
    let mut guard = Synthetic {
        poll: true,
        claim: consent.id().into(),
        clock: Some(job.clock()),
        ..Default::default()
    };
    job.execute(&mut guard).unwrap();
    assert!(guard.closed);
    assert_eq!(guard.inputs.len(), 17);
    assert!(experiment::Preview::freeze(&lab.home, &lab.read(), setup(), &home.signals).is_err());
    let review = Inspection::open(&lab.home, &lab.read()).unwrap();
    assert!(review.summary.contains("17/17") && review.summary.contains(SOURCE));
    review.accept(&lab.home).unwrap();
    assert_eq!(lab.version(), 11);
    assert!(
        experiment::Preview::freeze(&lab.home, &lab.read(), super::setup(), &home.signals).is_err()
    );
    (home, lock)
}

#[test]
fn qualification_is_separate_from_review_and_one_experiment() {
    let (home, _) = reviewed();
    let lab = &home.lab;
    let preview =
        experiment::Preview::freeze(&lab.home, &lab.read(), setup(), &home.signals).unwrap();
    assert!(preview.summary.contains("10 µs first"));
    assert!(preview.details.contains("sweep-poll-blocks-v1"));
    assert!(preview.summary.contains("52 sequential starts"));
    assert!(idle(&lab.db()).unwrap());
}

#[test]
fn the_paired_plan_requires_review_without_a_generic_preference() {
    let home = prepare(None);
    let lab = &home.lab;
    let review = lab.read();
    assert!(!review.handoff().unwrap().evaluator_review_required);
    let decision = review.history();
    assert!(decision.contains("This plan requires evaluator review"));
    assert!(!decision.contains("evaluator review required false"));
    assert!(
        review
            .open_plan()
            .contains("This plan requires evaluator review")
    );
    assert!(
        !review
            .evaluator(None, Part::Summary)
            .contains("review is optional")
    );
    let preview = Preview::prepare(&lab.home, &review, policy(&home), &home.signals).unwrap();
    assert!(
        preview
            .summary
            .contains("evaluator review required before use")
    );
    let (qualified, _) = reviewed();
    let result = qualified.lab.read().evaluator(None, Part::Checks);
    assert!(result.contains("plan requires evaluator review"));
    assert!(!result.contains("review optional"));
}

#[test]
fn history_uses_the_approved_revision_after_the_plan_changes() {
    let mut plan: Value = serde_json::from_str(poll_file!("plan.json")).unwrap();
    let lab = sweep::approved_with_review(plan.clone(), false, None);
    lab.decide(Choice::Withdraw);
    plan["decision"] = json!("Do the proposed measurements address the wider CPU gap?");
    let changed = lab.send(
        Role::Change,
        "Reconsider the scope of this question.",
        json!({"kind":"revision", "summary":"Narrow the question.", "plan":plan}),
    );
    assert_eq!(changed.number(), 3);
    let history = changed.history();
    assert!(history.contains("This plan requires evaluator review"));
    assert!(history.contains("withdrew"));
    assert!(!history.contains("evaluator review required false"));
}

#[test]
fn poll_catalog_coexists_with_the_retained_v1_assignment() {
    let old = walkthrough();
    let proposal = old.lab.proposal.clone();
    let old_checks = old.lab.read().evaluator(None, Part::Checks);
    let new = prepare(Some(old.lab));
    let lab = &new.lab;
    assert_eq!(
        lab.db()
            .query_row("SELECT count(*) FROM check_catalogs", [], |r| r
                .get::<_, i64>(0))
            .unwrap(),
        2
    );
    assert_eq!(
        Review::load(&lab.home, &proposal)
            .unwrap()
            .evaluator(None, Part::Checks),
        old_checks
    );
    assert!(lab.read().evaluator(None, Part::Checks).contains("17"));
}

#[test]
fn decisive_miss_releases_only_the_other_cap_and_replays_cold() {
    let (home, lock) = reviewed();
    execute(&home, &lock, Scenario::Second, 52, 3);
    let result = questions::verified(&home.lab);
    assert_eq!(result["candidate_poll_us"], 25);
    assert_eq!(result["outcome"], "confirmation_required");
    assert_eq!(result["recommendation"], "confirm_independently");
    assert_eq!(result["progress"]["confirmed_tool_starts"], 4);
    let block = &result["evidence"]["blocks"][1];
    assert_eq!(block["category"], "P");
    assert_eq!(block["medians"]["all"]["cpu_saved_us"], "20000");
    assert_eq!(block["medians"]["all"]["wall_ratio"], "21/20");
    let copy = proof::copy(&home);
    let db = copy.path().join("drafts.sqlite3");
    let original = std::fs::read(&db).unwrap();
    let review = Review::load(copy.path(), home.lab.read().id()).unwrap();
    let raw = review.experiment_evidence(copy.path(), true);
    let pin = raw
        .lines()
        .rev()
        .nth(1)
        .unwrap()
        .split_whitespace()
        .last()
        .unwrap();
    let verified = review.verify_experiment(copy.path(), pin);

    for expected in [
        "SYNTHETIC",
        "cap-10 · L",
        "cap-25 · P",
        "Decisive miss",
        "Survivors",
        "20000, 21/20",
        "independently confirm 25",
        "52/52",
        "fixture recheck matched",
        "4/4",
        "short",
        "no retry",
    ] {
        assert!(
            verified.contains(expected),
            "missing {expected} in {}",
            verified
                .chars()
                .rev()
                .take(720)
                .collect::<String>()
                .chars()
                .rev()
                .collect::<String>()
        );
    }

    assert!(
        review
            .verify_experiment(copy.path(), &"0".repeat(64))
            .contains("does not match")
    );
    assert_eq!(std::fs::read(&db).unwrap(), original);
    let refused = stops::replace_field(
        &db,
        copy.path(),
        review.id(),
        "\"user_us\":68000",
        "\"user_us\":68001",
    );
    assert!(!refused.contains("independently confirm 25"));
}

#[test]
fn a_verified_rejection_keeps_stock_after_two_decisive_misses() {
    let (home, lock) = reviewed();
    execute(&home, &lock, Scenario::Reject, 52, 3);
    let result = questions::verified(&home.lab);
    assert_eq!(result["verification"], "verified");
    assert_eq!(result["execution"], "completed");
    assert_eq!(result["outcome"], "rejected");
    assert_eq!(result["recommendation"], "keep_baseline");
    assert_eq!(result["stop_reason"], "two_misses");
    assert_eq!(result["progress"]["attempts"], 55);
    let facts = &result["evidence"];
    assert_eq!(facts["baseline"]["poll_us"], 50);
    assert_eq!(facts["thresholds"]["min_agreeing_pairs"], 10);
    assert_eq!(facts["thresholds"]["min_cpu_saved_us"], 20_000);
    assert_eq!(
        facts["thresholds"]["max_wall_ratio"],
        json!({"numerator":21,"denominator":20})
    );
    let blocks = facts["blocks"].as_array().unwrap();
    assert_eq!(blocks.len(), 2);
    for block in blocks {
        assert_eq!(block["pairs"], 12);
        assert_eq!(block["category"], "L");
        assert_eq!(block["observations"].as_array().unwrap().len(), 26);
        assert_eq!(
            block["evaluator_judgments"]["latency_miss"]["state"],
            "holds"
        );
        assert_eq!(block["medians"]["all"]["wall_ratio"], "105001/100000");
    }
}

#[test]
fn a_late_reply_cannot_eliminate_predictions_or_release_a_second_block() {
    let (home, lock) = reviewed();
    execute(&home, &lock, Scenario::Late, 26, 2);
    let result = questions::verified(&home.lab);
    assert_eq!(result["verification"], "verified");
    assert_eq!(result["outcome"], "unavailable");
    assert_eq!(result["late_receipt"], true);
    assert_eq!(result["recommendation"], Value::Null);
    assert_eq!(result["evidence"], Value::Null);
    let copy = proof::copy(&home);

    for path in [home.lab.home.as_path(), copy.path()] {
        let review = Review::load(path, home.lab.read().id()).unwrap();
        let screen = review.experiment_evidence(path, false);
        assert!(screen.contains("26/52 confirmed collector starts"));
        assert!(screen.contains("Stopped · late receipt"));
        assert!(screen.contains("No complete result"));

        for unsupported in [
            "Survivors",
            "first contradictions",
            "Decisive miss",
            "cap-10 · L",
        ] {
            assert!(!screen.contains(unsupported), "{unsupported}");
        }
    }
}

#[test]
fn a_pass_does_not_spend_another_block() {
    let (home, lock) = reviewed();
    execute(&home, &lock, Scenario::Pass, 26, 2);
    let result = home.lab.read().experiment_evidence(&home.lab.home, false);
    assert!(result.contains("independently confirm 10"));
    assert!(!result.contains("cap-25 ·"));
}

#[test]
fn invalid_warmup_disagreement_and_insufficient_time_never_continue() {
    let (home, lock) = reviewed();
    execute(&home, &lock, Scenario::Invalid, 2, 0);
    execute(&home, &lock, Scenario::Drift, 26, 0);
    execute(&home, &lock, Scenario::Disagree, 26, 2);
    execute(&home, &lock, Scenario::Short, 26, 2);
    let result = home.lab.read().experiment_evidence(&home.lab.home, false);

    for reason in [
        "incorrect, incomplete",
        "fixture drift after block",
        "evaluator disagrees",
        "InsufficientBudget",
    ] {
        assert!(result.contains(reason), "{reason}");
    }

    assert!(!result.contains("independently confirm"));
}

/// Exercise the independent reader on a genuine journal of synthetic
/// effects. Only the opt-in Python rehearsal asks for this private copy.
#[test]
#[ignore = "use examples/planning/test_poll.py"]
fn export_simulated_pair_journal() {
    use std::{io::Write, os::unix::fs::OpenOptionsExt};

    let (home, lock) = reviewed();
    execute(&home, &lock, Scenario::Second, 52, 3);
    let pin: String = home
        .lab
        .db()
        .query_row(
            "SELECT sha256 FROM experiment_head WHERE singleton=1 AND active IS NULL",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let copy = proof::copy(&home);
    let bytes = std::fs::read(copy.path().join("drafts.sqlite3")).unwrap();
    let output = std::env::var_os("ST_POLL_COLD_COPY").unwrap();
    let mut file = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o400)
        .open(output)
        .unwrap();
    file.write_all(&bytes).unwrap();
    file.sync_all().unwrap();
    println!("Synthetic paired evidence {pin}");
}
