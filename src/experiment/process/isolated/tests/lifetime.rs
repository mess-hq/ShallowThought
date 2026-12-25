//! Cancellation, lost ownership and unknown cleanup. Hooks inside the
//! supervising loop hold each case at the same point every time.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::thread;
use std::time::{Duration, Instant};

use rustix::io::Errno;
use rustix::process::{Pid, WaitId, WaitIdOptions, test_kill_process, waitid};

use super::super::backend::{Event, Usage};
use super::double::Bench;
use super::{CLEAN, ending};
use crate::experiment::execution::{Cleanup, Status};

const CANCELLED: (Status, Option<u32>, Cleanup) = (Status::Cancelled, None, Cleanup::Confirmed);
const UNCERTAIN: (Status, Option<u32>, Cleanup) = (Status::Uncertain, None, Cleanup::Unknown);

/// The owned child whose ID the script printed is gone too.
fn child_is_gone(stdout: &[u8]) {
    let id = std::str::from_utf8(stdout).unwrap().trim().parse().unwrap();
    let child = Pid::from_raw(id).unwrap();
    let until = Instant::now() + Duration::from_secs(10);

    // Whoever adopted the orphan may take a moment to reap it.
    while test_kill_process(child) != Err(Errno::SRCH) {
        assert!(Instant::now() < until, "an owned child survived");
        thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn each_launch_is_owned_before_its_program_is_seen_running() {
    let source = "exit 0";
    let mut bench = Bench::new(&[source]);
    let events = Rc::new(RefCell::new(Vec::new()));
    let seen = Rc::clone(&events);
    bench.hook(move |event| match event {
        Event::Started(pid) => seen.borrow_mut().push(("started", pid)),
        Event::Running(pid) => seen.borrow_mut().push(("running", pid)),
        Event::Output(_) => {}
    });
    bench.artifact("b1", source);
    let events = events.borrow();
    let (names, pids): (Vec<_>, Vec<_>) = events.iter().copied().unzip();
    assert_eq!(names, ["started", "running", "started", "running"]);
    assert!(pids[0] == pids[1] && pids[2] == pids[3] && pids[0] != pids[2]);
}

#[test]
fn cancelling_a_build_stops_its_child_and_permits_the_next_build() {
    let hang = "#compile /bin/sleep 60 & echo $!; wait";
    let mut bench = Bench::new(&[hang, "exit 0"]);
    bench.cancel_on_output();
    let built = bench.build("b1", hang);
    assert_eq!(ending(&built.record), CANCELLED);
    assert!(built.artifact.is_none());
    assert_eq!((bench.launches(), bench.leftovers()), (1, 0));
    child_is_gone(&built.record.stdout);

    // The request still stands, so the next build does not start either.
    let next = bench.build("b2", "exit 0");
    assert_eq!(next.record.cleanup, Cleanup::NotStarted);
    bench.cancel.store(false, Ordering::Relaxed);
    assert_eq!(ending(&bench.build("b3", "exit 0").record), CLEAN);
}

#[test]
fn cancelling_a_run_keeps_the_cases_before_it() {
    let source = r#"/bin/cat; read -r _; /bin/sleep 60 & echo "$!"; wait"#;
    let quick = "/bin/cat";
    let mut bench = Bench::new(&[source, quick]);
    let first = bench.artifact("b1", quick);
    let hang = bench.artifact("b2", source);
    let earlier = bench.run("r1", &first, r#"{"n":0}"#);

    bench.cancel_on_output();
    let ran = bench.run("r2", &hang, "");
    assert_eq!(ending(&ran.record), CANCELLED);
    child_is_gone(&ran.record.stdout);
    assert_eq!(bench.leftovers(), 0);

    let launches = bench.launches();
    let refused = bench.run("r3", &first, "{}");
    assert_eq!(refused.record.status, Status::Cancelled);
    assert_eq!(bench.launches(), launches);
    assert_eq!(ending(&earlier.record), CLEAN);
    assert_eq!(earlier.record.stdout, br#"{"n":0}"#);
}

#[test]
fn cancelling_a_launcher_leaves_none_of_its_output() {
    let source = "echo launcher; exec /bin/sleep 60";
    let mut bench = Bench::new(&[source]);
    let artifact = bench.artifact("b1", source);
    bench.runner.backend().unlaunched.set(Some(0));
    bench.runner.backend().usage.set(Some(Usage {
        cpu: Duration::from_millis(1),
        peak_bytes: 1,
    }));
    bench.cancel_on_output();
    let ran = bench.run("r1", &artifact, "{}");
    assert_eq!(ending(&ran.record), CANCELLED);
    assert_eq!(ran.record.stdout, b"");
    assert_eq!((ran.record.cpu_ms, ran.record.peak_bytes), (None, None));
    // The program was never there to be held to anything.
    assert_eq!(
        (ran.evidence.boundary, ran.evidence.effective),
        (None, None)
    );
}

/// Request cancellation once a program has finished and is not yet reaped.
fn cancel_after_exit(bench: &Bench) {
    let cancel = Arc::clone(&bench.cancel);
    bench.hook(move |event| {
        if let Event::Started(pid) = event {
            let options = WaitIdOptions::EXITED | WaitIdOptions::NOWAIT;
            waitid(WaitId::Pid(pid), options).unwrap();
            cancel.store(true, Ordering::Relaxed);
        }
    });
}

#[test]
fn a_cancellation_between_the_steps_of_a_build_keeps_the_linker_from_starting() {
    let source = "exit 0";
    let mut bench = Bench::new(&[source]);
    cancel_after_exit(&bench);
    let built = bench.build("b1", source);
    assert_eq!(ending(&built.record), CANCELLED);
    assert!(built.artifact.is_none());
    assert_eq!(built.evidence.launches.len(), 1);
    // What the compiler left still counts, although the next step was refused.
    assert_eq!(built.evidence.scratch_bytes, Some(source.len() as u64));
}

#[test]
fn a_cancellation_that_arrives_after_the_exit_changes_nothing() {
    let source = "echo done";
    let mut bench = Bench::new(&[source]);
    let artifact = bench.artifact("b1", source);
    cancel_after_exit(&bench);
    let ran = bench.run("r1", &artifact, "{}");
    assert_eq!(ending(&ran.record), CLEAN);
    assert_eq!(ran.record.stdout, b"done\n");
}

#[test]
fn a_program_that_stops_itself_is_not_taken_for_finished() {
    let source = "echo ready; kill -STOP $$; echo resumed";
    let mut bench = Bench::new(&[source]);
    let artifact = bench.artifact("b1", source);
    let (cancel, owned) = (Arc::clone(&bench.cancel), Cell::new(None));
    bench.hook(move |event| match event {
        Event::Started(pid) => owned.set(Some(pid)),
        Event::Running(_) => {}
        Event::Output(_) => {
            let options = WaitIdOptions::STOPPED | WaitIdOptions::NOWAIT;
            waitid(WaitId::Pid(owned.get().unwrap()), options).unwrap();
            let cancel = Arc::clone(&cancel);
            // Let the runner look at the stopped program many times first.
            thread::spawn(move || {
                thread::sleep(Duration::from_millis(200));
                cancel.store(true, Ordering::Relaxed);
            });
        }
    });
    let ran = bench.run("r1", &artifact, "{}").record;
    assert_eq!(ending(&ran), CANCELLED);
    assert_eq!(ran.stdout, b"ready\n");
}

#[test]
fn a_lost_completion_stays_uncertain_and_blocks_the_runner() {
    let source = "/bin/cat";
    let mut bench = Bench::new(&[source]);
    let artifact = bench.artifact("b1", source);
    let earlier = bench.run("r1", &artifact, r#"{"n":0}"#);
    bench.hook(|event| {
        if let Event::Started(pid) = event {
            // Somebody else takes the exit status.
            waitid(WaitId::Pid(pid), WaitIdOptions::EXITED).unwrap();
        }
    });
    let lost = bench.run("r2", &artifact, r#"{"n":1}"#);
    assert_eq!(ending(&lost.record), UNCERTAIN);
    // What arrived is kept, and no exit status is made up for it.
    assert_eq!(lost.record.stdout, br#"{"n":1}"#);
    // Enough to look for survivors and to find what was left behind.
    let kept = lost.evidence.retained.unwrap();
    let kept = bench.root.path().join(kept);
    assert!(kept.is_dir() && kept.starts_with(bench.root.path()) && bench.leftovers() == 1);
    assert_eq!(
        kept.parent().unwrap().file_name(),
        bench.runner.home().file_name()
    );
    assert_eq!(bench.runner.blocked(), Some("r2"));
    let reason = lost.evidence.reason.unwrap();
    assert!(reason.contains("lost the child"), "{reason}");
    let launch = &lost.evidence.launches[0];
    assert!(launch.group > 1 && launch.end.contains("lost the child"));

    let launches = bench.launches();

    let next = bench.run("r3", &artifact, "{}");
    assert_eq!(next.record.status, Status::Unavailable);
    let reason = next.evidence.reason.unwrap();
    assert!(reason.contains("attempt r2 is unknown"), "{reason}");
    let next = bench.build("b2", source);
    assert_eq!(next.record.cleanup, Cleanup::NotStarted);
    assert_eq!(bench.launches(), launches, "nothing is retried");
    assert_eq!(ending(&earlier.record), CLEAN);
    assert_eq!(earlier.record.stdout, br#"{"n":0}"#);

    // The files outlive their runner.
    drop(bench.runner);
    assert!(kept.is_dir());
}

#[test]
fn an_exit_nobody_can_attribute_to_the_program_is_uncertain() {
    let source = "exit 0";
    let mut bench = Bench::new(&[source]);
    bench.runner.backend().unidentified.set(true);
    let built = bench.build("b1", source);
    assert_eq!(ending(&built.record), UNCERTAIN);
    assert!(built.artifact.is_none());
    assert_eq!(bench.launches(), 1, "the linker never follows");
}

#[test]
fn a_build_with_unknown_cleanup_yields_no_handle() {
    let source = "exit 0";
    let mut bench = Bench::new(&[source]);
    bench.runner.backend().stuck.set(true);
    let built = bench.build("b1", source);
    assert_eq!(ending(&built.record), UNCERTAIN);
    assert!(built.artifact.is_none() && built.record.artifact_sha256.is_none());
    assert_eq!(bench.launches(), 1, "the linker never follows");

    // The obstacle is gone, but nobody has accounted for the first attempt.
    bench.runner.backend().stuck.set(false);
    let next = bench.build("b2", source);
    assert_eq!(next.record.status, Status::Unavailable);
    assert_eq!(bench.launches(), 1);
}
