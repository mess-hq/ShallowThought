//! Use the same local evaluator and worker protocol as challenge-v1.
//! A director can choose an action, but never the next input.

mod integrity;
mod lifecycle;

use super::*;

const PATH: &[&str] = &[
    "version",
    "original start",
    "narrow start",
    "research",
    "original left",
    "narrow left",
    "research",
    "original right",
    "narrow right",
    "research",
    "research",
    "original tail",
    "narrow tail",
];

fn direction(action: &str, probes: &[&str]) -> Value {
    json!({
        "parent": "PARENT", "action": action, "reason": "Check whether this distinction holds.",
        "citations": proposal(probes, &[])["citations"]
    })
}

pub(super) fn adaptive() -> Fixture {
    let f = lab();
    let root = f.root.path();
    let campaign = root.join("source/choose.toml");
    let text = fs::read_to_string(&campaign).unwrap();
    fs::write(campaign, text.replace("challenge-v1", "adaptive-v1")).unwrap();

    let script = CHALLENGE.replace(
        "propose|challenge|reopen|synthesis) ;;",
        r#"
    propose|rival) ;;
    direct)
        case "$input" in
            *'"remaining_director_attempts":1'*) stage=next ;;
        esac ;;
    "#,
    );
    fs::write(
        root.join("research-double"),
        format!("{DOUBLE_SETUP}{script}"),
    )
    .unwrap();

    for (stage, answer) in responses() {
        reply(&f, stage, &answer);
    }

    f
}

pub(super) fn responses() -> [(&'static str, Value); 4] {
    let observations = &["start", "left", "right"];
    [
        (
            "propose",
            proposal(
                &["start"],
                &[
                    ("first", &[20, 30, 40]),
                    ("also", &[20, 31, 40]),
                    ("other", &[21, 31, 40]),
                ],
            ),
        ),
        ("direct", direction("test_existing", &["start", "left"])),
        ("next", direction("ask_rival", observations)),
        ("rival", proposal(observations, &[("new", &[41])])),
    ]
}

fn finish_run(f: &Fixture) -> Value {
    let mut owner = f.serve("");
    let receipt = start(f);
    let id = receipt["run_id"].as_str().unwrap();
    let view = f.wait_state(id, "finished");
    owner.stop(f);
    let record = f.record();
    assert_eq!(record["version"], 11);
    assert_eq!(record["investigation"]["finding"], view["finding"]);
    assert_eq!(record["investigation"]["turns"], view["turns"]);
    assert_eq!(
        record,
        serde_json::from_str::<Value>(&verify(&f.out, true).unwrap()).unwrap()
    );
    view
}

#[test]
fn a_director_can_spend_existing_rows_then_request_one_fresh_rival() {
    let f = adaptive();
    let view = finish_run(&f);
    f.calls(PATH);
    let finding = &view["finding"];
    assert_eq!(view["result"], "rejected");
    assert_eq!(finding["survivors"], json!(["first"]));
    assert_eq!(
        finding["contradicted_by"],
        json!({"other":"left","also":"right","new":"tail"})
    );
    assert_eq!(finding["stop_reason"], "probe_limit");
    assert_eq!(
        finding["decisions"][1]["largest_groups"],
        json!({"right":1,"tail":2})
    );
    assert_eq!(finding["decisions"][1]["selection"]["probe"], "right");
    assert!(finding["decisions"][2]["selection"].is_null());
    assert_eq!(finding["decisions"][3]["selection"]["probe"], "tail");
    let turns = &view["turns"];
    assert_eq!(
        turns[1]["request"]["history"]["menu"],
        json!({
            "available_actions":["test_existing","stop"],
            "survivors":{"also":{"right":[31],"tail":[40]}, "first":{"right":[30],"tail":[40]}}
        })
    );
    assert_eq!(turns[2]["parent_attempt_id"], turns[3]["parent_attempt_id"]);
    assert_eq!(
        turns[3]["previous_response_id"],
        turns[2]["completion"]["response_id"]
    );
    assert_eq!(turns[3]["request"]["history"]["survivor"]["id"], "first");
    assert_eq!(
        turns[3]["request"]["history"]["limits"],
        json!({
            "remaining_director_attempts":0,"remaining_worker_attempts":1
        })
    );

    for (i, (role, attempt)) in [
        ("worker", 1),
        ("director", 1),
        ("director", 2),
        ("worker", 2),
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(turns[i]["charge"], json!({"role":role,"attempt":attempt}));
        assert_eq!(turns[i]["billed_cost"], "unknown");
        assert_eq!(
            turns[i]["completion"]["response_id"],
            finding["decisions"][i]["response_id"]
        );
    }

    for private in [
        "private",
        "test-model",
        "narrow",
        "research-double",
        "Claim first.",
        view["run_id"].as_str().unwrap(),
    ] {
        assert!(!turns[1]["request"].to_string().contains(private));
        assert!(!turns[2]["request"].to_string().contains(private));
    }

    assert!(!turns[3]["request"].to_string().contains("Check whether"));
    let mut replay = vec![];
    replay_with(&f.out, |_, step| {
        replay.push(step);
        success(&f.file(&format!("{}.stdout", step.name())))
    })
    .unwrap();
    assert_eq!(replay, Step::CHALLENGE);
    f.calls(PATH);
}

#[test]
fn a_cited_stop_with_work_available_keeps_both_survivors() {
    let f = adaptive();
    reply(&f, "direct", &direction("stop", &["start", "left"]));
    let view = finish_run(&f);
    assert_eq!(view["finding"]["stop_reason"], "director_stopped");
    assert_eq!(view["finding"]["survivors"], json!(["also", "first"]));
    assert_eq!(view["finding"]["unchecked"], json!(["right", "tail"]));
    assert_eq!(view["result"], "rejected");
    f.calls(&PATH[..7]);
}

#[test]
fn a_second_existing_test_spends_no_rival_or_extra_probe() {
    let f = adaptive();
    reply(
        &f,
        "propose",
        &proposal(
            &["start"],
            &[
                ("first", &[20, 30, 40]),
                ("second", &[20, 30, 41]),
                ("third", &[20, 31, 40]),
                ("fourth", &[21, 30, 40]),
            ],
        ),
    );
    reply(
        &f,
        "next",
        &direction("test_existing", &["start", "left", "right"]),
    );
    let view = finish_run(&f);
    let finding = &view["finding"];
    assert_eq!(finding["survivors"], json!(["first"]));
    assert_eq!(
        finding["contradicted_by"],
        json!({"fourth":"left","third":"right","second":"tail"})
    );
    assert_eq!(finding["stop_reason"], "probe_limit");
    assert_eq!(view["turns"].as_array().unwrap().len(), 3);
    f.calls(&[&PATH[..10], &PATH[11..]].concat());
}

#[test]
fn an_immediate_rival_can_win_only_on_the_next_test_then_the_worker_budget_stops_work() {
    let f = adaptive();
    reply(&f, "propose", &answers()[0]);
    reply(&f, "direct", &direction("ask_rival", &["start", "left"]));
    reply(&f, "rival", &answers()[1]);
    let view = finish_run(&f);
    let finding = &view["finding"];
    assert_eq!(finding["survivors"], json!(["rival"]));
    assert_eq!(
        finding["contradicted_by"],
        json!({"first":"right","other":"left"})
    );
    assert_eq!(finding["stop_reason"], "worker_limit");
    assert_eq!(finding["unchecked"], json!(["tail"]));
    assert!(summary(&f).contains("rival (1 prediction tested)"));
    f.calls(&[&PATH[..7], &["research"], &PATH[7..9]].concat());
}

#[test]
fn no_director_starts_without_a_survivor_or_an_unused_input() {
    for exhausted in [false, true] {
        let f = adaptive();

        let (stop, predictions) = if exhausted {
            let path = f.root.path().join("source/contract.json");
            let mut contract: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
            contract["cases"]
                .as_array_mut()
                .unwrap()
                .retain(|c| c["name"] == "start" || c["name"] == "left");
            fs::write(path, contract.to_string()).unwrap();
            (
                "inputs_exhausted",
                proposal(&["start"], &[("first", &[20]), ("other", &[21])]),
            )
        } else {
            (
                "insufficient_explanations",
                proposal(
                    &["start"],
                    &[("first", &[22, 30, 40]), ("other", &[21, 30, 40])],
                ),
            )
        };

        reply(&f, "propose", &predictions);
        let view = finish_run(&f);
        assert_eq!(view["finding"]["stop_reason"], stop);
        assert_eq!(view["turns"].as_array().unwrap().len(), 1);
        f.calls(&PATH[..6]);
    }
}
