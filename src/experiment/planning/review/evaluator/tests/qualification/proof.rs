//! Whole, timed out and tampered recordings. Replay starts from a cold
//! database copy with no other state, including no host association.

use std::collections::BTreeSet;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::time::Duration;

use super::*;
use crate::experiment::execution::{Mode, Phase, Record as ExecutionRecord};
use controls::{Judgment, Outcome};

fn writable(lab: &Lab) {
    let db = lab.db();
    db.busy_timeout(Duration::ZERO).unwrap();
    db.execute_batch("BEGIN IMMEDIATE; ROLLBACK;").unwrap();
}

pub(super) fn copy(home: &Home) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
    let name = "drafts.sqlite3";
    fs::copy(home.lab.home.join(name), dir.path().join(name)).unwrap();
    dir
}

#[test]
fn simulated_reversal_transcript() {
    both_orders(
        [CORRECTED, ENDPOINTS],
        Home::new,
        simulated_runner,
        5,
        assert_result,
    );
}

#[test]
fn simulated_sweep_transcript() {
    both_orders(
        [CORRECTED, LAST],
        sweep::home,
        sweep::runner,
        17,
        sweep::assert_result,
    );
}

fn both_orders(
    names: [&'static str; 2],
    prepare: fn(&'static str) -> Home,
    runner: fn() -> Double,
    cases: usize,
    verify: fn(&replay::Reading, &str),
) {
    let mut identities = BTreeSet::new();

    for reverse in [false, true] {
        for name in names {
            let mut home = prepare(name);
            home.trust.reverse = reverse;
            println!("SIMULATION ONLY · {name} · reversed order = {reverse}");
            let terms = transcript(home, runner(), cases, |read| verify(read, name));

            for id in [
                &terms.basis.decision,
                &terms.preparation,
                &terms.id,
                terms.assignment_id.as_ref().unwrap(),
            ] {
                assert!(identities.insert(id.to_owned()));
            }

            for attempt in terms.assignment.attempts() {
                assert!(identities.insert(attempt.to_owned()));
            }

            let ordered = terms.assignment.programs[0]
                .runs
                .windows(2)
                .all(|pair| (pair[0].case > pair[1].case) == reverse);
            assert!(ordered);
        }
    }
}

fn transcript(
    home: Home,
    mut double: Double,
    cases: usize,
    verify: impl Fn(&replay::Reading),
) -> Terms {
    let reservations = (1 + cases) as i64;
    let lab = &home.lab;
    let before = lab.saved();
    let terms = home.preview().unwrap();
    let (consent, screen) = terms
        .clone()
        .confirm(&home, &["i", "4824822"], || writable(lab));
    let consent = consent.unwrap();
    assert_eq!(lab.saved(), before);
    assert_scope(&screen, &consent.record, cases);
    println!(
        "{}4824822",
        screen.replace("› Exact simulation terms", "› i\nExact simulation terms")
    );

    let owner = home.owner();
    let ticket = owner.admit(&consent).unwrap();
    assert_eq!(home.counts(), (1, reservations, 1));
    assert!(!idle(&lab.db()).unwrap());
    let assigned = terms.assignment.attempts().collect::<Vec<_>>();
    assert_eq!(assigned.len(), cases + 1);
    println!("Confirmed once · {} · terminal detached", ticket.id);

    owner
        .drive(&ticket, &mut double, |point| {
            writable(lab);
            let prefix = reopen(&lab.home, &terms.preparation, &terms.id)?;
            assert!(prefix.result.is_none());
            assert!(!prefix.current);

            if let Point::Intent(n) = point {
                assert_eq!(prefix.state.intents.len(), n + 1);
                assert!(prefix.state.pending());
            }

            Ok(())
        })
        .unwrap();
    assert_eq!(double.calls, assigned);
    assert_eq!(home.counts(), (1, reservations, 0));
    assert!(idle(&lab.db()).unwrap());
    let original = reopen(&lab.home, &terms.preparation, &terms.id).unwrap();
    assert!(original.current);
    assert_receipts(&original.state);
    verify(&original);
    println!(
        "Before restart · 1 grant · {} dispatches · 1 build and {cases} trials\n{}",
        double.calls.len(),
        original.report()
    );
    drop(owner);

    let cold = copy(&home);
    let file = cold.path().join("drafts.sqlite3");
    let bytes = fs::read(&file).unwrap();

    for n in 1..=2 {
        let read = reopen(cold.path(), &terms.preparation, &terms.id).unwrap();
        verify(&read);
        assert_eq!(read.report(), original.report());
        assert_eq!(read.state.intents.len(), cases + 1);
        assert_eq!(read.state.consent, consent.record);
        assert_eq!(fs::read(&file).unwrap(), bytes);
        assert_eq!(double.calls, assigned);
        println!(
            "SIMULATION ONLY · Cold replay {n} · 1 grant · {} dispatches total · 0 new",
            double.calls.len()
        );
    }

    lab.decide(Choice::Withdraw);
    let historical = reopen(&lab.home, &terms.preparation, &terms.id).unwrap();
    assert!(!historical.current);
    assert!(historical.report().contains("Historical simulation"));
    verify(&historical);
    assert_eq!(double.calls, assigned);
    assert_eq!(home.counts(), (1, reservations, 0));
    terms
}

fn assert_receipts(state: &State) {
    let program = &state.consent.terms.assignment.programs[0];
    let mut receipts = state.intents.iter().map(|intent| {
        let receipt = intent.receipt.as_ref().unwrap();
        let record = ExecutionRecord::decode(receipt.raw.as_bytes()).unwrap();
        assert!(!receipt.late && record.clean());
        assert_eq!(record.attempt, intent.attempt);
        assert_eq!(record.mode, Mode::Simulated);
        assert_eq!(record.source_sha256, program.source_sha256);
        record
    });
    let build = receipts.next().unwrap();
    assert_eq!(build.phase, Phase::Build);
    assert_eq!(build.attempt, program.build);
    assert!(build.input_sha256.is_none() && build.artifact_sha256.is_some());
    assert_eq!(receipts.len(), program.runs.len());

    for (run, assigned) in receipts.zip(&program.runs) {
        assert_eq!(run.phase, Phase::Run);
        assert_eq!(run.attempt, assigned.attempt);
        assert_eq!(run.artifact_sha256, build.artifact_sha256);
        assert_eq!(run.input_sha256.as_ref(), Some(&assigned.input_sha256));
    }
}

fn assert_scope(screen: &str, consent: &Consent, cases: usize) {
    let terms = &consent.terms;

    for marker in [
        "SIMULATION ONLY",
        "Author request v2 · assignment-",
        "Type 4824821",
        "Type 4824822",
        "single use",
        &format!("1 build · up to {cases} synthetic trials · 0 model calls · 0 project operations"),
        "10000 ms on the simulation clock · 0 retries",
        "Build limits",
        "Trial limits",
        "evaluator review required = true",
        &terms.constraints,
        &terms.permissions,
        &terms.target,
        &terms.request_sha256,
        &terms.schema_sha256,
        &terms.author_grant.inputs_sha256,
        "quantities_v1",
        &terms.basis.decision,
        &terms.basis.decision_sha256,
        &terms.basis.plan_sha256,
        &terms.basis.assessment.review,
        &terms.basis.assessment.sha256,
        &terms.preparation,
        &terms.draft.source_sha256,
        &terms.draft.submission_sha256,
        &terms.plan_content_sha256,
        &terms.contract_sha256,
        &terms.guide_sha256,
        terms.assignment_id.as_ref().unwrap(),
        &terms.suite_sha256,
        &terms.manifest_sha256,
        &terms.rule,
        &consent.sha256,
    ]
    .into_iter()
    .chain(terms.assignment.attempts())
    {
        assert!(screen.contains(marker), "missing {marker}");
    }

    assert_ne!(terms.basis.plan_sha256, terms.plan_content_sha256);
    assert_eq!(terms.basis.revision, 2);
    assert!(terms.basis.evaluator_review_required);
    assert_eq!(terms.assignment.pins, double::pins());
    assert_eq!(terms.budget.trials, cases);
    assert_eq!(terms.author_grant.name, "evaluator-author-v2");
    assert_eq!(terms.rule, "evaluator-controls-v3");
    assert_eq!(terms.purpose, "simulated-qualification-v3");

    let expected = match cases {
        17 => "1,983 B required · 4,096 B effective cap per trial · 69,632 B maximum",
        5 => "293 B required · 4,096 B effective cap per trial · 20,480 B maximum",
        _ => panic!("unexpected suite"),
    };

    assert!(screen.contains(&format!(
        "compact-json-lf-v1 · {expected} across trials · no transfers"
    )));
    assert!(!screen.contains("package main"));
}

fn assert_result(read: &replay::Reading, name: &str) {
    let text = read.report();
    let terms = &read.state.consent.terms;
    assert_eq!(terms.constraints, "Nonempty lists of integers.");
    assert_eq!(terms.permissions, "Ask before running.");
    assert!(text.contains("No saved source ran"));
    assert!(text.contains("simulated · a test double"));
    let finding = &read.result.as_ref().unwrap().findings[0];
    assert_eq!(finding.program, name);

    if name == CORRECTED {
        assert_eq!(finding.outcome(), Outcome::Passed);
        assert!(text.contains("5/5 · PASSED THE LISTED CONTROLS"));
        return;
    }

    assert_eq!(finding.outcome(), Outcome::Failed);
    assert_eq!(finding.decisive.as_deref(), Some("swapped-ends"));

    for marker in [
        "4/5 · FAILED A CONTROL",
        "middle stayed put",
        r#""id": "o1", "list": "before", "items": [1, 2, 3, 4]"#,
        r#""id": "o2", "list": "after", "items": [4, 2, 3, 1]"#,
        "Required check  reversal_valid",
        "Expected        fails · cites o1 o2",
        "Observed        holds · cites o1 o2",
    ] {
        assert!(text.contains(marker), "missing {marker}\n{text}");
    }
}

#[test]
fn a_timeout_cannot_complete_a_pass_or_erase_an_earlier_mismatch() {
    for (name, expected) in [
        (CORRECTED, Outcome::Incomplete),
        (ENDPOINTS, Outcome::Failed),
    ] {
        let home = Home::new(name);
        let consent = home.consent();
        let owner = home.owner();
        let ticket = owner.admit(&consent).unwrap();
        let mut double = simulated_runner();
        double.timeout = Some(5);
        owner.drive(&ticket, &mut double, |_| Ok(())).unwrap();
        drop(owner);
        let cold = copy(&home);
        let read = reopen(cold.path(), &ticket.preparation, &ticket.id).unwrap();
        let finding = &read.result.as_ref().unwrap().findings[0];
        assert_eq!(finding.outcome(), expected);
        assert!(matches!(
            finding.judgments["absent-list"],
            Judgment::Incomplete(_)
        ));
        assert!(read.report().contains("timeout"));
        assert_eq!(double.calls.len(), 6);

        if name == ENDPOINTS {
            assert_eq!(finding.decisive.as_deref(), Some("swapped-ends"));
        }
    }
}

#[test]
fn simulated_sweep_incomplete_and_failed_evidence_stay_distinct() {
    for (name, timeout, expected) in [
        (CORRECTED, false, Outcome::Incomplete),
        (CORRECTED, true, Outcome::Incomplete),
        (LAST, true, Outcome::Failed),
    ] {
        let home = sweep::home(name);
        let owner = home.owner();
        let ticket = owner.admit(&home.consent()).unwrap();
        let mut double = sweep::runner();

        if timeout {
            double.timeout = Some(17);
        } else {
            double.fault = Some((17, double::Fault::Truncated));
        }

        owner.drive(&ticket, &mut double, |_| Ok(())).unwrap();
        drop(owner);
        let cold = copy(&home);
        let read = reopen(cold.path(), &ticket.preparation, &ticket.id).unwrap();
        let finding = &read.result.as_ref().unwrap().findings[0];
        assert_eq!(finding.outcome(), expected);
        assert!(matches!(
            finding.judgments["baseline"],
            Judgment::Incomplete(_)
        ));
        assert!(
            read.report()
                .contains(if timeout { "timeout" } else { "truncated" })
        );
        assert_eq!(double.calls.len(), 18);
        assert_eq!(home.counts(), (1, 18, 0));

        if name == LAST {
            assert_eq!(finding.decisive.as_deref(), Some("tree-failed-then-ok"));
            assert!(matches!(
                finding.judgments["tree-ok-then-failed"],
                Judgment::Mismatch(_)
            ));
        }
    }
}
