//! One timeline for the attached client and the verified copy. Only a
//! frozen selection consumes a check. Asking for a rival consumes none.

use super::super::evidence::{Choice, Observation, Selection};
use super::{
    Attempt, Failure, Finding, History, QUESTION, Settled, Stage, WIDTH, count, difference,
    excerpt, summary,
};
use crate::experiment::evaluate::Verdict;

impl Finding {
    pub(in crate::experiment) fn adaptive_status(&self) -> Vec<String> {
        let mut lines = self.decision_path();
        lines.push(format!("Correctness  {}", self.summary()));

        if let Some(stopped) = &self.incomplete {
            lines.push(format!(
                "Research     INCOMPLETE · {} · {}",
                stopped.stage.name(),
                stopped.reason.for_stage(stopped.stage)
            ));
        }

        let listed = |items: &[String]| {
            if items.is_empty() {
                "none".into()
            } else {
                items.join(", ")
            }
        };

        lines.push(format!("Still fits   {}", listed(&self.survivors)));

        if let [id] = self.survivors.as_slice()
            && let Some(claim) = self
                .proposals()
                .flat_map(|p| &p.explanations)
                .find(|e| e.id == *id)
        {
            lines.push(format!("Worker claim {:?}", claim.explanation));
        }

        lines.push(format!("Unchecked    {}", listed(&self.unchecked)));
        lines.push(format!("Scope        {}", self.scope));
        lines
    }

    fn decision_path(&self) -> Vec<String> {
        let mut lines = Vec::new();
        let mut rows = self.observations.iter();
        let mut position = 1;

        if let Some(first) = rows.next() {
            lines.push(checked(position, first, None));
        }

        for choice in &self.decisions {
            if let Some(direction) = &choice.direction {
                let parent = direction.citations.last().map_or("", |c| c.probe.as_str());
                lines.push(format!(
                    "Director    After {}, proposed {}.",
                    summary::label(position, parent),
                    direction.action.label()
                ));
                lines.push(format!("  > \"{}\"", excerpt(&direction.reason, WIDTH - 7)));
            }

            if let Some(proposal) = &choice.proposal {
                let description = match proposal.explanations.as_slice() {
                    [] => format!("Abstained. \"{}\"", excerpt(&proposal.abstention, 52)),
                    [rival] => format!(
                        "Proposed {} against frozen {}.",
                        excerpt(&rival.id, 16),
                        excerpt(choice.incumbent.as_deref().unwrap_or_default(), 16)
                    ),
                    claims => format!("Predicted {} competing rows.", claims.len()),
                };

                lines.push(format!("Worker      {description}"));
            }

            if let Some(selected) = &choice.selection {
                position += 1;
                lines.push(selected_by_owner(position, choice, selected));

                if let Some(row) = rows.next() {
                    lines.push(checked(position, row, Some(selected)));
                } else {
                    lines.push(
                        "Owner       No checked result yet. These predictions remain untested."
                            .into(),
                    );
                }
            }
        }

        lines
    }
}

pub(super) fn lines(
    history: &History<'_>,
    result: Verdict,
    failure: Option<&Failure>,
    attempts: &[Settled<'_>],
    turns: &[Attempt],
    calls: usize,
) -> Vec<String> {
    let finding = history.finding;
    let mut lines = vec![
        excerpt(&finding.question, QUESTION),
        summary::candidate(finding),
        summary::research(finding, attempts),
        "Evidence    VERIFIED     Saved files checked. No code executed.".into(),
    ];

    if let Some(error) = failure {
        let reason = excerpt(&summary::blocking_reason(error), 40);
        lines.push(format!(
            "Result      {} · No replay. {reason}",
            super::super::render::verdict(result)
        ));
    } else if finding.incomplete.is_some() {
        lines.push("Replay      AVAILABLE    Only the verified checks would repeat.".into());
    }

    lines.extend(finding.decision_path());
    let survivors = history.survivors();

    let consistent = match survivors.as_slice() {
        [] if finding.contradicted_by.is_empty() => "No predictions tested.".into(),
        [] => "No tested explanation still fits.".into(),
        [id] => format!(
            "{} ({} tested)",
            excerpt(id, 39),
            count(history.hypotheses[id].tests, "prediction")
        ),
        _ => excerpt(&survivors.join(", "), WIDTH - 14),
    };

    lines.push(format!("Still fits  {consistent}"));

    if lines.len() < 19
        && let [id] = survivors.as_slice()
        && let Some(claim) = history.hypotheses[id].claim
    {
        lines.push(format!("Worker  \"{}\"", excerpt(claim, WIDTH - 11)));
    }

    let remaining = if finding.unchecked.is_empty() {
        "none".to_owned()
    } else {
        excerpt(&finding.unchecked.join(", "), 64)
    };

    lines.push(format!("Unchecked   {remaining}"));
    lines.push("Root cause unconfirmed. Only later checks test worker predictions.".into());
    lines.extend(costs(turns, calls));
    lines
}

pub(in crate::experiment) fn costs(turns: &[Attempt], calls: usize) -> [String; 2] {
    let directors = turns
        .iter()
        .filter(|t| t.request.stage() == Stage::Direct)
        .count();
    let workers = turns.len() - directors;
    let work = turns
        .iter()
        .filter_map(|t| t.completion.as_ref())
        .map(|done| (done.elapsed_ms, done.observation.usage));
    let super::resources::Totals {
        elapsed,
        input,
        output,
        reported,
    } = super::resources::totals(work);

    let usage = if reported == 0 {
        "Token usage unknown".into()
    } else {
        format!(
            "Tokens {reported}/{}  {input} in, {output} out",
            turns.len()
        )
    };

    let cost = format!("{usage} · Billed cost unknown");
    let attempts = format!("Attempts    {workers} worker · {directors} director · {calls} local");

    if cost.chars().count() > WIDTH {
        let compact = format!(
            "{input} in, {output} out ({reported}/{}) · Billed cost unknown",
            turns.len()
        );
        return [format!("{attempts} · {elapsed} ms provider"), compact];
    }

    [format!("{attempts} · {elapsed} ms provider"), cost]
}

fn selected_by_owner(position: usize, choice: &Choice, selected: &Selection) -> String {
    let probe = summary::label(position, &selected.probe);
    let total = selected.predictions.len();
    let separating = choice
        .largest_groups
        .values()
        .filter(|&&n| n < total)
        .count();

    if separating == 1 {
        return format!("Owner       Only {probe} separates the {total} rows.");
    }

    let best = choice.largest_groups.values().min();
    let tied = choice
        .largest_groups
        .values()
        .filter(|n| Some(*n) == best)
        .count();

    let rule = if tied > 1 {
        "lowest ID broke the tie"
    } else {
        "smallest worst group"
    };

    format!("Owner       Chose {probe} by minimax ({rule}).")
}

fn checked(position: usize, row: &Observation, selected: Option<&Selection>) -> String {
    let probe = summary::label(position, &row.probe);
    let matched = row.actual == row.expected;

    if row.input != row.after {
        return format!("Owner       {probe} changed the input. No predictions tested.");
    }

    let Some(selection) = selected else {
        return if matched {
            format!("Owner       {probe} matched the reference.")
        } else {
            format!("Owner       {probe} failed the original check.")
        };
    };

    let rejected: Vec<_> = selection
        .predictions
        .iter()
        .filter(|(_, p)| **p != row.actual)
        .collect();
    let left = selection.predictions.len() - rejected.len();
    let outcome = if matched { "matched" } else { "differed" };

    let witness = match rejected.as_slice() {
        [(id, predicted)] => {
            let offset = difference(predicted, &row.actual).unwrap_or_default();

            let witness = match row.actual.get(offset) {
                Some(byte) if row.actual.len() == offset + 1 => format!("Last byte {byte}"),
                Some(byte) => format!("Byte {offset} ({byte})"),
                None => format!("End at byte {offset}"),
            };

            format!("{witness} ruled out {}", excerpt(id, 16))
        }
        many => format!("{} ruled out", count(many.len(), "row")),
    };

    let fit = if left == 1 { "fits" } else { "fit" };
    let text = format!("Owner       {probe} {outcome}. {witness}. {left} still {fit}.");

    if text.chars().count() > WIDTH {
        return excerpt(
            &format!("Owner       {probe} {outcome}. {witness}."),
            WIDTH - 1,
        );
    }

    text
}

pub(super) fn details(lines: &mut Vec<String>, finding: &Finding, turns: &[Attempt]) {
    lines.push("\nDecisions in order".into());

    for (index, turn) in turns.iter().enumerate() {
        lines.push(turn.describe());
        let Some(decision) = finding.decisions.get(index) else {
            continue;
        };

        if let Some(direction) = &decision.direction {
            lines.push(format!(
                "  Director proposed {}. Reason {:?}",
                direction.action.label(),
                direction.reason
            ));

            for citation in &direction.citations {
                lines.push(format!("    Director cited {}", citation.describe()));
            }
        }

        if let Some(proposal) = &decision.proposal {
            for citation in proposal.citations() {
                lines.push(format!("    Worker cited {}", citation.describe()));
            }

            for row in &proposal.explanations {
                lines.push(format!(
                    "    Worker predicted {} on {} unused inputs.",
                    row.id,
                    row.prediction_count()
                ));
            }
        }

        if let Some(selection) = &decision.selection {
            lines.push(format!(
                "  Owner selected {} after {} by minimax-v1.",
                selection.probe, selection.parent
            ));
        }
    }
}
