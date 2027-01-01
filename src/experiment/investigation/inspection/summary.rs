//! Keep the default view independent of terminal dimensions and the clock.

use super::super::evidence::Stop;
use super::super::render::verdict;
use super::super::research::Disposition;
use super::{
    Check, Failure, Finding, HEIGHT, History, Hypothesis, QUESTION, Settled, WIDTH, brief, count,
    excerpt, first_difference, preview, resources,
};
use crate::experiment::evaluate::Verdict;
use crate::experiment::process::Status;

// The timeline starts with an indented label. A sentence gets the rest.
const LABEL: usize = 10;
const SENTENCE: usize = WIDTH - LABEL - 3;

pub(super) fn lines(
    history: &History<'_>,
    result: Verdict,
    failure: Option<&Failure>,
    attempts: &[Settled<'_>],
    synthesis: Option<&brief::Brief<'_>>,
    worker: Option<String>,
) -> Vec<String> {
    let finding = history.finding;
    let mut lines = vec![excerpt(&finding.question, QUESTION)];
    lines.extend(worker);
    lines.push(String::new());

    if let Some(error) = failure {
        lines.push(fit(WIDTH, &blocking_reason(error), |reason| {
            format!("Result      {:<12} \"{reason}\"", verdict(result))
        }));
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
    let answer = synthesis.and_then(|b| b.answer());

    if let Some(reply) = answer {
        brief::interpretation(&mut lines, history, reply);
    } else {
        conclusion(&mut lines, history, true);

        if let Some(brief) = synthesis {
            lines.push(format!("Synthesis    {}", brief.checkpoint.description()));
        }
    }

    lines.push(String::new());
    lines.push("What changed the answer".into());

    // The incident is cited in the answer. Align the remaining probes
    // and leave room for the surviving claim's test count on the last row.
    let column = if answer.is_some() {
        history
            .checks
            .iter()
            .skip(1)
            .map(|c| c.probe.len())
            .fold(4, usize::max)
            .min(LABEL)
    } else {
        LABEL
    };

    for (index, check) in history
        .checks
        .iter()
        .enumerate()
        .skip(usize::from(answer.is_some()))
    {
        let mut name = label(index + 1, check.probe);
        let width = name.chars().count().max(column - 1);

        let final_check = answer.is_some() && index + 1 == history.checks.len();
        for text in change(check, finding, final_check) {
            lines.push(format!("  {name:<width$} {text}"));
            name.clear();
        }
    }

    if let Some(reply) = answer {
        conclusion(&mut lines, history, false);
        brief::suggestion(&mut lines, history, reply);
    }

    lines.push(String::new());
    coverage(&mut lines, history, answer.is_some());
    lines.push(String::new());
    resources::summary(&mut lines, attempts, synthesis.map(|b| b.checkpoint));

    // The caller adds one line. Give up blank lines before any content.
    while lines.len() >= HEIGHT
        && let Some(blank) = lines.iter().rposition(String::is_empty)
    {
        lines.remove(blank);
    }

    lines
}

// Shorten the one name in a sentence to the room its other words leave,
// with a column for the ellipsis. No character is wider than its bytes.
fn fit(room: usize, name: &str, sentence: impl Fn(&str) -> String) -> String {
    let words = sentence("").chars().count();
    sentence(&excerpt(name, room.saturating_sub(words + 1)))
}

// Long names can share their first letters. The position in the order of
// checks tells them apart and leads to the full name in the details.
pub(super) fn label(position: usize, probe: &str) -> String {
    if probe.len() <= LABEL {
        return probe.to_owned();
    }

    fit(LABEL, probe, |name| format!("#{position} {name}"))
}

// Tool diagnostics and reference samples can be large. Keep them in the
// detailed view so they cannot crowd the verdict off screen.
pub(super) fn blocking_reason(error: &Failure) -> String {
    match error {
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
    }
}

pub(super) fn candidate(finding: &Finding) -> String {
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

pub(super) fn research(finding: &Finding, attempts: &[Settled<'_>]) -> String {
    if let Some(stop) = finding.incomplete {
        return format!(
            "Research    INCOMPLETE   {}: {}.",
            stop.stage.name(),
            stop.reason.for_stage(stop.stage)
        );
    }

    if let Some(Settled { stage, done }) = attempts.last()
        && matches!(
            done.disposition,
            Disposition::Cancelled | Disposition::Expired
        )
    {
        return format!(
            "Research    INCOMPLETE   {}: {}.",
            stage.name(),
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
        Some(Stop::DirectorStopped) => "COMPLETE     The director stopped with work available.",
        Some(Stop::ProbeLimit) => "COMPLETE     All four permitted probes were checked.",
        Some(Stop::DirectorLimit) => "COMPLETE     Both director attempts were spent.",
        Some(Stop::WorkerLimit) => "COMPLETE     Both worker attempts were spent.",
        Some(Stop::InvalidDirection) => "INCOMPLETE   Invalid director reply.",
        Some(Stop::DirectorFailed) => "INCOMPLETE   The director attempt failed.",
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
            let stage = attempts.last().map_or("worker", |a| a.stage.name());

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

fn conclusion(lines: &mut Vec<String>, history: &History<'_>, show_claim: bool) {
    match history.survivors().as_slice() {
        [] if history.finding.contradicted_by.is_empty() => {
            lines.push("No predictions were tested.".into());
        }
        [] => lines.push("No tested explanation still fits.".into()),
        &[id] => survivor(lines, id, &history.hypotheses[id], show_claim),
        ids => lines.push(format!(
            "{} explanations still fit: {}",
            ids.len(),
            tied_ids(ids)
        )),
    }
}

fn survivor(lines: &mut Vec<String>, id: &str, hypothesis: &Hypothesis<'_>, show_claim: bool) {
    let tests = count(hypothesis.tests, "prediction");

    let sentence = format!("Only \"{id}\" still fits ({tests} tested).");

    if !show_claim
        && let Some(last) = lines.last_mut()
        && last.len() + sentence.len() < WIDTH
    {
        last.push(' ');
        last.push_str(&sentence);
        return;
    }

    if sentence.len() <= WIDTH {
        lines.push(sentence);
    } else {
        lines.push(format!("Still fits  {id}"));
        lines.push(format!("  {tests} tested."));
    }

    let Some(claim) = hypothesis.claim.filter(|_| show_claim) else {
        return;
    };
    // Two spaces, two quotes and an ellipsis surround the claim.
    let (preview, shortened) = preview(claim, WIDTH - 5);

    let label = if shortened {
        "Worker claim (excerpt, see --details for the full claim)"
    } else {
        "Worker claim"
    };

    lines.push(label.into());
    lines.push(format!("  \"{preview}\""));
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

fn change(check: &Check<'_>, finding: &Finding, final_check: bool) -> Vec<String> {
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
        lines.push(outcome(
            check,
            finding,
            row.actual == row.expected,
            final_check,
        ));
    } else if lines.is_empty() {
        lines.push("The candidate matched the reference.".into());
    }

    lines
}

fn outcome(check: &Check<'_>, finding: &Finding, matched: bool, final_check: bool) -> String {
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
        (true, [id], _) => {
            let full = format!("The candidate matched the reference and ruled out {id}.");

            if full.len() <= SENTENCE {
                return full;
            }

            fit(SENTENCE, id, |id| {
                format!("Matched the reference, ruling out {id}.")
            })
        }
        (true, _, [id]) => fit(SENTENCE, id, |id| {
            format!("Matched the reference. Only {id} still fit.")
        }),
        (false, [id], _) if final_check => fit(SENTENCE, id, |id| format!("Ruled out {id}.")),
        (false, [id], [survivor]) => {
            let full = format!("Ruled out {id}. Only {survivor} still fit.");

            if full.len() <= SENTENCE {
                return full;
            }

            fit(SENTENCE, id, |id| format!("Ruled out {id}. One still fit."))
        }
        (false, _, [id]) => fit(SENTENCE, id, |id| {
            format!("Only {id} survived the test of {total} explanations.")
        }),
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

fn coverage(lines: &mut Vec<String>, history: &History<'_>, concise: bool) {
    let tested = history.hypotheses.values().filter(|h| h.tests > 0).count();
    let untested = history.hypotheses.len() - tested;
    let ruled_out = history.finding.contradicted_by.len();
    let survivors = history.survivors().len();
    let verb = if survivors == 1 { "fits" } else { "fit" };

    if concise {
        lines.push(format!(
            "{} tested · {survivors} still {verb} · {} unchecked",
            count(tested, "explanation"),
            count(history.finding.unchecked.len(), "input")
        ));
        return;
    }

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
