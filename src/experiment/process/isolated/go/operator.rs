//! Explicit fixed-fixture operations. No proposal, source path, general
//! command line or controls are accepted by this entry point.

use super::{UNSUPPORTED, observation};
use crate::experiment::Error;
use std::{path::Path, sync::atomic::AtomicBool};

pub(crate) fn boundary_operation(
    operation: &str,
    pin: Option<&str>,
    file: Option<&Path>,
    _cancel: &AtomicBool,
) -> std::result::Result<String, Error> {
    match (operation, pin, file) {
        ("inspect", Some(pin), Some(path)) => observation::inspect(path, pin)
            .map_err(|_| Error::Invalid("HOLD · selection or candidate does not verify".into())),
        ("replay", Some(pin), Some(path)) => summary(path, pin).map_err(|_| {
            Error::Invalid(
                "HOLD · report digest or boundary evidence failed verification. No retry".into(),
            )
        }),
        #[cfg(target_os = "linux")]
        (_, _, None) if std::env::consts::ARCH == "aarch64" => operate(operation, pin, _cancel),
        _ => Err(Error::Invalid(UNSUPPORTED.into())),
    }
}

fn summary(path: &Path, pin: &str) -> super::Result<String> {
    let r = observation::verified(path, pin)?;
    let sha = r.plan.candidate.sha256()?;
    let mut text = format!(
        "Fixed observation · verified 4/4 · 7 recorded starts · 0 new starts\n\
         View confined · cumulative CPU stop · active owner loss · live stdout stop · cleanup settled\n\
         Candidate SHA-256 {sha}\nSelection SHA-256 {}\nReport SHA-256 {pin}",
        r.approved
    );

    for row in [&r.limited, &r.build, &r.view, &r.output, &r.loss] {
        let usage = &row
            .final_reading
            .as_ref()
            .ok_or(super::Error::Damaged)?
            .usage;
        text.push_str(&format!(
            "\n{} · {} µs CPU · {} µs wall · {} B peak · {} B allocated scratch",
            row.attempt, usage.cpu_us, usage.wall_us, usage.memory_peak, usage.scratch_used
        ));

        for (step, charge, _) in row.charges() {
            let charge = charge.ok_or(super::Error::Damaged)?;
            text.push_str(&format!(" · {} {charge} µs", step.program));
        }
    }

    text.push_str("\nNo evaluator grant or installation approval");
    Ok(text)
}

#[cfg(target_os = "linux")]
fn operate(
    operation: &str,
    pin: Option<&str>,
    cancel: &AtomicBool,
) -> std::result::Result<String, Error> {
    use super::linux::{guard_entry, observe};

    match (operation, pin) {
        ("guard", None) => guard_entry(),
        ("owner", None) => observe::owner(cancel),
        ("prepare", Some(sha)) => {
            return observe::prepare(sha).map_err(|_| {
                Error::Invalid("BLOCKED · cannot prepare this exact boundary. 0 fixture starts".into())
            });
        }
        ("reuse", Some(sha)) => {
            return observe::reuse(sha).map_err(|_| {
                Error::Invalid("HOLD · cannot bind verified prerequisites to this release. 0 fixture starts".into())
            });
        }
        ("observe", Some(sha)) => {
            return observe::observe(sha, cancel).map_err(|e| match e {
                super::Error::Blocked(why) => Error::Invalid(format!(
                    "BLOCKED · {why}. Preflight spent · 0 fixture starts. No retry"
                )),
                _ => Error::Invalid(
                    "HOLD · observation not verified. Preserve the reservation, progress and possible charges. No retry".into(),
                ),
            });
        }
        _ => return Err(Error::Invalid("Unknown fixed observation operation".into())),
    }
    .map_err(|_| Error::Invalid("Private boundary channel unavailable".into()))
}
