//! An account that contradicts its record. It can be wrong before the checker
//! pairs the two, and then every digest vouches for the mismatch. So each
//! change here is told twice, on arrival and in a saved copy, and leaves the
//! record alone both times.

mod told;

use std::cell::Cell;
use std::fs::Permissions;
use std::os::unix::fs::PermissionsExt;
use std::time::Duration;

use super::super::super::super::backend::{PROGRAM, Usage};
use super::*;
use crate::experiment::execution::Cleanup;
use told::{Told, caps, ends, held, unreached};

/// Every launch used this much CPU time and one byte of memory.
fn using(cpu: Duration) -> impl FnOnce(&mut Host<Double>) {
    move |host| {
        let usage = Usage { cpu, peak_bytes: 1 };
        host.runner.backend().usage.set(Some(usage));
    }
}

#[test]
fn a_capture_fits_the_limits_its_program_was_held_to() {
    // Its first trial kept 70 bytes of stdout and 20 of stderr.
    let recorded = Told::recorded();
    recorded.refuses(
        "trial-1",
        [
            ("one byte of stdout", |d| caps(d, 1, 256)),
            ("one byte of stderr", |d| caps(d, 256, 1)),
            ("stdout one short", |d| caps(d, 69, 256)),
            ("stderr one short", |d| caps(d, 256, 19)),
        ],
    );

    recorded.agrees("trial-1", |d| caps(d, 70, 20), Outcome::Passed);

    let cut = Told::simulated(&acting("printf '%05000d' 0"), |_| {});
    cut.refuses(
        "trial-1",
        [("a cut stream one short", |d| caps(d, 4095, 4096))],
    );
    cut.stands(Outcome::Incomplete);
}

/// A limit that did not hold supports no verdict, whoever got it wrong.
#[test]
fn a_program_that_ended_by_itself_stayed_within_its_limits() {
    // Its first trial took 188 ms, 11 ms of CPU time and 2,785,640 bytes of
    // memory. It wrote 7 bytes.
    let recorded = Told::recorded();
    recorded.refuses(
        "trial-1",
        [
            ("less time", |d| held(d).wall_ms = at_least_one(187)),
            ("less CPU time", |d| held(d).cpu_ms = at_least_one(10)),
            ("less memory", |d| {
                held(d).memory_bytes = at_least_one(2_785_639);
            }),
            ("less scratch", |d| held(d).scratch_bytes = at_least_one(6)),
            ("more written", |d| d.scratch_bytes = Some(4097)),
        ],
    );
    recorded.refuses(
        "build",
        [("less than both launches used", |d| {
            held(d).cpu_ms = at_least_one(107);
        })],
    );
    recorded.agrees(
        "trial-1",
        |d| {
            held(d).wall_ms = at_least_one(188);
            held(d).cpu_ms = at_least_one(11);
            held(d).memory_bytes = at_least_one(2_785_640);
            held(d).scratch_bytes = at_least_one(7);
        },
        Outcome::Passed,
    );

    // A signal of its own ends a program just as well.
    let killed = Told::simulated(
        &acting("answer; kill -TERM $$"),
        using(Duration::from_millis(2)),
    );
    killed.stands(Outcome::Incomplete);
    killed.refuses(
        "trial-1",
        [("less CPU time", |d| held(d).cpu_ms = at_least_one(1))],
    );
}

/// macOS lets a program append past this limit. The runner notices, so its
/// record can be saved, says why and supports no verdict.
#[test]
fn a_program_that_got_past_its_scratch_limit_reaches_no_verdict() {
    let append = "answer; for i in 1 2 3; do printf '%0600d' 0 >> scratch; done";

    let under = |limit| {
        Told::simulated(&acting(append), |host| {
            host.run.scratch_bytes = at_least_one(limit);
        })
    };

    under(2000).stands(Outcome::Passed);

    let past = under(1000);
    past.stands(Outcome::Incomplete);
    let replay = replay(&past.bytes, &digest(&past.bytes)).unwrap();
    let record = trial(&replay, ZERO);
    assert_eq!(record.status, Status::ResourceLimit);
    assert_eq!(record.stdout, FAILS);

    // It may have shortened the file after the check that stopped it.
    past.agrees(
        "trial-1",
        |d| d.scratch_bytes = Some(0),
        Outcome::Incomplete,
    );
}

/// What a launcher wrote is taken back, so a capture is a program's.
#[test]
fn nothing_is_captured_from_a_program_that_was_never_reached() {
    let cancelled = Told::simulated(&acting("answer; exec /bin/sleep 60"), |host| {
        let (cancel, answered) = (Arc::clone(&host.cancel), Cell::new(false));
        host.hook(move |event| {
            if matches!(event, Event::Output(_)) && !answered.replace(true) {
                cancel.store(true, Ordering::Relaxed);
            }
        });
    });
    cancelled.stands(Outcome::Incomplete);
    cancelled.refuses("trial-1", [("an answer without a program", unreached)]);
}

#[test]
fn a_record_ends_the_way_its_last_launch_did() {
    let recorded = Told::recorded();
    recorded.refuses(
        "trial-1",
        [
            ("another exit code", |d| ends(d, 0, "exit 3")),
            ("a signal", |d| ends(d, 0, "signal 9")),
            ("signal 0", |d| ends(d, 0, "signal 0")),
            ("a limit", |d| ends(d, 0, "wall limit reached")),
        ],
    );
    recorded.refuses(
        "build",
        [
            ("a failed linker", |d| ends(d, 1, "exit 2")),
            ("a failed compiler", |d| ends(d, 0, "exit 2")),
            ("a killed compiler", |d| ends(d, 0, "signal 9")),
        ],
    );

    let failed = Told::simulated(&acting("answer; exit 3"), |_| {});
    failed.stands(Outcome::Incomplete);
    failed.refuses(
        "trial-1",
        [
            ("a clean exit", |d| ends(d, 0, "exit 0")),
            ("signal 3", |d| ends(d, 0, "signal 3")),
        ],
    );

    let killed = Told::simulated(&acting("answer; kill -TERM $$"), |_| {});
    // Saved evidence keeps these words, so rewording them would disown it.
    killed.agrees(
        "trial-1",
        |d| assert_eq!(d.launches[0].end, "signal 15"),
        Outcome::Incomplete,
    );
    killed.refuses(
        "trial-1",
        [
            ("another signal", |d| ends(d, 0, "signal 9")),
            ("exit 15", |d| ends(d, 0, "exit 15")),
            ("an unknown program", |d| d.launches[0].reached = None),
            ("a reason of the host", |d| d.reason = Some("lost".into())),
        ],
    );

    // A launcher that never reached its program used up none of its limits.
    // This one says nothing, because output alone would already give it away.
    let limited = Told::simulated("kill -XFSZ $$", |_| {});
    limited.stands(Outcome::Incomplete);
    limited.refuses("trial-1", [("only a launcher", unreached)]);

    // Nothing links after a compiler that failed, however the linker ended.
    for told in [
        Told::simulated("#link exit 2", |_| {}),
        Told::simulated(&correct(), |host| {
            host.runner.backend().unlaunched.set(Some(2));
        }),
    ] {
        told.stands(Outcome::Incomplete);
        told.refuses("build", [("a failed compiler", |d| ends(d, 0, "exit 1"))]);
    }
}

#[test]
fn a_record_repeats_the_cpu_time_of_its_only_launch() {
    // Its first trial used 11 ms. Peak memory stays as it was.
    Told::recorded().refuses(
        "trial-1",
        [
            ("more CPU time", |d| d.launches[0].cpu_ms = Some(12)),
            ("less CPU time", |d| d.launches[0].cpu_ms = Some(10)),
            ("no CPU time", |d| d.launches[0].cpu_ms = Some(0)),
            ("unknown CPU time", |d| d.launches[0].cpu_ms = None),
        ],
    );

    let unmeasured = Told::simulated(&correct(), |_| {});
    unmeasured.stands(Outcome::Passed);
    unmeasured.refuses(
        "trial-1",
        [("zero for unknown", |d| d.launches[0].cpu_ms = Some(0))],
    );

    let idle = Told::simulated(&correct(), using(Duration::ZERO));
    idle.stands(Outcome::Passed);
    idle.refuses(
        "trial-1",
        [("unknown for zero", |d| d.launches[0].cpu_ms = None)],
    );
}

/// Every launch is rounded down on its own, and so is their total. The parts
/// may fall short of it by less than a millisecond each.
#[test]
fn the_cpu_time_of_a_build_can_come_from_its_two_launches() {
    let split = Told::simulated(&correct(), using(Duration::from_micros(1_600)));
    split.stands(Outcome::Passed);
    assert_eq!(split.build().cpu_ms, Some(3));
    split.agrees(
        "build",
        |d| assert_eq!([0, 1].map(|i| d.launches[i].cpu_ms), [Some(1); 2]),
        Outcome::Passed,
    );
    split.refuses(
        "build",
        [
            ("too little to add up", |d| d.launches[0].cpu_ms = Some(0)),
            ("more than the total", |d| d.launches[1].cpu_ms = Some(3)),
            ("more than any total", |d| {
                d.launches[1].cpu_ms = Some(u64::MAX);
            }),
            ("one unknown launch", |d| d.launches[0].cpu_ms = None),
        ],
    );

    // 46 ms and 62 ms add up to exactly what this build used.
    let recorded = Told::recorded();
    assert_eq!(recorded.build().cpu_ms, Some(108));
    recorded.agrees("build", |_| {}, Outcome::Passed);
}

#[test]
fn what_the_runner_really_says_is_accepted_both_ways() {
    let mut recorded = Told::recorded();
    recorded.stands(Outcome::Passed);
    recorded.bytes = RECORDED.into();
    recorded.stands(Outcome::Passed);

    // Full to the last byte, and a request that the contract's cap narrows.
    let full = Told::simulated(&correct(), |host| {
        host.run.stdout_bytes = at_least_one(70);
        host.run.stderr_bytes = at_least_one(20);
    });
    full.stands(Outcome::Passed);
    let narrowed = Told::simulated(&correct(), |host| {
        host.run.stdout_bytes = at_least_one(1 << 20);
    });
    narrowed.stands(Outcome::Passed);
    narrowed.agrees(
        "trial-1",
        |d| assert_eq!(held(d).stdout_bytes.get(), 65_536),
        Outcome::Passed,
    );

    // A linker that ended well and left no program to seal.
    let unsealed = Told::simulated("#link exit 0", |_| {});
    unsealed.stands(Outcome::Incomplete);
    assert_eq!(unsealed.build().status, Status::IoError);

    let unmeasured = Told::simulated(&acting("answer; /bin/rm scratch"), |_| {});
    unmeasured.stands(Outcome::Incomplete);

    let uncertain = Told::simulated(&correct(), |host| host.runner.backend().stuck.set(true));
    uncertain.stands(Outcome::Incomplete);
    assert_eq!(uncertain.build().status, Status::Uncertain);

    // A wrong answer after a clean exit still counts against its program.
    Told::simulated(&zero_is_positive(), |_| {}).stands(Outcome::Failed);
}

/// The program ended well before its directory turned out to be stuck.
#[test]
fn cleanup_may_become_uncertain_after_a_clean_exit() {
    let (mut host, _root) = Host::simulated(&correct());
    let home = host.runner.home().to_owned();

    let set_mode = move |mode| {
        for entry in fs::read_dir(&home).unwrap() {
            let dir = entry.unwrap().path();

            if dir.join(PROGRAM).exists() {
                fs::set_permissions(dir, Permissions::from_mode(mode)).unwrap();
            }
        }
    };

    let while_running = set_mode.clone();
    host.hook(move |event| {
        if matches!(event, Event::Output(_)) {
            while_running(0o500);
        }
    });
    let told = Told::by(&mut host);
    set_mode(0o700);
    drop(host);

    told.stands(Outcome::Incomplete);
    let replay = replay(&told.bytes, &digest(&told.bytes)).unwrap();
    let record = trial(&replay, ZERO);
    assert_eq!(record.status, Status::Uncertain);
    assert_eq!(record.cleanup, Cleanup::Unknown);
    let runs = &replay.observations[&finding(&replay).program].runs;
    let account = runs[ZERO].runner().unwrap();
    assert_eq!(account.launches[0].end, "exit 0");
}

/// A digest kept apart from the file notices any change by itself.
#[test]
fn a_retold_bundle_fails_its_original_digest() {
    let copy = retold(EARLIER, "exchange-trial-1", |account| {
        account["launches"][0]["end"] = "exit 3".into();
    });
    let error = replay(&copy, &digest(EARLIER)).unwrap_err();
    assert!(matches!(error, controls::Error::Untrusted), "{error}");
}
