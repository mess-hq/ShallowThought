//! One assigned phase can settle only with a consistent receipt.

use super::*;
use double::Fault;

#[test]
fn an_invalid_reply_cannot_settle_the_effect_or_release_the_slot() {
    for (at, fault) in [
        (0, Fault::MissingArtifact),
        (1, Fault::MissingArtifact),
        (1, Fault::WrongArtifact),
        (1, Fault::WrongInput),
        (1, Fault::WrongGrant),
    ] {
        reject(at, fault);
    }
}

#[test]
fn an_exit_above_the_cpu_limit_cannot_supply_a_result() {
    let pins = double::pins();

    for (at, limits) in [(0, pins.build), (1, pins.run)] {
        reject(
            at,
            Fault::Counters {
                cpu_ms: limits.cpu_ms.get() + 1,
                peak_bytes: limits.memory_bytes.get(),
            },
        );
    }
}

#[test]
fn an_exit_above_the_memory_limit_cannot_supply_a_result() {
    let pins = double::pins();

    for (at, limits) in [(0, pins.build), (1, pins.run)] {
        reject(
            at,
            Fault::Counters {
                cpu_ms: limits.cpu_ms.get(),
                peak_bytes: limits.memory_bytes.get() + 1,
            },
        );
    }
}

fn reject(at: usize, fault: Fault) {
    let home = Home::new(CORRECTED);
    let owner = home.owner();
    let consent = home.consent();
    let ticket = owner.admit(&consent).unwrap();
    let mut double = simulated_runner();
    double.fault = Some((at, fault));
    assert!(
        owner.drive(&ticket, &mut double, |_| Ok(())).is_err(),
        "{fault:?}"
    );
    assert_eq!(double.calls.len(), at + 1);
    drop(owner);

    for _ in 0..2 {
        let successor = home.owner();
        let read = reopen(&home.lab.home, &ticket.preparation, &ticket.id).unwrap();
        assert!(read.result.is_none() && read.state.pending());
        assert!(read.report().contains("Rejected reply retained"));
        assert_eq!(read.state.intents.len(), at + 1);
        assert!(matches!(&read.state.end, Some(End::Rejected { raw, .. })
            if Some(raw) == double.last.as_ref()));
        assert_eq!(home.counts(), (1, 6, 1));
        assert!(!idle(&home.lab.db()).unwrap());
        assert!(successor.admit(&consent).is_err());
        assert!(successor.drive(&ticket, &mut double, |_| Ok(())).is_err());
        assert_eq!(double.calls.len(), at + 1);
    }
}

#[test]
fn absent_counters_and_equality_at_each_phase_limit_are_consistent() {
    let pins = double::pins();

    for (at, limits) in [(0, pins.build), (1, pins.run)] {
        let home = Home::new(CORRECTED);
        let owner = home.owner();
        let ticket = owner.admit(&home.consent()).unwrap();
        let mut double = simulated_runner();
        double.fault = Some((
            at,
            Fault::Counters {
                cpu_ms: limits.cpu_ms.get(),
                peak_bytes: limits.memory_bytes.get(),
            },
        ));
        owner.drive(&ticket, &mut double, |_| Ok(())).unwrap();
        drop(owner);
        let cold = proof::copy(&home);

        for _ in 0..2 {
            let read = reopen(cold.path(), &ticket.preparation, &ticket.id).unwrap();
            assert!(read.current && read.report().contains("5/5"));
            let raw = &read.state.intents[at].receipt.as_ref().unwrap().raw;
            let observed = crate::experiment::execution::Record::decode(raw.as_bytes()).unwrap();
            assert_eq!(observed.cpu_ms, Some(limits.cpu_ms.get()));
            assert_eq!(observed.peak_bytes, Some(limits.memory_bytes.get()));
            assert_eq!(double.calls.len(), 6);
        }
    }
}

#[test]
fn a_timeout_with_excess_usage_remains_a_recorded_failure_to_finish() {
    let home = Home::new(CORRECTED);
    let owner = home.owner();
    let ticket = owner.admit(&home.consent()).unwrap();
    let mut double = simulated_runner();
    let limits = double::pins().run;
    double.timeout = Some(1);
    double.fault = Some((
        1,
        Fault::Counters {
            cpu_ms: limits.cpu_ms.get() + 1,
            peak_bytes: limits.memory_bytes.get() + 1,
        },
    ));
    owner.drive(&ticket, &mut double, |_| Ok(())).unwrap();
    drop(owner);
    let cold = proof::copy(&home);
    let read = reopen(cold.path(), &ticket.preparation, &ticket.id).unwrap();
    assert!(read.report().contains("timeout"));
    let finding = &read.result.as_ref().unwrap().findings[0];
    assert_eq!(finding.outcome(), controls::Outcome::Incomplete);
    assert_eq!(double.calls.len(), 6);
}

#[test]
fn the_right_attempt_id_cannot_send_another_input_artifact_or_program() {
    let home = Home::new(CORRECTED);
    let owner = home.owner();
    let consent = home.consent();
    let ticket = owner.admit(&consent).unwrap();
    let mut double = simulated_runner();
    let program = &consent.record.terms.assignment.programs[0];
    let trial = &program.runs[0];
    owner
        .drive(&ticket, &mut double, |point| {
            if point == Point::BeforeIntent(1) {
                let state = State::load(&home.lab.db(), &ticket.preparation, &ticket.id)?;
                let build = state.intents[0].receipt.as_ref().unwrap();
                let execution =
                    crate::experiment::execution::Record::decode(build.raw.as_bytes()).unwrap();
                let request = controls::Request {
                    attempt: &trial.attempt,
                    source_sha256: &program.source_sha256,
                    input_sha256: Some(&trial.input_sha256),
                    artifact: execution.artifact_sha256.as_deref(),
                };
                let before = home.lab.saved();

                for changed in [
                    controls::Request {
                        source_sha256: &trial.input_sha256,
                        ..request
                    },
                    controls::Request {
                        artifact: None,
                        ..request
                    },
                    controls::Request {
                        artifact: Some(&program.source_sha256),
                        ..request
                    },
                    controls::Request {
                        input_sha256: Some(&program.source_sha256),
                        ..request
                    },
                ] {
                    assert!(matches!(
                        owner.intent(&ticket, changed),
                        Err(Failure::Refused("wrong execution request"))
                    ));
                    assert_eq!(home.lab.saved(), before);
                }
            }

            Ok(())
        })
        .unwrap();
    assert_eq!(double.calls.len(), 6);
}
