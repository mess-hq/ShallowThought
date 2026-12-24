//! Exercise the application limits on the wire and after publication.

use super::super::bounds::{wide_public_inputs, wide_turns};
use super::*;

#[test]
fn the_complete_request_must_fit_before_intent() {
    let f = lab();
    wide_public_inputs(&f);
    enable(&f);
    let path = f.root.path().join("source/contract.json");
    let mut data: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    data["cases"].as_array_mut().unwrap().truncate(2);
    fs::write(path, data.to_string()).unwrap();

    // The research request fits. The checked observations, public text
    // and five tested 1024-byte rows together exceed the synthesis cap.
    let mut value = proposal(&["start"], &[("first", &[20])]);

    for i in 0..5 {
        value["explanations"].as_array_mut().unwrap().push(json!({
            "id":format!("other-{i}"), "explanation":"x".repeat(512),
            "predictions":[{"probe":"left", "output":vec![200+i;1024]}]
        }));
    }

    reply(&f, "propose", &value);
    let view = completed(&f);
    assert_eq!(view["result"], "rejected");
    assert_eq!(view["finding"]["stop_reason"], "inputs_exhausted");
    assert_eq!(view["finding"]["survivors"], json!(["first"]));
    assert_eq!(
        view["synthesis"]["state"]["skipped"]["reason"],
        "request_limit"
    );
    assert!(!f.root.path().join("synthesis.stdin").exists());
    assert!(summary(&f).contains("request exceeds the byte limit"));
    assert_eq!(replay_steps(&f.out), Step::CHALLENGE[..5]);
    f.calls(&CALLS[..6]);
}

#[test]
fn maximum_reply_and_three_large_turns_fit_in_one_record() {
    let f = enabled();
    wide_turns(&f);
    let campaign = f.root.path().join("source/choose.toml");
    let source = fs::read_to_string(&campaign).unwrap();
    let empty = source.replace("\"private claim marker\"", "''");
    let claim = "\\".repeat(crate::experiment::definition::DEFINITION_LIMIT - empty.len());
    fs::write(&campaign, empty.replace("''", &format!("'{claim}'"))).unwrap();
    let mut value = answer();
    value["answer"] = json!("🙂".repeat(60));
    value["suggestion"]["check"] = json!("界".repeat(32));
    value["suggestion"]["uncertainty"] = json!("🙂".repeat(20));
    // The double expands PARENT to the exact 64-byte request binding.
    let padding = 4096 - value.to_string().len() - (64 - "PARENT".len());
    let message = format!("{}{}", value, "\t".repeat(padding));
    fs::write(f.root.path().join("synthesis"), events(&message)).unwrap();
    let view = completed(&f);
    let raw = &attempt(&view)["completion"]["disposition"]["accepted"]["reply"];
    assert_eq!(raw.as_str().unwrap().len(), 4096);
    let text = summary(&f);
    assert_eq!(text.matches('🙂').count(), 80);
    assert_eq!(text.matches('界').count(), 32);
    let request = fs::metadata(f.root.path().join("synthesis.stdin"))
        .unwrap()
        .len();
    assert!(request <= 64 * 1024);

    for name in ["record.json", "report.txt"] {
        let bytes = fs::metadata(f.out.join(name)).unwrap().len();
        println!(
            "wide turns, {request} byte synthesis request, 4096 byte reply, {name} {bytes} bytes"
        );
        assert!(bytes <= bundle::FILE_LIMIT as u64);
    }

    let compact = serde_json::to_vec(&f.record()).unwrap().len();
    println!("compact record {compact} bytes before the trailing newline");
    assert!(compact > 384 * 1024);
    assert_eq!(replay_steps(&f.out), Step::CHALLENGE);
    all_calls(&f);
}

#[test]
fn a_suggestion_is_optional() {
    let f = enabled();
    let mut value = answer();
    value["suggestion"] = Value::Null;
    reply(&f, "synthesis", &value);
    completed(&f);
    let text = summary(&f);
    assert!(text.contains("Worker interpretation") && !text.contains("Suggested check"));
    assert!(!details(&f).contains("Suggested check"));
    all_calls(&f);
}

pub(super) fn wide_replies(id: &str) -> (Value, Value) {
    let [_, mut challenger, _] = answers();
    challenger["explanations"][0]["id"] = json!(id);
    challenger["explanations"][0]["explanation"] = json!("first\nsecond\t\"quoted\"");
    let mut value = answer();
    value["answer"] = json!("A".repeat(240));
    value["suggestion"]["check"] = json!("B".repeat(96));
    value["suggestion"]["uncertainty"] = json!("C".repeat(80));
    value["citations"] = json!([
        "observed(start)",
        "observed(left)",
        "matched(first,left)",
        "contradicted(other,left)",
        "observed(right)",
        "contradicted(first,right)",
        format!("matched({id},right)"),
        format!("matched({id},tail)")
    ]);
    value["suggestion"]["citations"] = json!(["observed(start)", "observed(tail)"]);
    (challenger, value)
}

#[test]
fn the_widest_claim_and_partial_usage_leave_room_for_each_quoted_line() {
    let f = enabled();
    let id = "r".repeat(64);
    let (challenger, value) = wide_replies(&id);
    reply(&f, "challenge", &challenger);
    reply(&f, "synthesis", &value);

    for stage in ["propose", "challenge", "reopen", "synthesis"] {
        let path = f.root.path().join(stage);
        let mut rows: Vec<Value> = fs::read_to_string(&path)
            .unwrap()
            .lines()
            .map(|r| serde_json::from_str(r).unwrap())
            .collect();
        let last = rows.last_mut().unwrap();

        if stage == "reopen" {
            *last = json!({"type":"turn.completed"});
        } else {
            last["usage"] = json!({"input_tokens":u64::MAX, "output_tokens":u64::MAX});
        }

        let lines = rows
            .iter()
            .map(|row| format!("{row}\n"))
            .collect::<String>();
        fs::write(path, lines).unwrap();
    }

    completed(&f);
    let text = summary(&f);
    assert!(text.contains(&format!("Still fits  {id}")));
    assert!(text.contains("2 predictions tested."));
    assert!(text.contains("55340232221128654845 input, 55340232221128654845 output"));
    assert!(text.contains("usage reported for 3 of 4 attempts"));
    assert_eq!(text.lines().filter(|l| l.starts_with("  > ")).count(), 7);
    assert!(details(&f).contains(r#"Worker claim "first\nsecond\t\"quoted\"""#));
    all_calls(&f);
}
