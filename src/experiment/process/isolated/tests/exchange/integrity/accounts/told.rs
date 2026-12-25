//! One finished exchange, handed in and reopened again with one account
//! changed.

use super::*;
use crate::experiment::execution::Limits;
use crate::experiment::execution::diagnostics::Diagnostics;

pub(super) type Change = fn(&mut Diagnostics);

/// A finished exchange with what its host needs to hand it in once more.
pub(super) struct Told {
    program: &'static str,
    source: String,
    prefix: &'static str,
    pub bytes: Vec<u8>,
}

impl Told {
    /// One that was really observed, so its programs were measured. The tests
    /// name its numbers, and a new recording has others.
    pub fn recorded() -> Self {
        Self {
            program: "trial.go",
            source: TRIAL.into(),
            prefix: "exchange",
            bytes: EARLIER.into(),
        }
    }

    pub fn simulated(source: &str, prepare: impl FnOnce(&mut Host<Double>)) -> Self {
        let (mut host, _root) = Host::simulated(source);
        prepare(&mut host);
        Self::by(&mut host)
    }

    pub fn by(host: &mut Host<Double>) -> Self {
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
    pub fn refuses<const N: usize>(&self, attempt: &str, changes: [(&str, Change); N]) {
        let mut decided = vec![];

        for (what, change) in changes {
            let arrival = self.arrives(attempt, change).map(|(_, live)| live);

            for (path, result) in [
                ("arrival", arrival),
                ("replay", self.reopens(attempt, change)),
            ] {
                let outcome = result.map(|replay| finding(&replay).outcome());

                match outcome {
                    Ok(outcome) => decided.push(format!("{what} on {path}: {outcome}")),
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
    pub fn agrees(&self, attempt: &str, change: Change, outcome: Outcome) {
        let (_, live) = self.arrives(attempt, change).unwrap();
        let again = self.reopens(attempt, change).unwrap();

        for replay in [&live, &again] {
            assert_eq!(finding(replay).outcome(), outcome);
        }

        assert_eq!(screen(&live), screen(&again));
    }

    /// Handing in what the runner said reproduces the saved bytes.
    #[track_caller]
    pub fn stands(&self, outcome: Outcome) {
        self.agrees("build", |_| {}, outcome);
        let (bytes, _) = self.arrives("build", |_| {}).unwrap();
        assert!(bytes == self.bytes, "the same account was saved otherwise");
    }

    pub fn build(&self) -> Record {
        build(&replay(&self.bytes, &digest(&self.bytes)).unwrap()).clone()
    }
}

fn rewritten(account: &mut Value, change: Change) {
    let mut told = serde_json::from_value(account.take()).unwrap();
    change(&mut told);
    *account = serde_json::to_value(told).unwrap();
}

/// The limits its program was held to, whatever was requested.
pub(super) fn held(account: &mut Diagnostics) -> &mut Limits {
    account.effective.as_mut().unwrap()
}

pub(super) fn caps(account: &mut Diagnostics, stdout: u64, stderr: u64) {
    held(account).stdout_bytes = at_least_one(stdout);
    held(account).stderr_bytes = at_least_one(stderr);
}

pub(super) fn ends(account: &mut Diagnostics, launch: usize, end: &str) {
    account.launches[launch].end = end.into();
}

/// Its only launch never got as far as its program, so nothing was held.
pub(super) fn unreached(account: &mut Diagnostics) {
    account.launches[0].reached = Some(false);
    account.boundary = None;
    account.effective = None;
}
