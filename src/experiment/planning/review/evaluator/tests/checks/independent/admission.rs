use super::*;
use crate::experiment::planning::review::{calls::MAX_INPUT, evaluator::contract::MAX_REPLY};

#[test]
fn strict_all_or_nothing_derivation_uses_blind_data_only() {
    let lab = ready();
    let request = preview_review(&lab).request;
    let blind = request.blind().unwrap();
    let base = derive(&request);
    let raw = wrapped(&base);
    assert_eq!(
        Admission::read(blind, &raw).validation(),
        Validation::Reviewed
    );

    let reject = |text: &str| {
        assert!(
            matches!(Admission::read(blind, text), Admission::Invalid(_)),
            "{text}"
        );
    };

    reject_invalid_shapes(&raw, reject);

    for (path, changed) in [
        ("/records/0/handle", json!("other")),
        ("/records/0/handle", json!("record-02")),
        ("/records/0/checks/1/name", json!("complete")),
        ("/records/0/checks/1/state", json!("agrees")),
        ("/records/0/checks/1/state", json!("blocked")),
        ("/records/0/checks/1/quantities", json!([])),
        ("/records/0/checks/1/quantities/0/unit", json!("kg")),
        ("/records/0/checks/1/quantities/0/value", json!(1.5)),
        ("/records/0/checks/1/quantities/0/value", json!(u64::MAX)),
        ("/records/0/checks/0/observations", json!(["b", "b"])),
        ("/records/0/checks/0/observations", json!(["b", "z"])),
        ("/records/0/support/0/locations/0/position", json!(1)),
        (
            "/records/0/support/0/locations/0/observation",
            json!("unknown"),
        ),
        ("/records/0/support/0/locations/0/field", json!("absent")),
        ("/records/0/support/1/locations", json!([])),
        ("/records/0/support/0/reason", json!(" ")),
        ("/records/0/support/0/reason", json!("x".repeat(513))),
        (
            "/records/0/support/1/references",
            json!(["plan.comparisons[1].measure"]),
        ),
        (
            "/records/0/support/1/references",
            json!(["plan.stop", "plan.stop"]),
        ),
        ("/records/1/support/0/check", json!("invented")),
        ("/records/2/checks/0/observations", json!([])),
        (
            "/records/2/checks/1/quantities",
            json!([{"name":"read","value":0,"unit":"items"}]),
        ),
    ] {
        let mut data = base.clone();
        *data.pointer_mut(path).unwrap() = changed;
        reject(&wrapped(&data));
    }

    for path in ["/records", "/records/1/support", "/records/1/checks"] {
        let mut data = base.clone();
        data.pointer_mut(path)
            .unwrap()
            .as_array_mut()
            .unwrap()
            .pop();
        reject(&wrapped(&data));
    }

    let mut untrusted = base.clone();
    untrusted["records"][0]["expected"] = json!([]);
    reject(&wrapped(&untrusted));
    let mut uncited = base.clone();
    uncited["records"][0]["checks"][0]["observations"] = json!(["a"]);
    reject(&wrapped(&uncited));
    assert_eq!(lab.read().preparations.list.len(), 2);
}

fn reject_invalid_shapes(raw: &str, reject: impl Fn(&str)) {
    for path in [
        "version",
        "kind",
        "handle",
        "category",
        "state",
        "quantities",
        "name",
        "observations",
        "unit",
        "value",
        "check",
        "field",
        "position",
    ] {
        let key = format!("\"{path}\":");
        let duplicate = raw.replacen(&key, &format!("{key}null,{key}"), 1);
        assert_ne!(duplicate, raw);
        reject(&duplicate);
    }

    reject(&format!("{raw}{{}}"));
    reject(&raw.replace("\"kind\":\"answers\"", "\"kind\":{\"answers\":null}"));
    reject(&raw.replace("\"name\":\"same\"", "\"name\":\"unknown\""));
    reject(&raw.replace("\"ordinary\"", "{\"ordinary\":null}"));
}

#[test]
fn complete_request_and_escaped_reply_limits_are_inclusive() {
    let lab = ready();
    let request = preview_review(&lab).request;
    let mut blind = request.blind().unwrap().clone();
    let answer = wrapped(&derive(&request));
    let padded = format!("{answer:width$}", width = MAX_REPLY);
    assert_eq!(
        Admission::read(&blind, &padded).validation(),
        Validation::Reviewed
    );
    assert_eq!(
        Admission::read(&blind, &format!("{padded} ")),
        Admission::Oversized
    );
    let extra = MAX_INPUT - serde_json::to_vec(&request).unwrap().len();
    let field = blind.requirements.get_mut("plan.stop").unwrap();
    field.push_str(&"\"".repeat(extra / 2));
    field.push_str(&"x".repeat(extra % 2));
    let exact = Request::review(blind.clone()).unwrap();
    assert_eq!(serde_json::to_vec(&exact).unwrap().len(), MAX_INPUT);
    blind.requirements.get_mut("plan.stop").unwrap().push('x');
    assert!(
        Request::review(blind)
            .err()
            .unwrap()
            .to_string()
            .contains("192 KiB")
    );
}

#[test]
fn a_provably_impossible_complete_response_is_refused_before_consent() {
    let lab = ready();
    let request = preview_review(&lab).request;
    let mut blind = request.blind().unwrap().clone();
    let mut guide: Value = serde_json::from_str(&blind.public_contract.guide).unwrap();
    let check = &guide["interface"]["checks"][1];
    let checks: Vec<_> = (0..16)
        .map(|n| {
            let mut copy = check.clone();
            copy["name"] = json!(format!("check-{n}"));
            copy
        })
        .collect();
    guide["interface"]["checks"] = json!(checks);
    blind.public_contract.guide = guide.to_string();
    let one = blind.records["record-01"].clone();
    blind.records = (0..16)
        .map(|n| (format!("record-{n:02}"), one.clone()))
        .collect();
    assert!(serde_json::to_vec(&blind).unwrap().len() < MAX_INPUT);
    assert!(
        Request::review(blind)
            .err()
            .unwrap()
            .to_string()
            .contains("32 KiB")
    );
}

#[test]
fn present_refusal_is_private_and_a_blocked_answer_is_a_real_answer() {
    for (kind, expected) in [
        ("inability", Decision::Incomplete),
        ("clarification", Decision::Clarification),
        ("hint", Decision::Hint),
        ("unknown", Decision::Incomplete),
    ] {
        let lab = ready();
        review_with(&lab, |answer| {
            *answer = json!({"kind":kind,"reference":"plan.stop","reason":"PRIVATE_FLAG"});
        });
        assert_eq!(decision(&lab).decision, expected);
        let private = view(&lab);
        assert!(private.contains("PRIVATE_FLAG"));
        assert!(!summary(&lab).contains("PRIVATE_FLAG"));
        assert!(
            !lab.read()
                .evaluator(None, Part::History)
                .contains("PRIVATE_FLAG")
        );
        assert_eq!(private.contains("Admission refused"), kind == "unknown");
        assert_eq!(
            preview_at(&lab, now_ms().unwrap()).is_ok(),
            expected == Decision::Incomplete
        );
    }

    let lab = ready();
    review_with(&lab, |_| {});
    assert!(view(&lab).contains("reviewer blocked"));
    assert_eq!(decision(&lab).decision, Decision::Corroborated);
}
