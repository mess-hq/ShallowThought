//! Worker elapsed time excludes the local checks and time between attempts.

use super::super::synthesis::Checkpoint;
use super::{HEIGHT, Settled, WIDTH, count};
use crate::experiment::worker::Usage;

pub(super) struct Totals {
    pub elapsed: u128,
    pub input: u128,
    pub output: u128,
    pub reported: usize,
}

pub(super) fn totals(work: impl Iterator<Item = (u64, Option<Usage>)>) -> Totals {
    // At most four observations, each as large as u64::MAX. Cached input
    // and reasoning output are subtotals, not additional tokens.
    let mut elapsed = 0_u128;
    let mut input = 0_u128;
    let mut output = 0_u128;
    let mut reported = 0;

    for (ms, usage) in work {
        elapsed += u128::from(ms);

        if let Some(usage) = usage
            && let (Some(i), Some(o)) = (usage.input_tokens, usage.output_tokens)
        {
            input += u128::from(i);
            output += u128::from(o);
            reported += 1;
        }
    }

    Totals {
        elapsed,
        input,
        output,
        reported,
    }
}

pub(super) fn summary(
    lines: &mut Vec<String>,
    attempts: &[Settled<'_>],
    synthesis: Option<&Checkpoint>,
) {
    let extra = synthesis
        .and_then(|s| s.attempt())
        .and_then(|a| a.completion.as_ref());
    let total = attempts.len() + usize::from(extra.is_some());

    if total == 0 && synthesis.is_none() {
        lines.push("No worker attempts.".into());
        return;
    }

    let work = attempts
        .iter()
        .map(|a| (a.done.elapsed_ms, a.done.observation.usage))
        .chain(extra.map(|d| (d.elapsed_ms, d.observation.usage)));

    let Totals {
        elapsed,
        input,
        output,
        reported,
    } = totals(work);

    let time = format!("{}.{:03} s total", elapsed / 1000, elapsed % 1000);

    let work = if synthesis.is_some() {
        let research = count(attempts.len(), "research attempt");
        let synthesis = count(usize::from(extra.is_some()), "synthesis attempt");
        format!("{research} · {synthesis} · {time}")
    } else {
        format!("{} · {time}", count(total, "worker attempt"))
    };

    if reported == 0 {
        if synthesis.is_some() {
            lines.push(work);
            lines.push("Token usage unknown · Billed cost unknown".into());
        } else {
            lines.push(format!(
                "{work} · Token usage unknown · Billed cost unknown"
            ));
        }

        return;
    }

    let cost = format!("{work} · Billed cost unknown");

    if cost.chars().count() > WIDTH && synthesis.is_some() {
        lines.push(format!(
            "{} research + {} synthesis · {time} · Billed cost unknown",
            attempts.len(),
            usize::from(extra.is_some())
        ));
    } else {
        lines.push(cost);
    }

    let mut tokens = format!("Reported tokens  {input} input, {output} output");

    if reported < total {
        let coverage = format!("(usage reported for {reported} of {total} attempts)");

        if tokens.len() + coverage.len() < WIDTH {
            tokens.push(' ');
            tokens.push_str(&coverage);
        } else if lines.iter().filter(|line| !line.is_empty()).count() + 3 > HEIGHT {
            // Leave one row for the hint even when there are no spare
            // blanks. Four attempts give at most two 20-digit totals.
            tokens =
                format!("Tokens ({reported} of {total} attempts) {input} input, {output} output");
        } else {
            lines.push(tokens);
            tokens = coverage;
        }
    }

    lines.push(tokens);
}

pub(super) fn details(lines: &mut Vec<String>, attempts: &[Settled<'_>]) {
    if attempts.is_empty() {
        return;
    }

    lines.push("\nWorker attempts".into());

    for Settled { stage, done } in attempts {
        let observed = done
            .observation
            .observed_model
            .as_deref()
            .unwrap_or("unknown");
        lines.push(format!(
            "  {}  {} ({} ms, {})",
            stage.name(),
            done.disposition.describe(),
            done.elapsed_ms,
            done.status
        ));
        lines.push(format!(
            "    Observed model {observed}. Usage {}",
            Usage::describe(done.observation.usage)
        ));

        if let Some(delivery) = done.delivery {
            lines.push(delivery.audit(&done.observation));
        }
    }
}
