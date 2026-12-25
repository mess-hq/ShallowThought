//! Keep the same execution evidence for fresh runs of the scripted
//! originals. Their older answer format still gets only a named comparison.

use super::*;
use crate::experiment::controls::Program as Assignment;
use crate::experiment::controls::{Activity, Captures, Delivery, Index, Pins, Request, Trial};

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Recording {
    version: u32,
    prefix: String,
    records: Box<RawValue>,
    index: Index,
    captures: Captures,
}

pub(in crate::experiment::evaluator_controls) fn freeze(
    pins: &Pins,
    prefix: &str,
) -> Result<Index> {
    let planned = records()?;
    let mut programs = Vec::new();

    for (i, original) in PROGRAMS.iter().enumerate() {
        let source = original.source()?;
        let build = format!("{prefix}originals-b{}", i + 1);
        let mut runs = Vec::new();

        for item in planned.iter().filter(|r| r.program == original.name) {
            runs.push(Trial {
                case: item.id.clone(),
                attempt: format!("{build}-r{}", runs.len() + 1),
                input_sha256: digest(item.input.get().as_bytes()),
                expected_sha256: digest(&serde_json::to_vec(&item.expected)?),
            });
        }

        programs.push(Assignment {
            name: original.name.into(),
            source_sha256: digest(source.as_bytes()),
            build,
            runs,
        });
    }

    let index = Index {
        pins: pins.clone(),
        programs,
    };
    index.check()?;
    Ok(index)
}

pub(in crate::experiment::evaluator_controls) fn record(
    index: Index,
    prefix: &str,
    ledger: &mut Ledger,
    mut dispatch: impl FnMut(Request<'_>, &str) -> Result<Delivery>,
) -> Result<Vec<u8>> {
    let planned = records()?;
    let (captures, _) = ledger.capture(&index, |request, case| {
        let original = PROGRAMS
            .iter()
            .find(|p| p.sha256 == request.source_sha256)
            .ok_or(Error::Drift)?;

        let data = match case {
            Some(id) => planned
                .iter()
                .find(|item| item.id == id && item.program == original.name)
                .ok_or(Error::Drift)?
                .input
                .get(),
            None => original.source()?,
        };

        dispatch(request, data)
    })?;

    let recording = Recording {
        version: 2,
        prefix: prefix.into(),
        records: serde_json::from_str(RECORDS.read()?)?,
        index,
        captures,
    };
    let mut bytes = serde_json::to_vec(&recording)?;
    bytes.push(b'\n');
    Ok(bytes)
}

pub(super) fn replay(bytes: &[u8], pins: &Pins, ledger: &mut Ledger) -> Result<Vec<Reading>> {
    let saved: Recording = serde_json::from_slice(bytes)?;

    if saved.version != 2
        || saved.records.get() != RECORDS.read()?.trim_end()
        || saved.index != freeze(pins, &saved.prefix)?
    {
        return Err(Error::Drift);
    }

    let observed = ledger.reopen(&saved.index, &saved.captures)?;
    let mut readings = Vec::new();

    for record in records()? {
        let original = PROGRAMS
            .iter()
            .find(|p| p.name == record.program)
            .ok_or(Error::Drift)?;
        let program = &observed[&record.program];
        let run = &program.runs[&record.id];

        let output = match run {
            Activity::Recorded(trial, _) => Some(Stream::new(&trial.stdout)),
            Activity::Unstarted(_) => None,
        };

        let comparison = match (run, &output) {
            (Activity::Recorded(trial, _), Some(stdout)) if trial.clean() => {
                Comparison::named(&record, stdout)
            }
            _ => Err(run.reason()),
        };

        let provenance = format!(
            "Build           {}\nTrial           {}\n",
            describe(&program.build),
            describe(run)
        );
        readings.push(Reading {
            record,
            output,
            comparison,
            support: original.support,
            provenance: Some(provenance),
        });
    }

    Ok(readings)
}

fn describe(activity: &Activity) -> String {
    let Activity::Recorded(record, _) = activity else {
        return activity.reason();
    };
    format!(
        "{} · {} · {}",
        diagnostic(&record.attempt, 128),
        activity.reason(),
        record.artifact_sha256.as_deref().unwrap_or("no artifact")
    )
}
