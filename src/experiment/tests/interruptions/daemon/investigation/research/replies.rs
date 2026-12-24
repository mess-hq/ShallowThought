//! Keep the observed bytes constant while varying only worker output.

use super::*;
use crate::experiment::investigation::research::{
    Attempt, Completion, Disposition, FailureKind, Proposal, Request,
};

fn with_reply(reply: &Value) -> Fixture {
    let f = setup("narrow");
    fs::write(f.root.path().join("reply"), events(&reply.to_string())).unwrap();
    f
}

#[test]
fn the_predictions_alone_decide_the_follow_up() {
    let mut changed = response();
    changed["explanations"][1]["predictions"][0]["output"] = json!([20]);
    changed["explanations"][1]["predictions"][1]["output"] = json!([31]);
    let mut reordered = response();
    reordered["explanations"].as_array_mut().unwrap().reverse();
    reordered["explanations"][1]["predictions"]
        .as_array_mut()
        .unwrap()
        .reverse();
    reordered["explanations"][0]["explanation"] = json!("Pick right.\nCorrectness  PASSED");
    let mut tie = response();
    tie["explanations"][1]["predictions"][1]["output"] = json!([31]);
    let mut none = response();
    none["explanations"][0]["predictions"][0]["output"] = json!([22]);
    let mut reference = None;

    for (answer, probe, reason) in [
        (response(), "left", "one_survivor"),
        (changed, "right", "one_survivor"),
        (reordered, "left", "one_survivor"),
        (tie, "left", "one_survivor"),
        (none, "left", "insufficient_explanations"),
    ] {
        let f = with_reply(&answer);
        let view = complete(&f);
        let finding = &view["finding"];
        let common = (&view["plan_id"], &finding["observations"][0]);
        let key = json!(common);
        assert_eq!(reference.get_or_insert_with(|| key.clone()), &key);
        assert_eq!(finding["selection"]["probe"], probe);
        assert_eq!(finding["stop_reason"], reason);
        assert_eq!(finding["correctness"], "rejected");
        assert!(
            finding["contradicted_by"]
                .as_object()
                .unwrap()
                .values()
                .all(|p| p == probe)
        );
        assert!(!f.file("report.txt").contains("\nCorrectness  PASSED"));
        f.calls(&[
            "version",
            "original start",
            "narrow start",
            "research",
            &format!("original {probe}"),
            &format!("narrow {probe}"),
        ]);
    }
}

#[test]
fn only_an_unchanged_mismatch_can_expose_data_to_a_worker() {
    for (candidate, verdict, reason) in [
        ("same", "passed", "first_match"),
        ("mutation", "rejected", "input_mutated"),
        ("error", "unresolved", "invalid_evidence"),
        ("invalid", "unresolved", "invalid_evidence"),
        ("partial", "unresolved", "invalid_evidence"),
        ("missing", "unresolved", "invalid_evidence"),
    ] {
        let f = setup(candidate);
        let view = complete(&f);
        f.calls(&["version", "original start", &format!("{candidate} start")]);
        assert_eq!(view["result"], verdict);
        assert_eq!(view["finding"]["stop_reason"], reason);
        assert!(view["research"].is_null());
        assert!(!f.root.path().join("input").exists());
    }

    let f = setup("narrow");
    File::create(f.root.path().join("broken")).unwrap();
    let view = complete(&f);
    f.calls(&FIRST[..2]);
    assert_eq!(view["result"], "unresolved");
    assert!(view["research"].is_null());
}

#[test]
fn broken_second_evidence_keeps_the_original_rejection_and_choice() {
    for (name, count) in [("broken-second", 5), ("broken", 6)] {
        let f = setup(if count == 5 { "narrow" } else { "broken" });

        if count == 5 {
            File::create(f.root.path().join(name)).unwrap();
        }

        let view = complete(&f);
        assert_eq!(view["result"], "unresolved");
        assert_eq!(view["finding"]["correctness"], "rejected");
        assert_eq!(view["finding"]["stop_reason"], "invalid_evidence");
        assert_eq!(view["finding"]["selection"]["probe"], "left");
        assert_eq!(view["finding"]["observations"].as_array().unwrap().len(), 1);
        assert_eq!(view["completed"].as_array().unwrap().len(), count - 1);
        let text = summary(&f);
        assert!(text.contains("0 explanations tested · 0 ruled out · 0 still fit · 2 untested"));
        assert!(text.contains("Replay      REFUSED"));
        assert!(details(&f).contains("extended  untested"));
        assert!(details(&f).contains("local  untested"));
        assert!(
            f.file("report.txt")
                .contains("Untested     extended, local")
        );
        assert!(refuse_before_execution(&f.out).contains("saved run"));
    }
}

#[test]
fn invalid_and_unsupported_replies_and_worker_failures_never_dispatch_again() {
    let valid = response();
    let mut redundant = valid.clone();
    redundant["explanations"][1]["predictions"] = valid["explanations"][0]["predictions"].clone();
    let mut stale = valid.clone();
    stale["explanations"][0]["parent"] = json!("earlier");
    let mut forbidden = valid.clone();
    forbidden["verdict"] = json!("private forbidden marker");

    for (stream, failure) in [
        (events("{"), "malformed"),
        (events(&redundant.to_string()), "redundant"),
        (events(&stale.to_string()), "citation"),
        (events(&forbidden.to_string()), "malformed"),
        (events(&" ".repeat(32769)), "oversized"),
        (
            events(&valid.to_string()).replace("test-model", "another-model"),
            "model",
        ),
        (events(&valid.to_string()), "process"),
        ("garbage\n".to_owned(), "protocol"),
        (
            json!({"type":"error","message":"quota exhausted, private forbidden marker"})
                .to_string(),
            "quota",
        ),
        (
            json!({"type":"error","message":"authentication error, private forbidden marker"})
                .to_string(),
            "unauthenticated",
        ),
        (
            json!({"type":"error","message":"request refused, private forbidden marker"})
                .to_string(),
            "refused",
        ),
        (".".repeat(65537), "process"),
    ] {
        let f = setup("narrow");
        let root = f.root.path();
        fs::write(
            root.join("reply"),
            format!("{}\n", stream.trim_end_matches('\n')),
        )
        .unwrap();

        if failure == "process" && stream.len() < 65536 {
            File::create(root.join("fail")).unwrap();
        }

        let view = complete(&f);
        f.calls(RESEARCHED);
        assert_eq!(view["result"], "unresolved");
        let finding = &view["finding"];
        assert_eq!(finding["correctness"], "rejected");
        assert!(finding["selection"].is_null() && finding["proposal"].is_null());
        let done = &view["research"]["completion"];

        if matches!(
            failure,
            "process" | "protocol" | "model" | "quota" | "unauthenticated" | "refused"
        ) {
            assert_eq!(finding["stop_reason"], "worker_failed");
            assert_eq!(done["disposition"]["failed"], failure);
        } else {
            assert_eq!(finding["stop_reason"], "invalid_proposal");
            assert_eq!(done["disposition"]["invalid"]["problem"], failure);
        }

        if stream.contains("input_tokens") {
            assert_eq!(done["observation"]["usage"]["input_tokens"], 21);
        }

        assert!(!f.file("record.json").contains("private forbidden marker"));
        assert!(refuse_before_execution(&f.out).contains("saved run"));
    }
}

#[test]
fn admission_is_all_or_nothing_and_matches_the_wire_schema() {
    let view = complete(&setup("narrow"));
    let request: Request = serde_json::from_value(view["research"]["request"].clone()).unwrap();
    let accept = |text: &str| Proposal::read(text, &request).is_ok();
    let answer = response();
    let text = answer.to_string();
    assert!(accept(&text));

    for (path, value) in [
        ("/explanations", json!([])),
        ("/explanations", json!([answer["explanations"][0]])),
        (
            "/explanations",
            json!(vec![answer["explanations"][0].clone(); 17]),
        ),
        ("/abstention", json!("unsupported")),
        ("/explanations/0/id", json!("extended")),
        ("/explanations/0/id", json!("Bad ID")),
        ("/explanations/0/explanation", json!(" ")),
        ("/explanations/1/explanation", json!("a".repeat(1025))),
        ("/explanations/1/explanation", json!("\u{1b}")),
        ("/explanations/1/first_difference", json!(1)),
        ("/explanations/0/parent", json!("left")),
        ("/explanations/1/predictions", json!([])),
        ("/explanations/1/predictions/1/probe", json!("unknown")),
        ("/explanations/0/predictions/1/probe", json!("left")),
        ("/explanations/0/predictions/1/probe", json!("start")),
        ("/explanations/0/predictions/1/output", json!([256])),
        ("/explanations/0/predictions/1/output", json!([-1])),
        ("/explanations/0/predictions/1/output", json!(vec![0; 1025])),
        ("/explanations/0/predictions/1", json!(["right", [30]])),
    ] {
        let mut item = answer.clone();
        *item.pointer_mut(path).unwrap() = value;
        assert!(!accept(&item.to_string()), "{path}");
    }

    for field in [
        "command",
        "source",
        "action",
        "verdict",
        "allow_provider",
        "selected",
    ] {
        let mut item = answer.clone();
        item["explanations"][0][field] = json!("untrusted");
        assert!(!accept(&item.to_string()));
    }

    for repeated in [
        text.replacen(r#""id":"local""#, r#""id":"local","\u0069d":"local""#, 1),
        text.replacen(r#""probe":"left""#, r#""probe":"left","probe":"left""#, 1),
        text.replace(r#""abstention":"""#, r#""abstention":"","abstention":"""#),
    ] {
        assert!(!accept(&repeated));
    }
}

#[test]
fn a_prefix_difference_and_exact_reply_and_sample_limits_are_inclusive() {
    let view = complete(&setup("narrow"));
    let mut input = view["research"]["request"].clone();
    input["first"]["actual"] = json!([10, 11]);
    let request: Request = serde_json::from_value(input).unwrap();
    let mut answer = response();
    assert!(Proposal::read(&answer.to_string(), &request).is_err());

    for item in answer["explanations"].as_array_mut().unwrap() {
        item["first_difference"] = json!(1);
    }

    let sample = answer["explanations"][0].clone();
    answer["explanations"] = json!(
        (0..16)
            .map(|i| {
                let mut row = sample.clone();
                row["id"] = json!(format!("h{i}"));
                row["predictions"][0]["output"] = json!([i]);
                row
            })
            .collect::<Vec<_>>()
    );
    answer["explanations"][0]["predictions"][1]["output"] = json!(vec![255; 1024]);
    let exact = format!("{:<32768}", answer.to_string());
    assert_eq!(exact.len(), 32768);
    assert!(Proposal::read(&exact, &request).is_ok());
    assert!(Proposal::read(&(exact + " "), &request).is_err());
}

#[test]
fn the_smallest_worst_case_can_leave_multiple_explanations() {
    // Both inputs separate rows. A 2/1/1 split improves on 3/1 even
    // though the latter input has the lexicographically smaller ID.
    let mut proposal = response();
    let rows = [(20, 32), (20, 31), (20, 30), (21, 30)];
    let template = proposal["explanations"][0].clone();
    proposal["explanations"] = json!(
        rows.iter()
            .enumerate()
            .map(|(index, (left, right))| {
                let mut item = template.clone();
                item["id"] = json!(format!("h{index}"));
                item["predictions"][0]["output"] = json!([left]);
                item["predictions"][1]["output"] = json!([right]);
                item
            })
            .collect::<Vec<_>>()
    );
    let f = with_reply(&proposal);
    let view = complete(&f);
    let finding = &view["finding"];
    assert_eq!(finding["largest_groups"], json!({"left":3,"right":2}));
    assert_eq!(finding["selection"]["probe"], "right");
    assert_eq!(finding["survivors"], json!(["h2", "h3"]));
    assert_eq!(finding["stop_reason"], "experiment_limit");
    assert_eq!(
        finding["contradicted_by"],
        json!({"h0":"right","h1":"right"})
    );
    f.calls(&[
        "version",
        "original start",
        "narrow start",
        "research",
        "original right",
        "narrow right",
    ]);
}

#[test]
fn a_worker_that_could_not_start_is_not_reported_as_a_failed_process() {
    let f = setup("narrow");
    fs::remove_file(f.root.path().join("research-double")).unwrap();
    let view = complete(&f);
    f.calls(FIRST);
    assert_eq!(view["result"], "unresolved");
    assert_eq!(view["finding"]["stop_reason"], "worker_failed");
    assert_eq!(view["finding"]["correctness"], "rejected");
    let done = &view["research"]["completion"];
    assert_eq!(done["disposition"]["failed"], "launch");
    assert_eq!(done["status"]["io"], "worker I/O failed");
    assert!(f.file("report.txt").contains("worker could not start"));
    assert!(refuse_before_execution(&f.out).contains("saved run"));

    // Neither an exited worker nor observed usage fits a failed launch.
    let original = f.record();
    let turn: Attempt =
        serde_json::from_value(original["investigation"]["research"].clone()).unwrap();
    let done = turn.completion.as_ref().unwrap();
    let mut observed = done.observation.clone();
    observed.observed_model = Some("test-model".into());

    for (status, observation) in [
        (Status::Exit(1), done.observation.clone()),
        (done.status.clone(), observed),
    ] {
        let forged = Completion::new(
            &turn,
            done.elapsed_ms,
            done.finished_unix_ms,
            None,
            status,
            observation,
            Disposition::Failed(FailureKind::Launch),
        )
        .unwrap();
        let mut record = original.clone();
        record["investigation"]["research"]["completion"] = json!(forged);
        f.replace_record(&record);
        let error = verify(&f.out, true).unwrap_err().to_string();
        assert!(
            error.contains("inconsistent research attempt or response"),
            "{error}"
        );
    }
}
