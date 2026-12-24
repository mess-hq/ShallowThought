//! A synthetic late challenger. Commit the supplied times, usage and bytes
//! through the owner so the resulting copy must pass normal verification.

use super::*;
use crate::experiment::investigation::research::Disposition;
use crate::experiment::worker::{Launch, Provider, Usage};

const NAMES: [&str; 4] = ["incident", "r5", "r4", "r6"];
const REFERENCE: [u8; 4] = [10, 21, 30, 41];
const CANDIDATE: [u8; 4] = [11, 20, 30, 40];
const CLAIM: &str = "A hit promotes a resident only from the middle slot.";

fn freeze(f: &Fixture) -> (Store, Box<Launch>) {
    let root = f.root.path();
    let project = root.join("source");
    let campaign = project.join("choose.toml");
    let text = fs::read_to_string(&campaign)
        .unwrap()
        .replace("first = \"start\"", "first = \"incident\"");
    fs::write(campaign, text).unwrap();
    let path = project.join("contract.json");
    let mut contract = serde_json::from_slice::<Value>(&fs::read(&path).unwrap()).unwrap();

    for (i, row) in contract["cases"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .enumerate()
    {
        *row = json!({"name": NAMES[i], "input": [i], "expected": [REFERENCE[i]]});
    }

    fs::write(path, contract.to_string()).unwrap();
    let project = project.join("tho.toml");
    let operator = root.join("operator.toml");
    let selected = Selected::Explicit(operator.clone());
    let preview = definition::preview(Some(project.clone()), &selected, "choose", true).unwrap();
    let plan: Value = serde_json::from_str(&preview).unwrap();
    let id = plan["plan_id"].as_str().unwrap();
    let launch = definition::launch(&selected, Provider::Codex).unwrap();
    let source = Source::Named {
        project,
        campaign: "choose".into(),
        environment: Some(operator),
        launch: Some(launch.clone()),
        approve_plan: Some(id.into()),
    };
    let run = format!("run-{}", "a".repeat(32));
    let store = Store::freeze(
        || source.resolve(root.as_os_str()),
        &f.out,
        "test",
        || Ok("test".into()),
        &AtomicBool::new(false),
        Some((&run, id, None)),
    )
    .unwrap()
    .open()
    .unwrap();
    (store, launch)
}

fn answer(turn: usize, parent: &Value) -> String {
    let rows: &[(&str, &[u8])] = match turn {
        0 => &[
            ("fifo", &[20, 31, 41]),
            ("minimum-key-eviction", &[21, 31, 41]),
            ("mru-eviction", &[22, 31, 41]),
        ],
        1 => &[("middle-hit-promotion", &[30, 40])],
        _ => &[("even-key-promotion", &[41])],
    };

    let citations: Vec<_> = (0..=turn)
        .map(|i| {
            json!({
                "probe": NAMES[i], "first_difference": (REFERENCE[i] != CANDIDATE[i]).then_some(0)
            })
        })
        .collect();
    let explanations: Vec<_> = rows
        .iter()
        .map(|(id, outputs)| {
            let predictions: Vec<_> = NAMES[turn + 1..]
                .iter()
                .zip(*outputs)
                .map(|(name, byte)| json!({"probe": name, "output": [byte]}))
                .collect();
            let explanation = if turn == 1 { CLAIM } else { "Another rule." };
            json!({"id":id, "explanation":explanation, "predictions":predictions})
        })
        .collect();

    json!({"parent":parent,"citations":citations,"abstention":"","explanations":explanations})
        .to_string()
}

fn synthetic(usage: [Option<Usage>; 3]) -> Fixture {
    let f = lab();
    let (mut store, launch) = freeze(&f);
    let version = store.begin(Step::Version).unwrap();
    store
        .complete(&version, Duration::ZERO, success("test"))
        .unwrap();

    for (i, mode) in evaluate::Evaluation::PROBES.into_iter().enumerate() {
        let (baseline, candidate) = mode.checks();

        for (step, byte) in [(baseline, REFERENCE[i]), (candidate, CANDIDATE[i])] {
            let attempt = store.begin(step).unwrap();
            let row = json!([{"name": NAMES[i], "actual": [byte], "after": [i]}]);
            store
                .complete(&attempt, Duration::ZERO, success(&row.to_string()))
                .unwrap();
        }

        if i == 3 {
            break;
        }

        let attempt = store.begin_research("fixture", &launch).unwrap();
        let response = answer(i, &json!(attempt.request)["history"]["parent"]);
        store
            .complete_research(
                &attempt,
                Duration::from_millis([30_311, 13_881, 13_986][i]),
                None,
                Status::Exit(0),
                worker::Observation {
                    usage: usage[i],
                    ..Default::default()
                },
                Disposition::check(response, &attempt.request),
            )
            .unwrap();
    }

    assert!(matches!(
        recovery::advance(&mut store, false).unwrap(),
        recovery::Next::Done(_)
    ));
    f.calls(&[]);
    f
}

#[test]
fn late_challenger_counts_only_its_two_tests_and_sums_reported_work() {
    let usage = [(12000, 1100), (8000, 711), (9355, 695)].map(|(input, output)| {
        Some(Usage {
            input_tokens: Some(input),
            output_tokens: Some(output),
            cached_input_tokens: Some(500),
            reasoning_output_tokens: Some(75),
            ..Default::default()
        })
    });
    let f = synthetic(usage);
    let summary = verify_as(&f.out, VerifyView::Summary).unwrap();
    let details = verify_as(&f.out, VerifyView::Details).unwrap();

    for expected in [
        "Only \"middle-hit-promotion\" still fits (2 predictions tested).",
        &format!("Worker claim\n  \"{CLAIM}\""),
        "5 explanations tested · 4 ruled out · 1 still fits",
        "3 worker attempts · 58.178 s total · Billed cost unknown",
        "29355 input, 2506 output",
    ] {
        assert!(summary.contains(expected), "{summary}");
        assert!(details.contains(expected));
    }

    for (id, probe) in [
        ("minimum-key-eviction", "r5"),
        ("mru-eviction", "r5"),
        ("fifo", "r4"),
        ("even-key-promotion", "r6"),
    ] {
        assert!(details.contains(&format!("{id}  ruled out by {probe}")));
    }

    let checks = details.split_once("Checks in order").unwrap().1;
    let (early, later) = checks.split_once("r4  Selected").unwrap();
    assert!(!early.contains("middle-hit-promotion"));
    assert_eq!(later.matches("middle-hit-promotion predicted").count(), 2);
}

#[test]
fn partial_totals_preserve_zero_and_can_exceed_u64() {
    let usage = Some(Usage {
        input_tokens: Some(0),
        output_tokens: Some(u64::MAX),
        ..Default::default()
    });
    let f = synthetic([usage, None, usage]);
    let summary = verify_as(&f.out, VerifyView::Summary).unwrap();
    assert!(summary.contains("0 input, 36893488147419103230 output"));
    assert!(summary.contains("usage reported for 2 of 3 attempts"));
    assert!(summary.lines().all(|line| line.chars().count() <= 80));
    assert!(summary.contains("Billed cost unknown"));
    assert!(
        verify_as(&f.out, VerifyView::Details)
            .unwrap()
            .contains("Usage unknown")
    );
}
