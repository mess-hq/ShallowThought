//! Exercise independent readers with refreshed checksums. A new checksum
//! cannot make an inconsistent handoff, reply or decision valid.

use super::*;
use crate::experiment::investigation::research::{Attempt, Completion, Disposition};

#[test]
fn copied_research_replays_in_order_without_the_original_worker_or_private_state() {
    let f = setup("narrow");
    let view = complete(&f);
    let tmp = tempdir().unwrap();
    let copy = tmp.path().join("copy");
    copy_files(&f.out, &copy);
    drop(f);
    verification::check_views(&copy);

    let verified = status_json(
        command(tmp.path(), "cli")
            .env("PATH", "")
            .env("THO_TEST_ARGS", "tho verify copy --json")
            .output()
            .unwrap(),
    );
    assert_eq!(verified["investigation"]["research"], view["research"]);
    assert_eq!(verified["investigation"]["finding"], view["finding"]);
    assert!(!tmp.path().join(".tho").exists());

    for (change, count) in [
        (None, 5),
        (Some(Step::Baseline), 2),
        (Some(Step::Candidate), 3),
        (Some(Step::FollowUpBaseline), 4),
        (Some(Step::FollowUpCandidate), 5),
    ] {
        let mut steps = vec![];
        let result = replay_with(&copy, |inputs, step| {
            steps.push(step);
            assert_eq!(inputs.candidate, b"narrow");
            let path = copy.join(format!("{}.stdout", step.name()));
            let bytes = fs::read_to_string(path).unwrap();

            if Some(step) == change {
                return success(&bytes.replace(r#""actual":["#, r#""actual":[99,"#));
            }

            success(&bytes)
        });
        assert_eq!(steps, Step::INVESTIGATION[..count]);
        if change.is_none() {
            let text = result.unwrap();
            assert!(text.contains("REPLAY AGREES") && text.contains("extended by left"));
        } else {
            assert!(result.is_err());
        }
    }
}

#[test]
fn refreshed_checksums_cannot_redirect_the_research_chain() {
    let f = setup("narrow");
    complete(&f);
    let original = f.record();
    let research = &original["investigation"]["research"];
    let deadline = original["investigation"]["deadline_unix_ms"].clone();

    let refuse = |prefix: &str, changes: &[(&str, Value)]| {
        for (field, value) in changes {
            let path = format!("{prefix}{field}");
            let mut changed = original.clone();
            *changed
                .pointer_mut(&path)
                .unwrap_or_else(|| panic!("{path}")) = value.clone();
            assert_ne!(changed, original, "{path}");
            f.replace_record(&changed);
            let error = verify(&f.out, true).expect_err(&path).to_string();
            assert_eq!(refuse_before_execution(&f.out), error);
        }
    };

    refuse(
        "",
        &[
            ("/version", json!(6)),
            ("/investigation/research", Value::Null),
            ("/investigation/run_id", json!("c".repeat(32))),
            ("/attempts/2/id", json!("c".repeat(32))),
            ("/attempts/3/id", research["id"].clone()),
            ("/attempts/3/probe", json!("right")),
            ("/attempts/3/started_unix_ms", json!(0)),
        ],
    );
    refuse(
        "/plan/effective/investigation/research",
        &[
            ("/max_attempts", json!(2)),
            ("/schema_sha256", json!("e".repeat(64))),
            ("/runtime/codex/model", json!("other")),
        ],
    );
    refuse(
        "/investigation/research",
        &[
            ("/owner", json!("superseded")),
            ("/started_unix_ms", deadline.clone()),
            ("/parent_observation_sha256", json!("a".repeat(64))),
            ("/request_id", json!("1".repeat(64))),
            ("/request/question", json!("Other question")),
            ("/request/first/actual", json!([10])),
            ("/request/unused/0/input", json!([2])),
            ("/request/unused/0", json!(["right", [3]])),
            ("/request/remaining_ms", json!(0)),
            ("/completion", Value::Null),
        ],
    );
    refuse(
        "/investigation/research/completion",
        &[
            ("/response_id", json!("2".repeat(64))),
            ("/finished_unix_ms", deadline),
            ("/elapsed_ms", json!(310000)),
            ("/status", json!({"exit":1})),
            ("/observation/observed_model", json!("other")),
            ("/observation/usage/input_tokens", json!(1)),
            ("/disposition/accepted/answer", json!("{}")),
        ],
    );
    refuse(
        "/investigation/finding",
        &[
            ("/proposal/explanations/1/parent", json!("left")),
            ("/proposal/explanations/0/predictions/0/output", json!([90])),
            ("/selection/probe", json!("right")),
            ("/selection/response_id", json!("3".repeat(64))),
            ("/selection/predictions/extended", json!([20])),
            ("/largest_groups/right", json!(1)),
            ("/observations/1/actual", json!([21])),
            ("/survivors", json!(["extended"])),
        ],
    );
    f.calls(ALL);
}

#[test]
fn repeated_keys_in_the_proposal_or_choice_are_refused_before_replay() {
    let f = setup("narrow");
    complete(&f);
    let original = f.record();
    let original = serde_json::to_string(&original).unwrap();

    for (map, entry) in [
        (
            r#""request":{"#,
            r#""\u0066irst":{"probe":"other","input":[],"expected":[],"actual":[],"after":[]}"#,
        ),
        (r#""completion":{"#, r#""elapsed_ms":1"#),
        (r#""proposal":{"#, r#""explanations":[]"#),
        (r#""selection":{"#, r#""probe":"right""#),
        (r#""largest_groups":{"#, r#""\u006ceft":1"#),
        (r#""contradicted_by":{"#, r#""extended":"right""#),
    ] {
        f.reseal(&repeat_key(&original, map, entry));
        let error = verify(&f.out, true).unwrap_err().to_string();
        assert!(
            error.contains("duplicate") || error.contains("repeated key"),
            "{error}"
        );
        assert_eq!(refuse_before_execution(&f.out), error);
    }

    f.reseal(&original);
    verify(&f.out, true).unwrap();
    f.calls(ALL);
}

#[test]
fn stale_duplicate_and_expired_replies_cannot_install_a_choice() {
    for expired in [true, false] {
        let f = setup("narrow");
        let mut owner = f.serve("research-handoff");
        start(&f);
        owner.checkpoint("research-handoff");
        owner.crash();
        let mut store = Store::open(&f.out, false).unwrap();
        let turn = store.journal.research.clone().unwrap();
        let elapsed = Duration::from_secs(if expired { 301 } else { 0 });

        let submit = |s: &mut Store, attempt, answer: Value| {
            s.complete_research(
                attempt,
                elapsed,
                None,
                Status::Exit(0),
                Default::default(),
                Disposition::Accepted {
                    answer: answer.to_string(),
                },
            )
        };

        let mut stale = turn.clone();
        stale.owner.push_str("-replaced");
        assert!(submit(&mut store, &stale, response()).is_err());
        assert!(store.begin(Step::FollowUpBaseline).is_err());
        submit(&mut store, &turn, response()).unwrap();
        let selected = store.journal.selection.clone();
        assert_eq!(selected.is_some(), !expired);
        assert_eq!(store.begin(Step::FollowUpBaseline).is_ok(), !expired);
        assert!(submit(&mut store, &turn, json!({})).is_err());
        drop(store);
        let saved = Store::open(&f.out, true).unwrap();
        assert_eq!(saved.journal.selection, selected);
        let disposition = saved
            .journal
            .research
            .unwrap()
            .completion
            .unwrap()
            .disposition;
        assert_eq!(matches!(disposition, Disposition::Expired), expired);
        f.calls(RESEARCHED);
    }
}

#[test]
fn a_changed_committed_request_or_choice_blocks_recovery_before_launch() {
    for path in ["/research/request/first/actual", "/selection/input"] {
        let f = setup("narrow");
        let mut owner = f.serve("research-committed");
        start(&f);
        owner.checkpoint("research-committed");
        owner.crash();
        f.rewrite_journal(|text| {
            let mut record: Value = serde_json::from_str(text).unwrap();
            *record.pointer_mut(path).unwrap() = json!([99]);
            record.to_string()
        });
        assert!(Store::open(&f.out, true).is_err());
        assert!(Store::open(&f.out, false).is_err());
        f.calls(RESEARCHED);
    }
}

#[test]
fn owner_rechecks_the_client_approval_and_operator_on_acceptance() {
    for (file, changed) in [
        ("operator.toml", OPERATOR.replace("test-model", "other")),
        (
            "source/choose.toml",
            RESEARCH.replace("ten times", "two times"),
        ),
    ] {
        let f = setup("narrow");
        let mut owner = f.serve("reserved");
        let child = f
            .client(&format!("{} --detach", args(&f)))
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        owner.checkpoint("reserved");
        fs::write(f.root.path().join(file), changed).unwrap();
        owner.release();
        let refused = child.wait_with_output().unwrap();
        assert!(!refused.status.success());
        assert_eq!(f.json("tho list --json"), json!([]));
        assert!(!f.database().exists());
        f.calls(&[]);
        owner.stop(&f);
    }
}

#[test]
fn a_fresh_identity_cannot_make_an_invalid_final_answer_admissible() {
    let f = setup("narrow");
    complete(&f);
    let mut record = f.record();
    let mut turn: Attempt =
        serde_json::from_value(record["investigation"]["research"].clone()).unwrap();
    let done = turn.completion.take().unwrap();
    let original = response().to_string();

    for answer in [
        original.replacen(r#""id":"local""#, r#""id":"local","id":"local""#, 1),
        original.replace(r#""parent":"start""#, r#""parent":"left""#),
        original.replace(r#""first_difference":0"#, r#""first_difference":4"#),
        original.replace(r#""output":[21]"#, r#""output":[20]"#),
        original.replace(r#""probe":"right""#, r#""probe":"start""#),
    ] {
        assert_ne!(answer, original);
        let fresh = Completion::new(
            &turn,
            done.elapsed_ms,
            done.finished_unix_ms,
            None,
            done.status.clone(),
            done.observation.clone(),
            Disposition::Accepted { answer },
        )
        .unwrap();
        let investigation = &mut record["investigation"];
        investigation["finding"]["selection"]["response_id"] = json!(fresh.response_id);
        investigation["research"]["completion"] = json!(fresh);
        f.replace_record(&record);
        let error = verify(&f.out, true).unwrap_err().to_string();
        assert!(
            error.contains("inconsistent research attempt or response"),
            "{error}"
        );
        assert_eq!(refuse_before_execution(&f.out), error);
    }

    f.calls(ALL);
}
