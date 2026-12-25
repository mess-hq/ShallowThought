//! An account that contradicts its record. It can be wrong before the checker
//! pairs the two, and then every digest vouches for the mismatch. So each
//! change here is told twice, on arrival and in a saved copy, and leaves the
//! record alone both times.

use std::cell::Cell;
use std::fs::Permissions;
use std::os::unix::fs::PermissionsExt;
use std::time::Duration;

use super::super::super::super::backend::{PROGRAM, Usage};
use super::*;
use crate::experiment::execution::Cleanup;
use crate::experiment::execution::diagnostics::Diagnostics;

type Change = fn(&mut Diagnostics);

/// A finished exchange with what its host needs to hand it in once more.
struct Told {
    program: &'static str,
    source: String,
    prefix: &'static str,
    bytes: Vec<u8>,
}

impl Told {
    /// The one that was really observed, so its programs were measured.
    fn recorded() -> Self {
        Self {
            program: "trial.go",
            source: TRIAL.into(),
            prefix: "exchange",
            bytes: RECORDED.into(),
        }
    }

    fn simulated(source: &str, prepare: impl FnOnce(&mut Host<Double>)) -> Self {
        let (mut host, _root) = Host::simulated(source);
        prepare(&mut host);
        Self::by(&mut host)
    }

    fn by(host: &mut Host<Double>) -> Self {
        Self {
            program: "double",
            source: host.source.clone(),
            prefix: "x",
            bytes: host.submit(&CONTROLS, "x").unwrap().bytes,
        }
    }

    /// The same records arrive again and one account is changed on the way.
    fn arrives(&self, attempt: &str, change: Change) -> Result<(Vec<u8>, Replay), Failed> {
        let saved: Value = serde_json::from_slice(&self.bytes).unwrap();
        let pins = serde_json::from_value(saved["manifest"]["index"]["pins"].clone()).unwrap();
        let program = (self.program, self.source.as_str());
        let evidence = freeze(&CONTROLS, pins, program, self.prefix).unwrap();
        evidence.submit(&mut Ledger::default(), |request, _| {
            let entry = &saved["captures"][request.attempt]["recorded"];
            let mut account = entry["runner"]["diagnostics"].clone();

            if request.attempt == self.named(attempt) {
                rewritten(&mut account, change);
            }

            Ok::<_, Failed>(Delivery {
                bytes: entry["raw"].as_str().unwrap().into(),
                notes: Notes {
                    io: None,
                    runner: Some(serde_json::from_value(account).unwrap()),
                },
            })
        })
    }

    /// One account is changed in a copy, under a new outer digest.
    fn reopens(&self, attempt: &str, change: Change) -> Result<Replay, Failed> {
        let copy = retold(&self.bytes, &self.named(attempt), |account| {
            rewritten(account, change);
        });
        Ok(replay(&copy, &digest(&copy))?)
    }

    fn named(&self, attempt: &str) -> String {
        format!("{}-{attempt}", self.prefix)
    }

    /// Neither path may reach a decision. Name every contradiction that does.
    #[track_caller]
    fn refuses<const N: usize>(&self, attempt: &str, changes: [(&str, Change); N]) {
        let mut decided = vec![];

        for (what, change) in changes {
            let arrival = self.arrives(attempt, change).map(|(_, live)| live);

            for (path, result) in [
                ("arrival", arrival),
                ("replay", self.reopens(attempt, change)),
            ] {
                match result {
                    Ok(replay) => {
                        let outcome = finding(&replay).outcome();
                        decided.push(format!("{what} on {path}: {outcome}"));
                    }
                    Err(Failed::Controls(controls::Error::Inconsistent(why))) => {
                        assert_eq!(why, "runner diagnostics contradict execution", "{what}");
                    }
                    Err(other) => panic!("{what} on {path}: {other}"),
                }
            }
        }

        assert!(decided.is_empty(), "decided anyway: {decided:#?}");
    }

    /// Both paths reach this decision.
    #[track_caller]
    fn agrees(&self, attempt: &str, change: Change, outcome: Outcome) {
        let (_, live) = self.arrives(attempt, change).unwrap();
        let again = self.reopens(attempt, change).unwrap();

        for replay in [&live, &again] {
            assert_eq!(finding(replay).outcome(), outcome);
        }

        assert_eq!(screen(&live), screen(&again));
    }

    /// Handing in what the runner said reproduces the saved bytes.
    #[track_caller]
    fn stands(&self, outcome: Outcome) {
        self.agrees("build", |_| {}, outcome);
        let (bytes, _) = self.arrives("build", |_| {}).unwrap();
        assert!(bytes == self.bytes, "the same account was saved otherwise");
    }

    fn build(&self) -> Record {
        build(&replay(&self.bytes, &digest(&self.bytes)).unwrap()).clone()
    }
}

fn rewritten(account: &mut Value, change: Change) {
    let mut told = serde_json::from_value(account.take()).unwrap();
    change(&mut told);
    *account = serde_json::to_value(told).unwrap();
}

fn held(account: &mut Diagnostics) -> &mut Limits {
    account.effective.as_mut().unwrap()
}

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
            ("one byte of stdout", |d| {
                held(d).stdout_bytes = at_least_one(1);
            }),
            ("one byte of stderr", |d| {
                held(d).stderr_bytes = at_least_one(1);
            }),
            ("stdout one short", |d| {
                held(d).stdout_bytes = at_least_one(69);
            }),
            ("stderr one short", |d| {
                held(d).stderr_bytes = at_least_one(19);
            }),
        ],
    );

    let full: Change = |d| {
        held(d).stdout_bytes = at_least_one(70);
        held(d).stderr_bytes = at_least_one(20);
    };
    recorded.agrees("trial-1", full, Outcome::Passed);

    let cut = Told::simulated(&acting("printf '%05000d' 0"), |_| {});
    cut.refuses(
        "trial-1",
        [("a cut stream one short", |d| {
            held(d).stdout_bytes = at_least_one(4095);
        })],
    );
    cut.stands(Outcome::Incomplete);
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
    cancelled.refuses(
        "trial-1",
        [("an answer without a program", |d| {
            d.launches[0].reached = Some(false);
            d.boundary = None;
            d.effective = None;
        })],
    );
}

#[test]
fn a_record_ends_the_way_its_last_launch_did() {
    let recorded = Told::recorded();
    recorded.refuses(
        "trial-1",
        [
            ("another exit code", |d| d.launches[0].end = "exit 3".into()),
            ("a signal", |d| d.launches[0].end = "signal 9".into()),
            ("signal 0", |d| d.launches[0].end = "signal 0".into()),
            ("a limit", |d| {
                d.launches[0].end = "wall limit reached".into();
            }),
        ],
    );
    recorded.refuses(
        "build",
        [
            ("a failed linker", |d| d.launches[1].end = "exit 2".into()),
            ("a failed compiler", |d| d.launches[0].end = "exit 2".into()),
            ("a killed compiler", |d| {
                d.launches[0].end = "signal 9".into();
            }),
        ],
    );

    let failed = Told::simulated(&acting("answer; exit 3"), |_| {});
    failed.stands(Outcome::Incomplete);
    failed.refuses(
        "trial-1",
        [
            ("a clean exit", |d| d.launches[0].end = "exit 0".into()),
            ("signal 3", |d| d.launches[0].end = "signal 3".into()),
        ],
    );

    let killed = Told::simulated(&acting("answer; kill -TERM $$"), |_| {});
    killed.stands(Outcome::Incomplete);
    killed.refuses(
        "trial-1",
        [
            ("another signal", |d| d.launches[0].end = "signal 9".into()),
            ("exit 15", |d| d.launches[0].end = "exit 15".into()),
        ],
    );

    // Nothing links after a compiler that failed, however the linker ended.
    for told in [
        Told::simulated("#link exit 2", |_| {}),
        Told::simulated(&correct(), |host| {
            host.runner.backend().unlaunched.set(Some(2));
        }),
    ] {
        told.stands(Outcome::Incomplete);
        told.refuses(
            "build",
            [("a failed compiler", |d| {
                d.launches[0].end = "exit 1".into();
            })],
        );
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
    Told::recorded().stands(Outcome::Passed);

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

    let uncertain = Told::simulated(&correct(), |host| host.runner.backend().stuck.set(true));
    uncertain.stands(Outcome::Incomplete);
    assert_eq!(uncertain.build().status, Status::Uncertain);

    // An answer proves nothing after a failure, and a wrong one still counts.
    Told::simulated(&acting("answer; exit 3"), |_| {}).stands(Outcome::Incomplete);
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
    let copy = retold(RECORDED, "exchange-trial-1", |account| {
        account["launches"][0]["end"] = "exit 3".into();
    });
    let error = replay(&copy, &digest(RECORDED)).unwrap_err();
    assert!(matches!(error, controls::Error::Untrusted), "{error}");
}
