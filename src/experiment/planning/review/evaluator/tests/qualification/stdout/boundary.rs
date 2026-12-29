//! Count raw stdout before asking what a complete response says. In each
//! exercise keep the grant, charges and recovery independent of the verdict.

use super::*;
use crate::experiment::{
    execution::{Invalid, Record as Capture, Status},
    reviewed_controls::{REVERSAL, SWEEP},
};
use controls::{Judgment, Outcome};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tail {
    Exact,
    RetainedOverrun,
    OutputLimit,
}

#[test]
fn the_largest_legal_replies_fit_the_admitted_limit_and_can_be_wrong() {
    maximum(
        sweep::home(CORRECTED),
        sweep::runner(),
        SWEEP.public.declaration,
        1983,
        (2, 2),
    );
    maximum(
        Home::new(CORRECTED),
        simulated_runner(),
        REVERSAL.public.declaration,
        293,
        (4, 3),
    );
}

fn maximum(
    mut home: Home,
    mut double: Double,
    declaration: &'static str,
    limit: u64,
    expected: (usize, usize),
) {
    cap(&mut home, limit);
    double.on_run = Box::new(move |_, input, record| {
        record.stdout = controls::widest_reply(declaration, input);
    });
    let read = exercise(home, double, false);
    let finding = &read.result.as_ref().unwrap().findings[0];
    assert_eq!(finding.outcome(), Outcome::Failed);
    let terms = &read.state.consent.terms;
    let stdout = terms.budget.stdout.as_ref().unwrap();
    assert_eq!((stdout.required, stdout.effective), (limit, limit));
    let mut full = 0;
    let mut wrong = 0;

    for (trial, intent) in terms.assignment.programs[0]
        .runs
        .iter()
        .zip(&read.state.intents[1..])
    {
        let capture = Capture::decode(intent.receipt.as_ref().unwrap().raw.as_bytes()).unwrap();
        assert_eq!(capture.limits.stdout_bytes.get(), limit);
        assert!(capture.clean() && capture.stdout.ends_with(b"\n"));
        let judgment = &finding.judgments[&trial.case];
        assert!(matches!(
            judgment,
            Judgment::Matched | Judgment::Mismatch(_)
        ));

        if capture.stdout.len() as u64 == limit {
            full += 1;
            wrong += usize::from(matches!(judgment, Judgment::Mismatch(_)));
        }
    }

    assert_eq!((full, wrong), expected);
    println!("SIMULATION ONLY · {full} complete replies at {limit} B · {wrong} wrong at exact fit");
}

#[test]
fn one_more_whitespace_byte_cannot_turn_a_truncated_prefix_into_a_match() {
    whitespace(sweep::home, sweep::runner, LAST, "tree-failed-then-ok", 17);
    whitespace(Home::new, simulated_runner, ENDPOINTS, "swapped-ends", 5);
}

fn whitespace(
    prepare: fn(&'static str) -> Home,
    runner: fn() -> Double,
    other: &'static str,
    decisive: &str,
    trials: usize,
) {
    let padded = |name, tail| {
        let mut double = runner();
        double.on_run = Box::new(move |position, _, record| {
            pad_last(record, position, trials, tail);
        });
        exercise(prepare(name), double, tail == Tail::RetainedOverrun)
    };

    let exact = padded(CORRECTED, Tail::Exact);
    let (capture, judgment) = last(&exact, Outcome::Passed);
    assert!(capture.clean());
    assert_eq!(capture.stdout.len(), 4096);
    assert_eq!(judgment, &Judgment::Matched);

    let rejected = padded(CORRECTED, Tail::RetainedOverrun);
    let Some(End::Rejected { raw, .. }) = &rejected.state.end else {
        panic!("missing rejected receipt");
    };
    assert!(matches!(Capture::decode(raw), Err(Invalid::Oversized)));
    let oversized: Capture = serde_json::from_slice(raw).unwrap();
    assert_eq!(oversized.stdout, [capture.stdout.as_slice(), b" "].concat());
    assert!(rejected.report().contains("Rejected reply retained"));

    for (name, result) in [(CORRECTED, Outcome::Incomplete), (other, Outcome::Failed)] {
        let limited = padded(name, Tail::OutputLimit);
        let (cut, judgment) = last(&limited, result);
        assert_eq!(cut.stdout, capture.stdout);
        assert!(cut.truncated && cut.status == Status::OutputLimit);
        assert!(matches!(judgment, Judgment::Incomplete(reason)
            if reason.contains("output_limit") && reason.contains("truncated")));
        assert!(limited.report().contains("output_limit"));

        if name == other {
            let finding = &limited.result.as_ref().unwrap().findings[0];
            assert_eq!(finding.decisive.as_deref(), Some(decisive));
            assert!(matches!(finding.judgments[decisive], Judgment::Mismatch(_)));
        }
    }

    println!(
        "SIMULATION ONLY · {trials} trials · 4096 B matched · 4097 B retained rejected · identical truncated prefix incomplete · earlier failure preserved"
    );
}

fn pad_last(record: &mut Capture, position: usize, trials: usize, tail: Tail) {
    if position != trials {
        return;
    }

    let limit = record.limits.stdout_bytes.get() as usize;
    assert_eq!(limit, 4096);
    assert!(record.stdout.len() < limit);
    record.stdout.resize(limit, b' ');

    if tail != Tail::Exact {
        record.stdout.push(b' ');
    }

    if tail == Tail::OutputLimit {
        assert_eq!(record.stdout.len(), limit + 1);
        record.stdout.truncate(limit);
        record.truncated = true;
        record.status = Status::OutputLimit;
        record.code = None;
    }
}

fn last(read: &replay::Reading, expected: Outcome) -> (Capture, &Judgment) {
    let finding = &read.result.as_ref().unwrap().findings[0];
    assert_eq!(finding.outcome(), expected);
    let program = &read.state.consent.terms.assignment.programs[0];
    let trial = program.runs.last().unwrap();
    let receipt = read.state.intents.last().unwrap().receipt.as_ref().unwrap();
    let capture = Capture::decode(receipt.raw.as_bytes()).unwrap();
    assert_eq!(trial.attempt, capture.attempt);
    (capture, &finding.judgments[&trial.case])
}

fn exercise(home: Home, mut double: Double, held: bool) -> replay::Reading {
    let before = home.lab.saved();
    let consent = home.consent();
    assert_eq!(home.lab.saved(), before);
    let terms = &consent.record.terms;
    let owner = home.owner();
    let ticket = owner.admit(&consent).unwrap();
    let calls = terms.assignment.attempts().collect::<Vec<_>>();
    let count = calls.len() as i64;
    assert_eq!(home.counts(), (1, count, 1));
    let result = owner.drive(&ticket, &mut double, |_| Ok(()));

    if held {
        assert!(
            matches!(result, Err(Failure::Controls(controls::Error::Inconsistent(ref reason)))
            if reason == "oversized capture")
        );
    } else {
        result.unwrap();
    }

    drop(owner);
    assert_eq!(double.calls, calls);
    let charges = home.signals.ms.load(Ordering::SeqCst);
    assert_eq!(charges, count as u64 * 5);
    let cold = proof::copy(&home);
    let file = cold.path().join("drafts.sqlite3");
    let bytes = fs::read(&file).unwrap();
    let original = reopen(&home.lab.home, &ticket.preparation, &ticket.id).unwrap();

    let verify = || {
        let read = reopen(cold.path(), &ticket.preparation, &ticket.id).unwrap();
        assert_eq!(read.report(), original.report());
        assert_eq!(read.state.consent, consent.record);
        assert_eq!(read.state.held(), held);
        assert_eq!(read.state.pending(), held);
        assert_eq!(read.result.is_none(), held);
        assert_eq!(read.state.intents.len(), calls.len());
        assert_eq!(charged_until(&read.state), charges);
        assert_eq!(
            read.state
                .intents
                .iter()
                .filter(|i| i.receipt.is_some())
                .count(),
            calls.len() - usize::from(held)
        );
        assert_eq!(home.counts(), (1, count, i64::from(held)));
        assert_eq!(idle(&home.lab.db()).unwrap(), !held);
        assert_eq!(double.calls, calls);
        assert_eq!(home.signals.ms.load(Ordering::SeqCst), charges);
        assert_eq!(fs::read(&file).unwrap(), bytes);
        read
    };

    verify();
    assert!(home.owner().admit(&consent).is_err());
    let read = verify();
    println!(
        "SIMULATION ONLY · 1 grant · {count} dispatches · held = {held} · 2 cold reopens · 0 added"
    );
    read
}

fn charged_until(state: &State) -> u64 {
    match state.end {
        Some(End::Rejected { at_ms, .. }) => at_ms,
        Some(End::Published { .. }) => {
            state
                .intents
                .last()
                .unwrap()
                .receipt
                .as_ref()
                .unwrap()
                .at_ms
        }
        _ => panic!("missing settlement"),
    }
}
