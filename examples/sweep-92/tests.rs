//! Review files are assertions only. Neither investigation nor replay loads them.

mod paths;
mod replay;

use std::collections::BTreeMap;

use serde_json::{Value, json};

use super::super::selection;
use super::controls::{self, Kit, read};
use super::{Cap, Error, LAUNCHES, Measurement, archive, investigate, measure};

fn expected(name: &str) -> Value {
    serde_json::from_str(&read(&format!("review/{name}.json")).unwrap()).unwrap()
}

#[test]
fn reconstruct_the_public_request_and_all_twenty_pairs() {
    let kit = Kit::load().unwrap();
    let archive = kit.plan.archive;
    let request = archive.request().unwrap();
    let public: Value = serde_json::from_str(&read("public/worker-request.json").unwrap()).unwrap();
    assert_eq!(request, public);

    let expected = expected("archive-expected");
    let pairs = read("review/archive-pairs.csv").unwrap();
    let mut rows = pairs.lines().skip(1);
    assert_eq!(
        archive.trials.lines().count() - 1,
        expected["rows_seen"].as_u64().unwrap() as usize
    );

    for (name, total) in [("tree", 920346624), ("wide", 823738368)] {
        let rounds = archive::pairs(&archive.trials, name, total).unwrap();
        let stats = &expected["fixtures"][name];
        assert_eq!(stats["pairs"], rounds.len());
        assert_eq!(stats["unique_bytes"], total);
        assert_eq!(
            stats["min_gap_cpu_us"],
            rounds.iter().map(archive::Pair::gap).min().unwrap()
        );
        assert_eq!(
            stats["max_gap_cpu_us"],
            rounds.iter().map(archive::Pair::gap).max().unwrap()
        );

        for (i, pair) in rounds.iter().enumerate() {
            let values = archived_values(pair, total);
            assert_eq!(
                rows.next().unwrap(),
                format!("{name},summary,{},{values}", i + 1)
            );
        }
    }

    assert!(rows.next().is_none());
}

fn archived_values(pair: &archive::Pair, total: u64) -> String {
    let (s, g) = (&pair.sweep, &pair.gdu);
    let first = if s.line < g.line { "sweep" } else { "gdu" };
    let fields = [
        s.line as i64,
        s.user,
        s.system,
        s.wall,
        s.cpu(),
        total as i64,
        g.line as i64,
        g.user,
        g.system,
        g.wall,
        g.cpu(),
        total as i64,
        pair.gap(),
        s.user - g.user,
        s.system - g.system,
        s.wall - g.wall,
    ];
    let values = fields.map(|n| n.to_string()).join(",");
    format!("{first},{values}")
}

#[test]
fn reject_wrong_archive_membership_order_status_totals_and_identity() {
    let mut archive = Kit::load().unwrap().plan.archive;
    let original = "tree\tsummary\ttrial\t1\t1\tsweep\tok";

    for replacement in [
        "tree\tsummary\ttrial\t2\t1\tsweep\tok",
        "tree\tsummary\ttrial\t1\t2\tsweep\tok",
        "tree\tsummary\ttrial\t1\t1\tgdu\tok",
        "tree\tsummary\ttrial\t1\t1\tsweep\tfailed",
        "tree\tsummary\twarmup\t1\t1\tsweep\tok",
    ] {
        let edited = archive.trials.replace(original, replacement);
        assert!(archive::pairs(&edited, "tree", 920346624).is_err());
    }

    assert!(archive::pairs(&archive.trials, "wide", 920346624).is_err());
    archive.metadata.push(' ');
    assert!(archive.request().is_err());
}

#[test]
fn all_blocks_match_joint_counts_exact_ratios_and_both_orders() {
    let kit = Kit::load().unwrap();
    let expected = read("review/blocks-expected.csv").unwrap();
    assert_eq!(expected.lines().count(), 27);

    for (i, row) in expected.lines().skip(1).enumerate() {
        let id = format!("t{:02}", i + 1);
        let block = kit.block(&id);
        let cap = Cap::parse(block.rows[0].split(',').nth(2).unwrap()).unwrap();
        let result = measure::evaluate(cap, &block, &kit.plan.schedule);
        let prefix = format!("{id},{},{},{},", cap.id(), block.rows.len(), result.label());
        assert!(row.starts_with(&prefix), "{id}: {result:?}");

        if let Measurement::Valid(scores) = result {
            let values = block_values(&scores);
            // The prose before the numeric columns can contain quoted commas.
            assert!(row.ends_with(&format!(",{values}")), "{id}: {values:?}");
        }
    }
}

fn block_values(scores: &measure::Scores) -> String {
    let mut values = scores.counts.map(|n| n.to_string()).to_vec();

    for stats in [&scores.all, &scores.stock_first, &scores.variant_first] {
        values.extend(stats.saved_us.map(|v| v.to_string()));
        values.extend(stats.wall_ratio.map(|v| v.to_string()));
        values.push(stats.label.into());
    }

    values.join(",")
}

#[test]
fn ownership_and_resource_failures_invalidate_even_a_warmup() {
    let kit = Kit::load().unwrap();

    for (column, value) in [
        (0, "real"),
        (1, "t02"),
        (2, "cap-25"),
        (3, "2"),
        (4, "trial"),
        (5, "1"),
        (6, "2"),
        (7, "variant"),
        (8, "fake-other"),
        (9, "tree"),
        (10, "1"),
        (11, "0"),
        (12, "1"),
        (13, "0"),
        (14, "0"),
        (15, "-1"),
        (16, "-1"),
        (17, "-1"),
        (18, "-1"),
    ] {
        let mut block = kit.block("t01");
        let mut fields = block.rows[0].split(',').collect::<Vec<_>>();
        fields[column] = value;
        block.rows[0] = fields.join(",");
        assert_eq!(
            measure::evaluate(Cap::Ten, &block, &kit.plan.schedule).label(),
            "invalid"
        );
    }
}

#[test]
fn actual_selector_scores_byte_forecasts_ties_and_no_split() {
    let kit = Kit::load().unwrap();
    let review = expected("selection-expected");

    for name in ["A", "B", "tie", "surprise"] {
        let (record, _) = kit.run(name, "t01", "t04").unwrap();
        let expected = &review["sets"][name];
        let scores: Vec<_> = record.choice.largest_groups.values().collect();
        assert_eq!(json!(scores), expected["largest_groups"]);
        assert_eq!(json!(record.choice.selected), expected["choose"]);
    }

    let same = BTreeMap::from([
        ("cap-10".into(), b"B".to_vec()),
        ("cap-25".into(), b"B".to_vec()),
    ]);
    let identical = BTreeMap::from([("one".into(), same.clone()), ("two".into(), same)]);
    assert_eq!(selection::choose(&identical).selected, None);
}

#[test]
fn unusable_proposals_never_reach_the_evaluator() {
    let kit = Kit::load().unwrap();

    let run = |reply: String| {
        investigate(
            kit.plan.clone(),
            |_| Ok(reply.clone()),
            |_| panic!("unexpected release"),
        )
    };

    for set in ["abstain", "duplicate"] {
        let (raw, found) = run(kit.reply(set).unwrap()).unwrap();
        assert_eq!(found.decision, "HOLD");
        assert_eq!(found.launch_equivalents, 0);
        assert!(raw.steps.is_empty());
    }

    let good = kit.reply("A").unwrap();

    for bad in [
        kit.reply("unknown").unwrap(),
        kit.reply("missing").unwrap(),
        good.replace("little", "short"),
        good.replace("cap-25", "cap-40"),
        good.replace("\"cap-25\":", "\"cap-25\":\"B\",\"cap-25\":"),
        good.replacen("\"rows\":", "\"abstain\":\"why\",\"rows\":", 1),
        r#"{"rows":[]}"#.into(),
        r#"{"abstain":" "}"#.into(),
    ] {
        assert!(run(bad).is_err());
    }
}

#[test]
fn only_the_frozen_choice_reaches_the_reader() {
    let kit = Kit::load().unwrap();
    let mut requests = Vec::new();
    let mut probes = Vec::new();
    let (raw, found) = investigate(
        kit.plan.clone(),
        |public| {
            requests.push(public.clone());
            kit.reply("A")
        },
        |cap| {
            probes.push(cap);
            Ok(kit.block(if cap == Cap::Ten { "t05" } else { "t04" }))
        },
    )
    .unwrap();

    assert_eq!(requests, [kit.plan.archive.request().unwrap()]);
    assert_eq!(probes, [Cap::Ten, Cap::TwentyFive]);
    assert!(raw.challenge.is_none());
    assert_eq!(
        found.contradicted_by,
        BTreeMap::from([
            ("both".into(), "cap-10".into()),
            ("little".into(), "cap-10".into())
        ])
    );
    let (changed, other) = kit.run("A", "t05", "t06").unwrap();
    assert_eq!(raw.choice, changed.choice);
    assert_eq!(raw.proposal, changed.proposal);
    assert_eq!(raw.steps[0], changed.steps[0]);
    assert_ne!(found.decision, other.decision);
    assert_eq!(
        kit.run("A", "t01", "t02").unwrap(),
        kit.run("A", "t01", "t04").unwrap()
    );
    assert_eq!(
        kit.run("B", "t01", "t04").unwrap(),
        kit.run("B", "t05", "t04").unwrap()
    );
}

#[test]
fn insufficient_launches_hold_before_the_next_complete_block() {
    let mut kit = Kit::load().unwrap();

    for remaining in [0, 25, 26, 51] {
        kit.plan.launches = remaining;
        let (record, result) = kit.run("A", "t03", "t04").unwrap();
        assert_eq!(result.decision, "HOLD");
        assert_eq!(record.steps.len(), remaining / LAUNCHES);
        assert_eq!(result.launch_equivalents, remaining / LAUNCHES * LAUNCHES);
    }

    kit.plan.launches = 53;
    assert!(matches!(kit.run("A", "t01", "t02"), Err(Error::Invalid(_))));
}
