//! What a saved attempt may claim, from its recorded runtime alone.

use serde_json::json;

use super::*;
use crate::experiment::{process::Status, worker::Observation};

const START: u64 = 100;
const END: u64 = 1_000;

fn codex() -> Runtime {
    serde_json::from_value(json!({"runtime":"codex","codex":{
        "executable_sha256":"0".repeat(64),"cli_version":"0.179.0",
        "model":"test-model","sandbox":"read-only"
    }}))
    .unwrap()
}

fn claude(policy: &str) -> Runtime {
    serde_json::from_value(json!({"runtime":"claude","provider":{
        "executable_sha256":"0".repeat(64),"cli_version":"2.1.353",
        "model":"claude-sonnet-4-6","policy":policy
    }}))
    .unwrap()
}

fn echo() -> Runtime {
    serde_json::from_value(json!({"runtime":"echo","provider":{"model":"fixture"}})).unwrap()
}

fn settled(sent: Option<u64>, login: Option<bool>, end: Result<(), FailureKind>) -> Attempt<()> {
    let status = match end {
        Ok(()) => Status::Exit(0),
        Err(FailureKind::Launch) => Status::Cancelled,
        Err(_) => Status::Exit(1),
    };

    Attempt {
        started_ms: START,
        sent_ms: sent,
        completion: Some(Completion {
            elapsed_ms: 5,
            settled_ms: START + 5,
            status,
            observation: Observation::default(),
            preflight_confirmed: login,
            message: end.map(|()| "{}".into()),
            validation: (),
        }),
        late: false,
    }
}

#[test]
fn an_open_attempt_is_unsent_only_while_its_policy_withholds_the_prompt() {
    for (runtime, exposure) in [
        (codex(), Exposure::Possible),
        (echo(), Exposure::Possible),
        (claude("restricted-print-v2"), Exposure::Unsent),
    ] {
        let mut open = Attempt::<()>::begin(&runtime, START);
        assert_eq!(open.exposure(), exposure);
        assert!(open.consistent(&runtime, START, END));

        // The owner's mark is the only step from unsent to possible.
        open.sent_ms = open.sent_ms.or(Some(START + 1));
        assert_eq!(open.exposure(), Exposure::Possible);
        assert!(open.consistent(&runtime, START, END));
    }

    // A direct launch can never be saved as still unsent.
    for runtime in [codex(), echo()] {
        let mut open = Attempt::<()>::begin(&runtime, START);
        open.sent_ms = None;
        assert!(!open.consistent(&runtime, START, END));
    }

    // Without a current policy, assume the worst and refuse the record.
    let old = claude("restricted-print-v1");
    let open = Attempt::<()>::begin(&old, START);
    assert_eq!(open.exposure(), Exposure::Possible);
    assert!(!open.consistent(&old, START, END));
}

#[test]
fn a_settled_attempt_cannot_contradict_its_recorded_policy() {
    use FailureKind::{Launch, Process, Unauthenticated};

    let direct = [
        (Some(START), None, Ok(()), Exposure::Possible),
        (Some(START), None, Err(Process), Exposure::Possible),
        (Some(START), None, Err(Launch), Exposure::Unsent),
    ];
    let checked = [
        (Some(START + 1), Some(true), Ok(()), Exposure::Possible),
        (
            Some(START + 1),
            Some(true),
            Err(Process),
            Exposure::Possible,
        ),
        (Some(START + 1), Some(true), Err(Launch), Exposure::Unsent),
        (None, Some(false), Err(Unauthenticated), Exposure::Unsent),
        (None, Some(true), Err(Launch), Exposure::Unsent),
        (None, None, Err(Launch), Exposure::Unsent),
    ];
    let claude_now = claude("restricted-print-v2");
    let old = claude("restricted-print-v1");

    for (sent, login, end, exposure) in direct {
        let attempt = settled(sent, login, end);
        assert_eq!(attempt.exposure(), exposure);

        for runtime in [codex(), echo()] {
            assert!(attempt.consistent(&runtime, START, END));
        }

        // The same record would hide a skipped check.
        assert!(!attempt.consistent(&claude_now, START, END));
        assert!(!attempt.consistent(&old, START, END));
    }

    for (sent, login, end, exposure) in checked {
        let attempt = settled(sent, login, end);
        assert_eq!(attempt.exposure(), exposure);
        assert!(attempt.consistent(&claude_now, START, END), "{attempt:?}");

        for runtime in [codex(), echo(), old.clone()] {
            assert!(!attempt.consistent(&runtime, START, END), "{attempt:?}");
        }
    }

    // A reply needs a confirmed check and the mark that preceded it.
    for (sent, login) in [
        (None, None),
        (None, Some(true)),
        (None, Some(false)),
        (Some(START + 1), None),
        (Some(START + 1), Some(false)),
    ] {
        let attempt = settled(sent, login, Ok(()));
        assert!(!attempt.consistent(&claude_now, START, END), "{attempt:?}");
    }
}
