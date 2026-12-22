//! Display only verified findings. Convert to decimal units after scoring.

use super::{
    Error::Invalid,
    Finding, Observation, Record, Result,
    controls::{ORDERS, Totals},
    measure::Measurement,
};

pub(super) fn report(record: &Record, finding: &Finding) -> Result<String> {
    let facts = &record.public["prior_evidence"]["observations"];

    let gap = |i: usize| {
        facts[i]["median_gap_cpu_us"]
            .as_i64()
            .map(|us| us as f64 / 1000.)
            .ok_or(Invalid("archive median"))
    };

    let mut screen = format!(
        "ARCHIVE  HOLD · Neither shorter poll was measured\n\
         Linux arm64 · Sweep 442d473 minus gdu v6.0.0 · 10 pairs each · totals match\n\
         Median CPU gap   tree {:+.2} ms   wide {:+.2} ms   Polling cost unknown.\n\
         Compare with 50 µs on tree next. 0 cap observations · 0 launches\n\n",
        gap(0)?,
        gap(1)?
    );

    let decision = match finding.decision.strip_prefix("CONFIRM cap-") {
        Some(cap) => format!("Confirm {cap} µs independently"),
        None => format!("{} · {}", finding.decision, finding.reason),
    };

    screen.push_str(&format!(
        "SYNTHETIC  {decision}\n\
         Goal   Save ≥20 ms CPU vs 50 µs with ≤5% extra wall time on tree\n"
    ));

    if let Some(cap) = record.choice.selected
        && record.proposal.is_some()
    {
        let groups = &record.choice.largest_groups;
        screen.push_str(&format!(
            "First   {} · Largest forecast group {} vs {} for {}\n",
            cap.id(),
            groups[cap.id()],
            groups[cap.other().id()],
            cap.other().id()
        ));
    }

    for (i, observation) in finding.observations.iter().enumerate() {
        if i == 1 {
            screen.push_str(&format!(
                "         A full block remains. Check {} automatically.\n",
                observation.cap.id()
            ));
        }

        screen.push_str(&detail(observation));
    }

    if !finding.contradicted_by.is_empty() {
        let failures: Vec<_> = finding
            .contradicted_by
            .iter()
            .map(|(id, cap)| format!("'{id}' at {cap}"))
            .collect();
        screen.push_str(&format!("First contradicted   {}\n", failures.join(", ")));
    }

    let remaining = finding
        .observations
        .last()
        .map(|obs| obs.survivors.join(", "))
        .unwrap_or_default();

    if record.proposal.is_some() && !finding.observations.is_empty() {
        let remaining = if remaining.is_empty() {
            "none"
        } else {
            &remaining
        };

        screen.push_str(&format!(
            "Still fits   {remaining} · Time spent polling remains unknown.\n"
        ));
    }

    if let [only] = finding.observations.as_slice() {
        screen.push_str(&format!("{} remains unknown.\n", only.cap.other().id()));
    }

    screen.push_str(&format!(
        "Simulated blocks {}/2 · {} launch equivalents · Scripted replies {}\n\
         0 scanner launches · 0 provider calls · Offline record checked\n",
        record.steps.len(),
        finding.launch_equivalents,
        finding.scripted_replies
    ));
    Ok(screen)
}

fn detail(observation: &Observation) -> String {
    let name = observation.cap.id();

    let scores = match &observation.measurement {
        Measurement::Valid(scores) => scores,
        Measurement::Invalid(reason) => return format!("{name}   Invalid · {reason}\n"),
    };

    let [p, l, b] = scores.counts;

    let evidence = match scores.category {
        "P" => format!("{p}/12 pass both"),
        "L" => format!("{l}/12 too slow"),
        "B" => format!("{b}/12 below CPU target"),
        _ => format!("mixed P{p} L{l} B{b}"),
    };

    let median = &scores.all;
    let ms = median.saved_us[1].display_value() / 1000.;
    let mut cpu = format!("{ms:.2}");
    let mut wall = format!("{:+.2}", (median.wall_ratio[1].display_value() - 1.) * 100.);

    // A one-microsecond miss must not look like an exact pass.
    if cpu == "20.00" && median.label == "B" {
        cpu = format!("{ms:.4}");
    }

    if wall == "+5.00" && median.label == "L" {
        wall = ">5.00".into();
    }

    format!("{name}   Medians   CPU saved {cpu} ms   wall {wall}%   {evidence}\n")
}

pub(super) fn line(name: &str, order: &str, finding: &Finding) -> String {
    let step = |i| {
        finding.observations.get(i).map_or_else(
            || "unknown".to_string(),
            |o: &Observation| format!("{} {}", o.cap.id(), o.measurement.label()),
        )
    };

    format!(
        "{name}\t{order}\t{}\t{}\t{}\t{}\t{}\n",
        step(0),
        step(1),
        finding.decision,
        finding.observations.len(),
        finding.launch_equivalents
    )
}

pub(super) fn comparison(totals: &[Totals; 4]) -> String {
    let mut text =
        String::from("\n9 SYNTHETIC CASES     replies   blocks   confirm   keep 50   w04 blocks\n");

    for (order, total) in ORDERS.into_iter().zip(totals) {
        let label = match order {
            "cap-10" => "Fixed 10 first",
            "cap-25" => "Fixed 25 first",
            _ => order,
        };

        text.push_str(&format!(
            "{label:<20} {:>8} {:>8} {:>9} {:>9} {:>12}\n",
            total.replies, total.blocks, total.confirmations, total.keep, total.w04_blocks
        ));
    }

    if totals[0].w04_blocks == totals[3].w04_blocks + 1 {
        text.push_str("In w04, A spent one extra block compared with trying 25 µs first.\n");
    }

    text
}
