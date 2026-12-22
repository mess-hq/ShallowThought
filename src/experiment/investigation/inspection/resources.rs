//! Worker elapsed time excludes the local checks and time between attempts.

use super::{Settled, WIDTH, count};
use crate::experiment::worker::Usage;

pub(super) fn summary(lines: &mut Vec<String>, attempts: &[Settled<'_>]) {
    let total = attempts.len();

    if total == 0 {
        lines.push("No worker attempts.".into());
        return;
    }

    // At most three observations, each as large as u64::MAX. Cached input
    // and reasoning output are subtotals, not additional tokens.
    let mut elapsed = 0_u128;
    let mut input = 0_u128;
    let mut output = 0_u128;
    let mut reported = 0;

    for Settled { done, .. } in attempts {
        elapsed += u128::from(done.elapsed_ms);

        if let Some(usage) = done.observation.usage
            && let (Some(i), Some(o)) = (usage.input_tokens, usage.output_tokens)
        {
            input += u128::from(i);
            output += u128::from(o);
            reported += 1;
        }
    }

    let work = format!(
        "{} · {}.{:03} s total",
        count(total, "worker attempt"),
        elapsed / 1000,
        elapsed % 1000
    );

    if reported == 0 {
        lines.push(format!(
            "{work} · Token usage unknown · Billed cost unknown"
        ));
        return;
    }

    lines.push(format!("{work} · Billed cost unknown"));
    let mut tokens = format!("Reported tokens  {input} input, {output} output");

    if reported < total {
        let coverage = format!("(usage reported for {reported} of {total} attempts)");

        if tokens.len() + coverage.len() < WIDTH {
            tokens.push(' ');
            tokens.push_str(&coverage);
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
    }
}
