//! An execution receipt may never arrive. Only launches witnessed on
//! already verified checkpoints count, including the exec trap before Started.

use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fault {
    Image,
    Attempt,
    Tool,
    NoSpawn,
    NoRelease,
    Wall,
    None,
}

struct Interrupted<'a> {
    clock: &'a AtomicU64,
    claim: &'a str,
    fault: Fault,
    closed: bool,
}

impl go::Runner for Interrupted<'_> {
    fn dispatch(
        &mut self,
        request: controls::Request<'_>,
        _: &str,
        save: &mut dyn FnMut(&go::Row) -> go::Result<()>,
    ) -> go::Result<go::Row> {
        assert!(request.input_sha256.is_none());
        self.clock.store(2, Ordering::SeqCst);
        let mut row = measured(request, vec![]);
        row.since_us = 1000;
        row.tree = Some(".tho-live".into());
        row.final_reading = None;
        row.no_children = false;
        row.leaf_removed = false;
        row.unmounted = false;
        row.tree_removed = false;
        row.steps.truncate(1);
        let step = &mut row.steps[0];
        step.after = None;
        step.product = None;
        step.reaped = None;
        step.started = false;
        step.capture = None;
        step.cleanup_us = 0;
        let image = step.executed_sha256.take().unwrap();
        let pid = step.spawned.take().unwrap();
        let release = step.released.take().unwrap();
        let balance = step.left.take().unwrap();

        if self.fault == Fault::None {
            save(&row)?;
            row.steps[0].spawned = Some(pid);
            save(&row)?;
            row.steps[0].released = Some(release);
            row.steps[0].left = Some(balance);
            save(&row)?;
            row.steps[0].executed_sha256 = Some(image);
            save(&row)?;
            return Err(go::Error::Lost);
        }

        step.spawned = Some(pid);
        step.released = Some(release);
        step.left = Some(balance);
        step.executed_sha256 = Some(image);

        match self.fault {
            Fault::Image => step.executed_sha256 = Some(digest(b"different image")),
            Fault::Attempt => step.attempt.push('x'),
            Fault::Tool => step.program = "link".into(),
            Fault::NoSpawn => step.spawned = None,
            Fault::NoRelease => {
                step.released = None;
                step.left = None;
            }
            Fault::Wall => row.stop = Some(go::Stop::Wall),
            Fault::None => unreachable!(),
        }

        let reply = save(&row);
        assert!(reply.is_err(), "acknowledged {:?}", self.fault);
        Err(go::Error::Held)
    }

    fn finish(&mut self) -> go::Result<go::Closed> {
        self.closed = true;
        Ok(go::Closed {
            claim: self.claim.into(),
            guard: 123,
            exit: go::Exit::Code(0),
            disposed: true,
        })
    }
}

#[test]
fn partial_launches_require_the_matching_staged_image_and_live_release() {
    for fault in [
        Fault::Image,
        Fault::Attempt,
        Fault::Tool,
        Fault::NoSpawn,
        Fault::NoRelease,
        Fault::Wall,
        Fault::None,
    ] {
        let (home, lock) = reviewed();
        let lab = &home.lab;
        let consent = grant(&home).unwrap();
        let job = claim_experiment(&lock, consent.clone()).unwrap();
        let mut guard = Interrupted {
            claim: consent.id(),
            clock: job.clock(),
            fault,
            closed: false,
        };
        assert!(job.execute(&Scans::default(), &mut guard).is_err());
        assert!(guard.closed);
        assert!(experiment::recover(&mut lab.db()).is_err());
        assert!(slot_free(&lab.db()).is_err());
        let report = lab.read().experiment_evidence(&lab.home, false);
        let copy = proof::copy(&home);
        let saved = Review::load(copy.path(), lab.read().id()).unwrap();
        assert_eq!(saved.experiment_evidence(copy.path(), false), report);
        assert!(report.contains("HOLD") && !report.contains("Verified observations"));
        let raw = saved.experiment_evidence(copy.path(), true);

        if fault == Fault::None {
            assert!(
                report.contains("1/3 confirmed") && report.contains("execution observed"),
                "{report}"
            );
            assert!(report.contains("LostGuard") && raw.contains("\"started\":false"));
            reject_wrong_image(copy.path(), lab.read().id());
        } else {
            assert!(report.contains("Rejected guard evidence") && report.contains("0/3 confirmed"));
            assert!(!report.contains("execution observed"));
            assert!(raw.contains("\"rejected\":{\"sha256\":") && raw.contains("\"row\":{"));
            assert!(!raw.contains("\"progress\":{"));
        }
    }
}

#[test]
fn a_missing_qualification_receipt_still_requires_a_verified_execution() {
    let home = walkthrough();
    let (_lock, consent, job) = super::super::failures::ready(&home);
    let mut guard = Interrupted {
        clock: job.clock(),
        claim: consent.id(),
        fault: Fault::None,
        closed: false,
    };
    assert!(job.execute(&mut guard).is_err());
    assert!(guard.closed);
    let mut state = reopen(&home.lab.home, &home.trust.preparation, consent.id())
        .unwrap()
        .state;
    let interval = state.intents[0].interval.as_ref().unwrap();
    assert_eq!((interval.start_us, interval.checkpoint_us), (0, Some(2000)));
    assert!(interval.receipt_us.is_none());
    let valid = state.intents[0].progress.clone().unwrap();
    let step = &valid.steps[0];
    assert!(!step.started && step.executed_sha256.is_some());

    for fault in [Fault::None, Fault::Image, Fault::NoSpawn, Fault::Wall] {
        state.intents[0].progress = Some(valid.clone());
        let row = state.intents[0].progress.as_mut().unwrap();
        let step = &mut row.steps[0];

        match fault {
            Fault::None => {}
            Fault::Image => step.executed_sha256 = Some(digest(b"wrong compiler")),
            Fault::NoSpawn => step.spawned = None,
            Fault::Wall => row.stop = Some(go::Stop::Wall),
            _ => unreachable!(),
        }

        integrity::write_state(&home, &state);
        let copy = proof::copy(&home);
        let read = reopen(copy.path(), &home.trust.preparation, consent.id());
        let saved = Review::load(copy.path(), &home.lab.proposal).unwrap();
        let view = saved.evaluator(None, Part::Checks);

        if fault == Fault::None {
            assert!(read.unwrap().state.held());
            assert!(
                view.contains("1 confirmed starts") && view.contains("Slot held"),
                "{view}"
            );
        } else {
            assert!(read.is_err(), "accepted {fault:?}");
            assert!(!view.contains("confirmed starts"), "{view}");
        }
    }
}

fn reject_wrong_image(home: &std::path::Path, proposal: &str) {
    let compiler = selection().candidate.compiler_sha256;
    let expected = format!("\"executed_sha256\":\"{compiler}\"");
    let replacement = format!("\"executed_sha256\":\"{}\"", digest(b"foreign"));
    let cold = stops::replace_field(
        &home.join("drafts.sqlite3"),
        home,
        proposal,
        &expected,
        &replacement,
    );
    assert!(
        cold.contains("inconsistent guard checkpoint") && !cold.contains("execution observed"),
        "{cold}"
    );
}
