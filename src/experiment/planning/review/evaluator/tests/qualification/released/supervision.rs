//! The same records and owner used in production. Only the installation,
//! process observations and project collector are doubles. No program starts.

use std::{cell::Cell, sync::atomic::AtomicU64};

mod authority;
mod checkpoints;
mod deadline;
mod drain;
pub(super) mod poll;
mod questions;
mod stops;
mod timing;

use super::*;
use crate::experiment::{
    planning::questions::check_blocked_status,
    planning::review::evaluator::qualification::experiment::{
        self, Collect, Inspection, Scan, Setup,
    },
    process::{Capture, Local, Status},
};

type ChangeScan<'a> = dyn Fn(usize, &mut Value) + 'a;

#[derive(Default)]
struct Scans<'a> {
    calls: Cell<usize>,
    change: Option<&'a ChangeScan<'a>>,
    lose: bool,
}

impl Collect for Scans<'_> {
    fn scan(&self, bytes: &[u8], _: Local<'_>) -> Scan {
        let i = self.calls.get();
        self.calls.set(i + 1);

        if self.lose {
            return Scan::Unsettled(Capture {
                status: Status::Io("private cleanup failure".into()),
                stdout: b"first".to_vec(),
                stderr: b"second".to_vec(),
            });
        }

        let sent: Value = serde_json::from_slice(bytes).unwrap();
        assert_eq!(sent["setup"], json!(setup()));
        let (workload, tool) = [
            ("tree", "sweep"),
            ("tree", "gdu"),
            ("wide", "gdu"),
            ("wide", "sweep"),
        ][i];
        assert_eq!(sent["tool"], tool);
        assert_eq!(sent["workload"], workload);
        assert_eq!(sent["stacks"], "user");
        assert_eq!(sent["id"], format!("o{}", i + 1));
        let mut sample = json!({
            "id":sent["id"],"round":1,"workload":workload,"tool":tool,
            "exit":0,"allocated_bytes":4096,"stacks":"user","samples":{"other":4},
            "user_us":10,"system_us":30,"wall_us":60
        });

        if tool == "sweep" {
            sample["identity_check"] = json!(true);
            sample["automount_check"] = json!(true);
            sample["samples"] =
                json!({"polling":1,"construction":2,"mixed":if i==0 {0} else {1},"other":1});
            sample["user_us"] = json!(21);
            sample["system_us"] = json!(14);
            sample["wall_us"] = json!(52);
        }

        let mut reply =
            json!({"request_sha256":digest(bytes),"observed":setup(),"observation":sample});

        if let Some(change) = self.change {
            change(i, &mut reply);
        }

        Scan::Settled(Capture {
            status: Status::Exit(0),
            stdout: serde_json::to_vec(&reply).unwrap(),
            stderr: b"private\x1b[2J".to_vec(),
        })
    }
}

#[derive(Default)]
struct Guard<'a> {
    clock: Option<&'a AtomicU64>,
    advance: Option<&'a dyn Fn(usize)>,
    observe: Option<&'a dyn Fn(&mut go::Row)>,
    timing: Option<&'a dyn Fn(usize) -> (u64, u64)>,
    refused: usize,
    blocked_dir: Option<&'a std::path::Path>,
    uncertain: bool,
    closes: usize,
    future: bool,
    future_end: bool,
    id: String,
    calls: usize,
    forged: bool,
    adjusted: bool,
    lost: bool,
    rejected: bool,
    reused: bool,
}

impl go::Runner for Guard<'_> {
    fn dispatch(
        &mut self,
        request: controls::Request<'_>,
        payload: &str,
        checkpoint: &mut dyn FnMut(&go::Row) -> go::Result<()>,
    ) -> go::Result<go::Row> {
        self.calls += 1;
        assert_eq!(request.attempt, format!("{}-{}", self.id, self.calls));
        assert_eq!(request.source_sha256, SOURCE);
        assert_eq!(
            request.input_sha256.unwrap_or(SOURCE),
            digest(payload.as_bytes())
        );

        if self.refused == self.calls {
            if let Some(advance) = self.advance {
                advance(self.calls);
            }

            return Err(go::Error::Unsent);
        }

        if let Some(dir) = self.blocked_dir {
            let error = go::workspace::open_guard(dir, |path| {
                std::fs::write(path.join("start.json"), "partial")?;
                Err(std::io::Error::other("guard spawn refused").into())
            })
            .unwrap_err();
            return Err(error);
        }

        if self.uncertain {
            return Err(go::Error::Lost);
        }

        let output = if self.calls == 1 {
            assert!(request.artifact.is_none());
            vec![]
        } else {
            assert_eq!(request.artifact, Some(artifact().as_str()));
            let observations: Value = serde_json::from_str(payload).unwrap();
            assert_eq!(observations["observations"].as_array().unwrap().len(), 4);
            assert!(!payload.contains("sha256") && !payload.contains("setup"));
            answers(self.forged, self.adjusted)
        };

        let mut row = measured(request, output);
        let receipt = self.calls as u64 * 2;
        let (since, receipt) = self
            .timing
            .map_or((receipt - 1, receipt), |timing| timing(self.calls));
        self.clock.unwrap().store(receipt, Ordering::SeqCst);
        row.since_us = since * 1000 + if self.future { 3000 } else { 0 };
        let tree = if self.reused { 1 } else { self.calls };
        row.tree = Some(format!(".tho-test-{tree}"));

        if self.future_end {
            row.final_reading.as_mut().unwrap().usage.wall_us = 3000;
        }

        if let Some(observe) = self.observe {
            observe(&mut row);
        }

        let acknowledged = checkpoint(&row);

        if self.future || self.future_end {
            assert!(
                acknowledged.is_err(),
                "an impossible checkpoint was acknowledged"
            );
        }

        acknowledged?;

        if self.refused == 0
            && let Some(advance) = self.advance
        {
            advance(self.calls);
        }

        if self.rejected {
            row.attempt.push('x');
        }

        Ok(row)
    }

    fn finish(&mut self) -> go::Result<go::Closed> {
        self.closes += 1;
        assert!(self.calls > 0);
        Ok(go::Closed {
            claim: self.id.clone(),
            guard: 123,
            exit: go::Exit::Code(0),
            disposed: !self.lost,
        })
    }
}

fn setup() -> Setup {
    Setup {
        version: 1,
        collector_sha256: digest(b"collector"),
        sweep_revision: "a".repeat(40),
        sweep_sha256: digest(b"sweep"),
        gdu_revision: "b".repeat(40),
        gdu_sha256: digest(b"gdu"),
        sampler_sha256: digest(b"sampler"),
        tree_sha256: digest(b"tree"),
        wide_sha256: digest(b"wide"),
        host: "test".into(),
        permissions: "ordinary user".into(),
        filesystem: "ext4".into(),
        cache_state: "warm".into(),
        summary_scope: "one filesystem".into(),
        workers: 4,
        samples_per_scan: 1000,
        scan_ms: 5000,
        total_ms: 90_000,
    }
}

fn qualify(home: &Home, lock: &Arc<HomeLock>, replace: bool) -> String {
    let confirmation = disclosed(home).confirm();
    let job = claim(home, lock, &confirmation).unwrap();
    let mut guard = Synthetic {
        claim: confirmation.id().into(),
        clock: Some(job.clock()),
        replace,
        ..Default::default()
    };
    job.execute(&mut guard).unwrap();
    guard.claim
}

fn grant(home: &Home) -> Result<experiment::Confirmation> {
    let lab = &home.lab;
    let screen = experiment::Preview::freeze(&lab.home, &lab.read(), setup(), &home.signals)?;
    assert!(screen.summary.contains("0 retries"));
    assert!(screen.summary.contains("90000") && screen.details.contains(SOURCE));
    assert!(screen.details.contains("  1 │"));
    let confirmation = screen.confirm();
    let wire = serde_json::to_vec(&Request::Planning(Task::Experiment(Box::new(confirmation))))?;
    assert!(wire.len() < 256 * 1024);
    let Request::Planning(Task::Experiment(received)) = serde_json::from_slice(&wire)? else {
        panic!("wrong request");
    };
    Ok(*received)
}

fn claim_experiment(
    lock: &Arc<HomeLock>,
    grant: experiment::Confirmation,
) -> Result<experiment::Job> {
    experiment::Job::claim(lock, grant, "test", setup(), Signals::default(), |_| {
        Ok(selection())
    })
}

fn reviewed() -> (Home, Arc<HomeLock>) {
    let home = walkthrough();
    let lab = &home.lab;
    let lock = Arc::new(HomeLock::held(&lab.home));
    qualify(&home, &lock, false);
    assert!(grant(&home).is_err());
    let prompt = Inspection::open(&lab.home, &lab.read()).unwrap();
    assert!(prompt.summary.contains(SOURCE) && prompt.summary.contains("  1 │"));
    assert!(prompt.summary.contains("17/17"));
    prompt.accept(&lab.home).unwrap();
    assert_eq!(lab.version(), 10);
    (home, lock)
}

fn answers(forged: bool, adjusted: bool) -> Vec<u8> {
    let mut checks = vec![];

    for (name, ids) in [("tree", ["o1", "o2"]), ("wide", ["o3", "o4"])] {
        for suffix in [
            "pair_complete",
            "totals_equal",
            "safeguards_kept",
            "user_space_only",
        ] {
            checks.push(
                json!({"name":format!("{name}_{suffix}"),"observations":ids,"state":"holds"}),
            );
        }

        let state = if name == "tree" { "holds" } else { "fails" };
        checks.push(json!({"name":format!("{name}_frames_distinguishable"),"observations":ids,"state":state}));
        checks.push(
            json!({"name":format!("{name}_times_paired"),"observations":ids,"state":"holds",
            "quantities":[
                {"name":"user_cpu_difference","unit":"us","value":if adjusted {18} else {11}},
                {"name":"system_cpu_difference","unit":"us","value":-16},
                {"name":"wall_difference","unit":"us","value":-8},
                {"name":"unattributed_cpu","unit":"us","value":if forged {0} else if adjusted {2} else {-5}}
            ]}),
        );
    }

    checks.push(
        json!({"name":"tuning_justified","observations":["o1","o2","o3","o4"],"state":"blocked"}),
    );
    serde_json::to_vec(&json!({"version":1,"checks":checks})).unwrap()
}

#[test]
fn verified_project_evidence_survives_detachment_copy_and_withdrawal() {
    let (home, lock) = reviewed();
    let lab = &home.lab;
    let grant = grant(&home).unwrap();
    let id = grant.id().to_owned();
    let job = claim_experiment(&lock, grant.clone()).unwrap();
    assert!(slot_free(&lab.db()).is_err());
    assert_eq!(lab.read().cancellable(), Some(id.as_str()));
    let worker = std::thread::spawn(move || {
        let scans = Scans::default();
        let mut guard = Guard {
            clock: Some(job.clock()),
            id,
            ..Default::default()
        };
        job.execute(&scans, &mut guard).unwrap();
        assert_eq!(scans.calls.get(), 4);
        assert_eq!(guard.calls, 2);
    });
    worker.join().unwrap();
    assert!(claim_experiment(&lock, grant).is_err());
    assert!(idle(&lab.db()).unwrap());
    let copy = proof::copy(&home);
    let db = copy.path().join("drafts.sqlite3");
    let original = std::fs::read(&db).unwrap();

    for _ in 0..2 {
        let review = Review::load(copy.path(), lab.read().id()).unwrap();
        let summary = review.experiment_evidence(copy.path(), false);

        for fact in [
            "SYNTHETIC",
            "Verified observations",
            "4/4",
            "3/3",
            "unattributed_cpu -5 us",
            "wide_frames_distinguishable · fails",
            "tuning_justified · blocked",
        ] {
            assert!(summary.contains(fact), "{fact} missing in {summary}");
        }

        let raw = review.experiment_evidence(copy.path(), true);
        assert!(raw.contains("request_sha256") || raw.contains("stdout"));
        assert!(!raw.contains('\x1b'));
        let digest = raw
            .lines()
            .rev()
            .nth(1)
            .unwrap()
            .split_whitespace()
            .last()
            .unwrap();
        let pinned = review.verify_experiment(copy.path(), digest);
        assert!(pinned.contains("Verified observations"), "{pinned}");
        assert!(
            review
                .verify_experiment(copy.path(), &"0".repeat(64))
                .contains("does not match")
        );
        assert!(!review.open_plan().contains("No experiment has run"));
        assert_eq!(std::fs::read(&db).unwrap(), original);
    }

    // Even after recomputing both index digests, the last phase cannot
    // begin later than the owner's independently recorded receipt.
    stops::reject_future_phase(&db, copy.path(), lab.read().id(), 3000);
    lab.decide(Choice::Withdraw);
    lab.decide(Choice::Approve);
    assert!(
        lab.read()
            .experiment_evidence(&lab.home, false)
            .contains("Historical")
    );
    assert!(experiment::Preview::freeze(&lab.home, &lab.read(), setup(), &home.signals).is_err());
}
