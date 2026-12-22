use serde_json::json;

use super::super::{Cap, Error, LAUNCHES, Observation, Policy, Result, investigate};
use super::{Kit, controls, expected, read};

#[test]
fn all_nine_worlds_match_both_selected_and_fixed_orders() -> Result<()> {
    let kit = Kit::load()?;
    let expected_paths = read("review/paths-expected.csv")?;
    let mut expected = expected_paths.lines().skip(1);

    for [name, ten, twenty_five] in controls::cases()? {
        let fixed_ten = kit.run("cap-10", &ten, &twenty_five)?;
        let fixed_twenty_five = kit.run("cap-25", &ten, &twenty_five)?;
        assert!(fixed_ten.0.proposal.is_none() && fixed_twenty_five.0.proposal.is_none());

        for order in ["A", "B"] {
            let (record, finding) = kit.run(order, &ten, &twenty_five)?;
            let obs = &finding.observations;
            let first = &obs[0];
            let (second, label) = obs.get(1).map_or(("unused", "unknown"), checked);
            let left = obs
                .last()
                .unwrap()
                .survivors
                .first()
                .map_or("none", String::as_str);
            assert_eq!(record.steps.len(), obs.len());
            let line = format!(
                "{name},{order},{},{},{second},{label},{},{},{},{},{left},{},{},{},{}",
                first.cap.id(),
                first.measurement.label(),
                finding.decision,
                obs.len(),
                finding.launch_equivalents,
                first.survivors.join("+"),
                fixed_ten.1.decision,
                fixed_ten.0.steps.len(),
                fixed_twenty_five.1.decision,
                fixed_twenty_five.0.steps.len()
            );
            assert_eq!(Some(line.as_str()), expected.next());
        }
    }

    assert_eq!(expected.next(), None);
    Ok(())
}

fn checked(observation: &Observation) -> (&str, &str) {
    (observation.cap.id(), observation.measurement.label())
}

#[test]
fn stop_cases_preserve_prior_evidence_and_unknowns() -> Result<()> {
    let mut kit = Kit::load()?;
    let review = expected("stops-expected");
    let cases = [
        ("A", "t10", "", 52),
        ("A", "t12", "", 52),
        ("A", "t05", "t13", 52),
        ("B", "", "t19", 52),
        ("A", "t05", "t18", 52),
        ("A", "t03", "", 51),
        ("surprise", "t01", "", 52),
        ("A", "t05", "t04", 52),
    ];
    assert_eq!(review["cases"].as_array().unwrap().len(), cases.len());

    for (i, (order, ten, twenty_five, budget)) in cases.into_iter().enumerate() {
        kit.plan.launches = budget;
        let (raw, finding) = kit.run(order, ten, twenty_five)?;
        let expected = &review["cases"][i];
        assert_eq!(expected["decision"], finding.decision);
        assert_eq!(
            expected["survivors"],
            json!(finding.observations.last().unwrap().survivors)
        );
        assert_eq!(expected["first_block"], raw.steps[0].block.id);
        assert_eq!(
            expected["second_block"],
            json!(raw.steps.get(1).map(|s| &s.block.id))
        );
        assert_eq!(finding.launch_equivalents, raw.steps.len() * LAUNCHES);
    }

    Ok(())
}

#[test]
fn even_zero_survivors_cannot_spend_or_suppress_the_next_check() -> Result<()> {
    let kit = Kit::load()?;
    let proposal = kit.reply("surprise")?.replace("\"B\"", "\"P\"");
    let (_, finding) = investigate(
        kit.plan.clone(),
        |_| Ok(proposal.clone()),
        |cap| Ok(kit.block(if cap == Cap::Ten { "t03" } else { "t04" })),
    )?;
    assert!(finding.observations[0].survivors.is_empty());
    assert_eq!(finding.decision, "CONFIRM cap-25");
    Ok(())
}

#[test]
fn a_fresh_rival_only_answers_for_the_future() -> Result<()> {
    let kit = Kit::load()?;
    let review = expected("selection-expected");
    let (miss, direct) = kit.run("rival", "t03", "t04")?;
    assert!(miss.challenge.is_none());
    assert_eq!(direct.decision, "CONFIRM cap-25");
    assert_eq!(direct.scripted_replies, 1);

    for second in ["t04", "t06", "t02", "t13", "t18"] {
        let (record, found) = kit.run("rival", "t05", second)?;
        let (direct, _) = kit.run("A", "t05", second)?;
        assert_eq!(record.steps, direct.steps);
        let challenge = record.challenge.unwrap();
        assert_eq!(challenge.request["witness"], json!({"cap-10":"L"}));
        assert_eq!(challenge.request["unused"], json!(["cap-25"]));
        assert_eq!(found.observations[0].survivors, ["short"]);
        let actual = &found.observations[1];
        let expected = &review["after_A_L_challenge"][actual.measurement.label()];
        assert_eq!(expected["survivors"], json!(actual.survivors));
        assert_eq!(expected["action"], found.decision);
        assert_ne!(
            found.contradicted_by.get("rival").map(String::as_str),
            Some("cap-10")
        );
    }

    Ok(())
}

#[test]
fn an_invalid_challenge_cannot_release_another_block() -> Result<()> {
    let mut kit = Kit::load()?;
    kit.plan.policy = Policy::Challenge;
    let mut events = Vec::new();
    let result = investigate(
        kit.plan.clone(),
        |request| {
            if request.get("witness").is_some() {
                Ok(json!({"id":"rival","claim":"Retroactive","predictions":{"cap-10":"L","cap-25":"B"}}).to_string())
            } else {
                kit.reply("A")
            }
        },
        |cap| {
            events.push(cap);
            Ok(kit.block("t05"))
        },
    );
    assert!(matches!(result, Err(Error::Invalid(_))));
    assert_eq!(events, [Cap::Ten]);
    Ok(())
}

#[test]
fn one_screen_compares_four_fresh_runs_per_case() -> Result<()> {
    let root = tempfile::tempdir()?;
    let out = root.path().join("example");
    let text = controls::rehearse(&out)?;
    assert!(text.lines().count() <= 24 && text.lines().all(|line| line.chars().count() <= 80));
    assert!(text.contains("HOLD") && text.contains("SYNTHETIC"));
    assert!(text.contains("+102.30 ms") && text.contains("-31.55 ms"));
    assert!(text.contains("+7.61%") && text.contains("+2.02%"));
    assert!(text.contains("Confirm 25 µs independently"));
    assert!(text.contains("52 launch equivalents") && text.contains("0 provider calls"));

    assert!(text.contains("A spent one extra block"));

    for ((line, cost), replies) in text
        .lines()
        .rev()
        .skip(1)
        .take(4)
        .zip(["1", "2", "1", "2"])
        .zip(["0", "0", "9", "9"])
    {
        let columns = line.split_whitespace().collect::<Vec<_>>();
        assert_eq!(
            columns[columns.len() - 5..],
            [replies, "15", "5", "4", cost]
        );
    }

    let printed = text
        .lines()
        .find_map(|s| s.strip_prefix("w04/A SHA256  "))
        .unwrap();
    assert_eq!(printed.len(), 64);
    assert!(read("README.md")?.contains(printed));

    assert_eq!(
        std::fs::read_to_string(out.join("comparison.tsv"))?
            .lines()
            .count(),
        37
    );
    Ok(())
}

#[test]
fn rounding_cannot_hide_a_one_microsecond_miss() -> Result<()> {
    let kit = Kit::load()?;

    for (ten, twenty_five, order, witness) in [
        ("t07", "", "A", "wall +5.00%"),
        ("t03", "t08", "B", "CPU saved 19.9990 ms"),
        ("t09", "t04", "A", "wall >5.00%"),
    ] {
        let (raw, decision) = kit.run(order, ten, twenty_five)?;
        let screen = super::super::screen::report(&raw, &decision)?;
        assert!(screen.contains(witness), "{screen}");
    }

    Ok(())
}
