//! Worker elapsed time excludes the local checks and time between attempts.

use super::super::research::Attempt;
use super::count;
use crate::experiment::worker::Usage;

pub(super) fn summary(lines: &mut Vec<String>, attempts: &[Attempt]) {
    let total = attempts.len();

    if total == 0 {
        lines.push("No worker attempts.".into());
        return;
    }

    // At most three observations, each as large as u64::MAX. Cached input
    // and reasoning output are subtotals, not additional tokens.
    let mut elapsed = 0_u128;
    let mut timed = 0;
    let mut input = 0_u128;
    let mut output = 0_u128;
    let mut reported = 0;

    for done in attempts.iter().filter_map(|a| a.completion.as_ref()) {
        elapsed += u128::from(done.elapsed_ms);
        timed += 1;

        if let Some(usage) = done.observation.usage
            && let (Some(i), Some(o)) = (usage.input_tokens, usage.output_tokens)
        {
            input += u128::from(i);
            output += u128::from(o);
            reported += 1;
        }
    }

    let mut time = format!("{}.{:03} s", elapsed / 1000, elapsed % 1000);

    if timed == 0 {
        time = "time unknown".into();
    } else if timed != total {
        time.push_str(&format!(" for {timed} of {total} attempts"));
    } else {
        time.push_str(" total");
    }

    let attempts = count(total, "worker attempt");

    if reported == 0 {
        lines.push(format!(
            "{attempts} · {time} · Token usage unknown · Billed cost unknown"
        ));
        return;
    }

    lines.push(format!("{attempts} · {time} · Billed cost unknown"));
    let mut tokens = format!("Reported tokens  {input} input, {output} output");

    if reported < total {
        let coverage = format!("(usage reported for {reported} of {total} attempts)");
        tokens.push(if tokens.len() + coverage.len() < 80 {
            ' '
        } else {
            '\n'
        });
        tokens.push_str(&coverage);
    }

    lines.push(tokens);
}

pub(super) fn details(lines: &mut Vec<String>, attempts: &[Attempt]) {
    if attempts.is_empty() {
        return;
    }

    lines.push("\nWorker attempts".into());

    for attempt in attempts {
        let stage = attempt.request.stage().name();
        let Some(done) = &attempt.completion else {
            lines.push(format!("  {stage}  No completion. Time and usage unknown."));
            continue;
        };
        let observed = done
            .observation
            .observed_model
            .as_deref()
            .unwrap_or("unknown");
        lines.push(format!(
            "  {stage}  {} ({} ms, {})",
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
