//! An independent oracle builds entire JSON replies, including all copies
//! of every citation. The production counter never sees these bytes.

use std::collections::BTreeSet;

use super::super::contract::{Contract, compact_v1};
use super::*;
use crate::experiment::{evaluator_controls, reviewed_controls};

pub(in crate::experiment) fn widest_reply(declaration: &str, input: &str) -> Vec<u8> {
    let declaration: Value = serde_json::from_str(declaration).unwrap();
    let ids = ids(input);
    let checks: Vec<_> = declaration["checks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|required| widest_check(required, &ids))
        .collect();
    let mut bytes = json!({"version": 1, "checks": checks})
        .to_string()
        .into_bytes();
    bytes.push(b'\n');
    bytes
}

fn widest_check(required: &Value, ids: &[String]) -> Value {
    let blocked = json!({
        "name": required["name"], "state": "blocked", "observations": ids, "quantities": []
    });

    if ids.is_empty() {
        return blocked;
    }

    let mut amounts = Vec::new();

    for quantity in required["quantities"].as_array().into_iter().flatten() {
        amounts.push(json!({
            "name": quantity["name"], "unit": quantity["unit"], "value": i64::MIN
        }));
    }

    let mut alternatives = vec![blocked];

    for state in ["holds", "fails"] {
        alternatives.push(json!({
            "name": required["name"], "state": state, "observations": ids, "quantities": amounts
        }));
    }

    alternatives
        .into_iter()
        .max_by_key(|v| v.to_string().len())
        .unwrap()
}

#[test]
fn compact_reply_witnesses_cover_every_reviewed_input() {
    let observed = evaluator_controls::catalog_inputs();
    let figures = [
        (reviewed_controls::SWEEP, 13, 434, 1222..=1490, 1983, 2113),
        (reviewed_controls::REVERSAL, 3, 109, 229..=244, 293, 3803),
    ];
    let catalog =
        reviewed_controls::catalog::Catalog::verify(reviewed_controls::catalog::fixture()).unwrap();

    for ((plan, records), (reviewed, count, floor, range, required, spare)) in observed.zip(figures)
    {
        let identity = reviewed.verified().unwrap();
        let entry = catalog.select(&identity).unwrap();
        let declaration = reviewed.public.declaration;
        let controls = entry.suite.controls().unwrap();
        assert_eq!(identity.plan_content_sha256, digest(plan.as_bytes()));
        assert_eq!(identity.checks, count);
        assert_eq!(stdout_floor(declaration, &identity.format).unwrap(), floor);
        assert_eq!(controls.len(), reviewed.count);

        let raw: Value = serde_json::from_str(records).unwrap();
        let mut examples = Vec::new();
        let mut sizes = Vec::new();

        for row in raw["cases"].as_array().unwrap() {
            let case = &controls.cases[row["id"].as_str().unwrap()];
            let bytes = widest_reply(declaration, &case.input);
            let size = compact_v1(&controls.contract, std::iter::once(&case.record));
            assert_eq!(size, Some(bytes.len() as u64));
            let parsed = controls
                .contract
                .parse(&bytes, &case.record, &Answers::new())
                .unwrap();
            assert_eq!(parsed.len(), count);
            sizes.push(bytes.len() as u64);

            // Measure matching examples separately. These omit the LF.
            let example = json!({"version": 1, "checks": row["expected"]}).to_string();
            assert_eq!(
                controls
                    .contract
                    .parse(example.as_bytes(), &case.record, &Answers::new())
                    .unwrap(),
                case.expected
            );
            examples.push(example.len());
        }

        assert_eq!(sizes.len(), reviewed.count);
        assert_eq!(sizes.into_iter().max(), Some(required));
        assert_eq!(examples.iter().min(), Some(range.start()));
        assert_eq!(examples.iter().max(), Some(range.end()));
        assert_eq!(entry.reply_bytes, Some(required));
        assert_eq!(4096 - required, spare);
        println!(
            "SIMULATION ONLY · {} · {count} checks · {} parsed witnesses · names {floor} B · matching examples {range:?} B without LF · maximum {required} B with LF · {spare} B free at 4096",
            reviewed.name, reviewed.count
        );
    }
}

#[test]
fn changing_only_an_expected_amount_changes_the_assignment_input_but_never_the_bound() {
    let package = String::from_utf8(reviewed_controls::catalog::fixture()).unwrap();
    let (plan, text) = evaluator_controls::catalog_inputs().next().unwrap();
    let public = reviewed_controls::SWEEP.public;
    let changed = text.replacen("\"value\": 260000", "\"value\": -9223372036854775808", 1);

    let suite = |records: &str| {
        Suite::new(plan, public.declaration, public.guide, records)
            .unwrap()
            .controls()
            .unwrap()
    };

    let original = suite(text);
    let altered = suite(&changed);
    assert_ne!(original.mapping().unwrap(), altered.mapping().unwrap());
    assert_eq!(original.reply_bytes(), Some(1983));
    assert_eq!(altered.reply_bytes(), original.reply_bytes());
    let changed = package.replacen(&json!(text).to_string(), &json!(changed).to_string(), 1);
    assert_ne!(changed, package);
    assert!(reviewed_controls::catalog::Catalog::verify(changed.into_bytes()).is_none());
}

#[test]
fn empty_and_disjoint_records_escaped_strings_and_reordering_are_counted_as_written() {
    let mut declaration = json!({"version": 1, "checks": [
        {"name":"é\"\\\n", "quantities":[{"name":"温度\t", "unit":"°C\u{0001}\"\\"}]},
        {"name":"no amounts", "quantities":[]}
    ]});
    let mut inputs = [
        json!({"version":1,"observations":[]}),
        json!({"version":1,"observations":[{"id":"a"},{"id":"b"}]}),
        json!({"version":1,"observations":[{"id":"長い\"\\\n\t\u{0000}"}]}),
    ];
    let mut maxima = Vec::new();

    for _ in 0..2 {
        let text = declaration.to_string();
        let contract = Contract::read(&text, &Format::QuantitiesV1).unwrap();
        let mut records = Vec::<BTreeSet<_>>::new();
        let mut sizes = Vec::new();

        for input in &inputs {
            let input = input.to_string();
            let record = ids(&input).into_iter().collect();
            let bytes = widest_reply(&text, &input);
            let size = bytes.len() as u64;
            assert_eq!(compact_v1(&contract, std::iter::once(&record)), Some(size));
            check_variants(&contract, &record, &bytes);
            sizes.push(size);
            records.push(record);
        }

        assert!(sizes[0] < sizes[1] && sizes[1] < sizes[2]);
        let largest = compact_v1(&contract, records.iter());
        assert_eq!(largest, Some(sizes[2]));
        maxima.push(largest);
        declaration["checks"].as_array_mut().unwrap().reverse();
        inputs[1]["observations"].as_array_mut().unwrap().reverse();
    }

    assert_eq!(maxima[0], maxima[1]);
}

fn check_variants(contract: &Contract, record: &BTreeSet<String>, bytes: &[u8]) {
    let answers = contract.parse(bytes, record, &Answers::new()).unwrap();
    let mut shorter: Value = serde_json::from_slice(bytes).unwrap();

    for check in shorter["checks"].as_array_mut().unwrap() {
        if check["quantities"] == json!([]) {
            assert_eq!(check["state"], "blocked");
            check.as_object_mut().unwrap().remove("quantities");
        } else {
            assert!(!record.is_empty());
            assert_eq!(check["quantities"][0]["value"], i64::MIN);
            check["quantities"][0]["value"] = json!(i64::MAX);
        }
    }

    let shorter = shorter.to_string();
    assert!(shorter.len() + 1 < bytes.len());
    let parsed = contract
        .parse(shorter.as_bytes(), record, &Answers::new())
        .unwrap();
    assert_eq!(parsed == answers, record.is_empty());
}

#[test]
fn no_records_or_an_unsupported_format_never_yields_a_floor() {
    let declaration = r#"{"version":1,"checks":[{"name":"x"}]}"#;
    let shared = Format::SharedV1 {
        fields: vec!["a".into()],
    };
    let contract = Contract::read(declaration, &shared).unwrap();
    assert_eq!(
        compact_v1(&contract, std::iter::once(&BTreeSet::new())),
        None
    );
    let quantities = Contract::read(declaration, &Format::QuantitiesV1).unwrap();
    assert_eq!(compact_v1(&quantities, std::iter::empty()), None);
}
