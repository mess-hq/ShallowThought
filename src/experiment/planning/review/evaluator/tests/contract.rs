//! What a reply can and cannot claim. A sound shape never means that the
//! program works.

use super::*;

fn judged(text: &str) -> Validation {
    let review = approved().read();
    Validation::of(&Request::new(&review, 1).unwrap().validate(text))
}

#[test]
fn only_a_complete_mapping_of_the_approved_texts_is_accepted() {
    type Change = fn(&mut Value);
    let cases: [(Validation, Change); 22] = [
        (Validation::Evaluator, |_| {}),
        (Validation::Evaluator, |a| {
            // Two lines of the program can share one approved text.
            let extra = a["coverage"][0].clone();
            a["coverage"].as_array_mut().unwrap().push(extra);
        }),
        (Validation::MissingReference, |a| {
            a["coverage"].as_array_mut().unwrap().remove(1);
        }),
        (Validation::MissingReference, |a| a["coverage"] = json!([])),
        (Validation::UnknownReference, |a| {
            a["coverage"][0]["plan"] = json!("plan.comparisons[2].measure")
        }),
        (Validation::UnknownReference, |a| {
            a["coverage"][0]["plan"] = json!("plan.suggested_thresholds")
        }),
        (Validation::InvalidLines, |a| {
            a["coverage"][0]["by"]["first"] = json!(0)
        }),
        (Validation::InvalidLines, |a| {
            a["coverage"][0]["by"]["last"] = json!(7)
        }),
        (Validation::InvalidLines, |a| {
            a["coverage"][0]["by"]["last"] = json!(3)
        }),
        (Validation::InvalidReply, |a| {
            a["coverage"][0]["by"]["first"] = json!(-1)
        }),
        (Validation::InvalidReply, |a| {
            a["coverage"][0]["by"]["kind"] = json!("verified")
        }),
        (Validation::InvalidReply, |a| {
            a["coverage"][1]["by"]["duty"] = json!(" ")
        }),
        (Validation::InvalidReply, |a| a["kind"] = json!("result")),
        (Validation::InvalidReply, |a| a["verified"] = json!(true)),
        (Validation::InvalidReply, |a| {
            a["measurements"] = json!([1.5])
        }),
        (Validation::InvalidReply, |a| a["source"] = json!("")),
        (Validation::InvalidReply, |a| {
            a["source"] = json!("package main\u{202e}\n")
        }),
        (Validation::InvalidReply, |a| {
            a["source"] = json!("package main\u{1b}[2J\n")
        }),
        (Validation::InvalidReply, |a| a["inputs"] = json!([])),
        (Validation::InvalidReply, |a| {
            let twice = a["inputs"][0].clone();
            a["inputs"].as_array_mut().unwrap().push(twice);
        }),
        (Validation::InvalidReply, |a| {
            a["checks"] = json!("x".repeat(4097))
        }),
        (Validation::Oversized, |a| {
            a["source"] = json!("x".repeat(32 * 1024))
        }),
    ];

    for (index, (expected, change)) in cases.into_iter().enumerate() {
        let mut answer = draft();
        change(&mut answer);
        assert_eq!(judged(&wrapped(&answer)), expected, "case {index}");
    }
}

#[test]
fn duplicate_fields_other_versions_and_trailing_text_are_refused() {
    let good = wrapped(&draft());
    assert_eq!(judged(&good), Validation::Evaluator);
    assert_eq!(judged(&wrapped(&inability())), Validation::Inability);

    for bad in [
        good.replacen("\"checks\":", "\"checks\":\"Other.\",\"checks\":", 1),
        good.replacen("\"version\":1", "\"version\":2", 1),
        good.replacen("\"version\":1", "\"version\":1,\"version\":1", 1),
        format!("{good}{good}"),
        format!("```json\n{good}\n```"),
        wrapped(&json!({"kind":"inability","reason":"None.","missing":""})),
    ] {
        assert_eq!(judged(&bad), Validation::InvalidReply, "{bad}");
    }
}

#[test]
fn a_program_that_always_passes_is_still_only_an_unchecked_draft() {
    let lab = approved();
    let mut answer = draft();
    answer["source"] = json!("package main\nfunc main() {\n\tprintln(`{\"pass\":true}`)\n}\n");
    answer["checks"] = json!("Verified. Every check passed. Adopt the change.");

    for entry in answer["coverage"].as_array_mut().unwrap() {
        entry["by"] = json!({"kind":"source","first":3,"last":3});
    }

    run(&lab, reply(&answer));
    let review = lab.read();
    let view = review.evaluator(None, Part::Summary);
    assert!(view.starts_with("Draft 1 · Behavior unchecked · Nothing has run"));
    let claim = view.find("Verified. Every check passed.").unwrap();
    assert!(view.find("nobody has checked these claims").unwrap() < claim);
    assert!(view.contains("Before use    Independent checks"));
}

#[test]
fn the_schema_and_the_parser_name_the_same_fields() {
    let schema: Value = serde_json::from_str(SCHEMA).unwrap();
    let kinds = schema["properties"]["answer"]["anyOf"].as_array().unwrap();

    for (kind, answer) in kinds.iter().zip([draft(), inability()]) {
        let mut required: Vec<_> = kind["required"].as_array().unwrap().clone();
        let mut fields: Vec<_> = answer
            .as_object()
            .unwrap()
            .keys()
            .map(|k| json!(k))
            .collect();
        required.sort_by_key(ToString::to_string);
        fields.sort_by_key(ToString::to_string);
        assert_eq!(required, fields);
    }

    // Structured output needs every object closed and complete.
    fn closed(value: &Value) {
        if value["type"] == "object" {
            assert_eq!(value["additionalProperties"], json!(false));
            assert_eq!(
                value["required"].as_array().unwrap().len(),
                value["properties"].as_object().unwrap().len()
            );
        }

        match value {
            Value::Object(fields) => fields.values().for_each(closed),
            Value::Array(items) => items.iter().for_each(closed),
            _ => {}
        }
    }

    closed(&schema);
}

#[test]
fn an_input_over_the_limit_is_refused_whole() {
    let lab = Lab::reviewed();
    let mut review = lab.read();
    let excerpt = review.selected[0].clone();
    review.selected = vec![excerpt; 200];
    assert!(Request::admissible(&review).is_err());
    review.selected.truncate(1);
    assert!(matches!(
        Request::admissible(&review)
            .unwrap()
            .validate(&wrapped(&draft())),
        Ok(Reply::Evaluator(_))
    ));
}
