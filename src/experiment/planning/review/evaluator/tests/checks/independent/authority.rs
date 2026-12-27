use super::*;

#[test]
fn same_blind_input_cannot_transfer_a_private_review() {
    let lab = ready();
    let original = preview_review(&lab);
    let mut job = original.grant().unwrap();
    let saved = lab.read();
    let mut pair = saved.preparation(None).unwrap().clone();
    let attempt = pair.products.as_mut().unwrap().second.as_mut().unwrap();
    let message = attempt
        .completion
        .as_mut()
        .unwrap()
        .message
        .as_mut()
        .unwrap();
    let mut raw: Value = serde_json::from_str(message).unwrap();
    let mut suite: Value = serde_json::from_str(raw["answer"]["suite"].as_str().unwrap()).unwrap();
    suite["cases"][1]["expected"][0]["state"] = json!("holds");
    raw["answer"]["suite"] = json!(suite.to_string());
    *message = raw.to_string();
    pair.products.as_mut().unwrap().receipts[1] = pair.receipt(1).unwrap();
    pair.check().unwrap();
    pair.belongs(&saved).unwrap();
    let bytes = serde_json::to_vec(&pair).unwrap();
    let sha = digest(&bytes);
    let db = lab.db();
    db.execute(
        "UPDATE preparations SET body=?,sha256=? WHERE number=2",
        (&bytes, &sha),
    )
    .unwrap();
    db.execute(
        "UPDATE preparation_outcomes SET sha256=? WHERE id=?",
        (&sha, &pair.inputs.id),
    )
    .unwrap();

    let new = preview_review(&lab);
    assert_eq!(job.inputs.stdin_sha256, new.inputs.stdin_sha256);
    let mut refreshed = new.inputs.generated.clone().unwrap();
    let before = job
        .inputs
        .generated
        .as_mut()
        .unwrap()
        .validation
        .take()
        .unwrap();
    let after = refreshed.validation.replace(before.clone()).unwrap();
    assert_eq!(before.mapping_sha256, after.mapping_sha256);
    assert_eq!(before.blind_sha256, after.blind_sha256);
    assert_ne!(before.receipt_sha256, after.receipt_sha256);
    assert_ne!(before.suite_sha256, after.suite_sha256);

    // Even a fresh previous-row digest and internally consistent grant
    // cannot carry an earlier private association into this history.
    job.inputs = Inputs::bound(
        &job.basis,
        job.inputs.number,
        &new.request,
        job.inputs.settings,
        Some(refreshed),
    )
    .unwrap();
    job.grant = job.inputs.grant(&job.basis).unwrap();
    assert!(admit(&lab, &job).is_err());
    assert!(idle(&db).unwrap());
    review_with(&lab, |_| {});
    assert_eq!(decision(&lab).decision, Decision::Disputed);
}

#[test]
fn expired_replaced_or_other_purpose_confirmations_are_not_review_authority() {
    let lab = ready();
    let old = preview_at(&lab, now_ms().unwrap() - 300_000).unwrap();
    let stale = old.grant().unwrap();
    let message = admit(&lab, &stale).err().unwrap().to_string();
    assert!(message.contains("expired"), "{message}");

    for stage in [
        Stage::Design,
        Stage::Both,
        Stage::Controls,
        Stage::Evaluator,
    ] {
        let mut job = submit(&lab);
        job.grant.name = stage.grant().into();
        assert!(admit(&lab, &job).is_err());
    }

    let first = submit(&lab);
    lab.decide(Choice::Withdraw);
    assert!(lab.read().validation_action().is_err());
    lab.decide(Choice::Approve);
    assert!(lab.read().validation_action().is_err());
    assert!(admit(&lab, &first).is_err());
    assert!(idle(&lab.db()).unwrap());
    assert_eq!(lab.read().preparations.list.len(), 2);
}

#[test]
fn a_late_answer_is_historical_and_only_a_fresh_review_can_count() {
    let lab = ready();
    let old = submit(&lab);
    let (mut journal, request) = admit(&lab, &old).unwrap();
    begin(&mut journal);
    journal
        .update(|record, _, loss| {
            let timing = Timing {
                elapsed_ms: 1,
                now: record.deadline_ms,
                expired: false,
            };
            record.complete(&request, reply(&derive(&request)), timing, loss)
        })
        .unwrap();
    assert_eq!(decision(&lab).decision, Decision::Incomplete);
    assert!(view(&lab).contains("Private comparison."));
    assert!(!view(&lab).contains("reviewer holds"));
    assert!(admit(&lab, &old).is_err());
    assert!(summary(&lab).contains("1 review call"));
    review_with(&lab, |_| {});
    assert_eq!(decision(&lab).decision, Decision::Corroborated);
    assert!(summary(&lab).contains("3 authoring calls · 2 review calls"));
    assert!(
        lab.read()
            .evaluator(Some(3), Part::Checks)
            .contains("Incomplete")
    );
}

#[test]
fn ownership_loss_on_each_side_of_a_durable_receipt_has_different_recovery() {
    for completed in [true, false] {
        let lab = ready();
        let job = submit(&lab);
        let (mut journal, request) = admit(&lab, &job).unwrap();
        begin(&mut journal);
        let raw = derive(&request);

        if completed {
            settle(&mut journal, &request, reply(&raw));
            let products = journal.record.products.as_ref().unwrap();
            assert!(products.receipts[0].is_some());
            assert!(matches!(products.review, Some(Admission::Answers(_))));
            let body = serde_json::to_value(&journal.record).unwrap();
            assert!(body.get("decision").is_none());
            assert!(body["products"].get("comparison").is_none());
        }

        // No decision has been requested since the receipt. Drop this
        // journal and give a successor the home before the first read.
        drop(journal);
        let owner = HomeLock::held(&lab.home);
        assert_eq!(planning::reconcile(&owner).is_some(), !completed);
        let before = lab.saved();

        for _ in 0..2 {
            if completed {
                assert_eq!(decision(&lab).decision, Decision::Corroborated);
                assert_eq!(lab.read().validation_action().unwrap(), Action::Read);
            } else {
                assert_eq!(decision(&lab).decision, Decision::Incomplete);
                assert!(lab.read().validation_action().is_err());
                assert!(summary(&lab).contains("1 review call"));
            }

            assert_eq!(before, lab.saved());
        }

        if !completed {
            planning::settle(&owner, &job.inputs.id).unwrap();
            assert!(admit(&lab, &job).is_err());
            let old = lab.read().preparation(None).unwrap().clone();
            assert!(old.message().is_none());
            assert_eq!(old.stop, Some(Stop::Accounted));
            review_with(&lab, |_| {});
            assert_eq!(decision(&lab).decision, Decision::Corroborated);
            assert!(lab.read().preparation(Some(3)).unwrap().message().is_none());
        }
    }
}
