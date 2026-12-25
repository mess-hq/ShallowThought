//! The scripted programs from `examples/planning/evaluator_double.py`, byte
//! for byte. They predate contract v1. They read another record format and
//! cite no scan, so their output is shown and compared by name here. It never
//! enters the comparison, and nothing fills in the references they lack.

mod linked;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Value, value::RawValue};

use super::super::bundle::digest;
use super::super::controls::{Capture, Execution, Exit, Ledger, Stream};
use super::super::escape::{diagnostic, displayed};
use super::domain::{Pinned, checked};
use super::rehearse::verify_recorded_recipe;
use super::{Error, Result};
pub(super) use linked::{freeze, record};

const DOUBLE: &str = include_str!("../planning/evaluator_double.py");

pub(super) const RECORDS: Pinned = Pinned {
    text: include_str!("originals/records.json"),
    sha256: "4edc135831f2d713418d1adb4c6b16e0df1106aba0ae3c2a20b68090af7c32a0",
};

pub(super) const PROGRAMS: [Original; 3] = [
    Original {
        name: "sweep",
        constant: "SWEEP_SOURCE",
        sha256: "a0503a0a5d7382f16e883acce4a10ff304a4d5e59f3c911a109f173d30bf6e02",
        support: "It names builds, not scans.",
    },
    Original {
        name: "reversal",
        constant: "REVERSAL_SOURCE",
        sha256: "f535ee6f49c8b1544e5df037d6b935d454365493f1471c64c650d4b87c305205",
        support: "It names no observation.",
    },
    Original {
        name: "always_pass",
        constant: "ALWAYS_PASS",
        sha256: "a1cb70513de5467d72c93936cb95c20a36f5f4bed8782018b072d112caaf0c97",
        support: "It names no observation.",
    },
];

pub(super) struct Original {
    name: &'static str,
    constant: &'static str,
    sha256: &'static str,
    /// Why no observation reference can be compared.
    support: &'static str,
}

impl Original {
    /// Slice the reviewed text out of the Python file. It holds no escapes.
    pub fn source(&self) -> Result<&'static str> {
        let start = format!("\n{} = '''", self.constant);
        let (_, rest) = DOUBLE.split_once(&start).ok_or(Error::Drift)?;
        let (source, _) = rest.split_once("'''").ok_or(Error::Drift)?;
        checked(source, self.sha256)
    }
}

/// Raw outputs in the old format, with the records that led to them.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Kept {
    version: u32,
    execution: Execution,
    records: Box<RawValue>,
    programs: Vec<Program>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Program {
    name: String,
    source_sha256: String,
    build: Capture,
    runs: Vec<Run>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Run {
    record: String,
    output: Capture,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Records {
    version: u32,
    records: Vec<Record>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Record {
    pub id: String,
    pub program: String,
    /// The v1 case that holds the same facts.
    pub like: String,
    input: Box<RawValue>,
    /// What the approved plan calls for, by the program's own names.
    pub expected: BTreeMap<String, String>,
}

impl Record {
    pub fn input(&self) -> Value {
        serde_json::from_str(self.input.get()).unwrap_or_default()
    }
}

/// One old output beside what the plan calls for.
pub(super) struct Reading {
    pub record: Record,
    pub output: Option<Stream>,
    provenance: Option<String>,
    pub comparison: std::result::Result<Comparison, String>,
    support: &'static str,
}

pub(super) struct Comparison {
    pub observed: BTreeMap<String, Option<String>>,
    pub differs: Vec<String>,
}

impl Comparison {
    fn read(
        record: &Record,
        build: &Capture,
        output: &Capture,
    ) -> std::result::Result<Self, String> {
        if build.exit != Exit::Code(0) {
            return Err(format!("build did not succeed ({})", build.exit));
        }

        if output.exit != Exit::Code(0) {
            return Err(format!("run did not succeed ({})", output.exit));
        }

        Self::named(record, &output.stdout)
    }

    fn named(record: &Record, stdout: &Stream) -> std::result::Result<Self, String> {
        let answer: Value = stdout
            .bytes()
            .and_then(|bytes| serde_json::from_slice(bytes).ok())
            .filter(Value::is_object)
            .ok_or_else(|| "unreadable output".to_owned())?;
        let observed: BTreeMap<_, _> = record
            .expected
            .keys()
            .map(|name| (name.clone(), named(&answer, name)))
            .collect();
        let differs = record
            .expected
            .iter()
            .filter(|(name, expected)| observed[*name].as_ref() != Some(expected))
            .map(|(name, _)| name.clone())
            .collect();
        Ok(Self { observed, differs })
    }

    fn render(&self) -> String {
        let results: Vec<_> = self
            .observed
            .iter()
            .map(|(name, state)| {
                let state = state.as_deref().unwrap_or("not reported");
                format!("{name} {}", line(state))
            })
            .collect();

        let differs = match self.differs.is_empty() {
            true => "nowhere by name".into(),
            false => self.differs.join(", "),
        };

        format!(
            "Program said    {}\nDiffers         {differs}\n",
            results.join(" · ")
        )
    }
}

pub(super) fn records() -> Result<Vec<Record>> {
    parse(RECORDS.read()?)
}

/// The enclosing rehearsal selects the evidence generation. Original
/// responses always stay outside both control verdicts.
pub(super) fn replay(
    bytes: &[u8],
    trusted: &str,
    execution: &Execution,
    ledger: &mut Ledger,
) -> Result<Vec<Reading>> {
    if digest(bytes) != trusted {
        return Err(super::controls::Error::Untrusted.into());
    }

    if let Execution::Linked { pins, .. } = execution {
        return linked::replay(bytes, pins, ledger);
    }

    let kept: Kept = serde_json::from_slice(bytes)?;
    verify_recorded_recipe(&kept.execution)?;

    // These records are history. Unlike a suite, they have no later version.
    if &kept.execution != execution || kept.records.get() != RECORDS.read()?.trim_end() {
        return Err(Error::Drift);
    }

    let mut planned = records()?;
    let mut readings = Vec::new();

    if kept.version != 1 || kept.programs.len() != PROGRAMS.len() {
        return Err(Error::Invalid("list of original programs"));
    }

    for (program, original) in kept.programs.into_iter().zip(&PROGRAMS) {
        if program.name != original.name || program.source_sha256 != original.sha256 {
            return Err(Error::Drift);
        }

        for run in program.runs {
            let at = planned
                .iter()
                .position(|r| r.id == run.record && r.program == program.name)
                .ok_or(Error::Invalid("run of an original program"))?;
            let record = planned.remove(at);
            run.output.check_build(&program.build, &record.id)?;
            let comparison = Comparison::read(&record, &program.build, &run.output);
            readings.push(Reading {
                record,
                output: Some(run.output.stdout),
                provenance: None,
                comparison,
                support: original.support,
            });
        }
    }

    match planned.is_empty() {
        true => Ok(readings),
        false => Err(Error::Invalid("number of original runs")),
    }
}

pub(super) fn render(readings: &[Reading]) -> String {
    let mut out = String::from(
        "original programs · unchanged from ST.2j.1\n\
         NOT JUDGED UNDER CONTRACT V1\n\
         Their output has no version, no v1 states and no scan IDs. Values are matched by name.\n",
    );

    for reading in readings {
        let record = &reading.record;

        let plan: Vec<_> = record
            .expected
            .iter()
            .map(|(name, state)| format!("{name} {state}"))
            .collect();
        out.push_str(&format!(
            "\n{} · {}\nPlan calls for  {}\n",
            record.program,
            record.id,
            plan.join(" · "),
        ));

        if let Some(source) = &reading.provenance {
            out.push_str(source);
        }

        match &reading.comparison {
            Ok(comparison) => out.push_str(&comparison.render()),
            Err(reason) => out.push_str(&format!("Not compared    {}\n", line(reason))),
        }

        out.push_str(&format!(
            "References      Unavailable. {}\nRaw output      {}\n",
            reading.support,
            match &reading.output {
                Some(Stream::Text(text)) => line(text.trim_end()),
                Some(Stream::Hex(_)) => "not text".into(),
                None => "unstarted".into(),
            },
        ));
    }

    displayed(&out)
}

/// Text of a saved file, on the row that names it. A stream of ordinary text
/// fits whole, and the evidence keeps any other.
fn line(text: &str) -> String {
    diagnostic(text, 64 * 1024)
}

// Sweep lists named checks. Reversal writes bare statuses.
fn named(output: &Value, name: &str) -> Option<String> {
    let status = output.get(name).or_else(|| {
        let checks = output.get("checks")?.as_array()?;
        checks.iter().find(|c| c["name"] == name)?.get("status")
    });
    status?.as_str().map(String::from)
}

fn parse(text: &str) -> Result<Vec<Record>> {
    let records: Records = serde_json::from_str(text)?;

    if records.version == 1 {
        Ok(records.records)
    } else {
        Err(Error::Invalid("version of the original records"))
    }
}

#[cfg(test)]
mod tests;
