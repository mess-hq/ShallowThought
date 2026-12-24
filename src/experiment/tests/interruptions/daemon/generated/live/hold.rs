//! Stop a run at the point under test, with its deadline still ahead if the
//! test is about expiry.

use super::*;

/// What keeps the run at the point under test.
#[derive(Clone, Copy, Debug)]
pub(super) enum Hold {
    /// The owner waits at this checkpoint until the test releases it.
    Owner(&'static str),
    /// In this mode the provider double writes the marker, then waits.
    Provider {
        mode: &'static str,
        marker: &'static str,
    },
}

impl Hold {
    /// Submits a run with the usual budget and waits until it is held.
    pub(super) fn run(self, cli: Cli) -> (Fixture, Daemon, Value) {
        let f = launched(cli);
        let (mut owner, receipt) = self.submit(cli, &f);

        match self {
            Hold::Owner(point) => owner.checkpoint(point),
            Hold::Provider { marker, .. } => wait_for(&f, marker),
        }

        (f, owner, receipt)
    }

    /// Submits a run with a short budget and returns once it is held, before
    /// its deadline.
    ///
    /// The budget starts at submission, so on a busy machine a run can expire
    /// on the way. It then never reached the point under test. Check that it
    /// settled, and start a fresh one with twice the budget.
    pub(super) fn run_before_deadline(self, cli: Cli) -> (Fixture, Daemon, Value) {
        for seconds in [2, 4, 8, 16, 32] {
            let f = launched(cli);
            failures::set_budget(&f, seconds);
            let (mut owner, receipt) = self.submit(cli, &f);

            if self.arrives_in_time(&f, &mut owner, &receipt) {
                return (f, owner, receipt);
            }

            // The checkpoint can still be ahead. It then finds this byte.
            owner.release();
            let late = f.wait_state(receipt["run_id"].as_str().unwrap(), "expired");
            assert_eq!(late["cleanup"], "confirmed", "{late}");
            owner.stop(&f);
            println!("{cli:?} {self:?} not reached within {seconds} s, got {late}");
        }

        panic!("{cli:?} {self:?} not reached within any budget");
    }

    fn submit(self, cli: Cli, f: &Fixture) -> (Daemon, Value) {
        let point = match self {
            Hold::Owner(point) => point,
            Hold::Provider { mode: fault, .. } => {
                mode(f, fault);
                ""
            }
        };

        let owner = f.serve(point);
        let receipt = f.json(&cli.submit());
        (owner, receipt)
    }

    fn arrives_in_time(self, f: &Fixture, owner: &mut Daemon, receipt: &Value) -> bool {
        let deadline = receipt["deadline_unix_ms"].as_u64().unwrap();
        let left = || Duration::from_millis(deadline.saturating_sub(store::now_ms().unwrap()));

        let arrived = match self {
            Hold::Owner(point) => {
                let announced = owner.announces_within(left());

                if announced {
                    owner.checkpoint(point);
                }

                announced
            }
            Hold::Provider { marker, .. } => loop {
                if f.root.path().join(marker).exists() {
                    break true;
                }

                if left().is_zero() {
                    break false;
                }

                std::thread::sleep(Duration::from_millis(5));
            },
        };

        // Arriving after the deadline is a different case from expiring here.
        arrived && !left().is_zero()
    }
}

/// A project whose doubles have each been started once.
///
/// macOS checks a new executable on its first launch. On a busy machine that
/// takes seconds, which the run's budget and the Git reader's fixed limit would
/// otherwise pay for. Without arguments both doubles exit before doing anything.
fn launched(cli: Cli) -> Fixture {
    let f = setup(cli, false);

    if cfg!(target_os = "macos") {
        for double in ["git", "fixture-cli"] {
            let output = Command::new(f.root.path().join(double)).output().unwrap();
            assert!(!output.status.success(), "{double} ran without arguments");
        }
    }

    f
}
