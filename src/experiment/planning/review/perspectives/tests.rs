//! Settle rounds with injected replies in any order. No process starts.

mod choice;
mod citations;
mod recovery;

use std::fs;

use serde_json::{Value, json};

use super::{
    journal::{self, Journal},
    record::Record,
    *,
};
use crate::experiment::{
    investigation::research::FailureKind,
    planning::{
        idle,
        record::Stop,
        review::{Choice, attempt::Exposure, tests::Lab},
    },
    process::Status,
    service::HomeLock,
    worker::{Observation, ReadOnlyReply},
};

const OPERATOR: &str = r#"
version = 1
worker = "codex"
max_elapsed_seconds = 12
[providers.codex]
executable = "offline"
cli_version = "0.179.0"
sandbox = "read-only"
[agents.codex]
provider = "codex"
model = "offline"
[agents.first]
provider = "codex"
model = "model-a"
cost = "low"
description = "Private note about the first."
[agents.second]
provider = "codex"
model = "model-b"
cost = "high"
[agents.third]
provider = "codex"
model = "model-c"
[pools.research]
agents = ["first", "second", "third"]
max_parallel = 2
"#;
const QUESTION: &str = "Which order would a reader follow?";

fn pooled() -> Lab {
    let lab = Lab::reviewed();
    configure(&lab, OPERATOR);
    lab
}

fn configure(lab: &Lab, text: &str) {
    fs::write(lab.home.join("environment.toml"), text).unwrap();
}

fn launch(lab: &Lab, name: &str) -> Launch {
    let model = match name {
        "first" => "model-a",
        "second" => "model-b",
        _ => "model-c",
    };

    serde_json::from_value(json!({
        "grant":"codex","operator":{"codex":{
            "executable":lab.home.join("offline"),"cli_version":"0.179.0",
            "model":model,"sandbox":"read-only"
        }},"ceiling":12,"login":{"home":lab.home,"config":null}
    }))
    .unwrap()
}

fn preview(lab: &Lab, answer: &str) -> Result<Preview, Error> {
    let review = lab.read();
    let roster = roster(lab);
    let names = roster.choose(answer)?;
    let launches = names.iter().map(|name| launch(lab, name)).collect();
    Preview::freeze(&review, &lab.home, QUESTION, roster, &names, launches)
}

fn roster(lab: &Lab) -> Roster {
    let path = lab.home.clone().into_os_string();
    Roster::read(&lab.home, &lab.draft, path).unwrap().unwrap()
}

fn admit(lab: &Lab, job: &Submission) -> Result<(Journal, Request), Error> {
    let request = Request::admissible(&lab.read(), &job.inputs.question)?;
    let journal = Journal::admit(&lab.home, job, &request, "test-owner", "test-build")?;
    Ok((journal, request))
}

fn begin(journal: &mut Journal, index: usize) {
    let now = journal.record.accepted_ms;
    journal.update(|r| r.begin(index, now)).unwrap();
}

fn settle(journal: &mut Journal, request: &Request, index: usize, reply: ReadOnlyReply) {
    let now = journal.record.accepted_ms + 5;
    journal
        .update(|r| r.complete(index, request, reply, 5, now, false))
        .unwrap();
}

fn reply(answer: Value) -> ReadOnlyReply {
    ReadOnlyReply {
        preflight_confirmed: None,
        status: Status::Exit(0),
        observation: Observation::default(),
        message: Ok(json!({"version":1,"answer":answer}).to_string()),
    }
}

fn failed() -> ReadOnlyReply {
    ReadOnlyReply {
        preflight_confirmed: None,
        status: Status::Exit(3),
        observation: Observation::default(),
        message: Err(FailureKind::Process),
    }
}

fn hypothesis(explanation: &str) -> Value {
    json!({"kind":"hypothesis","explanation":explanation,
        "prediction":format!("{explanation} Then the last item is skipped."),
        "weakened_by":"One reader starts at the end.",
        "citations":[{"claim":"Second is on the next line.","source_id":"s002",
            "first":2,"last":2,"quote":"second"}]})
}

fn run(lab: &Lab, order: [usize; 2]) -> (Record, String) {
    let _owner = HomeLock::held(&lab.home);
    let (mut journal, request) =
        admit(lab, &preview(lab, "1 2").unwrap().grant().unwrap()).unwrap();
    begin(&mut journal, 0);
    begin(&mut journal, 1);
    let answers = [hypothesis("From the top."), hypothesis("From the end.")];

    for index in order {
        assert!(lab.read().perspectives(1).contains("appear together"));
        settle(&mut journal, &request, index, reply(answers[index].clone()));
    }

    (journal.record, lab.read().perspectives(1))
}

#[test]
fn finishing_order_changes_neither_attribution_nor_the_decision() {
    // IDs, clocks and settings hashes differ between two homes.
    let shown = |text: String| {
        let accounting = text.find("round-").unwrap();
        text[..accounting].to_owned()
    };

    let (forward, backward) = (pooled(), pooled());
    let approval = forward.decide(Choice::Approve);
    let (record, one) = run(&forward, [0, 1]);
    let (_, two) = run(&backward, [1, 0]);
    assert_eq!(shown(one.clone()), shown(two));
    assert!(one.find("From the top.").unwrap() < one.find("From the end.").unwrap());
    assert!(one.contains("2 of 2 replies · cause unresolved · plan v1 unchanged"));
    assert!(one.contains("Agreement is not an independent measurement"));
    assert!(one.contains("Potentially billed 2 · stopped before sending 0 · not started 0"));
    assert_eq!(record.inputs.terms.names(), ["first", "second"]);

    // Two agreeing or disagreeing agents decide nothing.
    fs::remove_file(forward.home.join("environment.toml")).unwrap();
    fs::remove_file(forward.home.join("offline")).unwrap();
    let review = forward.read();
    assert_eq!(review.perspectives(1), one);
    assert_eq!(review.number(), 1);
    assert_eq!(review.handoff().unwrap().decision.id, approval);
    assert!(review.open_plan().contains("From the end."));
    assert!(review.history().contains("cost rating high"));
}

#[test]
fn every_agent_gets_one_input_without_peers_plan_critique_or_notes() {
    let lab = pooled();
    let preview = preview(&lab, "all").unwrap();
    let sent = serde_json::to_string(&preview.request).unwrap();
    assert!(sent.contains(QUESTION));

    for private in [
        "Private note",
        "first",
        "model-",
        "hypotheses",
        "Readers stop at one",
        "assessment",
        "Which item each reader chooses first",
        "cost",
        "revision",
    ] {
        // The frozen excerpt itself holds the words first and second.
        let count = sent.matches(private).count();
        let allowed = if private == "first" { 2 } else { 0 };
        assert!(count <= allowed, "{private} {count}\n{sent}");
    }

    let shown = preview.summary();
    assert!(shown.contains("3 independent responses requested · up to 3 model calls"));
    assert!(shown.contains(
        "1 low-cost call · 1 high-cost call · 1 call with unknown cost rating · up to 2 at once · 12 seconds shared"
    ));
    assert!(shown.contains("Billed amount unknown"));
    assert!(preview.inspect().unwrap().contains(QUESTION));
    assert_eq!(
        preview.inputs.stdin_sha256,
        crate::experiment::bundle::digest(sent.as_bytes())
    );
}

#[test]
fn a_group_is_chosen_whole_or_not_at_all() {
    let lab = pooled();
    let mut roster = roster(&lab);
    assert_eq!(roster.choose("third, 1").unwrap(), ["first", "third"]);
    assert_eq!(roster.choose("2").unwrap(), ["second"]);

    for refused in ["0", "4", "first first", "1 first", "all 1", "codex"] {
        assert!(roster.choose(refused).is_err(), "{refused}");
    }

    roster.agents[1].problem = Some("second cannot start".into());
    let error = roster.choose("all").unwrap_err().to_string();
    assert!(error.contains("second cannot start"), "{error}");
    assert!(error.contains("Nothing was dropped"));
    assert_eq!(roster.choose("1 3").unwrap().len(), 2);
    assert!(
        roster
            .prompt()
            .contains("unavailable · second cannot start")
    );

    let one = preview(&lab, "2").unwrap().summary();
    assert!(one.contains("1 independent response requested · up to 1 model call\n"));
    assert!(one.contains("1 high-cost call · up to 1 at once"));
    assert!(one.contains("[x] second"));
    assert!(one.contains("[ ] first"));
}

#[test]
fn changed_terms_need_a_fresh_preview_and_start_nothing() {
    for (old, new) in [
        ("cost = \"low\"", "cost = \"medium\""),
        ("cost = \"low\"\n", ""),
        ("max_parallel = 2", "max_parallel = 1"),
        ("max_elapsed_seconds = 12", "max_elapsed_seconds = 11"),
        ("model = \"model-a\"", "model = \"model-d\""),
        (r#"["first", "second", "third"]"#, r#"["second", "first"]"#),
    ] {
        let lab = pooled();
        let job = preview(&lab, "1 2").unwrap().grant().unwrap();
        configure(&lab, &OPERATOR.replace(old, new));
        assert!(admit(&lab, &job).is_err(), "{new}");
        assert!(idle(&lab.db()).unwrap());
        assert!(lab.read().rounds.list.is_empty());
    }
}

#[test]
fn a_grant_covers_exactly_the_displayed_round() {
    type Change = fn(&mut Value);
    let lab = pooled();
    let extra = json!(preview(&lab, "all").unwrap().grant().unwrap());

    let changes: [Change; 5] = [
        |job| job["inputs"]["question"] = json!("Another question?"),
        |job| job["inputs"]["terms"]["parallel"] = json!(1),
        |job| job["inputs"]["terms"]["assignments"][0]["cost"] = json!("unknown"),
        |job| job["inputs"]["number"] = json!(2),
        |job| job["stamp"]["revision"] = json!(2),
    ];

    for change in changes {
        let mut job = json!(preview(&lab, "1 2").unwrap().grant().unwrap());
        change(&mut job);
        assert!(admit(&lab, &serde_json::from_value(job).unwrap()).is_err());
    }

    // A grant for two cannot carry the roster of three.
    let mut job = json!(preview(&lab, "1 2").unwrap().grant().unwrap());
    job["inputs"]["terms"] = extra["inputs"]["terms"].clone();
    job["launches"] = extra["launches"].clone();
    assert!(admit(&lab, &serde_json::from_value(job).unwrap()).is_err());

    // A plan event, a changed draft or an earlier round retires a preview.
    let stale = preview(&lab, "1").unwrap().grant().unwrap();
    lab.decide(Choice::Approve);
    assert!(admit(&lab, &stale).is_err());
    let stale = preview(&lab, "1").unwrap().grant().unwrap();
    run(&lab, [1, 0]);
    assert!(admit(&lab, &stale).is_err());
    let stale = preview(&lab, "1").unwrap().grant().unwrap();
    lab.edit_preference();
    assert!(admit(&lab, &stale).is_err());
    assert!(lab.read().check_round().is_err());
    assert_eq!(lab.read().rounds.list.len(), 1);
}

#[test]
fn unsupported_replies_never_count_and_abstention_stays_visible() {
    let review = pooled().read();
    let material = contract::Material::of(&review);
    let mut wrong = hypothesis("From the top.");
    wrong["citations"][0]["quote"] = json!("absent");
    let mut none = hypothesis("From the top.");
    none["citations"] = json!([]);
    let mut blank = hypothesis("From the top.");
    blank["prediction"] = json!(" ");
    let mut extra = hypothesis("From the top.");
    extra["approve"] = json!(true);

    for bad in [wrong, none, blank, extra, json!({"kind":"approve"})] {
        let text = json!({"version":1,"answer":bad}).to_string();
        let (validation, parsed) = material.validate(&text);
        assert_eq!(validation, contract::Validation::InvalidReply, "{text}");
        assert!(parsed.is_none());
    }

    let lab = pooled();
    let job = preview(&lab, "all").unwrap().grant().unwrap();
    let (mut journal, request) = admit(&lab, &job).unwrap();
    begin(&mut journal, 0);
    begin(&mut journal, 1);
    settle(&mut journal, &request, 1, failed());
    begin(&mut journal, 2);
    let unknown = json!({"kind":"unknown","reason":"One group only."});
    settle(&mut journal, &request, 0, reply(unknown));
    settle(
        &mut journal,
        &request,
        2,
        reply(hypothesis("From the end.")),
    );
    assert!(!journal.record.held());
    let shown = lab.read().perspectives(1);
    assert!(shown.contains("first · unknown"));
    assert!(shown.contains("second · provider attempt failed"));
    assert!(shown.contains("From the end."));
    assert!(
        shown.contains(
            "2 of 3 replies · 1 answered unknown · incomplete coverage · cause unresolved"
        )
    );
    assert_eq!(journal.record.exposure(1), Exposure::Possible);
}
