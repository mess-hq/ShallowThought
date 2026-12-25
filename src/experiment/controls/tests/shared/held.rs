//! What a screen may say about isolation. The records are the common pair
//! under another mode. No runner was involved.

use super::*;
use crate::experiment::execution::diagnostics::{Boundary, Control, Diagnostics, Launch};

fn isolated() -> Pins {
    Pins {
        mode: Mode::Isolated,
        ..pins()
    }
}

fn account(launches: usize) -> Diagnostics {
    let launch = Launch {
        program: "artifact".into(),
        group: 7,
        reached: Some(true),
        end: "exit 0".into(),
        cleanup_ms: 0,
        cpu_ms: None,
        peak_bytes: None,
    };
    Diagnostics {
        boundary: Some(Boundary {
            controls: ["files", "network"]
                .map(|name| Control {
                    name: name.into(),
                    enforced_by: "kernel".into(),
                })
                .into(),
            system: Some("macOS build 1\u{1b}[2J".into()),
            components: vec![],
        }),
        effective: Some(pins().run),
        launches: vec![launch; launches],
        ..Diagnostics::default()
    }
}

/// The screen after a replay of the common pair with these accounts.
fn screen(build: Option<Diagnostics>, run: Option<Diagnostics>) -> String {
    let mode = |bytes| edit(bytes, |r| r["mode"] = "isolated".into());
    let (bytes, _) = frozen(&[case("zero")], isolated())
        .submit::<Error, _>(&mut Ledger::default(), |_, input| {
            let (bytes, runner) = match input {
                None => (mode(BUILD), build.clone()),
                Some(_) => (mode(RUN), run.clone()),
            };

            Ok(Delivery {
                bytes,
                notes: Notes { io: None, runner },
            })
        })
        .unwrap();
    render("t", &replay(&bytes, &digest(&bytes)).unwrap(), "again")
}

#[test]
fn a_producer_that_says_isolated_proves_no_enforcement() {
    let without = |change: fn(&mut Boundary)| {
        let mut account = account(1);
        change(account.boundary.as_mut().unwrap());
        Some(account)
    };

    // One account does not vouch for the other program, nor does one that
    // names no control or no system.
    for (build, run) in [
        (None, None),
        (Some(account(2)), None),
        (None, Some(account(1))),
        (Some(account(2)), without(|b| b.controls.clear())),
        (Some(account(2)), without(|b| b.system = None)),
    ] {
        let screen = screen(build, run);
        assert!(screen.contains("producer mode only, enforcement requires runner evidence"));
        assert!(!screen.contains("Boundary") && !screen.contains("Applied"));
    }
}

#[test]
fn the_boundary_and_both_sets_of_limits_come_from_the_runner() {
    let same = screen(Some(account(2)), Some(account(1)));

    for line in [
        "Evidence        isolated · as the runner reported it beside each record",
        r"Boundary        macOS build 1\u{1b}[2J · files, network",
        "Run limits      1000 ms wall · 500 ms CPU · 64 MiB memory · 1 MiB scratch · \
         1 process · 4 KiB stdout · 4 KiB stderr",
        "Applied         as requested, to every program that was reached",
    ] {
        assert!(same.contains(line), "{line}\n{same}");
    }

    let mut late = account(1);
    let held = late.effective.as_mut().unwrap();
    held.wall_ms = positive(12);
    held.memory_bytes = positive(63 << 20);
    let narrowed = screen(Some(account(2)), Some(late));
    assert!(narrowed.contains("Applied tighter r1 · 12 ms wall · 63 MiB memory\n"));
    assert!(!narrowed.contains("as requested"));
}
