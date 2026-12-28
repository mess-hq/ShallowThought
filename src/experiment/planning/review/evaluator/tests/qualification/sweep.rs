//! Build the approved Sweep plan through the normal planning and review
//! journals. Only test data is copied. The source never leaves the reply.

use std::fs;
use std::num::NonZeroU64;

use super::*;
use crate::experiment::{
    planning::{self, Launches, Need, contract::Role as Step},
    reviewed_controls::SWEEP,
    session::Brief,
};

const CORRECTION: &str = "Make this a feasibility check only. Keep all filesystem checks.";
const AUTHOR_STDIN: &str = "db61f91f7eaefc85d9a8b4ea152aa280536cd9755a0f361511cc9532cef58e8f";

pub(super) fn home(name: &'static str) -> Home {
    let fixture = Fixture::sweep(name);
    let plan: Value = serde_json::from_str(fixture.plan).unwrap();
    let lab = approved(plan);
    let answer = json!({
        "kind":"evaluator", "source":fixture.source,
        "checks":fixture.claim, "coverage":fixture.coverage,
        "can_answer":"Whether user-space samples separate polling from construction.",
        "inputs":[{"name":"observations","unit":"scans","description":"All scans in both workloads."}],
        "missing_data":"Block when a scan is missing or ambiguous."
    });
    Home::author(lab, &answer, |record| {
        assert_eq!(record.version, 2);
        assert_eq!(record.inputs.binding, Some(SWEEP.verified().unwrap()));
        assert_eq!(record.inputs.stdin_sha256, AUTHOR_STDIN);
        assert_eq!(
            record.draft.as_ref().unwrap().source_sha256,
            fixture.source_sha256
        );
        Association::assign(fixture, record, matches!(name, CORRECTED | LAST))
    })
}

pub(super) fn runner() -> Double {
    Double::new(
        Fixture::sweep(CORRECTED).source_sha256,
        Fixture::sweep(LAST).source_sha256,
        double::sweep::response,
    )
}

fn approved(plan: Value) -> Lab {
    let mut initial = plan.clone();
    initial["kind"] = json!("proposal");
    initial["decision"] = json!("Decide whether polling explains the repeatable CPU gap.");
    initial["stop"] =
        json!("Attribute the repeatable gap to polling if its frames dominate on tree.");
    let lab = proposed(&initial);
    let rejected = lab.send(Role::Methodology, "", assessment(&initial, false));
    assert!(rejected.confirm(Choice::Approve, true).is_err());
    let revision = lab.send(
        Role::Change,
        CORRECTION,
        json!({"kind":"revision", "summary":"Check feasibility only.", "plan":plan}),
    );
    assert_eq!(revision.number(), 2);
    let review = lab.send(Role::Methodology, "", assessment(&plan, true));
    review
        .confirm(Choice::Approve, true)
        .unwrap()
        .commit(&lab.home)
        .unwrap();
    lab
}

fn assessment(plan: &Value, supported: bool) -> Value {
    let mut assessment = json!({
        "kind":"assessment", "outcome":"supported", "decision":plan["decision"],
        "conclusion":"Whether samples distinguish polling from construction.",
        "limits":"Repeatability, kernel attribution and the value of tuning.",
        "alternative":"Construction or unobserved system work could produce the same gap.",
        "decision_test":"Indistinguishable frames mean profiling needs refinement. Hold tuning.",
        "question":"",
        "findings":[{"severity":"limitation","target":"plan.resources","constraint":"",
            "consequence":"A single host limits generalization.",
            "repair":"Describe this as a local feasibility check.","basis":"design","citations":[]}]
    });

    if !supported {
        assessment["outcome"] = json!("revision_needed");
        assessment["findings"][0] = json!({
            "severity":"blocker","target":"plan.comparisons[1].measure","constraint":"",
            "consequence":"One pair per workload leaves run variation unresolved.",
            "repair":"Check whether profiles separate polling from construction.",
            "basis":"design","citations":[]
        });
    }

    assessment
}

fn proposed(initial: &Value) -> Lab {
    let directory = excerpts();
    let project = directory.path().canonicalize().unwrap();
    let brief = Brief::new(
        "Why does Sweep use more CPU than gdu on Linux tree summaries?",
        Some("Keep identity and automount checks. Explain the gap before tuning anything. Only user-space sampling is available."),
        true,
    ).unwrap();
    let mut lab = Lab::question(&brief, Some(&project));
    let mut job = planning::Preview::freeze(
        &lab.draft(),
        &lab.home,
        true,
        Launches::fixture(lab.launch(), Need::Both),
        lab.home.clone().into(),
    )
    .unwrap()
    .grant()
    .unwrap();
    let mut journal = lab.propose(&job).unwrap();
    let start = journal.record.accepted_ms;
    let mut selection = reply(&Value::Null);
    selection.message = Ok(json!({"version":1,"ids":["s002","s003","s004","s005"]}).to_string());

    for (i, step, response) in [
        (0, Step::Select, selection),
        (1, Step::Propose, reply(initial)),
    ] {
        journal.record.begin(step, start + i).unwrap();
        journal.save().unwrap();
        let id = journal.record.attempts.last().unwrap().id.clone();
        journal
            .record
            .complete(&id, response, 1, start + i + 1, &mut job.excerpts)
            .unwrap();
        journal.save().unwrap();
    }

    assert!(journal.record.answer().is_some());
    lab.proposal = job.id().into();
    lab
}

/// Same four selected excerpts as the release double in planning/terminal.py.
fn excerpts() -> tempfile::TempDir {
    let project = tempfile::tempdir().unwrap();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("examples");
    let source = root.join("planning/fixture");
    fs::create_dir(project.path().join("src")).unwrap();

    for file in [
        "README.md",
        "issue.md",
        "src/coordinator.rs",
        "synthetic.md",
    ] {
        fs::copy(source.join(file), project.path().join(file)).unwrap();
    }

    let archived = fs::read_to_string(root.join("sweep-92/archive/linux-arm64-vm.tsv")).unwrap();
    let rows = archived
        .split_inclusive('\n')
        .filter(|line| {
            line.starts_with("fixture\t")
                || line.starts_with("tree\tsummary\ttrial\t")
                || line.starts_with("wide\tsummary\ttrial\t")
        })
        .collect::<String>();
    assert_eq!(rows.lines().count(), 41);
    fs::write(project.path().join("summary.tsv"), rows).unwrap();
    project
}

#[test]
fn sweep_uses_the_saved_public_request_and_separate_private_assignment() {
    let home = home(CORRECTED);
    let saved = home.lab.read();
    let view = saved.evaluator(None, Part::Checks);
    println!("{view}");
    assert_eq!(
        saved.qualification(None, None).eligible.err(),
        Some(Obstacle::Unassigned)
    );
    assert!(view.contains("17 synthetic cases"));
    assert!(view.contains("No trusted private assignment for this submission"));
    assert!(view.contains("No reviewed execution path for this saved draft"));
    assert!(!view.contains("256"));
    assert_eq!(view, saved.evaluator(Some(1), Part::Checks));
    assert!(
        saved
            .qualification(None, Some(&home.trust))
            .eligible
            .is_ok()
    );
    assert_eq!(home.counts(), (0, 0, 0));
}

pub(super) fn assert_result(read: &replay::Reading, name: &str) {
    use controls::{Judgment, Kind, Outcome, State};

    let text = read.report();
    let verified = read.result.as_ref().unwrap();
    assert_eq!(verified.suite_sha256, SWEEP.suite_sha256);
    assert_eq!(verified.plan_sha256, SWEEP.plan_sha256);
    let finding = &verified.findings[0];
    assert_eq!(finding.program, name);
    assert_eq!(finding.judgments.len(), 17);
    assert!(text.contains("SIMULATION ONLY"));
    assert!(text.contains("No draft qualified or review waived"));

    if name == CORRECTED {
        assert_eq!(finding.outcome(), Outcome::Passed);
        assert!(text.contains("17/17 · PASSED THE LISTED CONTROLS"));
        return;
    }

    assert_eq!(finding.outcome(), Outcome::Failed);
    assert!(text.contains("15/17 · FAILED A CONTROL"), "{text}");
    assert_eq!(finding.decisive.as_deref(), Some("tree-failed-then-ok"));

    for (id, kind, state, cited) in [
        (
            "tree-failed-then-ok",
            Kind::State,
            State::Holds,
            ["o1", "o2"],
        ),
        (
            "tree-ok-then-failed",
            Kind::Citation,
            State::Blocked,
            ["o2", "o5"],
        ),
    ] {
        let Judgment::Mismatch(rows) = &finding.judgments[id] else {
            panic!("unreported difference in {id}");
        };
        let first = &rows[0];
        assert_eq!(first.check, "tree_frames_distinguishable");
        assert_eq!(first.kind, kind);
        assert_eq!(first.expected.state, State::Blocked);
        assert_eq!(
            first.expected.observations,
            ["o1", "o2", "o5"].map(String::from).into()
        );
        assert_eq!(first.observed.state, state);
        assert_eq!(first.observed.observations, cited.map(String::from).into());
    }

    let mut report = text.as_str();

    for marker in [
        "Decisive case   tree-failed-then-ok",
        "Two Sweep scans claim the same tree round and one of them failed.",
        r#"Approved text   plan.resources · "one pair per workload""#,
        r#"plan.stop · "Stop if totals differ or checks fail.""#,
        "Required check  tree_frames_distinguishable",
        "Expected        blocked · cites o1 o2 o5",
        "Observed        holds · cites o1 o2",
        "Also not met    tree-ok-then-failed",
        "Required check  tree_frames_distinguishable",
        "Expected        blocked · cites o1 o2 o5",
        "Observed        blocked · cites o2 o5",
    ] {
        report = report
            .split_once(marker)
            .unwrap_or_else(|| panic!("missing {marker} in {text}"))
            .1;
    }
}

#[test]
fn simulated_sweep_stdout_refuses_the_fixture_cap_before_confirmation() {
    let mut home = home(CORRECTED);
    let mut double = runner();
    let mut prompts = 0;
    let path = home.lab.home.join("drafts.sqlite3");
    let before = fs::read(&path).unwrap();
    let preview = home.preview().unwrap();
    assert_eq!(preview.assignment.pins.run.stdout_bytes.get(), 4096);
    assert_eq!(preview.budget.trials, 17);
    let minimum = controls::stdout_floor(SWEEP.public.declaration, &preview.format).unwrap();
    assert_eq!(minimum, 434);

    for cap in [256, minimum - 1] {
        home.trust.policy.as_mut().unwrap().pins.run.stdout_bytes = NonZeroU64::new(cap).unwrap();
        let attempt = home.preview().and_then(|terms| {
            let (answer, _) = terms.confirm(&home, &["4824821"], || prompts += 1);
            let owner = home.owner();
            let ticket = owner.admit(&answer.unwrap())?;
            owner.drive(&ticket, &mut double, |_| Ok(()))
        });
        let error = attempt.unwrap_err();
        assert!(matches!(&error, Failure::Blocked(obstacle)
            if *obstacle == Obstacle::Output { minimum, cap }));
        assert_eq!(prompts, 0);
        assert!(double.calls.is_empty());
        assert_eq!(home.counts(), (0, 0, 0));
        assert!(idle(&home.lab.db()).unwrap());
        assert_eq!(fs::read(&path).unwrap(), before);
        println!("SIMULATION ONLY · {error} · 0 prompts, grants, reservations or dispatches");
    }

    // The envelope omits all values and citations. Fitting it establishes
    // neither that a complete reply fits nor that a grant has been issued.
    home.trust.policy.as_mut().unwrap().pins.run.stdout_bytes = NonZeroU64::new(minimum).unwrap();
    assert!(home.preview().is_ok());
    home.trust.policy.as_ref().unwrap().revoke();
    assert!(matches!(
        home.preview(),
        Err(Failure::Blocked(Obstacle::Unavailable))
    ));
    assert_eq!(home.counts(), (0, 0, 0));
}
