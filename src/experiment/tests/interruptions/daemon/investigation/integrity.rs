//! Reseal the outer checksum so independent recomputation, not merely file
//! integrity, must detect inconsistent claims and evidence.

use super::*;

#[test]
fn a_matching_follow_up_keeps_the_first_rejection_in_every_review() {
    let f = project("narrow", CAMPAIGN);
    let finding = run(&f);
    let rows = &finding["observations"];
    assert_ne!(rows[0]["actual"], rows[0]["expected"]);
    assert_eq!(rows[1]["actual"], rows[1]["expected"]);

    let saved = Saved::open(&f.out).unwrap();
    let review = Review::saved(&saved).unwrap();
    assert_eq!(review.verdict(), Verdict::Rejected);
    assert!(review.describe().starts_with("REJECTED"));
    assert!(review.failure().is_none());
    let review::Outcome::Investigation { tool, finding } = review.outcome else {
        panic!("expected an aggregate investigation");
    };
    assert_eq!(tool.unwrap(), "tool");
    assert_eq!(finding.correctness, Verdict::Rejected);
    assert_eq!(finding.observations.len(), 2);

    let verified = verify(&f.out, false).unwrap();
    assert!(verified.starts_with("VERIFIED — saved evidence only\nREJECTED\n"));
    assert!(verified.contains("Tool         \"tool\""));
    let replayed = replay_with(&f.out, |_, step| {
        success(&f.file(&format!("{}.stdout", step.name())))
    })
    .unwrap();
    assert!(replayed.contains("Correctness  REJECTED"));
    assert!(replayed.contains("Recorded tool: tool\nReplay tool: tool"));
}

#[test]
fn a_failed_follow_up_preserves_the_rejection_but_prevents_replay() {
    let f = project("broken", CAMPAIGN);
    run(&f);
    let saved = Saved::open(&f.out).unwrap();
    let review = Review::saved(&saved).unwrap();
    assert_eq!(review.verdict(), Verdict::Unresolved);
    assert_eq!(review.finding().unwrap().correctness, Verdict::Rejected);
    assert!(review.failure().is_some());
    assert!(review.describe().contains("follow-up-candidate failed"));
    assert!(refuse_before_execution(&f.out).contains("follow-up-candidate failed"));
}

#[test]
fn copied_evidence_can_be_verified_without_the_project_service_or_toolchain() {
    let f = project("narrow", CAMPAIGN);
    let finding = run(&f);
    let tmp = tempdir().unwrap();
    let copy = tmp.path().join("copy");
    copy_files(&f.out, &copy);
    drop(f);
    verification::check_views(&copy);
    let mut client = command(tmp.path(), "cli");
    let checked = status_json(
        client
            .env("PATH", "")
            .env("THO_TEST_ARGS", "tho verify copy --json")
            .output()
            .unwrap(),
    );
    assert_eq!(checked["investigation"]["finding"], finding);
    assert!(!tmp.path().join(".tho").exists());

    let mut steps = vec![];
    let result = replay_with(&copy, |inputs, step| {
        steps.push(step);

        if step == Step::Version {
            return success("another tool");
        }

        assert_eq!(inputs.checks.spec.cases.len(), 1);
        assert_eq!(inputs.candidate, b"narrow");
        let case = &inputs.checks.spec.cases[0];

        let actual = if step == Step::Candidate {
            "[11]".to_owned()
        } else {
            case.expected.to_string()
        };

        success(&format!(
            r#"[{{"name":"{}","actual":{},"after":{}}}]"#,
            case.name, actual, case.input
        ))
    })
    .unwrap();
    assert!(result.contains("REPLAY AGREES") && result.contains("REJECTED"));
    assert_eq!(steps, Step::INVESTIGATION);
}

#[test]
fn portable_verification_checks_the_budget_and_every_admission_before_replay() {
    let f = project("narrow", CAMPAIGN);
    run(&f);
    let original = f.record();
    let start = original["investigation"]["started_unix_ms"]
        .as_u64()
        .unwrap();
    let deadline = original["investigation"]["deadline_unix_ms"]
        .as_u64()
        .unwrap();

    for (path, update) in [
        ("/investigation/started_unix_ms", json!(start + 1)),
        ("/investigation/deadline_unix_ms", json!(deadline + 1)),
        ("/attempts/0/started_unix_ms", json!(start - 1)),
        ("/attempts/3/started_unix_ms", json!(deadline)),
        ("/attempts/4/started_unix_ms", Value::Null),
    ] {
        let mut changed = original.clone();
        *changed.pointer_mut(path).unwrap() = update;
        f.replace_record(&changed);
        let error = verify(&f.out, true).unwrap_err().to_string();
        assert!(
            error.contains("deadline") || error.contains("admission time"),
            "{error}"
        );
        assert_eq!(refuse_before_execution(&f.out), error);
    }

    let mut reordered = original;
    reordered["attempts"][0]["started_unix_ms"] = json!(start + 1);
    reordered["attempts"][1]["started_unix_ms"] = json!(start);
    f.replace_record(&reordered);
    assert!(refuse_before_execution(&f.out).contains("admission time"));
}

#[test]
fn parent_prediction_observation_selection_and_authority_are_recomputed_before_replay() {
    let f = project("narrow", CAMPAIGN);
    run(&f);
    let original = f.record();

    for (path, update) in [
        ("/investigation/finding/selection/parent", json!("right")),
        (
            "/investigation/finding/selection/parent_observation_sha256",
            json!("0".repeat(64)),
        ),
        ("/investigation/finding/selection/probe", json!("right")),
        ("/investigation/finding/selection/input", json!([3])),
        (
            "/investigation/finding/selection/predictions/local/0",
            json!(50),
        ),
        ("/investigation/finding/observations/0/actual/0", json!(12)),
        ("/investigation/finding/observations/1/after/0", json!(45)),
        ("/investigation/finding/survivors", json!(["plain"])),
        ("/investigation/finding/unchecked", json!([])),
        ("/investigation/finding/largest_groups/right", json!(1)),
        (
            "/investigation/finding/contradicted_by/leftward",
            json!("start"),
        ),
        (
            "/investigation/finding/stop_reason",
            json!("experiment_limit"),
        ),
        ("/investigation/approved_plan_id", json!("d".repeat(64))),
        ("/investigation/closed", json!("timeout")),
        (
            "/plan/effective/investigation/predictions/plain/right/0",
            json!(77),
        ),
        ("/attempts/4/id", original["attempts"][0]["id"].clone()),
        ("/attempts/4/id", json!("invalid")),
        ("/attempts/1/probe", json!("right")),
        ("/attempts/3/step", json!("baseline-time")),
        ("/attempts/3/probe", json!("right")),
        ("/version", json!(2)),
        ("/verdict", json!("passed")),
    ] {
        let mut changed = original.clone();
        *changed.pointer_mut(path).unwrap() = update;
        assert_ne!(original, changed);
        f.replace_record(&changed);
        assert!(verify(&f.out, false).is_err(), "{path}");
        refuse_before_execution(&f.out);
    }

    // Also change a raw capture, recomputing both ordinary integrity hashes.
    for (index, name, old, new) in [
        (2, "candidate.stdout", "[11]", "[12]"),
        (4, "follow-up-candidate.stdout", "[20]", "[21]"),
        (4, "follow-up-candidate.stdout", "[2]", "[0]"),
    ] {
        let raw = f.file(name);
        let changed = raw.replace(old, new);
        assert_ne!(raw, changed);
        fs::write(f.out.join(name), &changed).unwrap();
        let mut record = original.clone();
        record["attempts"][index]["stdout_sha256"] = json!(bundle::digest(changed.as_bytes()));
        f.replace_record(&record);
        assert!(verify(&f.out, true).is_err());
        refuse_before_execution(&f.out);
        fs::write(f.out.join(name), raw).unwrap();
    }

    f.replace_record(&original);
    let raw = f.file("candidate.stdout");
    fs::remove_file(f.out.join("candidate.stdout")).unwrap();
    assert!(verify(&f.out, false).is_err());
    assert!(refuse_before_execution(&f.out).contains("candidate.stdout"));
    fs::write(f.out.join("candidate.stdout"), raw).unwrap();
    fs::write(f.out.join("report.txt"), "different finding").unwrap();
    assert!(refuse_before_execution(&f.out).contains("report.txt"));
}

#[test]
fn a_repeated_key_is_refused_before_replay_wherever_a_reader_could_pick_either_value() {
    let f = project("narrow", CAMPAIGN);
    run(&f);
    let original = f.file("record.json");

    // Each entry comes before the original, which an ordinary map would keep.
    for (map, entry) in [
        (r#""plain": {"#, r#""right": [77]"#),
        (r#""plain": {"#, r#""right": [30]"#),
        (r#""plain": {"#, r#""\u0072ight": [77]"#),
        (
            r#""investigation": {
        "question": "Which other byte, if any, changes?",
        "first": "start",
        "rule": "minimax-v1",
        "predictions": {"#,
            r#""plain": {"left": [1], "right": [1], "start": [1]}"#,
        ),
        (
            r#""input": [
          2
        ],
        "predictions": {"#,
            r#""local": [50]"#,
        ),
        (r#""contradicted_by": {"#, r#""plain": "left""#),
        (r#""largest_groups": {"#, r#""left": 2"#),
        (r#""input_sha256": {"#, r#""baseline": "changed""#),
    ] {
        f.reseal(&repeat_key(&original, map, entry));
        let error = refuse_before_execution(&f.out);
        assert!(error.contains("repeated key"), "{entry}: {error}");
        assert_eq!(verify(&f.out, true).unwrap_err().to_string(), error);
    }

    f.reseal(&original);
    verify(&f.out, true).unwrap();
    let replayed = replay_with(&f.out, |_, step| {
        success(&f.file(&format!("{}.stdout", step.name())))
    });
    assert!(replayed.unwrap().contains("REPLAY AGREES"));
}

#[test]
fn fresh_disagreement_does_not_authorize_a_different_second_experiment() {
    let f = project("narrow", CAMPAIGN);
    run(&f);
    for (step, name, old, new, calls) in [
        (Step::Candidate, "candidate.stdout", "[11]", "[12]", 3),
        (Step::Candidate, "candidate.stdout", "[1]", "[2]", 3),
        (
            Step::FollowUpCandidate,
            "follow-up-candidate.stdout",
            "[20]",
            "[21]",
            5,
        ),
        (
            Step::FollowUpCandidate,
            "follow-up-candidate.stdout",
            "[2]",
            "[1]",
            5,
        ),
    ] {
        let mut invoked = vec![];
        let error = replay_with(&f.out, |_, current| {
            invoked.push(current);

            if current == step {
                return success(&f.file(name).replace(old, new));
            }

            success(&f.file(&format!("{}.stdout", current.name())))
        })
        .unwrap_err();
        assert!(matches!(error, Error::Disagreement(_)));
        assert_eq!(invoked, &Step::INVESTIGATION[..calls]);
    }
}

#[test]
fn the_owner_rechecks_the_approved_plan_before_acceptance() {
    let f = project("narrow", CAMPAIGN);
    let mut owner = f.serve("reserved");
    let preview: Value = serde_json::from_str(
        &definition::preview(
            Some(f.root.path().join("source/tho.toml")),
            &Selected::BuiltIn,
            "choose",
            true,
        )
        .unwrap(),
    )
    .unwrap();
    let id = preview["plan_id"].as_str().unwrap();
    let mut client = f.client(&format!(
        "tho run choose --project source/tho.toml --approve-plan {id} --out result --detach"
    ));
    let child = client
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    owner.checkpoint("reserved");
    fs::write(
        f.root.path().join("source/choose.toml"),
        CAMPAIGN.replace("[21]", "[40]"),
    )
    .unwrap();
    owner.release();
    let refused = child.wait_with_output().unwrap();
    assert!(!refused.status.success());
    assert!(String::from_utf8_lossy(&refused.stderr).contains("--approve-plan"));
    assert_eq!(f.json("tho list --json"), json!([]));
    assert!(!f.database().exists());
    f.calls(&[]);
    owner.stop(&f);
}
