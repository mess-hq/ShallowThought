//! A preview must cover the entire assignment before the first prompt.
//! Limits apply to individual raw streams, even if other trials use less.

mod boundary;

use std::fs;
use std::num::NonZeroU64;

use super::*;
use crate::experiment::execution::STREAM_CAP;

fn cap(home: &mut Home, bytes: u64) {
    home.trust.policy.as_mut().unwrap().pins.run.stdout_bytes = NonZeroU64::new(bytes).unwrap();
}

#[test]
fn a_larger_pin_cannot_raise_the_stream_ceiling_or_replace_a_missing_size() {
    let mut pins = double::pins();
    pins.run.stdout_bytes = NonZeroU64::MAX;
    assert_eq!(Stdout::fit(None, &pins, 1), Err(Obstacle::Sizing));
    assert_eq!(
        Stdout::fit(Some(STREAM_CAP + 1), &pins, 1),
        Err(Obstacle::Output {
            required: STREAM_CAP + 1,
            effective: STREAM_CAP,
            shortfall: 1,
        })
    );
    assert_eq!(
        Stdout::fit(Some(STREAM_CAP), &pins, 1).unwrap().maximum,
        STREAM_CAP
    );

    if usize::BITS >= 64 {
        assert_eq!(
            Stdout::fit(Some(1), &pins, usize::MAX),
            Err(Obstacle::Sizing)
        );
    }
}

#[test]
fn simulated_sweep_stdout_refuses_the_fixture_cap_before_confirmation() {
    preflight(
        sweep::home(CORRECTED),
        sweep::runner(),
        1983,
        &[256, 433, 434, 1490, 1982],
    );
}

#[test]
fn simulated_reversal_stdout_requires_more_than_all_five_matching_examples() {
    preflight(Home::new(CORRECTED), simulated_runner(), 293, &[256, 292]);
}

fn preflight(mut home: Home, mut double: Double, required: u64, insufficient: &[u64]) {
    let mut confirmations = 0;
    let path = home.lab.home.join("drafts.sqlite3");
    let before = fs::read(&path).unwrap();
    let preview = home.preview().unwrap();
    assert_eq!(preview.assignment.pins.run.stdout_bytes.get(), 4096);

    for &effective in insufficient {
        cap(&mut home, effective);
        let attempt = home.preview().and_then(|terms| {
            confirmations += 1;
            let answer = terms.confirm();
            let owner = home.owner();
            let ticket = owner.admit(&answer)?;
            owner.drive(&ticket, &mut double, |_| Ok(()))
        });
        let error = attempt.unwrap_err();
        let shortfall = required - effective;
        assert!(matches!(&error, Failure::Blocked(obstacle)
            if *obstacle == Obstacle::Output { required, effective, shortfall }));
        let message = error.to_string();
        assert!(message.contains(&format!("requires {required} bytes of stdout per trial")));
        assert!(message.contains(&format!(
            "effective cap {effective} bytes · shortfall {shortfall} B"
        )));
        assert!(message.contains("Qualification remains on hold"));
        assert_eq!(confirmations, 0);
        assert!(double.calls.is_empty());
        assert_eq!(home.counts(), (0, 0, 0));
        assert!(idle(&home.lab.db()).unwrap());
        assert_eq!(fs::read(&path).unwrap(), before);
        println!(
            "SIMULATION ONLY · {error} · 0 confirmations, grants, reservations, intents or dispatches"
        );
    }

    // No build, scratch or stderr allowance can substitute for run stdout.
    let pins = &mut home.trust.policy.as_mut().unwrap().pins;
    pins.build.stdout_bytes = NonZeroU64::MIN;
    pins.run.stderr_bytes = NonZeroU64::MIN;
    pins.run.scratch_bytes = NonZeroU64::MIN;

    for limit in [required, 4096, STREAM_CAP + 1] {
        cap(&mut home, limit);
        let terms = home.preview().unwrap();
        let stdout = terms.budget.stdout.unwrap();
        assert_eq!(stdout.required, required);
        assert_eq!(stdout.effective, limit.min(STREAM_CAP));
        assert_eq!(
            stdout.maximum,
            stdout.effective * terms.budget.trials as u64
        );
        assert_eq!(terms.assignment.pins.run.stdout_bytes.get(), limit);
    }

    cap(&mut home, required - 1);
    home.trust.policy.as_ref().unwrap().revoke();
    assert!(matches!(
        home.preview(),
        Err(Failure::Blocked(Obstacle::Unavailable))
    ));
    home.trust.policy = None;
    assert!(matches!(
        home.preview(),
        Err(Failure::Blocked(Obstacle::Unavailable))
    ));
    assert_eq!(home.counts(), (0, 0, 0));
    assert_eq!(fs::read(&path).unwrap(), before);
}

#[test]
fn admission_rederives_the_exact_limits_even_when_effective_capacity_is_unchanged() {
    let mut home = Home::new(CORRECTED);
    let before = home.lab.saved();

    for (shown, changed) in [
        (293, 292),
        (293, 4096),
        (4096, 293),
        (STREAM_CAP, STREAM_CAP + 1),
    ] {
        cap(&mut home, shown);
        let consent = home.consent();
        cap(&mut home, changed);
        let error = home.owner().admit(&consent).unwrap_err();

        if changed < 293 {
            assert!(matches!(
                error,
                Failure::Blocked(Obstacle::Output { shortfall: 1, .. })
            ));
        } else {
            assert!(matches!(error, Failure::Refused("preview changed")));
        }

        assert_eq!(home.lab.saved(), before);
        assert_eq!(home.counts(), (0, 0, 0));
        assert!(idle(&home.lab.db()).unwrap());
    }
}
