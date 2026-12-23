//! A change to these bytes needs a new review contract version and a
//! reader for the old one. Use the unchanged ST.2h proposal fixture.

use super::*;
use crate::experiment::planning::head::Head;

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
        let preview = lab.preview(role, "Check both.").unwrap();
        assert_eq!(preview.inputs.stdin_sha256, input);
        assert_eq!(preview.inputs.schema_sha256, schema);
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
    let decision = lab.read().confirm(Choice::Approve, true).unwrap();
    assert!(
        decision
            .commit(&lab.home)
            .unwrap_err()
            .to_string()
            .contains("format 2")
    );
    assert_eq!(lab.version(), 2);
    assert!(lab.read().tip.is_none());

    db.execute(
        "UPDATE proposals SET held=0,sha256=?,body=? WHERE held=1",
        (digest(&finished), finished),
    )
    .unwrap();
    lab.decide(Choice::Approve);
    assert_eq!(lab.version(), 4);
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

#[test]
fn an_intact_format_3_approval_survives_reading_and_the_upgrade() {
    let lab = Lab::new();
    let id = lab.decide(Choice::Approve);
    fixture::format_3(&lab.db());
    let before = lab.read().open_plan();
    assert_eq!(lab.read().handoff().unwrap().decision.id, id);
    assert_eq!(lab.version(), 3);
    lab.elsewhere();
    assert_eq!(lab.version(), 4);
    assert_eq!(lab.read().open_plan(), before);
    assert_eq!(
        Head::read(&lab.db(), &lab.draft).unwrap(),
        Some(Head {
            proposal: lab.proposal.clone(),
            number: 1
        })
    );
}

#[test]
fn a_busy_protocol_9_owner_can_finish_either_call_before_format_4_is_installed() {
    let lab = Lab::new();
    let approval = lab.decide(Choice::Approve);
    let review = lab.admit(lab.preview(Role::Ask, "Why?").unwrap()).unwrap();
    fixture::format_3(&lab.db());
    lab.elsewhere();
    assert_eq!(lab.version(), 3);
    finish(&review, answer()).unwrap();
    // That reply came from the owner that was still in format 3.
    assert_eq!(lab.version(), 3);
    assert_eq!(lab.read().handoff().unwrap().decision.id, approval);

    let mut record: Record = serde_json::from_str(ORIGINAL).unwrap();
    record.inputs.draft_id = format!("draft-{}", "c".repeat(32));
    record.inputs.id = format!("proposal-{}", "d".repeat(32));
    record.grant.inputs_sha256 = hash(&record.inputs).unwrap();
    record.attempts.clear();
    record.selected.clear();
    fixture::insert(&lab.db(), &serde_json::to_vec(&record).unwrap());
    lab.elsewhere();
    assert_eq!(lab.version(), 3);
    assert_eq!(lab.read().handoff().unwrap().decision.id, approval);

    // An idle home upgrades with the next write and tracks both drafts.
    assert_eq!(planning::reconcile(&HomeLock::held(&lab.home)), None);
    lab.elsewhere();
    assert_eq!(lab.version(), 4);
    assert_eq!(lab.read().handoff().unwrap().decision.id, approval);
    assert!(
        Head::read(&lab.db(), &record.inputs.draft_id)
            .unwrap()
            .is_some()
    );
}

#[test]
fn an_older_home_that_lost_a_reviewed_request_stays_unverified() {
    let lab = Lab::new();
    lab.decide(Choice::Approve);
    let mut next: Record = serde_json::from_str(ORIGINAL).unwrap();
    next.inputs.id = format!("proposal-{}", "b".repeat(32));
    next.inputs.number = 2;
    next.grant.inputs_sha256 = hash(&next.inputs).unwrap();

    for (i, attempt) in next.attempts.iter_mut().enumerate() {
        attempt.id = format!("{}-call-{}", next.inputs.id, i + 1);
    }

    fixture::format_3(&lab.db());
    fixture::insert(&lab.db(), &serde_json::to_vec(&next).unwrap());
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
    for version in [3, 4] {
        assert_eq!(lab.version(), version);
        assert!(matches!(
            lab.read().handoff(),
            Err(decision::Unavailable::Unknown(_))
        ));
        assert!(lab.request(&lab.draft()).is_err());
        lab.elsewhere();
    }
}
