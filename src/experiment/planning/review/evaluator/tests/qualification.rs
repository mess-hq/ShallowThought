//! A disposable home, scripted human and simulated execution records.
//! The only way into the exercise is through these library tests.

mod assignment;
mod consent;
mod double;
mod integrity;
mod interruption;
mod owner;
mod proof;
mod races;
mod receipts;
mod released;
mod stdout;
mod sweep;
mod terms;

use std::sync::atomic::Ordering;

use serde_json::{Value, json};

use super::super::{
    Part, Record,
    qualification::{
        Association, Failure, Obstacle, Policy, Program, Result, Signals,
        budget::Stdout,
        replay::{self, reopen},
        storage::{self, End, State},
        terms::{Confirmation, Consent, Terms},
    },
};
use super::{Choice, Lab, Role, reply, run};
use crate::experiment::{
    controls,
    evaluator_controls::Fixture,
    planning::{digest, hash, idle, review::slot_free},
    reviewed_controls::catalog,
    service::HomeLock,
    session,
};
use double::Double;
use owner::{Owner, Point};

const CORRECTED: &str = "corrected";
const ENDPOINTS: &str = "endpoints_only";
const LAST: &str = "last_row_wins";

impl Association {
    fn register(name: &'static str, record: &Record) -> Self {
        let recognized = matches!(name, CORRECTED | ENDPOINTS);
        Self::script_for(Fixture::reversal(name), record, recognized)
    }

    fn script_for(fixture: Fixture, record: &Record, recognized: bool) -> Self {
        if record.version == 2 {
            assert_eq!(
                record.inputs.binding.as_ref(),
                Some(&fixture.reviewed.verified().unwrap())
            );
        }

        Self {
            preparation: record.inputs.id.clone(),
            proposal: record.basis.source.proposal.clone(),
            program: recognized.then(|| Program::pinned(fixture.name, fixture.source_sha256)),
            reverse: true,
            policy: Some(Policy::simulated(
                double::pins(),
                "synthetic-records-v1",
                10_000,
            )),
        }
    }
}

struct Home {
    lab: Lab,
    trust: Association,
    signals: Signals,
}

impl Home {
    fn new(name: &'static str) -> Self {
        Self::prepare(name, |_, _| {})
    }

    fn prepare(name: &'static str, change: impl FnOnce(&mut Value, &mut Value)) -> Self {
        let fixture = Fixture::reversal(name);
        let mut plan: Value = serde_json::from_str(fixture.plan).unwrap();
        let lab = proposed(plan.clone());
        let mut answer = json!({
            "kind":"evaluator", "source":fixture.source,
            "checks":fixture.claim, "coverage":fixture.coverage,
            "can_answer":"Whether one reversal disproves preservation.",
            "inputs":[{"name":"observations","unit":"lists","description":"Before and after."}],
            "missing_data":"Block a comparison if either list is missing."
        });
        change(&mut plan, &mut answer);
        approve(&lab, &plan);

        Self::author(lab, &answer, |record| Association::register(name, record))
    }

    fn author(lab: Lab, answer: &Value, register: impl FnOnce(&Record) -> Association) -> Self {
        // Exercise the same local assignment as the release, before
        // installing the simulated runner or its journal.
        let id = run(&lab, reply(answer));
        let saved = lab.read();
        assert!(saved.prepared());
        let preparation = saved.preparation(None).unwrap();
        assert_eq!(preparation.inputs.id, id);
        let saved_source = preparation.evaluator(&saved).unwrap().source;
        assert_eq!(saved_source, answer["source"].as_str().unwrap());
        let raw = preparation.message().unwrap().as_ref().unwrap();
        let observed: Value = serde_json::from_str(raw).unwrap();
        assert_eq!(observed["answer"]["coverage"], answer["coverage"]);

        if preparation.version == 2 {
            assert!(saved.assignable_draft().is_some());
            assert!(
                saved
                    .evaluator(None, Part::Checks)
                    .contains("No trusted private assignment")
            );

            let (name, bytes) = if answer["checks"] == "Classify one shorter-poll block." {
                ("checks-v2.json", catalog::poll_fixture())
            } else {
                (catalog::FILE, catalog::fixture())
            };

            std::fs::write(lab.home.join(name), bytes).unwrap();
            saved.assign_checks(&lab.home).unwrap();
            std::fs::remove_file(lab.home.join(name)).unwrap();
        }

        let trust = register(preparation);

        if trust.policy.is_some() {
            storage::install(&lab.db());
        }

        Self {
            lab,
            trust,
            signals: Signals::default(),
        }
    }

    fn preview(&self) -> Result<Terms> {
        self.trust
            .preview(&mut self.lab.db(), &self.signals)
            .map(|(terms, _)| terms)
    }

    fn consent(&self) -> Confirmation {
        self.preview()
            .unwrap()
            .confirm(self, &["4824821"], || {})
            .0
            .unwrap()
    }

    fn owner(&self) -> Owner<'_> {
        Owner::new(self).unwrap()
    }

    fn counts(&self) -> (i64, i64, i64) {
        let db = self.lab.db();
        db.query_row(
            "SELECT (SELECT count(*) FROM simulations),
                    (SELECT count(*) FROM reservations),
                    (SELECT count(*) FROM simulation_slot)",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap()
    }
}

fn simulated_runner() -> Double {
    Double::new(
        Fixture::reversal(CORRECTED).source_sha256,
        Fixture::reversal(ENDPOINTS).source_sha256,
        double::reversal,
    )
}

/// The reversal plan cites no files. Submit a question with no excerpts
/// through the planning journal before asking for the actual correction.
pub(super) fn proposed(initial: Value) -> Lab {
    use crate::experiment::session::Brief;

    let question = "Does reversing a list always preserve its first item?";
    let brief = Brief::new(question, None, false).unwrap();
    let mut lab = Lab::question(&brief, None);
    propose(&mut lab, initial);
    lab
}

pub(super) fn propose(lab: &mut Lab, mut initial: Value) {
    use crate::experiment::planning::contract::Role as Step;

    let job = lab.request(&lab.draft()).unwrap();
    let mut journal = lab.propose(&job).unwrap();
    let at = journal.record.accepted_ms;
    journal.record.begin(Step::Propose, at).unwrap();
    journal.save().unwrap();
    initial["kind"] = json!("proposal");
    initial["first_test"] = json!("Reverse a singleton and check its first item.");
    let id = journal.record.attempts[0].id.clone();
    journal
        .record
        .complete(&id, reply(&initial), 1, at + 1, &mut Vec::new())
        .unwrap();
    journal.save().unwrap();
    lab.proposal = job.id().into();
}

pub(super) fn approve(lab: &Lab, plan: &Value) {
    let review = lab.send(
        Role::Change,
        "Check first-item preservation under list reversal.",
        json!({"kind":"revision", "summary":"Use the reversal plan.", "plan":plan}),
    );
    assert_eq!(review.number(), 2);
    let review = lab.send(
        Role::Methodology,
        "",
        json!({
            "kind":"assessment","outcome":"supported","decision":plan["decision"],
            "conclusion":"A counterexample can refute the claim.",
            "limits":"Agreement leaves the claim open.",
            "alternative":"Equal ends may hide a change.",
            "decision_test":"Check every mirrored position.","question":"",
            "findings":[{"severity":"limitation","target":"plan.stop","constraint":"",
                "consequence":"One example cannot prove a general claim.",
                "repair":"Leave the claim open.","basis":"design","citations":[]}]
        }),
    );
    review
        .confirm(Choice::Approve, true)
        .unwrap()
        .commit(&lab.home)
        .unwrap();
}

#[test]
fn the_registered_reversal_preparations_have_the_reviewed_author_binding() {
    for name in [CORRECTED, ENDPOINTS] {
        let home = Home::new(name);
        let view = home.lab.read().evaluator(None, Part::Checks);
        assert!(view.contains("5 synthetic cases") && view.contains("3 required checks"));
        assert!(view.contains("Included the List reversal v1 contract and guide"));
        let terms = home.preview().unwrap();
        assert_eq!(terms.draft.version, 2);
        assert_eq!(home.counts(), (0, 0, 0));
    }
}

#[test]
fn generated_proposals_are_ineligible_even_under_a_test_host_association() {
    let lab = super::checks::complete();
    let review = lab.read();
    let record = review.preparation(None).unwrap();
    let attempt = Association::register(CORRECTED, record);
    assert!(matches!(
        attempt.derive(&lab.db(), "no-simulation", None),
        Err(Failure::Blocked(Obstacle::Generated))
    ));
    assert!(idle(&lab.db()).unwrap());
}
