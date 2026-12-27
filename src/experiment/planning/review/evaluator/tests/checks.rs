//! The generated path starts at a real, unregistered approval. Its
//! proposals are data, including the deliberately incorrect ones.

pub(in super::super) mod independent;
mod recovery;
mod validation;

use super::*;
use crate::experiment::planning::review::evaluator::generated::Product;

pub(super) fn show(lab: &Lab, stage: Stage) -> Result<Preview, Error> {
    Preview::freeze_checks(
        &lab.read(),
        &lab.home,
        stage,
        Launches::fixture(lab.launch(), stage.need()),
        lab.home.clone().into(),
    )
}

fn permit(lab: &Lab, stage: Stage) -> Submission {
    show(lab, stage).unwrap().grant().unwrap()
}

fn design() -> Value {
    json!({
        "kind":"contract",
        "fields":[
            {"name":"reader","kind":"text","required":true,"unit":"none",
             "description":"Reader name.","missing":"Without a reader there is no row."},
            {"name":"count","kind":"integer","required":false,"unit":"items",
             "description":"How many items were seen.","missing":"Missing is unknown, zero is measured."}
        ],
        "checks":[
            {"name":"same","depends_on":["complete"],"holds":"Both saw the same first item.",
             "fails":"The first items differ.","blocked":"One reading is missing.",
             "citations":"Cite both readers.","quantities":[{"name":"read","unit":"items"}],
             "covers":["plan.comparisons[1].measure","plan.comparisons[1].correctness","plan.stop"]},
            {"name":"complete","depends_on":[],"holds":"There are two counts.",
             "fails":"A count is negative.","blocked":"Either count is missing.",
             "citations":"Cite all available rows.","quantities":[],"covers":["plan.stop"]}
        ],
        "collector":[{"duty":"Use the same input for both readers.",
                      "covers":["plan.comparisons[1].hold_fixed","plan.comparisons[1].correctness"]}],
        "limits":"This cannot decide how other readers behave."
    })
}

pub(in super::super) fn cases(request: &Request) -> Value {
    json!({"kind":"controls","suite":suite(request).to_string()})
}

fn suite(request: &Request) -> Value {
    let rows = ["holds", "fails", "blocked"].map(|state| {
        let mut second = json!({"id":"b","reader":"second"});

        if state != "blocked" {
            second["count"] = json!(1);
        }

        let amounts = if state == "blocked" {
            json!([])
        } else {
            json!([{"name":"read","value":1,"unit":"items"}])
        };

        json!({
            "id":format!("private-{state}"),"reason":"Private claim.","target":"same",
            "exercises":[{"plan":"plan.stop","quote":request.authoring().unwrap().plan.stop}],
            "input":{"version":1,"observations":[{"id":"a","reader":"first","count":0},second]},
            "expected":[
                {"name":"same","state":state,"observations":["a","b"],"quantities":amounts},
                {"name":"complete","state":if state=="blocked" {"blocked"} else {"holds"},
                 "observations":["a","b"],"quantities":[]}
            ]
        })
    });
    json!({"version":1,"cases":rows})
}

pub(in super::super) fn designed() -> Lab {
    let lab = approved();
    let (mut journal, request) = admit(&lab, &permit(&lab, Stage::Design)).unwrap();
    begin(&mut journal);
    settle(&mut journal, &request, reply(&design()));
    assert!(matches!(
        lab.read().checks_action(false),
        Ok(Action::Preview(Stage::Both))
    ));
    lab
}

fn first(lab: &Lab, reply: ReadOnlyReply) -> (Journal, Request) {
    let (mut journal, request) = admit(lab, &permit(lab, Stage::Both)).unwrap();
    begin(&mut journal);
    settle(&mut journal, &request, reply);
    assert!(journal.record.held());
    let next = request.controls().unwrap();
    (journal, next)
}

fn start_second(journal: &mut Journal) {
    journal
        .update(|r, _, _| r.begin_at(1, r.accepted_ms + 6))
        .unwrap();
}

fn finish_second(journal: &mut Journal, request: &Request, answer: ReadOnlyReply) {
    let timing = Timing {
        elapsed_ms: 5,
        now: journal.record.accepted_ms + 11,
        expired: false,
    };
    journal
        .update(|r, _, loss| r.complete_at(1, request, answer, timing, loss))
        .unwrap();
    assert!(!journal.record.held());
}

pub(super) fn complete() -> Lab {
    let lab = designed();
    let (mut journal, request) = first(&lab, reply(&draft()));
    start_second(&mut journal);
    finish_second(&mut journal, &request, reply(&cases(&request)));
    lab
}

#[test]
fn authoring_calls_count_possible_deliveries_only_under_this_approval() {
    let lab = designed();
    lab.decide(Choice::Withdraw);
    lab.decide(Choice::Approve);
    let mut unsent = failed();
    unsent.status = Status::Cancelled;
    unsent.message = Err(FailureKind::Launch);
    run(&lab, unsent);
    run(&lab, reply(&inability()));
    let (mut journal, request) = admit(&lab, &permit(&lab, Stage::Design)).unwrap();
    begin(&mut journal);
    settle(&mut journal, &request, reply(&design()));

    // The earlier design used identical plan bytes under a different approval.
    // The generic launch failure has a marker but never delivered a prompt.
    let saved = lab.saved();

    for _ in 0..2 {
        let review = lab.read();
        let old = review.evaluator(Some(1), Part::Checks);
        assert!(
            old.contains("1 authoring call · 0 builds · 0 trials"),
            "{old}"
        );
        let current = review.evaluator(None, Part::Checks);
        assert!(
            current.contains("2 authoring calls · 0 builds · 0 trials"),
            "{current}"
        );
        assert!(current.contains("Billed amount unknown"));
        assert!(lab.saved() == saved);
    }
}

#[test]
fn a_shared_interface_and_independent_preparations_remain_inert() {
    let lab = complete();
    let review = lab.read();
    let designer = review.preparation(Some(1)).unwrap();
    let pair = review.preparation(None).unwrap();
    let proposal = designer
        .products
        .as_ref()
        .unwrap()
        .contract
        .as_ref()
        .unwrap();
    let evaluator = pair.rebuild(&review).unwrap();
    let controls = evaluator.clone().controls().unwrap();
    assert_eq!(evaluator.files(), Some(&proposal.files));
    assert_eq!(controls.files(), evaluator.files());
    assert_ne!(evaluator.schema, controls.schema);
    assert_eq!(pair.inputs.settings.seconds, 12);
    assert_eq!(pair.inputs.number, 2);
    assert!(pair.draft.is_some() && pair.proposed().is_some());
    assert!(review.prepared());
    assert_eq!(review.checks_action(false).unwrap(), Action::Read);
    assert!(review.checks_action(true).is_err());
    assert!(review.check_prepare().is_err());
    assert!(review.controls_for(pair).is_none());
    assert!(idle(&lab.db()).unwrap());

    for part in [Part::Checks, Part::Contract, Part::Blind, Part::History] {
        let text = review.evaluator(None, part);
        assert!(!text.contains("Private claim."), "{text}");
        assert!(!text.contains("private-holds"), "{text}");
        assert!(!text.contains("é keeps its bytes"), "{text}");
    }

    let cases = review.evaluator(None, Part::Controls);
    assert!(cases.contains("Private claim.") && cases.contains("independent validation pending"));
    assert!(
        review
            .evaluator(None, Part::Source)
            .contains("é keeps its bytes")
    );
}

#[test]
fn even_a_rehashed_grant_cannot_change_the_roles_or_replace_the_design() {
    let lab = designed();
    let original = permit(&lab, Stage::Both);

    for field in [
        "contract", "parallel", "shared", "prior", "input", "schema", "head", "grant", "old",
    ] {
        let mut job = permit(&lab, Stage::Both);
        let terms = job.inputs.generated.as_mut().unwrap();

        match field {
            "contract" => terms.interface.as_mut().unwrap().guide_sha256 = "0".repeat(64),
            "parallel" => terms.parallel = 2,
            "shared" => terms.shared_model = !terms.shared_model,
            "prior" => terms.previous_sha256 = None,
            "input" => {
                terms.second.as_mut().unwrap().stdin_sha256 = job.inputs.stdin_sha256.clone()
            }
            "schema" => {
                terms.second.as_mut().unwrap().schema_sha256 = job.inputs.schema_sha256.clone()
            }
            "head" => terms.review_head.number += 1,
            "grant" | "old" => {}
            _ => unreachable!(),
        }

        job.grant = job.inputs.grant(&job.basis).unwrap();

        if field == "grant" {
            job.grant.name = "evaluator-author-v2".into();
        } else if field == "old" {
            job.grant = granted(&lab).grant;
        }

        assert!(admit(&lab, &job).is_err(), "{field}");
        assert!(idle(&lab.db()).unwrap());
        assert_eq!(lab.read().preparations.list.len(), 1);
    }

    let (mut journal, request) = admit(&lab, &permit(&lab, Stage::Design)).unwrap();
    begin(&mut journal);
    settle(&mut journal, &request, reply(&design()));
    assert!(admit(&lab, &original).is_err());
    assert_eq!(lab.read().preparations.list.len(), 2);
    assert!(idle(&lab.db()).unwrap());
}
