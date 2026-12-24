//! What the checker concludes from records this runner really wrote. A shell
//! double stands in for the program, so every record says `simulated`.

use std::cell::Cell;

use rustix::process::{WaitId, WaitIdOptions, waitid};

use super::super::super::backend::{Event, Missing};
use super::super::super::toolchain::Toolchain;
use super::super::at_least_one;
use super::super::pins::TRIAL;
use super::assignment::*;
use super::*;
use crate::experiment::controls::{Judgment, Kind, Outcome};
use crate::experiment::execution::{Cleanup, Mode, Phase, Status};

const FAILS: &[u8] = br#"{"checks":[{"name":"positive","status":"fails","observations":["n"]}]}"#;
const HOLDS: &[u8] = br#"{"checks":[{"name":"positive","status":"holds","observations":["n"]}]}"#;

fn decided(reopened: &Reopened, outcome: Outcome, decisive: Option<&str>) {
    for replay in &reopened.replays {
        assert_eq!(finding(replay).outcome(), outcome);
        assert_eq!(finding(replay).decisive.as_deref(), decisive);
        assert!(screen(replay).contains("simulated"));
    }
}

#[test]
fn a_correct_program_passes_both_controls_from_one_build() {
    let (mut host, _root) = Host::simulated(&correct());
    let exchange = host.submit(&CONTROLS, "x").unwrap();
    assert_eq!(host.dispatched(), ["x-build", "x-trial-1", "x-trial-2"]);
    // The compiler, the linker and one fresh instance for each input.
    assert_eq!(host.launches(), 4);
    let reopened = Reopened::from(host, exchange);
    decided(&reopened, Outcome::Passed, None);

    for replay in &reopened.replays {
        let build = build(replay);
        assert!(build.clean() && build.artifact_sha256.is_some());
        assert_eq!(build.source_sha256, digest(correct().as_bytes()));

        for (case, input, stdout) in [(ZERO, r#"{"n":0}"#, FAILS), (ONE, r#"{"n": 1}"#, HOLDS)] {
            let run = trial(replay, case);
            assert_eq!(finding(replay).judgments[case], Judgment::Matched);
            assert_eq!(run.input_sha256, Some(digest(input.as_bytes())));
            assert_eq!(run.artifact_sha256, build.artifact_sha256);
            assert_eq!(run.source_sha256, build.source_sha256);
            assert_eq!(run.stdout, stdout);
            assert_eq!(run.stderr, b"scratch held 0 bytes");
        }

        let screen = screen(replay);
        assert!(screen.contains("PASSED THE LISTED CONTROLS · 2/2"));
        assert!(screen.contains("Cases met       n-is-0, n-is-1"));
        assert!(screen.contains("a test double stood in and isolated nothing"));
    }
}

#[test]
fn treating_zero_as_positive_fails_on_the_zero_input() {
    let (mut host, _root) = Host::simulated(&zero_is_positive());
    let exchange = host.submit(&CONTROLS, "x").unwrap();
    let reopened = Reopened::from(host, exchange);
    decided(&reopened, Outcome::Failed, Some(ZERO));

    for replay in &reopened.replays {
        let Judgment::Mismatch(differences) = &finding(replay).judgments[ZERO] else {
            panic!("expected a readable wrong answer");
        };
        assert_eq!(differences.len(), 1);
        assert_eq!(differences[0].kind, Kind::State);
        assert_eq!(finding(replay).judgments[ONE], Judgment::Matched);
        assert_eq!(trial(replay, ZERO).stdout, HOLDS);
        let screen = screen(replay);

        for line in [
            "FAILED A CONTROL",
            "Decisive case   n-is-0 · 1 observation",
            r#"Record          {"n":0}"#,
            "Expected        fails · cites n",
            "Observed        holds · cites n",
        ] {
            assert!(screen.contains(line), "{line}\n{screen}");
        }
    }
}

#[test]
fn a_nonzero_exit_leaves_a_convincing_answer_unread() {
    let source = acting(r#"answer; [ "$number" -eq 0 ] || exit 3"#);
    let (mut host, _root) = Host::simulated(&source);
    let exchange = host.submit(&CONTROLS, "x").unwrap();
    let reopened = Reopened::from(host, exchange);
    decided(&reopened, Outcome::Incomplete, Some(ONE));

    for replay in &reopened.replays {
        let run = trial(replay, ONE);
        assert_eq!((run.status, run.code), (Status::Exit, Some(3)));
        assert_eq!(run.stdout, HOLDS);
        assert_eq!(finding(replay).judgments[ZERO], Judgment::Matched);
        assert!(!screen(replay).contains("holds · cites n"));
    }
}

#[test]
fn a_timeout_leaves_a_convincing_answer_unread() {
    let source = acting(r#"answer; [ "$number" -eq 0 ] || exec /bin/sleep 60"#);

    // A busy host may need longer until the program gets to its answer.
    for wall in [500, 5_000, 30_000] {
        let (mut host, _root) = Host::simulated(&source);
        host.run.wall_ms = at_least_one(wall);
        let exchange = host.submit(&CONTROLS, "x").unwrap();
        let live = &exchange.live;
        let matched = finding(live).judgments[ZERO] == Judgment::Matched;

        if !matched || trial(live, ONE).stdout.is_empty() {
            continue;
        }

        let reopened = Reopened::from(host, exchange);
        decided(&reopened, Outcome::Incomplete, Some(ONE));

        for replay in &reopened.replays {
            let run = trial(replay, ONE);
            assert_eq!((run.status, run.code), (Status::Timeout, None));
            assert_eq!(run.cleanup, Cleanup::Confirmed);
            assert_eq!(run.stdout, HOLDS);
        }

        return;
    }

    panic!("the program never answered");
}

#[test]
fn a_byte_that_is_no_answer_fails_its_control_and_is_kept() {
    let source = acting(r#"if [ "$number" -eq 0 ]; then answer; else printf '\377'; fi"#);
    let (mut host, _root) = Host::simulated(&source);
    let exchange = host.submit(&CONTROLS, "x").unwrap();
    let reopened = Reopened::from(host, exchange);
    decided(&reopened, Outcome::Failed, Some(ONE));

    for replay in &reopened.replays {
        assert!(trial(replay, ONE).clean());
        assert_eq!(trial(replay, ONE).stdout, [255]);
        assert!(matches!(
            finding(replay).judgments[ONE],
            Judgment::Rejected(_)
        ));
        assert_eq!(finding(replay).judgments[ZERO], Judgment::Matched);
        assert!(screen(replay).contains("Output refused"));
    }
}

/// The build is on record without a program, and no trial has a record.
fn built_nothing(reopened: &Reopened, status: Status, reason: &str) {
    for replay in &reopened.replays {
        assert_eq!(finding(replay).outcome(), Outcome::Incomplete);
        assert_eq!(build(replay).status, status);
        assert_eq!(build(replay).artifact_sha256, None);
        let mut judgments = finding(replay).judgments.values();
        assert!(judgments.all(|j| matches!(j, Judgment::Unstarted(_))));
        assert!(screen(replay).contains(reason), "{}", screen(replay));
    }
}

#[test]
fn a_failed_or_refused_build_launches_no_trial() {
    let broken = format!("#compile echo undefined; exit 2\n{}", correct());
    let (mut host, _root) = Host::simulated(&broken);
    let exchange = host.submit(&CONTROLS, "x").unwrap();
    assert_eq!((host.launches(), host.dispatched()), (1, vec!["x-build"]));
    let reopened = Reopened::from(host, exchange);
    built_nothing(&reopened, Status::Exit, "exit 2 · cleanup confirmed");
    assert_eq!(build(&reopened.replays[1]).stdout, b"undefined\n");

    let (mut host, _root) = Host::simulated(&correct());
    host.runner.backend().missing.set(Some(Phase::Build));
    let exchange = host.submit(&CONTROLS, "x").unwrap();
    assert_eq!((host.launches(), host.dispatched()), (0, vec!["x-build"]));
    let reopened = Reopened::from(host, exchange);
    built_nothing(
        &reopened,
        Status::Unavailable,
        "isolation is unavailable: no control for Build",
    );
}

/// What every Linux host does today with the reviewed program.
#[test]
fn a_host_without_isolation_refuses_the_reviewed_program() {
    let bench = Bench::new(&[]);
    let toolchain = Toolchain::open(&bench.root.path().join("toolchain")).unwrap();
    let reviewed = [digest(TRIAL.as_bytes())].into();
    let runner = Runner::new(Missing, toolchain, reviewed, bench.root.path()).unwrap();
    let mut host = Host::over(runner, TRIAL, [bench.limits; 2], bench.deadline);
    let exchange = host.submit(&CONTROLS, "x").unwrap();
    assert_eq!(host.sent.len(), 1);
    let reopened = Reopened::from(host, exchange);
    built_nothing(
        &reopened,
        Status::Unavailable,
        "isolation is unavailable: no backend on ",
    );
    assert_eq!(build(&reopened.replays[1]).mode, Mode::Isolated);
    let screen = screen(&reopened.replays[1]);
    assert!(screen.contains("Boundary        none, because no program was reached"));
}

#[test]
fn a_refused_trial_is_incomplete_whatever_the_build_did() {
    let (mut host, _root) = Host::simulated(&correct());
    host.runner.backend().missing.set(Some(Phase::Run));
    let exchange = host.submit(&CONTROLS, "x").unwrap();
    assert_eq!(host.launches(), 2);
    let reopened = Reopened::from(host, exchange);
    decided(&reopened, Outcome::Incomplete, Some(ZERO));

    for replay in &reopened.replays {
        assert!(build(replay).clean());
        assert_eq!(trial(replay, ZERO).status, Status::Unavailable);
        assert_eq!(trial(replay, ZERO).cleanup, Cleanup::NotStarted);
        assert!(
            screen(replay).contains(
                "No answer       unavailable · cleanup not_started · isolation is unavailable"
            ),
            "{}",
            screen(replay)
        );
    }
}

#[test]
fn a_lost_second_trial_stops_the_third_and_never_hides_the_first() {
    for (source, first, decisive) in [
        (zero_is_positive(), Outcome::Failed, ZERO),
        (correct(), Outcome::Incomplete, ONE),
    ] {
        let (mut host, _root) = Host::simulated(&source);
        let started = Cell::new(0);
        host.hook(move |event| {
            if let Event::Started(pid) = event {
                started.set(started.get() + 1);

                // Two launches built the program and the third ran it once.
                if started.get() == 4 {
                    // Somebody else takes the exit status.
                    waitid(WaitId::Pid(pid), WaitIdOptions::EXITED).unwrap();
                }
            }
        });
        let exchange = host.submit(&THREE, "x").unwrap();
        assert_eq!(host.dispatched(), ["x-build", "x-trial-1", "x-trial-2"]);
        assert_eq!(host.launches(), 4);
        assert_eq!(host.runner.blocked(), Some("x-trial-2"));
        let reopened = Reopened::from(host, exchange);
        decided(&reopened, first, Some(decisive));

        for replay in &reopened.replays {
            let lost = trial(replay, ONE);
            assert_eq!(lost.status, Status::Uncertain);
            assert_eq!(lost.cleanup, Cleanup::Unknown);
            assert_eq!(lost.stdout, HOLDS);
            let judgments = &finding(replay).judgments;
            assert!(matches!(judgments[ONE], Judgment::Incomplete(_)));
            let Judgment::Unstarted(why) = &judgments[TWO] else {
                panic!("the third trial has no record");
            };
            assert_eq!(why, "cleanup unknown after x-trial-2");
        }

        let third = &reopened.saved["captures"]["x-trial-3"];
        assert!(third.get("recorded").is_none() && third.get("unstarted").is_some());
    }
}

#[test]
fn an_uncertain_host_launches_nothing_for_a_later_assignment() {
    let (mut host, _root) = Host::simulated(&correct());
    host.runner.backend().stuck.set(true);
    let exchange = host.submit(&CONTROLS, "x").unwrap();
    assert_eq!(host.launches(), 1);
    assert_eq!(finding(&exchange.live).outcome(), Outcome::Incomplete);

    // Even a fresh ledger cannot talk the runner into another launch.
    host.runner.backend().stuck.set(false);
    let later = host.submit(&CONTROLS, "y").unwrap();
    assert_eq!(host.launches(), 1);
    assert_eq!(build(&later.live).status, Status::Unavailable);
}

#[test]
fn a_program_that_cannot_be_disposed_of_closes_the_host() {
    let (mut host, _root) = Host::simulated(&correct());
    let home = host.runner.home().to_owned();
    let answered = Cell::new(0);
    host.hook(move |event| {
        if let Event::Output(_) = event {
            answered.set(answered.get() + 1);
        }

        // Take the sealed program away while its last copy is running.
        if answered.get() == 2 {
            for entry in fs::read_dir(&home).unwrap() {
                let dir = entry.unwrap().path();

                if dir.join("artifact").exists() {
                    fs::remove_dir_all(dir).unwrap();
                }
            }
        }
    });
    let exchange = host.submit(&CONTROLS, "x").unwrap();
    assert!(exchange.disposed.is_err());
    // What was observed before remains true.
    assert_eq!(finding(&exchange.live).outcome(), Outcome::Passed);
    let launches = host.launches();
    assert!(matches!(host.submit(&CONTROLS, "y"), Err(Failed::Closed)));
    assert_eq!(host.launches(), launches);
}

#[test]
fn a_program_learns_its_own_input_and_nothing_about_the_controls() {
    let source = acting(r#"printf '%s|%s|' "$#" "$input"; echo *; export"#);
    let (mut host, _root) = Host::simulated(&source);
    let exchange = host.submit(&CONTROLS, "x").unwrap();
    let reopened = Reopened::from(host, exchange);

    for (case, input, _) in CONTROLS {
        let said = String::from_utf8(trial(&reopened.replays[1], case).stdout.clone()).unwrap();
        assert!(
            said.starts_with(&format!("0|{input}|program scratch\n")),
            "{said}"
        );

        for (name, other, _) in CONTROLS {
            assert!(!said.contains(name), "{said}");
            assert!(input == other || !said.contains(other), "{said}");
        }

        for secret in ["x-trial", "x-build", "fails", "holds", "positive"] {
            assert!(!said.contains(secret), "{said}");
        }
    }
}
