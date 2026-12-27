use super::*;

#[test]
fn original_two_reader_proposal_is_held_without_a_review_or_a_write() {
    let lab = complete();
    let before = lab.saved();
    let action = lab.read().validation_action().unwrap();
    assert_eq!(action, Action::Read);
    assert_eq!(decision(&lab).decision, Decision::Contradiction);
    assert!(preview_at(&lab, now_ms().unwrap()).is_err());
    let public = summary(&lab);
    assert!(public.contains("contradictory claims for identical inputs · 0 review calls"));
    assert!(!public.contains("private-"));
    let private = view(&lab);

    for claim in [
        "private-holds",
        "private-fails",
        "second author claim",
        "private-blocked",
    ] {
        assert!(private.contains(claim), "{private}");
    }

    assert_eq!(lab.saved(), before);
    assert_eq!(lab.read().preparations.list.len(), 2);
}

#[test]
fn equal_inputs_count_once_even_when_the_claim_order_and_labels_differ() {
    let lab = proposed(|suite| {
        let mut copy = suite["cases"][1].clone();
        copy["id"] = json!("another");
        copy["reason"] = json!("A different reason.");
        copy["target"] = json!("complete");
        copy["expected"].as_array_mut().unwrap().reverse();

        for check in copy["expected"].as_array_mut().unwrap() {
            check["observations"].as_array_mut().unwrap().reverse();
        }

        suite["cases"].as_array_mut().unwrap().push(copy);
    });
    assert_eq!(decision(&lab).distinct, 3);
    review_with(&lab, |answer| {
        answer["records"].as_array_mut().unwrap().reverse()
    });
    let result = decision(&lab);
    assert_eq!(result.decision, Decision::Corroborated);
    assert_eq!((result.total, result.distinct), (4, 3));
    let private = view(&lab);
    assert!(private.contains("3 distinct inputs · 4 handles"));
    assert!(private.contains("another") && private.contains("private-fails"));
    assert!(private.contains("collector only · still open"));
    assert!(private.contains("Use the same input for both readers."));
    assert!(!summary(&lab).contains("Private comparison."));
    assert!(preview_at(&lab, now_ms().unwrap()).is_err());
}

#[test]
fn duplicate_coverage_names_the_first_record_that_actually_cited_each_link() {
    let lab = proposed(|suite| {
        let mut duplicate = suite["cases"][1].clone();
        duplicate["id"] = json!("another");
        suite["cases"].as_array_mut().unwrap().push(duplicate);
    });
    review_with(&lab, |answer| {
        let records = answer["records"].as_array_mut().unwrap();
        records[1]["support"][0]["references"] = json!(["plan.comparisons[1].measure"]);
        records[2]["support"][0]["references"] = json!(["plan.comparisons[1].correctness"]);
        records.reverse();
    });

    let before = lab.saved();
    let private = view(&lab);
    assert_eq!(decision(&lab).decision, Decision::Corroborated);
    assert!(private.contains("3 distinct inputs · 4 handles"));

    for (link, witness) in [
        ("plan.comparisons[1].measure", "record-02"),
        ("plan.comparisons[1].correctness", "record-03"),
        ("plan.stop", "record-02"),
    ] {
        let line = private
            .lines()
            .find(|line| line.starts_with(&format!("Reference {link} ·")))
            .unwrap();
        assert!(
            line.contains(&format!(" · counterexample {witness} · ")),
            "{line}"
        );
    }

    assert_eq!(view(&lab), private);
    assert_eq!(lab.saved(), before);
}

#[test]
fn equality_preserves_types_ids_missing_fields_and_both_array_orders() {
    let lab = ready();
    let review = lab.read();
    let record = review.preparation(None).unwrap();
    let history = History::of(&review.preparations.list, &record.basis);
    let mut proposal = history.proposal(&review).unwrap();
    let inputs = &mut proposal.blind.records;
    let original = json!({"version":1,"observations":[
        {"id":"a","field":[1,2],"x":0},{"id":"b"}
    ]});
    inputs.insert("record-01".into(), original.clone());

    for changed in [
        json!([{"id":"a","field":[2,1],"x":0},{"id":"b"}]),
        json!([{"id":"b"},{"id":"a","field":[1,2],"x":0}]),
        json!([{"id":"a","field":[1,2]},{"id":"b"}]),
        json!([{"id":"a","field":[1,2],"x":false},{"id":"b"}]),
        json!([{"id":"a","field":[1,2],"x":"0"},{"id":"b"}]),
        json!([{"id":"c","field":[1,2],"x":0},{"id":"b"}]),
    ] {
        proposal.blind.records.insert(
            "record-02".into(),
            json!({"version":1,"observations":changed}),
        );
        let result = Assessment::derive(&history, &proposal).unwrap();
        assert_eq!(result.decision, Decision::Pending);
        assert_eq!(result.distinct, 3);
    }

    proposal.blind.records.insert("record-02".into(), original);
    let result = Assessment::derive(&history, &proposal).unwrap();
    assert_eq!(result.decision, Decision::Contradiction);
}

#[test]
fn every_difference_survives_in_priority_order_including_non_targets() {
    let lab = ready();
    review_with(&lab, |answer| {
        let records = answer["records"].as_array_mut().unwrap();

        for r in records {
            let complete = &mut r["checks"][0];
            complete["state"] = json!("fails");
            complete["observations"] = json!(["b"]);
        }

        answer["records"][0]["checks"][1]["quantities"][0]["value"] = json!(i64::MIN);
        answer["records"][1]["checks"][1]["observations"] = json!(["a"]);
        answer["records"].as_array_mut().unwrap().reverse();
    });
    let result = decision(&lab);
    assert_eq!(result.decision, Decision::Disputed);
    assert_eq!(result.disputed, 3);
    let differences: Vec<_> = result.differences.iter().map(|d| d.label()).collect();
    assert_eq!(
        differences,
        [
            "state",
            "state",
            "state",
            "quantities",
            "citations",
            "citations",
            "citations",
            "citations"
        ]
    );
    assert_eq!(result.differences[0].handle, "record-03");
    assert_eq!(result.differences[1].handle, "record-01");
    assert_eq!(result.differences[0].check, "complete");
    let text = view(&lab);
    assert!(text.contains(&i64::MIN.to_string()));
    assert!(text.contains("complete · state"));
    assert_eq!(lab.read().validation_action().unwrap(), Action::Read);
    assert!(preview_at(&lab, now_ms().unwrap()).is_err());
}

#[test]
fn missing_coverage_holds_agreeing_answers_without_a_second_try() {
    for fault in ["category", "reference"] {
        let lab = ready();
        review_with(&lab, |answer| {
            let item = &mut answer["records"][2];

            if fault == "category" {
                item["category"] = json!("ordinary");
            } else {
                item["support"][0]["references"] = json!(["plan.stop"]);
            }
        });
        let result = decision(&lab);
        assert_eq!(result.decision, Decision::Sparse);
        assert_eq!(result.disputed, 0);
        assert!(summary(&lab).contains("insufficient coverage"));
        assert!(view(&lab).contains("no support for ambiguous or missing evidence"));
        assert_eq!(lab.read().validation_action().unwrap(), Action::Read);
    }
}

#[test]
fn two_agents_sharing_the_same_error_never_establish_correctness() {
    let lab = proposed(|s| s["cases"][1]["expected"][0]["state"] = json!("holds"));
    review_with(&lab, |answer| {
        // Both claim the two different counts agree.
        answer["records"][1]["checks"][1]["state"] = json!("holds");
    });
    assert_eq!(decision(&lab).decision, Decision::Corroborated);
    let summary = summary(&lab);
    assert!(summary.contains("Shared mistakes remain possible"));
    assert!(summary.contains("Qualification unavailable"));
    assert!(summary.contains("0 builds · 0 trials"));
    let review = lab.read();
    assert!(
        review
            .controls_for(review.preparation(None).unwrap())
            .is_none()
    );
    assert!(review.check_prepare().is_err());
    assert_eq!(review.checks_action(false).unwrap(), Action::Read);
}
