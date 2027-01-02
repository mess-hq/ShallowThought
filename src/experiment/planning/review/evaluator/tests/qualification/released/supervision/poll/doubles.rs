//! Supply fresh process observations and a separate simulated guard.
//! Count actual calls to each double independently of replay.

use super::*;
use crate::experiment::{
    planning::review::evaluator::qualification::experiment::poll::{Measurement, tests::summary},
    process::ChildUsage,
};

#[derive(Clone, Copy)]
pub(super) enum Scenario {
    Pass,
    Reject,
    Second,
    Invalid,
    Drift,
    Disagree,
    Short,
    Late,
}

struct Meters<'a> {
    clock: &'a AtomicU64,
    calls: Cell<usize>,
    scenario: Scenario,
}

impl Collect for Meters<'_> {
    fn intact(&self) -> bool {
        !matches!(self.scenario, Scenario::Drift)
    }

    fn scan(&self, bytes: &[u8], _: Local<'_>) -> Scan {
        let i = self.calls.get();
        self.calls.set(i + 1);
        let request: Value = serde_json::from_slice(bytes).unwrap();
        let cap = if i < 26 { 10 } else { 25 };
        let step = i % 26;
        assert_eq!(request["index"], step);
        assert_eq!(request["cap"], cap);
        let stock = step == 0 || (step > 1 && matches!(step % 4, 2 | 1));
        let poll = if stock { 50 } else { cap };
        assert_eq!(request["poll"], poll);
        assert!(
            request["attempt"]
                .as_str()
                .unwrap()
                .ends_with(&format!("-scan-{}", i + 1))
        );
        let mut report = summary();

        if matches!(self.scenario, Scenario::Invalid) && i == 1 {
            report["totals"]["unique_bytes"] = json!(0);
        }

        let setup = setup();

        let wall = if stock {
            100_000
        } else if matches!(self.scenario, Scenario::Reject)
            || cap == 10 && !matches!(self.scenario, Scenario::Pass)
        {
            105_001
        } else {
            105_000
        };

        self.clock.fetch_add(112, Ordering::SeqCst);
        Scan::Measured(
            Capture {
                status: Status::Exit(0),
                stdout: serde_json::to_vec(&report).unwrap(),
                stderr: vec![],
            },
            Measurement {
                request_sha256: digest(bytes),
                executable_sha256: match poll {
                    50 => setup.stock_sha256,
                    10 => setup.ten_sha256,
                    _ => setup.twenty_five_sha256,
                },
                tree_sha256: setup.tree_sha256,
                poll,
                usage: ChildUsage {
                    pid: i as u32 + 100,
                    wall_us: wall,
                    user_us: if stock { 68_000 } else { 60_000 },
                    system_us: if stock { 52_000 } else { 40_000 },
                    max_rss_bytes: 65536,
                    voluntary_switches: 5,
                    involuntary_switches: 4,
                },
            },
        )
    }
}

struct Blocks<'a> {
    clock: &'a AtomicU64,
    id: String,
    calls: usize,
    closed: bool,
    scenario: Scenario,
}

impl go::Runner for Blocks<'_> {
    fn dispatch(
        &mut self,
        r: controls::Request<'_>,
        payload: &str,
        checkpoint: &mut dyn FnMut(&go::Row) -> go::Result<()>,
    ) -> go::Result<go::Row> {
        self.calls += 1;
        assert_eq!(r.attempt, format!("{}-{}", self.id, self.calls));
        assert_eq!(r.source_sha256, SOURCE);

        let stdout = if self.calls == 1 {
            assert_eq!(payload, GO);
            assert!(r.artifact.is_none());
            vec![]
        } else {
            assert_eq!(r.artifact, Some(artifact().as_str()));
            assert_eq!(r.input_sha256, Some(digest(payload.as_bytes()).as_str()));
            assert!(!payload.contains("predictions") && !payload.contains("sha256"));
            let input: Value = serde_json::from_str(payload).unwrap();
            assert_eq!(input["observations"].as_array().unwrap().len(), 26);
            assert_eq!(input["cap"], if self.calls == 2 { 10 } else { 25 });
            let pass = self.calls == 3 && !matches!(self.scenario, Scenario::Reject)
                || matches!(self.scenario, Scenario::Pass | Scenario::Disagree);
            verdict(pass)
        };

        let mut row = measured(r, stdout);
        row.tree = Some(format!(".tho-block-{}", self.calls));
        row.since_us = self.clock.fetch_add(5, Ordering::SeqCst) * 1000;
        checkpoint(&row)?;

        if self.calls == 2 && matches!(self.scenario, Scenario::Short) {
            // One millisecond less than the second block needs.
            self.clock.store(192_001, Ordering::SeqCst);
        }

        if self.calls == 2 && matches!(self.scenario, Scenario::Late) {
            self.clock.store(300_001, Ordering::SeqCst);
        }

        Ok(row)
    }

    fn finish(&mut self) -> go::Result<go::Closed> {
        assert!(!self.closed);
        self.closed = true;
        Ok(go::Closed {
            claim: self.id.clone(),
            guard: 42,
            exit: go::Exit::Code(0),
            disposed: true,
        })
    }
}

fn verdict(pass: bool) -> Vec<u8> {
    let ids: Vec<_> = (1..=26).map(|i| i.to_string()).collect();
    let mut checks: Vec<_> = [
        "block",
        "pass",
        "latency_miss",
        "insufficient",
        "inconclusive",
    ]
    .into_iter()
    .map(|name| {
        let holds = name == "block" || name == if pass { "pass" } else { "latency_miss" };
        json!({"name":name,"state":if holds {"holds"} else {"fails"},"observations":ids})
    })
    .collect();
    checks[0]["quantities"] = json!([
        {"name":"P","unit":"pairs","value":if pass{12}else{0}},
        {"name":"L","unit":"pairs","value":if pass{0}else{12}},
        {"name":"B","unit":"pairs","value":0}
    ]);
    serde_json::to_vec(&json!({"version":1,"checks":checks})).unwrap()
}

pub(super) fn execute(
    home: &Home,
    lock: &Arc<HomeLock>,
    scenario: Scenario,
    scans: usize,
    phases: usize,
) {
    let lab = &home.lab;
    let preview =
        experiment::Preview::freeze(&lab.home, &lab.read(), setup(), &home.signals).unwrap();
    let confirmed = preview.confirm();

    let claim = || {
        experiment::Job::claim(
            lock,
            confirmed.clone(),
            "test",
            setup(),
            Signals::default(),
            |_| Ok(selection()),
        )
    };

    let job = claim().unwrap();
    let collector = Meters {
        clock: job.clock(),
        calls: Cell::new(0),
        scenario,
    };
    let mut guard = Blocks {
        clock: job.clock(),
        id: confirmed.id().into(),
        calls: 0,
        closed: false,
        scenario,
    };
    job.execute(&collector, &mut guard).unwrap();
    assert_eq!(collector.calls.get(), scans);
    assert_eq!(guard.calls, phases);
    assert_eq!(guard.closed, phases > 0);
    assert!(idle(&lab.db()).unwrap());
    assert!(claim().is_err());
}
