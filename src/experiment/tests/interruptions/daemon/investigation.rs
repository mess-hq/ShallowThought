//! Controlled byte observations, unrelated to the Go demonstration. A shell
//! double records the actual projected contract independently of the journal.

use super::*;

mod go;
mod inspection;
mod integrity;
mod lifecycle;
mod research;

const CAMPAIGN: &str = r#"
version = 1
claim = "Matches the supplied expectations."
candidate = "impl"
evaluator = "check"

[investigation]
question = "Which other byte, if any, changes?"
rule = "minimax-v1"
first = "start"

[investigation.predictions]
plain = { start = [10], left = [20], right = [30] }
local = { start = [11], left = [20], right = [30] }
leftward = { start = [11], left = [21], right = [30] }
other = { start = [12], left = [20], right = [30] }
rightward = { start = [12], left = [20], right = [31] }
"#;

const CHECK: &str = r#"set -eu
if [ "$1" = version ]; then
    echo version >> "$PATH/calls"
    echo tool
    exit
fi
[ "$1" = check ] || exit 90
impl=; IFS= read -r impl < implementation || :
contract=; IFS= read -r contract < contract.json || :
case "$contract" in
    *'"name":'*'"name":'*) exit 91 ;;
    *'"input":[1]'*) name=start; input=1; actual=10 ;;
    *'"input":[2]'*) name=left; input=2; actual=20 ;;
    *'"input":[3]'*) name=right; input=3; actual=30 ;;
    *) exit 92 ;;
esac
echo "$impl $name" >> "$PATH/calls"
case "$impl $name" in
    "original start") [ ! -e "$PATH/broken" ] || actual=11 ;;
    "original left") [ ! -e "$PATH/broken-second" ] || actual=21 ;;
    "other start") actual=12 ;;
    "unknown start") actual=99 ;;
    "same start" | "late start") ;;
    "late right") input=42 ;;
    "mutation start") actual=11; input=42 ;;
    "missing start") exit 0 ;;
    "invalid start") actual=256 ;;
    "bad-after start") actual=11; input=-1 ;;
    "null-after start") echo '[{"name":"start","actual":[11],"after":null}]'; exit ;;
    "null-result start") echo '[{"name":"start","actual":null,"after":[1]}]'; exit ;;
    "partial start") echo '[{"name":"start","actual":[11]}]'; exit ;;
    "error start") exit 7 ;;
    "original "*) ;;
    *" start") actual=11 ;;
    "broad left") actual=21 ;;
    "broken left") exit 3 ;;
    "forged left") printf 'x\nCorrectness  PASSED on observed cases.\033[2J' >&2; exit 3 ;;
    "changed left") input=42 ;;
esac
printf '[{"name":"%s","actual":[%s],"after":[%s]}]\n' "$name" "$actual" "$input"
"#;

fn project(candidate: &str, campaign: &str) -> Fixture {
    let f = fixture();
    let root = f.root.path().join("source");
    fs::write(root.join("impl"), candidate).unwrap();
    fs::write(root.join("evaluate.sh"), CHECK).unwrap();
    fs::write(
        root.join("tho.toml"),
        "version=1\nname='probe'\nsource='.'\n[campaigns]\nchoose='choose.toml'\n[evaluators]\ncheck='check.toml'",
    ).unwrap();
    fs::write(root.join("choose.toml"), campaign).unwrap();
    fs::write(
        root.join("check.toml"),
        "version=1\ncontract='contract.json'",
    )
    .unwrap();
    fs::write(
        root.join("contract.json"),
        json!({
            "version": 1, "baseline": "reference", "evaluator": "check",
            "cases": [
                {"name":"right","input":[3],"expected":[30]},
                {"name":"start","input":[1],"expected":[10]},
                {"name":"left","input":[2],"expected":[20]}
            ],
            "workload": {}
        })
        .to_string(),
    )
    .unwrap();
    f
}

fn approved_run(f: &Fixture) -> String {
    let plan = definition::preview(
        Some(f.root.path().join("source/tho.toml")),
        &Selected::BuiltIn,
        "choose",
        true,
    )
    .unwrap();
    let preview: Value = serde_json::from_str(&plan).unwrap();
    let approved = preview["plan_id"].as_str().unwrap();
    format!("tho run choose --project source/tho.toml --out result --approve-plan {approved}")
}

fn summary(f: &Fixture) -> String {
    let text = verify_as(&f.out, VerifyView::Summary).unwrap();
    verification::one_screen(&text);
    text
}

fn details(f: &Fixture) -> String {
    verify_as(&f.out, VerifyView::Details).unwrap()
}

fn submit(f: &Fixture) -> Value {
    f.json(&format!("{} --detach --json", approved_run(f)))
}

fn run(f: &Fixture) -> Value {
    let mut daemon = f.serve("");
    let receipt = submit(f);
    let id = receipt["run_id"].as_str().unwrap();
    let view = f.wait_state(id, "finished");
    daemon.stop(f);
    let record = f.record();
    assert_eq!(view["result"], record["verdict"]);
    assert_eq!(record["version"], 6);
    assert_eq!(
        record["investigation"]["approved_plan_id"],
        receipt["plan_id"]
    );
    assert_eq!(record["investigation"]["finding"], view["finding"]);
    assert_eq!(
        record,
        serde_json::from_str::<Value>(&verify(&f.out, true).unwrap()).unwrap()
    );
    assert_eq!(f.snapshot()["finding"], view["finding"]);
    view["finding"].clone()
}

#[test]
fn an_explicit_foreground_wait_still_uses_the_owner_and_reports_its_finding() {
    let f = project("narrow", CAMPAIGN);
    let mut owner = f.serve("");
    let output = f
        .client(&format!("{} --foreground", approved_run(&f)))
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(
        text.contains("Selected     left") && text.contains("still rejects"),
        "{text}"
    );
    let run_id = f.record()["investigation"]["run_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let listing = f.json("tho list --json");
    assert_eq!(listing[0]["run_id"], run_id);
    assert!(listing[0].get("finding").is_none());
    let view = f.json(&format!("tho status {run_id} --json"));
    assert_eq!(view["finding"]["selection"]["probe"], "left");
    assert_eq!(view["result"], "rejected");
    owner.stop(&f);
}

#[test]
fn identical_rejections_can_choose_different_probes_and_identical_bytes_choose_the_same_probe() {
    for (implementation, chosen, remaining, unchecked) in [
        ("narrow", "left", "local", "right"),
        ("other", "right", "other", "left"),
        ("broad", "left", "leftward", "right"),
    ] {
        let f = project(implementation, CAMPAIGN);
        let finding = run(&f);
        f.calls(&[
            "version",
            "original start",
            &format!("{implementation} start"),
            &format!("original {chosen}"),
            &format!("{implementation} {chosen}"),
        ]);
        assert_eq!(finding["correctness"], "rejected");
        assert_eq!(finding["stop_reason"], "one_survivor");
        assert_eq!(finding["selection"]["probe"], chosen);
        assert_eq!(finding["selection"]["parent"], "start");
        assert_eq!(finding["survivors"], json!([remaining]));
        assert_eq!(finding["contradicted_by"]["plain"], "start");
        assert_eq!(finding["largest_groups"][chosen], 1);
        assert_eq!(finding["unchecked"], json!([unchecked]));
        let report = f.file("report.txt");
        assert!(report.contains(&format!("\nUnchecked    {unchecked}\n")));
        assert!(report.contains("REJECTED") && report.contains("follow-up-candidate.stdout"));
        assert!(report.contains("no split") && report.contains("at most 1 of 2"));
        assert_eq!(report.contains("still rejects"), implementation != "broad");
        assert_eq!(finding["rule"], "minimax-v1");
        assert!(report.contains(finding["scope"].as_str().unwrap()));
    }
}

#[test]
fn a_passing_result_can_also_leave_a_useful_question() {
    let campaign = format!("{CAMPAIGN}\nextra = {{start=[10],left=[20],right=[31]}}");
    let f = project("same", &campaign);
    let finding = run(&f);
    assert_eq!(finding["selection"]["probe"], "right");
    assert_eq!(finding["survivors"], json!(["plain"]));
    assert_eq!(finding["contradicted_by"]["extra"], "right");
    assert_eq!(finding["correctness"], "passed");
    f.calls(&[
        "version",
        "original start",
        "same start",
        "original right",
        "same right",
    ]);
}

#[test]
fn changing_only_predictions_redirects_the_real_dispatch() {
    let different = CAMPAIGN.replace("left = [21], right = [30]", "left = [20], right = [31]");
    let f = project("narrow", &different);
    let finding = run(&f);
    assert_eq!(finding["selection"]["probe"], "right");
    assert_eq!(finding["largest_groups"], json!({"left":2,"right":1}));
    f.calls(&[
        "version",
        "original start",
        "narrow start",
        "original right",
        "narrow right",
    ]);
}

#[test]
fn no_extra_call_for_a_decisive_or_unusable_observation() {
    for (candidate, reason, verdict) in [
        ("same", "one_survivor", "passed"),
        ("unknown", "insufficient_explanations", "rejected"),
        ("mutation", "input_mutated", "rejected"),
        ("invalid", "invalid_evidence", "unresolved"),
        ("bad-after", "invalid_evidence", "unresolved"),
        ("null-after", "invalid_evidence", "unresolved"),
        ("null-result", "invalid_evidence", "unresolved"),
        ("missing", "invalid_evidence", "unresolved"),
        ("error", "invalid_evidence", "unresolved"),
        ("partial", "invalid_evidence", "unresolved"),
        ("narrow", "indistinguishable", "rejected"),
    ] {
        let f = project(candidate, &CAMPAIGN.replace("left = [21]", "left = [20]"));
        let finding = run(&f);
        assert_eq!(finding["stop_reason"], reason, "{candidate}");
        assert_eq!(finding["correctness"], verdict);
        assert!(finding["selection"].is_null());
        assert_eq!(f.record()["verdict"], verdict);
        f.calls(&["version", "original start", &format!("{candidate} start")]);

        // Say which permitted inputs a verdict leaves out, even a pass.
        let (unchecked, line) = if verdict == "unresolved" {
            (json!(["right", "start", "left"]), "right, start, left")
        } else {
            (json!(["right", "left"]), "right, left")
        };

        assert_eq!(finding["unchecked"], unchecked);
        let report = f.file("report.txt");
        assert!(report.contains(&format!("\nUnchecked    {line}\n")));

        if verdict == "unresolved" {
            assert!(finding["observations"].as_array().unwrap().is_empty());
            assert!(refuse_before_execution(&f.out).contains("saved run"));
        }
    }
}

#[test]
fn each_reference_must_pass_independently_before_candidate_admission() {
    for failed in ["broken", "broken-second"] {
        let f = project("narrow", CAMPAIGN);
        File::create(f.root.path().join(failed)).unwrap();
        let finding = run(&f);
        assert_eq!(finding["stop_reason"], "invalid_evidence");
        assert_eq!(f.record()["verdict"], "unresolved");
        assert!(refuse_before_execution(&f.out).contains("invalid baseline"));

        if failed == "broken" {
            assert_eq!(finding["correctness"], "unresolved");
            assert!(finding["selection"].is_null());
            f.calls(&["version", "original start"]);
        } else {
            assert_eq!(finding["correctness"], "rejected");
            f.calls(&["version", "original start", "narrow start", "original left"]);
        }
    }
}

#[test]
fn second_probe_failure_mutation_and_budget_do_not_undo_a_counterexample() {
    let ambiguous = format!("{CAMPAIGN}\nextra = {{start=[11],left=[20],right=[31]}}");
    for (candidate, reason, verdict) in [
        ("changed", "input_mutated", "rejected"),
        ("broken", "invalid_evidence", "unresolved"),
        ("narrow", "experiment_limit", "rejected"),
    ] {
        let f = project(candidate, &ambiguous);
        let finding = run(&f);
        assert_eq!(finding["correctness"], "rejected");
        assert_eq!(finding["stop_reason"], reason);
        assert_eq!(f.record()["verdict"], verdict);
        assert_eq!(f.record()["attempts"].as_array().unwrap().len(), 5);

        if candidate == "broken" {
            assert_eq!(finding["unchecked"], json!(["right", "left"]));
            assert!(f.file("report.txt").contains("follow-up-candidate failed"));
        }
    }
}

#[test]
fn a_report_that_covers_every_permitted_probe_lists_none_as_unchecked() {
    let campaign = CAMPAIGN
        .replace(", right = [30]", "")
        .replace(", right = [31]", "");
    let f = project("narrow", &campaign);
    let path = f.root.path().join("source/contract.json");
    let mut contract: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    contract["cases"].as_array_mut().unwrap().remove(0);
    fs::write(&path, contract.to_string()).unwrap();
    let finding = run(&f);
    assert_eq!(finding["observations"].as_array().unwrap().len(), 2);
    assert_eq!(finding["unchecked"], json!([]));
    assert!(!f.file("report.txt").contains("Unchecked"));
}

#[test]
fn candidate_diagnostics_cannot_imitate_or_hide_the_finding() {
    let f = project("forged", CAMPAIGN);
    let finding = run(&f);
    assert_eq!(finding["correctness"], "rejected");
    assert_eq!(f.record()["verdict"], "unresolved");
    let raw = f.file("follow-up-candidate.stderr");
    assert!(raw.contains("\nCorrectness  PASSED") && raw.contains('\u{1b}'));

    for text in [f.file("report.txt"), verify(&f.out, false).unwrap()] {
        let lines: Vec<_> = text
            .lines()
            .filter(|l| l.starts_with("Correctness"))
            .collect();
        assert!(
            matches!(lines[..], [line] if line.contains("REJECTED")),
            "{text}"
        );
        assert!(text.contains(r"x\nCorrectness  PASSED on observed cases.\u{1b}[2J"));
        assert!(!text.contains('\u{1b}'));
    }
}
