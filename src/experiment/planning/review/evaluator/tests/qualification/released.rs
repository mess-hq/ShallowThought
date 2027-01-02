//! Exercise the release preview and the owner's admission path with
//! synthetic capability, clock and Linux measurements. No Go is run.

mod failures;
mod migration;
mod readiness;
mod recovery;
mod supervision;

use std::{collections::BTreeSet, sync::Arc};

use super::super::super::qualification::{Job, Preview};
use super::*;
use crate::experiment::{
    execution::Mode,
    planning::{Task, review::Review},
    process::go::{
        self,
        tests::{artifact, measured, selection},
    },
    service::Request,
};
use serde_json::value::RawValue;

const ANSWER: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/examples/planning/evaluator-92/sweep-observed.json"
));
const CASES: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/examples/evaluator-controls/sweep/withheld/cases.json"
));
const SOURCE: &str = "528066adeef5f89c07cc288bd0b6ea5c9310544a4250ce0959ae7a17a4efd7eb";

fn walkthrough() -> Home {
    walkthrough_with_review(true)
}

fn walkthrough_with_review(required: bool) -> Home {
    walkthrough_in(required, None)
}

fn walkthrough_in(required: bool, earlier: Option<Lab>) -> Home {
    let plan = serde_json::from_str(Fixture::sweep(CORRECTED).plan).unwrap();
    let answer: Value = serde_json::from_str(ANSWER).unwrap();
    Home::author(
        sweep::approved_with_review(plan, required, earlier),
        &answer,
        |record| {
            assert_eq!(record.draft.as_ref().unwrap().source_sha256, SOURCE);
            assert_ne!(SOURCE, Fixture::sweep(CORRECTED).source_sha256);
            assert_ne!(SOURCE, Fixture::sweep(LAST).source_sha256);
            Association {
                preparation: record.inputs.id.clone(),
                proposal: record.basis.source.proposal.clone(),
                program: None,
                reverse: false,
                policy: None,
            }
        },
    )
}

fn policy(home: &Home) -> Policy {
    policy_at(&home.lab.home)
}

fn policy_at(home: &std::path::Path) -> Policy {
    let mut policy = Policy::installed(home, 0, 0, selection(), |_| Ok(selection())).unwrap();
    policy.pins.mode = Mode::Simulated;
    policy
}

fn disclosed(home: &Home) -> Preview {
    let lab = &home.lab;
    let preview = Preview::prepare(&lab.home, &lab.read(), policy(home), &home.signals).unwrap();
    assert!(
        preview
            .summary
            .contains("1,983 B required · 4,096 B available")
    );
    assert!(preview.summary.contains("19 workload starts"));
    assert!(preview.summary.contains("69,632 B maximum"));
    assert!(preview.summary.contains("2,113 B spare"));
    assert!(preview.inspection.contains(SOURCE));

    for secret in ["tree-failed-then-ok", "expected_sha256", "input_sha256"] {
        assert!(!preview.inspection.contains(secret));
    }

    preview
}

fn through_service(consent: &Confirmation) -> Box<Confirmation> {
    let request = Request::Planning(Task::Qualify(Box::new(consent.clone())));
    let frame = serde_json::to_vec(&request).unwrap();
    assert!(frame.len() < 256 * 1024);

    let Request::Planning(Task::Qualify(receipt)) = serde_json::from_slice(&frame).unwrap() else {
        panic!("wrong owner operation");
    };

    assert_eq!(receipt.id(), consent.id());
    receipt
}

fn claim(home: &Home, lock: &Arc<HomeLock>, consent: &Confirmation) -> Result<Job> {
    let receipt = through_service(consent);
    Job::claim(
        lock,
        &receipt,
        &"a".repeat(32),
        policy(home),
        Signals::default(),
    )
}

type Change<'a> = dyn Fn(&mut go::Row) -> go::Result<()> + 'a;

#[derive(Default)]
struct Synthetic<'a> {
    poll: bool,
    clock: Option<&'a std::sync::atomic::AtomicU64>,
    origin: Option<go::Origin>,
    claim: String,
    replace: bool,
    attempts: BTreeSet<String>,
    inputs: BTreeSet<String>,
    stage: Option<&'a Change<'a>>,
    change: Option<&'a Change<'a>>,
    closed: bool,
    disposal_lost: bool,
    refuse_phase: Option<usize>,
}

impl go::Runner for Synthetic<'_> {
    fn dispatch(
        &mut self,
        r: controls::Request<'_>,
        payload: &str,
        checkpoint: &mut dyn FnMut(&go::Row) -> go::Result<()>,
    ) -> go::Result<go::Row> {
        assert!(!self.closed && self.attempts.insert(r.attempt.into()));

        if self.refuse_phase == Some(self.attempts.len()) {
            return Err(go::Error::Unsent);
        }

        let source = if self.poll {
            supervision::poll::SOURCE
        } else {
            SOURCE
        };

        assert_eq!(r.source_sha256, source);

        let stdout = if let Some(sha) = r.input_sha256 {
            assert_eq!(digest(payload.as_bytes()), sha);
            assert!(self.inputs.insert(payload.into()));
            assert_eq!(r.artifact, Some(artifact().as_str()));
            if self.poll {
                supervision::poll::matching_case(payload)
            } else {
                double::sweep::response(sha, self.replace)
            }
        } else {
            assert_eq!(self.attempts.len(), 1);

            if self.poll {
                assert_eq!(payload, supervision::poll::GO);
            } else {
                let answer: Value = serde_json::from_str(ANSWER).unwrap();
                assert_eq!(payload, answer["source"].as_str().unwrap());
            }

            assert!(r.artifact.is_none());
            vec![]
        };

        let mut row = measured(r, stdout);
        row.tree = Some(format!(".tho-phase-{}", self.attempts.len()));
        let index = self.attempts.len() as u64;

        row.since_us = if let Some(origin) = self.origin {
            origin.elapsed()?
        } else {
            self.clock.unwrap().store(index * 2, Ordering::SeqCst);
            if index == 1 {
                1600
            } else {
                index * 2000 - 1000
            }
        };

        let mut partial = row.clone();
        partial.final_reading = None;
        partial.no_children = false;
        partial.leaf_removed = false;
        partial.unmounted = false;
        partial.tree_removed = false;

        if let Some(active) = partial.steps.last_mut() {
            active.reaped = None;
            active.after = None;
            active.product = None;
            active.capture = None;
            active.stdout.clear();
            active.stderr.clear();
        }

        if let Some(stage) = self.stage {
            stage(&mut partial)?;
        }

        checkpoint(&partial)?;

        if let Some(change) = self.change {
            change(&mut row)?;
        }

        Ok(row)
    }

    fn finish(&mut self) -> go::Result<go::Closed> {
        assert!(!self.closed);
        self.closed = true;
        Ok(go::Closed {
            claim: self.claim.clone(),
            guard: 51,
            exit: go::Exit::Code(0),
            disposed: !self.disposal_lost,
        })
    }
}

#[derive(serde::Deserialize)]
struct Cases {
    cases: Vec<Input>,
}

#[derive(serde::Deserialize)]
struct Input {
    input: Box<RawValue>,
}

#[test]
fn walkthrough_qualifies_only_in_the_offline_double() {
    for replace in [false, true] {
        let home = walkthrough();
        let stale = home.lab.read();
        let preview = disclosed(&home);
        assert!(preview.inspection.contains("Exact Go source"));
        let consent = preview.confirm();
        let lock = Arc::new(HomeLock::held(&home.lab.home));
        let job = claim(&home, &lock, &consent).unwrap();
        assert!(claim(&home, &lock, &consent).is_err());
        let id = consent.id().to_owned();
        let identifier = id.clone();
        // No client, preview or connection survives into this worker.
        let worker = std::thread::spawn(move || {
            let mut driver = Synthetic {
                claim: identifier,
                clock: Some(job.clock()),
                replace,
                ..Synthetic::default()
            };
            job.execute(&mut driver).unwrap();
            assert!(driver.closed);
            assert_eq!(driver.attempts.len(), 18);
            let cases: Cases = serde_json::from_str(CASES).unwrap();
            let assigned = cases
                .cases
                .iter()
                .map(|c| c.input.get().to_owned())
                .collect::<BTreeSet<_>>();
            assert_eq!(driver.inputs.len(), 17);
            assert_eq!(driver.inputs, assigned);
        });
        worker.join().unwrap();
        assert_eq!(home.counts(), (1, 18, 0));
        assert!(claim(&home, &lock, &consent).is_err());
        cold(&home, &id, replace);
        let latest =
            Preview::prepare(&home.lab.home, &stale, policy(&home), &home.signals).unwrap();
        assert!(
            latest
                .summary
                .contains(if replace { "15/17" } else { "17/17" })
        );
        assert!(!latest.summary.contains("Behavior unchecked"));
        home.lab.decide(Choice::Withdraw);
        assert!(
            home.lab
                .read()
                .evaluator(Some(1), Part::History)
                .contains("Historical")
        );
    }
}

fn cold(home: &Home, id: &str, replace: bool) {
    let copy = proof::copy(home);
    let db = copy.path().join("drafts.sqlite3");
    let before = std::fs::read(&db).unwrap();
    let mut expected = None;

    for _ in 0..2 {
        let read = reopen(copy.path(), &home.trust.preparation, id).unwrap();
        assert!(read.current);
        let intents = &read.state.intents;
        assert_eq!(intents.len(), 18);
        assert!(intents.iter().all(|i| i.receipt.is_some()));
        assert_eq!(
            intents
                .iter()
                .map(|i| i.progress.as_ref().unwrap().groups().len())
                .sum::<usize>(),
            19
        );
        let Some(End::Published { bundle_sha256 }) = &read.state.end else {
            panic!("no verdict")
        };
        assert_eq!(
            expected.get_or_insert_with(|| bundle_sha256.clone()),
            bundle_sha256
        );
        let review = Review::load(copy.path(), &home.lab.proposal).unwrap();

        for screen in [
            review.evaluator(None, Part::Checks),
            review.evaluator(Some(1), Part::History),
        ] {
            assert!(screen.contains("SYNTHETIC"), "{screen}");
            assert!(screen.contains(if replace { "15/17" } else { "17/17" }));

            if replace {
                assert!(screen.contains("state mismatch"), "{screen}");
                assert!(
                    screen.contains("state matched, citations differ · citations missing 1"),
                    "{screen}"
                );
            }

            assert!(screen.contains("18 receipts · 19 confirmed starts"));
            assert!(screen.contains("cleanup settled"));
            assert!(screen.contains(bundle_sha256));
            assert!(!screen.contains("tree-failed-then-ok"));
            assert!(!screen.contains("o1 o2 o5"));
        }

        assert!(!review.open_plan().contains("behavior is unchecked"));
        let overview = review.evaluator(None, Part::Summary);
        assert!(overview.contains("SYNTHETIC") && !overview.contains("Behavior unchecked"));
        assert_eq!(std::fs::read(&db).unwrap(), before);
    }
}

#[test]
fn release_inspection_discards_the_preview_without_a_grant() {
    let home = walkthrough();
    let before = home.lab.saved();
    let report = disclosed(&home).discard();
    assert!(report.contains("Preview discarded · No grant · 0 starts"));
    assert!(report.contains("Frozen terms · SHA-256"));
    assert!(report.contains("Exact Go source") && report.contains(SOURCE));
    assert!(!report.contains("expected_sha256") && !report.contains("input_sha256"));
    assert_eq!(home.lab.saved(), before);
    // Only admission can create the grant, attempt and slot tables.
    assert!(before.iter().all(|(name, _)| !matches!(
        name.as_str(),
        "simulations" | "reservations" | "simulation_slot"
    )));
}

#[test]
fn no_preview_or_stale_confirmation_can_spend_a_grant() {
    let home = walkthrough();
    let lab = &home.lab;
    let before = lab.saved();
    let review = lab.read();
    let missing: super::super::super::qualification::Installation =
        |_| Err("No reviewed installation");
    let unsupported: super::super::super::qualification::Installation = |_| Err(go::UNSUPPORTED);

    for unavailable in [unsupported, missing] {
        let why = unavailable(&lab.home).unwrap_err();
        let Err(text) = Preview::check(&lab.home, &review, unavailable) else {
            panic!("unexpected qualification preview")
        };
        assert!(text.contains(why) && text.contains("0 starts"));
    }

    // Model an installed boundary in process. No simulated provider,
    // environment flag or confirmation can select it in the executable.
    let shown = Preview::check(&lab.home, &review, |_| Ok(selection())).unwrap();
    assert!(shown.summary.contains(SOURCE));
    assert!(shown.inspection.contains("isolated-sweep-qualification-v2"));
    assert!(!shown.inspection.contains("synthetic-sweep-qualification"));
    drop(shown);
    drop(disclosed(&home));
    assert_eq!(lab.saved(), before);
    let receipt = disclosed(&home).confirm();
    let changed = policy(&home);
    changed.revoke();
    let lock = Arc::new(HomeLock::held(&lab.home));
    assert!(
        Job::claim(
            &lock,
            &receipt,
            &"a".repeat(32),
            changed,
            Signals::default()
        )
        .is_err()
    );
    let late = Signals::default();
    late.ms.store(go::WINDOW_MS, Ordering::SeqCst);
    assert!(Job::claim(&lock, &receipt, &"a".repeat(32), policy(&home), late).is_err());
    assert_eq!(before, lab.saved());
}
