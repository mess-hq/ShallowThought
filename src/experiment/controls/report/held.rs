//! What the runner said it held each program to. The checker repeats this
//! account. It cannot confirm it from a record.

use std::collections::BTreeSet;
use std::num::NonZeroU64;

use super::super::evidence::Replay;
use super::super::index::{Activity, Observed};
use super::super::record::Pins;
use crate::experiment::escape::diagnostic;
use crate::experiment::execution::diagnostics::{Boundary, Diagnostics};
use crate::experiment::execution::{Limits, Record};

const KIB: u64 = 1024;
const MIB: u64 = 1024 * KIB;

/// Whether the runner accounted for every attempt on record. One account must
/// not vouch for a program that has none, nor may an account of nothing.
pub(super) fn explained(replay: &Replay) -> bool {
    let mut attempts = replay.observations.values().flat_map(Observed::attempts);
    accounts(replay).next().is_some()
        && attempts.all(|a| matches!(a, Activity::Unstarted(_)) || a.runner().is_some_and(named))
}

/// Whether a program that was reached met a boundary somebody can look up.
fn named(account: &Diagnostics) -> bool {
    let boundary = account.boundary.as_ref();
    boundary.is_none_or(|b| b.system.is_some() && !b.controls.is_empty())
}

/// Every attempt with an account from the runner that carried it out.
fn accounts(replay: &Replay) -> impl Iterator<Item = (&Record, &Diagnostics)> {
    replay
        .observations
        .values()
        .flat_map(Observed::attempts)
        .filter_map(|activity| match activity {
            Activity::Recorded(record, _) => Some((&**record, activity.runner()?)),
            Activity::Unstarted(_) => None,
        })
}

/// The boundary, the limits as requested and each one that was tighter.
pub(super) fn describe(replay: &Replay, pins: &Pins) -> String {
    let boundaries: BTreeSet<_> = accounts(replay)
        .filter_map(|(_, account)| account.boundary.as_ref())
        .map(boundary)
        .collect();
    let mut out = String::new();

    for boundary in &boundaries {
        out.push_str(&format!("Boundary        {boundary}\n"));
    }

    if boundaries.is_empty() {
        out.push_str("Boundary        none, because no program was reached\n");
    }

    out.push_str(&format!(
        "Build limits    {}\nRun limits      {}\n",
        list(&pins.build, None),
        list(&pins.run, None),
    ));

    let narrowed: Vec<_> = accounts(replay)
        .filter_map(|(record, account)| {
            let held = account.effective.filter(|held| *held != record.limits)?;
            let tighter = list(&held, Some(&record.limits));
            Some(format!("{} · {tighter}", diagnostic(&record.attempt, 128)))
        })
        .collect();

    for (i, attempt) in narrowed.iter().enumerate() {
        let label = if i == 0 { "Applied tighter" } else { "" };
        out.push_str(&format!("{label:<16}{attempt}\n"));
    }

    if narrowed.is_empty() && !boundaries.is_empty() {
        out.push_str("Applied         as requested, to every program that was reached\n");
    }

    out.trim_end().into()
}

fn boundary(boundary: &Boundary) -> String {
    let names: Vec<_> = boundary.controls.iter().map(|c| c.name.as_str()).collect();
    let system = boundary.system.as_deref().unwrap_or("unnamed system");
    format!(
        "{} · {}",
        diagnostic(system, 128),
        diagnostic(&names.join(", "), 512)
    )
}

/// In words, leaving out whatever equals `asked`.
fn list(limits: &Limits, asked: Option<&Limits>) -> String {
    let text = |value: NonZeroU64, unit: &str| format!("{value} {unit}");

    let parts = |l: &Limits| {
        [
            text(l.wall_ms, "ms wall"),
            text(l.cpu_ms, "ms CPU"),
            format!("{} memory", size(l.memory_bytes)),
            format!("{} scratch", size(l.scratch_bytes)),
            text(l.processes, "process"),
            format!("{} stdout", size(l.stdout_bytes)),
            format!("{} stderr", size(l.stderr_bytes)),
        ]
    };

    let known = asked.map(parts).unwrap_or_default();
    let parts = parts(limits).into_iter().zip(known);
    let shown: Vec<_> = parts.filter(|(a, b)| a != b).map(|(a, _)| a).collect();
    shown.join(" · ")
}

fn size(bytes: NonZeroU64) -> String {
    match bytes.get() {
        n if n % MIB == 0 => format!("{} MiB", n / MIB),
        n if n % KIB == 0 => format!("{} KiB", n / KIB),
        n => format!("{n} bytes"),
    }
}
