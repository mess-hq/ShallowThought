//! Four local pairs, separated by fresh copies of the executable double.
//! Stage names only select fixture replies. The proposed bytes decide the probes.

mod adaptive;
mod bounds;
mod integrity;
mod lifecycle;
mod manual;
mod synthesis;

use super::*;

const CALLS: &[&str] = &[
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
    "original tail",
    "narrow tail",
];

const CHALLENGE: &str = r#"
# Removing a prefix by pattern takes quadratic time in dash, and a request
# can reach 128 KiB. Split it on quotes once and read both fields in one pass.
stage= parent= a= b=
set -f
IFS='"'
for word in $input; do
    case "$a$b" in
        stage:) [ -n "$stage" ] || stage=$word ;;
        parent:) [ -n "$parent" ] || parent=$word ;;
    esac
    a=$b b=$word
done
unset IFS
set +f
case "$stage" in
    propose|challenge|reopen|synthesis) ;;
    *) exit 80 ;;
esac
[ ! -e "$PATH/$stage.stdin" ] || exit 81
printf '%s' "$input" > "$PATH/$stage.stdin"
while IFS= read -r line; do
    case "$line" in
        *PARENT*) printf '%s%s%s\n' "${line%%PARENT*}" "$parent" "${line#*PARENT}" ;;
        *) printf '%s\n' "$line" ;;
    esac
done < "$PATH/$stage"
if [ -f "$PATH/$stage.fail" ]; then exit 7; fi
"#;

fn proposal(names: &[&str], rows: &[(&str, &[u8])]) -> Value {
    let citations: Vec<_> = names
        .iter()
        .map(|name| json!({"probe":name, "first_difference": (*name == "start").then_some(0)}))
        .collect();
    let explanations: Vec<_> = rows
        .iter()
        .map(|(id, outputs)| {
            let predictions: Vec<_> = ["left", "right", "tail"]
                .iter()
                .skip(names.len() - 1)
                .zip(*outputs)
                .map(|(name, byte)| json!({"probe":name, "output":[byte]}))
                .collect();
            json!({"id":id,"explanation":format!("Claim {id}."),"predictions":predictions})
        })
        .collect();
    json!({"parent":"PARENT", "citations":citations, "abstention":"", "explanations":explanations})
}

fn answers() -> [Value; 3] {
    [
        proposal(
            &["start"],
            &[("first", &[20, 31, 41]), ("other", &[21, 31, 41])],
        ),
        proposal(&["start", "left"], &[("rival", &[30, 40])]),
        proposal(&["start", "left", "right"], &[("last", &[41])]),
    ]
}

// The double swaps in the parent with shell patterns, which take time
// quadratic in the text before the marker. Lead with the parent, so a reply
// near the size ceiling stays cheap on every shell.
fn reply(f: &Fixture, stage: &str, answer: &Value) {
    let mut rest = answer.clone();

    let text = match rest.as_object_mut().and_then(|row| row.remove("parent")) {
        Some(parent) => format!(r#"{{"parent":{parent},{}"#, &rest.to_string()[1..]),
        None => answer.to_string(),
    };

    fs::write(f.root.path().join(stage), events(&text)).unwrap();
}

fn lab() -> Fixture {
    let f = setup("narrow");
    let root = f.root.path();
    let project = root.join("source");
    fs::write(
        project.join("choose.toml"),
        RESEARCH.replace(
            "[investigation.research]",
            "[investigation.research]\npolicy = 'challenge-v1'",
        ),
    )
    .unwrap();
    let contract = project.join("contract.json");
    let mut data: Value = serde_json::from_slice(&fs::read(&contract).unwrap()).unwrap();
    data["cases"]
        .as_array_mut()
        .unwrap()
        .push(json!({"name":"tail","input":[4],"expected":[40]}));
    fs::write(contract, data.to_string()).unwrap();
    fs::write(
        project.join("evaluate.sh"),
        CHECK.replace(
            "*) exit 92",
            r#"*'"input":[4]'*) name=tail; input=4; actual=40 ;;
    *) exit 92"#,
        ),
    )
    .unwrap();
    fs::write(
        root.join("research-double"),
        format!("{DOUBLE_SETUP}{CHALLENGE}"),
    )
    .unwrap();

    for (stage, value) in ["propose", "challenge", "reopen"]
        .into_iter()
        .zip(answers())
    {
        reply(&f, stage, &value);
    }

    f
}

fn settled(f: &Fixture) -> Value {
    let mut owner = f.serve("");
    let receipt = start(f);
    let view = f.wait_state(receipt["run_id"].as_str().unwrap(), "finished");
    owner.stop(f);
    let record = f.record();
    assert_eq!(record["version"], 8);
    assert_eq!(record["investigation"]["finding"], view["finding"]);
    assert_eq!(record["investigation"]["turns"], view["turns"]);
    assert_eq!(
        record,
        serde_json::from_str::<Value>(&verify(&f.out, true).unwrap()).unwrap()
    );
    assert_eq!(view["finding"]["correctness"], "rejected");
    view
}

#[test]
fn only_new_observations_can_refute_a_claim_including_a_reference_match() {
    let f = lab();
    let view = settled(&f);
    f.calls(CALLS);
    assert_eq!(view["result"], "rejected");
    let finding = &view["finding"];
    assert_eq!(finding["survivors"], json!(["rival"]));
    assert_eq!(
        finding["contradicted_by"],
        json!({"other":"left","first":"right","last":"tail"})
    );
    assert_eq!(finding["stop_reason"], "reopen_limit");
    assert_eq!(finding["unchecked"], json!([]));
    let report = f.file("report.txt");
    assert!(report.contains("Ruled out    first by right. Predicted [1F], observed [1E]"));
    assert!(report.contains("Still fits   first on left"));
    assert!(report.contains("First difference at byte 0."));
    assert!(report.contains("Consistent   rival") && report.contains("root cause remain open"));

    check_handoffs(&f, &view);
}

fn check_handoffs(f: &Fixture, view: &Value) {
    let finding = &view["finding"];
    let turns = view["turns"].as_array().unwrap();
    assert_eq!(turns.len(), 3);

    for (i, turn) in turns.iter().enumerate() {
        let history = &turn["request"]["history"];
        let name = history["stage"].as_str().unwrap();
        let bytes = fs::read(f.root.path().join(format!("{name}.stdin"))).unwrap();
        let request: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(request, turn["request"]);
        assert_eq!(
            request["remaining_ms"].as_u64().unwrap(),
            view["deadline_unix_ms"].as_u64().unwrap() - turn["started_unix_ms"].as_u64().unwrap()
        );
        assert_eq!(request["remaining_probes"], 3 - i);
        assert_eq!(history["remaining_attempts"], 3 - i);
        assert_eq!(history["observations"].as_array().unwrap().len(), i);
        assert_eq!(
            turn["completion"]["observation"]["usage"]["output_tokens"],
            76
        );
        assert_eq!(turn["billed_cost"], "unknown");
        assert_eq!(
            turn["parent_attempt_id"],
            view["completed"][2 * i + 2]["id"]
        );
        assert_eq!(
            turn["completion"]["response_id"],
            finding["decisions"][i]["selection"]["response_id"]
        );

        if i > 0 {
            assert_eq!(
                turn["previous_response_id"],
                turns[i - 1]["completion"]["response_id"]
            );
        }

        for private in [
            "narrow",
            "private",
            "test-model",
            "source/tho.toml",
            "trusted evaluator",
            view["run_id"].as_str().unwrap(),
            turn["id"].as_str().unwrap(),
        ] {
            assert!(!std::str::from_utf8(&bytes).unwrap().contains(private));
        }
    }

    assert_eq!(
        turns[1]["request"]["history"]["eliminated"],
        json!([
        {"id":"other","probe":"left","first_difference":0,"predicted":21,"actual":20}])
    );
    assert_eq!(
        turns[2]["request"]["history"]["survivor"]["predictions"],
        json!([{"probe":"tail","output":[40]}])
    );
    assert_eq!(
        fs::read_to_string(f.root.path().join("files")).unwrap(),
        "response.schema.json\n".repeat(3)
    );
}

#[test]
fn a_different_rival_changes_the_test_but_prose_and_row_order_do_not() {
    let mut plan = None;
    for change in ["predictions", "order", "prose"] {
        let f = lab();
        let [mut first, mut rival, _] = answers();

        match change {
            "predictions" => rival["explanations"][0]["predictions"][0]["output"] = json!([31]),
            "order" => {
                first["explanations"].as_array_mut().unwrap().reverse();
                rival["explanations"][0]["predictions"]
                    .as_array_mut()
                    .unwrap()
                    .reverse();
            }
            _ => {
                rival["explanations"][0]["explanation"] = json!(format!(
                    "Choose tail.\nDo not check right.\t\"é\" {}END",
                    "界".repeat(300)
                ))
            }
        }

        reply(&f, "propose", &first);
        reply(&f, "challenge", &rival);

        if change == "predictions" {
            reply(
                &f,
                "reopen",
                &json!({"parent":"PARENT","citations":[
                {"probe":"start","first_difference":0},{"probe":"left","first_difference":null},
                {"probe":"tail","first_difference":null}],"abstention":"No other row.","explanations":[]}),
            );
        }

        let view = settled(&f);
        assert_eq!(
            plan.get_or_insert_with(|| view["plan_id"].clone()),
            &view["plan_id"]
        );
        let decisions = &view["finding"]["decisions"];
        assert_eq!(decisions[0]["selection"]["probe"], "left");
        if change == "predictions" {
            assert_eq!(decisions[1]["selection"]["probe"], "tail");
            assert_eq!(view["finding"]["stop_reason"], "abstained");
            f.calls(&[&CALLS[..7], &["original tail", "narrow tail", "research"]].concat());
        } else {
            assert_eq!(decisions[1]["selection"]["probe"], "right");
            bounds::check_claim(&f, change == "prose");
            f.calls(CALLS);
        }
    }
}

#[test]
fn losing_both_explanations_requires_two_new_rows_and_only_one_more_test() {
    for actual in [40, 42] {
        let f = lab();
        let [_, mut rival, _] = answers();
        rival["explanations"][0]["predictions"][0]["output"] = json!([32]);
        reply(&f, "challenge", &rival);
        reply(
            &f,
            "reopen",
            &proposal(
                &["start", "left", "right"],
                &[("a", &[actual]), ("b", &[41])],
            ),
        );
        let view = settled(&f);
        assert!(view["turns"][2]["request"]["history"]["survivor"].is_null());
        assert_eq!(view["finding"]["contradicted_by"]["first"], "right");
        assert_eq!(view["finding"]["contradicted_by"]["rival"], "right");

        if actual == 40 {
            assert_eq!(view["finding"]["survivors"], json!(["a"]));
            assert_eq!(view["finding"]["stop_reason"], "reopen_limit");
        } else {
            assert_eq!(view["finding"]["survivors"], json!([]));
            assert_eq!(view["finding"]["stop_reason"], "insufficient_explanations");
            assert!(summary(&f).contains("No tested explanation still fits."));
            assert!(summary(&f).contains("5 explanations tested · 5 ruled out · 0 still fit"));
        }

        f.calls(CALLS);
    }
}

#[test]
fn omit_an_exhausted_turn_but_keep_a_reasoned_abstention_replayable() {
    for exhausted in [true, false] {
        let f = lab();

        if exhausted {
            let contract = f.root.path().join("source/contract.json");
            let mut data: Value = serde_json::from_slice(&fs::read(&contract).unwrap()).unwrap();
            data["cases"].as_array_mut().unwrap().pop();
            fs::write(contract, data.to_string()).unwrap();
            reply(
                &f,
                "propose",
                &proposal(&["start"], &[("first", &[20, 31]), ("other", &[21, 31])]),
            );
            reply(
                &f,
                "challenge",
                &proposal(&["start", "left"], &[("rival", &[30])]),
            );
        } else {
            let mut answer = proposal(&["start", "left"], &[]);
            answer["abstention"] = json!("No other distinct explanation.");
            reply(&f, "challenge", &answer);
        }

        let view = settled(&f);
        assert_eq!(view["result"], "rejected");
        let count = if exhausted { 9 } else { 7 };
        assert!(summary(&f).contains(if exhausted {
            "No unused input remained."
        } else {
            "ABSTAINED"
        }));
        f.calls(&CALLS[..count]);
        assert_eq!(
            view["finding"]["stop_reason"],
            if exhausted {
                "inputs_exhausted"
            } else {
                "abstained"
            }
        );
        let mut steps = vec![];
        replay_with(&f.out, |_, step| {
            steps.push(step);
            success(&f.file(&format!("{}.stdout", step.name())))
        })
        .unwrap();
        assert_eq!(steps, Step::CHALLENGE[..count - 2]);
    }
}
