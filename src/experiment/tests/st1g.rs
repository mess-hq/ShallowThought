//! Captured with f220b6a, init-worker.sh, a Codex executable double named
//! st-fixture and real Go. Only the private destination was removed from
//! paused.json. Reuse the unchanged example files and empty stderr streams.
use super::*;
use crate::experiment::{bundle::Bundle, store::Journal};

fn copy_bundle() -> TempDir {
    let root = tempdir().unwrap();
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/experiment/tests/st1g");
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/dedup");

    for name in [
        "record.json",
        "record.sha256",
        "report.txt",
        "submission.json",
        "version.stdout",
        "baseline.stdout",
        "baseline-time.stdout",
        "candidate-time.stdout",
    ] {
        fs::copy(fixture.join(name), root.path().join(name)).unwrap();
    }

    fs::copy(
        fixture.join("baseline.stdout"),
        root.path().join("candidate.stdout"),
    )
    .unwrap();

    for (file, role) in [
        ("contract.json", "contract.json"),
        ("evaluate.sh", "evaluate.sh"),
        ("evaluator.go", "evaluator"),
        ("baseline.go", "baseline"),
        ("ordered.go", "candidate"),
    ] {
        fs::copy(example.join(file), root.path().join(role)).unwrap();
    }

    for step in Step::ORDER {
        fs::write(root.path().join(format!("{}.stderr", step.name())), []).unwrap();
    }

    root
}

#[test]
fn paused_journal_and_historical_assignment_ids() {
    let raw = include_str!("st1g/paused.json").trim_end();
    let j: Journal = serde_json::from_str(raw).unwrap();
    assert_eq!(serde_json::to_string(&j).unwrap(), raw);
    assert_eq!(j.managed, Some(store::Managed::Paused));
    assert!(j.completed.is_empty() && j.approved_candidate_sha256.is_none());
    let plan = j.plan.as_ref().unwrap();
    plan.verify(&j.input_sha256).unwrap();
    worker::verify(&j.worker_attempts, plan, j.deadline_ms, &j.input_sha256).unwrap();
    let mut inputs = j.input_sha256.clone();
    inputs.remove("candidate");
    inputs.remove("submission.json");
    plan.verify(&inputs).unwrap();
    assert_eq!(
        plan.plan_id,
        "ce1ec6afe049d52241bae23339214c2e38d330e028268956bf5d0f9f82035252"
    );
    for (runtime, id) in [
        (
            "scripted-ordered",
            "1e0b981a059ad7ac9f54f464bae06c69f7b6930e22d368b5853b79c1f04b959c",
        ),
        (
            "scripted-sorted",
            "fe1d7ae3523acee31a424224016fdd949c5232584303951c4c8b11b9b5e68a3f",
        ),
    ] {
        let mut p = serde_json::to_value(plan).unwrap();
        p["effective"]["assignment"]
            .as_object_mut()
            .unwrap()
            .remove("codex");
        p["effective"]["assignment"]["runtime"] = json!(runtime);
        p["effective"]["assignment"]["max_attempts"] = json!(2);
        p["effective"]["max_elapsed_seconds"] = json!(270);
        p["sources"]["environment_max_elapsed_seconds"] = json!(270);
        p["plan_id"] = json!(id);
        serde_json::from_value::<plan::Plan>(p)
            .unwrap()
            .verify(&inputs)
            .unwrap();
    }
}

#[test]
fn previous_claude_policy_verifies_but_cannot_spend_a_new_grant() {
    // 919ae91 used the same inputs with a Claude double. Replay compares
    // the regenerated report byte for byte, including the controls text.
    let files = copy_bundle();
    let mut saved = Saved::open(files.path()).unwrap();
    let plan = saved.record.plan.as_mut().unwrap();
    plan.effective.assignment.as_mut().unwrap().runtime = serde_json::from_value(json!({
        "runtime": "claude",
        "provider": {
            "executable_sha256": bundle::digest(b"st-fixture"),
            "cli_version": "2.1.353",
            "model": "claude-sonnet-4-6",
            "policy": "restricted-print-v1"
        }
    }))
    .unwrap();
    plan.sources.environment_sha256 =
        Some("52fe3f38a6d892e5f8db8b5a2106005fdf58700f1145ad9b7fafcc8c445b2d07".into());
    plan.plan_id = "fd66c54e44e645078a5aec586edfdf58d90c946bd62acc6924a4db5cdc08df9f".into();
    let inputs = saved.experiment.inputs.digests();
    plan.verify(&inputs).unwrap();

    // Hold the executable, model, version and ceiling fixed. Only the
    // adapter's policy changes. A new grant must match the checked plan.
    let operator: worker::Operator = serde_json::from_value(json!({
        "claude": {
            "executable": "st-fixture",
            "cli_version": "2.1.353",
            "model": "claude-sonnet-4-6"
        }
    }))
    .unwrap();
    let grant: worker::Launch = serde_json::from_value(json!({
        "grant": "claude",
        "operator": operator,
        "ceiling": plan.effective.max_elapsed_seconds,
        "login": { "home": files.path() }
    }))
    .unwrap();
    let mut current = plan.effective.clone();
    current.assignment.as_mut().unwrap().runtime = operator.runtime().unwrap();
    let checked = plan::Plan::new(current, plan.sources.clone(), &inputs).unwrap();
    assert_ne!(checked.plan_id, plan.plan_id);
    worker::authorize(Some(&checked), Some(&grant)).unwrap();
    assert!(worker::authorize(Some(plan), Some(&grant)).is_err());

    let text = fixed_report(
        &saved.experiment,
        &saved.record,
        &Err(Failure::Missing("version")),
    );
    assert!(text.lines().any(|line| line == concat!(
        "Claude Code CLI 2.1.353 (operator declared), restricted, safe mode, ",
        "no built-in tools or configured MCP, MCP tools denied, managed policy may still apply, ",
        "requested model claude-sonnet-4-6"
    )));
}

/// Both IDs were computed outside this crate from the saved field order.
/// Existing evidence has to keep them and every byte of its report.
#[test]
fn saved_codex_effort_and_an_option_free_claude_keep_their_ids_and_reports() {
    let files = copy_bundle();
    let original = include_str!("st1g/report.txt");
    let codex = "Codex CLI 0.179.0 (operator declared), read-only, requested model test-model";
    let claude = concat!(
        "Claude Code CLI 2.1.353 (operator declared), restricted, safe mode, ",
        "no built-in tools or configured MCP, MCP tools denied, managed policy may still apply, ",
        "requested model claude-sonnet-4-6"
    );
    let usage = "200 output (30 reasoning) tokens\n";
    let estimate = format!("{usage}CLI estimate (USD) unknown, billed charges unknown\n");

    for (runtime, id, expected) in [
        (
            json!({"runtime": "codex", "codex": {
                "executable_sha256": bundle::digest(b"st-fixture"),
                "cli_version": "0.179.0",
                "model": "test-model",
                "sandbox": "read-only",
                "reasoning_effort": "high"
            }}),
            "1875104b0558cc091a2f40166b724a99e9004735fbf80cffe72a40be6423d1fb",
            original.to_owned(),
        ),
        (
            json!({"runtime": "claude", "provider": {
                "executable_sha256": bundle::digest(b"st-fixture"),
                "cli_version": "2.1.353",
                "model": "claude-sonnet-4-6",
                "policy": "restricted-print-v2"
            }}),
            "98055713a27837ca5ee7e149a0ac67a21e5522d1ac5c48214fa26bf05e1942f6",
            original.replace(codex, claude).replace(usage, &estimate),
        ),
    ] {
        let mut saved = Saved::open(files.path()).unwrap();
        let plan = saved.record.plan.as_mut().unwrap();
        let expected = expected.replace(&plan.plan_id, id);
        plan.effective.assignment.as_mut().unwrap().runtime =
            serde_json::from_value(runtime.clone()).unwrap();
        plan.plan_id = id.into();
        plan.verify(&saved.experiment.inputs.digests()).unwrap();
        let assignment = plan.effective.assignment.as_ref().unwrap();
        assert_eq!(json!(assignment.runtime), runtime);

        // Only the outcome line depends on the observations.
        let text = fixed_report(
            &saved.experiment,
            &saved.record,
            &Err(Failure::Missing("version")),
        );
        let settled = |report: &str| report.split_once("Build: ").unwrap().1.to_owned();
        assert_eq!(settled(&text), settled(&expected));
    }
}

#[test]
fn v4_reseals_and_replays_offline() {
    let files = copy_bundle();
    let saved = Saved::open(files.path()).unwrap();
    let mut bundle = Bundle::new(
        &saved.experiment.inputs,
        &saved.record.tho,
        saved.record.plan.as_ref(),
    );
    let record: Value =
        serde_json::from_slice(&fs::read(files.path().join("record.json")).unwrap()).unwrap();
    bundle.include_worker(serde_json::from_value(record["worker"].clone()).unwrap());

    for ((step, capture), row) in saved
        .observations
        .iter()
        .zip(record["attempts"].as_array().unwrap())
    {
        bundle.append(
            *step,
            row["elapsed_ms"].as_u64().unwrap(),
            capture,
            None,
            None,
        );
    }

    bundle.record.verdict = Verdict::Passed;
    let sealed = bundle
        .seal(String::from_utf8(saved.report).unwrap())
        .unwrap();
    assert_eq!(
        sealed,
        "f8ddaa2b7dff847fac44132d25ee39bf193157f98688367fbe3bd68ab841924d"
    );
    assert!(bundle.matches(files.path()).unwrap());

    let mut calls = Vec::new();
    let summary = replay_with(files.path(), |_, step| {
        calls.push(step);
        success(match step {
            Step::Version => "offline evaluator\n",
            Step::Baseline | Step::Candidate => include_str!("st1g/baseline.stdout"),
            _ => panic!("unexpected timing"),
        })
    })
    .unwrap();
    assert!(summary.contains("REPLAY AGREES"));
    assert_eq!(calls, Step::ORDER[..3]);
}
