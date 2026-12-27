//! Private answers are deliberately fallible. Exercise the real approval,
//! controls, grant, settlement and replay in disposable homes.

mod admission;
mod authority;
mod decisions;
mod eligibility;

use super::*;
use crate::experiment::{
    planning::{
        self,
        review::evaluator::validation::{Admission, Assessment, Decision},
    },
    service::HomeLock,
    store::now_ms,
};

fn distinct(request: &Request) -> Value {
    let mut suite = suite(request);
    suite["cases"][0]["input"]["observations"][1]["count"] = json!(0);
    suite
}

fn proposed(change: impl FnOnce(&mut Value)) -> Lab {
    let lab = designed();
    let (mut journal, request) = first(&lab, reply(&draft()));
    start_second(&mut journal);
    let mut data = distinct(&request);
    change(&mut data);
    let answer = json!({"kind":"controls", "suite":data.to_string()});
    finish_second(&mut journal, &request, reply(&answer));
    assert!(journal.record.proposed().is_some());
    lab
}

pub(in super::super::super) fn ready() -> Lab {
    proposed(|_| {})
}

fn preview_at(lab: &Lab, now: u64) -> Result<Preview, Error> {
    Preview::freeze_validation(
        &lab.read(),
        &lab.home,
        "codex",
        Launches::fixture(lab.launch(), Need::Reviewer),
        lab.home.clone().into(),
        now,
    )
}

pub(in super::super::super) fn preview_review(lab: &Lab) -> Preview {
    preview_at(lab, now_ms().unwrap()).unwrap()
}

fn submit(lab: &Lab) -> Submission {
    preview_review(lab).grant().unwrap()
}

// A separate interpretation of the two-reader fixture. Only public data
// enters this function. No label, author state or private mapping is read.
fn derive(request: &Request) -> Value {
    let blind = request.blind().unwrap();
    let mut records = Vec::new();

    for (handle, input) in &blind.records {
        let rows = &input["observations"];

        let (state, prerequisite, category) = if rows[1].get("count").is_none() {
            ("blocked", "blocked", "missing")
        } else if rows[1]["count"] == rows[0]["count"] {
            ("holds", "holds", "ordinary")
        } else {
            ("fails", "holds", "plausible_counterexample")
        };

        let quantities = if state == "blocked" {
            json!([])
        } else {
            json!([{"name":"read","unit":"items","value":1}])
        };

        records.push(json!({
            "handle":handle,"category":category,
            "checks":[
                {"name":"complete","state":prerequisite,"observations":["b","a"],"quantities":[]},
                {"name":"same","state":state,"observations":["b","a"],"quantities":quantities}
            ],
            "support":[
                {"check":"same","references":["plan.stop","plan.comparisons[1].measure",
                    "plan.comparisons[1].correctness"],"reason":"Private comparison.",
                 "locations":[{"observation":"a","field":"count","position":0}]},
                {"check":"complete","references":["plan.stop"],"reason":"Private evidence.",
                 "locations":[{"observation":"b","field":"reader","position":0}]}
            ]
        }));
    }

    json!({"kind":"answers","records":records})
}

fn review_with(lab: &Lab, change: impl FnOnce(&mut Value)) -> Record {
    let (mut journal, request) = admit(lab, &submit(lab)).unwrap();
    begin(&mut journal);
    let mut data = derive(&request);
    change(&mut data);
    settle(&mut journal, &request, reply(&data));
    assert!(!journal.record.held());
    journal.record
}

fn decision(lab: &Lab) -> Assessment {
    let review = lab.read();
    let record = review.preparation(None).unwrap();
    let history = History::of(&review.preparations.list, &record.basis);
    let proposal = history.proposal(&review).unwrap();
    Assessment::derive(&history, &proposal).unwrap()
}

fn view(lab: &Lab) -> String {
    lab.read().evaluator(None, Part::Validation)
}

fn summary(lab: &Lab) -> String {
    lab.read().evaluator(None, Part::Checks)
}
