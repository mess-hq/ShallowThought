//! A disposable home, scripted human and simulated execution records.
//! The only way into the exercise is through these library tests.

mod consent;
mod double;
mod integrity;
mod interruption;
mod owner;
mod proof;
mod races;
mod replay;
mod storage;
mod terms;

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use rusqlite::{Connection, OptionalExtension, TransactionBehavior};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::super::{Basis, Part, Review, record::Digests};
use super::{Choice, Lab, Role, reply, run};
use crate::experiment::{
    Error, controls,
    evaluator_controls::Reversal,
    planning::{
        digest, hash, idle, journal as planning,
        review::{journal as events, slot_free},
    },
    service::HomeLock,
    session, store,
};
use double::Double;
use owner::{Owner, Point};
use replay::reopen;
use storage::{End, State};
use terms::{Association, Confirmation, Consent, Terms};

pub(in super::super) use storage::held;

const CORRECTED: &str = "corrected";
const ENDPOINTS: &str = "endpoints_only";

type Result<T> = std::result::Result<T, Failure>;

#[derive(Debug, thiserror::Error)]
enum Failure {
    #[error("simulation refused · {0}")]
    Refused(&'static str),
    #[error("owner lost")]
    Interrupted,
    #[error("no receipt")]
    Missing,
    #[error(transparent)]
    Planning(#[from] Error),
    #[error(transparent)]
    Controls(#[from] controls::Error),
    #[error(transparent)]
    Database(#[from] rusqlite::Error),
    #[error(transparent)]
    Data(#[from] serde_json::Error),
}

/// The clock and cancellation belong to this simulated operation. Neither
/// is supplied by the terminal, a record, or a process-wide switch.
#[derive(Default)]
struct Signals {
    ms: AtomicU64,
    cancelled: AtomicBool,
}

impl Signals {
    fn now(&self) -> u64 {
        self.ms.load(Ordering::SeqCst)
    }

    fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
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
        let fixture = Reversal::fixture(name);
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

        // Exercise real author selection, validation and settlement.
        // Even a byte-identical reply elsewhere has no such registration.
        let id = run(&lab, reply(&answer));
        let saved = lab.read();
        assert!(saved.prepared());
        let preparation = saved.preparation(None).unwrap();
        assert_eq!(preparation.inputs.id, id);
        let trust = Association::register(name, preparation);
        storage::install(&lab.db());
        Self {
            lab,
            trust,
            signals: Signals::default(),
        }
    }

    fn preview(&self) -> Result<Terms> {
        let mut db = self.lab.db();
        let tx = db.transaction()?;
        let id = format!("qualification-{}", store::random_id(&tx)?);
        let previous = storage::previous(&tx, &self.trust.preparation)?;
        let (terms, _) = self.trust.derive(&tx, &id, previous)?;
        Ok(terms)
    }

    fn consent(&self) -> Confirmation {
        self.preview()
            .unwrap()
            .confirm(self, &["4824821"], || {})
            .0
            .unwrap()
    }

    fn owner(&self) -> Owner<'_> {
        Owner::new(self)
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

fn require(condition: bool, reason: &'static str) -> Result<()> {
    condition.then_some(()).ok_or(Failure::Refused(reason))
}

fn simulated_runner() -> Double {
    Double::new(
        Reversal::source_sha256(CORRECTED),
        Reversal::source_sha256(ENDPOINTS),
    )
}

/// The reversal plan cites no files. Submit a question with no excerpts
/// through the planning journal before asking for the actual correction.
pub(super) fn proposed(mut initial: Value) -> Lab {
    use crate::experiment::{
        planning::contract::Role as Step,
        session::{Brief, Drafts, Origin, drafts::Local},
    };

    let mut lab = Lab::reviewed();
    let question = "Does reversing a list always preserve its first item?";
    let brief = Brief::new(question, None, false).unwrap();
    let local = Local {
        directory: None,
        greeting: "hi",
    };
    let draft = Drafts::new(lab.home.clone())
        .create(&brief, &Origin::Typed, &local)
        .unwrap();
    let job = lab.request(&draft).unwrap();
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
    lab.draft = draft.id;
    lab.proposal = job.id().into();
    lab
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
        Err(Failure::Refused("missing or different author contract"))
    ));
    assert!(idle(&lab.db()).unwrap());
}
