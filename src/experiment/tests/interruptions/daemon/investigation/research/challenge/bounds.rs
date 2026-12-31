//! Admission limits apply again after adding observations and a frozen row.

use super::*;

pub(super) fn check_claim(f: &Fixture, shortened: bool) {
    let text = summary(f);
    assert!(text.contains("Only \"rival\" still fits (2 predictions tested)."));
    assert!(text.contains("4 explanations tested · 3 ruled out · 1 still fits"));
    assert!(text.contains("Candidate   REJECTED"));

    if shortened {
        assert!(text.contains(r#"Choose tail.\nDo not check right.\t\"é\""#));
        assert!(text.contains("full claim") && text.contains('…') && !text.contains("END"));
        assert!(details(f).contains(&format!("{}END", "界".repeat(300))));
    }
}

#[test]
fn a_large_survivor_cannot_force_a_truncated_or_retried_handoff() {
    let f = lab();
    wide_public_inputs(&f);
    let view = settled(&f);
    f.calls(&CALLS[..6]);
    assert_eq!(view["result"], "unresolved");
    assert_eq!(view["finding"]["stop_reason"], "request_limit");
    assert!(summary(&f).contains("The next request exceeded the byte limit."));
    assert_eq!(view["finding"]["survivors"], json!(["first"]));
    assert_eq!(view["turns"].as_array().unwrap().len(), 1);
    assert!(refuse_before_execution(&f.out).contains("saved run"));
}

pub(super) fn wide_public_inputs(f: &Fixture) {
    wide_handoff(f, "challenge-v1", 4096, 7);
}

pub(super) fn wide_handoff(f: &Fixture, policy: &str, width: usize, long_predictions: usize) {
    let project = f.root.path().join("source");
    let public = "\\".repeat(width);
    let campaign = format!(
        r#"
version = 1
claim = "check"
candidate = "impl"
evaluator = "check"
[investigation]
question = '{public}'
rule = "minimax-v1"
first = "start"
[investigation.research]
policy = "{policy}"
requirements = '{public}'
framing = '{public}'
"#
    );
    fs::write(project.join("choose.toml"), campaign).unwrap();
    large_inputs(f, &project, long_predictions);
}

fn large_inputs(f: &Fixture, project: &Path, long_predictions: usize) {
    let path = project.join("contract.json");
    let mut data: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let mut answer = proposal(&["start"], &[("first", &[20]), ("other", &[21])]);
    let bytes = vec![255; 1024];
    data["cases"] = json!([
        {"name":"start","input":bytes,"expected":bytes},
        {"name":"left","input":vec![254; 1024],"expected":[20]}
    ]);

    // Vary the projected row independently of the public inputs.
    for i in 0..14 {
        let name = format!("probe-{i}");
        data["cases"]
            .as_array_mut()
            .unwrap()
            .push(json!({"name":name,"input":vec![200+i;1024],"expected":[0]}));

        let output = if i < long_predictions {
            bytes.as_slice()
        } else {
            &[]
        };

        for (j, value) in [output, &[]].iter().enumerate() {
            answer["explanations"][j]["predictions"]
                .as_array_mut()
                .unwrap()
                .push(json!({"probe":name,"output":value}));
        }
    }

    fs::write(path, data.to_string()).unwrap();
    reply(f, "propose", &answer);
    let start = vec!["255"; 1024].join(",");
    let left = vec!["254"; 1024].join(",");
    let evaluator = CHECK
        .replace("[1]", "[255,")
        .replace("[2]", "[254,")
        .replace(
            "input=1; actual=10",
            &format!("input={start}; actual=$input"),
        )
        .replace("input=2;", &format!("input={left};"))
        .replace("actual=11 ;;", &format!("actual={left} ;;"));
    fs::write(project.join("evaluate.sh"), evaluator).unwrap();
}

#[test]
fn a_failed_reference_leaves_the_rival_untested_and_blocks_replay() {
    for (name, count, survivor) in [("right", 8, "first"), ("tail", 11, "rival")] {
        let f = lab();
        let path = f.root.path().join("source/evaluate.sh");
        let broken = fs::read_to_string(&path).unwrap().replace(
            r#""original "*) ;;"#,
            &format!(
                r#""original {name}") actual=99 ;;
    "original "*) ;;"#
            ),
        );
        fs::write(path, broken).unwrap();
        let view = settled(&f);
        f.calls(&CALLS[..count]);
        assert_eq!(view["result"], "unresolved");
        assert_eq!(view["finding"]["stop_reason"], "invalid_evidence");
        assert_eq!(view["finding"]["survivors"], json!([survivor]));
        let text = summary(&f);
        assert!(text.contains("Result      UNRESOLVED") && text.contains("Candidate   REJECTED"));
        assert!(text.contains("Replay      REFUSED") && text.contains("1 untested"));
        assert!(text.contains("the reference failed its check") && !text.contains("[99]"));
        assert!(text.contains(&format!(
            "Only \"{survivor}\" still fits (1 prediction tested)."
        )));
        let untested = if name == "right" { "rival" } else { "last" };
        assert!(details(&f).contains(&format!("{untested}  untested (0 predictions tested)")));
        assert!(
            view["finding"]["unchecked"]
                .as_array()
                .unwrap()
                .contains(&json!(name))
        );
        assert!(
            f.file("report.txt")
                .contains(&format!("No verified result for {name}"))
        );
        assert!(refuse_before_execution(&f.out).contains("saved run"));
    }
}

#[test]
fn several_survivors_stop_before_a_challenge_and_no_survivors_need_two_new_rows() {
    let f = lab();
    let first = proposal(
        &["start"],
        &[
            ("a", &[20, 31, 41]),
            ("b", &[20, 32, 41]),
            ("c", &[21, 32, 41]),
        ],
    );
    reply(&f, "propose", &first);
    let view = settled(&f);
    assert_eq!(view["finding"]["survivors"], json!(["a", "b"]));
    assert_eq!(view["finding"]["stop_reason"], "multiple_survivors");
    let text = summary(&f);
    assert!(text.contains("2 explanations still fit: a, b") && !text.contains("Worker claim"));
    assert!(text.contains("A challenge requires exactly one survivor."));
    assert!(f.file("report.txt").contains("exactly one survivor"));
    f.calls(&CALLS[..6]);

    let f = lab();
    let [_, mut rival, _] = answers();
    rival["explanations"][0]["predictions"][0]["output"] = json!([32]);
    reply(&f, "challenge", &rival);
    let view = settled(&f);
    assert_eq!(view["result"], "unresolved");
    assert_eq!(view["finding"]["survivors"], json!([]));
    assert_eq!(view["finding"]["stop_reason"], "invalid_proposal");
    assert_eq!(
        view["turns"][2]["completion"]["disposition"]["invalid"]["problem"],
        "rival_count"
    );
    f.calls(&CALLS[..10]);
}

#[test]
fn match_or_changed_input_never_spends_a_conditional_worker_grant() {
    for (candidate, verdict, reason) in [
        ("same", "passed", "first_match"),
        ("mutation", "rejected", "input_mutated"),
    ] {
        let f = lab();
        fs::write(f.root.path().join("source/impl"), candidate).unwrap();
        let mut owner = f.serve("");
        let receipt = start(&f);
        let result = f.wait_state(receipt["run_id"].as_str().unwrap(), "finished");
        owner.stop(&f);
        assert_eq!(result["result"], verdict);
        assert_eq!(result["finding"]["stop_reason"], reason);
        assert!(result.get("turns").is_none());
        assert!(result["finding"].get("decisions").is_none());
        assert_eq!(f.record()["version"], 8);
        let text = summary(&f);
        assert!(
            text.contains("No worker attempts.") && text.contains("No predictions were tested.")
        );

        if candidate == "same" {
            assert!(text.contains("Candidate   PASSED") && text.contains("Research    NOT NEEDED"));
        } else {
            assert!(text.contains("Candidate   REJECTED") && text.contains("changed the input"));
        }

        verify(&f.out, true).unwrap();
        f.calls(&["version", "original start", &format!("{candidate} start")]);
    }
}

// The cheapest stop in the policy. A challenge that fails to dislodge the
// incumbent must not spend the reopening turn.
#[test]
fn a_surviving_incumbent_stops_without_a_reopening() {
    let f = lab();
    reply(
        &f,
        "propose",
        &proposal(
            &["start"],
            &[("first", &[20, 30, 41]), ("other", &[21, 30, 41])],
        ),
    );
    reply(
        &f,
        "challenge",
        &proposal(&["start", "left"], &[("rival", &[31, 41])]),
    );
    let view = settled(&f);
    let finding = &view["finding"];
    assert_eq!(view["result"], "rejected");
    assert_eq!(finding["stop_reason"], "incumbent_survived");
    assert!(summary(&f).contains("The original explanation survived the challenge."));
    assert_eq!(finding["survivors"], json!(["first"]));
    assert_eq!(
        finding["contradicted_by"],
        json!({"other":"left","rival":"right"})
    );
    assert_eq!(finding["unchecked"], json!(["tail"]));
    assert_eq!(finding["decisions"][1]["incumbent"], "first");
    assert_eq!(finding["decisions"][1]["selection"]["probe"], "right");
    assert!(finding.get("pending_research").is_none());
    assert_eq!(view["turns"].as_array().unwrap().len(), 2);
    assert!(!f.root.path().join("reopen.stdin").exists());
    assert!(
        f.file("report.txt")
            .contains("The incumbent survived the challenge")
    );
    f.calls(&CALLS[..9]);

    let mut steps = vec![];
    replay_with(&f.out, |_, step| {
        steps.push(step);
        success(&f.file(&format!("{}.stdout", step.name())))
    })
    .unwrap();
    assert_eq!(steps, Step::CHALLENGE[..7]);
}

// Each request and reply has its own ceiling. The record keeps all three
// of each, so a full campaign with wide rows must still publish as one file.
#[test]
fn three_large_turns_still_fit_one_record() {
    let f = lab();
    wide_turns(&f);
    check_large_turns(&f);
}

pub(super) fn wide_turns(f: &Fixture) {
    let path = f.root.path().join("source/contract.json");
    let mut data: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    // These names sort after every probe that runs, so a tie never picks one.
    let spare: Vec<_> = (0..12u8).map(|i| format!("z{i}")).collect();

    for (i, name) in spare.iter().enumerate() {
        data["cases"]
            .as_array_mut()
            .unwrap()
            .push(json!({"name":name,"input":vec![200 + i; 1024],"expected":[0]}));
    }

    fs::write(path, data.to_string()).unwrap();

    let stages = ["propose", "challenge", "reopen"];

    for ((stage, mut answer), width) in stages.into_iter().zip(answers()).zip([600, 1024, 1024]) {
        for row in answer["explanations"].as_array_mut().unwrap() {
            for name in &spare {
                row["predictions"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!({"probe":name,"output":vec![7; width]}));
            }
        }

        reply(f, stage, &answer);
    }
}

fn check_large_turns(f: &Fixture) {
    let view = settled(f);
    assert_eq!(view["finding"]["stop_reason"], "reopen_limit");
    assert_eq!(view["finding"]["survivors"], json!(["rival"]));
    f.calls(CALLS);

    for turn in view["turns"].as_array().unwrap() {
        let request = serde_json::to_vec(&turn["request"]).unwrap().len();
        let answer = &turn["completion"]["disposition"]["accepted"]["answer"];
        assert!(request > 48 * 1024, "{request}");
        assert!(answer.as_str().unwrap().len() > 24 * 1024);
    }

    let record = fs::metadata(f.out.join("record.json")).unwrap().len();
    assert!(record > 256 * 1024, "{record}");
    assert!(record <= bundle::FILE_LIMIT as u64, "{record}");
}
