//! Lead with the result, then the one example that settles it.

mod held;

use serde::Deserialize;
use serde_json::value::RawValue;

use super::compare::{Difference, Finding, Judgment, Outcome};
use super::contract::{Answer, Format};
use super::evidence::{Execution, Replay};
use super::index::{Activity, Observed};
use super::suite::Case;
use crate::experiment::escape::{diagnostic, displayed};
use crate::experiment::evaluate::Object;
use crate::experiment::execution::Mode;

/// The rows of the smallest example, exactly as the program received them.
#[derive(Deserialize)]
struct Rows {
    observations: Vec<Box<RawValue>>,
}

/// `reproduce` is the command that reaches the same result without a rerun,
/// or the reason why there is none.
pub(in crate::experiment) fn render(title: &str, replay: &Replay, reproduce: &str) -> String {
    let mut out = String::new();

    for finding in &replay.findings {
        out.push_str(&section(title, replay, finding));
        out.push('\n');
    }

    let source = match &replay.execution {
        Execution::Real {
            toolchain,
            recipe_sha256,
            limits,
        } => format!(
            "Historical fixture runs, synthetic records\n\
             Provenance      No attempt IDs, artifact digests or cleanup records\n\
             Toolchain       {}\n\
             Build recipe    SHA-256 {}\n\
             Limits          {} s per build · {} s per run · {} s in total · {} KiB per stream\n\
             Not enforced    {}",
            line(toolchain),
            line(recipe_sha256),
            limits.build_ms / 1000,
            limits.run_ms / 1000,
            limits.total_ms / 1000,
            limits.stream_bytes / 1024,
            line(&limits.not_enforced.join(", ")),
        ),
        Execution::Linked { revision, pins } => {
            let explained = pins.mode == Mode::Isolated && held::explained(replay);

            let mode = match pins.mode {
                Mode::Simulated => "simulated · a test double stood in and isolated nothing",
                Mode::ReviewedFixture => {
                    "reviewed_fixture · synthetic inputs, trusted programs only\n\
                    Not enforced    CPU, memory, scratch, process count, network or file access"
                }
                Mode::Isolated if explained => {
                    "isolated · as the runner reported it beside each record"
                }
                Mode::Isolated => {
                    "isolated · producer mode only, enforcement requires runner evidence"
                }
            };

            // Only an isolating runner can hold more than the clock.
            let limits = if explained {
                held::describe(replay, pins)
            } else {
                format!(
                    "Limits          {} ms per build · {} ms per run (wall)",
                    pins.build.wall_ms, pins.run.wall_ms
                )
            };

            format!(
                "{mode}\nPlan revision   {revision}\nRunner          {}\nToolchain       {}\nPolicy          {}\n\
                 {limits}",
                diagnostic(&pins.runner, 128),
                diagnostic(&pins.toolchain, 128),
                diagnostic(&pins.policy, 256),
            )
        }
        Execution::Simulated => "Simulated outputs and synthetic records. No program ran".into(),
    };

    out.push_str(&format!(
        "Evidence        {source}\n\
         Comparison      {}\n\
         Plan content    SHA-256 {}\n\
         Controls        SHA-256 {}\n\
         Scope           These controls and this contract version only. No plan, review or\n\
         \x20               approval changed. Nothing here permits an experiment.\n\
         Reproduce       {reproduce}\n",
        replay.rule, replay.plan_sha256, replay.suite_sha256,
    ));

    // Quoted records and names come from files. None may drive a terminal.
    displayed(&out)
}

fn section(title: &str, replay: &Replay, finding: &Finding) -> String {
    let count =
        |test: fn(&Judgment) -> bool| finding.judgments.values().filter(|j| test(j)).count();
    let outcome = finding.outcome();
    let matched = count(|j| matches!(j, Judgment::Matched));

    let score = match outcome {
        Outcome::Passed => format!(" · {matched}/{}", replay.controls.len()),
        _ => String::new(),
    };

    let mut out = format!(
        "{title} · {}\n{outcome}{score}\n\
         Controls        {} planned · {matched} matched · {} wrong · {} unreadable · {} unfinished\n",
        diagnostic(&finding.program, 128),
        replay.controls.len(),
        count(|j| matches!(j, Judgment::Mismatch(_))),
        count(|j| matches!(j, Judgment::Rejected(_))),
        count(|j| matches!(j, Judgment::Incomplete(_) | Judgment::Unstarted(_))),
    );

    if let Some(observed) = replay.observations.get(&finding.program) {
        out.push_str(&attempts(observed, finding.decisive.as_deref()));
    }

    let Some(id) = &finding.decisive else {
        let ids: Vec<_> = finding.judgments.keys().map(|id| name(id)).collect();
        out.push_str(&format!(
            "Cases met       {}\nSource          SHA-256 {}\n",
            ids.join(", "),
            line(&finding.source_sha256)
        ));
        return out;
    };

    if let (Some(case), Some(judgment)) = (replay.controls.cases.get(id), finding.judgments.get(id))
    {
        let label = match outcome {
            Outcome::Failed => "Decisive case",
            _ => "Unfinished case",
        };

        out.push_str(&format!(
            "{label:<16}{} · {}\n",
            name(id),
            size(case.record.len())
        ));
        out.push_str(&example(case, judgment, &replay.controls.contract.format));
    }

    // A wrong state in one order can hide a different citation error in
    // another. Keep the decisive example first, then show each distinction.
    for (other, judgment) in &finding.judgments {
        if other == id || !matches!(judgment, Judgment::Mismatch(_) | Judgment::Rejected(_)) {
            continue;
        }

        out.push_str(&format!("Also not met    {}\n", name(other)));

        if let Judgment::Mismatch(differences) = judgment
            && let Some(first) = differences.first()
        {
            out.push_str(&difference(first));
        }
    }

    out.push_str(&format!(
        "Source          SHA-256 {}\n",
        line(&finding.source_sha256)
    ));
    out
}

/// A case on one line, whatever the file calls it.
fn name(case: &str) -> String {
    diagnostic(case, 128)
}

/// Any other text of the file, also on one line. Nobody writes this much for
/// a person to read, so an ordinary text is never cut.
fn line(text: &str) -> String {
    diagnostic(text, 64 * 1024)
}

fn attempts(observed: &Observed, decisive: Option<&str>) -> String {
    let mut out = String::new();

    if let Activity::Recorded(build, _) = &observed.build {
        out.push_str(&format!(
            "Build           {} · {}\n",
            diagnostic(&build.attempt, 128),
            observed.build.reason()
        ));

        if let Some(artifact) = &build.artifact_sha256 {
            out.push_str(&format!("Artifact        SHA-256 {artifact}\n"));
        }
    } else {
        out.push_str(&format!("Build           {}\n", observed.build.reason()));
    }

    let mut unstarted = Vec::new();

    for (id, activity) in &observed.runs {
        match activity {
            Activity::Recorded(run, _) if !run.clean() || Some(id.as_str()) == decisive => {
                let label = if run.clean() { "Trial" } else { "Incomplete" };
                out.push_str(&format!(
                    "{label:<16}{} · {} · {}\n",
                    name(id),
                    diagnostic(&run.attempt, 128),
                    activity.reason()
                ));
            }
            Activity::Unstarted(why) => unstarted.push((name(id), why)),
            _ => {}
        }
    }

    // A program stops once, so every remaining slot has the same cause.
    if let Some((_, cause)) = unstarted.first() {
        let ids: Vec<_> = unstarted.iter().map(|(id, _)| id.as_str()).collect();
        out.push_str(&format!("Unstarted       {} · {cause}\n", ids.join(", ")));
    }

    out
}

fn example(case: &Case, judgment: &Judgment, format: &Format) -> String {
    let mut out = format!("Why it matters  {}\n", line(&case.reason));

    for (i, Object(q)) in case.exercises.iter().enumerate() {
        let label = if i == 0 { "Approved text" } else { "" };
        out.push_str(&format!(
            "{label:<16}{} · \"{}\"\n",
            line(&q.plan),
            line(&q.quote)
        ));
    }

    if let Judgment::Unstarted(why) = judgment {
        out.push_str(&format!("No dispatch     {why}\n"));
        return out;
    }

    match format {
        Format::SharedV1 { .. } => {
            out.push_str(&format!("Record          {}\n", line(&case.input)));
        }
        Format::QuantitiesV1 => out.push_str(&record(&case.input)),
    }

    match judgment {
        Judgment::Matched | Judgment::Unstarted(_) => {}
        Judgment::Rejected(problem) => {
            out.push_str(&format!("Output refused  {}\n", line(problem)));
        }
        Judgment::Incomplete(problem) => {
            out.push_str(&format!("No answer       {}\n", line(problem)));
        }
        Judgment::Mismatch(differences) => {
            if let Some(d) = differences.first() {
                out.push_str(&difference(d));
            }

            if differences.len() > 1 {
                let rest = differences.len() - 1;
                out.push_str(&format!("                and {rest} more in this case\n"));
            }
        }
    }

    out
}

fn record(input: &str) -> String {
    let rows = serde_json::from_str::<Rows>(input).map(|r| r.observations);
    rows.unwrap_or_default()
        .iter()
        .enumerate()
        .map(|(i, row)| {
            let label = if i == 0 { "Record" } else { "" };
            format!("{label:<16}{}\n", line(row.get()))
        })
        .collect()
}

fn difference(d: &Difference) -> String {
    format!(
        "Required check  {}\nExpected        {}\nObserved        {}\n",
        line(&d.check),
        answer(&d.expected),
        answer(&d.observed)
    )
}

fn answer(answer: &Answer) -> String {
    let cited: Vec<_> = answer.observations.iter().map(|id| line(id)).collect();
    let mut out = format!("{} · cites {}", answer.state, cited.join(" "));

    if cited.is_empty() {
        out = format!("{} · cites nothing", answer.state);
    }

    for (name, amount) in &answer.quantities {
        let (name, unit) = (line(name), line(&amount.unit));
        out.push_str(&format!(" · {name} {} {unit}", amount.value));
    }

    out
}

fn size(observations: usize) -> String {
    match observations {
        1 => "1 observation".into(),
        n => format!("{n} observations"),
    }
}
