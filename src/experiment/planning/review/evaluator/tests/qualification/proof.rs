//! Whole, timed out and tampered recordings. Replay starts from a cold
//! database copy with no other state, including no host association.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::time::Duration;

use super::*;
use controls::{Judgment, Outcome};

fn writable(lab: &Lab) {
    let db = lab.db();
    db.busy_timeout(Duration::ZERO).unwrap();
    db.execute_batch("BEGIN IMMEDIATE; ROLLBACK;").unwrap();
}

fn copy(home: &Home) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
    let name = "drafts.sqlite3";
    fs::copy(home.lab.home.join(name), dir.path().join(name)).unwrap();
    dir
}

#[test]
fn simulated_reversal_transcript() {
    for name in [CORRECTED, ENDPOINTS] {
        let home = Home::new(name);
        let lab = &home.lab;
        let before = lab.saved();
        let terms = home.preview().unwrap();
        let (consent, screen) = terms
            .clone()
            .confirm(&home, &["i", "4824822"], || writable(lab));
        let consent = consent.unwrap();
        assert_eq!(lab.saved(), before);
        assert_scope(&screen, &consent.record);
        println!(
            "{}4824822",
            screen.replace("› Exact simulation terms", "› i\nExact simulation terms")
        );

        let mut double = simulated_runner();
        let owner = home.owner();
        let ticket = owner.admit(&consent).unwrap();
        assert_eq!(home.counts(), (1, 6, 1));
        assert!(!idle(&lab.db()).unwrap());
        let assigned = terms.assignment.attempts().collect::<Vec<_>>();
        assert_eq!(assigned.len(), 6);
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
        assert_eq!(home.counts(), (1, 6, 0));
        assert!(idle(&lab.db()).unwrap());
        let original = reopen(&lab.home, &terms.preparation, &terms.id).unwrap();
        assert!(original.current);
        assert_result(&original, name);
        println!(
            "Before restart · {} dispatches · 1 build and 5 trials\n{}",
            double.calls.len(),
            original.report()
        );
        drop(owner);

        let cold = copy(&home);
        let file = cold.path().join("drafts.sqlite3");
        let bytes = fs::read(&file).unwrap();

        for n in 1..=2 {
            let read = reopen(cold.path(), &terms.preparation, &terms.id).unwrap();
            assert_eq!(read.report(), original.report());
            assert_eq!(read.state.consent, consent.record);
            assert_eq!(fs::read(&file).unwrap(), bytes);
            assert_eq!(double.calls, assigned);
            println!(
                "Cold replay {n} · {} dispatches total · 0 new\n{}",
                double.calls.len(),
                read.report()
            );
        }

        lab.decide(Choice::Withdraw);
        let historical = reopen(&lab.home, &terms.preparation, &terms.id).unwrap();
        assert!(!historical.current);
        assert!(historical.report().contains("Historical simulation"));
        assert_result(&historical, name);
        assert_eq!(double.calls, assigned);
    }
}

fn assert_scope(screen: &str, consent: &Consent) {
    let terms = &consent.terms;

    for marker in [
        "SIMULATION ONLY",
        "Author request v2 · independent fixture association",
        "Type 4824821",
        "Type 4824822",
        "single use",
        "1 build · up to 5 synthetic trials · 0 model calls · 0 project operations",
        "10000 ms on the simulation clock · 0 retries",
        "Build limits",
        "Trial limits",
        "evaluator review required = true",
        "Nonempty lists of integers.",
        "Ask before running.",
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
    assert!(!screen.contains("package main"));
}

fn assert_result(read: &replay::Reading, name: &str) {
    let text = read.report();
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
