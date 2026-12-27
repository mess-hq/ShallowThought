//! Exercise both structured response boundaries on their original bytes.
//! The synthetic observations here have no dependency on the CLI example.

use super::*;
use crate::experiment::planning::review::{calls::MAX_INPUT, evaluator::contract::MAX_REPLY};

fn design_request() -> Request {
    show(&approved(), Stage::Design).unwrap().request
}

fn controls(request: &Request, design: &Value) -> Request {
    let Ok(Product::Contract(files)) = Product::read(request, &wrapped(design)) else {
        panic!("expected a valid contract")
    };
    request.clone().generated(Some(files)).controls().unwrap()
}

fn reject(request: &Request, text: &str) {
    assert_eq!(
        generated::judge(request, text),
        Validation::InvalidReply,
        "{text}"
    );
}

fn wrapped_suite(suite: &Value) -> String {
    wrapped(&json!({"kind":"controls","suite":suite.to_string()}))
}

fn rejects(request: &Request, template: &Value, changes: &[(&str, Value)]) {
    for (path, value) in changes {
        let mut data = template.clone();
        *data.pointer_mut(path).unwrap() = value.clone();
        reject(request, &wrapped(&data));
    }
}

#[test]
fn the_proposal_is_typed_bounded_acyclic_and_covers_every_approved_reference() {
    let request = design_request();
    let proposal = design();
    let quantity = &proposal["checks"][0]["quantities"][0];
    let field = &proposal["fields"][0];
    let check = &proposal["checks"][0];
    rejects(
        &request,
        &proposal,
        &[
            ("/fields", json!([field, field])),
            ("/fields", json!([])),
            ("/fields/0/name", json!("id")),
            ("/fields/0/name", json!("a".repeat(65))),
            ("/fields/0/name", json!("nested.name")),
            ("/fields/0/required", json!(1)),
            ("/fields/0/kind", json!("expression")),
            ("/fields/1/missing", json!("")),
            ("/fields/1/unit", json!(" ")),
            ("/checks", json!([check, check])),
            ("/checks/1/name", json!("same")),
            ("/checks/0/holds", json!(" ")),
            ("/checks/0/fails", json!("a".repeat(4097))),
            ("/checks/0/blocked", json!("")),
            ("/checks/0/citations", json!("a\u{1b}")),
            ("/checks/0/depends_on", json!(["complete", "complete"])),
            ("/checks/0/depends_on", json!(["same"])),
            ("/checks/0/depends_on", json!(["typo"])),
            ("/checks/1/depends_on", json!(["same"])),
            ("/checks/0/quantities", json!([quantity, quantity])),
            ("/checks/0/quantities/0/unit", json!("items\nseconds")),
            ("/checks/0/covers", json!(["plan.stop"])),
            ("/checks/1/covers", json!(["plan.other"])),
            ("/collector", json!([])),
            ("/collector/0/duty", json!(" ")),
            ("/collector/0/covers", json!(["plan.stop"])),
            ("/limits", json!("")),
        ],
    );

    for extra in [
        "source",
        "cases",
        "expected",
        "permissions",
        "expression",
        "threshold",
        "format",
    ] {
        let mut data = proposal.clone();
        data[extra] = json!("untrusted");
        reject(&request, &wrapped(&data));
    }

    let mut gap = proposal.clone();
    gap["checks"][0]["covers"].as_array_mut().unwrap().pop();
    gap["checks"][1]["covers"] = json!(["plan.comparisons[1].measure"]);
    reject(&request, &wrapped(&gap));
    let mut another = request.clone();
    let material = another.authoring_mut();
    material
        .plan
        .comparisons
        .push(material.plan.comparisons[0].clone());
    reject(&another, &wrapped(&proposal));

    let mut wide = proposal.clone();
    wide["fields"] = (0..33)
        .map(|i| {
            let mut next = field.clone();
            next["name"] = json!(format!("f{i}"));
            next
        })
        .collect();
    reject(&request, &wrapped(&wide));
    wide["fields"].as_array_mut().unwrap().pop();
    assert_eq!(
        generated::judge(&request, &wrapped(&wide)),
        Validation::Contract
    );
}

#[test]
fn refuse_the_whole_suite_on_one_invalid_answer_reference_or_observation() {
    let request = controls(&design_request(), &design());
    let data = suite(&request);
    let case = &data["cases"][0];
    let answer = &case["expected"][0];
    let row = &case["input"]["observations"][0];
    assert_eq!(
        generated::judge(&request, &wrapped_suite(&data)),
        Validation::Controls
    );
    reject(&request, &wrapped(&json!({"kind":"controls","suite":data})));

    for (path, value) in [
        ("/id", json!("private-fails")),
        ("/reason", json!("")),
        ("/target", json!("unknown")),
        ("/exercises", json!([])),
        ("/exercises/0/quote", json!("invented")),
        ("/exercises/0/plan", json!("plan.comparisons[2].measure")),
        (
            "/input",
            json!({"version":1,"observations":[row],"private":true}),
        ),
        ("/input/version", json!(2)),
        ("/input/observations", json!([row, row])),
        ("/input/observations/0", json!({"id":"a","count":1})),
        (
            "/input/observations/0",
            json!({"id":"a","reader":"first","unknown":1}),
        ),
        ("/input/observations/0/count", json!(null)),
        ("/input/observations/0/count", json!(false)),
        ("/input/observations/0/count", json!(1.0)),
        ("/input/observations/0/count", json!(u64::MAX)),
        ("/expected", json!([answer])),
        ("/expected", json!([answer, answer])),
        ("/expected/0/name", json!("unapproved")),
        ("/expected/0/state", json!("verified")),
        ("/expected/0/state", json!("blocked")),
        ("/expected/0/observations", json!(["a", "a"])),
        ("/expected/0/observations", json!(["other"])),
        ("/expected/0/observations", json!([])),
        ("/expected/0/quantities", json!([])),
        ("/expected/0/quantities/0/unit", json!("seconds")),
        ("/expected/0/quantities/0/value", json!(1.5)),
    ] {
        let mut changed = data.clone();
        *changed["cases"][0].pointer_mut(path).unwrap() = value;
        reject(&request, &wrapped_suite(&changed));
    }

    let mut changed = data.clone();
    changed["cases"][0]["expected"][0]["verdict"] = json!("passed");
    reject(&request, &wrapped_suite(&changed));
    changed = data.clone();
    changed["cases"].as_array_mut().unwrap().pop();
    reject(&request, &wrapped_suite(&changed));
    changed["cases"] = (0..17)
        .map(|i| {
            let mut next = case.clone();
            next["id"] = json!(format!("case-{i}"));
            next
        })
        .collect();
    reject(&request, &wrapped_suite(&changed));
}

#[test]
fn synthetic_limits_count_rows_and_utf8_bytes_exactly() {
    let designer = design_request();
    let mut proposal = design();
    proposal["fields"][0]["unit"] = json!("é".repeat(32));
    let request = controls(&designer, &proposal);
    proposal["fields"][0]["unit"] = json!(format!("{}x", "é".repeat(32)));
    reject(&designer, &wrapped(&proposal));

    for (count, expected) in [(128, Validation::Controls), (129, Validation::InvalidReply)] {
        let mut data = suite(&request);
        let case = &mut data["cases"][0];
        let ids: Vec<_> = (0..count).map(|i| format!("row-{i}")).collect();
        case["input"]["observations"] = ids
            .iter()
            .map(|id| json!({"id":id,"reader":"first"}))
            .collect();

        for check in case["expected"].as_array_mut().unwrap() {
            check["observations"] = json!(ids);
        }

        assert_eq!(generated::judge(&request, &wrapped_suite(&data)), expected);
    }
}

#[test]
fn list_elements_follow_the_dictionary_zero_and_absence_are_distinct() {
    let request = design_request();

    for (kind, good, bad) in [
        ("integer", json!(-1), json!(true)),
        ("boolean", json!(false), json!(0)),
        ("text", json!("ok"), json!(0)),
        (
            "text",
            json!("é".repeat(512)),
            json!(format!("{}x", "é".repeat(512))),
        ),
        (
            "texts",
            json!(["x".repeat(1024)]),
            json!(["x".repeat(1025)]),
        ),
        ("integers", json!([0, 1, -2]), json!([1, "two"])),
        ("booleans", json!([false, true]), json!([false, 0])),
        ("texts", json!(["a", "b"]), json!(["a", null])),
        ("integers", json!([]), json!(vec![1; 1025])),
        ("integers", json!(vec![1; 1024]), json!(vec![1; 1025])),
    ] {
        let mut proposal = design();
        proposal["fields"][1]["kind"] = json!(kind);
        let author = controls(&request, &proposal);
        let mut data = suite(&author);

        for case in data["cases"].as_array_mut().unwrap() {
            case["input"]["observations"][0]["count"] = good.clone();
            case["input"]["observations"][1]
                .as_object_mut()
                .unwrap()
                .remove("count");
        }

        let Ok(Product::Controls(result)) = Product::read(&author, &wrapped_suite(&data)) else {
            panic!("refused {kind}")
        };
        let input = serde_json::to_value(result.blind).unwrap();
        let rows = &input["records"]["record-01"]["observations"];
        assert_eq!(rows[0].get("count"), Some(&good));
        assert!(rows[1].get("count").is_none());

        data["cases"][2]["input"]["observations"][0]["count"] = bad;
        reject(&author, &wrapped_suite(&data));
    }
}

#[test]
fn contract_controls_and_field_kinds_are_literal_strings() {
    let designer = design_request();
    let author = controls(&designer, &design());
    let outcomes = [
        (&designer, design(), "/kind"),
        (&designer, design(), "/fields/1/kind"),
        (&author, cases(&author), "/kind"),
    ]
    .map(|(request, mut answer, path)| {
        let kind = answer.pointer_mut(path).unwrap();
        *kind = json!({ (kind.as_str().unwrap()): null });
        generated::judge(request, &wrapped(&answer))
    });
    assert_eq!(outcomes, [Validation::InvalidReply; 3]);
}

#[test]
fn duplicate_keys_positional_objects_and_overflow_are_never_normalized() {
    let designer = design_request();
    let author = controls(&designer, &design());

    for (request, answer, marker) in [
        (&designer, design(), r#""required":true"#),
        (&author, cases(&author), r#"\"reader\":\"first\""#),
        (&author, cases(&author), r#"\"name\":\"same\""#),
        (&author, cases(&author), r#"\"unit\":\"items\""#),
    ] {
        let text = wrapped(&answer);
        assert!(text.contains(marker));
        reject(
            request,
            &text.replacen(marker, &format!("{marker},{marker}"), 1),
        );
        reject(request, &text.replacen('{', r#"{"version":1,"#, 1));
        reject(request, &format!("[1,{answer}]"));
        reject(request, &format!("{text}{{}}"));
        reject(
            request,
            &wrapped(&json!({"kind":"inability","reason":"","missing":"x"})),
        );
        assert_eq!(
            generated::judge(request, &wrapped(&inability())),
            Validation::Inability
        );
        let padded = format!("{text:MAX_REPLY$}");
        assert_eq!(
            generated::judge(request, &padded),
            generated::judge(request, &text)
        );
        assert_eq!(
            generated::judge(request, &(padded + " ")),
            Validation::Oversized
        );
    }

    let mut large = designer.clone();
    large.authoring_mut().methodology_limits = "x".repeat(MAX_INPUT);
    assert!(large.bounded().is_err());
    reject(&author, &wrapped(&design()));
    reject(&designer, &wrapped(&cases(&author)));
}
