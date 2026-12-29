//! The Linux allowlist is separate from the historical macOS pins. A fixture
//! selects one whole recipe, including the original spelling of both inputs.

use super::*;
use crate::experiment::process::isolated::tests::{at_least_one, pins};

pub(super) const SOURCE_SHA: &str =
    "9f3b419baa1ff79f2f1c3caa93e7a93c85c55d2fbd238268513286bdcffec2c5";
const OUTPUT_SHA: &str = "f99b0ae2099e5834b1fcf37746fb80c92bc5dd42fe189e8c7ffeb0c04840195c";
const OUTPUT: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/examples/isolated-runner/fixtures/stdout.go"
));
pub(super) const SCRATCH: &[u8] = b"scratch held 0 bytes";
pub(super) const CAP: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Fixture {
    Trial,
    Output,
}

impl Fixture {
    pub fn program(self) -> (&'static str, &'static str) {
        match self {
            Self::Trial => ("trial.go", TRIAL),
            Self::Output => ("stdout.go", OUTPUT),
        }
    }

    pub fn controls(self) -> [Control<'static>; 2] {
        match self {
            Self::Trial => CONTROLS,
            Self::Output => [THREE[1], THREE[2]],
        }
    }

    pub fn policy(self) -> Policy {
        let mut policy = Policy::fixed();

        if self == Self::Output {
            policy.runner = "tho-linux-arm64-stdout-1".into();
            policy.fixture_sha256 = OUTPUT_SHA.into();
            policy.inputs = Some(self.controls().map(|(_, input, _)| input.into()));
            policy.run.stdout_bytes = at_least_one(CAP as u64);
        }

        policy
    }

    pub fn policy_name(self) -> &'static str {
        match self {
            Self::Trial => "linux-go-trial-1",
            Self::Output => "linux-go-stdout-1",
        }
    }

    pub fn reviewed(self) -> bool {
        let (name, source) = self.program();
        let sha = digest(source.as_bytes());

        match self {
            Self::Trial => {
                sha == SOURCE_SHA
                    && pins::reviewed().fixtures.get(name).map(String::as_str) == Some(SOURCE_SHA)
            }
            Self::Output => sha == OUTPUT_SHA,
        }
    }
}
