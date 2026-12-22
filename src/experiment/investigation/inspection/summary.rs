//! Keep the default view independent of terminal dimensions and the clock.

use super::super::evidence::Stop;
use super::super::render::verdict;
use super::super::research::{Attempt, Disposition};
use super::{
    Check, Failure, Finding, History, Hypothesis, count, excerpt, first_difference, preview,
    resources,
};
use crate::experiment::evaluate::Verdict;
use crate::experiment::process::Status;

pub(super) fn lines(
    history: &History<'_>,
    result: Verdict,
    failure: Option<&Failure>,
    attempts: &[Attempt],
) -> Vec<String> {
    let finding = history.finding;
    let mut lines = vec![excerpt(&finding.question, 78), String::new()];

    if let Some(error) = failure {
        let reason = blocking_reason(error);
        lines.push(format!("Result      {:<12} \"{reason}\"", verdict(result)));
    }

    lines.push(candidate(finding));
    lines.push(research(finding, attempts));
    lines.push("Evidence    VERIFIED     Saved files checked. No code executed.".into());

    if failure.is_some() {
        lines.push("Replay      REFUSED      The saved run is unresolved.".into());
    } else if finding.incomplete.is_some() {
        lines.push("Replay      AVAILABLE    Only the verified checks would repeat.".into());
    }

    lines.push(String::new());
    conclusion(&mut lines, history);
    lines.push("\nWhat changed the answer".into());

    for check in &history.checks {
        let mut label = excerpt(check.probe, 10);

        for text in change(check, finding) {
            lines.push(format!("  {label:<9} {text}"));
            label.clear();
        }
    }

    lines.push(String::new());
    coverage(&mut lines, history);
    lines.push(String::new());
    resources::summary(&mut lines, attempts);
    lines
}

// Tool diagnostics and reference samples can be large. Keep them in the
// detailed view so they cannot crowd the verdict off screen.
fn blocking_reason(error: &Failure) -> String {
    let reason = match error {
        Failure::Tool {
            step,
            status: Status::Io(_),
            ..
        } => format!("{step} failed (I/O error)"),
        Failure::Tool { step, status, .. } => format!("{step} failed ({status})"),
        Failure::Malformed(step, _) => format!("malformed {step} output"),
        Failure::Baseline(_) => "the reference failed its check".into(),
        Failure::Research(cause) => cause.clone(),
        Failure::Missing(_) => error.to_string(),
    };

    excerpt(&reason, 51)
}

fn candidate(finding: &Finding) -> String {
    let rows = &finding.observations;
    let mismatches = rows.iter().filter(|r| r.expected != r.actual).count();
    // A changed input rejects the candidate even when every output matched.
    let changed = rows.iter().any(|r| r.input != r.after);

    let observed = match (rows.len(), mismatches) {
        (0, _) => "No verified observations.".into(),
        (1, _) if changed => "The candidate changed the input.".into(),
        (1, 0) => "The observed output matched the reference.".into(),
        (1, _) => "The observed output differed from the reference.".into(),
        (_, 0) if changed => "An input changed. No observed output differed.".into(),
        (n, _) if changed => {
            format!("An input changed. {mismatches} of {n} observed outputs differed.")
        }
        (n, _) => format!("{mismatches} of {n} observed outputs differed from the reference."),
    };

    format!(
        "Candidate   {:<12} {observed}",
        verdict(finding.correctness)
    )
}

fn research(finding: &Finding, attempts: &[Attempt]) -> String {
    if let Some(stop) = finding.incomplete {
        return format!(
            "Research    INCOMPLETE   {}: {}.",
            stop.stage.name(),
            stop.reason
        );
    }

    if let Some(attempt) = attempts.last()
        && let Some(done) = &attempt.completion
        && matches!(
            done.disposition,
            Disposition::Cancelled | Disposition::Expired
        )
    {
        return format!(
            "Research    INCOMPLETE   {}: {}.",
            attempt.request.stage().name(),
            done.disposition.describe()
        );
    }

    let reason = match finding.stop_reason {
        Some(Stop::FirstMatch) => "NOT NEEDED   The first check matched the reference.",
        Some(Stop::Abstained) => "ABSTAINED    The worker declined to propose alternatives.",
        Some(Stop::MultipleSurvivors) => "COMPLETE     A challenge requires exactly one survivor.",
        Some(Stop::InputsExhausted) => "COMPLETE     No unused input remained.",
        Some(Stop::IncumbentSurvived) => {
            "COMPLETE     The original explanation survived the challenge."
        }
        Some(Stop::ReopenLimit) => "COMPLETE     The one permitted reopening was used.",
        Some(Stop::InsufficientExplanations) => {
            "COMPLETE     All tested explanations were ruled out."
        }
        Some(Stop::OneSurvivor) => "COMPLETE     One explanation remained after testing.",
        Some(Stop::Indistinguishable) => "COMPLETE     No unused input separates the survivors.",
        Some(Stop::ExperimentLimit) => "COMPLETE     The one permitted follow-up was used.",
        Some(Stop::InputMutated) => "STOPPED      Input changed. This check tested no predictions.",
        Some(Stop::RequestLimit) => "INCOMPLETE   The next request exceeded the byte limit.",
        Some(Stop::InvalidProposal | Stop::WorkerFailed) => {
            let stage = attempts
                .last()
                .map_or("worker", |a| a.request.stage().name());

            let cause = if finding.stop_reason == Some(Stop::InvalidProposal) {
                "invalid proposal"
            } else {
                "worker failed"
            };

            return format!("Research    INCOMPLETE   {stage}: {cause}.");
        }
        Some(Stop::InvalidEvidence) => "INCOMPLETE   A check failed to produce valid evidence.",
        Some(Stop::DeadlineExpired) => "INCOMPLETE   The investigation deadline expired.",
        Some(Stop::Cancelled) => "INCOMPLETE   The investigation was cancelled.",
        None => "INCOMPLETE   No final decision was recorded.",
    };

    format!("Research    {reason}")
}

fn conclusion(lines: &mut Vec<String>, history: &History<'_>) {
    match history.survivors().as_slice() {
        [] if history.finding.contradicted_by.is_empty() => {
            lines.push("No predictions were tested.".into());
        }
        [] => lines.push("No tested explanation still fits.".into()),
        &[id] => survivor(lines, id, &history.hypotheses[id]),
        ids => lines.push(format!(
            "{} explanations still fit: {}",
            ids.len(),
            tied_ids(ids)
        )),
    }
}

fn survivor(lines: &mut Vec<String>, id: &str, hypothesis: &Hypothesis<'_>) {
    let tests = count(hypothesis.tests, "prediction");

    if id.len() > 36 {
        lines.push(format!("Still fits  {id}\n  {tests} tested."));
    } else {
        lines.push(format!("Only \"{id}\" still fits ({tests} tested)."));
    }

    let Some(claim) = hypothesis.claim else {
        return;
    };
    let (preview, shortened) = preview(claim, 74);

    let label = if shortened {
        "Worker claim (excerpt, see --details for the full claim)"
    } else {
        "Worker claim"
    };

    lines.push(format!("{label}\n  \"{preview}\""));
}

fn tied_ids(ids: &[&str]) -> String {
    let mut names = String::new();

    for (i, &id) in ids.iter().enumerate() {
        if i > 0 && names.len() + id.len() > 32 {
            names.push_str(&format!(" ({} omitted)", ids.len() - i));
            break;
        }

        if i > 0 {
            names.push_str(", ");
        }

        names.push_str(&excerpt(id, 32));
    }

    names
}

fn change(check: &Check<'_>, finding: &Finding) -> Vec<String> {
    let Some(row) = check.row else {
        return vec!["No verified observation. Predictions remain untested.".into()];
    };

    if check.usable().is_none() {
        return vec!["The candidate changed the input. No predictions tested.".into()];
    }

    let mut lines = vec![];

    if check.selection.is_none()
        && let Some((offset, expected, actual)) = first_difference(&row.expected, &row.actual)
    {
        lines.push(format!(
            "At byte offset {offset} the candidate returned {actual}. Expected {expected}."
        ));
    }

    // Supplied predictions (v6) predate the first check, so it can rule
    // them out. Worker predictions can only be tested by a later check.
    if !check.predictions.is_empty() {
        lines.push(outcome(check, finding, row.actual == row.expected));
    } else if lines.is_empty() {
        lines.push("The candidate matched the reference.".into());
    }

    lines
}

fn outcome(check: &Check<'_>, finding: &Finding, matched: bool) -> String {
    let ruled_out: Vec<_> = finding
        .contradicted_by
        .iter()
        .filter(|(_, probe)| *probe == check.probe)
        .map(|(id, _)| id.as_str())
        .collect();
    let total = check.predictions.len();
    let remaining: Vec<_> = check
        .predictions
        .keys()
        .copied()
        .filter(|id| !ruled_out.contains(id))
        .collect();

    match (matched, ruled_out.as_slice(), remaining.as_slice()) {
        (true, [id], _) if id.len() <= 14 => {
            format!("The candidate matched the reference and ruled out {id}.")
        }
        (true, [id], _) => format!("Matched the reference, ruling out {}.", excerpt(id, 29)),
        (true, _, [id]) => format!("Matched the reference. Only {} still fit.", excerpt(id, 23)),
        (false, [id], [survivor]) if id.len() + survivor.len() <= 36 => {
            format!("Ruled out {id}. Only {survivor} still fit.")
        }
        (false, [id], [_]) => format!("Ruled out {}. One still fit.", excerpt(id, 36)),
        (false, _, [id]) => format!(
            "Only {} survived the test of {total} explanations.",
            excerpt(id, 23)
        ),
        _ => {
            let prefix = if matched {
                "Matched the reference. "
            } else {
                ""
            };

            format!(
                "{prefix}{} of {total} explanations ruled out.",
                ruled_out.len()
            )
        }
    }
}

fn coverage(lines: &mut Vec<String>, history: &History<'_>) {
    let tested = history.hypotheses.values().filter(|h| h.tests > 0).count();
    let untested = history.hypotheses.len() - tested;
    let ruled_out = history.finding.contradicted_by.len();
    let survivors = history.survivors().len();
    let verb = if survivors == 1 { "fits" } else { "fit" };
    let mut text = format!(
        "{} tested · {ruled_out} ruled out · {survivors} still {verb}",
        count(tested, "explanation")
    );

    if untested > 0 {
        text.push_str(&format!(" · {untested} untested"));
    }

    lines.push(text);
    lines.push(format!(
        "{} unchecked · Root cause unconfirmed",
        count(history.finding.unchecked.len(), "input")
    ));
}
