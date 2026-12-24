//! A change to these bytes needs a new review contract version and a
//! reader for the old one. Use the unchanged ST.2h proposal fixture.

use super::*;
use crate::experiment::planning::head::Head;

// The f78a01d release approved the pinned ST.2h plan and asked one
// question using the offline double. Keep its three event bodies verbatim.
const LEGACY: &str = include_str!("v1.jsonl");

#[test]
fn v1_identity_requests_and_schemas_are_pinned() {
    let lab = Lab::new();
    let review = lab.read();
    assert_eq!(
        review.latest().sha256,
        "dec6abb6896cab3349eb92d5fb5970704d81b388a0235fd727d906a19c7c9736"
    );

    for (role, input, schema) in [
        (
            Role::Ask,
            "ba02d85dcd6dd79e4fafeebd35085af4d41f5d83e6e12e27d2fdc61ca5cffa14",
            "b3310487fa6b942a434d231978f9a8569801179fbf2fab2d4ff6226a5d98e2ae",
        ),
        (
            Role::Change,
            "6bd91a2385d050296cc16bb96be5a5ce32bf9de83d9236942f11ef1a72c3ad3f",
            "a82f11975f3c54641e92a04b28d61da19e48559e51ee34eb9de91f03d572f575",
        ),
    ] {
        let request = contract::Request::build(&review, role, "Check both.", true);
        assert_eq!(hash(&request).unwrap(), input);
        assert_eq!(digest(role.schema().as_bytes()), schema);
    }
}

#[test]
fn review_schemas_use_the_original_proposal_and_citation_shapes() {
    let planning: Value = serde_json::from_str(include_str!("../../propose.schema.json")).unwrap();
    let ask: Value = serde_json::from_str(Role::Ask.schema()).unwrap();
    let change: Value = serde_json::from_str(Role::Change.schema()).unwrap();
    let mut original = planning["properties"]["answer"]["anyOf"][1].clone();
    let required = original["required"].as_array_mut().unwrap();
    assert_eq!(required.remove(0), "kind");
    original["properties"]
        .as_object_mut()
        .unwrap()
        .remove("kind");
    let replacement = &change["properties"]["answer"]["anyOf"][0]["properties"]["plan"];
    assert_eq!(replacement, &original);
    let citations = &ask["properties"]["answer"]["anyOf"][0]["properties"]["citations"];
    assert_eq!(citations, &original["properties"]["observations"]);
    let method: Value = serde_json::from_str(Role::Methodology.schema()).unwrap();
    let finding = &method["properties"]["answer"]["properties"]["findings"]["items"];
    assert_eq!(&finding["properties"]["citations"], citations);
}

#[test]
fn a_busy_protocol_8_writer_can_finish_before_the_upgrade() {
    let lab = Lab::new();
    let mut record: Record = serde_json::from_str(ORIGINAL).unwrap();
    record.inputs.draft_id = format!("draft-{}", "c".repeat(32));
    record.inputs.id = format!("proposal-{}", "d".repeat(32));
    record.grant.inputs_sha256 = hash(&record.inputs).unwrap();

    for (index, attempt) in record.attempts.iter_mut().enumerate() {
        attempt.id = format!("{}-call-{}", record.inputs.id, index + 1);
    }

    let finished = serde_json::to_vec(&record).unwrap();
    record.attempts.last_mut().unwrap().completion = None;
    record.verify().unwrap();
    let pending = serde_json::to_vec(&record).unwrap();
    let db = lab.db();
    fixture::insert(&db, &pending);
    lab.elsewhere();
    assert!(lab.read().confirm(Choice::Approve, true).is_err());
    let preview = lab.preview(Role::Methodology, "").unwrap();
    let reason = lab.admit(preview).err().unwrap().to_string();
    assert!(reason.contains("execution slot"), "{reason}");
    assert_eq!(lab.version(), 2);
    assert!(lab.read().tip.is_none());

    db.execute(
        "UPDATE proposals SET held=0,sha256=?,body=? WHERE held=1",
        (digest(&finished), finished),
    )
    .unwrap();
    lab.assess();
    lab.decide(Choice::Approve);
    assert_eq!(lab.version(), 7);
    assert!(lab.read().handoff().is_ok());
    assert!(Review::load(&lab.home, &record.inputs.id).is_ok());
}

#[test]
fn accounted_planning_record_cannot_supply_a_review() {
    let lab = Lab::new();
    let raw = include_str!("../../tests/v1/accounted.json")
        .trim_end()
        .as_bytes();
    let record: Record = serde_json::from_slice(raw).unwrap();
    record.verify().unwrap();
    assert!(
        Review::read(&lab.db(), &record, &digest(raw), Position::Current)
            .unwrap()
            .is_none()
    );
}

fn legacy_event(lab: &Lab, number: usize) {
    let body = LEGACY.lines().nth(number - 1).unwrap().as_bytes();
    let event: Value = serde_json::from_slice(body).unwrap();
    let active = event["entry"]["intent"]["inputs"]["id"].as_str();
    let db = lab.db();
    db.execute(
        "INSERT INTO review_events VALUES(?,?,?,?,?)",
        (&lab.proposal, number as i64, digest(body), body, active),
    )
    .unwrap();
    db.execute(
        "INSERT OR REPLACE INTO review_heads VALUES(?,?,?,?,?)",
        (
            &lab.proposal,
            &lab.draft,
            number as i64,
            digest(body),
            active,
        ),
    )
    .unwrap();
}

fn legacy(format: i64) -> Lab {
    let lab = Lab::new();
    lab.elsewhere();
    legacy_event(&lab, 1);

    if format == 3 {
        fixture::format_3(&lab.db());
    } else {
        lab.db()
            .pragma_update(None, "user_version", format)
            .unwrap();
    }

    lab
}

#[test]
fn legacy_approvals_still_guard_edits_but_require_a_new_review_and_decision() {
    for format in [3, 4] {
        let lab = legacy(format);
        let before = lab.saved();
        let review = lab.read();
        let id = &review.receipt().unwrap().0.id;
        assert!(review.open_plan().contains(id));
        assert!(review.open_plan().contains("legacy approval"));
        assert!(matches!(
            review.handoff(),
            Err(decision::Unavailable::Legacy)
        ));
        assert!(lab.preview(Role::Change, CORRECTION).is_err());
        assert!(lab.preview(Role::Methodology, "").is_err());
        assert!(review.confirm(Choice::Approve, true).is_err());
        let preview = lab.request(&lab.draft()).unwrap();
        assert!(json!(preview)["standing"]["approved"]["decision"] == *id);
        assert_eq!(lab.saved(), before);
        lab.elsewhere();
        assert_eq!(lab.version(), 7);
        assert_eq!(lab.read().open_plan(), review.open_plan());
        assert_eq!(
            Head::read(&lab.db(), &lab.draft).unwrap(),
            Some(Head {
                proposal: lab.proposal.clone(),
                number: 1
            })
        );
        lab.decide(Choice::Withdraw);
        assert!(lab.read().confirm(Choice::Approve, false).is_err());
        lab.assess();
        let fresh = lab.decide(Choice::Approve);
        assert_ne!(fresh, *id);
        assert_eq!(lab.read().handoff().unwrap().decision.id, fresh);
        assert!(lab.read().history().contains(id));
    }
}

#[test]
fn busy_protocol_9_and_10_owners_can_finish_before_an_idle_write_upgrades() {
    for format in [3, 4] {
        let lab = legacy(format);
        legacy_event(&lab, 2);
        lab.elsewhere();
        assert_eq!(lab.version(), format);
        assert!(lab.read().unsettled().is_some());
        legacy_event(&lab, 3);
        assert!(lab.read().history().contains("No per-thread samples"));
        assert_eq!(lab.version(), format);
        let mut record: Record = serde_json::from_str(ORIGINAL).unwrap();
        record.inputs.draft_id = format!("draft-{}", "c".repeat(32));
        record.inputs.id = format!("proposal-{}", "d".repeat(32));
        record.grant.inputs_sha256 = hash(&record.inputs).unwrap();
        record.attempts.clear();
        record.selected.clear();
        fixture::insert(&lab.db(), &serde_json::to_vec(&record).unwrap());

        if format == 4 {
            Head::advance(&lab.db(), &record.inputs.draft_id, &record.inputs.id, 1).unwrap();
        }

        lab.elsewhere();
        assert_eq!(lab.version(), format);
        assert!(matches!(
            lab.read().handoff(),
            Err(decision::Unavailable::Legacy)
        ));
        assert_eq!(planning::reconcile(&HomeLock::held(&lab.home)), None);
        lab.elsewhere();
        assert_eq!(lab.version(), 7);
        assert!(lab.read().receipt().is_ok());
        assert!(
            Head::read(&lab.db(), &record.inputs.draft_id)
                .unwrap()
                .is_some()
        );
    }
}

#[test]
fn a_lost_legacy_call_is_accounted_for_before_upgrade() {
    let lab = legacy(4);
    legacy_event(&lab, 2);
    let id = lab.read().unsettled().unwrap().to_owned();
    let owner = HomeLock::held(&lab.home);
    assert!(planning::reconcile(&owner).is_some());
    assert_eq!(lab.version(), 4);
    planning::settle(&owner, &id).unwrap();
    assert!(lab.read().receipt().is_ok());
    assert!(lab.read().history().contains("accounted for"));
    lab.elsewhere();
    assert_eq!(lab.version(), 7);
    lab.decide(Choice::Withdraw);
}

#[test]
fn an_older_home_that_lost_a_reviewed_request_stays_unverified() {
    let lab = legacy(4);
    let mut next: Record = serde_json::from_str(ORIGINAL).unwrap();
    next.inputs.id = format!("proposal-{}", "b".repeat(32));
    next.inputs.number = 2;
    next.grant.inputs_sha256 = hash(&next.inputs).unwrap();

    for (i, attempt) in next.attempts.iter_mut().enumerate() {
        attempt.id = format!("{}-call-{}", next.inputs.id, i + 1);
    }

    fixture::format_3(&lab.db());
    fixture::insert(&lab.db(), &serde_json::to_vec(&next).unwrap());
    seed(&lab.home, &next.inputs.id);
    let current = Review::load(&lab.home, &next.inputs.id).unwrap();
    current
        .confirm(Choice::Approve, false)
        .unwrap()
        .commit(&lab.home)
        .unwrap();
    fixture::format_3(&lab.db());
    lab.db()
        .execute("DELETE FROM proposals WHERE number=2", [])
        .unwrap();

    // Its review still names it. The upgrade records the doubt as well.
    for version in [3, 7] {
        assert_eq!(lab.version(), version);
        assert!(matches!(
            lab.read().handoff(),
            Err(decision::Unavailable::Unknown(_))
        ));
        assert!(lab.request(&lab.draft()).is_err());
        lab.elsewhere();
    }
}
